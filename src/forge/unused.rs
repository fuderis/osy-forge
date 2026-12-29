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
use macron::re;
use regex::Regex;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::LazyLock,
};

static MOD_RE: LazyLock<Regex> =
    LazyLock::new(|| re!(r"\bmod\s+([A-Za-z_][A-Za-z0-9_]*)\s*([;{{])"));
static PATH_ATTR_RE: LazyLock<Regex> =
    LazyLock::new(|| re!(r#"#\[\s*path\s*=\s*"([^"]*)"\s*\]\s*(?:pub\s*(?:\([^)]*\))?\s*)?$"#));
static INCLUDE_RE: LazyLock<Regex> = LazyLock::new(|| re!(r#"\binclude!\s*\(\s*"([^"]+)"\s*\)"#));
static ROOT_RE: LazyLock<Regex> = LazyLock::new(|| re!(r"\b([A-Za-z_][A-Za-z0-9_]*)\s*::"));
static EXTERN_RE: LazyLock<Regex> =
    LazyLock::new(|| re!(r"\b(?:extern\s+crate|use)\s+([A-Za-z_][A-Za-z0-9_]*)\s*(?:;|as\b)"));

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Runtime,
    Tests,
    Build,
}

/// Crate roots referenced by the files of one package, split by the kind of target.
#[derive(Debug, Clone, Default)]
pub struct PackageRefs {
    /// Crates used by the code of the library and binaries.
    pub runtime: BTreeSet<String>,
    /// Crates used by tests, examples and benches.
    pub tests: BTreeSet<String>,
    /// Crates used by the build script.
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

/// A dependency that looks unused or misplaced.
#[derive(Debug, Clone)]
pub struct DepFinding {
    /// Package that declares the dependency.
    pub package: String,
    /// Name as declared in the manifest.
    pub name: String,
    /// normal | dev | build
    pub kind: String,
    /// What is wrong with the dependency.
    pub reason: String,
}

/// A `mod` declaration without a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingMod {
    /// File with the declaration.
    pub file: String,
    /// Name of the module.
    pub name: String,
}

/// Unused code of a project.
#[derive(Debug, Clone, Default)]
pub struct UnusedReport {
    /// Findings about dependencies.
    pub deps: Vec<DepFinding>,
    /// Unused files that are not covered by `dirs`.
    pub files: Vec<String>,
    /// Directories where no `.rs` file is reachable: `(directory, number of files)`.
    pub dirs: Vec<(String, usize)>,
    /// Declarations without a file.
    pub missing_mods: Vec<MissingMod>,
    /// Reachable files whose text was not available (too big or unreadable).
    pub unread: Vec<String>,
}

/// A `mod name;` declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModDecl {
    /// Name of the module.
    pub name: String,
    /// Enclosing inline modules (`mod a { mod b; }` -> `["a"]`).
    pub inline: Vec<String>,
    /// Value of `#[path = "..."]`.
    pub path: Option<String>,
}

/// What the text of a file says about other files.
#[derive(Debug, Default)]
pub struct Scan {
    /// Declarations of modules in separate files.
    pub mods: Vec<ModDecl>,
    /// Literal paths of `include!("...")`.
    pub includes: Vec<String>,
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

/// Finds `mod` declarations (with the enclosing inline modules) and `include!` paths.
pub fn scan_mods(source: &str) -> Scan {
    // structure from the text without literals, `#[path]` values from the text with them;
    // both have the same byte offsets
    let blank = source::strip(source, true);
    let keep = source::strip(source, false);

    let mut delims: HashMap<usize, (String, u8, Option<String>)> = HashMap::new();
    for c in MOD_RE.captures_iter(&blank) {
        let (Some(whole), Some(delim)) = (c.get(0), c.get(2)) else {
            continue;
        };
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
        let Some(m) = c.get(1) else {
            continue;
        };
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

#[cfg(test)]
mod tests {
    use crate::forge::project;
    use crate::forge::unused::{ModDecl, analyze, crate_refs, normalize, resolve_mod, scan_mods};
    use std::{
        collections::{HashMap, HashSet},
        path::Path,
    };

    fn set(items: &[&str]) -> HashSet<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    fn md(name: &str, inline: &[&str], path: Option<&str>) -> ModDecl {
        ModDecl {
            name: name.into(),
            inline: inline.iter().map(|s| s.to_string()).collect(),
            path: path.map(String::from),
        }
    }

    // ---------- scanning ----------

    #[test]
    fn finds_declarations_and_ignores_comments_and_strings() {
        let src = r#"
        // pub mod commented;
        /* mod block; */
        pub mod a;
        pub(crate) mod b;
        let s = "mod in_string;";
        mod c { mod d; }
        mod e;
    "#;
        let scan = scan_mods(src);
        let got: Vec<(String, Vec<String>)> = scan
            .mods
            .iter()
            .map(|m| (m.name.clone(), m.inline.clone()))
            .collect();
        assert_eq!(
            got,
            [
                ("a".into(), vec![]),
                ("b".into(), vec![]),
                ("d".into(), vec!["c".to_string()]),
                ("e".into(), vec![]),
            ]
        );
    }

    #[test]
    fn a_brace_in_a_string_does_not_break_nesting() {
        let src = "fn f() { let s = \"{\"; }\nmod after;\n";
        let scan = scan_mods(src);
        assert_eq!(scan.mods.len(), 1);
        assert!(scan.mods[0].inline.is_empty());
    }

    #[test]
    fn path_attribute_and_include() {
        let src = "#[path = \"gen/x.rs\"]\nmod x;\n#[path=\"y.rs\"] pub mod y;\nconst S: &str = include!(\"data.rs\");\n#[cfg(test)]\nmod tests;\n";
        let scan = scan_mods(src);
        assert_eq!(scan.mods[0], md("x", &[], Some("gen/x.rs")));
        assert_eq!(scan.mods[1], md("y", &[], Some("y.rs")));
        assert_eq!(scan.mods[2], md("tests", &[], None));
        assert_eq!(scan.includes, ["data.rs"]);
    }

    // ---------- resolving ----------

    #[test]
    fn resolves_like_rustc() {
        let known = set(&[
            "src/main.rs",
            "src/foo.rs",
            "src/foo/bar.rs",
            "src/baz/mod.rs",
            "src/baz/deep.rs",
            "src/a/b.rs",
            "src/gen/x.rs",
        ]);
        // root file: modules next to it
        assert_eq!(
            resolve_mod("src/main.rs", true, &md("foo", &[], None), &known).as_deref(),
            Some("src/foo.rs")
        );
        assert_eq!(
            resolve_mod("src/main.rs", true, &md("baz", &[], None), &known).as_deref(),
            Some("src/baz/mod.rs")
        );
        // non-mod-rs file: modules in a directory named after it
        assert_eq!(
            resolve_mod("src/foo.rs", false, &md("bar", &[], None), &known).as_deref(),
            Some("src/foo/bar.rs")
        );
        // mod.rs: modules next to it
        assert_eq!(
            resolve_mod("src/baz/mod.rs", false, &md("deep", &[], None), &known).as_deref(),
            Some("src/baz/deep.rs")
        );
        // inline module adds a directory level
        assert_eq!(
            resolve_mod("src/main.rs", true, &md("b", &["a"], None), &known).as_deref(),
            Some("src/a/b.rs")
        );
        // #[path] is relative to the directory of the file
        assert_eq!(
            resolve_mod("src/main.rs", true, &md("x", &[], Some("gen/x.rs")), &known).as_deref(),
            Some("src/gen/x.rs")
        );
        // nothing there
        assert_eq!(
            resolve_mod("src/main.rs", true, &md("nope", &[], None), &known),
            None
        );
    }

    #[test]
    fn normalizes_paths() {
        assert_eq!(normalize("src/./a/../b.rs"), "src/b.rs");
        assert_eq!(normalize("./x.rs"), "x.rs");
    }

    // ---------- crate references ----------

    #[test]
    fn crate_roots_only() {
        let src = r#"
        use serde::{Deserialize, Serialize};
        // use ghost::Thing;
        extern crate legacy;
        use plain;
        #[tokio::main]
        async fn main() { let x = regex::Regex::new("a").unwrap(); let y = crate::util::f(); self::g(); }
        fn t<T: std::fmt::Debug>() { v.collect::<Vec<_>>(); }
    "#;
        let refs = crate_refs(src);
        for expected in ["serde", "tokio", "regex", "std", "legacy", "plain"] {
            assert!(refs.contains(expected), "{expected} in {refs:?}");
        }
        // middle segments, comments, keywords and method turbofish are not roots
        for absent in ["ghost", "Regex", "util", "fmt", "crate", "self", "collect"] {
            assert!(!refs.contains(absent), "{absent} in {refs:?}");
        }
    }

    // ---------- the whole analysis ----------

    fn workspace() -> project::Workspace {
        let json = r#"{
      "workspace_root": "/p",
      "workspace_members": ["a 0.1.0 (x)"],
      "packages": [{
        "id": "a 0.1.0 (x)", "name": "a", "version": "0.1.0", "manifest_path": "/p/Cargo.toml",
        "targets": [
          {"name": "a", "kind": ["bin"], "crate_types": ["bin"], "src_path": "/p/src/main.rs"},
          {"name": "it", "kind": ["test"], "crate_types": ["bin"], "src_path": "/p/tests/it.rs"},
          {"name": "build-script-build", "kind": ["custom-build"], "crate_types": ["bin"], "src_path": "/p/build.rs"}
        ],
        "dependencies": [
          {"name": "serde", "req": "1", "kind": null, "optional": false, "features": [], "target": null, "rename": null, "path": null},
          {"name": "rand", "req": "1", "kind": null, "optional": false, "features": [], "target": null, "rename": null, "path": null},
          {"name": "regex", "req": "1", "kind": null, "optional": false, "features": [], "target": null, "rename": null, "path": null},
          {"name": "tempfile", "req": "1", "kind": "dev", "optional": false, "features": [], "target": null, "rename": null, "path": null},
          {"name": "cc", "req": "1", "kind": "build", "optional": false, "features": [], "target": null, "rename": null, "path": null},
          {"name": "serde-json", "req": "1", "kind": null, "optional": false, "features": [], "target": null, "rename": "sj", "path": null}
        ],
        "features": {}
      }]
    }"#;
        project::parse_metadata(json, Path::new("/p")).unwrap()
    }

    #[test]
    fn full_analysis() {
        let texts: HashMap<String, String> = [
        ("src/main.rs", "// mod fluor;\nmod used;\nmod missing;\nuse serde::Serialize;\nfn main() { sj::x(); }\n"),
        ("src/used.rs", "pub mod inner;\n"),
        ("src/used/inner.rs", "// leaf\n"),
        ("src/old.rs", "fn dead() {}\n"),
        ("src/_wip.rs", "fn wip() {}\n"),
        ("src/fluor/mod.rs", "mod a;\n"),
        ("src/fluor/a.rs", "fn a() {}\n"),
        ("tests/it.rs", "use regex::Regex;\nmod common;\n"),
        ("tests/common/mod.rs", "pub fn x() {}\n"),
        ("tests/orphan/helper.rs", "x\n"),
        ("build.rs", "fn main() {}\n"),
        ("vendor/sub/src/lib.rs", "fn v() {}\n"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
        let known: HashSet<String> = texts.keys().cloned().collect();

        let r = analyze(&workspace(), &known, &texts, &["vendor/sub".to_string()]);

        // unused directory and file
        assert_eq!(r.dirs, [("src/fluor".to_string(), 2)]);
        assert_eq!(r.files, ["src/old.rs", "tests/orphan/helper.rs"]);
        // `_wip.rs` is skipped on purpose, the foreign crate is not reported
        assert!(
            !r.files
                .iter()
                .any(|f| f.contains("_wip") || f.contains("vendor"))
        );

        // `mod missing;` has no file; `mod fluor;` is commented out so it is not "missing"
        assert_eq!(r.missing_mods.len(), 1);
        assert_eq!(r.missing_mods[0].name, "missing");
        assert_eq!(r.missing_mods[0].file, "src/main.rs");

        // dependencies
        let deps: Vec<(&str, &str)> = r
            .deps
            .iter()
            .map(|d| (d.name.as_str(), d.reason.split(':').next().unwrap()))
            .collect();
        assert!(
            deps.contains(&("rand", "never referenced in the sources")),
            "{deps:?}"
        );
        assert!(
            deps.contains(&("regex", "only used by tests/examples/benches")),
            "{deps:?}"
        );
        assert!(
            deps.contains(&("tempfile", "never referenced in the sources")),
            "{deps:?}"
        );
        assert!(
            deps.contains(&("cc", "never referenced in build.rs")),
            "{deps:?}"
        );
        // used: serde (runtime), serde-json via its rename `sj`
        assert!(
            !deps.iter().any(|d| d.0 == "serde" || d.0 == "serde-json"),
            "{deps:?}"
        );
    }

    #[test]
    fn unreadable_files_are_reported_not_guessed() {
        let texts: HashMap<String, String> =
            [("src/main.rs".to_string(), "mod big;\n".to_string())]
                .into_iter()
                .collect();
        let known = set(&["src/main.rs", "src/big.rs"]);
        let r = analyze(&workspace(), &known, &texts, &[]);
        assert_eq!(r.unread, ["src/big.rs"]);
        // a file that is reached but not read is not "unused"
        assert!(!r.files.contains(&"src/big.rs".to_string()));
    }
}
