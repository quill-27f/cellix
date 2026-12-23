//! The workspace SSH process owns its forwards. A control command can only
//! talk to that socket, never start another login or prompt for a password.
//!
//! A Vitrine workspace reached over its console alone has no SSH process (#179): there each
//! forward is a loopback listener of this window's own, and every connection to it is carried
//! to the guest's own loopback over a channel of the console (`crate::door`). The same rules
//! hold: only loopback addresses, only what a page or the person asked for.
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};

use crate::door::{Door, End, Event, Line, Up};
use std::time::{Duration, Instant};
use tempfile::TempDir;
use url::{Host, Url};

/// How a route's SSH control command runs. Tests replace it; nothing else does.
type Control = fn(&Route, &str) -> Result<(), String>;

pub(super) struct Tunnel {
    private: Option<TempDir>,
    routes: Vec<Route>,
    spare: Vec<Reservation>,
    pending: Option<Pending>,
    /// Routes whose cancel is running. Their listeners are still live.
    stopping: Vec<Stopping>,
    stop_error: Option<String>,
    /// Set when a stop finished since `settle` last said so.
    changed: bool,
    /// Stopped forwards. A page loaded through one still holds its local
    /// address, so the port stays bound here and is never handed to another
    /// service. The route is kept only to map that address back.
    retired: Vec<Retired>,
    /// Local ports an open page is still on. A retired one among them is never let go.
    in_use: Vec<u16>,
    control: Control,
    /// Set when the workspace is reached over its console: forwards are served through it.
    door: Option<Door>,
}

struct Retired {
    route: Route,
    _hold: Option<Reservation>,
}

/// More than a person stops in one session; the oldest are let go after this.
const MAX_RETIRED: usize = 64;

struct Stopping {
    route: Route,
    result: Receiver<Result<(), String>>,
}

impl Default for Tunnel {
    fn default() -> Self {
        Self {
            private: None,
            routes: Vec::new(),
            spare: Vec::new(),
            pending: None,
            stopping: Vec::new(),
            stop_error: None,
            changed: false,
            retired: Vec::new(),
            in_use: Vec::new(),
            control: Route::ssh,
            door: None,
        }
    }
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
    v4: socket2::Socket,
    v6: socket2::Socket,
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
        Ok(Self { port, v4, v6 })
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

/// Accepts the page's connections until the route is stopped, and gives each to its own pair of
/// threads. A listener that stops lets go of its port, which the tunnel then keeps reserved.
fn accept(listener: &TcpListener, door: &Door, port: u16, stop: &AtomicBool) {
    // The window that served the door going ends the listeners too: a console that is retried
    // starts with none of the old one's.
    while !stop.load(Ordering::SeqCst) && door.open() {
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = stream.set_nonblocking(false);
                // Past the most a console carries, the page is reset at once.
                let Some(slot) = door.admit() else {
                    reset(&stream);
                    continue;
                };
                let door = door.clone();
                std::thread::spawn(move || {
                    serve(stream, &door, port);
                    drop(slot);
                });
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

/// One page connection, carried to `port` on the guest. What the guest sends is written to the
/// page as it comes, and each write gives the guest credit to send more. A guest that closed
/// cleanly closes the page's socket; one that was cut off, refused or lost resets it, so a file
/// that stopped short never looks whole.
fn serve(stream: TcpStream, door: &Door, port: u16) {
    let Ok(Line { events, up }) = door.dial(port) else {
        reset(&stream);
        return;
    };
    let Ok(mut reader) = stream.try_clone() else {
        let _ = up.send(Up::Drop);
        return;
    };
    let up_reader = up.clone();
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 16384];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => {
                    // The page sent all it will: the guest's socket is shut for writing, and
                    // what it still has to say comes back.
                    let _ = up_reader.send(Up::Finished);
                    break;
                }
                Ok(n) => {
                    if up_reader.send(Up::Data(buf[..n].to_vec())).is_err() {
                        break;
                    }
                }
                Err(_) => {
                    let _ = up_reader.send(Up::Drop);
                    break;
                }
            }
        }
    });
    // A page that stops reading must not hold this thread past the window: a write that
    // doesn't finish looks at the door again.
    let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));
    let end = loop {
        match events.recv_timeout(Duration::from_millis(200)) {
            Ok(Event::Data(bytes)) => match write_page(&stream, &bytes, door) {
                Written::Whole => {
                    let _ = up.send(Up::Credit(u32::try_from(bytes.len()).unwrap_or(u32::MAX)));
                }
                Written::PageGone => {
                    let _ = up.send(Up::Drop);
                    break End::Closed;
                }
                Written::WindowGone => break End::Lost,
            },
            Ok(Event::Finished) => {
                let _ = stream.shutdown(Shutdown::Write);
            }
            Ok(Event::End(end)) => break end,
            Err(mpsc::RecvTimeoutError::Timeout) if door.open() => {}
            // The window let the connection go: nothing is known to have ended well.
            Err(_) => break End::Lost,
        }
    };
    if end == End::Closed {
        let _ = stream.shutdown(Shutdown::Both);
    } else {
        reset(&stream);
    }
}

