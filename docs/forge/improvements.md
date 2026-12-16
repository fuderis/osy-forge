# Improvements of `forge`

Files: 49 (45 Rust). Compiler errors: 0, warnings: 0. Unused files: 0, unused modules: 0, missing modules: 0, unused dependencies: 0, files over 700 lines: 0.

## Compiler diagnostics (cargo check)

Errors: **0**, warnings: **0**, auto-fixable: 0

No diagnostics.

## Unused files and modules

None found.

## Unused dependencies (heuristic)

None found.

## Large files (more than 700 lines)

None found.

## Code hints (Rust, heuristic)

### Files with many `unwrap` / `expect` calls (5)

- `tests/forge_backup.rs`: 21
- `tests/forge_cargo.rs`: 10
- `src/forge/unused.rs`: 8
- `tests/forge_testplan.rs`: 6
- `tests/forge_lang.rs`: 5

### Panicking macros (`panic!`, `todo!`, `unimplemented!`) (1)

- `tests/forge_backup.rs`: 1

### Marker comments (TODO, FIXME, HACK, XXX, TEMP, DEBUG) (1)

- `src/forge/stats.rs`: 2 (line 2 TODO/TEMP/DEBUG, 70 TEMP/DEBUG)

### `allow(dead_code)` / `allow(unused...)` (13)

- `src/prelude.rs`: 1
- `tests/forge_backup.rs`: 1
- `tests/forge_cargo.rs`: 1
- `tests/forge_diag.rs`: 1
- `tests/forge_docs.rs`: 1
- `tests/forge_ignore.rs`: 1
- `tests/forge_lang.rs`: 1
- `tests/forge_lexer.rs`: 1
- `tests/forge_stats.rs`: 1
- `tests/forge_testplan.rs`: 1
- `tests/forge_tree.rs`: 1
- `tests/forge_unused.rs`: 1
- `tests/git_refs.rs`: 1

> Code under `#[cfg(test)]` and comments are not counted.

## Housekeeping

### Rust files without a `//!` description (the file tree of `scan` shows no text for them) (12)

- `src/error.rs`
- `src/handlers/health.rs`
- `src/handlers/mod.rs`
- `src/handlers/skills.rs`
- `src/main.rs`
- `src/prelude.rs`
- `src/skills/forge.rs`
- `src/skills/git.rs`
- `src/skills/mod.rs`
- `src/utils/cargo.rs`
- `src/utils/git.rs`
- `src/utils/mod.rs`

