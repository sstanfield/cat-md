//! Block-level Markdown parser: a line-oriented state machine over the
//! pragmatic subset in DESIGN.md section 6.
//!
//! Deliberate simplifications, all degrading to plain text and never to
//! lost content:
//! - no lazy blockquote continuation (a quote ends at the first line
//!   without `>`);
//! - no indented (four-space) code blocks;
//! - list siblings must match indent, marker kind and delimiter;
//! - table bodies end at a blank line or another block start;
//! - paragraph continuation lines are left-trimmed.
//!
//! Tabs are expanded to spaces before parsing so every later width
//! calculation sees plain columns.
//!
//! Nesting is capped (see `MAX_NESTING`): beyond the cap, quote and list
//! item content degrades to literal paragraph text instead of recursing,
//! so hostile deeply-nested input cannot overflow the stack.

use unicode_width::UnicodeWidthChar;

use crate::md::inline::parse_inlines;
use crate::md::tables;
use crate::md::{Block, Cell, Document, ListItem, TaskState};

/// Maximum container nesting depth. Each quote or list level adds a
/// parser (and later renderer) frame; the cap keeps recursion far below
/// any thread stack while staying far above real documents. Beyond it,
/// content degrades to literal text — never lost, never a crash.
const MAX_NESTING: usize = 128;

/// Parse Markdown text into blocks.
pub fn parse(text: &str) -> Document {
    // Classic-Mac line endings: `str::lines` splits on `\n` only, so a
    // CR-only file would parse as one giant paragraph. Normalize CR and
    // CRLF to LF first; the copy is only paid when a CR is present
    // (review finding 13).
    let normalized;
    let text = if text.contains('\r') {
        normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        &normalized
    } else {
        text
    };
    let lines: Vec<String> = text.lines().map(expand_tabs).collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let mut parser = Parser {
        lines: &refs,
        idx: 0,
        depth: 0,
    };
    Document {
        blocks: parser.parse_blocks(),
    }
}

struct Parser<'a> {
    lines: &'a [&'a str],
    idx: usize,
    /// Container nesting depth; `parse_quote` and `parse_item` refuse to
    /// recurse past `MAX_NESTING`.
    depth: usize,
}

/// What kind of list marker starts a line, and where item content begins.
struct Marker {
    indent: usize,
    ordered: bool,
    /// The bullet (`-`, `*`, `+`) or the ordered delimiter (`.` / `)`).
    /// Siblings must share it: `- a` then `* b` is two lists in GFM.
    delimiter: char,
    /// First item's number (ordered lists only).
    number: u32,
    /// Column where the item's content starts.
    content_indent: usize,
}

