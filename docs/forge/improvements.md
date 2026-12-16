> This file is generated automatically by the `forge` skill (`pretty` tool). Do not edit it by hand: the next `pretty` run overwrites it.

# Improvements of `forge`

Files: 51 (47 Rust). Compiler errors: 0, warnings: 0. Unused files: 8, unused modules: 0, missing modules: 0, unused dependencies: 0, files over 800 lines: 0, functions over 400 lines: 0.

## Compiler diagnostics (cargo check)

Errors: **0**, warnings: **0**, auto-fixable: 0

No diagnostics.

## Unused files and modules

`.rs` files that no `mod` declaration reaches from any target (files starting with `_` are ignored).

### Unused files (8)

- `src/forge/backup.rs`
- `src/forge/cargo.rs`
- `src/forge/check.rs`
- `src/forge/docs.rs`
- `src/forge/ignore.rs`
- `src/forge/lexer.rs`
- `src/forge/release.rs`
- `src/forge/tree.rs`

## Unused dependencies (heuristic)

None found.

## Large files (more than 800 lines)

Lines of code: doc comments and inline tests of Rust files are not counted.

None found.

## Large functions (more than 400 lines)

None found.

## Code hints (Rust, heuristic)

### Files with many `unwrap` / `expect` calls (1)

- `src/forge/unused.rs`: 8 (lines `146`, `148`, `151`, `153`, `155`, `167`, `168`, `248`)

### Marker comments (TODO, FIXME, HACK, XXX, TEMP, DEBUG) (1)

- `src/forge/stats.rs`: 2 (lines `2` TODO/TEMP/DEBUG, `96` TEMP/DEBUG)

### `allow(dead_code)` / `allow(unused...)` (1)

- `src/prelude.rs`: 1 (line `1`)

> Comments, inline tests (`#[cfg(test)]`, `#[test]`) and the files of `tests/` are not checked.

## Housekeeping

### Rust files without a `//!` description (the file tree of `scan` shows no text for them) (6)

- `src/main.rs`
- `src/prelude.rs`
- `src/skills/forge.rs`
- `src/skills/git.rs`
- `src/utils/cargo.rs`
- `src/utils/git.rs`

