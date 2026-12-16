//! The git operations of the `git` tool: diff (with an LLM summary), push, tag and branch
//! switching. The commit has its own module (`commit`): it is shared with the release.

use super::refs;
use crate::{
    prelude::*,
    utils::{self, cargo},
};

use anylm::{
    IntoSchema, Messages, Schema,
    completions::{Chunk, Completions},
};

/// Analyzes the changes of the working tree with the LLM.
pub async fn diff(tx: &Sender<Bytes>, root: &Path) -> Result<String> {
    event!(Thinking("Checking git repository and diff..."))?;
    let diff = utils::get_git_diff(tx, root, false).await?;

    event!(Thinking("Analyzing diff via LLM..."))?;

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
        root.display()
    );
    Ok(analysis.summary)
}

/// Pushes `branch` (default `main`) to `remote` (default `origin`).
pub async fn push(
    tx: &Sender<Bytes>,
    root: &Path,
    branch: Option<&str>,
    remote: Option<&str>,
) -> Result<String> {
    let branch = branch
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("main");
    let remote = remote
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("origin");

    event!(Thinking("Pushing `{branch}` to `{remote}`..."))?;

    let output = utils::execute_git_push(tx, root, remote, branch, false).await?;
    info!("Pushed `{branch}` to `{remote}` in `{}`", root.display());

    Ok(if output.is_empty() {
        format!("Pushed `{branch}` to `{remote}`.")
    } else {
        format!("Pushed `{branch}` to `{remote}`:\n\n```\n{output}\n```")
    })
}

/// Creates a version tag (given, or resolved from Cargo.toml) and optionally pushes it.
pub async fn tag(
    tx: &Sender<Bytes>,
    root: &Path,
    tag: Option<&str>,
    message: Option<&str>,
    push: bool,
) -> Result<String> {
    event!(Thinking("Resolving tag name..."))?;

    let tag = match tag.map(str::trim).filter(|s| !s.is_empty()) {
        Some(t) => refs::normalize_tag(t),
        None => {
            let Some((ver, _)) = pick_release_version(tx, root, None).await? else {
                return Ok("Tag operation was cancelled by the user.".to_string());
            };
            refs::normalize_tag(&ver)
        }
    };

    event!(Thinking("Creating tag `{tag}`..."))?;
    let remote = push.then_some("origin");
    let status = utils::execute_git_tag(tx, root, &tag, message, remote).await?;

    info!("Tag `{tag}` processed in `{}`", root.display());
    Ok(format!("{status}."))
}

/// Switches to a branch: the given one, or one picked from the list of local and remote branches.
pub async fn branch(
    tx: &Sender<Bytes>,
    root: &Path,
    requested: Option<String>,
    create: Option<bool>,
) -> Result<String> {
    utils::ensure_git_repo(tx, root).await?;

    event!(Thinking("Reading branches..."))?;
    let current = utils::current_branch(tx, root).await?;
    let locals = utils::list_local_branches(tx, root).await?;
    let remotes = utils::list_remote_branches(tx, root).await?;

    // remote-only branches (no local branch with the same name)
    let remote_only: Vec<&(String, String)> = {
        let mut seen = HashSet::new();
        remotes
            .iter()
            .filter(|(_, b)| !locals.contains(b) && seen.insert(b.clone()))
            .collect()
    };

    let mut create = create;

    // 1. target branch: explicit or chosen from the list
    let name = match requested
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

            match event!(
                Dialog::select("Switch to branch:".to_string(), options),
                120
            )? {
                Some(Some(0)) => {
                    let Some::<String>(n) = event!(
                        Dialog::prompt(
                            "Enter the new branch name:".to_string(),
                            Some("feature/my-branch".to_string()),
                            None
                        ),
                        Duration::from_secs(120)
                    )?
                    else {
                        return Err(Error::OperationTimeout.into());
                    };
                    let n = n.trim().to_string();
                    if n.is_empty() {
                        return Ok("Branch switch was cancelled by the user.".to_string());
                    }
                    create = Some(true);
                    n
                }
                Some(Some(idx)) if idx <= locals.len() => locals[idx - 1].clone(),
                Some(Some(idx)) => remote_only[idx - 1 - locals.len()].1.clone(),
                Some(None) => {
                    return Ok("Branch switch was cancelled by the user.".to_string());
                }
                None => return Err(Error::OperationTimeout.into()),
            }
        }
    };

    if !utils::is_valid_branch_name(tx, root, &name).await? {
        return Err(Error::Custom(format!("`{name}` is not a valid git branch name.")).into());
    }

    if current.as_deref() == Some(name.as_str()) {
        return Ok(format!("Already on branch `{name}`."));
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
                let answer = event!(
                    Dialog::confirm(
                        format!("Branch `{name}` does not exist. Create it from `{base}`?"),
                        Some(Confirm::No)
                    ),
                    120
                )?;
                match answer {
                    Some(Confirm::No) => {
                        return Ok("Branch switch was cancelled by the user.".to_string());
                    }
                    None => return Err(Error::OperationTimeout.into()),
                    _ => utils::SwitchMode::Create,
                }
            }
        }
    };

    event!(Thinking("Switching to `{name}`..."))?;

    let output = utils::execute_git_switch(tx, root, &name, mode).await?;
    info!("Switched to branch `{name}` in `{}`", root.display());

    Ok(if output.is_empty() {
        format!("Switched to branch `{name}`.")
    } else {
        format!("Switched to branch `{name}`:\n\n```\n{output}\n```")
    })
}

/// The version for a tag: given, from Cargo.toml, or from the crate that the user selects.
pub async fn pick_release_version(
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

            match event!(
                Dialog::select("Select crate to release version from:".to_string(), options),
                120
            )? {
                Some(Some::<usize>(idx)) => {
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
