//! Hand-rolled command line parsing. Six flags do not justify `clap`
//! (DESIGN.md section 9); this module is the whole surface of the CLI.

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum ColorWhen {
    #[default]
    Auto,
    Always,
    Never,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum BorderStyle {
    #[default]
    Utf8,
    Ascii,
    None,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum LinksMode {
    #[default]
    Text,
    Raw,
}

#[derive(Default)]
pub struct Args {
    /// File paths, or `-` for stdin. Empty means stdin.
    pub files: Vec<String>,
    pub width: Option<u16>,
    pub color: ColorWhen,
    pub border: BorderStyle,
    pub links: LinksMode,
}

#[derive(Debug)]
pub enum CliError {
    Help,
    Version,
    /// Shown on stderr followed by a usage hint; exit code 2.
    Usage(String),
}

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn help_text() -> String {
    format!(
        "\
cat-md {VERSION}
Render Markdown for the terminal.

USAGE:
    cat-md [OPTIONS] [FILE...]

With no FILE, or when FILE is '-', read standard input.

OPTIONS:
    -w, --width <COLS>    output width
                          [default: terminal width, else $COLUMNS, else 80]
        --color <WHEN>    auto | always | never [default: auto]
        --border <STYLE>  utf8 | ascii | none [default: utf8]
        --links <MODE>    text | raw [default: text]
    -h, --help            print this help
    -V, --version         print version

NOTES:
    Renders a pragmatic Markdown subset: headings, lists, blockquotes,
    fenced code, GFM pipe tables, emphasis, strikethrough, links, images
    (as alt text). Unrecognized constructs are shown as plain text, never
    dropped. Code blocks are verbatim; there is no syntax highlighting.
    Color follows NO_COLOR and a non-TTY stdout. See DESIGN.md.
"
    )
}

pub fn parse<I: IntoIterator<Item = String>>(argv: I) -> Result<Args, CliError> {
    let mut args = Args::default();
    let mut argv = argv.into_iter();
    let mut end_of_flags = false;

    while let Some(arg) = argv.next() {
        if end_of_flags {
            args.files.push(arg);
            continue;
        }
        if arg == "--" {
            end_of_flags = true;
        } else if arg == "-h" || arg == "--help" {
            return Err(CliError::Help);
        } else if arg == "-V" || arg == "--version" {
            return Err(CliError::Version);
        } else if let Some(long) = arg.strip_prefix("--") {
            let (name, inline) = match long.split_once('=') {
                Some((n, v)) => (n, Some(v)),
                None => (long, None),
            };
            match name {
                "width" => {
                    let v = value(&mut argv, inline, "--width")?;
                    args.width = Some(parse_width(v)?);
                }
                "color" => {
                    let v = value(&mut argv, inline, "--color")?;
                    args.color = parse_color(v)?;
                }
                "border" => {
                    let v = value(&mut argv, inline, "--border")?;
                    args.border = parse_border(v)?;
                }
                "links" => {
                    let v = value(&mut argv, inline, "--links")?;
                    args.links = parse_links(v)?;
                }
                _ => return Err(CliError::Usage(format!("unknown option '--{name}'"))),
            }
        } else if arg.len() > 1 && arg.starts_with('-') {
            // Short options: only -w exists. Accept `-w80` and `-w 80`.
            let body = &arg[1..];
            if let Some(glued) = body.strip_prefix('w') {
                let val = if glued.is_empty() {
                    value(&mut argv, None, "-w")?
                } else {
                    glued.to_string()
                };
                args.width = Some(parse_width(val)?);
            } else {
                return Err(CliError::Usage(format!("unknown option '{arg}'")));
            }
        } else {
            args.files.push(arg);
        }
    }
    Ok(args)
}

/// Take an option's value: the inline `--opt=value` part when present,
/// else the next argument.
fn value<I: Iterator<Item = String>>(
    argv: &mut I,
    inline: Option<&str>,
    name: &str,
) -> Result<String, CliError> {
    if let Some(v) = inline {
        return Ok(v.to_string());
    }
    argv.next()
        .ok_or_else(|| CliError::Usage(format!("option '{name}' requires a value")))
}

fn parse_width(v: String) -> Result<u16, CliError> {
    let w: u16 = v
        .trim()
        .parse()
        .map_err(|_| CliError::Usage(format!("invalid width '{v}': expected a number")))?;
    if w == 0 {
        return Err(CliError::Usage(format!(
            "invalid width '{v}': must be at least 1"
        )));
    }
    Ok(w)
}

fn parse_color(v: String) -> Result<ColorWhen, CliError> {
    match v.trim().to_ascii_lowercase().as_str() {
        "auto" => Ok(ColorWhen::Auto),
        "always" => Ok(ColorWhen::Always),
        "never" => Ok(ColorWhen::Never),
        _ => Err(CliError::Usage(format!(
            "invalid color '{v}': expected auto, always or never"
        ))),
    }
}

fn parse_border(v: String) -> Result<BorderStyle, CliError> {
    match v.trim().to_ascii_lowercase().as_str() {
        "utf8" => Ok(BorderStyle::Utf8),
        "ascii" => Ok(BorderStyle::Ascii),
        "none" => Ok(BorderStyle::None),
        _ => Err(CliError::Usage(format!(
            "invalid border '{v}': expected utf8, ascii or none"
        ))),
    }
}

fn parse_links(v: String) -> Result<LinksMode, CliError> {
    match v.trim().to_ascii_lowercase().as_str() {
        "text" => Ok(LinksMode::Text),
        "raw" => Ok(LinksMode::Raw),
        _ => Err(CliError::Usage(format!(
            "invalid links '{v}': expected text or raw"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_ok(argv: &[&str]) -> Args {
        match parse(argv.iter().map(|s| s.to_string())) {
            Ok(a) => a,
            Err(e) => panic!("expected ok, got {e:?}"),
        }
    }

    #[test]
    fn defaults_and_positionals() {
        let a = parse_ok(&["a.md", "-", "b.md"]);
        assert_eq!(a.files, ["a.md", "-", "b.md"]);
        assert_eq!(a.width, None);
        assert_eq!(a.color, ColorWhen::Auto);
        assert_eq!(a.border, BorderStyle::Utf8);
        assert_eq!(a.links, LinksMode::Text);
    }

    #[test]
    fn long_and_glued_short_options() {
        let a = parse_ok(&["--width", "100", "--color=never", "-w42", "file"]);
        assert_eq!(a.width, Some(42)); // last one wins
        assert_eq!(a.color, ColorWhen::Never);
        assert_eq!(a.files, ["file"]);
    }

    #[test]
    fn double_dash_ends_options() {
        let a = parse_ok(&["--", "--weird", "-w"]);
        assert_eq!(a.files, ["--weird", "-w"]);
        assert_eq!(a.width, None);
    }

    #[test]
    fn invalid_values_are_usage_errors() {
        for argv in [
            vec!["--width", "abc"],
            vec!["--width", "0"],
            vec!["--color", "rainbow"],
            vec!["--border", "fancy"],
            vec!["--links", "url"],
            vec!["--nope"],
            vec!["-x"],
            vec!["--width"],
        ] {
            assert!(
                matches!(
                    parse(argv.iter().map(|s| s.to_string())),
                    Err(CliError::Usage(_))
                ),
                "expected usage error for {argv:?}"
            );
        }
    }

    #[test]
    fn help_and_version_short_circuit() {
        assert!(matches!(
            parse(["--help"].map(String::from)),
            Err(CliError::Help)
        ));
        assert!(matches!(
            parse(["-V"].map(String::from)),
            Err(CliError::Version)
        ));
    }
}
