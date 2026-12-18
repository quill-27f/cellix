//! The workspace SSH process owns its forwards. A control command can only
//! talk to that socket, never start another login or prompt for a password.
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};
use tempfile::TempDir;
use url::{Host, Url};

#[derive(Default)]
pub(super) struct Tunnel {
    private: Option<TempDir>,
    routes: Vec<Route>,
    spare: Vec<Reservation>,
    pending: Option<Pending>,
}

struct Pending {
    port: u16,
    result: Receiver<Result<Route, String>>,
    cancelled: bool,
}

#[derive(PartialEq, Debug, Clone)]
struct Destination {
    host: String,
    port: u16,
}

impl Destination {
    fn local(url: &Url) -> Option<Self> {
        match url.host()? {
            Host::Ipv4(ip) if ip.is_loopback() => {}
            Host::Ipv6(ip)
                if ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|v| v.is_loopback()) => {}
            Host::Domain(d) if d.trim_end_matches('.') == "localhost" => {}
            _ => return None,
        }
        Some(Self {
            host: url.host_str()?.into(),
            port: url.port_or_known_default()?,
        })
    }
}

// A document can start XHR or WebSocket synchronously. Reserve listeners
// for the page before any script can request another origin.
// A service on this computer cannot occupy a reserved loopback address.
const MAX_ROUTES: usize = 16;
struct Reservation {
    port: u16,
    _v4: socket2::Socket,
    _v6: socket2::Socket,
}

impl Reservation {
    fn bind(port: u16) -> std::io::Result<Self> {
        use socket2::{Domain, Socket, Type};
        // Bind without listening. Unused ports do not accept connections.
        let v4 = Socket::new(Domain::IPV4, Type::STREAM, None)?;
        v4.bind(&std::net::SocketAddr::from(([127, 0, 0, 1], port)).into())?;
        let port = v4.local_addr()?.as_socket().expect("IPv4").port();
        let v6 = Socket::new(Domain::IPV6, Type::STREAM, None)?;
        let localhost = std::net::Ipv6Addr::LOCALHOST;
        v6.bind(&std::net::SocketAddr::from((localhost, port)).into())?;
        Ok(Self {
            port,
            _v4: v4,
            _v6: v6,
        })
    }
}

/// A worker can try a raw socket without calling the window's port bridge.
/// Reject those requests immediately. A bound socket without a listener
/// made Chromium retry for almost eight seconds on macOS.
pub(super) fn blocked_port() -> Option<u16> {
    use std::io::Write;
    static BLOCKED: std::sync::OnceLock<Option<u16>> = std::sync::OnceLock::new();
    *BLOCKED.get_or_init(|| {
        let deny =
            std::net::TcpListener::bind(std::net::SocketAddr::from(([127, 0, 0, 1], 0))).ok()?;
        let port = deny.local_addr().ok()?.port();
        std::thread::Builder::new()
            .name("cellix-preview-deny".into())
            .spawn(move || {
                for mut client in deny.incoming().flatten() {
                    let _ = client.write_all(
                        b"HTTP/1.1 403 Forbidden\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
                    );
                }
            })
            .ok()?;
        Some(port)
    })
}

#[derive(Clone)]
struct Route {
    socket: PathBuf,
    target: Destination,
    port: u16,
}

