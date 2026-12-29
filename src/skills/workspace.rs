//! The `workspace` skill: files of the user's project and scripts on the user's machine.
//!
//! Every tool sends one `Event::Workspace` request; the CLI checks and runs it in the directory
//! where it was started, so relative paths are passed as they are.

use crate::{
    prelude::*,
    workspace::{format, paths},
};
use osy_share::{ChangeResult, GrepResult, Workspace, WorkspaceResult};

/// How long a file operation may take, the question to the user included.
const FILE_WAIT: Duration = Duration::from_secs(300);
/// How long a script may take, the question and the sudo password included (the kernel allows the
/// question time plus `script_timeout_secs`).
const SCRIPT_WAIT: Duration = Duration::from_secs(1800);
/// Lines of one `read` if the model does not say.
const DEFAULT_LINES: usize = 400;
/// Bytes of one binary `read`: the base64 text goes to the model.
const MAX_BYTES: u64 = 16 * 1024;

/// Arguments of `stat`.
#[derive(Debug, Deserialize, Schema)]
pub struct StatAction {
    /// File or directory, relative to the working directory.
    pub path: String,
}

/// Arguments of `list`.
#[derive(Debug, Deserialize, Schema)]
pub struct ListAction {
    /// Directory (the working directory if omitted).
    pub path: Option<String>,
    /// How deep to go, 1 (default) is the directory itself.
    pub depth: Option<u8>,
}

/// Arguments of `glob`.
#[derive(Debug, Deserialize, Schema)]
pub struct GlobAction {
    /// Pattern such as `**/*.rs`; without `/` it is looked for at any depth.
    pub pattern: String,
    /// Directory to search (the working directory if omitted).
    pub path: Option<String>,
}

/// Arguments of `grep`.
#[derive(Debug, Deserialize, Schema)]
pub struct GrepAction {
    /// Regular expression.
    pub pattern: String,
    /// File or directory to search (the working directory if omitted).
    pub path: Option<String>,
    /// Search only in files that match this glob.
    pub glob: Option<String>,
    /// The pattern is a plain text.
    pub literal: Option<bool>,
    /// Ignore the case.
    pub ignore_case: Option<bool>,
    /// Lines of context around a match (default 2).
    pub context: Option<u8>,
}

/// Arguments of `read`.
#[derive(Debug, Deserialize, Schema)]
pub struct ReadAction {
    /// File to read.
    pub path: String,
    /// First line, from 1.
    pub start_line: Option<usize>,
    /// Number of lines (default 400).
    pub lines: Option<usize>,
    /// Binary read: first byte. With `offset` or `bytes` the answer is base64.
    pub offset: Option<u64>,
    /// Binary read: number of bytes.
    pub bytes: Option<u64>,
}

/// Arguments of `write`.
#[derive(Debug, Deserialize, Schema)]
pub struct WriteAction {
    /// File to create or replace.
    pub path: String,
    /// The whole new content.
    pub content: String,
    /// `content` is base64 of a binary file.
    pub base64: Option<bool>,
}

/// Arguments of `edit`.
#[derive(Debug, Deserialize, Schema)]
pub struct EditAction {
    /// File to edit.
    pub path: String,
    /// Exact text that occurs once in the file, without the line number prefix of `read`.
    pub old: String,
    /// Text to put instead.
    pub new: String,
}

/// Arguments of `patch`.
#[derive(Debug, Deserialize, Schema)]
pub struct PatchAction {
    /// File to patch.
    pub path: String,
    /// Unified diff with `@@ -a,b +c,d @@` hunks.
    pub diff: String,
}

/// Arguments of `mkdir`.
#[derive(Debug, Deserialize, Schema)]
pub struct MkdirAction {
    /// Directory to create, with the missing parents.
    pub path: String,
}

/// Arguments of `copy`.
#[derive(Debug, Deserialize, Schema)]
pub struct CopyAction {
    /// File or directory to copy.
    pub from: String,
    /// Full new path (not the directory to put it in).
    pub to: String,
}

/// Arguments of `move`.
#[derive(Debug, Deserialize, Schema)]
pub struct MoveAction {
    /// File or directory to move.
    pub from: String,
    /// Full new path (not the directory to put it in).
    pub to: String,
}

/// Arguments of `remove`.
#[derive(Debug, Deserialize, Schema)]
pub struct RemoveAction {
    /// File or directory to remove.
    pub path: String,
    /// Remove a directory with everything inside (the user is asked).
    pub recursive: Option<bool>,
}

