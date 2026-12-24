//! Browser permissions are read on every command so a reset in another
//! window takes effect immediately. The profile directory belongs to the
//! client. Never create an approval marker in a project an agent can edit.
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use url::{Host, Url};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Project,
    Profile,
}

pub struct SiteGrant {
    profile: Option<PathBuf>,
    project: Option<PathBuf>,
}

fn loopback(site: &str) -> bool {
    let Ok(url) = Url::parse(site) else {
        return false;
    };
    match url.host() {
        Some(Host::Domain(host)) => host.trim_end_matches('.') == "localhost",
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => {
            ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|v| v.is_loopback())
        }
        None => false,
    }
}

impl SiteGrant {
    /// Use the original origin approved by the person. A forwarded address
    /// on the local computer can serve a different project after reconnect.
    pub fn new(base: Option<&Path>, folder: &Path, origin: &str) -> Self {
        let empty = Self {
            profile: None,
            project: None,
        };
        let Some(base) = base else { return empty };
        if cellix_wire::browser::site(origin).as_deref() != Ok(origin) {
            return empty;
        }
        let name = format!("{:x}", Sha256::digest(origin.as_bytes()));
        let project = (folder.is_absolute() && loopback(origin)).then(|| {
            let key = Sha256::digest(folder.as_os_str().as_encoded_bytes());
            base.join("projects").join(format!("{key:x}")).join(&name)
        });
        Self {
            profile: Some(base.join(name)),
            project,
        }
    }

    pub fn project_available(&self) -> bool {
        self.project.is_some()
    }

    pub fn allowed(&self) -> bool {
        self.profile
            .iter()
            .chain(&self.project)
            .any(|p| p.is_file())
    }

    /// An opaque key relative to the supplied base. An empty base lets
    /// the remote browser keep the same scope rules entirely in memory.
    pub fn key(&self, scope: Scope) -> Option<&Path> {
        match scope {
            Scope::Project => self.project.as_deref(),
            Scope::Profile => self.profile.as_deref(),
        }
    }

    pub fn save(&self, scope: Scope) -> Result<(), String> {
        let path = self
            .key(scope)
            .ok_or("Cannot store browser permissions here")?;
        let parent = path.parent().ok_or("Missing permissions folder")?;
        // Which sites the person approved is theirs alone (0.40.1).
        crate::private::make(parent).map_err(|e| e.to_string())?;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        match options.open(path) {
            Ok(_) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && path.is_file() => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_browser_grants_cover_only_the_chosen_dev_origin_folder_and_machine() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path();
        let get = |machine: &str, folder: &str, site| {
            SiteGrant::new(Some(&base.join(machine)), &base.join(folder), site)
        };
        for site in [
            "http://localhost:3000",
            "http://127.0.0.1:3000",
            "https://[::1]:3000",
        ] {
            let grant = get("dev", "one", site);
            assert!(grant.project_available());
            assert!(!grant.allowed());
            grant.save(Scope::Project).unwrap();
            assert!(get("dev", "one", site).allowed());
            assert!(!get("dev", "two", site).allowed());
            assert!(!get("local", "one", site).allowed());
            assert!(!get("dev", "one", "http://localhost:3001").allowed());
        }
        for site in [
            "https://example.com",
            "http://localhost.example",
            "http://127.0.0.1.example:3000",
            "file:///tmp",
        ] {
            let grant = get("dev", "one", site);
            assert!(!grant.project_available());
            assert!(grant.save(Scope::Project).is_err());
            assert!(!grant.allowed());
        }
        assert!(!SiteGrant::new(Some(base), Path::new(""), "http://localhost").project_available());
        assert!(!base.join("one").exists());
    }

    /// Which sites the person approved is theirs alone to read, under the usual umask (0.40.1).
    #[test]
    #[cfg(unix)]
    fn a_browser_grant_is_readable_by_the_person_alone() {
        use std::os::unix::fs::PermissionsExt;
        // SAFETY: umask only sets this process's mask.
        unsafe { libc::umask(0o022) };
        let root = tempfile::tempdir().unwrap();
        let base = root.path().join("browser-sites");
        let grant = SiteGrant::new(Some(&base), Path::new("/work"), "http://localhost:3000");
        grant.save(Scope::Project).unwrap();
        grant.save(Scope::Project).unwrap();
        assert!(grant.allowed());
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let kept = grant.key(Scope::Project).unwrap();
        assert_eq!(mode(kept), 0o600);
        for folder in kept
            .ancestors()
            .skip(1)
            .take_while(|at| at.starts_with(&base))
        {
            assert_eq!(mode(folder), 0o700, "{}", folder.display());
        }
    }
}
