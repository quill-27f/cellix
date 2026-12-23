//! Writing a stand-in program that a test then runs (0.40, #160).
//!
//! On Linux a program that's open for writing anywhere can't be run: starting it fails with
//! "Text file busy" (ETXTBSY). Tests run as threads of one process, and a thread starting a
//! program forks first: until the child starts its own program, it holds a copy of every
//! handle this process had open, closed on exec. So a stand-in a test wrote here with
//! `fs::write` and closed can still be busy for a moment, while another test's child holds the
//! handle it copied, and the test's start fails. Renaming after the write doesn't help: the copy
//! is a handle to the same file under its new name.
//!
//! Here no handle to the program is ever open for writing in this process: a `cat` (or a `cp`,
//! for a copy) of its own writes it, under a name beside it, and once that has ended it's made
//! runnable and moved into place whole. Every test that writes or copies a program to run uses
//! this; `cargo test` and `harness/x` don't change.
//!
//! Std only: the tests under `crates/cellix/tests` take it by `#[path]`.

use std::io;
use std::path::Path;

/// Writes `body` to `path` as a program anyone may run, with no handle to it open for writing
/// in this process at any time, so no other thread's child can hold one when it's started.
#[cfg(unix)]
pub fn write_program(path: &Path, body: impl AsRef<[u8]>) -> io::Result<()> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let partial = partial(path)?;
    let mut cat = Command::new("/bin/sh")
        .args(["-c", "exec cat > \"$1\"", "sh"])
        .arg(&partial)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()?;
    let written = cat
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("cat took no input"))
        .and_then(|mut input| input.write_all(body.as_ref()));
    // Its input closed, `cat` ends; it's waited for even when the write failed.
    let ended = cat.wait()?;
    written?;
    if !ended.success() {
        return Err(io::Error::other(format!(
            "writing {} ended {ended}",
            partial.display()
        )));
    }
    runnable(&partial, path)
}

/// Copies the program at `from` to `to`, as `write_program` writes one: by a `cp` of its own,
/// so this process never holds the copy open for writing.
#[cfg(unix)]
#[allow(
    dead_code,
    reason = "only some of the test binaries that take this file copy a program"
)]
pub fn copy_program(from: &Path, to: &Path) -> io::Result<()> {
    let partial = partial(to)?;
    let ended = std::process::Command::new("cp")
        .arg(from)
        .arg(&partial)
        .status()?;
    if !ended.success() {
        return Err(io::Error::other(format!(
            "copying {} ended {ended}",
            from.display()
        )));
    }
    runnable(&partial, to)
}

/// The name beside `path` a program is written under until it's whole.
#[cfg(unix)]
fn partial(path: &Path) -> io::Result<std::path::PathBuf> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other(format!("{} names no program", path.display())))?;
    let mut partial = name.to_os_string();
    partial.push(".partial");
    Ok(path.with_file_name(partial))
}

/// Makes the written `partial` runnable by anyone and moves it to `path`.
#[cfg(unix)]
fn runnable(partial: &Path, path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(partial, std::fs::Permissions::from_mode(0o755))?;
    std::fs::rename(partial, path)
}

/// Where no program is busy while it's open, a plain write.
#[cfg(not(unix))]
pub fn write_program(path: &Path, body: impl AsRef<[u8]>) -> io::Result<()> {
    std::fs::write(path, body)
}

/// Where no program is busy while it's open, a plain copy.
#[cfg(not(unix))]
#[allow(
    dead_code,
    reason = "only some of the test binaries that take this file copy a program"
)]
pub fn copy_program(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::copy(from, to).map(|_| ())
}
