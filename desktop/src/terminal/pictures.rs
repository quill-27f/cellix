//! Pictures pasted into Cellix, handed over as Ghostty and kitty hand them over: the Kitty
//! clipboard protocol's paste events (OSC 5522). OSC 52 and a bracketed paste carry only text,
//! and over SSH the clipboard a tool on the far machine can read is that machine's, so a
//! picture copied on this computer reaches Cellix there only if the terminal sends it.
//!
//! Cellix asks whether paste events are on offer as it starts, and turns them on (mode 5522).
//! Desktop then still pastes text as bracketed text, as before. A picture (a screenshot copied,
//! a picture copied from an app, or a picture file copied in Finder, read here) is offered with
//! a one-time password, Cellix asks for it with that password, and it goes over in chunks.
//! Cellix keeps it in the project's pasted folder and pastes its path. A read without a
//! password, which Paste from Clipboard on a comment's card sends, is answered only just after
//! the person pressed something in that tab, and only ever with a picture, never text or files.
//! Spec: kitty's clipboard page and <https://rockorager.dev/misc/bracketed-paste-mime/>.
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// The biggest picture that crosses: a Retina screenshot is a few megabytes, and the bytes go
/// through the terminal, as text, beside everything else on screen.
pub(super) const MOST: u64 = 20 * 1000 * 1000;
/// Bytes a data message carries, 4,096 once in base64, as kitty sends them.
const CHUNK: usize = 3072;
/// The longest message from the program held while it's read: a read request is a few dozen.
const MESSAGE_MOST: usize = 4096;
/// How soon after the person's press a read without a password is answered.
const ASKED_WITHIN: Duration = Duration::from_secs(5);
/// How long a paste offered waits for its read before the next paste is offered anyway.
const UNREAD: Duration = Duration::from_secs(10);
const MODE_ON: &[u8] = b"\x1b[?5522h";
const MODE_OFF: &[u8] = b"\x1b[?5522l";
const MODE_ASKED: &[u8] = b"\x1b[?5522$p";
const MESSAGE: &[u8] = b"\x1b]5522;";

/// A picture to paste: its kind and bytes, and the file it was read from, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Picture {
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

/// What a paste found on this computer's clipboard.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Copied {
    Text(String),
    Picture(Picture),
    /// Files copied in a file manager (a Finder copy), by their paths here. The text beside
    /// them is only their names, and the picture their icon.
    Files(Vec<PathBuf>),
    Nothing,
}

#[cfg(test)]
thread_local! {
    /// What a test put on the clipboard: tests never read or write the machine's own.
    pub(super) static CLIPBOARD: std::cell::RefCell<(Vec<PathBuf>, Option<Picture>)> =
        Default::default();
}

/// The files a Finder copy put on the clipboard, if that's what it holds.
#[cfg(not(test))]
pub(super) fn copied_files() -> Vec<PathBuf> {
    arboard::Clipboard::new()
        .and_then(|mut c| c.get().file_list())
        .unwrap_or_default()
}

#[cfg(test)]
pub(super) fn copied_files() -> Vec<PathBuf> {
    CLIPBOARD.with(|c| c.borrow().0.clone())
}

/// The picture on the clipboard, as PNG: a screenshot copied, or a picture copied from an app.
#[cfg(all(not(test), not(target_os = "macos")))]
pub(super) fn copied_picture() -> Option<Picture> {
    let image = arboard::Clipboard::new().ok()?.get_image().ok()?;
    let width = u32::try_from(image.width).ok()?;
    let height = u32::try_from(image.height).ok()?;
    png(width, height, &image.bytes)
}

#[cfg(all(not(test), target_os = "macos"))]
pub(super) fn copied_picture() -> Option<Picture> {
    objc2::rc::autoreleasepool(|_| mac_picture(&objc2_app_kit::NSPasteboard::generalPasteboard()))
}

