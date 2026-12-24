//! Golden-file tests: every `tests/golden/*.md` renders to the matching
//! `*.plain.txt` (color off) and `*.color.txt` (color on).
//!
//! Regenerate after an intentional change with `BLESS=1 cargo test` and
//! review the diff; never bless blindly (AGENTS.md).

use std::{env, fs, path::Path};

use cat_md::args::{BorderStyle, LinksMode};
use cat_md::render::{self, Opts};
use cat_md::width::str_width;

/// Width used by golden tests; the table sweep test covers other widths.
const WIDTH: usize = 80;

fn opts(color: bool) -> Opts {
    Opts {
        width: WIDTH,
        color,
        border: BorderStyle::Utf8,
        links: LinksMode::Text,
    }
}

fn golden_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
}

#[test]
fn golden_cases() {
    let dir = golden_dir();
    let mut cases: Vec<_> = fs::read_dir(&dir)
        .expect("tests/golden must exist")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "md"))
        .collect();
    cases.sort();
    assert!(
        !cases.is_empty(),
        "no golden cases found in {}",
        dir.display()
    );

    let bless = env::var_os("BLESS").is_some();
    for case in &cases {
        let input = fs::read_to_string(case)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", case.display()));
        // No golden line may exceed the render width, color or not.
        let plain = render::render(&input, &opts(false));
        for line in plain.lines() {
            let w = str_width(line);
            assert!(
                w <= WIDTH,
                "{}: line {line:?} is {w} wide, over {WIDTH}",
                case.display()
            );
        }
        for (color, ext) in [(false, "plain.txt"), (true, "color.txt")] {
            let expected_path = case.with_extension(ext);
            let actual = render::render(&input, &opts(color));
            if bless {
                fs::write(&expected_path, actual)
                    .unwrap_or_else(|e| panic!("cannot bless {}: {e}", expected_path.display()));
                continue;
            }
            let expected = fs::read_to_string(&expected_path).unwrap_or_else(|_| {
                panic!(
                    "missing golden file {}\nrun: BLESS=1 cargo test, then review the diff",
                    expected_path.display()
                )
            });
            assert_eq!(
                actual,
                expected,
                "golden mismatch for {} (color={color})",
                case.display()
            );
        }
    }
}
