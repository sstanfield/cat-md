# Code Review: cat-md crate (full-crate review, post-M4)

Date: 2026-12-24
Scope: all of `src/` (main.rs, lib.rs, args.rs, term.rs, sys.rs, ansi.rs,
width.rs, md/{mod,block,inline,tables}.rs, render/{mod,blocks,table}.rs),
`tests/` (golden.rs, table_sweep.rs, property.rs), Cargo.toml, DESIGN.md
contracts. Empirical probes were run against the release binary.

## Summary

The crate is well-structured and the happy paths are solid, but hostile
input violates the core "degrade, never crash" contract: deeply nested
containers crash the process, and two scanner patterns are quadratic in
input size. Several layout bugs break the width/alignment contract on
valid input (quotes, nested lists, newlines inside code spans).

Verification stats: all 15 findings were verified before fixing, against
the release binary or with a pre-fix test: 14 reproduced (finding 15 with
a corrected mechanism — it emitted a raw NUL byte, not literal text),
1 refuted (finding 11: no 32-bit big-endian target exists or is supported).
Status as of 2026-12-24: 14 fixed, 1 refuted, 0 pending.

| # | Title | Severity | Category | Status |
|---|-------|----------|----------|--------|
| 1 | Stack overflow crash on deeply nested quotes/lists | High | Bugs / resource exhaustion | fixed (2026-12-24) |
| 2 | Quadratic scan in emphasis `find_closer` hangs on adversarial input | High | Bugs / resource exhaustion | fixed (2026-12-24) |
| 3 | Quadratic scan in link `]`-search hangs on bracket-heavy input | High | Bugs / resource exhaustion | fixed (2026-12-24) |
| 4 | Blockquote content overflows the width by the gutter (2 cols, more inside lists) | Medium | Bugs | fixed (2026-12-24) |
| 5 | Nested-list markers duplicate/compound when a list is an item's first block | Medium | Bugs | fixed (2026-12-24) |
| 6 | Raw newlines survive inside code spans and image alt text | Medium | Bugs | fixed (2026-12-24) |
| 7 | Thematic break ignores indent and can exceed the width | Low | Bugs | fixed (2026-12-24) |
| 8 | Verbatim long lines in code fences/HTML blocks violate the width contract (undocumented) | Low | Architecture / docs | fixed (2026-12-24) |
| 9 | `strike` mis-pairs closers in runs of 3+ tildes (GFM deviation) | Low | Bugs | fixed (2026-12-24) |
| 10 | `shrink` subtraction relies on an unenforced invariant | Informational | Error handling | fixed (2026-12-24) |
| 11 | `ioctl` request declared `u64` — wrong width on 32-bit non-Little-Endian | Informational | Memory & Safety | refuted (2026-12-24) |
| 12 | Ordered-list number arithmetic `start + index as u32` can overflow | Informational | Bugs | fixed (2026-12-24) |
| 13 | CR-only line endings are not recognized as line breaks | Informational | Bugs | fixed (2026-12-24) |
| 14 | Dead `items.is_empty()` branch in `parse_list` | Informational | Optimization | fixed (2026-12-24) |
| 15 | `&#0;` renders literally instead of U+FFFD (CommonMark deviation) | Informational | Bugs | fixed (2026-12-24) |

## Findings

### 1. Stack overflow crash on deeply nested quotes/lists
- **Status**: fixed — reproduced (exit 134 on 20 000-level quotes and
  lists, both in the release binary and a unit test). Fix: `MAX_NESTING`
  cap of 128 in `src/md/block.rs`; beyond it, quote/item content degrades
  to literal paragraph text. Test: `deep_nesting_degrades_without_crashing`
  (tests/property.rs) aborted with SIGABRT before the fix.
- **Severity (initial)**: High
- **Category**: Bugs / resource exhaustion
- **Location**: `src/md/block.rs:188` (`parse_quote`), `src/md/block.rs:278` (`parse_item`)
- **Claim**: `parse_quote` and `parse_item` recurse once per nesting level with
  no depth limit. A file with `> ` repeated ~20000 times (or `- ` repeated
  ~20000 times) exhausts the stack: the process aborts with SIGABRT
  (exit 134) instead of degrading. Measured on macOS (8 MB stack): 10000
  levels OK, 20000 levels aborts; `> `×50000 and `- `×20000 both abort.
  AGENTS.md: "Degrade, never crash or drop content."
- **Key Question**: Can a crafted or corrupted Markdown file crash cat-md
  via parser recursion depth?