// arboard on macOS only asks for TIFF. An app can put just PNG or JPEG on the
// pasteboard. Keep the original bytes, including alpha, where possible.
#[cfg(target_os = "macos")]
fn mac_picture(board: &objc2_app_kit::NSPasteboard) -> Option<Picture> {
    use objc2_app_kit::{
        NSBitmapImageFileType, NSBitmapImageRep, NSPasteboardTypePNG, NSPasteboardTypeTIFF,
    };
    use objc2_foundation::{NSDictionary, NSString};
    // SAFETY: immutable AppKit string constants.
    let (png, tiff) = unsafe { (NSPasteboardTypePNG, NSPasteboardTypeTIFF) };
    for kind in [png, &NSString::from_str("public.jpeg")] {
        if let Some(data) = board.dataForType(kind) {
            let bytes = data.to_vec();
            if let Some(mime) = picture_kind(&bytes) {
                return Some(Picture { mime, bytes });
            }
        }
    }
    let data = board.dataForType(tiff)?;
    let bitmap = NSBitmapImageRep::imageRepWithData(&data)?;
    // SAFETY: an empty dictionary requests the default PNG properties.
    let data = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }?;
    Some(Picture {
        mime: "image/png",
        bytes: data.to_vec(),
    })
}

#[test]
#[cfg_attr(not(target_os = "macos"), ignore = "AppKit pasteboard")]
fn a_mac_app_can_copy_only_png_or_only_tiff() {
    #[cfg(target_os = "macos")]
    objc2::rc::autoreleasepool(|_| {
        use objc2_app_kit::{
            NSBitmapImageRep, NSPasteboard, NSPasteboardTypePNG, NSPasteboardTypeTIFF,
        };
        use objc2_foundation::NSData;
        let board = NSPasteboard::pasteboardWithUniqueName();
        let image = png(3, 4, &[125; 48]).unwrap();
        let data = NSData::with_bytes(&image.bytes);
        let bitmap = NSBitmapImageRep::imageRepWithData(&data).unwrap();
        // SAFETY: immutable AppKit string constants on a private pasteboard.
        let (png, tiff) = unsafe { (NSPasteboardTypePNG, NSPasteboardTypeTIFF) };
        board.clearContents();
        assert!(board.setData_forType(Some(&data), png));
        assert_eq!(mac_picture(&board), Some(image));
        board.clearContents();
        assert!(board.setData_forType(Some(&bitmap.TIFFRepresentation().unwrap()), tiff));
        let shot = mac_picture(&board).unwrap();
        assert_eq!(picture_kind(&shot.bytes), Some("image/png"));
        board.clearContents();
    });
}

#[cfg(test)]
pub(super) fn copied_picture() -> Option<Picture> {
    CLIPBOARD.with(|c| c.borrow().1.clone())
}

/// The clipboard's text, for a terminal that takes only text.
#[cfg(not(test))]
pub(super) fn copied_text() -> Copied {
    arboard::Clipboard::new()
        .and_then(|mut c| c.get_text())
        .ok()
        .filter(|text| !text.is_empty())
        .map_or(Copied::Nothing, Copied::Text)
}

#[cfg(test)]
pub(super) fn copied_text() -> Copied {
    Copied::Nothing
}

/// What the clipboard holds, read whole: files first, since the text beside them is only
/// their names, then text, then a picture.
pub(super) fn copied() -> Copied {
    let files = copied_files();
    if !files.is_empty() {
        return Copied::Files(files);
    }
    match copied_text() {
        Copied::Nothing => copied_picture().map_or(Copied::Nothing, Copied::Picture),
        text => text,
    }
}

/// A path as a shell reads it pasted, as Ghostty pastes a copied file's: each character a
/// shell treats specially has a backslash before it.
pub(super) fn shell_escaped(path: &str) -> String {
    const SPECIAL: &str = "\\ ()[]{}<>\"'`!#$&;|*?\t";
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        if SPECIAL.contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Only a picture, for Paste from Clipboard: from the picture copied, or the first picture
/// file of a Finder copy. Never text or other files.
pub(super) fn copied_picture_only() -> Option<Picture> {
    let files = copied_files();
    if files.is_empty() {
        return copied_picture();
    }
    files.iter().find_map(|path| picture_file(path).ok())
}

/// A picture egui read from the clipboard, as PNG, for when it can't be read again.
pub(super) fn from_image(image: &egui::ColorImage) -> Option<Picture> {
    let rgba: Vec<u8> = image
        .pixels
        .iter()
        .flat_map(|pixel| pixel.to_srgba_unmultiplied())
        .collect();
    let [width, height] = image.size;
    png(
        u32::try_from(width).ok()?,
        u32::try_from(height).ok()?,
        &rgba,
    )
}

fn png(width: u32, height: u32, rgba: &[u8]) -> Option<Picture> {
    let mut bytes = Vec::new();
    let mut encoder = ::png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(::png::ColorType::Rgba);
    encoder.set_depth(::png::BitDepth::Eight);
    encoder.set_compression(::png::Compression::Fast);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(rgba).ok()?;
    writer.finish().ok()?;
    Some(Picture {
        mime: "image/png",
        bytes,
    })
}

/// Why a copied file didn't go.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Skipped {
    NotPicture(String),
    TooBig(String, u64),
}

