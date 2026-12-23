//! Observe session generations on the workspace broker and authenticate callers
//! using the OS peer. Only the broker services a native worker's handoff.
use super::{Action, Session, act, check_task_id, inbox, invalid};
use cellix_review::harness::providers::check_id;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io;
use std::path::Path;

impl super::Binding {
    /// Whether a program of its sessions may still be running, where it isn't released. A
    /// native session's program is running until it's shown to have ended: no such process,
    /// or another one with its number. An external one's can't be seen, so it may be running
    /// unless the binding last changed before the machine last started (`booted`, None where
    /// that can't be read); the boot time is no rule for a native one, as the clock moves it.
    pub(in crate::harness_revisions) fn may_be_running(
        &self,
        booted: Option<std::time::SystemTime>,
    ) -> bool {
        if self.state == super::State::Released {
            return false;
        }
        let changed = self.events.iter().map(|e| e.at).max().unwrap_or(0);
        let booted = booted.and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok());
        let before_boot = booted.is_some_and(|at| (changed as u128) < at.as_millis());
        [&self.leader, &self.worker].into_iter().any(|session| {
            match (session.pid, &session.start) {
                (Some(pid), Some(start)) => !ended(read_start(pid), start),
                _ => !before_boot,
            }
        })
    }
}

impl Session {
    pub(crate) fn observed(session: &crate::dock::Session) -> io::Result<Self> {
        use std::os::unix::fs::{FileTypeExt, MetadataExt};
        let member = session
            .member
            .as_ref()
            .ok_or_else(|| invalid("a named native session is required"))?;
        check_id(&member.kind).map_err(invalid)?;
        if session.exited || member.kind == "command" {
            return Err(invalid("select a live named native provider session"));
        }
        let socket = session
            .socket()
            .ok_or_else(|| invalid("session has no persistent host"))?;
        let identity = std::fs::symlink_metadata(socket)?;
        if !identity.file_type().is_socket() {
            return Err(invalid("persistent session socket unavailable"));
        }
        let job = crate::hold::job_beside(socket)
            .ok_or_else(|| invalid("session worktree unavailable"))?;
        // Its role is a label, linked or not, never what makes it this worker (#198).
        let unlabelled = |m: &crate::hold::Member| crate::hold::Member {
            role: None,
            ..m.clone()
        };
        if job.member.as_ref().map(unlabelled) != Some(unlabelled(member)) {
            return Err(invalid("native session membership changed"));
        }
        let pid = session
            .program_pid()
            .ok_or_else(|| invalid("native process unavailable"))?;
        let start =
            process_start(pid).ok_or_else(|| invalid("native process identity unavailable"))?;
        let worktree = dunce::canonicalize(job.folder)?;
        let folder = std::fs::metadata(&worktree)?;
        Ok(Self {
            name: member.name.clone(),
            provider: member.kind.clone(),
            worktree,
            worktree_device: folder.dev(),
            worktree_inode: folder.ino(),
            socket_device: Some(identity.dev()),
            socket_inode: Some(identity.ino()),
            pid: Some(pid),
            start: Some(start),
            external_grant: None,
        })
    }

    pub(crate) fn includes(&self, mut caller: u32) -> bool {
        for _ in 0..96 {
            if Some(caller) == self.pid {
                return process_start(caller) == self.start;
            }
            let Some(parent) = crate::hold::parent_of(caller) else {
                break;
            };
            if parent <= 1 || parent == caller {
                break;
            }
            caller = parent;
        }
        false
    }
}

/// Whether a program recorded as started at `start` has ended, from what reading its process
/// now gave: no such process, or one started at another time (its number reused, or the
/// machine restarted). A read that failed otherwise, as one refused, says nothing, and it
/// counts as running.
pub(super) fn ended(read: io::Result<String>, start: &str) -> bool {
    match read {
        Ok(now) => now != start,
        Err(e) => e.raw_os_error() == Some(libc::ESRCH) || e.kind() == io::ErrorKind::NotFound,
    }
}

/// When `pid` started, as `process_start` says it, or why that can't be said.
#[cfg(target_os = "macos")]
fn read_start(pid: u32) -> io::Result<String> {
    let pid = i32::try_from(pid).map_err(|_| io::Error::from_raw_os_error(libc::ESRCH))?;
    // SAFETY: proc_pidinfo fills at most one proc_bsdinfo. Check its exact size.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of_val(&info) as i32;
    let read =
        unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) };
    if read == size {
        Ok(format!(
            "{}:{}",
            info.pbi_start_tvsec, info.pbi_start_tvusec
        ))
    } else if read <= 0 {
        Err(io::Error::last_os_error())
    } else {
        Err(io::Error::other("a short read of the process"))
    }
}

#[cfg(target_os = "linux")]
fn read_start(pid: u32) -> io::Result<String> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat"))?;
    let ticks: u64 = stat
        .rsplit_once(')')
        .and_then(|(_, rest)| rest.split_whitespace().nth(19))
        .and_then(|t| t.parse().ok())
        .ok_or_else(|| io::Error::other("an unreadable process status"))?;
    // Only the process's own entry missing means it ended: a boot id that can't be read, as
    // where a container masks /proc/sys, says nothing of it.
    let boot =
        std::fs::read_to_string("/proc/sys/kernel/random/boot_id").map_err(io::Error::other)?;
    Ok(format!("{}:{ticks}", boot.trim()))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn read_start(_: u32) -> io::Result<String> {
    Err(io::Error::other("processes can't be read here"))
}

