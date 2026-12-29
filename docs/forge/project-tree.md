> This file is generated automatically by the `forge` skill (`scan` tool). Do not edit it by hand: the next `scan` run overwrites it.

# Project tree of `forge`

- Root: `/home/fuderis/Projects/osy-kernel/agents/forge`
- Files: 45
- Build systems: Rust (cargo)

Descriptions in the file trees are the first lines of the `//!` comments (33 of 36 Rust files have one).

## Cargo workspace

1 package(s).

> Workspace members outside of this directory are not shown: osy-agent, osy-event, osy-share, osy-skill, osy-home, osy-infra, osy-media, osy.

| Crate | Version | Path | Description | Targets |
|---|---|---|---|---|
| `osy-forge` | 0.10.0 | `.` | Development tools and project management agent. | bin:osy-forge |

### Dependencies between workspace crates

- `osy-forge` -> osy-event, osy-share, osy-skill

---

## `osy-forge` 0.10.0

- Path: `.`
- Description: Development tools and project management agent.
- Info: edition 2024
- Targets:
  - `osy-forge` [bin] `src/main.rs`
- Dependencies (15): `osy-event` (path /home/fuderis/Projects/osy-kernel/crates/event), `osy-share` (path /home/fuderis/Projects/osy-kernel/crates/share), `osy-skill` (path /home/fuderis/Projects/osy-kernel/crates/skill), `anylm` ^0.8.1 (features full), `atoman` ^0.16.0 (features full), `chrono` ^0.4.42 (features serde), `macron` ^0.8.4 (features full), `pearce` ^0.12.1 (features full), `proc-macro2` ^1 (features span-locations), `regex` ^1.12.2, `rigging` ^0.10.0 (features full), `serde_json` ^1.0.149, `serde` ^1.0.228 (features derive), `syn` ^2 (features full+parsing+extra-traits+visit), `tokio` ^1.54.1 (features full)

### File tree

```text
forge/
├── docs/
│   ├── crates/
│   │   ├── atoman.md
│   │   └── macron.md
│   ├── atoman.md
│   └── macron.md
├── src/
│   ├── config/
│   │   └── mod.rs — Agent configuration module.
│   ├── error/
│   │   └── mod.rs — Agent error module.
│   ├── forge/
│   │   ├── architecture.rs — The body of the `scan` report: the workspace overview, then a section per crate with its
│   │   ├── diag.rs — Compiler diagnostics: parsing of `cargo check` / `cargo clippy --message-format=json` and the
│   │   ├── io.rs — Client-side access: everything the `forge` skill does with the user's files and tools goes
│   │   ├── lang.rs — Languages and build systems: detection by the files in the project root, the shell scripts for
│   │   ├── mod.rs — The `forge` skill: architecture scan, code standard, analysis, backup, build, tests and release.
│   │   ├── project.rs — The project model: the cargo workspace (`cargo metadata` -> packages, targets, dependencies,
│   │   ├── run.rs — Everything the `forge` skill runs on the client machine: the build and the tests (shared by the
│   │   ├── source.rs — Reading Rust sources: a minimal lexer that blanks out comments and literals, the module
│   │   ├── standard.md
│   │   ├── standard.rs — The code standard of the projects: the recommended architecture and the rules of `check`.
│   │   ├── stats.rs — Text statistics and code-smell hints that need no compiler: big files and functions, leftovers
│   │   ├── style.rs — Style rules checked on the syntax tree: doc comments of public items, no types in `utils`
│   │   ├── testplan.rs — Rust test planning: which `cargo test` / `cargo run --example` commands to run for a name,
│   │   └── unused.rs — Housekeeping checks that need no compiler:
│   ├── git/
│   │   ├── cmd.rs — Git commands run on the client machine.
│   │   ├── commit.rs — Interactive parts of a commit and of a release: the git remote (GitHub or GitLab) and the
│   │   ├── mod.rs — Git flows shared by the `git` skill and by the release of the `forge` skill: the commit (message
│   │   ├── ops.rs — The git operations of the `git` tool: diff (with an LLM summary), push, tag and branch
│   │   ├── refs.rs — Names that the git tools handle without touching the repository: tag names and remote URLs
│   │   └── version.rs — The versions of the crates of a repository, for tags and releases.
│   ├── handlers/
│   │   ├── health.rs — Agent health handling (`ping`, `refresh`).
│   │   ├── mod.rs — Server handlers module.
│   │   └── skills.rs — Agent skills handling (`skills/tools list`, `tool call`).
│   ├── skills/
│   │   ├── forge.rs — The `forge` skill: parameters and handlers of its tools.
│   │   ├── git.rs — The `git` skill: diff, commit, push, tag and branch.
│   │   ├── mod.rs — Agent skills module.
│   │   └── workspace.rs — The `workspace` skill: files of the user's project and scripts on the user's machine.
│   ├── utils/
│   │   ├── cargo.rs
│   │   ├── git.rs
│   │   └── mod.rs — Helper methods module.
│   ├── workspace/
│   │   ├── format.rs — The answers of the client as text for the model, bounded so that one call cannot flood its
│   │   ├── mod.rs — The `workspace` skill without the agent runtime: which paths a request may carry (`paths`) and
│   │   └── paths.rs — Paths of the requests: one plain spelling for every path, and the directories that file
│   ├── main.rs
│   └── prelude.rs — Common imports of the agent.
├── Cargo.toml
├── LICENSE.md
└── README.md
```
