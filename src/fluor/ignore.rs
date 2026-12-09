//! Own `.gitignore` matcher (the safety net next to git itself).
//!
//! `git ls-files` / `git check-ignore` never treat *tracked* files as ignored and do nothing outside
//! of a repository. The user's intent is simpler: whatever `.gitignore` lists is not analysed. So the
//! root `.gitignore` is read (on the client, through a script) and applied on top of git's answer.
//!
//! Supported: comments, `/anchored`, `dir/`, `*`, `?`, `**`. If the file contains negations (`!x`)
//! the matcher is disabled (it cannot be applied safely) and only git's answer is used.

use super::io;
use crate::prelude::*;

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
    /// Reads `<root>/.gitignore`.
    pub async fn load(tx: &Sender<Bytes>, root: &Path) -> Result<Self> {
        let res = io::sh(tx, root, "cat .gitignore 2>/dev/null\nexit 0", Duration::from_secs(30)).await?;
        Ok(Self::parse(&res.stdout))
    }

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
        let comps: Vec<&str> = path.split('/').filter(|c| !c.is_empty() && *c != ".").collect();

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchored_dir() {
        let r = IgnoreRules::parse("/agents\ntarget/\n*.log\n# comment\n");
        assert!(r.is_ignored("agents", true));
        assert!(r.is_ignored("agents/forge", true));
        assert!(r.is_ignored("agents/forge/src/main.rs", false));
        assert!(!r.is_ignored("crates/agents/src/lib.rs", false));
        assert!(r.is_ignored("target/debug/build.rs", false));
        assert!(r.is_ignored("crates/x/target", true));
        assert!(!r.is_ignored("crates/x/target", false)); // `target/` matches dirs only
        assert!(r.is_ignored("a/b/debug.log", false));
        assert!(!r.is_ignored("src/lib.rs", false));
    }

    #[test]
    fn unanchored_name_and_globs() {
        let r = IgnoreRules::parse("agents/\ndocs/*/tmp\nsrc/**/gen.rs\n");
        assert!(r.is_ignored("crates/agents/src/lib.rs", false));
        assert!(r.is_ignored("docs/a/tmp", true));
        assert!(!r.is_ignored("docs/a/b/tmp", true));
        assert!(r.is_ignored("src/gen.rs", false));
        assert!(r.is_ignored("src/a/b/gen.rs", false));
        assert!(!r.is_ignored("src/a/bgen.rs", false));
    }

    #[test]
    fn negation_disables_matcher() {
        let r = IgnoreRules::parse("agents/\n!agents/keep\n");
        assert!(r.is_empty());
        assert!(!r.is_ignored("agents/forge", true));
    }
}
