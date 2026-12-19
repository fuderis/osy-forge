//! Text statistics and code-smell hints that need no compiler: big files and functions, leftovers
//! (`dbg!`, `todo!`, TODO / TEMP / DEBUG comments), `unwrap` hot spots, `unsafe` without a
//! `// SAFETY:` comment, duplicated and empty files, files without a module description. Every hint
//! comes with its line numbers. Rendered into `code-audit.md` together with the other findings.
//!
//! Not checked: the `tests/` directories (unwrap and panic are normal there) and inline tests
//! (`#[cfg(test)]` modules, `#[test]` functions): they are left out of the hints and of the line
//! counts, and the skill has no opinion on where the tests of a project live.

use super::{
    diag::{self, Findings},
    source,
    unused::UnusedReport,
};
use std::{
    collections::{BTreeMap, HashMap},
    fmt::Write,
};

/// Files with more lines of code than this are reported as too big (doc comments and inline tests
/// are not counted).
pub const LARGE_FILE_LINES: usize = 800;
/// Functions longer than this are reported as too big.
pub const LARGE_FN_LINES: usize = 400;
/// Line numbers shown per hint of a file, the rest is replaced with `...`.
const SHOWN_LINES: usize = 10;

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

/// A file of a `tests` directory (any level): `unwrap`, `panic!` and the like are normal there, so
/// such files are not checked.
pub fn is_test_path(path: &str) -> bool {
    let mut parts: Vec<&str> = path.split('/').collect();
    parts.pop(); // the file name
    parts.contains(&"tests")
}

/// Source files with more than `limit` lines, the biggest first (files of `tests` are skipped).
pub fn large_files(files: &[FileStat], limit: usize) -> Vec<(String, usize)> {
    let mut v: Vec<(String, usize)> = files
        .iter()
        .filter(|f| is_code_file(&f.path) && !is_test_path(&f.path) && f.lines > limit)
        .map(|f| (f.path.clone(), f.lines))
        .collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v
}

/// A function longer than `LARGE_FN_LINES`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LongFn {
    pub name: String,
    /// The line of the `fn` keyword.
    pub line: usize,
    /// Lines from the `fn` keyword to the closing brace.
    pub lines: usize,
}

/// Hints of one Rust file. Every list holds the line numbers (1-based, one per occurrence, in the
/// order of the file). Inline tests and comments are not looked at.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CodeHints {
    pub unwraps: Vec<usize>,
    pub panics: Vec<usize>,
    /// Lines with marker comments: `(line number, markers)`.
    pub todo_lines: Vec<(usize, Vec<&'static str>)>,
    pub dbg_macros: Vec<usize>,
    /// `unsafe` without a `// SAFETY` comment right above it.
    pub unsafe_blocks: Vec<usize>,
    pub allow_dead_code: Vec<usize>,
    pub long_fns: Vec<LongFn>,
}

