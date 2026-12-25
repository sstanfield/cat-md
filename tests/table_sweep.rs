//! Table grid sweep: at every width in 20..=200 the grid must stay
//! rectangular and inside the terminal (DESIGN.md section 7, AGENTS.md
//! "Rules that are easy to break"); a second sweep covers the absurdly
//! narrow widths 1..=24, where the grid overflows the width (the
//! documented edge) but stays rectangular.
//!
//! Bordered styles must produce lines of one display width (the grid is
//! rectangular); borderless output has no edges to align to, so it is
//! checked only for fitting the width. Color output is measured with SGR
//! escapes removed: escapes never count toward display width.

use cat_md::args::{BorderStyle, LinksMode};
use cat_md::render::{self, Opts};
use cat_md::width::str_width;

/// Four columns exercising CJK widths, long words, an escaped pipe,
/// code spans, and every alignment.
const TABLE_DOC: &str = "\
| 名前 | Description | Notes | Cost |
|:-----|:-----------:|------:|-----:|
| 田中 太郎 | a very long description that must wrap at some point | `code` | 12 |
| 山田 花子 | short | a \\| escaped pipe here | 3456 |
| AB | word-with-a-very-long-unbreakable-token | ok | 0 |
";

fn opts(width: usize, color: bool, border: BorderStyle) -> Opts {
    Opts {
        width,
        color,
        border,
        links: LinksMode::Text,
    }
}

/// Display width of a line with SGR escapes removed.
fn visible_width(line: &str) -> usize {
    let mut out = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            for c in chars.by_ref() {
                if c == 'm' {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    str_width(&out)
}

fn render(doc: &str, width: usize, color: bool, border: BorderStyle) -> String {
    render::render(doc, &opts(width, color, border))
}

#[test]
fn bordered_grids_stay_rectangular() {
    for width in 20..=200 {
        for border in [BorderStyle::Utf8, BorderStyle::Ascii] {
            for color in [false, true] {
                let out = render(TABLE_DOC, width, color, border);
                assert!(
                    out.contains('│') || out.contains('+'),
                    "no bordered grid at width {width} ({border:?})"
                );
                let lines: Vec<&str> = out.lines().filter(|l| !l.is_empty()).collect();
                assert!(!lines.is_empty(), "empty output at width {width}");
                let w0 = visible_width(lines[0]);
                assert!(w0 <= width, "width {width}: first line is {w0} wide");
                for line in &lines {
                    let w = visible_width(line);
                    assert_eq!(
                        w, w0,
                        "width {width} ({border:?}, color={color}): ragged line {line:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn borderless_fits_width() {
    for width in 20..=200 {
        for color in [false, true] {
            let out = render(TABLE_DOC, width, color, BorderStyle::None);
            assert!(
                out.contains('─') || out.contains('-'),
                "no borderless table at width {width}"
            );
            for line in out.lines() {
                let w = visible_width(line);
                assert!(
                    w <= width,
                    "width {width}: overflow {line:?} ({w} > {width})"
                );
            }
        }
    }
}

/// Two columns with a CJK cell: the narrow-width probe.
const CJK_TABLE: &str = "\
| 日 | b |
|---|---|
| 本 | x |
";

/// Absurdly narrow widths, below the main sweep's floor: every column is
/// floored at its widest character, so the grid stays rectangular even
/// though it overflows the width — the documented edge (DESIGN.md section
/// 7.2; review finding 4). A width-1 column would emit the CJK character
/// alone on a line wider than the column and the grid would go ragged.
#[test]
fn narrow_grids_stay_rectangular() {
    for width in 1..=24 {
        for border in [BorderStyle::Utf8, BorderStyle::Ascii] {
            for color in [false, true] {
                let out = render(CJK_TABLE, width, color, border);
                let lines: Vec<&str> = out.lines().filter(|l| !l.is_empty()).collect();
                assert!(!lines.is_empty(), "empty output at width {width}");
                let w0 = visible_width(lines[0]);
                for line in &lines {
                    assert_eq!(
                        visible_width(line),
                        w0,
                        "width {width} ({border:?}, color={color}): ragged line {line:?}"
                    );
                }
            }
        }
    }
}