- **Relevant Files**: `src/md/block.rs` (parse_quote, parse_item, Parser struct)
- **Source**: yach review

### 2. Quadratic scan in emphasis `find_closer` hangs on adversarial input
- **Status**: fixed — reproduced (`*a `×50 000 = 6.0 s; new test timed
  out at 5 s on 600 KB). Fix: `Scanner::no_closer` caches the smallest
  start position whose full scan reached end of input without a closer;
  later openers scan suffixes of that region, so the rescan is skipped
  (sound because the main scanner never opens emphasis inside a consumed
  code span). Scans ending at an unterminated code span are not cached.
  Test: `unclosed_emphasis_runs_do_not_go_quadratic` (src/md/inline.rs).
  After the fix the 150 KB probe renders in 0.16 s.
- **Severity (initial)**: High
- **Category**: Bugs / resource exhaustion
- **Location**: `src/md/inline.rs:242` (`find_closer`), called from `emphasis` at :192
- **Claim**: Every `*`/`_` run that opens emphasis triggers a full forward
  scan for a closer; when no valid closer exists, the scan examines the
  entire remainder, and the scanner then retries at every following run.
  Measured: `*a ` × 50 000 (150 KB) renders in 6.0 s; × 200 000 (600 KB)
  in 99 s (4× input → 16.5× time). A ~1 MB file would take minutes: an
  effective denial-of-service on hostile input.
- **Key Question**: Is emphasis closing-scan time O(n²) in the number of
  delimiter runs, and can a reasonable-size file hang the tool?
- **Relevant Files**: `src/md/inline.rs` (find_closer, emphasis, Scanner)
- **Source**: yach review

### 3. Quadratic scan in link `]`-search hangs on bracket-heavy input
- **Status**: fixed — reproduced (`[`×60 000 = 0.87 s; new test timed
  out at 5 s on 200 000). Fix: `Scanner::no_rb` caches the smallest
  text start whose `]`-search reached end of input; later searches cover
  suffixes of that region and fail too. Sound because every search starts
  right after a `[` (never after a backslash), so no escape pair
  straddles a search start. Test:
  `unclosed_link_brackets_do_not_go_quadratic` (src/md/inline.rs);
  the 60 KB probe now renders in 0.15 s.
- **Severity (initial)**: High
- **Category**: Bugs / resource exhaustion
- **Location**: `src/md/inline.rs:331` (`link`), rb-search loop at :344-352
- **Claim**: Every `[` scans forward for an unescaped `]`; with no `]`
  present the scan reaches the end, fails, and the scanner retries at the
  next `[`. Measured: `[` × 60 000 renders in 0.87 s; × 120 000 in 3.46 s
  (quadratic). Same class as finding 2, smaller constant.
- **Key Question**: Is link text search O(n²) in the number of `[` with no
  `]`, and can a reasonable-size file hang the tool?
- **Relevant Files**: `src/md/inline.rs` (link)
- **Source**: yach review

### 4. Blockquote content overflows the width by the gutter
- **Status**: fixed — reproduced (probe: 41 columns at width 40; new
  golden case `tests/golden/quote_wrap.md` failed the harness width
  assertion at 82 > 80 before the fix). Fix: `render_quote` renders its
  inner blocks with an `Opts` width reduced by indent + 2 (the gutter),
  so prefixed lines stay inside the width; nesting and list indent
  compound correctly. Golden blessed and reviewed by eye; existing
  goldens unchanged (their quotes do not wrap at 80).
- **Severity (initial)**: Medium
- **Category**: Bugs
- **Location**: `src/render/blocks.rs:147` (`render_quote`)
- **Claim**: `render_quote` renders inner blocks with `ctx.under(0, …)`
  (wrapping at the full width) and then prefixes every line with the
  2-column gutter `▏ `. Wrapped quote lines therefore render at
  width + 2; inside a list the overflow grows with the indent (measured:
  width 40 → quote lines 41; quote inside a list at indent 2 → 43).
  AGENTS.md: "Table grids must stay rectangular"; the width contract is
  broken for all blockquote content that wraps.
- **Key Question**: Do blockquote lines exceed the configured width when
  their content wraps?
- **Relevant Files**: `src/render/blocks.rs` (render_quote, Ctx::avail, push_lines)
- **Source**: yach review

