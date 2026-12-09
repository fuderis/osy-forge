use crate::{
    prelude::*,
    utils::{self, cargo},
};

use anylm::{
    IntoSchema, Messages, Schema,
    completions::{Chunk, Completions},
};

#[derive(Debug, Deserialize, Schema)]
pub struct DiffAction {
    /// Optional target repository directory path. Defaults to current working path if omitted.
    pub path: Option<String>,
}

#[derive(Debug, Deserialize, Schema)]
pub struct CommitAction {
    /// Optional target repository directory path. Defaults to current working path if omitted.
    pub path: Option<String>,
}

#[derive(Debug, Deserialize, Schema)]
pub struct PushAction {
    /// Optional target repository directory path. Defaults to current working path if omitted.
    pub path: Option<String>,
    /// Target branch name. Defaults to `main` if omitted.
    pub branch: Option<String>,
    /// Git remote name. Defaults to `origin` if omitted.
    pub remote: Option<String>,
}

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

#[derive(Debug, Deserialize, Schema)]
pub struct ReleaseAction {
    /// Optional target repository directory path. Defaults to current working path if omitted.
    pub path: Option<String>,
    /// Target branch name to push. Defaults to `main` if omitted.
    pub branch: Option<String>,
    /// Optional explicit version or tag override (e.g. `0.2.4` or `v0.2.4`).
    pub version: Option<String>,
}

#[derive(Debug, Deserialize, Schema)]
pub struct BranchAction {
    /// Optional target repository directory path. Defaults to current working path if omitted.
    pub path: Option<String>,
    /// Branch to switch to. If omitted, the user picks one from a list of local and remote branches.
    pub name: Option<String>,
    /// Create the branch from the current HEAD if it does not exist. If omitted, the user is asked.
    pub create: Option<bool>,
}

#[log(path = %query.payload.path.as_deref().unwrap_or("default"))]
pub async fn handle_diff(tx: Sender<Bytes>, query: ToolQuery<DiffAction>) -> Result<()> {
    let ToolQuery {
        current_path,
        payload,
        ..
    } = query;

    let target_path = resolve_target_path(payload.path, current_path)?;

    tx.send(Event::Thinking("Checking git repository and diff...".into()).into())
        .await?;
    let diff = utils::get_git_diff(&tx, &target_path, false).await?;

    tx.send(Event::Thinking("Analyzing diff via LLM...".into()).into())
        .await?;

    let cfg = Config::get();
    let mut messages = Messages::new()
        .system(vec![cfg.llm.diff_prompt().into()])
        .user(vec![
            format!("Analyze the following git diff:\n\n```diff\n{diff}\n```").into(),
        ]);

    #[derive(Deserialize, Schema)]
    struct DiffAnalysis {
        /// Short summary of structural and logical changes.
        pub summary: String,
    }

    let mut response = Completions::try_from(cfg.llm.diff_options())?
        .schema(DiffAnalysis::schema())
        .send(&mut messages)
        .await?;

    let mut json_str = String::new();
    while let Some(chunk) = response.next().await {
        if let Chunk::Text(text) = chunk? {
            json_str.push_str(&text);
        }
    }

    let analysis: DiffAnalysis = serde_json::from_str(&json_str)
        .map_err(|e| Error::Titled("Failed to parse LLM diff response".into(), e.into()))?;

    info!(
        "Git diff successfully analyzed for path `{}`",
        target_path.display()
    );
    tx.send(Event::Answer(analysis.summary).into()).await?;
    Ok(())
}

#[log(path = %query.payload.path.as_deref().unwrap_or("default"))]
pub async fn handle_commit(tx: Sender<Bytes>, query: ToolQuery<CommitAction>) -> Result<()> {
    let ToolQuery {
        current_path,
        payload,
        ..
    } = query;

    let target_path = resolve_target_path(payload.path, current_path)?;

    match run_commit_flow(&tx, &target_path).await? {
        CommitFlowResult::Committed(msg) => {
            info!("Git commit executed in `{}`", target_path.display());
            tx.send(Event::Answer(msg).into()).await?;
        }
        CommitFlowResult::Cancelled(reason) => {
            tx.send(Event::Answer(reason).into()).await?;
        }
    }

    Ok(())
}

