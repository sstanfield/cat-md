//! Minimal ANSI styling: SGR escape emission only, no terminal database
//! (DESIGN.md section 9 rejects `crossterm`/`termcolor` for this).

/// Basic foreground colors (SGR 31..37). Bright variants are reached by
/// combining with [`Style::bold`] where the terminal supports it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fg {
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    White,
}

impl Fg {
    fn sgr(&self) -> &'static str {
        match self {
            Fg::Red => "31",
            Fg::Green => "32",
            Fg::Yellow => "33",
            Fg::Blue => "34",
            Fg::Magenta => "35",
            Fg::Cyan => "36",
            Fg::White => "37",
        }
    }
}

/// Visual style for a run of text. `Copy` and cheap; carried through the
/// renderer even when color is off, so plain output keeps structure.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Style {
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub fg: Option<Fg>,
}

impl Style {
    pub const PLAIN: Style = Style {
        bold: false,
        dim: false,
        italic: false,
        underline: false,
        strike: false,
        fg: None,
    };

    pub fn is_plain(&self) -> bool {
        *self == Style::PLAIN
    }

    /// Layer `base` under `self`: flags OR together, `self`'s color wins,
    /// and `self` falls back to `base`'s color when it sets none. Used for
    /// heading color and quote dimming without clobbering inner styling
    /// (a code span keeps its cyan inside a yellow heading).
    pub fn over(self, base: Style) -> Style {
        Style {
            bold: self.bold || base.bold,
            dim: self.dim || base.dim,
            italic: self.italic || base.italic,
            underline: self.underline || base.underline,
            strike: self.strike || base.strike,
            fg: self.fg.or(base.fg),
        }
    }

    /// SGR parameters for this style, without the `ESC [ ... m` wrapper.
    fn sgr(&self) -> String {
        let mut s = String::with_capacity(12);
        for (on, code) in [
            (self.bold, "1"),
            (self.dim, "2"),
            (self.italic, "3"),
            (self.underline, "4"),
            (self.strike, "9"),
        ] {
            if on {
                s.push_str(code);
                s.push(';');
            }
        }
        if let Some(fg) = self.fg {
            s.push_str(fg.sgr());
            s.push(';');
        }
        if s.ends_with(';') {
            s.pop();
        }
        s
    }
}

/// One styled run of text: the renderer's atomic output unit. Width is
/// always the *text* width; escapes are added only at emit time, so they
/// can never corrupt table alignment (AGENTS.md).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Span {
    pub text: String,
    pub style: Style,
}

impl Span {
    pub fn new(text: impl Into<String>, style: Style) -> Self {
        Span {
            text: text.into(),
            style,
        }
    }

    pub fn plain(text: impl Into<String>) -> Self {
        Span::new(text, Style::PLAIN)
    }
}

/// Wrap `text` in SGR escapes when coloring is on and the style is not
/// plain. Plain spans are never wrapped, even with color on.
pub fn styled(text: &str, style: Style, color: bool) -> String {
    if color && !style.is_plain() && !text.is_empty() {
        format!("\x1b[{}m{}\x1b[0m", style.sgr(), text)
    } else {
        text.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sgr_combines_flags_in_order() {
        let s = Style {
            bold: true,
            dim: true,
            fg: Some(Fg::Cyan),
            ..Style::PLAIN
        };
        assert_eq!(s.sgr(), "1;2;36");
    }

    #[test]
    fn plain_style_emits_nothing() {
        assert_eq!(Style::PLAIN.sgr(), "");
        assert_eq!(styled("x", Style::PLAIN, true), "x");
    }

    #[test]
    fn styled_respects_color_flag() {
        let s = Style {
            bold: true,
            ..Style::PLAIN
        };
        assert_eq!(styled("x", s, true), "\x1b[1mx\x1b[0m");
        assert_eq!(styled("x", s, false), "x");
    }

    #[test]
    fn over_falls_back_to_base_color() {
        let base = Style {
            fg: Some(Fg::Yellow),
            bold: true,
            ..Style::PLAIN
        };
        // No color of its own: inherits the heading's.
        let inner = Style::PLAIN;
        assert_eq!(inner.over(base).fg, Some(Fg::Yellow));
        assert!(inner.over(base).bold);
        // Its own color wins.
        let cyan = Style {
            fg: Some(Fg::Cyan),
            ..Style::PLAIN
        };
        assert_eq!(cyan.over(base).fg, Some(Fg::Cyan));
    }
}
