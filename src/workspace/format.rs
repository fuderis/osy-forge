//! The answers of the client as text for the model, bounded so that one call cannot flood its
//! context.

use crate::utils;
use osy_share::{
    ChangeResult, CommandResult, FileKind, FileStat, GlobResult, GrepResult, ListResult, ReadResult,
};
use std::fmt::Write;

/// Characters of one answer of a file tool.
pub const MAX_OUTPUT: usize = 30_000;
/// Characters of one output stream of a script.
const MAX_STREAM: usize = 6000;
/// Said when the client cut a listing by its `max_list` limit.
const CUT: &str = "... (cut by the limit of one result: narrow the path or the pattern)\n";

/// Says what the paths of a listing are relative to, if it is not the working directory.
pub fn under(path: &str, listing: String) -> String {
    if path == "." {
        listing
    } else {
        format!("Searched `{path}`, the paths are relative to it:\n{listing}")
    }
}

/// Answer of `stat`.
pub fn stat(s: &FileStat) -> String {
    let mut out = format!("{}: {}", s.path, kind(s.kind));
    if s.kind == FileKind::File {
        let _ = write!(out, ", {} bytes", s.size);
    }
    if let Some(mime) = &s.mime {
        let _ = write!(out, ", {mime}");
    }
    if let Some(seconds) = s.modified {
        let _ = write!(out, ", modified at {seconds} (Unix time)");
    }
    out
}

/// Answer of `list`: one entry per line, directories end with `/`.
pub fn list(l: &ListResult) -> String {
    let mut out = String::new();
    for e in &l.entries {
        match e.kind {
            FileKind::Dir => {
                let _ = writeln!(out, "{}/", e.path);
            }
            FileKind::File => {
                let _ = writeln!(out, "{}  {}", e.path, e.size);
            }
            other => {
                let _ = writeln!(out, "{}  ({})", e.path, kind(other));
            }
        }
    }
    finish(out, l.truncated, "The directory is empty.")
}

/// Answer of `glob`.
pub fn glob(g: &GlobResult) -> String {
    let out = g.paths.iter().map(|p| format!("{p}\n")).collect();
    finish(out, g.truncated, "Nothing matches the pattern.")
}

/// Answer of `grep`: `path:line: text`, context lines are indented.
pub fn grep(g: &GrepResult) -> String {
    let mut out = String::new();
    for m in &g.matches {
        let first = m.line.saturating_sub(m.before.len());
        for (i, line) in m.before.iter().enumerate() {
            let _ = writeln!(out, "  {}| {line}", first + i);
        }
        let _ = writeln!(out, "{}:{}: {}", m.path, m.line, m.text);
        for (i, line) in m.after.iter().enumerate() {
            let _ = writeln!(out, "  {}| {line}", m.line + 1 + i);
        }
    }
    finish(out, g.truncated, "No matches.")
}

/// Answer of `read`: numbered lines, or base64 bytes, with where to go on.
pub fn read(r: &ReadResult) -> String {
    match r {
        ReadResult::Text {
            text,
            start,
            end,
            total_lines,
            ..
        } => {
            if *total_lines == 0 {
                return "The file is empty.".into();
            }
            let mut body = String::new();
            let mut next = *start;
            for line in text.lines() {
                let numbered = format!("{next:>5}| {line}\n");
                // a first line that is longer than the whole budget is shown cut
                if body.len() + numbered.len() > MAX_OUTPUT && next > *start {
                    break;
                }
                body.push_str(&utils::clip_middle(&numbered, MAX_OUTPUT));
                next += 1;
            }
            let mut out = format!("Lines {start}-{} of {total_lines}:\n{body}", next - 1);
            if next < *end || next <= *total_lines {
                let _ = write!(out, "... (continue from line {next})");
            }
            out
        }
        ReadResult::Binary {
            base64,
            offset,
            len,
            total,
            ..
        } => format!(
            "Bytes {offset}..{} of {total}, base64:\n{base64}",
            offset + len
        ),
    }
}

/// Answer of every operation that changes files.
pub fn change(done: &str, c: &ChangeResult) -> String {
    let mut out = format!("{done} `{}`", c.path);
    if let Some(bytes) = c.bytes {
        let _ = write!(out, " ({bytes} bytes)");
    }
    if let Some(note) = &c.note {
        let _ = write!(out, ": {note}");
    }
    out.push('.');
    out
}

/// Answer of a script.
pub fn command(r: &CommandResult) -> String {
    // never started, declined, timed out...: the reason is in `stderr`
    if !r.success && r.exit_code < 0 && r.stdout.trim().is_empty() {
        return format!("The script did not complete: {}", r.stderr.trim());
    }

    let mut out = format!("exit_code: {}", r.exit_code);
    for (name, text) in [("stdout", &r.stdout), ("stderr", &r.stderr)] {
        if !text.trim().is_empty() {
            let _ = write!(
                out,
                "\n{name}:\n{}",
                utils::clip_middle(text.trim_end(), MAX_STREAM)
            );
        }
    }
    out
}

fn kind(kind: FileKind) -> &'static str {
    match kind {
        FileKind::File => "file",
        FileKind::Dir => "directory",
        FileKind::Symlink => "symlink",
        FileKind::Other => "other",
    }
}

/// The lines of a listing within the budget, with the note about a cut.
fn finish(mut out: String, truncated: bool, empty: &str) -> String {
    let mut cut = truncated;
    if out.len() > MAX_OUTPUT {
        let end = out
            .char_indices()
            .map(|(i, _)| i)
            .take_while(|i| *i < MAX_OUTPUT)
            .last()
            .unwrap_or(0);
        let line = out[..end].rfind('\n').map_or(end, |i| i + 1);
        out.truncate(line);
        cut = true;
    }
    if cut {
        out.push_str(CUT);
    }
    if out.is_empty() {
        out.push_str(empty);
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::workspace::format::{MAX_OUTPUT, command, glob, read};
    use osy_share::{CommandResult, GlobResult, ReadResult};

    fn text(lines: usize, width: usize) -> ReadResult {
        ReadResult::Text {
            text: format!("{}\n", "x".repeat(width)).repeat(lines),
            start: 1,
            end: lines + 1,
            total_lines: lines,
            truncated: false,
        }
    }

    #[test]
    fn a_read_is_numbered_and_bounded() {
        let small = read(&text(2, 1));
        assert_eq!(small, "Lines 1-2 of 2:\n    1| x\n    2| x\n");

        let big = read(&text(1000, 100));
        assert!(big.len() < MAX_OUTPUT + 200, "{}", big.len());
        assert!(big.contains("(continue from line "), "no way to go on");

        let long = read(&text(1, 100_000));
        assert!(long.len() < MAX_OUTPUT + 200, "{}", long.len());
    }

    #[test]
    fn a_listing_is_cut_at_a_whole_line() {
        let paths = vec!["файл".repeat(10); 1000];
        let out = glob(&GlobResult {
            paths,
            truncated: false,
        });
        assert!(out.len() < MAX_OUTPUT + 100);
        assert!(out.contains("файл\n... (cut"));
    }

    #[test]
    fn a_declined_script_is_told_apart_from_a_failed_one() {
        let result = |exit_code, stderr: &str| CommandResult {
            stdout: String::new(),
            stderr: stderr.into(),
            exit_code,
            success: false,
        };
        assert_eq!(
            command(&result(-1, "declined")),
            "The script did not complete: declined"
        );
        assert_eq!(command(&result(2, "boom")), "exit_code: 2\nstderr:\nboom");
    }
}
