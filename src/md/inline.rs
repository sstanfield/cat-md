//! Inline-span parser (DESIGN.md section 6): a recursive-descent
//! character scanner over the pragmatic subset.
//!
//! Simplifications, all degrading to literal text rather than dropping
//! content: no reference links (`[a][ref]` renders literally), no nested
//! brackets in link text, no bare URLs outside autolinks, and emphasis
//! pairing uses a simplified delimiter rule (ambiguous nesting degrades
//! to literals instead of mispairing).

use crate::md::Inline;

/// Characters a backslash escapes (ASCII punctuation, CommonMark).
const ESCAPABLE: &str = "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~";

/// The entity set v1 decodes; anything else stays literal.
const ENTITIES: [(&str, char); 16] = [
    ("amp", '&'),
    ("lt", '<'),
    ("gt", '>'),
    ("quot", '"'),
    ("apos", '\''),
    ("nbsp", '\u{a0}'),
    ("copy", '\u{a9}'),
    ("reg", '\u{ae}'),
    ("trade", '\u{2122}'),
    ("hellip", '\u{2026}'),
    ("mdash", '\u{2014}'),
    ("ndash", '\u{2013}'),
    ("lsquo", '\u{2018}'),
    ("rsquo", '\u{2019}'),
    ("ldquo", '\u{201c}'),
    ("rdquo", '\u{201d}'),
];

pub fn parse_inlines(text: &str) -> Vec<Inline> {
    Scanner::new(text).scan()
}

struct Scanner {
    chars: Vec<char>,
    pos: usize,
    out: Vec<Inline>,
    /// Plain text accumulated since the last structural node.
    buf: String,
    /// Smallest start position for which a full forward scan for a closer
    /// of char `c` ran to the end of input without finding one, keyed by
    /// `(c, n >= 2)` — the opener-length class. `len_ok` is the only
    /// condition that depends on the opener length `n`: a run of length 1
    /// fails `len_ok` for an opener of length 2+ but closes an opener of
    /// length 1, so the classes fail independently. An `n == 1` failure
    /// proves no closer exists for any opener (its `len_ok` is the
    /// weakest), so its entry serves both classes; an `n >= 2` entry
    /// serves only `n >= 2` openers (review finding 3). See `find_closer`.
    no_closer: std::collections::HashMap<(char, bool), usize>,
    /// Smallest text start for which the `]` search ran to the end of
    /// input without finding one. Later searches cover suffixes of that
    /// region and fail too (see `link`), so the rescan is skipped.
    no_rb: Option<usize>,
    /// Backtick run starts grouped by run length, built on first use.
    /// Code-span matching is then a binary search instead of a forward
    /// scan: an unterminated run costs O(log m), not a scan to the end
    /// (review finding 9).
    code_runs: std::collections::HashMap<usize, Vec<usize>>,
    code_runs_built: bool,
}

impl Scanner {
    fn new(text: &str) -> Self {
        Scanner {
            chars: text.chars().collect(),
            pos: 0,
            out: Vec::new(),
            buf: String::new(),
            no_closer: std::collections::HashMap::new(),
            no_rb: None,
            code_runs: std::collections::HashMap::new(),
            code_runs_built: false,
        }
    }

    fn scan(&mut self) -> Vec<Inline> {
        while self.pos < self.chars.len() {
            match self.chars[self.pos] {
                '\\' => self.escape(),
                '\n' => self.newline(),
                '`' => self.code_span(),
                '*' | '_' => self.emphasis(),
                '~' => self.strike(),
                '[' => self.link(false),
                '!' if self.peek_at(self.pos + 1) == Some('[') => self.link(true),
                '<' => self.autolink(),
                '&' => self.entity(),
                _ => self.push_char(self.chars[self.pos]),
            }
        }
        self.flush();
        std::mem::take(&mut self.out)
    }

    fn peek_at(&self, i: usize) -> Option<char> {
        self.chars.get(i).copied()
    }

    /// The character before the cursor, if any.
    fn prev(&self) -> Option<char> {
        self.pos
            .checked_sub(1)
            .and_then(|i| self.chars.get(i).copied())
    }

    fn push_char(&mut self, c: char) {
        self.buf.push(c);
        self.pos += 1;
    }

