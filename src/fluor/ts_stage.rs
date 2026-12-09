//! Stage 2: fast syntax skeleton via tree-sitter-rust.
//!
//! The agent never reads files itself: sources arrive as text (read on the client with scripts),
//! are parsed in batches and dropped right away, so only the compact skeleton stays in memory.

use super::{io, model::*};
use crate::prelude::*;
use std::{
    collections::{BTreeSet, VecDeque},
    fmt::Write,
    path::Component,
};
use tree_sitter::{Node, Parser};

// ---------- target selection ----------

/// Packages/targets matching the optional filter (substring, case-insensitive).
pub fn select_targets<'a>(
    ws: &'a Workspace,
    filter: Option<&str>,
) -> Vec<(&'a PackageInfo, &'a TargetInfo)> {
    let filter = filter.map(|f| f.trim().to_lowercase()).filter(|f| !f.is_empty());
    let mut out = Vec::new();
    for pkg in &ws.packages {
        for t in &pkg.targets {
            if let Some(f) = &filter {
                if !pkg.name.to_lowercase().contains(f) && !t.name.to_lowercase().contains(f) {
                    continue;
                }
            }
            out.push((pkg, t));
        }
    }
    out
}

/// Directories (relative to the workspace root) that have to be scanned for `.rs` files.
pub fn source_dirs(selected: &[(&PackageInfo, &TargetInfo)]) -> Vec<String> {
    let dirs: BTreeSet<String> = selected.iter().map(|(pkg, _)| pkg.dir.clone()).collect();
    // the whole root already covers everything else
    if dirs.contains(".") {
        return vec![".".into()];
    }
    dirs.into_iter().collect()
}

// ---------- parsing ----------

/// Parses a batch of `(relative path, source)` pairs on a blocking thread.
pub async fn parse_batch(files: Vec<(String, String)>) -> Result<Vec<FileSyntax>> {
    tokio::task::spawn_blocking(move || -> Result<Vec<FileSyntax>> {
        let mut parser = Parser::new();
        parser
            .set_language(&tree_sitter_rust::LANGUAGE.into())
            .map_err(|e| Error::Custom(format!("tree-sitter language error: {e}")))?;

        Ok(files
            .into_iter()
            .map(|(path, src)| parse_source(&mut parser, path, &src))
            .collect())
    })
    .await
    .map_err(|e| Error::Titled("tree-sitter task failed".into(), e.into()))?
}

fn parse_source(parser: &mut Parser, path: String, src: &str) -> FileSyntax {
    let mut out = FileSyntax {
        path,
        doc: None,
        mods: vec![],
        ext_mods: vec![],
        uses: vec![],
        symbols: vec![],
        crate_refs: vec![],
        error: None,
    };
    let Some(tree) = parser.parse(src.as_bytes(), None) else {
        out.error = Some("tree-sitter failed to parse the file".into());
        return out;
    };
    let mut w = Walker {
        src: src.as_bytes(),
        out,
        path_override: None,
    };
    w.walk_children(tree.root_node(), &[], None);

    w.out.doc = w.file_doc(tree.root_node());

    let mut refs = BTreeSet::new();
    w.collect_refs(tree.root_node(), &mut refs);
    w.out.crate_refs = refs
        .into_iter()
        .filter(|r| r.chars().next().is_some_and(|c| c.is_lowercase() || c == '_'))
        .filter(|r| !matches!(r.as_str(), "crate" | "self" | "super"))
        .collect();
    w.out
}

type ImplCtx = (String, Option<String>);