enum Written {
    Whole,
    PageGone,
    WindowGone,
}

/// Writes all of `bytes` to the page, looking at the door whenever the page has not taken
/// them for a while, so a window that went wakes a thread blocked on a page that reads nothing.
fn write_page(stream: &TcpStream, bytes: &[u8], door: &Door) -> Written {
    use std::io::ErrorKind::{Interrupted, TimedOut, WouldBlock};
    let mut writer = stream;
    let mut done = 0;
    while done < bytes.len() {
        match writer.write(&bytes[done..]) {
            Ok(0) => return Written::PageGone,
            Ok(n) => done += n,
            Err(e) if e.kind() == Interrupted => {}
            Err(e) if matches!(e.kind(), TimedOut | WouldBlock) => {
                if !door.open() {
                    return Written::WindowGone;
                }
            }
            Err(_) => return Written::PageGone,
        }
    }
    Written::Whole
}

/// Ends a page's connection with a reset rather than a clean close rather than a clean close: with no linger, the last
/// close of the socket sends a reset. A shutdown for writing would send a clean end first, so
/// only reading is shut, which wakes the thread that waits on it and lets go of its copy.
fn reset(stream: &TcpStream) {
    let _ = socket2::SockRef::from(stream).set_linger(Some(Duration::ZERO));
    let _ = stream.shutdown(Shutdown::Read);
}

#[derive(Clone)]
struct Route {
    socket: PathBuf,
    target: Destination,
    port: u16,
    control: Control,
    /// Over a console: the way to the guest, and the flag that ends this route's listeners.
    door: Option<Door>,
    stop: Arc<AtomicBool>,
    /// How many of this route's listeners still hold their sockets.
    listening: Arc<AtomicUsize>,
}

/// Counts a listener while its thread holds the socket.
struct Listening(Arc<AtomicUsize>);

impl Drop for Listening {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Route {
    fn control(&self, op: &str) -> Result<(), String> {
        (self.control)(self, op)
    }

