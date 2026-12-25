//! Separate OS keychain entries for console and SSH. Only OpenSSH can redeem
//! the one-use askpass capability for a verified-host connection attempt.
use crate::{Bookmark, Kind};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    process::Command,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;
const ADDR: &str = "CELLIX_ASKPASS_ADDR";
const TOKEN: &str = "CELLIX_ASKPASS_TOKEN";

pub fn vitrine_target(alias: &str) -> (&str, Option<&str>) {
    if let Some((user, host)) = alias.split_once('@')
        && !user.is_empty()
        && !host.is_empty()
        && user
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.$+".contains(&c))
    {
        (host, Some(user))
    } else {
        (alias, None)
    }
}
fn account(alias: &str, vitrine: bool) -> String {
    format!(
        "{}://{}",
        if vitrine { "vitrine" } else { "ssh" },
        alias.trim()
    )
}
#[cfg(not(test))]
fn marker(id: &str) -> Option<std::path::PathBuf> {
    let d = directories::ProjectDirs::from("dev", "Cellix", "Cellix Desktop")?;
    Some(
        d.config_dir()
            .join("logins")
            .join(format!("{:x}", Sha256::digest(id.as_bytes()))),
    )
}
fn console_id(alias: &str) -> String {
    format!("console://{}", vitrine_target(alias.trim()).0)
}

// Tests must never read a real login preference or open the OS vault, even
// if a fixture happens to use the name of an actual machine.
#[cfg(test)]
fn marker(id: &str) -> Option<std::path::PathBuf> {
    static DIR: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let dir = DIR.get_or_init(|| tempfile::tempdir().unwrap());
    Some(
        dir.path()
            .join(format!("{:x}", Sha256::digest(id.as_bytes()))),
    )
}

#[cfg(test)]
fn entry(id: &str) -> keyring::Result<std::sync::Arc<keyring::Entry>> {
    use std::{
        collections::HashMap,
        sync::{Arc, LazyLock, Mutex},
    };
    static ITEMS: LazyLock<Mutex<HashMap<String, Arc<keyring::Entry>>>> =
        LazyLock::new(Default::default);
    let mut items = ITEMS.lock().unwrap();
    Ok(items
        .entry(id.to_owned())
        .or_insert_with(|| {
            Arc::new(keyring::Entry::new_with_credential(Box::new(
                keyring::mock::MockCredential::default(),
            )))
        })
        .clone())
}

#[cfg(not(test))]
fn entry(id: &str) -> keyring::Result<keyring::Entry> {
    let service = if id.starts_with("console://") {
        "dev.cellix.desktop.vitrine-console"
    } else {
        "dev.cellix.desktop.ssh"
    };
    keyring::Entry::new(service, id)
}

fn valid_user(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && name.len() <= 255
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.+".contains(&b))
}

pub(super) fn guest_id(machine: &str, program: &std::path::Path) -> Result<String, String> {
    use std::process::Stdio;
    let mut command = Command::new(program);
    command
        .args(["inspect", "--json", machine])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let error = "Could not verify the Vitrine guest. Check its name or path.";
    let (status, data) =
        crate::folders::batch_output(command, &false.into(), Duration::from_secs(3))
            .map_err(|_| error)?;
    #[derive(serde::Deserialize)]
    struct Guest {
        id: String,
    }
    let guest: Guest = serde_json::from_slice(&data).map_err(|_| error)?;
    if !status.success() || !valid_user(&guest.id) {
        return Err(error.into());
    }
    Ok(guest.id.to_ascii_lowercase())
}

