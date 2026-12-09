//! All access to the user's machine goes through `Dialog::confirmed_script`
//! (the agent never touches the file system directly).

use crate::prelude::*;

/// Max files per `cat` script.
pub const READ_BATCH: usize = 40;
/// Max total bytes per `cat` script: the client may truncate very large outputs.
pub const READ_BUDGET: u64 = 120 * 1024;
/// Max size of one heredoc chunk when writing a file.
const WRITE_CHUNK: usize = 48 * 1024;
/// Files bigger than this are skipped by the scanner.
const MAX_FILE_KB: u32 = 400;

pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Path relative to `root` (forward slashes); unchanged if it is outside of `root`.
pub fn rel_path(root: &Path, abs: &str) -> String {
    Path::new(abs)
        .strip_prefix(root)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| abs.replace('\\', "/"))
}

/// Runs a shell script in `root` on the client machine, without asking the user again.
pub async fn sh(
    tx: &Sender<Bytes>,
    root: &Path,
    script: &str,
    timeout: Duration,
) -> Result<CommandResult> {
    let cmd = format!(
        "cd {} || exit 1\n{script}",
        shell_quote(&root.to_string_lossy())
    );
    match Dialog::confirmed_script(tx, cmd, timeout).await? {
        Some(res) => Ok(res),
        None => Err(Error::OperationTimeout.into()),
    }
}

pub struct FileList {
    /// `(path relative to the root, size in bytes)`
    pub files: Vec<(String, u64)>,
    /// `true`: listed with `git ls-files` (so `.gitignore` is respected); `false`: plain `find`.
    pub via_git: bool,
}

