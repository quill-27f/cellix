//! From a paper's line to where it is in its PDF and back, for a window drawn from data.
use std::path::{Path, PathBuf};

use cellix_doc::synctex::Map;
use cellix_wire::state::ObjectId;
use cellix_wire::synctex::{Press, Shown};

use super::App;

/// What a press came to: a place on a PDF, or a document and its line.
#[derive(Debug)]
pub(crate) enum Went {
    Pdf(Shown),
    Source(ObjectId, u32),
}

impl App {
    pub(crate) fn state_synctex(&mut self, id: ObjectId, press: Press) -> Result<Went, String> {
        match press {
            Press::Line(line) => {
                let file = self.state_buffer(id).and_then(|b| b.path());
                let file = file.ok_or("That file was closed")?;
                (self.state_pdfs().into_iter())
                    .find_map(|(id, pdf)| {
                        let (page, y) = Map::beside(pdf)?.to_pdf(file, line as usize)?;
                        let page = u32::try_from(page).ok()?;
                        Some(Went::Pdf(Shown { id, page, y }))
                    })
                    .ok_or_else(|| "Build the PDF first, and this line will show in it".into())
            }
            Press::At { page, x, y } => {
                let pdf = self.state_preview_path(id).ok_or("That PDF was closed")?;
                let source = Map::beside(pdf).and_then(|map| map.to_source(page as usize, x, y));
                let (path, line): (PathBuf, usize) =
                    source.ok_or("Build with SyncTeX to jump from the PDF to the source")?;
                self.open(&path)
                    .map_err(|e| format!("Could not open the source: {e}"))?;
                let id = self
                    .state_id_of(&path)
                    .ok_or("The source isn't a text file")?;
                Ok(Went::Source(id, line as u32))
            }
            Press::Unknown => Err("Update the server to do that here".into()),
        }
    }

    /// The PDFs this window has: the one in its side pane first, then those in tabs.
    fn state_pdfs(&self) -> Vec<(ObjectId, &Path)> {
        let side = self.state_image_id();
        let tabs = self.editors.iter().map(|e| e.object);
        (side.into_iter().chain(tabs))
            .filter_map(|id| Some((id, self.state_preview_path(id)?)))
            .collect()
    }
}
