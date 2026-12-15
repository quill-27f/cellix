//! Desktop controls keep the server's geometry and ink. A row is its usual
//! tile up to the first native shape, then shapes and transparent runs of
//! server ink in order. A pointer move or a fade reuses those same textures.
use crate::grid_paint::{CellPixels, stand};
use cellix_render::{
    Bounds, Grid, Paint, Region, RegionKind as Kind, Rgb, SoftwareRasterizer, UNIT, region,
};
use egui::{
    Color32, ColorImage, Painter, Pos2, Rect, Stroke, StrokeKind, TextureHandle, TextureOptions,
    pos2, vec2,
};
use std::collections::HashMap;

#[derive(Default)]
pub struct Native {
    menus: HashMap<u64, f64>,
    ink: HashMap<u64, Vec<Part>>,
}

/// Keep the nonempty span only. Most runs contain one short label, and
/// a full-width transparent texture per label would dwarf the tile cache.
fn upload(p: &Painter, img: cellix_render::Image, alpha: &[u8], side: usize) -> Vec<Part> {
    let mut lo = img.width;
    let mut hi = 0;
    for (i, _) in alpha.iter().enumerate().filter(|(_, a)| **a != 0) {
        lo = lo.min(i % img.width);
        hi = hi.max(i % img.width + 1);
    }
    let mut parts = Vec::new();
    for left in (lo..hi).step_by(side) {
        let right = hi.min(left + side);
        let mut pixels = Vec::with_capacity((right - left) * img.height * 4);
        for y in 0..img.height {
            for x in left..right {
                let i = y * img.width + x;
                pixels.extend_from_slice(&img.rgb[3 * i..3 * i + 3]);
                pixels.push(alpha[i]);
            }
        }
        let image = ColorImage::from_rgba_premultiplied([right - left, img.height], &pixels);
        let texture = p
            .ctx()
            .load_texture("Cellix ink", image, TextureOptions::NEAREST);
        parts.push(Part { left, texture });
    }

    parts
}

struct Part {
    left: usize,
    texture: TextureHandle,
}

#[derive(Default)]
pub struct Plan {
    rows: Vec<Band>,
}
struct Band {
    y: u16,
    clip: Rect,
    origin: Pos2,
    marks: Vec<Mark>,
}
impl Plan {
    pub fn cut(&self, y: u16) -> Option<usize> {
        self.rows.get(y as usize)?.marks.first().map(|m| m.at)
    }
}

#[derive(Clone, Copy, Debug)]
struct Mark {
    at: usize,
    replace: bool,
    rect: Rect,
    radius: f32,
    color: Color32,
    border: Stroke,
    level: u8,
    opacity: f32,
}
impl Mark {
    fn draw(&self, p: &Painter) {
        let mut p = p.clone();
        p.set_opacity(self.opacity);
        if self.level > 0 {
            let (drop, blur, alpha) = match self.level {
                1 => (2., 7., 50),
                2 => (4., 13., 69),
                _ => (7., 20., 89),
            };
            p.add(
                egui::epaint::RectShape::filled(
                    self.rect.translate(vec2(0., drop)),
                    self.radius,
                    Color32::from_black_alpha(alpha),
                )
                .with_blur_width(blur),
            );
        }
        p.rect(
            self.rect,
            self.radius,
            self.color,
            self.border,
            StrokeKind::Inside,
        );
    }
}
fn rgb(Rgb(r, g, b): Rgb) -> Color32 {
    Color32::from_rgb(r, g, b)
}
fn active(kind: &Kind) -> bool {
    matches!(
        kind,
        Kind::Button(_)
            | Kind::Tab { .. }
            | Kind::MenuItem { .. }
            | Kind::ListRow
            | Kind::StatusItem
            | Kind::Toggle { .. }
            | Kind::ScrollArea { .. }
            | Kind::Sash { .. }
    )
}
fn level(kind: &Kind) -> u8 {
    match kind {
        Kind::Card | Kind::Tooltip => 1,
        Kind::Menu => 2,
        Kind::Dialog => 3,
        _ => 0,
    }
}