#[log(path = %query.payload.path.as_deref().unwrap_or("default"))]
pub async fn handle_push(tx: Sender<Bytes>, query: ToolQuery<PushAction>) -> Result<()> {
    let ToolQuery {
        current_path,
        payload,
        ..
    } = query;

    let target_path = resolve_target_path(payload.path, current_path)?;
    let branch = payload
        .branch
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("main");
    let remote = payload
        .remote
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("origin");

    tx.send(Event::Thinking(format!("Pushing `{branch}` to `{remote}`...")).into())
        .await?;

    let output = utils::execute_git_push(&tx, &target_path, remote, branch, false).await?;
    info!(
        "Pushed `{branch}` to `{remote}` in `{}`",
        target_path.display()
    );

    let msg = if output.is_empty() {
        format!("Pushed `{branch}` to `{remote}`.")
    } else {
        format!("Pushed `{branch}` to `{remote}`:\n\n```\n{output}\n```")
    };

    tx.send(Event::Answer(msg).into()).await?;
    Ok(())
}

#[log(path = %query.payload.path.as_deref().unwrap_or("default"))]
pub async fn handle_tag(tx: Sender<Bytes>, query: ToolQuery<TagAction>) -> Result<()> {
    let ToolQuery {
        current_path,
        payload,
        ..
    } = query;

    let target_path = resolve_target_path(payload.path, current_path)?;
    let should_push = payload.push.unwrap_or(true);

    tx.send(Event::Thinking("Resolving tag name...".into()).into())
        .await?;

    let tag = match payload
        .tag
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(t) => normalize_tag(t),
        None => {
            let Some((ver, _)) = pick_release_version(&tx, &target_path, None).await? else {
                tx.send(
                    Event::Answer("Tag operation was cancelled by the user.".to_string()).into(),
                )
                .await?;
                return Ok(());
            };
            normalize_tag(&ver)
        }
    };

    tx.send(Event::Thinking(format!("Creating tag `{tag}`...")).into())
        .await?;
    let remote = should_push.then_some("origin");
    let status =
        utils::execute_git_tag(&tx, &target_path, &tag, payload.message.as_deref(), remote).await?;

    info!("Tag `{tag}` processed in `{}`", target_path.display());
    tx.send(Event::Answer(format!("{status}.")).into()).await?;
    Ok(())
}

