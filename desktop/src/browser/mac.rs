//! Only the AppKit UI thread owns a browser. The window handle is borrowed
//! just during eframe's draw, including when a workspace is split in two.
use super::State;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::Cell;
use std::ffi::{CStr, CString, c_char, c_void};

unsafe extern "C" {
    fn cellix_webkit_answers() -> bool;
    fn cellix_chromium_check(profile: *const c_char) -> bool;
    fn cellix_chromium_start(root: *const c_char, temporary: bool) -> bool;
    fn cellix_chromium_stop();
    fn cellix_page_profile(
        profile: *const c_char,
        root: *const c_char,
        blocked_port: u16,
    ) -> *mut c_void;
    fn cellix_page_popup(page: *mut c_void) -> *mut c_void;
    #[cfg(feature = "visual")]
    fn cellix_page_sample(page: *mut c_void);
    fn cellix_page_drop(page: *mut c_void);
    fn cellix_page_transfer(page: *mut c_void) -> *mut c_char;
    fn cellix_page_begin_save(page: *mut c_void) -> bool;
    fn cellix_page_cookies(page: *mut c_void, closing: bool) -> *mut c_char;
    fn cellix_page_place(
        page: *mut c_void,
        host: *mut c_void,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        radius: f64,
    );
    fn cellix_page_finish();
    fn cellix_page_act(page: *mut c_void, op: *const c_char, arg: *const c_char);
    fn cellix_page_read(page: *mut c_void) -> *mut c_char;
}

/// Asks WebKit for the old profiles as the first launch does, deleting none.
pub(crate) fn check_webkit() {
    // SAFETY: called on the main thread, before anything else starts.
    assert!(unsafe { cellix_webkit_answers() }, "WebKit did not answer");
    println!("WebKit answered");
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
    assert!(ok, "Chromium did not complete the packaged page check");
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

#[derive(serde::Deserialize, serde::Serialize)]
pub(super) struct Record {
    pub url: String,
    pub data: serde_json::Value,
}

#[derive(serde::Deserialize, serde::Serialize)]
pub(super) struct Sample {
    pub cookies: Vec<serde_json::Value>,
    pub storage: Option<Record>,
}

pub struct Web(
    *mut c_void,
    std::cell::RefCell<Option<std::sync::mpsc::Receiver<super::drive::Answer>>>,
    /// What this tab is emulating, and the tab's own state of it: the person's Clear and the
    /// agent's actions both go through it, so neither undoes the other.
    pub(super) std::sync::Arc<cellix_components::cdp::Kept>,
);

thread_local! {
    static ROOT: Option<CString> = browser_root();
    #[cfg(any(test,feature="visual"))]
    static TEMP: Option<tempfile::TempDir> = tempfile::tempdir().ok();
}

fn browser_root() -> Option<CString> {
    use std::os::unix::ffi::OsStrExt;
    #[cfg(any(test, feature = "visual"))]
    let path = TEMP.with(|dir| dir.as_ref().map(|d| d.path().to_path_buf()))?;
    #[cfg(not(any(test, feature = "visual")))]
    let path = directories::ProjectDirs::from("dev", "Cellix", "Cellix Desktop")?
        .data_dir()
        .join("Chromium");
    std::fs::create_dir_all(&path).ok()?;
    CString::new(path.canonicalize().ok()?.as_os_str().as_bytes()).ok()
}

pub(super) fn store_root() -> Option<std::path::PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    ROOT.with(|c| {
        Some(
            std::path::Path::new(std::ffi::OsStr::from_bytes(c.as_ref()?.as_bytes()))
                .join("Cellix Extensions"),
        )
    })
}

pub(crate) fn shutdown() {
    super::remote::shutdown();
    // SAFETY: the main thread has returned from eframe and dropped the views.
    unsafe { cellix_chromium_stop() }
}

impl Web {
    #[cfg(feature = "visual")]
    pub(super) fn handle(&self) -> *mut c_void {
        self.0
    }

