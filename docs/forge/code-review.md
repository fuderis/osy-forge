> This file is generated automatically by the `forge` skill (`check` tool). Do not edit it by hand: the next `check` run overwrites it.

# Code review of `forge`

## Missing doc comments

Public items need a real `///` comment (not empty, not `TODO`), so the API is clear without reading the code.

- `src/config/mod.rs:76` `pub fn diff_prompt(&self) -> &str {`
- `src/config/mod.rs:79` `pub fn commit_prompt(&self) -> &str {`
- `src/config/mod.rs:83` `pub fn diff_options(&self) -> Options {`
- `src/config/mod.rs:86` `pub fn commit_options(&self) -> Options {`
- `src/config/mod.rs:92` `pub fn completions_options(&self) -> Options {`
- `src/config/mod.rs:96` `pub fn embeddings_options(&self) -> Options {`
- `src/config/mod.rs:104` `pub llm: LLMOptions,`
- `src/error/mod.rs:8` `pub enum Error {`
- `src/forge/diag.rs:12` `pub struct Diag {`
- `src/forge/diag.rs:13` `pub file: String,`
- `src/forge/diag.rs:14` `pub line: u32,`
- `src/forge/diag.rs:15` `pub col: u32,`
- `src/forge/diag.rs:18` `pub code: String,`
- `src/forge/diag.rs:19` `pub message: String,`
- `src/forge/diag.rs:29` `pub struct Findings {`
- `src/forge/diag.rs:30` `pub ran: bool,`
- `src/forge/diag.rs:31` `pub note: Option<String>,`
- `src/forge/diag.rs:32` `pub diagnostics: Vec<Diag>,`
- `src/forge/diag.rs:36` `pub fn skipped(note: &str) -> Self {`
- `src/forge/diag.rs:44` `pub fn errors(&self) -> usize {`
- `src/forge/diag.rs:51` `pub fn warnings(&self) -> usize {`
- `src/forge/io.rs:76` `pub struct FileEntry {`
- `src/forge/io.rs:79` `pub bytes: u64,`
- `src/forge/io.rs:82` `pub struct FileList {`
- `src/forge/io.rs:83` `pub files: Vec<FileEntry>,`
- `src/forge/lang.rs:14` `pub enum Lang {`
- `src/forge/lang.rs:29` `pub fn label(self) -> &'static str {`
- `src/forge/lang.rs:45` `pub fn parse(s: &str) -> Option<Lang> {`
- `src/forge/lang.rs:110` `pub fn shell_quote(s: &str) -> String {`
- `src/forge/lang.rs:138` `pub struct BuildOpts {`
- `src/forge/lang.rs:141` `pub features: Vec<String>,`
- `src/forge/lang.rs:142` `pub all_features: bool,`
- `src/forge/lang.rs:143` `pub no_default_features: bool,`
- `src/forge/lang.rs:144` `pub package: Option<String>,`
- `src/forge/lang.rs:151` `pub args: Vec<String>,`
- `src/forge/lang.rs:155` `pub enum Profile {`
- `src/forge/lang.rs:162` `pub fn profile(&self) -> Profile {`
- `src/forge/lang.rs:183` `pub script: String,`
- `src/forge/lang.rs:184` `pub notes: Vec<String>,`
- `src/forge/lang.rs:232` `pub fn build_plan(lang: Lang, o: &BuildOpts, root_files: &[String]) -> Plan {`
- ... and 122 more

## Types in `utils`

`utils` is for simple helpers only: move types and their handlers into their own modules.

- `src/utils/cargo.rs:4` `pub struct CrateVersionInfo {`
- `src/utils/cargo.rs:13` `pub enum VersionResolution {`
- `src/utils/git.rs:343` `pub enum SwitchMode<'a> {`

## Item order

Order: imports, `const`, `static`, `type`, types with their `impl` (trait impls last), external impls, functions, tests. One layout makes code easy to find.

