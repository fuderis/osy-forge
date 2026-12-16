//! Tests of the file tree renderer.
#![allow(dead_code)]

#[path = "../src/forge/source.rs"]
mod source;

use source::{TreeFile, TreeOptions, render_tree as render};

fn f(path: &str, doc: Option<&str>) -> TreeFile {
    TreeFile {
        path: path.into(),
        doc: doc.map(String::from),
    }
}

#[test]
fn directories_first_with_descriptions() {
    let files = vec![
        f("main.rs", Some("Entry point.")),
        f("Cargo.toml", None),
        f("src/lib.rs", Some("Library root.")),
        f("src/a.rs", None),
    ];
    let out = render("proj", &files, &TreeOptions::default());
    let expected = "proj/\n\
                    ├── src/\n\
                    │   ├── a.rs\n\
                    │   └── lib.rs — Library root.\n\
                    ├── Cargo.toml\n\
                    └── main.rs — Entry point.\n";
    assert_eq!(out, expected);
}

#[test]
fn single_child_directories_are_collapsed() {
    let files = vec![
        f("crates/core/src/lib.rs", None),
        f("crates/core/src/util.rs", None),
    ];
    let out = render("p", &files, &TreeOptions::default());
    assert!(out.contains("└── crates/core/src/\n"), "{out}");
    assert!(out.contains("    ├── lib.rs\n"));
}

#[test]
fn collapse_stops_at_a_directory_with_files() {
    let files = vec![f("a/x.rs", None), f("a/b/y.rs", None)];
    let out = render("p", &files, &TreeOptions::default());
    assert!(out.contains("└── a/\n"));
    assert!(out.contains("    ├── b/\n"));
}

#[test]
fn long_file_lists_are_cut() {
    let files: Vec<TreeFile> = (0..10)
        .map(|i| f(&format!("assets/{i:02}.png"), None))
        .collect();
    let opts = TreeOptions {
        max_files_per_dir: 3,
        doc_chars: 50,
    };
    let out = render("p", &files, &opts);
    assert!(out.contains("00.png"));
    assert!(out.contains("02.png"));
    assert!(!out.contains("03.png"));
    assert!(out.contains("... and 7 more file(s)"));
}

#[test]
fn long_descriptions_are_clipped_to_one_line() {
    let long = "word ".repeat(100);
    let files = vec![f("a.rs", Some(&long))];
    let out = render(
        "p",
        &files,
        &TreeOptions {
            max_files_per_dir: 10,
            doc_chars: 30,
        },
    );
    let line = out.lines().find(|l| l.contains("a.rs")).unwrap();
    assert!(line.ends_with("..."));
    assert!(line.chars().count() < 60);
}
