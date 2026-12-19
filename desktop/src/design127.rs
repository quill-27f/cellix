//! #127's options, drawn as Desktop draws, for the person to pick before it's built: how a
//! notification says at a glance what it wants from them. Approval to give, a question to
//! answer, something failed, something done. One colour and one word per kind, from the
//! theme's tokens, the same in the inbox, the banner and an agent's tab. Visual scenes only.
use cellix_components::theme::Theme;
use cellix_render::Rgb;
use egui::{
    Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Want {
    Approval,
    Question,
    Failed,
    Done,
}

const ALL: [Want; 4] = [Want::Approval, Want::Question, Want::Failed, Want::Done];

impl Want {
    fn colour(self, theme: &Theme) -> Color32 {
        let Rgb(r, g, b) = match self {
            Self::Approval => theme.attention,
            Self::Question => theme.accent,
            Self::Failed => theme.deleted(),
            Self::Done => theme.inserted(),
        };
        Color32::from_rgb(r, g, b)
    }

    fn word(self) -> &'static str {
        match self {
            Self::Approval => "Needs approval",
            Self::Question => "Question",
            Self::Failed => "Failed",
            Self::Done => "Done",
        }
    }

    /// The short word a pill holds (option C).
    fn verb(self) -> &'static str {
        match self {
            Self::Approval => "APPROVE",
            Self::Question => "ANSWER",
            Self::Failed => "FAILED",
            Self::Done => "DONE",
        }
    }

    fn sample(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Approval => ("api-server", "Claude Code asks to run cargo publish", "now"),
            Self::Question => (
                "api-server",
                "Codex asks which table to migrate first",
                "2m",
            ),
            Self::Failed => (
                "orders",
                "1 of 14 tests failed · refunds::rejects_twice",
                "5m",
            ),
            Self::Done => ("infra", "Claude Code finished its turn", "12m"),
        }
    }

    fn agent(self) -> &'static str {
        match self {
            Self::Approval => "Claude Code",
            Self::Question => "Codex",
            Self::Failed => "tests",
            Self::Done => "Gemini",
        }
    }
}

fn rgb(Rgb(r, g, b): Rgb) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// The kind's mark, each its own shape, so the four differ without colour too.
fn shape(p: &egui::Painter, at: Pos2, r: f32, want: Want, colour: Color32, ground: Color32) {
    let pen = Stroke::new((r / 4.).max(1.4), ground);
    match want {
        Want::Approval => {
            p.circle_stroke(at, r - 1., Stroke::new((r / 3.).max(1.6), colour));
            p.circle_filled(at, r * 0.32, colour);
        }
        Want::Question => {
            p.circle_filled(at, r, colour);
            p.text(
                at,
                Align2::CENTER_CENTER,
                "?",
                FontId::proportional(r * 1.5),
                ground,
            );
        }
        Want::Failed => {
            p.circle_filled(at, r, colour);
            let d = r * 0.42;
            p.line_segment([at + vec2(-d, -d), at + vec2(d, d)], pen);
            p.line_segment([at + vec2(-d, d), at + vec2(d, -d)], pen);
        }
        Want::Done => {
            p.circle_filled(at, r, colour);
            p.line(
                vec![
                    at + vec2(-r * 0.45, 0.),
                    at + vec2(-r * 0.1, r * 0.35),
                    at + vec2(r * 0.45, -r * 0.35),
                ],
                pen,
            );
        }
    }
}

