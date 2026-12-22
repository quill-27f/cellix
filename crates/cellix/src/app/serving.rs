//! What a workspace's server asks of its `App` that a window never did: how a Quit ended,
//! stopping its sessions when asked to step down, resting its language servers while no
//! client is attached, files pasted on another machine, and what it asks of a client's
//! workspaces, in the protocol's words (`crate::server`).

use super::*;

/// A file pasted or dropped from another machine is kept up to this size.
pub const PASTED_FILE_MOST: usize = 20 << 20;

impl App {
    /// The bar and the surrounding window need the layout of the view just drawn.
    pub(crate) fn view_facts(&self) -> cellix_wire::ViewFacts {
        let (start, end) = self.view.status_paint.get();
        let layout_session = self
            .agent_rows()
            .into_iter()
            .find(|row| self.layout_session_active(&row.session))
            .map(|row| row.session);
        cellix_wire::ViewFacts {
            recording_shortcut: self
                .settings_page
                .as_ref()
                .is_some_and(|page| page.recording.is_some()),
            shortcut_actions: self.view.client_keyboard
                && self.nothing_over()
                && !self.pane_has_keyboard()
                && self
                    .settings_page
                    .as_ref()
                    .is_none_or(|page| page.recording.is_none())
                && self.asking.is_none()
                && self.search.focus.is_none()
                && self.vim.is_none()
                && self.neovim.is_none(),
            status_paint: (start as u32, end as u32),
            status_items: cellix_wire::StatusItems {
                workspaces: self.status_workspaces(),
                compass: self.status_compass(),
                bell: self.status_bell(),
                tail: self.status_tail(),
                full: self.status_full_room(),
            },
            agents_layout: self.agents_layout(),
            agents_rail: self.agents_rail(),
            rail_width: self.rail_width(),
            layout_session,
            overlay_open: self.overlay_is_open(),
            settling: self.settling().into_iter().map(str::to_owned).collect(),
            transfer: self.transfer_waiting(),
        }
    }

    /// Whether the workspace was quit, and if so whether its sessions were kept running. A
    /// Keep Running quit only lets the windows go: the server stays while anything runs, so
    /// the workspace is made ready for the next client to attach to it.
    pub(crate) fn take_quit(&mut self) -> Option<bool> {
        if !self.quit {
            return None;
        }
        let kept = self.keep_running;
        if kept {
            self.quit = false;
            self.keep_running = false;
            self.stop_confirmed = false;
        }
        Some(kept)
    }

    /// Writes the comments not yet sent, which a crash would otherwise lose. The tabs and
    /// unsaved edits are kept by each tick (`keep_state_said`), so a new server started after
    /// a panic loses at most the last half second of typing.
    pub(crate) fn keep_comments(&self) {
        self.keep_unsent();
    }

    /// `keep_state`, saying once for each reason where the tabs and unsaved edits couldn't be
    /// written, and keeping the reason in `unkept`: while it stands the server stays for them
    /// and a quit asks about them, and each tick tries again.
    pub(crate) fn keep_state_said(&self) -> std::io::Result<()> {
        self.said_of(self.keep_state())
    }

    /// `secure`, said as `keep_state_said` says: what a window letting go, or a server asked
    /// to end, writes first, and what keeps the question or the server if it fails.
    pub(crate) fn secure_said(&self) -> std::io::Result<()> {
        self.keep_unsent();
        self.said_of(self.secure())
    }

    /// `finish`, said as `keep_state_said` says: the last write of a server that ends, which
    /// keeps it while it fails (Codex's third look at #107, 1).
    pub(crate) fn finish_said(&self) -> std::io::Result<()> {
        self.said_of(self.finish())
    }

    /// Whether unsaved edits here aren't on disk, or can't be yet: the server stays for them.
    pub(crate) fn holds_unkept(&self) -> bool {
        self.unkept.borrow().is_some() || !self.unkeepable().is_empty()
    }

    fn said_of(&self, kept: std::io::Result<()>) -> std::io::Result<()> {
        match &kept {
            Ok(()) => {
                self.unkept.borrow_mut().take();
            }
            Err(error) => {
                let why = error.to_string();
                if self.unkept.borrow().as_deref() != Some(why.as_str()) {
                    self.say(format!(
                        "Unsaved edits couldn't be kept on disk ({why}): the workspace stays \
                         open and tries again. Save them to be sure"
                    ));
                }
                *self.unkept.borrow_mut() = Some(why);
            }
        }
        kept
    }

    /// The workspace's display settings as they stand, every one said: a client on another
    /// machine can't read them, and lays itself out by them.
    pub(crate) fn display_settings(&self) -> cellix_wire::DisplayChange {
        cellix_wire::DisplayChange {
            open_settings: None,
            keyboard: None,
            import_vscode: None,
            notify: None,
            smooth: Some(self.settings.smooth_scroll != Some(false)),
            motion: Some(self.settings.motion != Some(false)),
            font: Some(self.settings.code_font()),
            rows_tall: Some(crate::settings::row_height_times(
                self.settings.row_height.as_deref(),
            )),
            interface_size: Some(crate::settings::interface_size_percent(
                self.settings.interface_size,
            )),
        }
    }

    /// Ends every session in the side pane, as Stop does: the server was asked to end and
    /// not to keep them.
    pub(crate) fn stop_sessions(&mut self) {
        self.dock.stop_all();
    }

