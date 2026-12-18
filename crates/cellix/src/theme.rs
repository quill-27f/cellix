//! The interface's colours live in `cellix_components::theme`, so every client draws with the
//! same ones (#115). What stays here are the colours of kinds that heavier crates define: the
//! highlighter's kinds of code and a table cell's shade.

pub use cellix_components::theme::*;
use cellix_doc::cells::Shade;
use cellix_lang::Token;
use cellix_render::Rgb;

/// The colours a theme gives kinds defined outside the shared crate.
pub trait KindColours {
    /// The colour of a highlighted kind of code.
    fn token(&self, token: Token) -> Rgb;
    /// What a coloured table cell stands on.
    fn cell_shade(&self, shade: Shade) -> Rgb;
}

impl KindColours for Theme {
    fn token(&self, token: Token) -> Rgb {
        match token {
            Token::Keyword => self.keyword,
            Token::String => self.string,
            Token::Comment => self.comment,
            Token::Function => self.function,
            Token::Type => self.kind,
            Token::Number | Token::Constant => self.number,
            Token::Attribute | Token::Heading => self.accent,
        }
    }

    /// Light, the tint itself, as a PDF prints it; dark, its colour washed over the sheet, so
    /// the words keep their contrast.
    fn cell_shade(&self, shade: Shade) -> Rgb {
        if self.is_light() {
            let (r, g, b) = shade.tint();
            Rgb(r, g, b)
        } else {
            // Yellow and orange washed thinly over a dark sheet read as olive and mud.
            let share = match shade {
                Shade::Yellow | Shade::Orange => 0.34,
                _ => 0.24,
            };
            let (r, g, b) = shade.hue();
            mix(self.text.bg, Rgb(r, g, b), share)
        }
    }
}
