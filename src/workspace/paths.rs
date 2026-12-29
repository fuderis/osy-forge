//! Paths of the requests: one plain spelling for every path, and the directories that file
//! operations never change.
//!
//! The boundary and secret checks belong to the client. A path is still brought to a plain form
//! here, because a symlink hidden behind `link/`, `link/.` or `link/x/..` slips past the checks of
//! a client that resolves only what it can open.

use std::path::{Component, Path, PathBuf};

/// Directories that are changed by their own tools only: git and the change log of the client.
const INTERNAL: &[&str] = &[".git", ".osy"];

/// The path without `.`, without trailing slashes and without `..` after a name. Leading `..` stay:
/// the client asks the user before it leaves the working directory.
pub fn clean(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("The path must not be empty.".into());
    }

    let mut out = PathBuf::new();
    let mut named = false;
    for component in Path::new(raw).components() {
        match component {
            Component::CurDir => continue,
            Component::ParentDir if named => {
                return Err(format!(
                    "Write `{raw}` without `..` after a directory name (`a/../b` is `b`)."
                ));
            }
            Component::Normal(name) => {
                let name = name.to_string_lossy();
                if name.trim() != name {
                    return Err(format!("A name in `{raw}` starts or ends with a space."));
                }
                named = true;
            }
            _ => {}
        }
        out.push(component);
    }

    Ok(if out.as_os_str().is_empty() {
        ".".into()
    } else {
        out.to_string_lossy().into_owned()
    })
}

/// `clean` for a path that is going to be changed: `.git` and `.osy` are refused.
pub fn clean_for_change(raw: &str) -> Result<String, String> {
    let path = clean(raw)?;
    let internal = Path::new(&path).components().any(|c| {
        let name = c.as_os_str().to_string_lossy();
        INTERNAL.iter().any(|i| name.eq_ignore_ascii_case(i))
    });

    if internal {
        return Err(format!(
            "`{path}` belongs to git or to the change log: file tools do not change it. \
             Use git commands in `shell` if that is what the user asked for."
        ));
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use crate::workspace::paths::{clean, clean_for_change};

    #[test]
    fn a_path_has_one_plain_spelling() {
        for (raw, plain) in [
            ("src/main.rs", "src/main.rs"),
            (" ./src//lib.rs ", "src/lib.rs"),
            ("notes/", "notes"),
            ("notes/.", "notes"),
            ("./", "."),
            ("../other/a", "../other/a"),
            ("../../x", "../../x"),
            ("~/a", "~/a"),
            ("/tmp/a/", "/tmp/a"),
        ] {
            assert_eq!(clean(raw).as_deref(), Ok(plain), "{raw}");
        }
    }

    #[test]
    fn tricks_that_hide_a_link_are_refused() {
        for raw in [
            "",
            "  ",
            "notes/x/..",
            "a/../b",
            "~/..",
            "../a/..",
            "notes/ /",
            "a /b",
        ] {
            assert!(clean(raw).is_err(), "{raw}");
        }
    }

    #[test]
    fn git_and_the_change_log_are_not_changed() {
        for raw in [
            ".git",
            ".git/config",
            "sub/.GIT/hooks/x",
            "./.osy/changes.jsonl",
        ] {
            assert!(clean_for_change(raw).is_err(), "{raw}");
        }
        for raw in [".gitignore", ".github/ci.yml", "src/git.rs"] {
            assert!(clean_for_change(raw).is_ok(), "{raw}");
        }
    }
}
