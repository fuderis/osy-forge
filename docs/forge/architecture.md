# Architecture of `forge`

- Root: `/home/fuderis/Projects/osy/agents/forge`
- Files: 49
- Build systems: Rust (cargo)

## Cargo workspace

1 package(s).

> Workspace members outside of this directory are not shown: osy-agent, osy-event, osy-share, osy-skill, osy-home, osy-infra, osy-media, osy.

| Crate | Version | Path | Description | Targets |
|---|---|---|---|---|
| `osy-forge` | 0.7.0 | `.` | Development tools and project management agent. | bin:osy-forge, test:forge_backup, test:forge_cargo, test:forge_diag, test:forge_docs, test:forge_ignore, test:forge_lang, test:forge_lexer, test:forge_stats, test:forge_testplan, test:forge_tree, test:forge_unused, test:git_refs |

### Dependencies between workspace crates

- `osy-forge` -> osy-event, osy-share, osy-skill

### `osy-forge` 0.7.0

- Path: `.`
- Description: Development tools and project management agent.
- Info: edition 2024
- Targets:
  - `osy-forge` [bin] `src/main.rs`
  - `forge_backup` [test] `tests/forge_backup.rs`
  - `forge_cargo` [test] `tests/forge_cargo.rs`
  - `forge_diag` [test] `tests/forge_diag.rs`
  - `forge_docs` [test] `tests/forge_docs.rs`
  - `forge_ignore` [test] `tests/forge_ignore.rs`
  - `forge_lang` [test] `tests/forge_lang.rs`
  - `forge_lexer` [test] `tests/forge_lexer.rs`
  - `forge_stats` [test] `tests/forge_stats.rs`
  - `forge_testplan` [test] `tests/forge_testplan.rs`
  - `forge_tree` [test] `tests/forge_tree.rs`
  - `forge_unused` [test] `tests/forge_unused.rs`
  - `git_refs` [test] `tests/git_refs.rs`
- Dependencies (13): `osy-event` (path /home/fuderis/Projects/osy/crates/event), `osy-share` (path /home/fuderis/Projects/osy/crates/share), `osy-skill` (path /home/fuderis/Projects/osy/crates/skill), `anylm` ^0.8.1 (features full), `atoman` ^0.15.4 (features full), `chrono` ^0.4.42 (features serde), `macron` ^0.8.1 (features full), `pearce` ^0.12.1 (features full), `regex` ^1.12.2, `rigging` ^0.10.0 (features full), `serde_json` ^1.0.149, `serde` ^1.0.228 (features derive), `tokio` ^1.54.1 (features full)

## File tree

Descriptions are the first lines of the `//!` comments (33 of 45 Rust files have one).

```text
forge/
├── src/
│   ├── config/
│   │   └── mod.rs — Agent configuration module.
│   ├── forge/
│   │   ├── backup.rs — The backup archive: the shell script that packs a list of files into
│   │   ├── cargo.rs — Cargo workspace model: `cargo metadata` -> packages, targets, dependencies, features,
│   │   ├── check.rs — Compiler diagnostics of a Rust workspace: `cargo check` or `cargo clippy` on the client.
│   │   ├── diag.rs — Compiler diagnostics: parsing of `cargo check` / `cargo clippy --message-format=json` and the
│   │   ├── docs.rs — Reading of the module documentation (`//!`) at the top of a Rust source file.
│   │   ├── ignore.rs — Own `.gitignore` matcher (the safety net next to git itself).
│   │   ├── io.rs — Client-side access: everything the `forge` skill does with the user's files and tools goes
│   │   ├── lang.rs — Languages and build systems: detection by the files in the project root, and the shell
│   │   ├── lexer.rs — Minimal Rust lexer: blanks out comments (and, optionally, the contents of string and char
│   │   ├── mod.rs — The `forge` skill: architecture scan, analysis, backup, build, tests and release.
│   │   ├── release.rs — The release: checks first, git after.
│   │   ├── run.rs — Running the project's build and tests on the client machine. Shared by the `build`, `test`
│   │   ├── stats.rs — Text statistics and code-smell hints that need no compiler: big files, leftovers (`dbg!`,
│   │   ├── testplan.rs — Rust test planning: which `cargo test` / `cargo run --example` commands to run for a name,
│   │   ├── tree.rs — Renders the file tree of a project: directories first, one-line descriptions taken from the
│   │   └── unused.rs — Housekeeping checks that need no compiler:
│   ├── git/
│   │   ├── commit.rs — Interactive parts of a commit and of a release: the git remote (GitHub or GitLab) and the
│   │   ├── mod.rs — Git flows shared by the `git` skill and by the release of the `forge` skill: the commit (message
│   │   ├── ops.rs — The git operations of the `git` tool: diff (with an LLM summary), push, tag and branch
│   │   └── refs.rs — Names that the git tools handle without touching the repository: tag names and remote URLs
│   ├── handlers/
│   │   ├── health.rs
│   │   ├── mod.rs
│   │   └── skills.rs
│   ├── skills/
│   │   ├── forge.rs
│   │   ├── git.rs
│   │   └── mod.rs
│   ├── utils/
│   │   ├── cargo.rs
│   │   ├── git.rs
│   │   └── mod.rs
│   ├── error.rs
│   ├── main.rs
│   └── prelude.rs
├── tests/
│   ├── forge_backup.rs — Tests of the backup script, the destination and the names. The script is run for real in a
│   ├── forge_cargo.rs — Tests of the `cargo metadata` parser and of the workspace rendering.
│   ├── forge_diag.rs — Tests of the compiler diagnostics parser and renderer.
│   ├── forge_docs.rs — Tests of the module description (`//!`) reader.
│   ├── forge_ignore.rs — Tests of the `.gitignore` matcher and the hard-excluded directories of the `forge` skill.
│   ├── forge_lang.rs — Tests of language detection, build / test scripts and the bounded-output wrapper.
│   ├── forge_lexer.rs — Tests of the comment / literal stripper.
│   ├── forge_stats.rs — Tests of the statistics and code hints of the analysis.
│   ├── forge_testplan.rs — Tests of the Rust test planning: tests by name, examples, required features, summary parsing.
│   ├── forge_tree.rs — Tests of the file tree renderer.
│   ├── forge_unused.rs — Tests of the module graph: unused files and modules, missing modules, unused dependencies.
│   └── git_refs.rs — Tests of tag names and remote URLs (GitHub and GitLab).
├── Cargo.toml
├── LICENSE.md
└── README.md
```