#[derive(Clone, Copy)]
struct Space {
    cell: CellPixels,
    ppp: f32,
    origin: Pos2,
}
impl Space {
    /// One replacement at the original position of its paint. Everything
    /// else in the range, including the complete label, stays server ink.
    fn mark(
        self,
        r: &Region,
        paint: &Paint,
        idx: usize,
        hit: bool,
        opacity: f32,
        regions: &[Region],
    ) -> Option<Mark> {
        let offset = idx - r.paint.0 as usize;
        let Self { cell, ppp, .. } = self;
        let (bounds, radius, fill, border, shadow, inset) = match paint {
            Paint::Panel {
                bounds,
                radius,
                fill,
                border,
                shadow,
                inset,
                dashed: false,
            } => (
                *bounds,
                *radius,
                fill.map(rgb).unwrap_or_default(),
                border.map(rgb),
                *shadow,
                *inset,
            ),
            Paint::Wash {
                bounds,
                radius,
                color: Rgb(r, g, b),
                alpha,
                border,
            } => (
                *bounds,
                *radius,
                Color32::from_rgba_unmultiplied(*r, *g, *b, *alpha),
                border.map(rgb),
                false,
                false,
            ),
            Paint::Hairline { color, bounds } if matches!(r.kind, Kind::Sash { .. }) => {
                (*bounds, 0, rgb(*color), None, false, false)
            }
            _ => return None,
        };
        let z = level(&r.kind);
        let radius = match r.kind {
            Kind::Button(_) | Kind::Chip => 7.,
            Kind::Card if offset == 0 && !shadow => 12.,
            Kind::Field if r.paint.1 - r.paint.0 == 1 => 7.,
            Kind::Card | Kind::Dialog | Kind::Menu | Kind::Tooltip if shadow => {
                if z == 1 && matches!(r.kind, Kind::Tooltip) {
                    7.
                } else {
                    12.
                }
            }
            Kind::Tab { .. } if radius == 0 => 0.,
            Kind::ScrollArea { .. } => 7.,
            Kind::Sash { .. } => 0.,
            Kind::MenuItem { .. } | Kind::ListRow | Kind::Tab { .. }
                if offset == 0 || bounds == r.bounds =>
            {
                radius as f32 * cell.line as f32 / (ppp * 100.)
            }
            _ => return None,
        };
        let mut rect = self.rect(bounds, inset, shadow);
        // The palette shares its spare row between the query and
        // the list. Let the query and highlight use that space for
        // descenders, leaving the measured baselines untouched.
        let extra = match r.kind {
            Kind::Field => 0.14,
            Kind::ListRow
                if regions.iter().any(|outer| {
                    matches!(outer.kind, Kind::Menu)
                        && outer.paint.0 <= r.paint.0
                        && r.paint.1 <= outer.paint.1
                }) =>
            {
                0.08
            }
            _ => 0.,
        };
        rect = rect.expand2(vec2(0., cell.line as f32 * extra / ppp));
        if matches!(r.kind, Kind::Sash { .. }) {
            let size = rect.size().max(vec2(1., 1.) / ppp);
            rect = Rect::from_center_size(rect.center(), size);
        }
        let mut color = fill;
        if r.state & region::HOVER != 0
            && r.state & region::SELECTED == 0
            && !hit
            && matches!(r.kind, Kind::MenuItem { .. } | Kind::ListRow)
        {
            color = Color32::TRANSPARENT;
        }
        Some(Mark {
            at: idx,
            replace: true,
            rect,
            radius,
            color,
            border: border
                .map(|c| Stroke::new(1. / ppp, c))
                .unwrap_or(Stroke::NONE),
            level: if shadow { z } else { 0 },
            opacity,
        })
    }

    fn rect(self, b: Bounds, inset: bool, shadow: bool) -> Rect {
        let col = self.cell.width as f32 / UNIT as f32;
        let row = self.cell.row as f32;
        let line = self.cell.line as f32;
        let (top, tall) = match (inset, shadow) {
            (true, true) => (
                b.y as f32 * row / UNIT as f32,
                b.h as f32 * row / UNIT as f32,
            ),
            (true, false) => cellix_render::inset(b.y, b.h, row, line),
            _ => cellix_render::stood(b.y, b.h, row, line),
        };
        Rect::from_min_size(
            self.origin + vec2(b.x as f32 * col, top) / self.ppp,
            vec2(b.w as f32 * col, tall) / self.ppp,
        )
    }
}