impl Route {
    fn control(&self, op: &str) -> Result<(), String> {
        let forward = format!(
            "localhost:{}:{}:{}",
            self.port, self.target.host, self.target.port
        );
        let mut command = Command::new("/usr/bin/ssh");
        command
            .args(["-F", "/dev/null", "-S"])
            .arg(&self.socket)
            .args(["-O", op, "-L", &forward, "localhost"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut child = command
            .spawn()
            .map_err(|e| format!("Could not ask SSH to forward the port. {e}"))?;
        let limit = Instant::now() + Duration::from_secs(5);
        loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(_)) => {
                    return Err(format!(
                        "SSH could not forward port {}. Check the connection and port forwarding permissions.",
                        self.target.port
                    ));
                }
                Ok(None) if Instant::now() < limit => std::thread::sleep(Duration::from_millis(20)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(
                        "SSH did not answer in five seconds. Try opening the address again.".into(),
                    );
                }
            }
        }
    }

    fn forward(
        socket: PathBuf,
        target: Destination,
        reservation: Reservation,
    ) -> Result<Self, String> {
        let port = reservation.port;
        let route = Self {
            socket,
            target,
            port,
        };
        drop(reservation);
        route.control("forward")?;
        Ok(route)
    }

    fn cancel(self) {
        let _ = self.control("cancel");
    }

    fn listener(&self) -> &'static str {
        match self.target.host.as_str() {
            "localhost" | "localhost." => "localhost",
            "[::1]" => "[::1]",
            _ => "127.0.0.1",
        }
    }

    fn accepts(&self, url: &Url) -> bool {
        url.port_or_known_default() == Some(self.port)
            && (url.host_str() == Some(self.listener())
                || (self.listener() == "localhost" && url.host_str() == Some("127.0.0.1")))
    }

    fn address(&self, mut url: Url) -> String {
        // Keep the hostname for TLS. A localhost development certificate
        // normally does not cover 127.0.0.1. Chromium still verifies it.
        let host = if url.scheme() == "https" || self.listener() == "[::1]" {
            self.listener()
        } else {
            "127.0.0.1"
        };
        url.set_host(Some(host)).expect("loopback");
        url.set_port(Some(self.port)).expect("web URL");
        url.into()
    }
}

