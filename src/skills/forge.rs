use crate::{
    forge::{
        self,
        diag::Findings,
        io,
        lang::{self, BuildOpts},
        project::{self, OUT_DIR},
        run, source,
        stats::{self, FileStat},
        unused,
    },
    prelude::*,
    utils::resolve_target_path,
};

use anylm::Schema;
use std::collections::BTreeMap;

/// The Answer is cut at this size (the full report is in the file).
const MAX_ANSWER_CHARS: usize = 60_000;
/// Rust files bigger than this are not read for the deep analysis.
const MAX_RS_BYTES: u64 = 400 * 1024;
/// Hard cap of the Rust files read per analysis.
const MAX_RS_FILES: usize = 4000;
// ---------- parameters ----------

#[derive(Debug, Deserialize, Schema)]
pub struct ScanAction {
    /// Optional target project directory path. Defaults to current working path if omitted.
    pub path: Option<String>,
}

#[derive(Debug, Deserialize, Schema)]
pub struct PrettyAction {
    /// Optional target project directory path. Defaults to current working path if omitted.
    pub path: Option<String>,
    /// Compiler diagnostics for Rust: `check` (default, `cargo check`), `clippy` (slower, more hints) or `off` (fastest).
    pub analyzer: Option<String>,
    /// Max items per list in the report. Defaults to 40.
    pub max_items: Option<u32>,
}

#[derive(Debug, Deserialize, Schema)]
pub struct BackupAction {
    /// Optional target project directory path. Defaults to current working path if omitted.
    pub path: Option<String>,
    /// Directory for the archive: an absolute path or one starting with `~`. Defaults to `~/Backups`.
    pub dest: Option<String>,
    /// Also put the `.git` directory into the archive. Defaults to `false`.
    pub include_git: Option<bool>,
}

#[derive(Debug, Deserialize, Schema)]
pub struct BuildAction {
    /// Optional target project directory path. Defaults to current working path if omitted.
    pub path: Option<String>,
    /// Language or build system: rust, node, go, python, maven, gradle, dotnet, cmake, make, zig, swift. Detected from the project files if omitted.
    pub language: Option<String>,
    /// Build profile: `debug` (default), `release`, or the name of a custom cargo profile.
    pub profile: Option<String>,
    /// Features to enable (cargo features, Go build tags, Maven profiles).
    pub features: Option<Vec<String>>,
    /// Enable all features (cargo). Defaults to `false`.
    pub all_features: Option<bool>,
    /// Disable the default features (cargo). Defaults to `false`.
    pub no_default_features: Option<bool>,
    /// Build every crate of a Rust workspace (`--workspace`). Defaults to `false`: only the main crate of a multi-crate workspace is built.
    pub workspace: Option<bool>,
    /// Package to build (cargo `-p`, Go package, Maven `-pl`, .NET project file, ...). In a multi-crate Rust workspace the main crate (the one with `src/` in the project root) is built by default; use this to build another crate, or `workspace` to build all of them.
    pub package: Option<String>,
    /// Target platform: a target triple for cargo, `os/arch` for Go, a runtime for .NET.
    pub target: Option<String>,
    /// Extra arguments passed to the build command as they are, for example `["--locked", "-j4"]`.
    pub args: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, Schema)]
pub struct TestAction {
    /// Optional target project directory path. Defaults to current working path if omitted.
    pub path: Option<String>,
    /// Test to run: the name of a test file in `tests/` or a test function name filter. An example with the same name in `examples/` runs after the test (or alone if there is no such test). All tests if omitted.
    pub name: Option<String>,
    /// Language or build system: rust, node, go, python, maven, gradle, dotnet, cmake, make, zig, swift. Detected from the project files if omitted.
    pub language: Option<String>,
    /// Profile: `debug` (default), `release`, or the name of a custom cargo profile.
    pub profile: Option<String>,
    /// Extra features to enable. Features required by the tests and examples in Cargo.toml are always enabled.
    pub features: Option<Vec<String>>,
    /// Enable all features (cargo). Defaults to `false`.
    pub all_features: Option<bool>,
    /// Disable the default features (cargo). Defaults to `false`.
    pub no_default_features: Option<bool>,
    /// Package to test (cargo `-p`, Go package, Maven `-pl`, ...).
    pub package: Option<String>,
    /// Target platform (target triple for cargo).
    pub target: Option<String>,
    /// Extra arguments passed to the test command as they are, for example `["--", "--nocapture"]`.
    pub args: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, Schema)]
