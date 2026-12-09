//! Stage 3: analysis without a resident language server.
//!
//! rust-analyzer keeps the whole project in RAM and needs a long-living process per workspace,
//! which does not scale to many parallel agent requests. Instead:
//!   1. `cargo check` / `cargo clippy --message-format=json` — a short-lived process on the client
//!      machine (the very same diagnostics rust-analyzer shows, memory is freed when it exits);
//!   2. cheap heuristics over the tree-sitter skeleton (long functions, `unwrap` hot spots, ...).
//!
//! Concurrency is bounded by the limiter in `fluor::scan`.

use super::{io, model::*, ts_stage};
use crate::prelude::*;
use std::{collections::HashMap as Map, fmt::Write};

const LONG_FN_LINES: usize = 80;
const HIGH_FANOUT: usize = 20;
const DUP_MIN_LINES: usize = 15;
const UNWRAP_HEAVY: usize = 3;
const CLONE_HEAVY: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Analyzer {
    Off,
    Check,
    Clippy,
}

// ---------- compiler diagnostics ----------

/// `excluded`: packages to skip (ignored by git). `known`: scanned `.rs` files; diagnostics in other
/// project files (ignored or out of the selected scope) are dropped.
pub async fn run(
    tx: &Sender<Bytes>,
    root: &Path,
    mode: Analyzer,
    excluded: &[String],
    known: Option<&HashSet<String>>,
) -> Result<Findings> {
    let cargo_cmd = match mode {
        Analyzer::Off => return Ok(Findings::skipped()),
        Analyzer::Check => "check",
        Analyzer::Clippy => "clippy",
    };

    // `json-diagnostic-short` keeps the `rendered` field short; `nice` is used when available.
    let clippy_guard = if mode == Analyzer::Clippy {
        "cargo clippy --version >/dev/null 2>&1 || { echo 'clippy is not installed (rustup component add clippy)' >&2; exit 3; }\n"
    } else {
        ""
    };
    let excl = excluded
        .iter()
        .map(|n| format!("--exclude {}", io::shell_quote(n)))
        .collect::<Vec<_>>()
        .join(" ");
    let script = format!(
        "command -v cargo >/dev/null 2>&1 || {{ echo 'cargo not found in PATH' >&2; exit 127; }}\n\
         {clippy_guard}\
         NICE=''; command -v nice >/dev/null 2>&1 && NICE='nice -n 10'\n\
         CARGO_TERM_COLOR=never $NICE cargo {cargo_cmd} --workspace {excl} --all-targets \
         --message-format=json-diagnostic-short 2>/dev/null | grep '\"reason\":\"compiler-message\"'\n\
         exit 0"
    );

    let res = io::sh(tx, root, &script, Duration::from_secs(600)).await?;
    if !res.success {
        return Ok(Findings::unavailable(format!(
            "`cargo {cargo_cmd}` could not be started: {}",
            res.stderr.trim()
        )));
    }

    let mut diagnostics = parse_messages(&res.stdout, root);
    if let Some(known) = known {
        diagnostics.retain(|d| !d.file.ends_with(".rs") || known.contains(&d.file));
    }

    Ok(Findings {
        ran: true,
        note: None,
        diagnostics,
    })
}

