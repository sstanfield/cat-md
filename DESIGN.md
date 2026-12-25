# cat-md — Design

A `cat`-like command line tool that reads Markdown files (or stdin) and writes
a formatted, human-friendly plain-text rendering to stdout. The flagship
feature is **readable table rendering** that adapts to the terminal width;
general Markdown formatting (headings, lists, quotes, code, emphasis, links)
is handled throughout.

Status: implemented (M0–M4); this document describes the shipped design.

---

## 1. Goals and non-goals

### Goals

- `cat-md file.md` prints a nicely formatted version of the document.
- **Tables are first-class**: GFM pipe tables render as aligned grids with
  correct column widths, alignment, and automatic wrapping when they are too
  wide for the terminal.
- Works well when piped (`cat-md file.md | less`) and on a TTY (styled,
  width-aware).
- Respects terminal conventions: `NO_COLOR`, `TERM=dumb`, non-TTY stdout.
- Zero or near-zero dependencies (see §9).

### Non-goals (v1)

- Full CommonMark compliance — we target a *pragmatic Markdown subset* that
  covers what humans actually write (see §6). Edge-case spec purity is not
  worth dependency weight here.
- Syntax highlighting of fenced code (would require a large highlighting
  crate; code is rendered as-is, verbatim).
- Images (nothing sensible to render in a terminal; alt text is shown).
- Footnotes, definition lists, raw HTML rendering (HTML blocks are passed
  through as dimmed text).
- Paging, editing, live preview, config files.

---

## 2. User experience

```
cat-md [OPTIONS] [FILE...]

With no FILE, or when FILE is -, read standard input.

Options:
  -w, --width <COLS>    Output width (default: detected from terminal, else $COLUMNS, else 80)
      --color <WHEN>    auto: color only on a TTY and unless NO_COLOR (default)
                        always: force color;  never: plain text
      --border <STYLE>  utf8: box-drawing borders (default)
                        ascii: +---+ borders;  none: no borders
      --links <MODE>    text: render link text only (default, styled)
                        raw:  also append the URL as "text (url)"
  -h, --help            Print help
  -V, --version         Print version
```

Behavior notes:

- Multiple files are rendered in order, separated by a blank line (`cat`
  itself inserts no separator; the blank line keeps rendered documents
  from running together).
- Exit status: `0` success — also when stdout is closed mid-write, like
  `cat`; `1` if any file could not be read (remaining files still render)
  or a write failed (message on stderr); `2` for CLI misuse.
- A `-` positional reads stdin. Stdin is also used when no files are given
  (exactly like `cat`).
- Output is always plain bytes on stdout; color is embedded ANSI escapes
  only when the color policy allows it.

Example of the core value proposition:

```
$ cat-md notes.md
```

```markdown
| Name   | Region     | Q3 revenue | Notes                    |
|:-------|:----------:|-----------:|:-------------------------|
| Acme   | West       |    12,500  | Growing; watch churn     |
| Globex | International|     980   | Newly acquired           |
```

renders as (at width 80, borders=none shown for brevity):

```
 Name   Region         Q3 revenue   Notes
:------- ------------ -----------: :-------------------------
 Acme   West                12,500  Growing; watch churn
 Globex International          980  Newly acquired
```

and when the document is wider than the terminal, columns wrap instead of
overflowing:

```
 Name   Region          Q3 revenue  Notes
:----- -               --------:   --------------
 Acme  West                 12,500  Growing;
                                     watch churn
 Globex Internation         980     Newly
        al                          acquired
```

---

## 3. Architecture

A three-stage pipeline, all in one crate, no async, no streaming complexity:

```
  input text
      │
      ▼
 ┌─────────┐   line-oriented scan, one-line lookahead for tables
 │  parser  │   text ──► Block tree (AST)
 └─────────┘
      │            blocks: Heading, Paragraph, List, Quote, CodeFence,
      │            Table, ThematicBreak, HtmlBlock; inlines inside text
      ▼
 ┌─────────┐   inline spans: Strong, Emphasis, CodeSpan, Link, Image(alt),
 │ renderer │   Strike, AutoLink, Text, SoftBreak
 └─────────┘
      │            renderer: Block ──► styled lines (Vec<StyledLine>)
      │            StyledLine = Vec<Span { text, style }>; width-aware
      ▼
 ┌─────────┐   flatten to bytes, honor color policy
 │  output  │
 └─────────┘
```

