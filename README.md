<p align="center">
  <img src="https://raw.githubusercontent.com/fuderis/osy-kernel/main/assets/logo.png" alt="Logo" width="80" />
</p>

<h1 align="center">Osy Forge Agent</h1>
<p align="center">
  <strong>Local developer agent for Osy Kernel</strong><br>
</p>

## Overview

**Osy Forge** is a specialized modular agent for the **[Osy Kernel](https://github.com/fuderis/osy-kernel)** ecosystem, providing local projects management (git, release, project scanning, analysis, build, tests, backup) over lightning-fast IPC.

### Skills

* **git** — Git commands, each one a tool of its own (`osy git <tool>`):
  * `diff` — AI summary of the current changes.
  * `commit` — LLM-written commit message variants: pick one, ask for a correction ("redo it like this ..."), or regenerate (Esc also regenerates).
  * `push` — a branch to a remote (`main` and `origin` by default).
  * `tag` — a version tag (given, or from `Cargo.toml`), optionally pushed.
  * `branch` — switch to a branch, create it, or pick one from a list of local and remote branches.
* **forge** — project tools for Rust (full support) and other languages (build / test), plus the release (`osy forge <tool>`):
  * `scan` — architecture: an overview of the cargo workspace, then a section per crate (separated by `---`) with its metadata, targets, features, dependencies and its own file tree with the first line of the `//!` comment of every Rust file. Written to `docs/forge/project-tree.md`.
  * `standard` — how to write code in the project: the recommended architecture and the rules of `check`. Written to `docs/forge/code-standard.md`, so an AI can read it before writing code. Guides to the crates it relies on: [atoman](docs/atoman.md), [macron](docs/macron.md).
  * `check` — `cargo check` / `clippy` diagnostics, unused files, modules and dependencies, files over 1500 lines of code (doc comments and inline tests are not counted), functions over 350 lines, and the style rules:
    * public structs, enums, unions, traits, type aliases, functions and struct fields need a doc comment (an empty `///` or `/// TODO` does not count);
    * no `struct` / `enum` / `union` inside of `src/utils`;
    * item order: imports, `type`, `const`, `static`, types (each followed by its `impl` blocks, trait impls below the inherent ones), impls of external types, functions, inline tests.

    Also `unwrap` / `expect` without a `// INVARIANT: <why>` comment above the statement, `unsafe` without a `// SAFETY: <why>` comment (a marker without an explanation does not count), `panic!` / `dbg!` hot spots, `allow(dead_code)` / `allow(unused...)` (`allow(unused_imports)` is fine in `src/prelude.rs`), marker comments (`TODO`, `FIXME`, `HACK`, `XXX`, `TEMP`, `DEBUG`), identical and empty files. Findings come with the file, line and source line; sections without findings are left out. The `tests/` directories and inline tests (`#[cfg(test)]`, `#[test]`) are not checked, except for the place of inline tests. Written to `docs/forge/code-review.md`.

    The reports get a `docs/forge/.gitignore` with `*`, so they stay out of git.
  * `backup` — `<project>-<datetime>.zip` of the project files (without `target` and everything from `.gitignore`) into `dest` (`~/Backups` by default).
  * `release` — remote (GitHub or GitLab; offers to add one) and version first, then all tests, then a `--release` build of the whole project; only if both pass the changes are committed, the branch is pushed (upstream is set when needed) and the version tag is created and pushed.

  Everything is `.gitignore`-aware. The agent never touches the file system or spawns processes itself: all of it goes through client-side scripts. The logic lives in modules independent of the agent runtime, covered by inline tests.
* **workspace** — the user's project and scripts (`osy workspace <tool>`), through `Event::Workspace`: the CLI checks and runs every request.
  * `stat`, `list`, `glob`, `grep`, `read` — look at files; `read` returns numbered lines, or bytes as base64.
  * `write`, `edit`, `patch`, `mkdir`, `copy`, `move`, `remove` — change files (logged in `.osy/`). `.git` and `.osy` are not changed; removing a whole directory asks the user.
  * `shell`, `python` — scripts in the working directory, guarded by the CLI. `sudo` is asked only when a shell script says `sudo` itself.

  The skill refuses `..` after a directory name and drops trailing slashes: older CLIs could be led around their checks through a symlink that way.

---

## Dependencies

Osy agents are structured within the kernel's Cargo workspace.

This design shares foundational core crates (`rigging`, `pearce`, `cistern`, `anylm`, etc.) across all services,
ensuring consistent types, optimal binary size, and unified dependencies while keeping agents in independent repositories.

---

## Installation

1. Clone agent repository into the `agents/` directory in the root of your local **Osy Kernel** source tree:

```bash
cd .../osy/agents
git clone https://github.com/fuderis/osy-forge.git forge
```

2. Navigate back to root and run the installation command:

```bash
cd ..
make install-agent forge
```

or install all agents located in the `agents/` folder at once:

```bash
make install-agents
```

---

## Licensing

This project is distributed under the **[GNU General Public License v3.0](LICENSE.md)**.

### Dual Licensing

* **Open Source Use:** Free to use, modify, and deploy in non-commercial or open-source projects under GPL-3.0.
* **Commercial License:** Required to integrate into proprietary commercial products without source code disclosure.

> Contact: **Bulat Sharipov** ([@fuderis](https://github.com/fuderis) / `synapdrake@ya.ru`).

