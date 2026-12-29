//! Rust test planning: which `cargo test` / `cargo run --example` commands to run for a name,
//! with the features that the targets require (`required-features` in `Cargo.toml`), and the
//! parsing of the test summary.
//!
//! Rules:
//!   * a name that is an integration test file (`tests/<name>.rs`) runs exactly that target;
//!     any other name is a filter by test function name over the whole scope;
//!   * `examples/<name>.rs` (or `examples/<name>/main.rs`) runs after the tests with the same
//!     name; if there is no such test, the example is run alone;
//!   * features: those that the user asked for plus the `required-features` of the targets.

use super::{
    lang::{BuildOpts, Profile, q},
    project::{PackageInfo, TargetInfo, Workspace},
};
use macron::re;
use regex::Regex;
use std::{collections::BTreeSet, fmt::Write, sync::LazyLock};

static RESULT_RE: LazyLock<Regex> = LazyLock::new(|| {
    re!(
        r"test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored; \d+ measured; (\d+) filtered out"
    )
});
static FAILED_RE: LazyLock<Regex> = LazyLock::new(|| re!(r"^test (\S+) \.\.\. FAILED$"));

/// The command that runs the requested Rust tests.
#[derive(Debug, Clone)]
pub struct RustTest {
    /// Shell command.
    pub cmd: String,
    /// Features passed with `--features` (qualified with the package where needed).
    pub features: Vec<String>,
    /// `(package, test target)` if the name is an integration test file.
    pub test_target: Option<(String, String)>,
    /// Remarks about how the request was understood.
    pub notes: Vec<String>,
}

/// The command that runs one example.
#[derive(Debug, Clone)]
pub struct ExamplePlan {
    /// Package of the example.
    pub package: String,
    /// Name of the example.
    pub name: String,
    /// Shell command.
    pub cmd: String,
    /// Features that the example requires.
    pub features: Vec<String>,
}

/// Totals of a test run.
#[derive(Debug, Clone, Default)]
pub struct TestSummary {
    /// Number of test binaries that reported a result.
    pub suites: usize,
    /// Passed tests.
    pub passed: usize,
    /// Failed tests.
    pub failed: usize,
    /// Ignored tests.
    pub ignored: usize,
    /// Tests left out by the name filter.
    pub filtered: usize,
    /// Names of the failed tests.
    pub failed_tests: Vec<String>,
    /// Whether the tests did not compile.
    pub compile_error: bool,
}

impl TestSummary {
    /// Tests that were actually run.
    pub fn executed(&self) -> usize {
        self.passed + self.failed
    }

    /// Nothing matched: no test was run (and the build itself was fine).
    pub fn nothing_ran(&self) -> bool {
        !self.compile_error && self.executed() == 0 && self.ignored == 0
    }
}

fn profile_flags(o: &BuildOpts) -> String {
    match o.profile() {
        Profile::Release => " --release".to_string(),
        Profile::Custom(n) => format!(" --profile {}", q(&n)),
        Profile::Debug => String::new(),
    }
}

/// `feature` of `pkg`; qualified (`pkg/feature`) when the workspace has several packages.
fn qualify(ws: &Workspace, pkg: &str, feature: &str) -> String {
    if feature.contains('/') || ws.packages.len() <= 1 {
        feature.to_string()
    } else {
        format!("{pkg}/{feature}")
    }
}

fn find_targets<'a>(
    ws: &'a Workspace,
    kind: &str,
    name: &str,
) -> Vec<(&'a PackageInfo, &'a TargetInfo)> {
    ws.packages
        .iter()
        .flat_map(|p| p.targets.iter().map(move |t| (p, t)))
        .filter(|(_, t)| t.has_kind(kind) && t.name == name)
        .collect()
}

fn features_flags(o: &BuildOpts, features: &[String]) -> String {
    let mut s = String::new();
    if o.all_features {
        s.push_str(" --all-features");
    } else if !features.is_empty() {
        let _ = write!(s, " --features {}", q(&features.join(",")));
    }
    if o.no_default_features {
        s.push_str(" --no-default-features");
    }
    if let Some(t) = &o.target {
        let _ = write!(s, " --target {}", q(t));
    }
    s
}

fn merge(explicit: &[String], required: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut set: BTreeSet<String> = explicit.iter().cloned().collect();
    set.extend(required);
    set.into_iter().collect()
}

