//! Rendering: parsed document in, styled bytes out (DESIGN.md section 5).
//!
//! The renderer never emits strings directly: it builds `StyledLine`s and
//! flattens them at the end, so width accounting and the color policy stay
//! in one place.

use crate::args::{BorderStyle, LinksMode};

/// Everything the renderer needs to know about the output target.
#[derive(Clone, Copy)]
pub struct Opts {
    /// Output width in display columns. Every wrap and table layout uses it.
    pub width: usize,
    /// Whether to emit SGR escapes. Decided once in [`crate::term`].
    pub color: bool,
    /// Table border style.
    pub border: BorderStyle,
    /// Whether links also show their URL.
    pub links: LinksMode,
}

/// Render `input` for the terminal.
///
/// M0 is a pass-through; the Markdown pipeline lands in M1. The signature
/// is the seam: callers (and tests) do not change when the pipeline does.
pub fn render(input: &str, _opts: &Opts) -> String {
    input.to_string()
}
