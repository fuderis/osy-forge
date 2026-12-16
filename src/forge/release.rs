//! The release: checks first, git after.
//!
//!   1. the git remote (GitHub or GitLab; offered to be added if missing) and the version are
//!      settled first, so every question to the user comes before the long work;
//!   2. all tests run, then the whole project is built with the release profile;
//!      if either fails, nothing is committed or pushed;
//!   3. pending changes are committed (message written by the LLM, chosen by the user);
//!   4. the branch is pushed (upstream is set when needed) and the version tag is created and pushed.

use super::{
    io,
    lang::{self, BuildOpts},
    run,
};
use crate::{
    git::{
        commit::{self, RemoteResolution},
        ops, refs,
    },
    prelude::*,
    utils,
};

/// Runs the release and returns the report for the Answer.
pub async fn release(
    tx: &Sender<Bytes>,
    root: &Path,
    branch: &str,
    version: Option<&str>,
) -> Result<String> {
    utils::ensure_git_repo(tx, root).await?;
    let mut report: Vec<String> = Vec::new();

    // ---- 1. remote and version ----
    event!(Thinking("Checking git remote..."))?;
    let remote = match commit::ensure_remote(tx, root).await? {
        RemoteResolution::Ready { name, added } => {
            report.extend(added);
            name
        }
        RemoteResolution::Cancelled(reason) => return Ok(reason),
    };

    event!(Thinking("Resolving release version..."))?;
    let Some((version, source)) = ops::pick_release_version(tx, root, version).await? else {
        return Ok("Release cancelled during crate selection.".to_string());
    };
    let tag = refs::normalize_tag(&version);

    // ---- 2. tests and the release build, before anything is committed ----
    event!(Thinking("Looking for the build system..."))?;
    let names = io::root_names(tx, root).await?;
    let langs = lang::detect(&names);

    if langs.is_empty() {
        report.push(
            "No build system detected: the tests and the release build were skipped.".to_string(),
        );
    } else {
        event!(Thinking("Running all tests before the release..."))?;
        let tests = run::test(tx, root, &names, &langs, None, &BuildOpts::default()).await?;
        if !tests.ok {
            return Ok(format!(
                "Release aborted: the tests failed. Nothing was committed or pushed.\n\n{}",
                tests.md
            ));
        }
        report.push(tests.summary);

        event!(Thinking(
            "Building the whole project with the release profile..."
        ))?;
        let opts = BuildOpts {
            profile: Some("release".to_string()),
            workspace: true,
            ..Default::default()
        };
        let built = run::build(tx, root, &names, &langs, &opts).await?;
        if !built.ok {
            return Ok(format!(
                "Release aborted: the release build failed. Nothing was committed or pushed.\n\n{}",
                built.md
            ));
        }
        report.push(format!("Release build of all crates:\n{}", built.summary));
    }

    // ---- 3. commit ----
    event!(Thinking("Checking working tree status..."))?;
    if utils::has_uncommitted_changes(tx, root).await? {
        report.push(commit::run_commit_flow(tx, root).await?);
    }

    // ---- 4. push and tag ----
    // The branch has no upstream yet (e.g. the remote was just added): push with `-u`.
    let set_upstream = !utils::git_has_upstream(tx, root).await?;

    event!(Thinking("Pushing `{branch}` to `{remote}`..."))?;
    let push_out = utils::execute_git_push(tx, root, &remote, branch, set_upstream).await?;
    let upstream_note = if set_upstream {
        " (upstream tracking configured)"
    } else {
        ""
    };
    report.push(if push_out.is_empty() {
        format!("Pushed branch `{branch}` to `{remote}`{upstream_note}.")
    } else {
        format!("Pushed branch `{branch}` to `{remote}`{upstream_note}:\n\n```\n{push_out}\n```")
    });

    event!(Thinking("Checking tag `{tag}` and pushing release..."))?;
    if utils::git_tag_exists(tx, root, &tag).await? {
        info!(
            "Tag `{tag}` already exists in `{}`, skipping tag creation",
            root.display()
        );
        report.push(format!(
            "Tag `{tag}` already exists (version `{version}` from {source}); skipped creating tag."
        ));
    } else {
        let tag_msg = format!("Release {tag}");
        let status =
            utils::execute_git_tag(tx, root, &tag, Some(&tag_msg), Some(remote.as_str())).await?;
        report.push(format!("{status} (version `{version}` from {source})."));
        info!("Released `{tag}` on `{branch}` in `{}`", root.display());
    }

    Ok(report.join("\n\n"))
}
