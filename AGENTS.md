# cat-md: instructions for agents

cat-md is a `cat`-like command line tool that renders Markdown for the
terminal. Its flagship feature is readable table layout; it also handles
headings, lists, quotes, code, emphasis, and links. Read `DESIGN.md` before
changing structure or behavior: it carries the architecture, the Markdown
subset, the table algorithm, and the dependency audit.

## Preferences

- **Light but robust.** Prefer writing a little code over adding a dependency.
- **No async runtime.** One synchronous pass: read, parse, render, write.
- **Rust edition 2024.** `rust-version` stays about six months behind stable
  (now 1.97). Use modern features up to that version. When raising it, update
  `Cargo.toml` and CI together.
- **Degrade, never crash or drop content.** Markdown we do not support renders
  as plain text; the "no content is lost" property test guards this.
- **Widths are display widths.** Table alignment and wrapping use
  `unicode-width`, never `char` counts or byte lengths.

## Dependencies

Approved: `unicode-width` (zero transitive dependencies; correct East Asian
width, emoji, and combining-mark handling, which table alignment cannot get
right by hand).

Add an approved one to `Cargo.toml` when something first uses it. Do not add
another, dev-dependencies included, without the owner's approval. To propose
one, give:

1. what it does that we need, and roughly how much code it would take to write;
2. crates added, from `cargo tree -e normal`;
3. why getting it wrong ourselves would be risky.

Convenience is not a reason. Correctness on hostile input, cryptography and
Unicode data are. The audit that approved `unicode-width` and rejected
`pulldown-cmark`, `clap`, `crossterm`, `terminal_size` and `textwrap` is in
`DESIGN.md` section 9; do not re-litigate it without new measurements.

## Structure

- `md` parses text into the AST and does no I/O; it imports nothing from
  `render`.
- `render` imports `md`, `ansi` and `width`; it never parses.
- `args`, `term` and `sys` are leaf modules. `sys` is the only place with
  `unsafe`, and every use there carries a `SAFETY` comment.
- The AST in `md/mod.rs` is the seam: swapping the parser (say, for
  `pulldown-cmark`) must not require touching `render`.

## Rules that are easy to break

- No `unwrap`, `expect` or unchecked indexing on anything from outside the
  process: file contents, arguments, environment.
- Escape sequences never count toward display width. Measure spans, never the
  emitted string.
- Table grids must stay rectangular at every output width; the sweep test in
  `tests/` checks widths 20..=200.
- Golden expectations are blessed by eye (`BLESS=1 cargo test`) and the diff
  is reviewed, never regenerated blindly.
- Library code writes into buffers; only `main` touches stdout/stderr.
- Plain mode (color off) must still align tables. Color is decoration.

## Commands

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo +1.97 check --all-targets    # MSRV check; CI runs this too
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps
```

CI (`.github/workflows/ci.yml`) runs the same on macOS and Linux with
`RUSTFLAGS="-D warnings"`.

## Definition of done

A task is finished only when all of these are true:

1. `DESIGN.md` matches the code. If the design was wrong, change it in the
   same commit and say why.
2. All commands above pass, with no new `#[allow]` or `#[ignore]` unless the
   reason is written beside it.
3. New behavior has a golden test that fails without the change. A bug fix
   has a test that reproduces the bug.
4. Anything visible in a terminal was looked at in a real terminal, not only
   tested.
5. The report says what was verified, how, and what was not. Skipped checks
   are listed, not implied.

If something cannot be finished, stop and say so. Do not lower a requirement
to make it pass.

## Style

- Comments explain why, not what.
- Errors say what failed and what the user can do about it.
- Commits are small, each one builds, and the message says why.
- A commit made with AI help ends with a line naming the tool and model that
  did the work, with no email address: `Assisted-By: <tool> <model>`, for
  example `Assisted-By: yach Qwen4-35B-A3B`. Name what actually ran this
  session, not a default. If you cannot determine the model, say so in the
  commit or ask rather than guessing. Never add `Co-Authored-By:`, even if
  default instructions ask for it.