impl Native {
    fn fade(&mut self, grid: &Grid, now: f64, motion: bool) -> HashMap<u64, f32> {
        let mut visible = HashMap::new();
        for r in grid
            .regions()
            .iter()
            .filter(|r| matches!(r.kind, Kind::Menu))
        {
            let then = *self.menus.entry(r.id).or_insert(now);
            let age = ((now - then) / 0.10).clamp(0., 1.) as f32;
            visible.insert(r.id, if motion { 1. - (1. - age).powi(2) } else { 1. });
        }
        self.menus.retain(|id, _| visible.contains_key(id));
        visible
    }

    pub fn plan(
        &mut self,
        p: &Painter,
        grid: &Grid,
        cell: CellPixels,
        (origin, under): (Pos2, usize),
        motion: bool,
        interactive: bool,
    ) -> Plan {
        let (time, pointer, down) = p
            .ctx()
            .input(|i| (i.time, i.pointer.hover_pos(), i.pointer.primary_down()));
        let fades = self.fade(grid, time, motion);
        if fades.values().any(|a| *a < 1.) {
            p.ctx().request_repaint();
        }
        if grid.regions().is_empty() {
            return Plan::default();
        }
        let ppp = p.pixels_per_point();
        let base = Space { cell, ppp, origin };
        let space = |r: &Region| {
            let y = (r.bounds.y / UNIT).clamp(0, i32::from(grid.height().saturating_sub(1))) as u16;
            let (_, drop) = stand(grid.height(), grid.foot, under, y);
            Space {
                origin: origin + vec2(0., drop as f32 / ppp),
                ..base
            }
        };
        let regions = grid.regions();
        let opacity = |i: usize| {
            if fades.is_empty() {
                1.
            } else {
                regions
                    .iter()
                    .rev()
                    .find_map(|r| {
                        if (r.paint.0 as usize..r.paint.1 as usize).contains(&i) {
                            fades.get(&r.id).copied()
                        } else {
                            None
                        }
                    })
                    .unwrap_or(1.)
            }
        };
        let front = regions
            .iter()
            .filter(|r| matches!(r.kind, Kind::Dialog))
            .map(|r| r.paint.0)
            .max()
            .or_else(|| {
                regions
                    .iter()
                    .filter(|r| matches!(r.kind, Kind::Menu))
                    .map(|r| r.paint.0)
                    .min()
            })
            .unwrap_or(0);
        let hit = pointer
            .filter(|pos| interactive && p.clip_rect().contains(*pos))
            .and_then(|pos| {
                regions
                    .iter()
                    .filter(|r| {
                        r.paint.0 >= front
                            && active(&r.kind)
                            && r.state & region::DISABLED == 0
                            && space(r).rect(r.bounds, true, true).contains(pos)
                    })
                    .max_by_key(|r| (r.paint.0, std::cmp::Reverse(r.paint.1)))
                    .map(|r| r.id)
            });
        let mut marks = Vec::new();
        for r in regions {
            let range = r.paint.0 as usize..r.paint.1 as usize;
            let Some(run) = grid.paint.get(range.clone()) else {
                continue;
            };
            let at = range.start;
            let visible = opacity(at);
            let here = space(r);
            let hit = hit == Some(r.id);
            // The tab's base colour is carried by the cells. Recreate
            // it below the title and accent, where the title has its own ink.
            if matches!(r.kind, Kind::Tab { .. })
                && run
                    .iter()
                    .any(|item| matches!(item, Paint::Text { .. } | Paint::Icon { .. }))
            {
                let x = (r.bounds.x / UNIT).clamp(0, u16::MAX as i32) as u16;
                let y = (r.bounds.y / UNIT).clamp(0, u16::MAX as i32) as u16;
                if x < grid.width() && y < grid.height() {
                    let color = rgb(grid.cell(x, y).style.bg);
                    marks.push(Mark {
                        at,
                        replace: false,
                        rect: here.rect(r.bounds, true, true),
                        radius: 0.,
                        color,
                        border: Stroke::NONE,
                        level: 0,
                        opacity: visible,
                    });
                }
            }
            let mut background = false;
            for (offset, paint) in run.iter().enumerate() {
                let idx = at + offset;
                let Some(mark) = here.mark(r, paint, idx, hit, opacity(idx), regions) else {
                    continue;
                };
                marks.push(mark);
                background = true;
                if !matches!(r.kind, Kind::Tab { .. }) {
                    break;
                }
            }
            if hit {
                let alpha = if down {
                    48
                } else if background {
                    20
                } else {
                    27
                };
                let tint = if p.ctx().global_style().visuals.dark_mode {
                    Color32::from_white_alpha(alpha)
                } else {
                    Color32::from_black_alpha(alpha)
                };
                let mut rect = here.rect(r.bounds, true, true);
                if let Kind::Sash { across } = r.kind {
                    if across {
                        rect = Rect::from_center_size(rect.center(), vec2(rect.width(), 3.));
                    } else {
                        rect = Rect::from_center_size(rect.center(), vec2(3., rect.height()));
                    }
                }
                let mut index = at;
                if background
                    && let Some(back) = marks.last()
                    && !matches!(r.kind, Kind::Tab { .. } | Kind::Sash { .. })
                {
                    rect = back.rect;
                    index = back.at + 1;
                }
                marks.push(Mark {
                    at: index,
                    replace: false,
                    rect,
                    radius: 7.,
                    color: tint,
                    border: Stroke::NONE,
                    level: 0,
                    opacity: visible,
                });
            }
        }
        marks.sort_by_key(|m| (m.at, m.replace));
        marks.dedup_by(|a, b| {
            if a.replace && b.replace && a.at == b.at {
                if a.level >= b.level {
                    *b = *a;
                }
                true
            } else {
                false
            }
        });
        if marks.is_empty() {
            return Plan::default();
        }
        let rows = (0..grid.height())
            .map(|y| {
                let (above, drop) = stand(grid.height(), grid.foot, under, y);
                let top = y as usize * cell.row;
                let before = origin.y + (top + above) as f32 / ppp;
                let after = origin.y
                    + (top + cell.row + if y + 1 == grid.height() { under } else { drop }) as f32
                        / ppp;
                let clip = Rect::from_min_max(
                    pos2(origin.x, before),
                    pos2(
                        origin.x + grid.width() as f32 * cell.width as f32 / ppp,
                        after,
                    ),
                );
                let ink = origin + vec2(0., (top + drop) as f32 / ppp);
                let visible: Vec<_> = grid.indexed_paint_on_row(y).map(|(i, _)| i).collect();
                let mut chosen = Vec::new();
                for m in &marks {
                    if m.replace {
                        if visible.binary_search(&m.at).is_err() {
                            continue;
                        }
                    } else if !m.rect.intersects(clip) {
                        continue;
                    }
                    chosen.push(*m);
                }
                Band {
                    y,
                    clip,
                    origin: ink,
                    marks: chosen,
                }
            })
            .collect();
        Plan { rows }
    }

