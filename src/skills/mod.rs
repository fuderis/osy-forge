//! Agent skills module.

pub mod forge;
pub mod git;
pub mod workspace;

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

    /// Project development tools (architecture scan, code standard, analysis, backup, build, tests) and the release.
    #[tool(
        name = "scan",
        description = "Returns the project architecture: cargo workspace and, for every crate, its metadata, dependencies, features and file tree."
    )]
    #[tool(
        name = "standard",
        description = "Returns how to write code in the project: the recommended architecture and the rules of `check`. Call it before writing or changing code."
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

    /// Files of the project on the user's machine (find, read, edit, move, delete) and shell or Python scripts there.
    #[tool(
        name = "stat",
        description = "Type, size and modification time of a file or directory."
    )]
    #[tool(
        name = "list",
        description = "Lists a directory (`.gitignore` is respected)."
    )]
    #[tool(name = "glob", description = "Finds files by a name pattern.")]
    #[tool(name = "grep", description = "Searches the content of text files.")]
    #[tool(
        name = "read",
        description = "Reads lines of a text file (numbered), or bytes as base64."
    )]
    #[tool(name = "write", description = "Creates or replaces a whole file.")]
    #[tool(
        name = "edit",
        description = "Replaces an exact, unique text in a file. Prefer it to `write` for changes."
    )]
    #[tool(name = "patch", description = "Applies a unified diff to a file.")]
    #[tool(name = "mkdir", description = "Creates a directory.")]
    #[tool(name = "copy", description = "Copies a file or directory.")]
    #[tool(
        name = "move",
        description = "Moves or renames. A symlink is followed: its target is moved."
    )]
    #[tool(
        name = "remove",
        description = "Removes a file or directory. A symlink is followed: its target is removed."
    )]
    #[tool(
        name = "shell",
        description = "Runs a bash script in the working directory. For `sudo` write it in the script itself, never inside another program: the password is asked only then."
    )]
    #[tool(
        name = "python",
        description = "Runs Python 3 code in the working directory. It cannot ask for `sudo`: use `shell` for that."
    )]
    Workspace,
}
