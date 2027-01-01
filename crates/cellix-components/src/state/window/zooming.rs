//! View: Zoom In, Zoom Out and Reset Zoom, and Ctrl with the wheel: the file in front set larger
//! or smaller in its own pane, as on frames (`crate::zoom`). The bar says the size while it
//! isn't the file's own, and a press there lists the sizes. Nothing of it is the server's.

use cellix_input::Command;
use cellix_render::{Bounds, Grid, Icon, Measure, Rect, Style};
use cellix_wire::state::ObjectId;

use super::{Hit, LinkPick, Look, Window};
use crate::foot::{STATUS_FONT, STATUS_PAD};
use crate::menu::{Item, Menu};
use crate::state::replica::Replica;
use crate::zoom;

/// Columns the bar's "%" stops short of its advance, by which the chip is moved back to be as
/// far from the words' ink on each side.
const PERCENT_BEARING: f32 = 0.18;

/// Where the bar's words for the zoom are, as columns with their fraction.
pub(super) type Spot = Option<(f32, f32)>;

impl super::Pane {
    /// The size, in percent of the interface's, its code's letters are reached for at.
    pub(super) fn code_size(&self, measure: &dyn Measure) -> u8 {
        let asked = self.doc.map_or(zoom::NORMAL, |id| self.zoom_asked(id));
        let shown = asked.min(zoom::code_most(measure));
        if shown == zoom::NORMAL {
            100
        } else {
            zoom::code_size(shown, measure)
        }
    }
}

impl Window {
    /// The size the file in front is asked at, the one shown and the largest its rows hold.
    /// None with no file in front, on cells, and for a PDF, which has a zoom of its own.
    fn zoom_now(&self, replica: &Replica) -> Option<(u16, u16, u16)> {
        let id = self.file()?;
        let page = self.as_page(replica, id);
        let most = self.page_measure(|m| {
            (!m.in_cells()).then(|| {
                if page {
                    zoom::page_most(m)
                } else {
                    zoom::code_most(m)
                }
            })
        })?;
        let asked = self.panes[self.focus].zoom_asked(id);
        Some((asked, asked.min(most), most))
    }

    /// The size the side pane's programs are drawn at: the file's in front, as on frames, or
    /// their own with none. An agent's chat keeps the interface's.
    pub(super) fn program_zoom(&self, replica: &Replica, id: ObjectId) -> u16 {
        let chat = (replica.program(id)).is_some_and(|p| p.head.conversation.is_some());
        if chat || self.page_measure(|m| m.in_cells()) {
            return zoom::NORMAL;
        }
        self.zoom_now(replica)
            .map_or(self.program_zoom, |now| now.1)
    }

    /// `body` in the cells of the program `id` shown there: from the same corner, as many as
    /// fit at its size.
    pub(super) fn program_cells(&self, replica: &Replica, id: ObjectId, body: Rect) -> Rect {
        let body = self.under_find(replica, id, body);
        let size = (body.w, body.h);
        if size.0 == 0 || size.1 == 0 {
            return body;
        }
        let (w, h) = zoom::program_size(size, self.program_zoom(replica, id));
        Rect::new(body.x, body.y, w, h)
    }

    /// A place on the screen over the program `id` in `body`, in that program's own cells.
    pub(super) fn program_point(
        &self,
        replica: &Replica,
        (id, body): (ObjectId, Rect),
        (x, y): (f32, f32),
    ) -> (f32, f32) {
        let body = self.under_find(replica, id, body);
        let scale = 100.0 / f32::from(self.program_zoom(replica, id));
        let from = |v: f32, start: u16| f32::from(start) + (v - f32::from(start)) * scale;
        (from(x, body.x), from(y, body.y))
    }

    /// Draws a program in `body`, at its size.
    pub(super) fn draw_program(
        &self,
        look: Look,
        replica: &Replica,
        (part, body): (&super::ProgramPart, Rect),
        focused: bool,
        grid: &mut Grid,
    ) {
        let percent = self.program_zoom(replica, part.id);
        let focused = focused && !self.finds_in_output();
        let whole = body;
        let body = self.under_find(replica, part.id, whole);
        if body.h < whole.h {
            // The rows over it, behind the bar.
            let style = Style {
                bg: look.theme.sidebar.bg,
                ..look.theme.text
            };
            grid.fill(whole, style);
        }
        if percent == zoom::NORMAL || body.w == 0 || body.h == 0 {
            part.draw(look, replica, body, focused, grid);
            return;
        }
        let style = Style {
            bg: look.theme.sidebar.bg,
            ..look.theme.text
        };
        grid.fill(body, style);
        let (w, h) = zoom::program_size((body.w, body.h), percent);
        let mut own = Grid::new(w, h, style);
        part.draw(look, replica, Rect::new(0, 0, w, h), focused, &mut own);
        zoom::program(grid, &own, body, percent, look.measure, style.bg);
    }

    /// The bar's words for it, where the file in front isn't at its own size.
    pub(super) fn zoom_words(&self, replica: &Replica) -> Option<String> {
        let (_, shown, _) = self.zoom_now(replica)?;
        (shown != zoom::NORMAL).then(|| format!("Zoom {shown}%"))
    }

