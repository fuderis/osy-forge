//! Client-side access: everything the `forge` skill does with the user's files and tools goes
//! through the agent's Script event (`Dialog::silent_script`), the agent itself touches nothing.

use super::{
    lang::{self, Logged},
    project::{self, IgnoreRules, OUT_DIR, Workspace, is_hard_excluded, is_vcs_or_build},
};
use crate::{prelude::*, utils::shell_quote};

/// Max files per `cat` script.
const READ_BATCH: usize = 40;
/// Max total bytes per `cat` script: the client may truncate very large outputs.
const READ_BUDGET: u64 = 120 * 1024;
/// Files per `awk` script that reads file heads.
const HEAD_BATCH: usize = 150;
/// Files per `wc -l` script.
const COUNT_BATCH: usize = 400;
/// Max size of one heredoc chunk when writing a file.
const WRITE_CHUNK: usize = 48 * 1024;

const LIST_SCRIPT: &str = r#"if git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  echo '#git'
  IGN=$(mktemp 2>/dev/null || echo "/tmp/forge_ign_$$")
  git ls-files -z -ci --exclude-standard 2>/dev/null | tr '\0' '\n' > "$IGN"
  git ls-files -z -co --exclude-standard 2>/dev/null | tr '\0' '\n' | grep -vxF -f "$IGN" | tr '\n' '\0' | xargs -0 -r wc -c 2>/dev/null
  rm -f "$IGN"
else
  echo '#find'
  find . -type f -not -path '*/target/*' -not -path '*/.git/*' -not -path '*/node_modules/*' -exec wc -c {} + 2>/dev/null
fi
echo '#end'
exit 0
"#;

/// A file of the project on the client.
#[derive(Debug, Clone)]
pub struct FileEntry {
    /// Relative to the root, `/`-separated.
    pub path: String,
    /// Size in bytes.
    pub bytes: u64,
}

/// The files of the project.
pub struct FileList {
    /// Files sorted by path.
    pub files: Vec<FileEntry>,
    /// Listed with `git ls-files` (so `.gitignore` is applied by git itself).
    pub via_git: bool,
}

