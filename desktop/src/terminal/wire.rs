//! Input for a directly drawn workspace. Clipboard access stays in Desktop.
use super::{Terminal, pictures};
use crate::cellix_view::Asked;
use cellix_wire::{ClientMsg, Dropped, FileItem, Paste, Picture, Pointer};
use egui::{CursorIcon, Response, Ui};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

impl From<pictures::Picture> for Picture {
    fn from(p: pictures::Picture) -> Self {
        Self {
            mime: p.mime.into(),
            bytes: p.bytes,
        }
    }
}

fn file(path: &Path) -> Result<FileItem, String> {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let failure = |e| format!("Couldn’t read {name} · {e}");
    let meta = path.metadata().map_err(failure)?;
    if !meta.is_file() {
        return Err(format!("{name} isn’t a regular file"));
    }
    let too_large = || format!("{name} is over 20 MB");
    if meta.len() > pictures::MOST {
        return Err(too_large());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    std::fs::File::open(path)
        .map_err(failure)?
        .take(pictures::MOST + 1)
        .read_to_end(&mut bytes)
        .map_err(failure)?;
    if bytes.len() as u64 > pictures::MOST {
        return Err(too_large());
    }
    Ok(FileItem { name, bytes })
}

impl Terminal {
    pub(super) fn answer_clipboard(&mut self, id: u32) {
        let picture = self.read_pressed_picture();
        if let Some(view) = &mut self.view {
            view.send(&ClientMsg::ClipboardAnswer { id, picture });
        }
    }

    pub(super) fn read_pressed_picture(&mut self) -> Option<Picture> {
        let pressed = self.paste_events.pressed.take();
        if self.focus
            && self.writable()
            && pressed.is_some_and(|p| p.elapsed() <= Duration::from_secs(5))
        {
            pictures::copied_picture_only()
                .filter(|p| p.bytes.len() as u64 <= pictures::MOST)
                .map(Into::into)
        } else {
            None
        }
    }

    pub(super) fn paste_direct(&mut self, copied: pictures::Copied) {
        use pictures::Copied;
        if !self.writable() {
            return;
        }
        let paste = match copied {
            Copied::Nothing => {
                self.warning = Some("The clipboard has nothing to paste".into());
                return;
            }
            Copied::Text(text) => Paste::Text(text),
            Copied::Picture(p) if p.bytes.len() as u64 <= pictures::MOST => {
                Paste::Picture(p.into())
            }
            Copied::Picture(_) => {
                self.warning = Some("The picture is over 20 MB".into());
                return;
            }
            Copied::Files(paths) if self.local => {
                Paste::Paths(paths.into_iter().map(|p| p.display().to_string()).collect())
            }
            Copied::Files(paths) => {
                self.remote_files(paths, None);
                return;
            }
        };
        if let Some(view) = &mut self.view {
            view.send(&ClientMsg::Paste(paste));
        }
    }

    fn remote_files(&mut self, paths: Vec<PathBuf>, position: Option<(f32, f32)>) {
        // Bound each batch comfortably below the frame limit, including names.
        let mut batch = Vec::new();
        let mut size = 0;
        // A file over what a message carries goes up in pieces, to a server that takes them.
        let (mut paths, large): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|p| {
            p.metadata()
                .map_or(true, |m| !m.is_file() || m.len() <= pictures::MOST)
        });
        if !large.is_empty() {
            match self.view.as_mut() {
                Some(view) if view.uploads_files() => {
                    // The pointer goes where the drop was, as a drop's own message would say.
                    view.upload(large);
                }
                _ => paths.extend(large),
            }
        }
        for path in paths {
            match file(&path) {
                Ok(item) => {
                    if size + item.bytes.len() > 2 * pictures::MOST as usize || batch.len() >= 128 {
                        self.send_files(std::mem::take(&mut batch), position);
                        size = 0;
                    }
                    size += item.bytes.len();
                    batch.push(item);
                }
                Err(message) => self.warning = Some(message),
            }
        }
        if !batch.is_empty() {
            self.send_files(batch, position);
        }
    }

    fn send_files(&mut self, files: Vec<FileItem>, position: Option<(f32, f32)>) {
        let message = match position {
            Some((x, y)) => ClientMsg::Drop {
                x,
                y,
                items: files.into_iter().map(Dropped::File).collect(),
            },
            None => ClientMsg::Paste(Paste::Files(files)),
        };
        if let Some(view) = &mut self.view {
            view.send(&message);
        }
    }

    pub(super) fn direct_input(
        &mut self,
        ui: &mut Ui,
        response: &Response,
        keyboard: bool,
        enabled: bool,
    ) {
        let (window, pointer, down, modifiers) = ui.input(|i| {
            (
                i.focused,
                i.pointer.latest_pos(),
                i.pointer.primary_down(),
                i.modifiers,
            )
        });
        let hovered = enabled && (response.hovered() || response.dragged());
        let Some(view) = self.view.as_mut() else {
            return;
        };
        view.focus(window && self.focus && enabled);
        if !hovered {
            view.unpoint();
        }
        if !enabled || !self.writable() {
            return;
        }
        for event in ui.input(|i| i.events.clone()) {
            if hovered
                && matches!(event, egui::Event::MouseWheel { .. })
                && let Some(pos) = pointer
            {
                self.view.as_mut().unwrap().seed_pointer(pos);
            }
            self.direct_event(event, keyboard, hovered, down, modifiers);
        }
        if !hovered {
            return;
        }
        let view = self.view.as_mut().unwrap();
        ui.ctx().set_cursor_icon(match view.pointer() {
            Pointer::Pointer => CursorIcon::PointingHand,
            Pointer::Text => CursorIcon::Text,
            Pointer::Grab => CursorIcon::Grab,
            Pointer::Grabbing => CursorIcon::Grabbing,
            Pointer::EwResize => CursorIcon::ResizeHorizontal,
            Pointer::NsResize => CursorIcon::ResizeVertical,
            _ => CursorIcon::Default,
        });
        let Some((x, y)) = pointer.and_then(|pos| view.place(pos)) else {
            return;
        };
        let paths: Vec<_> = ui.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        self.drop_paths(paths, (x, y));
    }

    fn drop_paths(&mut self, paths: Vec<PathBuf>, (x, y): (f32, f32)) {
        if paths.is_empty() || !self.writable() {
            return;
        }
        if self.local {
            if let Some(view) = self.view.as_mut() {
                view.send(&ClientMsg::Drop {
                    x,
                    y,
                    items: paths
                        .into_iter()
                        .map(|p| Dropped::Path(p.display().to_string()))
                        .collect(),
                });
            }
        } else {
            self.remote_files(paths, Some((x, y)));
        }
    }

    pub(super) fn direct_event(
        &mut self,
        event: egui::Event,
        keyboard: bool,
        hovered: bool,
        down: bool,
        modifiers: egui::Modifiers,
    ) {
        if !self.writable() {
            return;
        }
        if keyboard
            && matches!(
                event,
                egui::Event::Key {
                    key: egui::Key::Paste,
                    pressed: true,
                    ..
                }
            )
        {
            self.paste_direct(pictures::copied());
            return;
        }
        let view = self.view.as_mut().unwrap();
        let requests = view.events(
            std::slice::from_ref(&event),
            keyboard,
            hovered,
            (down, modifiers),
        );
        for request in requests {
            match request {
                Asked::Pressed => self.paste_events.pressed = Some(Instant::now()),
                Asked::Paste(text) => {
                    let files = pictures::copied_files();
                    self.paste_direct(if files.is_empty() {
                        pictures::Copied::Text(text)
                    } else {
                        pictures::Copied::Files(files)
                    });
                }
                Asked::PasteImage(image) => {
                    let files = pictures::copied_files();
                    if !files.is_empty() {
                        self.paste_direct(pictures::Copied::Files(files));
                    } else if let Some(p) =
                        pictures::copied_picture().or_else(|| pictures::from_image(&image))
                    {
                        self.paste_direct(pictures::Copied::Picture(p));
                    } else {
                        self.warning = Some("The picture on the clipboard couldn’t be read".into());
                    }
                }
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::{
        cellix_view::{CellixView, fake},
        recovery::{Action, Profile},
        wire_link::Link,
    };
    use std::{io::Write, os::unix::net::UnixStream};

    fn connected(local: bool) -> (Terminal, UnixStream) {
        connected_at(local, cellix_wire::MINOR)
    }

    /// A window connected to a server of wire `minor`.
    fn connected_at(local: bool, minor: u16) -> (Terminal, UnixStream) {
        let profile = if local {
            Profile::Local {
                executable: "cellix".into(),
                directory: "/work".into(),
                theme: "dark".into(),
            }
        } else {
            Profile::Ssh {
                alias: "work".into(),
                keepalive: 15,
                directory: "/work".into(),
                theme: "dark".into(),
            }
        };
        let mut term = Terminal::pending(profile, None, true);
        term.recovery.wire = true;
        let Some(Action::Launch { generation, .. }) = term.recovery.connect() else {
            panic!("launch")
        };
        let (client, mut server) = UnixStream::pair().unwrap();
        server
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut view = CellixView::new(None, !local);
        let link = Link::over(
            client.try_clone().unwrap(),
            client,
            generation,
            view.options(false),
            view.waker(),
        );
        view.connect(link, None);
        term.view = Some(view);
        server
            .write_all(&fake::bytes(&[
                fake::welcome_at(&"a".repeat(32), minor),
                fake::frame(&fake::grid("code"), 1),
            ]))
            .unwrap();
        let ctx = egui::Context::default();
        let end = Instant::now() + Duration::from_secs(5);
        while !term.live() {
            term.tick(&ctx);
            assert!(Instant::now() < end, "{:?}", term.connection_state());
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(read(&server), ClientMsg::Hello(_)));
        assert_eq!(read(&server), ClientMsg::Ack { seq: 1 });
        (term, server)
    }

    fn read(mut server: &UnixStream) -> ClientMsg {
        loop {
            let cellix_wire::Incoming::Msg(bytes) = cellix_wire::read(&mut server).unwrap() else {
                panic!("message")
            };
            // What it said of being covered (#185) is not these tests'.
            match cellix_wire::decode(&bytes).unwrap() {
                ClientMsg::Covered(_) => {}
                msg => return msg,
            }
        }
    }

    #[test]
    fn command_v_takes_a_picture_only_in_the_focused_ssh_pane() {
        let (mut term, server) = connected(false);
        let picture = pictures::Picture {
            mime: "image/png",
            bytes: vec![0, 255, 42],
        };
        pictures::CLIPBOARD.with(|c| *c.borrow_mut() = (vec![], Some(picture.clone())));
        let mut raw = egui::RawInput::default();
        raw.events.push(egui::Event::Key {
            key: egui::Key::V,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers {
                mac_cmd: true,
                command: true,
                ..Default::default()
            },
        });
        crate::route_mac_clipboard(&egui::Context::default(), &mut raw, true);
        let event = raw.events.pop().unwrap();
        term.direct_event(event.clone(), false, true, false, egui::Modifiers::NONE);
        term.direct_event(event, true, false, false, egui::Modifiers::NONE);
        pictures::CLIPBOARD.with(|c| *c.borrow_mut() = Default::default());
        term.direct_event(
            egui::Event::Paste("after".into()),
            true,
            false,
            false,
            egui::Modifiers::NONE,
        );
        assert_eq!(
            read(&server),
            ClientMsg::Paste(Paste::Picture(picture.into()))
        );
        assert_eq!(read(&server), ClientMsg::Paste(Paste::Text("after".into())));
    }

    #[test]
    fn only_a_recent_press_in_this_desktop_tab_can_supply_a_picture_once() {
        let (mut term, server) = connected(false);
        let picture = pictures::Picture {
            mime: "image/png",
            bytes: vec![0, 255, 42],
        };
        pictures::CLIPBOARD.with(|c| *c.borrow_mut() = (vec![], Some(picture.clone())));
        for (id, focus, press) in [
            (1, true, None),
            (2, false, Some(0)),
            (3, true, Some(6)),
            (4, true, Some(0)),
            (5, true, None),
        ] {
            term.focus_on_entry(focus);
            term.view.as_mut().unwrap().focus(focus);
            if id == 2 || id == 3 {
                assert_eq!(read(&server), ClientMsg::Focus(focus));
            }
            if let Some(seconds) = press {
                term.paste_events.pressed = Some(Instant::now() - Duration::from_secs(seconds));
            }
            term.answer_clipboard(id);
            assert_eq!(
                read(&server),
                ClientMsg::ClipboardAnswer {
                    id,
                    picture: (id == 4).then(|| picture.clone().into())
                }
            );
        }
        pictures::CLIPBOARD.with(|c| *c.borrow_mut() = Default::default());
    }

    #[test]
    fn a_desktop_drop_names_local_files_and_carries_only_bounded_files_elsewhere() {
        // A server before 1.24 can't take a file in pieces: what's over 20 MB is refused.
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("two words.txt");
        std::fs::write(&path, "hello").unwrap();
        let large = temp.path().join("too big");
        std::fs::File::create(&large)
            .unwrap()
            .set_len(pictures::MOST + 1)
            .unwrap();
        for local in [true, false] {
            let (mut term, server) = connected_at(local, 23);
            let name = path.display().to_string();
            let item = FileItem {
                name: "two words.txt".into(),
                bytes: b"hello".to_vec(),
            };
            term.paste_direct(pictures::Copied::Files(vec![path.clone()]));
            assert_eq!(
                read(&server),
                ClientMsg::Paste(if local {
                    Paste::Paths(vec![name.clone()])
                } else {
                    Paste::Files(vec![item.clone()])
                })
            );
            let mut paths = vec![path.clone()];
            if !local {
                paths.push(large.clone());
            }
            term.drop_paths(paths, (1.25, 4.5));
            assert_eq!(
                read(&server),
                ClientMsg::Drop {
                    x: 1.25,
                    y: 4.5,
                    items: vec![if local {
                        Dropped::Path(name)
                    } else {
                        Dropped::File(item)
                    }]
                }
            );
            if !local {
                assert!(term.warning.as_deref().unwrap().contains("over 20 MB"));
            }
        }
    }

    /// A file over 20 MB dropped on a server of 1.24 goes up in pieces, beginning with its name
    /// and size, while the small one takes the message it always did; one over the stated limit
    /// is refused and says so.
    #[test]
    fn a_file_over_20_mb_goes_up_in_pieces_to_a_server_that_takes_them() {
        let temp = tempfile::tempdir().unwrap();
        let small = temp.path().join("two words.txt");
        std::fs::write(&small, "hello").unwrap();
        let large = temp.path().join("too big");
        std::fs::File::create(&large)
            .unwrap()
            .set_len(pictures::MOST + 1)
            .unwrap();
        let huge = temp.path().join("huge.mov");
        std::fs::File::create(&huge)
            .unwrap()
            .set_len(cellix_wire::files::MAX_UPLOAD + 1)
            .unwrap();
        let (mut term, server) = connected_at(false, 24);
        term.drop_paths(vec![small, large, huge], (1.25, 4.5));
        assert_eq!(
            read(&server),
            ClientMsg::Files(cellix_wire::files::Request::Upload {
                id: 1,
                name: "too big".into(),
                size: pictures::MOST + 1
            })
        );
        let ClientMsg::Drop { items, .. } = read(&server) else {
            panic!("the small file's drop")
        };
        assert_eq!(items.len(), 1);
        // The server says it holds none yet: the first chunk goes, and the person can cancel.
        let view = term.view.as_mut().unwrap();
        assert_eq!(view.upload_progress().unwrap().0, "too big");
        view.cancel_upload();
        assert_eq!(
            read(&server),
            ClientMsg::Files(cellix_wire::files::Request::CancelUpload)
        );
        assert!(view.upload_progress().is_none());
    }
}
