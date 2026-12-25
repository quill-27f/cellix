//! The workspaces open in this window that the Machine page's reading of this machine doesn't
//! have: none is left out, and each says why it has no numbers. One on another machine stands
//! in a Linux box of this machine only by proof: the box's own ID, asked of Vitrine here by the
//! machine's name, without entering it.

use cellix_components::machine::{Away, Busy, Untold};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use crate::{Bookmark, Kind};

/// An ID being asked for, or what came of it: none where Vitrine doesn't say.
enum Id {
    Asked(Receiver<Option<String>>),
    Is(Option<String>),
}

/// The IDs of the Vitrine machines with a workspace open here, each asked for once while the page
/// is up: a name can be another machine's by the next time.
#[derive(Default)]
pub(super) struct Ids(HashMap<String, Id>);

impl Ids {
    /// The ID of the machine `host` names, where it's known by now. `ask` runs on a thread of its
    /// own, and `wake` once it has said.
    fn of(
        &mut self,
        host: &str,
        ask: fn(&str) -> Option<String>,
        wake: impl FnOnce() + Send + 'static,
    ) -> Option<&str> {
        let id = self.0.entry(host.to_string()).or_insert_with(|| {
            let (tell, said) = channel();
            let host = host.to_string();
            let asks = move || {
                let _ = tell.send(ask(&host));
                wake();
            };
            // With no thread to ask on, `said` ends with nothing.
            let _ = (std::thread::Builder::new().name("machine-id".into())).spawn(asks);
            Id::Asked(said)
        });
        if let Id::Asked(said) = id {
            match said.try_recv() {
                Ok(is) => *id = Id::Is(is),
                Err(TryRecvError::Disconnected) => *id = Id::Is(None),
                Err(TryRecvError::Empty) => {}
            }
        }
        match id {
            Id::Is(is) => is.as_deref(),
            Id::Asked(_) => None,
        }
    }
}

/// The ID Vitrine here gives for the machine `host` names. A test or a scene asks nothing of the
/// person's: a scene's machine is the one `CELLIX_SCENE_BOX` gives an ID, as `<host>=<ID>`.
pub(super) fn ask(host: &str) -> Option<String> {
    if cfg!(test) {
        return None;
    }
    if cfg!(feature = "visual") {
        let made_up = std::env::var("CELLIX_SCENE_BOX").ok()?;
        let (name, id) = made_up.split_once('=')?;
        return (name == host).then(|| id.to_string());
    }
    let (machine, _) = crate::credentials::vitrine_target(host);
    crate::credentials::guest_id(machine, &crate::bootstrap::vitrine()).ok()
}

/// A workspace open in this window.
pub(super) struct Open<'a> {
    pub entry: &'a Bookmark,
    /// Its machine as the person named it.
    pub machine: &'a str,
    /// Whether its link is up.
    pub linked: bool,
    /// Its folder as its server named it in its welcome, with no link in it; the entry's before.
    pub folder: Option<String>,
}

/// What tells a workspace from every other that's open.
pub(super) fn key(entry: &Bookmark) -> String {
    format!("{}\0{}\0{}", entry.kind as u8, entry.host, entry.directory)
}

