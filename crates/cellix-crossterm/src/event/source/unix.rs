// cellix-crossterm: whether an event is a key pressed or repeated or a button going down, all
// that `event::expire_partial` drops: only those answer what's on the screen. The word that the
// window went behind, a button's release that ends a drag, a paste or a terminal's reply comes
// however late.
pub(crate) fn presses(event: &crate::event::InternalEvent) -> bool {
    use crate::event::{Event, InternalEvent, KeyEventKind, MouseEventKind};
    match event {
        InternalEvent::Event(Event::Key(key)) => key.kind != KeyEventKind::Release,
        InternalEvent::Event(Event::Mouse(mouse)) => matches!(mouse.kind, MouseEventKind::Down(_)),
        _ => false,
    }
}

#[cfg(feature = "use-dev-tty")]
pub(crate) mod tty;

#[cfg(not(feature = "use-dev-tty"))]
pub(crate) mod mio;

#[cfg(feature = "use-dev-tty")]
pub(crate) use self::tty::UnixInternalEventSource;

#[cfg(not(feature = "use-dev-tty"))]
pub(crate) use self::mio::UnixInternalEventSource;
