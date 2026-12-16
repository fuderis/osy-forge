//! Own `.gitignore` matcher (the safety net next to git itself).
//!
//! `git ls-files` never treats *tracked* files as ignored and does nothing outside of a repository.
//! The user's intent is simpler: whatever `.gitignore` lists is not part of the project. So the root
//! `.gitignore` is read on the client (through a script) and applied on top of git's answer.
//!
//! Supported: comments, `/anchored`, `dir/`, `*`, `?`, `**`. If the file contains negations (`!x`)
//! the matcher is disabled (it cannot be applied safely) and only git's answer is used.

#[derive(Debug, Clone)]
struct Rule {
    pattern: String,
    /// Matched against the whole path from the root (pattern had a leading or inner `/`).
    anchored: bool,
    /// Pattern ended with `/`: only directories match.
    dir_only: bool,
}

#[derive(Debug, Clone, Default)]
pub struct IgnoreRules {
    rules: Vec<Rule>,
}

impl IgnoreRules {
    pub fn parse(text: &str) -> Self {
        let mut rules = Vec::new();

        for raw in text.lines() {
            let line = raw.trim_end();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line.starts_with('!') {
                // negations cannot be applied safely by this simple matcher
                return Self::default();
            }
            let line = line
                .strip_prefix("\\#")
                .map(|r| format!("#{r}"))
                .unwrap_or_else(|| line.to_string());

            let mut pat = line.as_str();
            let mut anchored = false;
            let mut dir_only = false;
            if let Some(r) = pat.strip_prefix('/') {
                pat = r;
                anchored = true;
            }
            if let Some(r) = pat.strip_suffix('/') {
                pat = r;
                dir_only = true;
            }
            if pat.is_empty() {
                continue;
            }
            if pat.contains('/') {
                anchored = true;
            }
            rules.push(Rule {
                pattern: pat.to_string(),
                anchored,
                dir_only,
            });
        }
        Self { rules }
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// `path`: relative to the root, `/`-separated. A path is ignored if it or any parent matches.
    pub fn is_ignored(&self, path: &str, is_dir: bool) -> bool {
        if self.rules.is_empty() {
            return false;
        }
        let comps: Vec<&str> = path
            .split('/')
            .filter(|c| !c.is_empty() && *c != ".")
            .collect();

        for k in 1..=comps.len() {
            let prefix = comps[..k].join("/");
            let last = comps[k - 1];
            let prefix_is_dir = k < comps.len() || is_dir;

            for r in &self.rules {
                if r.dir_only && !prefix_is_dir {
                    continue;
                }
                let target = if r.anchored { prefix.as_str() } else { last };
                if glob(r.pattern.as_bytes(), target.as_bytes()) {
                    return true;
                }
            }
        }
        false
    }
}

/// Version control data and build output: never part of the project files, whatever
/// `.gitignore` says.
pub fn is_vcs_or_build(path: &str) -> bool {
    path.trim_start_matches("./")
        .split('/')
        .any(|c| c == ".git" || c == "target" || c == "node_modules")
}

/// Also leaves out `docs/forge/`: the reports of this very agent are not analysed
/// (but they are part of a backup).
pub fn is_hard_excluded(path: &str) -> bool {
    path.trim_start_matches("./").starts_with("docs/forge/") || is_vcs_or_build(path)
}

/// Glob with `*` (no `/`), `?` (no `/`) and `**` (anything, `**/` may match zero directories).
fn glob(p: &[u8], t: &[u8]) -> bool {
    match p.first() {
        None => t.is_empty(),
        Some(b'*') if p.get(1) == Some(&b'*') => {
            let rest = &p[2..];
            if let Some(after_slash) = rest.strip_prefix(b"/") {
                // `**/x`: zero directories, or any number of whole directories
                if glob(after_slash, t) {
                    return true;
                }
                (0..t.len()).any(|i| t[i] == b'/' && glob(after_slash, &t[i + 1..]))
            } else {
                (0..=t.len()).any(|i| glob(rest, &t[i..]))
            }
        }
        Some(b'*') => {
            let rest = &p[1..];
            let mut i = 0;
            loop {
                if glob(rest, &t[i..]) {
                    return true;
                }
                if i < t.len() && t[i] != b'/' {
                    i += 1;
                } else {
                    return false;
                }
            }
        }
        Some(b'?') => !t.is_empty() && t[0] != b'/' && glob(&p[1..], &t[1..]),
        Some(&c) => !t.is_empty() && t[0] == c && glob(&p[1..], &t[1..]),
    }
}
