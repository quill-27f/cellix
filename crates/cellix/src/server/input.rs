//! Interpret Command with a key as in the terminal. With a mouse press it
//! counts as Control. Typed text arrives one character at a time.

use cellix_input::{Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_wire as wire;

fn mods(mods: wire::Mods) -> Mods {
    Mods {
        ctrl: mods.ctrl,
        alt: mods.alt,
        shift: mods.shift,
    }
}

fn key(key: wire::Key) -> Key {
    match key {
        wire::Key::Char(c) => Key::Char(c),
        wire::Key::Enter => Key::Enter,
        wire::Key::Tab => Key::Tab,
        wire::Key::BackTab => Key::BackTab,
        wire::Key::Backspace => Key::Backspace,
        wire::Key::Delete => Key::Delete,
        wire::Key::Esc => Key::Esc,
        wire::Key::Left => Key::Left,
        wire::Key::Right => Key::Right,
        wire::Key::Up => Key::Up,
        wire::Key::Down => Key::Down,
        wire::Key::Home => Key::Home,
        wire::Key::End => Key::End,
        wire::Key::PageUp => Key::PageUp,
        wire::Key::PageDown => Key::PageDown,
        wire::Key::F(n) => Key::F(n),
    }
}

fn mouse_kind(kind: wire::MouseKind) -> MouseKind {
    match kind {
        wire::MouseKind::Left => MouseKind::Left,
        wire::MouseKind::Middle => MouseKind::Middle,
        wire::MouseKind::Right => MouseKind::Right,
        wire::MouseKind::Up => MouseKind::Up,
        wire::MouseKind::Drag => MouseKind::Drag,
        wire::MouseKind::Move => MouseKind::Move,
        wire::MouseKind::ScrollUp => MouseKind::ScrollUp,
        wire::MouseKind::ScrollDown => MouseKind::ScrollDown,
        wire::MouseKind::ScrollLeft => MouseKind::ScrollLeft,
        wire::MouseKind::ScrollRight => MouseKind::ScrollRight,
    }
}

/// A place in columns and rows with their fractions, kept on a grid of `size`: the client
/// sends it clamped into the cell, and a stray one past the edge lands on the last cell.
fn place(x: f32, y: f32, (cols, rows): (u16, u16)) -> (u16, u16, f32, f32) {
    let fine_x = if x.is_finite() { x.max(0.0) } else { 0.0 };
    let fine_y = if y.is_finite() { y.max(0.0) } else { 0.0 };
    let column = (fine_x.floor() as u32).min(u32::from(cols.saturating_sub(1))) as u16;
    let row = (fine_y.floor() as u32).min(u32::from(rows.saturating_sub(1))) as u16;
    (column, row, fine_x, fine_y)
}

/// The events one input stands for, on a view of `size`. A key held down repeats as the
/// key again; text is its characters, typed.
pub fn events(input: wire::Input, size: (u16, u16)) -> Vec<Event> {
    match input {
        wire::Input::Key {
            key: k, mods: m, ..
        } => {
            let press = KeyEvent {
                key: key(k),
                mods: mods(m),
            };
            vec![Event::Key(if m.cmd { press.with_command() } else { press })]
        }
        wire::Input::Text(text) => text
            .chars()
            .filter_map(|c| {
                let key = match c {
                    '\n' | '\r' => Key::Enter,
                    '\t' => Key::Tab,
                    c if c.is_control() => return None,
                    c => Key::Char(c),
                };
                Some(Event::Key(KeyEvent::plain(key)))
            })
            .collect(),
        wire::Input::Mouse {
            steps,
            kind,
            x,
            y,
            mods: m,
        } => {
            let (x, y, fine_x, fine_y) = place(x, y, size);
            let kind = mouse_kind(kind);
            let steps = match kind {
                MouseKind::ScrollUp
                | MouseKind::ScrollDown
                | MouseKind::ScrollLeft
                | MouseKind::ScrollRight => steps.clamp(1, wire::MAX_WHEEL_STEPS),
                _ => 1,
            };
            vec![
                Event::Mouse(MouseEvent {
                    kind,
                    x,
                    y,
                    fine_x,
                    fine_y,
                    mods: Mods {
                        ctrl: m.ctrl || m.cmd,
                        ..mods(m)
                    },
                });
                usize::from(steps)
            ]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key_input(k: wire::Key, m: wire::Mods) -> wire::Input {
        wire::Input::Key {
            key: k,
            mods: m,
            repeat: false,
        }
    }

    /// Cmd is Ctrl here, and Ctrl+J stays a key with Ctrl held: it never turns into Enter
    /// as a terminal's line feed did.
    #[test]
    fn cmd_counts_as_ctrl_and_ctrl_j_stays_ctrl_j() {
        let cmd = wire::Mods {
            cmd: true,
            ..Default::default()
        };
        assert_eq!(
            events(key_input(wire::Key::Char('p'), cmd), (80, 24)),
            vec![Event::Key(KeyEvent::ctrl('p'))]
        );
        let ctrl = wire::Mods {
            ctrl: true,
            ..Default::default()
        };
        assert_eq!(
            events(key_input(wire::Key::Char('j'), ctrl), (80, 24)),
            vec![Event::Key(KeyEvent::ctrl('j'))]
        );
    }

    /// Text is typed a character at a time, with a line break as Enter.
    #[test]
    fn text_is_typed_one_character_after_another() {
        let typed = events(wire::Input::Text("é\nx".into()), (80, 24));
        assert_eq!(
            typed,
            vec![
                Event::Key(KeyEvent::plain(Key::Char('é'))),
                Event::Key(KeyEvent::plain(Key::Enter)),
                Event::Key(KeyEvent::plain(Key::Char('x'))),
            ]
        );
    }

    /// A press lands on the cell its fractions are in, and keeps them; one past the grid's
    /// edge lands on its last cell.
    #[test]
    fn a_press_lands_on_the_cell_its_fractions_are_in() {
        let press = |x, y| wire::Input::Mouse {
            steps: 1,
            kind: wire::MouseKind::Left,
            x,
            y,
            mods: wire::Mods::default(),
        };
        let [Event::Mouse(m)] = events(press(12.75, 3.4), (80, 24))[..] else {
            panic!("one press");
        };
        assert_eq!((m.x, m.y, m.fine_x, m.fine_y), (12, 3, 12.75, 3.4));
        let [Event::Mouse(m)] = events(press(500.0, -2.0), (80, 24))[..] else {
            panic!("one press");
        };
        assert_eq!((m.x, m.y), (79, 0));
    }

    #[test]
    fn wheel_steps_are_bounded_and_never_repeat_a_click() {
        let count = |kind, steps| {
            events(
                wire::Input::Mouse {
                    kind,
                    x: 1.,
                    y: 2.,
                    mods: Default::default(),
                    steps,
                },
                (80, 24),
            )
            .len()
        };
        assert_eq!(count(wire::MouseKind::ScrollRight, 255), 64);
        assert_eq!(count(wire::MouseKind::ScrollDown, 0), 1);
        assert_eq!(count(wire::MouseKind::Left, 5), 1);
    }
}
