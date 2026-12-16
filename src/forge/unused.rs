//! Housekeeping checks that need no compiler:
//!   * unused source files and modules: `.rs` files that no `mod` declaration (starting from the
//!     targets of the workspace) reaches, and directories where no file is reachable at all;
//!   * missing modules: `mod name;` whose file does not exist;
//!   * unused dependencies: a dependency whose crate name never appears as a path root in the
//!     sources of its package (`use x::..`, `x::f()`, `x::m!`, `#[x::attr]`, `extern crate x`).
//!
//! Everything is text-based (comments are stripped by the lexer) and therefore heuristic.

use super::{
    project::{DepInfo, TargetInfo, Workspace},
    source,
};
use regex::Regex;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::LazyLock,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Runtime,
    Tests,
    Build,
}

fn kind_of(t: &TargetInfo) -> Kind {
    if t.has_kind("custom-build") {
        Kind::Build
    } else if t.has_kind("test") || t.has_kind("example") || t.has_kind("bench") {
        Kind::Tests
    } else {
        Kind::Runtime
    }
}

/// Crate roots referenced by the files of one package, split by the kind of target.
#[derive(Debug, Clone, Default)]
pub struct PackageRefs {
    pub runtime: BTreeSet<String>,
    pub tests: BTreeSet<String>,
    pub build: BTreeSet<String>,
}

impl PackageRefs {
    fn bucket(&mut self, k: Kind) -> &mut BTreeSet<String> {
        match k {
            Kind::Runtime => &mut self.runtime,
            Kind::Tests => &mut self.tests,
            Kind::Build => &mut self.build,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DepFinding {
    pub package: String,
    /// Name as declared in the manifest.
    pub name: String,
    /// normal | dev | build
    pub kind: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingMod {
    pub file: String,
    pub name: String,
}

#[derive(Debug, Clone, Default)]
pub struct UnusedReport {
    pub deps: Vec<DepFinding>,
    /// Unused files that are not covered by `dirs`.
    pub files: Vec<String>,
    /// Directories where no `.rs` file is reachable: `(directory, number of files)`.
    pub dirs: Vec<(String, usize)>,
    pub missing_mods: Vec<MissingMod>,
    /// Reachable files whose text was not available (too big or unreadable).
    pub unread: Vec<String>,
}

// ---------- path helpers ----------

fn dir_of(path: &str) -> &str {
    path.rsplit_once('/').map(|x| x.0).unwrap_or("")
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

/// Collapses `.` and `..` components.
pub fn normalize(path: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for c in path.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out.join("/")
}

/// Directory in which the `mod` declarations of `file` are resolved.
fn module_dir(file: &str, is_root: bool) -> String {
    let dir = dir_of(file);
    let name = file_name(file);
    if is_root || name == "mod.rs" {
        dir.to_string()
    } else {
        join(dir, name.strip_suffix(".rs").unwrap_or(name))
    }
}

// ---------- parsing ----------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModDecl {
    pub name: String,
    /// Enclosing inline modules (`mod a { mod b; }` -> `["a"]`).
    pub inline: Vec<String>,
    /// Value of `#[path = "..."]`.
    pub path: Option<String>,
}

#[derive(Debug, Default)]
pub struct Scan {
    pub mods: Vec<ModDecl>,
    /// Literal paths of `include!("...")`.
    pub includes: Vec<String>,
}

static MOD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bmod\s+([A-Za-z_][A-Za-z0-9_]*)\s*([;{])").expect("regex"));
static PATH_ATTR_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"#\[\s*path\s*=\s*"([^"]*)"\s*\]\s*(?:pub\s*(?:\([^)]*\))?\s*)?$"#).expect("regex")
});
static INCLUDE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\binclude!\s*\(\s*"([^"]+)"\s*\)"#).expect("regex"));
static ROOT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b([A-Za-z_][A-Za-z0-9_]*)\s*::").expect("regex"));
static EXTERN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:extern\s+crate|use)\s+([A-Za-z_][A-Za-z0-9_]*)\s*(?:;|as\b)").expect("regex")
});

