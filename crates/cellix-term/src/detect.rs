use std::io::{self, Write};
use std::process::Command;
#[cfg(unix)]
use std::time::{Duration, Instant};

use crate::files::TileFiles;
use crate::probe::{Env, Multiplexer};

const QUERY_ID: u32 = 31;
/// The answer to whether the terminal takes a tile as a file.
const FILE_QUERY_ID: u32 = 32;
#[cfg(unix)]
const REPLY_TIMEOUT: Duration = Duration::from_millis(250);
/// Terminals known to speak Kitty graphics, for when tmux hides the terminal from us.
const KITTY_TERMINALS: [&str; 3] = ["ghostty", "kitty", "wezterm"];

fn tmux_output(args: &[&str]) -> Option<String> {
    let output = Command::new("tmux").args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
}

struct Reply {
    kitty: bool,
    cell: Option<(usize, usize)>,
    cell_closed: bool,
    pixel_mouse: bool,
    paste_events: bool,
    light: Option<bool>,
    background: Option<(u8, u8, u8)>,
    /// It said it took the file it was asked about.
    files: bool,
}

/// Where the questions go.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asking {
    /// The terminal itself.
    Terminal,
    /// tmux, which answers for the terminal from what it knows.
    Tmux,
    /// tmux, with passthrough, so the cell size can be asked of the terminal outside it.
    TmuxPassthrough,
}

/// What to ask a terminal. The graphics query goes only where it reaches the terminal
/// itself: tmux takes that kind of sequence as a window title and shows it in its status bar.
/// tmux makes up a cell size when its own terminal gives none (16 by 32, over a console), and
/// images sized for that are letterboxed, so with passthrough the cell size goes past it.
/// `files` is the question whether it takes a tile as a file, asked of the terminal itself.
#[cfg(any(unix, test))]
fn questions(asking: Asking, files: &str) -> String {
    let (cell, graphics) = match asking {
        // Whether it has paste events is asked with the graphics: only the terminal itself
        // can say, and only it would send them.
        Asking::Terminal => (
            "\x1b[16t".to_string(),
            format!(
                "\x1b_Gi={QUERY_ID},s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\{files}{}",
                crate::clipboard::ASK_PASTE_EVENTS
            ),
        ),
        Asking::Tmux => (String::new(), String::new()),
        Asking::TmuxPassthrough => ("\x1bPtmux;\x1b\x1b[16t\x1b\\".to_string(), String::new()),
    };
    format!(
        "{}{cell}\x1b[?1016$p{graphics}\x1b[c",
        background_question(asking)
    )
}

/// The question about the background. Inside tmux with passthrough it goes to the terminal
/// itself too: tmux keeps that answer rather than passing it on, but it's how tmux learns the
/// terminal's colour has changed since the client attached, so tmux's own answer, asked
/// afterwards, is current. It comes ahead of the cell size, which the terminal answers next and
/// tmux does pass on, so that answer arriving means tmux has the new colour.
fn background_question(asking: Asking) -> &'static str {
    match asking {
        Asking::TmuxPassthrough => "\x1bPtmux;\x1b\x1b]11;?\x07\x1b\\",
        Asking::Terminal | Asking::Tmux => "\x1b]11;?\x1b\\",
    }
}

/// tmux's own answer about the background, asked once the terminal has told it.
const ASK_TMUX_BACKGROUND: &str = "\x1b]11;?\x1b\\\x1b[c";

/// Asks the terminal for its background again, as when Cellix comes back into focus: it may
/// have turned from light to dark since Cellix started. Must run in raw mode, between reads
/// of input. Gives whether it's light, and its colour, when the terminal said.
pub fn background(multiplexer: Multiplexer, passthrough: bool) -> Option<(bool, (u8, u8, u8))> {
    let asking = match multiplexer {
        Multiplexer::Tmux if passthrough => Asking::TmuxPassthrough,
        Multiplexer::Tmux => Asking::Tmux,
        Multiplexer::None | Multiplexer::Zellij => Asking::Terminal,
    };
    let mut out = io::stdout();
    let reply = if asking == Asking::TmuxPassthrough {
        let refresh = format!(
            "{}\x1bPtmux;\x1b\x1b[16t\x1b\\\x1b[c",
            background_question(asking)
        );
        ask_for(&mut out, &refresh, asking, |reply| {
            parse_cell_size(reply).is_some()
        })
        .ok()?;
        ask_for(&mut out, ASK_TMUX_BACKGROUND, Asking::Tmux, |_| true).ok()?
    } else {
        let question = format!("{}\x1b[c", background_question(asking));
        ask_for(&mut out, &question, asking, |reply| {
            parse_background(reply).is_some()
        })
        .ok()?
    };
    colour_in(&reply)
}