/// Arguments of `shell`.
#[derive(Debug, Deserialize, Schema)]
pub struct ShellAction {
    /// Bash script.
    pub code: String,
}

/// Arguments of `python`.
#[derive(Debug, Deserialize, Schema)]
pub struct PythonAction {
    /// Python 3 code.
    pub code: String,
}

/// The data of a file operation; the reason of a failure is the error of the tool.
fn data<T>(result: WorkspaceResult<T>) -> Result<T> {
    result.into_result().map_err(|e| Error::Custom(e).into())
}

fn cleaned(path: &str) -> Result<String> {
    paths::clean(path).map_err(|e| Error::Custom(e).into())
}

fn changeable(path: &str) -> Result<String> {
    paths::clean_for_change(path).map_err(|e| Error::Custom(e).into())
}

fn optional(path: Option<String>) -> Result<String> {
    cleaned(path.as_deref().unwrap_or("."))
}

/// Type, size and modification time of a path.
#[log(path = %query.payload.path)]
pub async fn handle_stat(tx: Sender<Bytes>, query: ToolQuery<StatAction>) -> Result<()> {
    let path = cleaned(&query.payload.path)?;
    let found = data(event!(Stat(path), FILE_WAIT)?)?;
    event!(Answer(format::stat(&found)))?;
    Ok(())
}

/// Entries of a directory.
#[log(path = ?query.payload.path)]
pub async fn handle_list(tx: Sender<Bytes>, query: ToolQuery<ListAction>) -> Result<()> {
    let ListAction { path, depth } = query.payload;
    let path = optional(path)?;
    let found = data(event!(List(&path, depth.unwrap_or(1)), FILE_WAIT)?)?;
    event!(Answer(format::under(&path, format::list(&found))))?;
    Ok(())
}

/// Files whose names match a pattern.
#[log(pattern = %query.payload.pattern)]
pub async fn handle_glob(tx: Sender<Bytes>, query: ToolQuery<GlobAction>) -> Result<()> {
    let GlobAction { pattern, path } = query.payload;
    let path = optional(path)?;
    let found = data(event!(GlobIn(&path, pattern), FILE_WAIT)?)?;
    event!(Answer(format::under(&path, format::glob(&found))))?;
    Ok(())
}

/// Search in the content of files.
#[log(pattern = %query.payload.pattern)]
pub async fn handle_grep(tx: Sender<Bytes>, query: ToolQuery<GrepAction>) -> Result<()> {
    let a = query.payload;
    let path = optional(a.path)?;
    let mut request = Workspace::grep(a.pattern, &path);
    if let Some(glob) = a.glob {
        request = request.only_in(glob);
    }
    if a.literal.unwrap_or(false) {
        request = request.literal();
    }
    if a.ignore_case.unwrap_or(false) {
        request = request.ignoring_case();
    }
    if let Some(lines) = a.context {
        request = request.with_context(lines);
    }
    // `event!` has no options for `grep`, so the request is sent as built
    let found = data(
        request
            .dispatch::<WorkspaceResult<GrepResult>>(&tx, FILE_WAIT)
            .await?,
    )?;
    event!(Answer(format::under(&path, format::grep(&found))))?;
    Ok(())
}

/// Lines or bytes of a file.
#[log(path = %query.payload.path)]
pub async fn handle_read(tx: Sender<Bytes>, query: ToolQuery<ReadAction>) -> Result<()> {
    let a = query.payload;
    let path = cleaned(&a.path)?;
    let result = if a.offset.is_some() || a.bytes.is_some() {
        let len = a.bytes.unwrap_or(MAX_BYTES).min(MAX_BYTES);
        event!(ReadBytes(path, a.offset.unwrap_or(0), len), FILE_WAIT)?
    } else {
        let start = a.start_line.unwrap_or(1).max(1);
        let end = start.saturating_add(a.lines.unwrap_or(DEFAULT_LINES).max(1));
        event!(Read(path, start..end), FILE_WAIT)?
    };
    let found = data(result)?;
    event!(Answer(format::read(&found)))?;
    Ok(())
}

