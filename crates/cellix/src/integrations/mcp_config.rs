//! Change one explicitly selected stdio entry in a local client's JSON configuration.
use serde::Deserialize;
use serde::de::{Error, MapAccess, Visitor};
use serde_json::{Value, value::RawValue};
use std::collections::BTreeMap;
use std::fmt;
#[cfg(unix)]
use std::fs::File;
use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::path::Path;

const LIMIT: usize = 2 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Install,
    Disconnect,
    Check,
}

// Preserve each unedited value, including unfamiliar settings and numeric precision.
// Duplicate names would make ownership ambiguous, so retain the original file.
#[derive(Default)]
struct Members(BTreeMap<String, Box<RawValue>>);

impl<'de> Deserialize<'de> for Members {
    fn deserialize<D: serde::Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct Object;
        impl<'de> Visitor<'de> for Object {
            type Value = Members;
            fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                out.write_str("a configuration object with unique names")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut entries: A) -> Result<Members, A::Error> {
                let mut members = Members::default();
                while let Some((key, value)) = entries.next_entry()? {
                    if members.0.insert(key, value).is_some() {
                        return Err(A::Error::custom("repeated configuration name"));
                    }
                }
                Ok(members)
            }
        }
        input.deserialize_map(Object)
    }
}

fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000);
    }
    let file = match options.open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let meta = file.metadata()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: geteuid reads the effective user ID and has no preconditions.
        if meta.nlink() != 1 || meta.mode() & 0o022 != 0 || meta.uid() != unsafe { libc::geteuid() }
        {
            return Err(io::Error::other(
                "Choose a configuration writable only by its owner.",
            ));
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(io::Error::other("Choose a regular client configuration."));
        }
    }
    if !meta.is_file() || meta.len() > LIMIT as u64 {
        return Err(io::Error::other(
            "Expected a client configuration under 2 MiB.",
        ));
    }
    let mut bytes = Vec::new();
    file.take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > LIMIT {
        return Err(io::Error::other("Client configuration exceeds 2 MiB."));
    }
    Ok(Some(bytes))
}

pub fn valid_workspace_id(value: &str) -> bool {
    let Some((device, inode)) = value.split_once('.') else {
        return false;
    };
    [device, inode].iter().all(|s| {
        !s.is_empty()
            && s.len() <= 16
            && s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

fn matches_entry(raw: &RawValue, expected: &Value, disconnect: bool) -> io::Result<bool> {
    let entry: Members = serde_json::from_str(raw.get())?;
    let Some(wanted) = expected.as_object() else {
        return Ok(false);
    };
    if entry.0.len() != wanted.len() {
        return Ok(false);
    }
    for (name, value) in entry.0 {
        let mut stored: Value = serde_json::from_str(value.get())?;
        if disconnect
            && name == "args"
            && let Some(args) = stored.as_array_mut()
            && matches!(args.as_slice(), [.., flag, id] if flag=="--workspace-id" && id.as_str().is_some_and(valid_workspace_id))
        {
            args.truncate(args.len() - 2);
        }
        if wanted.get(&name) != Some(&stored) {
            return Ok(false);
        }
    }
    Ok(true)
}

pub fn manage(
    path: &Path,
    name: &str,
    expected: &Value,
    action: Action,
) -> io::Result<&'static str> {
    if path.extension().and_then(|e| e.to_str()) != Some("json") {
        return Err(io::Error::other(
            "Select the client's JSON configuration file.",
        ));
    }
    let folder = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()?;
    let path = folder.join(path.file_name().unwrap());
    super::with_settings_lock(&path, || {
        let before = read(&path)?;
        let mut config: Members = match &before {
            Some(bytes) => serde_json::from_slice(bytes)?,
            None => Members::default(),
        };
        let mut servers: Members = match config.0.get("mcpServers") {
            Some(servers) => serde_json::from_str(servers.get())?,
            None => Members::default(),
        };
        let existing = servers.0.get(name);
        if let Some(entry) = existing
            && !matches_entry(entry, expected, action == Action::Disconnect)?
        {
            return Err(io::Error::other(
                "This name already has a different configuration. Choose another name or inspect the client settings.",
            ));
        }
        match (action, existing.is_some()) {
            (Action::Check, false) => {
                return Err(io::Error::other("The requested project entry is absent."));
            }
            (Action::Check | Action::Install, true) => return Ok("The project entry matches."),
            (Action::Disconnect, false) => return Ok("The project entry is already absent."),
            (Action::Disconnect, true) => {
                servers.0.remove(name);
            }
            (Action::Install, false) => {
                servers.0.insert(
                    name.to_owned(),
                    RawValue::from_string(serde_json::to_string_pretty(expected)?)?,
                );
            }
        }
        config.0.insert(
            "mcpServers".into(),
            RawValue::from_string(serde_json::to_string_pretty(&servers.0)?)?,
        );
        let mut bytes = serde_json::to_vec_pretty(&config.0)?;
        bytes.push(b'\n');
        if bytes.len() > LIMIT {
            return Err(io::Error::other("Updated configuration exceeds 2 MiB."));
        }
        let mut next = tempfile::NamedTempFile::new_in(&folder)?;
        next.write_all(&bytes)?;
        next.as_file().sync_all()?;
        if read(&path)? != before {
            return Err(io::Error::other(
                "Client settings changed during setup. Retry with the updated file.",
            ));
        }
        if before.is_none() {
            next.persist_noclobber(&path).map_err(|e| e.error)?;
        } else {
            next.persist(&path).map_err(|e| e.error)?;
        }
        #[cfg(unix)]
        File::open(folder)?.sync_all()?;
        Ok(if action == Action::Install {
            "Installed the project entry. Reload the client to connect."
        } else {
            "Removed the project entry. Reload the client to disconnect."
        })
    })
}
