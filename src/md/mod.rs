//! The Markdown AST and the parse entry point (DESIGN.md section 4).
//!
//! The AST is the seam between parsing and rendering: swapping the parser
//! must not require touching `render` (AGENTS.md, Structure).

pub mod block;
pub mod inline;
pub mod tables;

/// A whole parsed document.
#[derive(Debug)]
pub struct Document {
    pub blocks: Vec<Block>,
}

#[derive(Debug)]
pub enum Block {
    Heading {
        level: u8,
        inline: Vec<Inline>,
    },
    Paragraph {
        inline: Vec<Inline>,
    },
    /// Fenced code, verbatim. Tabs are expanded to spaces at parse time,
    /// so every later width calculation sees plain columns.
    CodeFence {
        lang: Option<String>,
        code: String,
    },
    /// Raw HTML, rendered dimmed; never interpreted.
    HtmlBlock {
        text: String,
    },
    ThematicBreak,
    Quote {
        blocks: Vec<Block>,
    },
    List {
        items: Vec<ListItem>,
        ordered: bool,
        /// First item's number; rendering counts on from it.
        start: u32,
        /// A blank line between items (or inside one): items render
        /// separated by blank lines.
        loose: bool,
    },
    Table {
        header: Vec<Cell>,
        align: Vec<Align>,
        rows: Vec<Vec<Cell>>,
    },
}

#[derive(Debug)]
pub struct ListItem {
    /// `- [ ]` / `- [x]` state, when the item's first line started with
    /// a task marker.
    pub tasks: Option<TaskState>,
    pub blocks: Vec<Block>,
    /// The source had blank lines inside this item: its blocks render
    /// separated by blank lines. Tight items render adjacent.
    pub spaced: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    Open,
    Done,
}

/// Table cell alignment, from the delimiter row (`:---`, `---:`, `:--:`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug)]
pub struct Cell {
    pub inline: Vec<Inline>,
}

#[derive(Debug)]
pub enum Inline {
    /// Unescaped text.
    Text {
        text: String,
    },
    /// Newline in the source; renders as a space (the paragraph rewraps).
    SoftBreak,
    /// Forced newline: two trailing spaces or a trailing backslash.
    HardBreak,
    Strong {
        inline: Vec<Inline>,
    },
    Emphasis {
        inline: Vec<Inline>,
    },
    Strike {
        inline: Vec<Inline>,
    },
    /// Verbatim inline code.
    CodeSpan {
        text: String,
    },
    Link {
        inline: Vec<Inline>,
        url: String,
        title: Option<String>,
    },
    /// Rendered as its alt text; a terminal has no images.
    Image {
        alt: String,
    },
    /// `<https://…>` autolink.
    AutoLink {
        url: String,
    },
}

/// Parse Markdown text into a document.
pub fn parse(text: &str) -> Document {
    block::parse(text)
}
