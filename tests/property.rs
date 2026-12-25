//! Property-style tests for the two contracts AGENTS.md protects:
//! **no content is lost** and **nothing exceeds the configured width**.
//! The width contract has one documented exception (DESIGN.md section 5):
//! code fence and HTML block lines are verbatim and may exceed the width —
//! wrapping or truncating them would corrupt or lose content.
//!
//! The token check strips markup the renderer deliberately transforms or
//! drops (entities, image URLs, task-marker brackets) before extracting
//! alphanumeric tokens; everything else must survive into the plain
//! rendering. Lines are compared with whitespace filtered out, so
//! hard-splits and cell padding rejoin and a dropped word cannot hide.

use cat_md::args::{BorderStyle, LinksMode};
use cat_md::render::{self, Opts};
use cat_md::width::str_width;

/// A rich document exercising every supported construct, with words kept
/// short enough that widths 40..=200 never hard-split a token.
const DOC: &str = "\
# Property document

Setext heading
==============

A paragraph with **strong**, *emphasis*, ~~strike~~, `code`, and a
[link](https://example.com/docs), an ![image alt](https://x.example/p.png),
and an autolink <https://auto.example/a>. Entities like &amp; and
&#65; decode; AT&T stays literal. Hard break follows:  
after the break.

> A quote with a nested list:
> - one
> - two

- first item
- [x] done task
- [ ] open task
  - nested under open

1. ordered one
2. ordered two

```rust
fn main() {
    println!(\"hi\");
}
```

<div>raw html block</div>

---

| Name | 説明 | Cost |
|:-----|:----:|-----:|
| 田中 太郎 | 日本語のテキスト 🦀 | 12 |
| a \\| b | short cell | 3456 |
| wrapped-column-word-that-is-long | x | 0 |

Header only:

| Key |
|-----|
";

fn opts(width: usize) -> Opts {
    Opts {
        width,
        color: false,
        border: BorderStyle::Utf8,
        links: LinksMode::Raw, // keep link URLs so their tokens must survive
    }
}

/// Drop markup whose text the renderer transforms or removes, so the
/// remaining tokens are exactly what must survive: entities (decode to
/// punctuation), image URLs (images render alt text only) and task-marker
/// brackets (render as glyphs).
fn strip_dropped_markup(input: &str) -> String {
    let input = input
        .replace("[x] ", "")
        .replace("[X] ", "")
        .replace("[ ] ", "");
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '&' => {
                // A named or numeric entity vanishes on decode; a bare
                // '&' is literal text and stays.
                let mut body = String::new();
                if chars.peek() == Some(&'#') {
                    chars.next();
                    body.push('#');
                }
                while chars.peek().is_some_and(|c| c.is_ascii_alphanumeric()) {
                    if let Some(c) = chars.next() {
                        body.push(c);
                    }
                }
                if !body.is_empty() && chars.peek() == Some(&';') {
                    chars.next(); // consume the semicolon: entity dropped
                } else {
                    out.push('&');
                    out.push_str(&body);
                }
            }
            '!' if chars.peek() == Some(&'[') => {
                // Image: keep "![alt", drop the "(url)".
                chars.next();
                out.push_str("![");
                let mut depth = 1;
                for c in chars.by_ref() {
                    out.push(c);
                    match c {
                        '[' => depth += 1,
                        ']' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                if chars.peek() == Some(&'(') {
                    let mut depth = 1;
                    chars.next();
                    for c in chars.by_ref() {
                        match c {
                            '(' => depth += 1,
                            ')' => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            _ => out.push(c),
        }
    }
    out
}

/// Alphanumeric runs of at least two characters: the words that must
/// survive rendering.
fn alnum_tokens(s: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            cur.push(c);
        } else if !cur.is_empty() {
            if cur.len() >= 2 {
                tokens.push(std::mem::take(&mut cur));
            }
            cur.clear();
        }
    }
    if cur.len() >= 2 {
        tokens.push(cur);
    }
    tokens
}

#[test]
fn no_content_is_lost() {
    let stripped = strip_dropped_markup(DOC);
    let tokens = alnum_tokens(&stripped);
    assert!(
        tokens.len() > 40,
        "token extraction looks broken: only {} tokens",
        tokens.len()
    );
    // Non-ASCII characters (CJK, emoji) can hard-split inside table
    // cells, and grid lines interleave columns, so whole-string
    // containment cannot see them. Count occurrences instead: wrapping
    // and splitting rearrange content, they never remove it.
    let wide: Vec<char> = stripped.chars().filter(|c| !c.is_ascii()).collect();
    assert!(!wide.is_empty(), "DOC lost its non-ASCII content");
    for width in [40, 80, 120, 200] {
        let out = render::render(DOC, &opts(width));
        let joined: String = out.chars().filter(|c| !c.is_whitespace()).collect();
        for token in &tokens {
            assert!(
                joined.contains(token.as_str()),
                "width {width}: lost token {token:?}"
            );
        }
        for c in &wide {
            let want = stripped.matches(*c).count();
            let got = joined.matches(*c).count();
            assert!(
                got >= want,
                "width {width}: lost {c:?} ({want} in input, {got} in output)"
            );
        }
    }
}

#[test]
fn output_never_exceeds_width() {
    for width in [40, 60, 80, 120, 200] {
        let out = render::render(DOC, &opts(width));
        for line in out.lines() {
            let w = str_width(line);
            assert!(
                w <= width,
                "width {width}: line {line:?} is {w} columns wide"
            );
        }
    }
}

#[test]
fn thematic_breaks_respect_indent() {
    // A thematic break inside a deeply nested item must fit the terminal:
    // its length is half the *available* width, not half the full width
    // (review finding 7). The rule is the item's second block so the
    // blank line keeps it out of setext-heading range.
    let input = format!("{}x\n\n{}---", "- ".repeat(14), " ".repeat(28));
    for width in [40, 60, 80] {
        let out = render::render(&input, &opts(width));
        for line in out.lines() {
            let w = str_width(line);
            assert!(
                w <= width,
                "width {width}: line {line:?} is {w} columns wide"
            );
        }
    }
}

#[test]
fn deep_nesting_degrades_without_crashing() {
    // 5000 levels of nesting: without a depth cap the parser recurses once
    // per level and the stack overflows (the process aborts, exit 134).
    // Deeply nested hostile input must degrade to literal text instead.
    let quote = format!("{} x", ">".repeat(5000));
    let list = format!("{}x", "- ".repeat(5000));
    for input in [&quote, &list] {
        let out = render::render(input, &opts(80));
        assert!(out.contains('x'), "deep nesting lost content: {input:?}");
    }
}

#[test]
fn verbatim_lines_keep_their_trailing_whitespace() {
    // trim_end at flatten time stripped trailing spaces and tabs from
    // verbatim code and HTML lines, and trailing U+00A0 from decoded
    // entities: input whitespace, not layout padding (review finding 5).
    // A tab expands to spaces at parse time; the expansion must survive
    // too.
    let input = "```\nfoo   \nbar\t\n```\n\n<p>baz  \n";
    let out = render::render(input, &opts(80));
    assert!(
        out.contains("foo   "),
        "fence line lost its trailing spaces: {out:?}"
    );
    assert!(
        out.contains("bar "),
        "fence line lost its tab-expanded trailing space: {out:?}"
    );
    assert!(
        out.contains("baz  "),
        "html line lost its trailing spaces: {out:?}"
    );
    let nbsp = render::render("end&nbsp;\n", &opts(80));
    assert!(
        nbsp.ends_with("\u{a0}\n"),
        "trailing nbsp dropped: {nbsp:?}"
    );
}

#[test]
fn borderless_table_has_no_trailing_pad() {
    // The borderless last column's alignment pad is trailing: it must be
    // trimmed where it is created (push_row), never at flatten time,
    // where verbatim content's own whitespace would be cut too (review
    // finding 5).
    let out = render::render(
        "| a | bbbb |\n|---|---|\n| c | d |\n",
        &Opts {
            width: 40,
            color: false,
            border: BorderStyle::None,
            links: LinksMode::Text,
        },
    );
    assert!(out.contains("bbbb"), "table lost content: {out:?}");
    for line in out.lines() {
        assert!(
            !line.ends_with(' '),
            "borderless line carries trailing pad: {line:?}"
        );
    }
}

#[test]
fn narrow_widths_overflow_only_by_the_container_prefix() {
    // Quote gutters and list markers are structural columns emitted
    // outside the wrapped content (review finding 8). The gutter is pure
    // decoration: when the width cannot hold it beside a content column
    // it is dropped, so a quote fits the width. A list marker carries
    // numbering and task state and is never dropped, so a list line may
    // exceed the width by at most its marker (<= 4 columns here).
    for width in 1..=8 {
        let out = render::render("> quote\n", &opts(width));
        for line in out.lines() {
            assert!(
                str_width(line) <= width,
                "quote width {width}: line {line:?} exceeds the width"
            );
        }
    }
    for width in 1..=8 {
        let out = render::render("> quote\n\n- item\n\n1. ordered\n", &opts(width));
        for line in out.lines() {
            assert!(
                str_width(line) <= width + 4,
                "list width {width}: line {line:?} exceeds the width by more than the marker"
            );
        }
    }
}

#[test]
fn hostile_input_degrades_without_panicking() {
    // Each fragment is hostile in a different way; none may panic, and
    // the recoverable text must survive as literal content.
    let cases: &[(&str, &[&str])] = &[
        ("###\n", &[]),  // empty heading: renders as nothing
        ("****\n", &[]), // thematic break
        ("\\| stray\n", &["stray"]),
        ("- [x\n", &["[x"]),
        ("```\nunterminated\n", &["unterminated"]),
        ("| a | b |\n--- wrong\n", &["wrong"]), // not a delimiter row: paragraph
        ("**unclosed *emphasis\n", &["emphasis"]),
        ("&lt; &#; &;\n", &[]), // broken entities: literal text
        (
            "| one || two |\n|---|---|---|\n",
            &["one", "two"], // empty middle cell
        ),
        // Lone pipes: start and end land on the same character. Each
        // panicked the process before the clamp (review finding 1).
        ("| \n|---|\n", &[]),
        ("a\n|\n|---|\n", &["a"]),     // lone pipe interrupting a paragraph
        ("| a |\n|---|\n|\n", &["a"]), // lone pipe as a table body row
    ];
    for (input, expected) in cases {
        let out = render::render(input, &opts(80));
        for token in *expected {
            assert!(
                out.contains(token),
                "hostile {input:?}: lost {token:?}, got {out:?}"
            );
        }
    }
}