    /// End the current text run as a `Text` node, if there is one.
    fn flush(&mut self) {
        if !self.buf.is_empty() {
            self.out.push(Inline::Text {
                text: std::mem::take(&mut self.buf),
            });
        }
    }

    fn run_len_from(&self, i: usize) -> usize {
        let c = self.chars[i];
        let mut n = 0;
        while self.peek_at(i + n) == Some(c) {
            n += 1;
        }
        n
    }

    fn run_len(&self) -> usize {
        self.run_len_from(self.pos)
    }

    /// Collect every backtick run start, grouped by run length. One
    /// O(N) pass, done on first use; after that `next_code_run` is a
    /// binary search (review finding 9).
    fn index_code_runs(&mut self) {
        if self.code_runs_built {
            return;
        }
        let mut i = 0usize;
        while i < self.chars.len() {
            if self.chars[i] == '`' {
                let m = self.run_len_from(i);
                self.code_runs.entry(m).or_default().push(i);
                i += m;
            } else {
                i += 1;
            }
        }
        self.code_runs_built = true;
    }

    /// The first backtick run of length `n` starting after `after`, if
    /// any. Runs are maximal, so no run can start inside the run at
    /// `after`; the caller's own run never matches.
    fn next_code_run(&self, n: usize, after: usize) -> Option<usize> {
        let starts = self.code_runs.get(&n)?;
        let idx = starts.partition_point(|&s| s <= after);
        starts.get(idx).copied()
    }

    /// `\` handling: punctuation escapes, `\`+newline is a hard break,
    /// anything else is a literal backslash.
    fn escape(&mut self) {
        match self.peek_at(self.pos + 1) {
            Some('\n') => {
                self.flush();
                self.out.push(Inline::HardBreak);
                self.pos += 2;
            }
            Some(c) if ESCAPABLE.contains(c) => {
                self.buf.push(c);
                self.pos += 2;
            }
            _ => {
                self.buf.push('\\');
                self.pos += 1;
            }
        }
    }

    /// A newline: two or more trailing spaces make a hard break,
    /// otherwise a soft break (the paragraph rewraps it as a space).
    fn newline(&mut self) {
        let mut i = self.pos;
        let mut spaces = 0;
        while i > 0 && self.chars[i - 1] == ' ' {
            i -= 1;
            spaces += 1;
        }
        if spaces >= 2 {
            // The trailing spaces are plain buffer content; drop them.
            for _ in 0..spaces.min(self.buf.chars().count()) {
                self.buf.pop();
            }
            self.flush();
            self.out.push(Inline::HardBreak);
        } else {
            self.flush();
            self.out.push(Inline::SoftBreak);
        }
        self.pos += 1;
    }

    /// Backtick code span: the opening run matches the first following
    /// run of equal length. One space is stripped from each end when
    /// both ends have one (GFM).
    fn code_span(&mut self) {
        let n = self.run_len();
        self.index_code_runs();
        let Some(close) = self.next_code_run(n, self.pos) else {
            // Unterminated: the backticks are text.
            for _ in 0..n {
                self.buf.push('`');
            }
            self.pos += n;
            return;
        };
        // Source newlines become spaces (CommonMark): paragraph text is
        // joined with \n, and a raw newline here would split one logical
        // output line (review finding 6).
        let content: String = self.chars[self.pos + n..close]
            .iter()
            .map(|&c| if c == '\n' { ' ' } else { c })
            .collect();
        self.flush();
        self.out.push(Inline::CodeSpan {
            text: strip_one_space_pair(&content),
        });
        self.pos = close + n;
    }

    /// `*`/`_` emphasis with a simplified delimiter rule: an opening run
    /// pairs with the first following run that can close it (long enough,
    /// validly flanked). Runs that cannot close are skipped as content,
    /// which is what makes `**a *b* c**` come out right. `_` only
    /// emphasizes at word boundaries; `*` does not.
    fn emphasis(&mut self) {
        let c = self.chars[self.pos];
        let n = self.run_len();
        let open_ok = match (self.prev(), self.peek_at(self.pos + n)) {
            // An opener followed by whitespace is not emphasis.
            (_, Some(next)) if next.is_whitespace() => false,
            // Intra-word underscores are literal (foo_bar_baz).
            (Some(p), _) if c == '_' && p.is_alphanumeric() => false,
            _ => true,
        };
        let closer = open_ok
            .then(|| self.find_closer(c, n, self.pos + n))
            .flatten();
        let Some(close_pos) = closer else {
            for _ in 0..n {
                self.buf.push(c);
            }
            self.pos += n;
            return;
        };

        let content: String = self.chars[self.pos + n..close_pos].iter().collect();
        if content.trim().is_empty() {
            // `****` and friends: literal.
            for _ in 0..n {
                self.buf.push(c);
            }
            self.pos += n;
            return;
        }

        let m = self.run_len_from(close_pos);
        self.flush();
        let inner = parse_inlines(&content);
        let node = if n == 3 && m >= 3 {
            Inline::Strong {
                inline: vec![Inline::Emphasis { inline: inner }],
            }
        } else if n >= 2 {
            Inline::Strong { inline: inner }
        } else {
            Inline::Emphasis { inline: inner }
        };
        self.out.push(node);
        self.pos = close_pos + m;
    }

