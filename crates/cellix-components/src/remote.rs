//! Where docs read from elsewhere (a Google Doc, a Notion page) are kept in a project, and
//! what a card says of one. The app's `remote` reads and posts them.

/// Where a project keeps the docs read from elsewhere, a folder each.
pub const FOLDER: &str = ".cellix/remote";
/// The doc as Markdown, and what it is, in its folder.
pub const DOC: &str = "doc.md";

/// The slug of a remote doc's path in the project, if it's one.
pub fn slug_of(file: &str) -> Option<&str> {
    let rest = file.strip_prefix(FOLDER)?.strip_prefix('/')?;
    let (slug, doc) = rest.split_once('/')?;
    (doc == DOC && !slug.is_empty()).then_some(slug)
}

/// How many words a text has, as Polish counts them.
pub fn words(text: &str) -> usize {
    text.split_whitespace().count()
}