impl Marker {
    fn same_kind(&self, other: &Marker) -> bool {
        self.indent == other.indent
            && self.ordered == other.ordered
            && self.delimiter == other.delimiter
    }
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&'a str> {
        self.lines.get(self.idx).copied()
    }

    fn bump(&mut self) {
        self.idx += 1;
    }

    fn parse_blocks(&mut self) -> Vec<Block> {
        let mut blocks = Vec::new();
        while self.peek().is_some() {
            if self.peek().is_some_and(|l| l.trim().is_empty()) {
                self.bump();
                continue;
            }
            if let Some(block) = self.parse_block() {
                blocks.push(block);
            }
        }
        blocks
    }

    fn peek_next(&self) -> Option<&'a str> {
        self.lines.get(self.idx + 1).copied()
    }

    /// Parse one block at the cursor. Every path consumes at least one
    /// line, so `parse_blocks` cannot spin.
    fn parse_block(&mut self) -> Option<Block> {
        let line = self.peek()?;
        if atx_parts(line).is_some() {
            self.parse_atx_heading()
        } else if let Some(fence) = fence_parts(line) {
            Some(self.parse_code_fence(fence))
        } else if is_thematic_break(line) {
            self.bump();
            Some(Block::ThematicBreak)
        } else if is_blockquote(line) {
            Some(self.parse_quote())
        } else if list_marker(line).is_some() {
            self.parse_list()
        } else if is_html_block_start(line) {
            Some(self.parse_html_block())
        } else if self
            .peek_next()
            .is_some_and(|next| tables::is_delimited_header(line, next))
        {
            self.parse_table()
        } else {
            self.parse_paragraph()
        }
    }

    /// A pipe table: the header row, the delimiter row, then body rows
    /// until a blank line or another block start. Both header lines are
    /// guaranteed present (the caller checked), so this always consumes
    /// at least two lines.
    fn parse_table(&mut self) -> Option<Block> {
        let header_line = self.peek()?;
        let delim_line = self.peek_next()?;
        let align = tables::delimiter_aligns(delim_line)?;
        let header = tables::split_row(header_line)
            .into_iter()
            .map(|t| Cell {
                inline: parse_inlines(&t),
            })
            .collect::<Vec<_>>();
        let ncols = header.len();
        self.bump(); // header row
        self.bump(); // delimiter row
        let mut rows: Vec<Vec<Cell>> = Vec::new();
        while let Some(line) = self.peek() {
            if line.trim().is_empty() || self.interrupts_paragraph(line) {
                break;
            }
            let cells = tables::normalize_row(tables::split_row(line), ncols);
            rows.push(
                cells
                    .into_iter()
                    .map(|t| Cell {
                        inline: parse_inlines(&t),
                    })
                    .collect(),
            );
            self.bump();
        }
        Some(Block::Table {
            header,
            align,
            rows,
        })
    }

    fn parse_atx_heading(&mut self) -> Option<Block> {
        let (level, content) = atx_parts(self.peek()?)?;
        self.bump();
        let content = strip_closing_hashes(content);
        if content.trim().is_empty() {
            return None; // an empty heading renders as nothing
        }
        Some(Block::Heading {
            level,
            inline: parse_inlines(content.trim()),
        })
    }

    fn parse_code_fence(&mut self, (fence_char, fence_len, info): (char, usize, &str)) -> Block {
        self.bump();
        let mut code = String::new();
        let mut first = true;
        while let Some(line) = self.peek() {
            if is_closing_fence(line, fence_char, fence_len) {
                self.bump();
                break;
            }
            if !first {
                code.push('\n');
            }
            first = false;
            code.push_str(line);
            self.bump();
        }
        let lang = info.split_whitespace().next().map(str::to_string);
        Block::CodeFence { lang, code }
    }

    fn parse_quote(&mut self) -> Block {
        let mut inner_lines: Vec<String> = Vec::new();
        while let Some(line) = self.peek() {
            if !is_blockquote(line) {
                break;
            }
            inner_lines.push(strip_quote_prefix(line));
            self.bump();
        }
        let refs: Vec<&str> = inner_lines.iter().map(String::as_str).collect();
        if self.depth >= MAX_NESTING {
            // Nesting cap: stop recursing. The content (prefixes already
            // stripped) degrades to a literal paragraph.
            return Block::Paragraph {
                inline: parse_inlines(&inner_lines.join("\n")),
            };
        }
        let mut inner = Parser {
            lines: &refs,
            idx: 0,
            depth: self.depth + 1,
        };
        Block::Quote {
            blocks: inner.parse_blocks(),
        }
    }

    fn parse_html_block(&mut self) -> Block {
        let mut text = String::new();
        let mut first = true;
        while let Some(line) = self.peek() {
            if line.trim().is_empty() {
                break;
            }
            if !first {
                text.push('\n');
            }
            first = false;
            text.push_str(line);
            self.bump();
        }
        Block::HtmlBlock { text }
    }

    fn parse_list(&mut self) -> Option<Block> {
        let first = list_marker(self.peek()?)?;
        let mut items: Vec<ListItem> = Vec::new();
        let mut loose = false;

        while let Some(line) = self.peek() {
            let marker = match list_marker(line) {
                Some(m) if m.same_kind(&first) => m,
                _ => break,
            };
            let Some((item, item_had_blank)) = self.parse_item(&marker) else {
                break;
            };
            loose |= item_had_blank;
            items.push(item);

            // Blank lines after an item: they separate a loose list from
            // the next sibling; anything else ends the list.
            let save = self.idx;
            let mut blank = false;
            while let Some(l) = self.peek() {
                if l.trim().is_empty() {
                    self.bump();
                    blank = true;
                } else {
                    break;
                }
            }
            let sibling = self
                .peek()
                .and_then(list_marker)
                .is_some_and(|m| m.same_kind(&first));
            if sibling {
                loose |= blank;
            } else {
                self.idx = save;
                break;
            }
        }

        // `items` is never empty here: parse_list only runs when the
        // first line matched a list marker, and parse_item always
        // consumes that line and yields one item (review finding 14).
        Some(Block::List {
            items,
            ordered: first.ordered,
            start: first.number,
            loose,
        })
    }

    /// Parse one list item: the marker line plus every line indented to
    /// the content column. Returns the item and whether a blank line was
    /// absorbed (a loose-list signal).
    fn parse_item(&mut self, marker: &Marker) -> Option<(ListItem, bool)> {
        let content_indent = marker.content_indent;
        let mut item_lines: Vec<String> = Vec::new();
        let mut had_blank = false;

        let first = self.peek()?;
        item_lines.push(item_line_slice(first, content_indent).to_string());
        self.bump();

        while let Some(line) = self.peek() {
            if line.trim().is_empty() {
                // A blank belongs to the item only when an indented
                // continuation follows; otherwise it ends the item.
                let save = self.idx;
                while let Some(l) = self.peek() {
                    if l.trim().is_empty() {
                        self.bump();
                    } else {
                        break;
                    }
                }
                match self.peek() {
                    Some(next) if leading_spaces(next) >= content_indent => {
                        had_blank = true;
                        item_lines.push(String::new());
                    }
                    _ => {
                        self.idx = save;
                        break;
                    }
                }
            } else if leading_spaces(line) >= content_indent {
                item_lines.push(item_line_slice(line, content_indent).to_string());
                self.bump();
            } else {
                break;
            }
        }

        // Task marker on the first content line?
        let mut tasks = None;
        if let Some(first_line) = item_lines.first_mut()
            && let Some((state, rest)) = task_prefix(first_line)
        {
            tasks = Some(state);
            *first_line = rest.to_string();
        }

        let refs: Vec<&str> = item_lines.iter().map(String::as_str).collect();
        if self.depth >= MAX_NESTING {
            // Nesting cap: stop recursing. The item content degrades to a
            // literal paragraph; task markers are not detected past the cap.
            return Some((
                ListItem {
                    tasks: None,
                    blocks: vec![Block::Paragraph {
                        inline: parse_inlines(&item_lines.join("\n")),
                    }],
                    spaced: had_blank,
                },
                had_blank,
            ));
        }
        let mut inner = Parser {
            lines: &refs,
            idx: 0,
            depth: self.depth + 1,
        };
        let blocks = inner.parse_blocks();
        Some((
            ListItem {
                tasks,
                blocks,
                spaced: had_blank,
            },
            had_blank,
        ))
    }

    fn parse_paragraph(&mut self) -> Option<Block> {
        let mut text_lines: Vec<&'a str> = Vec::new();
        while let Some(line) = self.peek() {
            if line.trim().is_empty() {
                break;
            }
            if !text_lines.is_empty() {
                // A setext underline converts the paragraph into a
                // heading; for `-` it wins over a thematic break.
                if let Some(level) = setext_level(line) {
                    self.bump();
                    let text = text_lines.join("\n");
                    return Some(Block::Heading {
                        level,
                        inline: parse_inlines(&text),
                    });
                }
                if self.interrupts_paragraph(line) {
                    break;
                }
            }
            text_lines.push(line.trim_start());
            self.bump();
        }
        if text_lines.is_empty() {
            return None;
        }
        let text = text_lines.join("\n");
        Some(Block::Paragraph {
            inline: parse_inlines(&text),
        })
    }

    /// A line that ends an open paragraph (or table body) and starts a
    /// new block. A table header row followed by its delimiter joins
    /// this set: tables may interrupt paragraphs and each other.
    fn interrupts_paragraph(&self, line: &str) -> bool {
        is_thematic_break(line)
            || atx_parts(line).is_some()
            || fence_parts(line).is_some()
            || is_blockquote(line)
            || list_marker(line).is_some()
            || is_html_block_start(line)
            || self
                .peek_next()
                .is_some_and(|next| tables::is_delimited_header(line, next))
    }
}