Modules:

```
src/
  lib.rs         crate root (lib + bin split so tests exercise the library)
  main.rs        entry point: arg parse, file/stdin IO, orchestration
  args.rs        hand-rolled CLI parser (no clap)
  term.rs        TTY detection, terminal width, color policy (no deps)
  sys.rs         the only module with `unsafe`: winsize ioctl (SAFETY notes)
  ansi.rs        Style/Span primitives + SGR emit
  width.rs       display-width measurement and greedy line wrapping
  md/
    mod.rs       the AST (Document/Block/Inline) + parse() entry
    block.rs     block-level parser (line scanner)
    inline.rs    inline-span parser (character scanner)
    tables.rs    GFM pipe-table detection, delimiter/alignment parsing
  render/
    mod.rs       render(input, &Opts) -> String: flatten + color policy
    blocks.rs    per-block renderers
    table.rs     table layout algorithm (the important one)
tests/
  golden.rs      golden harness; BLESS=1 regenerates expectations
  golden/        *.md input + *.plain.txt / *.color.txt expectations
  table_sweep.rs grid-rectangularity sweep over widths 20..=200
```

Everything is synchronous and single-threaded; documents are read fully into
memory (Markdown files that need streaming are not the target use case).

---

## 4. Data model

```rust
pub struct Document { pub blocks: Vec<Block> }

pub enum Block {
    Heading   { level: u8, inline: Vec<Inline> },
    Paragraph { inline: Vec<Inline> },
    CodeFence { lang: Option<String>, code: String },       // verbatim
    HtmlBlock { text: String },
    ThematicBreak,
    Quote     { blocks: Vec<Block> },                        // nested
    List      { items: Vec<ListItem>, ordered: bool, start: u32,
                loose: bool },
    Table     { header: Vec<Cell>, align: Vec<Align>,
                rows: Vec<Vec<Cell>> },
}

pub struct ListItem { pub tasks: Option<TaskState>, pub blocks: Vec<Block>,
                      pub spaced: bool }  // blank lines inside the item in source
pub enum TaskState { Open, Done }

pub struct Cell { pub inline: Vec<Inline> }
pub enum Align { Left, Center, Right }

pub enum Inline {
    Text      { text: String },                              // unescaped text
    SoftBreak,                                                // newline in source
    HardBreak,
    Strong    { inline: Vec<Inline> },
    Emphasis  { inline: Vec<Inline> },
    Strike    { inline: Vec<Inline> },
    CodeSpan  { text: String },                               // verbatim; source newlines become spaces
    Link      { inline: Vec<Inline>, url: String, title: Option<String> },
    Image     { alt: String },                                // rendered as alt text
    AutoLink  { url: String },                                // <https://…>
}
```

Notes:

- The inline parser produces escaped text (`\*` → `*`, `\|` → `|`,
  basic entities like `&amp;` `&lt;` in v1; the full entity table is
  out of scope).
- The AST is cheap to build and easy to snapshot-test.

---

## 5. Rendering model

The renderer never emits strings directly. It builds `StyledLine`s:

```rust
pub struct Span { pub text: String, pub style: Style }
pub type StyledLine = Vec<Span>;
```

- Every renderer function takes a `StyledLine` buffer plus the available
  width and appends to it. Wrapping happens at line-append time via
  `width.rs`, so *every* block (including table cells) gets consistent,
  width-aware wrapping for free.
- `Style` is a small bitflag set (`Bold, Dim, Italic, Underline, Strike,
  Color(Palette)`). `ansi.rs` knows how to emit SGR sequences and how to
  compute the printable width of a span (escapes never count toward width —
  this is the classic table-alignment bug, designed out from the start).
- Color policy is decided once in `term.rs` and threaded through as a
  boolean; when off, `Style` is still carried (for tests and structure) but
  emitted as nothing.

Per-block visual treatment (v1):

