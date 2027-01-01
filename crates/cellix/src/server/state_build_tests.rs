//! Building a PDF from a state window (#520): it opens in that window's side pane, and a
//! build that fails lands on its line there.
use super::state_harness::*;
use super::*;

/// A paper, and a stand-in for a LaTeX engine that writes a real PDF or fails as tectonic does.
fn paper(name: &str, text: &str) -> (tempfile::TempDir, Core) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(root.join(name), text).unwrap();
    let sample = root.join("sample.pdf");
    std::fs::write(&sample, cellix_doc::pdf::sample()).unwrap();
    let script = format!(
        "if grep -q bad \"$1\"; then echo 'error: paper.tex:2: Undefined control sequence'; exit 1; fi; cp '{}' \"${{1%.tex}}.pdf\"",
        sample.display()
    );
    let mut app = crate::app::App::new(root.clone(), (150, 44));
    app.set_latex_engine(["sh", "-c", &script, "engine"].map(String::from).to_vec());
    app.open(&root.join(name)).unwrap();
    app.handle(cellix_input::Event::Tick);
    (dir, Core::new(app, None))
}

/// Runs a command from the palette, as the person does.
fn run(core: &mut Core, a: &mut StateClient, title: &str) {
    settle(core, &mut [a]);
    a.key(Key::Char('p'), true);
    a.typed(&format!(">{title}"));
    a.draw();
    assert!(a.grid.text().contains(title), "{}", a.grid.text());
    a.key(Key::Enter, false);
}

fn previewed(a: &StateClient) -> Option<(String, cellix_wire::preview::Kind)> {
    let side = a.state.replica.shell.preview.as_ref()?;
    Some((side.label.clone(), side.kind))
}

#[test]
fn a_state_window_builds_a_paper_into_its_side_pane() {
    use cellix_wire::preview::Kind;
    let text = "\\begin{document}\nHello\n\\end{document}\n";
    let (_dir, mut core) = paper("paper.tex", text);
    let mut a = StateClient::attach(&mut core, (150, 44));
    let mut b = StateClient::attach(&mut core, (150, 44));
    settle(&mut core, &mut [&mut a, &mut b]);
    run(&mut core, &mut a, "Build PDF");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        previewed(c[0]) == Some(("paper.pdf".into(), Kind::Pdf))
            && c[0].grid.row_text(0).contains("Preview ×")
    });
    assert_eq!(a.label_of_active().as_deref(), Some("paper.tex"));
    assert_eq!(previewed(&b), None, "the window that asked alone shows it");
    // Saving the paper builds it again while its PDF shows.
    let pdf = core.root.join("paper.pdf");
    std::fs::remove_file(&pdf).unwrap();
    a.typed("x");
    a.key(Key::Char('s'), true);
    settle_until(&mut core, &mut [&mut a, &mut b], |_| pdf.exists());
}

#[test]
fn a_state_windows_failed_build_lands_on_its_line() {
    let text = "\\begin{document}\n\\bad\n\\end{document}\n";
    let (_dir, mut core) = paper("paper.tex", text);
    let mut a = StateClient::attach(&mut core, (150, 44));
    run(&mut core, &mut a, "Build PDF");
    settle_until(&mut core, &mut [&mut a], |c| {
        let foot = c[0].grid.row_text(43);
        foot.contains("Ln 2") && foot.contains("Undefined control sequence")
    });
    assert_eq!(previewed(&a), None);
}

/// Markdown's export shows its PDF as a paper's build does.
#[test]
fn a_state_window_exports_markdown_and_shows_the_pdf() {
    let (_dir, mut core) = paper("notes.md", "# Notes\n\nWords.\n");
    let mut a = StateClient::attach(&mut core, (150, 44));
    run(&mut core, &mut a, "Export to PDF");
    settle_until(&mut core, &mut [&mut a], |c| {
        previewed(c[0]).is_some_and(|(label, _)| label == "notes.pdf")
    });
}
