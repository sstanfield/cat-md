//! The table layout algorithm (DESIGN.md section 7): measure natural
//! widths, fit or water-fill shrink, wrap cells, assemble with borders.
//!
//! Grids stay rectangular at every output width; `tests/table_sweep.rs`
//! proves it for widths 1..=24 and 20..=200. One documented edge: when
//! the available width cannot hold every column at its floor (absurdly
//! narrow terminals or very wide tables), the grid overflows the width
//! rather than going ragged or dropping content.

use unicode_width::UnicodeWidthChar;

use crate::ansi::{Span, Style};
use crate::args::BorderStyle;
use crate::md::{Align, Cell};
use crate::width::{StyledLine, merge_spans, spans_width, str_width, wrap_spans};

use super::Opts;
use super::blocks::{push_lines, render_inline};

/// Border glyphs per style.
struct Glyphs {
    start_top: char,
    mid_top: char,
    end_top: char,
    start_mid: char,
    mid_mid: char,
    end_mid: char,
    start_bot: char,
    mid_bot: char,
    end_bot: char,
    vert: char,
    horiz: char,
}

impl Glyphs {
    fn for_border(border: BorderStyle) -> Option<Glyphs> {
        match border {
            BorderStyle::None => None,
            BorderStyle::Utf8 => Some(Glyphs {
                start_top: '┌',
                mid_top: '┬',
                end_top: '┐',
                start_mid: '├',
                mid_mid: '┼',
                end_mid: '┤',
                start_bot: '└',
                mid_bot: '┴',
                end_bot: '┘',
                vert: '│',
                horiz: '─',
            }),
            BorderStyle::Ascii => Some(Glyphs {
                start_top: '+',
                mid_top: '+',
                end_top: '+',
                start_mid: '+',
                mid_mid: '+',
                end_mid: '+',
                start_bot: '+',
                mid_bot: '+',
                end_bot: '+',
                vert: '|',
                horiz: '-',
            }),
        }
    }
}

/// Which horizontal rule a border line is.
#[derive(Clone, Copy)]
enum Rule {
    Top,
    Mid,
    Bottom,
}

/// Render a parsed table into `out` at column `indent`.
pub(super) fn render_table(
    header: &[Cell],
    align: &[Align],
    rows: &[Vec<Cell>],
    opts: &Opts,
    indent: usize,
    out: &mut Vec<StyledLine>,
) {
    let ncols = header.len();
    if ncols == 0 {
        return; // defensive: the parser never produces this
    }
    let avail = opts.width.saturating_sub(indent).max(1);

    // Render every cell to unwrapped styled lines; hard breaks inside a
    // cell stack as extra lines.
    let header_base = Style {
        bold: true,
        ..Style::PLAIN
    };
    let header_lines: Vec<Vec<StyledLine>> = header
        .iter()
        .map(|c| render_inline(&c.inline, opts, header_base))
        .collect();
    let body_lines: Vec<Vec<Vec<StyledLine>>> = rows
        .iter()
        .map(|row| {
            (0..ncols)
                .map(|col| {
                    row.get(col)
                        .map_or_else(Vec::new, |c| render_inline(&c.inline, opts, Style::PLAIN))
                })
                .collect()
        })
        .collect();

    // Natural width: the widest unwrapped line in the column.
    let mut widths: Vec<usize> = vec![1; ncols];
    for col in 0..ncols {
        let mut w = 1;
        for seg in &header_lines[col] {
            w = w.max(spans_width(seg));
        }
        for row in &body_lines {
            for seg in &row[col] {
                w = w.max(spans_width(seg));
            }
        }
        widths[col] = w;
    }

    // Border overhead: "| a | b |" costs 3 per column plus the edges;
    // borderless joins columns with two spaces and has no edges.
    let overhead = match opts.border {
        BorderStyle::None => 2 * (ncols - 1),
        _ => 3 * ncols + 1,
    };
    let budget = avail.saturating_sub(overhead);
    if budget >= ncols {
        let total: usize = widths.iter().sum();
        if total > budget {
            let floors = floors(&header_lines, &body_lines, ncols, budget);
            shrink(&mut widths, &floors, budget);
        }
    } else {
        // Absurdly narrow: floor every column at its widest character
        // so the grid stays rectangular; the grid overflows the width —
        // the documented edge — rather than going ragged (review finding
        // 4). Natural widths are never below this floor, so the grid is
        // the minimum that stays rectangular.
        let chars = char_floors(&header_lines, &body_lines, ncols);
        for (w, f) in widths.iter_mut().zip(&chars) {
            *w = *f;
        }
    }

    // Wrap every cell to its final column width.
    let h_wrapped: Vec<Vec<StyledLine>> = header_lines
        .iter()
        .zip(&widths)
        .map(|(lines, w)| wrap_cell(lines, *w))
        .collect();
    let b_wrapped: Vec<Vec<Vec<StyledLine>>> = body_lines
        .iter()
        .map(|row| {
            row.iter()
                .zip(&widths)
                .map(|(lines, w)| wrap_cell(lines, *w))
                .collect()
        })
        .collect();

    let glyphs = Glyphs::for_border(opts.border);
    let dim = Style {
        dim: true,
        ..Style::PLAIN
    };
    let mut lines: Vec<StyledLine> = Vec::new();
    if let Some(g) = &glyphs {
        lines.push(border_line(g, Rule::Top, &widths, dim));
    }
    // The header is just the first row: its grid lines run across the
    // tallest cell, shorter cells pad with blank lines (push_row fills
    // past a cell's height).
    push_grid_row(&mut lines, &h_wrapped, &widths, align, glyphs.as_ref());
    match glyphs.as_ref() {
        Some(g) => lines.push(border_line(g, Rule::Mid, &widths, dim)),
        None => {
            // Borderless: a rule separates the header from the body.
            let total: usize = widths.iter().sum::<usize>() + overhead;
            let ch = if opts.border == BorderStyle::Ascii {
                '-'
            } else {
                '─'
            };
            lines.push(vec![Span::new(ch.to_string().repeat(total), dim)]);
        }
    }
    for row in &b_wrapped {
        push_grid_row(&mut lines, row, &widths, align, glyphs.as_ref());
    }
    if let Some(g) = &glyphs {
        lines.push(border_line(g, Rule::Bottom, &widths, dim));
    }
    push_lines(lines, indent, out);
}

