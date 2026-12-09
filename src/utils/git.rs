use crate::prelude::*;

const DIFF_EXCLUDES: &str = "':(exclude)Cargo.lock'";

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

async fn run_git(tx: &Sender<Bytes>, path: &Path, git_args: &str) -> Result<CommandResult> {
    let dir_q = shell_quote(&path.to_string_lossy());
    let cmd = format!("cd {dir_q} && git {git_args}");

    match Dialog::confirmed_script(tx, cmd, Duration::from_secs(120)).await? {
        Some(res) => Ok(res),
        None => Err(Error::OperationTimeout.into()),
    }
}

/// Checks whether `path` is inside a git working tree (including subdirectories).
pub async fn ensure_git_repo(tx: &Sender<Bytes>, path: &Path) -> Result<()> {
    let res = run_git(tx, path, "rev-parse --is-inside-work-tree").await?;
    if !res.success || res.stdout.trim() != "true" {
        return Err(Error::Custom(format!(
            "Path `{}` is not inside a git repository.",
            path.display()
        ))
        .into());
    }
    Ok(())
}

async fn run_git_diff(tx: &Sender<Bytes>, path: &Path, extra_args: &str) -> Result<String> {
    let args = format!("diff {extra_args} -- . {DIFF_EXCLUDES}");
    let res = run_git(tx, path, &args).await?;
    if !res.success {
        return Err(Error::Custom(format!("Git diff failed: {}", res.stderr)).into());
    }
    Ok(res.stdout)
}

/// Checks whether there are unstaged or untracked changes not yet added to the index.
pub async fn has_unstaged_changes(tx: &Sender<Bytes>, path: &Path) -> Result<bool> {
    ensure_git_repo(tx, path).await?;

    let res = run_git(tx, path, "status --porcelain").await?;
    if !res.success {
        return Err(Error::Custom(format!("Git status failed: {}", res.stderr)).into());
    }

    let has_unstaged = res.stdout.lines().any(|line| {
        if line.len() < 2 {
            return false;
        }
        let bytes = line.as_bytes();
        (bytes[0] == b'?' && bytes[1] == b'?') || bytes[1] != b' '
    });

    Ok(has_unstaged)
}

/// Checks whether there are any staged, unstaged, or untracked changes in the working tree.
pub async fn has_uncommitted_changes(tx: &Sender<Bytes>, path: &Path) -> Result<bool> {
    ensure_git_repo(tx, path).await?;

    let res = run_git(tx, path, "status --porcelain").await?;
    if !res.success {
        return Err(Error::Custom(format!("Git status failed: {}", res.stderr)).into());
    }

    Ok(!res.stdout.trim().is_empty())
}

/// Stages all changes in the repository (`git add -A`).
pub async fn execute_git_add_all(tx: &Sender<Bytes>, path: &Path) -> Result<()> {
    ensure_git_repo(tx, path).await?;

    let res = run_git(tx, path, "add -A").await?;
    if !res.success {
        return Err(Error::Custom(format!("Git add failed: {}", res.stderr)).into());
    }

    Ok(())
}

/// Scrapes out diff of the current working tree (or staged changes if `staged_only` is true).
pub async fn get_git_diff(tx: &Sender<Bytes>, path: &Path, staged_only: bool) -> Result<String> {
    ensure_git_repo(tx, path).await?;

    let diff_staged = run_git_diff(tx, path, "--cached").await?;
    if !diff_staged.trim().is_empty() {
        return Ok(diff_staged);
    }

    if staged_only {
        return Err(Error::Custom(str!("No staged changes in the index (diff is empty).")).into());
    }

    let diff_head = run_git_diff(tx, path, "HEAD").await?;
    if diff_head.trim().is_empty() {
        return Err(Error::Custom(str!(
            "No changes detected in the repository (diff is empty)."
        ))
        .into());
    }

    Ok(diff_head)
}

