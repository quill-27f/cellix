//! The agent on the tab the window left for Comments, never a shell or a
//! task. A press goes only to the same program, even after a menu stayed open.
use super::*;
use cellix_wire::comments::{Destination, SendWhat, Starter};
use cellix_wire::state::{Action, COMMENTS};

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Recipient {
    pub name: String,
    pub goes: threads::Goes,
    pub send: Option<usize>,
    pub to: Option<Destination>,
}

#[derive(Debug)]
pub(super) struct Choice {
    revision: u64,
    thread: u32,
    what: SendWhat,
    at: (u16, u16),
}

impl Window {
    pub(super) fn comment_recipient(&self, replica: &Replica, shown: &Shown) -> Recipient {
        let agent = &shown.agent;
        if replica.minor >= cellix_wire::comments::SEND_SINCE {
            let programs = &replica.shell.programs;
            let mut candidates = programs
                .iter()
                .filter(|p| !p.exited && !p.shell && !p.browser && !p.task);
            let session = candidates
                .clone()
                .find(|p| Some(p.id) == self.side.active.or(self.side.previous))
                .or_else(|| candidates.clone().find(|p| p.name == agent.name))
                .or_else(|| candidates.next());
            if let Some(p) = session {
                let name = p.name.clone();
                let goes = if matches!(
                    name.as_str(),
                    "Claude Code" | "Codex" | "Gemini CLI" | "Gemini"
                ) {
                    threads::Goes::Prompt
                } else {
                    threads::Goes::Ask
                };
                let count = agent.review as usize
                    + shown.threads.iter().filter(|c| c.thread.waiting()).count();
                return Recipient {
                    goes,
                    name: name.clone(),
                    send: (count > 0).then_some(count),
                    to: Some(Destination::Program {
                        id: p.id,
                        serial: p.serial,
                        name,
                    }),
                };
            }
        }
        let goes = match agent.goes {
            Goes::Prompt => threads::Goes::Prompt,
            Goes::Later => threads::Goes::Later,
            Goes::Ask => threads::Goes::Ask,
            _ => threads::Goes::Nobody,
        };
        Recipient {
            name: agent.name.clone(),
            goes,
            send: None,
            to: matches!(agent.goes, Goes::Later | Goes::Ask)
                .then(|| Destination::Outside(agent.name.clone())),
        }
    }

    pub(super) fn ask_on_card(
        &mut self,
        replica: &Replica,
        shown: &Shown,
        hit: Press,
        at: (u16, u16),
    ) -> Vec<Out> {
        if replica.minor < cellix_wire::comments::SEND_SINCE {
            self.said = Some("Update Cellix to send comments here".into());
            return Vec::new();
        }
        if self.comment_recipient(replica, shown) != self.comments.recipient {
            return Vec::new();
        }
        let (thread, what) = match hit {
            Press::Ask(id) => (id, SendWhat::One),
            Press::SendAll => (0, SendWhat::Waiting),
            Press::Check => {
                let Some(file) = self.file() else {
                    self.said = Some("Open the document to check first".into());
                    return Vec::new();
                };
                (0, SendWhat::Review { file })
            }
            _ => return Vec::new(),
        };
        if let Some(to) = self.comments.recipient.to.clone()
            && (!matches!(to, Destination::Outside(_)) || what == SendWhat::One)
        {
            return self.send_comment_to(replica, shown.revision, thread, what, to);
        }
        if what == SendWhat::Waiting {
            self.said = Some("Comments will go with your next prompt to the agent".into());
            return Vec::new();
        }
        self.comments.choosing = Some(Choice {
            revision: shown.revision,
            thread,
            what,
            at,
        });
        Vec::new()
    }

    pub(crate) fn delivery_command(&mut self, replica: &Replica, send: bool) -> Vec<Out> {
        let Some(shown) = replica.comments.as_ref() else {
            return Vec::new();
        };
        self.comments.recipient = self.comment_recipient(replica, shown);
        if send && shown.agent.review == 0 && !shown.threads.iter().any(|c| c.thread.waiting()) {
            self.said = Some("No comments to send".into());
            return Vec::new();
        }
        self.ask_on_card(
            replica,
            shown,
            if send { Press::SendAll } else { Press::Check },
            (self.size.0 / 2, self.size.1 / 2),
        )
    }

    pub(crate) fn comment_agent_menu(&mut self, measure: &dyn Measure) {
        let Some(Choice {
            revision,
            thread,
            what,
            at,
        }) = self.comments.choosing.take()
        else {
            return;
        };
        let items = [
            ("Open Claude Code", Starter::Claude),
            ("Open Codex", Starter::Codex),
            ("Open Gemini CLI", Starter::Gemini),
        ]
        .into_iter()
        .map(|(label, start)| {
            Item::new(
                label,
                LinkPick::Deliver(revision, thread, what, Destination::Start(start)),
            )
        })
        .collect();
        let screen = Rect::new(0, 0, self.size.0, self.size.1);
        let mut menu = Menu::new(at, items, measure, screen);
        menu.hang_under(measure, screen, 0.0);
        self.menu = Some(menu);
    }

    pub(crate) fn send_comment_to(
        &mut self,
        replica: &Replica,
        revision: u64,
        thread: u32,
        what: SendWhat,
        to: Destination,
    ) -> Vec<Out> {
        if !replica
            .comments
            .as_ref()
            .is_some_and(|s| s.revision == revision)
            || matches!(what,SendWhat::Review{file} if self.file()!=Some(file))
        {
            self.said = Some("The review changed. Check it before sending".into());
            return Vec::new();
        }
        if self.comments.sending > replica.through {
            return Vec::new();
        }
        self.serial += 1;
        self.comments.sending = self.serial;
        if matches!(to, Destination::Start(_)) {
            self.launching = Some(super::super::launch::Launch::new(self.serial));
        }
        vec![self.send(
            COMMENTS,
            revision,
            Action::Comment {
                thread,
                press: cellix_wire::comments::Press::Deliver { to, what },
            },
        )]
    }
}