// The marker contains only an SSH username or a Vitrine machine ID. Bind
// that value to the secret in the vault so stale metadata cannot redirect it.
fn store_login(
    path: &std::path::Path,
    item: &keyring::Entry,
    binding: &str,
    username: &str,
    password: &str,
) -> Result<(), String> {
    if !valid_user(username) || !valid_user(binding) {
        return Err("Enter a valid account name.".into());
    }
    if password.is_empty() || password.chars().any(char::is_control) {
        return Err("Use a password without control characters.".into());
    }
    let dir = path.parent().ok_or("No settings directory")?;
    cellix_components::private::make(dir).map_err(|_| "Cannot create login directory.")?;
    let error = "Could not save the login preference.";
    let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|_| error)?;
    file.write_all(binding.as_bytes()).map_err(|_| error)?;
    let record = Zeroizing::new(format!("{binding}\n{username}\n{password}"));
    item.set_password(&record)
        .map_err(|_| "Could not save login. Check your system keychain.")?;
    file.persist(path)
        .map_err(|_| "Login saved but could not enable it.")?;
    Ok(())
}

fn forget(path: &std::path::Path, item: &keyring::Entry) -> Result<(), String> {
    match item.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => {}
        Err(_) => return Err("Cannot remove login from the system keychain.".into()),
    }
    if path.exists() {
        std::fs::remove_file(path).map_err(|_| "Could not remove login preference.")?;
    }
    Ok(())
}

fn read_login(
    item: &keyring::Entry,
    binding: &str,
) -> Option<(Zeroizing<String>, Zeroizing<String>)> {
    let record = Zeroizing::new(item.get_password().ok()?);
    // Previous releases saved the SSH password alone with an empty marker.
    if binding.is_empty() && !record.is_empty() && !record.chars().any(char::is_control) {
        return Some((Default::default(), record));
    }
    let (bound, rest) = record.split_once('\n')?;
    let (user, password) = rest.split_once('\n')?;
    if bound != binding
        || !valid_user(user)
        || password.is_empty()
        || password.chars().any(char::is_control)
    {
        return None;
    }
    Some((Zeroizing::new(user.into()), Zeroizing::new(password.into())))
}

#[derive(Default)]
pub struct Form {
    target: String,
    ssh: Fields,
    console: Fields,
}

#[derive(Default)]
struct Fields {
    username: String,
    password: Zeroizing<String>,
    notice: String,
}

impl Form {
    pub fn show(&mut self, ui: &mut egui::Ui, b: &Bookmark) {
        let guest = b.kind == Kind::Vitrine;
        let id = account(&b.host, guest);
        if self.target != id {
            let (_, user) = vitrine_target(b.host.trim());
            *self = Self {
                ssh: Fields {
                    username: marker(&id)
                        .and_then(|path| std::fs::read_to_string(path).ok())
                        .filter(|s| valid_user(s))
                        .or_else(|| user.map(str::to_owned))
                        .unwrap_or_default(),
                    ..Default::default()
                },
                target: id,
                ..Default::default()
            };
        }
        ui.add_space(4.);
        if guest {
            let machine = vitrine_target(b.host.trim()).0;
            self.console.show(ui, &console_id(&b.host), machine, true);
            ui.collapsing("SSH fallback", |ui| {
                self.ssh.show(ui, &self.target, b.host.trim(), false);
            });
        } else {
            self.ssh.show(ui, &self.target, b.host.trim(), false);
        }
    }
}

