//! The code standard of the projects: the recommended architecture and the rules of `check`.
//!
//! The text lives in `standard.md`. Its `{NAME}` placeholders are filled with the constants that
//! `check` itself uses, so the limits in the document cannot drift from the analysis.

use super::{
    stats::{COMMENT_MARKERS, LARGE_FILE_LINES, LARGE_FN_LINES},
    style::GROUPS,
};

/// The document with the placeholders.
const TEMPLATE: &str = include_str!("standard.md");

/// The text of `code-standard.md`.
pub fn render() -> String {
    TEMPLATE
        .replace("{LARGE_FILE_LINES}", &LARGE_FILE_LINES.to_string())
        .replace("{LARGE_FN_LINES}", &LARGE_FN_LINES.to_string())
        .replace("{ITEM_ORDER}", &GROUPS.join(" → "))
        .replace(
            "{COMMENT_MARKERS}",
            &COMMENT_MARKERS.map(|m| format!("`{m}`")).join(", "),
        )
}

#[cfg(test)]
mod tests {
    use crate::forge::{standard::render, stats, style};

    #[test]
    fn has_the_architecture_and_the_rules_of_check() {
        let md = render();
        for part in [
            "src/config/mod.rs",
            "src/error/mod.rs",
            "src/utils/mod.rs",
            "src/prelude.rs",
            "atoman::Logger",
            "macron::path!",
            "## Rules verified by `forge check`",
            "// INVARIANT:",
            "// SAFETY:",
            "tell the human",
        ] {
            assert!(md.contains(part), "{part} is missing");
        }
    }

    #[test]
    fn limits_come_from_the_analysis() {
        let md = render();
        assert!(md.contains(&format!(
            "at most {} lines of code",
            stats::LARGE_FILE_LINES
        )));
        assert!(md.contains(&format!("at most {} lines.", stats::LARGE_FN_LINES)));
        for marker in stats::COMMENT_MARKERS {
            assert!(md.contains(&format!("`{marker}`")));
        }
        assert!(md.contains(&style::GROUPS.join(" → ")));
    }

    #[test]
    fn every_placeholder_is_filled() {
        let md = render();
        let left = md.split('{').skip(1).find(|rest| {
            rest.split_once('}').is_some_and(|(name, _)| {
                name.contains('_') && name.chars().all(|c| c.is_ascii_uppercase() || c == '_')
            })
        });
        assert!(left.is_none(), "{left:?}");
    }
}