/// The kind of picture these bytes start like: what Cellix keeps, or turns into PNG.
pub(super) fn picture_kind(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if head.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else if head.starts_with(b"II*\0") || head.starts_with(b"MM\0*") {
        Some("image/tiff")
    } else {
        None
    }
}

/// A copied file read as a picture, when it is one and isn't too big to send.
pub(super) fn picture_file(path: &Path) -> Result<Picture, Skipped> {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into(),
    );
    let size = std::fs::metadata(path)
        .ok()
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .ok_or_else(|| Skipped::NotPicture(name.clone()))?;
    if size > MOST {
        return Err(Skipped::TooBig(name, size));
    }
    let bytes = std::fs::read(path).map_err(|_| Skipped::NotPicture(name.clone()))?;
    let mime = picture_kind(&bytes).ok_or(Skipped::NotPicture(name))?;
    Ok(Picture { mime, bytes })
}

/// What the banner says of the copied files that didn't go, plainly.
pub(super) fn skipped_message(skipped: &[Skipped]) -> Option<String> {
    let names = |which: &dyn Fn(&Skipped) -> Option<String>| -> Vec<String> {
        skipped.iter().filter_map(which).collect()
    };
    let not = names(&|s| match s {
        Skipped::NotPicture(name) => Some(name.clone()),
        Skipped::TooBig(..) => None,
    });
    let big = names(&|s| match s {
        Skipped::TooBig(name, size) => Some(format!("{name} is {}", megabytes(*size))),
        Skipped::NotPicture(_) => None,
    });
    let mut said = Vec::new();
    match not.len() {
        0 => {}
        1 => said.push(format!(
            "{} isn't a picture: only pictures paste onto that machine",
            not[0]
        )),
        _ => said.push(format!(
            "{} aren't pictures: only pictures paste onto that machine",
            not.join(", ")
        )),
    }
    if !big.is_empty() {
        said.push(format!(
            "{}: pictures up to {} paste",
            big.join(", "),
            megabytes(MOST)
        ));
    }
    (!said.is_empty()).then(|| said.join(" · "))
}

fn megabytes(bytes: u64) -> String {
    format!("{} MB", bytes.div_ceil(1000 * 1000))
}

/// What the program asked of the terminal, picked out of what it wrote.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Heard {
    /// Whether paste events are on offer.
    Asked,
    /// A read of the clipboard: with the password of the paste offered, or none.
    Read {
        password: Option<String>,
        mime: String,
    },
}

/// Paste events with one program: whether it turned them on, the pictures waiting to be
/// offered, and the one offered, which its read must name by its password.
#[derive(Default)]
pub(super) struct PasteEvents {
    pub on: bool,
    /// An escape held across reads, until it's known whether it's one of these.
    held: Vec<u8>,
    waiting: VecDeque<Picture>,
    /// The picture offered, and the password its read must carry: none for the one Paste from
    /// Clipboard asked for.
    offered: Option<(Option<String>, Picture)>,
    /// When it was offered: a paste offered and never read doesn't hold up the next.
    offered_at: Option<Instant>,
    /// When the person last pressed a key or a button in this tab.
    pub pressed: Option<Instant>,
}