/// Lists source files under `dirs` (relative to `root`; empty = whole root).
///
/// Inside a git repository the list comes from `git ls-files --cached --others --exclude-standard`
/// minus tracked files that match ignore patterns (`-ci`), so everything ignored by `.gitignore`
/// (and global/`info/exclude` rules) is skipped even if it was committed earlier.
/// Otherwise `find` is used, skipping `target`, `.git` and `node_modules`.
pub async fn list_files(
    tx: &Sender<Bytes>,
    root: &Path,
    dirs: &[String],
    ext: &str,
) -> Result<FileList> {
    let targets = if dirs.is_empty() {
        ".".to_string()
    } else {
        dirs.iter()
            .map(|d| shell_quote(d))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let re = shell_quote(&format!("\\.{ext}$"));
    let name = shell_quote(&format!("*.{ext}"));
    let script = format!(
        "if git rev-parse --is-inside-work-tree >/dev/null 2>&1; then\n\
           echo '#git'\n\
           IGN=$(mktemp 2>/dev/null || echo \"/tmp/fluor_ign_$$\")\n\
           git ls-files -z -ci --exclude-standard -- {targets} 2>/dev/null | tr '\\0' '\\n' > \"$IGN\"\n\
           git ls-files -z -co --exclude-standard -- {targets} 2>/dev/null | tr '\\0' '\\n' | grep {re} \
             | grep -v -e '^target/' -e '/target/' -e 'node_modules/' | grep -vxF -f \"$IGN\" \
             | tr '\\n' '\\0' | xargs -0 -r wc -c 2>/dev/null\n\
           rm -f \"$IGN\"\n\
         else\n\
           echo '#find'\n\
           find {targets} -type f -name {name} -size -{MAX_FILE_KB}k \
             -not -path '*/target/*' -not -path '*/.git/*' -not -path '*/node_modules/*' \
             -exec wc -c {{}} + 2>/dev/null\n\
         fi\n\
         exit 0"
    );
    let res = sh(tx, root, &script, Duration::from_secs(60)).await?;

    // `wc -c` prints `  <size> <path>` lines plus `total` lines
    let mut via_git = false;
    let mut map = std::collections::BTreeMap::new();
    for line in res.stdout.lines() {
        if line.trim() == "#git" {
            via_git = true;
            continue;
        }
        let Some((size, path)) = line.trim_start().split_once(char::is_whitespace) else {
            continue;
        };
        let Ok(size) = size.parse::<u64>() else {
            continue;
        };
        let path = path.trim_start().trim_start_matches("./");
        if path.is_empty() || path == "total" || size > u64::from(MAX_FILE_KB) * 1024 {
            continue;
        }
        map.insert(path.to_string(), size);
    }
    Ok(FileList {
        files: map.into_iter().collect(),
        via_git,
    })
}

/// Groups files into read batches limited by file count and total size.
pub fn plan_batches(files: &[(String, u64)]) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    let mut cur: Vec<String> = Vec::new();
    let mut bytes = 0u64;

    for (path, size) in files {
        if !cur.is_empty() && (cur.len() >= READ_BATCH || bytes + size > READ_BUDGET) {
            out.push(std::mem::take(&mut cur));
            bytes = 0;
        }
        cur.push(path.clone());
        bytes += size;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub struct ReadOutcome {
    pub files: Vec<(String, String)>,
    /// Requested files whose content did not arrive completely.
    pub missing: Vec<String>,
}

/// Reads several files with one script. Every file is wrapped into begin/end markers,
/// so a truncated output is detected instead of silently losing data.
pub async fn read_files(tx: &Sender<Bytes>, root: &Path, files: &[String]) -> Result<ReadOutcome> {
    if files.is_empty() {
        return Ok(ReadOutcome {
            files: vec![],
            missing: vec![],
        });
    }
    let mark = format!(
        "FLUOR{}",
        Id::new()
            .to_string()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
    );
    let list = files
        .iter()
        .map(|f| shell_quote(f))
        .collect::<Vec<_>>()
        .join(" ");
    let script = format!(
        "for f in {list}; do printf '\\n==={mark}:%s===\\n' \"$f\"; cat -- \"$f\" 2>/dev/null; printf '\\n===/{mark}===\\n'; done\nexit 0"
    );
    let res = sh(tx, root, &script, Duration::from_secs(120)).await?;

    let begin = format!("==={mark}:");
    let end = format!("===/{mark}===");
    let mut done: Vec<(String, String)> = Vec::new();
    let mut cur: Option<(String, Vec<&str>)> = None;

    for line in res.stdout.lines() {
        if let Some(path) = line
            .strip_prefix(&begin)
            .and_then(|r| r.strip_suffix("==="))
        {
            // a begin marker without an end marker: the previous file is incomplete -> dropped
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
    Ok(ReadOutcome {
        files: done,
        missing,
    })
}

/// Reads a batch; if parts of it are missing (truncated output), re-reads them in smaller batches.
/// Returns the content and `(path, reason)` for files that could not be read at all.
pub async fn read_resilient(
    tx: &Sender<Bytes>,
    root: &Path,
    batch: Vec<String>,
) -> Result<(Vec<(String, String)>, Vec<(String, String)>)> {
    let mut done = Vec::new();
    let mut unread = Vec::new();
    let mut stack = vec![batch];

    while let Some(b) = stack.pop() {
        let out = read_files(tx, root, &b).await?;
        done.extend(out.files);
        let missing = out.missing;
        if missing.is_empty() {
            continue;
        }
        if b.len() == 1 {
            unread.push((
                missing[0].clone(),
                "could not be read (unreadable file or truncated script output)".to_string(),
            ));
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

/// Writes `content` to `rel_path` (relative to `root`) in heredoc chunks. Creates parent directories.
pub async fn write_file(
    tx: &Sender<Bytes>,
    root: &Path,
    rel_path: &str,
    content: &str,
) -> Result<()> {
    let mut delim = format!(
        "FLUOR_EOF_{}",
        Id::new()
            .to_string()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
    );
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
        let script =
            format!("mkdir -p {dir_q} || exit 1\ncat {op} {file_q} <<'{delim}'\n{chunk}{delim}\n");
        let res = sh(tx, root, &script, Duration::from_secs(60)).await?;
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

/// Splits text into chunks of ~`limit` bytes; every chunk ends with a newline.
fn chunk_text(text: &str, limit: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut cur = String::new();

    let push_piece = |piece: &str, cur: &mut String, chunks: &mut Vec<String>| {
        if !cur.is_empty() && cur.len() + piece.len() > limit {
            chunks.push(std::mem::take(cur));
        }
        cur.push_str(piece);
    };

    for line in text.split_inclusive('\n') {
        if line.len() <= limit {
            push_piece(line, &mut cur, &mut chunks);
            continue;
        }
        // pathological very long line: hard-wrap on char boundaries
        let mut start = 0;
        while start < line.len() {
            let mut end = (start + limit).min(line.len());
            while !line.is_char_boundary(end) {
                end -= 1;
            }
            let part = &line[start..end];
            let piece = if part.ends_with('\n') {
                part.to_string()
            } else {
                format!("{part}\n")
            };
            push_piece(&piece, &mut cur, &mut chunks);
            start = end;
        }
    }
    if !cur.is_empty() {
        if !cur.ends_with('\n') {
            cur.push('\n');
        }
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
