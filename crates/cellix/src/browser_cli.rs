//! The browser client owns local paths and the dev server's argument vector.
//! Neither can come from web content or a connected window.
use base64::Engine;
use cellix_wire::browser::{
    Action, Verb,
    computer::{Button, Input, modifiers},
};
use std::io::Write;
use std::process::ExitCode;

const HELP: &str = "cellix browser tabs | open URL | preview URL -- PROGRAM [ARG ...]
cellix browser [--tab ID] navigate URL | select | close | back | forward
cellix browser [--tab ID] screenshot PATH | zoom X0 Y0 X1 Y1 PATH
cellix browser [--tab ID] click X Y [--button left|middle|right] [--count 1|2|3] [--modifiers cmd,shift]
cellix browser [--tab ID] hover X Y | drag X0 Y0 X1 Y1 | scroll X Y DX DY
cellix browser [--tab ID] type TEXT | key CHORD | wait SECONDS
cellix browser [--tab ID] read | tree [--interactive] | find TEXT | console | network
cellix browser [--tab ID] click REF | type REF TEXT | form-input REF TEXT

Take a screenshot, act in viewport CSS pixels, then check the next screenshot.
Use a reference from tree or find when needed. Type appends and form-input replaces.
A tab ID comes from tabs or open. Without one you act on the visible tab.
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

fn point(x: &str, y: &str) -> Result<[u32; 2], &'static str> {
    let why = "Expected X Y in CSS pixels";
    Ok([x.parse().map_err(|_| why)?, y.parse().map_err(|_| why)?])
}

fn click(x: &str, y: &str, mut options: &[&str]) -> Result<Input, &'static str> {
    let (mut button, mut count, mut held) = (Button::Left, 1, 0);
    while let [flag, value, rest @ ..] = options {
        match *flag {
            "--button" => {
                button = match *value {
                    "left" => Button::Left,
                    "right" => Button::Right,
                    "middle" => Button::Middle,
                    _ => return Err("Use left, right or middle"),
                }
            }
            "--count" => count = value.parse().map_err(|_| "Use 1, 2 or 3 clicks")?,
            "--modifiers" => held = modifiers(value.split(','))?,
            _ => return Err("Unknown click option"),
        };
        options = rest;
    }
    if !options.is_empty() {
        return Err("Missing click option value");
    }
    Ok(Input::Click {
        at: point(x, y)?,
        button,
        count,
        modifiers: held,
    })
}

fn computer<'a>(args: &[&'a str], path: &mut Option<&'a str>) -> Result<Input, &'static str> {
    Ok(match args {
        ["back"] => Input::Back,
        ["forward"] => Input::Forward,
        ["tree", "--interactive"] => Input::InteractiveTree,
        ["click", x, y, options @ ..] => click(x, y, options)?,
        ["hover", x, y] => Input::Hover { at: point(x, y)? },
        ["drag", x, y, xx, yy] => Input::Drag {
            from: point(x, y)?,
            to: point(xx, yy)?,
        },
        ["scroll", x, y, dx, dy] => Input::Scroll {
            at: point(x, y)?,
            dx: dx.parse().map_err(|_| "Expected horizontal pixels")?,
            dy: dy.parse().map_err(|_| "Expected vertical pixels")?,
        },
        ["type", text] => Input::Type {
            text: (*text).into(),
        },
        ["key", key] => Input::Key {
            chord: (*key).into(),
        },
        ["wait", seconds] => {
            let seconds: f64 = seconds.parse().map_err(|_| "Expected seconds")?;
            if !(0.0..=10.0).contains(&seconds) {
                return Err("Wait for up to 10 seconds");
            }
            Input::Wait {
                millis: (seconds * 1000.).round() as u32,
            }
        }
        ["zoom", x, y, xx, yy, file] => {
            *path = Some(file);
            Input::Zoom {
                from: point(x, y)?,
                to: point(xx, yy)?,
            }
        }
        _ => return Err(HELP),
    })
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
        ["fill" | "form-input", selector, text] => Verb::Fill {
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
        _ => Verb::Computer {
            input: computer(args, &mut path)?,
        },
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
        if png.len() < 24 || !png.starts_with(b"\x89PNG\r\n\x1a\n") || png.len() > 8 << 20 {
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
        let width = u32::from_be_bytes(png[16..20].try_into().unwrap());
        let height = u32::from_be_bytes(png[20..24].try_into().unwrap());
        let scale = if matches!(
            action.verb,
            Verb::Computer {
                input: Input::Zoom { .. }
            }
        ) {
            2
        } else {
            1
        };
        println!(
            "{path}  {} × {} CSS px  ({width} × {height} PNG)",
            width / scale,
            height / scale
        );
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
    fn computer_use_validates_click_options_and_keeps_crops_local() {
        let (click, _) = parse(&[
            "click",
            "19",
            "70",
            "--count",
            "2",
            "--modifiers",
            "cmd,shift",
            "--button",
            "right",
        ])
        .unwrap();
        assert_eq!(
            click.verb,
            Verb::Computer {
                input: Input::Click {
                    at: [19, 70],
                    count: 2,
                    modifiers: 12,
                    button: Button::Right
                }
            }
        );
        let (crop, path) = parse(&["zoom", "0", "0", "128", "96", "/tmp/private.png"]).unwrap();
        assert_eq!(path, Some("/tmp/private.png"));
        let bytes = cellix_wire::encode(&crop).unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains("private"));
        assert_eq!(cellix_wire::decode::<Action>(&bytes).unwrap(), crop);
        for bad in [
            &["click", "1", "2", "--button", "wheel"][..],
            &["click", "4", "5", "--count", "4"],
            &["click", "1", "2", "--modifiers", "bad"],
            &["zoom", "2", "5", "1", "6", "image"],
            &["wait", "NaN"],
            &["wait", "11"],
            &["hover", "-1", "9"],
            &["drag", "1", "1", "99999999", "0"],
            &["scroll", "0", "0", "0", "-2147483648"],
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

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