    /// Find the start of the next run of `c` that can close an opening
    /// run of length `n`. Code spans and escapes are skipped so their
    /// characters never pair; an unterminated code-span run is literal
    /// text to the main scanner, which resumes right after it, so the
    /// search resumes there too instead of ending (review finding 2).
    ///
    /// Scans that ran to the end of input without a closer are cached
    /// per `(char, opener-length class)`: a scan that reached end of
    /// input without a closer also fails for every suffix of that region
    /// (`from` grows monotonically), so the rescan is skipped and runs
    /// of unclosed delimiters cost linear time. The class is `n >= 2`
    /// because that is the only split `len_ok` makes (review finding 3).
    fn find_closer(&mut self, c: char, n: usize, from: usize) -> Option<usize> {
        // An `n == 1` failure implies an `n >= 2` failure (len_ok is the
        // only n-dependent condition), so its entry serves both classes;
        // the reverse does not hold, and an `n == 1` opener must not
        // consult the `n >= 2` entry.
        let failed = self.no_closer.get(&(c, n >= 2)).is_some_and(|&f| from >= f)
            || (n >= 2 && self.no_closer.get(&(c, false)).is_some_and(|&f| from >= f));
        if failed {
            return None;
        }
        let mut i = from;
        while i < self.chars.len() {
            match self.chars[i] {
                '\\' => i += 2,
                '`' => {
                    // Skip a whole code span via the run index. An
                    // unterminated run is literal text to the main
                    // scanner, which resumes right after it, so the
                    // search resumes there too instead of ending
                    // (review finding 2): bailing without caching made
                    // every later opener rescan the same tail.
                    let m = self.run_len_from(i);
                    self.index_code_runs();
                    i = match self.next_code_run(m, i) {
                        Some(close) => close + m,
                        None => i + m,
                    };
                }
                ch if ch == c => {
                    let m = self.run_len_from(i);
                    let len_ok = if n >= 2 { m >= 2 } else { m >= 1 };
                    let prev_ok = !self
                        .chars
                        .get(i.checked_sub(1)?)
                        .is_some_and(|p| p.is_whitespace());
                    let next_ok = if c == '_' {
                        // A closing `_` must end a word.
                        match self.peek_at(i + m) {
                            None => true,
                            Some(nx) => !nx.is_alphanumeric(),
                        }
                    } else {
                        true
                    };
                    if len_ok && prev_ok && next_ok {
                        return Some(i);
                    }
                    i += m; // cannot close: literal content, keep scanning
                }
                _ => i += 1,
            }
        }
        // Ran to the end: no closer exists in this region or any suffix
        // for this opener class.
        self.no_closer.entry((c, n >= 2)).or_insert(from);
        None
    }

    /// `~~strike~~`.
    fn strike(&mut self) {
        if self.run_len() != 2 {
            self.push_char('~');
            return;
        }
        let mut i = self.pos + 2;
        while i < self.chars.len() {
            if self.chars[i] == '\\' {
                i += 2;
                continue;
            }
            // A closer is any run of two or more tildes; only two are
            // consumed, so the remainder of a longer run is left to the
            // main scan (GFM pairs the shortest closer — review finding
            // 9). Demanding exactly two would skip a run of 3 and pair
            // with the run of 2 inside it, yielding strike("a~").
            if self.chars[i] == '~' && self.run_len_from(i) >= 2 {
                let content: String = self.chars[self.pos + 2..i].iter().collect();
                if !content.trim().is_empty() {
                    self.flush();
                    self.out.push(Inline::Strike {
                        inline: parse_inlines(&content),
                    });
                    self.pos = i + 2;
                    return;
                }
                break; // empty content: literal
            }
            i += 1;
        }
        self.buf.push_str("~~");
        self.pos += 2;
    }

