//! Text statistics and code-smell hints that need no compiler: big files and functions, leftovers
//! (`dbg!`, `todo!`, marker comments), `unwrap` without an `// INVARIANT:` comment, `unsafe`
//! without a `// SAFETY:` comment, duplicated and empty files, files without a module description. Every hint
//! comes with its source line. Rendered into `code-review.md` together with the other findings
//! (the style rules live in `style`); sections without findings are left out.
//!
//! Not checked: the `tests/` directories (unwrap and panic are normal there) and inline tests
//! (`#[cfg(test)]` modules, `#[test]` functions): they are left out of the hints and of the line
//! counts, and the skill has no opinion on where the tests of a project live.

use super::{
    diag::{self, Findings},
    source,
    style::{self, Rule},
    unused::UnusedReport,
};
use std::{
    collections::{BTreeMap, HashMap},
    fmt::Write,
};

/// Files with more lines of code than this are reported as too big (doc comments and inline tests
/// are not counted).
pub const LARGE_FILE_LINES: usize = 1500;
/// Functions longer than this are reported as too big.
pub const LARGE_FN_LINES: usize = 350;
/// Source lines shown per hint of a file, the rest is listed by line numbers.
const SHOWN_SNIPPETS: usize = 5;

/// Extensions of files that are counted as source code.
const CODE_EXT: &[&str] = &[
    "rs", "py", "js", "jsx", "ts", "tsx", "mjs", "cjs", "go", "java", "kt", "kts", "c", "h", "cc",
    "cpp", "hpp", "cs", "swift", "rb", "php", "lua", "zig", "dart", "scala", "sh", "vue", "svelte",
];

/// Words in comments that mark unfinished or temporary code, including the leftovers of temporary
/// debugging that are easy to forget.
pub const COMMENT_MARKERS: [&str; 6] = ["TODO", "FIXME", "HACK", "XXX", "TEMP", "DEBUG"];

/// Size of a source file.
#[derive(Debug, Clone)]
pub struct FileStat {
    /// Path relative to the project root.
    pub path: String,
    /// Number of lines of code.
    pub lines: usize,
}

/// A function longer than `LARGE_FN_LINES`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LongFn {
    /// Name of the function.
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
    /// Lines with `unwrap` / `expect` without an explained `// INVARIANT:` comment, one entry per call.
    pub unwraps: Vec<usize>,
    /// Lines with `panic!`, `todo!` or `unimplemented!`.
    pub panics: Vec<usize>,
    /// Lines with marker comments: `(line number, markers)`.
    pub todo_lines: Vec<(usize, Vec<&'static str>)>,
    /// Lines with `dbg!`.
    pub dbg_macros: Vec<usize>,
    /// `unsafe` without an explained `// SAFETY:` comment right above it.
    pub unsafe_blocks: Vec<usize>,
    /// Lines with `allow(dead_code)` or `allow(unused...)`.
    pub allow_dead_code: Vec<usize>,
    /// Functions longer than the limit.
    pub long_fns: Vec<LongFn>,
    /// Source text of the lines named above.
    pub snippets: BTreeMap<usize, String>,
}

impl CodeHints {
    /// Is there nothing to report?
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Everything that goes into `analysis.md` besides the compiler diagnostics.
#[derive(Debug, Default)]
pub struct Report {
    /// Name of the project.
    pub project: String,
    /// Number of files.
    pub files_total: usize,
    /// Number of Rust files.
    pub rust_files: usize,
    /// Files over the line limit: `(path, lines of code)`.
    pub large: Vec<(String, usize)>,
    /// Hints of the code, by file.
    pub hints: BTreeMap<String, CodeHints>,
    /// Groups of identical files.
    pub duplicates: Vec<Vec<String>>,
    /// Files without content.
    pub empty_files: Vec<String>,
    /// Rust files without a `//!` description.
    pub undocumented: Vec<String>,
    /// Broken style rules by file.
    pub style: BTreeMap<String, Vec<style::Finding>>,
    /// Rust files that could not be parsed, so the style rules were not checked.
    pub unparsed: Vec<String>,
    /// Unused dependencies, files and modules.
    pub unused: UnusedReport,
    /// Why unused code was not looked for.
    pub unused_note: Option<String>,
    /// Diagnostics of the compiler.
    pub findings: Findings,
    /// Command that produced the diagnostics.
    pub compiler_label: String,
    /// Rust files that were not read (too big).
    pub skipped_big: Vec<String>,
}

/// Is it a source file of a supported language?
pub fn is_code_file(path: &str) -> bool {
    path.rsplit_once('.')
        .map(|(_, e)| CODE_EXT.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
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
            if let Some(m) = COMMENT_MARKERS.iter().find(|m| **m == word)
                && !found.contains(m)
            {
                found.push(m);
            }
        }
        if !found.is_empty() {
            out.push((i + 1, found));
        }
    }
    out
}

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

