//! Per-block renderers (DESIGN.md section 5). Every renderer appends
//! styled lines; wrapping and indenting happen here, never in the parser.

use crate::ansi::{Fg, Span, Style};
use crate::args::{BorderStyle, LinksMode};
use crate::md::{Block, Document, Inline, ListItem, TaskState};
use crate::width::{StyledLine, spans_width, wrap_spans};

use super::Opts;
use super::table;

/// Bullet glyphs by nesting depth; wraps around for deeper lists.
const BULLETS: [char; 3] = ['•', '◦', '▪'];

/// Where the current block is being rendered: output options, the column
/// it starts at, and list nesting depth (for bullet glyphs).
struct Ctx<'a> {
    opts: &'a Opts,
    indent: usize,
    depth: usize,
}

impl<'a> Ctx<'a> {
    /// Columns available for content at this position.
    fn avail(&self) -> usize {
        self.opts.width.saturating_sub(self.indent).max(1)
    }

    fn under(&self, indent: usize, depth: usize) -> Ctx<'a> {
        Ctx {
            opts: self.opts,
            indent,
            depth,
        }
    }
}

pub fn render_document(doc: &Document, opts: &Opts) -> Vec<StyledLine> {
    let mut out: Vec<StyledLine> = Vec::new();
    let ctx = Ctx {
        opts,
        indent: 0,
        depth: 0,
    };
    render_blocks(&doc.blocks, &ctx, true, &mut out);
    out
}

/// Render `blocks`; with `spaced`, a blank line goes between them. List
/// items render tight unless their source had blank lines inside.
fn render_blocks(blocks: &[Block], ctx: &Ctx, spaced: bool, out: &mut Vec<StyledLine>) {
    for (i, block) in blocks.iter().enumerate() {
        if spaced && i > 0 {
            out.push(Vec::new());
        }
        render_block(block, ctx, out);
    }
}

fn render_block(block: &Block, ctx: &Ctx, out: &mut Vec<StyledLine>) {
    match block {
        Block::Heading { level, inline } => render_heading(*level, inline, ctx, out),
        Block::Paragraph { inline } => render_paragraph(inline, ctx, out),
        Block::CodeFence { lang, code } => render_code_fence(lang.as_deref(), code, ctx, out),
        Block::HtmlBlock { text } => render_html_block(text, ctx, out),
        Block::ThematicBreak => render_thematic_break(ctx, out),
        Block::Quote { blocks } => render_quote(blocks, ctx, out),
        Block::List {
            items,
            ordered,
            start,
            loose,
        } => render_list(items, *ordered, *start, *loose, ctx, out),
        Block::Table {
            header,
            align,
            rows,
        } => table::render_table(header, align, rows, ctx.opts, ctx.indent, out),
    }
}

fn render_heading(level: u8, inline: &[Inline], ctx: &Ctx, out: &mut Vec<StyledLine>) {
    let base = heading_style(level);
    let mut lines: Vec<StyledLine> = Vec::new();
    for seg in render_inline(inline, ctx.opts, base) {
        lines.extend(wrap_spans(&seg, ctx.avail()));
    }
    if level <= 2 {
        // Rule under the heading, as wide as the longest wrapped line.
        let w = lines
            .iter()
            .map(|l| spans_width(l))
            .max()
            .unwrap_or(0)
            .min(ctx.avail());
        let ch = if level == 1 { '━' } else { '─' };
        lines.push(vec![Span::new(ch.to_string().repeat(w), base)]);
    }
    push_lines(lines, ctx.indent, out);
}

fn render_paragraph(inline: &[Inline], ctx: &Ctx, out: &mut Vec<StyledLine>) {
    let mut lines: Vec<StyledLine> = Vec::new();
    for seg in render_inline(inline, ctx.opts, Style::PLAIN) {
        lines.extend(wrap_spans(&seg, ctx.avail()));
    }
    push_lines(lines, ctx.indent, out);
}

