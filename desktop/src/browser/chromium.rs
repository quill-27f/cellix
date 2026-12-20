//! Synchronous CDP calls run on a worker. The native endpoint processes
//! each call on AppKit's queue and invalidates it when the tab goes away.
use super::drive::Answer;
use cellix_components::cdp::{self, Console, Emulated, Kept, Transport};
use cellix_wire::browser::Task;
use serde_json::Value;
use std::ffi::{CStr, CString, c_char, c_void};
use std::sync::mpsc::{self, Receiver};

unsafe extern "C" {
    fn cellix_page_channel(page: *mut c_void) -> *mut c_void;
    fn cellix_channel_request(
        channel: *mut c_void,
        method: *const c_char,
        args: *const c_char,
    ) -> *mut c_char;
    fn cellix_channel_stopped(channel: *mut c_void) -> bool;
    fn cellix_channel_drop(channel: *mut c_void);
}

struct Channel {
    handle: *mut c_void,
    console: Console,
    media: Emulated,
}

// SAFETY: the unique endpoint contains an atomic cancellation flag and
// forwards calls to the UI queue. No NSView passes to the worker.
unsafe impl Send for Channel {}

impl Drop for Channel {
    fn drop(&mut self) {
        // SAFETY: this is the unique owner of the opaque handle.
        unsafe { cellix_channel_drop(self.handle) }
    }
}

impl Transport for Channel {
    fn request(&mut self, method: &'static str, params: Value) -> Result<Value, String> {
        let name = CString::new(method).unwrap();
        let body = CString::new(params.to_string()).unwrap();
        // SAFETY: both C strings live until the call returns. The copied
        // reply belongs to us and we free it even when decoding fails.
        let mut reply: Value = unsafe {
            let raw = cellix_channel_request(self.handle, name.as_ptr(), body.as_ptr());
            if raw.is_null() {
                return Err(if self.cancelled() {
                    "Browser action cancelled".into()
                } else {
                    format!("Chromium could not perform {method}")
                });
            }
            let parsed = serde_json::from_slice(CStr::from_ptr(raw).to_bytes());
            libc::free(raw.cast());
            parsed.map_err(|_| "Invalid Chromium reply")?
        };
        if let Some(events) = reply["events"].as_array() {
            for event in events {
                self.console.event(event);
            }
        }
        Ok(reply["result"].take())
    }
    fn cancelled(&self) -> bool {
        // SAFETY: the endpoint lives for this borrow.
        unsafe { cellix_channel_stopped(self.handle) }
    }
    fn highlight(&mut self, bounds: [f64; 4]) {
        let _ = self.request("Cellix.field", serde_json::json!({"box":bounds}));
    }
    fn console(&mut self) -> &mut Console {
        &mut self.console
    }
    fn emulated(&mut self) -> &mut Emulated {
        &mut self.media
    }
}

pub(super) fn command(
    page: *mut c_void,
    task: &Task,
    expected: &str,
    kept: std::sync::Arc<Kept>,
) -> Receiver<Answer> {
    // SAFETY: only called from the owning AppKit view's draw callback.
    let handle = unsafe { cellix_page_channel(page) };
    let (send, recv) = mpsc::channel();
    let task = task.clone();
    if handle.is_null() {
        let _ = send.send(Answer::new(task.id, Err("The page closed".into())));
        return recv;
    }
    let mut channel = Channel {
        handle,
        console: Console::default(),
        media: Emulated::default(),
    };
    let url = expected.to_owned();
    std::thread::spawn(move || {
        // One action at a time on the tab, and none in the middle of a Clear's reset.
        let running = kept.running();
        // A Clear may have left the live session's reset to whoever runs next: this action.
        let _ = kept.settle(&running, &mut channel, "tab");
        let (media, epoch) = kept.begin();
        channel.media = media;
        let run = || {
            let context = cdp::current(&mut channel, "tab")?;
            if context.url != url {
                return Err("The approved page changed".into());
            }
            cdp::act(&mut channel, "tab", task.action.verb, &context.document)
        };
        let answer = run();
        // Dropped if a Clear came in while this ran.
        kept.finish(epoch, channel.media.clone());
        let _ = send.send(Answer::new(task.id, answer));
    });
    recv
}

/// The reset that follows a Clear, on the live session of the page the person cleared. False if
/// the page had no channel to reset on: the strip says Clearing and the draw loop tries again.
pub(super) fn clear(page: *mut c_void, kept: std::sync::Arc<Kept>) -> bool {
    if !kept.begin_settle() {
        return true;
    }
    // SAFETY: only called from the owning AppKit view's draw callback.
    let handle = unsafe { cellix_page_channel(page) };
    if handle.is_null() {
        kept.end_settle();
        return false;
    }
    let mut channel = Channel {
        handle,
        console: Console::default(),
        media: Emulated::default(),
    };
    std::thread::spawn(move || {
        let running = kept.running();
        let _ = kept.settle(&running, &mut channel, "tab");
        kept.end_settle();
    });
    true
}