/// Is the code on the line `idx` justified by a comment `// <marker>: <why>` right above its
/// statement? `code` holds the same lines without comments and literals. The comment may stand above
/// any line of a statement that spans several lines. Attributes are allowed between the comment and
/// the code, a blank line is not. A marker without an explanation does not count.
pub fn is_justified(raw: &[&str], code: &[&str], idx: usize, marker: &str) -> bool {
    let mut start = idx;
    while start > 0 && continues(raw, code, start) {
        start -= 1;
    }
    explained_above(raw, start, marker)
}

/// Does the statement of line `idx` begin on an earlier line?
fn continues(raw: &[&str], code: &[&str], idx: usize) -> bool {
    let above = raw.get(idx - 1).map_or("", |l| l.trim());
    if above.is_empty() || comment_body(above).is_some() {
        return false;
    }
    let line = code.get(idx).map_or("", |l| l.trim_start());
    let above = code.get(idx - 1).map_or("", |l| l.trim_end());
    line.starts_with(['.', '?']) || !above.ends_with([';', '{', '}', ','])
}

/// Does the comment block right above line `idx` name the marker and say something after it?
/// For `SAFETY` the `/// # Safety` section of an `unsafe fn` counts as well.
fn explained_above(raw: &[&str], idx: usize, marker: &str) -> bool {
    // text of the block below the line that is looked at
    let mut explained = false;
    for line in raw.iter().take(idx).rev() {
        let Some(body) = comment_body(line.trim()) else {
            break;
        };
        let upper = body.to_ascii_uppercase();
        let rest = upper.strip_prefix(marker).or_else(|| {
            upper
                .strip_prefix("# SAFETY")
                .filter(|_| marker == "SAFETY")
        });
        match rest {
            Some(rest) if !rest.starts_with(char::is_alphanumeric) => {
                if explained || has_words(rest) {
                    return true;
                }
            }
            _ => explained |= has_words(body),
        }
    }
    false
}

