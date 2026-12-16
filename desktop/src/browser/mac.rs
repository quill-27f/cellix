//! Only the AppKit UI thread owns a browser. The window handle is borrowed
//! just during eframe's draw, including when a workspace is split in two.
use super::State;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::Cell;
use std::ffi::{CStr, CString, c_char, c_void};

unsafe extern "C" {
    fn cellix_chromium_check(profile: *const c_char) -> bool;
    fn cellix_page_command(page: *mut c_void, script: *const c_char, request: *const c_char);
    fn cellix_page_profile(profile: *const c_char) -> *mut c_void;
    fn cellix_page_popup(page: *mut c_void) -> *mut c_void;
    #[cfg(feature = "visual")]
    fn cellix_page_sample(page: *mut c_void);
    fn cellix_page_drop(page: *mut c_void);
    fn cellix_page_place(page: *mut c_void, host: *mut c_void, x: f64, y: f64, w: f64, h: f64);
    fn cellix_page_finish();
    fn cellix_page_act(page: *mut c_void, op: *const c_char, arg: *const c_char);
    fn cellix_page_read(page: *mut c_void) -> *mut c_char;
}

/// Run from the signed bundle, with neither a network site nor an existing
/// profile. The title must be written by JavaScript in the sandboxed renderer.
pub(crate) fn check_package() {
    use std::os::unix::ffi::OsStrExt;
    let profile = tempfile::tempdir().expect("private temporary Chromium profile");
    let path = profile
        .path()
        .canonicalize()
        .expect("absolute profile path");
    let path = CString::new(path.as_os_str().as_bytes()).expect("profile path");
    // SAFETY: Runs on the AppKit thread before eframe starts. The profile
    // and its C string live until the last Chromium helper has closed.
    let ok = unsafe { cellix_chromium_check(path.as_ptr()) };
    if !ok {
        if let Ok(log) = std::fs::read_to_string(profile.path().join("chromium.log")) {
            eprintln!("{log}");
        }
        panic!("Chromium did not complete the packaged page check");
    }
    println!("Cellix renderer ready");
}

thread_local! {
    static HOST:Cell<*mut c_void>=const {Cell::new(std::ptr::null_mut())};
}

pub fn in_window(frame: &eframe::Frame, draw: impl FnOnce()) {
    let host = frame
        .window_handle()
        .ok()
        .and_then(|handle| match handle.as_raw() {
            RawWindowHandle::AppKit(raw) => Some(raw.ns_view.as_ptr()),
            _ => None,
        });
    HOST.set(host.unwrap_or_default());
    draw();
    HOST.set(std::ptr::null_mut());
    // SAFETY: eframe calls us on the main thread. This hides NSViews
    // belonging to pages which did not draw this frame.
    unsafe {
        cellix_page_finish();
    }
}

pub struct Web(*mut c_void);

impl Web {
    pub fn new(profile: &str) -> Option<Self> {
        if HOST.get().is_null() {
            return None;
        }
        // SAFETY: only called from the main-thread draw callback.
        let profile = CString::new(profile).ok()?;
        let ptr = unsafe { cellix_page_profile(profile.as_ptr()) };
        (!ptr.is_null()).then(|| Self(ptr))
    }
    pub fn popup(&self) -> Option<Self> {
        // SAFETY: Takes ownership of the child retained by its opener.
        let ptr = unsafe { cellix_page_popup(self.0) };
        (!ptr.is_null()).then(|| Self(ptr))
    }
    pub fn place(&self, ctx: &egui::Context, rect: egui::Rect) {
        let ratio = ctx.pixels_per_point() / ctx.native_pixels_per_point().unwrap_or(1.);
        // SAFETY: both the retained WebKit object and the borrowed NSView
        // live through the synchronous call. Coordinates are AppKit points.
        unsafe {
            cellix_page_place(
                self.0,
                HOST.get(),
                (rect.left() * ratio) as f64,
                (rect.top() * ratio) as f64,
                (rect.width() * ratio) as f64,
                (rect.height() * ratio) as f64,
            );
        }
    }
    pub fn command(&self, task: &cellix_wire::browser::Task, expected: &str) {
        let request =
            serde_json::json!({"id":task.id,"expected":expected,"operation":task.action.verb});
        let script =
            CString::new(cellix_wire::browser::PAGE_SCRIPT).expect("fixed browser operations");
        let args = CString::new(request.to_string()).expect("JSON escapes control characters");
        // SAFETY: the WebKit bridge copies both values before returning.
        unsafe {
            cellix_page_command(self.0, script.as_ptr(), args.as_ptr());
        }
    }
    pub fn act(&self, op: &str, arg: &str) {
        let (Ok(op), Ok(arg)) = (CString::new(op), CString::new(arg)) else {
            return;
        };
        // SAFETY: both strings outlive the message, which copies its arguments.
        unsafe {
            cellix_page_act(self.0, op.as_ptr(), arg.as_ptr());
        }
    }
    #[cfg(feature = "visual")]
    pub fn load_sample(&self) {
        // SAFETY: this is called from the main-thread draw callback.
        unsafe {
            cellix_page_sample(self.0);
        }
    }
    pub fn preview(ctx: &egui::Context, bytes: &[u8]) -> Option<egui::TextureHandle> {
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
            .read_info()
            .ok()?;
        let mut pixels = vec![0; reader.output_buffer_size()?];
        let frame = reader.next_frame(&mut pixels).ok()?;
        let size = [frame.width as usize, frame.height as usize];
        let image = match frame.color_type {
            png::ColorType::Rgba => egui::ColorImage::from_rgba_unmultiplied(size, &pixels),
            png::ColorType::Rgb => egui::ColorImage::from_rgb(size, &pixels),
            _ => return None,
        };
        Some(ctx.load_texture("selected page", image, Default::default()))
    }
    pub fn read(&self) -> State {
        // SAFETY: this transfers one strdup allocation. Deserialize into
        // owned strings before releasing the temporary buffer.
        unsafe {
            let json = cellix_page_read(self.0);
            if json.is_null() {
                return State::default();
            }
            let reply = serde_json::from_slice(CStr::from_ptr(json).to_bytes());
            libc::free(json.cast());
            reply.unwrap_or_else(|error| State {
                error: format!("Could not read the page state. {error}"),
                ..State::default()
            })
        }
    }
}

impl Drop for Web {
    fn drop(&mut self) {
        // SAFETY: this is the unique owner of the retained page.
        unsafe {
            cellix_page_drop(self.0);
        }
    }
}