    /// Zooms the file in front in or out a step, or back to its own size.
    pub(super) fn zoom(&mut self, replica: &Replica, command: Command) {
        if self.page_measure(|m| m.in_cells()) {
            self.said = Some(zoom::on_cells(command).into());
            return;
        }
        let Some(now) = self.zoom_now(replica) else {
            if self.layout().side.is_some() {
                let now = self.program_zoom;
                self.program_zoom = if command == Command::ResetZoom {
                    zoom::NORMAL
                } else {
                    let larger = command == Command::ZoomIn;
                    zoom::step(now, larger, zoom::PROGRAM_MOST).unwrap_or(now)
                };
            }
            return;
        };
        match zoom::pressed(command, now) {
            Ok(size) => self.set_file_zoom(size),
            Err(said) => self.said = Some(said),
        }
    }

    /// Sets the file in front at `size`, picked from the bar's menu.
    pub(super) fn zoom_to(&mut self, replica: &Replica, size: u16) {
        let Some((_, _, most)) = self.zoom_now(replica) else {
            return;
        };
        if size > most {
            self.said = Some(zoom::too_large(most));
            return;
        }
        self.set_file_zoom(size);
    }

    fn set_file_zoom(&mut self, size: u16) {
        if let Some(id) = self.file() {
            self.panes[self.focus].set_zoom(id, size);
            self.said = Some(zoom::set_to(size).into());
        }
    }

    /// Lights the bar's words for the zoom under the pointer and while their menu is open, and
    /// keeps where they are for a press. They're the second of `details`, of which the row had
    /// room for `fits`, ending at `edge` on row `y`.
    pub(super) fn draw_zoom_words(
        &mut self,
        grid: &mut Grid,
        look: Look,
        (details, fits): (&[String], usize),
        ((to, edge), y): ((u16, f32), u16),
    ) {
        self.zoom_spot = None;
        let words = details.get(1).filter(|w| w.starts_with("Zoom "));
        let Some(words) = words.filter(|_| fits > 1) else {
            return;
        };
        let tail = format!("   {}", details[0]);
        let end = edge - look.measure.width(&tail, STATUS_FONT);
        let start = end - look.measure.width(words, STATUS_FONT);
        self.zoom_spot = Some((start, end));
        let (from, until) = (start.floor() as u16, end.ceil() as u16);
        let hovered = (self.hover).is_some_and(|(x, row)| row == y && x >= from && x < until);
        let opened = self.zoom_menu_open();
        self.hits
            .push((Rect::new(from, y, until - from, 1), Hit::Zoom));
        if !hovered && !opened {
            return;
        }
        // Lit, its words are in the words' own colour on a chip, as the branch's are.
        if let Some(fill) = self.foot_fill(hovered, opened) {
            let (top, bottom) = crate::measures::foot_chip(look.measure, !self.foot.bar_row);
            let chip = Bounds::cells(
                start - STATUS_PAD - PERCENT_BEARING,
                f32::from(y) + top,
                end - start + STATUS_PAD * 2.0,
                bottom - top,
            );
            grid.panel(chip, 22, Some(fill), None);
        }
        let lit = Style {
            fg: look.theme.text.fg,
            ..look.theme.status
        };
        let cell = to.saturating_sub(tail.chars().count() as u16);
        grid.label_right_at(end, cell, y, words, lit, STATUS_FONT.size);
    }

    fn zoom_menu_open(&self) -> bool {
        (self.menu.as_ref()).is_some_and(|m| matches!(m.first_action(), Some(LinkPick::Zoom(_))))
    }

    pub(super) fn zoom_tip(&self, grid: &mut Grid, look: Look) {
        if let Some((start, end)) = self.zoom_spot {
            let middle = (start + end) / 2.0;
            let cells = (start.floor() as u16, end.ceil() as u16);
            self.foot_tip(grid, look, zoom::TIP, cells, |wide| middle - wide / 2.0);
        }
    }

    /// The sizes the file in front can take, in a menu over the bar's words: Reset first, then
    /// every step, the one shown checked, and those its rows can't hold greyed, with why.
    pub(super) fn show_zoom_menu(&mut self, replica: &Replica) {
        let (Some((start, _)), Some((asked, shown, most))) =
            (self.zoom_spot, self.zoom_now(replica))
        else {
            return;
        };
        let reset = Item::new(zoom::RESET, LinkPick::Zoom(zoom::NORMAL));
        let mut items = vec![reset.when(shown != zoom::NORMAL || asked != zoom::NORMAL)];
        let first_over = zoom::STEPS.into_iter().find(|step| *step > most);
        for (index, step) in zoom::STEPS.into_iter().enumerate() {
            let mut item = Item::new(format!("{step}%"), LinkPick::Zoom(step));
            if step == shown {
                item = item.icon(Icon::Check, self.theme.text.fg);
            }
            if step > most {
                if Some(step) == first_over {
                    item = item.note(zoom::TOO_LARGE);
                }
                item = item.when(false);
            }
            items.push(if index == 0 { item.after_rule() } else { item });
        }
        let row = self.size.1.saturating_sub(1);
        let screen = Rect::new(0, 0, self.size.0, self.size.1);
        let left = (start - STATUS_PAD - PERCENT_BEARING).max(0.0);
        let sheet = self.layout().tabs;
        let lines = [f32::from(sheet.x), f32::from(sheet.right())];
        let menu = self.page_measure(|measure| {
            let mut menu = Menu::new((left.floor() as u16, row), items, measure, screen);
            menu.over(left, measure, screen);
            let by = crate::measures::clear_of_lines(&lines, menu.edges(), measure);
            if by != 0 {
                menu.move_along(by, measure, screen);
            }
            menu
        });
        self.menu = Some(menu);
    }
}
