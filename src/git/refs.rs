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

#[cfg(test)]
mod tests {
    use crate::git::refs::{normalize_remote_url, normalize_tag};

    #[test]
    fn tags() {
        assert_eq!(normalize_tag("0.2.4"), "v0.2.4");
        assert_eq!(normalize_tag(" v1.0.0 "), "v1.0.0");
    }

    #[test]
    fn github_remotes() {
        let gh = |p: &str| Some(format!("https://github.com/{p}.git"));
        assert_eq!(
            normalize_remote_url("fuderis/osy-forge"),
            gh("fuderis/osy-forge")
        );
        assert_eq!(
            normalize_remote_url("/fuderis/osy-forge/"),
            gh("fuderis/osy-forge")
        );
        assert_eq!(
            normalize_remote_url("fuderis/osy-forge.git"),
            gh("fuderis/osy-forge")
        );
        assert_eq!(
            normalize_remote_url("github.com/fuderis/osy-forge"),
            gh("fuderis/osy-forge")
        );
        assert_eq!(
            normalize_remote_url("github:fuderis/osy-forge"),
            gh("fuderis/osy-forge")
        );
        // GitHub has no subgroups
        assert_eq!(normalize_remote_url("a/b/c"), None);
    }

    #[test]
    fn gitlab_remotes() {
        let gl = |p: &str| Some(format!("https://gitlab.com/{p}.git"));
        assert_eq!(
            normalize_remote_url("gitlab:fuderis/osy-forge"),
            gl("fuderis/osy-forge")
        );
        assert_eq!(
            normalize_remote_url("gitlab.com/fuderis/osy-forge"),
            gl("fuderis/osy-forge")
        );
        assert_eq!(
            normalize_remote_url("gitlab.com/fuderis/osy-forge.git"),
            gl("fuderis/osy-forge")
        );
        // subgroups are part of the path
        assert_eq!(
            normalize_remote_url("gitlab:team/sub/repo"),
            gl("team/sub/repo")
        );
        assert_eq!(normalize_remote_url("gitlab:only-a-name"), None);
    }

    #[test]
    fn full_urls_are_kept() {
        for url in [
            "https://github.com/fuderis/osy-forge",
            "https://gitlab.example.org/team/repo.git",
            "ssh://git@host/x/y.git",
            "git@github.com:fuderis/osy-forge.git",
            "git@gitlab.com:team/sub/repo.git",
        ] {
            assert_eq!(normalize_remote_url(url), Some(url.to_string()));
        }
    }

    #[test]
    fn garbage_is_rejected() {
        assert_eq!(normalize_remote_url("just-a-name"), None);
        assert_eq!(normalize_remote_url("a b/c"), None);
        assert_eq!(normalize_remote_url(""), None);
        assert_eq!(normalize_remote_url("a//b"), None);
    }
}
