//! Tests of tag names and remote URLs (GitHub and GitLab).
#![allow(dead_code)]

#[path = "../src/git/refs.rs"]
mod refs;

use refs::{normalize_remote_url, normalize_tag};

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
