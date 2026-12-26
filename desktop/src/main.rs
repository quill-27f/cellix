mod alerts;
mod away;
mod bootstrap;
#[cfg(target_os = "macos")]
mod browser;
mod cellix_view;
mod chrome;
mod closing;
mod credentials;
mod discovery;
mod door;
mod files;
mod folders;
mod graphics;
mod grid_paint;
mod launcher;
mod machines;
mod monitor;
mod native;
mod preferences;
mod quit;
pub mod recovery;
mod remote_sessions;
mod restart;
mod servers;
mod split_menu;
#[cfg(any(test, target_os = "macos"))]
mod store;
// The CLI's own: how the person's login shell is asked for its PATH, shared by its path.
#[cfg(target_os = "macos")]
#[allow(dead_code)]
#[path = "../../crates/cellix/src/shell_path.rs"]
mod shell_path;
mod style;
mod terminal;
mod update;
mod views;
mod window;
mod wire_link;
mod workspace;

use cellix_desktop::{Bookmark, Kind, Library, Machine, Theme, cli};
use egui::{Color32, Context, Key, Modifiers, Ui};
use recovery::Profile;
use std::path::PathBuf;
use terminal::Terminal;

fn app_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/cellix.png"))
        .expect("bundled Cellix icon")
}

/// Desktop's own folders are the person's alone, as the CLI's are, before anything is kept in
/// them: they hold copies of files opened from other machines, the names signed in with, the
/// sites approved and, on a Mac, the browser's profile (0.40.1). One that can't be closed stops
/// nothing.
fn close_own_folders() {
    let Some(own) = directories::ProjectDirs::from("dev", "Cellix", "Cellix Desktop") else {
        return;
    };
    for folder in [own.config_dir(), own.data_dir(), own.cache_dir()] {
        if let Err(e) = cellix_components::private::close(folder) {
            let folder = folder.display();
            eprintln!("cellix-desktop: {folder} couldn't be closed to other accounts: {e}");
        }
    }
}

