//! A folder's broker, as Cellix runs it: `cellix workspace-broker <folder>`, started by the
//! first window that opens the folder, apart from its terminal and its session, so a hang-up
//! or a dropped SSH connection that ends the window leaves it running. It holds the folder's
//! socket (`cellix_agent::route`) for as long as a window is attached or anything the folder
//! left running still runs, and windows that come and go attach to it.

use std::io;
use std::path::Path;

/// Runs the broker for `root`, until nothing is left for it to do.
#[cfg(unix)]
pub fn run(root: &Path) -> io::Result<()> {
    // SAFETY: ignoring a signal has no preconditions. A hang-up is for the terminal's own
    // processes, and this is no longer one.
    unsafe {
        libc::signal(libc::SIGHUP, libc::SIG_IGN);
    }
    let folder = crate::hold::folder_of(root);
    cellix_agent::route::serve(root, || !crate::hold::left_running(&folder).is_empty())
}

#[cfg(not(unix))]
pub fn run(_root: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "a folder's broker needs Unix",
    ))
}

/// Starts `root`'s broker in a session of its own, as a host is started, so nothing that ends
/// this window's terminal reaches it. It answers on the folder's socket a moment later.
#[cfg(unix)]
pub fn launch(root: &Path) -> io::Result<()> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg("workspace-broker")
        .arg(root)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // SAFETY: setsid is async-signal-safe, and this runs in the child before it execs.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    // Waited for on a thread of its own, so it never lingers as a zombie of this window's.
    let mut child = command.spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Whether a window here attaches to a broker, or serves the folder itself as Cellix did
/// before brokers: `CELLIX_NO_BROKER=1` asks for that, and Windows has no broker yet.
pub fn wanted() -> bool {
    cfg!(unix) && std::env::var_os("CELLIX_NO_BROKER").is_none_or(|v| v.is_empty() || v == "0")
}
