//! Everything the `forge` skill runs on the client machine: the build and the tests (shared by the
//! `build`, `test` and `release` tools: each returns an `Outcome` with the full report for the user,
//! the verdict and a short summary), the compiler diagnostics (`cargo check` / `cargo clippy`) and
//! the release (checks first, git after).

use super::{
    diag::{self, Findings},
    io,
    lang::{self, BuildOpts, Lang, Logged},
    project::Workspace,
    testplan,
};
use crate::{
    git::{
        cmd as git_cmd,
        commit::{self, RemoteResolution},
        ops, refs,
    },
    prelude::*,
    utils,
};

// ---------- build and tests ----------

// and `release` tools: each returns an `Outcome` with the full report (for the user), the
// verdict and a short summary (for a release that only needs to know that all went well).

/// Lines of the output shown after a successful / failed command.
const TAIL_OK: usize = 25;
const TAIL_FAIL: usize = 120;
/// Lines that carry the summary of `cargo test` whatever the size of the output.
const TEST_GREP: &str = r"^test result:|^test .* FAILED$|could not compile|^error(\[E[0-9]+\])?:";

/// Result of a build or a test run.
pub struct Outcome {
    /// The full Markdown report.
    pub md: String,
    /// Everything that ran succeeded.
    pub ok: bool,
    /// One line per step: what ran and how it ended.
    pub summary: String,
}

fn last_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

fn secs(started: Instant) -> String {
    format!("{:.1} s", started.elapsed().as_secs_f64())
}

/// The command as it is shown to the model: the last line of the script.
fn display_cmd(script: &str) -> String {
    script
        .lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty())
        .unwrap_or("")
        .to_string()
}

/// The languages to build / test: the requested one, or everything detected in the root.
pub fn pick_langs(requested: Option<&str>, names: &[String], root: &Path) -> Result<Vec<Lang>> {
    if let Some(r) = requested.map(str::trim).filter(|r| !r.is_empty()) {
        let l = Lang::parse(r).ok_or_else(|| {
            Error::Custom(format!(
                "Unknown language `{r}`. Supported: {}.",
                Lang::NAMES
            ))
        })?;
        return Ok(vec![l]);
    }
    let found = lang::detect(names);
    if found.is_empty() {
        return Err(Error::Custom(format!(
            "No supported build system found in `{}` (looked for Cargo.toml, package.json, go.mod, pyproject.toml, pom.xml, build.gradle, *.sln, CMakeLists.txt, Makefile, build.zig, Package.swift).",
            root.display()
        ))
        .into());
    }
    Ok(found)
}

/// Markdown block of one command result.
fn render_run(title: &str, cmd: &str, run: &Logged, elapsed: &str, notes: &[String]) -> String {
    let status = if run.ok() {
        format!("succeeded in {elapsed}")
    } else {
        format!("failed with exit code {} after {elapsed}", run.code)
    };
    let mut md = format!("### {title}: {status}\n\nCommand: `{cmd}`\n");
    for n in notes {
        md.push_str(&format!("\nNote: {n}\n"));
    }
    let shown = if run.ok() { TAIL_OK } else { TAIL_FAIL };
    let tail = last_lines(&run.tail, shown);
    if tail.trim().is_empty() {
        md.push_str("\nThe command printed nothing.\n");
    } else {
        let n = tail.lines().count();
        md.push_str(&format!(
            "\nOutput (last {n} of {} lines):\n\n```text\n{tail}\n```\n",
            run.total_lines
        ));
    }
    md
}

// ---------- build ----------

