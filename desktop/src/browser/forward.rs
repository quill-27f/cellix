//! The workspace SSH process owns its forwards. A control command can only
//! talk to that socket, never start another login or prompt for a password.
use std::net::TcpListener;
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
    pending: Option<Receiver<Result<Route, String>>>,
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

struct Route {
    socket: PathBuf,
    target: Destination,
    port: u16,
}

impl Route {
    fn control(&self, op: &str) -> Result<(), String> {
        let forward = format!(
            "127.0.0.1:{}:{}:{}",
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

    fn forward(socket: PathBuf, target: Destination) -> Result<Self, String> {
        let port = TcpListener::bind(("127.0.0.1", 0))
            .and_then(|l| l.local_addr())
            .map_err(|e| format!("Could not reserve a local port. {e}"))?
            .port();
        let route = Self {
            socket,
            target,
            port,
        };
        route.control("forward")?;
        Ok(route)
    }

    fn cancel(self) {
        let _ = self.control("cancel");
    }

    fn address(&self, mut url: Url) -> String {
        url.set_host(Some("127.0.0.1")).expect("loopback");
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
        // A pending request may have acquired a listener just before the
        // user pressed Stop. Drain its reply away from the UI thread.
        if let Some(pending) = self.pending.take() {
            std::thread::spawn(move || {
                if let Ok(Ok(route)) = pending.recv() {
                    route.cancel();
                }
            });
        }
    }

    pub fn close(&mut self) {
        self.cancel();
        let routes = std::mem::take(&mut self.routes);
        if !routes.is_empty() {
            std::thread::spawn(move || {
                for route in routes {
                    route.cancel();
                }
            });
        }
    }

    pub fn ports(&self) -> String {
        self.routes
            .iter()
            .map(|r| r.port.to_string())
            .collect::<Vec<_>>()
            .join(",")
    }

    pub fn original(&self, address: &str) -> String {
        if let Ok(mut url) = Url::parse(address)
            && url.host_str() == Some("127.0.0.1")
            && let Some(route) = self.routes.iter().find(|r| Some(r.port) == url.port())
        {
            let _ = url.set_host(Some(&route.target.host));
            let _ = url.set_port(Some(route.target.port));
            return url.into();
        }
        address.into()
    }

    /// Called while an address is pending. WebKit never sees a remote
    /// loopback address until the matching listener has been confirmed.
    pub fn poll(&mut self, address: &str) -> Result<Option<String>, String> {
        let url = Url::parse(address).map_err(|_| "Check the address.")?;
        let Some(target) = Destination::local(&url) else {
            return Ok(Some(address.into()));
        };
        if let Some(pending) = &self.pending {
            match pending.try_recv() {
                Ok(result) => {
                    self.pending = None;
                    self.routes.push(result?);
                }
                Err(mpsc::TryRecvError::Empty) => return Ok(None),
                Err(_) => {
                    self.pending = None;
                    return Err("SSH stopped before it could forward the port.".into());
                }
            }
        }
        if let Some(route) = self.routes.iter().find(|r| r.target == target) {
            return Ok(Some(route.address(url)));
        }
        if self.routes.len() >= 16 {
            return Err("Close and reopen the browser to release its 16 forwarded ports.".into());
        }
        let socket = self
            .private
            .as_ref()
            .map(TempDir::path)
            .map(|p| p.join("master"))
            .filter(|p| p.exists())
            .ok_or("The SSH connection cannot forward ports. Reconnect this workspace.")?;
        let (send, receive) = mpsc::channel();
        self.pending = Some(receive);
        std::thread::spawn(move || {
            if let Err(mpsc::SendError(Ok(route))) = send.send(Route::forward(socket, target)) {
                route.cancel();
            }
        });
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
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
