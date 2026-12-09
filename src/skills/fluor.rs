use super::git::resolve_target_path;
use crate::{
    fluor::{self, Analyzer, ScanOptions},
    prelude::*,
};

use anylm::Schema;

#[derive(Debug, Deserialize, Schema)]
pub struct ScanAction {
    /// Optional target project directory path. Defaults to current working path if omitted.
    pub path: Option<String>,
    /// Optional filter by package or target name (substring match). Scans everything if omitted.
    pub crate_filter: Option<String>,
    /// Include private items in the syntax skeleton. Defaults to `true`.
    pub include_private: Option<bool>,
    /// Collect calls made inside functions. Defaults to `true`.
    pub include_calls: Option<bool>,
    /// Compiler analysis mode: `check` (default, `cargo check`), `clippy` (slower, more hints) or `off` (fastest).
    pub analyzer: Option<String>,
    /// Max items per list in the reports. Defaults to 50.
    pub max_items: Option<u32>,
}

#[log(path = %query.payload.path.as_deref().unwrap_or("default"))]
pub async fn handle_scan(tx: Sender<Bytes>, query: ToolQuery<ScanAction>) -> Result<()> {
    let ToolQuery {
        current_path,
        payload,
        ..
    } = query;

    let root = resolve_target_path(payload.path, current_path)?;

    let analyzer = match payload
        .analyzer
        .as_deref()
        .map(|s| s.trim().to_lowercase())
        .as_deref()
    {
        None | Some("") | Some("check") => Analyzer::Check,
        Some("clippy") => Analyzer::Clippy,
        Some("off") | Some("none") => Analyzer::Off,
        Some(other) => {
            return Err(Error::Custom(format!(
                "Unknown analyzer `{other}` (use `check`, `clippy` or `off`)."
            ))
            .into());
        }
    };

    let defaults = ScanOptions::default();
    let opts = ScanOptions {
        crate_filter: payload
            .crate_filter
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        include_private: payload.include_private.unwrap_or(defaults.include_private),
        include_calls: payload.include_calls.unwrap_or(defaults.include_calls),
        analyzer,
        max_items: payload
            .max_items
            .map(|n| n as usize)
            .unwrap_or(defaults.max_items),
    };

    let summary = fluor::scan(&tx, &root, &opts).await?;
    info!("Fluor scan finished for `{}`", root.display());

    tx.send(Event::Answer(summary).into()).await?;
    Ok(())
}