#[log(path = %query.payload.path.as_deref().unwrap_or("default"))]
pub async fn handle_release(tx: Sender<Bytes>, query: ToolQuery<ReleaseAction>) -> Result<()> {
    let ToolQuery {
        current_path,
        payload,
        ..
    } = query;

    let target_path = resolve_target_path(payload.path, current_path)?;
    let branch = payload
        .branch
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("main");

    utils::ensure_git_repo(&tx, &target_path).await?;

    let mut report_sections = Vec::new();

    // A remote is required for the release: check it first, so nothing is half-done on cancel.
    tx.send(Event::Thinking("Checking git remote...".into()).into())
        .await?;
    let remote = match ensure_remote(&tx, &target_path).await? {
        RemoteResolution::Ready { name, added } => {
            if let Some(msg) = added {
                report_sections.push(msg);
            }
            name
        }
        RemoteResolution::Cancelled(reason) => {
            tx.send(Event::Answer(reason).into()).await?;
            return Ok(());
        }
    };

    tx.send(Event::Thinking("Checking working tree status...".into()).into())
        .await?;
    if utils::has_uncommitted_changes(&tx, &target_path).await? {
        match run_commit_flow(&tx, &target_path).await? {
            CommitFlowResult::Committed(commit_msg) => report_sections.push(commit_msg),
            CommitFlowResult::Cancelled(reason) => {
                tx.send(Event::Answer(reason).into()).await?;
                return Ok(());
            }
        }
    }

    tx.send(Event::Thinking("Resolving release version...".into()).into())
        .await?;
    let Some((version, source)) =
        pick_release_version(&tx, &target_path, payload.version.as_deref()).await?
    else {
        tx.send(Event::Answer("Release cancelled during crate selection.".to_string()).into())
            .await?;
        return Ok(());
    };

    let tag = normalize_tag(&version);

    // The branch has no upstream yet (e.g. the remote was just added): push with `-u`.
    let set_upstream = !utils::git_has_upstream(&tx, &target_path).await?;

    tx.send(Event::Thinking(format!("Pushing `{branch}` to `{remote}`...")).into())
        .await?;
    let push_out =
        utils::execute_git_push(&tx, &target_path, &remote, branch, set_upstream).await?;
    let upstream_note = if set_upstream {
        " (upstream tracking configured)"
    } else {
        ""
    };
    report_sections.push(if push_out.is_empty() {
        format!("Pushed branch `{branch}` to `{remote}`{upstream_note}.")
    } else {
        format!("Pushed branch `{branch}` to `{remote}`{upstream_note}:\n\n```\n{push_out}\n```")
    });

    tx.send(Event::Thinking(format!("Checking tag `{tag}` and pushing release...")).into())
        .await?;

    if utils::git_tag_exists(&tx, &target_path, &tag).await? {
        info!(
            "Tag `{tag}` already exists in `{}`, skipping tag creation",
            target_path.display()
        );
        report_sections.push(format!(
            "Tag `{tag}` already exists (version `{version}` from {source}); skipped creating tag."
        ));
    } else {
        let tag_msg = format!("Release {tag}");
        let tag_status = utils::execute_git_tag(
            &tx,
            &target_path,
            &tag,
            Some(&tag_msg),
            Some(remote.as_str()),
        )
        .await?;
        report_sections.push(format!("{tag_status} (version `{version}` from {source})."));

        info!(
            "Released `{tag}` on `{branch}` in `{}`",
            target_path.display()
        );
    }

    tx.send(Event::Answer(report_sections.join("\n\n")).into())
        .await?;
    Ok(())
}

