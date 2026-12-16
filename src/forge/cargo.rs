//! Cargo workspace model: `cargo metadata` -> packages, targets, dependencies, features,
//! and the Markdown rendering of it (the workspace part of `architecture.md`).

use serde_json::Value;
use std::{
    collections::HashSet,
    fmt::Write,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone)]
pub struct TargetInfo {
    pub name: String,
    pub kinds: Vec<String>,
    pub crate_types: Vec<String>,
    /// Path relative to the project root (`/`-separated).
    pub src_path: String,
    /// `required-features` of the target.
    pub required_features: Vec<String>,
}

impl TargetInfo {
    pub fn has_kind(&self, kind: &str) -> bool {
        self.kinds.iter().any(|k| k == kind)
    }
}

#[derive(Debug, Clone)]
pub struct DepInfo {
    pub name: String,
    pub req: String,
    /// normal | dev | build
    pub kind: String,
    pub optional: bool,
    pub workspace_internal: bool,
    pub features: Vec<String>,
    /// `cfg(...)` / target triple restriction.
    pub target: Option<String>,
    /// Local path (relative to the project root) for path dependencies.
    pub path: Option<String>,
    /// Name in `[dependencies]` if the crate is renamed.
    pub rename: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PackageInfo {
    pub name: String,
    pub version: String,
    /// Package directory relative to the project root (`.` for the root package).
    pub dir: String,
    pub description: Option<String>,
    pub edition: Option<String>,
    pub license: Option<String>,
    pub repository: Option<String>,
    pub rust_version: Option<String>,
    /// `Some([])` = `publish = false`.
    pub publish: Option<Vec<String>>,
    /// Feature name -> what it enables.
    pub features: Vec<(String, Vec<String>)>,
    pub targets: Vec<TargetInfo>,
    pub dependencies: Vec<DepInfo>,
}

#[derive(Debug, Clone)]
pub struct Workspace {
    /// Workspace root reported by cargo (absolute).
    pub workspace_root: String,
    pub packages: Vec<PackageInfo>,
    /// Members that live outside of the project directory (not analysed).
    pub outside: Vec<String>,
    /// Members dropped because `.gitignore` excludes them.
    pub ignored: Vec<String>,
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

/// Renders the workspace section of `architecture.md`.
pub fn render(ws: &Workspace, max_deps: usize) -> String {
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

    for p in &ws.packages {
        let _ = writeln!(md, "\n### `{}` {}\n", p.name, p.version);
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
    }
    md
}