/// Finds `mod` declarations (with the enclosing inline modules) and `include!` paths.
pub fn scan_mods(source: &str) -> Scan {
    // structure from the text without literals, `#[path]` values from the text with them;
    // both have the same byte offsets
    let blank = source::strip(source, true);
    let keep = source::strip(source, false);

    let mut delims: HashMap<usize, (String, u8, Option<String>)> = HashMap::new();
    for c in MOD_RE.captures_iter(&blank) {
        let whole = c.get(0).expect("match");
        let delim = c.get(2).expect("delimiter");
        let from = whole.start().saturating_sub(300);
        let before = (from..=whole.start())
            .find(|i| keep.is_char_boundary(*i))
            .map(|i| &keep[i..whole.start()])
            .unwrap_or("");
        let path = PATH_ATTR_RE.captures(before).map(|p| p[1].to_string());
        delims.insert(
            delim.start(),
            (c[1].to_string(), blank.as_bytes()[delim.start()], path),
        );
    }

    let mut scan = Scan::default();
    let mut stack: Vec<Option<String>> = Vec::new();
    for (i, b) in blank.bytes().enumerate() {
        match b {
            b'{' => match delims.get(&i) {
                Some((name, b'{', _)) => stack.push(Some(name.clone())),
                _ => stack.push(None),
            },
            b'}' => {
                stack.pop();
            }
            b';' => {
                if let Some((name, b';', path)) = delims.get(&i) {
                    scan.mods.push(ModDecl {
                        name: name.clone(),
                        inline: stack.iter().flatten().cloned().collect(),
                        path: path.clone(),
                    });
                }
            }
            _ => {}
        }
    }

    for c in INCLUDE_RE.captures_iter(&keep) {
        scan.includes.push(c[1].to_string());
    }
    scan
}

/// File of `m` declared in `file`; `exists` tells which files are in the project.
pub fn resolve_mod(
    file: &str,
    is_root: bool,
    m: &ModDecl,
    exists: &HashSet<String>,
) -> Option<String> {
    let mut base = module_dir(file, is_root);
    for c in &m.inline {
        base = join(&base, c);
    }

    if let Some(p) = &m.path {
        let start = if m.inline.is_empty() {
            dir_of(file).to_string()
        } else {
            base
        };
        let cand = normalize(&join(&start, p));
        return exists.contains(&cand).then_some(cand);
    }

    [
        join(&base, &format!("{}.rs", m.name)),
        join(&join(&base, &m.name), "mod.rs"),
    ]
    .into_iter()
    .find(|c| exists.contains(c))
}

/// Crate roots used in the code: `a::b` -> `a` (but not the `b` of `a::b::c`).
pub fn crate_refs(source: &str) -> BTreeSet<String> {
    let code = source::strip(source, false);
    let bytes = code.as_bytes();
    let mut out = BTreeSet::new();

    for c in ROOT_RE.captures_iter(&code) {
        let m = c.get(1).expect("ident");
        // a middle segment of a longer path: preceded by `::`
        let mut j = m.start();
        while j > 0 && bytes[j - 1].is_ascii_whitespace() {
            j -= 1;
        }
        if j >= 2 && &bytes[j - 2..j] == b"::" {
            continue;
        }
        // `foo.bar::<T>()` is a method call, not a path
        if j >= 1 && bytes[j - 1] == b'.' {
            continue;
        }
        out.insert(m.as_str().to_string());
    }
    for c in EXTERN_RE.captures_iter(&code) {
        out.insert(c[1].to_string());
    }
    for kw in ["self", "super", "crate", "Self"] {
        out.remove(kw);
    }
    out
}

// ---------- analysis ----------

/// Name under which the dependency is imported in the code.
fn import_name(d: &DepInfo) -> String {
    d.rename.as_deref().unwrap_or(&d.name).replace('-', "_")
}

fn is_under(path: &str, dir: &str) -> bool {
    path.strip_prefix(dir).is_some_and(|r| r.starts_with('/'))
}

