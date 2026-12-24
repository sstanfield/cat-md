//! Raw OS interfaces. The only module allowed to contain `unsafe`; every
//! use carries a `SAFETY` comment (AGENTS.md, Structure).

/// `struct winsize` as defined by `<sys/ioctl.h>` / `<termios.h>`.
#[repr(C)]
#[derive(Default)]
struct Winsize {
    rows: u16,
    cols: u16,
    xpixel: u16,
    ypixel: u16,
}

/// Query the window size of file descriptor `fd`, as `(cols, rows)`.
///
/// Returns `None` when `fd` is not a terminal or the query fails; callers
/// fall back to `$COLUMNS` and then to a default width.
///
/// This replaces the `terminal_size` crate: the ioctl itself is a few
/// lines against the libc that `std` already links (DESIGN.md section 8).
#[cfg(unix)]
pub fn window_size(fd: i32) -> Option<(u16, u16)> {
    // TIOCGWINSZ is platform-specific. The macOS value was verified
    // against `<sys/ioctl.h>` on darwin; 0x5413 is the Linux generic one.
    #[cfg(target_os = "macos")]
    const TIOCGWINSZ: u64 = 0x40087468;
    #[cfg(not(target_os = "macos"))]
    const TIOCGWINSZ: u64 = 0x5413;

    let mut ws = Winsize::default();
    // SAFETY: `ioctl` is the plain C function of the same name, already
    // linked by std. TIOCGWINSZ writes at most one `Winsize` into `&mut
    // ws`, which outlives the call, and the variadic third argument is
    // that pointer, matching the C prototype
    // `int ioctl(int, unsigned long, ...)`.
    let rc = unsafe { ioctl(fd, TIOCGWINSZ, &mut ws as *mut Winsize) };
    if rc == 0 && ws.cols > 0 {
        Some((ws.cols, ws.rows))
    } else {
        None
    }
}

// SAFETY: see the `unsafe` block in `window_size` above; this declaration
// exists only so that call site can name the C function.
#[cfg(unix)]
unsafe extern "C" {
    fn ioctl(fd: i32, request: u64, ...) -> i32;
}
