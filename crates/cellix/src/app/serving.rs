//! What a workspace's server asks of its `App` that a window never did: how a Quit ended,
//! stopping its sessions when asked to step down, resting its language servers while no
//! client is attached, files pasted on another machine, and what it asks of a client's
//! workspaces, in the protocol's words (`crate::server`).

use super::*;

/// A file pasted or dropped from another machine is kept up to this size.
pub const PASTED_FILE_MOST: usize = 20 << 20;

/// What's said once files copied on another computer were pasted as their paths there.
pub(crate) fn copied_elsewhere(paths: &[String]) -> String {
    let pictures = paths.iter().all(|path| {
        let path = Path::new(path);
        let ext = path.extension().and_then(|e| e.to_str());
        let ext = ext.map(str::to_ascii_lowercase);
        is_image(path) || matches!(ext.as_deref(), Some("tif" | "tiff" | "heic"))
    });
    // Short enough for the bar beside an open file's details, about 60 columns: what
    // works, the likeliest first. A screenshot copied crosses too, as a picture does.
    let (what, which) = match paths.len() {
        1 => ("That's a path", "the picture"),
        _ => ("Those are paths", "each picture"),
    };
    if pictures {
        format!("{what} on your computer: open {which} and copy it")
    } else {
        format!("{what} on your computer: scp it here, or use kitty")
    }
}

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
        let kept = self.keep_state();
        // Neither kept nor failed: what was last said of them stands till a tick can tell.
        if (kept.as_ref()).is_err_and(|error| error.kind() == std::io::ErrorKind::WouldBlock) {
            return kept;
        }
        self.said_of(kept)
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

    /// `throw_discarded`, said as `keep_state_said` says.
    pub(crate) fn throw_discarded_said(&self, still: &dyn Fn() -> bool) -> std::io::Result<bool> {
        match self.throw_discarded(still) {
            Ok(false) => Ok(false),
            thrown => self.said_of(thrown.map(|_| ())).map(|()| true),
        }
    }

    /// Whether unsaved edits here aren't on disk, or can't be yet: the server stays for them.
    pub(crate) fn holds_unkept(&self) -> bool {
        self.unkept.borrow().is_some() || self.tick_waits() || !self.unkeepable().is_empty()
    }

    /// Says what couldn't be kept, once for each reason: the edits first, as they have no other
    /// copy, and the comments behind them. Said anew where the comments' part is over or new, or
    /// the last word of the two, "Comments saved", would be of the comments alone; and where
    /// there are edits it wasn't said of, though what was before them has been saved (#405).
    pub(super) fn said_of(&self, kept: std::io::Result<()>) -> std::io::Result<()> {
        let Err(error) = &kept else {
            self.unkept.borrow_mut().take();
            self.edits_said.borrow_mut().take();
            return kept;
        };
        let comments = self.comments_unsaved();
        // With the comments in their file, whatever failed is told as the edits are.
        let edits = (self.edits_failed.borrow().clone())
            .or_else(|| comments.is_none().then(|| error.to_string()));
        match edits {
            Some(why) => {
                let behind = (comments.as_ref()).map_or_else(String::new, |c| format!(". {c}"));
                let said = format!(
                    "Unsaved edits couldn't be kept on disk ({why}): the workspace stays open \
                     and tries again. Save them to be sure{behind}"
                );
                let of = self.unsaved_edits();
                let told = self.edits_said.borrow().as_ref().is_some_and(|told| {
                    told.why == why
                        && told.comments == comments
                        && of.iter().all(|edits| told.of.contains(edits))
                });
                if !told {
                    self.say(said);
                }
                let now = super::EditsSaid { why, comments, of };
                *self.edits_said.borrow_mut() = Some(now);
            }
            None => {
                self.edits_said.borrow_mut().take();
                self.say_done("");
            }
        }
        *self.unkept.borrow_mut() = Some(error.to_string());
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

    /// Waits for the last words to this workspace's hosts to be written, as the server ends
    /// (#347): to stop, or that a program was seen to end. For `within` at most, all together: a
    /// host that's held or stuck doesn't keep the server from ending. An agent the word to stop
    /// isn't known to have reached, and that isn't known to have ended, is named, in the log and
    /// as the workspace opens again.
    pub(crate) fn finish_last_words(&mut self, within: std::time::Duration) {
        #[cfg(not(unix))]
        let _ = within;
        #[cfg(unix)]
        {
            let folder = crate::hold::folder_of(self.workspace.root());
            let said: Vec<String> = (crate::last_words::finish(&folder, within).iter())
                .map(|(name, launch)| not_reached(name, launch.as_deref()))
                .collect();
            if !said.is_empty() {
                self.note_ran_on(&said);
            }
        }
    }

    /// What was started here and may run with no tab: a stop has to name it (`Ledger::left`).
    #[cfg(unix)]
    pub(crate) fn stop_left(&self) -> Vec<crate::ledger::Left> {
        self.ledger.left()
    }

    /// Says those a stop went through without, as it was agreed they may run on, in the log and
    /// as the workspace opens again.
    #[cfg(unix)]
    pub(crate) fn note_left(&self, left: &[crate::ledger::Left]) {
        // One never spawned runs nothing, now that a stop is decided.
        let said: Vec<String> = (left.iter().filter(|left| left.launch.is_some()))
            .map(|left| not_reached(&left.name, left.launch.as_deref()))
            .collect();
        if !said.is_empty() {
            self.note_ran_on(&said);
        }
    }

    /// The quit `stop` waits for what was just started: the windows go on as they were meanwhile,
    /// where a quit that's set has their input dropped.
    pub(crate) fn hold_quit(&mut self, stop: u64) {
        self.quit = false;
        self.quit_held = Some(stop);
        self.say("Stopping…");
    }

    /// The quit `stop`, held, goes on, looked at from the window that asked: past the one check
    /// again, as cells ran and results came while it waited. Says whether it does: where not, it's
    /// over, and what the check asks is up. Never with another question up, which the check would
    /// answer or be taken for (`server::Core::quit_gives_way`).
    pub(crate) fn resume_quit(&mut self, stop: u64) -> bool {
        if self.quit_held != Some(stop) {
            return false;
        }
        self.quit_held = None;
        let clear = self.clear_to_quit();
        if clear {
            self.quit = true;
        }
        self.settle_discarded(clear);
        clear
    }

    /// Whether the quit `stop` still waits: not once it was taken back.
    pub(crate) fn holds_quit(&self, stop: u64) -> bool {
        self.quit_held == Some(stop)
    }

    /// The window whose quit is under way.
    pub(crate) fn quit_by(&self) -> Option<view::ViewId> {
        self.quit_by
    }

    /// Takes back a quit that waits, with all that was agreed to for it: as another begins, at a
    /// Cancel, or as its window goes. Left standing, it ended at its deadline what the person had
    /// since kept (codex-review on #347's gate, 4).
    pub(crate) fn retire_quit(&mut self) {
        if self.quit_held.take().is_none() {
            return;
        }
        self.quit_by = None;
        self.quit_scope = None;
        // Don't Save was said for that quit alone: a Keep Running after it threw them away.
        self.forget_quit_answer();
        self.cancel_desktop_quit();
        self.say("Nothing was stopped: the Stop that was waiting is taken back");
    }

    /// What the question that's up says.
    #[cfg(all(test, unix))]
    pub(crate) fn question_for_test(&self) -> Option<String> {
        self.asking.as_ref().map(|asking| asking.detail.clone())
    }

    /// How many files are open.
    #[cfg(all(test, unix))]
    pub(crate) fn files_for_test(&self) -> usize {
        self.editors.len()
    }

    /// Answers the question that's up by its button `label`, as a window that has shown it does: a
    /// server's window that hasn't acknowledged it yet has no press of it taken.
    #[cfg(all(test, unix))]
    pub(crate) fn answer_for_test(&mut self, label: &str) {
        let asking = self.asking.take().expect("SET-UP: no question is up");
        let (_, choice) = (asking.buttons.into_iter())
            .find(|(button, _)| *button == label)
            .expect("SET-UP: it has no such button");
        self.choose(choice);
    }

    /// Answers the Stop question that's up with Stop, or with Cancel.
    #[cfg(all(test, unix))]
    pub(crate) fn answer_stop_for_test(&mut self, stop: bool) {
        let asking = self.asking.take().expect("SET-UP: no question is up");
        let (_, choice) = (asking.buttons.into_iter())
            .find(|(_, choice)| match choice {
                Choice::Stop => stop,
                Choice::Cancel => !stop,
                _ => false,
            })
            .expect("SET-UP: it isn't the Stop question");
        self.choose(choice);
    }

    /// Starts `script` in a host that `program` is run as, as a server starts an agent.
    #[cfg(all(test, unix))]
    pub(crate) fn start_held(&mut self, program: std::path::PathBuf, name: &str, script: &str) {
        self.host_program = Some(program);
        self.start_stand_in(name, script);
    }

    /// Stop and Quit, where no server holds the workspace.
    #[cfg(all(test, unix))]
    pub(crate) fn quit_alone(&mut self) {
        self.served = false;
        self.keep_running = false;
        self.quit_now();
    }

    /// Resumes what stopped, `agent` standing in for each agent's program in a host that `host`
    /// is run as.
    #[cfg(all(test, unix))]
    pub(crate) fn resume_held(&mut self, host: std::path::PathBuf, agent: String) -> usize {
        self.host_program = Some(host);
        self.agent_program = Some(agent);
        self.revive_all()
    }

    /// Whether an agent is still being told to stop again.
    #[cfg(all(test, unix))]
    pub(crate) fn telling_again(&self) -> bool {
        let mut told = self.stopping_again.values();
        told.any(|told| std::sync::Arc::weak_count(&told.again) > 0)
    }

    /// Presses the row in Notifications whose title begins with `title`: whether a card that can
    /// resume `agent` then came forward.
    #[cfg(all(test, unix))]
    pub(crate) fn row_leads_to_card(&mut self, title: &str, agent: &str) -> bool {
        let row = (self.inbox.items.iter()).find(|w| w.title.starts_with(title));
        let Some(key) = row.map(|w| w.key.clone()) else {
            return false;
        };
        self.attend(&key);
        self.dock.front == crate::dock::Front::Session
            && (self.dock.session())
                .is_some_and(|s| s.name == agent && s.stopped.as_ref().is_some_and(|r| !r.unsure))
    }

    /// The sessions `start_held` started.
    #[cfg(all(test, unix))]
    pub(crate) fn held_sessions(&mut self) -> &mut [crate::dock::Session] {
        &mut self.dock.sessions
    }

    /// Ends what runs in this process itself, an ACP agent's conversation or a terminal no
    /// host holds, as the server ends by a signal: each is said, with the time, in
    /// `server.log` and for the next open (`say_ran_on`), as its text isn't kept. What runs
    /// in a host of its own runs on.
    pub(crate) fn end_unhosted_said(&mut self) {
        let at = time_of_day();
        let root = self.workspace.root().to_path_buf();
        let mut said = Vec::new();
        for session in &mut self.dock.sessions {
            if session.exited || session.browser || session.can_outlive() {
                continue;
            }
            let what = session.in_words(&root);
            // One an earlier Cellix left running runs on through a Stop, but not through
            // this: it runs in this process, and ends with it whatever is said, so it's ended
            // here rather than left as the process goes (claude-desk's review of 88b97a58, 1).
            session.agreed = true;
            if !session.stop() {
                continue;
            }
            said.push(match &at {
                Some(at) => format!("{what} ended at {at} {SERVER_STOPPED}. {NOT_KEPT}."),
                None => format!("{what} ended {SERVER_STOPPED}. {NOT_KEPT}."),
            });
        }
        if !said.is_empty() {
            self.note_ran_on(&said);
        }
    }

    /// Says for the next open what the end of the notebook kernels left (`end_kernels`).
    pub(super) fn note_kernels(&self, said: &[String]) {
        if !said.is_empty() {
            self.note_ran_on(said);
        }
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

    /// Says what ran on as Cellix quit, as Stop and Quit couldn't keep what resumes it, in
    /// `server.log`, and for the next open to say (`say_ran_on`): the window is going, so it
    /// wouldn't be seen here (Codex's 0efc280e review, 7).
    pub(crate) fn note_ran_on(&self, said: &[String]) {
        let folder = crate::hold::folder_of(self.workspace.root());
        let mut open = std::fs::OpenOptions::new();
        open.create(true).append(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
        // Never through a link, nor waiting on a FIFO there.
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::custom_flags(
            &mut open,
            libc::O_NOFOLLOW | libc::O_NONBLOCK,
        );
        if let Ok(mut file) = open.open(folder.join(RAN_ON))
            && file.metadata().is_ok_and(|m| m.is_file())
        {
            // One that was there keeps the mode it had, which may be looser: asked to be private
            // as its folder is, though not refused where that can't be had.
            #[cfg(unix)]
            let _ = file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600));
            for line in said {
                let _ = std::io::Write::write_all(&mut file, format!("{line}\n").as_bytes());
            }
        }
        for line in said {
            self.log_and_say(tied(line).0.to_string());
        }
    }

    /// What ran on as Cellix last quit (`note_ran_on`), said as the workspace opens again,
    /// once: the file goes as it's read. What ended with the server is a row each in
    /// Notifications, dismissed as a finished turn is, and the status line says only how
    /// many: one sentence each there pushed the file's own words off a narrow bar, and was
    /// cut short at the second (ui-expert, 0.40). So is what may still be running, in words that
    /// never say it ended: of three on the bar, only the first showed (codex-review on #347).
    pub(crate) fn say_ran_on(&mut self, folder: &std::path::Path) {
        let file = folder.join(RAN_ON);
        let Ok(said) = crate::hold::read_small(&file, 1 << 16) else {
            return;
        };
        let said = String::from_utf8_lossy(&said);
        let _ = std::fs::remove_file(&file);
        let lines: Vec<&str> = said.lines().filter(|l| !l.trim().is_empty()).collect();
        // A 0.39 server said it "was stopped", so its lines are listed too.
        // What may still be running first, whatever else its name or its reason says.
        let (running, rest): (Vec<&str>, Vec<&str>) =
            (lines.iter()).partition(|l| may_run(tied(l).0).is_some());
        let (ended, rest): (Vec<&str>, Vec<&str>) = rest
            .iter()
            .partition(|l| l.contains(SERVER_STOPPED) || l.contains("server was stopped"));
        const ENDED: &str = cellix_wire::InboxItem::ENDED;
        const RUNS: &str = cellix_wire::InboxItem::RUNS;
        let rows = (ended.iter())
            .map(|line| match line.split_once(". ") {
                Some((title, detail)) => (ENDED, title, detail.trim_end_matches('.'), None),
                None => (ENDED, line.trim_end_matches('.'), "", None),
            })
            .chain(running.iter().filter_map(|line| {
                let (line, launch) = tied(line);
                may_run(line).map(|(title, detail)| (RUNS, title, detail, launch))
            }));
        for (what, title, detail, launch) in rows {
            let key = format!("{what}{}", crate::inbox::occurrence());
            // Only that launch's own end takes it away again (`App::note_told_again`).
            if let Some(launch) = launch {
                self.runs_rows.insert(launch.to_string(), key.clone());
            }
            self.inbox.note(crate::inbox::Waiting {
                kind: crate::inbox::Kind::Finished,
                key,
                title: title.to_string(),
                detail: detail.to_string(),
                since: std::time::Instant::now(),
                // No tab here is known to be its: a press lists the agents.
                target: crate::inbox::Target::Session(String::new()),
                occurrence: 0,
            });
        }
        let mut words: Vec<String> = rest.iter().map(|l| l.to_string()).collect();
        match running.len() {
            0 => {}
            1 => words.push("1 session may still be running".to_string()),
            many => words.push(format!("{many} sessions may still be running")),
        }
        if !ended.is_empty() {
            words.push(ended_pointer(&ended));
        }
        if !words.is_empty() {
            self.say(words.join("; "));
        }
    }

    /// Says `text` in the windows, and in `server.log` beside the folder's sessions.
    fn log_and_say(&self, text: String) {
        self.log(&text);
        self.say(text);
    }

    /// Notes `text` in `server.log` beside the folder's sessions.
    pub(crate) fn log(&self, text: &str) {
        crate::hold::append_server_log(&crate::hold::folder_of(self.workspace.root()), text);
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
        self.workspace_request.take().map(Self::workspace_ask)
    }

    pub(crate) fn workspace_ask(request: WorkspaceRequest) -> cellix_wire::WorkspaceAsk {
        use cellix_wire::{AboveTab, WorkspaceAsk as Ask};
        let path = |p: PathBuf| p.display().to_string();
        match request {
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
                crate::above::Tab::Machine => AboveTab::Machine,
            }),
        }
    }

    /// Files copied on the client's machine and pasted or dropped here, whole: each is kept
    /// in the project's pasted folder, out of git, as a picture pasted over SSH is, and pasted
    /// by its path here. One larger than `PASTED_FILE_MOST` is left out and said.
    pub(crate) fn paste_files(&mut self, files: Vec<cellix_wire::FileItem>) {
        if self.refused_paste() {
            return;
        }
        let (paths, warning) = self.keep_pasted_files(files);
        if let Some(why) = warning {
            self.say(why);
        }
        self.paste_copied_files(paths);
    }

    /// Store the bytes without consulting any window's keyboard focus.
    pub(crate) fn store_paste(&self, paste: cellix_wire::Paste) -> (Vec<String>, Option<String>) {
        use cellix_wire::Paste;
        match paste {
            Paste::Files(files) => self.keep_pasted_files(files),
            Paste::Picture(picture) if picture.bytes.len() <= PASTED_FILE_MOST => {
                let folder = self.workspace.root().join(PASTED);
                match keep_pasted(&folder, &picture.bytes, &picture.mime, true) {
                    Ok(path) => (vec![path.display().to_string()], None),
                    Err(e) => (
                        Vec::new(),
                        Some(format!("Could not keep the pasted picture: {e}")),
                    ),
                }
            }
            Paste::Picture(_) => (Vec::new(), Some("The picture is over 20 MB".into())),
            Paste::Text(_) | Paste::Paths(_) => {
                (Vec::new(), Some("Expected a picture or files".into()))
            }
        }
    }

    /// Keeps a picture pasted on a document's page in the images folder beside it, and gives
    /// its path from the document, as a frame's page has it put in.
    pub(crate) fn store_page_picture(
        &self,
        document: u64,
        picture: &cellix_wire::Picture,
    ) -> Result<String, String> {
        if picture.bytes.len() > PASTED_FILE_MOST {
            return Err("The picture is over 20 MB".into());
        }
        let editor = self.editors.iter().find(|e| e.object == document);
        let Some(path) = editor.and_then(|e| e.buffer.path()) else {
            return Err("Save the page before pasting a picture on it".into());
        };
        let folder = path.parent().unwrap_or(Path::new("")).join(IMAGE_FOLDER);
        let kept = keep_pasted(&folder, &picture.bytes, &picture.mime, false)
            .map_err(|e| format!("Could not keep the pasted picture: {e}"))?;
        let name = kept.file_name().unwrap_or_default().to_string_lossy();
        Ok(format!("{IMAGE_FOLDER}/{name}"))
    }

    /// Store only picture items and return names a comment can use on another machine.
    pub(crate) fn store_comment_pictures(
        &self,
        paste: cellix_wire::Paste,
    ) -> (Vec<String>, Option<String>) {
        use cellix_wire::Paste;
        let mut warning = None;
        let (paths, problem) = match paste {
            Paste::Paths(paths) => (paths, None),
            Paste::Files(mut files) => {
                let total = files.len();
                files.retain(|file| {
                    is_image(Path::new(&file.name)) && !file.name.chars().any(char::is_control)
                });
                if files.is_empty() {
                    return (Vec::new(), Some("Choose a picture for the comment".into()));
                }
                if files.len() != total {
                    warning = Some("Only pictures were added to the comment".into());
                }
                self.keep_pasted_files(files)
            }
            Paste::Picture(_) => self.store_paste(paste),
            Paste::Text(text) => {
                // A missing file was ordinary pasted text. Tell the window
                // to insert the original spelling, including any quotes.
                let Some(path) = dropped_image(&text) else {
                    return (Vec::new(), None);
                };
                (vec![path.to_string_lossy().into_owned()], None)
            }
        };
        let mut names = Vec::new();
        for path in paths {
            let file = Path::new(&path);
            // The project picker gives a relative path. Recheck it at
            // selection time, including any folders replaced by symlinks.
            let inside;
            let file = if file.is_absolute() {
                file
            } else {
                let root = self.workspace.root().canonicalize().ok();
                let resolved = root.as_ref().and_then(|root| {
                    if !file
                        .components()
                        .all(|c| matches!(c, std::path::Component::Normal(_)))
                    {
                        return None;
                    }
                    root.join(file)
                        .canonicalize()
                        .ok()
                        .filter(|p| p.starts_with(root))
                });
                let Some(resolved) = resolved else {
                    warning = Some("The picture is no longer in this project".into());
                    continue;
                };
                inside = resolved;
                &inside
            };
            if !is_image(file)
                || path.chars().any(char::is_control)
                || !file
                    .metadata()
                    .is_ok_and(|m| m.is_file() && m.len() <= PASTED_FILE_MOST as u64)
            {
                warning = Some("Choose a picture up to 20 MB for the comment".into());
                continue;
            }
            match self.picture_name(file) {
                Ok(name) => names.push(name),
                Err(why) => warning = Some(format!("Could not add the picture: {why}")),
            }
        }
        (names, warning.or(problem))
    }

    fn keep_pasted_files(
        &self,
        files: Vec<cellix_wire::FileItem>,
    ) -> (Vec<String>, Option<String>) {
        let folder = self.workspace.root().join(PASTED);
        let mut paths = Vec::new();
        let mut warning = None;
        for file in files {
            if file.bytes.len() > PASTED_FILE_MOST {
                warning = Some(format!("{} is over 20 MB, so it wasn't pasted", file.name));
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
                Err(e) => warning = Some(format!("Could not keep {}: {e}", file.name)),
            }
        }
        (paths, warning)
    }
}

