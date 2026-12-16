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
  * `scan` — architecture: cargo workspace (crates, versions of their dependencies, features, targets) and a file tree with the first line of the `//!` comment of every Rust file. Written to `docs/forge/architecture.md`.
  * `pretty` — `cargo check` / `clippy` diagnostics, unused files, modules and dependencies, files over 800 lines of code (doc comments and inline tests are not counted), functions over 400 lines, `unwrap` / `panic!` / `dbg!` hot spots, `unsafe` without a `// SAFETY:` comment above it, marker comments (`TODO`, `FIXME`, `HACK`, `XXX`, `TEMP`, `DEBUG`), identical and empty files. Every hint comes with its line numbers (each one in backticks). The `tests/` directories and inline tests (`#[cfg(test)]`, `#[test]`) are not checked. Written to `docs/forge/improvements.md`.
  * `backup` — `<project>-<datetime>.zip` of the project files (without `target` and everything from `.gitignore`) into `dest` (`~/Backups` by default).
  * `build` — profile (`debug` / `release` / custom), `features`, `all_features`, `no_default_features`, `workspace`, `package` (by default the main crate of a multi-crate workspace: the one with `src/` in the project root), `target`, extra `args`; Rust, Node, Go, Python, Maven, Gradle, .NET, CMake, Make, Zig, Swift.
  * `test` — all tests or one by name (a file in `tests/` or a function filter), with the features required in `Cargo.toml`; an example with the same name in `examples/` runs after the test, or alone if there is no such test.
  * `release` — remote (GitHub or GitLab; offers to add one) and version first, then all tests, then a `--release` build of the whole project; only if both pass the changes are committed, the branch is pushed (upstream is set when needed) and the version tag is created and pushed.

  `analyze`, `test` and `build` work relative to the current directory: inside `myproject/crates/sub` they cover that crate only, not the whole `myproject/` workspace.

  Everything is `.gitignore`-aware. The agent never touches the file system or spawns processes itself: all of it goes through client-side scripts. The logic lives in dependency-free modules covered by the tests in `tests/`.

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

