//! Display-width measurement and styled-line wrapping. Every width
//! decision in the renderer goes through here (DESIGN.md sections 5, 7);
//! nothing measures with `char` counts or byte lengths.

use unicode_width::UnicodeWidthChar;

use crate::ansi::{Span, Style};

/// Display width of `s`: East Asian wide characters count 2, combining
/// marks and control characters count 0.
pub fn str_width(s: &str) -> usize {
    s.chars().map(|c| c.width().unwrap_or(0)).sum()
}

/// Display width of a styled line.
pub fn spans_width(spans: &[Span]) -> usize {
    spans.iter().map(|s| str_width(&s.text)).sum()
}

/// A styled line: runs of text sharing a style, in order.
pub type StyledLine = Vec<Span>;

/// Greedy wrap of styled spans into lines no wider than `width`.
///
/// Breaks at spaces first, then after hyphens inside words, and finally
/// hard-splits words that are longer than `width` on their own. A space
/// at a break point is dropped, so no line carries trailing whitespace.
/// Styles survive the split: a wrapped word keeps its styling per span.
pub fn wrap_spans(spans: &[Span], width: usize) -> Vec<StyledLine> {
    let width = width.max(1);
    let mut lines: Vec<StyledLine> = Vec::new();
    let mut cur: StyledLine = Vec::new();
    let mut cur_w = 0usize;
    // A space seen since the last word. It is only emitted before a word
    // that actually stays on the current line, which is what keeps break
    // points free of trailing whitespace.
    let mut space: Option<Style> = None;

    for token in tokenize(spans) {
        match token {
            Token::Space { style: st } => space = Some(st),
            Token::Word { text, style } => {
                let tw = str_width(text);
                // The fit check must count the pending space: without it
                // "abcd e" at width 5 emits "abcd e" (6 columns).
                let pending = if space.is_some() { 1 } else { 0 };
                if cur_w + pending + tw > width && !cur.is_empty() {
                    lines.push(std::mem::take(&mut cur));
                    cur_w = 0;
                    space = None; // the break eats the pending space
                }
                if let Some(st) = space.take()
                    && !cur.is_empty()
                {
                    cur.push(Span::new(" ", st));
                    cur_w += 1;
                }
                if tw <= width {
                    cur.push(Span::new(text, style));
                    cur_w += tw;
                } else {
                    // Word too long even for a fresh line: hard-split it.
                    let mut rest = text;
                    loop {
                        let avail = if cur_w >= width {
                            lines.push(std::mem::take(&mut cur));
                            cur_w = 0;
                            width
                        } else {
                            width - cur_w
                        };
                        let (chunk, remainder) = split_at_width(rest, avail);
                        if chunk.is_empty() {
                            // A character wider than the space left:
                            // nothing fits. Break to a fresh line and
                            // emit the character alone. A column cannot
                            // do better than its widest character; table
                            // layout keeps grids rectangular by flooring
                            // columns at that width (render/table.rs).
                            if !cur.is_empty() {
                                lines.push(std::mem::take(&mut cur));
                                cur_w = 0;
                                space = None;
                            }
                            let Some(first) = rest.chars().next() else {
                                break; // defensive: rest is never empty here
                            };
                            let end = first.len_utf8();
                            cur.push(Span::new(rest[..end].to_string(), style));
                            cur_w = str_width(&rest[..end]);
                            rest = &rest[end..];
                            if rest.is_empty() {
                                break;
                            }
                            continue;
                        }
                        cur.push(Span::new(chunk, style));
                        cur_w += str_width(chunk);
                        if remainder.is_empty() {
                            break;
                        }
                        rest = remainder;
                    }
                }
            }
        }
    }
    if !cur.is_empty() || lines.is_empty() {
        lines.push(cur);
    }
    // Tokenizing splits styled runs into words; merge adjacent spans of
    // equal style so emitted output (and golden diffs) stay compact.
    lines.into_iter().map(merge_spans).collect()
}

/// Merge adjacent spans whose styles are equal.
pub fn merge_spans(line: StyledLine) -> StyledLine {
    let mut out: StyledLine = Vec::with_capacity(line.len());
    for span in line {
        match out.last_mut() {
            Some(last) if last.style == span.style => last.text.push_str(&span.text),
            _ => out.push(span),
        }
    }
    out
}

enum Token<'a> {
    Word { text: &'a str, style: Style },
    Space { style: Style },
}

/// Split spans into word and space runs. Words are additionally split
/// after every hyphen (keeping the hyphen on the left) so long
/// hyphenated words can break there before being hard-split.
fn tokenize(spans: &[Span]) -> Vec<Token<'_>> {
    let mut tokens = Vec::new();
    for span in spans {
        // Track where the current run starts; `run_start..i` is the run
        // whenever the run's kind changes at character `i`.
        let mut run_start = 0usize;
        let mut run_is_space = false;
        for (i, c) in span.text.char_indices() {
            let is_space = c == ' ';
            if i == 0 {
                run_is_space = is_space;
            } else if is_space != run_is_space {
                push_run(
                    &mut tokens,
                    &span.text[run_start..i],
                    span.style,
                    run_is_space,
                );
                run_start = i;
                run_is_space = is_space;
            }
        }
        if run_start < span.text.len() {
            push_run(
                &mut tokens,
                &span.text[run_start..],
                span.style,
                run_is_space,
            );
        }
    }
    tokens
}

