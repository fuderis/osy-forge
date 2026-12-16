//! Tests of the Rust test planning: tests by name, examples, required features, summary parsing.
#![allow(dead_code)]

#[path = "../src/forge/project.rs"]
mod project;
#[path = "../src/forge/lang.rs"]
mod lang;
#[path = "../src/forge/testplan.rs"]
mod testplan;

use lang::BuildOpts;
use std::path::Path;
use testplan::{parse_summary, plan_example, plan_test, suggestions};

fn target(name: &str, kind: &str, src: &str, req: &str) -> String {
    format!(
        r#"{{"name":"{name}","kind":["{kind}"],"crate_types":["bin"],"src_path":"{src}","required-features":[{req}]}}"#
    )
}

fn package(name: &str, dir: &str, targets: &[String], features: &str) -> String {
    format!(
        r#"{{"id":"{name} 0.1.0","name":"{name}","version":"0.1.0","manifest_path":"/p/{dir}/Cargo.toml","targets":[{}],"dependencies":[],"features":{{{features}}}}}"#,
        targets.join(",")
    )
}

fn workspace(packages: &[String]) -> project::Workspace {
    workspace_at(packages, "/p")
}

fn workspace_at(packages: &[String], root: &str) -> project::Workspace {
    let members: Vec<String> = (0..packages.len()).map(|_| String::new()).collect();
    let _ = members;
    let ids: Vec<String> = packages
        .iter()
        .map(|p| {
            let v: serde_json::Value = serde_json::from_str(p).unwrap();
            format!("\"{}\"", v["id"].as_str().unwrap())
        })
        .collect();
    let json = format!(
        r#"{{"workspace_root":"/p","workspace_members":[{}],"packages":[{}]}}"#,
        ids.join(","),
        packages.join(",")
    );
    project::parse_metadata(&json, Path::new(root)).unwrap()
}

fn two_packages() -> project::Workspace {
    workspace(&[
        package(
            "core",
            "core",
            &[
                target("core", "lib", "/p/core/src/lib.rs", ""),
                target("it", "test", "/p/core/tests/it.rs", "\"net\""),
                target("plain", "test", "/p/core/tests/plain.rs", ""),
                target("demo", "example", "/p/core/examples/demo.rs", "\"net\""),
                target("shared", "example", "/p/core/examples/shared.rs", ""),
            ],
            r#""net":[]"#,
        ),
        package(
            "app",
            "app",
            &[target("app", "bin", "/p/app/src/main.rs", "")],
            "",
        ),
    ])
}

fn one_package() -> project::Workspace {
    workspace(&[package(
        "solo",
        ".",
        &[
            target("solo", "lib", "/p/src/lib.rs", ""),
            target("api", "test", "/p/tests/api.rs", "\"net\""),
            target("api", "example", "/p/examples/api.rs", "\"net\""),
        ],
        r#""net":[]"#,
    )])
}

#[test]
fn all_tests_of_a_workspace() {
    let t = plan_test(&two_packages(), None, &BuildOpts::default(), false);
    assert_eq!(
        t.cmd,
        "cargo test --workspace --no-fail-fast --features core/net"
    );
    assert_eq!(t.features, ["core/net"]);
    assert!(t.test_target.is_none());
}

#[test]
fn integration_test_file_by_name() {
    let t = plan_test(&two_packages(), Some("it"), &BuildOpts::default(), false);
    assert_eq!(t.cmd, "cargo test -p core --test it --features core/net");
    assert_eq!(t.test_target, Some(("core".to_string(), "it".to_string())));

    // no required features: none are added
    let plain = plan_test(&two_packages(), Some("plain"), &BuildOpts::default(), false);
    assert_eq!(plain.cmd, "cargo test -p core --test plain");
}

#[test]
fn function_name_filter() {
    let t = plan_test(
        &two_packages(),
        Some("parses_input"),
        &BuildOpts::default(),
        false,
    );
    assert_eq!(
        t.cmd,
        "cargo test --workspace --features core/net parses_input"
    );
    assert!(t.test_target.is_none());
}

#[test]
fn single_package_features_are_not_qualified() {
    let t = plan_test(&one_package(), Some("api"), &BuildOpts::default(), false);
    assert_eq!(t.cmd, "cargo test -p solo --test api --features net");
    let all = plan_test(&one_package(), None, &BuildOpts::default(), false);
    assert_eq!(all.cmd, "cargo test --no-fail-fast --features net");
}

