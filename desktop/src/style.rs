use egui::{
    Color32, Context, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle, Theme,
};

/// Align the placeholder, caret and entered text to the same axis as adjacent controls.
pub(super) fn single_line(value: &mut String) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(value).align(egui::Align2::LEFT_CENTER)
}

pub fn terminal_face(bold: bool, italic: bool) -> FontFamily {
    match (bold, italic) {
        (false, false) => FontFamily::Monospace,
        (true, false) => FontFamily::Name("Code Bold".into()),
        (false, true) => FontFamily::Name("Code Italic".into()),
        (true, true) => FontFamily::Name("Code Bold Italic".into()),
    }
}

pub fn fonts_for(ctx: &Context, chosen: &str) {
    use cellix_render::typeface;
    let [regular, bold, italic, both] = typeface::faces();
    let mut fonts = FontDefinitions::default();
    for (family, name, data) in [
        (
            FontFamily::Proportional,
            "Inter",
            &include_bytes!("../../crates/cellix-render/fonts/InterVariable.ttf")[..],
        ),
        (
            FontFamily::Monospace,
            cellix_render::typeface::DEFAULT_FAMILY,
            regular,
        ),
    ] {
        fonts
            .font_data
            .insert(name.into(), FontData::from_static(data).into());
        fonts
            .families
            .entry(family)
            .or_default()
            .insert(0, name.into());
    }
    for (bold, italic, data) in [
        (false, false, regular),
        (true, false, bold),
        (false, true, italic),
        (true, true, both),
    ] {
        let face = terminal_face(bold, italic);
        let mut fallbacks = fonts.families[&FontFamily::Monospace].clone();
        if bold || italic {
            let name = format!("Bundled {bold} {italic}");
            fonts
                .font_data
                .insert(name.clone(), FontData::from_static(data).into());
            fallbacks.insert(0, name);
        }
        if let Some((bytes, index)) = typeface::installed_face(chosen, bold, italic) {
            let name = format!("Code {bold} {italic}");
            let mut file = FontData::from_owned(bytes);
            file.index = index;
            fonts.font_data.insert(name.clone(), file.into());
            fallbacks.insert(0, name);
        }
        fonts.families.insert(face, fallbacks);
    }
    ctx.set_fonts(fonts);
}

pub fn install(ctx: &Context) {
    // Let the focused editor or shell handle Cmd/Ctrl +/- and reset.
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    fonts_for(ctx, cellix_render::typeface::DEFAULT_FAMILY);
    for theme in [Theme::Dark, Theme::Light] {
        ctx.style_mut_of(theme, |s| {
            let color = |dark: u32, light: u32| {
                let [_, r, g, b] = if theme == Theme::Dark { dark } else { light }.to_be_bytes();
                Color32::from_rgb(r, g, b)
            };
            for (style, size) in [
                (TextStyle::Small, 11.5),
                (TextStyle::Body, 13.),
                (TextStyle::Button, 13.),
                (TextStyle::Heading, 22.),
            ] {
                s.text_styles.insert(style, FontId::proportional(size));
            }
            s.spacing.button_padding = egui::vec2(12., 6.);
            s.spacing.item_spacing = egui::vec2(8., 7.);
            s.spacing.text_edit_width = 360.;
            let v = &mut s.visuals;
            let accent = color(0xb9a2f1, 0x6844af);
            let line = color(0x343741, 0xc9ccd8);
            let text = color(0xe5e5ed, 0x222536);
            v.override_text_color = Some(text);
            v.weak_text_color = Some(color(0xa3a8b5, 0x596074));
            v.panel_fill = color(0x17191e, 0xf6f7fb);
            v.window_fill = color(0x22242b, 0xffffff);
            v.extreme_bg_color = color(0x13151a, 0xffffff);
            v.error_fg_color = color(0xff9a92, 0xa62c2f);
            v.hyperlink_color = accent;
            v.selection.bg_fill = color(0x403752, 0xe3daf8);
            v.selection.stroke = Stroke::new(1.5, accent);
            let w = &mut v.widgets;
            for (state, fill, edge) in [
                (&mut w.noninteractive, v.window_fill, line),
                (
                    &mut w.inactive,
                    color(0x282a32, 0xffffff),
                    color(0x444854, 0xb5b9c9),
                ),
                (
                    &mut w.hovered,
                    color(0x343640, 0xebeaf8),
                    color(0x747389, 0x8679a5),
                ),
                (&mut w.active, color(0x453b5c, 0xe5ddf6), accent),
                (&mut w.open, color(0x363044, 0xede8fa), accent),
            ] {
                state.bg_fill = fill;
                state.weak_bg_fill = fill;
                state.bg_stroke = Stroke::new(1., edge);
                state.fg_stroke = Stroke::new(1.5, text);
                state.corner_radius = 6.into();
                state.expansion = 0.;
            }
        });
    }
}
