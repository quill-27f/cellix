//! Documents: what makes a page more than text. Nothing here knows about the screen.

pub mod cells;
pub mod changes;
pub mod contain;
pub mod diagram;
pub mod docx;
pub mod fence;
pub mod figure;
pub mod front;
pub mod html;
pub mod latex;
pub mod math;
pub mod notebook;
pub mod paper;
pub mod pdf;
pub mod prose;
pub mod synctex;
pub use cellix_core::table;
pub mod words;

// Every test build stands in a home of its own (#166).
#[cfg(test)]
#[path = "../../test_env.rs"]
mod test_env;