/// Beside the folder's sessions, what ran on as Cellix last quit (`App::note_ran_on`).
pub(super) const RAN_ON: &str = "ran-on";

/// Why what ran in the server's own process ended, as each line about it says.
const SERVER_STOPPED: &str = "when Cellix's server stopped";

/// What that leaves: an ACP conversation's text, or a terminal's no host held, isn't kept.
const NOT_KEPT: &str = "Its text wasn't kept";

/// What's said of the agent `name` that a stop isn't known to have reached, tied to its launch.
#[cfg(unix)]
fn not_reached(name: &str, launch: Option<&str>) -> String {
    let line = format!(
        "{} may still be running: Cellix ended before the word to stop is known to have reached it",
        crate::hold::shown(name)
    );
    match launch {
        Some(launch) => format!("{line}\t{}", launch_digest(launch)),
        None => line,
    }
}

/// What names `launch` where words are kept to be shown: never its token, which an earlier Cellix
/// would put on the screen with the line, yet that launch's alone, as its record's name isn't.
pub(crate) fn launch_digest(launch: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut digest = format!("{:x}", Sha256::digest(launch.as_bytes()));
    digest.truncate(16);
    digest
}

/// A line of `RAN_ON`, and the launch it's of where it names one, by its digest behind a tab: two agents of one
/// name are told apart by it alone (codex-review on #360, 4).
fn tied(line: &str) -> (&str, Option<&str>) {
    match line.rsplit_once('\t') {
        Some((line, id)) if id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit()) => {
            (line, Some(id))
        }
        _ => (line, None),
    }
}