    /// `[text](url "title")` and `![alt](url)`. On any failure the
    /// opening bracket is emitted literally and scanning continues
    /// after it, so the content still renders.
    fn link(&mut self, image: bool) {
        let text_start = self.pos + if image { 2 } else { 1 };
        let fail = |s: &mut Scanner| {
            if image {
                s.buf.push('!');
                s.pos += 1;
            } else {
                s.buf.push('[');
                s.pos += 1;
            }
        };

        // Find the unescaped `]` that ends the text.
        // A search that ran to the end without `]` also fails for every
        // suffix of its region, so later brackets skip the rescan. Every
        // search starts right after a `[` (never after a backslash), so
        // no escape pair straddles a search start and the cached failure
        // stays valid.
        if self.no_rb.is_some_and(|f| text_start >= f) {
            fail(self);
            return;
        }
        let mut i = text_start;
        let rb = loop {
            match self.peek_at(i) {
                None => break None,
                Some(']') => break Some(i),
                Some('\\') => i += 2,
                _ => i += 1,
            }
        };
        let Some(rb) = rb else {
            self.no_rb = Some(self.no_rb.map_or(text_start, |f| f.min(text_start)));
            fail(self);
            return;
        };
        if self.peek_at(rb + 1) != Some('(') {
            fail(self);
            return;
        }

        // URL: up to whitespace or the closing `)`, one paren level deep.
        let mut j = rb + 2;
        while matches!(self.peek_at(j), Some(' ') | Some('\t')) {
            j += 1;
        }
        let url_start = j;
        let mut depth = 0usize;
        while let Some(c) = self.peek_at(j) {
            match c {
                '\\' => j += 2,
                '(' => {
                    depth += 1;
                    j += 1;
                }
                ')' if depth == 0 => break,
                ')' => {
                    depth -= 1;
                    j += 1;
                }
                ' ' | '\t' | '\n' => break,
                _ => j += 1,
            }
        }
        let url: String = self.chars[url_start..j].iter().collect();
        if url.is_empty() {
            fail(self);
            return;
        }

        // Optional title in quotes, then the closing `)`.
        while matches!(self.peek_at(j), Some(' ') | Some('\t')) {
            j += 1;
        }
        let mut title = None;
        if let Some(q) = self.peek_at(j).filter(|q| matches!(q, '"' | '\'')) {
            let ts = j + 1;
            let mut k = ts;
            while let Some(c) = self.peek_at(k) {
                if c == '\\' {
                    k += 2;
                    continue;
                }
                if c == q {
                    break;
                }
                k += 1;
            }
            if self.peek_at(k) == Some(q) {
                title = Some(self.chars[ts..k].iter().collect());
                j = k + 1;
                while matches!(self.peek_at(j), Some(' ') | Some('\t')) {
                    j += 1;
                }
            }
        }
        if self.peek_at(j) != Some(')') {
            fail(self);
            return;
        }

        let text: String = self.chars[text_start..rb].iter().collect();
        self.flush();
        if image {
            // Same rule as code spans: a raw newline in alt text would
            // split the rendered line.
            self.out.push(Inline::Image {
                alt: text.replace('\n', " "),
            });
        } else {
            self.out.push(Inline::Link {
                inline: parse_inlines(&text),
                url,
                title,
            });
        }
        self.pos = j + 1;
    }

    /// `<scheme:...>` autolink.
    fn autolink(&mut self) {
        let mut i = self.pos + 1;
        if self.peek_at(i).is_some_and(|c| c.is_ascii_alphabetic()) {
            i += 1;
            while self
                .peek_at(i)
                .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
            {
                i += 1;
            }
            if self.peek_at(i) == Some(':') {
                i += 1;
                // The URL includes the scheme: it starts after '<'.
                let start = self.pos + 1;
                while let Some(c) = self.peek_at(i) {
                    if c == '>' {
                        let url: String = self.chars[start..i].iter().collect();
                        if !url.is_empty()
                            && !url
                                .chars()
                                .any(|c| c.is_whitespace() || c == '<' || c == '>')
                        {
                            self.flush();
                            self.out.push(Inline::AutoLink { url });
                            self.pos = i + 1;
                            return;
                        }
                        break;
                    }
                    if c == '<' || c.is_whitespace() {
                        break;
                    }
                    i += 1;
                }
            }
        }
        self.push_char('<');
    }

