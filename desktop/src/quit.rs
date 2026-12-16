//! Quit requests that never become a window close. On macOS, Cmd+Q, the app
//! menu's Quit and the Dock's Quit all call `-[NSApplication terminate:]`.
//! winit's delegate has no `applicationShouldTerminate:`, so AppKit closes the
//! windows itself and exits: eframe sees no `close_requested`, and the Stop or
//! Keep Running dialog never shows. This adds the missing hook. It cancels the
//! termination and hands the request to `Desktop`, which asks as it does for
//! the window's close button. Logout, restart and shutdown must not be held up
//! behind a person who is away, so those ask the editors to keep running and
//! reply when they have answered.
#[cfg(any(test, target_os = "macos"))]
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

const NONE: u8 = 0;
const PERSON: u8 = 1;
const SYSTEM: u8 = 2;

static REQUEST: AtomicU8 = AtomicU8::new(NONE);
static OPEN: AtomicBool = AtomicBool::new(false);
#[cfg(any(test, target_os = "macos"))]
static WAKE: OnceLock<egui::Context> = OnceLock::new();

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Quit {
    /// Cmd+Q, the app menu or the Dock.
    Person,
    /// Logout, restart or shutdown.
    System,
}

/// Whether anything is open to ask about. With nothing open, a quit goes ahead.
pub(super) fn publish(open: bool) {
    OPEN.store(open, Ordering::Relaxed);
}

/// What the delegate does with a terminate request: true holds it back for
/// `Desktop` to answer.
#[cfg(any(test, target_os = "macos"))]
pub(super) fn request(system: bool) -> bool {
    if !OPEN.load(Ordering::Relaxed) {
        return false;
    }
    REQUEST.store(if system { SYSTEM } else { PERSON }, Ordering::Relaxed);
    if let Some(ctx) = WAKE.get() {
        ctx.request_repaint();
    }
    true
}

pub(super) fn take() -> Option<Quit> {
    match REQUEST.swap(NONE, Ordering::Relaxed) {
        PERSON => Some(Quit::Person),
        SYSTEM => Some(Quit::System),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
pub(super) use mac::{install, reply};
#[cfg(not(target_os = "macos"))]
pub(super) fn install(_: &egui::Context) {}
#[cfg(not(target_os = "macos"))]
pub(super) fn reply(_: bool) {}

#[cfg(target_os = "macos")]
mod mac {
    use objc2::ffi::class_addMethod;
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2::{msg_send, sel};

    const TERMINATE_CANCEL: usize = 0;
    const TERMINATE_NOW: usize = 1;
    const TERMINATE_LATER: usize = 2;

    const fn code(s: &[u8; 4]) -> u32 {
        u32::from_be_bytes(*s)
    }

    /// Whether the quit Apple event came from the system rather than a person.
    /// A person's quit has no event or no reason, or the plain `quit` reason.
    fn from_system() -> bool {
        // SAFETY: plain Foundation messages on the main thread; each result is
        // nil-checked and the selectors exist on these classes.
        unsafe {
            let Some(class) = AnyClass::get(c"NSAppleEventManager") else {
                return false;
            };
            let manager: *mut AnyObject = msg_send![class, sharedAppleEventManager];
            if manager.is_null() {
                return false;
            }
            let event: *mut AnyObject = msg_send![manager, currentAppleEvent];
            if event.is_null() {
                return false;
            }
            let reason: *mut AnyObject =
                msg_send![event, attributeDescriptorForKeyword: code(b"why?")];
            if reason.is_null() {
                return false;
            }
            let value: u32 = msg_send![reason, enumCodeValue];
            value != 0 && value != code(b"quit")
        }
    }

    extern "C" fn should_terminate(_: *mut AnyObject, _: Sel, _: *mut AnyObject) -> usize {
        let system = from_system();
        match (super::request(system), system) {
            (false, _) => TERMINATE_NOW,
            (true, false) => TERMINATE_CANCEL,
            (true, true) => TERMINATE_LATER,
        }
    }

    /// Answer a terminate that was deferred for the system.
    pub(in super::super) fn reply(quit: bool) {
        if cfg!(test) {
            return;
        }
        // SAFETY: NSApplication's reply message, sent from the main thread.
        unsafe {
            if let Some(class) = AnyClass::get(c"NSApplication") {
                let app: *mut AnyObject = msg_send![class, sharedApplication];
                if !app.is_null() {
                    let _: () = msg_send![app, replyToApplicationShouldTerminate: quit];
                }
            }
        }
    }

    /// Call once the window exists, so winit's delegate is in place.
    pub(in super::super) fn install(ctx: &egui::Context) {
        let _ = super::WAKE.set(ctx.clone());
        // SAFETY: adds one method to winit's delegate class, then sets the same
        // delegate again so AppKit asks again which methods it answers.
        unsafe {
            let Some(app_class) = AnyClass::get(c"NSApplication") else {
                return;
            };
            let app: *mut AnyObject = msg_send![app_class, sharedApplication];
            if app.is_null() {
                return;
            }
            let delegate: *mut AnyObject = msg_send![app, delegate];
            if delegate.is_null() {
                return;
            }
            let class: &AnyClass = msg_send![delegate, class];
            let imp: extern "C" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize = should_terminate;
            class_addMethod(
                std::ptr::from_ref(class).cast_mut(),
                sel!(applicationShouldTerminate:),
                std::mem::transmute::<
                    extern "C" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize,
                    Imp,
                >(imp),
                c"Q@:@".as_ptr(),
            );
            let _: () = msg_send![app, setDelegate: std::ptr::null_mut::<AnyObject>()];
            let _: () = msg_send![app, setDelegate: delegate];
        }
    }
}

/// Tests share these statics, so those that use them take this first.
#[cfg(test)]
pub(super) static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
