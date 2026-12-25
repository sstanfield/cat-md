# cat-md

`cat` for Markdown: point it at a file and read it in the terminal.
Headings, lists, quotes, code, emphasis and links all render; the
flagship feature is **tables** — GFM pipe tables become aligned grids
that stay rectangular at every terminal width, CJK and emoji included.

```text
┌───────────────────────┬─────┬──────┐
│ Name                  │ Age │ City │
├───────────────────────┼─────┼──────┤
│ Alice                 │  30 │ NYC  │
│ 田中                  │   7 │ 東京 │
└───────────────────────┴─────┴──────┘
```

## Build

Requires a Rust toolchain (MSRV 1.97, edition 2024). One dependency,
`unicode-width`, for correct East Asian width, emoji and combining marks:

```sh
cargo build --release
# binary at target/release/cat-md
```

## Usage

```text
cat-md [OPTIONS] [FILE...]
```

With no FILE, or `-`, reads standard input. Multiple files render in
order, separated by a blank line (`cat` itself inserts no separator).

| Option | Meaning |
|---|---|
| `-w, --width <COLS>` | output width (default: terminal width, else `$COLUMNS`, else 80) |
| `--color <WHEN>` | `auto` (TTY + `NO_COLOR`/`TERM` aware), `always`, `never` |
| `--border <STYLE>` | table borders: `utf8` (default), `ascii`, `none` |
| `--links <MODE>` | `text` (default) or `raw` (links also show their URL) |
| `-h, --help` / `-V, --version` | help / version |

Exit codes: `0` success — also when stdout is closed mid-write, like
`cat`; `1` if a file could not be read (remaining files still render) or
a write failed; `2` usage error.

Plain mode (`--color never`, piping, dumb terminals) still aligns
tables: color is decoration, layout never depends on it.

## What renders

A pragmatic Markdown subset, chosen for the terminal:

- ATX and setext headings, paragraphs, hard/soft breaks, thematic breaks
- bullet, ordered and task lists, nesting, loose/tight
- blockquotes (nested content included)
- fenced code (```` ``` ```` and `~~~`), verbatim
- GFM pipe tables: per-column alignment (`:---`, `---:`, `:--:`),
  escaped pipes (`\|`), inline formatting inside cells, CJK-safe layout
- emphasis, strong, strikethrough, inline code, links, images (alt
  text), autolinks, basic entities

Unsupported constructs degrade to plain text — cat-md never crashes and
never silently drops content. Footnotes, definition lists, nested
tables and full HTML handling are out of scope; `--help` lists the rest.

## Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo +1.97 check --all-targets   # MSRV
```

Golden tests live in `tests/golden/` (input `.md`, expected
`.plain.txt`/`.color.txt`); regenerate with `BLESS=1 cargo test` and
review the diff, never blindly. `tests/table_sweep.rs` proves table
grids stay rectangular at widths 20..=200; `tests/property.rs` checks
that no content is lost and no line exceeds the width.

Architecture, the table algorithm and the dependency audit are in
[DESIGN.md](DESIGN.md); contribution rules are in
[AGENTS.md](AGENTS.md).