/// One option's board: the inbox with one of each kind, the banner, and agents' tabs.
pub(crate) fn board(ui: &mut Ui, option: char, light: bool) {
    let theme = Theme::named(Some(if light { "light" } else { "dark" }));
    let ground = rgb(theme.sidebar.bg);
    let card = rgb(theme.popup);
    let text = rgb(theme.text.fg);
    let muted = rgb(theme.gutter.fg);
    let line = rgb(theme.border);
    let full = ui.max_rect();
    let p = ui.painter().clone();
    p.rect_filled(full, 0., ground);
    let title = match option {
        'a' => "A · Coloured mark and word",
        'b' => "B · Edge in the kind's colour",
        _ => "C · Shape and verb",
    };
    let left = full.left() + 48.;
    let width = (full.width() - 96.).min(980.);
    p.text(
        pos2(left, full.top() + 40.),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(22.),
        text,
    );
    p.text(
        pos2(left, full.top() + 70.),
        Align2::LEFT_CENTER,
        "#127 · what a notification wants from you, at a glance",
        FontId::proportional(13.),
        muted,
    );

    // The inbox.
    let mut y = full.top() + 100.;
    p.text(
        pos2(left, y),
        Align2::LEFT_CENTER,
        "Notifications",
        FontId::proportional(15.),
        text,
    );
    y += 22.;
    for want in ALL {
        let colour = want.colour(&theme);
        let (place, said, ago) = want.sample();
        let rect = Rect::from_min_size(pos2(left, y), vec2(width, 58.));
        p.rect(rect, 10., card, Stroke::new(1., line), StrokeKind::Inside);
        let mut words_x = rect.left() + 20.;
        match option {
            'a' => {
                // A tile of the kind's colour round its mark, and its word in that colour.
                let tile = Rect::from_center_size(
                    pos2(rect.left() + 34., rect.center().y),
                    vec2(36., 36.),
                );
                p.rect_filled(tile, 9., colour.gamma_multiply(0.16));
                shape(&p, tile.center(), 9., want, colour, card);
                words_x = tile.right() + 16.;
                p.text(
                    pos2(words_x, rect.top() + 20.),
                    Align2::LEFT_CENTER,
                    said,
                    FontId::proportional(15.),
                    text,
                );
                let word = p.text(
                    pos2(words_x, rect.top() + 39.),
                    Align2::LEFT_CENTER,
                    want.word(),
                    FontId::proportional(12.5),
                    colour,
                );
                p.text(
                    pos2(word.right() + 8., rect.top() + 39.),
                    Align2::LEFT_CENTER,
                    format!("·  {place}"),
                    FontId::proportional(12.5),
                    muted,
                );
            }
            'b' => {
                // A stripe of the kind's colour down the card's edge, the word over the title.
                let stripe = Rect::from_min_max(rect.min, pos2(rect.left() + 4., rect.bottom()));
                p.rect_filled(
                    stripe,
                    CornerRadius {
                        nw: 10,
                        sw: 10,
                        ne: 0,
                        se: 0,
                    },
                    colour,
                );
                p.text(
                    pos2(words_x, rect.top() + 20.),
                    Align2::LEFT_CENTER,
                    format!("{}  ·  {place}", want.word().to_uppercase()),
                    FontId::proportional(11.),
                    colour,
                );
                p.text(
                    pos2(words_x, rect.top() + 38.),
                    Align2::LEFT_CENTER,
                    said,
                    FontId::proportional(15.),
                    text,
                );
            }
            _ => {
                // A pill of the kind's colour with what it wants done, then the words.
                let pill_w = 78.;
                let pill =
                    Rect::from_min_size(pos2(words_x, rect.center().y - 11.), vec2(pill_w, 22.));
                p.rect_filled(pill, 11., colour);
                shape(
                    &p,
                    pos2(pill.left() + 12., pill.center().y),
                    6.,
                    want,
                    card,
                    colour,
                );
                p.text(
                    pos2(pill.left() + 22., pill.center().y),
                    Align2::LEFT_CENTER,
                    want.verb(),
                    FontId::proportional(11.),
                    card,
                );
                words_x = pill.right() + 14.;
                p.text(
                    pos2(words_x, rect.top() + 20.),
                    Align2::LEFT_CENTER,
                    said,
                    FontId::proportional(15.),
                    text,
                );
                p.text(
                    pos2(words_x, rect.top() + 39.),
                    Align2::LEFT_CENTER,
                    place,
                    FontId::proportional(12.5),
                    muted,
                );
            }
        }
        p.text(
            pos2(rect.right() - 18., rect.top() + 20.),
            Align2::RIGHT_CENTER,
            ago,
            FontId::proportional(12.),
            muted,
        );
        y += 66.;
    }

    // The banner, as it comes over the window.
    y += 14.;
    p.text(
        pos2(left, y),
        Align2::LEFT_CENTER,
        "Banner",
        FontId::proportional(15.),
        text,
    );
    y += 22.;
    let banner = Rect::from_min_size(pos2(left, y), vec2(420., 60.));
    let want = Want::Approval;
    let colour = want.colour(&theme);
    p.rect(banner, 12., card, Stroke::new(1., line), StrokeKind::Inside);
    let (place, said, _) = want.sample();
    match option {
        'a' => {
            let tile = Rect::from_center_size(
                pos2(banner.left() + 32., banner.center().y),
                vec2(34., 34.),
            );
            p.rect_filled(tile, 9., colour.gamma_multiply(0.16));
            shape(&p, tile.center(), 8.5, want, colour, card);
            p.text(
                pos2(tile.right() + 14., banner.top() + 21.),
                Align2::LEFT_CENTER,
                format!("{}  ·  {place}", want.word()),
                FontId::proportional(12.5),
                colour,
            );
            p.text(
                pos2(tile.right() + 14., banner.top() + 41.),
                Align2::LEFT_CENTER,
                said,
                FontId::proportional(14.),
                text,
            );
        }
        'b' => {
            let stripe = Rect::from_min_max(banner.min, pos2(banner.left() + 4., banner.bottom()));
            p.rect_filled(
                stripe,
                CornerRadius {
                    nw: 12,
                    sw: 12,
                    ne: 0,
                    se: 0,
                },
                colour,
            );
            p.text(
                pos2(banner.left() + 20., banner.top() + 20.),
                Align2::LEFT_CENTER,
                format!("{}  ·  {place}", want.word().to_uppercase()),
                FontId::proportional(11.),
                colour,
            );
            p.text(
                pos2(banner.left() + 20., banner.top() + 41.),
                Align2::LEFT_CENTER,
                said,
                FontId::proportional(14.),
                text,
            );
        }
        _ => {
            let pill = Rect::from_min_size(
                pos2(banner.left() + 16., banner.center().y - 11.),
                vec2(78., 22.),
            );
            p.rect_filled(pill, 11., colour);
            shape(
                &p,
                pos2(pill.left() + 12., pill.center().y),
                6.,
                want,
                card,
                colour,
            );
            p.text(
                pos2(pill.left() + 22., pill.center().y),
                Align2::LEFT_CENTER,
                want.verb(),
                FontId::proportional(11.),
                card,
            );
            p.text(
                pos2(pill.right() + 14., banner.top() + 21.),
                Align2::LEFT_CENTER,
                said,
                FontId::proportional(14.),
                text,
            );
            p.text(
                pos2(pill.right() + 14., banner.top() + 41.),
                Align2::LEFT_CENTER,
                place,
                FontId::proportional(12.5),
                muted,
            );
        }
    }
    p.text(
        pos2(banner.right() + 20., banner.center().y),
        Align2::LEFT_CENTER,
        "macOS: \"Needs approval: Claude Code asks to run cargo publish\"",
        FontId::proportional(12.),
        muted,
    );

    // Agents' tabs, each with its dot.
    y += 82.;
    p.text(
        pos2(left, y),
        Align2::LEFT_CENTER,
        "Agents' tabs",
        FontId::proportional(15.),
        text,
    );
    y += 22.;
    let mut x = left;
    for want in ALL {
        let colour = want.colour(&theme);
        let name = want.agent();
        let wide = 18. + name.len() as f32 * 7.6 + 34.;
        let tab = Rect::from_min_size(pos2(x, y), vec2(wide, 34.));
        p.rect(tab, 7., card, Stroke::new(1., line), StrokeKind::Inside);
        p.text(
            pos2(tab.left() + 14., tab.center().y),
            Align2::LEFT_CENTER,
            name,
            FontId::proportional(13.),
            text,
        );
        let at = pos2(tab.right() - 16., tab.center().y);
        if option == 'c' {
            shape(&p, at, 6., want, colour, card);
        } else {
            p.circle_filled(at, 4.5, colour);
        }
        x = tab.right() + 10.;
    }
    // The legend: the word each colour means.
    y += 50.;
    let mut x = left;
    for want in ALL {
        let colour = want.colour(&theme);
        shape(&p, pos2(x + 7., y), 7., want, colour, ground);
        let end = p.text(
            pos2(x + 20., y),
            Align2::LEFT_CENTER,
            want.word(),
            FontId::proportional(12.5),
            muted,
        );
        x = end.right() + 26.;
    }
    let _ = ui.allocate_rect(full, Sense::hover());
}