/// Executes `git commit` with the message (stages all if `stage_all` is true).
pub async fn execute_git_commit(
    tx: &Sender<Bytes>,
    path: &Path,
    message: &str,
    stage_all: bool,
) -> Result<String> {
    ensure_git_repo(tx, path).await?;

    if stage_all {
        execute_git_add_all(tx, path).await?;
    }

    let msg_q = shell_quote(message);
    let res = run_git(tx, path, &format!("commit -m {msg_q}")).await?;
    if !res.success {
        return Err(Error::Custom(format!("Git commit failed: {}", res.stderr)).into());
    }

    Ok(res.stdout.trim().to_string())
}

/// Pushes current HEAD to `remote` / `branch` (defaults to `origin` / `main`).
/// With `set_upstream` the local branch also starts tracking `remote/branch` (`git push -u`).
pub async fn execute_git_push(
    tx: &Sender<Bytes>,
    path: &Path,
    remote: &str,
    branch: &str,
    set_upstream: bool,
) -> Result<String> {
    ensure_git_repo(tx, path).await?;

    let remote_q = shell_quote(remote);
    let refspec_q = shell_quote(&format!("HEAD:{branch}"));
    let flag = if set_upstream { "-u " } else { "" };
    let res = run_git(tx, path, &format!("push {flag}{remote_q} {refspec_q}")).await?;
    if !res.success {
        return Err(Error::Custom(format!("Git push failed: {}", res.stderr)).into());
    }

    let out = res.stdout.trim();
    if out.is_empty() {
        Ok(res.stderr.trim().to_string())
    } else {
        Ok(out.to_string())
    }
}

/// Creates a tag and optionally pushes it to `remote`.
pub async fn execute_git_tag(
    tx: &Sender<Bytes>,
    path: &Path,
    tag: &str,
    message: Option<&str>,
    remote: Option<&str>,
) -> Result<String> {
    ensure_git_repo(tx, path).await?;

    let tag_q = shell_quote(tag);
    if git_tag_exists(tx, path, tag).await? {
        return Err(Error::Custom(format!("Tag `{tag}` already exists in repository.")).into());
    }

    let tag_args = match message {
        Some(msg) => {
            let msg_q = shell_quote(msg);
            format!("tag -a {tag_q} -m {msg_q}")
        }
        None => format!("tag {tag_q}"),
    };

    let tag_out = run_git(tx, path, &tag_args).await?;
    if !tag_out.success {
        return Err(Error::Custom(format!("Git tag failed: {}", tag_out.stderr)).into());
    }

    let mut result = format!("Created tag `{tag}`");

    if let Some(rem) = remote {
        let rem_q = shell_quote(rem);
        let push_out = run_git(tx, path, &format!("push {rem_q} {tag_q}")).await?;
        if !push_out.success {
            return Err(
                Error::Custom(format!("Git push tag `{tag}` failed: {}", push_out.stderr)).into(),
            );
        }

        result.push_str(&format!(" and pushed to `{rem}`"));
    }

    Ok(result)
}

/// Checks whether a tag with the given name already exists in the repository.
pub async fn git_tag_exists(tx: &Sender<Bytes>, path: &Path, tag: &str) -> Result<bool> {
    ensure_git_repo(tx, path).await?;

    let tag_q = shell_quote(tag);
    let existing = run_git(tx, path, &format!("tag -l {tag_q}")).await?;
    if !existing.success {
        return Err(Error::Custom(format!("Git tag lookup failed: {}", existing.stderr)).into());
    }

    Ok(!existing.stdout.trim().is_empty())
}

/// Lists configured remotes (`git remote`).
pub async fn git_remotes(tx: &Sender<Bytes>, path: &Path) -> Result<Vec<String>> {
    ensure_git_repo(tx, path).await?;

    let res = run_git(tx, path, "remote").await?;
    if !res.success {
        return Err(Error::Custom(format!("Git remote lookup failed: {}", res.stderr)).into());
    }

    Ok(res
        .stdout
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect())
}

/// Adds a remote (`git remote add <name> <url>`).
pub async fn execute_git_remote_add(
    tx: &Sender<Bytes>,
    path: &Path,
    name: &str,
    url: &str,
) -> Result<()> {
    ensure_git_repo(tx, path).await?;

    let res = run_git(
        tx,
        path,
        &format!("remote add {} {}", shell_quote(name), shell_quote(url)),
    )
    .await?;
    if !res.success {
        return Err(Error::Custom(format!("Git remote add failed: {}", res.stderr)).into());
    }

    Ok(())
}