impl Tunnel {
    pub fn attach(command: &mut Command) -> Self {
        // A short, mode 0700 directory keeps the socket private and below
        // Darwin's sockaddr_un length even for a long home directory.
        let Ok(dir) = tempfile::Builder::new()
            .prefix("cx-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in("/tmp")
        else {
            return Self::default();
        };
        let mut ssh = Command::new(command.get_program());
        ssh.args(["-o", "ControlMaster=yes", "-o", "ControlPersist=no", "-S"])
            .arg(dir.path().join("master"))
            .args(command.get_args());
        for (key, value) in command.get_envs() {
            if let Some(value) = value {
                ssh.env(key, value);
            } else {
                ssh.env_remove(key);
            }
        }
        if let Some(cwd) = command.get_current_dir() {
            ssh.current_dir(cwd);
        }
        *command = ssh;
        Self {
            private: Some(dir),
            ..Default::default()
        }
    }

    pub fn cancel(&mut self) {
        // Other tabs still hold the list of reserved addresses. Don't
        // leave a hole in it if this tab goes away during a forward.
        if let Some(pending) = &mut self.pending {
            pending.cancelled = true;
        }
    }

    pub fn close(&mut self) {
        if let Some(pending) = self.pending.take() {
            std::thread::spawn(move || {
                if let Ok(Ok(route)) = pending.result.recv() {
                    route.cancel();
                }
            });
        }
        self.spare.clear();
        let routes = std::mem::take(&mut self.routes);
        if !routes.is_empty() {
            std::thread::spawn(move || {
                for route in routes {
                    route.cancel();
                }
            });
        }
    }

    /// Established routes as (remote port, local port).
    #[allow(dead_code)] // Used by the Ports list (#110); drop with it.
    pub fn forwards(&self) -> Vec<(u16, u16)> {
        self.routes
            .iter()
            .map(|r| (r.target.port, r.port))
            .collect()
    }

    /// Cancel every established route to this remote port, off the UI thread.
    /// Returns whether one was removed.
    #[allow(dead_code)] // Used by the Ports list (#110); drop with it.
    pub fn stop(&mut self, remote_port: u16) -> bool {
        let (stopped, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.routes)
            .into_iter()
            .partition(|r| r.target.port == remote_port);
        self.routes = kept;
        let found = !stopped.is_empty();
        if found {
            std::thread::spawn(move || {
                for route in stopped {
                    route.cancel();
                }
            });
        }
        found
    }

    pub fn ports(&self) -> String {
        let mut listeners = self
            .routes
            .iter()
            .map(|r| r.port)
            .chain(self.spare.iter().map(|r| r.port))
            .chain(self.pending.iter().map(|p| p.port))
            .collect::<Vec<_>>();
        listeners.sort_unstable();
        listeners
            .into_iter()
            .flat_map(|port| {
                ["localhost", "127.0.0.1", "[::1]"].map(|host| format!("{host}:{port}"))
            })
            .collect::<Vec<_>>()
            .join(",")
    }

    pub fn original(&self, address: &str) -> String {
        Self::resolve(&self.routes, address)
    }

    // A closing page can outlive the SSH forwards. Remember only the
    // address mapping. Never re-open a port to finish saving.
    pub(super) fn origin_map(&self) -> impl Fn(&str) -> String + use<> {
        let routes = self.routes.clone();
        move |address| Self::resolve(&routes, address)
    }

    fn resolve(routes: &[Route], address: &str) -> String {
        if let Ok(mut url) = Url::parse(address)
            && let Some(route) = routes.iter().find(|r| r.accepts(&url))
        {
            let _ = url.set_host(Some(&route.target.host));
            let _ = url.set_port(Some(route.target.port));
            return url.into();
        }
        address.into()
    }

    /// Only a document already loaded through this SSH connection may
    /// ask for another loopback origin. No path, headers or body enter SSH
    /// control commands. Chromium still makes the request and enforces CORS.
    pub fn resource(&mut self, source: &str, origin: &str) -> Result<Option<String>, String> {
        let from = Url::parse(source).map_err(|_| "No source for the request.")?;
        let url = Url::parse(origin).map_err(|_| "Invalid preview address.")?;
        if !self.routes.iter().any(|r| r.accepts(&from))
            || !matches!(from.scheme(), "http" | "https")
            || !matches!(url.scheme(), "http" | "https")
            || url.origin().ascii_serialization() != origin
            || url.port() == Some(0)
            || Destination::local(&url).is_none()
        {
            return Err("Only a forwarded preview can request a loopback port.".into());
        }
        self.poll(origin)
    }

    /// Called while an address is pending. Chromium never sees a remote
    /// loopback address until the matching listener has been confirmed.
    pub fn poll(&mut self, address: &str) -> Result<Option<String>, String> {
        let url = Url::parse(address).map_err(|_| "Check the address.")?;
        let Some(target) = Destination::local(&url) else {
            return Ok(Some(address.into()));
        };
        if let Some(pending) = &self.pending {
            let result = match pending.result.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return Ok(None),
                Err(_) => Err("SSH stopped before it could forward the port.".into()),
            };
            let port = pending.port;
            let cancelled = pending.cancelled;
            self.pending = None;
            match result {
                // A forward belongs to the workspace even if the initiating
                // tab went away. A later request reuses the established port.
                Ok(route) => self.routes.push(route),
                Err(error) => {
                    if let Ok(guard) = Reservation::bind(port) {
                        self.spare.push(guard);
                    }
                    if !cancelled {
                        return Err(error);
                    }
                }
            }
        }
        if let Some(route) = self.routes.iter().find(|r| r.target == target) {
            return Ok(Some(route.address(url)));
        }
        if self.routes.len() >= MAX_ROUTES {
            return Err("Close and reopen the browser to release its 16 forwarded ports.".into());
        }
        let socket = self
            .private
            .as_ref()
            .map(TempDir::path)
            .map(|p| p.join("master"))
            .filter(|p| p.exists())
            .ok_or("The SSH connection cannot forward ports. Reconnect this workspace.")?;
        if self.routes.is_empty() && self.spare.is_empty() {
            self.spare = (0..MAX_ROUTES)
                .filter_map(|_| Reservation::bind(0).ok())
                .collect();
        }
        let reservation = self
            .spare
            .pop()
            .ok_or("Could not reserve a local preview port.")?;
        let (send, receive) = mpsc::channel();
        self.pending = Some(Pending {
            port: reservation.port,
            result: receive,
            cancelled: false,
        });
        std::thread::spawn(move || {
            if let Err(mpsc::SendError(Ok(route))) =
                send.send(Route::forward(socket, target, reservation))
            {
                route.cancel();
            }
        });
        Ok(None)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    #[test]
    fn only_the_forwarded_origin_is_mapped_back_for_comments() {
        let mut ssh = Command::new("ssh");
        let mut tunnel = Tunnel::attach(&mut ssh);
        let private = tunnel.private.as_ref().unwrap().path();
        assert_eq!(
            private.metadata().unwrap().permissions().mode() & 0o777,
            0o700
        );
        let url = "http://localhost:5173/harvest?year=2026#today";
        tunnel.routes.push(Route {
            socket: private.join("master"),
            target: Destination::local(&Url::parse(url).unwrap()).unwrap(),
            port: 55001,
        });
        let mapped = tunnel.poll(url).unwrap().unwrap();
        assert_eq!(mapped, "http://127.0.0.1:55001/harvest?year=2026#today");
        assert_eq!(tunnel.original(&mapped), url);
        for other in ["http://127.0.0.1:55002/", "https://example.test:55001/"] {
            assert_eq!(tunnel.original(other), other);
        }
    }

    #[test]
    fn forwards_list_established_routes_and_stop_removes_one() {
        let mut tunnel = Tunnel::default();
        for (origin, port) in [
            ("http://127.0.0.1:8080", 55301),
            ("http://localhost:3000", 55302),
        ] {
            tunnel.routes.push(Route {
                socket: PathBuf::new(),
                target: Destination::local(&Url::parse(origin).unwrap()).unwrap(),
                port,
            });
        }
        assert_eq!(tunnel.forwards(), vec![(8080, 55301), (3000, 55302)]);
        assert!(!tunnel.stop(9999));
        assert!(tunnel.stop(8080));
        assert_eq!(tunnel.forwards(), vec![(3000, 55302)]);
        assert!(!tunnel.ports().contains("55301"));
    }

    #[test]
    fn a_reserved_address_is_exclusive_until_the_last_tab_closes() {
        let reservation = Reservation::bind(0).unwrap();
        let port = reservation.port;
        let mut tunnel = Tunnel::default();
        tunnel.spare.push(reservation);
        assert!(Reservation::bind(port).is_err());
        assert!(
            tunnel
                .resource(&format!("http://127.0.0.1:{port}"), "http://localhost:3000")
                .is_err()
        );
        assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
        tunnel.close();
        assert!(Reservation::bind(port).is_ok());
    }

    pub(crate) fn check_preview_origins() {
        let mut tunnel = Tunnel::default();
        for (origin, port) in [
            ("http://127.0.0.1:8080", 55301),
            ("https://localhost:3443", 55302),
        ] {
            tunnel.routes.push(Route {
                socket: PathBuf::new(),
                target: Destination::local(&Url::parse(origin).unwrap()).unwrap(),
                port,
            });
        }
        let source = "http://127.0.0.1:55301/app";
        let api = "https://localhost:3443";
        let tls = tunnel.resource(source, api).unwrap().unwrap();
        assert_eq!(tls, "https://localhost:55302/");
        assert_eq!(
            tunnel.original(&format!("{tls}query?q=1")),
            "https://localhost:3443/query?q=1"
        );
        assert_eq!(
            tunnel
                .resource(&tls, "http://127.0.0.1:8080")
                .unwrap()
                .unwrap(),
            "http://127.0.0.1:55301/"
        );
        let ports = tunnel.ports();
        assert!(ports.contains("localhost:55302"));
        assert!(!ports.contains("localhost:55303"));
        for page in [
            "https://example.test:55301/",
            "http://localhost:55301/",
            "http://127.0.0.1:55303/",
        ] {
            assert!(tunnel.resource(page, api).is_err());
        }
        for other in [
            "https://example.test",
            "https://localhost:3443/query",
            "https://user@localhost:3443",
            "ftp://localhost",
            "https://localhost:0",
        ] {
            assert!(tunnel.resource(source, other).is_err());
        }
    }

    #[test]
    fn only_a_loopback_address_can_request_a_forward() {
        for name in ["localhost", "localhost.", "127.0.0.1", "[::1]", "127.1"] {
            let url = Url::parse(&format!("http://{name}:5173/harvest")).unwrap();
            assert_eq!(Destination::local(&url).unwrap().port, 5173);
        }
        for address in [
            "about:blank",
            "https://localhost.example/",
            "https://example.test/localhost",
            "http://192.0.2.1/",
        ] {
            assert_eq!(Tunnel::default().poll(address), Ok(Some(address.into())));
        }
        assert!(Tunnel::default().poll("http://localhost:5173/").is_err());
    }
}