/// Whether the background an answer that came after its wait gives is light, and its colour,
/// from the `rgb:…` that `Replies::take_background` hands over.
pub fn background_in(answer: &[u8]) -> Option<(bool, (u8, u8, u8))> {
    colour_in(&[b"]11;".as_slice(), answer].concat())
}

fn colour_in(reply: &[u8]) -> Option<(bool, (u8, u8, u8))> {
    let light = parse_background_is_light(reply)?;
    let (r, g, b) = parse_background(reply)?;
    let byte = |channel: f32| (channel * 255.0).round() as u8;
    Some((light, (byte(r), byte(g), byte(b))))
}

/// Asks the terminal how big a cell is, in pixels, as (width, height): what it says is
/// exact, where the window's pixels over its cells is a guess that takes its padding, and a
/// tab bar some terminals count, for part of every row. Asked when the window's size has
/// settled after a change. Must run in raw mode, between reads of input. `None` when the
/// terminal doesn't say, or under tmux without passthrough, which would answer for itself.
pub fn cell_size(multiplexer: Multiplexer, passthrough: bool) -> Option<(usize, usize)> {
    let (question, asking) = match multiplexer {
        Multiplexer::Tmux if passthrough => (
            "\x1bPtmux;\x1b\x1b[16t\x1b\\\x1b[c",
            Asking::TmuxPassthrough,
        ),
        Multiplexer::Tmux => return None,
        Multiplexer::None | Multiplexer::Zellij => ("\x1b[16t\x1b[c", Asking::Terminal),
    };
    let mut out = io::stdout();
    let reply = ask_for(&mut out, question, asking, |reply| {
        asking != Asking::TmuxPassthrough || parse_cell_size(reply).is_some()
    })
    .ok()?;
    parse_cell_size(&reply)
}

/// Asks for the cell size and for Kitty graphics, then device attributes, which every
/// terminal answers, so a terminal without graphics doesn't cost the full timeout.
/// Expects raw mode. `files` is asked as well, where it isn't empty.
fn query_terminal(out: &mut impl Write, asking: Asking, files: &str) -> io::Result<Reply> {
    let mut reply = ask(out, asking, files)?;
    if asking == Asking::TmuxPassthrough {
        // The terminal told tmux its colour; now tmux's answer is current.
        reply.extend(ask_for(out, ASK_TMUX_BACKGROUND, Asking::Tmux, |_| true)?);
    }
    Ok(Reply {
        kitty: reply_has(&reply, format!("_Gi={QUERY_ID};OK").as_bytes()),
        cell: parse_cell_size(&reply),
        cell_closed: cell_closed(&reply),
        pixel_mouse: reply_has(&reply, b"?1016;1$y") || reply_has(&reply, b"?1016;2$y"),
        paste_events: crate::clipboard::has_paste_events(&reply),
        light: parse_background_is_light(&reply),
        background: parse_background(&reply).map(|(r, g, b)| {
            let byte = |channel: f32| (channel * 255.0).round() as u8;
            (byte(r), byte(g), byte(b))
        }),
        files: reply_has(&reply, format!("_Gi={FILE_QUERY_ID};OK").as_bytes()),
    })
}

/// A Windows console hands its input over as key events, not bytes to poll, so nothing is
/// asked there: Cellix starts on the cell tier with its own colours, and nothing the terminal
/// would answer is left to arrive as keys.
#[cfg(not(unix))]
fn ask(_out: &mut impl Write, _asking: Asking, _files: &str) -> io::Result<Vec<u8>> {
    Ok(Vec::new())
}

#[cfg(not(unix))]
fn ask_for(
    _out: &mut impl Write,
    _question: &str,
    _asking: Asking,
    _done: impl Fn(&[u8]) -> bool,
) -> io::Result<Vec<u8>> {
    Ok(Vec::new())
}

/// Writes the questions and reads the replies until device attributes, or the timeout.
#[cfg(unix)]
fn ask(out: &mut impl Write, asking: Asking, files: &str) -> io::Result<Vec<u8>> {
    let outside = asking == Asking::TmuxPassthrough;
    ask_for(out, &questions(asking, files), asking, |reply| {
        !outside || parse_cell_size(reply).is_some()
    })
}