/// Std / container / iterator / string / sync methods: trivial plumbing that says nothing about the
/// project's own structure. They are still counted where it matters (`unwrap`, `clone`), but hidden
/// from the call lists.
const STD_METHODS: &[&str] = &[
    // conversions
    "into", "try_into", "from", "to_string", "to_owned", "to_vec", "to_lowercase", "to_uppercase",
    "to_str", "to_string_lossy", "to_path_buf", "as_str", "as_ref", "as_mut", "as_deref",
    "as_deref_mut", "as_slice", "as_bytes", "as_path", "as_ptr", "borrow", "borrow_mut", "clone",
    "cloned", "copied", "deref", "into_bytes", "into_boxed_str", "parse", "display",
    // Option / Result
    "unwrap", "expect", "unwrap_or", "unwrap_or_default", "unwrap_or_else", "unwrap_err",
    "expect_err", "ok", "err", "ok_or", "ok_or_else", "map", "map_err", "map_or", "map_or_else",
    "and_then", "or_else", "or", "and", "is_some", "is_none", "is_ok", "is_err", "is_some_and",
    "is_ok_and", "take", "replace", "flatten", "transpose", "get_or_insert_with", "then",
    "then_some",
    // iterators
    "iter", "iter_mut", "into_iter", "collect", "enumerate", "rev", "skip", "chain", "fold", "sum",
    "product", "count", "min", "max", "min_by", "max_by", "min_by_key", "max_by_key", "any", "all",
    "find", "find_map", "position", "filter", "filter_map", "flat_map", "for_each", "peekable",
    "next", "last", "first", "nth", "windows", "chunks", "step_by", "cycle", "zip", "unzip",
    "inspect", "scan", "take_while", "skip_while",
    // slices / vec / maps / sets
    "sort", "sort_by", "sort_by_key", "sort_unstable", "dedup", "retain", "reverse", "join",
    "concat", "push", "pop", "insert", "remove", "get", "get_mut", "entry", "or_insert",
    "or_insert_with", "or_default", "and_modify", "len", "is_empty", "clear", "extend", "append",
    "drain", "truncate", "resize", "swap", "keys", "values", "values_mut", "capacity", "reserve",
    "contains", "contains_key", "split_off", "swap_remove", "last_mut", "first_mut", "binary_search",
    // strings / chars
    "push_str", "split", "splitn", "rsplit", "lines", "chars", "bytes", "char_indices",
    "split_whitespace", "split_once", "rsplit_once", "trim", "trim_start", "trim_end",
    "trim_matches", "trim_start_matches", "trim_end_matches", "strip_prefix", "strip_suffix",
    "starts_with", "ends_with", "matches", "repeat", "is_char_boundary", "is_alphabetic",
    "is_alphanumeric", "is_numeric", "is_whitespace", "is_ascii_digit", "to_ascii_lowercase",
    "to_ascii_uppercase", "eq_ignore_ascii_case",
    // numbers / math
    "abs", "pow", "powi", "powf", "sqrt", "floor", "ceil", "round", "trunc", "fract", "signum",
    "clamp", "sin", "cos", "tan", "atan2", "hypot", "exp", "ln", "log10", "to_radians",
    "to_degrees", "is_nan", "mul_add", "rem_euclid", "abs_diff", "wrapping_add", "wrapping_sub",
    "wrapping_mul", "saturating_add", "saturating_sub", "saturating_mul", "checked_add",
    "checked_sub", "checked_mul", "checked_div", "min_by_partial", "lerp",
    // sync / channels / time / io / paths
    "lock", "read", "write", "try_lock", "send", "recv", "try_recv", "try_send", "blocking_send",
    "closed", "load", "store", "fetch_add", "fetch_sub", "compare_exchange", "elapsed", "as_secs",
    "as_millis", "as_micros", "as_secs_f32", "as_secs_f64", "duration_since", "exists", "is_file",
    "is_dir", "extension", "file_name", "file_stem", "parent", "with_extension", "write_all",
    "read_to_string", "flush", "fmt", "write_str", "eq", "ne", "cmp", "partial_cmp", "hash",
    "default", "unwrap_or_clone",
];

/// First path segments of std types: `Vec::new`, `Duration::from_secs`, `std::mem::take`, ...
const STD_PATHS: &[&str] = &[
    "std", "core", "alloc", "Vec", "String", "Box", "Arc", "Rc", "Cell", "RefCell", "Mutex",
    "RwLock", "Option", "Result", "HashMap", "HashSet", "BTreeMap", "BTreeSet", "VecDeque",
    "BinaryHeap", "Duration", "Instant", "SystemTime", "PathBuf", "Path", "Default", "From",
    "Into", "Ordering", "Cow", "PhantomData", "Pin", "Wrapping", "AtomicUsize", "AtomicBool",
    "AtomicU32", "AtomicU64", "AtomicI32", "AtomicI64", "i8", "i16", "i32", "i64", "i128",
    "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64", "char", "str", "bool",
];

/// Bare calls that are only constructors / prelude helpers.
const BARE_NOISE: &[&str] = &["Some", "Ok", "Err", "drop", "Box", "Vec", "String"];