impl Fields {
    fn show(&mut self, ui: &mut egui::Ui, id: &str, host: &str, console: bool) {
        let Some(path) = marker(id) else {
            ui.weak("Keychain settings are unavailable.");
            return;
        };
        let saved = path.is_file();
        let kind = if console { "Vitrine console" } else { "SSH" };
        ui.horizontal(|ui| {
            ui.strong(kind);
            ui.weak(if saved {
                "Saved in Keychain"
            } else {
                "Optional login"
            });
        });
        ui.label(
            egui::RichText::new(if console {
                "At sign-in, choose when to send the saved username and password."
            } else {
                "Verify the host before saving. For SSH keys, use user@host or an alias."
            })
            .size(12.)
            .weak(),
        );
        ui.columns(2, |cols| {
            for (i, label) in ["Username", "Password"].into_iter().enumerate() {
                let col = &mut cols[i];
                col.label(egui::RichText::new(label).size(12.).strong());
                let (value, hint) = if i == 0 {
                    (
                        &mut self.username,
                        if saved && console {
                            "Saved username"
                        } else if console {
                            "Guest account"
                        } else {
                            "SSH account"
                        },
                    )
                } else {
                    (
                        &mut *self.password,
                        if saved { "Saved password" } else { "" },
                    )
                };
                col.add(
                    crate::style::single_line(value)
                        .id_salt((kind, label, id))
                        .password(i == 1)
                        .hint_text(hint)
                        .margin(egui::Margin::symmetric(9, 7))
                        .desired_width(col.available_width()),
                );
            }
        });
        ui.horizontal_wrapped(|ui| {
            let enabled = !self.password.is_empty()
                && !self.username.trim().is_empty()
                && !host.is_empty()
                && !host.starts_with('-')
                && !host.chars().any(char::is_control);
            let title = if saved {
                "Update login"
            } else {
                "Save in Keychain"
            };
            if ui.add_enabled(enabled, egui::Button::new(title)).clicked() {
                let password = std::mem::take(&mut self.password);
                let username = self.username.trim();
                let result = (|| {
                    if !console && vitrine_target(host).1.is_some_and(|user| user != username) {
                        return Err("Use the username in the destination or enter a host without a username.".into());
                    }
                    let binding = if console {
                        guest_id(host, &crate::bootstrap::vitrine())?
                    } else {
                        username.to_owned()
                    };
                    let item = entry(id).map_err(|_| "Credential store unavailable.")?;
                    store_login(&path, &item, &binding, username, &password)
                })();
                if console && result.is_ok() {
                    self.username.clear();
                }
                self.notice = result.err().unwrap_or_default();
            }
            if saved && ui.button("Forget login").clicked() {
                self.password = Default::default();
                self.username.clear();
                self.notice = entry(id)
                    .map_err(|_| "Credential store unavailable.".to_string())
                    .and_then(|item| forget(&path, &item))
                    .err()
                    .unwrap_or_default();
            }
        });
        if !self.password.is_empty() {
            ui.weak("Save this login separately before leaving the form.");
        }
        if !self.notice.is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, &self.notice);
        }
    }
}

fn password_prompt(s: &str) -> bool {
    let s = s.trim_end().to_ascii_lowercase();
    s == "password:" || s.ends_with("'s password:")
}
pub fn askpass() {
    let Ok(addr) = std::env::var(ADDR) else {
        return;
    };
    let fetch = || -> Option<()> {
        if !password_prompt(&std::env::args().nth(1)?) {
            return None;
        }
        let token = std::env::var(TOKEN).ok()?;
        if token.len() != 64 {
            return None;
        }
        let mut conn = TcpStream::connect((Ipv4Addr::LOCALHOST, addr.parse::<u16>().ok()?)).ok()?;
        conn.set_read_timeout(Some(Duration::from_secs(8))).ok()?;
        conn.write_all(token.as_bytes()).ok()?;
        let mut password = Zeroizing::new(Vec::new());
        conn.take(65536).read_to_end(&mut password).ok()?;
        if password.is_empty() {
            return None;
        }
        io::stdout().write_all(&password).ok()?;
        Some(())
    };
    std::process::exit(if fetch().is_some() { 0 } else { 1 });
}
fn serve(listener: TcpListener, token: String, lookup: impl FnOnce() -> Option<Zeroizing<String>>) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(60) {
        match listener.accept() {
            Ok((mut s, _)) => {
                if s.set_nonblocking(false).is_err() {
                    continue;
                }
                let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
                let mut buf = [0; 64];
                if s.read_exact(&mut buf).is_ok() && buf == token.as_bytes() {
                    if let Some(pw) = lookup() {
                        let _ = s.write_all(pw.as_bytes());
                    }
                    break;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(50))
            }
            _ => break,
        }
    }
}
pub struct SshLogin {
    id: String,
    username: String,
}

