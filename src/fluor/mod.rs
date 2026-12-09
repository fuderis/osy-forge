//! `fluor` — fast project scanner.
//!
//! Three stages (all file system access is done on the client through `confirmed_script`):
//!   1. `cargo_stage`   — workspace topology, targets, dependencies;
//!   2. `ts_stage`      — syntax skeleton through tree-sitter;
//!   3. `analyze_stage` — compiler diagnostics (`cargo check` / `clippy`) + heuristics.
//!
//! Results are written to `docs/fluor/{structure,syntax,analysis}.md`.
//! Everything ignored by `.gitignore` is skipped.

pub mod analyze_stage;
pub mod cargo_stage;
pub mod ignore;
pub mod io;
pub mod model;
pub mod ts_stage;
pub mod unused;

pub use analyze_stage::Analyzer;

use crate::prelude::*;
use model::*;
use std::sync::OnceLock;
use tokio::sync::Semaphore;

const OUT_DIR: &str = "docs/fluor";
/// Scans running at the same time (each one may spawn `cargo check` on the client).
const MAX_CONCURRENT_SCANS: usize = 2;
/// Hard cap of scanned files per run.
const MAX_FILES: usize = 4000;

#[derive(Debug, Clone)]
pub struct ScanOptions {
    pub crate_filter: Option<String>,
    pub include_private: bool,
    pub include_calls: bool,
    pub analyzer: Analyzer,
    pub max_items: usize,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            crate_filter: None,
            include_private: true,
            include_calls: true,
            analyzer: Analyzer::Check,
            max_items: 50,
        }
    }
}

/// Supported project languages. Add a variant + a `scan_<lang>` function for a new language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Language {
    Rust,
    // TODO: TypeScript (package.json), Python (pyproject.toml), Go (go.mod)
}

fn limiter() -> &'static Semaphore {
    static L: OnceLock<Semaphore> = OnceLock::new();
    L.get_or_init(|| Semaphore::new(MAX_CONCURRENT_SCANS))
}

/// One scan per project at a time (a second request waits instead of doubling the load).
fn root_lock(root: &Path) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<std::sync::Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    let map = LOCKS.get_or_init(Default::default);
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    guard.entry(root.to_path_buf()).or_default().clone()
}

async fn thinking(tx: &Sender<Bytes>, msg: impl Into<String>) -> Result<()> {
    tx.send(Event::Thinking(msg.into()).into()).await?;
    Ok(())
}

async fn detect_language(tx: &Sender<Bytes>, root: &Path) -> Result<Language> {
    let script = "for f in Cargo.toml package.json pyproject.toml requirements.txt go.mod; do [ -f \"$f\" ] && echo \"$f\"; done\nexit 0";
    let res = io::sh(tx, root, script, Duration::from_secs(30)).await?;
    let found: Vec<&str> = res.stdout.lines().map(str::trim).collect();

    if found.contains(&"Cargo.toml") {
        return Ok(Language::Rust);
    }
    let other = if found.contains(&"package.json") {
        Some("JavaScript/TypeScript")
    } else if found.contains(&"pyproject.toml") || found.contains(&"requirements.txt") {
        Some("Python")
    } else if found.contains(&"go.mod") {
        Some("Go")
    } else {
        None
    };
    Err(Error::Custom(match other {
        Some(l) => format!("A {l} project was detected, but only Rust is supported by `fluor` for now."),
        None => format!("No supported project found in `{}` (expected Cargo.toml).", root.display()),
    })
    .into())
}

/// Scans the project and writes the reports. Returns a short summary for the model.
pub async fn scan(tx: &Sender<Bytes>, root: &Path, opts: &ScanOptions) -> Result<String> {
    let lock = root_lock(root);
    let _guard = lock.lock().await;
    let _permit = limiter()
        .acquire()
        .await
        .map_err(|e| Error::Custom(format!("Scan limiter is closed: {e}")))?;

    thinking(tx, "Detecting project language...").await?;
    match detect_language(tx, root).await? {
        Language::Rust => scan_rust(tx, root, opts).await,
    }
}

