//! Which other windows have this workspace open (#108): a quiet line in the status bar, so an
//! edit arriving from another window isn't a surprise. The server tells each view of the
//! others as they come and go (`View::others`).

use super::*;
use cellix_wire::{ClientKind, Elsewhere};

impl App {
    /// "Also open in Terminal on dev-box", or none while this window is the only one.
    pub(crate) fn elsewhere_said(&self) -> Option<String> {
        elsewhere_words(&self.view.others)
    }
}

/// The other windows in a few words, the same kind on the same machine counted together, in
/// the order they came.
pub(crate) fn elsewhere_words(others: &[Elsewhere]) -> Option<String> {
    let mut groups: Vec<(ClientKind, Option<&str>, usize)> = Vec::new();
    for other in others {
        let machine = other.machine.as_deref().filter(|m| !m.is_empty());
        match groups
            .iter_mut()
            .find(|(kind, on, _)| *kind == other.kind && *on == machine)
        {
            Some(group) => group.2 += 1,
            None => groups.push((other.kind, machine, 1)),
        }
    }
    if groups.is_empty() {
        return None;
    }
    let said: Vec<String> = groups
        .into_iter()
        .map(|(kind, machine, count)| {
            let what = match (kind, count) {
                (ClientKind::Terminal, 1) => "Terminal".to_string(),
                (ClientKind::Terminal, n) => format!("{n} terminals"),
                (ClientKind::Desktop, 1) => "Desktop".to_string(),
                (ClientKind::Desktop, n) => format!("{n} Desktop windows"),
                (_, 1) => "another window".to_string(),
                (_, n) => format!("{n} other windows"),
            };
            match machine {
                Some(machine) => format!("{what} on {machine}"),
                None => what,
            }
        })
        .collect();
    Some(format!(
        "Also open in {}",
        and_list(said.iter().map(String::as_str))
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(kind: ClientKind, machine: Option<&str>) -> Elsewhere {
        Elsewhere {
            view: 0,
            kind,
            machine: machine.map(str::to_string),
        }
    }

    #[test]
    fn the_other_windows_are_said_by_kind_and_machine() {
        assert_eq!(elsewhere_words(&[]), None);
        let terminal = at(ClientKind::Terminal, Some("dev-box"));
        assert_eq!(
            elsewhere_words(std::slice::from_ref(&terminal)).as_deref(),
            Some("Also open in Terminal on dev-box")
        );
        let desktop = at(ClientKind::Desktop, Some("studio"));
        assert_eq!(
            elsewhere_words(&[terminal.clone(), desktop.clone(), terminal.clone()]).as_deref(),
            Some("Also open in 2 terminals on dev-box and Desktop on studio")
        );
        assert_eq!(
            elsewhere_words(&[at(ClientKind::Desktop, None)]).as_deref(),
            Some("Also open in Desktop")
        );
    }
}
