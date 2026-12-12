//! Store secrets in the OS vault. Only an OpenSSH password request can redeem
//! the one-use capability created for a verified-host connection attempt.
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
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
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
fn marker(id: &str) -> Option<std::path::PathBuf> {
    let d = directories::ProjectDirs::from("dev", "Cellix", "Cellix Desktop")?;
    Some(
        d.config_dir()
            .join("logins")
            .join(format!("{:x}", Sha256::digest(id.as_bytes()))),
    )
}
fn entry(id: &str) -> keyring::Result<keyring::Entry> {
    keyring::Entry::new("dev.cellix.desktop.ssh", id)
}
fn update(id: &str, secret: Option<&str>) -> Result<(), String> {
    let path = marker(id).ok_or("No settings directory")?;
    let item = entry(id).map_err(|_| "Credential store unavailable")?;
    if let Some(password) = secret {
        if password.is_empty() || password.contains(['\n', '\r', '\0']) {
            return Err("Use a single-line password.".into());
        }
        std::fs::create_dir_all(path.parent().unwrap())
            .map_err(|_| "Cannot create login directory")?;
        item.set_password(password)
            .map_err(|_| "Could not save password. Check your system keychain.")?;
        std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(path)
            .map_err(|_| "Login saved but could not enable it.")?;
    } else {
        match item.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => {}
            Err(_) => return Err("Cannot remove login from the system keychain.".into()),
        }
        if path.exists() {
            std::fs::remove_file(path).map_err(|_| "Could not remove login preference")?;
        }
    }
    Ok(())
}

#[derive(Default)]
pub struct Form {
    password: Zeroizing<String>,
    id: String,
    notice: String,
}
impl Form {
    pub fn show(&mut self, ui: &mut egui::Ui, b: &Bookmark) {
        let id = account(&b.host, b.kind == Kind::Vitrine);
        if self.id != id {
            *self = Self {
                id,
                ..Default::default()
            };
        }
        let saved = marker(&self.id).is_some_and(|p| p.is_file());
        ui.add_space(6.);
        let label = if saved {
            "SSH password · saved"
        } else {
            "SSH password · optional"
        };
        ui.collapsing(label, |ui| {
            ui.weak("Save for this account in the system keychain after verifying the SSH host. Console logins stay manual.");
            let input = crate::style::single_line(&mut self.password)
                .password(true)
                .hint_text("Password")
                .desired_width(f32::INFINITY);
            ui.add(input);
            ui.horizontal_wrapped(|ui| {
                let enabled = !self.password.is_empty() && !b.host.trim().is_empty();
                if ui.add_enabled(enabled, egui::Button::new("Save in keychain")).clicked() {
                    let password = std::mem::take(&mut self.password);
                    self.notice = update(&self.id, Some(&password))
                        .map_or_else(|e| e, |_| "Saved for this machine.".into());
                }
                if saved && ui.button("Forget password").clicked() {
                    self.password = Default::default();
                    self.notice = update(&self.id, None)
                        .map_or_else(|e| e, |_| "Password removed.".into());
                }
            });
            if !self.notice.is_empty() {
                ui.label(&self.notice);
            }
        });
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
pub fn ssh(cmd: &mut Command, alias: &str, vitrine: bool) -> bool {
    let id = account(alias, vitrine);
    if !marker(&id).is_some_and(|p| p.is_file()) {
        return false;
    }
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
            entry(&id).ok()?.get_password().ok().map(Zeroizing::new)
        })
    });
    true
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
        t.join().unwrap();
        assert!(TcpStream::connect(addr).is_err());
    }
}