/// The `cargo test` command for `name` (`None`: all tests).
/// `force_all_features`: the retry for tests hidden behind features that nobody asked for.
pub fn plan_test(
    ws: &Workspace,
    name: Option<&str>,
    o: &BuildOpts,
    force_all_features: bool,
) -> RustTest {
    let name = name.map(str::trim).filter(|n| !n.is_empty());
    let mut notes = Vec::new();
    let mut o = o.clone();
    if force_all_features {
        o.all_features = true;
    }

    let mut cmd = format!("cargo test{}", profile_flags(&o));
    let mut test_target = None;
    let mut filter = None;
    let mut required: Vec<String> = Vec::new();

    // scope: package, test target or the whole workspace
    let pkg_filter = o.package.as_deref();
    let matched = name
        .map(|n| find_targets(ws, "test", n))
        .unwrap_or_default();
    let matched: Vec<_> = matched
        .into_iter()
        .filter(|(p, _)| pkg_filter.is_none_or(|f| f == p.name))
        .collect();

    if let Some((pkg, t)) = matched.first() {
        if matched.len() > 1 {
            notes.push(format!(
                "several packages have a test target `{}`, the one of `{}` was used (pass `package` to choose)",
                t.name, pkg.name
            ));
        }
        let _ = write!(cmd, " -p {} --test {}", q(&pkg.name), q(&t.name));
        required.extend(
            t.required_features
                .iter()
                .map(|f| qualify(ws, &pkg.name, f)),
        );
        test_target = Some((pkg.name.clone(), t.name.clone()));
    } else {
        match pkg_filter {
            Some(p) => {
                let _ = write!(cmd, " -p {}", q(p));
            }
            // a part of a bigger workspace: only the crates of that part, never `--workspace`
            None if ws.is_scoped() => cmd.push_str(&ws.package_flags()),
            None if ws.packages.len() > 1 => cmd.push_str(" --workspace"),
            None => {}
        }
        // every test target of the scope must be enabled, or cargo skips it silently
        for p in ws
            .packages
            .iter()
            .filter(|p| pkg_filter.is_none_or(|f| f == p.name))
        {
            for t in p.targets.iter().filter(|t| t.has_kind("test")) {
                required.extend(t.required_features.iter().map(|f| qualify(ws, &p.name, f)));
            }
        }
        match name {
            Some(n) => filter = Some(n.to_string()),
            None => cmd.push_str(" --no-fail-fast"),
        }
    }

    let features = merge(&o.features, required);
    cmd.push_str(&features_flags(&o, &features));
    if let Some(f) = filter {
        let _ = write!(cmd, " {}", q(&f));
    }
    for a in &o.args {
        let _ = write!(cmd, " {}", q(a));
    }

    RustTest {
        cmd,
        features,
        test_target,
        notes,
    }
}

/// `cargo run --example <name>` if the workspace has such an example.
pub fn plan_example(ws: &Workspace, name: &str, o: &BuildOpts) -> Option<ExamplePlan> {
    let name = name.trim();
    let pkg_filter = o.package.as_deref();
    let found = find_targets(ws, "example", name)
        .into_iter()
        .find(|(p, _)| pkg_filter.is_none_or(|f| f == p.name))?;
    let (pkg, t) = found;

    let required = t
        .required_features
        .iter()
        .map(|f| qualify(ws, &pkg.name, f));
    let features = merge(&o.features, required);
    let cmd = format!(
        "cargo run{} -p {} --example {}{}",
        profile_flags(o),
        q(&pkg.name),
        q(&t.name),
        features_flags(o, &features)
    );
    Some(ExamplePlan {
        package: pkg.name.clone(),
        name: t.name.clone(),
        cmd,
        features,
    })
}

/// Names of tests and examples that look like `name` (or the first ones when nothing does).
pub fn suggestions(ws: &Workspace, name: &str) -> Vec<String> {
    let needle = name.to_lowercase();
    let all: Vec<String> = ws
        .packages
        .iter()
        .flat_map(|p| p.targets.iter())
        .filter(|t| t.has_kind("test") || t.has_kind("example"))
        .map(|t| {
            format!(
                "{} `{}`",
                if t.has_kind("test") {
                    "test"
                } else {
                    "example"
                },
                t.name
            )
        })
        .collect();
    let similar: Vec<String> = all
        .iter()
        .filter(|s| s.to_lowercase().contains(&needle))
        .cloned()
        .collect();
    let mut out = if similar.is_empty() { all } else { similar };
    out.sort();
    out.dedup();
    out.truncate(10);
    out
}

/// Reads the totals from the output of `cargo test`.
pub fn parse_summary(output: &str) -> TestSummary {
    let mut s = TestSummary::default();
    for c in RESULT_RE.captures_iter(output) {
        s.suites += 1;
        s.passed += c[1].parse::<usize>().unwrap_or(0);
        s.failed += c[2].parse::<usize>().unwrap_or(0);
        s.ignored += c[3].parse::<usize>().unwrap_or(0);
        s.filtered += c[4].parse::<usize>().unwrap_or(0);
    }
    for line in output.lines() {
        if let Some(c) = FAILED_RE.captures(line.trim()) {
            let n = c[1].to_string();
            if !s.failed_tests.contains(&n) {
                s.failed_tests.push(n);
            }
        }
    }
    s.compile_error = output.contains("could not compile")
        || output
            .lines()
            .any(|l| l.starts_with("error[E") || l.starts_with("error: no matching package"));
    s
}

#[cfg(test)]
mod tests {
    use crate::forge::lang::BuildOpts;
    use crate::forge::project;
    use crate::forge::testplan::{parse_summary, plan_example, plan_test, suggestions};
    use std::path::Path;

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
        let s =
            parse_summary("error[E0425]: cannot find value `x`\nerror: could not compile `core`\n");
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
}
