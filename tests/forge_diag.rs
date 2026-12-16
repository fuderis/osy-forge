//! Tests of the compiler diagnostics parser and renderer.
#![allow(dead_code)]

#[path = "../src/forge/diag.rs"]
mod diag;

use diag::{Findings, parse_messages, render};
use std::path::Path;

fn msg(level: &str, code: &str, text: &str, file: &str, line: u32, extra: &str) -> String {
    format!(
        r#"{{"reason":"compiler-message","message":{{"level":"{level}","message":"{text}","code":{{"code":"{code}"}},"spans":[{{"file_name":"{file}","line_start":{line},"column_start":5,"is_primary":true,"suggested_replacement":null}}],"children":[{extra}]}}}}"#
    )
}

#[test]
fn parses_sorts_and_dedups() {
    let help = r#"{"level":"help","message":"remove it","spans":[{"suggested_replacement":"","suggestion_applicability":"MachineApplicable"}]}"#;
    let out = [
        "Compiling x v0.1.0".to_string(),
        msg("warning", "unused_imports", "unused import: `std::fmt`", "src/a.rs", 3, help),
        msg("warning", "unused_imports", "unused import: `std::fmt`", "src/a.rs", 3, help), // duplicate
        msg("error", "E0425", "cannot find value `x`", "src/b.rs", 9, ""),
        msg("warning", "dead_code", "function never used", "/home/u/.cargo/registry/src/dep/lib.rs", 1, ""),
        msg("warning", "dead_code", "function never used", "/proj/src/c.rs", 7, ""),
        r#"{"reason":"compiler-message","message":{"level":"error","message":"aborting due to 1 previous error","code":null,"spans":[],"children":[]}}"#.to_string(),
        "not json".to_string(),
    ]
    .join("\n");

    let d = parse_messages(&out, Path::new("/proj"), Path::new("/proj"));
    let got: Vec<(&str, &str, u32)> = d
        .iter()
        .map(|x| (x.level.as_str(), x.file.as_str(), x.line))
        .collect();
    assert_eq!(
        got,
        [
            ("error", "src/b.rs", 9),
            ("warning", "src/a.rs", 3),
            ("warning", "src/c.rs", 7)
        ]
    );
    assert!(d[1].autofix);
    assert_eq!(d[1].help.as_deref(), Some("remove it"));
    assert!(!d[0].autofix);
}

#[test]
fn rendering_groups_repeated_lints() {
    let lines: Vec<String> = (1..=5)
        .map(|i| {
            msg(
                "warning",
                "clippy::needless_return",
                "unneeded `return`",
                "src/a.rs",
                i * 10,
                "",
            )
        })
        .chain([msg("error", "E0308", "mismatched types", "src/b.rs", 2, "")])
        .collect();
    let f = Findings {
        ran: true,
        note: None,
        diagnostics: parse_messages(&lines.join("\n"), Path::new("/p"), Path::new("/p")),
    };
    assert_eq!((f.errors(), f.warnings()), (1, 5));

    let md = render(&f, "cargo clippy", 50);
    assert!(md.contains("## Compiler diagnostics (cargo clippy)"));
    assert!(md.contains("Errors: **1**, warnings: **5**"));
    assert!(
        md.contains("`src/a.rs:10..50 (5x)` `clippy::needless_return`: unneeded `return`"),
        "{md}"
    );
    assert!(md.contains("`src/b.rs:2:5` `E0308`: mismatched types"));
    assert!(md.contains("warnings (5 in 1 group)"));
}

#[test]
fn skipped_run_renders_only_the_note() {
    let md = render(
        &Findings::skipped("compiler analysis is disabled."),
        "off",
        10,
    );
    assert!(md.contains("> compiler analysis is disabled."));
    assert!(!md.contains("Errors:"));
}

#[test]
fn clean_run() {
    let f = Findings {
        ran: true,
        note: None,
        diagnostics: vec![],
    };
    assert!(render(&f, "cargo check", 10).contains("No diagnostics."));
}

#[test]
fn only_the_scope_of_the_caller_is_reported() {
    // cargo runs in the workspace `/ws`; the caller works in `/ws/crates/sub`
    let out = [
        msg(
            "warning",
            "unused_imports",
            "in the sub crate",
            "crates/sub/src/lib.rs",
            3,
            "",
        ),
        msg(
            "warning",
            "unused_imports",
            "in a sibling crate",
            "crates/other/src/lib.rs",
            5,
            "",
        ),
        msg(
            "warning",
            "dead_code",
            "absolute, in scope",
            "/ws/crates/sub/src/a.rs",
            1,
            "",
        ),
        msg(
            "warning",
            "dead_code",
            "absolute, outside",
            "/ws/crates/other/src/a.rs",
            1,
            "",
        ),
    ]
    .join("\n");

    let d = parse_messages(&out, Path::new("/ws/crates/sub"), Path::new("/ws"));
    let got: Vec<(&str, u32)> = d.iter().map(|x| (x.file.as_str(), x.line)).collect();
    assert_eq!(got, [("src/a.rs", 1), ("src/lib.rs", 3)]);

    // from the workspace root nothing is cut off
    let all = parse_messages(&out, Path::new("/ws"), Path::new("/ws"));
    assert_eq!(all.len(), 4);
    assert_eq!(all[0].file, "crates/other/src/a.rs");
}
