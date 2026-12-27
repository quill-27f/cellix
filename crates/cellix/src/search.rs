//! The frame window's project search. The panel and its hit testing
//! are shared with windows which get their results over the wire.
use std::path::PathBuf;
use std::sync::mpsc::Receiver;

use cellix_components::search::Search as Panel;
pub use cellix_components::search::{Field, Hit};
use cellix_core::{Match, Workspace};

pub struct Search {
    panel: Panel,
    root: PathBuf,
    incoming: Option<Receiver<Vec<Match>>>,
}

impl std::ops::Deref for Search {
    type Target = Panel;
    fn deref(&self) -> &Panel {
        &self.panel
    }
}
impl std::ops::DerefMut for Search {
    fn deref_mut(&mut self) -> &mut Panel {
        &mut self.panel
    }
}

impl Search {
    pub fn new(root: PathBuf) -> Self {
        Self {
            panel: Panel::new(root.clone()),
            root,
            incoming: None,
        }
    }

    pub fn start(&mut self) {
        // Dropping the previous receiver discards late answers.
        self.incoming = None;
        self.begin();
        if !self.searching() {
            return;
        }
        let (sender, receiver) = crate::wake::channel();
        let query = self.query.text().to_string();
        let options = self.options;
        let workspace = Workspace::new(self.root.clone());
        std::thread::spawn(move || {
            let _ = sender.send(workspace.search(&query, options));
        });
        self.incoming = Some(receiver);
    }

    pub fn show(&mut self, query: String, results: Vec<Match>) {
        self.incoming = None;
        self.panel.show(query, results);
    }

    pub fn poll(&mut self) -> bool {
        let Some(receiver) = &self.incoming else {
            return false;
        };
        let Ok(results) = receiver.try_recv() else {
            return false;
        };
        self.incoming = None;
        self.finish(results, false);
        true
    }
}