impl SshLogin {
    pub fn saved(alias: &str, guest: bool) -> Option<Self> {
        let id = account(alias, guest);
        let username = std::fs::read_to_string(marker(&id)?).ok()?;
        (username.is_empty() || valid_user(&username)).then_some(Self { id, username })
    }

    pub fn destination(&self, alias: &str) -> String {
        if self.username.is_empty() {
            alias.to_owned()
        } else {
            format!("{}@{}", self.username, vitrine_target(alias).0)
        }
    }

    pub fn enable(self, cmd: &mut Command) -> bool {
        let Ok(listener) = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)) else {
            return false;
        };
        let Ok(addr) = listener.local_addr() else {
            return false;
        };
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        let mut random = [0u8; 32];
        if getrandom::fill(&mut random).is_err() || listener.set_nonblocking(true).is_err() {
            return false;
        }
        let token = format!("{:x}", Sha256::digest(random));
        cmd.env(ADDR, addr.port().to_string())
            .env(TOKEN, &token)
            .env("SSH_ASKPASS", exe)
            .env("SSH_ASKPASS_REQUIRE", "force");
        cmd.args([
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            "NumberOfPasswordPrompts=1",
            "-o",
            "KbdInteractiveAuthentication=no",
        ]);
        std::thread::spawn(move || {
            serve(listener, token, || {
                let item = entry(&self.id).ok()?;
                let (user, password) = read_login(&item, &self.username)?;
                (user.as_str() == self.username).then_some(password)
            })
        });
        true
    }
}

type Secrets = (Zeroizing<String>, Zeroizing<String>);

// The local wrapper answers a fresh challenge only for 'vitrine console'
// on the guest whose stable ID was recorded at save time. Text printed by
// the guest cannot opt an SSH fallback or an unrelated terminal into this.
pub(super) struct ConsoleLogin {
    id: String,
    binding: String,
    proof: std::vec::IntoIter<u8>,
    step: Step,
    until: Instant,
}

enum Step {
    Login,
    Loading(std::sync::mpsc::Receiver<Option<Secrets>>),
    Password(Zeroizing<String>),
    Done,
}

pub(super) fn login_prompt(line: &str) -> bool {
    let line = line.trim();
    let (host, prompt) = line.rsplit_once(' ').unwrap_or(("", line));
    (host.is_empty() || valid_user(host))
        && !host.eq_ignore_ascii_case("last")
        && prompt.eq_ignore_ascii_case("login:")
}

impl ConsoleLogin {
    pub fn arm(alias: &str, cmd: &mut Command) -> Option<Self> {
        let id = console_id(alias);
        let binding = std::fs::read_to_string(marker(&id)?).ok()?;
        Self::with_binding(id, binding, cmd)
    }

    fn with_binding(id: String, binding: String, cmd: &mut Command) -> Option<Self> {
        if !valid_user(&binding) {
            return None;
        }
        let mut random = [0; 32];
        getrandom::fill(&mut random).ok()?;
        let token = format!("{:x}", Sha256::digest(random));
        cmd.env("CELLIX_CONSOLE_GUEST", &binding)
            .env("CELLIX_CONSOLE_CHALLENGE", &token);
        let proof = format!("\x1b]777;cellix;1;login;{token}\x1b\\")
            .into_bytes()
            .into_iter();
        Some(Self {
            id,
            binding,
            proof,
            step: Step::Login,
            until: Instant::now() + Duration::from_secs(180),
        })
    }