/// Is there any text besides punctuation?
fn has_words(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

/// Line numbers of the occurrences of the `needles` (one number per occurrence).
fn lines_of(code: &str, needles: &[&str]) -> Vec<usize> {
    let mut out = Vec::new();
    for (i, line) in code.lines().enumerate() {
        let n: usize = needles.iter().map(|s| line.matches(s).count()).sum();
        out.extend(std::iter::repeat_n(i + 1, n));
    }
    out
}

/// Hints of the file `path`. `src/prelude.rs` may `allow(unused_imports)`.
pub fn code_hints(path: &str, source: &str) -> CodeHints {
    let todo_lines = comment_markers(source);

    // inline tests may unwrap and panic freely: they are not looked at
    let code = without_tests(&source::strip(source, true));
    let raw: Vec<&str> = source.lines().collect();

    let code_lines: Vec<&str> = code.lines().collect();
    let unjustified = |needles: &[&str], marker: &str| -> Vec<usize> {
        lines_of(&code, needles)
            .into_iter()
            .filter(|n| !is_justified(&raw, &code_lines, n - 1, marker))
            .collect()
    };
    let unsafe_blocks = unjustified(&["unsafe {", "unsafe fn", "unsafe impl"], "SAFETY");
    let unwraps = unjustified(&[".unwrap()", ".expect("], "INVARIANT");

    let prelude = path == "src/prelude.rs" || path.ends_with("/src/prelude.rs");
    let allows = if prelude {
        code.replace("allow(unused_imports)", "")
    } else {
        code.clone()
    };

    let mut hints = CodeHints {
        unwraps,
        panics: lines_of(&code, &["panic!(", "todo!(", "unimplemented!("]),
        todo_lines,
        dbg_macros: lines_of(&code, &["dbg!("]),
        unsafe_blocks,
        allow_dead_code: lines_of(&allows, &["allow(dead_code)", "allow(unused"]),
        long_fns: long_functions(&code, LARGE_FN_LINES),
        snippets: BTreeMap::new(),
    };
    hints.snippets = hints
        .unwraps
        .iter()
        .chain(&hints.panics)
        .chain(hints.todo_lines.iter().map(|(n, _)| n))
        .chain(&hints.dbg_macros)
        .chain(&hints.unsafe_blocks)
        .chain(&hints.allow_dead_code)
        .filter_map(|&n| raw.get(n - 1).map(|line| (n, style::snippet(line))))
        .collect();
    hints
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

/// A `###` subsection with a line about its rule; nothing if there are no items.
fn list(md: &mut String, title: &str, about: &str, items: &[String], max: usize) {
    if items.is_empty() {
        return;
    }
    let _ = writeln!(md, "### {title}\n\n{about}\n");
    bullets(md, items, max);
}

/// An inline code span that survives backticks inside of the code.
fn code_span(code: &str) -> String {
    if code.contains('`') {
        format!("`` {code} ``")
    } else {
        format!("`{code}`")
    }
}

/// The offending source lines of one kind of hint, for files with at least `min` occurrences.
fn snippets(
    hints: &BTreeMap<String, CodeHints>,
    pick: fn(&CodeHints) -> Vec<usize>,
    min: usize,
) -> Vec<String> {
    let mut out = Vec::new();
    for (path, h) in hints {
        let mut lines = pick(h);
        if lines.len() < min {
            continue;
        }
        lines.dedup();
        for n in lines.iter().take(SHOWN_SNIPPETS) {
            let code = h.snippets.get(n).map(String::as_str).unwrap_or("");
            out.push(format!("`{path}:{n}` {}", code_span(code)));
        }
        if lines.len() > SHOWN_SNIPPETS {
            let rest: Vec<String> = lines[SHOWN_SNIPPETS..]
                .iter()
                .map(usize::to_string)
                .collect();
            out.push(format!("`{path}`: also lines {}", rest.join(", ")));
        }
    }
    out
}

/// The findings of one style rule.
fn style_items(r: &Report, rule: Rule) -> Vec<String> {
    r.style
        .iter()
        .flat_map(|(path, found)| found.iter().map(move |f| (path, f)))
        .filter(|(_, f)| f.rule == rule)
        .map(|(path, f)| {
            let note = if f.note.is_empty() {
                String::new()
            } else {
                format!(": {}", f.note)
            };
            format!("`{path}:{}` {}{note}", f.line, code_span(&f.code))
        })
        .collect()
}

/// A `##` section with a line about its rule; nothing if there are no items.
fn section(md: &mut String, title: &str, about: &str, items: &[String], max: usize) {
    if items.is_empty() {
        return;
    }
    let _ = writeln!(md, "## {title}\n\n{about}\n");
    bullets(md, items, max);
}

fn bullets(md: &mut String, items: &[String], max: usize) {
    for i in items.iter().take(max) {
        let _ = writeln!(md, "- {i}");
    }
    if items.len() > max {
        let _ = writeln!(md, "- ... and {} more", items.len() - max);
    }
    md.push('\n');
}

/// Functions over `LARGE_FN_LINES` lines, the longest first.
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
        .map(|(p, f)| format!("`{p}:{}` `fn {}`: {} lines", f.line, f.name, f.lines))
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
        + r.style.values().map(Vec::len).sum::<usize>()
}

/// Renders the report; `max` limits the entries of every list.
pub fn render(r: &Report, max: usize) -> String {
    let mut md = format!("# Code review of `{}`\n\n", r.project);
    let header = md.len();

    md.push_str(&diag::render(&r.findings, &r.compiler_label, max));

    // ---- unused / missing ----
    let u = &r.unused;
    if !(u.files.is_empty() && u.dirs.is_empty() && u.missing_mods.is_empty()) {
        let _ = writeln!(md, "## Unused files and modules\n");
        let _ = writeln!(
            md,
            "Every `.rs` file must be reachable through `mod`, and every `mod` must have its file: \
             otherwise code is dead or the build breaks.\n"
        );
        if let Some(n) = &r.unused_note {
            let _ = writeln!(md, "> {n}\n");
        }
        if !u.unread.is_empty() {
            let _ = writeln!(
                md,
                "> Unreadable files were not followed: {}.\n",
                u.unread.join(", ")
            );
        }
        let dirs: Vec<String> = u.dirs.iter().map(|(d, _)| format!("`{d}/`")).collect();
        list(
            &mut md,
            "Unused directories",
            "No file here is compiled: delete the directory or declare it with `mod`.",
            &dirs,
            max,
        );
        let files: Vec<String> = u.files.iter().map(|f| format!("`{f}`")).collect();
        list(
            &mut md,
            "Unused files",
            "Not compiled, so it silently goes stale: delete it or declare it with `mod`.",
            &files,
            max,
        );
        let missing: Vec<String> = u
            .missing_mods
            .iter()
            .map(|m| format!("`mod {};` in `{}`: no such file", m.name, m.file))
            .collect();
        list(
            &mut md,
            "Declared modules without a file",
            "The compiler cannot find the module: add the file or remove the `mod`.",
            &missing,
            max,
        );
    }

    // ---- dependencies ----
    let deps: Vec<String> = u
        .deps
        .iter()
        .map(|d| {
            let kind = if d.kind == "normal" {
                String::new()
            } else {
                format!(" ({})", d.kind)
            };
            format!("`{}`: `{}`{kind}: {}", d.package, d.name, d.reason)
        })
        .collect();
    section(
        &mut md,
        "Unused dependencies (heuristic)",
        "They slow down the build and enlarge the attack surface. Matched by name, so verify before removing.",
        &deps,
        max,
    );

    // ---- size ----
    let large: Vec<String> = r
        .large
        .iter()
        .map(|(p, n)| format!("`{p}`: {n} lines"))
        .collect();
    section(
        &mut md,
        &format!("Files over {LARGE_FILE_LINES} lines"),
        "Big files are hard to read and review: split them into modules.",
        &large,
        max,
    );
    section(
        &mut md,
        &format!("Functions over {LARGE_FN_LINES} lines"),
        "Long functions are hard to follow and test: extract parts into smaller ones.",
        &long_fn_items(&r.hints),
        max,
    );

    // ---- style ----
    section(
        &mut md,
        "Missing doc comments",
        "Public items need a real `///` comment (not empty, not `TODO`), so the API is clear without reading the code.",
        &style_items(r, Rule::Doc),
        max,
    );
    section(
        &mut md,
        "Types in `utils`",
        "`utils` is for simple helpers only: move types and their handlers into their own modules.",
        &style_items(r, Rule::UtilsType),
        max,
    );
    section(
        &mut md,
        "Item order",
        "Order: imports, `type`, `const`, `static`, types with their `impl` (trait impls last), external impls, functions, tests. One layout makes code easy to find.",
        &style_items(r, Rule::Order),
        max,
    );

    // ---- hints ----
    let hints = [
        (
            "`unwrap` / `expect` without `// INVARIANT:`",
            "Each one can crash the program: return the error with `?`. Keep a call only if it cannot fail, and explain why in `// INVARIANT: ...` right above it. Never write the comment just to pass this check: if you can neither fix it nor prove it, leave it and tell the human.",
            snippets(&r.hints, |h| h.unwraps.clone(), 1),
        ),
        (
            "Panicking macros",
            "They abort at runtime: return an error or finish the code.",
            snippets(&r.hints, |h| h.panics.clone(), 1),
        ),
        (
            "Leftover `dbg!`",
            "Debug output pollutes stderr: remove it or use the logger.",
            snippets(&r.hints, |h| h.dbg_macros.clone(), 1),
        ),
        (
            "Marker comments",
            "Unfinished or temporary code: resolve it or move it to the issue tracker.",
            snippets(&r.hints, |h| h.todo_lines.iter().map(|t| t.0).collect(), 1),
        ),
        (
            "`unsafe` without `// SAFETY:`",
            "The compiler cannot verify `unsafe`: explain in `// SAFETY: ...` why it is sound, the marker alone does not count. Never write the comment just to pass this check: if you can neither fix it nor prove it, leave it and tell the human.",
            snippets(&r.hints, |h| h.unsafe_blocks.clone(), 1),
        ),
        (
            "`allow(dead_code)` / `allow(unused...)`",
            "It hides real warnings: remove the unused code and the attribute.",
            snippets(&r.hints, |h| h.allow_dead_code.clone(), 1),
        ),
    ];
    if hints.iter().any(|(_, _, items)| !items.is_empty()) {
        let _ = writeln!(md, "## Code hints\n");
        for (title, about, items) in &hints {
            list(&mut md, title, about, items, max);
        }
    }

    // ---- housekeeping ----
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
    let paths = |v: &[String]| -> Vec<String> { v.iter().map(|p| format!("`{p}`")).collect() };
    let undoc: Vec<String> = r
        .undocumented
        .iter()
        .filter(|p| !p.ends_with("/main.rs") && !p.ends_with("/lib.rs"))
        .cloned()
        .collect();
    let housekeeping = [
        (
            "Identical files",
            "Copies drift apart: keep one and reuse it.",
            dups,
        ),
        (
            "Empty files",
            "They are only noise: delete or fill them.",
            paths(&r.empty_files),
        ),
        (
            "Files without a `//!` description",
            "A `//!` line says what the module is for and shows up in the `scan` tree.",
            paths(&undoc),
        ),
        (
            "Too big to analyse",
            "These files were not checked: split them.",
            paths(&r.skipped_big),
        ),
        (
            "Not parsed",
            "Style rules were skipped for these files: fix the syntax errors.",
            paths(&r.unparsed),
        ),
    ];
    if housekeeping.iter().any(|(_, _, items)| !items.is_empty()) {
        let _ = writeln!(md, "## Housekeeping\n");
        for (title, about, items) in &housekeeping {
            list(&mut md, title, about, items, max);
        }
    }

    if md.len() == header {
        md.push_str("No problems found.\n");
    }
    md
}

#[cfg(test)]
mod tests {
    use crate::forge::diag;
    use crate::forge::stats::{
        CodeHints, FileStat, LARGE_FILE_LINES, LARGE_FN_LINES, LongFn, Report, code_hints,
        code_lines, comment_markers, duplicates, is_code_file, is_test_path, large_files,
        long_functions, render,
    };

    fn fs(path: &str, lines: usize) -> FileStat {
        FileStat {
            path: path.into(),
            lines,
        }
    }

    #[test]
    fn large_files_are_code_only_and_sorted() {
        let files = [
            fs("src/a.rs", LARGE_FILE_LINES + 1),
            fs("src/b.rs", LARGE_FILE_LINES),
            fs("web/app.ts", LARGE_FILE_LINES + 500),
            fs("data/dump.json", 90_000),
            fs("Cargo.lock", 5000),
        ];
        let big = large_files(&files, LARGE_FILE_LINES);
        assert_eq!(
            big,
            [
                ("web/app.ts".to_string(), LARGE_FILE_LINES + 500),
                ("src/a.rs".to_string(), LARGE_FILE_LINES + 1)
            ]
        );
    }

    #[test]
    fn code_file_extensions() {
        assert!(is_code_file("a/b.RS"));
        assert!(is_code_file("x.tsx"));
        assert!(!is_code_file("README.md"));
        assert!(!is_code_file("Makefile"));
    }

    #[test]
    fn hints_ignore_comments_strings_and_unit_tests() {
        let src = r#"
fn f() {
    // x.unwrap(); todo!()
    let a = foo().unwrap();
    let b = bar().expect("msg");
    let s = "baz().unwrap() panic!(";
    dbg!(a);
    unsafe { core::hint::unreachable_unchecked() }
}
// TODO: split this file
#[allow(dead_code)]
fn g() { panic!("boom"); todo!() }

#[cfg(test)]
mod tests {
    #[test]
    fn t() { x().unwrap(); y().unwrap(); }
}
"#;
        let h = code_hints("src/a.rs", src);
        assert_eq!(
            h,
            CodeHints {
                unwraps: vec![4, 5],
                panics: vec![12, 12],
                todo_lines: vec![(10, vec!["TODO"])],
                dbg_macros: vec![7],
                unsafe_blocks: vec![8],
                allow_dead_code: vec![11],
                long_fns: vec![],
                snippets: h.snippets.clone(),
            }
        );
        assert!(code_hints("src/a.rs", "fn clean() {}\n").is_empty());
    }

    #[test]
    fn identical_files() {
        let a = "line\n".repeat(20);
        let b = "other\n".repeat(20);
        let files = vec![
            ("x/a.rs".to_string(), a.as_str()),
            ("y/a.rs".to_string(), a.as_str()),
            ("z/b.rs".to_string(), b.as_str()),
            ("t/s1.rs".to_string(), "tiny\n"),
            ("t/s2.rs".to_string(), "tiny\n"),
        ];
        // short files are not interesting
        assert_eq!(
            duplicates(&files, 10),
            [vec!["x/a.rs".to_string(), "y/a.rs".to_string()]]
        );
    }

    #[test]
    fn report_renders_every_section() {
        let mut r = Report {
            project: "demo".into(),
            files_total: 10,
            rust_files: 4,
            compiler_label: "cargo check".into(),
            ..Default::default()
        };
        r.large = vec![("src/big.rs".into(), LARGE_FILE_LINES + 100)];
        r.hints.insert(
            "src/a.rs".into(),
            CodeHints {
                unwraps: vec![3, 8, 8, 20, 21, 30, 31, 32, 99],
                dbg_macros: vec![5],
                ..Default::default()
            },
        );
        r.hints.insert(
            "src/b.rs".into(),
            CodeHints {
                todo_lines: vec![(4, vec!["TODO"]), (9, vec!["TEMP", "DEBUG"])],
                ..Default::default()
            },
        );
        r.duplicates = vec![vec!["a.rs".into(), "b.rs".into()]];
        r.empty_files = vec!["src/empty.rs".into()];
        r.undocumented = vec!["src/a.rs".into()];
        r.unused.files = vec!["src/old.rs".into()];
        r.unused.dirs = vec![("src/fluor".into(), 3)];
        r.findings = diag::Findings {
            ran: true,
            note: None,
            diagnostics: vec![],
        };

        let large_heading = format!("## Files over {LARGE_FILE_LINES} lines");
        let large_item = format!("`src/big.rs`: {} lines", LARGE_FILE_LINES + 100);
        let md = render(&r, 40);
        for needle in [
            "# Code review of `demo`",
            "## Unused files and modules",
            "`src/fluor/`",
            "`src/old.rs`",
            large_heading.as_str(),
            large_item.as_str(),
            "`src/a.rs`: also lines 31, 32, 99",
            "Leftover `dbg!`",
            "`src/b.rs:9`",
            "`a.rs` = `b.rs`",
            "Empty files",
            "without a `//!` description",
        ] {
            assert!(md.contains(needle), "missing `{needle}` in:\n{md}");
        }
        // sections without findings are left out
        for absent in ["Compiler diagnostics", "Unused dependencies", "Item order"] {
            assert!(!md.contains(absent), "`{absent}` in:\n{md}");
        }
    }

    #[test]
    fn a_clean_project_gets_a_one_line_report() {
        let r = Report {
            project: "demo".into(),
            ..Default::default()
        };
        assert_eq!(
            render(&r, 40),
            "# Code review of `demo`\n\nNo problems found.\n"
        );
    }

    #[test]
    fn the_prelude_may_allow_unused_imports() {
        let src = "#![allow(unused_imports)]\n";
        for path in ["src/prelude.rs", "crates/x/src/prelude.rs"] {
            assert!(code_hints(path, src).is_empty());
        }
        assert_eq!(code_hints("src/a.rs", src).allow_dead_code, [1]);
        let dead = "#![allow(dead_code)]\n";
        assert_eq!(code_hints("src/prelude.rs", dead).allow_dead_code, [1]);
    }

    #[test]
    fn marker_comments_are_whole_words_in_comments() {
        let src = "\
fn f() {
    // TODO: later
    let x = 1; // TEMP: remove before commit
    /* DEBUG
       and FIXME */
    let s = \"TODO in a string\"; // fine
    // TEMPLATE, DEBUG_FLAG, todo, Debug are not markers
    // HACK XXX TODO
    let y = 2; // DEBUG
}
";
        assert_eq!(
            comment_markers(src),
            [
                (2, vec!["TODO"]),
                (3, vec!["TEMP"]),
                (4, vec!["DEBUG"]),
                (5, vec!["FIXME"]),
                (8, vec!["HACK", "XXX", "TODO"]),
                (9, vec!["DEBUG"]),
            ]
        );
        // markers inside of code or strings do not count
        assert!(comment_markers("let a = \"TEMP DEBUG\"; let TODO = 1;\n").is_empty());
        // non-ASCII text around the marker
        assert_eq!(
            comment_markers("// Убрать: TEMP отладка\n"),
            [(1, vec!["TEMP"])]
        );
    }

    #[test]
    fn markers_are_counted_per_line() {
        let h = code_hints("src/a.rs", "// TODO TEMP\nfn f() {}\n// DEBUG\n");
        assert_eq!(h.todo_lines.len(), 2);
        assert_eq!(
            h.todo_lines,
            [(1, vec!["TODO", "TEMP"]), (3, vec!["DEBUG"])]
        );
    }

    #[test]
    fn hints_show_the_code_not_a_count() {
        let src = "fn f() {\n    dbg!(1);\n}\n";
        let r = Report {
            hints: [("src/a.rs".into(), code_hints("src/a.rs", src))].into(),
            ..Default::default()
        };
        let md = render(&r, 40);
        assert!(md.contains("- `src/a.rs:2` `dbg!(1);`"), "{md}");
        assert!(!md.contains("times"), "{md}");
    }

    #[test]
    fn unsafe_with_a_safety_comment_is_not_a_hint() {
        let src = "\
fn f(p: *const u8) -> u8 {
    // SAFETY: the pointer comes from a live reference
    let a = unsafe { *p };
    // SAFETY: same as above,
    // and a second line of the comment
    #[allow(clippy::needless_return)]
    let b = unsafe { *p };
    // a plain comment is not enough
    let c = unsafe { *p };

    // SAFETY: separated with a blank line
    //

    let d = unsafe { *p };
    let e = unsafe { *p }; // SAFETY: trailing is not above
    a + b + c + d + e
}
/// # Safety
/// The pointer must be valid.
pub unsafe fn g(p: *const u8) -> u8 { *p }
// Safety: the type has no interior state
unsafe impl Send for X {}
";
        assert_eq!(code_hints("src/a.rs", src).unsafe_blocks, [9, 14, 15]);
    }

    #[test]
    fn files_of_tests_directories_are_not_checked() {
        assert!(is_test_path("tests/a.rs"));
        assert!(is_test_path("crates/x/tests/it/a.rs"));
        assert!(!is_test_path("src/tests.rs"));
        assert!(!is_test_path("src/contests/a.rs"));
        assert!(!is_test_path("tests")); // a file named like the directory

        let files = [
            fs("tests/big.rs", 5000),
            fs("src/big.rs", LARGE_FILE_LINES + 100),
        ];
        assert_eq!(
            large_files(&files, LARGE_FILE_LINES),
            [("src/big.rs".to_string(), LARGE_FILE_LINES + 100)]
        );
    }

    #[test]
    fn inline_tests_are_not_looked_at_wherever_they_are() {
        // tests in the middle of a file: the code after them is still checked
        let src = "\
fn a() { x().unwrap(); }
#[cfg(test)]
mod tests {
    #[test]
    fn t() { y().unwrap(); panic!(\"{\"); }
}
#[test]
fn lonely() { z().unwrap(); }
#[tokio::test]
async fn tokio_one() { z().unwrap(); }
#[cfg(test)]
mod more;
#[cfg(test)]
use helper::*;
fn b() { w().unwrap(); }
";
        let h = code_hints("src/a.rs", src);
        assert_eq!(h.unwraps, [1, 15]);
        assert!(h.panics.is_empty());
        // a hint is never about a test marker: no test, no hint
        assert!(code_hints("src/a.rs", "fn clean() {}\n").is_empty());
    }

    #[test]
    fn doc_comments_and_tests_are_not_lines_of_code() {
        let src = "\
//! Module doc
//! second line

/// Doc of f
/// second line
fn f() {
    // a plain comment counts
    let s = \"/// not a doc: a string
/// that goes on\";
}

/** Block doc
 * second
 */
fn g() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t() {}
}
";
        // fn f (3 + 1 comment) + 2 lines of the string + `}` + blank, fn g, blank lines between
        assert_eq!(code_lines(src), 9);
        assert_eq!(code_lines(""), 0);
        assert_eq!(code_lines("//! only docs\n/// more\n"), 0);
    }

    #[test]
    fn long_functions_are_found_by_their_span() {
        let body = "    let x = 1;\n".repeat(LARGE_FN_LINES);
        let src = format!(
            "fn short() {{}}\n\npub async fn long_one<T>(a: T) -> u8\nwhere\n    T: Copy,\n{{\n{body}}}\n\ntrait Tr {{ fn decl(&self); }}\nfn ptr(f: fn(u8) -> u8) {{ f(1); }}\n"
        );
        let found = long_functions(&src, LARGE_FN_LINES);
        assert_eq!(
            found,
            [LongFn {
                name: "long_one".into(),
                line: 3,
                lines: LARGE_FN_LINES + 5,
            }]
        );
        // exactly at the limit is fine
        let ok = format!(
            "fn at_limit() {{\n{}}}\n",
            "    x();\n".repeat(LARGE_FN_LINES - 2)
        );
        assert!(long_functions(&ok, LARGE_FN_LINES).is_empty());
        assert_eq!(long_functions(&ok, LARGE_FN_LINES - 1).len(), 1);
    }

    #[test]
    fn long_functions_come_with_hints_and_the_report() {
        let src = format!("fn big() {{\n{}}}\n", "    x();\n".repeat(LARGE_FN_LINES));
        let h = code_hints("src/a.rs", &src);
        assert_eq!(h.long_fns.len(), 1);
        assert_eq!(h.long_fns[0].line, 1);

        let mut r = Report {
            project: "demo".into(),
            compiler_label: "off".into(),
            ..Default::default()
        };
        r.hints.insert("src/a.rs".into(), h);
        let md = render(&r, 40);
        assert!(
            md.contains(&format!("## Functions over {LARGE_FN_LINES} lines")),
            "{md}"
        );
        assert!(
            md.contains(&format!(
                "`src/a.rs:1` `fn big`: {} lines",
                LARGE_FN_LINES + 2
            )),
            "{md}"
        );
    }

    #[test]
    fn every_block_explains_its_rule() {
        let r = Report {
            empty_files: vec!["src/empty.rs".into()],
            large: vec![("src/big.rs".into(), 900)],
            ..Default::default()
        };
        let md = render(&r, 40);
        assert!(
            md.contains(&format!(
                "## Files over {LARGE_FILE_LINES} lines\n\nBig files are hard"
            )),
            "{md}"
        );
        assert!(
            md.contains("### Empty files\n\nThey are only noise"),
            "{md}"
        );
    }

    #[test]
    fn every_unwrap_needs_an_explained_invariant() {
        let src = r#"fn f() {
    a().unwrap();
    // INVARIANT: the list was checked to be non-empty
    b().unwrap();
    // INVARIANT
    c().unwrap();
    // INVARIANT:
    d().unwrap();
    // INVARIANT:
    // the map is filled in `new`
    e().expect("x");
    // INVARIANT: the pattern is a literal
    static_value()
        .parse::<u8>()
        .unwrap();
    // INVARIANT: covers one statement only
    g().unwrap();
    h().unwrap();
    // INVARIANT: a blank line breaks it

    i().unwrap();
    // INVARIANTS differ
    j().unwrap();
    // INVARIANT: the call is wrapped
    let x =
        k().unwrap();
    // SAFETY
    unsafe { l() };
    // SAFETY:
    unsafe { m() };
    // SAFETY: `m` has no preconditions
    unsafe { n() };
}
"#;
        let h = code_hints("src/a.rs", src);
        assert_eq!(h.unwraps, [2, 6, 8, 18, 21, 23]);
        assert_eq!(h.unsafe_blocks, [28, 30]);
    }
}
