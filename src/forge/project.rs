//! The project model: the cargo workspace (`cargo metadata` -> packages, targets, dependencies,
//! features, rendered for `project-tree.md`) and the own `.gitignore` matcher that decides which
//! files belong to the project at all.

use serde_json::Value;
use std::{
    collections::HashSet,
    fmt::Write,
    path::{Path, PathBuf},
};

/// Reports of the skill are written here, relative to the project root.
pub const OUT_DIR: &str = "docs/forge";

/// A target of a package: library, binary, test, example or bench.
#[derive(Debug, Clone)]
pub struct TargetInfo {
    /// Name of the target.
    pub name: String,
    /// Kinds reported by cargo (`lib`, `bin`, `test`...).
    pub kinds: Vec<String>,
    /// Crate types that the target is built into.
    pub crate_types: Vec<String>,
    /// Path relative to the project root (`/`-separated).
    pub src_path: String,
    /// `required-features` of the target.
    pub required_features: Vec<String>,
}

impl TargetInfo {
    /// Is the target of this kind?
    pub fn has_kind(&self, kind: &str) -> bool {
        self.kinds.iter().any(|k| k == kind)
    }
}

/// A dependency declared in a manifest.
#[derive(Debug, Clone)]
pub struct DepInfo {
    /// Name of the dependency.
    pub name: String,
    /// Version requirement.
    pub req: String,
    /// normal | dev | build
    pub kind: String,
    /// Whether it is enabled only by a feature.
    pub optional: bool,
    /// Whether it is a crate of the same workspace.
    pub workspace_internal: bool,
    /// Features that the manifest turns on.
    pub features: Vec<String>,
    /// `cfg(...)` / target triple restriction.
    pub target: Option<String>,
    /// Local path (relative to the project root) for path dependencies.
    pub path: Option<String>,
    /// Name in `[dependencies]` if the crate is renamed.
    pub rename: Option<String>,
}

/// A crate of the workspace.
#[derive(Debug, Clone)]
pub struct PackageInfo {
    /// Name of the package.
    pub name: String,
    /// Version of the package.
    pub version: String,
    /// Package directory relative to the project root (`.` for the root package).
    pub dir: String,
    /// `description` of the manifest.
    pub description: Option<String>,
    /// Rust edition.
    pub edition: Option<String>,
    /// `license` of the manifest.
    pub license: Option<String>,
    /// `repository` of the manifest.
    pub repository: Option<String>,
    /// Minimal supported Rust version.
    pub rust_version: Option<String>,
    /// `Some([])` = `publish = false`.
    pub publish: Option<Vec<String>>,
    /// Feature name -> what it enables.
    pub features: Vec<(String, Vec<String>)>,
    /// Targets of the package.
    pub targets: Vec<TargetInfo>,
    /// Dependencies of all kinds.
    pub dependencies: Vec<DepInfo>,
}

/// A cargo workspace, limited to the project directory.
#[derive(Debug, Clone)]
pub struct Workspace {
    /// Workspace root reported by cargo (absolute).
    pub workspace_root: String,
    /// Crates of the workspace, sorted by name.
    pub packages: Vec<PackageInfo>,
    /// Members that live outside of the project directory (not analysed).
    pub outside: Vec<String>,
    /// Members dropped because `.gitignore` excludes them.
    pub ignored: Vec<String>,
}

impl Workspace {
    /// Absolute path of the workspace root, if cargo reported it.
    pub fn root_path(&self) -> PathBuf {
        PathBuf::from(&self.workspace_root)
    }

    /// The main crate of a multi-crate project: the package whose `Cargo.toml` (and `src/`) lies in
    /// the project root. A virtual workspace has none.
    pub fn main_package(&self) -> Option<&PackageInfo> {
        self.packages.iter().find(|p| p.dir == ".")
    }

    /// The project directory covers only a part of the workspace (it is a sub-crate or a group of
    /// them): cargo must be pointed at the packages explicitly, `--workspace` would reach beyond.
    pub fn is_scoped(&self) -> bool {
        !self.outside.is_empty()
    }

    /// ` -p a -p b` for every package of the scope.
    pub fn package_flags(&self) -> String {
        self.packages
            .iter()
            .map(|p| format!(" -p {}", quote_if_needed(&p.name)))
            .collect()
    }