/// `true` for calls that are not worth listing.
fn is_noise(name: &str) -> bool {
    if let Some(m) = name.strip_prefix('.') {
        return STD_METHODS.contains(&m);
    }
    if name.starts_with("self.") {
        return false; // the type's own methods
    }
    if let Some((first, _)) = name.split_once("::") {
        return STD_PATHS.contains(&first);
    }
    BARE_NOISE.contains(&name)
}

#[derive(Default)]
struct Counts {
    unwraps: usize,
    clones: usize,
    panics: usize,
}

struct Walker<'a> {
    src: &'a [u8],
    out: FileSyntax,
    /// `#[path = "..."]` seen right before the module that is being visited.
    path_override: Option<String>,
}

fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn trunc(s: String, n: usize) -> String {
    if s.chars().count() <= n {
        s
    } else {
        s.chars().take(n).collect::<String>() + "…"
    }
}

/// Max length of a doc summary in the report.
const DOC_MAX: usize = 160;

/// First paragraph of a doc comment as one line, cut at a sentence end if it is too long.
/// Headings (`# Safety`) and empty docs give `None`.
fn summarize_doc(raw: &str) -> Option<String> {
    let para: Vec<&str> = raw
        .lines()
        .map(str::trim)
        .skip_while(|l| l.is_empty())
        .take_while(|l| !l.is_empty())
        .collect();
    if para.is_empty() || para[0].starts_with('#') {
        return None;
    }

    let flat = para.join(" ");
    if flat.chars().count() <= DOC_MAX {
        return Some(flat);
    }

    let head: String = flat.chars().take(DOC_MAX).collect();
    // prefer the last sentence boundary that leaves a reasonably long text
    match head.rfind(". ") {
        Some(i) if i >= 40 => Some(head[..=i].to_string()),
        _ => Some(head.trim_end().to_string() + "…"),
    }
}

impl<'a> Walker<'a> {
    fn text(&self, n: Node) -> &str {
        n.utf8_text(self.src).unwrap_or("")
    }

    fn field_text(&self, n: Node, f: &str) -> Option<String> {
        n.child_by_field_name(f).map(|c| collapse(self.text(c)))
    }

    fn vis(&self, n: Node) -> String {
        let mut c = n.walk();
        let found = n.children(&mut c).find(|ch| ch.kind() == "visibility_modifier");
        found.map(|v| collapse(self.text(v))).unwrap_or_default()
    }

    fn walk_children(&mut self, node: Node, inline: &[String], imp: Option<&ImplCtx>) {
        let mut c = node.walk();
        let kids: Vec<Node> = node.children(&mut c).collect();
        let mut pending_path: Option<String> = None;
        for k in kids {
            match k.kind() {
                "attribute_item" => {
                    if let Some(p) = self.path_attr(k) {
                        pending_path = Some(p);
                    }
                }
                "line_comment" | "block_comment" => {}
                "mod_item" => {
                    self.path_override = pending_path.take();
                    self.walk(k, inline, imp);
                }
                _ => {
                    pending_path = None;
                    self.walk(k, inline, imp);
                }
            }
        }
    }

    /// Value of `#[path = "file.rs"]`.
    fn path_attr(&self, node: Node) -> Option<String> {
        let t = self.text(node).replace(char::is_whitespace, "");
        if !t.starts_with("#[path=") {
            return None;
        }
        let rest = t.split_once('"')?.1;
        Some(rest.split_once('"')?.0.to_string())
    }