### 5. Nested-list markers duplicate/compound when a list is an item's first block
- **Status**: fixed — reproduced (`- - x` rendered `•   ◦ x`; 15 levels
  rendered 244 columns at width 80; new golden case
  `tests/golden/nested_lists.md` failed the harness width assertion).
  Fix: `render_list`'s first-line handling now replaces exactly the
  leading `ctx.indent + mw` columns of the first span (plain) with the
  indent+marker span, keeping whatever follows in the same span — the
  inner list's marker survives instead of the indents compounding.
  Width-preserving, so continuation lines still align. Golden blessed
  and reviewed by eye; existing goldens unchanged.
- **Severity (initial)**: Medium
- **Category**: Bugs
- **Location**: `src/render/blocks.rs:200-220` (`render_list`, `is_indent` check at :208)
- **Claim**: The first-line marker replacement requires the content's
  first span to be *exactly* `" ".repeat(ctx.indent + mw)`. When the item's
  first block is itself a list, that first span is `indent + marker`
  (e.g. `"  ◦ "`), the check fails, and the outer marker is prepended
  without removing the inner indent: `- - x` renders `•   ◦ x` (inner
  marker at column 4, expected 2). The effect compounds per level: 15
  levels of `- ` nesting render a 241-column line at width 40.
- **Key Question**: Do nested lists whose first block is another list
  render with duplicated markers and compounding width?
- **Relevant Files**: `src/render/blocks.rs` (render_list)
- **Source**: yach review

### 6. Raw newlines survive inside code spans and image alt text
- **Status**: fixed — reproduced (probe: ``para `a\nb` end`` emitted a
  raw `\n` mid-line; unit test failed before the fix). Fix: `code_span`
  converts source newlines to spaces (CommonMark), and image alt text
  gets the same treatment; link text is unaffected (it goes through the
  inline parser, where newlines are soft breaks). Test:
  `newlines_in_code_spans_and_alt_become_spaces` (src/md/inline.rs)
  plus an appended `tests/golden/inline.md` case (blessed, append-only
  diff reviewed).
- **Severity (initial)**: Medium
- **Category**: Bugs
- **Location**: `src/md/inline.rs:160` (`code_span`), `src/md/inline.rs:422-426` (image alt)
- **Claim**: Paragraph text is joined with `\n` before `parse_inlines`.
  A code span whose content contains that newline keeps it verbatim
  (`CodeSpan { text }`), and an image alt does the same; the renderer
  emits the raw `\n` mid-line. Measured: ``para `a\nb` end`` and
  `![a\nb](u)` both produce output containing a stray newline inside one
  logical line, corrupting the line structure (pipes, goldens, width
  accounting — `str_width` counts `\n` as 0, so the width check passes).
  CommonMark converts newlines in code spans to spaces.
- **Key Question**: Can valid Markdown produce output lines containing
  embedded newlines that split a logical line?
- **Relevant Files**: `src/md/inline.rs` (code_span, link/image alt), `src/render/blocks.rs` (push_inlines)
- **Source**: yach review

### 7. Thematic break ignores indent and can exceed the width
- **Status**: fixed — reproduced (probe: 48 columns at width 40 with
  indent 28; new test `thematic_breaks_respect_indent` failed at 48 > 40).
  Fix: `render_thematic_break` derives the rule length from `ctx.avail()`
  (width minus indent) instead of the full width. Top-level rules are
  unchanged, so goldens did not move. Test: tests/property.rs.
- **Severity (initial)**: Low
- **Category**: Bugs
- **Location**: `src/render/blocks.rs:132-145` (`render_thematic_break`)
- **Claim**: The rule length is `ctx.opts.width / 2`, not derived from
  `ctx.avail()`, and `push_lines` then adds `ctx.indent`. A thematic
  break inside a deeply nested list renders `indent + width/2` columns:
  measured 50 columns at width 40 with indent 30.
- **Key Question**: Can a thematic break at nonzero indent exceed the
  configured width?
- **Relevant Files**: `src/render/blocks.rs` (render_thematic_break, Ctx::avail, push_lines)
- **Source**: yach review

### 8. Verbatim long lines in code fences/HTML blocks violate the width contract (undocumented)
- **Status**: fixed (documentation only, as directed) — reproduced
  (probe: a 100-column fence line at width 40; the behaviour is
  deliberate, the gap was that nothing documented it). Fix: DESIGN.md
  §5 now states the verbatim-content exception (and §10 qualifies the
  width property), with matching comments in `render_code_fence` /
  `render_html_block` and in tests/property.rs. Code lines are not cut:
  wrapping or truncating them would corrupt or lose content. No test
  needed — no behaviour change.