/// Checks whether the current branch already has an upstream configured.
pub async fn git_has_upstream(tx: &Sender<Bytes>, path: &Path) -> Result<bool> {
    ensure_git_repo(tx, path).await?;

    let res = run_git(
        tx,
        path,
        "rev-parse --abbrev-ref --symbolic-full-name '@{u}'",
    )
    .await?;
    Ok(res.success && !res.stdout.trim().is_empty())
}

/// Returns the current branch name (`None` on a detached HEAD).
pub async fn current_branch(tx: &Sender<Bytes>, path: &Path) -> Result<Option<String>> {
    ensure_git_repo(tx, path).await?;

    let res = run_git(tx, path, "branch --show-current").await?;
    if !res.success {
        return Err(Error::Custom(format!("Git branch lookup failed: {}", res.stderr)).into());
    }

    let name = res.stdout.trim();
    Ok((!name.is_empty()).then(|| name.to_string()))
}

/// Lists local branches.
pub async fn list_local_branches(tx: &Sender<Bytes>, path: &Path) -> Result<Vec<String>> {
    ensure_git_repo(tx, path).await?;

    let res = run_git(
        tx,
        path,
        "for-each-ref --format='%(refname:short)' refs/heads",
    )
    .await?;
    if !res.success {
        return Err(Error::Custom(format!("Git branch list failed: {}", res.stderr)).into());
    }

    Ok(res
        .stdout
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect())
}

/// Lists remote branches as `(remote, branch)` pairs (without `<remote>/HEAD`).
pub async fn list_remote_branches(
    tx: &Sender<Bytes>,
    path: &Path,
) -> Result<Vec<(String, String)>> {
    ensure_git_repo(tx, path).await?;

    let res = run_git(
        tx,
        path,
        "for-each-ref --format='%(refname:short)' refs/remotes",
    )
    .await?;
    if !res.success {
        return Err(Error::Custom(format!("Git remote branch list failed: {}", res.stderr)).into());
    }

    Ok(res
        .stdout
        .lines()
        .map(str::trim)
        .filter_map(|l| l.split_once('/'))
        .filter(|(_, b)| !b.is_empty() && *b != "HEAD")
        .map(|(r, b)| (r.to_string(), b.to_string()))
        .collect())
}

/// Validates a branch name with `git check-ref-format --branch`.
pub async fn is_valid_branch_name(tx: &Sender<Bytes>, path: &Path, name: &str) -> Result<bool> {
    ensure_git_repo(tx, path).await?;

    let res = run_git(
        tx,
        path,
        &format!("check-ref-format --branch {}", shell_quote(name)),
    )
    .await?;
    Ok(res.success)
}

/// How to perform a branch switch.
pub enum SwitchMode<'a> {
    /// Switch to an existing local branch.
    Existing,
    /// Create a new branch from the current HEAD and switch to it.
    Create,
    /// Create a local branch tracking `<remote>/<name>` and switch to it.
    TrackRemote(&'a str),
}

/// Switches to the branch `name`.
pub async fn execute_git_switch(
    tx: &Sender<Bytes>,
    path: &Path,
    name: &str,
    mode: SwitchMode<'_>,
) -> Result<String> {
    ensure_git_repo(tx, path).await?;

    let name_q = shell_quote(name);
    let args = match mode {
        SwitchMode::Existing => format!("switch {name_q}"),
        SwitchMode::Create => format!("switch -c {name_q}"),
        SwitchMode::TrackRemote(remote) => {
            let start_q = shell_quote(&format!("{remote}/{name}"));
            format!("switch -c {name_q} --track {start_q}")
        }
    };

    let res = run_git(tx, path, &args).await?;
    if !res.success {
        let hint = if res.stderr.contains("would be overwritten") {
            "\n\nCommit or stash your local changes first."
        } else {
            ""
        };
        return Err(Error::Custom(format!(
            "Git switch failed: {}{hint}",
            res.stderr.trim()
        ))
        .into());
    }

    // git prints "Switched to ..." to stderr
    let out = [res.stdout.trim(), res.stderr.trim()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    Ok(out)
}
