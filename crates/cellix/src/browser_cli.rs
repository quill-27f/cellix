//! The browser client owns local paths and the dev server's argument vector.
//! Neither can come from web content or a connected window.
use base64::Engine;
use cellix_wire::browser::{Action, Verb};
use std::io::Write;
use std::process::ExitCode;

const HELP: &str = "cellix browser tabs | open URL | preview URL -- PROGRAM [ARG ...]
cellix browser [--tab ID] navigate URL | select | close | read | tree
cellix browser [--tab ID] find TEXT | click CSS | type CSS TEXT | fill CSS TEXT
cellix browser [--tab ID] scroll PIXELS | screenshot PATH | console | network

A tab ID comes from tabs or open. Without one you act on the visible tab.
Use CSS selectors from tree or find. Type appends and fill replaces.
Preview runs the command here until it exits. Use Ctrl+C to stop it.
The person must approve the site. Leave sign-ins and blocked sites to them.";

pub fn run(args: &[&str]) -> ExitCode {
    if matches!(args, [] | ["help" | "-h" | "--help"]) {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    let result = match args {
        ["preview", url, "--", command @ ..] if !command.is_empty() => preview(url, command),
        _ => perform(args),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("cellix browser: {reason}");
            ExitCode::FAILURE
        }
    }
}

fn parse<'a>(args: &[&'a str]) -> Result<(Action, Option<&'a str>), String> {
    let (tab, args) = match args {
        ["--tab", id, rest @ ..] => (Some(id.parse().map_err(|_| "Expected a tab number")?), rest),
        _ => (None, args),
    };
    let mut path = None;
    let verb = match args {
        ["tabs"] => Verb::Tabs,
        ["open", url] => Verb::Open { url: (*url).into() },
        ["navigate", url] => Verb::Navigate { url: (*url).into() },
        ["select"] => Verb::Select,
        ["close"] => Verb::Close,
        ["read"] => Verb::Read,
        ["tree"] => Verb::Tree,
        ["find", text] => Verb::Find {
            text: (*text).into(),
        },
        ["click", selector] => Verb::Click {
            selector: (*selector).into(),
        },
        ["type", selector, text] => Verb::Type {
            selector: (*selector).into(),
            text: (*text).into(),
        },
        ["fill", selector, text] => Verb::Fill {
            selector: (*selector).into(),
            text: (*text).into(),
        },
        ["scroll", pixels] => Verb::Scroll {
            pixels: pixels
                .parse()
                .map_err(|_| "Expected a signed pixel count")?,
        },
        ["screenshot", file] => {
            path = Some(*file);
            Verb::Screenshot
        }
        ["console"] => Verb::Console,
        ["network"] => Verb::Network,
        _ => return Err(HELP.into()),
    };
    let action = Action { tab, verb };
    action.validate()?;
    Ok((action, path))
}

fn perform(args: &[&str]) -> Result<(), String> {
    let (action, path) = parse(args)?;
    let message = format!(
        "browser {}",
        serde_json::to_string(&action).map_err(|e| e.to_string())?
    );
    let root = super::workspace_root(None).map_err(|e| e.to_string())?;
    let mut response = None;
    for workspace in cellix_agent::hook::workspaces(&root) {
        match cellix_agent::request(&workspace, &message) {
            Ok(reply) => {
                response = Some(reply);
                break;
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
                ) =>
            {
                continue;
            }
            // The window may have received this command. Never repeat an action.
            Err(e) => return Err(format!("Workspace did not answer ({e})")),
        }
    }
    let reply = response.ok_or("Open this workspace in Cellix first")?;
    if let Some(reason) = reply.strip_prefix("error: ") {
        return Err(reason.into());
    }
    let output: String = serde_json::from_str::<Result<String, String>>(&reply)
        .map_err(|_| "This workspace does not support browser commands")??;
    if let Some(path) = path {
        let png = base64::engine::general_purpose::STANDARD
            .decode(output)
            .map_err(|_| "Invalid browser image")?;
        if !png.starts_with(b"\x89PNG\r\n\x1a\n") || png.len() > 8 << 20 {
            return Err("Expected a PNG up to 8 MiB".into());
        }
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(path).map_err(|e| format!("{path}: {e}"))?;
        file.write_all(&png).map_err(|e| e.to_string())?;
        println!("{path}");
    } else {
        println!(
            "{}",
            output.replace(|c: char| c.is_control() && !matches!(c, '\n' | '\t'), "")
        );
    }
    Ok(())
}

fn preview(address: &str, command: &[&str]) -> Result<(), String> {
    use std::net::{SocketAddr, TcpStream};
    use std::time::{Duration, Instant};
    cellix_wire::browser::site(address)?;
    let url = url::Url::parse(address).map_err(|e| e.to_string())?;
    let ip = match url.host() {
        Some(url::Host::Ipv4(addr)) if addr.is_loopback() => std::net::IpAddr::V4(addr),
        Some(url::Host::Ipv6(addr)) if addr.is_loopback() => std::net::IpAddr::V6(addr),
        Some(url::Host::Domain("localhost")) => std::net::Ipv4Addr::LOCALHOST.into(),
        _ => return Err("Use a localhost preview address".into()),
    };
    let socket = SocketAddr::new(ip, url.port_or_known_default().ok_or("Missing port")?);
    let ready = || TcpStream::connect_timeout(&socket, Duration::from_millis(100)).is_ok();
    if ready() {
        return Err(
            "That port is already in use. Open the running server with cellix browser open".into(),
        );
    }
    let mut child = std::process::Command::new(command[0])
        .args(&command[1..])
        .spawn()
        .map_err(|e| e.to_string())?;
    eprintln!("Waiting for the preview at {socket}. Ctrl+C stops it.");
    let end = Instant::now() + Duration::from_secs(30);
    let result = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return Err(format!("Preview exited before it was ready ({status})"));
        }
        if ready() {
            break perform(&["open", address]);
        }
        if Instant::now() >= end {
            break Err(format!(
                "Preview did not listen on {socket} within 30 seconds"
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    result?;
    if !status.success() {
        return Err(format!("Preview exited ({status})"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn browser_commands_keep_file_paths_and_programs_off_the_wire() {
        let (action, path) = parse(&["--tab", "17", "screenshot", "/tmp/local.png"]).unwrap();
        assert_eq!(action.tab, Some(17));
        assert_eq!(path, Some("/tmp/local.png"));
        assert!(!serde_json::to_string(&action).unwrap().contains("/tmp"));
        assert!(parse(&["eval", "1"]).is_err());
        assert!(parse(&["--tab", "0", "read"]).is_err());
        assert!(parse(&["open", "https://login.example.com/"]).is_err());
        assert!(parse(&["preview", "http://localhost:3000", "--", "program"]).is_err());
        assert_eq!(
            parse(&["fill", "#a", "one\ntwo"]).unwrap().0.verb,
            Verb::Fill {
                selector: "#a".into(),
                text: "one\ntwo".into()
            }
        );
    }
}