    pub fn paint(
        &mut self,
        p: &Painter,
        grid: &Grid,
        raster: &mut SoftwareRasterizer,
        plan: Plan,
        side: usize,
    ) {
        // Keep only ink still in use. The opaque bands have their own LRU.
        let mut current = HashMap::new();
        let ppp = p.pixels_per_point();
        for row in plan.rows.into_iter().filter(|r| !r.marks.is_empty()) {
            let p = p.with_clip_rect(row.clip);
            let ink: Vec<_> = grid.indexed_paint_on_row(row.y).collect();
            for (at, m) in row.marks.iter().enumerate() {
                m.draw(&p);
                let from = m.at + usize::from(m.replace);
                let next = row.marks.get(at + 1);
                let to = next.map_or(grid.paint.len(), |n| n.at);
                let last = next.is_none()
                    && (grid.cursor.is_some_and(|(_, y)| y == row.y)
                        || grid.caret.is_some_and(|c| {
                            let top = i32::from(row.y) * UNIT;
                            c.y < top + UNIT && c.y.saturating_add(c.h) > top
                        }));
                let items: Vec<_> = ink
                    .iter()
                    .filter(|(i, _)| (from..to).contains(i))
                    .map(|(_, item)| *item)
                    .collect();
                if items.is_empty() && !last {
                    continue;
                }
                let content = items
                    .iter()
                    .map(|item| item.on_row(i32::from(row.y) * UNIT))
                    .collect::<Vec<_>>();
                let key = region::key((
                    content,
                    last.then(|| cellix_render::row_key(grid, row.y)),
                    grid.width(),
                    side,
                ));
                let parts = current.entry(key).or_insert_with(|| {
                    self.ink.remove(&key).unwrap_or_else(|| {
                        let (img, alpha) = raster.overlay(grid, row.y, &items, last);
                        upload(&p, img, &alpha, side)
                    })
                });
                for part in parts {
                    let min = row.origin + vec2(part.left as f32 / ppp, 0.);
                    let rect = Rect::from_min_size(min, part.texture.size_vec2() / ppp);
                    p.image(
                        part.texture.id(),
                        rect,
                        Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                        Color32::WHITE.gamma_multiply(m.opacity),
                    );
                }
            }
        }
        self.ink = current;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_render::Style;
    use egui::{Context, Event, Modifiers, PointerButton, RawInput};

    fn plan(grid: &Grid, pointer: Option<(Pos2, bool)>) -> Plan {
        let ctx = Context::default();
        let mut events = Vec::new();
        if let Some((pos, pressed)) = pointer {
            events.push(Event::PointerMoved(pos));
            if pressed {
                events.push(Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                });
            }
        }
        let mut result = Plan::default();
        let mut out = ctx.run_ui(
            RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                result = Native::default().plan(
                    ui.painter(),
                    grid,
                    CellPixels::new(10, 30, 20),
                    (Pos2::ZERO, 0),
                    false,
                    true,
                );
            },
        );
        out.textures_delta.clear();
        result
    }

    #[test]
    fn native_hover_and_press_change_before_another_frame_arrives() {
        let mut grid = Grid::new(40, 8, Style::default());
        grid.button(2, 2, "  Done  ", "Done", Rgb(41, 65, 123), Style::default());
        let before = grid.clone();
        let pos = pos2(58., 75.);
        let idle = plan(&grid, None);
        let hover = plan(&grid, Some((pos, false)));
        let press = plan(&grid, Some((pos, true)));
        assert_eq!(idle.cut(2), Some(0));
        assert_eq!(idle.rows[2].marks.len(), 1);
        assert_eq!(idle.rows[2].marks[0].radius, 7.);
        assert_eq!(hover.rows[2].marks.len(), 2);
        let highlight = hover.rows[2].marks[1];
        assert!(!highlight.replace);
        assert_eq!(highlight.at, 1);
        assert!(press.rows[2].marks[1].color.a() > highlight.color.a());
        assert_eq!(grid, before);
    }

    #[test]
    fn a_menu_fades_once_and_motion_off_is_immediate() {
        let mut grid = Grid::new(40, 9, Style::default());
        let b = Bounds::cells(2., 2., 12., 4.);
        grid.popup(b, 28, Rgb(50, 56, 60), Rgb(20, 25, 30));
        grid.tag_since(0, Kind::Menu, b, 55);
        let id = grid.regions().last().unwrap().id;
        let mut native = Native::default();
        assert_eq!(native.fade(&grid, 1., true)[&id], 0.);
        assert!((0.7..0.8).contains(&native.fade(&grid, 1.05, true)[&id]));
        assert_eq!(native.fade(&grid, 1.11, true)[&id], 1.);
        native.fade(&Grid::new(1, 1, Style::default()), 2., true);
        assert_eq!(native.fade(&grid, 3., false)[&id], 1.);
        let menu = plan(&grid, None);
        assert_eq!(menu.rows[3].marks.len(), 1);
        assert_eq!(menu.rows[3].marks[0].level, 2);
        assert_eq!(menu.rows[3].marks[0].radius, 12.);
    }

    #[test]
    fn native_controls_respect_clipping_and_shadow_depth() {
        let mut grid = Grid::new(40, 9, Style::default());
        let b = Bounds::cells(2., 2., 12., 4.);
        grid.popup(b, 28, Rgb(50, 56, 60), Rgb(20, 25, 30));
        grid.keep_to_rows(0, 2, 6);
        assert_eq!(plan(&grid, None).rows[2].marks[0].level, 1);
        grid.tag_since(0, Kind::Dialog, b, 55);
        let dialog = plan(&grid, None);
        assert_eq!(dialog.rows[2].marks[0].level, 3);
        assert_eq!(dialog.cut(1), None);
        assert_eq!(dialog.cut(6), None);
    }
}
