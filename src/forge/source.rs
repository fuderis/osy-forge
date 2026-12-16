//! Reading Rust sources: a minimal lexer that blanks out comments and literals, the module
//! description (`//!`) at the top of a file, and the file tree with those descriptions.

use std::{collections::BTreeMap, fmt::Write};

// ---------- lexer ----------

// literals) while keeping the line structure, so that text heuristics do not see commented-out
// code such as `// pub mod fluor;`.

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// A char inside of a literal: kept, or blanked with `blank_strings`.
fn lit(out: &mut String, c: char, blank_strings: bool) {
    if !blank_strings {
        out.push(c);
    } else if c == '\n' {
        out.push('\n');
    } else {
        for _ in 0..c.len_utf8() {
            out.push(' ');
        }
    }
}

/// Replaces comments with spaces. With `blank_strings` the contents of string and char literals are
/// blanked too (the quotes stay). Newlines are always preserved.
pub fn strip(src: &str, blank_strings: bool) -> String {
    let chars: Vec<char> = src.chars().collect();
    let n = chars.len();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;

    // every blanked char keeps its UTF-8 length, so byte offsets of the output match the input
    fn blank(out: &mut String, c: char) {
        if c == '\n' {
            out.push('\n');
        } else {
            for _ in 0..c.len_utf8() {
                out.push(' ');
            }
        }
    }

    while i < n {
        let c = chars[i];
        let next = chars.get(i + 1).copied();

        // line comment
        if c == '/' && next == Some('/') {
            while i < n && chars[i] != '\n' {
                blank(&mut out, chars[i]);
                i += 1;
            }
            continue;
        }

        // block comment (nested)
        if c == '/' && next == Some('*') {
            let mut depth = 0usize;
            while i < n {
                if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                    depth += 1;
                    out.push_str("  ");
                    i += 2;
                } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    out.push_str("  ");
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    blank(&mut out, chars[i]);
                    i += 1;
                }
            }
            continue;
        }

        // raw string: r"..", r#".."#, br".."
        if c == 'r' || (c == 'b' && next == Some('r')) {
            let prev_ident = i > 0 && is_ident(chars[i - 1]);
            let start = if c == 'b' { i + 2 } else { i + 1 };
            let mut j = start;
            while j < n && chars[j] == '#' {
                j += 1;
            }
            if !prev_ident && j < n && chars[j] == '"' {
                let hashes = j - start;
                // opening: prefix, hashes and the quote stay
                for k in i..=j {
                    out.push(chars[k]);
                }
                i = j + 1;
                while i < n {
                    if chars[i] == '"' && (0..hashes).all(|h| chars.get(i + 1 + h) == Some(&'#')) {
                        out.push('"');
                        for _ in 0..hashes {
                            out.push('#');
                        }
                        i += 1 + hashes;
                        break;
                    }
                    lit(&mut out, chars[i], blank_strings);
                    i += 1;
                }
                continue;
            }
        }

        // string literal
        if c == '"' {
            out.push('"');
            i += 1;
            while i < n {
                let d = chars[i];
                if d == '\\' && i + 1 < n {
                    lit(&mut out, d, blank_strings);
                    lit(&mut out, chars[i + 1], blank_strings);
                    i += 2;
                    continue;
                }
                if d == '"' {
                    out.push('"');
                    i += 1;
                    break;
                }
                lit(&mut out, d, blank_strings);
                i += 1;
            }
            continue;
        }

        // char literal or lifetime
        if c == '\'' {
            let is_char = if next == Some('\\') {
                true
            } else {
                chars.get(i + 2) == Some(&'\'') && next != Some('\'')
            };
            if is_char {
                out.push('\'');
                i += 1;
                if chars.get(i) == Some(&'\\') {
                    // escape: skip the backslash and the next char, then up to the closing quote
                    lit(&mut out, '\\', blank_strings);
                    i += 1;
                    if i < n {
                        lit(&mut out, chars[i], blank_strings);
                        i += 1;
                    }
                }
                while i < n && chars[i] != '\'' && chars[i] != '\n' {
                    lit(&mut out, chars[i], blank_strings);
                    i += 1;
                }
                if i < n && chars[i] == '\'' {
                    out.push('\'');
                    i += 1;
                }
                continue;
            }
            // lifetime / label
            out.push('\'');
            i += 1;
            continue;
        }

        out.push(c);
        i += 1;
    }
    out
}

// ---------- module description ----------

/// Lines at the top of a file that are searched for the module comment.
pub const DOC_SCAN_LINES: usize = 80;

