# Tables

Alignment comes from the delimiter row: left, center, right.

| Left | Center | Right |
|:-----|:------:|------:|
| a | b | c |
| longer text | x | 12345 |
| 日本語のテキスト | 中央 | 🦀 |

Cells hold **bold**, `code`, and a \| escaped pipe.

| Tool | Purpose |
|------|---------|
| **unicode-width** | display widths: CJK, emoji, combining marks |
| `wrap_spans` | greedy wrap of styled spans |

A wide table wraps instead of overflowing:

| Column | Value |
|--------|-------|
| The quick brown fox jumps over the lazy dog and keeps running north | 42 |
| Short | 7 |

Header only, no body rows:

| Key | Value |
|-----|-------|