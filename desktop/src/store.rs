//! Chrome Web Store packages. Only an item ID enters the download URL.
//! The caller owns a private staging directory until the person approves.
mod crx;
pub(crate) mod library;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::time::Duration;

pub(crate) type Result<T> = std::result::Result<T, &'static str>;
const DOWNLOAD: &str = "Couldn’t download the extension from the Chrome Web Store.";
const PACKAGE: &str = "The extension contains an invalid or unsupported file.";
const MANIFEST: &str = "The extension has an invalid manifest.";
const DISK: &str = "Couldn’t save the extension in the local browser profile.";
const LARGE: &str = "This extension is too large to install.";
const MIB: u64 = 1024 * 1024;

pub(crate) fn valid_id(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| (b'a'..=b'p').contains(&b))
}

pub(crate) fn item(link: &str) -> Option<String> {
    let url = url::Url::parse(link.trim()).ok()?;
    if url.origin().ascii_serialization() != "https://chromewebstore.google.com"
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let path = url.path().trim_end_matches('/').strip_prefix("/detail/")?;
    let (slug, id) = path.split_once('/').unwrap_or(("", path));
    (!slug.contains('/') && valid_id(id)).then(|| id.to_owned())
}

pub(crate) fn fetch(id: &str, root: &Path) -> Result<Candidate> {
    if !valid_id(id) {
        return Err("Use a Chrome Web Store item link.");
    }
    let url = format!(
        "https://clients2.google.com/service/update2/crx?response=redirect&prodversion=158.0.0.0&acceptformat=crx3&x=id%3D{id}%26installsource%3Dondemand%26uc"
    );
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .timeout_global(Some(Duration::from_secs(60)))
        .build()
        .into();
    let mut response = agent.get(&url).call().map_err(|_| DOWNLOAD)?;
    if response.status().is_redirection() {
        let location = response
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .filter(|s| {
                s.starts_with("https://clients2.googleusercontent.com/")
                    || s.starts_with("https://clients2.google.com/")
                    || s.starts_with("https://extension-updates.googleapis.com/")
            })
            .ok_or(DOWNLOAD)?;
        response = agent.get(location).call().map_err(|_| DOWNLOAD)?;
    }
    if response.status().as_u16() != 200 {
        return Err(DOWNLOAD);
    }
    let mut bytes = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(64 * MIB + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| DOWNLOAD)?;
    if bytes.len() as u64 > 64 * MIB {
        return Err(LARGE);
    }
    prepare(id, &bytes, root)
}

pub(crate) struct Candidate {
    pub info: Info,
    pub folder: tempfile::TempDir,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Info {
    pub id: String,
    pub name: String,
    pub version: String,
    pub permissions: BTreeSet<String>,
    pub optional: BTreeSet<String>,
}

fn prepare(id: &str, bytes: &[u8], root: &Path) -> Result<Candidate> {
    let signed = crx::verify(id, bytes)?;
    fs::create_dir_all(root).map_err(|_| DISK)?;
    let folder = tempfile::Builder::new()
        .prefix(".review-")
        .tempdir_in(root)
        .map_err(|_| DISK)?;
    unpack(signed.archive, folder.path())?;
    let file = folder.path().join("manifest.json");
    let mut manifest = json_file(&file).ok_or(MANIFEST)?;
    let info = details(id, &manifest, folder.path())?;
    // Unpacked extensions normally derive their ID from the absolute path.
    // Bind this one to the verified signer, including after an update.
    let key = STANDARD.encode(signed.key);
    if manifest
        .get("key")
        .is_some_and(|k| k.as_str() != Some(&key))
    {
        return Err("The extension manifest key does not match the signer.");
    }
    manifest["key"] = Value::String(key);
    fs::write(file, serde_json::to_vec(&manifest).map_err(|_| MANIFEST)?).map_err(|_| DISK)?;
    Ok(Candidate { info, folder })
}

fn unpack(bytes: &[u8], folder: &Path) -> Result<()> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| PACKAGE)?;
    if archive.len() > 16384 {
        return Err(LARGE);
    }
    let mut left = 256 * MIB;
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|_| PACKAGE)?;
        let name = file.name();
        if name.len() > 1024
            || name.contains(['\\', ':', '\0'])
            || name
                .trim_end_matches('/')
                .split('/')
                .any(|p| matches!(p, "" | "." | ".."))
            || file.is_symlink()
            || file.encrypted()
        {
            return Err(PACKAGE);
        }
        let relative = file.enclosed_name().ok_or(PACKAGE)?;
        // These are Chrome's own verification records. The unpacked loader
        // rejects reserved metadata and we verified the signed ZIP already.
        if relative.starts_with("_metadata") {
            continue;
        }
        let to = folder.join(relative);
        if file.is_dir() {
            fs::create_dir_all(to).map_err(|_| DISK)?;
            continue;
        }
        let size = file.size();
        left = left.checked_sub(size).ok_or(LARGE)?;
        fs::create_dir_all(to.parent().ok_or(PACKAGE)?).map_err(|_| DISK)?;
        let mut out = fs::File::create_new(to).map_err(|_| PACKAGE)?;
        let copied =
            std::io::copy(&mut file.by_ref().take(size + 1), &mut out).map_err(|_| PACKAGE)?;
        if copied != size {
            return Err(PACKAGE);
        }
        out.flush().map_err(|_| DISK)?;
    }
    Ok(())
}

