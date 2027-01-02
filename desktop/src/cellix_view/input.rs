use super::*;
use cellix_wire::{Input, Key, Mods, MouseKind, WireCommand};

/// The protocol's modifiers for egui's: Command is the Mac's own key, which the server takes
/// as Ctrl with a press.
pub(crate) fn wire_mods(m: egui::Modifiers) -> Mods {
    Mods {
        ctrl: m.ctrl,
        alt: m.alt,
        shift: m.shift,
        cmd: m.mac_cmd,
    }
}

/// The protocol's key for egui's, where it has one.
pub(crate) fn wire_key(key: egui::Key, shift: bool) -> Option<Key> {
    use egui::Key as K;
    Some(match key {
        K::Enter => Key::Enter,
        K::Tab if shift => Key::BackTab,
        K::Tab => Key::Tab,
        K::Backspace => Key::Backspace,
        K::Delete => Key::Delete,
        K::Escape => Key::Esc,
        K::ArrowLeft => Key::Left,
        K::ArrowRight => Key::Right,
        K::ArrowUp => Key::Up,
        K::ArrowDown => Key::Down,
        K::Home => Key::Home,
        K::End => Key::End,
        K::PageUp => Key::PageUp,
        K::PageDown => Key::PageDown,
        K::Space => Key::Char(' '),
        // egui names it with a typographic minus.
        K::Minus => Key::Char('-'),
        K::Copy | K::Cut | K::Paste | K::Insert => return None,
        _ => {
            let name = key.symbol_or_name();
            if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()) {
                Key::F(n)
            } else {
                let mut chars = name.chars();
                let c = chars.next()?;
                if chars.next().is_some() {
                    return None;
                }
                Key::Char(c.to_ascii_lowercase())
            }
        }
    })
}

/// The digit 1 to 9 an egui key is.
fn digit(key: egui::Key) -> Option<u8> {
    use egui::Key as K;
    [
        K::Num1,
        K::Num2,
        K::Num3,
        K::Num4,
        K::Num5,
        K::Num6,
        K::Num7,
        K::Num8,
        K::Num9,
    ]
    .iter()
    .position(|k| *k == key)
    .map(|at| at as u8 + 1)
}

/// What a key press sends, if anything: keys that type go as the `Text` egui sends for them,
/// unless Ctrl or Command is held, or Ctrl and Option together, which make them shortcuts.
/// Option alone types the Mac's own letters (å, ∫), as text.
pub(crate) fn key_input(key: egui::Key, m: egui::Modifiers, repeat: bool) -> Option<Input> {
    // Command+Backspace kills the line, as it does in a shell: Cellix's Ctrl+U, as the
    // terminal widget sends it.
    if key == egui::Key::Backspace && m.mac_cmd && !m.ctrl && !m.alt && !m.shift {
        return Some(Input::Key {
            key: Key::Char('u'),
            mods: Mods {
                ctrl: true,
                ..Mods::default()
            },
            repeat,
        });
    }
    // Control and a digit is a numbered tab (Ctrl+1 to 8, Ctrl+9 the last): on a Mac that is
    // Control itself, since Command is the workspace's; elsewhere Control+Shift is.
    if let Some(n) = digit(key)
        && m.ctrl
        && !m.mac_cmd
        && !m.alt
        && !m.shift
    {
        return Some(Input::Key {
            key: Key::Number(n),
            mods: Mods {
                ctrl: true,
                ..Mods::default()
            },
            repeat,
        });
    }
    let wire = wire_key(key, m.shift)?;
    let typing = matches!(wire, Key::Char(_));
    if typing && !m.ctrl && !m.mac_cmd {
        return None;
    }
    Some(Input::Key {
        key: wire,
        mods: wire_mods(m),
        repeat,
    })
}

/// What the holder does for the view: pastes need the clipboard's pictures and files.
#[derive(Debug)]
pub enum Asked {
    Paste(String),
    PasteImage(Arc<egui::ColorImage>),
    /// A press in the view: Paste from Clipboard may read a picture within 5 s of it.
    Pressed,
}

