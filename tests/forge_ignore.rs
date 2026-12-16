//! Tests of the `.gitignore` matcher and the hard-excluded directories of the `forge` skill.
#![allow(dead_code)]

#[path = "../src/forge/project.rs"]
mod project;

use project::{IgnoreRules, is_hard_excluded, is_vcs_or_build};

#[test]
fn anchored_dir() {
    let r = IgnoreRules::parse("/agents\ntarget/\n*.log\n# comment\n");
    assert!(r.is_ignored("agents", true));
    assert!(r.is_ignored("agents/forge", true));
    assert!(r.is_ignored("agents/forge/src/main.rs", false));
    assert!(!r.is_ignored("crates/agents/src/lib.rs", false));
    assert!(r.is_ignored("target/debug/build.rs", false));
    assert!(r.is_ignored("crates/x/target", true));
    assert!(!r.is_ignored("crates/x/target", false)); // `target/` matches dirs only
    assert!(r.is_ignored("a/b/debug.log", false));
    assert!(!r.is_ignored("src/lib.rs", false));
}

#[test]
fn unanchored_name_and_globs() {
    let r = IgnoreRules::parse("agents/\ndocs/*/tmp\nsrc/**/gen.rs\n");
    assert!(r.is_ignored("crates/agents/src/lib.rs", false));
    assert!(r.is_ignored("docs/a/tmp", true));
    assert!(!r.is_ignored("docs/a/b/tmp", true));
    assert!(r.is_ignored("src/gen.rs", false));
    assert!(r.is_ignored("src/a/b/gen.rs", false));
    assert!(!r.is_ignored("src/a/bgen.rs", false));
}

#[test]
fn negation_disables_matcher() {
    let r = IgnoreRules::parse("agents/\n!agents/keep\n");
    assert!(r.is_empty());
    assert!(!r.is_ignored("agents/forge", true));
}

#[test]
fn hard_excluded_dirs() {
    assert!(is_hard_excluded("target/debug/x.rs"));
    assert!(is_hard_excluded("crates/a/target/x"));
    assert!(is_hard_excluded(".git/config"));
    assert!(is_hard_excluded("web/node_modules/x/index.js"));
    assert!(is_hard_excluded("docs/forge/improvements.md"));
    assert!(is_hard_excluded("./docs/forge/architecture.md"));
    assert!(!is_hard_excluded("docs/guide.md"));
    assert!(!is_hard_excluded("src/targets.rs"));
}

#[test]
fn reports_are_excluded_from_analysis_but_not_from_backups() {
    assert!(is_hard_excluded("docs/forge/architecture.md"));
    assert!(!is_vcs_or_build("docs/forge/architecture.md"));
    assert!(is_vcs_or_build("crates/a/target/debug/x"));
    assert!(is_vcs_or_build(".git/HEAD"));
}