impl PasteEvents {
    /// Takes what the program wrote and gives back what goes on to the screen, with what it
    /// asked of the terminal taken out. A read can end in the middle of an escape.
    pub fn filter(&mut self, data: &[u8]) -> (Vec<u8>, Vec<Heard>) {
        let mut out = Vec::with_capacity(data.len());
        let mut heard = Vec::new();
        for &byte in data {
            if self.held.is_empty() {
                if byte == 0x1b {
                    self.held.push(byte);
                } else {
                    out.push(byte);
                }
                continue;
            }
            self.held.push(byte);
            if self.held.starts_with(MESSAGE) {
                let body = if self.held.ends_with(b"\x1b\\") {
                    Some(&self.held[MESSAGE.len()..self.held.len() - 2])
                } else if byte == 0x07 {
                    Some(&self.held[MESSAGE.len()..self.held.len() - 1])
                } else {
                    None
                };
                if let Some(body) = body {
                    if let Some(read) = read_of(&String::from_utf8_lossy(body)) {
                        heard.push(read);
                    }
                    self.held.clear();
                } else if self.held.len() > MESSAGE_MOST {
                    // Not one of these after all: dropped, as a terminal drops what it can't read.
                    self.held.clear();
                }
                continue;
            }
            match self.held.as_slice() {
                MODE_ON => self.on = true,
                MODE_OFF => self.on = false,
                MODE_ASKED => heard.push(Heard::Asked),
                held if [MODE_ON, MODE_OFF, MODE_ASKED, MESSAGE]
                    .iter()
                    .any(|whole| whole.starts_with(held)) =>
                {
                    continue;
                }
                held => {
                    // Another escape: it goes on as it came. A new one may start at its end.
                    let again = byte == 0x1b;
                    let end = held.len() - usize::from(again);
                    out.extend_from_slice(&held[..end]);
                    self.held.clear();
                    if again {
                        self.held.push(byte);
                    }
                    continue;
                }
            }
            self.held.clear();
        }
        (out, heard)
    }

    /// The answer to whether paste events are on offer: they are, set or reset.
    pub fn mode_reply(&self) -> Vec<u8> {
        format!("\x1b[?5522;{}$y", if self.on { 1 } else { 2 }).into_bytes()
    }

    /// Queues pictures pasted by the person and gives what to send now: the first one's offer,
    /// unless one is already waiting to be read.
    pub fn paste(&mut self, pictures: Vec<Picture>) -> Vec<u8> {
        self.waiting.extend(pictures);
        let unread = self.offered.as_ref().is_some_and(|(pw, _)| pw.is_some())
            && self.offered_at.is_some_and(|at| at.elapsed() < UNREAD);
        if unread {
            return Vec::new();
        }
        self.offer_next()
    }

    fn offer_next(&mut self) -> Vec<u8> {
        let Some(picture) = self.waiting.pop_front() else {
            return Vec::new();
        };
        let password = password();
        let mut wire = message(&format!("type=read:status=OK:pw={password}"), "");
        wire.extend(message(
            &format!(
                "type=read:status=DATA:mime={}:pw={password}",
                STANDARD.encode(".")
            ),
            &STANDARD.encode(format!("{}\n", picture.mime)),
        ));
        wire.extend(message(&format!("type=read:status=DONE:pw={password}"), ""));
        self.offered = Some((Some(password), picture));
        self.offered_at = Some(Instant::now());
        wire
    }

    /// Answers a read. One with a password must be the paste offered's. One without is
    /// answered only just after the person pressed something here, as Paste from Clipboard
    /// is, and only with a picture: `picture` reads the clipboard for it.
    pub fn read(
        &mut self,
        password: Option<&str>,
        mime: &str,
        picture: impl FnOnce() -> Option<Picture>,
    ) -> Vec<u8> {
        match password {
            Some(password) => {
                let offered = self
                    .offered
                    .take_if(|(pw, _)| pw.as_deref() == Some(password));
                let Some((_, picture)) = offered else {
                    return refusal("EPERM");
                };
                if mime != picture.mime {
                    return refusal("ENOSYS");
                }
                let mut wire = data(&picture);
                if !self.waiting.is_empty() {
                    // Each pasted path stands apart from the next.
                    wire.extend_from_slice(b"\x1b[200~ \x1b[201~");
                    wire.extend(self.offer_next());
                }
                wire
            }
            None if !self.pressed.is_some_and(|at| at.elapsed() < ASKED_WITHIN) => refusal("EPERM"),
            None if mime == "." => {
                let found = picture();
                let types = found.as_ref().map_or("", |p| p.mime);
                if let Some(found) = found {
                    self.offered = Some((None, found));
                }
                let mut wire = message("type=read:status=OK", "");
                wire.extend(message(
                    &format!("type=read:status=DATA:mime={}", STANDARD.encode(".")),
                    &STANDARD.encode(types),
                ));
                wire.extend(message("type=read:status=DONE", ""));
                wire
            }
            None => match self
                .offered
                .take_if(|(pw, p)| pw.is_none() && p.mime == mime)
            {
                Some((_, picture)) => data(&picture),
                None => refusal("ENOSYS"),
            },
        }
    }
}