- `src/config/mod.rs:75` `impl LLMOptions {`: `impl LLMOptions` goes above the trait impls
- `src/forge/diag.rs:164` `struct Group<'a> {`: types go above functions
- `src/forge/io.rs:76` `pub struct FileEntry {`: types go above functions
- `src/forge/io.rs:82` `pub struct FileList {`: types go above functions
- `src/forge/io.rs:88` `const LIST_SCRIPT: &str = r#"if git rev-parse --is-inside-work-tree >/dev/null 2>&1; then`: constants go above functions
- `src/forge/lang.rs:138` `pub struct BuildOpts {`: types go above functions
- `src/forge/lang.rs:155` `pub enum Profile {`: types go above functions
- `src/forge/lang.rs:161` `impl BuildOpts {`: goes right under `BuildOpts`
- `src/forge/lang.rs:182` `pub struct Plan {`: types go above functions
- `src/forge/lang.rs:200` `const PY_FIND: &str = "PY=$(command -v python3 || command -v python) || { echo 'python not found in ...`: constants go above functions
- `src/forge/lang.rs:580` `pub const EXIT_MARK: &str = "###FORGE_EXIT=";`: constants go above functions
- `src/forge/lang.rs:581` `pub const LINES_MARK: &str = "###FORGE_LINES=";`: constants go above functions
- `src/forge/lang.rs:582` `pub const MATCHES_MARK: &str = "###FORGE_MATCHES";`: constants go above functions
- `src/forge/lang.rs:583` `pub const TAIL_MARK: &str = "###FORGE_TAIL";`: constants go above functions
- `src/forge/lang.rs:610` `pub struct Logged {`: types go above functions
- `src/forge/lang.rs:712` `const SCRIPT: &str = r#"BASE=$(basename "$PWD")`: constants go above functions
- `src/forge/mod.rs:67` `pub struct Snapshot {`: types go above functions
- `src/forge/mod.rs:89` `impl Snapshot {`: goes right under `Snapshot`
- `src/forge/project.rs:222` `impl Workspace {`: goes right under `Workspace`
- `src/forge/project.rs:488` `struct Rule {`: types go above functions
- `src/forge/project.rs:497` `pub struct IgnoreRules {`: types go above functions
- `src/forge/source.rs:11` `fn is_ident(c: char) -> bool {`: functions go below constants
- `src/forge/source.rs:16` `fn lit(out: &mut String, c: char, blank_strings: bool) {`: functions go below constants
- `src/forge/source.rs:30` `pub fn strip(src: &str, blank_strings: bool) -> String {`: functions go below constants
- `src/forge/source.rs:188` `pub fn module_doc(source: &str) -> Option<String> {`: functions go below types
- `src/forge/stats.rs:43` `pub struct FileStat {`: types go above functions
- `src/forge/stats.rs:69` `pub struct LongFn {`: types go above functions
- `src/forge/stats.rs:80` `pub struct CodeHints {`: types go above functions
- `src/forge/stats.rs:102` `pub const COMMENT_MARKERS: [&str; 6] = ["TODO", "FIXME", "HACK", "XXX", "TEMP", "DEBUG"];`: constants go above functions
- `src/forge/stats.rs:500` `pub struct Report {`: types go above functions
- `src/forge/testplan.rs:239` `pub struct TestSummary {`: types go above functions
- `src/forge/testplan.rs:261` `static RESULT_RE: LazyLock<Regex> = LazyLock::new(|| {`: statics go above functions
- `src/forge/testplan.rs:265` `static FAILED_RE: LazyLock<Regex> =`: statics go above functions
- `src/forge/unused.rs:27` `fn kind_of(t: &TargetInfo) -> Kind {`: functions go below types
- `src/forge/unused.rs:130` `pub struct ModDecl {`: types go above functions
- `src/forge/unused.rs:139` `pub struct Scan {`: types go above functions
- `src/forge/unused.rs:145` `static MOD_RE: LazyLock<Regex> =`: statics go above functions
- `src/forge/unused.rs:147` `static PATH_ATTR_RE: LazyLock<Regex> = LazyLock::new(|| {`: statics go above functions
- `src/forge/unused.rs:150` `static INCLUDE_RE: LazyLock<Regex> =`: statics go above functions
- `src/forge/unused.rs:152` `static ROOT_RE: LazyLock<Regex> =`: statics go above functions
- ... and 3 more

## Code hints

### Many `unwrap` / `expect` calls

Each one can crash the program: return the error with `?` instead.

- `src/forge/unused.rs:146` `LazyLock::new(|| Regex::new(r"\bmod\s+([A-Za-z_][A-Za-z0-9_]*)\s*([;{])").expect("regex"));`
- `src/forge/unused.rs:148` `Regex::new(r#"#\[\s*path\s*=\s*"([^"]*)"\s*\]\s*(?:pub\s*(?:\([^)]*\))?\s*)?$"#).expect("regex")`
- `src/forge/unused.rs:151` `LazyLock::new(|| Regex::new(r#"\binclude!\s*\(\s*"([^"]+)"\s*\)"#).expect("regex"));`
- `src/forge/unused.rs:153` `LazyLock::new(|| Regex::new(r"\b([A-Za-z_][A-Za-z0-9_]*)\s*::").expect("regex"));`
- `src/forge/unused.rs:155` `Regex::new(r"\b(?:extern\s+crate|use)\s+([A-Za-z_][A-Za-z0-9_]*)\s*(?:;|as\b)").expect("regex")`
- `src/forge/unused.rs`: also lines 167, 168, 248

### Marker comments

Unfinished or temporary code: resolve it or move it to the issue tracker.

- `src/forge/stats.rs:2` `` //! (`dbg!`, `todo!`, TODO / TEMP / DEBUG comments), `unwrap` hot spots, `unsafe` without a ``
- `src/forge/stats.rs:100` `` /// Words in comments that mark unfinished or temporary code. `TEMP` and `DEBUG` are for the ``
- `src/forge/style.rs:220` `` /// Is there a doc comment with real text? Empty lines and `TODO` notes do not count. ``

## Housekeeping

### Files without a `//!` description

A `//!` line says what the module is for and shows up in the `scan` tree.

- `src/skills/forge.rs`
- `src/skills/git.rs`
- `src/utils/cargo.rs`
- `src/utils/git.rs`

