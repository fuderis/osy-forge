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

#[cfg(test)]
mod tests {
    /// Tests of the module description (`//!`) reader.
    mod docs {
        use crate::forge::source::module_doc;

        #[test]
        fn first_line_of_the_module_comment() {
            let src = "//! Scans the project.\n//! Second line.\n\nuse std::fmt;\n";
            assert_eq!(module_doc(src).as_deref(), Some("Scans the project."));
        }

        #[test]
        fn skips_license_header_and_attributes() {
            let src = "// Copyright (C) 2026\n// GPL\n\n#![allow(unused)]\n//! Agent entry point.\nfn main() {}\n";
            assert_eq!(module_doc(src).as_deref(), Some("Agent entry point."));
        }

        #[test]
        fn skips_block_license_header() {
            let src = "/*\n * License\n * //! not a doc\n */\n//! Real doc\nmod a;\n";
            assert_eq!(module_doc(src).as_deref(), Some("Real doc"));
            assert_eq!(
                module_doc("/* one line */\n//! After\n").as_deref(),
                Some("After")
            );
        }

        #[test]
        fn heading_loses_hash_and_empty_lines_are_skipped() {
            assert_eq!(module_doc("//!\n//! # Title\n").as_deref(), Some("Title"));
        }

        #[test]
        fn item_or_outer_doc_ends_the_search() {
            assert_eq!(module_doc("use std::io;\n//! late\n"), None);
            assert_eq!(module_doc("/// outer\nfn f() {}\n//! late\n"), None);
            assert_eq!(module_doc(""), None);
        }
    }

    /// Tests of the comment / literal stripper.
    mod lexer {
        use crate::forge::source::strip;

        #[test]
        fn line_and_block_comments_are_blanked() {
            let src = "mod a; // mod b;\n/* mod c; */ mod d;\n";
            let out = strip(src, false);
            assert!(out.contains("mod a;"));
            assert!(out.contains("mod d;"));
            assert!(!out.contains("mod b"));
            assert!(!out.contains("mod c"));
        }

        #[test]
        fn nested_block_comments() {
            let out = strip("/* a /* mod x; */ mod y; */ mod z;", false);
            assert!(!out.contains("mod x"));
            assert!(!out.contains("mod y"));
            assert!(out.contains("mod z;"));
        }

        #[test]
        fn strings_are_kept_or_blanked() {
            let src = r#"let s = "mod x;"; mod y;"#;
            assert!(strip(src, false).contains("mod x;"));
            let blank = strip(src, true);
            assert!(!blank.contains("mod x"));
            assert!(blank.contains("mod y;"));
        }

        #[test]
        fn escaped_quote_does_not_end_the_string() {
            let blank = strip(r#"let s = "a \" mod x; "; mod y;"#, true);
            assert!(!blank.contains("mod x"));
            assert!(blank.contains("mod y;"));
        }

        #[test]
        fn raw_strings() {
            let blank = strip("let s = r#\"mod x; \" still\"#; mod y;", true);
            assert!(!blank.contains("mod x"));
            assert!(blank.contains("mod y;"));
            // an identifier that merely ends with `r` is not a raw string
            let out = strip("let bar = \"q\"; mod z;", true);
            assert!(out.contains("mod z;"));
        }

        #[test]
        fn chars_and_lifetimes() {
            let blank = strip(
                "let c = '{'; fn f<'a>(x: &'a str) {} let d = '\\''; mod y;",
                true,
            );
            // the brace in the char literal is gone, the lifetime is untouched
            assert_eq!(blank.matches('{').count(), 1);
            assert!(blank.contains("<'a>"));
            assert!(blank.contains("&'a str"));
            assert!(blank.contains("mod y;"));
        }

        #[test]
        fn layout_is_preserved() {
            let src = "// комментарий\nlet s = \"héllo\"; /* ü\n ü */ x\n";
            for blank in [true, false] {
                let out = strip(src, blank);
                assert_eq!(out.len(), src.len(), "byte length must be kept");
                assert_eq!(out.matches('\n').count(), src.matches('\n').count());
            }
        }
    }

    /// Tests of the file tree renderer.
    mod tree {
        use crate::forge::source::{TreeFile, TreeOptions, render_tree as render};

        fn f(path: &str, doc: Option<&str>) -> TreeFile {
            TreeFile {
                path: path.into(),
                doc: doc.map(String::from),
            }
        }

        #[test]
        fn directories_first_with_descriptions() {
            let files = vec![
                f("main.rs", Some("Entry point.")),
                f("Cargo.toml", None),
                f("src/lib.rs", Some("Library root.")),
                f("src/a.rs", None),
            ];
            let out = render("proj", &files, &TreeOptions::default());
            let expected = "proj/\n\
                    ├── src/\n\
                    │   ├── a.rs\n\
                    │   └── lib.rs — Library root.\n\
                    ├── Cargo.toml\n\
                    └── main.rs — Entry point.\n";
            assert_eq!(out, expected);
        }

        #[test]
        fn single_child_directories_are_collapsed() {
            let files = vec![
                f("crates/core/src/lib.rs", None),
                f("crates/core/src/util.rs", None),
            ];
            let out = render("p", &files, &TreeOptions::default());
            assert!(out.contains("└── crates/core/src/\n"), "{out}");
            assert!(out.contains("    ├── lib.rs\n"));
        }

        #[test]
        fn collapse_stops_at_a_directory_with_files() {
            let files = vec![f("a/x.rs", None), f("a/b/y.rs", None)];
            let out = render("p", &files, &TreeOptions::default());
            assert!(out.contains("└── a/\n"));
            assert!(out.contains("    ├── b/\n"));
        }

        #[test]
        fn long_file_lists_are_cut() {
            let files: Vec<TreeFile> = (0..10)
                .map(|i| f(&format!("assets/{i:02}.png"), None))
                .collect();
            let opts = TreeOptions {
                max_files_per_dir: 3,
                doc_chars: 50,
            };
            let out = render("p", &files, &opts);
            assert!(out.contains("00.png"));
            assert!(out.contains("02.png"));
            assert!(!out.contains("03.png"));
            assert!(out.contains("... and 7 more file(s)"));
        }

        #[test]
        fn long_descriptions_are_clipped_to_one_line() {
            let long = "word ".repeat(100);
            let files = vec![f("a.rs", Some(&long))];
            let out = render(
                "p",
                &files,
                &TreeOptions {
                    max_files_per_dir: 10,
                    doc_chars: 30,
                },
            );
            let line = out.lines().find(|l| l.contains("a.rs")).unwrap();
            assert!(line.ends_with("..."));
            assert!(line.chars().count() < 60);
        }
    }
}