/// Builds every requested language; stops at the first failure.
pub async fn build(
    tx: &Sender<Bytes>,
    root: &Path,
    names: &[String],
    langs: &[Lang],
    opts: &BuildOpts,
) -> Result<Outcome> {
    let mut sections = Vec::new();
    let mut summary = Vec::new();
    let mut ok = true;

    for &l in langs {
        let mut opts = opts.clone();
        let mut extra_notes = Vec::new();
        if l == Lang::Rust {
            extra_notes.extend(default_package(tx, root, &mut opts).await);
        }

        let mut plan = lang::build_plan(l, &opts, names);
        plan.notes.extend(extra_notes);
        let label = l.label();
        let shown = display_cmd(&plan.script);
        event!(Thinking("Building {label}: `{shown}`..."))?;

        let started = Instant::now();
        let run = io::run_logged(tx, root, &plan.script, TAIL_FAIL, None).await?;
        let elapsed = secs(started);

        let verdict = if run.ok() { "succeeded" } else { "failed" };
        summary.push(format!("Build, {label}: {verdict} in {elapsed}."));
        sections.push(render_run(
            &format!("Build: {label}"),
            &shown,
            &run,
            &elapsed,
            &plan.notes,
        ));
        if !run.ok() {
            ok = false;
            break;
        }
    }
    Ok(Outcome {
        md: sections.join("\n"),
        ok,
        summary: summary.join("\n"),
    })
}

/// Narrows a Rust build down to what the caller meant. Returns the note for the report.
///   * `workspace` in a directory that is only a part of a bigger workspace: only the crates of
///     that part are built (`--workspace` would reach beyond the current scope);
///   * a multi-crate workspace without `package` or `workspace`: the main crate (the one with
///     `src/` in the project root) is built, not everything.
async fn default_package(tx: &Sender<Bytes>, root: &Path, opts: &mut BuildOpts) -> Option<String> {
    if opts.package.is_some() || lang::selects_packages(&opts.args) {
        return None;
    }
    // no manifest or no cargo: the build itself reports it
    let ws = io::cargo_metadata(tx, root).await.ok()?;

    if opts.workspace {
        if !ws.is_scoped() {
            return None;
        }
        opts.scope = ws.packages.iter().map(|p| p.name.clone()).collect();
        return Some(
            "This directory is a part of a bigger workspace: only its own crates were built."
                .to_string(),
        );
    }

    if ws.packages.len() < 2 {
        return None;
    }
    let main = ws.main_package()?.name.clone();
    opts.package = Some(main.clone());
    Some(format!(
        "No `package` given: the main crate `{main}` of the workspace was built. Pass `package` for another crate or `workspace` to build all of them."
    ))
}

// ---------- test ----------

/// Tests of every requested language (all of them, or the one called `name`); stops at the first failure.
pub async fn test(
    tx: &Sender<Bytes>,
    root: &Path,
    names: &[String],
    langs: &[Lang],
    name: Option<&str>,
    opts: &BuildOpts,
) -> Result<Outcome> {
    let mut sections = Vec::new();
    let mut summary = Vec::new();
    let mut all_ok = true;

    for &l in langs {
        let one = if l == Lang::Rust {
            test_rust(tx, root, name, opts).await?
        } else {
            if l == Lang::Make && !make_has_target(tx, root, "test").await {
                summary
                    .push("Tests, Make: skipped (no `test` target in the Makefile).".to_string());
                continue;
            }
            let plan = lang::test_plan(l, name, opts, names);
            let label = l.label();
            let shown = display_cmd(&plan.script);
            event!(Thinking("Testing {label}: `{shown}`..."))?;
            let started = Instant::now();
            let run = io::run_logged(tx, root, &plan.script, TAIL_FAIL, None).await?;
            let elapsed = secs(started);
            let verdict = if run.ok() { "passed" } else { "failed" };
            Outcome {
                md: render_run(
                    &format!("Tests: {label}"),
                    &shown,
                    &run,
                    &elapsed,
                    &plan.notes,
                ),
                ok: run.ok(),
                summary: format!("Tests, {label}: {verdict} in {elapsed}."),
            }
        };
        sections.push(one.md);
        summary.push(one.summary);
        if !one.ok {
            all_ok = false;
            break;
        }
    }
    Ok(Outcome {
        md: sections.join("\n"),
        ok: all_ok,
        summary: summary.join("\n"),
    })
}

