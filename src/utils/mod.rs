//! Helper methods module.

pub mod git;
pub use git::*;

pub mod cargo;
pub use cargo::*;

use crate::prelude::*;

/// The project directory: the `path` parameter, or the current working path of the caller.
pub fn resolve_target_path(path: Option<String>, current_path: Option<PathBuf>) -> Result<PathBuf> {
    match path.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(p) => Ok(PathBuf::from(p)),
        None => current_path
            .ok_or(())
            .or_else(|_| std::env::current_dir().map_err(Into::into)),
    }
}
