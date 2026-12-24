//! Local CLI workspaces. Session markers name the project, never a launch command.
//! Discover off the UI thread, then wait for an explicit click before taking focus.
use super::*;
use std::sync::mpsc::{self, Receiver};

struct Session {
    path: String,
    runtime: Option<String>,
}

pub(super) struct Running {
    incoming: Receiver<Session>,
    sessions: Vec<Session>,
}

impl Running {
    pub(super) fn poll(&mut self) {
        self.sessions.extend(self.incoming.try_iter());
    }

    pub(super) fn forget_runtime(&mut self, id: Option<&str>) {
        if let Some(id) = id {
            self.sessions.retain(|s| s.runtime.as_deref() != Some(id));
        }
    }

    pub(super) fn find(&self, b: &Bookmark) -> Option<Option<String>> {
        self.sessions
            .iter()
            .find(|s| b.kind == Kind::Local && s.path == b.directory)
            .map(|s| s.runtime.clone())
    }
    pub(super) fn entries(&self, space: &str, library: &Library) -> Vec<Bookmark> {
        self.sessions
            .iter()
            .filter(|s| !library.hidden_local(&s.path))
            .map(|session| Bookmark {
                name: std::path::Path::new(&session.path)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&session.path)
                    .into(),
                directory: session.path.clone(),
                space: space.into(),
                ..Default::default()
            })
            .collect()
    }

    pub(super) fn start(ctx: &Context) -> Self {
        let (send, incoming) = mpsc::channel();
        if !cfg!(any(test, feature = "visual")) {
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                #[cfg(unix)]
                local::scan(|session| {
                    let _ = send.send(session);
                    ctx.request_repaint();
                });
                #[cfg(not(unix))]
                drop((send, ctx));
            });
        }
        Self {
            incoming,
            sessions: Vec::new(),
        }
    }
}

impl Desktop {
    pub(super) fn running_sessions(&mut self, ui: &mut Ui) -> bool {
        let running = &mut self.running;

        let mut picked = None;
        for session in &running.sessions {
            let matches = |b: &Bookmark| b.kind == Kind::Local && b.directory == session.path;
            if self.library.hidden_local(&session.path)
                || self.tabs.iter().any(|t| matches(&t.entry))
            {
                continue;
            }
            let name = std::path::Path::new(&session.path)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&session.path);
            let label = format!("Resume {name}  ·  Local CLI\n{}", session.path);
            let button = egui::Button::new(label).truncate().corner_radius(8.);
            let clicked = ui
                .add_sized([ui.available_width(), 52.], button)
                .on_hover_text(&session.path)
                .clicked();
            ui.add_space(10.);
            if clicked {
                let b = self
                    .library
                    .bookmarks
                    .iter()
                    .find(|b| matches(b))
                    .cloned()
                    .unwrap_or_else(|| Bookmark {
                        kind: Kind::Local,
                        name: name.into(),
                        directory: session.path.clone(),
                        space: self.space.clone(),
                        ..Default::default()
                    });
                picked = Some((b, session.runtime.clone()));
                break;
            }
        }
        if let Some((b, id)) = picked {
            self.open(b, id);
            return true;
        }
        false
    }
}

#[cfg(unix)]
mod local {
    use super::*;
    use std::fs;
    use std::hash::{DefaultHasher, Hash, Hasher};
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    use std::os::unix::net::UnixStream;
    use std::path::Path;
    use std::time::Duration;

    pub(super) fn scan(found: impl FnMut(Session)) {
        let cache = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
            .unwrap_or_else(std::env::temp_dir)
            .join("cellix/sessions");
        let Ok(meta) = cache.symlink_metadata() else {
            return;
        };
        if !meta.is_dir() {
            return;
        }
        let sockets = std::env::temp_dir().join(format!("cellix-{}", meta.uid()));
        discover(&cache, &sockets, meta.uid(), found);
    }

    // Same keys as hold::folder_of and cellix_agent::socket_path in the CLI.
    fn folder(project: &Path) -> String {
        let mut hash = DefaultHasher::new();
        project.hash(&mut hash);
        format!("{:016x}", hash.finish())
    }