async fn scan_rust(tx: &Sender<Bytes>, root: &Path, opts: &ScanOptions) -> Result<String> {
    let max = opts.max_items.max(1);

    // ---- stage 1: cargo ----
    thinking(tx, "Stage 1/3: reading workspace topology (cargo metadata)...").await?;
    let mut ws = cargo_stage::collect_workspace(tx, root).await?;
    let rules = ignore::IgnoreRules::load(tx, &ws.root).await?;
    cargo_stage::drop_ignored(tx, &mut ws, &rules).await?;

    let selected = ts_stage::select_targets(&ws, opts.crate_filter.as_deref());
    if selected.is_empty() {
        return Err(Error::Custom(match &opts.crate_filter {
            Some(f) => format!("No package or target matches the filter `{f}`."),
            None if !ws.ignored.is_empty() => {
                "All workspace packages are ignored by .gitignore.".to_string()
            }
            None => "No cargo targets found.".to_string(),
        })
        .into());
    }
    let structure_md = cargo_stage::render(&ws, max);

    // ---- stage 2: tree-sitter ----
    thinking(tx, "Stage 2/3: building the syntax skeleton (tree-sitter)...").await?;
    let dirs = ts_stage::source_dirs(&selected);
    let listing = io::list_files(tx, &ws.root, &dirs, "rs").await?;
    let via_git = listing.via_git;
    let mut list = listing.files;
    // second layer: the own `.gitignore` matcher (tracked-but-ignored files, no-git directories)
    let before = list.len();
    list.retain(|(p, _)| !rules.is_ignored(p, false));
    let filtered_by_rules = before - list.len();
    let mut truncated = 0;
    if list.len() > MAX_FILES {
        truncated = list.len() - MAX_FILES;
        list.truncate(MAX_FILES);
    }
    let known: HashSet<String> = list.iter().map(|(p, _)| p.clone()).collect();

    let batches = io::plan_batches(&list);
    let total = batches.len().max(1);
    let mut syntaxes: HashMap<String, FileSyntax> = HashMap::new();
    let mut unread: HashMap<String, String> = HashMap::new();
    for (i, batch) in batches.into_iter().enumerate() {
        thinking(tx, format!("Stage 2/3: parsing sources, batch {}/{total}...", i + 1)).await?;
        let (sources, bad) = io::read_resilient(tx, &ws.root, batch).await?;
        unread.extend(bad);
        for fs in ts_stage::parse_batch(sources).await? {
            syntaxes.insert(fs.path.clone(), fs);
        }
    }

    let built = ts_stage::build_crates(
        &ws,
        &selected,
        &syntaxes,
        &unread,
        opts.include_private,
        opts.include_calls,
    );
    drop(syntaxes);
    let crates = built.crates;

    let mut syntax_md = ts_stage::render(&crates, max);
    if !via_git {
        syntax_md.push_str("\n> ℹ Not a git repository: `.gitignore` was not applied (only `target`, `.git`, `node_modules` are skipped).\n");
    }
    if truncated > 0 {
        syntax_md.push_str(&format!("\n> ⚠ {truncated} files were skipped (limit {MAX_FILES}).\n"));
    }

    let selected_pkgs: HashSet<String> = selected.iter().map(|(p, _)| p.name.clone()).collect();
    let unused = Unused {
        deps: unused::dependencies(&ws, &selected_pkgs, &built.refs),
        files: unused::files(&crates),
    };
    let heur = analyze_stage::heuristics(&crates);

    // ---- stage 3: diagnostics ----
    if opts.analyzer != Analyzer::Off {
        thinking(
            tx,
            "Stage 3/3: running compiler diagnostics (this can take a while on a cold build)...",
        )
        .await?;
    }
    let findings =
        analyze_stage::run(tx, &ws.root, opts.analyzer, &ws.ignored, Some(&known)).await?;
    let analysis_md = analyze_stage::render(&findings, &unused, &heur, opts.analyzer, max);

    // ---- reports ----
    thinking(tx, format!("Writing reports to `{OUT_DIR}/`...")).await?;
    // remove reports of older versions (`01_structure.md`, `02_syntax.md`, `03_analysis.md`)
    let _ = io::sh(
        tx,
        &ws.root,
        &format!("rm -f {OUT_DIR}/01_structure.md {OUT_DIR}/02_syntax.md {OUT_DIR}/03_analysis.md\nexit 0"),
        Duration::from_secs(30),
    )
    .await;
    let files = [
        ("structure.md", &structure_md),
        ("syntax.md", &syntax_md),
        ("analysis.md", &analysis_md),
    ];
    for (name, body) in files {
        io::write_file(tx, &ws.root, &format!("{OUT_DIR}/{name}"), body).await?;
    }

    // ---- summary ----
    let uniq = ts_stage::unique_files(&crates);
    let count = |pred: fn(&str) -> bool| {
        uniq.iter()
            .flat_map(|f| f.symbols.iter())
            .filter(|s| pred(&s.kind))
            .count()
    };
    let fns = count(|k| k == "fn");
    let types = count(|k| matches!(k, "struct" | "enum" | "trait" | "union" | "type"));
    let errors = findings.diagnostics.iter().filter(|d| d.level == "error").count();
    let warnings = findings.diagnostics.len() - errors;

    let mut s = format!(
        "Scanned Rust project `{}`: {} packages, {} files, {fns} functions, {types} types.\n",
        ws.root.display(),
        ws.packages.len(),
        uniq.len(),
    );
    if !ws.ignored.is_empty() || filtered_by_rules > 0 {
        s.push_str(&format!(
            "Excluded by .gitignore: {} package(s){}{}.\n",
            ws.ignored.len(),
            if ws.ignored.is_empty() { String::new() } else { format!(" ({})", ws.ignored.join(", ")) },
            if filtered_by_rules > 0 { format!(", {filtered_by_rules} more file(s)") } else { String::new() },
        ));
    }
    if findings.ran {
        s.push_str(&format!("Compiler: {errors} errors, {warnings} warnings.\n"));
        for d in findings.diagnostics.iter().filter(|d| d.level == "error").take(5) {
            s.push_str(&format!("  - {}:{}: {}\n", d.file, d.line, d.message));
        }
    } else if let Some(n) = &findings.note {
        s.push_str(&format!("Compiler analysis skipped: {n}\n"));
    }
    s.push_str(&format!(
        "Unused dependencies: {}, unused source files: {}.\n",
        unused.deps.len(),
        unused.files.len()
    ));
    if !unread.is_empty() {
        s.push_str(&format!(
            "WARNING: {} files could not be read, the skeleton is incomplete (see syntax.md).\n",
            unread.len()
        ));
    }
    s.push_str(&format!("Heuristic hints: {}.\n", heur.total()));
    s.push_str(&format!(
        "Reports:\n- {OUT_DIR}/structure.md\n- {OUT_DIR}/syntax.md\n- {OUT_DIR}/analysis.md"
    ));
    Ok(s)
}
