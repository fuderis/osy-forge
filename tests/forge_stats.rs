//! Tests of the statistics and code hints of the analysis.
#![allow(dead_code)]

#[path = "../src/forge/cargo.rs"]
mod cargo;
#[path = "../src/forge/diag.rs"]
mod diag;
#[path = "../src/forge/lexer.rs"]
mod lexer;
#[path = "../src/forge/stats.rs"]
mod stats;
#[path = "../src/forge/unused.rs"]
mod unused;

use stats::{
    CodeHints, FileStat, LARGE_FILE_LINES, Report, code_hints, comment_markers, duplicates,
    is_code_file, large_files, render,
};

fn fs(path: &str, lines: usize) -> FileStat {
    FileStat {
        path: path.into(),
        lines,
    }
}

#[test]
fn large_files_are_code_only_and_sorted() {
    assert_eq!(LARGE_FILE_LINES, 700);
    let files = [
        fs("src/a.rs", 701),
        fs("src/b.rs", 700),
        fs("web/app.ts", 1200),
        fs("data/dump.json", 90_000),
        fs("Cargo.lock", 5000),
    ];
    let big = large_files(&files, LARGE_FILE_LINES);
    assert_eq!(
        big,
        [
            ("web/app.ts".to_string(), 1200),
            ("src/a.rs".to_string(), 701)
        ]
    );
}

#[test]
fn code_file_extensions() {
    assert!(is_code_file("a/b.RS"));
    assert!(is_code_file("x.tsx"));
    assert!(!is_code_file("README.md"));
    assert!(!is_code_file("Makefile"));
}

#[test]
fn hints_ignore_comments_strings_and_unit_tests() {
    let src = r#"
fn f() {
    // x.unwrap(); todo!()
    let a = foo().unwrap();
    let b = bar().expect("msg");
    let s = "baz().unwrap() panic!(";
    dbg!(a);
    unsafe { core::hint::unreachable_unchecked() }
}
// TODO: split this file
#[allow(dead_code)]
fn g() { panic!("boom"); todo!() }

#[cfg(test)]
mod tests {
    #[test]
    fn t() { x().unwrap(); y().unwrap(); }
}
"#;
    let h = code_hints(src);
    assert_eq!(
        h,
        CodeHints {
            unwraps: 2,
            panics: 2,
            todo_comments: 1,
            todo_lines: vec![(10, vec!["TODO"])],
            dbg_macros: 1,
            unsafe_blocks: 1,
            allow_dead_code: 1
        }
    );
    assert!(code_hints("fn clean() {}\n").is_empty());
}

#[test]
fn identical_files() {
    let a = "line\n".repeat(20);
    let b = "other\n".repeat(20);
    let files = vec![
        ("x/a.rs".to_string(), a.as_str()),
        ("y/a.rs".to_string(), a.as_str()),
        ("z/b.rs".to_string(), b.as_str()),
        ("t/s1.rs".to_string(), "tiny\n"),
        ("t/s2.rs".to_string(), "tiny\n"),
    ];
    // short files are not interesting
    assert_eq!(
        duplicates(&files, 10),
        [vec!["x/a.rs".to_string(), "y/a.rs".to_string()]]
    );
}

#[test]
fn report_renders_every_section() {
    let mut r = Report {
        project: "demo".into(),
        files_total: 10,
        rust_files: 4,
        compiler_label: "cargo check".into(),
        ..Default::default()
    };
    r.large = vec![("src/big.rs".into(), 900)];
    r.hints.insert(
        "src/a.rs".into(),
        CodeHints {
            unwraps: 9,
            dbg_macros: 1,
            ..Default::default()
        },
    );
    r.hints.insert(
        "src/b.rs".into(),
        CodeHints {
            todo_comments: 2,
            todo_lines: vec![(4, vec!["TODO"]), (9, vec!["TEMP", "DEBUG"])],
            ..Default::default()
        },
    );
    r.duplicates = vec![vec!["a.rs".into(), "b.rs".into()]];
    r.empty_files = vec!["src/empty.rs".into()];
    r.undocumented = vec!["src/a.rs".into()];
    r.unused.files = vec!["src/old.rs".into()];
    r.unused.dirs = vec![("src/fluor".into(), 3)];
    r.findings = diag::Findings {
        ran: true,
        note: None,
        diagnostics: vec![],
    };

    let md = render(&r, 40);
    for needle in [
        "# Improvements of `demo`",
        "## Compiler diagnostics (cargo check)",
        "## Unused files and modules",
        "`src/fluor/` (3 files",
        "`src/old.rs`",
        "## Large files (more than 700 lines)",
        "`src/big.rs`: 900 lines",
        "`src/a.rs`: 9",
        "Leftover `dbg!` macros",
        "Marker comments (TODO, FIXME, HACK, XXX, TEMP, DEBUG)",
        "`src/b.rs`: 2 (line 4 TODO, 9 TEMP/DEBUG)",
        "`a.rs` = `b.rs`",
        "Empty files",
        "without a `//!` description",
    ] {
        assert!(md.contains(needle), "missing `{needle}` in:\n{md}");
    }
    assert!(
        !md.chars().any(|c| (c as u32) >= 0x1F300),
        "no emoji in the report"
    );
}

#[test]
fn marker_comments_are_whole_words_in_comments() {
    let src = "\
fn f() {
    // TODO: later
    let x = 1; // TEMP: remove before commit
    /* DEBUG
       and FIXME */
    let s = \"TODO in a string\"; // fine
    // TEMPLATE, DEBUG_FLAG, todo, Debug are not markers
    // HACK XXX TODO
    let y = 2; // DEBUG
}
";
    assert_eq!(
        comment_markers(src),
        [
            (2, vec!["TODO"]),
            (3, vec!["TEMP"]),
            (4, vec!["DEBUG"]),
            (5, vec!["FIXME"]),
            (8, vec!["HACK", "XXX", "TODO"]),
            (9, vec!["DEBUG"]),
        ]
    );
    // markers inside of code or strings do not count
    assert!(comment_markers("let a = \"TEMP DEBUG\"; let TODO = 1;\n").is_empty());
    // non-ASCII text around the marker
    assert_eq!(
        comment_markers("// Убрать: TEMP отладка\n"),
        [(1, vec!["TEMP"])]
    );
}

#[test]
fn markers_are_counted_per_line() {
    let h = code_hints("// TODO TEMP\nfn f() {}\n// DEBUG\n");
    assert_eq!(h.todo_comments, 2);
    assert_eq!(
        h.todo_lines,
        [(1, vec!["TODO", "TEMP"]), (3, vec!["DEBUG"])]
    );
}