/// Rust: the tests (all, or by name), then the example with the same name.
async fn test_rust(
    tx: &Sender<Bytes>,
    root: &Path,
    name: Option<&str>,
    opts: &BuildOpts,
) -> Result<Outcome> {
    let ws = io::cargo_metadata(tx, root).await?;

    let mut plan = testplan::plan_test(&ws, name, opts, false);
    let mut notes = plan.notes.clone();
    let cmd = plan.cmd.clone();
    event!(Thinking("Running tests: `{cmd}`..."))?;
    let started = Instant::now();
    let mut run = io::run_logged(tx, root, &plan.cmd, TAIL_FAIL, Some(TEST_GREP)).await?;
    let mut summary = testplan::parse_summary(&run.matches);

    // tests behind features that nobody asked for: look once more with every feature enabled
    let nobody_asked = opts.features.is_empty() && !opts.all_features;
    if name.is_some()
        && run.ok()
        && summary.nothing_ran()
        && plan.test_target.is_none()
        && nobody_asked
        && ws.has_features()
    {
        plan = testplan::plan_test(&ws, name, opts, true);
        let cmd = plan.cmd.clone();
        event!(Thinking(
            "No test matched, retrying with all features: `{cmd}`..."
        ))?;
        run = io::run_logged(tx, root, &plan.cmd, TAIL_FAIL, Some(TEST_GREP)).await?;
        summary = testplan::parse_summary(&run.matches);
        notes.push("No test matched with the default features, so the run was repeated with `--all-features`.".into());
    }
    let tests_time = secs(started);

    let mut md = String::new();
    let mut ok = run.ok() && !summary.compile_error;
    let tests_found = !summary.nothing_ran();

    // the line for a release: what ran and how it ended
    let mut line = if !run.ok() {
        let what = if summary.compile_error {
            "did not compile"
        } else {
            "FAILED"
        };
        format!(
            "Tests, Rust (cargo): {what} in {tests_time} ({} passed, {} failed).",
            summary.passed, summary.failed
        )
    } else if tests_found {
        format!(
            "Tests, Rust (cargo): passed in {tests_time} ({} passed, {} ignored).",
            summary.passed, summary.ignored
        )
    } else {
        "Tests, Rust (cargo): no tests found.".to_string()
    };

    if tests_found || !run.ok() {
        let status = if run.ok() {
            "passed"
        } else if summary.compile_error {
            "did not compile"
        } else {
            "FAILED"
        };
        md.push_str(&format!(
            "### Tests: Rust (cargo), {status} in {tests_time}\n\nCommand: `{}`\n",
            plan.cmd
        ));
        for n in &notes {
            md.push_str(&format!("\nNote: {n}\n"));
        }
        if summary.suites > 0 {
            md.push_str(&format!(
                "\nResult: {} passed, {} failed, {} ignored (test binaries run: {}).\n",
                summary.passed, summary.failed, summary.ignored, summary.suites
            ));
        }
        if !summary.failed_tests.is_empty() {
            md.push_str(&format!(
                "\nFailed tests: {}.\n",
                summary.failed_tests.join(", ")
            ));
        }
        if !run.ok() {
            let tail = last_lines(&run.tail, TAIL_FAIL);
            md.push_str(&format!(
                "\nOutput (last lines of {}):\n\n```text\n{tail}\n```\n",
                run.total_lines
            ));
        }
    } else if name.is_none() {
        md.push_str(&format!(
            "### Tests: Rust (cargo): no tests found\n\nCommand: `{}`\n",
            plan.cmd
        ));
    }

    if let Some(n) = name {
        match testplan::plan_example(&ws, n, opts) {
            Some(ex) if run.ok() => {
                let cmd = ex.cmd.clone();
                event!(Thinking("Running example `{n}`: `{cmd}`..."))?;
                let started = Instant::now();
                let exrun = io::run_logged(tx, root, &ex.cmd, TAIL_FAIL, None).await?;
                let elapsed = secs(started);
                let after = if tests_found {
                    ""
                } else {
                    " (there is no test with this name, only the example was run)"
                };
                md.push_str(&render_run(
                    &format!("Example `{}`{after}", ex.name),
                    &ex.cmd,
                    &exrun,
                    &elapsed,
                    &[],
                ));
                let verdict = if exrun.ok() { "succeeded" } else { "failed" };
                line.push_str(&format!("\nExample `{}`: {verdict} in {elapsed}.", ex.name));
                ok &= exrun.ok();
            }
            Some(ex) => {
                md.push_str(&format!(
                    "\nThe example `{}` was not run because the tests did not pass.\n",
                    ex.name
                ));
            }
            None if !tests_found && run.ok() => {
                let similar = testplan::suggestions(&ws, n);
                md.push_str(&format!(
                    "### No test or example named `{n}`\n\nNothing matched the name"
                ));
                if similar.is_empty() {
                    md.push_str(".\n");
                } else {
                    md.push_str(&format!(". Available: {}.\n", similar.join(", ")));
                }
                line = format!("No test or example named `{n}`.");
                ok = false;
            }
            None => {}
        }
    }
    Ok(Outcome {
        md,
        ok,
        summary: line,
    })
}

