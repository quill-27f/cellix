//! Anchors on a PDF's pages: a passage selected from its text layer, or a region marked on any
//! page, scanned or not. Each keeps its page, bounds as fractions of the page (so zoom and
//! window size never move it), the words it was made on where there are any, and the document
//! it belongs to — the workspace-relative path, hashed as Document Notes hash it, so two PDFs
//! with one basename are two documents. They live outside the PDF, in
//! `.cellix/anchors/<name>-<key>.json`, and the PDF is never written. When the document changes
//! and a passage's words are no longer on its page, the anchor is kept and marked uncertain
//! rather than dropped; a region's rectangle can't be checked that way and stays as it was.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Where a workspace's anchors live, from its root.
const FOLDER: &str = ".cellix/anchors";

/// One anchor: a passage's words on a page, or a region of one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    pub id: String,
    /// Counting from one.
    pub page: usize,
    /// Left, top, right and bottom as fractions of the page, 0 to 1 from its top left.
    pub bounds: [f32; 4],
    /// The words it was made on: empty for a region marked on a page with no text layer.
    #[serde(default)]
    pub quote: String,
    /// The comment written on it, as Markdown.
    #[serde(default)]
    pub comment: String,
    #[serde(default)]
    pub at: u64,
    /// The comment this anchor was made with, where it has one: the comment card opens it
    /// here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<u32>,
    /// Set by `placed`, never saved: the words were not found on their page as the PDF stands.
    #[serde(default, skip_serializing_if = "is_false")]
    pub uncertain: bool,
}

fn is_false(flag: &bool) -> bool {
    !*flag
}

/// The document's path from the workspace, hashed into the file's name so two same-basename
/// documents keep their own anchors and the file survives a restart.
fn stem(root: &Path, document: &Path) -> String {
    let name = document
        .file_name()
        .map_or("document", |name| name.to_str().unwrap_or("document"));
    let mut slug = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
            slug.push(c);
        } else {
            slug.push('_');
        }
    }
    let relative = document.strip_prefix(root).unwrap_or(document);
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in relative.components() {
        for byte in part.as_os_str().to_string_lossy().bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash ^= u64::from(b'/');
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{slug}-{hash:016x}")
}

/// The file a document's anchors are kept in.
pub fn file(root: &Path, document: &Path) -> PathBuf {
    root.join(FOLDER).join(stem(root, document) + ".json")
}