    fn walk(&mut self, node: Node, inline: &[String], imp: Option<&ImplCtx>) {
        match node.kind() {
            "mod_item" => {
                let name = self.field_text(node, "name").unwrap_or_default();
                let path_attr = self.path_override.take();
                self.out.mods.push(name.clone());
                if let Some(body) = node.child_by_field_name("body") {
                    let mut next = inline.to_vec();
                    next.push(name);
                    self.walk_children(body, &next, None);
                } else {
                    self.out.ext_mods.push(ModDecl {
                        name,
                        inline: inline.to_vec(),
                        path: path_attr,
                    });
                }
            }
            "use_declaration" => {
                if let Some(arg) = self.field_text(node, "argument") {
                    let vis = self.vis(node);
                    self.out.uses.push(UseItem { path: arg, vis });
                }
            }
            "function_item" | "function_signature_item" => {
                let name = self.field_text(node, "name").unwrap_or_default();
                self.push("fn", name, node, imp, None);
            }
            "struct_item" | "enum_item" | "union_item" | "type_item" | "const_item"
            | "static_item" => {
                let kind = node.kind().trim_end_matches("_item");
                let name = self.field_text(node, "name").unwrap_or_default();
                self.push(kind, name, node, imp, None);
            }
            "trait_item" => {
                let name = self.field_text(node, "name").unwrap_or_default();
                self.push("trait", name.clone(), node, imp, None);
                if let Some(body) = node.child_by_field_name("body") {
                    self.walk_children(body, inline, Some(&(name, None)));
                }
            }
            "impl_item" => {
                let ty = self.field_text(node, "type").unwrap_or_default();
                let tr = self.field_text(node, "trait");
                self.push("impl", ty.clone(), node, None, tr.clone());
                if let Some(body) = node.child_by_field_name("body") {
                    self.walk_children(body, inline, Some(&(ty, tr)));
                }
            }
            "macro_definition" => {
                let name = self.field_text(node, "name").unwrap_or_default();
                self.push("macro", name, node, imp, None);
            }
            _ => self.walk_children(node, inline, imp),
        }
    }

    fn push(
        &mut self,
        kind: &str,
        name: String,
        node: Node,
        imp: Option<&ImplCtx>,
        trait_impl: Option<String>,
    ) {
        let (start, end) = (node.start_position().row + 1, node.end_position().row + 1);
        let is_value = matches!(kind, "const" | "static");
        // signature = everything before the body (for const/static: before the value)
        let sig_end = if is_value {
            node.child_by_field_name("value").map(|v| v.start_byte())
        } else {
            node.child_by_field_name("body").map(|b| b.start_byte())
        }
        .unwrap_or(node.end_byte());
        let mut sig = collapse(std::str::from_utf8(&self.src[node.start_byte()..sig_end]).unwrap_or(""));
        if is_value {
            sig = sig.trim_end_matches('=').trim_end().to_string();
        }
        let sig = trunc(sig, 200);

        let members = match kind {
            "struct" | "union" => self.struct_members(node),
            "enum" => self.enum_variants(node),
            _ => Vec::new(),
        };

        let mut modifiers = Vec::new();
        let mut calls = BTreeSet::new();
        let mut counts = Counts::default();

        if kind == "fn" {
            let mut c = node.walk();
            for ch in node.children(&mut c) {
                if ch.kind() == "function_modifiers" {
                    for m in self.text(ch).split_whitespace() {
                        if matches!(m, "async" | "unsafe" | "const" | "extern") {
                            modifiers.push(m.to_string());
                        }
                    }
                }
            }
            if let Some(body) = node.child_by_field_name("body") {
                self.collect(body, &mut calls, &mut counts);
            }
        }

        let vis = self.vis(node);
        self.out.symbols.push(Symbol {
            kind: kind.into(),
            name,
            vis,
            modifiers,
            signature: sig,
            doc: self.doc_for(node),
            start_line: start,
            end_line: end,
            size: end - start + 1,
            impl_of: imp.map(|i| i.0.clone()),
            trait_impl,
            calls: calls.into_iter().collect(),
            members,
            unwraps: counts.unwraps,
            clones: counts.clones,
            panics: counts.panics,
        });
    }

    /// Doc comment (`///`, `/** */`) attached to an item: the comments right before it
    /// (attributes and plain comments in between are skipped).
    fn doc_for(&self, node: Node) -> Option<String> {
        let mut chunks: Vec<String> = Vec::new();
        let mut cur = node.prev_sibling();

        while let Some(n) = cur {
            match n.kind() {
                "line_comment" => {
                    let t = self.text(n);
                    if let Some(rest) = t.strip_prefix("///") {
                        if !rest.starts_with('/') {
                            let rest = rest.strip_prefix(' ').unwrap_or(rest);
                            chunks.push(rest.trim_end().to_string());
                        }
                    }
                }
                "block_comment" => {
                    let t = self.text(n);
                    if t.starts_with("/**") && !t.starts_with("/***") && t != "/**/" {
                        let body = t.trim_start_matches("/**").trim_end_matches("*/");
                        let lines: Vec<&str> = body
                            .lines()
                            .map(|l| l.trim().trim_start_matches('*').trim())
                            .collect();
                        chunks.push(lines.join("\n"));
                    }
                }
                "attribute_item" | "inner_attribute_item" => {}
                _ => break,
            }
            cur = n.prev_sibling();
        }

        chunks.reverse();
        summarize_doc(&chunks.join("\n"))
    }

