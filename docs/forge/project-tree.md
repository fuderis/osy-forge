> This file is generated automatically by the `forge` skill (`scan` tool). Do not edit it by hand: the next `scan` run overwrites it.

# Architecture of `forge`

- Root: `/home/fuderis/Projects/osy-kernel/agents/forge`
- Files: 43
- Build systems: Rust (cargo)

## Cargo workspace

1 package(s).

> Workspace members outside of this directory are not shown: osy-agent, osy-event, osy-share, osy-skill, osy-home, osy-infra, osy-media, osy.

| Crate | Version | Path | Description | Targets |
|---|---|---|---|---|
| `osy-forge` | 0.8.0 | `.` | Development tools and project management agent. | bin:osy-forge, test:forge_backup, test:forge_cargo, test:forge_diag, test:forge_docs, test:forge_ignore, test:forge_lang, test:forge_lexer, test:forge_stats, test:forge_testplan, test:forge_tree, test:forge_unused, test:git_refs |

### Dependencies between workspace crates

- `osy-forge` -> osy-event, osy-share, osy-skill

### `osy-forge` 0.8.0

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
- Dependencies (13): `osy-event` (path /home/fuderis/Projects/osy-kernel/crates/event), `osy-share` (path /home/fuderis/Projects/osy-kernel/crates/share), `osy-skill` (path /home/fuderis/Projects/osy-kernel/crates/skill), `anylm` ^0.8.1 (features full), `atoman` ^0.16.0 (features full), `chrono` ^0.4.42 (features serde), `macron` ^0.8.2 (features full), `pearce` ^0.12.1 (features full), `regex` ^1.12.2, `rigging` ^0.10.0 (features full), `serde_json` ^1.0.149, `serde` ^1.0.228 (features derive), `tokio` ^1.54.1 (features full)

## File tree

Descriptions are the first lines of the `//!` comments (33 of 39 Rust files have one).

```text
forge/
├── src/
│   ├── config/
│   │   └── mod.rs — Agent configuration module.
│   ├── error/
│   │   └── mod.rs — Agent error module.
│   ├── forge/
│   │   ├── diag.rs — Compiler diagnostics: parsing of `cargo check` / `cargo clippy --message-format=json` and the
│   │   ├── io.rs — Client-side access: everything the `forge` skill does with the user's files and tools goes
│   │   ├── lang.rs — Languages and build systems: detection by the files in the project root, the shell scripts for
│   │   ├── mod.rs — The `forge` skill: architecture scan, analysis, backup, build, tests and release.
│   │   ├── project.rs — The project model: the cargo workspace (`cargo metadata` -> packages, targets, dependencies,
│   │   ├── run.rs — Everything the `forge` skill runs on the client machine: the build and the tests (shared by the
│   │   ├── source.rs — Reading Rust sources: a minimal lexer that blanks out comments and literals, the module
│   │   ├── stats.rs — Text statistics and code-smell hints that need no compiler: big files and functions, leftovers
│   │   ├── testplan.rs — Rust test planning: which `cargo test` / `cargo run --example` commands to run for a name,
│   │   └── unused.rs — Housekeeping checks that need no compiler:
│   ├── git/
│   │   ├── commit.rs — Interactive parts of a commit and of a release: the git remote (GitHub or GitLab) and the
│   │   ├── mod.rs — Git flows shared by the `git` skill and by the release of the `forge` skill: the commit (message
│   │   ├── ops.rs — The git operations of the `git` tool: diff (with an LLM summary), push, tag and branch
│   │   └── refs.rs — Names that the git tools handle without touching the repository: tag names and remote URLs
│   ├── handlers/
│   │   ├── health.rs — Agent health handling (`ping`, `refresh`).
│   │   ├── mod.rs — Server handlers module.
│   │   └── skills.rs — Agent skills handling (`skills/tools list`, `tool call`).
│   ├── skills/
│   │   ├── forge.rs
│   │   ├── git.rs
│   │   └── mod.rs — Agent skills module.
│   ├── utils/
│   │   ├── cargo.rs
│   │   ├── git.rs
│   │   └── mod.rs — Helper methods module.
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
