//! Renders the file tree of a project: directories first, one-line descriptions taken from the
//! `//!` comments of the files, single-child directory chains collapsed into one line.

use std::{collections::BTreeMap, fmt::Write};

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
pub fn render(root_name: &str, files: &[TreeFile], opts: &TreeOptions) -> String {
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
