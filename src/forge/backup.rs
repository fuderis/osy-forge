//! The backup archive: the shell script that packs a list of files into
//! `<project>-<datetime>.zip` (with `zip`, or `python3`, or `bsdtar`), the destination and the
//! names. The script is plain text built here, so that it can be tested without a client.

use super::lang::shell_quote;

/// `~/x` -> `"$HOME"/'x'`, an absolute path is quoted as it is.
pub fn dest_expr(dest: &str) -> Result<String, String> {
    if dest == "~" {
        Ok("\"$HOME\"".into())
    } else if let Some(rest) = dest.strip_prefix("~/") {
        Ok(format!("\"$HOME\"/{}", shell_quote(rest)))
    } else if dest.starts_with('/') {
        Ok(shell_quote(dest))
    } else {
        Err(format!(
            "`dest` must be an absolute path or start with `~`, got `{dest}`."
        ))
    }
}

pub fn safe_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect()
}

pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

const SCRIPT: &str = r#"BASE=$(basename "$PWD")
STAMP=$(date +%Y-%m-%d_%H-%M-%S)
OUT_DIR=@@DEST@@
mkdir -p "$OUT_DIR" || { echo "cannot create $OUT_DIR" >&2; exit 1; }
OUT_DIR=$(cd "$OUT_DIR" && pwd) || exit 1
OUT="$OUT_DIR/@@NAME@@-$STAMP.zip"
LIST=$(mktemp 2>/dev/null || echo "/tmp/forge_list_$$")
cat > "$LIST" <<'@@EOF@@'
@@FILES@@
@@EOF@@
cd .. || exit 1
while IFS= read -r f; do [ -n "$f" ] && printf '%s/%s\n' "$BASE" "$f"; done < "$LIST" > "$LIST.p"
if command -v zip >/dev/null 2>&1; then
  zip -q "$OUT" -@ < "$LIST.p"
  CODE=$?
elif command -v python3 >/dev/null 2>&1; then
  python3 - "$OUT" "$LIST.p" <<'PY'
import sys, os, zipfile
out, lst = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z, open(lst, encoding="utf-8", errors="surrogateescape") as f:
    for line in f:
        p = line.rstrip("\n")
        if p and os.path.isfile(p):
            z.write(p)
PY
  CODE=$?
elif command -v bsdtar >/dev/null 2>&1; then
  bsdtar -a -cf "$OUT" -T "$LIST.p"
  CODE=$?
else
  echo 'no zip tool found (zip, python3 or bsdtar)' >&2
  CODE=127
fi
rm -f "$LIST" "$LIST.p"
if [ "$CODE" -ne 0 ]; then rm -f "$OUT"; echo "FORGE_FAIL=$CODE"; exit 0; fi
echo "FORGE_OUT=$OUT"
echo "FORGE_SIZE=$(wc -c < "$OUT" | tr -d ' ')"
exit 0
"#;

/// The script for `files` (relative paths, one per line): the archive `<name>-<datetime>.zip`
/// with a top-level directory is created in `dest_sh` (a shell expression from `dest_expr`).
pub fn script(dest_sh: &str, name: &str, files: &[String]) -> String {
    // the here-document delimiter must not be one of the file names
    let mut eof = String::from("FORGE_LIST_END");
    while files.iter().any(|f| f == &eof) {
        eof.push('X');
    }
    SCRIPT
        .replace("@@DEST@@", dest_sh)
        .replace("@@NAME@@", name)
        .replace("@@EOF@@", &eof)
        .replace("@@FILES@@", &files.join("\n"))
}

/// `(archive path, size in bytes)` from the output of the script; `None` if it failed.
pub fn parse_output(stdout: &str) -> Option<(String, Option<u64>)> {
    let path = stdout.lines().find_map(|l| l.strip_prefix("FORGE_OUT="))?;
    let size = stdout
        .lines()
        .find_map(|l| l.strip_prefix("FORGE_SIZE="))
        .and_then(|s| s.trim().parse::<u64>().ok());
    Some((path.to_string(), size))
}
