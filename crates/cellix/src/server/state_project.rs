//! A connection runs at most one scan at a time. While it runs, retain
//! only the newest query. Replacements always run in action order.
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};

use cellix_core::{Workspace, pattern::Options};
use cellix_wire::state::{ProjectMatch, ProjectQuery, ProjectResults};

use super::App;

#[derive(Debug)]
struct Scan {
    root: PathBuf,
    serial: u64,
    text: String,
    options: Options,
}

impl Scan {
    fn run(self) -> Receiver<ProjectResults> {
        let (send, receive) = crate::wake::channel();
        std::thread::spawn(move || {
            let workspace = Workspace::new(self.root);
            let (matches, mut limited) =
                workspace.search_bounded(&self.text, self.options, 512 * 1024);
            let hits = matches
                .into_iter()
                .filter_map(|m| {
                    let Some(path) = m
                        .path
                        .strip_prefix(workspace.root())
                        .ok()
                        .and_then(|p| p.to_str())
                    else {
                        limited = true;
                        return None;
                    };
                    Some(ProjectMatch {
                        path: path.to_owned(),
                        line: m.line as u32,
                        column: m.column as u32,
                        len: m.len as u32,
                        text: m.text,
                    })
                })
                .collect();
            let _ = send.send(ProjectResults {
                serial: self.serial,
                hits,
                limited,
            });
        });
        receive
    }
}

#[derive(Debug, Default)]
pub(super) struct Search {
    running: Option<(u64, Receiver<ProjectResults>)>,
    next: Option<Scan>,
}

impl Search {
    pub fn waiting(&self) -> bool {
        self.running.is_some()
    }

    pub fn start(
        &mut self,
        app: &App,
        serial: u64,
        query: ProjectQuery,
        replace: Option<String>,
    ) -> Option<String> {
        let options = Options {
            case: query.case,
            whole: query.whole,
            regex: query.regex,
        };
        let message = replace.map(|with| app.replace_in_workspace(&query.text, &with, options));
        let scan = Scan {
            root: app.workspace.root().to_owned(),
            serial,
            text: query.text,
            options,
        };
        if self.running.is_some() {
            self.next = Some(scan);
        } else {
            self.running = Some((serial, scan.run()));
        }
        message
    }

    pub fn poll(&mut self) -> Option<ProjectResults> {
        let (serial, receive) = self.running.as_ref()?;
        let answer = match receive.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => ProjectResults {
                serial: *serial,
                hits: Vec::new(),
                limited: true,
            },
            Ok(answer) => answer,
        };
        self.running = None;
        if let Some(scan) = self.next.take() {
            self.running = Some((scan.serial, scan.run()));
            return None;
        }
        Some(answer)
    }
}
