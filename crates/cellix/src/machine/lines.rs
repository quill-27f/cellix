//! The readings as lines, for Desktop, whose page isn't in this program: `cellix
//! --desktop-sessions machine`, which it runs while its page is up.

use std::io::{ErrorKind, Write};
use std::time::Instant;

use cellix_components::machine::{line_of, version_line};

use super::watch::EVERY;
use super::{Busy, Reader};

/// Says the lines' form, and then a reading every two seconds for as long as somebody reads them.
/// It ends as its input does, however that came: closed, or with the program that held it. What
/// comes in is passed over, so nothing can be asked of it.
pub fn lines() -> std::io::Result<()> {
    // Before anything is read: with no thread to see it end, it would outlive who started it.
    let input = std::thread::Builder::new().name("input".into());
    input.spawn(|| {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        // At once, whatever a reading waits for.
        std::process::exit(0);
    })?;
    let ended = follow(&mut std::io::stdout().lock(), &mut *readings());
    match ended.kind() {
        ErrorKind::BrokenPipe => Ok(()),
        _ => Err(ended),
    }
}

/// Writes what `read` gives to `out` until that fails, and gives why.
fn follow(out: &mut dyn Write, read: &mut dyn FnMut() -> Busy) -> std::io::Error {
    let mut say = |line: String| {
        out.write_all((line + "\n").as_bytes())?;
        out.flush()
    };
    if let Err(ended) = say(version_line()) {
        return ended;
    }
    loop {
        let began = Instant::now();
        if let Err(ended) = say(line_of(&read())) {
            return ended;
        }
        std::thread::sleep(EVERY.saturating_sub(began.elapsed()));
    }
}

/// This machine's, or the made-up one's the tour names.
fn readings() -> Box<dyn FnMut() -> Busy> {
    #[cfg(debug_assertions)]
    if let Ok(name) = std::env::var("CELLIX_SCENE_MACHINE") {
        let last = super::scene::readings(&name).pop().unwrap_or_default();
        return Box::new(move || last.clone());
    }
    let mut reader = Reader::default();
    Box::new(move || reader.read())
}