/// `#`..`######` heading: level and content, or `None` when the line is
/// not an ATX heading.
fn atx_parts(line: &str) -> Option<(u8, &str)> {
    let indent = leading_spaces(line);
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let hashes = rest.chars().take_while(|&c| c == '#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let after = &rest[hashes..];
    if after.is_empty() {
        return Some((hashes as u8, ""));
    }
    if !after.starts_with([' ', '\t']) {
        return None; // "#foo" is text, not a heading
    }
    Some((hashes as u8, after.trim_start()))
}

/// Remove a closing `#` run, per CommonMark: it must be preceded by
/// whitespace (`## foo#` keeps its hash).
fn strip_closing_hashes(s: &str) -> &str {
    let t = s.trim_end();
    if !t.ends_with('#') {
        return t;
    }
    let stripped = t.trim_end_matches('#');
    if stripped.is_empty() || stripped.ends_with([' ', '\t']) {
        stripped.trim_end()
    } else {
        t
    }
}

/// Setext underline: `===` is level 1, `---` is level 2.
fn setext_level(line: &str) -> Option<u8> {
    let indent = leading_spaces(line);
    if indent > 3 {
        return None;
    }
    let t = line[indent..].trim();
    if t.is_empty() {
        return None;
    }
    if t.chars().all(|c| c == '=') {
        Some(1)
    } else if t.chars().all(|c| c == '-') {
        Some(2)
    } else {
        None
    }
}

/// `***`, `---`, `___` and spaced variants (`* * *`): only that character
/// and spaces, at least three of the character.
fn is_thematic_break(line: &str) -> bool {
    let indent = leading_spaces(line);
    if indent > 3 {
        return false;
    }
    let t = line[indent..].trim_end();
    let Some(c) = t.chars().next() else {
        return false;
    };
    if !matches!(c, '*' | '-' | '_') {
        return false;
    }
    t.chars().filter(|&x| x == c).count() >= 3 && t.chars().all(|x| x == c || x == ' ')
}

/// Opening fence: three or more backticks or tildes. Backtick fences
/// reject info strings containing backticks (CommonMark).
fn fence_parts(line: &str) -> Option<(char, usize, &str)> {
    let indent = leading_spaces(line);
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let c = rest.chars().next()?;
    if c != '`' && c != '~' {
        return None;
    }
    let len = rest.chars().take_while(|&x| x == c).count();
    if len < 3 {
        return None;
    }
    let info = rest[len..].trim();
    if c == '`' && info.contains('`') {
        return None;
    }
    Some((c, len, info))
}

/// Closing fence: only the fence character and trailing spaces, at least
/// as many characters as the opening.
fn is_closing_fence(line: &str, c: char, len: usize) -> bool {
    let indent = leading_spaces(line);
    if indent > 3 {
        return false;
    }
    let trimmed = line[indent..].trim_end();
    !trimmed.is_empty() && trimmed.chars().all(|x| x == c) && trimmed.chars().count() >= len
}

fn is_blockquote(line: &str) -> bool {
    leading_spaces(line) <= 3 && line[leading_spaces(line)..].starts_with('>')
}

/// Strip `>` and one optional following space.
fn strip_quote_prefix(line: &str) -> String {
    let t = &line[leading_spaces(line)..];
    let after = &t[1..];
    after.strip_prefix(' ').unwrap_or(after).to_string()
}

/// Start of a list marker line, or `None`.
fn list_marker(line: &str) -> Option<Marker> {
    let indent = leading_spaces(line);
    let rest = &line[indent..];

    // Bullet list.
    if let Some(c) = rest.chars().next()
        && matches!(c, '-' | '*' | '+')
    {
        let after = &rest[1..];
        if after.is_empty() {
            // A bare "-": an empty item.
            return Some(Marker {
                indent,
                ordered: false,
                delimiter: c,
                number: 0,
                content_indent: indent + 2,
            });
        }
        if !after.starts_with(' ') {
            return None; // "-foo" is text
        }
        let spaces = after.len() - after.trim_start_matches(' ').len();
        return Some(Marker {
            indent,
            ordered: false,
            delimiter: c,
            number: 0,
            content_indent: indent + 1 + spaces.clamp(1, 4),
        });
    }

    // Ordered list: up to nine digits, then `.` or `)`, then space.
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() || digits.len() > 9 {
        return None;
    }
    let after_digits = &rest[digits.len()..];
    let close = after_digits.chars().next()?;
    if close != '.' && close != ')' {
        return None;
    }
    let after = &after_digits[close.len_utf8()..];
    let content_indent = if after.is_empty() {
        indent + digits.len() + 2
    } else if after.starts_with(' ') {
        let spaces = after.len() - after.trim_start_matches(' ').len();
        indent + digits.len() + 1 + spaces.clamp(1, 4)
    } else {
        return None; // "1.foo" is text
    };
    // Nine ASCII digits cannot overflow u32, so the fallback is dead.
    let number = digits.parse().unwrap_or(1);
    Some(Marker {
        indent,
        ordered: true,
        delimiter: close,
        number,
        content_indent,
    })
}

/// `- [ ]` / `- [x]` prefix on an item's first content line.
fn task_prefix(line: &str) -> Option<(TaskState, &str)> {
    if let Some(rest) = line.strip_prefix("[ ] ") {
        return Some((TaskState::Open, rest));
    }
    if line == "[ ]" {
        return Some((TaskState::Open, ""));
    }
    if let Some(rest) = line.strip_prefix("[x] ") {
        return Some((TaskState::Done, rest));
    }
    if let Some(rest) = line.strip_prefix("[X] ") {
        return Some((TaskState::Done, rest));
    }
    if line.eq_ignore_ascii_case("[x]") {
        return Some((TaskState::Done, ""));
    }
    None
}

/// Slice an item line down to its content column. The caller has checked
/// `leading_spaces(line) >= content_indent`, and leading spaces are one
/// byte each, so this never cuts a character in half.
fn item_line_slice(line: &str, content_indent: usize) -> &str {
    if line.len() >= content_indent {
        &line[content_indent..]
    } else {
        ""
    }
}

/// HTML block start: a comment, declaration, processing instruction,
/// closing tag, or an open tag whose name is followed by whitespace,
/// `>`, or `/>`. `<https://…>` fails the name test and stays an
/// autolink paragraph.
fn is_html_block_start(line: &str) -> bool {
    let indent = leading_spaces(line);
    if indent > 3 {
        return false;
    }
    let t = &line[indent..];
    if t.starts_with("<!") || t.starts_with("<?") {
        return true;
    }
    if let Some(rest) = t.strip_prefix("</") {
        return starts_with_ascii_letter(rest);
    }
    if let Some(rest) = t.strip_prefix('<') {
        if !starts_with_ascii_letter(rest) {
            return false;
        }
        let name_len = rest
            .char_indices()
            .take_while(|(_, c)| c.is_ascii_alphanumeric() || *c == '-')
            .last()
            .map(|(i, c)| i + c.len_utf8())
            .unwrap_or(0);
        let after = &rest[name_len..];
        return matches!(
            after.chars().next(),
            None | Some(' ') | Some('>') | Some('/') | Some('\t')
        );
    }
    false
}

fn starts_with_ascii_letter(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
}

fn leading_spaces(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

/// Expand tabs to the next tab stop of four columns, tracking display
/// width so a tab after a wide character still lands right.
fn expand_tabs(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut col = 0usize;
    for c in line.chars() {
        if c == '\t' {
            let pad = 4 - (col % 4);
            for _ in 0..pad {
                out.push(' ');
            }
            col += pad;
        } else {
            out.push(c);
            // str_width counts a control character as 0 columns; the
            // tab-stop tracker must agree, or a tab after a control char
            // lands a column off per control char (review finding 10).
            col += UnicodeWidthChar::width(c).unwrap_or(0);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::md::Inline;

    #[test]
    fn marker_content_indents() {
        let m = list_marker("- foo").unwrap();
        assert!(!m.ordered);
        assert_eq!(m.content_indent, 2);
        let m = list_marker("-   foo").unwrap();
        assert_eq!(m.content_indent, 4); // three spaces after the marker
        let m = list_marker("10. foo").unwrap();
        assert!(m.ordered);
        assert_eq!(m.number, 10);
        assert_eq!(m.content_indent, 4);
        assert!(list_marker("-foo").is_none());
        assert!(list_marker("1.foo").is_none());
    }

    #[test]
    fn siblings_must_match_kind_and_indent() {
        let a = list_marker("- x").unwrap();
        assert!(!a.same_kind(&list_marker("* y").unwrap()));
        assert!(!a.same_kind(&list_marker("  - z").unwrap()));
        assert!(a.same_kind(&list_marker("- w").unwrap()));
    }

    #[test]
    fn atx_and_setext() {
        assert_eq!(atx_parts("### foo").unwrap().0, 3);
        assert!(atx_parts("#foo").is_none());
        assert!(atx_parts("####### x").is_none()); // seven hashes: not a heading
        assert_eq!(strip_closing_hashes("foo ##"), "foo");
        assert_eq!(strip_closing_hashes("foo#"), "foo#");
        assert_eq!(setext_level("===="), Some(1));
        assert_eq!(setext_level(" --- "), Some(2));
        assert_eq!(setext_level("- - -"), None); // that is a thematic break
    }

    #[test]
    fn thematic_breaks() {
        assert!(is_thematic_break("***"));
        assert!(is_thematic_break("* * *"));
        assert!(is_thematic_break("---"));
        assert!(is_thematic_break("___"));
        assert!(!is_thematic_break("**"));
        assert!(!is_thematic_break("-a-"));
        assert!(!is_thematic_break("- - x"));
    }

    #[test]
    fn fences() {
        assert_eq!(fence_parts("```rust").unwrap(), ('`', 3, "rust"));
        assert!(fence_parts("```a`b").is_none()); // backtick info rejected
        assert!(is_closing_fence("```", '`', 3));
        assert!(is_closing_fence("  ~~~~  ", '~', 3));
        assert!(!is_closing_fence("``` rust", '`', 3));
    }

    #[test]
    fn html_start_test() {
        assert!(is_html_block_start("<div>"));
        assert!(is_html_block_start("<div class=\"x\">"));
        assert!(is_html_block_start("</section>"));
        assert!(is_html_block_start("<!-- note"));
        assert!(is_html_block_start("<!DOCTYPE html>"));
        assert!(!is_html_block_start("<https://example.com>"));
        assert!(!is_html_block_start("3 < 4"));
    }

    #[test]
    fn tabs_expand_to_stops() {
        assert_eq!(expand_tabs("a\tb"), "a   b");
        assert_eq!(expand_tabs("\tx"), "    x");
        assert_eq!(expand_tabs("日本\tx"), "日本    x"); // width-tracked stop: col 4 -> next stop 8
    }

    #[test]
    fn tab_stops_agree_with_display_width_for_control_chars() {
        // str_width counts a control character as 0 columns; the tab-stop
        // tracker must agree, or a tab after a control char lands a
        // column off per control char (review finding 10).
        assert_eq!(expand_tabs("\u{1}x\t y"), "\u{1}x    y");
    }

    #[test]
    fn task_prefixes() {
        assert_eq!(task_prefix("[ ] todo"), Some((TaskState::Open, "todo")));
        assert_eq!(task_prefix("[X] done"), Some((TaskState::Done, "done")));
        assert_eq!(task_prefix("[x]"), Some((TaskState::Done, "")));
        assert_eq!(task_prefix("plain"), None);
    }

    #[test]
    fn cr_only_endings_split_lines() {
        // `str::lines` splits on `\n` only: a classic-Mac file with
        // CR-only endings would parse as one giant paragraph (review
        // finding 13). CRLF and lone CR must both become line breaks.
        let doc = parse("a\rb\r\nc");
        let Block::Paragraph { inline } = &doc.blocks[0] else {
            panic!("expected one paragraph, got {:?}", doc.blocks);
        };
        let softs = inline
            .iter()
            .filter(|i| matches!(i, Inline::SoftBreak))
            .count();
        assert_eq!(softs, 2, "expected two soft breaks: {inline:?}");
    }

    #[test]
    fn parse_does_not_lose_content() {
        let input = "# Title\n\nPara with **bold** and `code`.\n\n\
                     - item one\n- item two\n\n> quote\n\n```\nfn main() {}\n```\n";
        let doc = parse(input);
        let joined = all_text(&doc);
        for token in [
            "Title", "Para", "bold", "code", "item", "one", "two", "quote", "fn", "main",
        ] {
            assert!(joined.contains(token), "lost {token:?}");
        }
    }

    fn all_text(doc: &Document) -> String {
        let mut out = String::new();
        collect_block_texts(&doc.blocks, &mut out);
        out
    }

    fn collect_block_texts(blocks: &[Block], out: &mut String) {
        for block in blocks {
            match block {
                Block::Heading { inline, .. } | Block::Paragraph { inline } => {
                    collect_inline_text(inline, out)
                }
                Block::CodeFence { code, .. } => {
                    out.push_str(code);
                    out.push(' ');
                }
                Block::HtmlBlock { text } => {
                    out.push_str(text);
                    out.push(' ');
                }
                Block::Quote { blocks } => collect_block_texts(blocks, out),
                Block::List { items, .. } => {
                    for item in items {
                        collect_block_texts(&item.blocks, out);
                    }
                }
                Block::Table { header, rows, .. } => {
                    for cell in header.iter().chain(rows.iter().flatten()) {
                        collect_inline_text(&cell.inline, out);
                    }
                }
                Block::ThematicBreak => {}
            }
        }
    }

    fn collect_inline_text(inlines: &[Inline], out: &mut String) {
        for inline in inlines {
            match inline {
                Inline::Text { text } => out.push_str(text),
                Inline::SoftBreak | Inline::HardBreak => out.push(' '),
                Inline::Strong { inline }
                | Inline::Emphasis { inline }
                | Inline::Strike { inline } => collect_inline_text(inline, out),
                Inline::CodeSpan { text } => out.push_str(text),
                Inline::Link { inline, .. } => collect_inline_text(inline, out),
                Inline::Image { alt } => out.push_str(alt),
                Inline::AutoLink { url } => out.push_str(url),
            }
            out.push(' ');
        }
    }
}