fn parse_messages(stdout: &str, root: &Path) -> Vec<Diag> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    for raw in stdout.lines() {
        let raw = raw.trim();
        if !raw.starts_with('{') {
            continue;
        }
        let Ok(v) = serde_json::from_str::<JsonValue>(raw) else {
            continue;
        };
        if v["reason"] != "compiler-message" {
            continue;
        }
        let m = &v["message"];
        let level = m["level"].as_str().unwrap_or("");
        if level != "error" && level != "warning" {
            continue;
        }

        let text = m["message"].as_str().unwrap_or("").trim().to_string();
        let spans = m["spans"].as_array().cloned().unwrap_or_default();
        if spans.is_empty()
            && (text.starts_with("aborting due to")
                || text.starts_with("could not compile")
                || text.contains("warning emitted")
                || text.contains("warnings emitted"))
        {
            continue;
        }

        let span = spans
            .iter()
            .find(|s| s["is_primary"].as_bool() == Some(true))
            .or_else(|| spans.first());
        let (mut file, line, col) = match span {
            Some(s) => (
                s["file_name"].as_str().unwrap_or("").replace('\\', "/"),
                s["line_start"].as_u64().unwrap_or(0) as u32,
                s["column_start"].as_u64().unwrap_or(0) as u32,
            ),
            None => (String::new(), 0, 0),
        };
        // only the project's own files (skip registry crates / std)
        if let Ok(rel) = Path::new(&file).strip_prefix(root) {
            file = rel.to_string_lossy().replace('\\', "/");
        } else if file.starts_with('/') || file.contains(".cargo/registry") {
            continue;
        }

        let children = m["children"].as_array().cloned().unwrap_or_default();
        let help = children
            .iter()
            .find(|c| c["level"] == "help")
            .and_then(|c| c["message"].as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let applicable = |s: &JsonValue| {
            !s["suggested_replacement"].is_null()
                && s["suggestion_applicability"] == "MachineApplicable"
        };
        let autofix = spans.iter().any(applicable)
            || children
                .iter()
                .filter_map(|c| c["spans"].as_array())
                .flatten()
                .any(applicable);

        let code = m["code"]["code"].as_str().unwrap_or("").to_string();
        // `--all-targets` reports the same lib warning for lib and test builds
        if !seen.insert((file.clone(), line, col, code.clone(), text.clone())) {
            continue;
        }
        out.push(Diag {
            file,
            line,
            col,
            level: level.to_string(),
            code,
            message: text,
            help,
            autofix,
        });
    }

    let rank = |l: &str| if l == "error" { 0 } else { 1 };
    out.sort_by(|a, b| {
        (rank(&a.level), &a.file, a.line).cmp(&(rank(&b.level), &b.file, b.line))
    });
    out
}

// ---------- heuristics over the skeleton ----------

#[derive(Debug, Default)]
pub struct Heuristics {
    pub long_fns: Vec<String>,
    pub high_fanout: Vec<String>,
    pub duplicates: Vec<String>,
    pub unwrap_heavy: Vec<String>,
    pub panics: Vec<String>,
    pub clone_heavy: Vec<String>,
}

impl Heuristics {
    pub fn total(&self) -> usize {
        self.long_fns.len()
            + self.high_fanout.len()
            + self.duplicates.len()
            + self.unwrap_heavy.len()
            + self.panics.len()
            + self.clone_heavy.len()
    }
}

pub fn heuristics(crates: &[CrateSyntax]) -> Heuristics {
    let mut h = Heuristics::default();
    let mut dups: Map<(String, usize), Vec<String>> = Map::new();
    // (weight, text) to sort the noisiest first
    let mut long = Vec::new();
    let mut fan = Vec::new();
    let mut unw = Vec::new();
    let mut pan = Vec::new();
    let mut clo = Vec::new();

    for f in ts_stage::unique_files(crates) {
        for s in f.symbols.iter().filter(|s| s.kind == "fn") {
            let owner = s
                .impl_of
                .as_deref()
                .map(|t| format!("{t}::"))
                .unwrap_or_default();
            let at = format!("{}:{}", f.path, s.start_line);
            let name = format!("`{owner}{}`", s.name);

            if s.size >= LONG_FN_LINES {
                long.push((s.size, format!("{name} — {} lines ({at})", s.size)));
            }
            if s.calls.len() >= HIGH_FANOUT {
                fan.push((
                    s.calls.len(),
                    format!("{name} — {} distinct calls ({at})", s.calls.len()),
                ));
            }
            if s.unwraps >= UNWRAP_HEAVY {
                unw.push((
                    s.unwraps,
                    format!("{name} — {} × unwrap/expect ({at})", s.unwraps),
                ));
            }
            if s.panics > 0 {
                pan.push((
                    s.panics,
                    format!("{name} — {} × panic!/todo!/unimplemented! ({at})", s.panics),
                ));
            }
            if s.clones >= CLONE_HEAVY {
                clo.push((s.clones, format!("{name} — {} × clone() ({at})", s.clones)));
            }
            if s.size >= DUP_MIN_LINES {
                dups.entry((s.name.clone(), s.size)).or_default().push(at);
            }
        }
    }

    let sorted = |mut v: Vec<(usize, String)>| -> Vec<String> {
        v.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        v.into_iter().map(|x| x.1).collect()
    };
    h.long_fns = sorted(long);
    h.high_fanout = sorted(fan);
    h.unwrap_heavy = sorted(unw);
    h.panics = sorted(pan);
    h.clone_heavy = sorted(clo);

    let mut d: Vec<_> = dups.into_iter().filter(|(_, v)| v.len() > 1).collect();
    d.sort_by(|a, b| a.0.cmp(&b.0));
    h.duplicates = d
        .into_iter()
        .map(|((name, size), places)| {
            format!("possible duplicate `{name}` ({size} lines): {}", places.join(", "))
        })
        .collect();
    h
}