    /// Named and numeric character references.
    fn entity(&mut self) {
        let mut i = self.pos + 1;
        if self.peek_at(i) == Some('#') {
            i += 1;
            let hex = matches!(self.peek_at(i), Some('x') | Some('X'));
            if hex {
                i += 1;
            }
            let start = i;
            while self.peek_at(i).is_some_and(|c| c.is_ascii_hexdigit()) {
                i += 1;
            }
            if i > start && self.peek_at(i) == Some(';') {
                let digits: String = self.chars[start..i].iter().collect();
                let radix = if hex { 16 } else { 10 };
                let value = u32::from_str_radix(&digits, radix).unwrap_or(0);
                // char::from_u32(0) is Some('\0'), so `&#0;` — and a
                // number too large for u32, folded into the same 0
                // sentinel — would emit a raw NUL byte. CommonMark
                // decodes both to U+FFFD; other invalid code points
                // (surrogates) stay literal (review finding 15).
                let decoded = if value == 0 {
                    Some('\u{FFFD}')
                } else {
                    char::from_u32(value)
                };
                if let Some(c) = decoded {
                    self.buf.push(c);
                    self.pos = i + 1;
                    return;
                }
            }
            self.push_char('&');
            return;
        }
        let start = i;
        while self.peek_at(i).is_some_and(|c| c.is_ascii_alphabetic()) {
            i += 1;
        }
        if i > start && self.peek_at(i) == Some(';') {
            let name: String = self.chars[start..i].iter().collect();
            if let Some(&(_, c)) = ENTITIES.iter().find(|(n, _)| *n == name) {
                self.buf.push(c);
                self.pos = i + 1;
                return;
            }
        }
        self.push_char('&');
    }
}