fn main() -> eframe::Result {
    credentials::askpass();
    close_own_folders();
    // Before the development bundle, which it doesn't need.
    #[cfg(target_os = "macos")]
    if std::env::args_os()
        .nth(1)
        .is_some_and(|s| s == "--check-webkit")
    {
        browser::check_webkit();
        return Ok(());
    }
    #[cfg(all(target_os = "macos", any(debug_assertions, feature = "visual")))]
    browser::development_bundle().expect("launch the development browser bundle");
    if std::env::args_os()
        .nth(1)
        .is_some_and(|s| s == "--version" || s == "-V")
    {
        println!("cellix-desktop {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    if std::env::args_os()
        .nth(1)
        .is_some_and(|s| s == "--check-browser")
    {
        browser::check_package();
        return Ok(());
    }
    #[cfg(all(feature = "visual", target_os = "macos"))]
    if std::env::args_os()
        .nth(1)
        .is_some_and(|s| s == "--browser-fixture")
    {
        browser::fixture::check(&std::env::args().skip(2).collect::<Vec<_>>());
        return Ok(());
    }
    #[cfg(all(target_os = "macos", not(any(test, feature = "visual"))))]
    browser::migration::migrate();
    recovery::warm_shell_path();
    let options = eframe::NativeOptions {
        clipboard_shortcuts: false,
        viewport: window::viewport(cfg!(target_os = "macos"))
            .with_icon(app_icon())
            .with_inner_size(if cfg!(feature = "visual") {
                match std::env::args().nth(1).as_deref() {
                    Some("--visual=settings-notifications") => [1024., 880.],
                    Some("--visual=launcher" | "--visual=profile") => [938., 760.],
                    Some("--visual=local-agents" | "--visual=guest-editors") => [1480., 920.],
                    // A bar too narrow for the offer's whole words (#109).
                    Some("--visual=offer-narrow-dark") => [720., 520.],
                    _ => [1024., 640.],
                }
            } else {
                [1190., 780.]
            })
            .with_min_inner_size([680., 440.]),
        ..Default::default()
    };
    let result = eframe::run_native(
        "Cellix",
        options,
        Box::new(|cc| {
            #[cfg(all(feature = "visual", unix))]
            if let Some(scene) = std::env::args()
                .nth(1)
                .and_then(|s| s.strip_prefix("--visual=").map(str::to_owned))
            {
                return Ok(Box::new(visual::scene(&cc.egui_ctx, &scene)?));
            }
            let path = directories::ProjectDirs::from("dev", "Cellix", "Cellix Desktop")
                .ok_or("Cannot find the configuration directory")?
                .config_dir()
                .join("desktop.json");
            quit::install(&cc.egui_ctx);
            #[cfg(target_os = "macos")]
            if std::env::args_os().nth(1).is_some_and(|s| s == "--browser") {
                let args: Vec<_> = std::env::args().skip(2).collect();
                let Some((folder, url, driver)) = browser_args(&args) else {
                    return Err("Expected --browser FOLDER URL [AGENT]".into());
                };
                return Ok(Box::new(Desktop::load_window(
                    path,
                    &cc.egui_ctx,
                    Some((folder, url, driver)),
                )?));
            }
            Ok(Box::new(Desktop::load(path, &cc.egui_ctx)?))
        }),
    );
    #[cfg(target_os = "macos")]
    browser::shutdown();
    result
}

/// `--browser FOLDER URL [AGENT]`: the page, and the agent that asked for it, whom the person
/// is asked about before it opens. The page's own opener has none.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn browser_args(args: &[String]) -> Option<(&str, &str, Option<&str>)> {
    match args {
        [folder, url] => Some((folder, url, None)),
        [folder, url, agent] if !agent.is_empty() => Some((folder, url, Some(agent))),
        _ => None,
    }
}

fn shell() -> PathBuf {
    if cfg!(windows) {
        std::env::var_os("COMSPEC")
            .unwrap_or_else(|| "cmd.exe".into())
            .into()
    } else {
        std::env::var_os("SHELL")
            .unwrap_or_else(|| "/bin/sh".into())
            .into()
    }
}

#[cfg(test)]
thread_local! {
    /// The CLI a test's local workspaces run: never whatever `cellix` is on PATH.
    static TEST_CLI: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// The CLI a local workspace runs: the one beside Desktop, or else on PATH.
fn local_cli() -> PathBuf {
    #[cfg(test)]
    if let Some(cli) = TEST_CLI.with(|cli| cli.borrow().clone()) {
        return cli;
    }
    #[cfg(all(target_os = "macos", any(debug_assertions, feature = "visual")))]
    if let Some(exe) = std::env::var_os("CELLIX_DEV_ORIGINAL") {
        return cli(Some(std::path::Path::new(&exe)));
    }
    cli(std::env::current_exe().ok().as_deref())
}

fn profile(b: &Bookmark, theme: Theme) -> Profile {
    let directory = b.directory.clone();
    let theme = theme.argument();
    match b.kind {
        Kind::Local => Profile::Local {
            executable: local_cli(),
            directory: directory.into(),
            theme,
        },
        Kind::Ssh => Profile::Ssh {
            alias: b.host.clone(),
            keepalive: b.keepalive_seconds(),
            directory,
            theme,
        },
        Kind::Vitrine if directory.is_empty() => Profile::RemoteShell {
            alias: b.host.clone(),
            guest: true,
            keepalive: Some(b.keepalive_seconds()),
            directory: "~".into(),
            remote: r#"exec "${SHELL:-/bin/sh}" -l"#.into(),
        },
        Kind::Vitrine => Profile::Vitrine {
            picker: false,
            machine: b.host.clone(),
            keepalive: b.keepalive_seconds(),
            directory,
            theme,
        },
        Kind::RemoteCommand => Profile::RemoteCommand {
            executable: b.host.clone().into(),
            directory,
            theme,
        },
        Kind::Shell => Profile::Shell {
            executable: shell(),
            directory: directory.into(),
        },
        Kind::Custom => Profile::Custom {
            executable: b.host.clone().into(),
            args: vec![],
        },
    }
}

fn standalone(b: &Bookmark) -> bool {
    matches!(b.kind, Kind::Shell | Kind::Custom)
        || (b.kind != Kind::Local && b.directory.is_empty())
}

// Validate the transport before launching it. An empty directory on these
// temporary remote tabs distinguishes a login shell from any project.
fn login_terminal(mut entry: Bookmark) -> Result<(Bookmark, Profile), String> {
    entry.name = "Terminal".into();
    if matches!(entry.kind, Kind::Local | Kind::Shell) {
        entry.kind = Kind::Shell;
        entry.directory = directories::BaseDirs::new()
            .ok_or("Cannot find the home directory.")?
            .home_dir()
            .display()
            .to_string();
        entry.host.clear();
    } else {
        entry.directory = "~".into();
    }
    entry.validate()?;
    if entry.kind != Kind::Shell {
        entry.directory.clear();
    }
    let login = r#"exec "${SHELL:-/bin/sh}" -l"#;
    let profile = match entry.kind {
        Kind::RemoteCommand => Profile::Custom {
            executable: entry.host.clone().into(),
            args: vec![login.into()],
        },
        Kind::Ssh | Kind::Vitrine => Profile::RemoteShell {
            alias: entry.host.clone(),
            guest: entry.kind == Kind::Vitrine,
            keepalive: Some(entry.keepalive_seconds()),
            remote: login.into(),
            directory: "~".into(),
        },
        Kind::Shell | Kind::Custom => profile(&entry, Theme::Auto),
        Kind::Local => unreachable!(),
    };
    Ok((entry, profile))
}

fn workspace_shell(b: &Bookmark) -> Option<Profile> {
    match b.kind {
        _ if standalone(b) => None,
        Kind::Local => Some(Profile::Shell {
            executable: shell(),
            directory: b.directory.clone().into(),
        }),
        Kind::Ssh | Kind::Vitrine | Kind::RemoteCommand => {
            let path = bootstrap::remote_path(&b.directory);
            let command = format!(r#"cd -- {path} && exec "${{SHELL:-/bin/sh}}" -l"#);
            if b.kind == Kind::RemoteCommand {
                Some(Profile::Custom {
                    executable: b.host.clone().into(),
                    args: vec![command],
                })
            } else {
                Some(Profile::RemoteShell {
                    alias: b.host.clone(),
                    guest: b.kind == Kind::Vitrine,
                    keepalive: b.keepalive.map(|_| b.keepalive_seconds()),
                    remote: command,
                    directory: b.directory.clone(),
                })
            }
        }
        _ => None,
    }
}

/// What Ctrl+click in a workspace's shell panel named opens in the workspace.
fn open_from_shell(client: &mut Terminal, shell: Option<&mut Terminal>, ctx: &Context) {
    if let Some(link) = shell.and_then(Terminal::take_opened) {
        client.open_link(ctx, link);
    }
}

struct Tab {
    entry: Bookmark,
    client: Terminal,
    shell: Option<Terminal>,
    in_shell: bool,
    shell_focus: bool,
    disconnected: bool,
}

impl Tab {
    fn tick(&mut self, ctx: &Context) {
        self.client.tick(ctx);
        open_from_shell(&mut self.client, self.shell.as_mut(), ctx);
        if let Some(term) = &mut self.shell {
            term.tick(ctx);
            // A clean child exit finishes only the dock. The next toggle must
            // spawn a fresh PTY rather than focus an unwritable session.
            if term.exited_cleanly {
                self.in_shell = false;
                self.shell_focus = false;
                self.shell = None;
                self.client.focus_on_entry(true);
                ctx.request_repaint();
            }
        }
    }

    fn active(&mut self) -> &mut Terminal {
        if self.in_shell && self.shell_focus {
            self.shell.as_mut().unwrap_or(&mut self.client)
        } else {
            &mut self.client
        }
    }

    fn toggle_shell(&mut self) {
        if let Some(command) = workspace_shell(&self.entry) {
            self.shell
                .get_or_insert_with(|| self.client.alongside(command, None));
            self.in_shell = !self.in_shell;
            self.shell_focus = self.in_shell;
            self.active().focus_on_entry(true);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Compass,
    Notifications,
    Machine,
    Home,
    Session,
    Edit,
    Settings,
    Search,
    Diagnostics,
    Close,
}

struct Desktop {
    mark: egui::TextureHandle,
    /// The Machine page's reading, while it's up.
    monitor: monitor::Monitor,
    split: Option<[usize; 2]>,
    /// The pair last split, kept by what each side opens so a closed tab can't shift it.
    last_split: Option<[Bookmark; 2]>,
    /// The side of the split whose workspace the menu is changing.
    split_side: Option<usize>,
    divider: f32,
    updates: update::Updater,
    alerts: alerts::Center,
    compass_target: Option<(Bookmark, Option<std::time::Instant>)>,
    running: discovery::Running,
    // A logout or shutdown quit is waiting for the editors' answers.
    system_quit: bool,
    remote: remote_sessions::Catalog,
    /// Each machine's workspace servers, listed while its page is open (#107).
    servers: servers::Servers,
    path: PathBuf,
    // A window opened from the terminal must leave the main window's
    // restore list and Keep Running state alone.
    browser_window: bool,
    /// Workspace servers being restarted on their machines (`restart`).
    restarting: Vec<restart::Restarting>,
    /// Restarts that found their server not answering, each waiting for the person's answer,
    /// asked in turn.
    hung: Vec<restart::Hung>,
    /// Workspaces whose server was ended by force, to open their folder again (`restart`).
    following: Vec<restart::Following>,
    /// A scene's: each open workspace's row shows its menu, as a right press opens it.
    open_row_menu: bool,
    library: Library,
    saved: Library,
    tabs: Vec<Tab>,
    current: usize,
    space: String,
    page: Page,
    closing: closing::Closing,
    login: credentials::Form,
    machine: Option<Bookmark>,
    recents: Vec<Bookmark>,
    machine_form: Option<machines::Form>,
    naming_bookmark: bool,
    draft: Bookmark,
    editing: Option<usize>,
    removing: Option<Bookmark>,
    query: String,
    picker: Option<folders::FolderPicker>,
    focus: bool,
    error: String,
    previous: Vec<(Bookmark, Option<String>)>,
}

impl Desktop {
    fn load(path: PathBuf, ctx: &Context) -> std::io::Result<Self> {
        Self::load_window(path, ctx, None)
    }

    fn load_window(
        path: PathBuf,
        ctx: &Context,
        browser: Option<(&str, &str, Option<&str>)>,
    ) -> std::io::Result<Self> {
        let home = if cfg!(test) {
            None
        } else {
            std::env::var_os("HOME").map(PathBuf::from)
        };
        let library = Library::open(&path, home.as_deref())?;
        let icon = app_icon();
        let mark = ctx.load_texture(
            "Cellix",
            egui::ColorImage::from_rgba_unmultiplied(
                [icon.width as usize, icon.height as usize],
                &icon.rgba,
            ),
            Default::default(),
        );
        let mut app = Self {
            mark,
            split: None,
            last_split: None,
            split_side: None,
            divider: 0.5,
            updates: update::Updater::new(),
            alerts: Default::default(),
            compass_target: None,
            running: discovery::Running::start(ctx),
            system_quit: false,
            remote: Default::default(),
            servers: Default::default(),
            path,
            browser_window: browser.is_some(),
            restarting: Vec::new(),
            hung: Vec::new(),
            following: Vec::new(),
            open_row_menu: false,
            space: library.spaces[0].clone(),
            saved: library.clone(),
            previous: library.tabs.clone(),
            library,
            tabs: vec![],
            current: 0,
            page: Page::Home,
            monitor: Default::default(),
            closing: Default::default(),
            login: Default::default(),
            machine: None,
            recents: Vec::new(),
            machine_form: None,
            naming_bookmark: false,
            draft: Bookmark::default(),
            editing: None,
            removing: None,
            query: String::new(),
            picker: None,
            focus: false,
            error: String::new(),
        };
        style::install(ctx);
        if app.library.appearance.font.resolved() != cellix_render::typeface::DEFAULT_FAMILY {
            style::fonts_for(ctx, app.library.appearance.font.resolved());
        }
        app.appearance(ctx);
        if !app.browser_window && !cfg!(any(test, feature = "visual")) {
            app.updates.watch(ctx);
            if !app.library.disable_updates {
                app.updates.check();
            }
        }
        #[cfg(target_os = "macos")]
        if let Some((folder, url, driver)) = browser {
            let mut entry = Bookmark {
                name: std::path::Path::new(folder)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Workspace")
                    .to_owned(),
                directory: folder.into(),
                space: app.space.clone(),
                ..Default::default()
            };
            entry.validate().map_err(std::io::Error::other)?;
            let mut client = Terminal::configured(
                profile(&entry, app.library.theme),
                None,
                true,
                Some(&app.library),
            );
            client.open_browser(url, driver);
            app.open_client(entry, client);
            return Ok(app);
        }
        // Workspaces left running by Keep Running come back attached to them.
        if app.library.restore || std::mem::take(&mut app.library.kept) {
            app.restore();
        }
        Ok(app)
    }

    fn appearance(&self, ctx: &Context) {
        ctx.set_theme(match self.library.theme {
            Theme::Auto => egui::ThemePreference::System,
            Theme::Dark => egui::ThemePreference::Dark,
            Theme::Light => egui::ThemePreference::Light,
        });
    }

    fn restore(&mut self) {
        let selected = self.library.selected;
        let mut positions = vec![None; self.previous.len()];
        for (i, (b, id)) in std::mem::take(&mut self.previous).into_iter().enumerate() {
            // Older Vitrine entries have a null identity even for a
            // previously opened folder. A picker or a shell has no folder.
            let folder_only =
                b.kind == Kind::Vitrine && id.is_none() && !b.directory.trim().is_empty();
            if matches!(b.kind, Kind::Local | Kind::Ssh | Kind::Vitrine)
                && (folder_only
                    || id
                        .as_deref()
                        .is_some_and(|s| s.len() == 32 && s.bytes().all(|c| c.is_ascii_hexdigit())))
            {
                // A Vitrine workspace comes back through its console, as any Vitrine
                // workspace opens: a guest may have nothing else, and joining one session
                // by its identity needs SSH or a command connection. The Cellix there
                // joins the session still running in the folder.
                let id =
                    id.filter(|token| b.kind != Kind::Vitrine && token.bytes().any(|c| c != b'0'));
                let before = self.tabs.len();
                self.open(b.clone(), id);
                positions[i] = self.tabs.iter().position(|tab| tab.entry.same_target(&b));
                if self.tabs.len() > before
                    && let Some(tab) = self.tabs.last_mut()
                {
                    tab.client.reopened = true;
                }
                if i == selected {
                    self.library.selected = self.current;
                }
            }
        }
        if !self.tabs.is_empty() {
            self.select(self.library.selected.min(self.tabs.len() - 1));
            if let Some([a, b]) = self.library.split
                && let (Some(Some(left)), Some(Some(right))) = (positions.get(a), positions.get(b))
                && left != right
                && [*left, *right].contains(&self.current)
            {
                self.split = Some([*left, *right]);
                self.divider = self.library.divider.unwrap_or(0.5).clamp(0.25, 0.75);
            }
        }
    }

    /// A workspace Keep Running left, reopened as Desktop started, whose session has ended
    /// since (one with nothing left running stops once Desktop lets go of it) opens its
    /// folder again, as Reopen folder does: the person asked for it back, not to be asked.
    fn reopen_ended(&mut self) {
        for tab in &mut self.tabs {
            let client = &mut tab.client;
            if !client.reopened {
                continue;
            }
            // A live remote server refusing an identity must never be
            // bypassed automatically. Expired SSH bridges have their own check.
            if tab.entry.kind == Kind::Local && client.can_reopen_folder() {
                client.reopened = false;
                self.running.forget_runtime(client.identity());
                client.reopen_folder();
            } else if matches!(
                client.connection_state(),
                recovery::State::Connected
                    | recovery::State::Restored
                    | recovery::State::Picking
                    | recovery::State::Blocked(_)
            ) {
                client.reopened = false;
            }
        }
    }

    fn save_changes(&mut self) {
        if self.browser_window {
            if self.library == self.saved {
                return;
            }
            // Preferences can change here too. The main window owns
            // the restore list and may have changed it in the meantime.
            let latest = match Library::load(&self.path) {
                Ok(library) => library,
                Err(e) => {
                    self.error = format!("Could not read settings. {e}");
                    return;
                }
            };
            if self.library.keyboard == self.saved.keyboard {
                self.library.keyboard = latest.keyboard;
            }
            self.library.tabs = latest.tabs;
            self.library.selected = latest.selected;
            self.library.split = latest.split;
            self.library.divider = latest.divider;
            self.library.kept = latest.kept;
        } else if self.previous.is_empty() || self.tabs.iter().any(|t| !standalone(&t.entry)) {
            self.library.tabs = self
                .tabs
                .iter()
                .filter(|t| !standalone(&t.entry))
                .map(|t| {
                    (
                        t.client.saved_entry(&t.entry),
                        if t.disconnected {
                            None
                        } else {
                            t.client.saved_identity().map(str::to_owned)
                        },
                    )
                })
                .collect();
            let saved_index = |i: usize| {
                // Match by position in the same filtered list. The saved
                // directory may be the target of the tab's link.
                self.tabs
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| !standalone(&t.entry))
                    .position(|(index, _)| index == i)
            };
            self.library.selected = saved_index(self.current).unwrap_or_default();
            self.library.split = self
                .split
                .filter(|[a, b]| a != b)
                .and_then(|[a, b]| Some([saved_index(a)?, saved_index(b)?]));
            self.library.divider = self.library.split.map(|_| self.divider);
        }
        if self.library != self.saved {
            match self.library.save(&self.path) {
                Ok(()) => self.saved = self.library.clone(),
                Err(e) => self.error = format!("Could not save settings. {e}"),
            }
        }
    }

    fn select(&mut self, index: usize) {
        // A Go to Tab held for a workspace that was away goes no further once the person is
        // in another tab: nothing opens under them later.
        for (at, tab) in self.tabs.iter_mut().enumerate() {
            if at != index {
                tab.client.drop_going();
            }
        }
        if let Some(pair) = &mut self.split
            && !pair.contains(&index)
        {
            pair[1] = index;
        }
        self.tabs[index].active().focus_on_entry(true);
        self.error.clear();
        self.current = index;
        self.space = self.tabs[index].entry.space.clone();
        self.page = Page::Session;
    }

    fn connect(&self, entry: &Bookmark, profile: Profile, id: Option<String>) -> Terminal {
        if entry.kind == Kind::Vitrine
            && let Some(tab) = self
                .tabs
                .iter()
                .find(|t| t.entry.machine_key() == entry.machine_key())
        {
            return tab.client.alongside_with_setting(
                profile,
                id,
                !self.library.terminal_workspaces,
            );
        }
        Terminal::configured(
            profile,
            id,
            !self.library.terminal_workspaces,
            Some(&self.library),
        )
    }

    fn open(&mut self, mut b: Bookmark, id: Option<String>) {
        // Old Vitrine bookmarks used an empty folder to launch a shell.
        // Explicit terminal actions now use open_terminal instead.
        if b.kind == Kind::Vitrine && b.directory.trim().is_empty() {
            b.directory = "~".into();
        }
        if let Err(message) = b.validate() {
            self.error = message;
            return;
        }
        if let Some(i) = self.tabs.iter().position(|t| t.entry.same_target(&b)) {
            self.select(i);
            return;
        }
        let listed = self.remote.identity(&b).map(str::to_owned);
        // The session its machine lists for it, already open under another
        // name, as through a link to its folder, is that workspace.
        if id.is_none()
            && let Some(i) = listed.as_deref().and_then(|listed| {
                self.tabs.iter().position(|t| {
                    t.client.identity() == Some(listed)
                        && matches!(
                            t.client.connection_state(),
                            recovery::State::Connected | recovery::State::Restored
                        )
                })
            })
        {
            self.select(i);
            return;
        }
        let id = id.or_else(|| self.running.find(&b).flatten()).or(listed);
        let client = self.connect(&b, profile(&b, self.library.theme), id);
        self.previous.clear();
        self.open_client(b, client);
    }

    fn open_terminal(&mut self, machine: Bookmark) {
        let (entry, command) = match login_terminal(machine) {
            Ok(pair) => pair,
            Err(error) => {
                self.error = error;
                return;
            }
        };
        // Every press opens another: Terminal, Terminal 2, the lowest number free.
        let mut entry = entry;
        entry.name = self.free_terminal_name(&entry);
        let client = self.connect(&entry, command, None);
        self.open_client(entry, client);
    }

    /// "Terminal", or "Terminal 2", "Terminal 3": the lowest not taken on this machine.
    fn free_terminal_name(&self, entry: &Bookmark) -> String {
        let taken = |name: &str| {
            self.tabs.iter().any(|t| {
                t.entry.is_terminal()
                    && t.entry.machine_key() == entry.machine_key()
                    && t.entry.name == name
            })
        };
        (1..)
            .map(|n| {
                if n == 1 {
                    "Terminal".to_owned()
                } else {
                    format!("Terminal {n}")
                }
            })
            .find(|name| !taken(name))
            .unwrap()
    }

    fn open_client(&mut self, b: Bookmark, client: Terminal) {
        self.tabs.push(Tab {
            entry: b,
            client,
            shell: None,
            in_shell: false,
            shell_focus: false,
            disconnected: false,
        });
        self.select(self.tabs.len() - 1);
    }

    fn add_workspace(&mut self, machine: Option<Bookmark>) {
        let machine = machine.unwrap_or_else(|| Bookmark {
            space: self.space.clone(),
            directory: directories::BaseDirs::new()
                .map(|d| d.home_dir().display().to_string())
                .unwrap_or_default(),
            ..Default::default()
        });
        if machine.kind == Kind::Vitrine {
            self.choose_guest_folder(machine);
        } else {
            self.picker = Some(folders::FolderPicker::new(machine));
        }
    }

    fn choose_guest_folder(&mut self, mut machine: Bookmark) {
        // Keep the signed-in guest's picker and editor on the same child
        // PTY. Repeated clicks while choosing focus the existing picker.
        if let Some(i) = self
            .tabs
            .iter()
            .position(|tab| tab.entry.machine_key() == machine.machine_key() && tab.client.picker())
        {
            if self.tabs[i].client.connection_state()
                == recovery::State::Blocked(recovery::Failure::ConsoleBusy)
            {
                self.tabs[i].client.retry();
            }
            self.select(i);
            return;
        }
        let profile = Profile::Vitrine {
            picker: true,
            machine: machine.host.clone(),
            keepalive: machine.keepalive_seconds(),
            directory: "~".into(),
            theme: self.library.theme.argument(),
        };
        // Until a folder is chosen this is a temporary connection, never
        // a saved home workspace, bookmark or restore target.
        machine.directory.clear();
        machine.name = "Choose folder".into();
        let client = self.connect(&machine, profile, None);
        self.open_client(machine, client);
    }

    fn accept_guest_folders(&mut self) {
        for i in (0..self.tabs.len()).rev() {
            let Some(directory) = self.tabs[i].client.take_folder() else {
                continue;
            };
            let mut entry = self.tabs[i].entry.clone();
            entry.directory = directory;
            // A guest may suggest a folder already open in this window.
            // Retire only the temporary child and focus the original tab.
            if let Some(other) = self
                .tabs
                .iter()
                .position(|t| t.entry.same_target(&entry) && t.client.live())
            {
                self.tabs.remove(i);
                self.split = None;
                if self.current == i {
                    self.select(other - usize::from(other > i));
                } else if self.current > i {
                    self.current -= 1;
                }
                continue;
            }
            entry.name = machines::folder_name(&entry);
            if let Some(saved) = self
                .library
                .bookmarks
                .iter()
                .find(|saved| saved.same_target(&entry))
            {
                entry = saved.clone();
            } else if let Err(message) = entry
                .validate()
                .and_then(|_| self.library.remember(entry.clone(), None))
            {
                self.error = message;
            }
            self.tabs[i].entry = entry;
            self.previous.clear();
        }
    }

    fn add_current(&mut self) {
        self.add_workspace(
            self.tabs
                .get(self.current)
                .map(|t| t.entry.clone())
                .filter(|b| b.kind != Kind::Custom),
        );
    }

    fn open_folder(&mut self, mut b: Bookmark) {
        if let Some(saved) = self
            .library
            .bookmarks
            .iter()
            .find(|saved| saved.same_target(&b))
        {
            b = saved.clone();
        } else if let Err(e) = b
            .validate()
            .and_then(|_| self.library.remember(b.clone(), None))
        {
            self.error = e;
            return;
        }
        self.open(b, None);
    }

    fn edit(&mut self, kind: Kind, index: Option<usize>) {
        self.login = Default::default();
        self.machine_form = None;
        self.naming_bookmark = index.is_some();
        self.editing = index;
        self.draft = index
            .map(|i| self.library.bookmarks[i].clone())
            .unwrap_or_else(|| Bookmark {
                kind,
                space: self.space.clone(),
                directory: match kind {
                    Kind::Ssh | Kind::Vitrine | Kind::RemoteCommand => "~".into(),
                    Kind::Custom => String::new(),
                    _ => directories::BaseDirs::new()
                        .map(|d| d.home_dir().display().to_string())
                        .unwrap_or_default(),
                },
                ..Default::default()
            });
        self.page = Page::Edit;
    }

    fn toggle_page(&mut self, page: Page) {
        if self.page == page {
            self.back();
        } else {
            self.page = page;
        }
    }

    fn back(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.current) {
            tab.active().focus_on_entry(true);
        }
        self.page = if self.tabs.is_empty() {
            Page::Home
        } else {
            Page::Session
        };
        self.error.clear();
    }

    fn shortcuts(&mut self, ctx: &Context) {
        let desktop = if ctx.os().is_mac() {
            Modifiers::COMMAND
        } else {
            Modifiers::CTRL | Modifiers::SHIFT
        };
        let key = |m, k| ctx.input_mut(|i| i.consume_key(m, k));
        if egui::Popup::is_any_open(ctx) && key(Modifiers::NONE, Key::Escape) {
            egui::Popup::close_all(ctx);
            return;
        }
        if self.page != Page::Session && key(Modifiers::NONE, Key::Escape) {
            self.back();
            return;
        }
        if matches!(self.page, Page::Close | Page::Diagnostics) {
            return;
        }
        if self.page == Page::Session
            && self
                .tabs
                .get_mut(self.current)
                .is_some_and(|t| t.active().claims_shortcut(ctx))
        {
            return;
        }
        if key(desktop, Key::K) {
            self.search_workspaces();
            return;
        }
        if key(desktop, Key::Comma) {
            self.toggle_page(Page::Settings);
            return;
        }
        if !matches!(self.page, Page::Session | Page::Home) {
            return;
        }
        #[cfg(target_os = "macos")]
        if self.page == Page::Session && self.tabs[self.current].client.browser_shortcuts(ctx) {
            return;
        }
        if key(desktop, Key::B) {
            self.toggle_sidebar(ctx);
        }
        if key(desktop, Key::N) {
            self.add_current();
        }
        for (index, k) in [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
        ]
        .into_iter()
        .enumerate()
        {
            // The sidebar groups workspaces by machine. Only open rows
            // have tab indices, so a saved folder doesn't take a number.
            if key(desktop, k)
                && let Some(tab) = self
                    .sidebar_groups()
                    .into_values()
                    .flatten()
                    .filter_map(|(_, tab)| tab)
                    .nth(index)
            {
                self.select(tab);
            }
        }
        if self.page == Page::Session {
            if key(Modifiers::COMMAND | Modifiers::SHIFT, Key::F) {
                self.focus = !self.focus;
            }
            if key(Modifiers::CTRL, Key::Backtick) {
                self.tabs[self.current].toggle_shell();
            }
            if key(desktop, Key::W)
                || (!self.tabs[self.current].shell_focus
                    && self.tabs[self.current].client.live()
                    && key(Modifiers::CTRL, Key::Q))
            {
                self.ask_close(closing::Scope::Workspace);
            }
        }
    }

    fn draw(&mut self, ui: &mut Ui) {
        self.running.poll();
        self.remote.poll(&self.library, &self.space);
        self.advance_close(ui.ctx());
        let previous = (
            self.page,
            self.current,
            self.tabs.get(self.current).map(|t| t.in_shell),
        );
        let removing = self.removing.is_some();
        let restart = self.updates.prompt().is_some()
            && self.restarting_allowed()
            && !removing
            && self.picker.is_none()
            && !matches!(self.page, Page::Close | Page::Diagnostics | Page::Edit);
        if restart {
            self.restart_dialog(ui.ctx());
        } else if !self.hung.is_empty() {
            self.hung_dialog(ui.ctx());
        } else if removing {
            self.removal_dialog(ui.ctx());
        } else if self.picker.is_none() && !self.saving_browser() {
            self.shortcuts(ui.ctx());
        }
        if let Some(picker) = &mut self.picker {
            let folder = picker.show(ui.ctx());
            if picker.closed() || folder.is_some() {
                self.picker = None;
            }
            if let Some(b) = folder {
                self.open_folder(b);
            }
            ui.disable();
            ui.ctx().input_mut(|i| i.events.clear());
        }
        let modal = matches!(self.page, Page::Close | Page::Diagnostics);
        if modal {
            self.session_dialog(ui.ctx());
        }
        let dialog = matches!(self.page, Page::Close | Page::Diagnostics).then_some(self.page);
        if dialog.is_some() {
            self.page = Page::Session;
        }
        // Split panes also read raw pointer presses to transfer terminal focus.
        // They must not receive the click that confirms or dismisses a modal.
        let pointer = (modal || removing || restart || self.saving_browser()).then(|| {
            ui.disable();
            ui.set_opacity(1.);
            ui.ctx().input_mut(|input| {
                input.events.clear();
                std::mem::take(&mut input.pointer)
            })
        });
        // Every one of these stands over a workspace's view: its Allow card isn't read under it.
        cellix_view::set_desktop_covers(
            ui.ctx(),
            modal
                || removing
                || restart
                || self.saving_browser()
                || !self.hung.is_empty()
                || self.picker.is_some(),
        );
        if matches!(previous.0, Page::Close | Page::Diagnostics)
            && !modal
            && let Some(tab) = self.tabs.get_mut(self.current)
        {
            tab.active().focus_on_entry(true);
        }
        if self.page != Page::Session || !self.focus {
            self.chrome(ui);
        } else {
            self.focus_exit(ui);
        }
        if !self.error.is_empty() {
            egui::Panel::bottom("error")
                .frame(
                    egui::Frame::NONE
                        .fill(ui.visuals().panel_fill)
                        .inner_margin(10),
                )
                .min_size(48.)
                .show(ui, |ui| {
                    ui.spacing_mut().interact_size.y = 28.;
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(ui.visuals().error_fg_color, &self.error);
                        if ui.button("Dismiss").clicked() {
                            self.error.clear();
                        }
                    });
                });
        }
        let content = egui::Frame::NONE
            .fill(ui.visuals().panel_fill)
            .inner_margin(
                if matches!(self.page, Page::Session | Page::Compass | Page::Machine) {
                    0
                } else {
                    18
                },
            );
        egui::CentralPanel::default().frame(content).show(ui, |ui| {
            if self.page == Page::Session {
                // Do not forward the search field’s Enter, paste, or a switch shortcut
                // to the newly selected PTY in the same frame.
                if previous
                    != (
                        Page::Session,
                        self.current,
                        Some(self.tabs[self.current].in_shell),
                    )
                {
                    ui.ctx().input_mut(|i| {
                        i.events.retain(|e| {
                            !matches!(
                                e,
                                egui::Event::Text(_)
                                    | egui::Event::Key { .. }
                                    | egui::Event::Paste(_)
                                    | egui::Event::PasteImage(_)
                                    | egui::Event::Copy
                                    | egui::Event::Cut
                                    | egui::Event::Ime(_)
                            )
                        })
                    });
                }
                let size = self.library.appearance.terminal_size();
                self.workspace(ui, size);
            } else if self.page == Page::Compass {
                self.compass(ui);
            } else if self.page == Page::Machine {
                self.machine_page(ui);
            } else {
                egui::ScrollArea::vertical()
                    .id_salt(self.page as u8)
                    .show(ui, |ui| {
                        if matches!(self.page, Page::Home | Page::Search) {
                            self.page_content(ui);
                        } else {
                            let width =
                                ui.available_width()
                                    .min(if self.page == Page::Notifications {
                                        740.
                                    } else {
                                        980.
                                    });
                            ui.vertical_centered(|ui| {
                                ui.set_width(width);
                                ui.vertical(|ui| self.page_content(ui));
                            });
                        }
                    });
            }
        });
        if let Some(page) = dialog {
            self.page = page;
        }
        if let Some(pointer) = pointer {
            ui.ctx().input_mut(|input| input.pointer = pointer);
        }
        if self.page != Page::Edit {
            self.login = Default::default();
        }
        if self.page != Page::Compass {
            self.leave_compass();
        }
        window::hand_over_presses(ui.ctx());
        self.save_changes();
    }
}

// egui-winit consumes Cmd+V even when it can't decode the pasteboard.
// Let the focused pane read all representations at the time of the press.
fn route_mac_clipboard(ctx: &Context, raw: &mut egui::RawInput, terminal: bool) {
    for event in &mut raw.events {
        let egui::Event::Key {
            key,
            modifiers,
            pressed: true,
            ..
        } = event
        else {
            continue;
        };
        match key {
            Key::C | Key::Copy if *key == Key::Copy || modifiers.command_only() => {
                *event = egui::Event::Copy
            }
            Key::X | Key::Cut if *key == Key::Cut || modifiers.command_only() => {
                *event = egui::Event::Cut
            }
            Key::V | Key::Paste if *key == Key::Paste || modifiers.command_only() => {
                if terminal {
                    *key = Key::Paste;
                } else {
                    ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                    *event = egui::Event::Key {
                        key: Key::V,
                        physical_key: None,
                        pressed: false,
                        repeat: false,
                        modifiers: *modifiers,
                    };
                }
            }
            _ => {}
        }
    }
}

// With eframe translation disabled, terminal Ctrl+C remains a real key.
fn route_clipboard(ctx: &Context, raw: &mut egui::RawInput, terminal: bool) {
    for event in &mut raw.events {
        let egui::Event::Key {
            key,
            modifiers,
            pressed: true,
            ..
        } = event
        else {
            continue;
        };
        if modifiers.alt || modifiers.mac_cmd {
            continue;
        }
        match key {
            Key::C if modifiers.ctrl && modifiers.shift == terminal => *event = egui::Event::Copy,
            Key::Insert if modifiers.ctrl && !modifiers.shift => *event = egui::Event::Copy,
            Key::X if !terminal && modifiers.ctrl && !modifiers.shift => *event = egui::Event::Cut,
            Key::V | Key::Insert
                if (*key == Key::V && modifiers.ctrl)
                    || (*key == Key::Insert && modifiers.shift && !modifiers.ctrl) =>
            {
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                *event = egui::Event::Key {
                    key: Key::V,
                    modifiers: *modifiers,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                };
            }
            _ => {}
        }
    }
}

impl eframe::App for Desktop {
    fn raw_input_hook(&mut self, ctx: &Context, raw: &mut egui::RawInput) {
        let terminal = self.page == Page::Session
            && self.picker.is_none()
            && self
                .tabs
                .get_mut(self.current)
                .is_some_and(|t| t.active().takes_paste());
        #[cfg(all(feature = "visual", unix))]
        visual::rest_pointer(ctx, self, raw);
        if cfg!(target_os = "macos") {
            route_mac_clipboard(ctx, raw, terminal);
        } else {
            route_clipboard(ctx, raw, terminal);
        }
        if self.library.theme == Theme::Auto
            && raw.system_theme.is_some()
            && ctx.system_theme() != raw.system_theme
        {
            ctx.request_repaint();
        }
    }

    fn logic(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        #[cfg(all(feature = "visual", unix))]
        visual::note_scale(ctx);
        #[cfg(target_os = "macos")]
        browser::market::tick(ctx);
        #[cfg(target_os = "macos")]
        browser::remote::poll_offline(ctx);
        // A scene that took its own picture closes, its tabs let go first so nothing asks.
        #[cfg(all(feature = "visual", unix, not(target_os = "macos")))]
        if visual::CAPTURE_READY.load(std::sync::atomic::Ordering::Acquire) {
            self.tabs.clear();
            self.split = None;
            self.page = Page::Home;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        #[cfg(all(feature = "visual", target_os = "macos"))]
        {
            let close = std::env::var_os("CELLIX_VISUAL_CLOSE");
            let done = close
                .as_ref()
                .is_some_and(|path| std::path::Path::new(path).exists());
            if done && self.tabs.iter().any(|tab| tab.client.remote_browser()) {
                // A live SSH proof must use the same save barrier as Cmd+Q.
                if self.closing.targets.is_empty() {
                    self.ask_close(closing::Scope::Window);
                    self.confirm_close(ctx, true);
                }
            } else if done || visual::CAPTURE_READY.load(std::sync::atomic::Ordering::Acquire) {
                self.tabs.clear();
                self.split = None;
                self.page = Page::Home;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            if close.is_some() {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        self.watch_quit(ctx);
        for tab in &mut self.tabs {
            if tab.client.configure(&self.library) {
                self.page = Page::Settings;
            }
            if let Some(shell) = &mut tab.shell {
                shell.configure(&self.library);
            }
            tab.tick(ctx);
            tab.client.update_keyboard(&mut self.library);
        }
        self.take_offers();
        self.reopen_ended();
        self.take_restarts();
        if !self.restarting.is_empty() || !self.following.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        self.accept_guest_folders();
        self.dismiss_finished_shells();
        self.notify(ctx);
        self.read_machine(ctx);
        self.updates.poll();
        if self.updates.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(300));
        }
    }
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        // A design board for the person to pick from, in place of the window.
        #[cfg(all(feature = "visual", unix))]
        if let Some((option, light)) = *visual::BOARD.lock().unwrap() {
            design127::board(ui, option, light);
            return;
        }
        #[cfg(target_os = "macos")]
        browser::in_window(_frame, || self.draw(ui));
        #[cfg(not(target_os = "macos"))]
        self.draw(ui);
        window::edges(ui);
    }
}

#[cfg(test)]
mod tests;

#[cfg(all(feature = "visual", unix))]
mod design127;
#[cfg(all(feature = "visual", unix))]
mod visual;

// Every test build stands in a home of its own (#166).
#[cfg(test)]
#[path = "../../crates/test_env.rs"]
mod test_env;