- **Severity (initial)**: Low
- **Category**: Architecture / docs
- **Location**: `src/render/blocks.rs:110` (`render_code_fence`), `:126` (`render_html_block`)
- **Claim**: Code fence and HTML block lines are emitted verbatim; a line
  longer than the width exceeds it. This is a deliberate trade (wrapping
  or truncating code would corrupt or lose content), but neither DESIGN.md
  nor the property test states the exception, and DESIGN.md §10 currently
  claims "no output line exceeds the configured width" without qualification.
- **Key Question**: Is the verbatim-content exception to the width
  contract documented anywhere?
- **Relevant Files**: `src/render/blocks.rs`, `DESIGN.md` §5/§10, `tests/property.rs`
- **Source**: yach review

### 9. `strike` mis-pairs closers in runs of 3+ tildes
- **Status**: fixed — reproduced by code inspection and a structural
  unit test (`~~a~~~` parsed as `Strike("a~")` before the fix; the
  terminal output is byte-identical either way, which is why the test
  asserts AST structure, not rendering). Fix: `strike`'s closer search
  accepts runs of 2+ tildes and consumes only two, leaving the
  remainder of a longer run to the main scan (GFM pairs the shortest
  closer). `~~~a~~~` keeps its literal rendering. Test:
  `strike_closes_at_the_shortest_run` (src/md/inline.rs).
- **Severity (initial)**: Low
- **Category**: Bugs
- **Location**: `src/md/inline.rs:299-326` (`strike`)
- **Claim**: The closer search requires a run of exactly 2 tildes. In
  `~~a~~~` the run of 3 is skipped, then the run of 2 starting one
  character later closes, yielding strike("a~") instead of GFM's
  strike("a") + literal "~". Content is preserved (no loss), but the
  parse deviates from GFM.
- **Key Question**: Does `~~a~~~` render as `<s>a~</s>` instead of `<s>a</s>~`?
- **Relevant Files**: `src/md/inline.rs` (strike)
- **Source**: yach review

### 10. `shrink` subtraction relies on an unenforced invariant
- **Status**: fixed — reproduced at unit level: a contract-breaking call
  (`widths` [5, 2] against `floors` [3, 3]) panicked with
  "attempt to subtract with overflow" at src/render/table.rs:369 before
  the fix. Fix: `saturating_sub`, so a broken invariant degrades (the
  below-floor column gets no cut) instead of panicking in debug or
  wrapping in release. The invariant still holds on every render path;
  this only removes the panic hazard. Test:
  `shrink_tolerates_a_column_below_its_floor` (src/render/table.rs).
- **Severity (initial)**: Informational
- **Category**: Error handling
- **Location**: `src/render/table.rs:369` (`*w - floors[i]`)
- **Claim**: The subtraction assumes `widths[i] >= floors[i]`. The
  invariant holds (floors derive from the same content as natural widths,
  and shrink never cuts below a floor), but a future change that breaks
  it would panic in release mode (usize underflow panics only in debug;
  in release it wraps). `saturating_sub` would make it structurally safe.
- **Key Question**: Is the invariant `widths[i] >= floors[i]` maintained
  on every path into the subtraction?
- **Relevant Files**: `src/render/table.rs` (shrink, floors, render_table)
- **Source**: yach review

### 11. `ioctl` request declared `u64` — wrong width on 32-bit non-LE
- **Status**: refuted (no affected target; code left unchanged) — the
  declaration mismatch is real by inspection (`src/sys.rs` declares the
  request as `u64`, the C prototype is `unsigned long`), but the failure
  mode cannot be reproduced on any platform we can test or support:
  it needs a 32-bit big-endian Unix target, and no such target exists in
  `rustup target list --installed` or in CI (Ubuntu and macOS, both
  64-bit little-endian, where `unsigned long` is 8 bytes and the
  declaration is exactly right). The report itself notes no realistic
  target is affected, and failure degrades gracefully (`$COLUMNS`, then
  80) even on the hypothetical platform. Per the fix protocol (no
  unreproducible code changes), `sys.rs` and DESIGN.md section 8 keep
  the current declaration.
- **Severity (initial)**: Informational
- **Category**: Memory & Safety
- **Location**: `src/sys.rs:47-48`
- **Claim**: The extern `ioctl` declares the request as `u64`. On 32-bit
  platforms `unsigned long` is 32 bits; on little-endian targets the low
  32 bits land correctly by layout luck, but on a big-endian 32-bit
  target the kernel would read 0 and the call would fail (graceful
  fallback to `$COLUMNS`/80). No realistic target platform is affected.
