//! The browser client owns local paths and the dev server's argument vector.
//! Neither can come from web content or a connected window.
use base64::Engine;
use cellix_wire::browser::{
    Action, Verb,
    computer::{Audit, Button, Capture, Emulation, Input, modifiers},
};
use std::io::Write;
use std::process::ExitCode;

mod sweep;

const HELP: &str = "cellix browser tabs | open URL | preview URL -- PROGRAM [ARG ...]
cellix browser [--tab ID] navigate URL | select | close | back | forward
cellix browser [--tab ID] screenshot PATH | zoom X0 Y0 X1 Y1 PATH
cellix browser [--tab ID] click X Y [--button left|middle|right] [--count 1|2|3] [--modifiers cmd,shift]
cellix browser [--tab ID] hover X Y | drag X0 Y0 X1 Y1 | scroll X Y DX DY
cellix browser [--tab ID] type TEXT | key CHORD | wait SECONDS
cellix browser [--tab ID] emulate size W H [--dpr N] [--mobile] [--touch] | scheme light|dark
cellix browser [--tab ID] emulate motion|forced-colors|print on|off | cpu N | offline
cellix browser [--tab ID] emulate network LATENCY_MS DOWN_BPS UP_BPS | geo LAT LON
cellix browser [--tab ID] emulate timezone ID | locale TAG | reset
cellix browser [--tab ID] capture full PATH | capture element SELECTOR PATH
cellix browser [--tab ID] audit failures | layout | axe
cellix browser sweep URL --out DIR [--sizes 390x844,768x1024,1280x800] [--schemes light,dark]
cellix browser [--tab ID] read | tree [--interactive] | find TEXT | console | network
cellix browser [--tab ID] click REF | type REF TEXT | form-input REF TEXT

Take a screenshot, act in viewport CSS pixels, then check the next screenshot.
Emulation stays on the tab, through clicks and scrolls, until reset or the tab closes; the
tab shows an Emulating line with a Clear button. Sweep opens a tab, takes a full-page picture
per size and scheme, writes DIR/manifest.json, and reports a failed cell alone.
Audit failures lists console errors, exceptions and failed requests; audit layout says what
sticks out past the emulated width, the layout shift and the load timings, and audit axe
runs axe-core and gives each finding's place on the page.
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
        ["sweep", url, options @ ..] => sweep::run(url, options),
        _ => perform(args),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("cellix browser: {reason}");
            if reason.contains(cellix_wire::browser::QUESTION_UP) {
                ExitCode::from(cellix_wire::browser::QUESTION_UP_EXIT)
            } else {
                ExitCode::FAILURE
            }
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

fn number<T: std::str::FromStr>(value: &str, what: &'static str) -> Result<T, &'static str> {
    value.parse().map_err(|_| what)
}

fn on_off(value: &str) -> Result<bool, &'static str> {
    match value {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err("Use on or off"),
    }
}

/// Decimal degrees to millionths, which keeps the wire's integers exact.
fn millionths(value: &str) -> Result<i32, &'static str> {
    let degrees: f64 = number(value, "Expected degrees, like 51.5074")?;
    if !degrees.is_finite() || degrees.abs() > 180. {
        return Err("Expected degrees, like 51.5074");
    }
    Ok((degrees * 1e6).round() as i32)
}