    /// `//!` module documentation at the top of the file.
    fn file_doc(&self, root: Node) -> Option<String> {
        let mut c = root.walk();
        let kids: Vec<Node> = root.children(&mut c).collect();
        let mut lines: Vec<String> = Vec::new();

        for n in kids {
            match n.kind() {
                "line_comment" => {
                    if let Some(rest) = self.text(n).strip_prefix("//!") {
                        let rest = rest.strip_prefix(' ').unwrap_or(rest);
                        lines.push(rest.trim_end().to_string());
                    }
                }
                "block_comment" => {
                    let t = self.text(n);
                    if t.starts_with("/*!") {
                        let body = t.trim_start_matches("/*!").trim_end_matches("*/");
                        for l in body.lines() {
                            lines.push(l.trim().trim_start_matches('*').trim().to_string());
                        }
                    }
                }
                "inner_attribute_item" => {}
                _ => break,
            }
        }
        summarize_doc(&lines.join("\n"))
    }

    /// Leftmost identifier of a scoped path (`a::b::c` -> `a`).
    fn path_root(&self, node: Node) -> Option<String> {
        let mut n = node;
        while let Some(p) = n.child_by_field_name("path") {
            n = p;
        }
        (n.kind() == "identifier").then(|| self.text(n).to_string())
    }

    /// Crate roots imported by a `use` argument.
    fn use_roots(&self, node: Node, out: &mut BTreeSet<String>) {
        match node.kind() {
            "identifier" => {
                out.insert(self.text(node).to_string());
            }
            "scoped_identifier" => {
                out.extend(self.path_root(node));
            }
            "scoped_use_list" => {
                if let Some(p) = node.child_by_field_name("path") {
                    self.use_roots(p, out);
                }
            }
            "use_list" => {
                let mut c = node.walk();
                let kids: Vec<Node> = node.named_children(&mut c).collect();
                for k in kids {
                    self.use_roots(k, out);
                }
            }
            "use_as_clause" => {
                if let Some(p) = node.child_by_field_name("path") {
                    self.use_roots(p, out);
                }
            }
            "use_wildcard" => {
                if let Some(first) = node.named_child(0) {
                    self.use_roots(first, out);
                }
            }
            _ => {}
        }
    }

    /// Collects every path root used anywhere in the file (iterative walk, no recursion limit).
    fn collect_refs(&self, root: Node, out: &mut BTreeSet<String>) {
        let mut cursor = root.walk();
        loop {
            let node = cursor.node();
            match node.kind() {
                "scoped_identifier" | "scoped_type_identifier" => {
                    out.extend(self.path_root(node));
                }
                "use_declaration" => {
                    if let Some(arg) = node.child_by_field_name("argument") {
                        self.use_roots(arg, out);
                    }
                }
                "extern_crate_declaration" => {
                    if let Some(n) = self.field_text(node, "name") {
                        out.insert(n);
                    }
                }
                // macro / attribute arguments are plain token trees: `serde_json::json!`-like
                // paths appear there as `identifier` followed by `::`
                "identifier" => {
                    let in_tokens = node.parent().is_some_and(|p| p.kind() == "token_tree");
                    let before_colons = node.next_sibling().is_some_and(|n| n.kind() == "::");
                    if in_tokens && before_colons {
                        out.insert(self.text(node).to_string());
                    }
                }
                _ => {}
            }

            if cursor.goto_first_child() {
                continue;
            }
            loop {
                if cursor.goto_next_sibling() {
                    break;
                }
                if !cursor.goto_parent() {
                    return;
                }
            }
        }
    }

    fn struct_members(&self, node: Node) -> Vec<String> {
        let Some(body) = node.child_by_field_name("body") else {
            return Vec::new();
        };
        match body.kind() {
            "field_declaration_list" => {
                let mut c = body.walk();
                let kids: Vec<Node> = body.children(&mut c).collect();
                kids.into_iter()
                    .filter(|k| k.kind() == "field_declaration")
                    .map(|k| {
                        let name = self.field_text(k, "name").unwrap_or_default();
                        let ty = self.field_text(k, "type").unwrap_or_default();
                        let vis = self.vis(k);
                        let base = format!("{name}: {ty}");
                        trunc(if vis.is_empty() { base } else { format!("{vis} {base}") }, 80)
                    })
                    .collect()
            }
            "ordered_field_declaration_list" => vec![trunc(collapse(self.text(body)), 120)],
            _ => Vec::new(),
        }
    }