/// `known`: every `.rs` file of the project; `texts`: the ones that were read;
/// `foreign_dirs`: directories with their own `Cargo.toml` that are not workspace members.
pub fn analyze(
    ws: &Workspace,
    known: &HashSet<String>,
    texts: &HashMap<String, String>,
    foreign_dirs: &[String],
) -> UnusedReport {
    let mut report = UnusedReport::default();
    let mut reached: HashSet<String> = HashSet::new();
    let mut visited: HashSet<(String, Kind)> = HashSet::new();
    let mut refs: HashMap<String, PackageRefs> = HashMap::new();
    let mut unread: BTreeSet<String> = BTreeSet::new();

    for pkg in &ws.packages {
        for t in &pkg.targets {
            let kind = kind_of(t);
            let mut stack: Vec<(String, bool)> = vec![(t.src_path.clone(), true)];

            while let Some((file, is_root)) = stack.pop() {
                if !visited.insert((file.clone(), kind)) {
                    continue;
                }
                reached.insert(file.clone());

                let Some(text) = texts.get(&file) else {
                    if known.contains(&file) {
                        unread.insert(file);
                    }
                    continue;
                };

                refs.entry(pkg.name.clone())
                    .or_default()
                    .bucket(kind)
                    .extend(crate_refs(text));

                let scan = scan_mods(text);
                for m in &scan.mods {
                    match resolve_mod(&file, is_root, m, known) {
                        Some(p) => stack.push((p, false)),
                        None => {
                            let miss = MissingMod {
                                file: file.clone(),
                                name: m.name.clone(),
                            };
                            if !report.missing_mods.contains(&miss) {
                                report.missing_mods.push(miss);
                            }
                        }
                    }
                }
                for inc in &scan.includes {
                    let p = normalize(&join(dir_of(&file), inc));
                    if known.contains(&p) {
                        stack.push((p, false));
                    }
                }
            }
        }
    }
    report.unread = unread.into_iter().collect();

    // ---- unused files and directories ----
    let candidates: BTreeSet<&String> = known
        .iter()
        .filter(|p| !file_name(p).starts_with('_'))
        .filter(|p| !foreign_dirs.iter().any(|d| is_under(p, d)))
        .collect();
    let unused: BTreeSet<&String> = candidates
        .iter()
        .copied()
        .filter(|p| !reached.contains(*p))
        .collect();

    let mut dead_dirs: BTreeSet<String> = BTreeSet::new();
    for f in &unused {
        let comps: Vec<&str> = f.split('/').collect();
        for k in 1..comps.len() {
            let dir = comps[..k].join("/");
            let under: Vec<&&String> = candidates.iter().filter(|p| is_under(p, &dir)).collect();
            if under.len() >= 2 && under.iter().all(|p| unused.contains(**p)) {
                dead_dirs.insert(dir);
                break;
            }
        }
    }
    for d in &dead_dirs {
        let n = candidates.iter().filter(|p| is_under(p, d)).count();
        report.dirs.push((d.clone(), n));
    }
    report.files = unused
        .iter()
        .filter(|f| !dead_dirs.iter().any(|d| is_under(f, d)))
        .map(|f| (*f).clone())
        .collect();

    // ---- unused dependencies ----
    for pkg in &ws.packages {
        let Some(r) = refs.get(&pkg.name) else {
            continue;
        };
        for d in &pkg.dependencies {
            let name = import_name(d);
            let (in_runtime, in_tests, in_build) = (
                r.runtime.contains(&name),
                r.tests.contains(&name),
                r.build.contains(&name),
            );

            let reason = match d.kind.as_str() {
                "dev" => {
                    // inline `#[cfg(test)]` modules live in runtime files
                    if in_runtime || in_tests {
                        continue;
                    }
                    "never referenced in the sources: remove from [dev-dependencies]"
                }
                "build" => {
                    if in_build {
                        continue;
                    }
                    "never referenced in build.rs: remove from [build-dependencies]"
                }
                _ => {
                    if in_runtime {
                        continue;
                    }
                    if in_tests {
                        "only used by tests/examples/benches: consider moving to [dev-dependencies]"
                    } else if in_build {
                        "only used by build.rs: consider moving to [build-dependencies]"
                    } else {
                        "never referenced in the sources: remove from [dependencies]"
                    }
                }
            };
            report.deps.push(DepFinding {
                package: pkg.name.clone(),
                name: d.name.clone(),
                kind: d.kind.clone(),
                reason: reason.to_string(),
            });
        }
    }
    report
}