impl CellixView {
    pub fn pointer(&self) -> Pointer {
        self.pointer
    }

    pub fn focus(&mut self, focused: bool) {
        if self.focused != focused && self.welcome.is_some() {
            self.focused = focused;
            if !focused {
                self.held_button = false;
                self.wheel = (0., 0.);
                self.unpoint();
            }
            self.send(&ClientMsg::Focus(focused));
        }
    }

    /// The pointer can already be over a newly opened tab when its first wheel event arrives.
    pub fn seed_pointer(&mut self, pos: Pos2) {
        if self.last_pointer.is_none() {
            self.last_pointer = self.place(pos);
        }
    }

    pub fn unpoint(&mut self) {
        if !self.held_button && self.last_pointer.take().is_some() && !self.stale() {
            self.send(&ClientMsg::Command(WireCommand::Unpoint));
        }
    }

    /// Where a point (points) is on the grid, in columns and rows with their fractions.
    pub fn place(&self, pos: Pos2) -> Option<(f32, f32)> {
        let layout = self.layout?;
        let grid = self.grid()?;
        let px = (pos - layout.origin) * layout.scale;
        let x = (px.x / layout.cell.width as f32).clamp(0., f32::from(layout.cols) - 0.01);
        let y = crate::grid_paint::row_at(
            grid.height(),
            grid.foot,
            layout.under,
            layout.cell.row,
            px.y.max(0.),
        );
        Some((x, y))
    }

    fn mouse(&mut self, kind: MouseKind, (x, y): (f32, f32), m: egui::Modifiers) {
        self.pointer_mods = wire_mods(m);
        self.send(&ClientMsg::Input(Input::Mouse {
            steps: 1,
            kind,
            x,
            y,
            mods: wire_mods(m),
        }));
    }

    fn scroll(&mut self, kind: MouseKind, (x, y): (f32, f32), m: egui::Modifiers, steps: f32) {
        let steps = (steps.abs() as u8).min(cellix_wire::MAX_WHEEL_STEPS);
        if steps > 1
            && self
                .welcome
                .as_ref()
                .is_some_and(cellix_wire::Welcome::wheel_steps)
        {
            self.send(&ClientMsg::Input(Input::Mouse {
                kind,
                x,
                y,
                mods: wire_mods(m),
                steps,
            }));
        } else {
            for _ in 0..steps {
                self.mouse(kind, (x, y), m);
            }
        }
    }