fn emulation(args: &[&str]) -> Result<Emulation, &'static str> {
    Ok(match args {
        ["size", width, height, options @ ..] => {
            let (mut dpr, mut mobile, mut touch) = (100, false, false);
            let mut options = options;
            while let [flag, rest @ ..] = options {
                match *flag {
                    "--mobile" => mobile = true,
                    "--touch" => touch = true,
                    "--dpr" => {
                        let [value, rest @ ..] = rest else {
                            return Err("Missing --dpr value");
                        };
                        let ratio: f64 = number(value, "Expected a pixel ratio, like 3")?;
                        if !(0.5..=5.).contains(&ratio) {
                            return Err("Use a pixel ratio from 0.5 to 5");
                        }
                        dpr = (ratio * 100.).round() as u16;
                        options = rest;
                        continue;
                    }
                    _ => return Err("Unknown size option"),
                }
                options = rest;
            }
            Emulation::Viewport {
                width: number(width, "Expected a width in CSS pixels")?,
                height: number(height, "Expected a height in CSS pixels")?,
                dpr,
                mobile,
                touch,
            }
        }
        ["scheme", "dark"] => Emulation::ColorScheme { dark: true },
        ["scheme", "light"] => Emulation::ColorScheme { dark: false },
        ["motion", value] => Emulation::ReducedMotion { on: on_off(value)? },
        ["forced-colors", value] => Emulation::ForcedColors { on: on_off(value)? },
        ["print", value] => Emulation::Print { on: on_off(value)? },
        ["cpu", rate] => Emulation::Cpu {
            rate: number(rate, "Expected a slowdown from 1 to 20")?,
        },
        ["offline"] => Emulation::Network {
            offline: true,
            latency: 0,
            down: 0,
            up: 0,
        },
        ["network", latency, down, up] => Emulation::Network {
            offline: false,
            latency: number(latency, "Expected latency in milliseconds")?,
            down: number(down, "Expected bytes a second")?,
            up: number(up, "Expected bytes a second")?,
        },
        ["geo", lat, lon] => Emulation::Geo {
            lat: millionths(lat)?,
            lon: millionths(lon)?,
        },
        ["timezone", id] => Emulation::Timezone { id: (*id).into() },
        ["locale", tag] => Emulation::Locale { tag: (*tag).into() },
        ["reset"] => Emulation::Reset,
        _ => return Err(HELP),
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
        ["emulate", what @ ..] => Input::Emulate {
            emulation: emulation(what)?,
        },
        ["capture", "full", file] => {
            *path = Some(file);
            Input::Capture {
                capture: Capture::Full,
            }
        }
        ["capture", "element", selector, file] => {
            *path = Some(file);
            Input::Capture {
                capture: Capture::Element {
                    selector: (*selector).into(),
                },
            }
        }
        ["audit", "failures"] => Input::Audit {
            audit: Audit::Failures,
        },
        ["audit", "layout"] => Input::Audit {
            audit: Audit::Layout,
        },
        ["audit", "axe"] => Input::Audit { audit: Audit::Axe },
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
    let output = send(&action)?;
    if let Some(path) = path {
        println!("{}", save(path, &output, &action)?);
    } else {
        println!(
            "{}",
            output.replace(|c: char| c.is_control() && !matches!(c, '\n' | '\t'), "")
        );
    }
    Ok(())
}

/// One action to the workspace, and what the page answered.
fn send(action: &Action) -> Result<String, String> {
    let message = format!(
        "browser {}",
        serde_json::to_string(action).map_err(|e| e.to_string())?
    );
    let root = super::workspace_root(None).map_err(|e| e.to_string())?;
    let mut response = None;
    for workspace in cellix_agent::hook::sockets(&root) {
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
    serde_json::from_str::<Result<String, String>>(&reply)
        .map_err(|_| "This workspace does not support browser commands")?
}

/// A picture the page sent, written to a file only the person can read; the line says its size.
fn save(path: &str, output: &str, action: &Action) -> Result<String, String> {
    save_to(path, output, action, false)
}

/// Writes a file only the person can read, by a new file renamed into place, so a link left at
/// `path` is replaced and never followed. With `replace` off an existing file is an error.
fn write_private(path: &str, bytes: &[u8], replace: bool) -> Result<(), String> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    if !replace {
        let mut file = options.open(path).map_err(|e| format!("{path}: {e}"))?;
        return file.write_all(bytes).map_err(|e| e.to_string());
    }
    let temp = format!("{path}.{}.part", std::process::id());
    let _ = std::fs::remove_file(&temp);
    let mut file = options.open(&temp).map_err(|e| format!("{temp}: {e}"))?;
    let written = file
        .write_all(bytes)
        .and_then(|()| std::fs::rename(&temp, path));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&temp);
        return Err(format!("{path}: {e}"));
    }
    Ok(())
}

