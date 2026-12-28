//! Convert the shared card's controls to requests for exactly what this window listed.
use super::*;
use cellix_wire::comments::{Check, CheckKind, CheckStep, Press as Action};

pub(super) fn pending(items: &[Check]) -> threads::Pendings {
    items
        .iter()
        .map(|c| {
            let key = (c.id, c.reply.map(|n| n as usize));
            let words = c.words.clone();
            (
                key,
                if c.running {
                    threads::Pending::Running(words)
                } else {
                    threads::Pending::Failed(words)
                },
            )
        })
        .collect()
}

pub(super) fn on_card(hit: Press) -> Option<Action> {
    let (reply, step) = match hit {
        Press::Validate(_, n) => (n, CheckStep::Run(CheckKind::Validate)),
        Press::Polish(_, n) => (n, CheckStep::Run(CheckKind::Polish)),
        Press::DismissValidation(_, n) => (n, CheckStep::DismissValidation),
        Press::UsePolish(_, n) => (n, CheckStep::UsePolish),
        Press::KeepMine(_, n) => (n, CheckStep::KeepMine),
        _ => return None,
    };
    Some(Action::Check {
        reply: reply.map(|n| n as u32),
        step,
    })
}

pub(super) fn batch(
    hit: Option<Press>,
    list: threads::Shown,
    shown: &Shown,
    doc: Option<&cellix_wire::remote::Doc>,
) -> Option<Action> {
    let kind = match hit? {
        Press::ResolveAddressed => {
            let ids = list
                .0
                .iter()
                .filter(|t| threads::listed_as_addressed(t, list.4.kind))
                .map(|t| t.id)
                .collect();
            return Some(Action::ResolveAddressed(ids));
        }
        Press::PostAll => {
            let ids = list
                .0
                .iter()
                .filter(|t| !t.resolved && t.unposted() && list.4.kind.is_none_or(|k| k == t.kind))
                .map(|t| t.id)
                .collect();
            return Some(Action::AskReview {
                document: doc?.clone(),
                action: cellix_wire::comments::ReviewAction::PostAll(ids),
            });
        }
        Press::ValidateAll => CheckKind::Validate,
        Press::PolishAll => CheckKind::Polish,
        Press::StopAll => return Some(Action::StopChecks(shown.checks.bulk.as_ref()?.serial)),
        _ => return None,
    };
    let ids = list
        .0
        .iter()
        .filter(|t| threads::listed_for_check(t, list.4, kind))
        .map(|t| t.id)
        .collect();
    Some(Action::CheckAll { kind, ids })
}

impl Window {
    pub(super) fn check_list(
        &mut self,
        replica: &Replica,
        shown: &Shown,
        action: Action,
    ) -> Vec<Out> {
        if matches!(action, Action::AskReview { .. })
            && replica.minor < cellix_wire::comments::POST_SINCE
        {
            self.said = Some("Update Cellix to post drafts".into());
            return Vec::new();
        }
        if matches!(action, Action::ResolveAddressed(_))
            && replica.minor < cellix_wire::comments::ADDRESSED_SINCE
        {
            self.said = Some("Update Cellix to resolve addressed comments together".into());
            return Vec::new();
        }
        if replica.minor < cellix_wire::comments::CHECK_SINCE {
            self.said = Some("Update Cellix to check comments".into());
            return Vec::new();
        }
        if self.comments.writing.is_some() {
            self.said = Some("Finish the draft before checking comments".into());
            return Vec::new();
        }
        if matches!(action, Action::ResolveAddressed(_)) {
            self.comments.undo_keys = true;
        }
        self.serial += 1;
        vec![self.send(
            cellix_wire::state::COMMENTS,
            shown.revision,
            cellix_wire::state::Action::Comment {
                thread: 0,
                press: action,
            },
        )]
    }
}