// ---------- rendering ----------

fn list(md: &mut String, title: &str, items: &[String], max: usize) {
    if items.is_empty() {
        return;
    }
    let _ = writeln!(md, "### {title} ({})\n", items.len());
    for i in items.iter().take(max) {
        let _ = writeln!(md, "- {i}");
    }
    if items.len() > max {
        let _ = writeln!(md, "- … and {} more", items.len() - max);
    }
    md.push('\n');
}

/// Diagnostics with the same `(level, file, code, message)` collapsed into one entry.
struct Group<'a> {
    first: &'a Diag,
    count: usize,
    min_line: u32,
    max_line: u32,
    autofix: bool,
}

fn group_diagnostics(diags: &[Diag]) -> Vec<Group<'_>> {
    let mut index: Map<(&str, &str, &str, &str), usize> = Map::new();
    let mut groups: Vec<Group> = Vec::new();

    for d in diags {
        let key = (d.level.as_str(), d.file.as_str(), d.code.as_str(), d.message.as_str());
        match index.get(&key) {
            Some(&i) => {
                let g = &mut groups[i];
                g.count += 1;
                g.min_line = g.min_line.min(d.line);
                g.max_line = g.max_line.max(d.line);
                g.autofix |= d.autofix;
            }
            None => {
                index.insert(key, groups.len());
                groups.push(Group {
                    first: d,
                    count: 1,
                    min_line: d.line,
                    max_line: d.line,
                    autofix: d.autofix,
                });
            }
        }
    }
    groups
}

fn render_group(g: &Group) -> String {
    let d = g.first;
    let place = if d.file.is_empty() {
        "(no location)".to_string()
    } else if g.count == 1 {
        format!("{}:{}:{}", d.file, d.line, d.col)
    } else if g.min_line == g.max_line {
        format!("{}:{} ({}×)", d.file, g.min_line, g.count)
    } else {
        format!("{}:{}..{} ({}×)", d.file, g.min_line, g.max_line, g.count)
    };
    let code = if d.code.is_empty() {
        String::new()
    } else {
        format!(" `{}`:", d.code)
    };
    let help = d
        .help
        .as_deref()
        .map(|h| format!(" — 💡 {h}"))
        .unwrap_or_default();
    let fix = if g.autofix { " _(auto-fix)_" } else { "" };
    format!("`{place}`{code} {}{help}{fix}", d.message)
}

