//! Tests of language detection, build / test scripts and the bounded-output wrapper.
//! The generated scripts are also syntax-checked with `sh -n` (never executed).
#![allow(dead_code)]

#[path = "../src/forge/lang.rs"]
mod lang;

use lang::*;
use std::process::Command;

fn files(names: &[&str]) -> Vec<String> {
    names.iter().map(|s| s.to_string()).collect()
}

fn sh_ok(script: &str) {
    let out = Command::new("sh")
        .arg("-n")
        .arg("-c")
        .arg(script)
        .output()
        .expect("sh");
    assert!(
        out.status.success(),
        "syntax error in:\n{script}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn all_langs() -> [Lang; 11] {
    [
        Lang::Rust,
        Lang::Node,
        Lang::Go,
        Lang::Python,
        Lang::Maven,
        Lang::Gradle,
        Lang::DotNet,
        Lang::CMake,
        Lang::Make,
        Lang::Zig,
        Lang::Swift,
    ]
}

#[test]
fn detection() {
    assert_eq!(
        detect(&files(&["Cargo.toml", "package.json"])),
        [Lang::Rust, Lang::Node]
    );
    assert_eq!(
        detect(&files(&["go.mod", "Makefile"])),
        [Lang::Go, Lang::Make]
    );
    // a Makefile next to CMakeLists.txt is just a wrapper
    assert_eq!(
        detect(&files(&["CMakeLists.txt", "Makefile"])),
        [Lang::CMake]
    );
    assert_eq!(detect(&files(&["App.sln"])), [Lang::DotNet]);
    assert_eq!(detect(&files(&["pyproject.toml"])), [Lang::Python]);
    assert!(detect(&files(&["README.md"])).is_empty());
}

#[test]
fn language_names() {
    assert_eq!(Lang::parse("TypeScript"), Some(Lang::Node));
    assert_eq!(Lang::parse("c++"), Some(Lang::CMake));
    assert_eq!(Lang::parse("cobol"), None);
}

#[test]
fn quoting() {
    assert_eq!(q("plain-1.0/x"), "plain-1.0/x");
    assert_eq!(q("it's"), r"'it'\''s'");
    assert_eq!(q(""), "''");
}

#[test]
fn explicit_package_selection_in_args() {
    let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert!(selects_packages(&a(&["--workspace"])));
    assert!(selects_packages(&a(&["--locked", "-p", "core"])));
    assert!(selects_packages(&a(&["-pcore"])));
    assert!(selects_packages(&a(&["--package=core"])));
    assert!(selects_packages(&a(&["--exclude", "x"])));
    assert!(!selects_packages(&a(&[
        "--locked",
        "-j4",
        "--features",
        "x"
    ])));
    assert!(!selects_packages(&[]));
}

#[test]
fn rust_build_flags() {
    let o = BuildOpts {
        profile: Some("release".into()),
        features: vec!["a".into(), "b".into()],
        no_default_features: true,
        package: Some("core".into()),
        target: Some("x86_64-unknown-linux-musl".into()),
        args: vec!["--".into(), "-v".into()],
        ..Default::default()
    };
    let p = build_plan(Lang::Rust, &o, &[]);
    assert_eq!(
        p.script,
        "cargo build --release -p core --features a,b --no-default-features --target x86_64-unknown-linux-musl -- -v"
    );

    let all = BuildOpts {
        all_features: true,
        features: vec!["ignored".into()],
        ..Default::default()
    };
    assert_eq!(
        build_plan(Lang::Rust, &all, &[]).script,
        "cargo build --all-features"
    );

    let custom = BuildOpts {
        profile: Some("fast-dev".into()),
        ..Default::default()
    };
    assert_eq!(
        build_plan(Lang::Rust, &custom, &[]).script,
        "cargo build --profile fast-dev"
    );
    assert_eq!(
        build_plan(Lang::Rust, &BuildOpts::default(), &[]).script,
        "cargo build"
    );
}

#[test]
fn user_values_cannot_break_out_of_the_command() {
    let o = BuildOpts {
        features: vec!["x; rm -rf /".into()],
        package: Some("$(reboot)".into()),
        args: vec!["a b".into(), "`id`".into()],
        ..Default::default()
    };
    let s = build_plan(Lang::Rust, &o, &[]).script;
    assert!(s.contains("--features 'x; rm -rf /'"), "{s}");
    assert!(s.contains("-p '$(reboot)'"));
    assert!(s.contains("'a b' '`id`'"));
    sh_ok(&s);
}

#[test]
fn other_languages() {
    let release = BuildOpts {
        profile: Some("release".into()),
        ..Default::default()
    };

    let node = build_plan(
        Lang::Node,
        &release,
        &files(&["package.json", "pnpm-lock.yaml"]),
    );
    assert!(node.script.contains("NODE_ENV=production pnpm run build"));
    let npm = build_plan(
        Lang::Node,
        &BuildOpts {
            args: vec!["--watch=false".into()],
            ..Default::default()
        },
        &[],
    );
    assert!(
        npm.script
            .contains("NODE_ENV=development npm run build -- --watch=false")
    );

    let go = BuildOpts {
        profile: Some("release".into()),
        features: vec!["pg".into()],
        target: Some("linux/amd64".into()),
        ..Default::default()
    };
    assert_eq!(
        build_plan(Lang::Go, &go, &[]).script,
        "GOOS=linux GOARCH=amd64 go build -ldflags='-s -w' -tags pg ./..."
    );

    assert!(
        build_plan(Lang::DotNet, &release, &[])
            .script
            .contains("dotnet build -c Release")
    );
    assert!(
        build_plan(Lang::CMake, &release, &[])
            .script
            .contains("-DCMAKE_BUILD_TYPE=Release")
    );
    assert!(
        build_plan(Lang::Zig, &release, &[])
            .script
            .contains("-Doptimize=ReleaseFast")
    );
    assert!(
        build_plan(Lang::Swift, &release, &[])
            .script
            .contains("swift build -c release")
    );
    assert!(
        build_plan(Lang::Maven, &BuildOpts::default(), &[])
            .script
            .contains("package -DskipTests")
    );
    assert!(
        build_plan(Lang::Gradle, &BuildOpts::default(), &[])
            .script
            .contains("build -x test")
    );
}

#[test]
fn unsupported_flags_are_reported() {
    let o = BuildOpts {
        features: vec!["x".into()],
        target: Some("t".into()),
        ..Default::default()
    };
    let p = build_plan(Lang::Make, &o, &[]);
    assert_eq!(p.script, "make");
    assert_eq!(p.notes.len(), 2, "{:?}", p.notes);
    // Go wants `os/arch`
    let go = BuildOpts {
        target: Some("wasm".into()),
        ..Default::default()
    };
    assert!(!build_plan(Lang::Go, &go, &[]).notes.is_empty());
}

#[test]
fn test_scripts() {
    let none = BuildOpts::default();
    assert!(
        test_plan(Lang::Go, Some("TestX"), &none, &[])
            .script
            .contains("go test -count=1 -run TestX ./...")
    );
    assert!(
        test_plan(Lang::Node, Some("login"), &none, &[])
            .script
            .contains("npm test -- login")
    );
    assert!(
        test_plan(Lang::Node, None, &none, &files(&["yarn.lock"]))
            .script
            .contains("yarn test")
    );
    assert!(
        test_plan(Lang::Maven, Some("FooTest"), &none, &[])
            .script
            .contains("-Dtest=FooTest")
    );
    assert!(
        test_plan(Lang::Gradle, Some("Foo*"), &none, &[])
            .script
            .contains("--tests 'Foo*'")
    );
    assert!(
        test_plan(Lang::DotNet, Some("Login"), &none, &[])
            .script
            .contains("--filter 'FullyQualifiedName~Login'")
    );
    assert!(
        test_plan(Lang::Swift, Some("A"), &none, &[])
            .script
            .contains("swift test --filter A")
    );
    assert!(
        test_plan(Lang::CMake, Some("unit"), &none, &[])
            .script
            .contains("ctest -C Debug --output-on-failure -R unit")
    );
    assert!(
        !test_plan(Lang::Make, Some("x"), &none, &[])
            .notes
            .is_empty()
    );
    assert!(
        test_plan(Lang::Python, Some("auth"), &none, &[])
            .script
            .contains("-m pytest -k auth")
    );
}

#[test]
fn every_generated_script_is_valid_shell() {
    let rich = BuildOpts {
        profile: Some("release".into()),
        features: vec!["a".into(), "b".into()],
        package: Some("pkg name".into()),
        target: Some("linux/amd64".into()),
        args: vec!["--flag".into(), "va lue".into()],
        ..Default::default()
    };
    for opts in [BuildOpts::default(), rich] {
        for lang in all_langs() {
            sh_ok(&build_plan(lang, &opts, &[]).script);
            sh_ok(&test_plan(lang, Some("some name"), &opts, &[]).script);
            sh_ok(&test_plan(lang, None, &opts, &[]).script);
            sh_ok(&wrap_logged(
                &build_plan(lang, &opts, &[]).script,
                100,
                Some("^error|a'b"),
            ));
        }
    }
}

#[test]
fn logged_wrapper_reports_exit_code_and_tail() {
    let script =
        "i=1; while [ $i -le 50 ]; do echo line$i; i=$((i+1)); done; echo oops >&2; exit 3";
    let out = Command::new("sh")
        .arg("-c")
        .arg(wrap_logged(script, 5, Some("^line(7|8)$")))
        .output()
        .unwrap();
    assert!(out.status.success(), "the wrapper itself always succeeds");

    let parsed = parse_logged(&String::from_utf8_lossy(&out.stdout)).expect("markers");
    assert_eq!(parsed.code, 3);
    assert!(!parsed.ok());
    assert_eq!(parsed.total_lines, 51);
    assert_eq!(parsed.tail.lines().count(), 5);
    assert!(parsed.tail.contains("line50"));
    assert!(parsed.tail.contains("oops"), "stderr is part of the log");
    assert!(!parsed.tail.contains("line10"));
    // lines far from the end are still found by the pattern
    assert_eq!(parsed.matches, "line7\nline8");

    let ok = Command::new("sh")
        .arg("-c")
        .arg(wrap_logged("echo hi", 5, None))
        .output()
        .unwrap();
    let parsed = parse_logged(&String::from_utf8_lossy(&ok.stdout)).unwrap();
    assert!(parsed.ok());
    assert_eq!(parsed.tail, "hi");
    assert!(parsed.matches.is_empty());
    assert!(parse_logged("garbage").is_none());
}

#[test]
fn rust_workspace_build() {
    let o = BuildOpts {
        profile: Some("release".into()),
        workspace: true,
        ..Default::default()
    };
    let p = build_plan(Lang::Rust, &o, &[]);
    assert_eq!(p.script, "cargo build --release --workspace");
    assert!(p.notes.is_empty());

    // `workspace` wins over `package`, and says so
    let both = BuildOpts {
        workspace: true,
        package: Some("core".into()),
        ..Default::default()
    };
    let p = build_plan(Lang::Rust, &both, &[]);
    assert_eq!(p.script, "cargo build --workspace");
    assert_eq!(p.notes.len(), 1);

    // other languages build everything anyway: no flag, no complaint
    let node = build_plan(Lang::Node, &o, &[]);
    assert!(!node.script.contains("--workspace"));
    assert!(node.notes.is_empty());
}

#[test]
fn rust_workspace_build_of_a_part() {
    let o = BuildOpts {
        profile: Some("release".into()),
        workspace: true,
        scope: vec!["core".into(), "util".into()],
        ..Default::default()
    };
    assert_eq!(
        build_plan(Lang::Rust, &o, &[]).script,
        "cargo build --release -p core -p util"
    );
}