    pub fn observe(&mut self, data: &[u8]) {
        // A prompt that changed while Keychain was open is no longer
        // the one the user approved, even if a similar line reappears.
        if !data.is_empty() && matches!(self.step, Step::Loading(_)) {
            self.step = Step::Done;
            return;
        }
        for &c in data {
            let Some(expected) = self.proof.next() else {
                break;
            };
            if c != expected {
                self.step = Step::Done;
                break;
            }
        }
    }

    pub fn expired(&self) -> bool {
        matches!(self.step, Step::Done) || Instant::now() >= self.until
    }

    pub fn button(&self, line: &str) -> Option<&'static str> {
        if self.expired() || self.proof.len() != 0 {
            return None;
        }
        match self.step {
            Step::Login if login_prompt(line) => Some("Send saved username"),
            Step::Loading(_) if login_prompt(line) => Some("Reading Keychain…"),
            Step::Password(_) if line.trim().eq_ignore_ascii_case("password:") => {
                Some("Send saved password")
            }
            _ => None,
        }
    }

    // Only the explicit username click reads the vault. Follow-up input,
    // a reconnect or a timeout drops the pending response and password.
    pub fn click(&mut self, ctx: &egui::Context, line: &str) -> Option<Zeroizing<String>> {
        self.button(line)?;
        match self.step {
            Step::Login => {
                let (tx, rx) = std::sync::mpsc::channel();
                let id = self.id.clone();
                let binding = self.binding.clone();
                let wake = ctx.clone();
                std::thread::spawn(move || {
                    let result = entry(&id).ok().and_then(|item| read_login(&item, &binding));
                    let _ = tx.send(result);
                    wake.request_repaint();
                });
                self.step = Step::Loading(rx);
                self.until = Instant::now() + Duration::from_secs(30);
                ctx.request_repaint_after(Duration::from_secs(30));
                None
            }
            Step::Password(_) => {
                let Step::Password(password) = std::mem::replace(&mut self.step, Step::Done) else {
                    unreachable!()
                };
                Some(password)
            }
            _ => None,
        }
    }

    pub fn poll(&mut self, line: &str) -> Result<Option<Zeroizing<String>>, &'static str> {
        let Step::Loading(rx) = &self.step else {
            return Ok(None);
        };
        if !login_prompt(line) || self.expired() {
            self.step = Step::Done;
            return Ok(None);
        }
        match rx.try_recv() {
            Ok(Some((username, password))) => {
                self.step = Step::Password(password);
                Ok(Some(username))
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => Ok(None),
            _ => {
                self.step = Step::Done;
                Err(
                    "Couldn’t read this guest’s login. Sign in manually or update it in Machine settings.",
                )
            }
        }
    }
}

#[cfg(all(test, unix))]
pub(super) fn fixture_login(machine: &str) {
    let id = console_id(machine);
    store_login(
        &marker(&id).unwrap(),
        &entry(&id).unwrap(),
        "vm-id",
        "guest",
        "test $ password",
    )
    .unwrap();
}