fn json_file(path: &Path) -> Option<Value> {
    let f = fs::File::open(path).ok()?;
    if f.metadata().ok()?.len() > 2 * MIB {
        return None;
    }
    serde_json::from_reader(f).ok()
}

pub(crate) fn version(s: &str) -> Option<[u16; 4]> {
    let mut parts = [0; 4];
    for (i, p) in s.split('.').enumerate() {
        if p.len() > 1 && p.starts_with('0') || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *parts.get_mut(i)? = p.parse().ok()?;
    }
    (parts != [0; 4]).then_some(parts)
}

fn details(id: &str, manifest: &Value, root: &Path) -> Result<Info> {
    match manifest["manifest_version"].as_u64() {
        Some(3) => (),
        Some(2) => {
            return Err("This extension uses Manifest V2. Cellix needs a Manifest V3 version.");
        }
        _ => return Err(MANIFEST),
    }
    let release = manifest["version"].as_str().ok_or(MANIFEST)?;
    version(release).ok_or(MANIFEST)?;
    let raw = manifest["name"].as_str().ok_or(MANIFEST)?;
    let localized = raw
        .strip_prefix("__MSG_")
        .and_then(|k| k.strip_suffix("__"))
        .and_then(|k| {
            let locale = manifest["default_locale"].as_str()?;
            ["en", locale].into_iter().find_map(|lang| {
                if !lang.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                    return None;
                }
                let messages = json_file(&root.join("_locales").join(lang).join("messages.json"))?;
                messages
                    .as_object()?
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case(k))?
                    .1["message"]
                    .as_str()
                    .map(str::to_owned)
            })
        });
    let name = localized.unwrap_or_else(|| raw.to_owned());
    if name.trim().is_empty() || name.len() > 512 || name.contains(char::is_control) {
        return Err(MANIFEST);
    }
    fn strings(set: &mut BTreeSet<String>, value: Option<&Value>) -> Result<()> {
        if let Some(value) = value {
            for v in value.as_array().ok_or(MANIFEST)? {
                set.insert(v.as_str().ok_or(MANIFEST)?.to_owned());
            }
        }
        Ok(())
    }
    let mut permissions = BTreeSet::new();
    let mut optional = BTreeSet::new();
    for field in ["permissions", "host_permissions"] {
        strings(&mut permissions, manifest.get(field))?;
        strings(&mut optional, manifest.get(format!("optional_{field}")))?;
    }
    if let Some(scripts) = manifest.get("content_scripts") {
        for script in scripts.as_array().ok_or(MANIFEST)? {
            strings(&mut permissions, script.get("matches"))?;
        }
    }
    Ok(Info {
        id: id.to_owned(),
        name,
        version: release.to_owned(),
        permissions,
        optional,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_a_store_item_offers_install_and_manifest_v2_has_a_reason() {
        let id = "abcdefghijklmnopabcdefghijklmnop";
        let url = format!("https://chromewebstore.google.com/detail/small-extension/{id}");
        assert_eq!(item(&format!("{url}?hl=en#reviews")).as_deref(), Some(id));
        for link in [
            url.replace("https:", "http:"),
            url.replace(".com/", ".com.example.org/"),
            url.replace(".com/", ".com@example.org/"),
            url.replace("detail", "search"),
            format!("{url}/install"),
            url.replace(id, "not-an-extension"),
        ] {
            assert_eq!(item(&link), None)
        }
        let root = tempfile::tempdir().unwrap();
        let mut mv = json!({"name":"Example","manifest_version":2,"version":"2.10.1","permissions":["tabs"],"host_permissions":["https://example.org/*"],"optional_permissions":["storage"],"content_scripts":[{"matches":["<all_urls>"]}]});
        assert!(
            details(id, &mv, root.path())
                .unwrap_err()
                .contains("Manifest V2")
        );
        mv["manifest_version"] = json!(3);
        let info = details(id, &mv, root.path()).unwrap();
        for p in ["tabs", "https://example.org/*", "<all_urls>"] {
            assert!(info.permissions.contains(p))
        }
        assert!(info.optional.contains("storage"));
        assert!(version(&info.version) > version("2.9"));
        assert_eq!(version("1"), version("1.0.0.0"));
        for bad in ["-1", "3..1", "01.02", "65536", "1.2.3.4.5"] {
            assert_eq!(version(bad), None)
        }
    }

    #[test]
    fn extension_files_cannot_escape_the_review_folder() {
        use zip::{ZipWriter, write::SimpleFileOptions};
        let root = tempfile::tempdir().unwrap();
        let review = root.path().join("review");
        for name in [
            "../other",
            "/absolute",
            r"..\other",
            "sub/../../other",
            "script:stream",
        ] {
            let mut writer = ZipWriter::new(Cursor::new(vec![]));
            writer
                .start_file(name, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"test").unwrap();
            let bytes = writer.finish().unwrap().into_inner();
            assert!(unpack(&bytes, &review).is_err());
            assert!(!root.path().join("other").exists());
        }
    }
}