    #[cfg(feature = "visual")]
    pub(super) fn test(root: &CStr, profile: &str) -> Self {
        let profile = CString::new(profile).unwrap();
        // SAFETY: the isolated live harness starts the main loop itself.
        let ptr = unsafe {
            assert!(cellix_chromium_start(root.as_ptr(), true));
            cellix_page_profile(
                profile.as_ptr(),
                root.as_ptr(),
                super::forward::blocked_port().unwrap_or_default(),
            )
        };
        assert!(!ptr.is_null());
        Self::profile(ptr, &profile)
    }

    fn profile(ptr: *mut c_void, profile: &CStr) -> Self {
        let page = Self(ptr, Default::default(), Default::default());
        // A tab can be created while its SSH port is still being reserved.
        // Install the bridge before the very first navigation.
        if !profile.to_bytes().is_empty() {
            page.act("ssh", include_str!("forward.js"));
            page.act("storage", include_str!("storage.js"));
        }
        page
    }

    pub fn new(profile: &str) -> Option<Self> {
        if HOST.get().is_null() {
            return None;
        }
        let profile = CString::new(profile).ok()?;
        ROOT.with(|path| {
            let path = path.as_ref()?;
            // SAFETY: the AppKit thread owns the runtime and both strings.
            let ptr = unsafe {
                if !cellix_chromium_start(path.as_ptr(), cfg!(any(test, feature = "visual"))) {
                    return None;
                }
                cellix_page_profile(
                    profile.as_ptr(),
                    path.as_ptr(),
                    if profile.to_bytes().is_empty() {
                        0
                    } else {
                        super::forward::blocked_port()?
                    },
                )
            };
            (!ptr.is_null()).then(|| Self::profile(ptr, &profile))
        })
    }
    pub fn popup(&self) -> Option<Self> {
        // SAFETY: Takes ownership of the child retained by its opener.
        let ptr = unsafe { cellix_page_popup(self.0) };
        (!ptr.is_null()).then(|| Self(ptr, Default::default(), Default::default()))
    }
    pub fn place(&self, ctx: &egui::Context, rect: egui::Rect, radius: f32) {
        let ratio = ctx.pixels_per_point() / ctx.native_pixels_per_point().unwrap_or(1.);
        // SAFETY: both the retained Chromium tab and the borrowed NSView
        // live through the synchronous call. Coordinates are AppKit points.
        unsafe {
            cellix_page_place(
                self.0,
                HOST.get(),
                (rect.left() * ratio) as f64,
                (rect.top() * ratio) as f64,
                (rect.width() * ratio) as f64,
                (rect.height() * ratio) as f64,
                (radius * ratio) as f64,
            );
        }
    }
    /// What the tab is emulating for a check, or nothing.
    pub fn emulation(&self) -> String {
        self.2.summary()
    }
    /// An action is running on this tab now.
    pub fn acting(&self) -> bool {
        self.1.borrow().is_some()
    }
    pub fn emulating_phone(&self) -> bool {
        self.2.mobile()
    }
    /// Clear: the state goes now, and the live DevTools session (which lasts as long as the
    /// tab) is reset behind it; see `retry_clear` for when the page has no channel yet.
    pub fn clear_emulation(&self) {
        if self.2.clear() {
            self.retry_clear();
        }
    }
    /// The strip says Clearing until the session is reset.
    pub fn clearing(&self) -> bool {
        self.2.clearing()
    }
    /// Called each frame while clearing: a reset that had no channel to go on tries again.
    pub fn retry_clear(&self) {
        if self.2.clearing() {
            super::chromium::clear(self.0, self.2.clone());
        }
    }
    pub fn command(&self, task: &cellix_wire::browser::Task, expected: &str) {
        *self.1.borrow_mut() = Some(super::chromium::command(
            self.0,
            task,
            expected,
            self.2.clone(),
        ));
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
    /// A phone-sized dark tab, for the scenes that picture the marker.
    #[cfg(feature = "visual")]
    pub fn emulate_sample(&self) {
        let (mut state, epoch) = self.2.begin();
        state.viewport = Some((390, 844, 300, true, true));
        state.scheme = Some(true);
        self.2.finish(epoch, state);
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
    pub(super) fn transfer(&self) -> Option<cellix_wire::profile::Request> {
        use base64::Engine;
        use cellix_wire::profile::Request;
        // SAFETY: the owner thread takes one private allocation from the live tab.
        let record: serde_json::Value = unsafe {
            let raw = cellix_page_transfer(self.0);
            if raw.is_null() {
                return None;
            }
            let parsed = serde_json::from_slice(CStr::from_ptr(raw).to_bytes());
            libc::free(raw.cast());
            parsed.unwrap_or_default()
        };
        Some(if let Some(name) = record["name"].as_str() {
            Request::Begin { name: name.into() }
        } else if let Some(chunk) = record["chunk"].as_str()
            && let Ok(data) = base64::engine::general_purpose::STANDARD.decode(chunk)
        {
            Request::Chunk(data)
        } else if record["finish"] == true {
            Request::Finish
        } else {
            Request::Cancel
        })
    }

    pub(super) fn seed(&self, target: &str, data: &serde_json::Value) {
        if let Ok(origin) = cellix_wire::browser::site(target) {
            let args = serde_json::json!({"origin":origin, "data":data});
            let script = include_str!("storage.js");
            self.act(
                "seed",
                &format!(
                    "{script}(JSON.parse({}))",
                    serde_json::Value::String(args.to_string())
                ),
            );
        }
    }

    pub(super) fn begin_save(&self) -> bool {
        // SAFETY: the tab is owned by this AppKit thread and retained
        // through completion by the shared profile.
        unsafe { cellix_page_begin_save(self.0) }
    }

    pub(super) fn cookies(&self, closing: bool) -> Option<Sample> {
        // SAFETY: AppKit owns the live tab and transfers one strdup allocation.
        unsafe {
            let raw = cellix_page_cookies(self.0, closing);
            if raw.is_null() {
                return None;
            }
            let data = serde_json::from_slice(CStr::from_ptr(raw).to_bytes()).ok();
            libc::free(raw.cast());
            data
        }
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
            let mut state: State = reply.unwrap_or_else(|error| State {
                error: format!("Could not read the page state. {error}"),
                ..State::default()
            });
            let mut pending = self.1.borrow_mut();
            if let Some(recv) = pending.as_ref()
                && let Ok(answer) = recv.try_recv()
            {
                state.answer = Some(answer);
                *pending = None;
            }
            state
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

/// The renderer sandbox admits the framework inside the host app. A raw
/// development executable must enter the matching app before starting AppKit.
#[cfg(any(debug_assertions, feature = "visual"))]
pub(crate) fn development_bundle() -> std::io::Result<()> {
    use std::{
        fs,
        os::unix::{fs::MetadataExt, process::CommandExt},
        path::Path,
        process::Command,
    };
    let Some(bundle) = option_env!("CELLIX_DEV_BUNDLE") else {
        return Ok(());
    };
    let exe = std::env::current_exe()?;
    if exe
        .ancestors()
        .nth(3)
        .and_then(|p| p.extension())
        .is_some_and(|s| s == "app")
    {
        return Ok(());
    }
    let bin = Path::new(bundle).join("Contents/MacOS");
    fs::create_dir_all(&bin)?;
    let target = bin.join("cellix-desktop");
    let source = fs::metadata(&exe)?;
    if !target
        .metadata()
        .is_ok_and(|m| m.ino() == source.ino() && m.dev() == source.dev())
    {
        let tmp = tempfile::tempdir_in(&bin)?;
        let staged = tmp.path().join("cellix-desktop");
        if fs::hard_link(&exe, &staged).is_err() {
            fs::copy(&exe, &staged)?;
        }
        fs::rename(staged, &target)?;
    }
    Err(Command::new(target)
        .args(std::env::args_os().skip(1))
        .env("CELLIX_DEV_ORIGINAL", exe)
        .exec())
}