#[cfg(all(not(test), unix, feature = "visual"))]
impl ConsoleLogin {
    pub(super) fn preview(command: &mut Command) -> Self {
        Self::with_binding("preview".into(), "vm-id".into(), command).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_password_prompt_can_request_a_machine_scoped_secret() {
        assert!(!password_prompt("Verify host (yes/no)?"));
        assert!(!password_prompt("Passphrase for key: "));
        assert!(password_prompt("user@lab's password: "));
        assert_ne!(account("user@lab", true), account("user@lab", false));
        assert_eq!(vitrine_target("dev@Linux VM"), ("Linux VM", Some("dev")));
        assert_eq!(vitrine_target("/tmp/a@b.utm"), ("/tmp/a@b.utm", None));
    }
    #[test]
    fn askpass_ignores_wrong_token_then_redeems_only_once() {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = l.local_addr().unwrap();
        l.set_nonblocking(true).unwrap();
        let t = std::thread::spawn(move || {
            serve(l, "a".repeat(64), || Some(Zeroizing::new("fixture".into())))
        });
        for (byte, expected) in [(b'b', ""), (b'a', "fixture")] {
            let mut s = TcpStream::connect(addr).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            s.write_all(&[byte; 64]).unwrap();
            let mut reply = String::new();
            s.read_to_string(&mut reply).unwrap();
            assert_eq!(reply, expected);
        }
        // `serve` owned the listener and has returned, so the port no longer answers for this
        // secret. Connecting to it again proved nothing on a busy machine: another test's
        // listener can be given the same port at once, and CI's macOS runner did that.
        t.join().unwrap();
    }
    #[test]
    fn console_credentials_are_scoped_to_the_vm_and_can_be_replaced_and_forgotten() {
        let id = console_id("alice@Lab");
        assert_eq!(id, console_id("Lab"));
        assert_ne!(id, account("Lab", true));
        let path = marker(&id).unwrap();
        let item = entry(&id).unwrap();
        for (user, pass) in [
            ("me\nroot", "p"),
            ("me", "p\r\n"),
            ("-x", "pw"),
            ("dev", ""),
        ] {
            assert!(store_login(&path, &item, "vm-a", user, pass).is_err());
        }
        assert!(!path.exists());
        store_login(&path, &item, "vm-a", "guest", "pāss $'\\").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "vm-a");
        let (user, pass) = read_login(&item, "vm-a").unwrap();
        assert_eq!(user.as_str(), "guest");
        assert_eq!(pass.as_str(), "pāss $'\\");
        assert!(read_login(&item, "vm-b").is_none());
        assert!(read_login(&item, "").is_none());
        store_login(&path, &item, "vm-b", "test", "new").unwrap();
        assert!(read_login(&item, "vm-a").is_none());
        assert_eq!(read_login(&item, "vm-b").unwrap().0.as_str(), "test");
        forget(&path, &item).unwrap();
        assert!(!path.exists());
        assert!(item.get_password().is_err());
    }

