//! Tests of the module graph: unused files and modules, missing modules, unused dependencies.
#![allow(dead_code)]

#[path = "../src/forge/project.rs"]
mod project;
#[path = "../src/forge/source.rs"]
mod source;
#[path = "../src/forge/unused.rs"]
mod unused;

use std::{
    collections::{HashMap, HashSet},
    path::Path,
};
use unused::{ModDecl, analyze, crate_refs, normalize, resolve_mod, scan_mods};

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
    let texts: HashMap<String, String> = [("src/main.rs".to_string(), "mod big;\n".to_string())]
        .into_iter()
        .collect();
    let known = set(&["src/main.rs", "src/big.rs"]);
    let r = analyze(&workspace(), &known, &texts, &[]);
    assert_eq!(r.unread, ["src/big.rs"]);
    // a file that is reached but not read is not "unused"
    assert!(!r.files.contains(&"src/big.rs".to_string()));
}