/// Emit every grid line of one row: they run across the tallest cell;
/// shorter cells pad with blank lines.
fn push_grid_row(
    out: &mut Vec<StyledLine>,
    row: &[Vec<StyledLine>],
    widths: &[usize],
    align: &[Align],
    glyphs: Option<&Glyphs>,
) {
    let height = row.iter().map(|l| l.len()).max().unwrap_or(1);
    for l in 0..height {
        push_row(out, row, widths, align, l, glyphs);
    }
}

/// Wrap a cell's segments to `width`, stacking hard-break segments.
fn wrap_cell(lines: &[StyledLine], width: usize) -> Vec<StyledLine> {
    lines
        .iter()
        .flat_map(|seg| wrap_spans(seg, width))
        .collect()
}

/// Push one grid row: every cell's line `r` (or blank past its height),
/// aligned and bordered.
fn push_row(
    out: &mut Vec<StyledLine>,
    cells: &[Vec<StyledLine>],
    widths: &[usize],
    align: &[Align],
    r: usize,
    glyphs: Option<&Glyphs>,
) {
    let dim = Style {
        dim: true,
        ..Style::PLAIN
    };
    let mut spans: Vec<Span> = Vec::new();
    if let Some(g) = glyphs {
        spans.push(Span::new(g.vert.to_string(), dim));
    }
    for (col, cell) in cells.iter().enumerate() {
        let line = cell.get(r).cloned().unwrap_or_default();
        let a = align.get(col).copied().unwrap_or(Align::Left);
        // The borderless last column has no right edge: its alignment
        // pad is trailing. Drop it here, where the pad is created —
        // never at flatten time, where verbatim content's own trailing
        // whitespace would be cut too (review finding 5).
        let trim_trailing = glyphs.is_none() && col + 1 == cells.len();
        let aligned = align_spans(line, widths[col], a, trim_trailing);
        if glyphs.is_some() {
            spans.push(Span::plain(" "));
        }
        spans.extend(aligned);
        if let Some(g) = glyphs {
            spans.push(Span::plain(" "));
            spans.push(Span::new(g.vert.to_string(), dim));
        } else if col + 1 < cells.len() {
            spans.push(Span::plain("  ")); // borderless column gap
        }
    }
    out.push(merge_spans(spans));
}