    fn enum_variants(&self, node: Node) -> Vec<String> {
        let Some(body) = node.child_by_field_name("body") else {
            return Vec::new();
        };
        let mut c = body.walk();
        let kids: Vec<Node> = body.children(&mut c).collect();
        kids.into_iter()
            .filter(|k| k.kind() == "enum_variant")
            .map(|k| trunc(collapse(self.text(k)), 80))
            .collect()
    }

    /// Collects call targets and cheap code-smell counters from a function body.
    fn collect(&self, node: Node, calls: &mut BTreeSet<String>, counts: &mut Counts) {
        match node.kind() {
            "call_expression" => {
                if let Some(f) = node.child_by_field_name("function") {
                    let name = if f.kind() == "field_expression" {
                        let field = self.field_text(f, "field").unwrap_or_default();
                        let value = self.field_text(f, "value").unwrap_or_default();
                        match field.as_str() {
                            "unwrap" | "expect" | "unwrap_err" | "expect_err" => counts.unwraps += 1,
                            "clone" => counts.clones += 1,
                            _ => {}
                        }
                        if value == "self" {
                            format!("self.{field}")
                        } else {
                            format!(".{field}")
                        }
                    } else {
                        trunc(collapse(self.text(f)), 80)
                    };
                    if !is_noise(&name) {
                        calls.insert(name);
                    }
                }
            }
            "macro_invocation" => {
                if let Some(m) = self.field_text(node, "macro") {
                    let base = m.rsplit("::").next().unwrap_or("");
                    if matches!(base, "panic" | "todo" | "unimplemented" | "unreachable") {
                        counts.panics += 1;
                    }
                }
            }
            _ => {}
        }

        let mut c = node.walk();
        let kids: Vec<Node> = node.children(&mut c).collect();
        for k in kids {
            self.collect(k, calls, counts);
        }
    }
}

// ---------- module graph resolution ----------

/// Lexically normalizes a path (`a/b/../c` -> `a/c`) into a `/`-separated string.
fn normalize(p: &Path) -> String {
    let mut parts: Vec<String> = Vec::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                parts.pop();
            }
            Component::CurDir => {}
            other => parts.push(other.as_os_str().to_string_lossy().into_owned()),
        }
    }
    parts.join("/")
}

/// Resolves `mod name;` to a known file (rustc rules, including `#[path = "..."]`).
fn resolve_mod(
    file: &str,
    is_root: bool,
    decl: &ModDecl,
    known: &HashMap<String, FileSyntax>,
) -> Option<String> {
    let p = Path::new(file);
    let parent = p.parent().unwrap_or(Path::new(""));
    let fname = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
    let mod_rs = is_root || fname == "mod.rs";

    // directory used for children of this file
    let child_dir = if mod_rs {
        parent.to_path_buf()
    } else {
        parent.join(p.file_stem().unwrap_or_default())
    };

    if let Some(path) = &decl.path {
        // `#[path]` outside of inline modules is relative to the file's directory,
        // inside of inline modules it follows the usual module directory
        let mut dir = if decl.inline.is_empty() { parent.to_path_buf() } else { child_dir };
        for seg in &decl.inline {
            dir = dir.join(seg);
        }
        let c = normalize(&dir.join(path));
        return known.contains_key(&c).then_some(c);
    }

    let mut dir = child_dir;
    for seg in &decl.inline {
        dir = dir.join(seg);
    }
    let a = normalize(&dir.join(format!("{}.rs", decl.name)));
    let b = normalize(&dir.join(&decl.name).join("mod.rs"));
    [a, b].into_iter().find(|c| known.contains_key(c))
}

fn apply_filters(mut fs: FileSyntax, include_private: bool, include_calls: bool) -> FileSyntax {
    if !include_private {
        fs.symbols
            .retain(|s| !s.vis.is_empty() || s.kind == "impl");
    }
    if !include_calls {
        fs.symbols.iter_mut().for_each(|s| s.calls.clear());
    }
    fs
}

pub struct BuildOutput {
    pub crates: Vec<CrateSyntax>,
    /// Crate roots referenced by each package (all targets of every selected package).
    pub refs: HashMap<String, PackageRefs>,
}

