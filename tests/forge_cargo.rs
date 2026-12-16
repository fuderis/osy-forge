//! Tests of the `cargo metadata` parser and of the workspace rendering.
#![allow(dead_code)]

#[path = "../src/forge/project.rs"]
mod project;

use project::{parse_metadata, rel_to, render_workspace as render};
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
