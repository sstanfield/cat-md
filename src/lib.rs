//! cat-md renders Markdown for the terminal. See `DESIGN.md` for the
//! architecture and `AGENTS.md` for the rules this crate follows.

pub mod ansi;
pub mod args;
pub mod md;
pub mod render;
pub mod sys;
pub mod term;
pub mod width;