    fn ssh(&self, op: &str) -> Result<(), String> {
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

    /// The console's way of doing what SSH's control command does for a cancel: stop listening
    /// (connections already made go on). A forward's listening is `listen`.
    fn console(&self, op: &str) -> Result<(), String> {
        match op {
            "cancel" => {
                self.stop.store(true, Ordering::SeqCst);
                // Done only once the sockets are let go, so the port can be held again.
                let limit = Instant::now() + Duration::from_secs(2);
                while self.listening.load(Ordering::SeqCst) > 0 {
                    if Instant::now() >= limit {
                        return Err("The browser's listener did not end. Try again.".into());
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                Ok(())
            }
            _ => Err("Unknown forward operation.".into()),
        }
    }

    /// Listens on the very sockets that kept the address reserved, so no other program can take
    /// it in between (SSH has to let go of it for its own bind; the console doesn't). Vite and
    /// Node often listen on ::1 alone, so a page that says localhost may use either: both.
    fn listen(&self, reservation: Reservation) -> Result<(), String> {
        let door = self.door.clone().ok_or("The console is gone.")?;
        reservation
            .v4
            .listen(128)
            .map_err(|e| format!("Could not listen on the local port. {e}"))?;
        let v6 = reservation.v6.listen(128).is_ok().then_some(reservation.v6);
        for socket in std::iter::once(reservation.v4).chain(v6) {
            let listener = TcpListener::from(socket);
            let _ = listener.set_nonblocking(true);
            let (door, stop, port) = (door.clone(), self.stop.clone(), self.target.port);
            self.listening.fetch_add(1, Ordering::SeqCst);
            let counted = Listening(self.listening.clone());
            std::thread::spawn(move || {
                accept(&listener, &door, port, &stop);
                // The socket first, then the count: whoever waits for the count may bind.
                drop(listener);
                drop(counted);
            });
        }
        Ok(())
    }

    fn forward(
        socket: PathBuf,
        target: Destination,
        reservation: Reservation,
        control: Control,
        door: Option<Door>,
    ) -> Result<Self, String> {
        let port = reservation.port;
        let route = Self {
            socket,
            target,
            port,
            control,
            door,
            stop: Arc::default(),
            listening: Arc::default(),
        };
        if route.door.is_some() {
            route.listen(reservation)?;
        } else {
            drop(reservation);
            route.control("forward")?;
        }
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

    /// A tunnel for a workspace reached over its console alone (#179): there is no SSH process,
    /// so each forward is served through `door`.
    pub fn console(door: Door) -> Self {
        Self {
            control: Route::console,
            door: Some(door),
            ..Self::default()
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
        self.stopping.clear();
        self.retired.clear();
        let routes = std::mem::take(&mut self.routes);
        if !routes.is_empty() {
            std::thread::spawn(move || {
                for route in routes {
                    route.cancel();
                }
            });
        }
    }

    /// Routes whose listener is live: established ones, and those whose cancel hasn't finished.
    fn live(&self) -> impl Iterator<Item = &Route> {
        self.routes
            .iter()
            .chain(self.stopping.iter().map(|s| &s.route))
    }

    /// Live routes as (remote port, local port).
    #[allow(dead_code)] // Used by the Ports list (#110); drop with it.
    pub fn forwards(&self) -> Vec<(u16, u16)> {
        self.live().map(|r| (r.target.port, r.port)).collect()
    }

    /// Finish stops that were started. A route leaves the list only once SSH
    /// has cancelled it, and its port becomes a reservation again. One SSH
    /// refused stays listed with the reason in `stop_error`. True when the
    /// list changed.
    #[allow(dead_code)] // Used by the Ports list (#110); drop with it.
    pub fn settle(&mut self) -> bool {
        self.reap();
        std::mem::take(&mut self.changed)
    }

    /// Tell the tunnel which addresses pages are open on, each frame. A retired forward's
    /// port is kept reserved, and mapped back, for as long as one of them is on it.
    #[allow(dead_code)] // Called by the browser each frame.
    pub fn pages_on<'a>(&mut self, urls: impl IntoIterator<Item = &'a str>) {
        self.in_use = urls
            .into_iter()
            .filter_map(|u| Url::parse(u).ok()?.port())
            .collect();
        self.trim_retired();
    }

    /// Let the oldest retired ports go past the limit, except those a page is still on.
    fn trim_retired(&mut self) {
        let mut excess = self.retired.len().saturating_sub(MAX_RETIRED);
        let in_use = &self.in_use;
        self.retired.retain(|r| {
            if excess > 0 && !in_use.contains(&r.route.port) {
                excess -= 1;
                return false;
            }
            true
        });
    }

    fn reap(&mut self) {
        let mut changed = false;
        for Stopping { route, result } in std::mem::take(&mut self.stopping) {
            match result.try_recv() {
                Err(mpsc::TryRecvError::Empty) => self.stopping.push(Stopping { route, result }),
                Ok(Ok(())) => {
                    changed = true;
                    let _hold = Reservation::bind(route.port).ok();
                    self.retired.push(Retired { route, _hold });
                    self.trim_retired();
                }
                Ok(Err(why)) => {
                    changed = true;
                    self.stop_error = Some(why);
                    self.routes.push(route);
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    changed = true;
                    self.stop_error =
                        Some("SSH stopped before it could cancel the forward.".into());
                    self.routes.push(route);
                }
            }
        }
        self.changed |= changed;
    }

    /// Why the last stop failed, once.
    #[allow(dead_code)] // Used by the Ports list (#110); drop with it.
    pub fn stop_error(&mut self) -> Option<String> {
        self.stop_error.take()
    }

    /// Cancel every established route to this remote port, off the UI thread.
    /// Returns whether one was, or already is being, stopped.
    #[allow(dead_code)] // Used by the Ports list (#110); drop with it.
    pub fn stop(&mut self, remote_port: u16) -> bool {
        let (stopped, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.routes)
            .into_iter()
            .partition(|r| r.target.port == remote_port);
        self.routes = kept;
        let found = !stopped.is_empty()
            || self
                .stopping
                .iter()
                .any(|s| s.route.target.port == remote_port);
        for route in stopped {
            let (send, result) = mpsc::channel();
            let cancel = route.clone();
            std::thread::spawn(move || {
                let _ = send.send(cancel.control("cancel"));
            });
            self.stopping.push(Stopping { route, result });
        }
        found
    }

    /// Keep a reservation for every route this tunnel could still open.
    fn top_up(&mut self) {
        self.top_up_with(|| Reservation::bind(0));
    }

    fn top_up_with(&mut self, mut bind: impl FnMut() -> std::io::Result<Reservation>) {
        // A retired route whose port couldn't be held yet gets another try.
        for retired in &mut self.retired {
            if retired._hold.is_none() {
                retired._hold = Reservation::bind(retired.route.port).ok();
            }
        }
        let used = self.routes.len() + self.stopping.len() + usize::from(self.pending.is_some());
        // Ports the allocator must not hand out again, whether or not they could be held.
        let mut turned_away = Vec::new();
        while self.spare.len() + used < MAX_ROUTES && turned_away.len() < 32 {
            match bind() {
                Ok(guard)
                    if self.retired.iter().any(|r| r.route.port == guard.port)
                        || self.in_use.contains(&guard.port) =>
                {
                    // Keep it bound for now so the next try gets a different number.
                    turned_away.push(guard);
                }
                Ok(guard) => self.spare.push(guard),
                Err(_) => break,
            }
        }
    }

    pub fn ports(&self) -> String {
        let mut listeners = self
            .live()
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
        Self::resolve(&self.known(), address)
    }

    // A closing page can outlive the SSH forwards. Remember only the
    // address mapping. Never re-open a port to finish saving.
    pub(super) fn origin_map(&self) -> impl Fn(&str) -> String + use<> {
        let routes = self.known();
        move |address| Self::resolve(&routes, address)
    }

    /// Every route a page might still hold an address of.
    fn known(&self) -> Vec<Route> {
        self.live()
            .chain(self.retired.iter().map(|r| &r.route))
            .cloned()
            .collect()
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
        self.reap();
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
        // Its stop is running. If SSH refuses, the listener comes back and
        // is reused; if it succeeds, a new forward starts then. Never both.
        if self.stopping.iter().any(|s| s.route.target == target) {
            return Ok(None);
        }
        if self.routes.len() + self.stopping.len() >= MAX_ROUTES {
            return Err("Close and reopen the browser to release its 16 forwarded ports.".into());
        }
        let socket = if let Some(door) = &self.door {
            if !door.open() {
                return Err("The console closed. Reconnect this workspace.".into());
            }
            PathBuf::new()
        } else {
            self.private
                .as_ref()
                .map(TempDir::path)
                .map(|p| p.join("master"))
                .filter(|p| p.exists())
                .ok_or("The SSH connection cannot forward ports. Reconnect this workspace.")?
        };
        self.top_up();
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
        let control = self.control;
        let door = self.door.clone();
        std::thread::spawn(move || {
            if let Err(mpsc::SendError(Ok(route))) =
                send.send(Route::forward(socket, target, reservation, control, door))
            {
                route.cancel();
            }
        });
        Ok(None)
    }
}

#[cfg(test)]
pub(crate) mod tests {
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
            control: Route::ssh,
            door: None,
            stop: Arc::default(),
            listening: Arc::default(),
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
                control: fine,
                door: None,
                stop: Arc::default(),
                listening: Arc::default(),
            });
        }
        assert_eq!(tunnel.forwards(), vec![(8080, 55301), (3000, 55302)]);
        assert!(!tunnel.stop(9999));
        assert!(tunnel.stop(8080));
        assert_eq!(
            tunnel.forwards().len(),
            2,
            "listed until SSH has cancelled it"
        );
        settled(&mut tunnel);
        assert_eq!(tunnel.forwards(), vec![(3000, 55302)]);
    }