#[test]
fn user_options_are_merged() {
    let o = BuildOpts {
        profile: Some("release".into()),
        features: vec!["extra".into()],
        package: Some("core".into()),
        args: vec!["--".into(), "--nocapture".into()],
        ..Default::default()
    };
    let t = plan_test(&two_packages(), Some("foo"), &o, false);
    assert_eq!(
        t.cmd,
        "cargo test --release -p core --features core/net,extra foo -- --nocapture"
    );

    let all = BuildOpts {
        all_features: true,
        ..Default::default()
    };
    let t = plan_test(&two_packages(), Some("it"), &all, false);
    assert_eq!(t.cmd, "cargo test -p core --test it --all-features");

    // the retry for hidden tests
    let t = plan_test(&two_packages(), Some("foo"), &BuildOpts::default(), true);
    assert!(t.cmd.contains("--all-features"));
    assert!(!t.cmd.contains("--features"));
}

#[test]
fn examples() {
    let ws = two_packages();
    let e = plan_example(&ws, "demo", &BuildOpts::default()).unwrap();
    assert_eq!(
        e.cmd,
        "cargo run -p core --example demo --features core/net"
    );
    assert_eq!(e.package, "core");

    let s = plan_example(
        &ws,
        "shared",
        &BuildOpts {
            profile: Some("release".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(s.cmd, "cargo run --release -p core --example shared");

    assert!(plan_example(&ws, "missing", &BuildOpts::default()).is_none());
    // a package filter hides examples of other packages
    let other = BuildOpts {
        package: Some("app".into()),
        ..Default::default()
    };
    assert!(plan_example(&ws, "demo", &other).is_none());

    // the same name for a test and an example (the common case)
    let solo = plan_example(&one_package(), "api", &BuildOpts::default()).unwrap();
    assert_eq!(solo.cmd, "cargo run -p solo --example api --features net");
}

#[test]
fn suggestions_for_unknown_names() {
    let ws = two_packages();
    assert_eq!(suggestions(&ws, "dem"), ["example `demo`"]);
    let any = suggestions(&ws, "zzz");
    assert!(
        any.contains(&"test `it`".to_string()) && any.contains(&"example `shared`".to_string())
    );
}

const TWO_SUITES: &str = "\
running 3 tests
test a ... ok
test b ... FAILED
test c ... ok

failures:
    b

test result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured; 4 filtered out; finished in 0.01s

running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
";

#[test]
fn summary_of_several_suites() {
    let s = parse_summary(TWO_SUITES);
    assert_eq!(
        (s.suites, s.passed, s.failed, s.ignored, s.filtered),
        (2, 2, 1, 0, 4)
    );
    assert_eq!(s.failed_tests, ["b"]);
    assert_eq!(s.executed(), 3);
    assert!(!s.nothing_ran());
    assert!(!s.compile_error);
}

#[test]
fn nothing_matched() {
    let out = "running 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 12 filtered out; finished in 0.00s\n";
    let s = parse_summary(out);
    assert!(s.nothing_ran());
    assert_eq!(s.filtered, 12);

    // ignored tests count as existing
    let ign = "test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0s\n";
    assert!(!parse_summary(ign).nothing_ran());
}

#[test]
fn compile_errors_are_not_mistaken_for_missing_tests() {
    let s = parse_summary("error[E0425]: cannot find value `x`\nerror: could not compile `core`\n");
    assert!(s.compile_error);
    assert!(!s.nothing_ran());
}

#[test]
fn tests_of_a_part_of_the_workspace_never_reach_beyond_it() {
    let packages = [
        package(
            "core",
            "core",
            &[target("it", "test", "/p/core/tests/it.rs", "\"net\"")],
            r#""net":[]"#,
        ),
        package(
            "app",
            "app",
            &[target("app", "bin", "/p/app/src/main.rs", "")],
            "",
        ),
    ];
    // the caller works in `/p/core`: `app` is outside, so no `--workspace`
    let part = workspace_at(&packages, "/p/core");
    assert!(part.is_scoped());
    let t = plan_test(&part, None, &BuildOpts::default(), false);
    assert_eq!(t.cmd, "cargo test -p core --no-fail-fast --features net");

    // from `/p` both crates are in scope
    let whole = workspace_at(&packages, "/p");
    let t = plan_test(&whole, None, &BuildOpts::default(), false);
    assert!(
        t.cmd.starts_with("cargo test --workspace --no-fail-fast"),
        "{}",
        t.cmd
    );
}