/// Builds per-target file sets by following `mod` declarations from each target root.
///
/// `unread` holds the reason for every listed file that could not be read. Files that were read
/// but are not reachable from any target (e.g. because a root file is missing) are collected into
/// a trailing pseudo-crate with `kind == "unreached"`, so no data is hidden.
pub fn build_crates(
    ws: &Workspace,
    selected: &[(&PackageInfo, &TargetInfo)],
    syntaxes: &HashMap<String, FileSyntax>,
    unread: &HashMap<String, String>,
    include_private: bool,
    include_calls: bool,
) -> BuildOutput {
    let mut result = Vec::new();
    let mut reached: HashSet<String> = HashSet::new();
    let mut refs: HashMap<String, PackageRefs> = HashMap::new();

    // All targets of the selected packages are walked (so that a target filter does not turn the
    // files of the other targets into "unreached" ones), but only selected targets are reported.
    let pkg_names: HashSet<&str> = selected.iter().map(|(p, _)| p.name.as_str()).collect();
    let is_selected = |p: &PackageInfo, t: &TargetInfo| {
        selected
            .iter()
            .any(|(sp, st)| sp.name == p.name && st.name == t.name && st.kinds == t.kinds)
    };

    for (pkg, target) in ws
        .packages
        .iter()
        .filter(|p| pkg_names.contains(p.name.as_str()))
        .flat_map(|p| p.targets.iter().map(move |t| (p, t)))
    {
        let report = is_selected(pkg, target);
        let root_file = io::rel_path(&ws.root, &target.src_path);
        let mut files = Vec::new();
        let mut problems = Vec::new();
        let mut seen = HashSet::new();
        let mut queue = VecDeque::from([(root_file, true)]);

        while let Some((path, is_root)) = queue.pop_front() {
            if !seen.insert(path.clone()) {
                continue;
            }
            let Some(fs) = syntaxes.get(&path) else {
                let reason = unread
                    .get(&path)
                    .map(String::as_str)
                    .unwrap_or("not found among the scanned files (missing, ignored directory or larger than the size limit)");
                problems.push(format!("`{path}`: {reason}"));
                continue;
            };
            if let Some(e) = &fs.error {
                problems.push(format!("`{path}`: {e}"));
            }
            for d in &fs.ext_mods {
                match resolve_mod(&path, is_root, d, syntaxes) {
                    Some(child) => queue.push_back((child, false)),
                    None => problems.push(format!("`{path}`: `mod {};` — file not found", d.name)),
                }
            }

            reached.insert(path.clone());
            let bucket = refs.entry(pkg.name.clone()).or_default();
            let set = if target.kinds.iter().any(|k| matches!(k.as_str(), "test" | "example" | "bench")) {
                &mut bucket.tests
            } else if target.kinds.iter().any(|k| k == "custom-build") {
                &mut bucket.build
            } else {
                &mut bucket.runtime
            };
            set.extend(fs.crate_refs.iter().cloned());
            files.push(apply_filters(fs.clone(), include_private, include_calls));
        }

        if report {
            result.push(CrateSyntax {
                package: pkg.name.clone(),
                target: target.name.clone(),
                kind: target.kinds.join("+"),
                files,
                problems,
            });
        }
    }

    // files that were read but are not part of any target's module tree
    // (files whose name starts with `_` are considered intentionally detached)
    let mut orphans: Vec<&FileSyntax> = syntaxes
        .values()
        .filter(|f| !reached.contains(&f.path))
        .filter(|f| {
            !Path::new(&f.path)
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with('_'))
        })
        .collect();
    orphans.sort_by(|a, b| a.path.cmp(&b.path));
    if !orphans.is_empty() {
        result.push(CrateSyntax {
            package: "(unreached)".into(),
            target: "-".into(),
            kind: "unreached".into(),
            files: orphans
                .into_iter()
                .map(|f| apply_filters(f.clone(), include_private, include_calls))
                .collect(),
            problems: vec![
                "These files are not declared by any `mod` reachable from a target root (dead code, a missing root file, `include!`, ...)."
                    .to_string(),
            ],
        });
    }
    BuildOutput {
        crates: result,
        refs,
    }
}

/// Files without duplicates (one file may belong to several targets).
pub fn unique_files(crates: &[CrateSyntax]) -> Vec<&FileSyntax> {
    let mut seen = HashSet::new();
    crates
        .iter()
        .flat_map(|c| c.files.iter())
        .filter(|f| seen.insert(f.path.clone()))
        .collect()
}