/// A unique, shell-safe marker (heredoc delimiters, output separators).
fn marker(prefix: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!(
        "{prefix}{nanos:x}X{:x}",
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

/// Runs a short shell script (listing, reading, writing) in `root` on the client machine.
pub async fn sh(tx: &Sender<Bytes>, root: &Path, script: &str) -> Result<CommandResult> {
    let cmd = format!(
        "cd {} || exit 1\n{script}",
        shell_quote(&root.to_string_lossy())
    );
    Ok(event!(Shell(cmd, false), 120)?)
}

/// Runs a long script (build, tests, compiler checks) in `root`.
pub async fn sh_long(tx: &Sender<Bytes>, root: &Path, script: &str) -> Result<CommandResult> {
    let cmd = format!(
        "cd {} || exit 1\n{script}",
        shell_quote(&root.to_string_lossy())
    );
    Ok(event!(Shell(cmd, false), 3600)?)
}

/// Runs a long script with a bounded output: only the exit code, the lines matching `grep` and the
/// last `tail` lines come back.
pub async fn run_logged(
    tx: &Sender<Bytes>,
    root: &Path,
    script: &str,
    tail: usize,
    grep: Option<&str>,
) -> Result<Logged> {
    let res = sh_long(tx, root, &lang::wrap_logged(script, tail, grep)).await?;
    lang::parse_logged(&res.stdout).ok_or_else(|| {
        Error::Custom(format!(
            "The command output could not be read (the script did not finish): {}",
            res.stderr.trim()
        ))
        .into()
    })
}

/// `  <number> <path>` -> `(number, path)`.
fn split_counted(line: &str) -> Option<(u64, &str)> {
    let (n, rest) = line.trim_start().split_once(char::is_whitespace)?;
    let n = n.parse::<u64>().ok()?;
    let path = rest.trim_start().trim_start_matches("./");
    (!path.is_empty() && path != "total").then_some((n, path))
}

/// All files of the project: tracked and new ones without ignored (by git, by the root
/// `.gitignore` and by the hard excludes: `target`, `.git`, `node_modules`; with `reports == false`
/// also `docs/forge`, the reports of this agent).
pub async fn list_files(
    tx: &Sender<Bytes>,
    root: &Path,
    reports: bool,
) -> Result<(FileList, IgnoreRules)> {
    let res = sh(tx, root, LIST_SCRIPT).await?;
    if !res.stdout.lines().any(|l| l.trim() == "#end") {
        return Err(Error::Custom(
            "The file list was cut off by the client (too many files). Pass a narrower `path`."
                .into(),
        )
        .into());
    }

    let rules_res = sh(tx, root, "cat .gitignore 2>/dev/null\nexit 0").await?;
    let rules = IgnoreRules::parse(&rules_res.stdout);

    let mut via_git = false;
    let mut map = std::collections::BTreeMap::new();
    for line in res.stdout.lines() {
        match line.trim() {
            "#git" => via_git = true,
            "#find" | "#end" => {}
            _ => {
                if let Some((bytes, path)) = split_counted(line) {
                    let excluded = if reports {
                        is_vcs_or_build(path)
                    } else {
                        is_hard_excluded(path)
                    };
                    if !excluded && !rules.is_ignored(path, false) {
                        map.insert(path.to_string(), bytes);
                    }
                }
            }
        }
    }
    let files = map
        .into_iter()
        .map(|(path, bytes)| FileEntry { path, bytes })
        .collect();
    Ok((FileList { files, via_git }, rules))
}

/// Names (not paths) of the files in the root directory.
pub async fn root_names(tx: &Sender<Bytes>, root: &Path) -> Result<Vec<String>> {
    let res = sh(tx, root, "ls -1A 2>/dev/null\nexit 0").await?;
    Ok(res
        .stdout
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect())
}

/// Number of lines of each file (batched `wc -l`).
pub async fn count_lines(
    tx: &Sender<Bytes>,
    root: &Path,
    paths: &[String],
) -> Result<HashMap<String, usize>> {
    let mut out = HashMap::new();
    for chunk in paths.chunks(COUNT_BATCH) {
        let delim = marker("FORGE_EOF_");
        let script = format!(
            "tr '\\n' '\\0' <<'{delim}' | xargs -0 -r wc -l 2>/dev/null\n{}\n{delim}\nexit 0\n",
            chunk.join("\n")
        );
        let res = sh(tx, root, &script).await?;
        for line in res.stdout.lines() {
            if let Some((n, path)) = split_counted(line) {
                out.insert(path.to_string(), n as usize);
            }
        }
    }
    Ok(out)
}

/// Groups files into read batches limited by file count and total size.
pub fn plan_batches(files: &[FileEntry]) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    let mut cur: Vec<String> = Vec::new();
    let mut bytes = 0u64;

    for f in files {
        if !cur.is_empty() && (cur.len() >= READ_BATCH || bytes + f.bytes > READ_BUDGET) {
            out.push(std::mem::take(&mut cur));
            bytes = 0;
        }
        cur.push(f.path.clone());
        bytes += f.bytes;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn quoted_list(files: &[String]) -> String {
    files
        .iter()
        .map(|f| shell_quote(f))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Reads several files with one script. Every file is wrapped into begin/end markers, so a
/// truncated output is detected instead of silently losing data.
/// Returns the files that arrived completely and the ones that did not.
async fn read_once(
    tx: &Sender<Bytes>,
    root: &Path,
    files: &[String],
) -> Result<(Vec<(String, String)>, Vec<String>)> {
    let mark = marker("FORGE");
    let script = format!(
        "for f in {}; do printf '\\n==={mark}:%s===\\n' \"$f\"; cat -- \"$f\" 2>/dev/null; printf '\\n===/{mark}===\\n'; done\nexit 0",
        quoted_list(files)
    );
    let res = sh(tx, root, &script).await?;

    let begin = format!("==={mark}:");
    let end = format!("===/{mark}===");
    let mut done: Vec<(String, String)> = Vec::new();
    let mut cur: Option<(String, Vec<&str>)> = None;

    for line in res.stdout.lines() {
        if let Some(path) = line
            .strip_prefix(&begin)
            .and_then(|r| r.strip_suffix("==="))
        {
            // a begin marker without an end marker: the previous file is incomplete and dropped
            cur = Some((path.to_string(), Vec::new()));
        } else if line == end {
            if let Some((p, lines)) = cur.take() {
                done.push((p, lines.join("\n")));
            }
        } else if let Some((_, lines)) = cur.as_mut() {
            lines.push(line);
        }
    }

    let got: HashSet<&str> = done.iter().map(|(p, _)| p.as_str()).collect();
    let missing = files
        .iter()
        .filter(|f| !got.contains(f.as_str()))
        .cloned()
        .collect();
    Ok((done, missing))
}

/// Reads a batch; what is missing (truncated output) is re-read in smaller batches.
/// Returns the texts and the paths that could not be read at all.
pub async fn read_resilient(
    tx: &Sender<Bytes>,
    root: &Path,
    batch: Vec<String>,
) -> Result<(Vec<(String, String)>, Vec<String>)> {
    let mut done = Vec::new();
    let mut unread = Vec::new();
    let mut stack = vec![batch];

    while let Some(b) = stack.pop() {
        let (got, missing) = read_once(tx, root, &b).await?;
        done.extend(got);
        if missing.is_empty() {
            continue;
        }
        if b.len() == 1 {
            unread.push(missing[0].clone());
        } else if missing.len() == 1 {
            stack.push(missing);
        } else {
            let mid = missing.len() / 2;
            stack.push(missing[..mid].to_vec());
            stack.push(missing[mid..].to_vec());
        }
    }
    Ok((done, unread))
}

/// Leading comment lines of Rust files (enough to find the `//!` description): the output is a
/// few lines per file, not the whole sources.
pub async fn read_heads(
    tx: &Sender<Bytes>,
    root: &Path,
    files: &[String],
) -> Result<HashMap<String, String>> {
    const AWK: &str = r#"awk 'FNR==1{stop=0; print "===HEAD:" FILENAME "==="} !stop{ if (FNR<=80 && $0 ~ /^[ \t]*($|\/\/|\/\*|\*|#!\[)/) print; else stop=1 }'"#;

    let mut out = HashMap::new();
    let mut stack: Vec<Vec<String>> = files.chunks(HEAD_BATCH).map(|c| c.to_vec()).collect();

    while let Some(batch) = stack.pop() {
        // "./" keeps names with `=` from being taken for awk assignments
        let list = batch
            .iter()
            .map(|f| shell_quote(&format!("./{f}")))
            .collect::<Vec<_>>()
            .join(" ");
        let res = sh(
            tx,
            root,
            &format!("{AWK} {list} 2>/dev/null\necho '===HEAD-END==='\nexit 0"),
        )
        .await?;

        if !res.stdout.lines().any(|l| l == "===HEAD-END===") {
            // truncated: retry in halves
            if batch.len() > 1 {
                let mid = batch.len() / 2;
                stack.push(batch[..mid].to_vec());
                stack.push(batch[mid..].to_vec());
            }
            continue;
        }

        let mut cur: Option<(String, Vec<&str>)> = None;
        for line in res.stdout.lines() {
            if let Some(name) = line
                .strip_prefix("===HEAD:")
                .and_then(|r| r.strip_suffix("==="))
            {
                if let Some((p, lines)) = cur.take() {
                    out.insert(p, lines.join("\n"));
                }
                cur = Some((name.trim_start_matches("./").to_string(), Vec::new()));
            } else if line == "===HEAD-END===" {
                break;
            } else if let Some((_, lines)) = cur.as_mut() {
                lines.push(line);
            }
        }
        if let Some((p, lines)) = cur.take() {
            out.insert(p, lines.join("\n"));
        }
    }
    Ok(out)
}

/// The shell line that keeps the generated reports out of git: a `.gitignore` in their directory
/// that ignores every file of it, itself included. An existing one is left alone.
fn ignore_reports(rel_path: &str) -> String {
    let inside = rel_path
        .strip_prefix(OUT_DIR)
        .is_some_and(|rest| rest.starts_with('/'));
    if inside {
        format!("[ -e {OUT_DIR}/.gitignore ] || printf '*\\n' > {OUT_DIR}/.gitignore\n")
    } else {
        String::new()
    }
}

/// Writes `content` to `rel_path` (relative to `root`) in heredoc chunks. Creates the directories.
pub async fn write_file(
    tx: &Sender<Bytes>,
    root: &Path,
    rel_path: &str,
    content: &str,
) -> Result<()> {
    let mut delim = marker("FORGE_EOF_");
    while content.contains(&delim) {
        delim.push('X');
    }

    let file_q = shell_quote(rel_path);
    let dir_q = shell_quote(
        Path::new(rel_path)
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .filter(|p| !p.is_empty())
            .as_deref()
            .unwrap_or("."),
    );

    for (i, chunk) in chunk_text(content, WRITE_CHUNK).into_iter().enumerate() {
        let op = if i == 0 { ">" } else { ">>" };
        let ignore = if i == 0 {
            ignore_reports(rel_path)
        } else {
            String::new()
        };
        let script = format!(
            "mkdir -p {dir_q} || exit 1\n{ignore}cat {op} {file_q} <<'{delim}'\n{chunk}{delim}\n"
        );
        let res = sh(tx, root, &script).await?;
        if !res.success {
            return Err(Error::Custom(format!(
                "Failed to write `{rel_path}`: {}",
                res.stderr.trim()
            ))
            .into());
        }
    }
    Ok(())
}

/// Splits text into chunks of about `limit` bytes; every chunk ends with a newline.
fn chunk_text(text: &str, limit: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut cur = String::new();

    for line in text.split_inclusive('\n') {
        // a pathological very long line is hard-wrapped on char boundaries
        let mut rest = line;
        while !rest.is_empty() {
            let mut end = rest.len().min(limit);
            while !rest.is_char_boundary(end) {
                end -= 1;
            }
            let (piece, tail) = rest.split_at(end);
            if !cur.is_empty() && cur.len() + piece.len() > limit {
                chunks.push(std::mem::take(&mut cur));
            }
            cur.push_str(piece);
            rest = tail;
            if !rest.is_empty() {
                cur.push('\n');
            }
        }
    }
    if !cur.is_empty() {
        chunks.push(cur);
    }
    if chunks.is_empty() {
        chunks.push("\n".into());
    }
    chunks
        .into_iter()
        .map(|mut c| {
            if !c.ends_with('\n') {
                c.push('\n');
            }
            c
        })
        .collect()
}

/// `cargo metadata` of the project (`Err` if cargo is missing or the manifest is broken).
pub async fn cargo_metadata(tx: &Sender<Bytes>, root: &Path) -> Result<Workspace> {
    // `--no-deps`: works offline and keeps the output small (only workspace members)
    let script = "command -v cargo >/dev/null 2>&1 || { echo 'cargo not found in PATH' >&2; exit 127; }\n\
                  cargo metadata --format-version 1 --no-deps";
    let res = sh_long(tx, root, script).await?;
    if !res.success {
        return Err(Error::Custom(format!("cargo metadata failed: {}", res.stderr.trim())).into());
    }
    project::parse_metadata(&res.stdout, root).map_err(|e| Error::Custom(e).into())
}
