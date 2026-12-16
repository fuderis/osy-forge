//! Tests of the statistics and code hints of the analysis.
#![allow(dead_code)]

#[path = "../src/forge/project.rs"]
mod project;
#[path = "../src/forge/diag.rs"]
mod diag;
#[path = "../src/forge/source.rs"]
mod source;
#[path = "../src/forge/stats.rs"]
mod stats;
#[path = "../src/forge/unused.rs"]
mod unused;

use stats::{
    CodeHints, FileStat, LARGE_FILE_LINES, LARGE_FN_LINES, LongFn, Report, code_hints, code_lines,
    comment_markers, duplicates, is_code_file, is_test_path, large_files, long_functions, render,
};

fn fs(path: &str, lines: usize) -> FileStat {
    FileStat {
        path: path.into(),
        lines,
    }
}

#[test]
fn large_files_are_code_only_and_sorted() {
    let files = [
        fs("src/a.rs", LARGE_FILE_LINES + 1),
        fs("src/b.rs", LARGE_FILE_LINES),
        fs("web/app.ts", 1200),
        fs("data/dump.json", 90_000),
        fs("Cargo.lock", 5000),
    ];
    let big = large_files(&files, LARGE_FILE_LINES);
    assert_eq!(
        big,
        [
            ("web/app.ts".to_string(), 1200),
            ("src/a.rs".to_string(), LARGE_FILE_LINES + 1)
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
            unwraps: vec![4, 5],
            panics: vec![12, 12],
            todo_lines: vec![(10, vec!["TODO"])],
            dbg_macros: vec![7],
            unsafe_blocks: vec![8],
            allow_dead_code: vec![11],
            long_fns: vec![],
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
            unwraps: vec![3, 8, 8, 20, 21, 30, 31, 32, 99],
            dbg_macros: vec![5],
            ..Default::default()
        },
    );
    r.hints.insert(
        "src/b.rs".into(),
        CodeHints {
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
        "## Large files (more than 800 lines)",
        "`src/big.rs`: 900 lines",
        "`src/a.rs`: 9 (lines `3`, `8`, `20`, `21`, `30`, `31`, `32`, `99`)",
        "`src/a.rs`: 1 (line `5`)",
        "Leftover `dbg!` macros",
        "Marker comments (TODO, FIXME, HACK, XXX, TEMP, DEBUG)",
        "`src/b.rs`: 2 (lines `4` TODO, `9` TEMP/DEBUG)",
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
    assert_eq!(h.todo_lines.len(), 2);
    assert_eq!(
        h.todo_lines,
        [(1, vec!["TODO", "TEMP"]), (3, vec!["DEBUG"])]
    );
}

#[test]
fn every_hint_has_line_numbers_in_backticks() {
    let src = "fn f() {\n    a().unwrap();\n    b().unwrap(); c().expect(\"x\");\n    dbg!(1);\n}\n";
    let h = code_hints(src);
    assert_eq!(h.unwraps, [2, 3, 3]);
    assert_eq!(h.dbg_macros, [4]);

    let mut r2 = Report {
        project: "demo".into(),
        compiler_label: "off".into(),
        ..Default::default()
    };
    r2.hints.insert(
        "src/a.rs".into(),
        CodeHints {
            unwraps: vec![2, 3, 3, 10, 11, 12],
            dbg_macros: vec![4],
            allow_dead_code: (1..=30).collect(),
            ..Default::default()
        },
    );
    let md = render(&r2, 40);
    // each number is a span of its own: the renderer colours it
    assert!(md.contains("`src/a.rs`: 6 (lines `2`, `3`, `10`, `11`, `12`)"), "{md}");
    assert!(md.contains("`src/a.rs`: 1 (line `4`)"), "{md}");
    // long lists are cut
    assert!(md.contains("`9`, `10`, ...)"), "{md}");
}

#[test]
fn unsafe_with_a_safety_comment_is_not_a_hint() {
    let src = "\
fn f(p: *const u8) -> u8 {
    // SAFETY: the pointer comes from a live reference
    let a = unsafe { *p };
    // SAFETY: same as above,
    // and a second line of the comment
    #[allow(clippy::needless_return)]
    let b = unsafe { *p };
    // a plain comment is not enough
    let c = unsafe { *p };

    // SAFETY: separated with a blank line
    //

    let d = unsafe { *p };
    let e = unsafe { *p }; // SAFETY: trailing is not above
    a + b + c + d + e
}
/// # Safety
/// The pointer must be valid.
pub unsafe fn g(p: *const u8) -> u8 { *p }
// Safety: the type has no interior state
unsafe impl Send for X {}
";
    assert_eq!(code_hints(src).unsafe_blocks, [9, 14, 15]);
}

#[test]
fn files_of_tests_directories_are_not_checked() {
    assert!(is_test_path("tests/a.rs"));
    assert!(is_test_path("crates/x/tests/it/a.rs"));
    assert!(!is_test_path("src/tests.rs"));
    assert!(!is_test_path("src/contests/a.rs"));
    assert!(!is_test_path("tests")); // a file named like the directory

    let files = [fs("tests/big.rs", 5000), fs("src/big.rs", 900)];
    assert_eq!(
        large_files(&files, LARGE_FILE_LINES),
        [("src/big.rs".to_string(), 900)]
    );
}

#[test]
fn inline_tests_are_not_looked_at_wherever_they_are() {
    // tests in the middle of a file: the code after them is still checked
    let src = "\
fn a() { x().unwrap(); }
#[cfg(test)]
mod tests {
    #[test]
    fn t() { y().unwrap(); panic!(\"{\"); }
}
#[test]
fn lonely() { z().unwrap(); }
#[tokio::test]
async fn tokio_one() { z().unwrap(); }
#[cfg(test)]
mod more;
#[cfg(test)]
use helper::*;
fn b() { w().unwrap(); }
";
    let h = code_hints(src);
    assert_eq!(h.unwraps, [1, 15]);
    assert!(h.panics.is_empty());
    // a hint is never about a test marker: no test, no hint
    assert!(code_hints("fn clean() {}\n").is_empty());
}

#[test]
fn doc_comments_and_tests_are_not_lines_of_code() {
    let src = "\
//! Module doc
//! second line

/// Doc of f
/// second line
fn f() {
    // a plain comment counts
    let s = \"/// not a doc: a string
/// that goes on\";
}

/** Block doc
 * second
 */
fn g() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t() {}
}
";
    // fn f (3 + 1 comment) + 2 lines of the string + `}` + blank, fn g, blank lines between
    assert_eq!(code_lines(src), 9);
    assert_eq!(code_lines(""), 0);
    assert_eq!(code_lines("//! only docs\n/// more\n"), 0);
}

#[test]
fn long_functions_are_found_by_their_span() {
    let body = "    let x = 1;\n".repeat(LARGE_FN_LINES);
    let src = format!(
        "fn short() {{}}\n\npub async fn long_one<T>(a: T) -> u8\nwhere\n    T: Copy,\n{{\n{body}}}\n\ntrait Tr {{ fn decl(&self); }}\nfn ptr(f: fn(u8) -> u8) {{ f(1); }}\n"
    );
    let found = long_functions(&src, LARGE_FN_LINES);
    assert_eq!(
        found,
        [LongFn {
            name: "long_one".into(),
            line: 3,
            lines: LARGE_FN_LINES + 5,
        }]
    );
    // exactly at the limit is fine
    let ok = format!("fn at_limit() {{\n{}}}\n", "    x();\n".repeat(LARGE_FN_LINES - 2));
    assert!(long_functions(&ok, LARGE_FN_LINES).is_empty());
    assert_eq!(long_functions(&ok, LARGE_FN_LINES - 1).len(), 1);
}

#[test]
fn long_functions_come_with_hints_and_the_report() {
    let src = format!("fn big() {{\n{}}}\n", "    x();\n".repeat(LARGE_FN_LINES));
    let h = code_hints(&src);
    assert_eq!(h.long_fns.len(), 1);
    assert_eq!(h.long_fns[0].line, 1);

    let mut r = Report {
        project: "demo".into(),
        compiler_label: "off".into(),
        ..Default::default()
    };
    r.hints.insert("src/a.rs".into(), h);
    let md = render(&r, 40);
    assert!(md.contains("## Large functions (more than 400 lines)"), "{md}");
    assert!(md.contains("`src/a.rs`: `big` (line `1`, 402 lines)"), "{md}");
    assert!(md.contains("functions over 400 lines: 1"), "{md}");
}
