//! Tests of the backup script, the destination and the names. The script is run for real in a
//! temporary directory (when `zip` or `python3` is available on the machine).
#![allow(dead_code)]

#[path = "../src/forge/backup.rs"]
mod backup;
#[path = "../src/forge/lang.rs"]
mod lang;

use backup::{dest_expr, human_size, parse_output, safe_name, script};
use std::{fs, path::PathBuf, process::Command};

fn has(tool: &str) -> bool {
    Command::new("sh")
        .arg("-c")
        .arg(format!("command -v {tool}"))
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("forge_backup_{tag}_{}_{nanos}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn destinations() {
    assert_eq!(dest_expr("~").unwrap(), "\"$HOME\"");
    assert_eq!(dest_expr("~/Backups").unwrap(), "\"$HOME\"/'Backups'");
    assert_eq!(dest_expr("~/my backups").unwrap(), "\"$HOME\"/'my backups'");
    assert_eq!(dest_expr("/var/backups").unwrap(), "'/var/backups'");
    assert_eq!(dest_expr("/it's here").unwrap(), r"'/it'\''s here'");
    assert!(dest_expr("relative/dir").unwrap_err().contains("absolute"));
    assert!(dest_expr("").is_err());
}

#[test]
fn names_and_sizes() {
    assert_eq!(safe_name("osy-forge_1.0"), "osy-forge_1.0");
    assert_eq!(safe_name("my project/x"), "my_project_x");
    assert_eq!(human_size(12), "12 B");
    assert_eq!(human_size(2048), "2.0 KB");
    assert_eq!(human_size(5 * 1024 * 1024), "5.0 MB");
}

#[test]
fn output_parsing() {
    assert_eq!(
        parse_output("noise\nFORGE_OUT=/b/p-2026.zip\nFORGE_SIZE=1234\n"),
        Some(("/b/p-2026.zip".to_string(), Some(1234)))
    );
    assert_eq!(
        parse_output("FORGE_OUT=/b/x.zip\n"),
        Some(("/b/x.zip".to_string(), None))
    );
    assert_eq!(parse_output("FORGE_FAIL=127\n"), None);
}

#[test]
fn the_script_is_valid_shell() {
    let files = vec![
        "a.rs".to_string(),
        "dir with space/b.rs".to_string(),
        "it's.txt".to_string(),
    ];
    let s = script("\"$HOME\"/'Backups'", "proj", &files);
    let out = Command::new("sh")
        .arg("-n")
        .arg("-c")
        .arg(&s)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn a_file_named_like_the_delimiter_does_not_break_the_list() {
    let files = vec!["FORGE_LIST_END".to_string(), "x.rs".to_string()];
    let s = script("'/tmp'", "p", &files);
    assert!(
        s.contains("<<'FORGE_LIST_ENDX'"),
        "the delimiter must be extended"
    );
    let out = Command::new("sh")
        .arg("-n")
        .arg("-c")
        .arg(&s)
        .output()
        .unwrap();
    assert!(out.status.success());
}

#[test]
fn creates_the_archive_with_a_top_level_directory() {
    if !(has("zip") || has("python3")) {
        eprintln!("skipped: neither zip nor python3 is installed");
        return;
    }
    let root = temp_dir("src").join("my-project");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(root.join("with space")).unwrap();
    fs::write(root.join("Cargo.toml"), "[package]\n").unwrap();
    fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
    fs::write(root.join("with space/it's here.txt"), "x\n").unwrap();
    let dest = temp_dir("dest");

    let files = vec![
        "Cargo.toml".to_string(),
        "src/main.rs".to_string(),
        "with space/it's here.txt".to_string(),
    ];
    let dest_sh = dest_expr(dest.to_str().unwrap()).unwrap();
    let s = script(&dest_sh, "my-project", &files);

    let out = Command::new("sh")
        .arg("-c")
        .arg(format!("cd '{}' && {{\n{s}\n}}", root.display()))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let (path, size) = parse_output(&stdout).unwrap_or_else(|| {
        panic!(
            "no archive: {stdout} {}",
            String::from_utf8_lossy(&out.stderr)
        )
    });

    // `<project>-<datetime>.zip` in the destination
    let name = PathBuf::from(&path)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(
        name.starts_with("my-project-") && name.ends_with(".zip"),
        "{name}"
    );
    let stamp = &name["my-project-".len()..name.len() - ".zip".len()];
    assert_eq!(stamp.len(), "2026-12-14_07-42-10".len(), "{stamp}");
    assert!(size.unwrap() > 0);

    if has("python3") {
        let listing = Command::new("python3")
            .arg("-c")
            .arg("import sys, zipfile; print('\\n'.join(sorted(zipfile.ZipFile(sys.argv[1]).namelist())))")
            .arg(&path)
            .output()
            .unwrap();
        let names = String::from_utf8_lossy(&listing.stdout).into_owned();
        assert_eq!(
            names.lines().collect::<Vec<_>>(),
            [
                "my-project/Cargo.toml",
                "my-project/src/main.rs",
                "my-project/with space/it's here.txt"
            ],
            "{names}"
        );
    }
    let _ = fs::remove_dir_all(root.parent().unwrap());
    let _ = fs::remove_dir_all(dest);
}