    /// What the side pane holds once the workspace's folder was deleted or moved away, by
    /// name: every session whose program still runs, a browser's too. None is ended: Cellix
    /// never ends a session by itself, as four rounds of review found every sign that one was
    /// idle wrong somewhere (batch 5 review). The server stays while any runs.
    pub(crate) fn sessions_running(&self) -> Vec<String> {
        self.dock
            .sessions
            .iter()
            .filter(|session| session.running())
            .map(|session| session.name.clone())
            .collect()
    }

    /// What runs that ends with this server, in the person's words: an ACP agent and its
    /// commands, and a program in a terminal no host holds. A browser, with nothing worth
    /// keeping, isn't named. A server asked to restart keeping its sessions stays while any
    /// runs, as it can't hand them over.
    pub(crate) fn sessions_ending_with_server(&self) -> Vec<String> {
        self.dock
            .sessions
            .iter()
            .filter(|session| session.running() && !session.held() && !session.browser)
            .map(|session| session.in_words(self.workspace.root()))
            .collect()
    }

    /// Says a restart was refused, and why, in the windows and in `server.log`: what asked may
    /// be a Cellix from before 1.29, which can't be told.
    pub(crate) fn note_staying(&self, ending: &[String]) {
        self.log_and_say(format!(
            "The server wasn't restarted: {} can't move to a new server",
            super::and_list(ending.iter().map(String::as_str))
        ));
    }

    /// Says what still runs once the folder went, which the server stays for, in the windows
    /// and in `server.log` beside the folder's sessions.
    pub(crate) fn note_kept(&self, kept: &[String]) {
        self.log_and_say(format!(
            "{} went away; the server stays while these run: {}",
            self.workspace.root().display(),
            kept.join(", ")
        ));
    }

    /// Says `text` in the windows, and in `server.log` beside the folder's sessions.
    fn log_and_say(&self, text: String) {
        let log = crate::hold::folder_of(self.workspace.root()).join("server.log");
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)
        {
            let at = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let _ = std::io::Write::write_all(&mut file, format!("{at} {text}\n").as_bytes());
        }
        self.say(text);
    }

    /// Stops the language servers while nobody looks, and says whether any ran. They start
    /// again on `wake_language_servers`.
    pub(crate) fn rest_language_servers(&mut self) -> bool {
        let any = !self.servers.is_empty();
        self.servers.clear();
        any
    }

    /// Starts again the language servers of the files open, after a rest.
    pub(crate) fn wake_language_servers(&mut self) {
        if self.servers.is_empty() && !self.editors.is_empty() {
            self.attach_open_files();
        }
    }

    /// What the workspace asks of the client's workspaces, which only a client can do.
    pub(crate) fn take_workspace_ask(&mut self) -> Option<cellix_wire::WorkspaceAsk> {
        use cellix_wire::{AboveTab, WorkspaceAsk as Ask};
        let path = |p: PathBuf| p.display().to_string();
        Some(match self.workspace_request.take()? {
            WorkspaceRequest::Open(p) => Ask::Open(path(p)),
            WorkspaceRequest::SetupHarness(p) => Ask::SetupHarness(path(p)),
            WorkspaceRequest::AdoptHarness(p) => Ask::AdoptHarness(path(p)),
            WorkspaceRequest::ManageHarness(p) => Ask::ManageHarness(path(p)),
            WorkspaceRequest::ScheduleBrief(p, revision, ids) => {
                Ask::ScheduleBrief(path(p), revision, ids)
            }
            WorkspaceRequest::OpenAndStart(p, agent) => Ask::OpenAndStart(path(p), agent),
            WorkspaceRequest::Next => Ask::Next,
            WorkspaceRequest::Previous => Ask::Previous,
            WorkspaceRequest::Attend(p, key) => Ask::Attend(path(p), key),
            WorkspaceRequest::Dismiss(p, key) => Ask::Dismiss(path(p), key),
            WorkspaceRequest::ClearFinished => Ask::ClearFinished,
            WorkspaceRequest::Above(tab) => Ask::Above(match tab {
                crate::above::Tab::Workspaces => AboveTab::Workspaces,
                crate::above::Tab::Projects => AboveTab::Projects,
                crate::above::Tab::Notifications => AboveTab::Notifications,
            }),
        })
    }

    /// Files copied on the client's machine and pasted or dropped here, whole: each is kept
    /// in the project's pasted folder, out of git, as a picture pasted over SSH is, and pasted
    /// by its path here. One larger than `PASTED_FILE_MOST` is left out and said.
    pub(crate) fn paste_files(&mut self, files: Vec<cellix_wire::FileItem>) {
        let folder = self.workspace.root().join(PASTED);
        let mut paths = Vec::new();
        for file in files {
            if file.bytes.len() > PASTED_FILE_MOST {
                self.say(format!("{} is over 20 MB, so it wasn't pasted", file.name));
                continue;
            }
            let name = Path::new(&file.name)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty() && n != "." && n != "..")
                .unwrap_or_else(|| "pasted".into());
            let kept = std::fs::create_dir_all(&folder).and_then(|()| {
                let ignore = folder.join(".gitignore");
                if !ignore.exists() {
                    std::fs::write(&ignore, "*\n")?;
                }
                let target = fetch_target(&folder, &name);
                std::fs::write(&target, &file.bytes)?;
                Ok(target)
            });
            match kept {
                Ok(path) => paths.push(path.display().to_string()),
                Err(e) => self.say(format!("Could not keep {}: {e}", file.name)),
            }
        }
        self.paste_copied_files(paths);
    }
}
