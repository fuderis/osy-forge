//! Helper methods module.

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

/// Wraps the value in single quotes for a POSIX shell.
pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Keeps the first quarter and the last three quarters of an overlong text and marks the cut.
pub fn clip_middle(text: &str, max_chars: usize) -> String {
    let total = text.chars().count();
    if total <= max_chars {
        return text.to_owned();
    }

    let head_len = max_chars / 4;
    let tail_len = max_chars - head_len;
    let head: String = text.chars().take(head_len).collect();
    let tail: String = text.chars().skip(total - tail_len).collect();
    format!(
        "{head}\n[... {} characters omitted ...]\n{tail}",
        total - max_chars
    )
}