impl CodeHints {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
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
    let stripped = source::strip(source, false);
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

// ---------- inline tests ----------

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Is the text of an attribute (`cfg(test)`, `test`, `tokio::test(...)`) a test marker?
fn is_test_attr(text: &str) -> bool {
    let t: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if t == "cfg(test)" {
        return true;
    }
    let path = t.split('(').next().unwrap_or("");
    path == "test" || path.ends_with("::test")
}

/// Keywords that start an item: an attribute is only taken for a test marker in front of one.
fn starts_item(code: &str) -> bool {
    const ITEMS: [&str; 14] = [
        "fn", "mod", "impl", "use", "const", "static", "struct", "enum", "trait", "type", "pub",
        "async", "unsafe", "extern",
    ];
    let word: String = code
        .trim_start()
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    ITEMS.contains(&word.as_str())
}

/// The end (exclusive) of the item that starts at `from`: after its `;`, or after the `}` that
/// closes its first `{`. `code` has no comments and no literals, so the brackets are real ones.
fn item_end(code: &[u8], from: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut i = from;
    while i < code.len() {
        match code[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b';' if depth <= 0 => return Some(i + 1),
            b'{' if depth <= 0 => {
                let mut open = 0i32;
                while i < code.len() {
                    match code[i] {
                        b'{' => open += 1,
                        b'}' => {
                            open -= 1;
                            if open == 0 {
                                return Some(i + 1);
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                }
                return None;
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// For every line of `code` (comments and literals already blanked): does it belong to inline test
/// code, i.e. to an item marked with `#[cfg(test)]` or `#[test]` (also `#[tokio::test]`)?
pub fn test_line_mask(code: &str) -> Vec<bool> {
    let bytes = code.as_bytes();
    let mut mask = vec![false; code.lines().count() + 1];
    let line_of = |pos: usize| bytes[..pos].iter().filter(|b| **b == b'\n').count();

    let mut i = 0;
    while let Some(off) = code[i..].find("#[") {
        let start = i + off;
        i = start + 2;
        // `#![..]` is an inner attribute: it is not in front of an item
        if start > 0 && bytes[start - 1] == b'!' {
            continue;
        }
        let Some(close) = code[i..].find(']') else {
            break;
        };
        let attr = &code[i..i + close];
        if !is_test_attr(attr) {
            continue;
        }
        // skip the attributes that follow, then the item itself
        let mut pos = i + close + 1;
        loop {
            let rest = code[pos..].trim_start();
            let at = code.len() - rest.len();
            if rest.starts_with("#[") {
                match code[at..].find(']') {
                    Some(c) => pos = at + c + 1,
                    None => break,
                }
            } else {
                pos = at;
                break;
            }
        }
        if !starts_item(&code[pos..]) {
            continue;
        }
        if let Some(end) = item_end(bytes, pos) {
            let (first, last) = (line_of(start), line_of(end - 1));
            for flag in mask.iter_mut().take(last + 1).skip(first) {
                *flag = true;
            }
            i = end;
        }
    }
    mask
}

/// `code` with the lines of inline tests emptied (the numbering of the lines stays).
fn without_tests(code: &str) -> String {
    let mask = test_line_mask(code);
    let mut out = String::with_capacity(code.len());
    for (i, line) in code.lines().enumerate() {
        if !mask.get(i).copied().unwrap_or(false) {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

// ---------- lines of code ----------

/// Lines of code of a Rust file: doc comments (`///`, `//!`, `/** */`) and inline tests are not
/// counted, everything else (code, blank lines, plain comments) is.
pub fn code_lines(source: &str) -> usize {
    let keep_strings = source::strip(source, false);
    let blank = source::strip(source, true);
    let mask = test_line_mask(&blank);

    let mut count = 0;
    let mut in_doc_block = false;
    for (i, (raw, code)) in source.lines().zip(keep_strings.lines()).enumerate() {
        if mask.get(i).copied().unwrap_or(false) {
            continue;
        }
        // a line that is only a comment (a `///` inside of a string literal is not one)
        let comment_only = code.trim().is_empty() && !raw.trim().is_empty();
        let t = raw.trim_start();
        if in_doc_block {
            in_doc_block = !t.contains("*/");
            continue;
        }
        if comment_only {
            let line_doc = (t.starts_with("///") && !t.starts_with("////")) || t.starts_with("//!");
            let block_doc =
                (t.starts_with("/**") && !t.starts_with("/**/") && !t.starts_with("/***"))
                    || t.starts_with("/*!");
            if line_doc {
                continue;
            }
            if block_doc {
                in_doc_block = !t.contains("*/");
                continue;
            }
        }
        count += 1;
    }
    count
}

// ---------- long functions ----------

/// Functions with more than `limit` lines (from the `fn` keyword to the closing brace). `code` has
/// no comments and no literals. Declarations without a body (traits, `extern`) are skipped; a
/// nested function is counted on its own and also as a part of the outer one.
pub fn long_functions(code: &str, limit: usize) -> Vec<LongFn> {
    let b = code.as_bytes();
    let mut starts = vec![0usize];
    starts.extend(
        b.iter()
            .enumerate()
            .filter(|(_, c)| **c == b'\n')
            .map(|(i, _)| i + 1),
    );
    let line_at = |pos: usize| starts.partition_point(|s| *s <= pos);

    let mut out = Vec::new();
    let mut i = 0;
    while i + 3 < b.len() {
        let is_fn = b[i] == b'f'
            && b[i + 1] == b'n'
            && b[i + 2].is_ascii_whitespace()
            && (i == 0 || !is_ident_byte(b[i - 1]));
        if !is_fn {
            i += 1;
            continue;
        }
        let mut j = i + 2;
        while j < b.len() && b[j].is_ascii_whitespace() {
            j += 1;
        }
        let name_start = j;
        while j < b.len() && is_ident_byte(b[j]) {
            j += 1;
        }
        // `fn (..)` is a type of a function pointer, it has no name
        if j == name_start {
            i += 2;
            continue;
        }
        let name = code[name_start..j].to_string();
        i = j;

        // signature: up to the `{` of the body or the `;` of a declaration
        let mut depth = 0i32;
        let mut body = None;
        while j < b.len() {
            match b[j] {
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth -= 1,
                b';' if depth <= 0 => break,
                b'{' if depth <= 0 => {
                    body = Some(j);
                    break;
                }
                _ => {}
            }
            j += 1;
        }
        let Some(open) = body else { continue };
        let Some(end) = item_end(b, open) else {
            continue;
        };

        let first = line_at(name_start);
        let lines = line_at(end - 1) - first + 1;
        if lines > limit {
            out.push(LongFn {
                name,
                line: first,
                lines,
            });
        }
    }
    out
}

// ---------- hints ----------

/// The comment text of a line, if the line is a comment: the text after `//`, `///`, `//!`, `/*`.
fn comment_body(line: &str) -> Option<&str> {
    let t = line.trim();
    if let Some(r) = t.strip_prefix("//") {
        return Some(r.trim_start_matches(['/', '!']).trim());
    }
    if let Some(r) = t.strip_prefix("/*") {
        return Some(r.trim_start_matches(['*', '!']).trim());
    }
    if t.starts_with("*/") || t.starts_with("* ") {
        return Some(t.trim_start_matches('*').trim());
    }
    None
}

/// Does a comment block (`// SAFETY: ...`, or `/// # Safety` for an `unsafe fn`) end right above the
/// line `idx`? Attributes between the comment and the code are allowed, a blank line is not.
pub fn has_safety_comment(lines: &[&str], idx: usize) -> bool {
    let mut in_comment = false;
    let mut j = idx;
    while j > 0 {
        j -= 1;
        let t = lines[j].trim();
        match comment_body(t) {
            Some(body) => {
                in_comment = true;
                if body.to_ascii_uppercase().starts_with("SAFETY") || body.starts_with("# Safety") {
                    return true;
                }
            }
            None if !in_comment && t.starts_with("#[") => {}
            None => break,
        }
    }
    false
}

/// Line numbers of the occurrences of the `needles` (one number per occurrence).
fn lines_of(code: &str, needles: &[&str]) -> Vec<usize> {
    let mut out = Vec::new();
    for (i, line) in code.lines().enumerate() {
        let n: usize = needles.iter().map(|s| line.matches(s).count()).sum();
        out.extend(std::iter::repeat(i + 1).take(n));
    }
    out
}

pub fn code_hints(source: &str) -> CodeHints {
    let todo_lines = comment_markers(source);

    // inline tests may unwrap and panic freely: they are not looked at
    let code = without_tests(&source::strip(source, true));
    let raw: Vec<&str> = source.lines().collect();

    let unsafe_blocks = lines_of(&code, &["unsafe {", "unsafe fn", "unsafe impl"])
        .into_iter()
        .filter(|n| !has_safety_comment(&raw, n - 1))
        .collect();

    CodeHints {
        unwraps: lines_of(&code, &[".unwrap()", ".expect("]),
        panics: lines_of(&code, &["panic!(", "todo!(", "unimplemented!("]),
        todo_lines,
        dbg_macros: lines_of(&code, &["dbg!("]),
        unsafe_blocks,
        allow_dead_code: lines_of(&code, &["allow(dead_code)", "allow(unused"]),
        long_fns: long_functions(&code, LARGE_FN_LINES),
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

/// `line `12``, `lines `12`, `40``: the distinct line numbers, each one in backticks (the renderer
/// colours such spans), the rest after `SHOWN_LINES` is replaced with `...`.
fn fmt_lines(lines: &[usize]) -> String {
    let mut distinct: Vec<usize> = lines.to_vec();
    distinct.dedup();
    let mut shown: Vec<String> = distinct
        .iter()
        .take(SHOWN_LINES)
        .map(|n| format!("`{n}`"))
        .collect();
    if distinct.len() > SHOWN_LINES {
        shown.push("...".to_string());
    }
    let label = if distinct.len() == 1 { "line" } else { "lines" };
    format!("{label} {}", shown.join(", "))
}

/// `path`: count (lines), the files with the most hints first.
fn top(
    hints: &BTreeMap<String, CodeHints>,
    pick: fn(&CodeHints) -> &Vec<usize>,
    min: usize,
) -> Vec<String> {
    let mut v: Vec<(&Vec<usize>, &String)> = hints
        .iter()
        .map(|(p, h)| (pick(h), p))
        .filter(|(l, _)| l.len() >= min)
        .collect();
    v.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then(a.1.cmp(b.1)));
    v.into_iter()
        .map(|(l, p)| format!("`{p}`: {} ({})", l.len(), fmt_lines(l)))
        .collect()
}

/// `path`: count (lines `n` MARKERS, ...), the files with the most markers first.
fn marker_items(hints: &BTreeMap<String, CodeHints>) -> Vec<String> {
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
                .map(|(n, m)| format!("`{n}` {}", m.join("/")))
                .collect();
            if h.todo_lines.len() > SHOWN_LINES {
                lines.push("...".to_string());
            }
            let label = if h.todo_lines.len() == 1 {
                "line"
            } else {
                "lines"
            };
            format!(
                "`{path}`: {} ({label} {})",
                h.todo_lines.len(),
                lines.join(", ")
            )
        })
        .collect()
}

/// Functions over `LARGE_FN_LINES` lines: `path`: `name` (line `n`, N lines), the longest first.
fn long_fn_items(hints: &BTreeMap<String, CodeHints>) -> Vec<String> {
    let mut v: Vec<(&String, &LongFn)> = hints
        .iter()
        .flat_map(|(p, h)| h.long_fns.iter().map(move |f| (p, f)))
        .collect();
    v.sort_by(|a, b| {
        b.1.lines
            .cmp(&a.1.lines)
            .then(a.0.cmp(b.0))
            .then(a.1.line.cmp(&b.1.line))
    });
    v.into_iter()
        .map(|(p, f)| format!("`{p}`: `{}` (line `{}`, {} lines)", f.name, f.line, f.lines))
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
        + r.hints.values().map(|h| h.long_fns.len()).sum::<usize>()
}

pub fn render(r: &Report, max: usize) -> String {
    let mut md = String::new();
    let _ = writeln!(md, "# Improvements of `{}`\n", r.project);
    let _ = writeln!(
        md,
        "Files: {} ({} Rust). Compiler errors: {}, warnings: {}. Unused files: {}, unused modules: {}, \
         missing modules: {}, unused dependencies: {}, files over {} lines: {}, \
         functions over {} lines: {}.\n",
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
        LARGE_FN_LINES,
        r.hints.values().map(|h| h.long_fns.len()).sum::<usize>(),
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
    let _ = writeln!(
        md,
        "Lines of code: doc comments and inline tests of Rust files are not counted.\n"
    );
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

    // ---- large functions ----
    let _ = writeln!(
        md,
        "## Large functions (more than {LARGE_FN_LINES} lines)\n"
    );
    let fns = long_fn_items(&r.hints);
    if fns.is_empty() {
        let _ = writeln!(md, "None found.\n");
    } else {
        for f in fns.iter().take(max) {
            let _ = writeln!(md, "- {f}");
        }
        if fns.len() > max {
            let _ = writeln!(md, "- ... and {} more", fns.len() - max);
        }
        md.push('\n');
    }

    // ---- hints ----
    let _ = writeln!(md, "## Code hints (Rust, heuristic)\n");
    let sections = [
        (
            "Files with many `unwrap` / `expect` calls",
            top(&r.hints, |h| &h.unwraps, 5),
        ),
        (
            "Panicking macros (`panic!`, `todo!`, `unimplemented!`)",
            top(&r.hints, |h| &h.panics, 1),
        ),
        (
            "Leftover `dbg!` macros",
            top(&r.hints, |h| &h.dbg_macros, 1),
        ),
        (
            "Marker comments (TODO, FIXME, HACK, XXX, TEMP, DEBUG)",
            marker_items(&r.hints),
        ),
        (
            "`unsafe` code without a `// SAFETY:` comment above it",
            top(&r.hints, |h| &h.unsafe_blocks, 1),
        ),
        (
            "`allow(dead_code)` / `allow(unused...)`",
            top(&r.hints, |h| &h.allow_dead_code, 1),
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
        "> Comments, inline tests (`#[cfg(test)]`, `#[test]`) and the files of `tests/` are not checked.\n"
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