| Block | Rendering |
|---|---|
| Heading h1 | bold, colored, `━━━━` underline sized to text |
| Heading h2 | bold, colored, `────` underline |
| Heading h3–h6 | bold (h3 underlined), decreasing emphasis via dim |
| Paragraph | normal text, soft-wrapped, blank line after |
| Bullet list | `•`/`◦`/`▪` by depth; loose items get blank lines; a nested list as an item's first block replaces the item's indent prefix with its marker instead of compounding |
| Ordered list | original numbering preserved |
| Task list | `☐` / `☑` (or `[ ]`/`[x]` in ascii mode) |
| Blockquote | `▏` left gutter, content dimmed; nestable; content wraps at width minus indent minus the 2-column gutter; the gutter is dropped when the width cannot hold it beside a content column |
| Code fence | content verbatim at original indent; dimmed fence info string; no highlighting; lines may exceed the width (exception below) |
| Thematic break | `────` across half the available width (indent-aware) |
| Inline code | colored (cyan-ish), backticks dropped (kept in plain mode) |
| Link text | underline + color; URL appended per `--links` |
| Emphasis / strong | italic / bold |
| Strike | `ESC[9m`; plain mode reproduces the `~~markup~~` |
| Html block | raw text, dimmed; lines may exceed the width (exception below) |

**Width exception (verbatim content)**: code fence and HTML block lines
are emitted verbatim and may exceed the configured width. Wrapping or
truncating them would corrupt or lose content. The same trade is
documented for tables in §7.2: rectangularity and content integrity
beat fit.

**Container prefixes (documented exception)**: quote gutters (`▏ `, 2
columns) and list markers (`• `, `1. `, `☐` …) are structural columns
emitted outside the wrapped content. The quote gutter is pure
decoration and is dropped when the width cannot hold it beside a
content column; a list marker carries numbering and task state and is
never dropped, so at widths narrower than indent + marker + 1 a list
line exceeds the width by at most its marker. Content is never lost
either way.

---

## 6. Markdown subset (v1)

Supported:

- ATX (`#`…`######`) and setext (`===`, `---`) headings
- Paragraphs, hard breaks (two-space / backslash), soft breaks
- Thematic breaks (`---`, `***`, `___`)
- Blockquotes, including nesting and lists inside them
- Bullet (`-`, `*`, `+`) and ordered (`1.` `1)`) lists, nesting by
  indentation, loose/tight lists