/// A read request's password and kind, from its body: `type=read:pw=…:name=…;<kind>`.
fn read_of(body: &str) -> Option<Heard> {
    let (meta, payload) = body.split_once(';').unwrap_or((body, ""));
    let keys: Vec<(&str, &str)> = meta
        .split(':')
        .filter_map(|pair| pair.split_once('='))
        .collect();
    let key = |name: &str| keys.iter().find(|(k, _)| *k == name).map(|(_, v)| *v);
    if key("type") != Some("read") || key("status").is_some() {
        return None;
    }
    let mime = String::from_utf8(STANDARD.decode(payload.trim()).ok()?).ok()?;
    Some(Heard::Read {
        password: key("pw").map(str::to_string),
        mime: mime.split_whitespace().next()?.to_string(),
    })
}

fn message(meta: &str, payload: &str) -> Vec<u8> {
    format!("\x1b]5522;{meta};{payload}\x1b\\").into_bytes()
}

fn refusal(why: &str) -> Vec<u8> {
    message(&format!("type=read:status={why}"), "")
}

/// A picture's bytes, as a read's answer: chunks of its kind, then done.
fn data(picture: &Picture) -> Vec<u8> {
    let kind = STANDARD.encode(picture.mime);
    let mut wire = message("type=read:status=OK", "");
    for chunk in picture.bytes.chunks(CHUNK) {
        wire.extend(message(
            &format!("type=read:status=DATA:mime={kind}"),
            &STANDARD.encode(chunk),
        ));
    }
    wire.extend(message("type=read:status=DONE", ""));
    wire
}

