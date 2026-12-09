use std::{collections::BTreeSet, path::PathBuf};

// ---------- stage 1: cargo ----------

#[derive(Debug, Clone)]
pub struct TargetInfo {
    pub name: String,
    pub kinds: Vec<String>,
    pub crate_types: Vec<String>,
    pub src_path: String,
}

#[derive(Debug, Clone)]
pub struct DepInfo {
    pub name: String,
    pub req: String,
    /// normal | dev | build
    pub kind: String,
    pub optional: bool,
    pub workspace_internal: bool,
    /// Explicitly enabled features of the dependency.
    pub features: Vec<String>,
    /// `cfg(...)` / target triple restriction.
    pub target: Option<String>,
    /// Local path (relative to the workspace root) for path dependencies.
    pub path: Option<String>,
    /// Name in `[dependencies]` if the crate is renamed.
    pub rename: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PackageInfo {
    pub name: String,
    pub version: String,
    /// Absolute manifest path (as reported by cargo).
    pub manifest_path: String,
    /// Package directory relative to the workspace root (`.` for the root package).
    pub dir: String,
    pub description: Option<String>,
    pub edition: Option<String>,
    pub license: Option<String>,
    pub authors: Vec<String>,
    pub repository: Option<String>,
    pub homepage: Option<String>,
    pub documentation: Option<String>,
    pub readme: Option<String>,
    pub rust_version: Option<String>,
    pub keywords: Vec<String>,
    pub categories: Vec<String>,
    /// `Some([])` = `publish = false`; `Some(list)` = allowed registries; `None` = unrestricted.
    pub publish: Option<Vec<String>>,
    pub default_run: Option<String>,
    pub links: Option<String>,
    /// Feature name -> what it enables.
    pub features: Vec<(String, Vec<String>)>,
    pub targets: Vec<TargetInfo>,
    pub dependencies: Vec<DepInfo>,
}

#[derive(Debug, Clone)]
pub struct Workspace {
    pub root: PathBuf,
    pub packages: Vec<PackageInfo>,
    /// Packages dropped from the analysis because their directory is listed in `.gitignore`.
    pub ignored: Vec<String>,
}

// ---------- stage 2: tree-sitter ----------

/// `mod name;` declaration whose file still has to be resolved.
/// `inline` is the chain of enclosing inline modules (`mod a { mod b; }` -> `["a"]`).
#[derive(Debug, Clone)]
pub struct ModDecl {
    pub name: String,
    pub inline: Vec<String>,
    /// Value of `#[path = "..."]`, if present.
    pub path: Option<String>,
}

#[derive(Debug, Clone)]
pub struct UseItem {
    pub path: String,
    pub vis: String,
}

#[derive(Debug, Clone)]
pub struct Symbol {
    /// fn | struct | enum | trait | type | union | const | static | impl | macro
    pub kind: String,
    pub name: String,
    pub vis: String,
    pub modifiers: Vec<String>,
    pub signature: String,
    /// First paragraph of the `///` doc comment, flattened to one line.
    pub doc: Option<String>,
    pub start_line: usize,
    pub end_line: usize,
    pub size: usize,
    /// For methods: the type (or trait) they are declared in.
    pub impl_of: Option<String>,
    /// For `impl Trait for Type`: the trait name.
    pub trait_impl: Option<String>,
    pub calls: Vec<String>,
    /// Struct/union fields or enum variants (compact, truncated).
    pub members: Vec<String>,
    /// `.unwrap()` / `.expect()` calls inside the body.
    pub unwraps: usize,
    pub clones: usize,
    /// `panic!` / `todo!` / `unimplemented!` / `unreachable!` inside the body.
    pub panics: usize,
}

#[derive(Debug, Clone)]
pub struct FileSyntax {
    /// Path relative to the workspace root (forward slashes).
    pub path: String,
    /// First paragraph of the file's `//!` module documentation.
    pub doc: Option<String>,
    pub mods: Vec<String>,
    pub ext_mods: Vec<ModDecl>,
    pub uses: Vec<UseItem>,
    pub symbols: Vec<Symbol>,
    /// Lowercase path roots used in the file (`tokio::spawn` -> `tokio`, `use serde::..` -> `serde`).
    /// Used to find unused dependencies.
    pub crate_refs: Vec<String>,
    pub error: Option<String>,
}

/// Crate roots referenced by the files of one package, split by the kind of target.
#[derive(Debug, Clone, Default)]
pub struct PackageRefs {
    /// lib / bin / proc-macro / cdylib ...
    pub runtime: BTreeSet<String>,
    /// test / example / bench
    pub tests: BTreeSet<String>,
    /// build.rs
    pub build: BTreeSet<String>,
}

#[derive(Debug, Clone)]
pub struct CrateSyntax {
    pub package: String,
    pub target: String,
    pub kind: String,
    pub files: Vec<FileSyntax>,
    /// Unresolved `mod foo;`, unreadable files, parse failures.
    pub problems: Vec<String>,
}

// ---------- stage 3: compiler diagnostics ----------

#[derive(Debug, Clone)]
pub struct Diag {
    pub file: String,
    pub line: u32,
    pub col: u32,
    /// error | warning
    pub level: String,
    pub code: String,
    pub message: String,
    /// First `help:` hint of the compiler / clippy.
    pub help: Option<String>,
    /// The compiler offers a machine-applicable fix (`cargo fix` / `clippy --fix`).
    pub autofix: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Findings {
    pub ran: bool,
    pub note: Option<String>,
    pub diagnostics: Vec<Diag>,
}

impl Findings {
    pub fn skipped() -> Self {
        Self {
            ran: false,
            note: Some("compiler analysis is disabled (analyzer = off).".into()),
            diagnostics: vec![],
        }
    }

    pub fn unavailable(note: String) -> Self {
        Self {
            ran: false,
            note: Some(note),
            diagnostics: vec![],
        }
    }
}

// ---------- housekeeping ----------

#[derive(Debug, Clone)]
pub struct DepFinding {
    pub package: String,
    /// Name as declared in the manifest.
    pub name: String,
    /// normal | dev | build
    pub kind: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default)]
pub struct Unused {
    pub deps: Vec<DepFinding>,
    /// `.rs` files that are not declared by any `mod` of any target.
    pub files: Vec<String>,
}