    /// Takes egui's events for this view: keys and typing while it has the keyboard, the
    /// pointer and the wheel while over it. Nothing while the link is down or stale.
    pub fn events(
        &mut self,
        events: &[egui::Event],
        keyboard: bool,
        hovered: bool,
        pointer: (bool, egui::Modifiers),
    ) -> Vec<Asked> {
        let mut asked = Vec::new();
        // Nobody saw it before this update painted it: what came in this update wasn't
        // decided under it, so with a dialog up, which takes every key and press, it answers
        // nothing (Codex's final recheck, 3). Without one it goes, so a letter typed as the
        // view comes back reaches the editor (the person's call for 0.39).
        if self.stale || self.welcome.is_none() || (self.came_back && self.dialog_up()) {
            return asked;
        }
        for event in events {
            match event {
                egui::Event::Copy if keyboard => self.shortcut('c'),
                egui::Event::Cut if keyboard => self.shortcut('x'),
                egui::Event::Paste(text) if keyboard => asked.push(Asked::Paste(text.clone())),
                egui::Event::PasteImage(image) if keyboard => {
                    asked.push(Asked::PasteImage(image.clone()))
                }
                egui::Event::Text(text) | egui::Event::Ime(egui::ImeEvent::Commit(text))
                    if keyboard && !text.is_empty() =>
                {
                    self.restart_blink();
                    self.send(&ClientMsg::Input(Input::Text(text.clone())));
                }
                egui::Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    repeat,
                    ..
                } if keyboard => {
                    asked.push(Asked::Pressed);
                    if let Some(input) = key_input(*key, *modifiers, *repeat) {
                        self.restart_blink();
                        self.press(input);
                    }
                }
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers,
                } => {
                    let Some(at) = self.place(*pos) else { continue };
                    // The offer of a newer Cellix is Desktop's, not the server's: a press on it
                    // restarts the workspace's server, and the server hears neither it nor its
                    // release (#109).
                    if *pressed
                        && hovered
                        && *button == egui::PointerButton::Primary
                        && self.on_offer(at)
                    {
                        self.restart_asked = true;
                        self.offer_pressed = true;
                        continue;
                    }
                    if !*pressed && std::mem::take(&mut self.offer_pressed) {
                        continue;
                    }
                    let kind = match (button, pressed) {
                        (_, false) if self.held_button => MouseKind::Up,
                        (_, false) => continue,
                        (egui::PointerButton::Primary, true) => MouseKind::Left,
                        (egui::PointerButton::Middle, true) => MouseKind::Middle,
                        (egui::PointerButton::Secondary, true) => MouseKind::Right,
                        _ => continue,
                    };
                    if *pressed {
                        if !hovered {
                            continue;
                        }
                        self.held_button = true;
                        self.restart_blink();
                        asked.push(Asked::Pressed);
                    } else {
                        self.held_button = false;
                    }
                    self.last_pointer = Some(at);
                    self.mouse(kind, at, *modifiers);
                }
                egui::Event::PointerMoved(pos) if hovered || self.held_button => {
                    let Some(at) = self.place(*pos) else { continue };
                    let (down, modifiers) = pointer;
                    let kind = if down && self.held_button {
                        MouseKind::Drag
                    } else {
                        MouseKind::Move
                    };
                    // A move a tenth of a cell or more, so hover follows without a message
                    // for every pixel over SSH.
                    let moved = self
                        .last_pointer
                        .is_none_or(|(x, y)| (x - at.0).abs() >= 0.1 || (y - at.1).abs() >= 0.1);
                    if moved || down {
                        self.last_pointer = Some(at);
                        self.mouse(kind, at, modifiers);
                    }
                }
                // Ctrl or Command held or let go where the pointer stands: the server hears
                // it with the pointer, so a link under it takes the hand at once.
                egui::Event::ModifiersChanged(m)
                    if hovered && !self.held_button && wire_mods(*m) != self.pointer_mods =>
                {
                    if let Some(at) = self.last_pointer {
                        self.mouse(MouseKind::Move, at, *m);
                    }
                }
                egui::Event::PointerGone => {
                    self.unpoint();
                }
                egui::Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    ..
                } if hovered => {
                    let Some(layout) = self.layout else { continue };
                    let rows = layout.rows as f32;
                    let line = layout.cell.row as f32 / layout.scale;
                    let lines = |d: f32| match unit {
                        egui::MouseWheelUnit::Point => d / line,
                        egui::MouseWheelUnit::Line => d,
                        egui::MouseWheelUnit::Page => d * rows,
                    };
                    self.wheel.0 += lines(delta.x);
                    self.wheel.1 += lines(delta.y);
                    let Some(at) = self.last_pointer else {
                        continue;
                    };
                    let (across, down) = (self.wheel.0.trunc(), self.wheel.1.trunc());
                    self.wheel.0 -= across;
                    self.wheel.1 -= down;
                    let vertical = if down > 0. {
                        MouseKind::ScrollUp
                    } else {
                        MouseKind::ScrollDown
                    };
                    let horizontal = if across > 0. {
                        MouseKind::ScrollLeft
                    } else {
                        MouseKind::ScrollRight
                    };
                    self.scroll(vertical, at, *modifiers, down);
                    self.scroll(horizontal, at, *modifiers, across);
                }
                _ => {}
            }
        }
        asked
    }

    /// Explicit assignments take precedence over Desktop's own defaults
    /// while this editor has focus. A recorder takes even reserved keys.
    pub(crate) fn claims(&self, event: &egui::Event) -> bool {
        let egui::Event::Key {
            key,
            modifiers,
            pressed: true,
            ..
        } = event
        else {
            return false;
        };
        self.claims_key(*key, *modifiers)
    }

    pub(crate) fn claims_key(&self, key: egui::Key, modifiers: egui::Modifiers) -> bool {
        self.recording_shortcut
            || self.state_records_keys()
            || (self.shortcut_actions
                && matches!(key_input(key,modifiers,false),
            Some(Input::Key{key,mods,..}) if self.bindings.custom(cellix_wire::key_event(key,mods))))
    }

    fn press(&mut self, input: Input) {
        // A server older than 1.28 cannot read a numbered tab's key: it is not sent, on either
        // route, since both send keys as `ClientMsg::Input`.
        if matches!(
            input,
            Input::Key {
                key: Key::Number(_),
                ..
            }
        ) && self
            .welcome()
            .is_none_or(|w| w.minor < cellix_wire::NUMBER_KEYS_SINCE)
        {
            return;
        }
        // A window drawn from data has the keys itself, as the terminal's does.
        if self.shortcut_actions
            && !self.drawing_state()
            && let Input::Key { key, mods, .. } = &input
            && let Some(name) = self.bindings.action(cellix_wire::key_event(*key, *mods))
        {
            self.send(&ClientMsg::Command(cellix_wire::WireCommand::Shortcut(
                name.into(),
            )));
        } else {
            self.send(&ClientMsg::Input(input));
        }
    }

    /// Command and a letter, which the server takes as Ctrl and the letter: Copy and Cut,
    /// which egui hands over as events of their own.
    pub(crate) fn shortcut(&mut self, letter: char) {
        self.press(Input::Key {
            key: Key::Char(letter),
            mods: Mods {
                cmd: true,
                ..Mods::default()
            },
            repeat: false,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The bug class the terminal stream had: Ctrl+J reached Cellix as a line feed, which
    /// is Enter's byte. Over the protocol it's Ctrl with J, whatever else Desktop does.
    #[test]
    fn ctrl_j_reaches_cellix_from_desktop_as_ctrl_j() {
        let ctrl = egui::Modifiers::CTRL;
        assert_eq!(
            key_input(egui::Key::J, ctrl, false),
            Some(Input::Key {
                key: Key::Char('j'),
                mods: Mods {
                    ctrl: true,
                    ..Mods::default()
                },
                repeat: false,
            })
        );
        assert_ne!(
            key_input(egui::Key::J, ctrl, false),
            key_input(egui::Key::Enter, egui::Modifiers::NONE, false)
        );
    }

    /// Control and a digit is a numbered tab's key over the protocol (Ctrl+1 to 8, Ctrl+9 the
    /// last); Command and a digit stays the workspace's, and Alt or Shift make it another key.
    #[test]
    fn control_and_a_digit_is_a_numbered_tab_and_command_and_a_digit_is_not() {
        use egui::Modifiers as M;
        let sent = |key, mods| key_input(key, mods, false);
        assert_eq!(
            sent(egui::Key::Num2, M::CTRL),
            Some(Input::Key {
                key: Key::Number(2),
                mods: Mods {
                    ctrl: true,
                    ..Mods::default()
                },
                repeat: false,
            })
        );
        assert!(matches!(
            sent(egui::Key::Num9, M::CTRL),
            Some(Input::Key {
                key: Key::Number(9),
                ..
            })
        ));
        for mods in [M::MAC_CMD, M::ALT | M::CTRL, M::CTRL | M::SHIFT] {
            assert!(
                !matches!(
                    sent(egui::Key::Num2, mods),
                    Some(Input::Key {
                        key: Key::Number(_),
                        ..
                    })
                ),
                "{mods:?}"
            );
        }
        assert_eq!(sent(egui::Key::Num2, M::NONE), None, "a plain digit types");
    }

    /// The chords the terminal widget's key tests hold, over the protocol: the palette's
    /// Ctrl+Shift+P and Ctrl+Option+L keep every modifier; Option with an arrow or
    /// Backspace is the key with Option, for Cellix to take as a word; Command+Backspace
    /// kills the line; plain letters, Shift's and Option's go as the text they type; a held
    /// key says it repeats.
    #[test]
    fn desktop_keys_reach_cellix_with_their_modifiers_over_the_protocol() {
        use egui::Modifiers as M;
        let mods = |ctrl, alt, shift, cmd| Mods {
            ctrl,
            alt,
            shift,
            cmd,
        };
        let key = |key, mods| {
            Some(Input::Key {
                key,
                mods,
                repeat: false,
            })
        };
        assert_eq!(
            key_input(egui::Key::P, M::CTRL | M::SHIFT, false),
            key(Key::Char('p'), mods(true, false, true, false))
        );
        assert_eq!(
            key_input(egui::Key::L, M::CTRL | M::ALT, false),
            key(Key::Char('l'), mods(true, true, false, false))
        );
        for (egui, wire) in [
            (egui::Key::ArrowLeft, Key::Left),
            (egui::Key::ArrowRight, Key::Right),
            (egui::Key::Backspace, Key::Backspace),
        ] {
            assert_eq!(
                key_input(egui, M::ALT, false),
                key(wire, mods(false, true, false, false))
            );
            assert_eq!(
                key_input(egui, M::ALT | M::SHIFT, false),
                key(wire, mods(false, true, true, false))
            );
        }
        let cmd = M::MAC_CMD | M::COMMAND;
        for (egui, wire) in [
            (egui::Key::ArrowLeft, Key::Left),
            (egui::Key::ArrowRight, Key::Right),
            (egui::Key::ArrowUp, Key::Up),
            (egui::Key::ArrowDown, Key::Down),
        ] {
            assert_eq!(
                key_input(egui, cmd, false),
                key(wire, mods(false, false, false, true))
            );
            assert_eq!(
                key_input(egui, cmd | M::SHIFT, false),
                key(wire, mods(false, false, true, true))
            );
        }
        assert_eq!(
            key_input(egui::Key::Backspace, cmd, false),
            key(Key::Char('u'), mods(true, false, false, false))
        );
        assert_eq!(
            key_input(egui::Key::S, cmd, false),
            key(Key::Char('s'), mods(false, false, false, true))
        );
        for m in [M::NONE, M::SHIFT, M::ALT] {
            assert_eq!(key_input(egui::Key::A, m, false), None, "typed as text");
        }
        assert_eq!(
            key_input(egui::Key::Tab, M::SHIFT, false),
            key(Key::BackTab, mods(false, false, true, false))
        );
        assert_eq!(
            key_input(egui::Key::F5, M::NONE, true),
            Some(Input::Key {
                key: Key::F(5),
                mods: Mods::default(),
                repeat: true,
            })
        );
        assert_eq!(
            key_input(egui::Key::Minus, M::CTRL, false),
            key(Key::Char('-'), mods(true, false, false, false))
        );
    }

    /// The bridge sees the actual key, followed by one IME commit and mouse
    /// events in grid coordinates. Neither a stale nor a hidden view types.
    #[cfg(unix)]
    #[test]
    fn desktop_forwards_keys_ime_and_the_wheel_in_grid_coordinates() {
        use crate::cellix_view::fake;
        use egui::{Event, Key as K, Modifiers, vec2};
        use std::{io::Write, os::unix::net::UnixStream};
        let ctx = Context::default();
        let mut view = CellixView::new(None, false);
        let (client, mut server) = UnixStream::pair().unwrap();
        server
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let link = Link::over(
            client.try_clone().unwrap(),
            client,
            1,
            view.options(false),
            view.waker(),
        );
        view.connect(link, None);
        let key = Event::Key {
            key: K::J,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::CTRL,
        };
        let send = |v: &mut CellixView, e: &Event, keyboard| {
            v.events(
                std::slice::from_ref(e),
                keyboard,
                true,
                (false, Modifiers::NONE),
            );
        };
        send(&mut view, &key, true);
        server
            .write_all(&fake::bytes(&[
                fake::welcome(&"a".repeat(32)),
                fake::frame(&fake::grid("code"), 1),
            ]))
            .unwrap();
        fake::until(&mut view, &ctx, |v, _| !v.stale());
        // What it said of being covered (#185) is not this test's.
        let next = || loop {
            let cellix_wire::Incoming::Msg(bytes) = cellix_wire::read(&mut &server).unwrap() else {
                panic!("expected message")
            };
            match cellix_wire::decode::<ClientMsg>(&bytes).unwrap() {
                ClientMsg::Covered(_) => {}
                msg => break msg,
            }
        };
        assert!(matches!(next(), ClientMsg::Hello(_)));
        assert_eq!(next(), ClientMsg::Ack { seq: 1 });
        send(&mut view, &key, false);
        send(&mut view, &key, true);
        send(
            &mut view,
            &Event::Ime(egui::ImeEvent::Commit("東京".into())),
            true,
        );
        assert!(matches!(
            next(),
            ClientMsg::Input(Input::Key {
                key: Key::Char('j'),
                mods: Mods { ctrl: true, .. },
                ..
            })
        ));
        assert_eq!(next(), ClientMsg::Input(Input::Text("東京".into())));
        view.layout = Some(Layout {
            origin: egui::pos2(11., 20.),
            cell: CellPixels::new(16, 36, 36),
            cols: 90,
            rows: 26,
            under: 0,
            scale: 2.,
        });
        send(&mut view, &Event::PointerMoved(egui::pos2(31., 65.)), true);
        for _ in 0..2 {
            send(
                &mut view,
                &Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0., -9.),
                    modifiers: Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                },
                true,
            );
        }
        for kind in [MouseKind::Move, MouseKind::ScrollDown] {
            assert_eq!(
                next(),
                ClientMsg::Input(Input::Mouse {
                    steps: 1,
                    kind,
                    x: 2.5,
                    y: 2.5,
                    mods: Mods::default()
                })
            );
        }
        // The same key becomes a named action once the editor has the
        // keyboard, and goes back to a raw key inside a running program.
        view.set_keyboard(&cellix_wire::Keyboard {
            mac: true,
            keybindings: [("Preferences: Open Settings".into(), vec!["Cmd+J".into()])].into(),
            ..Default::default()
        });
        assert!(matches!(
            next(),
            ClientMsg::Command(cellix_wire::WireCommand::Keyboard(_))
        ));
        for shortcut_actions in [true, false] {
            (&server)
                .write_all(&fake::bytes(&[cellix_wire::ServerMsg::View(
                    cellix_wire::ViewFacts {
                        shortcut_actions,
                        ..Default::default()
                    },
                )]))
                .unwrap();
            fake::until(&mut view, &ctx, |v, _| {
                v.shortcut_actions == shortcut_actions
            });
            send(&mut view, &key, true);
            assert_eq!(view.claims(&key), shortcut_actions);
            if shortcut_actions {
                assert_eq!(
                    next(),
                    ClientMsg::Command(cellix_wire::WireCommand::Shortcut(
                        "Preferences: Open Settings".into()
                    ))
                );
            } else {
                assert!(matches!(
                    next(),
                    ClientMsg::Input(Input::Key {
                        key: Key::Char('j'),
                        ..
                    })
                ));
            }
        }
        for minor in [4, 3] {
            view.welcome.as_mut().unwrap().minor = minor;
            send(
                &mut view,
                &Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: vec2(0., -10.),
                    modifiers: Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                },
                true,
            );
            let expected = if minor == 4 { 10 } else { 1 };
            for _ in 0..10 / expected {
                assert!(
                    matches!(next(), ClientMsg::Input(Input::Mouse { kind: MouseKind::ScrollDown, steps, .. }) if steps == expected)
                );
            }
        }
    }
}
