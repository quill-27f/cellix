//! Pictures through a real state connection, including the bitmap ledger.
use super::super::Core;
use super::super::state_harness::{StateClient, core_with, settle, settle_until};
use base64::Engine;
use cellix_render::{Bounds, Paint};
use cellix_wire::{Input, MINOR, MouseKind, ServerMsg};
use std::rc::Rc;

fn pixels(core: &mut Core, minor: u16, cols: u16) -> StateClient {
    let mut c = StateClient::attach_with_cell(core, (cols, 40), minor, Some((10, 20)));
    c.measure = Rc::new(cellix_render::FontMeasure::new(10, 20));
    c
}

fn plots(c: &StateClient) -> Vec<(u64, Bounds)> {
    c.grid
        .paint
        .iter()
        .filter_map(|p| {
            let Paint::Image { bitmap, bounds, .. } = p else {
                return None;
            };
            c.said
                .iter()
                .any(|m| matches!(m,ServerMsg::Bitmap(b) if b.id==bitmap.id))
                .then_some((bitmap.id, *bounds))
        })
        .collect()
}

fn chart(file: &std::path::Path, width: u32, height: u32) {
    image::RgbImage::from_pixel(width, height, image::Rgb([205, 30, 40]))
        .save(file)
        .unwrap();
}

#[test]
fn a_page_asks_only_for_visible_project_figures_at_the_width_it_draws() {
    let body = format!(
        "Title\n\n![Plot](plot.png){{width=50%}}\n\n{}![Later](later.png)\n",
        "body\n\n".repeat(80)
    );
    let (dir, mut core) = core_with(&[("a.md", &body)]);
    chart(&dir.path().join("plot.png"), 1800, 360);
    chart(&dir.path().join("later.png"), 107, 80);
    let mut c = pixels(&mut core, MINOR, 150);
    let mut narrow = pixels(&mut core, MINOR, 64);
    settle_until(&mut core, &mut [&mut c, &mut narrow], |w| {
        w.iter().all(|c| plots(c).len() == 1)
    });
    let wide = plots(&c)[0];
    assert!(wide.1.w > plots(&narrow)[0].1.w);
    for a in [&c, &narrow] {
        let (id, drawn) = plots(a)[0];
        let widths: Vec<_> = a
            .said
            .iter()
            .filter_map(|m| match m {
                ServerMsg::Bitmap(b) if b.id == id || b.width == 107 => Some(b.width),
                _ => None,
            })
            .collect();
        assert_eq!(widths, [(drawn.w * 10 / 64) as u32]);
    }
    let area = c.state.window.layout().panes[0];
    for _ in 0..65 {
        c.input(Input::Mouse {
            kind: MouseKind::ScrollDown,
            x: f32::from(area.x + 8),
            y: f32::from(area.y + 4),
            steps: 3,
            mods: Default::default(),
        });
    }
    settle_until(&mut core, &mut [&mut c], |w| {
        plots(w[0]).first().is_some_and(|p| p.0 != wide.0)
    });
    assert!(
        c.said
            .iter()
            .any(|m| matches!(m,ServerMsg::Bitmap(b) if b.width==107))
    );
    assert!(c.state.problems.is_empty());
}