/// Pad a line to exactly `width` columns, honoring alignment. Lines
/// already at or over the width pass through (the wrapper guarantees fit).
/// `trim_trailing` drops the pad at the *right* edge — used for the
/// borderless last column, whose pad is trailing. Content is never
/// touched: only the pad spans align_spans itself adds can be dropped
/// (review finding 5).
fn align_spans(line: StyledLine, width: usize, align: Align, trim_trailing: bool) -> StyledLine {
    let pad = width.saturating_sub(spans_width(&line));
    match align {
        Align::Left => {
            let mut l = line;
            if pad > 0 && !trim_trailing {
                l.push(Span::plain(" ".repeat(pad)));
            }
            l
        }
        Align::Right => {
            let mut l = Vec::with_capacity(line.len() + 1);
            if pad > 0 {
                l.push(Span::plain(" ".repeat(pad)));
            }
            l.extend(line);
            l
        }
        Align::Center => {
            let left = pad / 2;
            let right = pad - left;
            let mut l = Vec::with_capacity(line.len() + 2);
            if left > 0 {
                l.push(Span::plain(" ".repeat(left)));
            }
            l.extend(line);
            if right > 0 && !trim_trailing {
                l.push(Span::plain(" ".repeat(right)));
            }
            l
        }
    }
}

/// One horizontal border line, as a single dim span.
fn border_line(g: &Glyphs, rule: Rule, widths: &[usize], dim: Style) -> StyledLine {
    let (start, mid, end) = match rule {
        Rule::Top => (g.start_top, g.mid_top, g.end_top),
        Rule::Mid => (g.start_mid, g.mid_mid, g.end_mid),
        Rule::Bottom => (g.start_bot, g.mid_bot, g.end_bot),
    };
    let mut s = String::new();
    s.push(start);
    for (i, w) in widths.iter().enumerate() {
        // " content " is the cell's footprint between borders.
        for _ in 0..w + 2 {
            s.push(g.horiz);
        }
        s.push(if i + 1 == widths.len() { end } else { mid });
    }
    vec![Span::new(s, dim)]
}

/// Per-column floors for shrinking: the longest unbreakable word, capped
/// so no column can starve the others, but never below the column's
/// widest single character — a narrower column would emit that character
/// on a line of its own and the grid would go ragged. Words over the cap
/// hard-split.
fn floors(
    header_lines: &[Vec<StyledLine>],
    body_lines: &[Vec<Vec<StyledLine>>],
    ncols: usize,
    budget: usize,
) -> Vec<usize> {
    let cap = (budget / ncols).max(1);
    let chars = char_floors(header_lines, body_lines, ncols);
    (0..ncols)
        .map(|col| {
            let mut longest = 1;
            let segs = header_lines[col]
                .iter()
                .chain(body_lines.iter().flat_map(|r| r[col].iter()));
            for seg in segs {
                let text: String = seg.iter().map(|s| s.text.as_str()).collect();
                for word in text.split_whitespace() {
                    longest = longest.max(str_width(word));
                }
            }
            longest.min(cap).max(chars[col])
        })
        .collect()
}

/// The widest single character per column (minimum 1): a column narrower
/// than that would emit the character alone on a line wider than the
/// column and the grid would go ragged (review finding 4).
fn char_floors(
    header_lines: &[Vec<StyledLine>],
    body_lines: &[Vec<Vec<StyledLine>>],
    ncols: usize,
) -> Vec<usize> {
    (0..ncols)
        .map(|col| {
            let mut widest_char = 1;
            let segs = header_lines[col]
                .iter()
                .chain(body_lines.iter().flat_map(|r| r[col].iter()));
            for seg in segs {
                let text: String = seg.iter().map(|s| s.text.as_str()).collect();
                for c in text.chars() {
                    widest_char = widest_char.max(c.width().unwrap_or(1));
                }
            }
            widest_char
        })
        .collect()
}

