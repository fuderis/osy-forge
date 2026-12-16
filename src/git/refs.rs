//! Names that the git tools handle without touching the repository: tag names and remote URLs
//! (GitHub and GitLab).

/// `0.2.4` -> `v0.2.4`; a tag that already starts with `v` is kept.
pub fn normalize_tag(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('v') {
        trimmed.to_string()
    } else {
        format!("v{trimmed}")
    }
}

/// Turns what the user typed into a remote URL:
///   * `owner/repo`, `github.com/owner/repo`, `github:owner/repo` -> `https://github.com/owner/repo.git`
///   * `gitlab.com/group/repo`, `gitlab:group/sub/repo` -> `https://gitlab.com/group/sub/repo.git`
///     (GitLab allows subgroups, GitHub exactly `owner/repo`)
///   * full URLs (`https://...`, `ssh://...`, `git@host:...`) are kept as they are.
pub fn normalize_remote_url(input: &str) -> Option<String> {
    let s = input.trim();
    if s.is_empty() || s.chars().any(char::is_whitespace) {
        return None;
    }
    if s.contains("://") || s.starts_with("git@") {
        return Some(s.to_string());
    }

    let (mut host, rest) = if let Some(r) = s.strip_prefix("gitlab:") {
        ("gitlab.com", r)
    } else if let Some(r) = s.strip_prefix("github:") {
        ("github.com", r)
    } else {
        ("github.com", s)
    };

    let mut path = rest.trim_matches('/');
    if let Some(p) = path.strip_prefix("gitlab.com/") {
        host = "gitlab.com";
        path = p;
    } else if let Some(p) = path.strip_prefix("github.com/") {
        host = "github.com";
        path = p;
    }
    let path = path.strip_suffix(".git").unwrap_or(path).trim_matches('/');

    let parts: Vec<&str> = path.split('/').collect();
    if parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    let ok = if host == "gitlab.com" {
        parts.len() >= 2
    } else {
        parts.len() == 2
    };
    ok.then(|| format!("https://{host}/{path}.git"))
}