fn save_to(path: &str, output: &str, action: &Action, replace: bool) -> Result<String, String> {
    let png = base64::engine::general_purpose::STANDARD
        .decode(output)
        .map_err(|_| "Invalid browser image")?;
    if png.len() < 24 || !png.starts_with(b"\x89PNG\r\n\x1a\n") || png.len() > 8 << 20 {
        return Err("Expected a PNG up to 8 MiB".into());
    }
    write_private(path, &png, replace)?;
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
    Ok(format!(
        "{path}  {} × {} CSS px  ({width} × {height} PNG)",
        width / scale,
        height / scale
    ))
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
    fn emulate_and_capture_commands_become_the_wire_verbs() {
        let verb = |args: &[&str]| parse(args).unwrap().0.verb;
        assert_eq!(
            verb(&[
                "emulate", "size", "390", "844", "--dpr", "3", "--mobile", "--touch"
            ]),
            Verb::Computer {
                input: Input::Emulate {
                    emulation: Emulation::Viewport {
                        width: 390,
                        height: 844,
                        dpr: 300,
                        mobile: true,
                        touch: true
                    }
                }
            }
        );
        assert_eq!(
            verb(&["emulate", "scheme", "dark"]),
            Verb::Computer {
                input: Input::Emulate {
                    emulation: Emulation::ColorScheme { dark: true }
                }
            }
        );
        assert_eq!(
            verb(&["emulate", "geo", "-33.8688", "151.2093"]),
            Verb::Computer {
                input: Input::Emulate {
                    emulation: Emulation::Geo {
                        lat: -33_868_800,
                        lon: 151_209_300
                    }
                }
            }
        );
        let (shot, path) = parse(&["capture", "element", "#cart", "/tmp/cart.png"]).unwrap();
        assert_eq!(path, Some("/tmp/cart.png"));
        assert_eq!(
            shot.verb,
            Verb::Computer {
                input: Input::Capture {
                    capture: Capture::Element {
                        selector: "#cart".into()
                    }
                }
            }
        );
        assert!(!serde_json::to_string(&shot).unwrap().contains("/tmp"));
        for bad in [
            &["emulate", "size", "0", "800"][..],
            &["emulate", "size", "390", "844", "--dpr", "9"],
            &["emulate", "scheme", "sepia"],
            &["emulate", "geo", "91", "0"],
            &["emulate", "cpu", "99"],
            &["emulate", "print", "maybe"],
            &["capture", "full"],
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

    /// The recipe agents are given names only commands this CLI has.
    #[test]
    fn the_page_check_recipe_names_only_commands_the_cli_has() {
        for phrase in [
            "sweep URL --out DIR",
            "--sizes",
            "--schemes",
            "audit failures",
            "audit layout",
            "audit axe",
            "capture full PATH",
            "capture element SELECTOR PATH",
            "--interactive",
            "form-input REF TEXT",
        ] {
            assert!(HELP.contains(phrase), "the help lacks {phrase}");
            assert!(
                cellix::plugin::BROWSER_SKILL.contains(phrase),
                "the recipe lacks {phrase}"
            );
        }
    }

    #[test]
    fn audit_commands_become_the_wire_verbs() {
        for (word, audit) in [
            ("failures", Audit::Failures),
            ("layout", Audit::Layout),
            ("axe", Audit::Axe),
        ] {
            let (action, path) = parse(&["audit", word]).unwrap();
            assert_eq!(path, None);
            assert_eq!(
                action.verb,
                Verb::Computer {
                    input: Input::Audit { audit }
                }
            );
        }
        assert!(parse(&["audit", "axe-everything"]).is_err());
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
