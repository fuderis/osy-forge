# atoman

Shared state in `static` items, a config file and an async file logger.
Repository: <https://github.com/fuderis/atoman-rs>. Written for version **0.16.2** (Rust 1.88+).

## Features

The core (`Flag`, `State`, `SharedMap`, `SharedSet`) needs no feature.

| Feature       | Adds                               |
|---------------|------------------------------------|
| `toml-config` | `Config`, `ConfigExt` with TOML    |
| `json-config` | the same with JSON (no comments)   |
| `logger`      | `Logger`, `#[log]`, `info!` etc.   |
| `tracer`      | `Tracer`: follows and filters logs |
| `full`        | everything                         |

## Error types

```rust
pub type DynError = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, DynError>;
pub use std::result::Result as StdResult;
```

## Config

```rust
use atoman::{Config, ConfigExt};
use serde::{Deserialize, Serialize};

/// Application configuration.
#[derive(Clone, Debug, Default, Serialize, Deserialize, Config)]
pub struct Config {
    /// Listen port.
    pub port: u16,
}
```

The derive adds `Config::init(path)`, `Config::get()` and `Config::lock()`; all file work comes from
the `ConfigExt` trait, which must be in scope. The format is chosen by the extension of the file.

| Call | What it does |
|---|---|
| `Config::init(path).await` | reads the file or creates it with the defaults |
| `Config::get()` | `Arc<Config>`, lock-free |
| `Config::lock().await` | `StateGuard<Config>`, the only writer |
| `guard.save().await` | atomic write (temp file + rename) |
| `guard.blocking_save()` | the same from synchronous code |
| `Config::read().await` / `blocking_read()` | reads the file, the state is not changed |
| `value.write(path)` / `blocking_write(path)` | writes to another file |
| `Config::check(millis).await` | was the file changed (looks at most once per `millis`) |
| `Config::update().await` | reloads a changed file into the state |
| `Config::path()` | path of the file, empty before `init` |

- Nested structs: `#[derive(Config)]` + `#[config(nested)]`. Enums used in fields also derive
  `Config`, so that their variants are documented.
- `///` comments are written into a TOML file; comments already in the file are kept.
- `serde` attributes `rename`, `rename_all`, `skip`, `flatten` are respected. Add
  `#[serde(default)]` to new fields, so that old files still load.
- A global config cannot be generic.
- There is no `blocking_lock` or `blocking_init`. `blocking_save` does not update the file
  metadata, so a later `update()` reloads the file that was just written.

## State and StateGuard

```rust
static COUNTER: State<u32> = State::new(|| 10);

let now = COUNTER.get();          // Arc<u32>, never blocks
COUNTER.set(15).await;
*COUNTER.lock().await += 1;       // published when the guard is dropped
COUNTER.blocking_set(1);          // from synchronous code
```

The guard is copy-on-write: the value is cloned on the first mutable access.

| Method of the guard | What it does |
|---|---|
| `sync()` | publishes the changes now and keeps the lock |
| `sync_n(n)` | publishes on every n-th call |
| `cancel()` | drops the unpublished changes |
| `replace(value)` | replaces the value without cloning the old one |
| `is_modified()` | are there unpublished changes |

Traps:

- A second `lock()` / `set()` while a guard lives waits forever, also in the same task.
- Readers see the changes only after `sync()` or drop.
- `blocking_set` does not wait for a live guard, whose later publication overwrites the value.

For a guard kept in the state of a UI see `code-standard.md` (tool `forge standard`).

## Logger

```rust
use atoman::{Level, Logger, info, log};

Logger::init(path!("$state$/logs"), 100).await?; // directory, number of files to keep
Logger::set_level(Level::DEBUG).await;            // INFO by default

#[log(uid = %uid)]                                // the function becomes a span
async fn handle(uid: u64) {
    info!(amount = 5, "handled");
}

Logger::flush().await;                            // before exit
```

- `init` must run inside of a tokio runtime and only once: the second call panics.
- Debug builds also print to the console, release builds write only to the file.
- When the buffer is full, events are dropped instead of blocking the caller.
- A spawned task does not inherit the span: add `.instrument(Span::current())` (or `log_span`
  from `LogExt`).
- `%x` logs with `Display`, `?x` with `Debug`.

## Flag, SharedMap, SharedSet

```rust
static BUSY: Flag = Flag::new(false);
static USERS: SharedMap<u64, String> = SharedMap::new();
static ONLINE: SharedSet<u64> = SharedSet::new();

if !BUSY.enable() { /* `enable` returns the previous value: only one caller gets here */ }
let _guard = BUSY.guard();                      // disabled again on drop
let name = USERS.get(&1).map(|v| v.clone());    // clone out before any `.await`
```

`SharedMap` and `SharedSet` dereference to `DashMap` / `DashSet`. Do not hold their references
across an `.await`.
