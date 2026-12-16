//! Text statistics and code-smell hints that need no compiler: big files, leftovers (`dbg!`,
//! `todo!`, TODO / TEMP / DEBUG comments), `unwrap` hot spots, duplicated and empty files, files without a
//! module description. Rendered into `analysis.md` together with the other findings.

use super::{
    diag::{self, Findings},
    lexer,
    unused::UnusedReport,
};
use std::{
    collections::{BTreeMap, HashMap},
    fmt::Write,
};

/// Files longer than this are reported as too big.
pub const LARGE_FILE_LINES: usize = 700;

/// Extensions of files that are counted as source code.
const CODE_EXT: &[&str] = &[
    "rs", "py", "js", "jsx", "ts", "tsx", "mjs", "cjs", "go", "java", "kt", "kts", "c", "h", "cc",
    "cpp", "hpp", "cs", "swift", "rb", "php", "lua", "zig", "dart", "scala", "sh", "vue", "svelte",
];

pub fn is_code_file(path: &str) -> bool {
    path.rsplit_once('.')
        .map(|(_, e)| CODE_EXT.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

#[derive(Debug, Clone)]
pub struct FileStat {
    pub path: String,
    pub lines: usize,
}

/// Source files with more than `limit` lines, the biggest first.
pub fn large_files(files: &[FileStat], limit: usize) -> Vec<(String, usize)> {
    let mut v: Vec<(String, usize)> = files
        .iter()
        .filter(|f| is_code_file(&f.path) && f.lines > limit)
        .map(|f| (f.path.clone(), f.lines))
        .collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v
}

/// Counters of one Rust file (code under `#[cfg(test)]` and comments are not counted).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CodeHints {
    pub unwraps: usize,
    pub panics: usize,
    pub todo_comments: usize,
    /// Lines with such comments: `(line number, markers)`.
    pub todo_lines: Vec<(usize, Vec<&'static str>)>,
    pub dbg_macros: usize,
    pub unsafe_blocks: usize,
    pub allow_dead_code: usize,
}

impl CodeHints {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

fn count(code: &str, needle: &str) -> usize {
    code.matches(needle).count()
}

/// Words in comments that mark unfinished or temporary code. `TEMP` and `DEBUG` are for the
/// temporary debugging that is easy to forget.
pub const COMMENT_MARKERS: [&str; 6] = ["TODO", "FIXME", "HACK", "XXX", "TEMP", "DEBUG"];

/// The comment bytes of one line (everything else is a space).
fn comment_text(raw: &str, code: &str) -> String {
    // the lexer keeps byte offsets: a byte that was blanked belongs to a comment
    let bytes: Vec<u8> = raw
        .bytes()
        .zip(code.bytes())
        .map(|(r, c)| if r != c { r } else { b' ' })
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Lines with marker comments: `(line number, markers)`. A marker is a whole uppercase word, so
/// `TEMPLATE`, `DEBUG_FLAG` and `todo` do not count; code and strings are not looked at.
pub fn comment_markers(source: &str) -> Vec<(usize, Vec<&'static str>)> {
    let stripped = lexer::strip(source, false);
    let mut out = Vec::new();

    for (i, (raw, code)) in source.lines().zip(stripped.lines()).enumerate() {
        if raw == code {
            continue; // no comment on this line
        }
        let text = comment_text(raw, code);
        let mut found: Vec<&'static str> = Vec::new();
        for word in text.split(|c: char| !(c.is_alphanumeric() || c == '_')) {
            if let Some(m) = COMMENT_MARKERS.iter().find(|m| **m == word) {
                if !found.contains(m) {
                    found.push(m);
                }
            }
        }
        if !found.is_empty() {
            out.push((i + 1, found));
        }
    }
    out
}

pub fn code_hints(source: &str) -> CodeHints {
    let todo_lines = comment_markers(source);

    let code = lexer::strip(source, true);
    // unit tests live at the end of the file by convention: they may unwrap freely
    let code = match code.find("#[cfg(test)]") {
        Some(i) => &code[..i],
        None => &code[..],
    };

    CodeHints {
        unwraps: count(code, ".unwrap()") + count(code, ".expect("),
        panics: count(code, "panic!(") + count(code, "todo!(") + count(code, "unimplemented!("),
        todo_comments: todo_lines.len(),
        todo_lines,
        dbg_macros: count(code, "dbg!("),
        unsafe_blocks: count(code, "unsafe {")
            + count(code, "unsafe fn")
            + count(code, "unsafe impl"),
        allow_dead_code: count(code, "allow(dead_code)") + count(code, "allow(unused"),
    }
}

/// Groups of files with identical content (only files of at least `min_lines` lines).
pub fn duplicates(files: &[(String, &str)], min_lines: usize) -> Vec<Vec<String>> {
    let mut by_text: HashMap<&str, Vec<String>> = HashMap::new();
    for (path, text) in files {
        if text.lines().count() >= min_lines {
            by_text.entry(text).or_default().push(path.clone());
        }
    }
    let mut groups: Vec<Vec<String>> = by_text
        .into_values()
        .filter(|g| g.len() > 1)
        .map(|mut g| {
            g.sort();
            g
        })
        .collect();
    groups.sort();
    groups
}

/// Everything that goes into `analysis.md` besides the compiler diagnostics.
#[derive(Debug, Default)]
pub struct Report {
    pub project: String,
    pub files_total: usize,
    pub rust_files: usize,
    pub large: Vec<(String, usize)>,
    pub hints: BTreeMap<String, CodeHints>,
    pub duplicates: Vec<Vec<String>>,
    pub empty_files: Vec<String>,
    pub undocumented: Vec<String>,
    pub unused: UnusedReport,
    pub unused_note: Option<String>,
    pub findings: Findings,
    pub compiler_label: String,
    /// Rust files that were not read (too big).
    pub skipped_big: Vec<String>,
}

fn list(md: &mut String, title: &str, items: &[String], max: usize) {
    if items.is_empty() {
        return;
    }
    let _ = writeln!(md, "### {title} ({})\n", items.len());
    for i in items.iter().take(max) {
        let _ = writeln!(md, "- {i}");
    }
    if items.len() > max {
        let _ = writeln!(md, "- ... and {} more", items.len() - max);
    }
    md.push('\n');
}

fn top(
    hints: &BTreeMap<String, CodeHints>,
    pick: impl Fn(&CodeHints) -> usize,
    min: usize,
) -> Vec<String> {
    let mut v: Vec<(usize, &String)> = hints
        .iter()
        .map(|(p, h)| (pick(h), p))
        .filter(|(n, _)| *n >= min)
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
    v.into_iter().map(|(n, p)| format!("`{p}`: {n}")).collect()
}

/// `path: count (line markers, ...)`, the files with the most markers first.
fn marker_items(hints: &BTreeMap<String, CodeHints>) -> Vec<String> {
    const SHOWN_LINES: usize = 8;

    let mut files: Vec<(&String, &CodeHints)> = hints
        .iter()
        .filter(|(_, h)| !h.todo_lines.is_empty())
        .collect();
    files.sort_by(|a, b| {
        b.1.todo_lines
            .len()
            .cmp(&a.1.todo_lines.len())
            .then(a.0.cmp(b.0))
    });

    files
        .into_iter()
        .map(|(path, h)| {
            let mut lines: Vec<String> = h
                .todo_lines
                .iter()
                .take(SHOWN_LINES)
                .map(|(n, m)| format!("{n} {}", m.join("/")))
                .collect();
            if h.todo_lines.len() > SHOWN_LINES {
                lines.push("...".to_string());
            }
            format!(
                "`{path}`: {} (line {})",
                h.todo_lines.len(),
                lines.join(", ")
            )
        })
        .collect()
}

/// Number of findings that deserve attention (for the short summary).
pub fn problem_count(r: &Report) -> usize {
    r.findings.errors()
        + r.unused.files.len()
        + r.unused.dirs.len()
        + r.unused.missing_mods.len()
        + r.unused.deps.len()
        + r.large.len()
}

pub fn render(r: &Report, max: usize) -> String {
    let mut md = String::new();
    let _ = writeln!(md, "# Improvements of `{}`\n", r.project);
    let _ = writeln!(
        md,
        "Files: {} ({} Rust). Compiler errors: {}, warnings: {}. Unused files: {}, unused modules: {}, \
         missing modules: {}, unused dependencies: {}, files over {} lines: {}.\n",
        r.files_total,
        r.rust_files,
        r.findings.errors(),
        r.findings.warnings(),
        r.unused.files.len(),
        r.unused.dirs.len(),
        r.unused.missing_mods.len(),
        r.unused.deps.len(),
        LARGE_FILE_LINES,
        r.large.len(),
    );

    md.push_str(&diag::render(&r.findings, &r.compiler_label, max));

    // ---- unused / missing ----
    let _ = writeln!(md, "## Unused files and modules\n");
    if let Some(n) = &r.unused_note {
        let _ = writeln!(md, "> {n}\n");
    }
    let u = &r.unused;
    if u.files.is_empty() && u.dirs.is_empty() && u.missing_mods.is_empty() {
        let _ = writeln!(md, "None found.\n");
    } else {
        let _ = writeln!(
            md,
            "`.rs` files that no `mod` declaration reaches from any target (files starting with `_` are ignored).\n"
        );
        let dirs: Vec<String> = u
            .dirs
            .iter()
            .map(|(d, n)| format!("`{d}/` ({n} files, none of them is reachable)"))
            .collect();
        list(&mut md, "Unused modules (directories)", &dirs, max);
        let files: Vec<String> = u.files.iter().map(|f| format!("`{f}`")).collect();
        list(&mut md, "Unused files", &files, max);
        let missing: Vec<String> = u
            .missing_mods
            .iter()
            .map(|m| format!("`mod {};` in `{}`: no such file", m.name, m.file))
            .collect();
        list(&mut md, "Declared modules without a file", &missing, max);
    }
    if !u.unread.is_empty() {
        let _ = writeln!(
            md,
            "> {} reachable file(s) could not be read, modules declared in them were not followed.\n",
            u.unread.len()
        );
    }

    // ---- dependencies ----
    let _ = writeln!(md, "## Unused dependencies (heuristic)\n");
    if u.deps.is_empty() {
        let _ = writeln!(md, "None found.\n");
    } else {
        for d in u.deps.iter().take(max) {
            let kind = if d.kind == "normal" {
                String::new()
            } else {
                format!(" ({})", d.kind)
            };
            let _ = writeln!(md, "- `{}`: `{}`{kind}: {}", d.package, d.name, d.reason);
        }
        if u.deps.len() > max {
            let _ = writeln!(md, "- ... and {} more", u.deps.len() - max);
        }
        let _ = writeln!(
            md,
            "\n> Name-based check: it can miss crates whose library name differs from the package name and \
             flags crates that are only needed to enable features of other crates. For a precise answer use \
             `cargo machete` or `cargo +nightly udeps`.\n"
        );
    }

    // ---- large files ----
    let _ = writeln!(md, "## Large files (more than {LARGE_FILE_LINES} lines)\n");
    if r.large.is_empty() {
        let _ = writeln!(md, "None found.\n");
    } else {
        for (p, n) in r.large.iter().take(max) {
            let _ = writeln!(md, "- `{p}`: {n} lines");
        }
        if r.large.len() > max {
            let _ = writeln!(md, "- ... and {} more", r.large.len() - max);
        }
        md.push('\n');
    }

    // ---- hints ----
    let _ = writeln!(md, "## Code hints (Rust, heuristic)\n");
    let sections = [
        (
            "Files with many `unwrap` / `expect` calls",
            top(&r.hints, |h| h.unwraps, 5),
        ),
        (
            "Panicking macros (`panic!`, `todo!`, `unimplemented!`)",
            top(&r.hints, |h| h.panics, 1),
        ),
        ("Leftover `dbg!` macros", top(&r.hints, |h| h.dbg_macros, 1)),
        (
            "Marker comments (TODO, FIXME, HACK, XXX, TEMP, DEBUG)",
            marker_items(&r.hints),
        ),
        ("`unsafe` code", top(&r.hints, |h| h.unsafe_blocks, 1)),
        (
            "`allow(dead_code)` / `allow(unused...)`",
            top(&r.hints, |h| h.allow_dead_code, 1),
        ),
    ];
    let mut any = false;
    for (title, items) in &sections {
        any |= !items.is_empty();
        list(&mut md, title, items, max);
    }
    if !any {
        let _ = writeln!(md, "Nothing suspicious found.\n");
    }
    let _ = writeln!(
        md,
        "> Code under `#[cfg(test)]` and comments are not counted.\n"
    );

    // ---- housekeeping ----
    let _ = writeln!(md, "## Housekeeping\n");
    let dups: Vec<String> = r
        .duplicates
        .iter()
        .map(|g| {
            g.iter()
                .map(|p| format!("`{p}`"))
                .collect::<Vec<_>>()
                .join(" = ")
        })
        .collect();
    list(&mut md, "Identical files", &dups, max);
    let empty: Vec<String> = r.empty_files.iter().map(|p| format!("`{p}`")).collect();
    list(&mut md, "Empty files", &empty, max);
    let undoc: Vec<String> = r.undocumented.iter().map(|p| format!("`{p}`")).collect();
    list(
        &mut md,
        "Rust files without a `//!` description (the file tree of `scan` shows no text for them)",
        &undoc,
        max,
    );
    if !r.skipped_big.is_empty() {
        let big: Vec<String> = r.skipped_big.iter().map(|p| format!("`{p}`")).collect();
        list(
            &mut md,
            "Rust files too big to be analysed in depth",
            &big,
            max,
        );
    }
    if dups.is_empty() && empty.is_empty() && undoc.is_empty() && r.skipped_big.is_empty() {
        let _ = writeln!(md, "Nothing to report.");
    }
    md
}
