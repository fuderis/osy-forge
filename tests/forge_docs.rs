//! Tests of the module description (`//!`) reader.
#![allow(dead_code)]

#[path = "../src/forge/source.rs"]
mod source;

use source::module_doc;

#[test]
fn first_line_of_the_module_comment() {
    let src = "//! Scans the project.\n//! Second line.\n\nuse std::fmt;\n";
    assert_eq!(module_doc(src).as_deref(), Some("Scans the project."));
}

#[test]
fn skips_license_header_and_attributes() {
    let src = "// Copyright (C) 2026\n// GPL\n\n#![allow(unused)]\n//! Agent entry point.\nfn main() {}\n";
    assert_eq!(module_doc(src).as_deref(), Some("Agent entry point."));
}

#[test]
fn skips_block_license_header() {
    let src = "/*\n * License\n * //! not a doc\n */\n//! Real doc\nmod a;\n";
    assert_eq!(module_doc(src).as_deref(), Some("Real doc"));
    assert_eq!(
        module_doc("/* one line */\n//! After\n").as_deref(),
        Some("After")
    );
}

#[test]
fn heading_loses_hash_and_empty_lines_are_skipped() {
    assert_eq!(module_doc("//!\n//! # Title\n").as_deref(), Some("Title"));
}

#[test]
fn item_or_outer_doc_ends_the_search() {
    assert_eq!(module_doc("use std::io;\n//! late\n"), None);
    assert_eq!(module_doc("/// outer\nfn f() {}\n//! late\n"), None);
    assert_eq!(module_doc(""), None);
}