    #[test]
    fn ssh_uses_the_named_account_for_ordinary_connections_and_guest_fallback_only() {
        for guest in [false, true] {
            let alias = "qa.example.org";
            let id = account(alias, guest);
            let path = marker(&id).unwrap();
            let item = entry(&id).unwrap();
            store_login(&path, &item, "orchard", "orchard", "test-pass").unwrap();
            let command = crate::bootstrap::transport(
                alias,
                guest,
                crate::bootstrap::Purpose::Folders,
                "pwd",
            )
            .unwrap();
            let args = command
                .get_args()
                .map(|a| a.to_str().unwrap())
                .collect::<Vec<_>>();
            if guest {
                assert_eq!(&args[4..7], &[alias, "orchard", "folders"]);
            } else {
                assert_eq!(args[args.len() - 2], "orchard@qa.example.org");
            }
            assert!(args.contains(&"StrictHostKeyChecking=yes"));
            assert!(!format!("{command:?}").contains("test-pass"));
            let env = command
                .get_envs()
                .filter_map(|(k, v)| Some((k.to_str()?, v?.to_str()?)))
                .collect::<std::collections::HashMap<_, _>>();
            let mut socket =
                TcpStream::connect((Ipv4Addr::LOCALHOST, env[ADDR].parse::<u16>().unwrap()))
                    .unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            socket.write_all(env[TOKEN].as_bytes()).unwrap();
            let mut reply = String::new();
            socket.read_to_string(&mut reply).unwrap();
            assert_eq!(reply, "test-pass");
            assert!(ConsoleLogin::arm(alias, &mut Command::new("mock")).is_none());
            forget(&path, &item).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn inspect_checks_the_guest_name_and_rejects_an_invalid_id() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("vitrine");
        crate::bootstrap::tests::executable(
            dir.path(),
            "vitrine",
            r#"
[ "$1" = inspect ] && [ "$2" = --json ] || exit 2
case "$3" in
    "Lab VM") echo '{"id":"VM-A"}' ;;
    "invalid") echo '{"id":"bad id"}' ;;
    *) echo '{"id":"VM-A"}'; exit 3 ;;
esac
"#,
        );
        assert_eq!(guest_id("Lab VM", &program).unwrap(), "vm-a");
        assert!(guest_id("invalid", &program).is_err());
        assert!(guest_id("missing", &program).is_err());
    }

    #[test]
    fn ssh_fields_save_the_pair_hide_the_password_and_forget_the_login() {
        use egui::{Event, PointerButton, RawInput, Rect, Shape, pos2, vec2};
        let ctx = egui::Context::default();
        let host = "forms.example.org";
        let bookmark = Bookmark {
            kind: Kind::Ssh,
            host: host.into(),
            ..Default::default()
        };
        let mut form = Form::default();
        let mut draw = |events| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(430., 400.))),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| form.show(ui, &bookmark));
            out.textures_delta.clear();
            out.shapes
                .into_iter()
                .filter_map(|s| match s.shape {
                    Shape::Text(t) => {
                        let text = t.galley.text();
                        assert!(!text.contains("secret-fixture"));
                        Some((text.to_owned(), t.pos + t.galley.rect.center().to_vec2()))
                    }
                    _ => None,
                })
                .collect::<std::collections::HashMap<_, _>>()
        };
        let mut click = |pos, text: &str| {
            draw(vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                draw(vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }]);
            }
            if !text.is_empty() {
                draw(vec![Event::Text(text.into())]);
            }
            draw(vec![])
        };
        let labels = click(pos2(400., 390.), "");
        let labels = click(labels["SSH account"], "alex");
        let labels = click(
            pos2(labels["Password"].x, labels["alex"].y),
            "secret-fixture",
        );
        let labels = click(labels["Save in Keychain"], "");
        assert!(labels.contains_key("Saved in Keychain"));
        let saved = SshLogin::saved(host, false).unwrap();
        assert_eq!(saved.destination(host), "alex@forms.example.org");
        let labels = click(labels["Forget login"], "");
        assert!(labels.contains_key("Save in Keychain"));
        assert!(SshLogin::saved(host, false).is_none());
    }

    #[test]
    fn legacy_ssh_passwords_keep_the_original_user_and_host() {
        let alias = "alex@old.example.org";
        let id = account(alias, false);
        let path = marker(&id).unwrap();
        std::fs::write(&path, "").unwrap();
        let item = entry(&id).unwrap();
        item.set_password("old").unwrap();
        let login = SshLogin::saved(alias, false).unwrap();
        assert_eq!(login.destination(alias), alias);
        assert_eq!(
            read_login(&item, &login.username).unwrap().1.as_str(),
            "old"
        );
        forget(&path, &item).unwrap();
    }

    #[test]
    fn an_unverified_or_changing_prompt_cannot_redeem_a_console_login() {
        let mut command = Command::new("mock");
        let mut login =
            ConsoleLogin::with_binding(console_id("Other"), "guest-id".into(), &mut command)
                .unwrap();
        login.observe(b"Untrusted login: ");
        assert!(login.expired());
        let mut login =
            ConsoleLogin::with_binding(console_id("Other"), "guest-id".into(), &mut command)
                .unwrap();
        let proof = login.proof.as_slice().to_vec();
        for c in proof {
            login.observe(&[c]);
        }
        for line in [
            "Password: ",
            "$ login: ",
            "sudo login: fred",
            "last login: yesterday",
            "Last login:",
            "Last login: today",
        ] {
            assert!(login.button(line).is_none());
        }
        assert_eq!(login.button("qa-host login: "), Some("Send saved username"));
        login.click(&egui::Context::default(), "qa-host login: ");
        login.observe(b"\r\nnew login:");
        assert!(login.expired());
        assert!(login.poll("new login:").unwrap().is_none());
    }
}
