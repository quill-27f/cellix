//! A LaTeX paper as its page in a state window (#523): set from its text and what the host says
//! of its project, with its pictures drawn there.
use super::state_harness::*;
use super::*;
use cellix_render::Paint;

const MAIN: &str = "\\documentclass{article}
\\newcommand{\\loss}{\\mathcal{L}}
\\newtheorem{claim}{Claim}
\\graphicspath{{figures/}}
\\begin{document}
\\title{Weighted Averages}
\\maketitle
\\section{Setting}\\label{sec:set}
As \\cite{knuth84} says, $\\loss$ is small.
\\begin{claim}
It holds.
\\end{claim}
\\input{parts/method}
\\section{Results}\\label{sec:res}
See Section \\ref{sec:met} and Section \\ref{sec:set}.
\\begin{figure}
\\includegraphics[width=0.5\\textwidth]{plot}
\\caption{The curve}
\\end{figure}
\\bibliographystyle{unsrt}
\\bibliography{refs}
\\end{document}
";
const METHOD: &str = "\\section{Method}\\label{sec:met}\nWords.\n";
const REFS: &str = "@book{knuth84, author={Donald E. Knuth}, title={The TeXbook}, year={1984}}\n";

/// A paper in two files with a picture and a bibliography, and a stand-in for LaTeX that draws
/// a real page, or fails on a piece with `bad` in it.
fn project(main: &str) -> (tempfile::TempDir, crate::app::App) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for folder in ["paper/parts", "paper/figures"] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
    }
    for (name, text) in [
        ("paper/main.tex", main),
        ("paper/parts/method.tex", METHOD),
        ("paper/refs.bib", REFS),
    ] {
        std::fs::write(root.join(name), text).unwrap();
    }
    let blue = image::RgbImage::from_pixel(60, 40, image::Rgb([20, 40, 200]));
    blue.save(root.join("paper/figures/plot.png")).unwrap();
    let sample = root.join("sample.pdf");
    std::fs::write(&sample, cellix_doc::pdf::sample()).unwrap();
    let script = format!(
        "if grep -q bad \"$1\"; then echo '! Undefined control sequence.'; exit 1; fi; cp '{}' \"${{1%.tex}}.pdf\"",
        sample.display()
    );
    let mut app = crate::app::App::new(root.clone(), (150, 60));
    app.set_latex_engine(["sh", "-c", &script, "engine"].map(String::from).to_vec());
    app.open(&root.join("paper/main.tex")).unwrap();
    app.handle(cellix_input::Event::Tick);
    (dir, app)
}

fn window(core: &mut Core) -> StateClient {
    let mut client =
        StateClient::attach_with_cell(core, (150, 60), cellix_wire::MINOR, Some((10, 20)));
    client.measure = std::rc::Rc::new(cellix_render::FontMeasure::new(10, 20));
    client
}

/// The prose a page paints in its own font, in reading order and without its spaces, which
/// depend on where a line breaks into runs; then the words in its cells.
fn words(grid: &cellix_render::Grid) -> String {
    let mut painted: Vec<_> = (grid.paint.iter())
        .filter_map(|p| match p {
            Paint::Text { x, y, text, .. } => Some((*y, *x, text.as_str())),
            _ => None,
        })
        .collect();
    painted.sort_unstable();
    let painted: String = painted.into_iter().map(|(_, _, text)| text).collect();
    let bare = |text: &str| text.split_whitespace().collect::<String>();
    format!("{}\n{}", bare(&painted), bare(&text_of(grid)))
}

fn says(grid: &cellix_render::Grid, said: &str) -> bool {
    words(grid).contains(&said.split_whitespace().collect::<String>())
}

fn images(client: &StateClient) -> usize {
    let image = |p: &&Paint| matches!(p, Paint::Image { .. });
    client.grid.paint.iter().filter(image).count()
}