/// Those of `open` that `busy`, this machine's reading, doesn't list, in their order. A terminal
/// is no workspace.
pub(super) fn away<'a>(
    open: impl IntoIterator<Item = Open<'a>>,
    busy: &Busy,
    ids: &mut Ids,
    ask: fn(&str) -> Option<String>,
    wake: impl Fn() + Clone + Send + 'static,
) -> Vec<Away> {
    let tied = busy.boxes.iter().any(|one| one.tie.is_some());
    let listed = |folder: &str| {
        let mut places = busy.workspaces.iter();
        places.any(|place| place.folder.to_str() == Some(folder))
    };
    open.into_iter()
        .filter(|open| match open.entry.kind {
            Kind::Local => {
                !listed(&open.entry.directory) && !open.folder.as_deref().is_some_and(listed)
            }
            Kind::Ssh | Kind::Vitrine | Kind::RemoteCommand => !open.entry.is_terminal(),
            Kind::Shell | Kind::Custom => false,
        })
        .map(|open| {
            let Open { entry, linked, .. } = open;
            let here = entry.kind == Kind::Local;
            let mut id = None;
            // With no box here to be in, nothing is asked.
            if tied && entry.kind == Kind::Vitrine {
                id = ids.of(&entry.host, ask, wake.clone());
            }
            let within = id.and_then(|id| {
                let mut boxes = busy.boxes.iter();
                boxes.find(|one| one.tie.as_deref() == Some(id))
            });
            Away {
                key: key(entry),
                name: entry.name.clone(),
                machine: (!here).then(|| open.machine.to_string()),
                within: within.map(|one| one.id),
                why: match (linked, here) {
                    (false, _) => Untold::NotConnected,
                    (true, true) => Untold::NotListed,
                    (true, false) => Untold::NotRead,
                },
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_components::machine::{BoxKind, LinuxBox, Load, ProcId, Workspace};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    fn entry(kind: Kind, name: &str, host: &str, directory: &str) -> Bookmark {
        Bookmark {
            kind,
            name: name.into(),
            host: host.into(),
            directory: directory.into(),
            ..Bookmark::default()
        }
    }

    /// Each open workspace the reading doesn't have is there, whatever is known of it, and only one
    /// whose machine has the very ID of a box here is in it: no name is proof.
    #[test]
    fn an_open_workspace_is_never_missing_and_in_a_box_only_by_proof() {
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        fn ask(host: &str) -> Option<String> {
            ASKED.fetch_add(1, Ordering::SeqCst);
            match host {
                "Linux" => Some("ab12-00aa-bb".into()),
                "Other" => Some("00aa-bb".into()),
                _ => None,
            }
        }
        let open = [
            (entry(Kind::Local, "here", "", "/w/here"), true),
            (entry(Kind::Local, "link", "", "/w/link"), true),
            (entry(Kind::Local, "starting", "", "/w/new"), true),
            (entry(Kind::Vitrine, "orchard", "Linux", "~/orchard"), true),
            (entry(Kind::Vitrine, "kite", "Linux", "~/kite"), false),
            (entry(Kind::Vitrine, "mill", "Other", "~/mill"), true),
            (entry(Kind::Vitrine, "lost", "Gone", "~/lost"), true),
            (entry(Kind::Vitrine, "Terminal", "Linux", ""), true),
            (entry(Kind::Ssh, "atlas", "Linux", "~/atlas"), true),
        ];
        let id = ProcId { pid: 9, started: 1 };
        let places = ["/w/here", "/w/real"].map(|folder| Workspace {
            folder: folder.into(),
            ..Workspace::default()
        });
        let plain = Busy {
            workspaces: places.to_vec(),
            ..Busy::default()
        };
        let boxed = Busy {
            workspaces: places.to_vec(),
            boxes: vec![LinuxBox {
                id,
                kind: BoxKind::Vitrine,
                tie: Some("ab12-00aa-bb".into()),
                load: Load::default(),
            }],
            ..Busy::default()
        };
        let look = |busy: &Busy, ids: &mut Ids| {
            let open = open.iter().map(|(entry, linked)| Open {
                entry,
                machine: "My machine",
                linked: *linked,
                folder: (entry.name == "link").then(|| "/w/real".to_string()),
            });
            away(open, busy, ids, ask, || ())
        };
        let names =
            |away: &[Away]| -> Vec<String> { away.iter().map(|one| one.name.clone()).collect() };
        let all = ["starting", "orchard", "kite", "mill", "lost", "atlas"];
        let ids = &mut Ids::default();
        let alone = look(&plain, ids);
        assert_eq!(names(&alone), all);
        assert!(alone.iter().all(|one| one.within.is_none()));
        assert!(
            alone[1..]
                .iter()
                .all(|one| one.machine.as_deref() == Some("My machine"))
        );
        assert_eq!(ASKED.load(Ordering::SeqCst), 0, "with no box here");

        let until = Instant::now() + Duration::from_secs(10);
        let seen = loop {
            let seen = look(&boxed, ids);
            assert_eq!(names(&seen), all, "before it's known too");
            let told = |id: &Id| matches!(id, Id::Is(_));
            if ids.0.len() == 3 && ids.0.values().all(told) {
                break look(&boxed, ids);
            }
            assert!(Instant::now() < until, "nothing was said");
            std::thread::sleep(Duration::from_millis(5));
        };
        let within: Vec<bool> = seen.iter().map(|one| one.within == Some(id)).collect();
        assert_eq!(within, [false, true, true, false, false, false]);
        assert_eq!(ASKED.load(Ordering::SeqCst), 3, "each machine once");
        let why: Vec<Untold> = seen.iter().map(|one| one.why).collect();
        let first = [Untold::NotListed, Untold::NotRead, Untold::NotConnected];
        assert_eq!(why[..3], first);
        assert_eq!(seen[0].machine, None, "it's on this one");
        let mut keys: Vec<&str> = seen.iter().map(|one| one.key.as_str()).collect();
        keys.dedup();
        assert_eq!(keys.len(), 6);
    }
}
