// pub mod fluor;
pub mod git;

use crate::prelude::*;
use osy_skill::Skill;

/// System agent skills.
#[derive(Skill, Clone, Copy, Debug, Display, Serialize, Deserialize, Eq, PartialEq, Hash)]
#[serde(rename_all = "snake_case")]
#[display(rename_all = "snake_case")]
pub enum SkillKind {
    /// Working with Git commands (diff, commit, push, tag, release, branch).
    #[tool(
        name = "diff",
        description = "Analyzes git changes in the current workspace or specified path and provides an AI summary."
    )]
    #[tool(
        name = "commit",
        description = "Generates conventional commit messages for current git changes and prompts user selection before committing."
    )]
    #[tool(
        name = "push",
        description = "Pushes the current HEAD to the target branch (defaults to `main`) on the remote (defaults to `origin`)."
    )]
    #[tool(
        name = "tag",
        description = "Creates a version git tag (from argument or Cargo.toml) and optionally pushes it to remote."
    )]
    #[tool(
        name = "release",
        description = "Commits pending changes if needed, resolves version from Cargo.toml or workspace crate selection, offers to add a git remote if none exists, pushes branch (setting upstream when needed), and creates/pushes a version tag."
    )]
    #[tool(
        name = "branch",
        description = "Switches between git branches: to a given branch, or via an interactive list of local and remote branches. Can create a new branch."
    )]
    Git,
}
