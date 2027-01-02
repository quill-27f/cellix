//! A state window owns its paste destination. The server may have to store
//! bytes first, but it never chooses a destination from another view's focus.

use cellix_render::Measure;
use cellix_wire::state::{Action, ObjectId};
use cellix_wire::{ClientMsg, Dropped, Paste, STORE_PASTE_SINCE};

use crate::document::Insert;

use super::{Hit, Out, Place, Replica, Window, question};
pub(super) const WAIT_FOR_PICTURE: &str = "Wait for the picture before sending this comment";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    /// An empty workspace can keep uploaded bytes. It has nowhere to insert a path.
    Workspace,
    Program(ObjectId),
    Comment {
        draft: u64,
        revision: u64,
        selection: (usize, usize),
    },
    Document {
        id: ObjectId,
        pane: usize,
        caret: Place,
        anchor: Option<Place>,
        whole: Option<u64>,
    },
}

#[derive(Debug, Default)]
pub(super) struct Pastes {
    next: u64,
    waiting: Vec<Upload>,
}

#[derive(Debug)]
struct Upload {
    number: u64,
    target: Target,
    literal: Option<String>,
    /// A picture from the clipboard, which says where it was kept.
    picture: bool,
    /// A picture pasted on a page, which goes in as one.
    page: bool,
}

impl Pastes {
    pub(super) fn attaching(&self, number: u64) -> bool {
        self.waiting
            .iter()
            .any(|u| matches!(u.target,Target::Comment{draft,..} if draft==number))
    }
}

fn joined(paths: &[String]) -> String {
    paths
        .iter()
        .map(|p| crate::terminal::shell_escaped(p))
        .collect::<Vec<_>>()
        .join(" ")
}

impl Window {
    fn paste_target(&self, replica: &Replica) -> Option<Target> {
        if question::asked(replica).is_some()
            || self.page.confirm.is_some()
            || self.comments.todo.is_some()
            || self.project.focused()
            || self.palette.is_open()
            || self.worktree.is_some()
            || self.prompt.is_some()
            || self.discard_prompt()
            || self.plan.feedback.is_some()
            || self.plan.choosing.is_some()
            || self.menu.is_some()
        {
            return None;
        }
        if self.comments.writing.is_some() {
            if !self.side.shows(super::side::Panel::Comments) {
                return None;
            }
            let (draft, revision, selection) =
                self.comments.picture_target(replica.comments.as_ref()?)?;
            return Some(Target::Comment {
                draft,
                revision,
                selection,
            });
        }
        if self.side.focused && self.layout().side.is_some() {
            return self.side.active.map(Target::Program);
        }
        if self.over().is_some()
            || self.finding.as_ref().is_some_and(|f| f.focused)
            || !self.waiting.is_empty()
        {
            return None;
        }
        if self.active().is_none() && replica.shell.tabs.is_empty() {
            return Some(Target::Workspace);
        }
        let id = self.active().filter(|id| !self.preview_tab(*id))?;
        let view = self.panes[self.focus].view();
        Some(Target::Document {
            id,
            pane: self.focus,
            caret: view.caret,
            anchor: view.anchor,
            whole: view.whole,
        })
    }

    /// The clipboard as read by this window, before anything is sent to the server.
    pub fn paste_data(
        &mut self,
        replica: &mut Replica,
        paste: Paste,
        measure: &dyn Measure,
    ) -> Vec<Out> {
        if self.comments.inspecting.is_some() {
            return Vec::new();
        }
        self.said = None;
        if let Paste::Text(text) = paste {
            if replica.minor >= cellix_wire::ATTACH_PICTURES_SINCE
                && self.comments.writing.is_some()
                && text.len() <= 4096
                && !text.trim().chars().any(char::is_control)
                && crate::threads::dropped_picture_path(&text).is_some()
                && let Some(target @ Target::Comment { .. }) = self.paste_target(replica)
            {
                return self.upload(replica, target, Paste::Text(text));
            }
            return self.paste(replica, &text, measure);
        }
        if self.keeps_paste() {
            return Vec::new();
        }
        if let Some(launch) = self.launching.as_mut() {
            launch.paste(paste);
            return Vec::new();
        }
        let Some(target) = self.paste_target(replica) else {
            if self.comments.writing.is_some() {
                self.said = Some("The comment cannot take a picture now".into());
                return Vec::new();
            }
            if let Paste::Paths(paths) = paste {
                return self.paste(replica, &joined(&paths), measure);
            }
            self.said = Some("Choose a file or terminal before pasting files".into());
            return Vec::new();
        };
        if target == Target::Workspace
            && let Paste::Paths(paths) = paste
        {
            return self.paste(replica, &joined(&paths), measure);
        }
        self.paste_at(replica, target, paste)
    }

