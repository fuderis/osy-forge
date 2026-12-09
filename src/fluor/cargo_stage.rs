//! Stage 1: `cargo metadata` -> workspace packages, crate metadata, targets, dependencies.

use super::{ignore::IgnoreRules, io, model::*};
use crate::prelude::*;
use std::{collections::HashSet, fmt::Write};

pub async fn collect_workspace(tx: &Sender<Bytes>, root: &Path) -> Result<Workspace> {
    // `--no-deps`: works offline and keeps the output small (only workspace members).
    let script = "command -v cargo >/dev/null 2>&1 || { echo 'cargo not found in PATH' >&2; exit 127; }\n\
                  cargo metadata --format-version 1 --no-deps";
    let res = io::sh(tx, root, script, Duration::from_secs(90)).await?;
    if !res.success {
        return Err(Error::Custom(format!(
            "cargo metadata failed: {}",
            res.stderr.trim()
        ))
        .into());
    }

    let v: JsonValue = serde_json::from_str(&res.stdout)
        .map_err(|e| Error::Titled("Failed to parse cargo metadata".into(), e.into()))?;
    parse_metadata(&v, root)
}

/// Drops packages whose directory is ignored (`.gitignore`, `.git/info/exclude`, global excludes).
///
/// Two layers: `git check-ignore --no-index` (so that directories committed before they were
/// ignored count too) and the own matcher over the root `.gitignore` (works without git as well).
pub async fn drop_ignored(
    tx: &Sender<Bytes>,
    ws: &mut Workspace,
    rules: &IgnoreRules,
) -> Result<()> {
    let dirs: Vec<String> = ws
        .packages
        .iter()
        .map(|p| p.dir.clone())
        .filter(|d| d != ".")
        .collect();
    if dirs.is_empty() {
        return Ok(());
    }

    let list = dirs
        .iter()
        .map(|d| io::shell_quote(d))
        .collect::<Vec<_>>()
        .join(" ");
    let script = format!(
        "git rev-parse --is-inside-work-tree >/dev/null 2>&1 || exit 0\n\
         for d in {list}; do git check-ignore --no-index -q -- \"$d\" && printf '%s\\n' \"$d\"; done\n\
         exit 0"
    );
    let res = io::sh(tx, &ws.root, &script, Duration::from_secs(60)).await?;
    let by_git: HashSet<String> = res
        .stdout
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();

    let (kept, dropped): (Vec<_>, Vec<_>) = std::mem::take(&mut ws.packages)
        .into_iter()
        .partition(|p| p.dir == "." || !(by_git.contains(&p.dir) || rules.is_ignored(&p.dir, true)));
    ws.packages = kept;
    ws.ignored.extend(dropped.into_iter().map(|p| p.name));
    Ok(())
}