/// What a line of `RAN_ON` says of a session that may still be running, and why, where it's one.
fn may_run(line: &str) -> Option<(&str, &str)> {
    [" may still be running", " ran on as Cellix quit"]
        .iter()
        .find_map(|said| {
            let at = line.find(&format!("{said}: "))? + said.len();
            Some((&line[..at], &line[at + 2..]))
        })
}

/// The status line's word on what ended with the server, its rows being in Notifications:
/// how many, and when, where every one says the same time. "2 agent conversations ended at
/// 09:41" fits beside a narrow window's line and column.
fn ended_pointer(ended: &[&str]) -> String {
    let count = ended.len();
    let conversations = ended.iter().all(|l| l.contains("'s conversation ended"));
    let noun = match (conversations, count) {
        (true, 1) => "agent conversation",
        (true, _) => "agent conversations",
        (false, 1) => "session",
        (false, _) => "sessions",
    };
    let times: Vec<&str> = (ended.iter())
        .filter_map(|l| {
            l.split_once(" ended at ")
                .and_then(|(_, rest)| rest.get(..5))
        })
        .collect();
    let at = match times.first() {
        Some(first) if times.len() == count && times.iter().all(|t| t == first) => {
            format!(" at {first}")
        }
        _ => String::new(),
    };
    format!("{count} {noun} ended{at}")
}