    fn route(project: &str) -> String {
        let hash = project.bytes().fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
        });
        format!("{hash:016x}.sock")
    }

    /// Whether the sockets' folder is a real one of `uid`'s own that nobody else can write to, as
    /// the CLI asks (`cellix_agent::connect`). It's in the shared temporary folder, where another account could have
    /// made it first and answered for a workspace (0.40.1).
    fn sockets_are_private(sockets: &Path, uid: u32) -> bool {
        sockets
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir() && m.uid() == uid && m.mode() & 0o022 == 0)
    }

    fn discover(cache: &Path, sockets: &Path, uid: u32, mut found: impl FnMut(Session)) {
        let private = sockets_are_private(sockets, uid);
        for entry in fs::read_dir(cache).into_iter().flatten().flatten() {
            if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let dir = entry.path();
            let marker = dir.join("project");
            if !marker
                .symlink_metadata()
                .is_ok_and(|m| m.is_file() && m.len() <= 16384)
            {
                continue;
            }
            let Ok(path) = fs::read_to_string(marker) else {
                continue;
            };
            let project = Path::new(&path);
            if !project.is_absolute()
                || path.chars().any(char::is_control)
                || dir != cache.join(folder(project))
                || !project.is_dir()
                || !project.canonicalize().is_ok_and(|p| p == project)
            {
                continue;
            }
            let socket = sockets.join(route(&path));
            if let Some(stream) = private.then(|| UnixStream::connect(&socket).ok()).flatten() {
                if let Some(runtime) = broker(stream) {
                    found(Session { path, runtime });
                }
            } else if fs::read_dir(dir).into_iter().flatten().flatten().any(|e| {
                let p = e.path();
                p.extension().is_some_and(|s| s == "sock")
                    && e.file_type().is_ok_and(|t| t.is_socket())
                    && p.with_extension("json").is_file()
                    && UnixStream::connect(p).is_ok()
            }) {
                // A session host may outlive its broker. Opening the folder explicitly
                // lets the CLI rejoin those held terminals through a new broker.
                found(Session {
                    path,
                    runtime: None,
                });
            }
        }
    }

    // A passive window never becomes frontmost or writes to a session. Only older
    // brokers omit the token. Never downgrade a malformed token to a fresh launch.
    fn broker(mut stream: UnixStream) -> Option<Option<String>> {
        #[derive(serde::Deserialize)]
        struct Welcome {
            protocol: u32,
            attached: bool,
            #[serde(default)]
            runtime: String,
        }
        let timeout = Some(Duration::from_millis(250));
        stream.set_read_timeout(timeout).ok()?;
        stream.set_write_timeout(timeout).ok()?;
        writeln!(
            stream,
            "attach {{\"protocol\":1,\"version\":\"{}\",\"passive\":true}}",
            env!("CARGO_PKG_VERSION")
        )
        .ok()?;
        let mut line = String::new();
        BufReader::new(stream.take(4096))
            .read_line(&mut line)
            .ok()?;
        let w: Welcome = serde_json::from_str(&line).ok()?;
        if !w.attached || w.protocol != 1 {
            return None;
        }
        if w.runtime.is_empty() {
            return Some(None);
        }
        (w.runtime.len() == 32
            && w.runtime.bytes().all(|c| c.is_ascii_hexdigit())
            && w.runtime.bytes().any(|c| c != b'0'))
        .then_some(Some(w.runtime))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::os::unix::net::UnixListener;

        #[test]
        fn discovery_accepts_only_legacy_or_valid_identities() {
            for (runtime, expected) in [
                (None, Some(None)),
                (Some("short"), None),
                (Some("00000000000000000000000000000000"), None),
            ] {
                let (client, mut server) = UnixStream::pair().unwrap();
                let mut reply = serde_json::json!({"protocol":1,"attached":true});
                if let Some(token) = runtime {
                    reply["runtime"] = token.into();
                }
                writeln!(server, "{reply}").unwrap();
                assert_eq!(broker(client), expected);
            }
        }

        #[test]
        fn discovery_preserves_full_paths_and_probes_passively() {
            use std::os::unix::fs::PermissionsExt;
            let temp = tempfile::tempdir().unwrap();
            // Closed, as the CLI makes the sockets' folder: a temporary one is as open as the
            // umask leaves it, and one others can write to is never asked (0.40.1).
            fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o700)).unwrap();
            let cache = temp.path().join("cache");
            let project = temp
                .path()
                .canonicalize()
                .unwrap()
                .join("project with spaces");
            fs::create_dir(&project).unwrap();
            let path = project.to_str().unwrap();
            let dir = cache.join(folder(&project));
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("project"), path).unwrap();
            fs::write(dir.join("open"), "").unwrap();
            let me = temp.path().symlink_metadata().unwrap().uid();
            discover(&cache, temp.path(), me, |_| panic!("stale marker"));
            let listener = UnixListener::bind(temp.path().join(route(path))).unwrap();
            listener.set_nonblocking(true).unwrap();
            let server = std::thread::spawn(move || {
                // Never waited on for good: a look that never came hung the run.
                let until = std::time::Instant::now() + Duration::from_secs(10);
                let mut client = loop {
                    match listener.accept() {
                        Ok((client, _)) => break client,
                        Err(e) if std::time::Instant::now() > until => panic!("never asked: {e}"),
                        Err(_) => std::thread::sleep(Duration::from_millis(5)),
                    }
                };
                client.set_nonblocking(false).unwrap();
                client
                    .set_read_timeout(Some(Duration::from_secs(10)))
                    .unwrap();
                let mut line = String::new();
                BufReader::new(&client).read_line(&mut line).unwrap();
                let request: serde_json::Value =
                    serde_json::from_str(line.strip_prefix("attach ").unwrap()).unwrap();
                assert_eq!(request["passive"], true);
                writeln!(
                    client,
                    "{}",
                    serde_json::json!({"protocol":1,"attached":true,"runtime":"a".repeat(32)})
                )
                .unwrap();
            });
            let mut rows = vec![];
            discover(&cache, temp.path(), me, |s| rows.push(s));
            server.join().unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].path, path);
            assert_eq!(rows[0].runtime, Some("a".repeat(32)));
        }

        /// A sockets' folder another account made first, or one others can write to, is never
        /// asked who answers for a workspace (0.40.1).
        #[test]
        fn a_sockets_folder_not_the_persons_own_and_closed_is_never_asked() {
            use std::os::unix::fs::PermissionsExt;
            let temp = tempfile::tempdir().unwrap();
            let cache = temp.path().join("cache");
            let sockets = temp.path().join("sockets");
            fs::create_dir(&sockets).unwrap();
            fs::set_permissions(&sockets, fs::Permissions::from_mode(0o700)).unwrap();
            let project = temp.path().canonicalize().unwrap().join("project");
            fs::create_dir(&project).unwrap();
            let path = project.to_str().unwrap();
            let dir = cache.join(folder(&project));
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("project"), path).unwrap();
            let listener = UnixListener::bind(sockets.join(route(path))).unwrap();
            listener.set_nonblocking(true).unwrap();
            let me = sockets.symlink_metadata().unwrap().uid();
            // Another account's, as the one standing in for it sees it.
            discover(&cache, &sockets, me + 1, |_| {
                panic!("another's folder asked")
            });
            // The person's own, but others could have put a socket there.
            fs::set_permissions(&sockets, fs::Permissions::from_mode(0o777)).unwrap();
            discover(&cache, &sockets, me, |_| panic!("an open folder asked"));
            assert!(listener.accept().is_err(), "asked");
            // Closed, or only readable by others, it's asked, so it was the folder that kept it
            // from being.
            for mode in [0o700, 0o755] {
                fs::set_permissions(&sockets, fs::Permissions::from_mode(mode)).unwrap();
                discover(&cache, &sockets, me, |_| panic!("nothing answered"));
                assert!(listener.accept().is_ok(), "never asked at {mode:o}");
            }
        }
    }
}

#[test]
fn removing_a_workspace_hides_late_discovery_without_losing_reattachment() {
    let entry = Bookmark {
        directory: "/projects/Orchard".into(),
        ..Default::default()
    };
    let mut library = Library::default();
    library.remember(entry.clone(), None).unwrap();
    library.forget(&entry);
    let mut running = Running::start(&Context::default());
    running.sessions.push(Session {
        path: entry.directory.clone(),
        runtime: Some("session".into()),
    });
    assert!(running.entries("Personal", &library).is_empty());
    assert_eq!(running.find(&entry), Some(Some("session".into())));
    library.remember(entry, None).unwrap();
    assert_eq!(running.entries("Personal", &library).len(), 1);
}
