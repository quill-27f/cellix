//! Pre-0.39 used one named WebKit data store per SSH destination.
//! Development builds briefly used Chromium subfolders with the same
//! identifiers. Never enumerate other apps or delete a default profile.
use sha2::{Digest, Sha256};
use std::fs;
use std::io;
use std::path::Path;

fn old_id(name: &str) -> bool {
    name.len() == 36
        && name.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            14 => b == b'4',
            19 => b == b'8',
            _ => b.is_ascii_hexdigit(),
        })
}

fn remove_old(base: &Path, matches: impl Fn(&str) -> bool) -> io::Result<()> {
    let dir = match fs::read_dir(base) {
        Ok(d) => d,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for item in dir {
        let item = item?;
        if item.file_name().to_str().is_some_and(&matches) {
            if item.file_type()?.is_dir() {
                fs::remove_dir_all(item.path())?;
            } else {
                fs::remove_file(item.path())?;
            }
        }
    }
    Ok(())
}

fn cleanup(data: &Path, config: &Path) -> io::Result<()> {
    remove_old(&data.join("Chromium"), |s| {
        old_id(s) || s == "chromium.log" || s.starts_with("chromium.log.")
    })?;
    let local = format!("{:x}", Sha256::digest([]));
    remove_old(&config.join("browser-approval"), |s| {
        s != local && s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
    })
}

#[cfg(not(any(test, feature = "visual")))]
pub(crate) fn migrate() {
    use std::ffi::{CString, c_char};
    use std::os::unix::ffi::OsStrExt;
    unsafe extern "C" {
        fn cellix_forget_webkit_profiles(marker: *const c_char);
    }
    let Some(paths) = directories::ProjectDirs::from("dev", "Cellix", "Cellix Desktop") else {
        return;
    };
    let marker = paths.data_dir().join("remote-browser-migrated");
    if marker.is_file() {
        return;
    }
    if fs::create_dir_all(paths.data_dir())
        .and_then(|_| cleanup(paths.data_dir(), paths.config_dir()))
        .is_err()
    {
        eprintln!("Could not finish removing old remote browsing data. Will retry at next launch.");
        return;
    }
    if let Ok(path) = CString::new(marker.as_os_str().as_bytes()) {
        // SAFETY: called once on the main thread. The function copies the
        // path and installs the marker only after WebKit reports success.
        unsafe { cellix_forget_webkit_profiles(path.as_ptr()) };
    }
}

#[cfg(test)]
pub(crate) fn check_cleanup() {
    let home = tempfile::tempdir().unwrap();
    let data = home.path().join("data");
    let config = home.path().join("config");
    let cef = data.join("Chromium");
    let grants = config.join("browser-approval");
    let old = "a5413cc1-b678-4872-89bc-e023ae200114";
    let local = grants.join(format!("{:x}", Sha256::digest([])));
    let remote = grants.join(format!("{:x}", Sha256::digest(old)));
    for dir in [
        cef.join(old),
        cef.join("Default"),
        remote.clone(),
        local.clone(),
    ] {
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("private"), b"fixture").unwrap();
    }
    fs::write(cef.join("chromium.log"), b"private.example").unwrap();
    std::os::unix::fs::symlink(&local, cef.join("45413cc1-b678-4872-89bc-e023ae200114")).unwrap();
    for _ in 0..2 {
        cleanup(&data, &config).unwrap();
        assert!(!cef.join(old).exists());
        assert!(!remote.exists());
        assert!(!cef.join("chromium.log").exists());
        assert!(local.join("private").exists());
        assert!(cef.join("Default/private").exists());
    }
}
