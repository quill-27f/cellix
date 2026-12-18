//! What a window draws with: its person's theme, and how its text measures. A client owns
//! both (the plan's §5): each window takes them from its own appearance and fonts, never from
//! the server. The measure is lent for each draw and input, since a font measure keeps caches
//! that can't be shared across threads.

use cellix_render::Measure;

use crate::theme::Theme;

#[derive(Clone, Copy)]
pub struct Look<'a> {
    pub theme: &'a Theme,
    pub measure: &'a dyn Measure,
}
