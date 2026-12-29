//! Compiler diagnostics: parsing of `cargo check` / `cargo clippy --message-format=json` and the
//! Markdown rendering of them (grouped, so that one lint repeated 40 times takes one line).

use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fmt::Write,
    path::{Path, PathBuf},
};

/// One diagnostic of the compiler or of clippy.
#[derive(Debug, Clone)]
pub struct Diag {
    /// File of the primary span.
    pub file: String,
    /// Line of the primary span, counted from 1.
    pub line: u32,
    /// Column of the primary span, counted from 1.
    pub col: u32,
    /// error | warning
    pub level: String,
    /// Code of the error or lint, empty if the diagnostic has none.
    pub code: String,
    /// Text of the diagnostic.
    pub message: String,
    /// Source line of the primary span.
    pub snippet: String,
    /// First `help:` hint of the compiler / clippy.
    pub help: Option<String>,
    /// The compiler offers a machine-applicable fix (`cargo fix` / `clippy --fix`).
    pub autofix: bool,
}

/// The result of running the compiler over a project.
#[derive(Debug, Clone, Default)]
pub struct Findings {
    /// Whether the compiler was run at all.
    pub ran: bool,
    /// Why it was not run, or what else the reader should know.
    pub note: Option<String>,
    /// Errors and warnings reported by the compiler.
    pub diagnostics: Vec<Diag>,
}

impl Findings {
    /// Findings of a run that did not happen, with the reason.
    pub fn skipped(note: &str) -> Self {
        Self {
            ran: false,
            note: Some(note.to_string()),
            diagnostics: vec![],
        }
    }

    /// Number of errors.
    pub fn errors(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.level == "error")
            .count()
    }

    /// Number of warnings.
    pub fn warnings(&self) -> usize {
        self.diagnostics.len() - self.errors()
    }
}