#[log(path = %query.payload.path.as_deref().unwrap_or("default"))]
pub async fn handle_branch(tx: Sender<Bytes>, query: ToolQuery<BranchAction>) -> Result<()> {
    let ToolQuery {
        current_path,
        payload,
        ..
    } = query;

    let target_path = resolve_target_path(payload.path, current_path)?;
    utils::ensure_git_repo(&tx, &target_path).await?;

    tx.send(Event::Thinking("Reading branches...".into()).into())
        .await?;
    let current = utils::current_branch(&tx, &target_path).await?;
    let locals = utils::list_local_branches(&tx, &target_path).await?;
    let remotes = utils::list_remote_branches(&tx, &target_path).await?;

    // remote-only branches (no local branch with the same name)
    let remote_only: Vec<&(String, String)> = {
        let mut seen = HashSet::new();
        remotes
            .iter()
            .filter(|(_, b)| !locals.contains(b) && seen.insert(b.clone()))
            .collect()
    };

    let mut create = payload.create;

    // 1. target branch: explicit or chosen from the list
    let name = match payload
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(n) => n.to_string(),
        None => {
            let mut options = vec!["➕ Create a new branch...".to_string()];
            options.extend(locals.iter().map(|b| {
                if current.as_deref() == Some(b.as_str()) {
                    format!("**{b}** (current)")
                } else {
                    b.clone()
                }
            }));
            options.extend(
                remote_only
                    .iter()
                    .map(|(r, b)| format!("{b} (remote: `{r}/{b}`)")),
            );

            match Dialog::select(
                &tx,
                "Switch to branch:".to_string(),
                options,
                Duration::from_secs(120),
            )
            .await?
            {
                Some(Some(0)) => {
                    let Some(n) = Dialog::prompt(
                        &tx,
                        "Enter the new branch name:".to_string(),
                        Some("feature/my-branch".to_string()),
                        None,
                        Duration::from_secs(120),
                    )
                    .await?
                    else {
                        return Err(Error::OperationTimeout.into());
                    };
                    let n = n.trim().to_string();
                    if n.is_empty() {
                        tx.send(
                            Event::Answer("Branch switch was cancelled by the user.".into()).into(),
                        )
                        .await?;
                        return Ok(());
                    }
                    create = Some(true);
                    n
                }
                Some(Some(idx)) if idx <= locals.len() => locals[idx - 1].clone(),
                Some(Some(idx)) => remote_only[idx - 1 - locals.len()].1.clone(),
                Some(None) => {
                    tx.send(
                        Event::Answer("Branch switch was cancelled by the user.".into()).into(),
                    )
                    .await?;
                    return Ok(());
                }
                None => return Err(Error::OperationTimeout.into()),
            }
        }
    };

    if !utils::is_valid_branch_name(&tx, &target_path, &name).await? {
        return Err(Error::Custom(format!("`{name}` is not a valid git branch name.")).into());
    }

    if current.as_deref() == Some(name.as_str()) {
        tx.send(Event::Answer(format!("Already on branch `{name}`.")).into())
            .await?;
        return Ok(());
    }

    // 2. how to switch: local / remote tracking / create
    let remote_of = remote_only
        .iter()
        .find(|(_, b)| *b == name)
        .map(|(r, _)| r.clone());

    let mode = if locals.contains(&name) {
        utils::SwitchMode::Existing
    } else if let Some(r) = remote_of.as_deref() {
        utils::SwitchMode::TrackRemote(r)
    } else {
        match create {
            Some(true) => utils::SwitchMode::Create,
            Some(false) => {
                return Err(Error::Custom(format!("Branch `{name}` does not exist.")).into());
            }
            None => {
                let base = current.as_deref().unwrap_or("the current HEAD");
                let answer = Dialog::confirm(
                    &tx,
                    format!("Branch `{name}` does not exist. Create it from `{base}`?"),
                    Some(Confirm::No),
                    Duration::from_secs(120),
                )
                .await?;
                match answer {
                    Some(Confirm::No) => {
                        tx.send(
                            Event::Answer("Branch switch was cancelled by the user.".into()).into(),
                        )
                        .await?;
                        return Ok(());
                    }
                    None => return Err(Error::OperationTimeout.into()),
                    _ => utils::SwitchMode::Create,
                }
            }
        }
    };

    tx.send(Event::Thinking(format!("Switching to `{name}`...")).into())
        .await?;
    let output = utils::execute_git_switch(&tx, &target_path, &name, mode).await?;
    info!("Switched to branch `{name}` in `{}`", target_path.display());

    let msg = if output.is_empty() {
        format!("Switched to branch `{name}`.")
    } else {
        format!("Switched to branch `{name}`:\n\n```\n{output}\n```")
    };
    tx.send(Event::Answer(msg).into()).await?;
    Ok(())
}

enum RemoteResolution {
    Ready {
        name: String,
        /// Report line if the remote was added during this call.
        added: Option<String>,
    },
    Cancelled(String),
}

/// Turns user input like `fuderis/osy-forge` into `https://github.com/fuderis/osy-forge.git`.
/// Full URLs (`https://...`, `ssh://...`, `git@host:...`) are kept as is.
fn normalize_remote_url(input: &str) -> Option<String> {
    let s = input.trim();
    if s.is_empty() || s.chars().any(char::is_whitespace) {
        return None;
    }
    if s.contains("://") || s.starts_with("git@") {
        return Some(s.to_string());
    }

    let path = s.trim_matches('/');
    let path = path.strip_prefix("github.com/").unwrap_or(path);
    let path = path.strip_suffix(".git").unwrap_or(path);

    let parts: Vec<&str> = path.split('/').collect();
    if parts.len() != 2 || parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    Some(format!("https://github.com/{path}.git"))
}