fn render_code_fence(lang: Option<&str>, code: &str, ctx: &Ctx, out: &mut Vec<StyledLine>) {
    let dim = dim_style();
    // The source fence character is normalized to backticks; the info
    // string survives as the language hint.
    //
    // Width exception (DESIGN.md section 5): fence lines are verbatim —
    // wrapping or truncating code would corrupt or lose content — so a
    // long line may exceed the configured width. Never cut them.
    let open = match lang {
        Some(l) => format!("```{l}"),
        None => "```".to_string(),
    };
    let mut lines: Vec<StyledLine> = vec![vec![Span::new(open, dim)]];
    for line in code.lines() {
        lines.push(vec![Span::plain(line)]);
    }
    lines.push(vec![Span::new("```".to_string(), dim)]);
    push_lines(lines, ctx.indent, out);
}

fn render_html_block(text: &str, ctx: &Ctx, out: &mut Vec<StyledLine>) {
    // Width exception (DESIGN.md section 5): raw HTML lines pass through
    // verbatim and may exceed the configured width; cutting them would
    // corrupt or lose content.
    let dim = dim_style();
    let lines: Vec<StyledLine> = text.lines().map(|l| vec![Span::new(l, dim)]).collect();
    push_lines(lines, ctx.indent, out);
}

fn render_thematic_break(ctx: &Ctx, out: &mut Vec<StyledLine>) {
    let ch = if ctx.opts.border == BorderStyle::Ascii {
        '-'
    } else {
        '─'
    };
    // Half the *available* width, not half the terminal width: the rule
    // sits at the current indent, and indent + width/2 would exceed the
    // width inside deeply nested containers (review finding 7).
    let w = ctx.avail();
    let n = (w / 2).clamp(1, w);
    push_lines(
        vec![vec![Span::new(ch.to_string().repeat(n), dim_style())]],
        ctx.indent,
        out,
    );
}

fn render_quote(blocks: &[Block], ctx: &Ctx, out: &mut Vec<StyledLine>) {
    // The gutter `▏ ` takes 2 columns, so inner content wraps as if the
    // terminal were narrower by the indent plus the gutter; prefixed
    // lines then stay inside the width contract (review finding 4).
    let inner_width = ctx.opts.width.saturating_sub(ctx.indent + 2).max(1);
    let inner_opts = Opts {
        width: inner_width,
        ..*ctx.opts
    };
    let mut inner: Vec<StyledLine> = Vec::new();
    render_blocks(
        blocks,
        &Ctx {
            opts: &inner_opts,
            indent: 0,
            depth: ctx.depth,
        },
        true,
        &mut inner,
    );
    let gutter = dim_style();
    // The gutter is decoration: when the width cannot hold it beside a
    // content column, drop it rather than exceed the width (review
    // finding 8). A list marker cannot be dropped the same way — it
    // carries numbering and task state — so lists keep the documented
    // prefix exception (DESIGN.md section 5).
    let gutter_fits = ctx.opts.width >= ctx.indent + 3;
    for line in inner {
        if line.is_empty() {
            // A blank line inside a quote stays blank; a gutter there
            // would only add trailing space.
            out.push(Vec::new());
            continue;
        }
        let mut l: StyledLine = Vec::with_capacity(line.len() + 2);
        if ctx.indent > 0 {
            l.push(Span::plain(" ".repeat(ctx.indent)));
        }
        if gutter_fits {
            l.push(Span::new("▏ ", gutter));
        }
        for mut span in line {
            span.style.dim = true;
            l.push(span);
        }
        out.push(l);
    }
}