- Task list items `- [ ]` / `- [x]`
- Fenced code blocks (```` ``` ```` and `~~~`), info string kept
- GFM pipe tables (§7) — escaped pipes `\|`, per-column alignment
- Emphasis (`*x*`, `_x_`), strong (`**x**`, `__x__`), strikethrough
  (`~~x~~`), inline code, links, images (alt text), autolinks, bare
  `<https://…>` URLs
- Basic entity decoding (`&amp; &lt; &gt; &quot;` and numeric)

Deliberately unsupported (documented in `--help`'s long form / README):
footnotes, definition lists, tables of contents, full HTML handling,
CommonMark list-literal edge cases. If a construct is unrecognized it is
rendered as paragraph text — degrading gracefully, never crashing.

### Parser design (why hand-rolled is acceptable)

A *spec-complete* CommonMark parser is genuinely hard — that is the honest
counterargument to hand-rolling. But cat-md's contract is "render what
humans write so it's readable", not "be spec-exact". The subset above is
~1.5–2.5k lines of straightforward, heavily testable code:

- **Block parser**: line-oriented state machine (one pass over lines with
  a one-line lookahead: a candidate table row is a header only when the
  *next* line is its delimiter row, with matching cell counts).
- **Inline parser**: recursive-descent character scanner over a slice,
  with a delimiter-run stack for `*`/`_` (simplified: handle matched pairs
  with the common-rule that runs of different lengths pair up; ambiguous
  nested cases degrade to literal text rather than misparse). Failed
  closer scans are cached per `(delimiter character, opener-length
  class)`: a scan that reached end of input without a closer also fails
  for every suffix of that region, so runs of unclosed delimiters cost
  linear instead of quadratic time (hostile-input DoS). The class is
  `n >= 2` because that is the only split the length rule makes: a run
  of length 1 cannot close an opener of length 2+ but can close an
  opener of length 1, so the classes fail independently. An
  unterminated code-span run does not end a closer search — the main
  scanner treats the run as literal text and resumes after it, and the
  search does the same. The link `]`-search caches its end-of-input
  failures the same way. Backtick run positions are indexed by run
  length on first use, so code-span matching is a binary search: an
  unterminated run costs O(log m), not a scan to the end (distinct
  unterminated lengths used to cost ~N^1.5).

Risk accepted and mitigated by golden tests: any construct outside the
subset must render as text, never panic or silently drop content
(a "no content may be lost" test property is in the test plan).

Implemented simplifications (all degrade to plain text, never to lost
content): no lazy blockquote continuation; no indented four-space code
blocks; list siblings must match indent, marker kind and delimiter;
ordered lists honor the first item's number and then count sequentially
(GFM behavior); tabs expand to four-column stops at parse time; output
fences are normalized to backticks; tables may interrupt paragraphs, and
a table body ends at a blank line or another block start. CR and CRLF
line endings normalize to LF at parse time (a CR-only file would
otherwise parse as one giant paragraph). Newlines inside
code spans and image alt text become spaces: paragraph lines are joined
with `\n`, and a raw newline would split one logical output line. Container
nesting is capped at 128 levels: beyond the cap, quote and list-item
content degrades to literal paragraph text instead of recursing, so
deeply nested hostile input cannot overflow the stack.

---

## 7. Table rendering (the flagship feature)

`render/table.rs` implements this algorithm:

### 7.1 Parsing (`md/tables.rs`)

1. A table is a line whose next line is a *delimiter row*: cells matching
   `^:?-+:?$` (after trimming) with **exactly the same cell count** as the
   candidate header row. The delimiter row must contain a pipe: that keeps
   `text` followed by `---` a setext heading instead of a one-column
   table, which is the common case worth protecting.
2. Alignment per column from the delimiter: `:---` left, `---:` right,
   `:--:` center, `---` left (alignment is explicit-only; no numeric
   auto-align in v1).
3. Cell text is split on unescaped `|`: `\|` is a literal pipe inside a
   cell, `\\` a literal backslash, any other escape stays verbatim for
   the inline parser. Edge pipes are stripped only when unescaped (a row
   ending in `\|` keeps its pipe as content). Rows with too few cells are
   padded with empty cells; rows with too many merge the excess into the
   last cell — the grid stays rectangular without dropping content.
4. Every cell's text goes through the inline parser, so `**bold**` and
   `` `code` `` work inside cells.

### 7.2 Layout

Let `W` = available width (output width minus indent), `ncols` = column
count. Border overhead: `3·ncols + 1` for bordered styles (`| a | b |`
has 3 columns of overhead per column plus one edge); `2·(ncols − 1)` for
`--border none` (columns join with two spaces, no edges).

1. **Measure**: for each column, `nat[i]` = max display width of its
   rendered (unwrapped) cells, minimum 1.
2. **Fit test**: `sum(nat) ≤ W − overhead` → render as-is, pad to
   `nat[i]`, apply per-column alignment inside the cell box. Done —
   this is the common case.
3. **Shrink (water-filling)**: otherwise reduce column widths in
   proportion to their excess over a floor until the total fits, with
   `floor[i]` = longest unbreakable word in column `i`, capped at
   `budget/ncols` so no column starves the others — but never below the
   column's widest single character: a column narrower than one of its
   characters would emit that character on a line of its own and the grid
   would go ragged. Integer rounding can stall the proportional step;
   a fallback shaves the widest column above its floor.
4. **Wrap**: each cell's inline content is wrapped to its column's final
   width using the shared `width.rs` word-wrapper (breaks on spaces, then
   hyphens, then hard-splits; the fit check counts the pending space).
   Row height = max wrapped-line count among its cells; shorter cells pad
   with blank lines (alignment preserved). Header and body rows go
   through the same grid-row emitter.

**Documented edge**: when the budget cannot hold the borders plus one
column per cell (`budget < ncols`), or cannot hold every column at its
floor, every column is floored at its widest single character — the same
floor as step 3 — and the grid overflows the width rather than going
ragged or dropping content. Rectangularity is the invariant that never
bends; fit follows when it can.

### 7.3 Borders and output

- `--border utf8` (default): `┌─┬─┐ │ ├─┼─┤ └─┴─┘` grid, borders dimmed.
- `--border ascii`: `+--+ | +-+ +--+`, for maximum compatibility.
- `--border none`: column-aligned text only, columns joined with two
  spaces (nice for `less -S` and diffs); the header is separated from
  the body by a `────` rule (`----` with `--border ascii`).
- Header row is bold; body rows normal.
- Column separator cells keep one space padding each side in bordered
  modes, so content never touches a border character.

Worked examples live in `tests/golden/tables.*` (blessed by eye).

---

## 8. Terminal handling (`term.rs`, zero deps)

- **TTY detection**: `std::io::IsTerminal` (stable since 1.70, in std).
- **Width**:
  1. `--width` flag if given.
  2. On Unix: `ioctl(fd, TIOCGWINSZ)` via a hand-declared
     `extern "C" { fn ioctl(fd: i32, req: u64, ...) -> i32; }` and a
     local `#[repr(C)] struct Winsize { row: u16, col: u16, .. }`.
     `TIOCGWINSZ` is `0x40087468` on macOS, `0x5413` on Linux (`cfg!` on
     OS). This links against the libc that std already links; no crate.
  3. `$COLUMNS` env var (validated as a sane number).
  4. Fallback: 80.
  - Windows: v1 uses `$COLUMNS` / 80 fallback (documented); a proper
    `GetConsoleScreenBufferInfo` extern can be added later without design
    change.
- **Color policy**: color on iff (TTY) AND (`--color=always` OR
  (`--color=auto` AND not `NO_COLOR` AND `TERM != "dumb"`)). `--color=never`
  forces plain. Plain mode still aligns tables (width logic is
  independent of color).

---

## 9. Dependency policy

Rule: **a dependency must solve a problem that is expensive to get right
ourselves.** Audited candidates (measured with `cargo tree`, Dec 2026):

| Crate | What it gives | Transitive deps | Verdict |
|---|---|---|---|
| `unicode-width` 0.2 | Correct display width (CJK, emoji, combining marks) | **0** | **Accept — the one dependency** |
| `pulldown-cmark` 0.13 | CommonMark parser | 6 (bitflags, getopts, memchr, pulldown-cmark-escape, unicase → unicode-width) | Reject for v1 (see below) |
| `clap` | Arg parsing | many | Reject — 6 flags is a 200-line hand-rolled parser |
| `crossterm` / `termcolor` | ANSI / terminal | moderate | Reject — SGR emit is ~100 lines |
| `terminal_size` | winsize ioctl | libc | Reject — the extern "C" trick in §8 |
| `textwrap` | Word wrapping | unicode-width | Reject — the wrapper is ~80 lines on top of width.rs |
| `syntect` etc. | Syntax highlighting | heavy | Reject — non-goal (§1) |

### The `unicode-width` decision

Table alignment is the product. Correct alignment needs correct *display*
width, and East Asian Wide/Fullwidth ranges, combining marks, and emoji
width rules are exactly the kind of thing that is easy to believe you have
right and is silently wrong in production. `unicode-width` is the smallest
crate in the ecosystem that solves this properly: zero transitive
dependencies, tiny, stable, and it is already in pulldown-cmark's tree
anyway. If the project later insists on absolute zero, the escape hatch is
a local `width_fallback` (~200 lines of range tables) behind a feature
flag — but that is worse than carrying a 0-dep crate.

### The parser decision (`pulldown-cmark` vs hand-rolled)

`pulldown-cmark` is the industry-standard Rust Markdown parser and would be
the default choice for a *library*. For cat-md it fails the weight test:

- Its tree drags in 6 crates, including `getopts` — an argument-parsing
  crate leaking into a parsing library, which is exactly the kind of
  unearned weight the dependency rule exists to catch.
- We do not need CommonMark compliance (§1, §6); we need a well-behaved
  subset that we fully control (graceful degradation, table-cell hook
  points, no-content-loss guarantees).
- The subset parser is a few thousand well-tested lines — real work, but
  *our* work, with zero supply-chain surface, and every line earns its
  place.

**Decision: v1 ships with exactly one runtime dependency, `unicode-width`.**
If review prefers zero, we swap in the fallback (§9); if review prefers
spec compliance, we adopt pulldown-cmark and accept its tree — the
renderer side of this design is unchanged either way, because the AST in
§4 is the seam.

---

## 10. Testing strategy

- **Golden tests** (`tests/golden/*.md` → `*.plain.txt` / `*.color.txt`):
  the primary correctness tool. Two variants per case: plain (no color —
  easy to read diffs) and color (escapes compared exactly). A tiny
  in-repo harness runs them: `cargo test` compares rendered output to the
  expectation files; `BLESS=1 cargo test` rewrites them after visual
  review, never blindly. The harness also asserts no golden line exceeds
  the render width.
- **Sweep test** (`tests/table_sweep.rs`): table grids stay rectangular
  at every width from 20 to 200, in all border styles and with color on
  or off (measured with SGR escapes removed); a second sweep covers the
  absurdly narrow widths 1..=24, where the grid overflows the width
  (the §7.2 edge) but stays rectangular.
- **Property tests** (`tests/property.rs`): "no content is lost" — every
  alphanumeric token of the input (≥2 chars, after stripping markup the
  renderer transforms or drops: entities, image URLs, task markers)
  appears in the whitespace-filtered plain rendering, so hard-splits and
  cell padding rejoin; non-ASCII characters (which hard-split inside
  table cells and interleave across grid lines) are occurrence-counted
  instead. Also: no output line exceeds the configured width beyond the
  documented exceptions (verbatim code-fence and HTML-block lines; list
  markers at extreme narrow widths — §5), and a battery of hostile
  fragments (unterminated fences, broken entities, stray pipes, lone
  pipes, unclosed emphasis, deeply nested containers) degrades to
  literal text without panicking.
- **Unit tests**: width/wrap edge cases (CJK, emoji, combining marks via
  unicode-width; wide characters in columns narrower than themselves),
  delimiter-row detection, alignment parsing, water-filling shrink with
  floors, escape handling.

Eye test: golden outputs are blessed by eye (`BLESS=1 cargo test`, diff
reviewed), and visible behavior was checked in a real terminal via
`script -q /dev/null`.

CI (`.github/workflows/ci.yml`): `cargo fmt --check`,
`cargo clippy --all-targets -- -D warnings`, `cargo test`,
`cargo doc` with `RUSTDOCFLAGS=-D warnings`, on Ubuntu and macOS with
stable and the MSRV, `RUSTFLAGS=-D warnings` throughout. No other
tooling required.

---

## 11. Milestones

| # | Deliverable | Sketch |
|---|---|---|
| M0 | Skeleton: args, file/stdin IO, term/width detection, plain pass-through, ANSI module + golden harness | ~1 day |
| M1 | Block parser + renderer: paragraphs, headings (ATX/setext), hr, quotes, lists, code fences | ~2 days |
| M2 | Inline parser: emphasis, strong, strike, code spans, links, images, autolinks, entities | ~2 days |
| M3 | **Tables**: parsing, alignment, fit/water-fill/wrap layout, border styles, golden corpus | ~2–3 days |
| M4 | Polish: color policy, `--links`, wrapping edge cases, perf check on large files, README | ~1 day |

Each milestone ends with green golden tests; M3 is the review checkpoint
for the flagship feature. M0–M4 are implemented; the perf check measured
a 780 KB document (400 sections, 12 000 table rows) rendering in
~0.23 s in release mode — no streaming needed at this scale.

---

## 12. Risks and open questions

Risks:

1. **Inline-parser ambiguity** (`*`/`_` nesting, list markers inside
   emphasis). Mitigation: degrade-to-literal policy + golden tests; we
   accept non-CommonMark output on pathological inputs.
2. **CJK/emoji width bugs** — mitigated by `unicode-width` and by the
   rectangular-grid width sweep in tests.
3. **Wrapping inside narrow columns** produces ugly hyphenless splits for
   long URLs/words; acceptable, hard-split is documented.
4. **Scope creep toward a browser** (footnotes, TOC, highlighting) —
   guarded by the non-goals list; each would need a §9-style weight
   justification.

Open questions for review:

1. **Default border style**: `utf8` (prettier, needs a UTF-8 locale) vs
   `ascii` (bulletproof). Current pick: utf8, with `--border ascii`.
2. **Default link behavior**: text-only (styled) vs text + URL always.
   Current pick: text-only, `--links raw` for URLs — matches how terminals
   are usually used, keeps output narrow.
3. **Numeric-column auto-alignment** (right-align columns that look
   numeric when no explicit alignment given): cut from v1; worth it?
4. **Windows support in v1** or documented-as-later (width via env var
   only)? Current pick: documented-as-later.
5. Confirm the single `unicode-width` dependency is acceptable under the
   "as low as possible" rule, or mandate the zero-dep fallback.