/// Creates or replaces a file.
#[log(path = %query.payload.path)]
pub async fn handle_write(tx: Sender<Bytes>, query: ToolQuery<WriteAction>) -> Result<()> {
    let a = query.payload;
    let path = changeable(&a.path)?;
    let mut request = Workspace::write(path, a.content);
    if let Workspace::Write { base64, .. } = &mut request {
        *base64 = a.base64.unwrap_or(false);
    }
    let done = data(
        request
            .dispatch::<WorkspaceResult<ChangeResult>>(&tx, FILE_WAIT)
            .await?,
    )?;
    event!(Answer(format::change("Written", &done)))?;
    Ok(())
}

/// Replaces an exact text in a file.
#[log(path = %query.payload.path)]
pub async fn handle_edit(tx: Sender<Bytes>, query: ToolQuery<EditAction>) -> Result<()> {
    let a = query.payload;
    let path = changeable(&a.path)?;
    let done = data(event!(Edit(path, a.old, a.new), FILE_WAIT)?)?;
    event!(Answer(format::change("Edited", &done)))?;
    Ok(())
}

/// Applies a unified diff to a file.
#[log(path = %query.payload.path)]
pub async fn handle_patch(tx: Sender<Bytes>, query: ToolQuery<PatchAction>) -> Result<()> {
    let a = query.payload;
    let path = changeable(&a.path)?;
    let done = data(event!(Patch(path, a.diff), FILE_WAIT)?)?;
    event!(Answer(format::change("Patched", &done)))?;
    Ok(())
}

/// Creates a directory.
#[log(path = %query.payload.path)]
pub async fn handle_mkdir(tx: Sender<Bytes>, query: ToolQuery<MkdirAction>) -> Result<()> {
    let path = changeable(&query.payload.path)?;
    let done = data(event!(Mkdir(path), FILE_WAIT)?)?;
    event!(Answer(format::change("Directory", &done)))?;
    Ok(())
}

/// Copies a file or a directory.
#[log(from = %query.payload.from, to = %query.payload.to)]
pub async fn handle_copy(tx: Sender<Bytes>, query: ToolQuery<CopyAction>) -> Result<()> {
    let from = cleaned(&query.payload.from)?;
    let to = changeable(&query.payload.to)?;
    let done = data(event!(Copy(from, to), FILE_WAIT)?)?;
    event!(Answer(format::change("Copied to", &done)))?;
    Ok(())
}

/// Moves or renames a file or a directory.
#[log(from = %query.payload.from, to = %query.payload.to)]
pub async fn handle_move(tx: Sender<Bytes>, query: ToolQuery<MoveAction>) -> Result<()> {
    let from = changeable(&query.payload.from)?;
    let to = changeable(&query.payload.to)?;
    let done = data(event!(Move(from, to), FILE_WAIT)?)?;
    event!(Answer(format::change("Moved to", &done)))?;
    Ok(())
}

/// Removes a file or a directory.
#[log(path = %query.payload.path)]
pub async fn handle_remove(tx: Sender<Bytes>, query: ToolQuery<RemoveAction>) -> Result<()> {
    let a = query.payload;
    let path = changeable(&a.path)?;
    let recursive = a.recursive.unwrap_or(false);

    // large and numerous files are not saved by the client: a whole directory needs a yes
    if recursive {
        let question = format!(
            "Remove `{path}` with everything inside? Large files cannot be restored. \
             If it is a symlink, the directory it points to is removed."
        );
        let answer = event!(Confirm(question, No), FILE_WAIT)?;
        if !matches!(answer, Confirm::Yes | Confirm::Always) {
            event!(Answer("The user declined to remove the directory."))?;
            return Ok(());
        }
    }

    let done = data(event!(Remove(path, recursive), FILE_WAIT)?)?;
    event!(Answer(format::change("Removed", &done)))?;
    Ok(())
}

/// Runs a bash script on the user's machine.
#[log()]
pub async fn handle_shell(tx: Sender<Bytes>, query: ToolQuery<ShellAction>) -> Result<()> {
    // `true`: the client classifies the script and asks the user unless it is provably safe
    let output = event!(Shell(query.payload.code, true), SCRIPT_WAIT)?;
    event!(Answer(format::command(&output)))?;
    Ok(())
}

/// Runs Python code on the user's machine.
#[log()]
pub async fn handle_python(tx: Sender<Bytes>, query: ToolQuery<PythonAction>) -> Result<()> {
    let output = event!(Python(query.payload.code, true), SCRIPT_WAIT)?;
    event!(Answer(format::command(&output)))?;
    Ok(())
}
