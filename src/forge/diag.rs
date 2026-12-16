//! Compiler diagnostics: parsing of `cargo check` / `cargo clippy --message-format=json` and the
//! Markdown rendering of them (grouped, so that one lint repeated 40 times takes one line).

use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fmt::Write,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone)]
pub struct Diag {
    pub file: String,
    pub line: u32,
    pub col: u32,
    /// error | warning
    pub level: String,
    pub code: String,
    pub message: String,
    /// First `help:` hint of the compiler / clippy.
    pub help: Option<String>,
    /// The compiler offers a machine-applicable fix (`cargo fix` / `clippy --fix`).
    pub autofix: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Findings {
    pub ran: bool,
    pub note: Option<String>,
    pub diagnostics: Vec<Diag>,
}

impl Findings {
    pub fn skipped(note: &str) -> Self {
        Self {
            ran: false,
            note: Some(note.to_string()),
            diagnostics: vec![],
        }
    }

    pub fn errors(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.level == "error")
            .count()
    }

    pub fn warnings(&self) -> usize {
        self.diagnostics.len() - self.errors()
    }
}

/// Parses the `compiler-message` lines of cargo's JSON output.
///
/// Cargo reports file names relative to the workspace root (`workspace_root`), while the analysis
/// is relative to `root`, the directory of the caller. Paths become relative to `root`; files
/// outside of it (other crates of the workspace, the registry, std) are skipped.
pub fn parse_messages(stdout: &str, root: &Path, workspace_root: &Path) -> Vec<Diag> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    for raw in stdout.lines() {
        let raw = raw.trim();
        if !raw.starts_with('{') {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(raw) else {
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
        // only the files under `root`
        if !file.is_empty() {
            let abs = if Path::new(&file).is_absolute() {
                PathBuf::from(&file)
            } else {
                workspace_root.join(&file)
            };
            match abs.strip_prefix(root) {
                Ok(rel) => file = rel.to_string_lossy().replace('\\', "/"),
                Err(_) => continue,
            }
        }

        let children = m["children"].as_array().cloned().unwrap_or_default();
        let help = children
            .iter()
            .find(|c| c["level"] == "help")
            .and_then(|c| c["message"].as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let applicable = |s: &Value| {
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
        // `--all-targets` reports the same lib warning for the lib and the test build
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
    out.sort_by(|a, b| (rank(&a.level), &a.file, a.line).cmp(&(rank(&b.level), &b.file, b.line)));
    out
}

/// Diagnostics with the same `(level, file, code, message)` collapsed into one entry.
struct Group<'a> {
    first: &'a Diag,
    count: usize,
    min_line: u32,
    max_line: u32,
    autofix: bool,
}

fn group<'a>(diags: &'a [&'a Diag]) -> Vec<Group<'a>> {
    let mut index: HashMap<(&str, &str, &str, &str), usize> = HashMap::new();
    let mut groups: Vec<Group> = Vec::new();

    for d in diags {
        let key = (
            d.level.as_str(),
            d.file.as_str(),
            d.code.as_str(),
            d.message.as_str(),
        );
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
        format!("{}:{} ({}x)", d.file, g.min_line, g.count)
    } else {
        format!("{}:{}..{} ({}x)", d.file, g.min_line, g.max_line, g.count)
    };
    let code = if d.code.is_empty() {
        String::new()
    } else {
        format!(" `{}`:", d.code)
    };
    let help = d
        .help
        .as_deref()
        .map(|h| format!(" Hint: {h}"))
        .unwrap_or_default();
    let fix = if g.autofix {
        " (auto-fix available)"
    } else {
        ""
    };
    format!("`{place}`{code} {}{help}{fix}", d.message)
}

/// Renders the compiler section of `analysis.md`. `label`: e.g. `cargo check`.
pub fn render(f: &Findings, label: &str, max: usize) -> String {
    let mut md = String::new();
    let _ = writeln!(md, "## Compiler diagnostics ({label})\n");
    if let Some(n) = &f.note {
        let _ = writeln!(md, "> {n}\n");
    }
    if !f.ran {
        return md;
    }

    let fixable = f.diagnostics.iter().filter(|d| d.autofix).count();
    let _ = writeln!(
        md,
        "Errors: **{}**, warnings: **{}**, auto-fixable: {fixable}\n",
        f.errors(),
        f.warnings()
    );

    let mut by_code: HashMap<&str, usize> = HashMap::new();
    for d in f.diagnostics.iter().filter(|d| !d.code.is_empty()) {
        *by_code.entry(d.code.as_str()).or_default() += 1;
    }
    let mut codes: Vec<_> = by_code.into_iter().collect();
    codes.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    if !codes.is_empty() {
        let _ = writeln!(md, "Most frequent lints:");
        for (code, n) in codes.iter().take(10) {
            let _ = writeln!(md, "- `{code}` x {n}");
        }
        md.push('\n');
    }

    for level in ["error", "warning"] {
        let of_level: Vec<&Diag> = f.diagnostics.iter().filter(|d| d.level == level).collect();
        if of_level.is_empty() {
            continue;
        }
        let groups = group(&of_level);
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
            let _ = writeln!(md, "- ... and {} more groups", groups.len() - max);
        }
        md.push('\n');
    }
    if f.diagnostics.is_empty() {
        let _ = writeln!(md, "No diagnostics.\n");
    }
    md
}