/// The anchors as last saved, in the order they were made.
pub fn load(root: &Path, document: &Path) -> io::Result<Vec<Anchor>> {
    match fs::read_to_string(file(root, document)) {
        Ok(text) => {
            serde_json::from_str(&text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

/// Saves the anchors whole, or not at all: a failed write leaves the file as it was.
pub fn save(root: &Path, document: &Path, anchors: &[Anchor]) -> io::Result<()> {
    let path = file(root, document);
    let Some(folder) = path.parent() else {
        return Err(io::Error::other("no anchors folder"));
    };
    fs::create_dir_all(folder)?;
    let text = serde_json::to_string_pretty(anchors)?;
    let fresh = path.with_extension("json.new");
    fs::write(&fresh, text)?;
    fs::rename(&fresh, &path)
}

/// Adds an anchor, minting its id from the clock and the page, and saves the list. The id is
/// kept while it's the same anchor, as a menu opened on it acts on it later.
pub fn add(root: &Path, document: &Path, anchor: &mut Anchor) -> io::Result<()> {
    let mut anchors = load(root, document)?;
    if anchor.id.is_empty() {
        anchor.id = cellix_review::todos::mint_id();
        anchor.at = cellix_review::todos::now();
    }
    anchors.push(anchor.clone());
    save(root, document, &anchors)
}

/// The anchors as the document stands: a passage whose words are no longer on its page is
/// marked uncertain and kept; one that is there, and every region, is placed. `pages` holds
/// each page's text as far as it has been read — `Some` with the words, `Some` empty for a
/// page with no text layer such as a scan, and `None` for a page whose text hasn't been read
/// yet. A page not read yet can't make an anchor uncertain, and an empty one was never text
/// to check.
pub fn placed(anchors: &[Anchor], pages: &[Option<String>]) -> Vec<Anchor> {
    anchors
        .iter()
        .map(|anchor| {
            let mut anchor = anchor.clone();
            if !anchor.quote.is_empty()
                && let Some(Some(text)) = pages.get(anchor.page.saturating_sub(1))
                && !text.is_empty()
            {
                // Compared without spaces or hyphens: a quote an earlier Cellix read with
                // spaces between letters, or across a hyphenated line's end, is still there.
                let quote = cellix_doc::pdf::squashed(&anchor.quote);
                anchor.uncertain = !cellix_doc::pdf::squashed(text).contains(&quote);
            }
            anchor
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anchor(page: usize, quote: &str) -> Anchor {
        Anchor {
            id: String::new(),
            page,
            bounds: [0.1, 0.2, 0.4, 0.3],
            quote: quote.into(),
            comment: format!("about {quote}"),
            at: 0,
            thread: None,
            uncertain: false,
        }
    }

    /// An anchor keeps its page, its bounds as fractions, its words and its document, outside
    /// the PDF, and comes back in a new read: two same-basename documents never share one.
    #[test]
    fn anchors_round_trip_outside_the_pdf_and_same_basenames_stay_apart() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("drafts")).unwrap();
        let one = root.join("paper.pdf");
        let two = root.join("drafts").join("paper.pdf");
        fs::write(&one, b"%PDF-1.7 one").unwrap();
        fs::write(&two, b"%PDF-1.7 two").unwrap();
        let mut a = anchor(3, "we sampled each plot");
        add(root, &one, &mut a).unwrap();
        add(root, &one, &mut anchor(3, "the second copy")).unwrap();
        assert_ne!(file(root, &one), file(root, &two));
        assert!(load(root, &two).unwrap().is_empty());
        let anchors = load(root, &one).unwrap();
        assert_eq!(anchors.len(), 2);
        assert_eq!(anchors[0].page, 3);
        assert_eq!(anchors[0].bounds, [0.1, 0.2, 0.4, 0.3]);
        assert_eq!(anchors[0].quote, "we sampled each plot");
        assert!(!anchors[0].id.is_empty());
        assert_eq!(
            fs::read(&one).unwrap(),
            b"%PDF-1.7 one",
            "the PDF untouched"
        );
    }

    /// A page whose text hasn't been read is not a page without words: it makes no anchor
    /// uncertain, while a page read as empty (a scan) never does either.
    /// A comment made on a kerned paper before its words were read by where their letters
    /// stand quoted it "G e r m a n": its words are still on the page, so it isn't uncertain.
    #[test]
    fn a_quote_read_with_spaces_between_letters_is_still_placed() {
        let pages = vec![Some("German Learning for beginners".to_string())];
        let spaced = placed(&[anchor(1, "G e r m a n Le a r n i n g")], &pages);
        assert!(!spaced[0].uncertain, "{spaced:?}");
        let missing = placed(&[anchor(1, "Learning for experts")], &pages);
        assert!(missing[0].uncertain, "words that aren't there are");
    }

    #[test]
    fn an_unread_page_makes_no_anchor_uncertain() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let document = root.join("paper.pdf");
        fs::write(&document, b"%PDF-1.7").unwrap();
        add(root, &document, &mut anchor(3, "we sampled each plot")).unwrap();
        let anchors = load(root, &document).unwrap();
        // Not read yet: nothing is said about it.
        let unread = placed(&anchors, &[None, None, None]);
        assert!(!unread[0].uncertain, "{unread:?}");
        // Read and holding the words: placed. Read and gone: uncertain. Read and empty (a
        // scan): no text to check, so placed.
        let here = vec![None, None, Some("we sampled each plot once".to_string())];
        assert!(!placed(&anchors, &here)[0].uncertain);
        let gone = vec![None, None, Some("the plots were recounted".to_string())];
        assert!(placed(&anchors, &gone)[0].uncertain);
        let scan = vec![None, None, Some(String::new())];
        assert!(!placed(&anchors, &scan)[0].uncertain);
    }

    /// A passage whose words left its page when the PDF changed is kept and marked uncertain;
    /// one still there is placed, and a region on a page with no text stays as it was.
    #[test]
    fn a_changed_pdf_keeps_its_anchors_and_flags_what_it_cannot_place() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let document = root.join("paper.pdf");
        fs::write(&document, b"%PDF-1.7").unwrap();
        add(root, &document, &mut anchor(3, "we sampled each plot")).unwrap();
        add(root, &document, &mut anchor(3, "the second copy")).unwrap();
        let mut region = anchor(5, "");
        region.bounds = [0.6, 0.7, 0.2, 0.1];
        add(root, &document, &mut region).unwrap();
        let pages = vec![
            Some(String::new()),
            Some(String::new()),
            Some("we sampled each plot once in the spring".to_string()),
            Some(String::new()),
            Some(String::new()),
        ];
        let placed_now = placed(&load(root, &document).unwrap(), &pages);
        assert!(!placed_now[0].uncertain);
        assert!(placed_now[1].uncertain, "its words are gone");
        assert!(!placed_now[2].uncertain, "a region has no words to lose");
        // A page whose text hasn't been read yet makes nothing uncertain.
        let unread = vec![None, None, None, None, None];
        let kept = placed(&load(root, &document).unwrap(), &unread);
        assert!(kept.iter().all(|anchor| !anchor.uncertain), "{kept:?}");
        // The uncertain one is still saved and still there on the next read.
        assert_eq!(load(root, &document).unwrap().len(), 3);
        assert_eq!(placed_now[1].comment, "about the second copy");
    }
}