#[test]
fn a_page_uses_words_on_cells_and_before_minor_107_and_follows_a_replaced_picture() {
    let (dir, mut core) = core_with(&[("a.md", "Hello\n\n![My plot](plot.png)\n")]);
    let path = dir.path().join("plot.png");
    chart(&path, 130, 80);
    let mut c = pixels(&mut core, MINOR, 130);
    let mut cells = StateClient::attach(&mut core, (130, 40));
    let mut old = pixels(&mut core, 106, 130);
    settle_until(&mut core, &mut [&mut c, &mut cells, &mut old], |w| {
        !plots(w[0]).is_empty()
    });
    assert!(
        cells.grid.text().contains("My plot"),
        "{}",
        cells.grid.text()
    );
    for a in [&cells, &old] {
        assert!(plots(a).is_empty());
        assert!(
            !a.said
                .iter()
                .any(|m| matches!(m,ServerMsg::Bitmap(b) if b.width==130))
        );
        assert!(a.state.problems.is_empty());
    }
    let first = plots(&c)[0].0;
    c.state.window.theme = cellix_components::theme::Theme::named(Some("light"));
    c.measure = Rc::new(cellix_render::FontMeasure::new(10, 20));
    settle(&mut core, &mut [&mut c]);
    assert_eq!(plots(&c)[0].0, first);
    chart(&path, 150, 80);
    settle_until(&mut core, &mut [&mut c], |w| {
        plots(w[0]).first().is_some_and(|p| p.0 != first)
    });
    std::fs::remove_file(path).unwrap();
    settle_until(&mut core, &mut [&mut c], |w| plots(w[0]).is_empty());
    assert!(c.state.problems.is_empty());
}

#[test]
fn a_project_picture_cannot_follow_a_path_or_a_symlink_out_of_the_workspace() {
    let outside = tempfile::tempdir().unwrap();
    let away = outside.path().join("unrelated.png");
    chart(&away, 121, 63);
    let text = format!(
        "Hello\n\n![Outside]({})\n\n![Escape](link.png)\n\n![Owned](in.png)\n",
        away.display()
    );
    let (dir, mut core) = core_with(&[("a.md", &text)]);
    #[cfg(unix)]
    std::os::unix::fs::symlink(&away, dir.path().join("link.png")).unwrap();
    chart(&dir.path().join("in.png"), 120, 64);
    let mut c = pixels(&mut core, MINOR, 130);
    settle_until(&mut core, &mut [&mut c], |w| {
        w[0].said
            .iter()
            .any(|m| matches!(m,ServerMsg::Bitmap(b) if b.width==120))
    });
    assert!(
        !c.said
            .iter()
            .any(|m| matches!(m,ServerMsg::Bitmap(b) if b.width==121))
    );
    assert_eq!(plots(&c).len(), 1);
}

#[test]
fn a_state_notebook_shows_printed_png_and_jpeg_in_order_with_their_words_on_cells() {
    let make = |width, format| {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(width, 52)
            .write_to(&mut bytes, format)
            .unwrap();
        base64::engine::general_purpose::STANDARD.encode(bytes.into_inner())
    };
    let text=serde_json::json!({"cells":[{"cell_type":"code","execution_count":1,"metadata":{},"source":"plot()", "outputs":[
        {"output_type":"stream","text":"Before"},
        {"output_type":"display_data","data":{"image/png":make(111,image::ImageFormat::Png),"text/plain":"A histogram"}},
        {"output_type":"display_data","data":{"image/jpeg":make(122,image::ImageFormat::Jpeg)}}
    ]}],"metadata":{"kernelspec":{"language":"python","name":"python3"}},"nbformat":4,"nbformat_minor":5}).to_string();
    let (_dir, mut core) = core_with(&[("a.ipynb", &text)]);
    let mut c = pixels(&mut core, MINOR, 150);
    let mut cells = StateClient::attach(&mut core, (150, 40));
    settle(&mut core, &mut [&mut c, &mut cells]);
    let id = c.state.replica.shell.tabs[0].id;
    let stamp = core.app().state_notebook(id).unwrap().stamp;
    settle(&mut core, &mut [&mut c, &mut cells]);
    assert_eq!(
        core.app().state_notebook(id).unwrap().stamp,
        stamp,
        "switching measures must not invalidate a printed result"
    );
    settle_until(&mut core, &mut [&mut c, &mut cells], |w| {
        plots(w[0]).len() == 2
    });
    let drawn = plots(&c);
    assert!(drawn[0].1.y < drawn[1].1.y && drawn[0].1.w < drawn[1].1.w);
    for words in ["Before", "A histogram", "[Image]"] {
        assert!(cells.grid.text().contains(words));
    }
    assert!(plots(&cells).is_empty());
    settle(&mut core, &mut [&mut c]);
    assert!(c.state.problems.is_empty());
}