/// Returns the remote to use; if the repository has none, offers to add `origin`.
async fn ensure_remote(tx: &Sender<Bytes>, target_path: &Path) -> Result<RemoteResolution> {
    let remotes = utils::git_remotes(tx, target_path).await?;
    if !remotes.is_empty() {
        let name = if remotes.iter().any(|r| r == "origin") {
            "origin".to_string()
        } else {
            remotes[0].clone()
        };
        return Ok(RemoteResolution::Ready { name, added: None });
    }

    let answer = Dialog::confirm(
        tx,
        "This repository has no git remote. Add one now?".to_string(),
        None,
        Duration::from_secs(120),
    )
    .await?;
    match answer {
        Some(Confirm::No) => {
            return Ok(RemoteResolution::Cancelled(
                "Release cancelled: the repository has no git remote.".to_string(),
            ));
        }
        None => return Err(Error::OperationTimeout.into()),
        _ => {}
    }

    for _ in 0..3 {
        let Some(input) = Dialog::prompt(
            tx,
            "Enter the repository path (e.g. `fuderis/osy-forge`). `https://github.com/` is added automatically; a full URL also works:".to_string(),
            Some("fuderis/osy-forge".to_string()),
            None,
            Duration::from_secs(180),
        )
        .await?
        else {
            return Err(Error::OperationTimeout.into());
        };

        if input.trim().is_empty() {
            return Ok(RemoteResolution::Cancelled(
                "Release cancelled: no repository path was provided.".to_string(),
            ));
        }

        match normalize_remote_url(&input) {
            Some(url) => {
                utils::execute_git_remote_add(tx, target_path, "origin", &url).await?;
                info!("Added remote `origin` -> {url}");
                return Ok(RemoteResolution::Ready {
                    name: "origin".to_string(),
                    added: Some(format!("Added remote `origin`: `{url}`.")),
                });
            }
            None => {
                tx.send(
                    Event::Thinking(
                        "Invalid repository path, expected `owner/repo` or a full URL.".into(),
                    )
                    .into(),
                )
                .await?;
            }
        }
    }

    Ok(RemoteResolution::Cancelled(
        "Release cancelled: could not get a valid repository path.".to_string(),
    ))
}

enum CommitFlowResult {
    Committed(String),
    Cancelled(String),
}

pub(crate) fn resolve_target_path(
    path: Option<String>,
    current_path: Option<PathBuf>,
) -> Result<PathBuf> {
    match path.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(p) => Ok(PathBuf::from(p)),
        None => current_path
            .ok_or(())
            .or_else(|_| std::env::current_dir().map_err(Into::into)),
    }
}

fn normalize_tag(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('v') {
        trimmed.to_string()
    } else {
        format!("v{trimmed}")
    }
}

async fn run_commit_flow(tx: &Sender<Bytes>, target_path: &Path) -> Result<CommitFlowResult> {
    tx.send(Event::Thinking("Checking git status and changes...".into()).into())
        .await?;
    utils::ensure_git_repo(tx, target_path).await?;

    let mut stage_all = false;
    if utils::has_unstaged_changes(tx, target_path).await? {
        let confirmation = Dialog::confirm(
            tx,
            "There are unstaged or untracked changes not added via `git add`. Include them in the commit?".to_string(),
            Some(Confirm::No),
            Duration::from_secs(120),
        )
        .await?;

        match confirmation {
            Some(Confirm::No) => {
                stage_all = false;
            }
            None => return Err(Error::OperationTimeout.into()),
            _ => {
                stage_all = true;
            }
        }
    }

    let diff = utils::get_git_diff(tx, target_path, !stage_all).await?;
    let cfg = Config::get();

    let selected_msg = loop {
        tx.send(Event::Thinking("Generating commit message variants...".into()).into())
            .await?;

        let mut messages = Messages::new()
            .system(vec![cfg.llm.commit_prompt().into()])
            .user(vec![
                format!(
                    "Generate 2 distinct commit message variants for this diff:\n\n```diff\n{diff}\n```"
                )
                .into(),
            ])
            ;

        #[derive(Deserialize, Schema)]
        struct CommitVariants {
            /// A concise single-line commit message summarizing the overall change (max 70-80 chars).
            pub short_message: String,
            /// A standard commit message with a single-line summary header, followed by a brief bulleted list detailing key changes.
            pub detailed_message: String,
        }

        let mut response = Completions::try_from(cfg.llm.diff_options())?
            .schema(CommitVariants::schema())
            .send(&mut messages)
            .await?;

        let mut json_str = String::new();
        while let Some(chunk) = response.next().await {
            if let Chunk::Text(text) = chunk? {
                json_str.push_str(&text);
            }
        }

        let variants: CommitVariants = serde_json::from_str(&json_str)
            .map_err(|e| Error::Titled("Failed to parse commit variants JSON".into(), e.into()))?;

        let format_quote = |text: &str| format!("```text\n{text}\n```\n</br>");

        let select_options = vec![
            "🔄 Regenerate options...".to_string(),
            format!("Short:\n{}", format_quote(&variants.short_message)),
            format!("Detailed:\n{}", format_quote(&variants.detailed_message)),
        ];

        match Dialog::select(
            tx,
            "Choose a commit message variant:".to_string(),
            select_options,
            Duration::from_secs(120),
        )
        .await?
        {
            Some(Some(idx)) => match idx {
                0 => continue,
                1 => break variants.short_message.trim().to_string(),
                2 => break variants.detailed_message.trim().to_string(),
                _ => unreachable!(),
            },
            Some(None) => {
                return Ok(CommitFlowResult::Cancelled(
                    "Commit operation was cancelled by the user.".to_string(),
                ));
            }
            None => return Err(Error::OperationTimeout.into()),
        }
    };

    let commit_output =
        utils::execute_git_commit(tx, target_path, &selected_msg, stage_all).await?;

    Ok(CommitFlowResult::Committed(format!(
        "Committed changes with message: `{}`\n\n```\n{}\n```",
        selected_msg, commit_output
    )))
}