/// Renders `analysis.md`.
pub fn render(f: &Findings, unused: &Unused, h: &Heuristics, mode: Analyzer, max: usize) -> String {
    let mut md = String::from("# Analysis\n\n");

    // ---- compiler diagnostics ----
    let _ = writeln!(
        md,
        "## Compiler diagnostics ({})\n",
        match mode {
            Analyzer::Off => "off",
            Analyzer::Check => "cargo check",
            Analyzer::Clippy => "cargo clippy",
        }
    );
    if let Some(n) = &f.note {
        let _ = writeln!(md, "> {n}\n");
    }
    if f.ran {
        let errors = f.diagnostics.iter().filter(|d| d.level == "error").count();
        let warnings = f.diagnostics.len() - errors;
        let fixable = f.diagnostics.iter().filter(|d| d.autofix).count();
        let _ = writeln!(
            md,
            "Errors: **{errors}**, warnings: **{warnings}**, auto-fixable: {fixable}\n"
        );

        // most frequent lints
        let mut by_code: Map<&str, usize> = Map::new();
        for d in f.diagnostics.iter().filter(|d| !d.code.is_empty()) {
            *by_code.entry(d.code.as_str()).or_default() += 1;
        }
        let mut codes: Vec<_> = by_code.into_iter().collect();
        codes.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        if !codes.is_empty() {
            let _ = writeln!(md, "**Most frequent lints:**");
            for (code, n) in codes.iter().take(10) {
                let _ = writeln!(md, "- `{code}` × {n}");
            }
            md.push('\n');
        }

        for level in ["error", "warning"] {
            let of_level: Vec<Diag> = f
                .diagnostics
                .iter()
                .filter(|d| d.level == level)
                .cloned()
                .collect();
            if of_level.is_empty() {
                continue;
            }
            let groups = group_diagnostics(&of_level);
            let _ = writeln!(
                md,
                "### {level}s ({} in {} group{})\n",
                of_level.len(),
                groups.len(),
                if groups.len() == 1 { "" } else { "s" }
            );
            for g in groups.iter().take(max) {
                let _ = writeln!(md, "- {}", render_group(g));
            }
            if groups.len() > max {
                let _ = writeln!(md, "- … and {} more groups", groups.len() - max);
            }
            md.push('\n');
        }
        if f.diagnostics.is_empty() {
            let _ = writeln!(md, "No diagnostics. ✅\n");
        }
    }

    // ---- unused dependencies ----
    let _ = writeln!(md, "## Unused dependencies (heuristic)\n");
    if unused.deps.is_empty() {
        let _ = writeln!(md, "None found.\n");
    } else {
        for d in unused.deps.iter().take(max) {
            let kind = if d.kind == "normal" { String::new() } else { format!(" ({})", d.kind) };
            let _ = writeln!(md, "- `{}`: `{}`{kind} — {}", d.package, d.name, d.reason);
        }
        if unused.deps.len() > max {
            let _ = writeln!(md, "- … and {} more", unused.deps.len() - max);
        }
        let _ = writeln!(
            md,
            "\n> Name-based check: it can miss crates whose library name differs from the package \
             name, and flags crates that are only needed to enable features of other crates \
             (e.g. `openssl` with `vendored`). For a precise answer use `cargo machete` or \
             `cargo +nightly udeps`.\n"
        );
    }

    // ---- unused files ----
    let _ = writeln!(md, "## Unused source files\n");
    if unused.files.is_empty() {
        let _ = writeln!(md, "None found.\n");
    } else {
        let _ = writeln!(
            md,
            "`.rs` files that no `mod` declaration reaches (files starting with `_` are ignored):\n"
        );
        for p in unused.files.iter().take(max) {
            let _ = writeln!(md, "- `{p}`");
        }
        if unused.files.len() > max {
            let _ = writeln!(md, "- … and {} more", unused.files.len() - max);
        }
        md.push('\n');
    }

    // ---- heuristics ----
    let _ = writeln!(md, "## Improvement hints (heuristics)\n");
    if h.total() == 0 {
        let _ = writeln!(md, "Nothing suspicious found.");
    }
    list(&mut md, "Long functions", &h.long_fns, max);
    list(&mut md, "High fan-out", &h.high_fanout, max);
    list(&mut md, "`unwrap` / `expect` hot spots", &h.unwrap_heavy, max);
    list(&mut md, "Panicking macros", &h.panics, max);
    list(&mut md, "Excessive `clone()`", &h.clone_heavy, max);
    list(&mut md, "Possible duplicates", &h.duplicates, max);
    md
}