/// GFM: strip one space from each end when both ends have one and the
/// content is not all spaces.
fn strip_one_space_pair(s: &str) -> String {
    if s.len() >= 2 && s.starts_with(' ') && s.ends_with(' ') && !s.chars().all(|c| c == ' ') {
        s[1..s.len() - 1].to_string()
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plain text of a parse result, with markup re-added, for assertions.
    fn flat(inlines: &[Inline]) -> String {
        let mut s = String::new();
        for i in inlines {
            match i {
                Inline::Text { text } => s.push_str(text),
                Inline::SoftBreak => s.push('\n'),
                Inline::HardBreak => s.push('|'),
                Inline::Strong { inline } => s.push_str(&format!("**{}**", flat(inline))),
                Inline::Emphasis { inline } => s.push_str(&format!("*{}*", flat(inline))),
                Inline::Strike { inline } => s.push_str(&format!("~~{}~~", flat(inline))),
                Inline::CodeSpan { text } => s.push_str(&format!("`{text}`")),
                Inline::Link { inline, url, .. } => {
                    s.push_str(&format!("[{}],{}", flat(inline), url))
                }
                Inline::Image { alt } => s.push_str(&format!("img:{alt}")),
                Inline::AutoLink { url } => s.push_str(&format!("<{url}>")),
            }
        }
        s
    }

    #[test]
    fn unclosed_emphasis_runs_do_not_go_quadratic() {
        // 200 000 runs of `*a ` with no valid closer anywhere: without a
        // failure cache every opener rescans the whole remainder (the
        // review measured ~100 s for this input). Run on a thread and
        // fail fast on timeout instead of hanging the suite.
        let input = "*a ".repeat(200_000);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            tx.send(parse_inlines(&input).len()).unwrap();
        });
        match rx.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(_) => {}
            Err(_) => panic!("quadratic: unclosed emphasis rescans blew the 5 s budget"),
        }
    }

    #[test]
    fn unterminated_code_span_does_not_go_quadratic() {
        // find_closer bailed at an unterminated code span without
        // caching the failure, so every later emphasis opener rescanned
        // the same tail: the review measured ~95 s for 600 KB of
        // "*a " runs plus one trailing backtick, and 0.030 s without
        // the backtick (review finding 2).
        let mut input = "*a ".repeat(200_000);
        input.push('`');
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            tx.send(parse_inlines(&input).len()).unwrap();
        });
        match rx.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(_) => {}
            Err(_) => panic!(
                "quadratic: unclosed emphasis plus an unterminated code span blew the 5 s budget"
            ),
        }
    }

    #[test]
    fn distinct_length_code_runs_stay_linear() {
        // Every backtick run the main scanner reaches scans forward for
        // a matching run; runs of distinct unterminated lengths made the
        // family cost ~N^1.5 (the review measured 3.9 MB in 2.5 s).
        // 4000 distinct runs (~8 MB) exceed a 5 s budget without the run
        // index (review finding 9).
        let mut input = String::new();
        for k in 1..=4000 {
            input.push_str(&"`".repeat(k));
            input.push_str("a ");
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            tx.send(parse_inlines(&input).len()).unwrap();
        });
        match rx.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(_) => {}
            Err(_) => panic!("superlinear code-span scanning blew the 5 s budget"),
        }
    }

    #[test]
    fn emphasis_pairing() {
        assert_eq!(flat(&parse_inlines("*a*")), "*a*");
        assert_eq!(flat(&parse_inlines("**a**")), "**a**");
        assert_eq!(flat(&parse_inlines("***a***")), "***a***");
        assert_eq!(flat(&parse_inlines("_a_")), "*a*");
        // Intra-word underscores stay literal.
        assert_eq!(flat(&parse_inlines("foo_bar_baz")), "foo_bar_baz");
        // Unclosed and whitespace-adjacent runs stay literal.
        assert_eq!(flat(&parse_inlines("*a")), "*a");
        assert_eq!(flat(&parse_inlines("* a*")), "* a*");
        // Nested: strong containing emphasis.
        assert_eq!(flat(&parse_inlines("**a *b* c**")), "**a *b* c**");
    }

    #[test]
    fn emphasis_cache_keys_on_opener_class() {
        // A failed n >= 2 closer scan used to suppress a run of length 1
        // that would validly close a length-1 opener: `**a *b*` rendered
        // entirely literal (review finding 3, a regression from the
        // cache commit). flat() cannot see the difference — literal
        // asterisks re-render identically — so assert the AST.
        let inlines = parse_inlines("**a *b*");
        assert!(
            inlines.iter().any(|i| matches!(
                i,
                Inline::Emphasis { inline }
                    if matches!(inline.as_slice(), [Inline::Text { text }] if text == "b")
            )),
            "inner emphasis suppressed by the closer cache: {inlines:?}"
        );
    }

    #[test]
    fn emphasis_pairs_past_an_unterminated_code_span() {
        // An unterminated code-span run is literal text to the main
        // scanner, which resumes right after it; the closer search must
        // do the same, pairing the opener with the first run that can
        // close it (review finding 2). Assert the AST: flat() re-renders
        // literal asterisks identically.
        let inlines = parse_inlines("*a `b *c*");
        assert!(
            matches!(&inlines[0],
                Inline::Emphasis { inline }
                    if matches!(inline.as_slice(), [Inline::Text { text }] if text == "a `b *c")),
            "expected one emphasis over the whole run: {inlines:?}"
        );
    }

    #[test]
    fn newlines_in_code_spans_and_alt_become_spaces() {
        // Paragraph text is joined with \n before inline parsing; a code
        // span or image alt that keeps the raw newline would split one
        // logical output line (review finding 6).
        let inlines = parse_inlines("para `a\nb` end");
        assert!(
            matches!(&inlines[1], Inline::CodeSpan { text } if text == "a b"),
            "code span kept its newline: {inlines:?}"
        );
        assert_eq!(flat(&parse_inlines("![a\nb](u)")), "img:a b");
    }

    #[test]
    fn code_spans() {
        assert_eq!(flat(&parse_inlines("`a`")), "`a`");
        assert_eq!(flat(&parse_inlines("``a ` b``")), "`a ` b`");
        assert_eq!(flat(&parse_inlines("` a `")), "`a`"); // one space stripped
        assert_eq!(flat(&parse_inlines("`a")), "`a"); // unterminated: literal
        // Emphasis inside a code span is literal.
        assert_eq!(flat(&parse_inlines("`*a*`")), "`*a*`");
    }

    #[test]
    fn strike_closes_at_the_shortest_run() {
        // GFM: `~~a~~~` is strike("a") + a literal "~". A closer search
        // that demands exactly two tildes skips the run of 3, then pairs
        // with the run of 2 starting one character later, yielding
        // strike("a~") (review finding 9).
        let inlines = parse_inlines("~~a~~~");
        assert_eq!(
            inlines.len(),
            2,
            "expected strike + literal tilde: {inlines:?}"
        );
        assert!(
            matches!(&inlines[0], Inline::Strike { inline }
                if matches!(inline.as_slice(), [Inline::Text { text }] if text == "a")),
            "mispaired strike: {inlines:?}"
        );
        assert!(
            matches!(&inlines[1], Inline::Text { text } if text == "~"),
            "leftover tilde lost: {inlines:?}"
        );
    }

    #[test]
    fn strike_and_escapes() {
        assert_eq!(flat(&parse_inlines("~~a~~")), "~~a~~");
        assert_eq!(flat(&parse_inlines("~~~a~~~")), "~~~a~~~");
        assert_eq!(flat(&parse_inlines("\\*not em\\*")), "*not em*");
        assert_eq!(flat(&parse_inlines("100\\% sure")), "100% sure");
    }

    #[test]
    fn unclosed_link_brackets_do_not_go_quadratic() {
        // 200 000 `[` with no `]` anywhere: without a failure cache every
        // bracket rescans the whole remainder (the review measured 3.5 s
        // for 120 000). Run on a thread and fail fast on timeout.
        let input = "[".repeat(200_000);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            tx.send(parse_inlines(&input).len()).unwrap();
        });
        match rx.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(_) => {}
            Err(_) => panic!("quadratic: unclosed bracket rescans blew the 5 s budget"),
        }
    }

    #[test]
    fn links_and_images() {
        assert_eq!(flat(&parse_inlines("[a](https://x.y)")), "[a],https://x.y");
        assert_eq!(flat(&parse_inlines("[*a*](u)")), "[*a*],u");
        assert_eq!(flat(&parse_inlines("![alt](u)")), "img:alt");
        // Malformed links degrade to literal brackets.
        assert_eq!(flat(&parse_inlines("[a]")), "[a]");
        assert_eq!(flat(&parse_inlines("[a](")), "[a](");
        assert_eq!(flat(&parse_inlines("[a]( )")), "[a]( )");
        // Titles are captured.
        match parse_inlines("[a](u \"t\")").into_iter().next() {
            Some(Inline::Link { title, .. }) => assert_eq!(title.as_deref(), Some("t")),
            other => panic!("expected link, got {other:?}"),
        }
    }

    #[test]
    fn nul_entity_decodes_to_replacement_char() {
        // CommonMark: NUL decodes to U+FFFD. Before the fix,
        // char::from_u32(0) — which is Some('\0'), not None — made
        // `&#0;` emit a raw NUL byte (review finding 15; the report's
        // "renders literally" mechanism was wrong, the deviation was
        // real). A number too large for u32 folds into the same 0.
        assert_eq!(flat(&parse_inlines("&#0;")), "\u{FFFD}");
        assert_eq!(flat(&parse_inlines("&#99999999999;")), "\u{FFFD}");
        // Surrogates are not NUL: they stay literal (unchanged).
        assert_eq!(flat(&parse_inlines("&#xD800;")), "&#xD800;");
    }

    #[test]
    fn autolinks_and_entities() {
        assert_eq!(
            flat(&parse_inlines("<https://x.y/z?w=1>")),
            "<https://x.y/z?w=1>"
        );
        assert_eq!(flat(&parse_inlines("<not a link>")), "<not a link>");
        assert_eq!(flat(&parse_inlines("a &amp; b")), "a & b");
        assert_eq!(flat(&parse_inlines("&#65;&#x42;")), "AB");
        assert_eq!(flat(&parse_inlines("&unknown;")), "&unknown;");
    }

    #[test]
    fn breaks() {
        assert!(matches!(parse_inlines("a  \nb")[1], Inline::HardBreak));
        assert!(matches!(parse_inlines("a\\\nb")[1], Inline::HardBreak));
        assert!(matches!(parse_inlines("a\nb")[1], Inline::SoftBreak));
        // Trailing spaces of a hard break are dropped, not rendered.
        assert_eq!(flat(&parse_inlines("a  \nb")), "a|b");
    }
}
