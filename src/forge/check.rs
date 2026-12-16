//! Compiler diagnostics of a Rust workspace: `cargo check` or `cargo clippy` on the client.

use super::{
    cargo::Workspace,
    diag::{self, Findings},
    io, lang,
};
use crate::prelude::*;

/// `cargo check` / `cargo clippy` as a short-lived process on the client: over the whole workspace,
/// or, when the project directory is only a part of it, over the packages of that part.
pub async fn run_compiler(
    tx: &Sender<Bytes>,
    root: &Path,
    clippy: bool,
    ws: &Workspace,
) -> Result<Findings> {
    if ws.packages.is_empty() {
        return Ok(Findings::skipped(
            "There are no crates in this directory: nothing to check.",
        ));
    }
    let sub = if clippy { "clippy" } else { "check" };
    let clippy_guard = if clippy {
        "cargo clippy --version >/dev/null 2>&1 || { echo 'clippy is not installed (rustup component add clippy)' >&2; exit 3; }\n"
    } else {
        ""
    };
    let scope = if ws.is_scoped() {
        ws.package_flags()
    } else {
        let excl: String = ws
            .ignored
            .iter()
            .map(|n| format!(" --exclude {}", lang::shell_quote(n)))
            .collect();
        format!(" --workspace{excl}")
    };
    let script = format!(
        "command -v cargo >/dev/null 2>&1 || {{ echo 'cargo not found in PATH' >&2; exit 127; }}\n\
         {clippy_guard}\
         ERR=$(mktemp 2>/dev/null || echo \"/tmp/forge_err_$$\")\n\
         NICE=''; command -v nice >/dev/null 2>&1 && NICE='nice -n 10'\n\
         CARGO_TERM_COLOR=never $NICE cargo {sub}{scope} --all-targets --message-format=json-diagnostic-short 2>\"$ERR\" | grep '\"reason\":\"compiler-message\"' | head -n 3000\n\
         echo '###STDERR'\n\
         tail -n 15 \"$ERR\"\n\
         rm -f \"$ERR\"\n\
         exit 0"
    );

    let res = io::sh_long(tx, root, &script).await?;
    if !res.success {
        return Ok(Findings::skipped(&format!(
            "`cargo {sub}` could not be started: {}",
            res.stderr.trim()
        )));
    }

    let (json, err) = res
        .stdout
        .split_once("###STDERR")
        .unwrap_or((&res.stdout, ""));
    let diagnostics = diag::parse_messages(json, root, &ws.root_path());
    if diagnostics.is_empty() {
        let errors: Vec<&str> = err.lines().filter(|l| l.starts_with("error")).collect();
        if !errors.is_empty() {
            return Ok(Findings::skipped(&format!(
                "`cargo {sub}` produced no diagnostics: {}",
                errors.join(" ")
            )));
        }
    }
    Ok(Findings {
        ran: true,
        note: None,
        diagnostics,
    })
}
