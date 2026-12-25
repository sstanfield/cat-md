//! cat-md entry point: CLI, file and stdin IO, orchestration. All stdout
//! writing happens here; library code only fills buffers (AGENTS.md).

use std::io::{Read, Write};
use std::process::exit;

use cat_md::args::{self, CliError};
use cat_md::{render, term};

fn main() {
    // args_os + lossy: a non-UTF-8 argument must not panic the process.
    let argv: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();

    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let args = match args::parse(argv) {
        Ok(a) => a,
        Err(CliError::Help) => {
            write_stdout(&mut out, &args::help_text());
            exit(0);
        }
        Err(CliError::Version) => {
            write_stdout(&mut out, &format!("cat-md {}\n", args::VERSION));
            exit(0);
        }
        Err(CliError::Usage(msg)) => {
            eprintln!("cat-md: {msg}");
            eprintln!("Try 'cat-md --help' for more information.");
            exit(2);
        }
    };

    let opts = render::Opts {
        width: term::effective_width(args.width) as usize,
        color: term::color_enabled(args.color),
        border: args.border,
        links: args.links,
    };

    // No files means stdin, exactly like `cat`.
    let files: Vec<String> = if args.files.is_empty() {
        vec!["-".to_string()]
    } else {
        args.files.clone()
    };

    let mut failed = false;
    for (i, file) in files.iter().enumerate() {
        if i > 0 {
            // Blank line between files so rendered documents do not run
            // together (`cat` itself inserts no separator).
            if let Err(e) = writeln!(out) {
                write_failed(&e);
            }
        }
        let text = match read_input(file) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("cat-md: {file}: {e}");
                failed = true;
                continue;
            }
        };
        let rendered = render::render(&text, &opts);
        if let Err(e) = out.write_all(rendered.as_bytes()) {
            write_failed(&e);
        }
    }
    if let Err(e) = out.flush() {
        write_failed(&e);
    }
    if failed {
        exit(1);
    }
}

/// Read one input: `-` or the file's contents. Invalid UTF-8 is replaced,
/// never fatal: we render, we do not transcode.
fn read_input(file: &str) -> std::io::Result<String> {
    if file == "-" {
        let mut buf = Vec::new();
        std::io::stdin().read_to_end(&mut buf)?;
        Ok(String::from_utf8_lossy(&buf).into_owned())
    } else {
        let bytes = std::fs::read(file)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

fn write_error(e: &std::io::Error) {
    // stdout itself failed; stderr is the only channel left.
    eprintln!("cat-md: stdout: {e}");
}

/// Write text to stdout with the documented failure behavior. The
/// `print!`/`println!` macros panic on a write error instead of
/// degrading (review finding 6).
fn write_stdout(out: &mut impl Write, text: &str) {
    if let Err(e) = out.write_all(text.as_bytes()).and_then(|_| out.flush()) {
        write_failed(&e);
    }
}

/// A failed stdout write: a consumer that closed the pipe is normal for
/// a cat-alike — exit silently, like `cat` (review finding 7). Any other
/// failure reports and exits 1.
fn write_failed(e: &std::io::Error) -> ! {
    if e.kind() == std::io::ErrorKind::BrokenPipe {
        exit(0);
    }
    write_error(e);
    exit(1);
}