async fn pick_release_version(
    tx: &Sender<Bytes>,
    target_path: &Path,
    explicit_version: Option<&str>,
) -> Result<Option<(String, String)>> {
    if let Some(ver) = explicit_version.map(str::trim).filter(|s| !s.is_empty()) {
        let clean_ver = ver.strip_prefix('v').unwrap_or(ver).to_string();
        return Ok(Some((clean_ver, "explicit parameter".to_string())));
    }

    match cargo::resolve_cargo_version(tx, target_path).await? {
        cargo::VersionResolution::Single(info) => {
            let source = format!("`{}` ({})", info.manifest_path.display(), info.name);
            Ok(Some((info.version, source)))
        }
        cargo::VersionResolution::Multiple(crates) => {
            let options: Vec<String> = crates
                .iter()
                .map(|c| {
                    format!(
                        "**{}** — `v{}` (`{}`)",
                        c.name,
                        c.version,
                        c.manifest_path.display()
                    )
                })
                .collect();

            match Dialog::select(
                tx,
                "Select crate to release version from:".to_string(),
                options,
                Duration::from_secs(120),
            )
            .await?
            {
                Some(Some(idx)) => {
                    let chosen = &crates[idx];
                    let source = format!("`{}` ({})", chosen.manifest_path.display(), chosen.name);
                    Ok(Some((chosen.version.clone(), source)))
                }
                Some(None) => Ok(None),
                None => Err(Error::OperationTimeout.into()),
            }
        }
        cargo::VersionResolution::NoneFound => Err(Error::Custom(
            "Could not determine release version from Cargo.toml (pass `version` explicitly)."
                .into(),
        )
        .into()),
    }
}

#[cfg(test)]
mod tests {
    use super::normalize_remote_url;

    #[test]
    fn remote_url_normalization() {
        let gh = |p: &str| Some(format!("https://github.com/{p}.git"));
        assert_eq!(
            normalize_remote_url("fuderis/osy-forge"),
            gh("fuderis/osy-forge")
        );
        assert_eq!(
            normalize_remote_url("/fuderis/osy-forge/"),
            gh("fuderis/osy-forge")
        );
        assert_eq!(
            normalize_remote_url("fuderis/osy-forge.git"),
            gh("fuderis/osy-forge")
        );
        assert_eq!(
            normalize_remote_url("github.com/fuderis/osy-forge"),
            gh("fuderis/osy-forge")
        );
        assert_eq!(
            normalize_remote_url("https://github.com/fuderis/osy-forge"),
            Some("https://github.com/fuderis/osy-forge".into())
        );
        assert_eq!(
            normalize_remote_url("git@github.com:fuderis/osy-forge.git"),
            Some("git@github.com:fuderis/osy-forge.git".into())
        );
        assert_eq!(normalize_remote_url("just-a-name"), None);
        assert_eq!(normalize_remote_url("a b/c"), None);
        assert_eq!(normalize_remote_url(""), None);
    }
}