/// From the host's words alone the page is the frame route's, on both tiers.
#[test]
fn a_paper_laid_out_from_what_the_host_says_is_the_frame_routes_page() {
    use crate::editor::{Editor, Marks};
    use cellix_components::document::Documents;
    use cellix_components::theme::Theme;
    use cellix_render::{CellMeasure, FontMeasure, Measure, Rect};
    use std::rc::Rc;
    // Its picture comes by itself, so it's left out here.
    let text = MAIN.replace("\\includegraphics[width=0.5\\textwidth]{plot}\n", "");
    let (_dir, app) = project(&text);
    let id = app.state_shell().tabs[0].id;
    let paper = state_paper::paper(id, &app.state_paper(id).unwrap());
    assert!(
        paper.references.len() == 1 && paper.labels.len() == 3,
        "{paper:?}"
    );
    let area = Rect::new(2, 1, 90, 55);
    let measures: [Rc<dyn Measure>; 2] = [Rc::new(CellMeasure), Rc::new(FontMeasure::new(17, 37))];
    for measure in measures {
        let theme = Theme::default();
        let path = app.workspace.root().join("paper/main.tex");
        let buffer = cellix_core::Buffer::open(&path).unwrap();
        let mut frame = Editor::new(buffer, measure.clone(), Rc::default());
        frame.minimap_on = false;
        let mut theirs = cellix_render::Grid::new(96, 58, theme.text);
        let (registry, marks) = (cellix_lang::Registry::default(), Marks::default());
        frame.draw(&mut theirs, area, &theme, true, &registry, &marks);
        let mut page = (crate::held_page::HeldPages)
            .open("paper/main.tex", measure.clone())
            .unwrap();
        page.set(&text, 0, 0);
        page.set_paper(Some(&Rc::new(paper.clone())));
        let mut ours = cellix_render::Grid::new(96, 58, theme.text);
        page.draw(&mut ours, area, &theme, true);
        for words in ["Claim 1", "3 Results", "Section 2", "Knuth"] {
            assert!(says(&ours, words), "{words}\n{}", self::words(&ours));
        }
        assert_eq!(ours.text(), theirs.text());
        assert_eq!(ours.paint, theirs.paint);
    }
}

/// A picture is found from the paper's own folders, one that isn't there is said to be missing,
/// and a file it takes in opens from its row.
#[test]
fn a_state_window_shows_a_papers_picture_and_opens_what_it_takes_in() {
    let (_dir, app) = project(&MAIN.replace(
        "\\caption{The curve}",
        "\\caption{The curve}\n\\end{figure}\n\\begin{figure}\n\\includegraphics{gone}\n\\caption{None}",
    ));
    let mut core = Core::new(app, None);
    let mut a = window(&mut core);
    settle_until(&mut core, &mut [&mut a], |c| {
        // The formula in its words is a picture too.
        images(c[0]) == 2 && says(&c[0].grid, "Image not found: gone")
    });
    a.draw();
    let unit = cellix_render::UNIT as f32;
    let (x, y) = (a.grid.paint.iter())
        .find_map(|p| match p {
            Paint::Text { x, y, text, .. } if text.contains("parts/method") => {
                Some((*x as f32 / unit + 1.0, *y as f32 / unit + 0.25))
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("{}", words(&a.grid)));
    for kind in [MouseKind::Left, MouseKind::Up] {
        a.input(Input::Mouse {
            kind,
            steps: 1,
            x,
            y,
            mods: Mods::default(),
        });
    }
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].label_of_active().as_deref() == Some("method.tex") && says(&c[0].grid, "2 Method")
    });
}