    fn fine(_: &Route, _: &str) -> Result<(), String> {
        Ok(())
    }

    fn cancel_fails(_: &Route, op: &str) -> Result<(), String> {
        if op == "cancel" {
            Err("SSH could not cancel the forward.".into())
        } else {
            Ok(())
        }
    }

    fn with_master(control: Control) -> Tunnel {
        let mut tunnel = Tunnel::attach(&mut Command::new("ssh"));
        std::fs::write(tunnel.private.as_ref().unwrap().path().join("master"), "").unwrap();
        tunnel.control = control;
        tunnel
    }

    fn open(tunnel: &mut Tunnel, url: &str) -> Result<String, String> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(address) = tunnel.poll(url)? {
                return Ok(address);
            }
            assert!(Instant::now() < deadline, "the forward never settled");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn settled(tunnel: &mut Tunnel) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !tunnel.settle() {
            assert!(Instant::now() < deadline, "the stop never settled");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn a_stop_that_ssh_refuses_keeps_the_live_listener_listed() {
        let mut tunnel = with_master(cancel_fails);
        let port = open(&mut tunnel, "http://localhost:3000")
            .unwrap()
            .rsplit(':')
            .next()
            .unwrap()
            .trim_end_matches('/')
            .parse::<u16>()
            .unwrap();
        assert!(tunnel.stop(3000));
        settled(&mut tunnel);
        assert_eq!(
            tunnel.forwards(),
            vec![(3000, port)],
            "the listener is still live"
        );
        assert!(tunnel.ports().contains(&port.to_string()));
        assert!(tunnel.stop_error().unwrap().contains("could not cancel"));
    }

    #[test]
    fn opening_and_stopping_forwards_never_uses_up_the_reservations() {
        let mut tunnel = with_master(fine);
        open(&mut tunnel, "http://localhost:3000").unwrap();
        for n in 0..40u16 {
            let remote = 4000 + n;
            open(&mut tunnel, &format!("http://localhost:{remote}")).unwrap();
            assert!(tunnel.stop(remote));
            settled(&mut tunnel);
            assert_eq!(tunnel.forwards().len(), 1, "cycle {n}");
        }
        open(&mut tunnel, "http://localhost:5000").unwrap();
    }

    fn local_port(address: &str) -> u16 {
        Url::parse(address).unwrap().port().unwrap()
    }

    #[test]
    fn a_stopped_forwards_port_is_not_given_to_the_next_service() {
        let mut tunnel = with_master(fine);
        let page = open(&mut tunnel, "http://localhost:3000").unwrap();
        assert!(tunnel.stop(3000));
        settled(&mut tunnel);
        let next = open(&mut tunnel, "http://localhost:4000").unwrap();
        assert_ne!(local_port(&page), local_port(&next));
        assert_eq!(
            tunnel.original(&page),
            "http://localhost:3000/",
            "a page still open on the old port keeps meaning 3000"
        );
        assert_eq!(tunnel.original(&next), "http://localhost:4000/");
        assert!(
            !tunnel
                .ports()
                .contains(&format!("localhost:{}", local_port(&page))),
            "the old port is not offered to pages again"
        );
    }

    /// Run by its name from `crate::tests`, as this module is built only on macOS.
    pub(crate) fn check_reserved_port() {
        let mut tunnel = with_master(fine);
        let page = open(&mut tunnel, "http://localhost:3000").unwrap();
        assert!(tunnel.stop(3000));
        settled(&mut tunnel);
        for n in 0..(MAX_RETIRED as u16 + 1) {
            tunnel.pages_on([page.as_str()]);
            let remote = 4000 + n;
            open(&mut tunnel, &format!("http://localhost:{remote}")).unwrap();
            assert!(tunnel.stop(remote));
            settled(&mut tunnel);
            assert_ne!(
                local_port(&open(&mut tunnel, "http://localhost:9").unwrap()),
                local_port(&page),
                "stop {n} gave the open page's port to another service"
            );
            assert!(tunnel.stop(9));
            settled(&mut tunnel);
        }
        assert_eq!(tunnel.original(&page), "http://localhost:3000/");
        tunnel.pages_on([]);
        assert!(
            tunnel.retired.len() <= MAX_RETIRED,
            "once the page is closed the old ports are let go again"
        );
    }

    /// Run by its name from `crate::tests`, as this module is built only on macOS.
    pub(crate) fn check_retired_port() {
        let mut tunnel = with_master(fine);
        let page = open(&mut tunnel, "http://localhost:3000").unwrap();
        let port = local_port(&page);
        // Something else holds the port at the moment the stop settles, so the rebind fails.
        let competitor = loop {
            match Reservation::bind(port) {
                Ok(held) => break held,
                Err(_) => std::thread::sleep(Duration::from_millis(2)),
            }
        };
        assert!(tunnel.stop(3000));
        settled(&mut tunnel);
        assert!(tunnel.retired[0]._hold.is_none(), "the rebind failed");
        drop(competitor);
        // The allocator is offered the retired port first.
        let mut offered = vec![port];
        tunnel.spare.clear();
        tunnel.top_up_with(|| match offered.pop() {
            Some(p) => Reservation::bind(p),
            None => Reservation::bind(0),
        });
        assert!(
            tunnel.spare.iter().all(|r| r.port != port),
            "the retired port went to another service"
        );
        assert!(
            tunnel.retired[0]._hold.is_some(),
            "and the tunnel took the port back for the open page"
        );
        assert_eq!(tunnel.original(&page), "http://localhost:3000/");
    }

    fn slow_cancel_fails(_: &Route, op: &str) -> Result<(), String> {
        if op == "cancel" {
            std::thread::sleep(Duration::from_millis(150));
            Err("SSH could not cancel the forward.".into())
        } else {
            Ok(())
        }
    }

    #[test]
    fn opening_an_address_waits_for_its_stop_instead_of_forwarding_it_twice() {
        let mut tunnel = with_master(slow_cancel_fails);
        let first = open(&mut tunnel, "http://localhost:3000").unwrap();
        assert!(tunnel.stop(3000));
        let again = open(&mut tunnel, "http://localhost:3000").unwrap();
        assert_eq!(
            local_port(&first),
            local_port(&again),
            "the refused stop left the first listener, which is reused"
        );
        assert_eq!(tunnel.forwards().len(), 1);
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
                control: Route::ssh,
                door: None,
                stop: Arc::default(),
                listening: Arc::default(),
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

    // ---- the console's way (#179): a stand-in guest that is a real socket on this machine ----

    use crate::door::{self, Wire};
    use std::sync::Mutex;

    /// The guest's end of one connection: a real socket to a service on this machine's own
    /// loopback, as the helper's would be on the guest's. It ends as the helper's does: `.`
    /// when the service has no more to say, a clean end only once the window's side has also
    /// finished, and a loss when the service's socket is reset.
    struct GuestWire {
        to: TcpStream,
        from: Receiver<Event>,
        finished: Arc<AtomicBool>,
        credits: Arc<Mutex<Vec<u32>>>,
    }

    impl GuestWire {
        fn dial(port: u16, credits: Arc<Mutex<Vec<u32>>>) -> Result<Self, String> {
            let to = TcpStream::connect(("127.0.0.1", port)).map_err(|_| "refused".to_string())?;
            let mut reader = to.try_clone().unwrap();
            let (send, from) = mpsc::channel();
            let finished = Arc::new(AtomicBool::new(false));
            let done = finished.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) => {
                            let _ = send.send(Event::Finished);
                            let until = Instant::now() + Duration::from_secs(5);
                            while !done.load(Ordering::SeqCst) && Instant::now() < until {
                                std::thread::sleep(Duration::from_millis(2));
                            }
                            let _ = send.send(Event::End(End::Closed));
                            break;
                        }
                        Ok(n) => {
                            let _ = send.send(Event::Data(buf[..n].to_vec()));
                        }
                        Err(_) => {
                            let _ = send.send(Event::End(End::Lost));
                            break;
                        }
                    }
                }
            });
            Ok(Self {
                to,
                from,
                finished,
                credits,
            })
        }
    }

    impl Wire for GuestWire {
        fn send(&self, op: char, data: &[u8]) -> Result<(), String> {
            let mut to = &self.to;
            match op {
                'i' => to.write_all(data).map_err(|e| e.to_string()),
                'e' => {
                    self.finished.store(true, Ordering::SeqCst);
                    to.shutdown(Shutdown::Write).map_err(|e| e.to_string())
                }
                'a' => {
                    let n = std::str::from_utf8(data).unwrap().parse().unwrap();
                    self.credits.lock().unwrap().push(n);
                    Ok(())
                }
                _ => {
                    self.finished.store(true, Ordering::SeqCst);
                    let _ = to.shutdown(Shutdown::Both);
                    Ok(())
                }
            }
        }

        fn read(&self) -> Option<Event> {
            self.from.try_recv().ok()
        }
    }

    /// A door whose window is a thread that pumps it, as the console's pump does.
    fn console_door() -> (Door, Arc<AtomicBool>, Arc<Mutex<Vec<u32>>>) {
        let (door_send, door_receive) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let credits = Arc::new(Mutex::new(Vec::new()));
        let (halt, given) = (stop.clone(), credits.clone());
        std::thread::spawn(move || {
            let (door, mut server) = door::pair(|| {});
            door_send.send(door).unwrap();
            while !halt.load(Ordering::SeqCst) {
                server.pump(|port| {
                    let wire: Box<dyn Wire> = Box::new(GuestWire::dial(port, given.clone())?);
                    Ok(wire)
                });
                std::thread::sleep(Duration::from_millis(2));
            }
        });
        (door_receive.recv().unwrap(), stop, credits)
    }

    /// Ends the services a test started when the test's thread ends: each is polled, not
    /// blocked in `accept`, so none outlives the test.
    struct Stopper(Arc<AtomicBool>);

    impl Drop for Stopper {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    thread_local! {
        static SERVICES: std::cell::RefCell<Vec<Stopper>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    /// A service on this machine's loopback; `each` serves one connection. It stops when the
    /// test that started it ends.
    fn service(each: fn(TcpStream)) -> u16 {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        SERVICES.with(|all| all.borrow_mut().push(Stopper(stop.clone())));
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        std::thread::spawn(move || each(stream));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        port
    }

    fn echo(mut stream: TcpStream) {
        let mut buf = [0u8; 4096];
        while let Ok(n) = stream.read(&mut buf) {
            if n == 0 || stream.write_all(&buf[..n]).is_err() {
                break;
            }
        }
    }

    fn page_socket(tunnel: &mut Tunnel, guest: u16) -> TcpStream {
        let address = open(tunnel, &format!("http://127.0.0.1:{guest}/")).unwrap();
        let local = local_port(&address);
        let stream = TcpStream::connect(("127.0.0.1", local)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        stream
    }

    pub(crate) fn a_console_forward_carries_a_pages_request_to_the_guest_and_the_answer_back() {
        let (door, stop, credits) = console_door();
        let guest = service(echo);
        let mut tunnel = Tunnel::console(door);
        let mut page = page_socket(&mut tunnel, guest);
        page.write_all(b"GET / HTTP/1.1").unwrap();
        let mut answer = [0u8; 14];
        page.read_exact(&mut answer).unwrap();
        assert_eq!(&answer, b"GET / HTTP/1.1");
        // Every byte written to the page gave the guest credit to send as many more, while the
        // connection is still open.
        let until = Instant::now() + Duration::from_secs(5);
        while credits.lock().unwrap().iter().sum::<u32>() != 14 {
            assert!(
                Instant::now() < until,
                "credit given: {:?}",
                credits.lock().unwrap()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        // The page is done sending: the guest's side ends cleanly, and the page sees a clean end.
        page.shutdown(Shutdown::Write).unwrap();
        let mut rest = Vec::new();
        page.read_to_end(&mut rest).expect("a clean end");
        assert!(rest.is_empty());
        tunnel.close();
        stop.store(true, Ordering::SeqCst);
    }

    fn cut_off(mut stream: TcpStream) {
        let _ = stream.write_all(&[7u8; 1000]);
        std::thread::sleep(Duration::from_millis(100));
        let _ = socket2::SockRef::from(&stream).set_linger(Some(Duration::ZERO));
    }

    pub(crate) fn a_connection_the_guest_loses_mid_transfer_reaches_the_page_as_a_reset_not_a_clean_end()
     {
        let (door, stop, _) = console_door();
        let guest = service(cut_off);
        let mut tunnel = Tunnel::console(door);
        let mut page = page_socket(&mut tunnel, guest);
        let mut got = Vec::new();
        let ended = page.read_to_end(&mut got);
        assert!(
            ended.is_err(),
            "a cut-off file must not look whole: {ended:?} {}",
            got.len()
        );
        tunnel.close();
        stop.store(true, Ordering::SeqCst);
    }

    #[test]
    fn a_guest_port_nothing_listens_on_resets_the_page_at_once() {
        let (door, stop, _) = console_door();
        let closed = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let guest = closed.local_addr().unwrap().port();
        drop(closed);
        let mut tunnel = Tunnel::console(door);
        let mut page = page_socket(&mut tunnel, guest);
        let ended = page.read_to_end(&mut Vec::new());
        assert!(ended.is_err(), "{ended:?}");
        tunnel.close();
        stop.store(true, Ordering::SeqCst);
    }

    pub(crate) fn closing_the_tunnel_stops_its_console_listeners() {
        let (door, stop, _) = console_door();
        let guest = service(echo);
        let mut tunnel = Tunnel::console(door);
        let address = open(&mut tunnel, &format!("http://127.0.0.1:{guest}/")).unwrap();
        let local = local_port(&address);
        assert!(TcpStream::connect(("127.0.0.1", local)).is_ok());
        tunnel.close();
        let until = Instant::now() + Duration::from_secs(5);
        while TcpStream::connect(("127.0.0.1", local)).is_ok() {
            assert!(Instant::now() < until, "the listener outlived its route");
            std::thread::sleep(Duration::from_millis(20));
        }
        stop.store(true, Ordering::SeqCst);
    }

    #[test]
    fn a_console_that_is_gone_says_so_instead_of_forwarding() {
        let (door, stop, _) = console_door();
        stop.store(true, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(100));
        let mut tunnel = Tunnel::console(door);
        // The window is gone: nothing answers a dial, and no listener is promised.
        let error = open(&mut tunnel, "http://127.0.0.1:3000/").unwrap_err();
        assert!(error.contains("console"), "{error}");
    }

    pub(crate) fn a_console_listener_ends_when_its_window_goes() {
        let (door, stop, _) = console_door();
        let guest = service(echo);
        let mut tunnel = Tunnel::console(door);
        let address = open(&mut tunnel, &format!("http://127.0.0.1:{guest}/")).unwrap();
        let local = local_port(&address);
        assert!(TcpStream::connect(("127.0.0.1", local)).is_ok());
        // The window's end is dropped when its thread ends, as a console's is when it goes.
        stop.store(true, Ordering::SeqCst);
        let until = Instant::now() + Duration::from_secs(5);
        while TcpStream::connect(("127.0.0.1", local)).is_ok() {
            assert!(Instant::now() < until, "the listener outlived its console");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub(crate) fn a_page_that_reads_nothing_does_not_hold_its_writer_past_the_window() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let writer = {
            let raw =
                socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).unwrap();
            raw.set_send_buffer_size(4096).unwrap();
            raw.connect(&std::net::SocketAddr::from(([127, 0, 0, 1], port)).into())
                .unwrap();
            TcpStream::from(raw)
        };
        // The page: accepted, and never read from.
        let (_page, _) = listener.accept().unwrap();
        writer
            .set_write_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        let (door, server) = door::pair(|| {});
        let wrote = std::thread::spawn(move || {
            matches!(
                write_page(&writer, &vec![1u8; 256 << 20], &door),
                Written::WindowGone
            )
        });
        std::thread::sleep(Duration::from_millis(300));
        assert!(!wrote.is_finished(), "the page took 256 MB it never read");
        drop(server);
        let until = Instant::now() + Duration::from_secs(5);
        while !wrote.is_finished() {
            assert!(Instant::now() < until, "the writer outlived its window");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            wrote.join().unwrap(),
            "it ended as a lost window, not a page's end"
        );
    }

    pub(crate) fn a_stopped_console_forward_has_let_go_of_its_port_when_the_stop_is_done() {
        let (door, _stop, _) = console_door();
        let guest = service(echo);
        let mut tunnel = Tunnel::console(door);
        let address = open(&mut tunnel, &format!("http://127.0.0.1:{guest}/")).unwrap();
        let local = local_port(&address);
        assert!(tunnel.stop(guest));
        let until = Instant::now() + Duration::from_secs(10);
        while !tunnel.forwards().is_empty() {
            tunnel.settle();
            assert!(Instant::now() < until, "the stop never finished");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            tunnel.retired.iter().all(|r| r._hold.is_some()),
            "the port was not held again when the stop reported done"
        );
        assert!(
            Reservation::bind(local).is_err(),
            "the port is the tunnel's again, held, not free for another program"
        );
    }

    pub(crate) fn the_sixty_fifth_page_connection_is_reset_and_a_closed_one_lets_the_next_in() {
        let (door, _stop, _) = console_door();
        let guest = service(echo);
        let mut tunnel = Tunnel::console(door);
        let address = open(&mut tunnel, &format!("http://127.0.0.1:{guest}/")).unwrap();
        let local = local_port(&address);
        let talks = |stream: &mut TcpStream| -> bool {
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            stream.write_all(b"hi").is_ok() && {
                let mut got = [0u8; 2];
                stream.read_exact(&mut got).is_ok() && &got == b"hi"
            }
        };
        let mut live: Vec<TcpStream> = Vec::new();
        for _ in 0..crate::door::MAX_CONNECTIONS {
            let mut stream = TcpStream::connect(("127.0.0.1", local)).unwrap();
            assert!(talks(&mut stream), "a connection within the limit");
            live.push(stream);
        }
        let mut over = TcpStream::connect(("127.0.0.1", local)).unwrap();
        assert!(!talks(&mut over), "the 65th is reset, not served");
        drop(live.pop());
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let mut next = TcpStream::connect(("127.0.0.1", local)).unwrap();
            if talks(&mut next) {
                break;
            }
            assert!(
                Instant::now() < until,
                "a closed connection gave no slot back"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}