/// Reduce the widest columns proportionally to their excess over the
/// floor until the total fits `budget`. Never goes below a floor.
fn shrink(widths: &mut [usize], floors: &[usize], budget: usize) {
    loop {
        let total: usize = widths.iter().sum();
        if total <= budget {
            return;
        }
        let deficit = total - budget;
        let excess: Vec<usize> = widths
            .iter()
            .zip(floors)
            .map(|(w, f)| w.saturating_sub(*f))
            .collect();
        let total_excess: usize = excess.iter().sum();
        if total_excess == 0 {
            return; // all at floor; cannot shrink further
        }
        let mut progress = false;
        for (i, w) in widths.iter_mut().enumerate() {
            let share = deficit.saturating_mul(excess[i]) / total_excess;
            // Saturating: the caller's invariant is widths[i] >=
            // floors[i], but an unenforced invariant should degrade,
            // not panic on underflow (review finding 10).
            let cut = share.min(w.saturating_sub(floors[i]));
            if cut > 0 {
                *w -= cut;
                progress = true;
            }
        }
        if !progress {
            // Integer rounding stalled: shave the widest column above floor.
            let widest = widths
                .iter()
                .zip(floors)
                .enumerate()
                .filter(|(_, (w, f))| *w > *f)
                .max_by_key(|(_, (w, _))| *w)
                .map(|(i, _)| i);
            match widest {
                Some(i) => widths[i] -= 1,
                None => return,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shrink_reduces_widest_first_and_respects_floors() {
        let mut widths = vec![20, 5, 5];
        let floors = vec![3, 3, 3];
        shrink(&mut widths, &floors, 18); // total 30 -> 18, deficit 12
        assert!(widths.iter().sum::<usize>() <= 18);
        assert!(widths.iter().zip(&floors).all(|(w, f)| w >= f));
        // The wide column absorbs most of the cut.
        assert!(widths[0] > widths[1]);
    }

    #[test]
    fn shrink_terminates_at_floors() {
        let mut widths = vec![4, 4];
        let floors = vec![3, 3];
        shrink(&mut widths, &floors, 1); // impossible: stays at floors
        assert_eq!(widths, [3, 3]);
    }

    #[test]
    fn shrink_tolerates_a_column_below_its_floor() {
        // The cut computation subtracts floors from widths, assuming
        // widths[i] >= floors[i]. The invariant holds on every render
        // path, but an unenforced invariant whose breach panics on
        // underflow (debug) or wraps (release) is one refactor away —
        // review finding 10. With saturating subtraction, a
        // contract-breaking input degrades instead: the column below
        // its floor gets no cut and shrink still terminates.
        let mut widths = vec![5, 2];
        let floors = vec![3, 3];
        shrink(&mut widths, &floors, 6); // total 7, deficit 1
        assert_eq!(widths, [4, 2]);
        assert!(widths.iter().sum::<usize>() <= 7);
    }

    #[test]
    fn floors_never_drop_below_widest_char() {
        // A lone wide character floors its column at 2 even when the
        // budget cap is 1: a width-1 column would emit it ragged.
        let header = vec![vec![vec![Span::plain("日")]]]; // one cell, one line
        let body: Vec<Vec<Vec<StyledLine>>> = vec![];
        let fl = floors(&header, &body, 1, 1); // cap = 1
        assert_eq!(fl, [2]);
        let header = vec![vec![vec![Span::plain("name")]]];
        let fl = floors(&header, &body, 1, 4);
        assert_eq!(fl, [4]); // longest word "name", cap 4
        let fl = floors(&header, &body, 1, 2); // cap 2: word capped
        assert_eq!(fl, [2]);
    }

    #[test]
    fn align_pads_to_width() {
        let line = vec![Span::plain("ab")];
        assert_eq!(
            spans_width(&align_spans(line.clone(), 6, Align::Left, false)),
            6
        );
        assert_eq!(
            spans_width(&align_spans(line.clone(), 6, Align::Right, false)),
            6
        );
        assert_eq!(spans_width(&align_spans(line, 6, Align::Center, false)), 6);
        // Center splits: extra column goes right.
        let centered = align_spans(vec![Span::plain("ab")], 5, Align::Center, false);
        assert_eq!(centered[0].text, " ");
        // trim_trailing drops the right-edge pad, never content.
        let trimmed = align_spans(vec![Span::plain("ab")], 5, Align::Left, true);
        assert_eq!(spans_width(&trimmed), 2);
        let trimmed = align_spans(vec![Span::plain("ab")], 5, Align::Center, true);
        assert_eq!(spans_width(&trimmed), 3); // left pad kept
    }

    #[test]
    fn border_lines_match_cell_footprints() {
        let g = Glyphs::for_border(BorderStyle::Utf8).unwrap();
        let dim = Style::PLAIN;
        let line = border_line(&g, Rule::Top, &[3, 5], dim);
        // "|---+" shape: 1 + (3+2) + 1 + (5+2) + 1 = 15 columns
        assert_eq!(spans_width(&line), 15);
        assert_eq!(line[0].text.chars().next(), Some('┌'));
    }
}
