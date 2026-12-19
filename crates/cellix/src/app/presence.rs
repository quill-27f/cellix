//! Which other windows have this workspace open (#108): a quiet line in the status bar, so an
//! edit arriving from another window isn't a surprise. The server tells each view of the
//! others as they come and go (`View::others`).

use super::*;
use cellix_wire::{ClientKind, Elsewhere};

impl App {
    /// "Also open in Terminal on dev-box" and its shorter wordings, longest first, for a
    /// status bar with less room (`elsewhere_forms`); none while this window is the only one.
    pub(crate) fn elsewhere_said_shorter(&self) -> Vec<String> {
        elsewhere_forms(&self.view.others)
    }
}

/// The note in shorter wordings, longest first, each whole: the machines alone, where every
/// other window said its machine, then that it's open elsewhere. The status bar shows the
/// first that fits, or none: cut inside a word, "Also open in Termin…" said nothing
/// (ui-expert on 323-two-clients-menu-small).
pub(crate) fn elsewhere_forms(others: &[Elsewhere]) -> Vec<String> {
    let Some(whole) = elsewhere_words(others) else {
        return Vec::new();
    };
    let mut forms = vec![whole];
    let mut machines: Vec<&str> = Vec::new();
    for other in others {
        let Some(machine) = other.machine.as_deref().filter(|m| !m.is_empty()) else {
            machines.clear();
            break;
        };
        if !machines.contains(&machine) {
            machines.push(machine);
        }
    }
    if !machines.is_empty() {
        let on = format!("Also open on {}", and_list(machines.iter().copied()));
        if !forms.contains(&on) {
            forms.push(on);
        }
    }
    forms.push("Also open elsewhere".to_string());
    forms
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
        assert_eq!(
            elsewhere_forms(&[terminal.clone(), desktop.clone()]),
            [
                "Also open in Terminal on dev-box and Desktop on studio",
                "Also open on dev-box and studio",
                "Also open elsewhere",
            ]
        );
        assert_eq!(
            elsewhere_forms(&[at(ClientKind::Desktop, None)]),
            ["Also open in Desktop", "Also open elsewhere"],
            "the machines only where each said one"
        );
        assert!(elsewhere_forms(&[]).is_empty());
    }
}