/// First meaningful line of the module comment (`//!`) at the top of a Rust source.
///
/// Blank lines, plain `//` comments, `/* ... */` blocks (license headers) and `#![...]` attributes
/// may come before it; the first item (or an outer `///` comment) ends the search.
/// A markdown heading loses its `#`.
pub fn module_doc(source: &str) -> Option<String> {
    let mut in_block = false;

    for line in source.lines().take(DOC_SCAN_LINES) {
        let t = line.trim();

        if in_block {
            if t.contains("*/") {
                in_block = false;
            }
            continue;
        }
        if t.is_empty() {
            continue;
        }
        if let Some(rest) = t.strip_prefix("//!") {
            let text = rest.trim().trim_start_matches('#').trim();
            if text.is_empty() {
                continue;
            }
            return Some(text.to_owned());
        }
        if t.starts_with("///") {
            return None;
        }
        if t.starts_with("/*") && !t.starts_with("/*!") {
            in_block = !t.contains("*/");
            continue;
        }
        if t.starts_with("//") || t.starts_with("#![") {
            continue;
        }
        return None;
    }
    None
}

// ---------- file tree ----------

#[derive(Debug, Clone)]
pub struct TreeFile {
    /// Path relative to the project root, `/`-separated.
    pub path: String,
    /// One-line description (module documentation), if any.
    pub doc: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TreeOptions {
    /// Files shown per directory; the rest is summarised in one line.
    pub max_files_per_dir: usize,
    /// Max length of a description.
    pub doc_chars: usize,
}

impl Default for TreeOptions {
    fn default() -> Self {
        Self {
            max_files_per_dir: 60,
            doc_chars: 120,
        }
    }
}

#[derive(Default)]
struct Dir {
    dirs: BTreeMap<String, Dir>,
    files: Vec<(String, Option<String>)>,
}

enum Entry<'a> {
    Dir(String, &'a Dir),
    File(&'a str, Option<&'a str>),
    More(usize),
}

fn clip(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        flat
    } else {
        let cut: String = flat.chars().take(max.saturating_sub(3)).collect();
        format!("{}...", cut.trim_end())
    }
}

/// Renders the tree under a `root_name/` line.
pub fn render_tree(root_name: &str, files: &[TreeFile], opts: &TreeOptions) -> String {
    let mut root = Dir::default();
    for f in files {
        let comps: Vec<&str> = f
            .path
            .split('/')
            .filter(|c| !c.is_empty() && *c != ".")
            .collect();
        let Some((name, dirs)) = comps.split_last() else {
            continue;
        };
        let mut cur = &mut root;
        for d in dirs {
            cur = cur.dirs.entry((*d).to_string()).or_default();
        }
        cur.files.push(((*name).to_string(), f.doc.clone()));
    }

    let mut out = String::new();
    let _ = writeln!(out, "{root_name}/");
    walk(&root, "", opts, &mut out);
    out
}

fn walk(dir: &Dir, prefix: &str, opts: &TreeOptions, out: &mut String) {
    let mut files: Vec<&(String, Option<String>)> = dir.files.iter().collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let shown = files.len().min(opts.max_files_per_dir);

    let mut entries: Vec<Entry> = Vec::new();
    for (name, child) in &dir.dirs {
        // collapse `a/b/c/` chains: a directory with exactly one subdirectory and no files
        let mut label = name.clone();
        let mut node = child;
        while node.files.is_empty() && node.dirs.len() == 1 {
            let (n, c) = node.dirs.iter().next().expect("one subdirectory");
            label.push('/');
            label.push_str(n);
            node = c;
        }
        entries.push(Entry::Dir(label, node));
    }
    for (name, doc) in files.iter().take(shown) {
        entries.push(Entry::File(name, doc.as_deref()));
    }
    if files.len() > shown {
        entries.push(Entry::More(files.len() - shown));
    }

    let last = entries.len().saturating_sub(1);
    for (i, e) in entries.iter().enumerate() {
        let (branch, pad) = if i == last {
            ("└── ", "    ")
        } else {
            ("├── ", "│   ")
        };
        match e {
            Entry::Dir(label, node) => {
                let _ = writeln!(out, "{prefix}{branch}{label}/");
                walk(node, &format!("{prefix}{pad}"), opts, out);
            }
            Entry::File(name, Some(doc)) => {
                let _ = writeln!(
                    out,
                    "{prefix}{branch}{name} — {}",
                    clip(doc, opts.doc_chars)
                );
            }
            Entry::File(name, None) => {
                let _ = writeln!(out, "{prefix}{branch}{name}");
            }
            Entry::More(n) => {
                let _ = writeln!(out, "{prefix}{branch}... and {n} more file(s)");
            }
        }
    }
}
