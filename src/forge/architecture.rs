//! The body of the `scan` report: the workspace overview, then a section per crate with its
//! metadata, dependencies and own file tree.

use super::{
    project::{PackageInfo, Workspace, render_overview, render_package},
    source::{TreeFile, TreeOptions, render_tree},
};

/// Renders the report of the project `name`. Without a cargo workspace it is one file tree.
/// Every file is listed once: in the tree of the deepest crate that contains it, or in the last
/// section if no crate does.
pub fn render(name: &str, ws: Option<&Workspace>, files: &[TreeFile], max_deps: usize) -> String {
    let Some(ws) = ws else {
        return format!("\n## File tree\n\n{}", tree_block(name, files));
    };
    let mut md = format!("\n## Cargo workspace\n\n{}", render_overview(ws));

    // the main crate goes first, the others keep their order
    let mut packages: Vec<&PackageInfo> = ws.packages.iter().collect();
    packages.sort_by_key(|p| p.dir != ".");

    let mut owned: Vec<Vec<TreeFile>> = vec![Vec::new(); packages.len()];
    let mut outside = Vec::new();

    for file in files {
        // the shortest path left after the crate directory means the deepest crate
        let owner = packages
            .iter()
            .enumerate()
            .filter_map(|(i, p)| inside(&file.path, &p.dir).map(|rest| (i, rest)))
            .min_by_key(|(_, rest)| rest.len());

        match owner {
            Some((i, rest)) => owned[i].push(TreeFile {
                path: rest.to_string(),
                doc: file.doc.clone(),
            }),
            None => outside.push(file.clone()),
        }
    }

    for (p, files) in packages.iter().zip(&owned) {
        let root = if p.dir == "." { name } else { &p.dir };
        md.push_str("\n---\n\n");
        md.push_str(&render_package(p, max_deps));
        md.push_str("\n### File tree\n\n");
        md.push_str(&tree_block(root, files));
    }

    if !outside.is_empty() {
        md.push_str("\n---\n\n## Files outside of the crates\n\n");
        md.push_str(&tree_block(name, &outside));
    }
    md
}

/// The path of a file relative to the crate directory `dir`, if the file is inside of it.
fn inside<'a>(path: &'a str, dir: &str) -> Option<&'a str> {
    if dir == "." {
        Some(path)
    } else {
        path.strip_prefix(dir)?.strip_prefix('/')
    }
}

fn tree_block(root: &str, files: &[TreeFile]) -> String {
    format!(
        "```text\n{}```\n",
        render_tree(root, files, &TreeOptions::default())
    )
}

#[cfg(test)]
mod tests {
    use crate::forge::{architecture::render, project::parse_metadata, source::TreeFile};
    use std::path::Path;

    /// A root crate `app` with the members `core` and `core-macros`, the latter nested in `core`.
    const METADATA: &str = r#"{
      "workspace_root": "/p",
      "workspace_members": ["app", "core", "macros"],
      "packages": [
        {"id": "macros", "name": "core-macros", "version": "0.1.0",
         "manifest_path": "/p/crates/core/macros/Cargo.toml", "targets": [], "dependencies": []},
        {"id": "core", "name": "core", "version": "0.2.0",
         "manifest_path": "/p/crates/core/Cargo.toml", "targets": [], "dependencies": []},
        {"id": "app", "name": "my-app", "version": "1.0.0",
         "manifest_path": "/p/Cargo.toml", "targets": [], "dependencies": []}
      ]
    }"#;

    fn files(paths: &[&str]) -> Vec<TreeFile> {
        paths
            .iter()
            .map(|p| TreeFile {
                path: p.to_string(),
                doc: None,
            })
            .collect()
    }

    /// The part of the report from the heading of a section up to the next rule.
    fn section<'a>(md: &'a str, heading: &str) -> &'a str {
        let from = &md[md.find(heading).unwrap_or(md.len())..];
        from.split("\n---\n").next().unwrap_or("")
    }

    #[test]
    fn every_crate_has_its_own_tree() {
        let ws = parse_metadata(METADATA, Path::new("/p")).ok();
        let all = files(&[
            "Cargo.toml",
            "src/main.rs",
            "crates/core/src/lib.rs",
            "crates/core/macros/src/derive.rs",
            "crates/core-extra/notes.md",
        ]);
        let md = render("proj", ws.as_ref(), &all, 60);

        // the overview and three crates are separated by rules, the main crate goes first
        assert_eq!(md.matches("\n---\n").count(), 3, "{md}");
        assert!(md.find("## `my-app`") < md.find("## `core`"), "{md}");

        let app = section(&md, "## `my-app`");
        assert!(app.contains("main.rs") && app.contains("notes.md"), "{app}");
        assert!(
            !app.contains("lib.rs") && !app.contains("derive.rs"),
            "{app}"
        );

        // a nested crate takes its files from the outer one; labels are the crate directories
        let core = section(&md, "## `core` ");
        assert!(core.contains("crates/core/\n"), "{core}");
        assert!(
            core.contains("lib.rs") && !core.contains("derive.rs"),
            "{core}"
        );
        assert!(section(&md, "## `core-macros`").contains("derive.rs"));
        assert!(!md.contains("Files outside of the crates"));
    }

    #[test]
    fn files_of_no_crate_come_last() {
        let json = METADATA.replace("/p/Cargo.toml", "/p/app/Cargo.toml");
        let ws = parse_metadata(&json, Path::new("/p")).ok();
        let md = render("proj", ws.as_ref(), &files(&["README.md", "app/a.rs"]), 60);

        let outside = section(&md, "## Files outside of the crates");
        assert!(outside.contains("README.md"), "{md}");
        assert!(!outside.contains("a.rs"), "{md}");
    }

    #[test]
    fn without_cargo_there_is_one_tree() {
        let md = render("web", None, &files(&["package.json"]), 60);
        assert!(md.contains("## File tree"));
        assert!(md.contains("package.json"));
        assert!(!md.contains("---"));
    }
}