// ---------- compiler diagnostics ----------

/// `cargo check` / `cargo clippy` as a short-lived process on the client: over the whole workspace,
/// or, when the project directory is only a part of it, over the packages of that part.
pub async fn run_compiler(
    tx: &Sender<Bytes>,
    root: &Path,
    clippy: bool,
    ws: &Workspace,
) -> Result<Findings> {
    if ws.packages.is_empty() {
        return Ok(Findings::skipped(
            "There are no crates in this directory: nothing to check.",
        ));
    }
    let sub = if clippy { "clippy" } else { "check" };
    let clippy_guard = if clippy {
        "cargo clippy --version >/dev/null 2>&1 || { echo 'clippy is not installed (rustup component add clippy)' >&2; exit 3; }\n"
    } else {
        ""
    };
    let scope = if ws.is_scoped() {
        ws.package_flags()
    } else {
        let excl: String = ws
            .ignored
            .iter()
            .map(|n| format!(" --exclude {}", utils::shell_quote(n)))
            .collect();
        format!(" --workspace{excl}")
    };
    let script = format!(
        "command -v cargo >/dev/null 2>&1 || {{ echo 'cargo not found in PATH' >&2; exit 127; }}\n\
         {clippy_guard}\
         ERR=$(mktemp 2>/dev/null || echo \"/tmp/forge_err_$$\")\n\
         NICE=''; command -v nice >/dev/null 2>&1 && NICE='nice -n 10'\n\
         CARGO_TERM_COLOR=never $NICE cargo {sub}{scope} --all-targets --message-format=json-diagnostic-short 2>\"$ERR\" | grep '\"reason\":\"compiler-message\"' | head -n 3000\n\
         echo '###STDERR'\n\
         tail -n 15 \"$ERR\"\n\
         rm -f \"$ERR\"\n\
         exit 0"
    );

    let res = io::sh_long(tx, root, &script).await?;
    if !res.success {
        return Ok(Findings::skipped(&format!(
            "`cargo {sub}` could not be started: {}",
            res.stderr.trim()
        )));
    }

    let (json, err) = res
        .stdout
        .split_once("###STDERR")
        .unwrap_or((&res.stdout, ""));
    let diagnostics = diag::parse_messages(json, root, &ws.root_path());
    if diagnostics.is_empty() {
        let errors: Vec<&str> = err.lines().filter(|l| l.starts_with("error")).collect();
        if !errors.is_empty() {
            return Ok(Findings::skipped(&format!(
                "`cargo {sub}` produced no diagnostics: {}",
                errors.join(" ")
            )));
        }
    }
    Ok(Findings {
        ran: true,
        note: None,
        diagnostics,
    })
}

// ---------- release ----------

//
// 1. the git remote (GitHub or GitLab; offered to be added if missing) and the version are
// settled first, so every question to the user comes before the long work;
// 2. all tests run, then the whole project is built with the release profile;
// if either fails, nothing is committed or pushed;
// 3. pending changes are committed (message written by the LLM, chosen by the user);
// 4. the branch is pushed (upstream is set when needed) and the version tag is created and pushed.