    /// Features of any package defined? (used to decide on an `--all-features` retry)
    pub fn has_features(&self) -> bool {
        self.packages.iter().any(|p| !p.features.is_empty())
    }

    /// Keeps only the packages for which `keep(dir)` is true.
    pub fn retain_dirs(&mut self, keep: impl Fn(&str) -> bool) -> Vec<String> {
        let mut dropped = Vec::new();
        self.packages.retain(|p| {
            if keep(&p.dir) {
                true
            } else {
                dropped.push(p.name.clone());
                false
            }
        });
        self.ignored.extend(dropped.iter().cloned());
        dropped
    }
}

//
// `git ls-files` never treats *tracked* files as ignored and does nothing outside of a repository.
// The user's intent is simpler: whatever `.gitignore` lists is not part of the project. So the root
// `.gitignore` is read on the client (through a script) and applied on top of git's answer.
//
// Supported: comments, `/anchored`, `dir/`, `*`, `?`, `**`. If the file contains negations (`!x`)
// the matcher is disabled (it cannot be applied safely) and only git's answer is used.

#[derive(Debug, Clone)]
struct Rule {
    pattern: String,
    /// Matched against the whole path from the root (pattern had a leading or inner `/`).
    anchored: bool,
    /// Pattern ended with `/`: only directories match.
    dir_only: bool,
}

/// The rules of one `.gitignore` file, for projects without git.
#[derive(Debug, Clone, Default)]
pub struct IgnoreRules {
    rules: Vec<Rule>,
}

impl IgnoreRules {
    /// Reads the rules from the text of a `.gitignore`.
    pub fn parse(text: &str) -> Self {
        let mut rules = Vec::new();

        for raw in text.lines() {
            let line = raw.trim_end();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line.starts_with('!') {
                // negations cannot be applied safely by this simple matcher
                return Self::default();
            }
            let line = line
                .strip_prefix("\\#")
                .map(|r| format!("#{r}"))
                .unwrap_or_else(|| line.to_string());

            let mut pat = line.as_str();
            let mut anchored = false;
            let mut dir_only = false;
            if let Some(r) = pat.strip_prefix('/') {
                pat = r;
                anchored = true;
            }
            if let Some(r) = pat.strip_suffix('/') {
                pat = r;
                dir_only = true;
            }
            if pat.is_empty() {
                continue;
            }
            if pat.contains('/') {
                anchored = true;
            }
            rules.push(Rule {
                pattern: pat.to_string(),
                anchored,
                dir_only,
            });
        }
        Self { rules }
    }

    /// Are there no rules?
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// `path`: relative to the root, `/`-separated. A path is ignored if it or any parent matches.
    pub fn is_ignored(&self, path: &str, is_dir: bool) -> bool {
        if self.rules.is_empty() {
            return false;
        }
        let comps: Vec<&str> = path
            .split('/')
            .filter(|c| !c.is_empty() && *c != ".")
            .collect();

        for k in 1..=comps.len() {
            let prefix = comps[..k].join("/");
            let last = comps[k - 1];
            let prefix_is_dir = k < comps.len() || is_dir;

            for r in &self.rules {
                if r.dir_only && !prefix_is_dir {
                    continue;
                }
                let target = if r.anchored { prefix.as_str() } else { last };
                if glob(r.pattern.as_bytes(), target.as_bytes()) {
                    return true;
                }
            }
        }
        false
    }
}

/// Path relative to `root` (forward slashes); `None` if it is outside of `root`.
pub fn rel_to(root: &Path, abs: &str) -> Option<String> {
    Path::new(abs)
        .strip_prefix(root)
        .ok()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
}

fn rel_or_abs(root: &Path, abs: &str) -> String {
    rel_to(root, abs).unwrap_or_else(|| abs.replace('\\', "/"))
}

