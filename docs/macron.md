# macron

Derive macros and short macros for everyday code.
Repository: <https://github.com/fuderis/macron-rs>. Written for version **0.8.3**.

## Features

| Feature       | Adds                                                 |
|---------------|------------------------------------------------------|
| `derive`      | `Display`, `Error`, `From`, `Into`                   |
| `path`        | `path!`                                              |
| `string`      | `str!`                                               |
| `collections` | `map!`, `set!`, `hash_map!`, `vec_deque!` and others |
| `regex`       | `re!`                                                |
| `input`       | `input!`, `inputln!`                                 |
| `async`       | `async_trait`, `async_recursion`                     |
| `full`        | everything                                           |

## Display

```rust
#[derive(Display)]
#[display(fmt = "{name}#{id}")]     // struct: fields by name, `{0}` for tuples
struct User { name: String, id: u64 }

#[derive(Display)]
#[display(rename_all = "kebab-case")]
enum Kind { FastMode }              // "fast-mode"

#[derive(Debug, Display)]
enum Problem {
    Unit,                           // "Unit"
    Single(std::io::Error),         // no `fmt`: the Display of the field
    #[display(fmt = "{0} / {1}")]
    Pair(u8, u8),
    #[display(fmt = "bad line {line}: {text}")]
    Parse { line: usize, text: String },
}
```

Without `fmt`, a variant with named fields or with several fields prints only its name.

## Error

```rust
#[derive(Debug, Display, Error)]
enum Problem {
    Sourced { source: DynError },          // a field named `source` is the source
    Chained(#[source] Box<std::fmt::Error>), // in a tuple variant mark it
    Plain(std::io::Error),                 // no source
}
```

The source field must dereference to an error: box it (`Box<T>`, `DynError`, `Option<Box<T>>`).
A plain `#[source] std::io::Error` does not compile.

## From

A variant (or struct) with exactly one field gets `From<T>`, and also `From<Box<T>>`. A `Box<T>`
field gets `From<T>` too.

```rust
#[derive(From)]
enum Error {
    Io(std::io::Error),                 // `?` works with io errors
    Custom(String),
    #[from(skip)]                       // a second `String` would be a conflict
    NotFound(String),
    #[from(&str, expr = value.len())]   // an extra conversion; the input is `value`
    Len(usize),
}
```

`#[from(Type, with = function)]` converts through a function.

## Into

```rust
#[derive(From, Into)]
struct Id(u64);

let number: u64 = Id::from(4).into();
```

On an enum, `Into` panics when the variant does not hold the requested type, so prefer `match`.

## path!

`PathBuf` with system directories. A `$` **after** the alias adds the crate name of the application.

```rust
path!("$config$/config.toml")   // Linux: ~/.config/<app>/config.toml
path!("$config/anything")       // Linux: ~/.config/anything
path!("$state$/logs")           // Linux: ~/.local/state/<app>/logs
path!("~/Backups")              // the home directory
path!("data/{id}.json")         // formatting, like `format!`
path!(value)                    // from a variable, aliases work too
```

Aliases: `$` (the binary), `$/` (its directory), `~` / `$home`, `$ssh`, `$config`, `$share`,
`$state`, `$cache`, `$temp`, `$downloads`, `$documents`, `$music`, `$pictures`, `$videos`.

- `$home$` and `$ssh$` add a hidden `.<app>` folder on Unix.
- A missing variable such as `HOME` panics, an unknown alias does not compile.
- Known defect (`macron-path` 0.4.0, used by `macron` 0.8.3): on macOS and Windows `path!(value)`
  with a variable does not compile, whatever alias it holds, and neither does a literal with
  `$videos`. Until it is fixed, use literals in cross-platform code.

## str!, collections, re!

```rust
str!()                          // String::new()
str!("v{x}")                    // format!
str!("{}-{}", 1, 2)
str!(value)                     // value.to_string()
map! {"a": 1, "b" => 2}         // HashMap
set![1, 1, 2]                   // HashSet of 2
re!("^v{major}\\.")             // Regex; panics on a bad pattern, braces are formatting
```

## Helpers without a feature

`boxed!(x)`, `pinned!(future)`, `arc!(x)` and `matches_downcast!(err, pattern)` for a `DynError`.
