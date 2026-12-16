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
        description = "Analyzes git changes in the current workspace or specified path and provides an AI summary."
    )]
    #[tool(
        name = "commit",
        description = "Generates conventional commit messages for current git changes, ask for a correction or regenerate the variants, then commits."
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
        name = "branch",
        description = "Switches between git branches: to a given branch, or via an interactive list of local and remote branches."
    )]
    Git,

    /// Project development tools (architecture scan, analysis, backup, build, tests) and the release.
    #[tool(
        name = "scan",
        description = "Returns the project architecture: cargo workspace (crates, their dependencies, features, targets) and the file tree."
    )]
    #[tool(
        name = "pretty",
        description = "Analyzes the project for errors and warnings, unused files, modules and dependencies, too long files and functions, unwrap/panic/dbg!/unsafe/TODO hot spots with line numbers, identical and empty files. Files of `tests/` and inline tests are not checked."
    )]
    #[tool(
        name = "backup",
        description = "Packs the project files into a `.zip` archive, skipping `target` and `.gitignore`, and puts it into the destination (`~/Backups` by default)."
    )]
    #[tool(
        name = "build",
        description = "Builds the project and returns the result. Detects Rust, Node, Go, Python, Java, .NET, C/C++, Zig and Swift projects."
    )]
    #[tool(
        name = "test",
        description = "Runs the project tests and examples in `/tests` and `/examples` folders."
    )]
    #[tool(
        name = "release",
        description = "Full release: settles the git remote, runs all tests, builds as release profile, commits pending changes, pushes the branch and creates the version tag."
    )]
    Forge,
}