/// Writes `question`, which ends by asking for device attributes, and reads the replies
/// until those come and `done` is satisfied, or the timeout. What comes after that is read by
/// the loop, which drops it as answers (`replies.rs`): so a wait that runs out says so, with how
/// far into an answer it read. So does one asked while an earlier question's answers may still
/// come, since those may be what it read, and its own then come after it.
#[cfg(unix)]
fn ask_for(
    out: &mut impl Write,
    question: &str,
    asking: Asking,
    done: impl Fn(&[u8]) -> bool,
) -> io::Result<Vec<u8>> {
    let owing = crate::replies::owing(Instant::now());
    let mut read = crate::replies::Read::default();
    let reply = read_answers(out, question, asking, done, &mut read);
    if !matches!(reply, Ok((_, true))) || owing {
        crate::replies::owe(&read);
    }
    reply.map(|(reply, _)| reply)
}

/// The wait itself: the replies, and whether they were all there.
#[cfg(unix)]
fn read_answers(
    out: &mut impl Write,
    question: &str,
    asking: Asking,
    done: impl Fn(&[u8]) -> bool,
    read: &mut crate::replies::Read,
) -> io::Result<(Vec<u8>, bool)> {
    write!(out, "{question}")?;
    out.flush()?;
    // tmux answers device attributes at once, but the terminal outside answers through it a
    // round trip later, so that answer is waited for too, a little longer.
    let outside = asking == Asking::TmuxPassthrough;
    let timeout = if outside {
        REPLY_TIMEOUT * 3
    } else {
        REPLY_TIMEOUT
    };
    let deadline = Instant::now() + timeout;
    let mut reply = Vec::new();
    let mut buf = [0u8; 256];
    while Instant::now() < deadline {
        let left = deadline.saturating_duration_since(Instant::now());
        let mut pollfd = libc::pollfd {
            fd: libc::STDIN_FILENO,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: pollfd is a valid, exclusively borrowed array of one element.
        let ready = unsafe { libc::poll(&mut pollfd, 1, left.as_millis() as libc::c_int) };
        if ready <= 0 {
            break;
        }
        // SAFETY: buf is valid for writes of buf.len() bytes.
        let n = unsafe { libc::read(libc::STDIN_FILENO, buf.as_mut_ptr().cast(), buf.len()) };
        if n <= 0 {
            break;
        }
        reply.extend_from_slice(&buf[..n as usize]);
        read.feed(&buf[..n as usize]);
        if ends_device_attributes(&reply) && done(&reply) {
            return Ok((reply, true));
        }
    }
    Ok((reply, false))
}

fn parse_background_is_light(reply: &[u8]) -> Option<bool> {
    let (r, g, b) = parse_background(reply)?;
    Some(0.2126 * r + 0.7152 * g + 0.0722 * b > 0.5)
}

/// Reads `ESC ] 11 ; rgb:RRRR/GGGG/BBBB`, as fractions of full brightness. The last such
/// answer: one before it may be an earlier question's, come late.
fn parse_background(reply: &[u8]) -> Option<(f32, f32, f32)> {
    let needle = b"]11;rgb:";
    let start = reply.windows(needle.len()).rposition(|w| w == needle)? + needle.len();
    let rest = std::str::from_utf8(&reply[start..]).ok()?;
    let mut channels = rest.split(['/', '\x1b', '\x07']).take(3).map(|part| {
        let digits = part.len().clamp(1, 4) as u32;
        u32::from_str_radix(part, 16)
            .ok()
            .map(|v| v as f32 / (16f32.powi(digits as i32) - 1.0))
    });
    Some((channels.next()??, channels.next()??, channels.next()??))
}

/// Finds a `ESC [ 6 ; height ; width t` reply, the last, as for the background.
fn parse_cell_size(reply: &[u8]) -> Option<(usize, usize)> {
    let start = reply.windows(4).rposition(|w| w == b"\x1b[6;")? + 4;
    let rest = std::str::from_utf8(&reply[start..]).ok()?;
    let (body, _) = rest.split_once('t')?;
    let (height, width) = body.split_once(';')?;
    Some((width.parse().ok()?, height.parse().ok()?))
}

fn reply_has(reply: &[u8], needle: &[u8]) -> bool {
    reply.windows(needle.len()).any(|w| w == needle)
}

/// A primary device attributes reply looks like `ESC [ ? ... c`, with numbers and `;` between: a
/// `c` typed behind a mode's report, which starts the same, doesn't make one.
#[cfg(any(unix, test))]
fn ends_device_attributes(reply: &[u8]) -> bool {
    let start = reply.windows(3).rposition(|w| w == b"\x1b[?");
    start.is_some_and(|start| attributes_at(&reply[start..]).is_some())
}

/// How many characters of numbers the whole device attributes that begin here have, if they do.
fn attributes_at(reply: &[u8]) -> Option<usize> {
    let said = reply.strip_prefix(b"\x1b[?")?;
    let numbers = said.iter().take_while(|b| matches!(b, b'0'..=b'9' | b';'));
    let long = numbers.count();
    let whole = said.first().is_some_and(u8::is_ascii_digit) && said.get(long) == Some(&b'c');
    whole.then_some(long)
}

/// Whether the cell's size came whole before the first whole device attributes, whatever came
/// between them, and they did come. Attributes longer than the loop takes any answer for don't
/// count: it gives those back as keys, so they'd never close a question there.
fn cell_closed(reply: &[u8]) -> bool {
    let end = (0..reply.len()).find(|&at| {
        attributes_at(&reply[at..]).is_some_and(|long| long <= crate::replies::CSI_LONG.into())
    });
    end.is_some_and(|end| parse_cell_size(&reply[..end]).is_some())
}

/// Works out what this terminal can do. Must run in raw mode, before input is read. Where
/// `files` is given, the terminal itself is asked whether it takes a tile as a file, with the
/// other questions, and `files` is told what it said.
pub fn detect(var: impl Fn(&str) -> Option<String>, files: Option<&TileFiles>) -> io::Result<Env> {
    let multiplexer = Multiplexer::detect(var);
    if multiplexer == Multiplexer::Tmux {
        // Never past tmux: the terminal there may be on another machine.
        if let Some(files) = files {
            files.answered(false);
        }
        // tmux swallows replies from the terminal outside it, so ask tmux instead.
        // The terminal's own name where tmux heard it, as well as its TERM: over SSH, TERM is
        // often a stand-in like xterm-256color when the server lacks the terminal's terminfo.
        let client = tmux_output(&["display", "-p", "#{client_termname} #{client_termtype}"])
            .unwrap_or_default()
            .to_lowercase();
        let kitty_graphics = KITTY_TERMINALS.iter().any(|t| client.contains(t));
        let tmux_passthrough = tmux_output(&["show", "-Apv", "allow-passthrough"])
            .is_some_and(|v| v == "on" || v == "all");
        // tmux answers the colour query itself, from what it knows of the terminal, which with
        // passthrough is brought up to date first.
        let asking = if tmux_passthrough {
            Asking::TmuxPassthrough
        } else {
            Asking::Tmux
        };
        let reply = query_terminal(&mut io::stdout(), asking, "")?;
        return Ok(Env {
            multiplexer,
            kitty_graphics,
            tmux_passthrough,
            cell: reply.cell,
            cell_closed: reply.cell_closed,
            pixel_mouse: false,
            paste_events: false,
            light: reply.light,
            background: reply.background,
        });
    }
    let question = files.and_then(|files| files.question(FILE_QUERY_ID));
    let reply = query_terminal(
        &mut io::stdout(),
        Asking::Terminal,
        question.as_deref().unwrap_or(""),
    )?;
    if let Some(files) = files {
        files.answered(question.is_some() && reply.files);
    }
    Ok(Env {
        multiplexer,
        kitty_graphics: reply.kitty,
        tmux_passthrough: false,
        cell: reply.cell,
        cell_closed: reply.cell_closed,
        pixel_mouse: reply.pixel_mouse,
        paste_events: reply.paste_events && multiplexer == Multiplexer::None,
        light: reply.light,
        background: reply.background,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inside_tmux_with_passthrough_the_terminal_itself_is_asked_its_colour() {
        // tmux's own answer is what it knew when the client attached, and goes stale.
        let asked = questions(Asking::TmuxPassthrough, "");
        assert!(asked.starts_with("\x1bPtmux;\x1b\x1b]11;?"), "{asked:?}");
        assert!(
            !asked.contains("\x1b]11;?\x1b\\\x1b["),
            "tmux isn't asked as well: {asked:?}"
        );
        assert!(questions(Asking::Terminal, "").starts_with("\x1b]11;?"));
        assert!(questions(Asking::Tmux, "").starts_with("\x1b]11;?"));
    }

    #[test]
    fn tmux_is_not_asked_about_graphics() {
        assert!(!questions(Asking::Tmux, "").contains("\x1b_G"));
        assert!(questions(Asking::Terminal, "").contains("\x1b_Gi=31"));
        assert!(questions(Asking::Tmux, "").ends_with("\x1b[c"));
    }

    #[test]
    fn the_cell_size_is_asked_past_tmux() {
        // tmux would answer a plain question with a size it made up.
        assert!(!questions(Asking::Tmux, "").contains("[16t"));
        let past = questions(Asking::TmuxPassthrough, "");
        assert!(past.contains("\x1bPtmux;\x1b\x1b[16t\x1b\\"), "{past:?}");
        assert!(!past.contains("\x1b_G"));
        // As tmux hands the outer terminal's answer back.
        assert_eq!(parse_cell_size(b"\x1b[?62c\x1b[6;36;17t"), Some((17, 36)));
    }

    #[test]
    fn device_attributes_reply_is_recognised() {
        assert!(ends_device_attributes(b"\x1b[?62;22c"));
        assert!(ends_device_attributes(b"\x1b_Gi=31;EBADF\x1b\\\x1b[?62c"));
        assert!(!ends_device_attributes(b"\x1b[?62"));
        assert!(!ends_device_attributes(b"\x1b_Gi=31;OK\x1b\\"));
        // Keys typed before it came, one of them a c.
        assert!(!ends_device_attributes(b"\x1b[?1016;2$yc"));
        assert!(ends_device_attributes(b"\x1b[?1016;2$yc\x1b[?62;22c"));
    }

    #[test]
    fn a_cells_size_is_closed_by_attributes_behind_it() {
        // As a terminal answers, in one read, and Zellij with more between.
        assert!(cell_closed(b"\x1b[6;37;17t\x1b[?62;22c"));
        let whole = b"\x1b]11;rgb:1/1/1\x07\x1b[6;37;17t\x1b[?1016;2$y\x1b_Gi=31;OK\x1b\\\x1b[?6c";
        assert!(cell_closed(whole));
        for not in [
            // The other way round, and then a size again: it can't be told whose that is.
            b"\x1b[?62;22c\x1b[6;37;17t".as_slice(),
            b"\x1b[?62;22c\x1b[6;37;17t\x1b[?62;22c",
            // One of them alone, or not whole.
            b"\x1b[?62;22c",
            b"\x1b[6;37;17t",
            b"\x1b[6;37;17t\x1b[?62;22",
            b"\x1b[6;37;\x1b[?62;22c",
            // A mode's report and a typed c.
            b"\x1b[6;37;17t\x1b[?1016;2$yc",
            b"\x1b[6;37;17t\x1b[?c",
        ] {
            assert!(!cell_closed(not), "{:?}", String::from_utf8_lossy(not));
        }
        // As long as the loop still takes them, and one longer, which ends the wait all the same.
        for (long, closes) in [(48, true), (49, false)] {
            let said = format!("\x1b[6;37;17t\x1b[?{}c", "6".repeat(long));
            assert_eq!(cell_closed(said.as_bytes()), closes, "{long}");
            assert!(ends_device_attributes(said.as_bytes()), "{long}");
        }
    }

    #[test]
    fn cell_size_reply_is_parsed() {
        let zellij = b"\x1b[6;37;17t\x1b_Gi=31;OK\x1b\\\x1b[4;888;1394t\x1b[?62;52c";
        assert_eq!(parse_cell_size(zellij), Some((17, 37)));
        assert_eq!(parse_cell_size(b"\x1b[?62c"), None);
    }

    #[test]
    fn the_background_decides_light_or_dark() {
        let dark = b"\x1b]11;rgb:1e1e/1e1e/1e1e\x1b\\\x1b[?62c";
        assert_eq!(parse_background_is_light(dark), Some(false));
        assert_eq!(
            parse_background_is_light(b"\x1b]11;rgb:ffff/fefe/fdfd\x07"),
            Some(true)
        );
        assert_eq!(
            parse_background_is_light(b"\x1b]11;rgb:ee/ee/ee\x07"),
            Some(true)
        );
        assert_eq!(parse_background_is_light(b"\x1b[?62c"), None);
    }

    #[test]
    fn the_file_question_goes_to_the_terminal_before_device_attributes() {
        let probe = "\x1b_Gi=32,s=1,v=1,a=q,t=t,f=24;L3RtcA==\x1b\\";
        let asked = questions(Asking::Terminal, probe);
        let at = asked.find(probe).expect("asked");
        assert!(at > asked.find("\x1b_Gi=31").unwrap());
        assert!(
            at < asked.rfind("\x1b[c").unwrap(),
            "answered before the reply that ends it"
        );
        assert!(!questions(Asking::Tmux, "").contains("t=t"));
    }

    #[test]
    fn query_reply_is_recognised() {
        assert!(reply_has(b"\x1b_Gi=31;OK\x1b\\", b"_Gi=31;OK"));
        assert!(!reply_has(b"\x1b_Gi=31;EINVAL\x1b\\", b"_Gi=31;OK"));
    }
}