fn strs(x: &Value) -> Vec<String> {
    x.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|s| s.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

fn opt(x: &Value) -> Option<String> {
    x.as_str()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Parses the output of `cargo metadata --format-version 1 --no-deps`.
/// `root` is the project directory: paths are made relative to it.
pub fn parse_metadata(json: &str, root: &Path) -> Result<Workspace, String> {
    let v: Value =
        serde_json::from_str(json).map_err(|e| format!("invalid cargo metadata: {e}"))?;
    let workspace_root = v["workspace_root"].as_str().unwrap_or("").to_string();

    let members: HashSet<&str> = v["workspace_members"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
        .unwrap_or_default();

    let raw: Vec<&Value> = v["packages"]
        .as_array()
        .ok_or("cargo metadata has no `packages`")?
        .iter()
        .filter(|p| {
            p["id"]
                .as_str()
                .map(|id| members.contains(id))
                .unwrap_or(false)
        })
        .collect();

    let member_names: HashSet<String> = raw
        .iter()
        .filter_map(|p| p["name"].as_str().map(String::from))
        .collect();

    let mut packages = Vec::new();
    let mut outside = Vec::new();

    for p in raw {
        let name: String = p["name"].as_str().unwrap_or("").into();
        let manifest = p["manifest_path"].as_str().unwrap_or("");
        let Some(rel_manifest) = rel_to(root, manifest) else {
            outside.push(name);
            continue;
        };
        let dir = Path::new(&rel_manifest)
            .parent()
            .map(|d| d.to_string_lossy().into_owned())
            .filter(|d| !d.is_empty())
            .unwrap_or_else(|| ".".to_string());

        let targets = p["targets"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|t| TargetInfo {
                        name: t["name"].as_str().unwrap_or("").into(),
                        kinds: strs(&t["kind"]),
                        crate_types: strs(&t["crate_types"]),
                        src_path: rel_or_abs(root, t["src_path"].as_str().unwrap_or("")),
                        required_features: strs(&t["required-features"]),
                    })
                    .collect()
            })
            .unwrap_or_default();

        let dependencies = p["dependencies"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|d| {
                        let dep_name: String = d["name"].as_str().unwrap_or("").into();
                        DepInfo {
                            workspace_internal: member_names.contains(&dep_name),
                            name: dep_name,
                            req: d["req"].as_str().unwrap_or("").into(),
                            kind: d["kind"].as_str().unwrap_or("normal").into(),
                            optional: d["optional"].as_bool().unwrap_or(false),
                            features: strs(&d["features"]),
                            target: opt(&d["target"]),
                            path: opt(&d["path"]).map(|p| rel_or_abs(root, &p)),
                            rename: opt(&d["rename"]),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();

        let mut features: Vec<(String, Vec<String>)> = p["features"]
            .as_object()
            .map(|o| o.iter().map(|(k, v)| (k.clone(), strs(v))).collect())
            .unwrap_or_default();
        features.sort_by(|a, b| a.0.cmp(&b.0));

        packages.push(PackageInfo {
            name,
            version: p["version"].as_str().unwrap_or("").into(),
            dir,
            description: opt(&p["description"]),
            edition: opt(&p["edition"]),
            license: opt(&p["license"]).or_else(|| opt(&p["license_file"])),
            repository: opt(&p["repository"]),
            rust_version: opt(&p["rust_version"]),
            publish: p["publish"].as_array().map(|_| strs(&p["publish"])),
            features,
            targets,
            dependencies,
        });
    }
    packages.sort_by(|a, b| a.name.cmp(&b.name));

    Ok(Workspace {
        workspace_root,
        packages,
        outside,
        ignored: Vec::new(),
    })
}

fn quote_if_needed(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

fn join_limited(items: &[String], max: usize) -> String {
    if items.len() <= max {
        items.join(", ")
    } else {
        format!(
            "{}, ... and {} more",
            items[..max].join(", "),
            items.len() - max
        )
    }
}

/// One-line, table-safe text.
fn cell(s: &str, max: usize) -> String {
    let flat = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = if flat.chars().count() > max {
        flat.chars().take(max).collect::<String>() + "..."
    } else {
        flat
    };
    cut.replace('|', "\\|")
}

/// Renders the overview of the workspace: the table of crates and how they depend on each other.
pub fn render_overview(ws: &Workspace) -> String {
    let mut md = String::new();
    let _ = writeln!(md, "{} package(s).\n", ws.packages.len());
    if !ws.outside.is_empty() {
        let _ = writeln!(
            md,
            "> Workspace members outside of this directory are not shown: {}.\n",
            ws.outside.join(", ")
        );
    }

    if !ws.ignored.is_empty() {
        let _ = writeln!(
            md,
            "> Excluded by `.gitignore`: {}.\n",
            ws.ignored.join(", ")
        );
    }

    let _ = writeln!(md, "| Crate | Version | Path | Description | Targets |");
    let _ = writeln!(md, "|---|---|---|---|---|");
    for p in &ws.packages {
        let t: Vec<String> = p
            .targets
            .iter()
            .map(|t| format!("{}:{}", t.kinds.join("+"), t.name))
            .collect();
        let _ = writeln!(
            md,
            "| `{}` | {} | `{}` | {} | {} |",
            p.name,
            p.version,
            p.dir,
            cell(p.description.as_deref().unwrap_or(""), 100),
            t.join(", "),
        );
    }

    let _ = writeln!(md, "\n### Dependencies between workspace crates\n");
    let mut any = false;
    for p in &ws.packages {
        let internal: Vec<&str> = p
            .dependencies
            .iter()
            .filter(|d| d.workspace_internal)
            .map(|d| d.name.as_str())
            .collect();
        if !internal.is_empty() {
            any = true;
            let _ = writeln!(md, "- `{}` -> {}", p.name, internal.join(", "));
        }
    }
    if !any {
        let _ = writeln!(md, "No dependencies between workspace crates.");
    }

    md
}

/// Renders the section of one crate: metadata, targets, features and dependencies.
pub fn render_package(p: &PackageInfo, max_deps: usize) -> String {
    let mut md = String::new();
    let _ = writeln!(md, "## `{}` {}\n", p.name, p.version);
    let _ = writeln!(md, "- Path: `{}`", p.dir);
    if let Some(d) = &p.description {
        let _ = writeln!(md, "- Description: {d}");
    }
    let mut info = Vec::new();
    if let Some(e) = &p.edition {
        info.push(format!("edition {e}"));
    }
    if let Some(r) = &p.rust_version {
        info.push(format!("rust {r}"));
    }
    if let Some(l) = &p.license {
        info.push(format!("license {l}"));
    }
    if matches!(&p.publish, Some(list) if list.is_empty()) {
        info.push("not published".to_string());
    }
    if !info.is_empty() {
        let _ = writeln!(md, "- Info: {}", info.join(", "));
    }
    if let Some(r) = &p.repository {
        let _ = writeln!(md, "- Repository: {r}");
    }

    let _ = writeln!(md, "- Targets:");
    for t in &p.targets {
        let req = if t.required_features.is_empty() {
            String::new()
        } else {
            format!(" (requires features: {})", t.required_features.join(", "))
        };
        let _ = writeln!(
            md,
            "  - `{}` [{}] `{}`{req}",
            t.name,
            t.kinds.join(", "),
            t.src_path
        );
    }

    if !p.features.is_empty() {
        let items: Vec<String> = p
            .features
            .iter()
            .map(|(n, e)| {
                if e.is_empty() {
                    format!("`{n}`")
                } else {
                    format!("`{n}` = [{}]", e.join(", "))
                }
            })
            .collect();
        let _ = writeln!(md, "- Features: {}", join_limited(&items, max_deps));
    }

    // dependencies by kind, workspace crates first
    for (kind, title) in [
        ("normal", "Dependencies"),
        ("dev", "Dev-dependencies"),
        ("build", "Build-dependencies"),
    ] {
        let mut items: Vec<(bool, String)> = p
            .dependencies
            .iter()
            .filter(|d| d.kind == kind)
            .map(|d| {
                let mut tags = Vec::new();
                if d.optional {
                    tags.push("optional".to_string());
                }
                if let Some(path) = &d.path {
                    tags.push(format!("path {path}"));
                }
                if let Some(t) = &d.target {
                    tags.push(format!("target {t}"));
                }
                if let Some(r) = &d.rename {
                    tags.push(format!("as {r}"));
                }
                if !d.features.is_empty() {
                    tags.push(format!("features {}", d.features.join("+")));
                }
                let tags = if tags.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", tags.join("; "))
                };
                // path dependencies have no meaningful requirement ("*")
                let version = if d.req.is_empty() || d.req == "*" {
                    String::new()
                } else {
                    format!(" {}", d.req)
                };
                (
                    !d.workspace_internal,
                    format!("`{}`{version}{tags}", d.name),
                )
            })
            .collect();
        if items.is_empty() {
            continue;
        }
        items.sort();
        let names: Vec<String> = items.into_iter().map(|x| x.1).collect();
        let _ = writeln!(
            md,
            "- {title} ({}): {}",
            names.len(),
            join_limited(&names, max_deps)
        );
    }
    md
}

/// Version control data and build output: never part of the project files, whatever
/// `.gitignore` says.
pub fn is_vcs_or_build(path: &str) -> bool {
    path.trim_start_matches("./")
        .split('/')
        .any(|c| c == ".git" || c == "target" || c == "node_modules")
}

/// Also leaves out `docs/forge/`: the reports of this very agent are not analysed
/// (but they are part of a backup).
pub fn is_hard_excluded(path: &str) -> bool {
    path.trim_start_matches("./").starts_with(OUT_DIR) || is_vcs_or_build(path)
}

/// Glob with `*` (no `/`), `?` (no `/`) and `**` (anything, `**/` may match zero directories).
fn glob(p: &[u8], t: &[u8]) -> bool {
    match p.first() {
        None => t.is_empty(),
        Some(b'*') if p.get(1) == Some(&b'*') => {
            let rest = &p[2..];
            if let Some(after_slash) = rest.strip_prefix(b"/") {
                // `**/x`: zero directories, or any number of whole directories
                if glob(after_slash, t) {
                    return true;
                }
                (0..t.len()).any(|i| t[i] == b'/' && glob(after_slash, &t[i + 1..]))
            } else {
                (0..=t.len()).any(|i| glob(rest, &t[i..]))
            }
        }
        Some(b'*') => {
            let rest = &p[1..];
            let mut i = 0;
            loop {
                if glob(rest, &t[i..]) {
                    return true;
                }
                if i < t.len() && t[i] != b'/' {
                    i += 1;
                } else {
                    return false;
                }
            }
        }
        Some(b'?') => !t.is_empty() && t[0] != b'/' && glob(&p[1..], &t[1..]),
        Some(&c) => !t.is_empty() && t[0] == c && glob(&p[1..], &t[1..]),
    }
}

#[cfg(test)]
mod tests {
    /// Tests of the `cargo metadata` parser and of the workspace rendering.
    mod metadata {
        use crate::forge::project::{
            Workspace, parse_metadata, rel_to, render_overview, render_package,
        };
        use std::path::Path;

        pub const METADATA: &str = r#"{
  "workspace_root": "/proj",
  "workspace_members": ["core 0.2.0 (path+file:///proj/crates/core)", "app 1.0.0 (path+file:///proj/app)", "far 0.1.0 (path+file:///other/far)"],
  "packages": [
    {"id": "core 0.2.0 (path+file:///proj/crates/core)", "name": "core", "version": "0.2.0",
     "manifest_path": "/proj/crates/core/Cargo.toml", "description": "Core | library", "edition": "2024",
     "license": "GPL-3.0", "publish": [],
     "targets": [
       {"name": "core", "kind": ["lib"], "crate_types": ["lib"], "src_path": "/proj/crates/core/src/lib.rs"},
       {"name": "it", "kind": ["test"], "crate_types": ["bin"], "src_path": "/proj/crates/core/tests/it.rs", "required-features": ["net"]},
       {"name": "demo", "kind": ["example"], "crate_types": ["bin"], "src_path": "/proj/crates/core/examples/demo.rs", "required-features": ["net"]}
     ],
     "dependencies": [
       {"name": "serde", "req": "^1", "kind": null, "optional": false, "features": ["derive"], "target": null, "rename": null, "path": null},
       {"name": "tempfile", "req": "^3", "kind": "dev", "optional": false, "features": [], "target": null, "rename": null, "path": null},
       {"name": "reqwest", "req": "^0.12", "kind": null, "optional": true, "features": [], "target": null, "rename": "http", "path": null}
     ],
     "features": {"net": ["dep:reqwest"], "default": ["net"]}},
    {"id": "app 1.0.0 (path+file:///proj/app)", "name": "app", "version": "1.0.0",
     "manifest_path": "/proj/app/Cargo.toml", "description": null, "edition": "2024", "publish": null,
     "targets": [{"name": "app", "kind": ["bin"], "crate_types": ["bin"], "src_path": "/proj/app/src/main.rs"}],
     "dependencies": [{"name": "core", "req": "*", "kind": null, "optional": false, "features": [], "target": null, "rename": null, "path": "/proj/crates/core"}],
     "features": {}},
    {"id": "far 0.1.0 (path+file:///other/far)", "name": "far", "version": "0.1.0",
     "manifest_path": "/other/far/Cargo.toml", "targets": [], "dependencies": [], "features": {}}
  ]
}"#;

        /// The overview followed by the sections of all crates.
        fn render(ws: &Workspace, max_deps: usize) -> String {
            let packages = ws.packages.iter().map(|p| render_package(p, max_deps));
            std::iter::once(render_overview(ws))
                .chain(packages)
                .collect()
        }

        #[test]
        fn relative_paths() {
            let root = Path::new("/proj");
            assert_eq!(rel_to(root, "/proj/a/b.rs").as_deref(), Some("a/b.rs"));
            assert_eq!(rel_to(root, "/other/a.rs"), None);
        }

        #[test]
        fn parses_members_inside_the_project_only() {
            let ws = parse_metadata(METADATA, Path::new("/proj")).unwrap();
            let names: Vec<&str> = ws.packages.iter().map(|p| p.name.as_str()).collect();
            assert_eq!(names, ["app", "core"]);
            assert_eq!(ws.outside, ["far"]);
            assert_eq!(ws.workspace_root, "/proj");

            let core = &ws.packages[1];
            assert_eq!(core.dir, "crates/core");
            assert_eq!(ws.packages[0].dir, "app");
            assert_eq!(core.publish.as_deref(), Some(&[][..]));
            assert!(ws.has_features());
        }

        #[test]
        fn targets_keep_required_features_and_relative_sources() {
            let ws = parse_metadata(METADATA, Path::new("/proj")).unwrap();
            let core = &ws.packages[1];
            let it = core.targets.iter().find(|t| t.name == "it").unwrap();
            assert!(it.has_kind("test"));
            assert_eq!(it.src_path, "crates/core/tests/it.rs");
            assert_eq!(it.required_features, ["net"]);
            assert!(core.targets[0].required_features.is_empty());
        }

        #[test]
        fn dependencies_kinds_renames_and_internal_flag() {
            let ws = parse_metadata(METADATA, Path::new("/proj")).unwrap();
            let core = &ws.packages[1];
            let kinds: Vec<(&str, &str)> = core
                .dependencies
                .iter()
                .map(|d| (d.name.as_str(), d.kind.as_str()))
                .collect();
            assert_eq!(
                kinds,
                [
                    ("serde", "normal"),
                    ("tempfile", "dev"),
                    ("reqwest", "normal")
                ]
            );
            let http = &core.dependencies[2];
            assert!(http.optional);
            assert_eq!(http.rename.as_deref(), Some("http"));

            let app = &ws.packages[0];
            assert!(app.dependencies[0].workspace_internal);
            assert_eq!(app.dependencies[0].path.as_deref(), Some("crates/core"));
        }

        #[test]
        fn broken_json_is_an_error() {
            assert!(parse_metadata("not json", Path::new("/proj")).is_err());
            assert!(parse_metadata("{}", Path::new("/proj")).is_err());
        }

        #[test]
        fn render_lists_crates_graph_and_dependencies() {
            let ws = parse_metadata(METADATA, Path::new("/proj")).unwrap();
            let md = render(&ws, 50);
            assert!(md.contains("2 package(s)"));
            assert!(
                md.contains("| `core` | 0.2.0 | `crates/core` | Core \\| library |"),
                "{md}"
            );
            assert!(md.contains("- `app` -> core"));
            // a path dependency has no version requirement to show
            assert!(
                md.contains("Dependencies (1): `core` (path crates/core)"),
                "{md}"
            );
            assert!(md.contains("requires features: net"));
            assert!(
        md.contains(
            "Dependencies (2): `reqwest` ^0.12 (optional; as http), `serde` ^1 (features derive)"
        ),
        "{md}"
    );
            assert!(md.contains("Dev-dependencies (1): `tempfile` ^3"));
            assert!(md.contains("Workspace members outside of this directory are not shown: far"));
            assert!(md.contains("not published"));
        }

        #[test]
        fn render_limits_long_lists() {
            let ws = parse_metadata(METADATA, Path::new("/proj")).unwrap();
            let md = render(&ws, 1);
            assert!(md.contains("... and 1 more"), "{md}");
        }

        #[test]
        fn main_package_is_the_one_in_the_project_root() {
            // the root package lives in `/proj`, the member in `/proj/crates/core`
            let json = METADATA.replace(
                "\"manifest_path\": \"/proj/app/Cargo.toml\"",
                "\"manifest_path\": \"/proj/Cargo.toml\"",
            );
            let ws = parse_metadata(&json, Path::new("/proj")).unwrap();
            assert_eq!(ws.main_package().map(|p| p.name.as_str()), Some("app"));

            // a virtual workspace has no main package
            let ws = parse_metadata(METADATA, Path::new("/proj")).unwrap();
            assert!(ws.main_package().is_none());
        }

        #[test]
        fn scope_of_a_part_of_the_workspace() {
            // the caller works in `/proj/crates/core`: `app` and `far` are beyond its scope
            let part = parse_metadata(METADATA, Path::new("/proj/crates/core")).unwrap();
            assert!(part.is_scoped());
            assert_eq!(part.packages.len(), 1);
            assert_eq!(part.package_flags(), " -p core");

            // from the root of everything nothing is cut off
            let whole = parse_metadata(METADATA, Path::new("/")).unwrap();
            assert!(!whole.is_scoped());
            assert_eq!(whole.package_flags(), " -p app -p core -p far");
        }
    }

    /// Tests of the `.gitignore` matcher and the hard-excluded directories of the `forge` skill.
    mod ignore {
        use crate::forge::project::{IgnoreRules, is_hard_excluded, is_vcs_or_build};

        #[test]
        fn anchored_dir() {
            let r = IgnoreRules::parse("/agents\ntarget/\n*.log\n# comment\n");
            assert!(r.is_ignored("agents", true));
            assert!(r.is_ignored("agents/forge", true));
            assert!(r.is_ignored("agents/forge/src/main.rs", false));
            assert!(!r.is_ignored("crates/agents/src/lib.rs", false));
            assert!(r.is_ignored("target/debug/build.rs", false));
            assert!(r.is_ignored("crates/x/target", true));
            assert!(!r.is_ignored("crates/x/target", false)); // `target/` matches dirs only
            assert!(r.is_ignored("a/b/debug.log", false));
            assert!(!r.is_ignored("src/lib.rs", false));
        }

        #[test]
        fn unanchored_name_and_globs() {
            let r = IgnoreRules::parse("agents/\ndocs/*/tmp\nsrc/**/gen.rs\n");
            assert!(r.is_ignored("crates/agents/src/lib.rs", false));
            assert!(r.is_ignored("docs/a/tmp", true));
            assert!(!r.is_ignored("docs/a/b/tmp", true));
            assert!(r.is_ignored("src/gen.rs", false));
            assert!(r.is_ignored("src/a/b/gen.rs", false));
            assert!(!r.is_ignored("src/a/bgen.rs", false));
        }

        #[test]
        fn negation_disables_matcher() {
            let r = IgnoreRules::parse("agents/\n!agents/keep\n");
            assert!(r.is_empty());
            assert!(!r.is_ignored("agents/forge", true));
        }

        #[test]
        fn hard_excluded_dirs() {
            assert!(is_hard_excluded("target/debug/x.rs"));
            assert!(is_hard_excluded("crates/a/target/x"));
            assert!(is_hard_excluded(".git/config"));
            assert!(is_hard_excluded("web/node_modules/x/index.js"));
            assert!(is_hard_excluded("docs/forge/code-review.md"));
            assert!(is_hard_excluded("./docs/forge/project-tree.md"));
            assert!(!is_hard_excluded("docs/guide.md"));
            assert!(!is_hard_excluded("src/targets.rs"));
        }

        #[test]
        fn reports_are_excluded_from_analysis_but_not_from_backups() {
            assert!(is_hard_excluded("docs/forge/project-tree.md"));
            assert!(!is_vcs_or_build("docs/forge/project-tree.md"));
            assert!(is_vcs_or_build("crates/a/target/debug/x"));
            assert!(is_vcs_or_build(".git/HEAD"));
        }
    }
}