pub struct ReleaseAction {
    /// Optional target project directory path. Defaults to current working path if omitted.
    pub path: Option<String>,
    /// Target branch name to push. Defaults to `main` if omitted.
    pub branch: Option<String>,
    /// Optional explicit version or tag override (e.g. `0.2.4` or `v0.2.4`). If omitted, taken from Cargo.toml.
    pub version: Option<String>,
}

fn clean(s: Option<String>) -> Option<String> {
    s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Trims the items and drops the empty ones.
fn clean_list(list: Option<Vec<String>>) -> Vec<String> {
    list.unwrap_or_default()
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn make_opts(
    profile: Option<String>,
    features: Option<Vec<String>>,
    all_features: Option<bool>,
    no_default_features: Option<bool>,
    package: Option<String>,
    target: Option<String>,
    args: Option<Vec<String>>,
    workspace: Option<bool>,
) -> BuildOpts {
    BuildOpts {
        profile: clean(profile),
        features: clean_list(features),
        all_features: all_features.unwrap_or(false),
        no_default_features: no_default_features.unwrap_or(false),
        package: clean(package),
        workspace: workspace.unwrap_or(false),
        scope: Vec::new(),
        target: clean(target),
        // arguments are passed as they are: an empty one can be meaningful
        args: args.unwrap_or_default(),
    }
}

// ---------- helpers ----------

/// The report for the Answer: cut when too long, the file has everything.
fn clip_answer(md: &str, saved: &str) -> String {
    let body = if md.chars().count() > MAX_ANSWER_CHARS {
        let cut: String = md.chars().take(MAX_ANSWER_CHARS).collect();
        let cut = cut
            .rsplit_once('\n')
            .map(|x| x.0.to_string())
            .unwrap_or(cut);
        format!("{cut}\n\n(The report is cut here, the full text is in the file.)")
    } else {
        md.to_string()
    };
    format!("{body}\n\nSaved to `{saved}`.")
}

// ---------- scan ----------

#[log(path = %query.payload.path.as_deref().unwrap_or("default"))]
pub async fn handle_scan(tx: Sender<Bytes>, query: ToolQuery<ScanAction>) -> Result<()> {
    let ToolQuery {
        current_path,
        payload,
        ..
    } = query;
    let root = resolve_target_path(payload.path, current_path)?;
    let _guard = forge::guard(&root).await?;

    event!(Thinking("Listing project files..."))?;
    let snap = forge::snapshot(&tx, &root).await?;
    if snap.files.is_empty() {
        return Err(
            Error::Custom(format!("No project files found in `{}`.", root.display())).into(),
        );
    }
    let total = snap.files.len();
    let names = snap.root_names();
    let langs = lang::detect(&names);

    event!(Thinking("Reading the cargo workspace..."))?;
    let ws = forge::workspace(&tx, &root, &snap).await?;

    let rs_files: Vec<String> = snap
        .files
        .iter()
        .filter(|f| f.path.ends_with(".rs"))
        .map(|f| f.path.clone())
        .collect();
    let rs_count = rs_files.len();
    event!(Thinking(
        "Reading module descriptions of {rs_count} Rust files..."
    ))?;
    let heads = io::read_heads(&tx, &root, &rs_files).await?;

    let skip = [
        "Cargo.lock",
        "package-lock.json",
        "yarn.lock",
        "pnpm-lock.yaml",
        "bun.lockb",
        "bun.lock",
        ".gitignore",
    ];
    let mut described = 0usize;
    let tree_files: Vec<source::TreeFile> = snap
        .files
        .iter()
        .filter(|f| !skip.contains(&f.path.rsplit('/').next().unwrap_or(&f.path)))
        .map(|f| {
            let doc = heads.get(&f.path).and_then(|t| source::module_doc(t));
            described += doc.is_some() as usize;
            source::TreeFile {
                path: f.path.clone(),
                doc,
            }
        })
        .collect();

    let name = forge::project_name(&root);
    let mut md = format!("# Architecture of `{name}`\n\n");
    md.push_str(&format!("- Root: `{}`\n- Files: {total}\n", root.display()));
    if !langs.is_empty() {
        let l: Vec<&str> = langs.iter().map(|l| l.label()).collect();
        md.push_str(&format!("- Build systems: {}\n", l.join(", ")));
    }
    if !snap.via_git {
        md.push_str("- Not a git repository: `.gitignore` of the root was applied by the agent, `target`, `.git` and `node_modules` are skipped.\n");
    }

    if let Some(ws) = &ws {
        md.push_str("\n## Cargo workspace\n\n");
        md.push_str(&project::render_workspace(ws, 60));
    }

    md.push_str("\n## File tree\n\n");
    md.push_str(&format!(
        "Descriptions are the first lines of the `//!` comments ({described} of {} Rust files have one).\n\n```text\n",
        rs_files.len()
    ));
    md.push_str(&source::render_tree(
        &name,
        &tree_files,
        &source::TreeOptions::default(),
    ));
    md.push_str("```\n");

    event!(Thinking(
        "Writing the report to `{OUT_DIR}/project-tree.md`..."
    ))?;
    let file = format!("{OUT_DIR}/project-tree.md");
    io::write_file(&tx, &root, &file, &forge::with_notice("scan", &md)).await?;
    info!("Project scanned: `{}`", root.display());

    let answer = clip_answer(&md, &file);
    event!(Answer(answer))?;
    Ok(())
}

// ---------- analyze ----------

#[log(path = %query.payload.path.as_deref().unwrap_or("default"))]
pub async fn handle_pretty(tx: Sender<Bytes>, query: ToolQuery<PrettyAction>) -> Result<()> {
    let ToolQuery {
        current_path,
        payload,
        ..
    } = query;
    let root = resolve_target_path(payload.path, current_path)?;
    let max = payload.max_items.map(|n| n as usize).unwrap_or(40).max(1);

    let (clippy, check) = match clean(payload.analyzer).map(|s| s.to_lowercase()).as_deref() {
        None | Some("check") => (false, true),
        Some("clippy") => (true, true),
        Some("off") | Some("none") => (false, false),
        Some(other) => {
            return Err(Error::Custom(format!(
                "Unknown analyzer `{other}` (use `check`, `clippy` or `off`)."
            ))
            .into());
        }
    };
    let _guard = forge::guard(&root).await?;

    event!(Thinking("Listing project files..."))?;
    let snap = forge::snapshot(&tx, &root).await?;
    if snap.files.is_empty() {
        return Err(
            Error::Custom(format!("No project files found in `{}`.", root.display())).into(),
        );
    }

    event!(Thinking("Counting lines of source files..."))?;
    // the files of `tests/` are not checked: unwrap, panic and the like are normal there
    let code_paths: Vec<String> = snap
        .files
        .iter()
        .filter(|f| stats::is_code_file(&f.path) && !stats::is_test_path(&f.path))
        .map(|f| f.path.clone())
        .collect();
    let lines = io::count_lines(&tx, &root, &code_paths).await?;
    let mut stat_files: Vec<FileStat> = lines
        .iter()
        .map(|(p, n)| FileStat {
            path: p.clone(),
            lines: *n,
        })
        .collect();

    let mut report = stats::Report {
        project: forge::project_name(&root),
        files_total: snap.files.len(),
        ..Default::default()
    };
    report.empty_files = snap
        .files
        .iter()
        .filter(|f| f.bytes == 0)
        .map(|f| f.path.clone())
        .filter(|p| {
            let n = p.rsplit('/').next().unwrap_or(p);
            !n.starts_with('.') && n != "__init__.py" && !stats::is_test_path(p)
        })
        .collect();

    event!(Thinking("Reading the cargo workspace..."))?;
    let ws = forge::workspace(&tx, &root, &snap).await?;

    let rs_entries: Vec<io::FileEntry> = snap
        .files
        .iter()
        .filter(|f| f.path.ends_with(".rs"))
        .cloned()
        .collect();
    report.rust_files = rs_entries.len();

    // sources of the Rust files (filled below, only when there is a cargo workspace)
    let mut texts: HashMap<String, String> = HashMap::new();

    match &ws {
        Some(ws) => {
            // ---- sources ----
            let readable: Vec<io::FileEntry> = rs_entries
                .iter()
                .filter(|f| f.bytes <= MAX_RS_BYTES)
                .take(MAX_RS_FILES)
                .cloned()
                .collect();
            let readable_set: HashSet<&str> = readable.iter().map(|f| f.path.as_str()).collect();
            report.skipped_big = rs_entries
                .iter()
                .filter(|f| !readable_set.contains(f.path.as_str()))
                .map(|f| f.path.clone())
                .filter(|p| !stats::is_test_path(p))
                .collect();

            let batches = io::plan_batches(&readable);
            let total = batches.len().max(1);
            for (i, batch) in batches.into_iter().enumerate() {
                let n = i + 1;
                event!(Thinking("Reading Rust sources, batch {n}/{total}..."))?;
                let (done, _unread) = io::read_resilient(&tx, &root, batch).await?;
                texts.extend(done);
            }

            // ---- module graph, dependencies, hints ----
            event!(Thinking("Checking modules, dependencies and code hints..."))?;
            let known: HashSet<String> = rs_entries.iter().map(|f| f.path.clone()).collect();
            let pkg_dirs: HashSet<&str> = ws.packages.iter().map(|p| p.dir.as_str()).collect();
            let foreign: Vec<String> = snap
                .files
                .iter()
                .filter_map(|f| f.path.strip_suffix("/Cargo.toml"))
                .filter(|d| !pkg_dirs.contains(d))
                .map(String::from)
                .collect();
            report.unused = unused::analyze(ws, &known, &texts, &foreign);
            if !foreign.is_empty() {
                report.unused_note = Some(format!(
                    "Directories with their own Cargo.toml outside of the workspace were skipped: {}.",
                    foreign.join(", ")
                ));
            }

            // the limit of lines counts the code only: doc comments and inline tests are left out
            for f in &mut stat_files {
                if let Some(text) = texts.get(&f.path) {
                    f.lines = stats::code_lines(text);
                }
            }

            let mut hints = BTreeMap::new();
            let mut undocumented = Vec::new();
            for (path, text) in &texts {
                if stats::is_test_path(path) {
                    continue;
                }
                let h = stats::code_hints(text);
                if !h.is_empty() {
                    hints.insert(path.clone(), h);
                }
                if !text.trim().is_empty() && source::module_doc(text).is_none() {
                    undocumented.push(path.clone());
                }
            }
            undocumented.sort();
            report.hints = hints;
            report.undocumented = undocumented;
            let pairs: Vec<(String, &str)> = texts
                .iter()
                .filter(|(p, _)| !stats::is_test_path(p))
                .map(|(p, t)| (p.clone(), t.as_str()))
                .collect();
            report.duplicates = stats::duplicates(&pairs, 10);

            // ---- compiler ----
            if check {
                let cmd = if clippy { "clippy" } else { "check" };
                event!(Thinking(
                    "Running `cargo {cmd}` (this can take a while on a cold build)..."
                ))?;
                report.compiler_label = format!("cargo {cmd}");
                report.findings = run::run_compiler(&tx, &root, clippy, ws).await?;
            } else {
                report.compiler_label = "off".into();
                report.findings =
                    Findings::skipped("Compiler analysis is disabled (analyzer = off).");
            }
        }
        None => {
            report.compiler_label = "none".into();
            report.findings = Findings::skipped(
                "No Cargo.toml in the project root: compiler diagnostics and module checks are available for Rust only. Use the `build` tool to compile other languages.",
            );
        }
    }

    report.large = stats::large_files(&stat_files, stats::LARGE_FILE_LINES);

    event!(Thinking(
        "Writing the report to `{OUT_DIR}/code-audit.md`..."
    ))?;
    let md = stats::render(&report, max);
    let file = format!("{OUT_DIR}/code-audit.md");
    io::write_file(&tx, &root, &file, &forge::with_notice("pretty", &md)).await?;
    info!("Project analyzed: `{}`", root.display());

    let answer = clip_answer(&md, &file);
    event!(Answer(answer))?;
    Ok(())
}

// ---------- backup ----------

#[log(path = %query.payload.path.as_deref().unwrap_or("default"))]
pub async fn handle_backup(tx: Sender<Bytes>, query: ToolQuery<BackupAction>) -> Result<()> {
    let ToolQuery {
        current_path,
        payload,
        ..
    } = query;
    let root = resolve_target_path(payload.path, current_path)?;
    let dest = clean(payload.dest).unwrap_or_else(|| "~/Backups".to_string());
    let dest_sh = lang::dest_expr(&dest).map_err(Error::Custom)?;
    if dest.starts_with('/') && Path::new(&dest).starts_with(&root) {
        return Err(Error::Custom(format!(
            "The destination `{dest}` is inside the project, the archive would end up in the next backups. Choose another directory."
        ))
        .into());
    }
    let _guard = forge::guard(&root).await?;

    event!(Thinking("Listing project files..."))?;
    let snap = forge::snapshot_with_reports(&tx, &root).await?;
    let mut files: Vec<String> = snap.files.iter().map(|f| f.path.clone()).collect();

    if payload.include_git.unwrap_or(false) {
        let res = io::sh(
            &tx,
            &root,
            "[ -d .git ] && find .git -type f 2>/dev/null\nexit 0",
        )
        .await?;
        files.extend(
            res.stdout
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty()),
        );
    }
    // a name with a line break cannot be passed through the list
    files.retain(|f| !f.contains('\n') && !f.is_empty());
    if files.is_empty() {
        return Err(Error::Custom(format!("Nothing to back up in `{}`.", root.display())).into());
    }
    let count = files.len();

    let name = lang::safe_name(&forge::project_name(&root));
    event!(Thinking("Archiving {count} files into `{dest}`..."))?;
    let script = lang::backup_script(&dest_sh, &name, &files);

    let res = io::sh_long(&tx, &root, &script).await?;
    let Some((out_path, size)) = lang::parse_output(&res.stdout) else {
        let reason = res.stderr.trim();
        return Err(Error::Custom(format!(
            "The backup failed{}",
            if reason.is_empty() {
                ".".to_string()
            } else {
                format!(": {reason}")
            }
        ))
        .into());
    };
    info!("Backup of `{}` created: `{out_path}`", root.display());

    let size = size
        .map(lang::human_size)
        .unwrap_or_else(|| "unknown size".into());
    let skipped = if snap.via_git {
        "files ignored by `.gitignore` and `target` are not included"
    } else {
        "`target`, `.git`, `node_modules` and files of the root `.gitignore` are not included"
    };
    let answer = format!("Backup created: `{out_path}` ({count} files, {size}); {skipped}.");
    event!(Answer(answer))?;
    Ok(())
}

// ---------- build ----------

#[log(path = %query.payload.path.as_deref().unwrap_or("default"))]
pub async fn handle_build(tx: Sender<Bytes>, query: ToolQuery<BuildAction>) -> Result<()> {
    let ToolQuery {
        current_path,
        payload,
        ..
    } = query;
    let root = resolve_target_path(payload.path, current_path)?;
    let opts = make_opts(
        payload.profile,
        payload.features,
        payload.all_features,
        payload.no_default_features,
        payload.package,
        payload.target,
        payload.args,
        payload.workspace,
    );
    let _guard = forge::guard(&root).await?;

    event!(Thinking("Detecting the build system..."))?;
    let names = io::root_names(&tx, &root).await?;
    let langs = run::pick_langs(payload.language.as_deref(), &names, &root)?;

    let outcome = run::build(&tx, &root, &names, &langs, &opts).await?;
    info!("Build finished in `{}`, ok: {}", root.display(), outcome.ok);

    event!(Answer(outcome.md))?;
    Ok(())
}

// ---------- test ----------

#[log(path = %query.payload.path.as_deref().unwrap_or("default"))]
pub async fn handle_test(tx: Sender<Bytes>, query: ToolQuery<TestAction>) -> Result<()> {
    let ToolQuery {
        current_path,
        payload,
        ..
    } = query;
    let root = resolve_target_path(payload.path, current_path)?;
    let name = clean(payload.name);
    let opts = make_opts(
        payload.profile,
        payload.features,
        payload.all_features,
        payload.no_default_features,
        payload.package,
        payload.target,
        payload.args,
        None,
    );
    let _guard = forge::guard(&root).await?;

    event!(Thinking("Detecting the build system..."))?;
    let names = io::root_names(&tx, &root).await?;
    let langs = run::pick_langs(payload.language.as_deref(), &names, &root)?;

    let outcome = run::test(&tx, &root, &names, &langs, name.as_deref(), &opts).await?;
    info!("Tests finished in `{}`, ok: {}", root.display(), outcome.ok);

    event!(Answer(outcome.md))?;
    Ok(())
}

// ---------- release ----------

#[log(path = %query.payload.path.as_deref().unwrap_or("default"))]
pub async fn handle_release(tx: Sender<Bytes>, query: ToolQuery<ReleaseAction>) -> Result<()> {
    let ToolQuery {
        current_path,
        payload,
        ..
    } = query;
    let root = resolve_target_path(payload.path, current_path)?;
    let branch = clean(payload.branch).unwrap_or_else(|| "main".to_string());
    let version = clean(payload.version);
    let _guard = forge::guard(&root).await?;

    let answer = run::release(&tx, &root, &branch, version.as_deref()).await?;

    event!(Answer(answer))?;
    Ok(())
}
