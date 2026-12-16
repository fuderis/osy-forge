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
    project::{PackageInfo, TargetInfo, Workspace},
    lang::{BuildOpts, Profile, q},
};
use regex::Regex;
use std::{collections::BTreeSet, fmt::Write, sync::LazyLock};

#[derive(Debug, Clone)]
pub struct RustTest {
    pub cmd: String,
    /// Features passed with `--features` (qualified with the package where needed).
    pub features: Vec<String>,
    /// `(package, test target)` if the name is an integration test file.
    pub test_target: Option<(String, String)>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ExamplePlan {
    pub package: String,
    pub name: String,
    pub cmd: String,
    pub features: Vec<String>,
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

// ---------- test output ----------

#[derive(Debug, Clone, Default)]
pub struct TestSummary {
    pub suites: usize,
    pub passed: usize,
    pub failed: usize,
    pub ignored: usize,
    pub filtered: usize,
    pub failed_tests: Vec<String>,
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

static RESULT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored; \d+ measured; (\d+) filtered out")
        .expect("regex")
});
static FAILED_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^test (\S+) \.\.\. FAILED$").expect("regex"));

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
