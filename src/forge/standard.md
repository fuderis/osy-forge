# Code standard

How to write code in this project. The goal is fast navigation: every kind of code has its place,
so nobody has to guess where to look.

## Architecture

```text
src/
├── main.rs         entry point: init of the config and the logger, start
├── prelude.rs      common imports
├── config/mod.rs   configuration (atoman::Config)
├── error/mod.rs    errors (macron::Error + macron::Display)
├── utils/mod.rs    light helper functions
└── <domain>/       one directory per feature of the project
```

- Applications are **async from the start** (`tokio`): the config and the logger are set up in one
  obvious way, and it performs well. Libraries do not start a runtime.
- Every `.rs` file starts with a `//!` line saying what it is for.
- Crates used by the standard: [`atoman`](https://github.com/fuderis/atoman-rs) (config, logger,
  shared state) and [`macron`](https://github.com/fuderis/macron-rs) (derives and short macros).
  Read their sources when the examples are not enough.

```toml
[dependencies]
atoman = { version = "0.16.2", features = ["toml-config", "logger"] }
macron = { version = "0.8.3", features = ["derive", "path"] }
serde = { version = "1", features = ["derive"] }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

### `src/main.rs`

```rust
pub mod config;
pub mod error;
pub mod prelude;
pub mod utils;

use prelude::*;

#[tokio::main]
async fn main() -> Result<()> {
    Config::init(path!("$config$/config.toml")).await?;
    Logger::init(path!("$state$/logs"), 100).await?;

    let result = run().await;
    Logger::flush().await;
    result
}
```

The logger is `atoman::Logger`: call `init` once, write with `info!` / `warn!` / `error!`, mark
handlers with `#[log(id = %id)]`. Do not use `println!` for logging.

### `src/prelude.rs`

Only imports that most modules need.

```rust
//! Common imports of the application.

#![allow(unused_imports)]

pub use crate::{config::Config, error::Error, utils};

pub use atoman::{
    DynError, Result, StdResult,
    config::ConfigExt,
    logger::{LogExt, Logger, error, info, log, warn},
    state::{State, StateGuard},
};
pub use macron::{Display, From, path};
pub use serde::{Deserialize, Serialize};
pub use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
```

### `src/config/mod.rs`

All settings of the application. Doc comments become comments of the TOML file.

```rust
//! Application configuration.

use crate::prelude::*;
use atoman::Config;

/// Application configuration.
#[derive(Clone, Debug, Default, Serialize, Deserialize, Config)]
pub struct Config {
    /// Server options.
    #[serde(default)]
    pub server: ServerOptions,
}

/// Server options.
#[derive(Clone, Debug, Serialize, Deserialize, Config)]
#[config(nested)]
pub struct ServerOptions {
    /// Listen port.
    pub port: u16,
}

impl Default for ServerOptions {
    fn default() -> Self {
        Self { port: 8080 }
    }
}
```

Read with `Config::get()` (lock-free). Change under a lock:

```rust
let mut config = Config::lock().await;
config.server.port = 9000;
config.save().await?;
```

#### Config in the state of a UI (Slint, Tauri and the like)

Keep the `StateGuard` in `AppState` next to the other fields of the application, and use the
`blocking_` methods in the synchronous handlers of the toolkit.

```rust
//! State of the application.

use crate::prelude::*;

/// State of the application, owned by the UI.
pub struct AppState {
    /// The config: this state is its only writer.
    pub cfg: StateGuard<Config>,
    /// Directory of the application data.
    pub data_dir: PathBuf,
}

impl AppState {
    /// Takes the config lock and prepares the other fields.
    pub async fn new() -> Self {
        Self {
            cfg: Config::lock().await,
            data_dir: path!("$share$"),
        }
    }

    /// A handler of the UI: plain synchronous code.
    pub fn set_port(&mut self, port: u16) -> Result<()> {
        self.cfg.server.port = port;
        self.cfg.sync(); // publish to `Config::get()`
        self.cfg.blocking_save()?; // write to the file
        Ok(())
    }
}
```

Slint keeps it on the UI thread:

```rust
let state = Rc::new(RefCell::new(AppState::new().await));

ui.on_port_changed({
    let state = state.clone();
    move |port| {
        if let Err(e) = state.borrow_mut().set_port(port as u16) {
            error!("Failed to set the port: {e}");
        }
    }
});
```

Tauri needs a thread-safe state: `.manage(std::sync::Mutex::new(AppState::new().await))`. Not
`tokio::sync::Mutex`: its `blocking_lock` panics on a thread of the runtime.

- The guard holds the only write lock. While `AppState` lives, `Config::lock()` and
  `Config::update()` elsewhere wait **forever**: change the config only through this state.
- `Config::get()` sees the changes only after `sync()`.

### `src/error/mod.rs`

Errors are declared with `macron::Error` + `macron::Display`. No `anyhow`, no `thiserror`.

**Applications** return `Result<T, DynError>` (the `atoman::Result<T>` alias).

```rust
//! Application errors.

use crate::prelude::DynError;
use macron::{Display, Error, From};

/// Errors of the application.
#[derive(Debug, Display, Error, From)]
pub enum Error {
    #[display(fmt = "{0}")]
    Custom(String),

    #[display(fmt = "{0}: {1}")]
    Titled(String, DynError),

    #[from(skip)]
    #[display(fmt = "User `{0}` is not found")]
    UserNotFound(u64),
}
```

```rust
return Err(Error::UserNotFound(id).into());
```

**Libraries** return `Result<T, Error>` with their own typed `Error`. Errors may be split by
modules: a module error carries the name of its module (`StoreError`), so that re-exports do not
clash. The public functions always return the main `Error`, which has `#[derive(From)]` over the
module errors.

```rust
//! src/error/mod.rs: the main error of the library.

use macron::{Display, Error, From};

/// Any error of the library.
#[derive(Debug, Display, Error, From)]
pub enum Error {
    #[display(fmt = "Store: {0}")]
    Store(crate::store::StoreError),
}
```

```rust
//! src/store/error.rs: errors of the store (`pub use error::StoreError;` in `store/mod.rs`).

use macron::{Display, Error, From};

/// Errors of the store.
#[derive(Debug, Display, Error, From)]
pub enum StoreError {
    #[display(fmt = "I/O: {0}")]
    Io(std::io::Error),

    #[display(fmt = "the file is empty")]
    Empty,
}
```

```rust
//! src/store/mod.rs: reading of the stored data.

pub mod error;
pub use error::StoreError;

use std::path::Path;

/// Reads the stored text.
pub fn read(path: &Path) -> Result<String, crate::Error> {
    // foreign error -> module error -> (by `?` or `into`) main error
    let text = std::fs::read_to_string(path).map_err(StoreError::from)?;
    if text.is_empty() {
        return Err(StoreError::Empty.into());
    }
    Ok(text)
}
```

Libraries do not initialize the config or the logger: that is the job of the application.

### `src/utils/mod.rs`

Light helpers: calculations, normalization, data preparation. No structs, enums or handlers. When
a helper grows state or a type of its own, move it into a module of its domain.

```rust
//! Light helpers: calculations, normalization and data preparation.

/// Lowercase name with `-` between the words.
pub fn normalize_name(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
        .to_lowercase()
}
```

## Paths: `macron::path!`

Build every system path with `path!` (feature `path`): no hand-written `HOME` lookups.

```rust
path!("$config$/config.toml")   // ~/.config/<app>/config.toml
path!("$config/anything")       // ~/.config/anything
path!("$state$/logs")           // ~/.local/state/<app>/logs
path!("~/Backups")              // /home/user/Backups
path!("$/assets")               // `assets` next to the binary
path!("$cache$/{id}.json")      // formatting, like `format!`
```

A `$` **after** the alias adds the crate name of the application.

| Alias | Linux | macOS | Windows |
|---|---|---|---|
| `$` | the running binary | same | same |
| `$/` | its directory | same | same |
| `~`, `$home` | `$HOME` | `$HOME` | `%USERPROFILE%` |
| `$config` | `~/.config` | `~/Library/Application Support` | `%APPDATA%` |
| `$share` | `~/.local/share` | `~/Library/Application Support` | `%LOCALAPPDATA%` |
| `$state` | `~/.local/state` | `~/Library/Application Support` | `%LOCALAPPDATA%` |
| `$cache` | `~/.cache` | `~/Library/Caches` | `%LOCALAPPDATA%` |
| `$temp` | temp directory | same | same |
| `$ssh` | `~/.ssh` | `~/.ssh` | `%USERPROFILE%\.ssh` |
| `$downloads`, `$documents`, `$music`, `$pictures`, `$videos` | `~/Downloads` and so on | same (`~/Movies`) | under `%USERPROFILE%` |

- `$home$` is hidden on Unix: `~/.<app>`.
- On Windows `$config$`, `$share$`, `$state$`, `$cache$` end with one more folder: `<app>\config`,
  `<app>\data`, `<app>\state`, `<app>\cache`.

## Rules verified by `forge check`

Write the code so that `check` has nothing to report, **but never with a workaround whose only
purpose is to pass it**: no made-up `// INVARIANT:` / `// SAFETY:` text, no renaming or wrapping to
hide a call, no splitting of code that only moves a limit out of sight, no empty doc comments. If you
cannot fix a finding properly, leave it as it is and **tell the human** what is left and why.

The `tests/` directories and inline tests
(`#[cfg(test)]`, `#[test]`) are exempt, except for the place of inline tests in a file.

### Build and structure

- The project compiles without errors and warnings (`cargo check`, or `cargo clippy` when `check`
  is run with `analyzer = clippy`).
- Every `.rs` file is reachable through `mod`, and every `mod` has its file.
- No unused dependencies in `Cargo.toml`.
- A file has at most {LARGE_FILE_LINES} lines of code (doc comments and inline tests are not counted).
- A function has at most {LARGE_FN_LINES} lines.

### Style

- Every `pub` struct, enum, union, trait, type alias, function, method and struct field has a `///`
  comment with real text (an empty comment or `/// TODO` does not count).
- No `struct`, `enum` or `union` inside of `utils`.
- Item order in a file: {ITEM_ORDER}.
- Every `impl` of a type declared in the file stands right under that type, inherent blocks first,
  trait implementations after them.

### Code

- No `unwrap` / `expect`: return the error with `?`. A call that really cannot fail is allowed with
  an explanation in `// INVARIANT: ...` right above its statement. Every call without it is reported.
- No `panic!`, `todo!`, `unimplemented!`, `dbg!`.
- Every `unsafe` block, function and impl has a `// SAFETY: ...` comment right above its statement
  (for an `unsafe fn` the `/// # Safety` section counts too).
- No `allow(dead_code)` / `allow(unused...)`. The only exception is `allow(unused_imports)` in
  `src/prelude.rs`.
- No marker comments: {COMMENT_MARKERS}.

#### `INVARIANT` and `SAFETY` comments

The comment says **why** the code cannot break: which fact guarantees it and where that fact comes
from. `// SAFETY` or `// INVARIANT:` without an explanation does not count.

```rust
// INVARIANT: the pattern is a literal and is covered by a test, so it always compiles.
let re = Regex::new(r"\d+").expect("digits");

// SAFETY: `ptr` comes from `Box::into_raw` above and nothing else holds it.
let value = unsafe { Box::from_raw(ptr) };
```

Bad: `// INVARIANT: never fails`, `// SAFETY: it is safe` pass the check but explain nothing.

### Files

- Every `.rs` file starts with a `//!` line that says what the module is for (`main.rs` and `lib.rs`
  may go without it). The line is shown in the `scan` tree.
- No empty files and no identical copies of a file.