/// Runs the release and returns the report for the Answer.
pub async fn release(
    tx: &Sender<Bytes>,
    root: &Path,
    branch: &str,
    version: Option<&str>,
) -> Result<String> {
    git_cmd::ensure_git_repo(tx, root).await?;
    let mut report: Vec<String> = Vec::new();

    // ---- 1. remote and version ----
    event!(Thinking("Checking git remote..."))?;
    let remote = match commit::ensure_remote(tx, root).await? {
        RemoteResolution::Ready { name, added } => {
            report.extend(added);
            name
        }
        RemoteResolution::Cancelled(reason) => return Ok(reason),
    };

    event!(Thinking("Resolving release version..."))?;
    let Some((version, source)) = ops::pick_release_version(tx, root, version).await? else {
        return Ok("Release cancelled during crate selection.".to_string());
    };
    let tag = refs::normalize_tag(&version);

    // ---- 2. tests and the release build, before anything is committed ----
    event!(Thinking("Looking for the build system..."))?;
    let names = io::root_names(tx, root).await?;
    let langs = lang::detect(&names);

    if langs.is_empty() {
        report.push(
            "No build system detected: the tests and the release build were skipped.".to_string(),
        );
    } else {
        event!(Thinking("Running all tests before the release..."))?;
        let tests = test(tx, root, &names, &langs, None, &BuildOpts::default()).await?;
        if !tests.ok {
            return Ok(format!(
                "Release aborted: the tests failed. Nothing was committed or pushed.\n\n{}",
                tests.md
            ));
        }
        report.push(tests.summary);

        event!(Thinking(
            "Building the whole project with the release profile..."
        ))?;
        let opts = BuildOpts {
            profile: Some("release".to_string()),
            workspace: true,
            ..Default::default()
        };
        let built = build(tx, root, &names, &langs, &opts).await?;
        if !built.ok {
            return Ok(format!(
                "Release aborted: the release build failed. Nothing was committed or pushed.\n\n{}",
                built.md
            ));
        }
        report.push(format!("Release build of all crates:\n{}", built.summary));
    }

    // ---- 3. commit ----
    event!(Thinking("Checking working tree status..."))?;
    if git_cmd::has_uncommitted_changes(tx, root).await? {
        report.push(commit::run_commit_flow(tx, root).await?);
    }

    // ---- 4. push and tag ----
    // The branch has no upstream yet (e.g. the remote was just added): push with `-u`.
    let set_upstream = !git_cmd::git_has_upstream(tx, root).await?;

    event!(Thinking("Pushing `{branch}` to `{remote}`..."))?;
    let push_out = git_cmd::execute_git_push(tx, root, &remote, branch, set_upstream).await?;
    let upstream_note = if set_upstream {
        " (upstream tracking configured)"
    } else {
        ""
    };
    report.push(if push_out.is_empty() {
        format!("Pushed branch `{branch}` to `{remote}`{upstream_note}.")
    } else {
        format!("Pushed branch `{branch}` to `{remote}`{upstream_note}:\n\n```\n{push_out}\n```")
    });

    event!(Thinking("Checking tag `{tag}` and pushing release..."))?;
    if git_cmd::git_tag_exists(tx, root, &tag).await? {
        info!(
            "Tag `{tag}` already exists in `{}`, skipping tag creation",
            root.display()
        );
        report.push(format!(
            "Tag `{tag}` already exists (version `{version}` from {source}); skipped creating tag."
        ));
    } else {
        let tag_msg = format!("Release {tag}");
        let status =
            git_cmd::execute_git_tag(tx, root, &tag, Some(&tag_msg), Some(remote.as_str())).await?;
        report.push(format!("{status} (version `{version}` from {source})."));
        info!("Released `{tag}` on `{branch}` in `{}`", root.display());
    }

    Ok(report.join("\n\n"))
}

/// `make test` has a target to run? (`make -n` prints the recipe without running it.)
async fn make_has_target(tx: &Sender<Bytes>, root: &Path, target: &str) -> bool {
    let t = utils::shell_quote(target);
    let script = format!(
        "make -n {t} 2>&1 | grep -qE \"No rule to make target|don't know how to make\" \
         && echo NO_TARGET || echo HAS_TARGET\nexit 0"
    );
    match io::sh_long(tx, root, &script).await {
        Ok(res) => !res.stdout.contains("NO_TARGET"),
        // couldn't probe: run it and let the command report the problem itself
        Err(_) => true,
    }
}
