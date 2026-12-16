//! The `forge` skill: architecture scan, analysis, backup, build, tests and release.
//!
//! The modules without a dependency on the agent runtime (`project`, `source`, `lang`, `diag`,
//! `testplan`, `stats`, `unused`) hold the logic and are covered by the tests in `tests/`. The
//! others work with the client machine through scripts (the agent never touches the file system or
//! spawns processes itself): `io` (files, cargo) and `run` (build, tests, compiler diagnostics and
//! the release, which uses the git flows of `crate::git`).
//!
//! Modules:
//!   * `project`: the cargo workspace and the `.gitignore` matcher;
//!   * `source`: the lexer, the module descriptions (`//!`) and the file tree;
//!   * `lang`: languages, the build / test / backup scripts;
//!   * `testplan`: which tests and examples to run;
//!   * `diag`, `stats`, `unused`: the parts of the `pretty` report.

pub mod diag;
pub mod io;
pub mod lang;
pub mod project;
pub mod run;
pub mod source;
pub mod stats;
pub mod testplan;
pub mod unused;

use crate::prelude::*;
use project::Workspace;
use std::sync::OnceLock;
use tokio::sync::{OwnedMutexGuard, OwnedSemaphorePermit, Semaphore};

/// Heavy runs at the same time (each one may start cargo on the client).
const MAX_CONCURRENT: usize = 2;
/// Reports of the skill are written here, relative to the project root.
pub const OUT_DIR: &str = "docs/forge";

/// Holds the project (one heavy run per project at a time) and a slot of the global limiter.
pub struct Guard {
    _lock: OwnedMutexGuard<()>,
    _permit: OwnedSemaphorePermit,
}

pub async fn guard(root: &Path) -> Result<Guard> {
    static LIMITER: OnceLock<Arc<Semaphore>> = OnceLock::new();
    static LOCKS: OnceLock<std::sync::Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();

    let lock = {
        let map = LOCKS.get_or_init(Default::default);
        let mut map = map.lock().unwrap_or_else(|e| e.into_inner());
        map.entry(root.to_path_buf()).or_default().clone()
    };
    let limiter = LIMITER
        .get_or_init(|| Arc::new(Semaphore::new(MAX_CONCURRENT)))
        .clone();

    let lock = lock.lock_owned().await;
    let permit = limiter
        .acquire_owned()
        .await
        .map_err(|e| Error::Custom(format!("The limiter is closed: {e}")))?;
    Ok(Guard {
        _lock: lock,
        _permit: permit,
    })
}

/// Files of the project (ignored ones are left out).
pub struct Snapshot {
    pub files: Vec<io::FileEntry>,
    pub via_git: bool,
}

pub async fn snapshot(tx: &Sender<Bytes>, root: &Path) -> Result<Snapshot> {
    let (list, _rules) = io::list_files(tx, root, false).await?;
    Ok(Snapshot {
        files: list.files,
        via_git: list.via_git,
    })
}

/// Like `snapshot`, but with the reports of this agent (`docs/forge`): for backups.
pub async fn snapshot_with_reports(tx: &Sender<Bytes>, root: &Path) -> Result<Snapshot> {
    let (list, _rules) = io::list_files(tx, root, true).await?;
    Ok(Snapshot {
        files: list.files,
        via_git: list.via_git,
    })
}

impl Snapshot {
    pub fn has(&self, path: &str) -> bool {
        self.files.iter().any(|f| f.path == path)
    }

    /// Names of the files in the root directory.
    pub fn root_names(&self) -> Vec<String> {
        self.files
            .iter()
            .filter(|f| !f.path.contains('/'))
            .map(|f| f.path.clone())
            .collect()
    }
}

/// The cargo workspace of the project: `None` if there is no `Cargo.toml` in the root.
/// Packages whose `Cargo.toml` is ignored by `.gitignore` are dropped.
pub async fn workspace(
    tx: &Sender<Bytes>,
    root: &Path,
    snap: &Snapshot,
) -> Result<Option<Workspace>> {
    if !snap.has("Cargo.toml") {
        return Ok(None);
    }
    let mut ws = io::cargo_metadata(tx, root).await?;
    let listed: HashSet<&str> = snap.files.iter().map(|f| f.path.as_str()).collect();
    ws.retain_dirs(|dir| {
        let manifest = if dir == "." {
            "Cargo.toml".to_string()
        } else {
            format!("{dir}/Cargo.toml")
        };
        listed.contains(manifest.as_str())
    });
    Ok(Some(ws))
}

/// Name of the project: the name of its directory.
pub fn project_name(root: &Path) -> String {
    root.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "project".to_string())
}

/// The text of a generated report for its file: a note on top says that the file is written by the
/// skill and is overwritten by the next run (the Answer gets the report without it).
pub fn with_notice(tool: &str, md: &str) -> String {
    format!(
        "> This file is generated automatically by the `forge` skill (`{tool}` tool). \
         Do not edit it by hand: the next `{tool}` run overwrites it.\n\n{md}"
    )
}
