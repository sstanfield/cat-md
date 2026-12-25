//! GFM pipe-table detection and parsing (DESIGN.md section 7.1).

use crate::md::Align;

/// Is `line` a header row whose next line is a matching delimiter row?
pub fn is_delimited_header(line: &str, next: &str) -> bool {
    match delimiter_aligns(next) {
        Some(al) => split_row(line).len() == al.len(),
        None => false,
    }
}

/// Split a row into trimmed cells: unescaped edge pipes stripped,
/// `\|` unescaped, `\\` kept as one literal backslash.
///
/// Every line yields at least one cell; whether a run of such lines is
/// a table is decided by the delimiter row, not by this function.
pub fn split_row(line: &str) -> Vec<String> {
    let t = line.trim();
    // Edge pipes are delimiters only when unescaped: a row ending in
    // `\|` keeps its pipe as cell content.
    let start = usize::from(t.starts_with('|'));
    // A lone unescaped pipe ("|") puts both edges on the same
    // character: clamp so the slice stays valid and the row degrades
    // to one empty cell instead of panicking (review finding 1).
    let end = t
        .len()
        .saturating_sub(usize::from(trailing_unescaped_pipe(t)))
        .max(start);
    let t = &t[start..end];
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                // A backslash escapes the next character: `\|` is a
                // literal pipe inside the cell, `\\` a literal
                // backslash. Any other escape stays verbatim for the
                // inline parser to handle.
                match chars.next() {
                    Some('|') => cur.push('|'),
                    Some('\\') => cur.push('\\'),
                    Some(other) => {
                        cur.push('\\');
                        cur.push(other);
                    }
                    None => cur.push('\\'),
                }
            }
            '|' => {
                cells.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(c),
        }
    }
    cells.push(cur.trim().to_string());
    cells
}

/// Does the line end with a pipe that is a delimiter (an even backslash
/// run precedes it) rather than cell content?
fn trailing_unescaped_pipe(t: &str) -> bool {
    match t.strip_suffix('|') {
        None => false,
        Some(before) => {
            let backslashes = before.chars().rev().take_while(|&c| c == '\\').count();
            backslashes % 2 == 0
        }
    }
}

/// Alignment per cell of a delimiter row, or `None` when the line is not
/// one.
///
/// A delimiter row must contain a pipe. That keeps `text` followed by
/// `---` a setext heading instead of a one-column table, which is the
/// common case worth protecting.
pub fn delimiter_aligns(line: &str) -> Option<Vec<Align>> {
    let t = line.trim();
    if !t.contains('|') {
        return None;
    }
    let cells = split_row(t);
    if cells.is_empty() || !cells.iter().all(|c| is_delim_cell(c)) {
        return None;
    }
    Some(cells.iter().map(|c| cell_align(c)).collect())
}

/// Force a row to the header's cell count: pad short rows with empty
/// cells, join excess cells into the last one so the grid stays
/// rectangular without dropping content.
pub fn normalize_row(mut cells: Vec<String>, ncols: usize) -> Vec<String> {
    while cells.len() < ncols {
        cells.push(String::new());
    }
    if cells.len() > ncols {
        let excess = cells.split_off(ncols);
        if let Some(last) = cells.last_mut() {
            *last = format!("{} {}", last, excess.join(" "));
        }
    }
    cells
}

/// A delimiter cell: hyphens with optional leading/trailing colons.
fn is_delim_cell(s: &str) -> bool {
    let s = s.trim();
    let s = s.strip_prefix(':').unwrap_or(s);
    let s = s.strip_suffix(':').unwrap_or(s);
    !s.is_empty() && s.chars().all(|c| c == '-')
}

fn cell_align(s: &str) -> Align {
    let s = s.trim();
    match (s.starts_with(':'), s.ends_with(':')) {
        (true, true) => Align::Center,
        (false, true) => Align::Right,
        _ => Align::Left,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_splitting() {
        assert_eq!(split_row("| a | b |"), ["a", "b"]);
        assert_eq!(split_row("a | b"), ["a", "b"]);
        assert_eq!(split_row("|a|b|"), ["a", "b"]);
        // Escaped pipes stay inside the cell; escaped backslashes do not.
        assert_eq!(split_row(r"| a \| b |"), [r"a | b"]);
        assert_eq!(split_row(r"| a \|"), [r"a |"]); // escaped tail pipe is content
        assert_eq!(split_row(r"| a \\ | b |"), [r"a \", "b"]);
        assert_eq!(split_row("plain"), ["plain"]);
    }

    #[test]
    fn delimiter_detection() {
        assert_eq!(delimiter_aligns("|---|:--:|---:|").unwrap().len(), 3);
        assert!(matches!(
            delimiter_aligns("|---|:--:|---:|").unwrap()[1],
            Align::Center
        ));
        assert!(matches!(
            delimiter_aligns("|---|:--:|---:|").unwrap()[2],
            Align::Right
        ));
        // No pipe: not a delimiter row (protects setext headings).
        assert!(delimiter_aligns("---").is_none());
        assert!(delimiter_aligns("-:--").is_none()); // colon must be at an end
        assert!(delimiter_aligns("| a |").is_none());
    }

    #[test]
    fn header_matching() {
        assert!(is_delimited_header("| a | b |", "|---|---|"));
        assert!(is_delimited_header("a | b", "--- | ---"));
        // Cell counts must match.
        assert!(!is_delimited_header("| a | b |", "|---|"));
        assert!(!is_delimited_header("text", "---")); // setext, not a table
    }

    #[test]
    fn row_normalization() {
        assert_eq!(normalize_row(vec!["a".into()], 3), ["a", "", ""]);
        assert_eq!(
            normalize_row(vec!["a".into(), "b".into(), "c".into()], 2),
            ["a", "b c"]
        );
        assert_eq!(normalize_row(vec!["a".into(), "b".into()], 2), ["a", "b"]);
    }

    #[test]
    fn lone_pipe_degrades_to_an_empty_cell() {
        // A line that trims to "|" puts start (1) and end (0) on the
        // same character: &t[1..0] panicked the process (exit 101) on
        // every reachable path — header candidate, paragraph
        // interruption, table body row (review finding 1). The row must
        // degrade to one empty cell instead.
        assert_eq!(split_row("|"), ["".to_string()]);
        assert_eq!(split_row("  |  "), ["".to_string()]);
        assert!(delimiter_aligns("|").is_none()); // no delimiter cells
    }
}
