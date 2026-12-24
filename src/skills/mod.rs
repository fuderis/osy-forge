//! Agent skills module.

pub mod forge;
pub mod git;

use crate::prelude::*;
use osy_skill::Skill;

/// System agent skills.
#[derive(Skill, Clone, Copy, Debug, Display, Serialize, Deserialize, Eq, PartialEq, Hash)]
#[serde(rename_all = "snake_case")]
#[display(rename_all = "snake_case")]
pub enum SkillKind {
    /// Working with Git commands (diff, commit, push, tag, branch).
    #[tool(
        name = "diff",
        description = "Analyzes git changes in the current workspace."
    )]
    #[tool(
        name = "commit",
        description = "Generates commit messages for current git changes, then commits."
    )]
    #[tool(
        name = "push",
        description = "Pushes to the target branch on the remote."
    )]
    #[tool(
        name = "tag",
        description = "Creates a version tag and optionally pushes it to remote."
    )]
    #[tool(name = "branch", description = "Switches between git branches.")]
    Git,

    /// Project development tools (architecture scan, analysis, backup, build, tests) and the release.
    #[tool(
        name = "scan",
        description = "Returns the project architecture: cargo workspace (crates, dependencies, features) and the file tree."
    )]
    #[tool(
        name = "check",
        description = "Analyzes the project: unused code, too long files and functions, doc comments, hot spots, etc."
    )]
    #[tool(
        name = "backup",
        description = "Packs the project files into a `.zip` archive and puts it into the destination."
    )]
    #[tool(
        name = "release",
        description = "Full release: runs all tests, builds as release, commits pending changes, pushes and creates the version tag."
    )]
    Forge,
}