#[cfg(target_os = "linux")]
pub(super) fn process_start(pid: u32) -> Option<String> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // Field 22, after the parenthesized comm (field 2). The kernel timestamps
    // are relative to boot; include the boot ID to fence PID reuse on restart.
    let ticks: u64 = stat
        .rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(19)?
        .parse()
        .ok()?;
    let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
    Some(format!("{}:{ticks}", boot.trim()))
}

#[cfg(target_os = "macos")]
pub(super) fn process_start(pid: u32) -> Option<String> {
    let pid = i32::try_from(pid).ok()?;
    // SAFETY: proc_pidinfo fills at most one proc_bsdinfo. Check its exact size.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of_val(&info) as i32;
    let read =
        unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) };
    (read == size).then(|| format!("{}:{}", info.pbi_start_tvsec, info.pbi_start_tvusec))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(super) fn process_start(_: u32) -> Option<String> {
    None
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Roster,
    Inbox,
    Sessions {
        leader: String,
        worker: String,
    },
    Deliver {
        action: Action,
        task: String,
        attempt: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        report: Option<super::WorkerReport>,
    },
}

fn caller(sessions: &[crate::dock::Session], peer: u32) -> io::Result<Session> {
    let pids: Vec<_> = sessions
        .iter()
        .filter(|s| !s.exited && s.member.is_some())
        .filter_map(|s| Some((s.program_pid()?, s)))
        .collect();
    let mut ancestor = peer;
    for _ in 0..96 {
        let mut matches = pids.iter().filter(|(pid, _)| *pid == ancestor);
        if let Some((_, session)) = matches.next() {
            if matches.next().is_some() {
                return Err(invalid("ambiguous native process identity"));
            }
            return Session::observed(session);
        }
        let Some(parent) = crate::hold::parent_of(ancestor) else {
            break;
        };
        if parent <= 1 || parent == ancestor {
            break;
        }
        ancestor = parent;
    }
    Err(invalid(
        "the broker could not verify a bound native process",
    ))
}

pub(crate) fn serve(
    root: &Path,
    sessions: &[crate::dock::Session],
    request: Request,
    peer: Option<u32>,
    busy: std::sync::Arc<std::sync::atomic::AtomicBool>,
    reply: std::sync::mpsc::Sender<String>,
) {
    use std::sync::atomic::Ordering;
    let answer = |reply: std::sync::mpsc::Sender<String>, result: io::Result<Value>| {
        let response = result
            .map(|value| json!({"result":value}))
            .unwrap_or_else(|e| json!({"error":e.to_string()}));
        let _ = reply.send(response.to_string());
    };
    let observe = |name: &str| -> io::Result<Session> {
        if !cellix_agent::team::valid_name(name) {
            return Err(invalid("give a valid broker session name"));
        }
        let mut matches = sessions
            .iter()
            .filter(|s| !s.exited && s.called() == Some(name));
        let found = matches
            .next()
            .ok_or_else(|| invalid("named native session is unavailable"))?;
        if matches.next().is_some() {
            return Err(invalid("ambiguous native session name"));
        }
        Session::observed(found)
    };
    match request {
        Request::Roster => {
            let names: Vec<_> = sessions
                .iter()
                .filter(|s| !s.exited)
                .filter_map(|s| s.member.as_ref())
                .filter(|m| m.kind != "command")
                .take(64)
                .map(|m| json!({"name":m.name,"provider":m.kind}))
                .collect();
            answer(reply, Ok(json!(names)));
        }
        Request::Sessions { leader, worker } => {
            answer(
                reply,
                (|| Ok(json!([observe(&leader)?, observe(&worker)?])))(),
            );
        }
        Request::Deliver { .. } | Request::Inbox => {
            let Some(peer) = peer else {
                return answer(reply, Err(invalid("peer process identity unavailable")));
            };
            let actor = match caller(sessions, peer) {
                Ok(found) => found,
                Err(e) => return answer(reply, Err(e)),
            };
            if busy
                .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
                .is_err()
            {
                return answer(
                    reply,
                    Err(invalid(
                        "a native handoff is in progress; inspect its delivery state",
                    )),
                );
            }
            // Revalidating accepted dependencies may read evidence. Keep that
            // work off the desk thread that services the native PTYs and hooks.
            let root = root.to_path_buf();
            std::thread::spawn(move || {
                let result = if actor.includes(peer) {
                    match request {
                        Request::Inbox => inbox(&root, &actor),
                        Request::Deliver {
                            action,
                            task,
                            attempt,
                            report,
                        } => check_task_id(&task)
                            .and_then(|_| act(&root, &task, attempt, &actor, action, report)),
                        Request::Roster | Request::Sessions { .. } => {
                            unreachable!("session lookup was served by the desk")
                        }
                    }
                } else {
                    Err(invalid("native caller changed before delivery"))
                };
                busy.store(false, Ordering::Release);
                answer(reply, result);
            });
        }
    }
}

pub fn request(root: &Path, call: &Request) -> io::Result<Value> {
    let body = serde_json::to_string(call)?;
    let raw = cellix_agent::request(root, &format!("harness-session {body}"))?;
    let mut result: Value = serde_json::from_str(&raw)
        .map_err(|_| invalid("workspace broker does not support native task binding"))?;
    if let Some(error) = result.get("error").and_then(Value::as_str) {
        return Err(invalid(error));
    }
    result
        .get_mut("result")
        .map(Value::take)
        .ok_or_else(|| invalid("unsupported workspace broker reply"))
}

pub fn sessions(root: &Path, leader: &str, worker: &str) -> io::Result<(Session, Session)> {
    let result = request(
        root,
        &Request::Sessions {
            leader: leader.into(),
            worker: worker.into(),
        },
    )?;
    Ok(serde_json::from_value(result)?)
}