fn push_run<'a>(tokens: &mut Vec<Token<'a>>, run: &'a str, style: Style, is_space: bool) {
    if is_space {
        tokens.push(Token::Space { style });
        return;
    }
    let mut start = 0;
    for (i, c) in run.char_indices() {
        if c == '-' {
            tokens.push(Token::Word {
                text: &run[start..=i],
                style,
            });
            start = i + c.len_utf8();
        }
    }
    if start < run.len() {
        tokens.push(Token::Word {
            text: &run[start..],
            style,
        });
    }
}

/// Split `s` into a prefix of at most `avail` display columns and the
/// remainder, at a character boundary.
fn split_at_width(s: &str, avail: usize) -> (&str, &str) {
    let mut w = 0;
    for (idx, c) in s.char_indices() {
        let cw = c.width().unwrap_or(0);
        if w + cw > avail {
            return (&s[..idx], &s[idx..]);
        }
        w += cw;
        if w == avail {
            let end = idx + c.len_utf8();
            return (&s[..end], &s[end..]);
        }
    }
    (s, "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widths_use_unicode_not_bytes_or_chars() {
        assert_eq!(str_width("abc"), 3);
        assert_eq!(str_width("日本語"), 6); // 3 chars, 6 columns
        assert_eq!(str_width("e\u{301}"), 1); // combining mark: 0 columns
        assert_eq!(str_width("\u{1f980}"), 2); // crab emoji: 2 columns
    }

    #[test]
    fn wrap_breaks_at_spaces_and_drops_them() {
        let spans = [Span::plain("hello world foo")];
        let lines = wrap_spans(&spans, 11);
        let texts: Vec<String> = lines
            .iter()
            .map(|l| l.iter().map(|s| s.text.as_str()).collect())
            .collect();
        assert_eq!(texts, ["hello world", "foo"]);
        // No trailing space on the first line.
        assert!(!texts[0].ends_with(' '));
    }

    #[test]
    fn wrap_hard_splits_overlong_words() {
        let spans = [Span::plain("aaaaaaaaaa")];
        let lines = wrap_spans(&spans, 4);
        assert_eq!(lines.len(), 3);
        assert!(lines.iter().all(|l| spans_width(l) <= 4));
    }

    #[test]
    fn wrap_breaks_after_hyphens_first() {
        let spans = [Span::plain("aaa-bbb ccc")];
        let lines = wrap_spans(&spans, 7);
        let texts: Vec<String> = lines
            .iter()
            .map(|l| l.iter().map(|s| s.text.as_str()).collect())
            .collect();
        assert_eq!(texts, ["aaa-bbb", "ccc"]);
    }

    #[test]
    fn wrap_keeps_styles_across_the_split() {
        let spans = [
            Span::plain("bold "),
            Span::new(
                "word",
                Style {
                    bold: true,
                    ..Style::PLAIN
                },
            ),
        ];
        let lines = wrap_spans(&spans, 4);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1][0].text, "word");
        assert!(lines[1][0].style.bold);
    }

    #[test]
    fn wrap_of_empty_input_is_one_empty_line() {
        assert_eq!(wrap_spans(&[], 10), vec![StyledLine::new()]);
    }

    #[test]
    fn wrap_merges_adjacent_same_style_spans() {
        let spans = [Span::new(
            "bold text",
            Style {
                bold: true,
                ..Style::PLAIN
            },
        )];
        let lines = wrap_spans(&spans, 20);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].len(), 1); // one run, not two words
        assert_eq!(lines[0][0].text, "bold text");
    }

    #[test]
    fn wrap_counts_the_pending_space_in_the_fit_check() {
        // Regression: "abcd e" at width 5 used to emit "abcd e" (6 wide)
        // because the fit check ignored the space before the word.
        let spans = [Span::plain("abcd e")];
        let lines = wrap_spans(&spans, 5);
        let texts: Vec<String> = lines
            .iter()
            .map(|l| l.iter().map(|s| s.text.as_str()).collect())
            .collect();
        assert_eq!(texts, ["abcd", "e"]);
        assert!(lines.iter().all(|l| spans_width(l) <= 5));
        // A word that fits with its space stays on the line.
        let spans = [Span::plain("ab cd")];
        let lines = wrap_spans(&spans, 5);
        assert_eq!(lines.len(), 1);
        assert_eq!(spans_width(&lines[0]), 5);
    }

    #[test]
    fn wrap_terminates_on_wide_chars_in_narrow_columns() {
        // A width-2 character cannot fit a width-1 column: it goes on
        // a line alone. This must terminate, not spin (regression).
        let spans = [Span::plain("田中")];
        let lines = wrap_spans(&spans, 1);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0][0].text, "田");
        assert_eq!(lines[1][0].text, "中");
        // Mixed content: ASCII chars stay on their own lines, the wide
        // char alone; nothing spins and nothing is dropped.
        let spans = [Span::plain("a田b")];
        let lines = wrap_spans(&spans, 1);
        let texts: Vec<String> = lines
            .iter()
            .map(|l| l.iter().map(|s| s.text.as_str()).collect())
            .collect();
        assert_eq!(texts, ["a", "田", "b"]);
    }

    #[test]
    fn split_at_width_respects_character_boundaries() {
        assert_eq!(split_at_width("日本語", 3), ("日", "本語"));
        assert_eq!(split_at_width("ab", 5), ("ab", ""));
    }
}
