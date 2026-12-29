//! The `git` skill: diff, commit, push, tag and branch.

use crate::{
    git::{commit, ops},
    prelude::*,
};

use anylm::Schema;

/// Parameters of the `diff` tool.
#[derive(Debug, Deserialize, Schema)]
pub struct DiffAction {
    /// Optional target repository directory path. Defaults to current working path if omitted.
    pub path: Option<String>,
}

/// Parameters of the `commit` tool.
#[derive(Debug, Deserialize, Schema)]
pub struct CommitAction {
    /// Optional target repository directory path. Defaults to current working path if omitted.
    pub path: Option<String>,
}

/// Parameters of the `push` tool.
#[derive(Debug, Deserialize, Schema)]
pub struct PushAction {
    /// Optional target repository directory path. Defaults to current working path if omitted.
    pub path: Option<String>,
    /// Target branch name. Defaults to `main` if omitted.
    pub branch: Option<String>,
    /// Git remote name. Defaults to `origin` if omitted.
    pub remote: Option<String>,
}

/// Parameters of the `tag` tool.
#[derive(Debug, Deserialize, Schema)]
pub struct TagAction {
    /// Optional target repository directory path. Defaults to current working path if omitted.
    pub path: Option<String>,
    /// Explicit tag name, e.g. `v0.2.4`. If omitted, resolved from Cargo.toml.
    pub tag: Option<String>,
    /// Optional annotated tag message.
    pub message: Option<String>,
    /// Push tag to remote after creation. Defaults to `true`.
    pub push: Option<bool>,
}

/// Parameters of the `branch` tool.
#[derive(Debug, Deserialize, Schema)]
pub struct BranchAction {
    /// Optional target repository directory path. Defaults to current working path if omitted.
    pub path: Option<String>,
    /// Branch to switch to. If omitted, the user picks one from a list of local and remote branches.
    pub name: Option<String>,
    /// Create the branch from the current HEAD if it does not exist. If omitted, the user is asked.
    pub create: Option<bool>,
}

/// Shows the changes of the repository.
#[log(path = %query.payload.path.as_deref().unwrap_or("default"))]
pub async fn handle_diff(tx: Sender<Bytes>, query: ToolQuery<DiffAction>) -> Result<()> {
    let ToolQuery {
        current_path,
        payload,
        ..
    } = query;
    let root = utils::resolve_target_path(payload.path, current_path)?;

    let answer = ops::diff(&tx, &root).await?;
    event!(Answer(answer))?;
    Ok(())
}

/// Commits the changes with a message chosen by the user.
#[log(path = %query.payload.path.as_deref().unwrap_or("default"))]
pub async fn handle_commit(tx: Sender<Bytes>, query: ToolQuery<CommitAction>) -> Result<()> {
    let ToolQuery {
        current_path,
        payload,
        ..
    } = query;
    let root = utils::resolve_target_path(payload.path, current_path)?;

    let answer = commit::run_commit_flow(&tx, &root).await?;
    info!("Git commit executed in `{}`", root.display());
    event!(Answer(answer))?;
    Ok(())
}

/// Pushes the current HEAD.
#[log(path = %query.payload.path.as_deref().unwrap_or("default"))]
pub async fn handle_push(tx: Sender<Bytes>, query: ToolQuery<PushAction>) -> Result<()> {
    let ToolQuery {
        current_path,
        payload,
        ..
    } = query;
    let root = utils::resolve_target_path(payload.path, current_path)?;

    let answer = ops::push(
        &tx,
        &root,
        payload.branch.as_deref(),
        payload.remote.as_deref(),
    )
    .await?;
    event!(Answer(answer))?;
    Ok(())
}

/// Creates a tag.
#[log(path = %query.payload.path.as_deref().unwrap_or("default"))]
pub async fn handle_tag(tx: Sender<Bytes>, query: ToolQuery<TagAction>) -> Result<()> {
    let ToolQuery {
        current_path,
        payload,
        ..
    } = query;
    let root = utils::resolve_target_path(payload.path, current_path)?;

    let answer = ops::tag(
        &tx,
        &root,
        payload.tag.as_deref(),
        payload.message.as_deref(),
        payload.push.unwrap_or(true),
    )
    .await?;
    event!(Answer(answer))?;
    Ok(())
}

/// Lists, creates or switches branches.
#[log(path = %query.payload.path.as_deref().unwrap_or("default"))]
pub async fn handle_branch(tx: Sender<Bytes>, query: ToolQuery<BranchAction>) -> Result<()> {
    let ToolQuery {
        current_path,
        payload,
        ..
    } = query;
    let root = utils::resolve_target_path(payload.path, current_path)?;

    let answer = ops::branch(&tx, &root, payload.name, payload.create).await?;
    event!(Answer(answer))?;
    Ok(())
}