// ---------- rendering ----------

fn list_tail(more: usize, sep: &str) -> String {
    if more > 0 {
        format!("{sep}… (+{more})")
    } else {
        String::new()
    }
}

/// Max calls listed per function.
const MAX_CALLS: usize = 12;

fn take_n<'a>(v: Vec<&'a str>, left: &mut usize) -> Vec<&'a str> {
    let n = v.len().min(*left);
    *left -= n;
    v.into_iter().take(n).collect()
}

/// Compact call list: free/path calls first, then `self.{..}` methods, then `.{..}` methods.
/// `foo, Type::new; self.{a, b}; .{draw, push_event} (+3)`
fn format_calls(calls: &[String], limit: usize) -> String {
    let mut paths: Vec<&str> = Vec::new();
    let mut own: Vec<&str> = Vec::new();
    let mut methods: Vec<&str> = Vec::new();
    for c in calls {
        if let Some(m) = c.strip_prefix("self.") {
            own.push(m);
        } else if let Some(m) = c.strip_prefix('.') {
            methods.push(m);
        } else {
            paths.push(c);
        }
    }

    let total = paths.len() + own.len() + methods.len();
    let mut left = limit;
    let paths = take_n(paths, &mut left);
    let own = take_n(own, &mut left);
    let methods = take_n(methods, &mut left);

    let group = |prefix: &str, v: &[&str]| -> Option<String> {
        match v.len() {
            0 => None,
            1 => Some(format!("{prefix}{}", v[0])),
            _ => Some(format!("{prefix}{{{}}}", v.join(", "))),
        }
    };
    let mut parts: Vec<String> = Vec::new();
    if !paths.is_empty() {
        parts.push(paths.join(", "));
    }
    parts.extend(group("self.", &own));
    parts.extend(group(".", &methods));

    let shown = paths.len() + own.len() + methods.len();
    let mut out = parts.join("; ");
    if total > shown {
        out.push_str(&format!(" (+{})", total - shown));
    }
    out
}

fn render_file(md: &mut String, f: &FileSyntax, max_items: usize) {
    let _ = writeln!(md, "\n### `{}`", f.path);
    if let Some(d) = &f.doc {
        let _ = writeln!(md, "> {d}");
    }
    if !f.mods.is_empty() {
        let _ = writeln!(md, "- mods: {}", f.mods.join(", "));
    }
    if !f.uses.is_empty() {
        let shown: Vec<&str> = f.uses.iter().take(max_items).map(|u| u.path.as_str()).collect();
        let tail = list_tail(f.uses.len().saturating_sub(max_items), " ");
        let _ = writeln!(md, "- use: {}{}", shown.join("; "), tail);
    }
    for s in &f.symbols {
        let indent = if s.impl_of.is_some() { "  " } else { "" };
        let size = if s.kind == "fn" {
            format!(" ({} lines)", s.size)
        } else {
            String::new()
        };
        let doc = s.doc.as_deref().map(|d| format!(" — {d}")).unwrap_or_default();
        let _ = writeln!(
            md,
            "{indent}- L{}-{}{size} `{}`{doc}",
            s.start_line, s.end_line, s.signature
        );

        if !s.members.is_empty() {
            let label = if s.kind == "enum" { "variants" } else { "fields" };
            let shown: Vec<&str> = s.members.iter().take(12).map(String::as_str).collect();
            let tail = list_tail(s.members.len().saturating_sub(12), ", ");
            let _ = writeln!(md, "{indent}  - {label}: {}{}", shown.join(", "), tail);
        }
        if !s.calls.is_empty() {
            let _ = writeln!(md, "{indent}  - calls: {}", format_calls(&s.calls, MAX_CALLS));
        }
    }
}

/// Renders `syntax.md`.
pub fn render(crates: &[CrateSyntax], max_items: usize) -> String {
    let mut md = String::from("# Syntax skeleton (tree-sitter)\n\n");

    for c in crates {
        if c.kind == "unreached" {
            let _ = writeln!(md, "## Files not reachable from any target\n");
        } else {
            let _ = writeln!(md, "## `{}` · {} `{}`\n", c.package, c.kind, c.target);
        }
        for p in &c.problems {
            let _ = writeln!(md, "> ⚠ {p}");
        }
        for f in &c.files {
            render_file(&mut md, f, max_items);
        }
        md.push('\n');
    }
    md
}