/// Diagnostics with the same `(level, file, code, message)` collapsed into one entry.
struct Group<'a> {
    first: &'a Diag,
    lines: Vec<u32>,
    autofix: bool,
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
        let snippet = span
            .and_then(|s| s["text"][0]["text"].as_str())
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        out.push(Diag {
            snippet,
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
                if !g.lines.contains(&d.line) {
                    g.lines.push(d.line);
                }
                g.autofix |= d.autofix;
            }
            None => {
                index.insert(key, groups.len());
                groups.push(Group {
                    first: d,
                    lines: vec![d.line],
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
    } else if let [_] = g.lines[..] {
        format!("{}:{}:{}", d.file, d.line, d.col)
    } else {
        let lines: Vec<String> = g.lines.iter().map(u32::to_string).collect();
        format!("{}:{}", d.file, lines.join(","))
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
    let source = match d.snippet.as_str() {
        "" => String::new(),
        s if s.contains('`') => format!(" `` {s} ``"),
        s => format!(" `{s}`"),
    };
    format!("`{place}`{code} {}{source}{help}{fix}", d.message)
}

/// Renders the compiler section of the report; empty if there is nothing to tell. `label`: e.g.
/// `cargo check`.
pub fn render(f: &Findings, label: &str, max: usize) -> String {
    let mut md = String::new();
    if f.note.is_none() && f.diagnostics.is_empty() {
        return md;
    }
    let _ = writeln!(md, "## Compiler diagnostics ({label})\n");
    let _ = writeln!(
        md,
        "Errors break the build, warnings often hide bugs: fix both.\n"
    );
    if let Some(n) = &f.note {
        let _ = writeln!(md, "> {n}\n");
    }

    for level in ["error", "warning"] {
        let of_level: Vec<&Diag> = f.diagnostics.iter().filter(|d| d.level == level).collect();
        if of_level.is_empty() {
            continue;
        }
        let groups = group(&of_level);
        let _ = writeln!(md, "### {level}s\n");
        for g in groups.iter().take(max) {
            let _ = writeln!(md, "- {}", render_group(g));
        }
        if groups.len() > max {
            let _ = writeln!(md, "- ... and {} more groups", groups.len() - max);
        }
        md.push('\n');
    }
    md
}

#[cfg(test)]
mod tests {
    use crate::forge::diag::{Findings, parse_messages, render};
    use std::path::Path;

    fn msg(level: &str, code: &str, text: &str, file: &str, line: u32, extra: &str) -> String {
        format!(
            r#"{{"reason":"compiler-message","message":{{"level":"{level}","message":"{text}","code":{{"code":"{code}"}},"spans":[{{"file_name":"{file}","line_start":{line},"column_start":5,"is_primary":true,"suggested_replacement":null}}],"children":[{extra}]}}}}"#
        )
    }

    #[test]
    fn parses_sorts_and_dedups() {
        let help = r#"{"level":"help","message":"remove it","spans":[{"suggested_replacement":"","suggestion_applicability":"MachineApplicable"}]}"#;
        let out = [
        "Compiling x v0.1.0".to_string(),
        msg("warning", "unused_imports", "unused import: `std::fmt`", "src/a.rs", 3, help),
        msg("warning", "unused_imports", "unused import: `std::fmt`", "src/a.rs", 3, help), // duplicate
        msg("error", "E0425", "cannot find value `x`", "src/b.rs", 9, ""),
        msg("warning", "dead_code", "function never used", "/home/u/.cargo/registry/src/dep/lib.rs", 1, ""),
        msg("warning", "dead_code", "function never used", "/proj/src/c.rs", 7, ""),
        r#"{"reason":"compiler-message","message":{"level":"error","message":"aborting due to 1 previous error","code":null,"spans":[],"children":[]}}"#.to_string(),
        "not json".to_string(),
    ]
    .join("\n");

        let d = parse_messages(&out, Path::new("/proj"), Path::new("/proj"));
        let got: Vec<(&str, &str, u32)> = d
            .iter()
            .map(|x| (x.level.as_str(), x.file.as_str(), x.line))
            .collect();
        assert_eq!(
            got,
            [
                ("error", "src/b.rs", 9),
                ("warning", "src/a.rs", 3),
                ("warning", "src/c.rs", 7)
            ]
        );
        assert!(d[1].autofix);
        assert_eq!(d[1].help.as_deref(), Some("remove it"));
        assert!(!d[0].autofix);
    }

    #[test]
    fn rendering_groups_repeated_lints() {
        let lines: Vec<String> = (1..=5)
            .map(|i| {
                msg(
                    "warning",
                    "clippy::needless_return",
                    "unneeded `return`",
                    "src/a.rs",
                    i * 10,
                    "",
                )
            })
            .chain([msg("error", "E0308", "mismatched types", "src/b.rs", 2, "")])
            .collect();
        let f = Findings {
            ran: true,
            note: None,
            diagnostics: parse_messages(&lines.join("\n"), Path::new("/p"), Path::new("/p")),
        };
        assert_eq!((f.errors(), f.warnings()), (1, 5));

        let md = render(&f, "cargo clippy", 50);
        assert!(md.contains("## Compiler diagnostics (cargo clippy)"));
        assert!(md.contains("### errors"));
        assert!(
            md.contains("`src/a.rs:10,20,30,40,50` `clippy::needless_return`: unneeded `return`"),
            "{md}"
        );
        assert!(md.contains("`src/b.rs:2:5` `E0308`: mismatched types"));
    }

    #[test]
    fn skipped_run_renders_only_the_note() {
        let md = render(
            &Findings::skipped("compiler analysis is disabled."),
            "off",
            10,
        );
        assert!(md.contains("> compiler analysis is disabled."));
        assert!(!md.contains("Errors:"));
    }

    #[test]
    fn clean_run() {
        let f = Findings {
            ran: true,
            note: None,
            diagnostics: vec![],
        };
        assert!(render(&f, "cargo check", 10).is_empty());
    }

    #[test]
    fn only_the_scope_of_the_caller_is_reported() {
        // cargo runs in the workspace `/ws`; the caller works in `/ws/crates/sub`
        let out = [
            msg(
                "warning",
                "unused_imports",
                "in the sub crate",
                "crates/sub/src/lib.rs",
                3,
                "",
            ),
            msg(
                "warning",
                "unused_imports",
                "in a sibling crate",
                "crates/other/src/lib.rs",
                5,
                "",
            ),
            msg(
                "warning",
                "dead_code",
                "absolute, in scope",
                "/ws/crates/sub/src/a.rs",
                1,
                "",
            ),
            msg(
                "warning",
                "dead_code",
                "absolute, outside",
                "/ws/crates/other/src/a.rs",
                1,
                "",
            ),
        ]
        .join("\n");

        let d = parse_messages(&out, Path::new("/ws/crates/sub"), Path::new("/ws"));
        let got: Vec<(&str, u32)> = d.iter().map(|x| (x.file.as_str(), x.line)).collect();
        assert_eq!(got, [("src/a.rs", 1), ("src/lib.rs", 3)]);

        // from the workspace root nothing is cut off
        let all = parse_messages(&out, Path::new("/ws"), Path::new("/ws"));
        assert_eq!(all.len(), 4);
        assert_eq!(all[0].file, "crates/other/src/a.rs");
    }
}
