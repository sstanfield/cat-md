//! Inline-span parser (DESIGN.md section 6).
//!
//! M1: the block parser needs inlines to exist, so this hands the raw
//! text back as `Text` nodes with newlines as soft breaks. M2 replaces
//! the body with the real character scanner; the AST and the renderer do
//! not change.

use crate::md::Inline;

pub fn parse_inlines(text: &str) -> Vec<Inline> {
    let mut out = Vec::new();
    for (i, part) in text.split('\n').enumerate() {
        if i > 0 {
            out.push(Inline::SoftBreak);
        }
        if !part.is_empty() {
            out.push(Inline::Text {
                text: part.to_string(),
            });
        }
    }
    out
}
