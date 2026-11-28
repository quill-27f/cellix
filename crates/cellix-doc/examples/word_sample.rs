//! Writes the synthetic Word revision sample used by the human acceptance checks:
//! a short methods report whose edits are Word's own tracked changes.
//!
//! `cargo run -p cellix-doc --example word_sample -- docs/acceptance/word-revisions.docx`

use std::path::PathBuf;

/// The report. CriticMarkup is how Cellix holds a suggestion in the source; the exporter
/// turns each into `<w:ins>` or `<w:del>`.
const REPORT: &str = r#"# Methods review

The study sampled {--24--}{++36++} plots after the recount. Each plot's basal area was
{++measured twice and averaged, with the difference recorded in the field sheet++}.

## What changed

- Plot count: {--24--}{++36++}
- Measurement: {~~basal area~>basal area, by species~~}
- Recount date: 14 March 2026

The remaining decision is whether the two re-measured plots stay in the main analysis.
"#;

fn main() {
    let out = std::env::args().nth(1).map_or_else(
        || PathBuf::from("docs/acceptance/word-revisions.docx"),
        PathBuf::from,
    );
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).expect("the sample's folder");
    }
    // A fixed date keeps the sample the same on every run.
    cellix_doc::docx::write(REPORT, "Cellix Word revision sample", 1_795_867_200, &out)
        .expect("the Word sample");
    println!("wrote {}", out.display());
}