fn strs(x: &JsonValue) -> Vec<String> {
    x.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|s| s.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

/// Non-empty string field.
fn opt(x: &JsonValue) -> Option<String> {
    x.as_str()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn parse_metadata(v: &JsonValue, fallback_root: &Path) -> Result<Workspace> {
    let root = v["workspace_root"]
        .as_str()
        .map(PathBuf::from)
        .unwrap_or_else(|| fallback_root.to_path_buf());

    let members: HashSet<&str> = v["workspace_members"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
        .unwrap_or_default();

    let raw: Vec<&JsonValue> = v["packages"]
        .as_array()
        .ok_or_else(|| Error::Custom("cargo metadata has no `packages`".into()))?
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
    for p in raw {
        let manifest_path: String = p["manifest_path"].as_str().unwrap_or("").into();
        let dir = Path::new(&io::rel_path(&root, &manifest_path))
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
                        src_path: t["src_path"].as_str().unwrap_or("").into(),
                    })
                    .collect()
            })
            .unwrap_or_default();

        let dependencies = p["dependencies"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|d| {
                        let name: String = d["name"].as_str().unwrap_or("").into();
                        DepInfo {
                            workspace_internal: member_names.contains(&name),
                            name,
                            req: d["req"].as_str().unwrap_or("").into(),
                            kind: d["kind"].as_str().unwrap_or("normal").into(),
                            optional: d["optional"].as_bool().unwrap_or(false),
                            features: strs(&d["features"]),
                            target: opt(&d["target"]),
                            path: opt(&d["path"]).map(|p| io::rel_path(&root, &p)),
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

        // `publish`: null = anywhere, [] = `publish = false`, [..] = registries
        let publish = p["publish"].as_array().map(|_| strs(&p["publish"]));

        packages.push(PackageInfo {
            name: p["name"].as_str().unwrap_or("").into(),
            version: p["version"].as_str().unwrap_or("").into(),
            manifest_path,
            dir,
            description: opt(&p["description"]),
            edition: opt(&p["edition"]),
            license: opt(&p["license"]).or_else(|| opt(&p["license_file"])),
            authors: strs(&p["authors"]),
            repository: opt(&p["repository"]),
            homepage: opt(&p["homepage"]),
            documentation: opt(&p["documentation"]),
            readme: opt(&p["readme"]),
            rust_version: opt(&p["rust_version"]),
            keywords: strs(&p["keywords"]),
            categories: strs(&p["categories"]),
            publish,
            default_run: opt(&p["default_run"]),
            links: opt(&p["links"]),
            features,
            targets,
            dependencies,
        });
    }
    packages.sort_by(|a, b| a.name.cmp(&b.name));

    Ok(Workspace {
        root,
        packages,
        ignored: Vec::new(),
    })
}

/// One-line, table-safe text.
fn cell(s: &str, max: usize) -> String {
    let flat = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = if flat.chars().count() > max {
        flat.chars().take(max).collect::<String>() + "…"
    } else {
        flat
    };
    cut.replace('|', "\\|")
}

/// Renders `structure.md`. All paths are relative to the workspace root.
pub fn render(ws: &Workspace, max_items: usize) -> String {
    let mut md = String::new();
    let root_name = ws
        .root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| ".".to_string());

    let _ = writeln!(md, "# Workspace structure (cargo)\n");
    let _ = writeln!(md, "Workspace: `{root_name}` · {} package(s)\n", ws.packages.len());
    if !ws.ignored.is_empty() {
        let names: Vec<String> = ws.ignored.iter().map(|n| format!("`{n}`")).collect();
        let _ = writeln!(md, "> Excluded (ignored by `.gitignore`): {}\n", names.join(", "));
    }

    let _ = writeln!(md, "| Package | Version | Path | Description | Targets | Deps |");
    let _ = writeln!(md, "|---|---|---|---|---|---|");
    for p in &ws.packages {
        let t: Vec<String> = p
            .targets
            .iter()
            .map(|t| format!("{}:{}", t.kinds.join("+"), t.name))
            .collect();
        let _ = writeln!(
            md,
            "| `{}` | {} | `{}` | {} | {} | {} |",
            p.name,
            p.version,
            p.dir,
            cell(p.description.as_deref().unwrap_or(""), 100),
            t.join(", "),
            p.dependencies.len()
        );
    }

    let _ = writeln!(md, "\n## Internal dependency graph\n");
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
        let _ = writeln!(md, "_no dependencies between workspace packages_");
    }

    for p in &ws.packages {
        let _ = writeln!(md, "\n## `{}` {}\n", p.name, p.version);

        // crate metadata (only non-empty fields)
        let mut meta: Vec<(&str, String)> = vec![("Path", format!("`{}`", p.dir))];
        let mut add = |k: &'static str, v: Option<&String>| {
            if let Some(v) = v {
                meta.push((k, v.clone()));
            }
        };
        add("Description", p.description.as_ref());
        add("Edition", p.edition.as_ref());
        add("Rust version", p.rust_version.as_ref());
        add("License", p.license.as_ref());
        add("Repository", p.repository.as_ref());
        add("Homepage", p.homepage.as_ref());
        add("Documentation", p.documentation.as_ref());
        add("Readme", p.readme.as_ref().map(|r| io::rel_path(&ws.root, r)).as_ref());
        add("Default run", p.default_run.as_ref());
        add("Links", p.links.as_ref());
        if !p.authors.is_empty() {
            meta.push(("Authors", p.authors.join(", ")));
        }
        if !p.keywords.is_empty() {
            meta.push(("Keywords", p.keywords.join(", ")));
        }
        if !p.categories.is_empty() {
            meta.push(("Categories", p.categories.join(", ")));
        }
        match &p.publish {
            Some(list) if list.is_empty() => meta.push(("Publish", "no (`publish = false`)".into())),
            Some(list) => meta.push(("Publish", format!("only to: {}", list.join(", ")))),
            None => {}
        }
        for (k, v) in meta {
            let _ = writeln!(md, "- **{k}:** {v}");
        }

        let _ = writeln!(md, "\n**Targets:**");
        for t in &p.targets {
            let _ = writeln!(
                md,
                "- `{}` [{}] ({}) — `{}`",
                t.name,
                t.kinds.join(", "),
                t.crate_types.join(", "),
                io::rel_path(&ws.root, &t.src_path)
            );
        }

        if !p.features.is_empty() {
            let _ = writeln!(md, "\n**Features:**");
            for (name, enables) in p.features.iter().take(max_items) {
                if enables.is_empty() {
                    let _ = writeln!(md, "- `{name}`");
                } else {
                    let _ = writeln!(md, "- `{name}` = [{}]", enables.join(", "));
                }
            }
            if p.features.len() > max_items {
                let _ = writeln!(md, "- … and {} more", p.features.len() - max_items);
            }
        }

        let _ = writeln!(md, "\n**Dependencies:**");
        for d in p.dependencies.iter().take(max_items) {
            let mut tags = Vec::new();
            if d.kind != "normal" {
                tags.push(d.kind.clone());
            }
            if d.optional {
                tags.push("optional".to_string());
            }
            if d.workspace_internal {
                tags.push("workspace".to_string());
            }
            if let Some(path) = &d.path {
                tags.push(format!("path: {path}"));
            }
            if let Some(t) = &d.target {
                tags.push(format!("target: {t}"));
            }
            if let Some(r) = &d.rename {
                tags.push(format!("renamed: {r}"));
            }
            let tags = if tags.is_empty() {
                String::new()
            } else {
                format!(" _({})_", tags.join(", "))
            };
            let feats = if d.features.is_empty() {
                String::new()
            } else {
                format!(" features=[{}]", d.features.join(", "))
            };
            let _ = writeln!(md, "- `{}` {}{feats}{tags}", d.name, d.req);
        }
        if p.dependencies.len() > max_items {
            let _ = writeln!(md, "- … and {} more", p.dependencies.len() - max_items);
        }
    }
    md
}
