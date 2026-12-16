//! Reading of the module documentation (`//!`) at the top of a Rust source file.

/// Lines at the top of a file that are searched for the module comment.
pub const DOC_SCAN_LINES: usize = 80;

/// First meaningful line of the module comment (`//!`) at the top of a Rust source.
///
/// Blank lines, plain `//` comments, `/* ... */` blocks (license headers) and `#![...]` attributes
/// may come before it; the first item (or an outer `///` comment) ends the search.
/// A markdown heading loses its `#`.
pub fn module_doc(source: &str) -> Option<String> {
    let mut in_block = false;

    for line in source.lines().take(DOC_SCAN_LINES) {
        let t = line.trim();

        if in_block {
            if t.contains("*/") {
                in_block = false;
            }
            continue;
        }
        if t.is_empty() {
            continue;
        }
        if let Some(rest) = t.strip_prefix("//!") {
            let text = rest.trim().trim_start_matches('#').trim();
            if text.is_empty() {
                continue;
            }
            return Some(text.to_owned());
        }
        if t.starts_with("///") {
            return None;
        }
        if t.starts_with("/*") && !t.starts_with("/*!") {
            in_block = !t.contains("*/");
            continue;
        }
        if t.starts_with("//") || t.starts_with("#![") {
            continue;
        }
        return None;
    }
    None
}