/// A one-time password, as base64, as Ghostty's are.
fn password() -> String {
    let mut random = [0u8; 16];
    if getrandom::fill(&mut random).is_err() {
        // Never a fixed one: the time, at least, differs from paste to paste.
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        random = now.as_nanos().to_le_bytes();
    }
    STANDARD.encode(random)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_picture() -> Picture {
        png(3, 2, &[200u8; 3 * 2 * 4]).unwrap()
    }

    /// The messages a stretch of the wire holds, as their bodies.
    /// The password an offer's body gives, as `read_of` takes a key: the pair named `pw`,
    /// cut at its first `=` only.
    fn offered_password(body: &str) -> &str {
        let meta = body.split(';').next().unwrap();
        meta.split(':')
            .find_map(|pair| pair.strip_prefix("pw="))
            .unwrap()
    }

    /// A password is base64, ending in `==`: one ending in `pw==`, one in 256, was cut at
    /// its own `pw=` and read as another, refused with EPERM (batch 7's flake, put down to
    /// the pasteboard).
    #[test]
    fn a_password_ending_in_pw_is_read_whole() {
        let body = "type=read:status=OK:pw=AAAAAAAAAAAAAAAAAAAApw==;";
        assert_eq!(offered_password(body), "AAAAAAAAAAAAAAAAAAAApw==");
    }

    fn bodies(wire: &[u8]) -> Vec<String> {
        let text = String::from_utf8(wire.to_vec()).unwrap();
        text.split("\x1b]5522;")
            .skip(1)
            .map(|m| m.split("\x1b\\").next().unwrap().to_string())
            .collect()
    }

    #[test]
    fn mode_and_reads_are_taken_out_wherever_a_read_splits_them() {
        let wire = b"a\x1b[?5522$pb\x1b[31mc\x1b[?5522hd\x1b]5522;type=read:pw=cHc=:name=UGFzdGUgZXZlbnQ=;aW1hZ2UvcG5n\x1b\\e\x1b[?25l";
        for split in 0..wire.len() {
            let mut events = PasteEvents::default();
            let (mut out, mut heard) = events.filter(&wire[..split]);
            let (rest, more) = events.filter(&wire[split..]);
            out.extend(rest);
            heard.extend(more);
            assert_eq!(out, b"ab\x1b[31mcde\x1b[?25l", "split at {split}");
            assert_eq!(
                heard,
                vec![
                    Heard::Asked,
                    Heard::Read {
                        password: Some("cHc=".into()),
                        mime: "image/png".into()
                    }
                ]
            );
            assert!(events.on);
        }
        let mut events = PasteEvents {
            on: true,
            ..Default::default()
        };
        events.filter(b"\x1b\x1b[?5522l");
        assert!(!events.on, "an escape right after an ESC is still read");
    }

    #[test]
    fn a_pasted_picture_is_offered_then_sent_only_to_its_password() {
        let mut events = PasteEvents::default();
        let picture = png_picture();
        let offer = bodies(&events.paste(vec![picture.clone()]));
        assert_eq!(offer.len(), 3);
        let pw = offered_password(&offer[0]);
        assert!(
            offer[1].ends_with(&STANDARD.encode("image/png\n")),
            "{offer:?}"
        );
        // A read naming another password gets nothing, and the paste offered stays.
        let wrong = bodies(&events.read(Some("bm9wZQ=="), "image/png", || None));
        assert_eq!(wrong, vec!["type=read:status=EPERM;"]);
        // A paste offered and never read doesn't hold up the next, which has its own password.
        events.offered_at = Some(Instant::now() - UNREAD);
        let offer = bodies(&events.paste(vec![picture.clone()]));
        let pw2 = offered_password(&offer[0]);
        assert_ne!(pw, pw2);
        let stale = bodies(&events.read(Some(pw), "image/png", || None));
        assert_eq!(stale, vec!["type=read:status=EPERM;"]);
        let sent = bodies(&events.read(Some(pw2), "image/png", || None));
        assert_eq!(
            sent.first().map(String::as_str),
            Some("type=read:status=OK;")
        );
        assert_eq!(
            sent.last().map(String::as_str),
            Some("type=read:status=DONE;")
        );
        let bytes: Vec<u8> = sent[1..sent.len() - 1]
            .iter()
            .flat_map(|m| STANDARD.decode(m.split(';').nth(1).unwrap()).unwrap())
            .collect();
        assert_eq!(bytes, picture.bytes);
        // Read once only.
        let again = bodies(&events.read(Some(pw2), "image/png", || None));
        assert_eq!(again, vec!["type=read:status=EPERM;"]);
    }

    #[test]
    fn two_pictures_go_one_after_the_other_with_a_space_between() {
        let mut events = PasteEvents::default();
        let first = bodies(&events.paste(vec![png_picture(), png_picture()]));
        let pw = offered_password(&first[0]).to_string();
        let wire = events.read(Some(&pw), "image/png", || None);
        let text = String::from_utf8_lossy(&wire);
        let space = text.find("\x1b[200~ \x1b[201~").expect("a space between");
        assert!(text[space..].contains("type=read:status=OK:pw="), "{text}");
    }

    #[test]
    fn an_unprompted_read_gets_only_a_picture_and_only_just_after_a_press() {
        let mut events = PasteEvents::default();
        let refused = bodies(&events.read(None, ".", || Some(png_picture())));
        assert_eq!(refused, vec!["type=read:status=EPERM;"]);
        events.pressed = Some(Instant::now());
        let listed = bodies(&events.read(None, ".", || Some(png_picture())));
        assert_eq!(
            listed[1],
            format!(
                "type=read:status=DATA:mime=Lg==;{}",
                STANDARD.encode("image/png")
            )
        );
        let sent = bodies(&events.read(None, "image/png", || None));
        assert!(sent.len() > 2 && sent[1].starts_with("type=read:status=DATA:mime=aW1hZ2UvcG5n;"));
        // With no picture, an empty list: never the text.
        let empty = bodies(&events.read(None, ".", || None));
        assert_eq!(empty[1], "type=read:status=DATA:mime=Lg==;");
        assert_eq!(
            bodies(&events.read(None, "text/plain", || None)),
            vec!["type=read:status=ENOSYS;"]
        );
    }

    #[test]
    fn a_copied_file_goes_when_its_a_picture_small_enough() {
        let dir = tempfile::tempdir().unwrap();
        let shot = dir.path().join("shot.png");
        std::fs::write(&shot, png_picture().bytes).unwrap();
        assert_eq!(picture_file(&shot).unwrap(), png_picture());
        let notes = dir.path().join("notes.pdf");
        std::fs::write(&notes, b"%PDF-1.7").unwrap();
        let big = dir.path().join("big.png");
        let file = std::fs::File::create(&big).unwrap();
        file.set_len(MOST + 1).unwrap();
        let skipped = vec![
            picture_file(&notes).unwrap_err(),
            picture_file(&big).unwrap_err(),
        ];
        assert_eq!(
            skipped_message(&skipped).unwrap(),
            "notes.pdf isn't a picture: only pictures paste onto that machine · \
             big.png is 21 MB: pictures up to 20 MB paste"
        );
    }
}