    /// Files copied on the person's computer, which aren't where this window runs. Where the
    /// terminal can hand them over they're fetched, and their paths here are pasted where the
    /// person was; anywhere else the paths are pasted as they are.
    pub fn paste_elsewhere(
        &mut self,
        replica: &mut Replica,
        paths: Vec<String>,
        measure: &dyn Measure,
    ) -> Vec<Out> {
        let clear = self.comments.inspecting.is_none()
            && self.launching.is_none()
            && replica.explorer.transfers
            && replica.minor >= cellix_wire::FETCH_COPIED_SINCE;
        if clear
            && !self.keeps_paste()
            && let Some(target) = self.paste_target(replica)
        {
            self.said = None;
            return self.upload(replica, target, Paste::Paths(paths));
        }
        self.paste_data(replica, Paste::Paths(paths), measure)
    }

    /// Drops follow the surface under the pointer, even with the keys in another pane.
    pub fn drop_items(
        &mut self,
        replica: &mut Replica,
        at: (f32, f32),
        items: &[Dropped],
    ) -> Vec<Out> {
        if self.comments.inspecting.is_some() || self.comments.todo.is_some() {
            return Vec::new();
        }
        self.said = None;
        if items.is_empty()
            || self.launching.is_some()
            || self.keeps_paste()
            || question::asked(replica).is_some()
            || self.project.focused()
            || self.palette.is_open()
            || self.worktree.is_some()
            || self.prompt.is_some()
            || self.discard_prompt()
            || self.plan.feedback.is_some()
            || self.plan.choosing.is_some()
            || self.menu.is_some()
        {
            return Vec::new();
        }
        if !(0.0..f32::from(self.size.0)).contains(&at.0)
            || !(0.0..f32::from(self.size.1)).contains(&at.1)
        {
            return Vec::new();
        }
        let (x, y) = (at.0 as u16, at.1 as u16);
        let target = match self.hit(x, y) {
            _ if self.comments.writing.is_some() => {
                if !self
                    .layout()
                    .side
                    .is_some_and(|side| side.body.contains(x, y))
                {
                    return Vec::new();
                }
                self.paste_target(replica)
            }
            Some(Hit::Program(id)) => Some(Target::Program(id)),
            _ if self
                .layout()
                .side
                .is_some_and(|side| side.body.contains(x, y)) =>
            {
                self.side.active.map(Target::Program)
            }
            Some(Hit::Text { pane, line, column }) => {
                self.focus = pane;
                self.side.focused = false;
                if let Some(find) = &mut self.finding {
                    find.focused = false;
                }
                self.panes[pane].place((line, column), false);
                self.clamp(replica);
                self.paste_target(replica)
            }
            _ => None,
        };
        let Some(target) = target else {
            self.said = Some("Drop on a file or terminal".into());
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut paths = Vec::new();
        let mut files = Vec::new();
        for item in items {
            match item {
                Dropped::Text(_) if matches!(target, Target::Comment { .. }) => {}
                Dropped::Text(text) => {
                    out.extend(self.paste_at(replica, target, Paste::Text(text.clone())))
                }
                Dropped::Path(path) => paths.push(path.clone()),
                Dropped::File(file) => files.push(file.clone()),
            }
        }
        if !paths.is_empty() {
            out.extend(self.paste_at(replica, target, Paste::Paths(paths)));
        }
        if !files.is_empty() {
            let target = match target {
                Target::Program(_) => target,
                _ => self.paste_target(replica).unwrap_or(target),
            };
            out.extend(self.paste_at(replica, target, Paste::Files(files)));
        }
        out
    }

    pub(super) fn paste_program(
        &mut self,
        replica: &mut Replica,
        id: ObjectId,
        paste: Paste,
    ) -> Vec<Out> {
        if !replica
            .shell
            .programs
            .iter()
            .any(|tab| tab.id == id && !tab.exited)
        {
            return Vec::new();
        }
        if let Some(part) = self.programs.iter_mut().find(|p| p.id == id) {
            part.at_screen();
        }
        self.paste_at(replica, Target::Program(id), paste)
    }

    fn paste_at(&mut self, replica: &mut Replica, target: Target, paste: Paste) -> Vec<Out> {
        if matches!(target, Target::Comment { .. }) {
            return self.upload(replica, target, paste);
        }
        let chat = matches!(target, Target::Program(id) if replica.shell.programs.iter().any(|tab|tab.id==id && tab.acp));
        let names = matches!(paste, Paste::Paths(_));
        let text = match paste {
            Paste::Text(text) if chat => cellix_core::line_end::plain(&text).into_owned(),
            Paste::Text(text) => text,
            Paste::Paths(paths) => {
                let names = joined(&paths);
                if !chat
                    && matches!(target, Target::Program(_))
                    && names.chars().any(char::is_control)
                {
                    self.said =
                        Some("A file name contains a control character. Nothing pasted".into());
                    return Vec::new();
                }
                names
            }
            Paste::Picture(_) | Paste::Files(_) => return self.upload(replica, target, paste),
        };
        if text.is_empty() {
            return Vec::new();
        }
        match target {
            Target::Workspace => Vec::new(),
            Target::Comment { .. } => unreachable!("attachments use upload"),
            Target::Program(id) => self.act_on(replica, id, Action::Paste(text)),
            Target::Document { .. } => {
                self.document_input(replica, &cellix_wire::Input::Text(text), names)
            }
        }
    }

    pub(super) fn browse_comment_pictures(&mut self, replica: &Replica) -> Vec<Out> {
        if !matches!(self.paste_target(replica), Some(Target::Comment { .. })) {
            return Vec::new();
        }
        let Some(shown) = &replica.comments else {
            return Vec::new();
        };
        self.browse_project_pictures(shown.revision)
    }

    // The project walk needs no open comment. A task uses only the chosen
    // path, while a comment will ask the server to attach the picture.
    pub(super) fn browse_project_pictures(&mut self, revision: u64) -> Vec<Out> {
        self.page.replacing = None;
        self.picture_for = None;
        self.serial += 1;
        self.palette.browse_pictures(self.serial);
        vec![self.send(
            cellix_wire::state::COMMENTS,
            revision,
            Action::Comment {
                thread: 0,
                press: cellix_wire::comments::Press::BrowsePictures(self.serial),
            },
        )]
    }

    pub(super) fn attach_project_picture(&mut self, replica: &Replica, name: String) -> Vec<Out> {
        let Some(target @ Target::Comment { .. }) = self.paste_target(replica) else {
            return Vec::new();
        };
        self.upload(replica, target, Paste::Paths(vec![name]))
    }

    pub(super) fn request_comment_clipboard(&mut self, replica: &Replica) -> Vec<Out> {
        let Some(target @ Target::Comment { .. }) = self.paste_target(replica) else {
            return Vec::new();
        };
        self.request_clipboard(target)
    }

    /// The clipboard's picture for the page in front, from its toolbar.
    pub(super) fn request_page_clipboard(&mut self, replica: &Replica) -> Vec<Out> {
        let Some(target @ Target::Document { .. }) = self.paste_target(replica) else {
            return Vec::new();
        };
        self.request_clipboard(target)
    }

    fn request_clipboard(&mut self, target: Target) -> Vec<Out> {
        if self.pastes.waiting.len() >= super::WAITING_MOST {
            self.said = Some("Wait for the other pictures to finish uploading".into());
            return Vec::new();
        }
        self.pastes.next += 1;
        let number = self.pastes.next;
        self.pastes.waiting.push(Upload {
            number,
            target,
            literal: None,
            picture: false,
            page: false,
        });
        vec![Out::CommentPicture(number)]
    }

    /// The host answers an explicit menu press. Do not upload if the
    /// original draft or its selection changed during the clipboard read.
    pub fn comment_clipboard(
        &mut self,
        replica: &Replica,
        number: u64,
        picture: Option<cellix_wire::Picture>,
    ) -> Vec<Out> {
        let Some(at) = self.pastes.waiting.iter().position(|u| {
            let asked = matches!(u.target, Target::Comment { .. } | Target::Document { .. });
            u.number == number && asked
        }) else {
            return Vec::new();
        };
        let upload = self.pastes.waiting.remove(at);
        if self.paste_target(replica) != Some(upload.target) {
            return Vec::new();
        }
        let Some(picture) = picture else {
            self.said = Some("No picture received. Try pasting the picture directly".into());
            return Vec::new();
        };
        self.upload(replica, upload.target, Paste::Picture(picture))
    }

    fn upload(&mut self, replica: &Replica, target: Target, paste: Paste) -> Vec<Out> {
        let comment = matches!(target, Target::Comment { .. });
        let since = if comment {
            cellix_wire::ATTACH_PICTURES_SINCE
        } else {
            STORE_PASTE_SINCE
        };
        if replica.minor < since {
            self.said = Some("Update the server to paste pictures and files in this window".into());
            return Vec::new();
        }
        if self.pastes.waiting.len() >= super::WAITING_MOST {
            self.said = Some("Wait for the other files to finish uploading".into());
            return Vec::new();
        }
        // As frames keep it: beside the document, and put in as a picture.
        let page = match target {
            Target::Document { id, .. }
                if matches!(paste, Paste::Picture(_))
                    && replica.minor >= cellix_wire::PAGE_PICTURE_SINCE
                    && self.as_page(replica, id) =>
            {
                Some(id)
            }
            _ => None,
        };
        self.pastes.next += 1;
        let number = self.pastes.next;
        let literal = if let Paste::Text(text) = &paste {
            Some(text.clone())
        } else {
            None
        };
        self.pastes.waiting.push(Upload {
            number,
            target,
            literal,
            picture: matches!(paste, Paste::Picture(_)),
            page: page.is_some(),
        });
        let request = match (paste, page) {
            (Paste::Picture(picture), Some(document)) => ClientMsg::StorePagePicture {
                number,
                document,
                picture,
            },
            (paste, _) if comment => ClientMsg::AttachPictures { number, paste },
            (paste, _) => ClientMsg::StorePaste { number, paste },
        };
        vec![Out::Send(request)]
    }

    pub(crate) fn stored_paste(
        &mut self,
        replica: &mut Replica,
        number: u64,
        paths: Vec<String>,
        warning: Option<String>,
    ) -> Vec<Out> {
        let Some(index) = self.pastes.waiting.iter().position(|u| u.number == number) else {
            return Vec::new();
        };
        let Upload {
            target,
            literal,
            picture,
            page,
            ..
        } = self.pastes.waiting.remove(index);
        if paths.is_empty() && (warning.is_some() || literal.is_none()) {
            self.said = warning;
            return Vec::new();
        }
        if target == Target::Workspace {
            // An editor or terminal opened during the transfer never inherits the paste.
            self.said = warning.or_else(|| Some("Saved to .cellix/pasted".into()));
            return Vec::new();
        }
        if !matches!(target, Target::Program(_)) && self.paste_target(replica) != Some(target) {
            self.said = Some(
                if matches!(target, Target::Comment { .. }) {
                    "The draft or selection changed. Picture not inserted"
                } else {
                    "The selection changed. Files kept in .cellix/pasted"
                }
                .into(),
            );
            return Vec::new();
        }
        let out = if matches!(target, Target::Comment { .. }) {
            if paths.is_empty()
                && let Some(text) = literal
            {
                self.comments.paste_literal(&text);
            } else {
                self.comments.add_pictures(&paths);
            }
            self.watch_comment_pictures(replica)
        } else if let (true, [path]) = (page, paths.as_slice()) {
            self.page_insert(replica, Insert::Image(path.clone()))
        } else {
            let kept = (paths.first().filter(|_| picture))
                .and_then(|path| path.rfind(".cellix/").map(|at| path[at..].to_owned()));
            let out = self.paste_at(replica, target, Paste::Paths(paths));
            if let Some(kept) = kept.filter(|_| !out.is_empty()) {
                self.said = Some(format!("Pasted a picture, kept as {kept}"));
            }
            out
        };
        // Desktop can split one large drop across messages. Advance only
        // the requests made at the same selection, never one in another tab.
        if !matches!(target, Target::Program(_))
            && let Some(after) = self.paste_target(replica)
        {
            for pending in &mut self.pastes.waiting {
                if pending.target == target {
                    pending.target = after;
                }
            }
        }
        if let Target::Comment { draft, .. } = target
            && !self.pastes.attaching(draft)
            && self.said.as_deref() == Some(WAIT_FOR_PICTURE)
        {
            self.said = None;
        }
        if let Some(why) = warning {
            self.said = Some(why);
        }
        out
    }
}