/// A piece only LaTeX can draw is built by the host from the file's own lines. One it refuses
/// stays its source, with why.
#[test]
fn a_state_window_shows_a_papers_tikz_once_the_host_has_drawn_it() {
    let tikz = |body: &str| format!("\\begin{{tikzpicture}}\n{body}\n\\end{{tikzpicture}}\n");
    let text = format!(
        "\\begin{{document}}\nOne.\n{}\nTwo.\n{}\n\\end{{document}}\n",
        tikz("\\draw (0,0) -- (1,1);"),
        tikz("\\bad")
    );
    let (_dir, app) = project(&text);
    let mut core = Core::new(app, None);
    let mut a = window(&mut core);
    settle_until(&mut core, &mut [&mut a], |c| {
        images(c[0]) == 1 && says(&c[0].grid, "Can't draw this: Undefined control sequence")
    });
    assert!(!says(&a.grid, "\\draw (0,0)"), "{}", words(&a.grid));
    assert!(says(&a.grid, "\\bad"), "{}", words(&a.grid));
}

/// Words that aren't on the lines a window names are never built.
#[test]
fn a_paper_builds_only_what_its_file_says() {
    let text = "\\begin{document}\n\\begin{tikzcd}\nA\n\\end{tikzcd}\n\\end{document}\n";
    let (_dir, app) = project(text);
    let id = app.state_shell().tabs[0].id;
    let digest = |words: &[&str]| cellix_wire::notebook::digest(words.iter().copied());
    let there = ["\\begin{tikzcd}", "A", "\\end{tikzcd}"];
    assert!(app.state_drawn(id, (1, 3), digest(&there)).is_some());
    for (lines, words) in [
        ((1, 3), &["\\begin{tikzcd}", "B", "\\end{tikzcd}"][..]),
        ((0, 0), &["\\begin{document}"]),
        ((3, 1), &there),
        ((1, 900), &there),
    ] {
        assert_eq!(app.state_drawn(id, lines, digest(words)), None, "{lines:?}");
    }
}

/// Saving reads the paper's project again, its other files too.
#[test]
fn a_papers_page_numbers_again_when_its_project_changes() {
    let (_dir, app) = project(MAIN);
    let root = app.workspace.root().to_path_buf();
    let mut core = Core::new(app, None);
    let mut a = window(&mut core);
    settle_until(&mut core, &mut [&mut a], |c| {
        says(&c[0].grid, "See Section 2 and Section 1")
    });
    std::fs::write(
        root.join("paper/parts/method.tex"),
        format!("\\section{{Before}}\n{METHOD}"),
    )
    .unwrap();
    a.typed("x");
    a.key(Key::Backspace, false);
    a.key(Key::Char('s'), true);
    settle_until(&mut core, &mut [&mut a], |c| {
        says(&c[0].grid, "See Section 3 and Section 1")
    });
}

/// A citation's menu and Ctrl+press go to its entry, as today's page, and no other command of
/// LaTeX's reads as a file.
#[test]
fn a_state_windows_citation_goes_to_its_entry() {
    let (_dir, app) = project(MAIN);
    let mut core = Core::new(app, None);
    let mut a = window(&mut core);
    settle_until(&mut core, &mut [&mut a], |c| images(c[0]) == 2);
    a.draw();
    let unit = cellix_render::UNIT as f32;
    let place = |a: &StateClient, word: &str| {
        (a.grid.paint.iter())
            .find_map(|p| match p {
                Paint::Text { x, y, text, .. } if text.contains(word) => {
                    Some((*x as f32 / unit + 1.0, *y as f32 / unit + 0.25))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("no {word}: {}", words(&a.grid)))
    };
    let mouse = |a: &mut StateClient, kind, (x, y), ctrl| {
        a.input(Input::Mouse {
            kind,
            steps: 1,
            x,
            y,
            mods: Mods {
                ctrl,
                ..Mods::default()
            },
        });
        a.draw();
    };
    let cited = place(&a, "Knuth");
    mouse(&mut a, MouseKind::Right, cited, false);
    assert!(says(&a.grid, "Go to Reference"), "{}", words(&a.grid));
    assert!(says(&a.grid, "Copy Key") && !says(&a.grid, "Open File"));
    a.key(Key::Esc, false);
    a.draw();
    mouse(&mut a, MouseKind::Left, cited, true);
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].label_of_active().as_deref() == Some("refs.bib")
    });
}
