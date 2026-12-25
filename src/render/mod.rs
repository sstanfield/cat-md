//! Rendering: parsed document in, styled bytes out (DESIGN.md section 5).
//!
//! The renderer never emits strings directly: it builds `StyledLine`s and
//! flattens them at the end, so width accounting and the color policy stay
//! in one place.

pub mod blocks;
pub mod table;

use crate::ansi;
use crate::args::{BorderStyle, LinksMode};
use crate::md;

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
pub fn render(input: &str, opts: &Opts) -> String {
    let doc = md::parse(input);
    let mut lines = blocks::render_document(&doc, opts);
    // Never end on blank lines; one trailing newline is added below.
    while matches!(lines.last(), Some(l) if l.is_empty()) {
        lines.pop();
    }
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let mut text = String::new();
        for span in line {
            text.push_str(&ansi::styled(&span.text, span.style, opts.color));
        }
        // No trim here: trailing whitespace can be verbatim content
        // (code fence, HTML block, decoded entities). Layout padding is
        // trimmed where it is created (push_row), never at flatten time
        // (review finding 5).
        out.push_str(&text);
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out
}
