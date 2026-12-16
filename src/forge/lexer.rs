//! Minimal Rust lexer: blanks out comments (and, optionally, the contents of string and char
//! literals) while keeping the line structure, so that text heuristics do not see commented-out
//! code such as `// pub mod fluor;`.

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// A char inside of a literal: kept, or blanked with `blank_strings`.
fn lit(out: &mut String, c: char, blank_strings: bool) {
    if !blank_strings {
        out.push(c);
    } else if c == '\n' {
        out.push('\n');
    } else {
        for _ in 0..c.len_utf8() {
            out.push(' ');
        }
    }
}

/// Replaces comments with spaces. With `blank_strings` the contents of string and char literals are
/// blanked too (the quotes stay). Newlines are always preserved.
pub fn strip(src: &str, blank_strings: bool) -> String {
    let chars: Vec<char> = src.chars().collect();
    let n = chars.len();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;

    // every blanked char keeps its UTF-8 length, so byte offsets of the output match the input
    fn blank(out: &mut String, c: char) {
        if c == '\n' {
            out.push('\n');
        } else {
            for _ in 0..c.len_utf8() {
                out.push(' ');
            }
        }
    }

    while i < n {
        let c = chars[i];
        let next = chars.get(i + 1).copied();

        // line comment
        if c == '/' && next == Some('/') {
            while i < n && chars[i] != '\n' {
                blank(&mut out, chars[i]);
                i += 1;
            }
            continue;
        }

        // block comment (nested)
        if c == '/' && next == Some('*') {
            let mut depth = 0usize;
            while i < n {
                if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                    depth += 1;
                    out.push_str("  ");
                    i += 2;
                } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    out.push_str("  ");
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    blank(&mut out, chars[i]);
                    i += 1;
                }
            }
            continue;
        }

        // raw string: r"..", r#".."#, br".."
        if c == 'r' || (c == 'b' && next == Some('r')) {
            let prev_ident = i > 0 && is_ident(chars[i - 1]);
            let start = if c == 'b' { i + 2 } else { i + 1 };
            let mut j = start;
            while j < n && chars[j] == '#' {
                j += 1;
            }
            if !prev_ident && j < n && chars[j] == '"' {
                let hashes = j - start;
                // opening: prefix, hashes and the quote stay
                for k in i..=j {
                    out.push(chars[k]);
                }
                i = j + 1;
                while i < n {
                    if chars[i] == '"' && (0..hashes).all(|h| chars.get(i + 1 + h) == Some(&'#')) {
                        out.push('"');
                        for _ in 0..hashes {
                            out.push('#');
                        }
                        i += 1 + hashes;
                        break;
                    }
                    lit(&mut out, chars[i], blank_strings);
                    i += 1;
                }
                continue;
            }
        }

        // string literal
        if c == '"' {
            out.push('"');
            i += 1;
            while i < n {
                let d = chars[i];
                if d == '\\' && i + 1 < n {
                    lit(&mut out, d, blank_strings);
                    lit(&mut out, chars[i + 1], blank_strings);
                    i += 2;
                    continue;
                }
                if d == '"' {
                    out.push('"');
                    i += 1;
                    break;
                }
                lit(&mut out, d, blank_strings);
                i += 1;
            }
            continue;
        }

        // char literal or lifetime
        if c == '\'' {
            let is_char = if next == Some('\\') {
                true
            } else {
                chars.get(i + 2) == Some(&'\'') && next != Some('\'')
            };
            if is_char {
                out.push('\'');
                i += 1;
                if chars.get(i) == Some(&'\\') {
                    // escape: skip the backslash and the next char, then up to the closing quote
                    lit(&mut out, '\\', blank_strings);
                    i += 1;
                    if i < n {
                        lit(&mut out, chars[i], blank_strings);
                        i += 1;
                    }
                }
                while i < n && chars[i] != '\'' && chars[i] != '\n' {
                    lit(&mut out, chars[i], blank_strings);
                    i += 1;
                }
                if i < n && chars[i] == '\'' {
                    out.push('\'');
                    i += 1;
                }
                continue;
            }
            // lifetime / label
            out.push('\'');
            i += 1;
            continue;
        }

        out.push(c);
        i += 1;
    }
    out
}
