//! Terminal facts: is stdout a TTY, how wide is it, may we color.
//! Zero dependencies: `IsTerminal` is in std and the winsize ioctl lives
//! in [`crate::sys`].

use std::io::IsTerminal;

use crate::args::ColorWhen;
use crate::sys;

/// Width used when nothing else is known.
pub const DEFAULT_WIDTH: u16 = 80;

pub fn stdout_is_tty() -> bool {
    std::io::stdout().is_terminal()
}

/// Terminal width from the kernel, else `$COLUMNS`, else `None`.
///
/// Order matters: the ioctl only succeeds when stdout is a real terminal,
/// so piping to `less` falls through to `$COLUMNS` and then the default.
pub fn detected_width() -> Option<u16> {
    #[cfg(unix)]
    {
        // fd 1 is stdout by POSIX convention.
        if let Some((cols, _rows)) = sys::window_size(1) {
            return Some(cols);
        }
    }
    columns_from_env()
}

fn columns_from_env() -> Option<u16> {
    let raw = std::env::var("COLUMNS").ok()?;
    let cols: u16 = raw.trim().parse().ok()?;
    (cols > 0).then_some(cols)
}

/// `--width` flag, then detection, then [`DEFAULT_WIDTH`].
pub fn effective_width(explicit: Option<u16>) -> u16 {
    explicit.or_else(detected_width).unwrap_or(DEFAULT_WIDTH)
}

/// Color policy (DESIGN.md section 8): color only on a TTY, and never when
/// `NO_COLOR` is set or `TERM=dumb`, unless `--color` says otherwise.
pub fn color_enabled(when: ColorWhen) -> bool {
    match when {
        ColorWhen::Never => false,
        ColorWhen::Always => true,
        ColorWhen::Auto => {
            stdout_is_tty()
                && std::env::var_os("NO_COLOR").is_none()
                && std::env::var("TERM").map(|t| t != "dumb").unwrap_or(true)
        }
    }
}