/// The time of day here now, as a clock shows it, "07:12".
fn time_of_day() -> Option<String> {
    clock_at(std::time::SystemTime::now()).map(|(clock, _)| clock)
}

/// The time of day `at` was here, as a clock shows it, "07:12", and whether that was today.
pub(super) fn clock_at(at: std::time::SystemTime) -> Option<(String, bool)> {
    #[cfg(unix)]
    {
        // The zone is read first: POSIX doesn't promise `localtime_r` does (claude-desk's
        // review of 88b97a58, 4).
        unsafe extern "C" {
            fn tzset();
        }
        // SAFETY: `tzset` only reads the environment's TZ into the C library's zone.
        unsafe { tzset() };
        let local = |secs: libc::time_t| {
            // SAFETY: `localtime_r` writes only into `parts`, which lives for the call.
            let mut parts: libc::tm = unsafe { std::mem::zeroed() };
            (!unsafe { libc::localtime_r(&secs, &mut parts) }.is_null()).then_some(parts)
        };
        let secs = at.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
        let parts = local(libc::time_t::try_from(secs).ok()?)?;
        // SAFETY: `time` with no place to write only returns the time.
        let today = local(unsafe { libc::time(std::ptr::null_mut()) })?;
        let same = (parts.tm_year, parts.tm_yday) == (today.tm_year, today.tm_yday);
        Some((format!("{:02}:{:02}", parts.tm_hour, parts.tm_min), same))
    }
    #[cfg(not(unix))]
    {
        let _ = at;
        None
    }
}