fn render_list(
    items: &[ListItem],
    ordered: bool,
    start: u32,
    loose: bool,
    ctx: &Ctx,
    out: &mut Vec<StyledLine>,
) {
    // Markers are computed up front so every item's content aligns at
    // the widest marker in the list ("1." beside "10.").
    let markers: Vec<String> = items
        .iter()
        .enumerate()
        .map(|(i, item)| list_marker_text(item, ordered, start, i, ctx.opts.border, ctx.depth))
        .collect();
    let mw = markers.iter().map(|m| str_width(m)).max().unwrap_or(0);

    for (i, (item, marker)) in items.iter().zip(&markers).enumerate() {
        // Pad the marker so all content columns line up.
        let marker = format!(
            "{marker}{}",
            " ".repeat(mw.saturating_sub(str_width(marker)))
        );
        let item_ctx = ctx.under(ctx.indent + mw, ctx.depth + 1);
        let mut item_lines: Vec<StyledLine> = Vec::new();
        render_blocks(&item.blocks, &item_ctx, item.spaced, &mut item_lines);
        if item_lines.is_empty() {
            item_lines.push(Vec::new()); // an empty item still shows its marker
        }
        for (j, mut line) in item_lines.into_iter().enumerate() {
            if j == 0 {
                // The marker takes the indent's place on the first line:
                // the content's leading `ctx.indent + mw` columns of
                // indent are replaced by indent+marker, the same width,
                // so nothing downstream shifts. Continuation lines
                // already carry the full indent and pass through. For
                // plain content that span is all indent and disappears;
                // when the item's first block is itself a list, its
                // marker follows the indent inside the same span —
                // replacing only the indent prefix keeps the inner
                // marker instead of compounding it (review finding 5).
                let pad = " ".repeat(ctx.indent + mw);
                let mut l: StyledLine = Vec::with_capacity(line.len() + 1);
                l.push(Span::plain(format!("{}{marker}", " ".repeat(ctx.indent))));
                let matched = matches!(
                    line.first(),
                    Some(s) if s.style.is_plain() && s.text.starts_with(&pad)
                );
                if matched && let Some(s) = line.first_mut() {
                    s.text = s.text[pad.len()..].to_string();
                }
                if matches!(line.first(), Some(s) if s.text.is_empty()) {
                    line.remove(0);
                }
                l.extend(line);
                out.push(l);
            } else {
                out.push(line);
            }
        }
        if loose && i + 1 < items.len() {
            out.push(Vec::new());
        }
    }
}

fn list_marker_text(
    item: &ListItem,
    ordered: bool,
    start: u32,
    index: usize,
    border: BorderStyle,
    depth: usize,
) -> String {
    if let Some(task) = &item.tasks {
        return match (border, task) {
            (BorderStyle::Ascii, TaskState::Open) => "[ ] ".to_string(),
            (BorderStyle::Ascii, TaskState::Done) => "[x] ".to_string(),
            (_, TaskState::Open) => "☐ ".to_string(),
            (_, TaskState::Done) => "☑ ".to_string(),
        };
    }
    if ordered {
        // Saturating: the sum is unreachable from real input (a single
        // list would need over four billion items), but the hazard costs
        // nothing to remove (review finding 12).
        format!("{}. ", start.saturating_add(index as u32))
    } else {
        format!("{} ", BULLETS[depth % BULLETS.len()])
    }
}

/// Render inline content into lines, split at hard breaks. Lines are
/// *unwrapped*; the caller wraps to its available width.
pub(super) fn render_inline(inlines: &[Inline], opts: &Opts, base: Style) -> Vec<StyledLine> {
    let mut lines: Vec<StyledLine> = vec![Vec::new()];
    push_inlines(&mut lines, inlines, opts, base);
    lines
}