- **Key Question**: Does the declared argument width match the C ABI on
  all supported platforms?
- **Relevant Files**: `src/sys.rs`
- **Source**: yach review

### 12. Ordered-list number arithmetic `start + index as u32` can overflow
- **Status**: fixed — not reachable from real input (a single list would
  need over four billion items), so the reproduction is at unit level:
  a new test calling `list_marker_text` with `start = u32::MAX` panicked
  with an overflow at src/render/blocks.rs:281 before the fix. Fix:
  `saturating_add`. Test:
  `ordered_marker_saturates_instead_of_overflowing` (src/render/blocks.rs).
- **Severity (initial)**: Informational
- **Category**: Bugs
- **Location**: `src/render/blocks.rs:244` (`list_marker_text`)
- **Claim**: `start + index as u32` would overflow (debug panic, release
  wrap) only with >4 billion items in one list — unreachable in
  practice, but `saturating_add` costs nothing.
- **Key Question**: Is the addition reachable with overflowing values?
- **Relevant Files**: `src/render/blocks.rs` (list_marker_text), `src/md/block.rs` (Marker.number)
- **Source**: yach review

### 13. CR-only line endings are not recognized as line breaks
- **Status**: fixed — reproduced (unit test: `parse("a\rb\r\nc")` gave
  `Text("a\rb")` with one soft break instead of two; a release-binary
  probe emitted the raw `\r`). Fix: `parse` normalizes CRLF and lone CR
  to LF before splitting (only pays the copy when a `\r` is present).
  Test: `cr_only_endings_split_lines` (src/md/block.rs); verified in
  the release binary (`printf 'a\rb\r\rcc'`).
- **Severity (initial)**: Informational
- **Category**: Bugs
- **Location**: `src/md/block.rs:23` (`parse`, via `str::lines`)
- **Claim**: `str::lines` splits on `\n` only. A file with CR-only line
  endings (classic Mac) becomes one giant line/paragraph. Content is
  preserved (degrades), but layout is wrong. CRLF is handled correctly.
- **Key Question**: Does a CR-only file parse as a single paragraph?
- **Relevant Files**: `src/md/block.rs` (parse, expand_tabs)
- **Source**: yach review

### 14. Dead `items.is_empty()` branch in `parse_list`
- **Status**: fixed (dead code removed) — verified dead by inspection,
  not by test: `parse_list` has a single caller, entered only when the
  current line matched a list marker; the loop's first iteration always
  takes that marker (`same_kind` against itself), and `parse_item`'s
  only failure path is a `None` peek that cannot happen there, so it
  always yields one item. The branch could never fire, so no behavioural
  test exists for it; removal is behaviour-neutral (and even a hypothetical
  empty `items` would render to nothing). The invariant is now stated in
  a comment beside the return.
- **Severity (initial)**: Informational
- **Category**: Optimization
- **Location**: `src/md/block.rs:264`
- **Claim**: `parse_list` is only entered when `list_marker(line)` matched
  the first line, and `parse_item` always consumes that line, so
  `items` is never empty when the check runs. Harmless; the branch reads
  as if it were reachable.
- **Key Question**: Is there an input for which `parse_list` returns `None`
  via this branch?
- **Relevant Files**: `src/md/block.rs` (parse_list, parse_item)
- **Source**: yach review

### 15. `&#0;` renders literally instead of U+FFFD
- **Status**: fixed — but the report's mechanism was **wrong**: reproduced
  the test and found `char::from_u32(0)` is `Some('\0')`, not `None`, so
  `&#0;` did not fall through to literal text — it emitted a raw NUL byte
  into the output (worse than claimed; the CommonMark deviation was real).
  Fix: `entity` maps a value of 0 — which also covers a number too large
  for `u32`, folded into the same `unwrap_or(0)` sentinel — to U+FFFD;
  surrogates stay literal as before. Tests:
  `nul_entity_decodes_to_replacement_char` (src/md/inline.rs) failed
  with `left: "\0"` before the fix; a release-binary probe now emits
  `EF BF BD`.
- **Severity (initial)**: Informational
- **Category**: Bugs
- **Location**: `src/md/inline.rs:489-497` (`entity`)
- **Claim**: `char::from_u32(0)` is `None`, so `&#0;` falls through to
  literal text. CommonMark replaces NUL with U+FFFD. Degrades safely;
  cosmetic deviation only.
- **Key Question**: Does `&#0;` decode to U+FFFD as CommonMark requires?
- **Relevant Files**: `src/md/inline.rs` (entity)
- **Source**: yach review