fn push_inlines(out: &mut Vec<StyledLine>, inlines: &[Inline], opts: &Opts, base: Style) {
    for inline in inlines {
        match inline {
            Inline::Text { text } => {
                if !text.is_empty() {
                    current(out).push(Span::new(text.clone(), base));
                }
            }
            Inline::SoftBreak => current(out).push(Span::plain(" ")),
            Inline::HardBreak => out.push(Vec::new()),
            Inline::Strong { inline } => push_inlines(out, inline, opts, base.over(bold_style())),
            Inline::Emphasis { inline } => {
                push_inlines(out, inline, opts, base.over(italic_style()))
            }
            Inline::Strike { inline } => {
                if opts.color {
                    push_inlines(out, inline, opts, base.over(strike_style()));
                } else {
                    // Plain mode cannot express a strike; reproduce the
                    // source markup so the signal is not lost.
                    current(out).push(Span::new("~~", base));
                    push_inlines(out, inline, opts, base);
                    current(out).push(Span::new("~~", base));
                }
            }
            Inline::CodeSpan { text } => {
                if opts.color {
                    current(out).push(Span::new(text.clone(), base.over(code_style())));
                } else {
                    // Plain mode keeps the backticks: the styling is gone,
                    // the markup is the only signal left.
                    current(out).push(Span::new(format!("`{text}`"), base));
                }
            }
            Inline::Link { inline, url, .. } => {
                push_inlines(out, inline, opts, base.over(link_style()));
                if opts.links == LinksMode::Raw {
                    current(out).push(Span::new(format!(" ({url})"), base.over(dim_style())));
                }
            }
            Inline::Image { alt } => current(out).push(Span::plain(alt.clone())),
            Inline::AutoLink { url } => {
                current(out).push(Span::new(url.clone(), base.over(link_style())));
            }
        }
    }
}

/// The line currently being built. `out` always holds at least one line:
/// it starts with one and HardBreak only pushes, never removes.
fn current(out: &mut [StyledLine]) -> &mut StyledLine {
    out.last_mut()
        .expect("inline output always has a current line")
}

pub(super) fn push_lines(lines: Vec<StyledLine>, indent: usize, out: &mut Vec<StyledLine>) {
    for line in lines {
        let mut l: StyledLine = Vec::with_capacity(line.len() + 1);
        if indent > 0 {
            l.push(Span::plain(" ".repeat(indent)));
        }
        l.extend(line);
        out.push(l);
    }
}

fn heading_style(level: u8) -> Style {
    match level {
        1 | 2 => Style {
            bold: true,
            fg: Some(Fg::Yellow),
            ..Style::PLAIN
        },
        3 => Style {
            bold: true,
            underline: true,
            ..Style::PLAIN
        },
        4 => Style {
            bold: true,
            dim: true,
            ..Style::PLAIN
        },
        5 => Style {
            dim: true,
            ..Style::PLAIN
        },
        _ => Style {
            dim: true,
            italic: true,
            ..Style::PLAIN
        },
    }
}

fn str_width(s: &str) -> usize {
    crate::width::str_width(s)
}

fn bold_style() -> Style {
    Style {
        bold: true,
        ..Style::PLAIN
    }
}

fn italic_style() -> Style {
    Style {
        italic: true,
        ..Style::PLAIN
    }
}

fn strike_style() -> Style {
    Style {
        strike: true,
        ..Style::PLAIN
    }
}

fn dim_style() -> Style {
    Style {
        dim: true,
        ..Style::PLAIN
    }
}

fn code_style() -> Style {
    Style {
        fg: Some(Fg::Cyan),
        ..Style::PLAIN
    }
}

fn link_style() -> Style {
    Style {
        fg: Some(Fg::Magenta),
        underline: true,
        ..Style::PLAIN
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_marker_saturates_instead_of_overflowing() {
        // `start + index as u32` overflows for a start near u32::MAX —
        // debug panic, release wrap. Unreachable from real input (a
        // single list would need over four billion items), but
        // saturating_add costs nothing and removes the hazard (review
        // finding 12).
        let item = ListItem {
            tasks: None,
            blocks: vec![],
            spaced: false,
        };
        let marker = list_marker_text(&item, true, u32::MAX, 1, BorderStyle::Utf8, 0);
        assert_eq!(marker, format!("{}. ", u32::MAX));
    }
}
