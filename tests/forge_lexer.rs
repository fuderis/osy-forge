//! Tests of the comment / literal stripper.
#![allow(dead_code)]

#[path = "../src/forge/source.rs"]
mod source;

use source::strip;

#[test]
fn line_and_block_comments_are_blanked() {
    let src = "mod a; // mod b;\n/* mod c; */ mod d;\n";
    let out = strip(src, false);
    assert!(out.contains("mod a;"));
    assert!(out.contains("mod d;"));
    assert!(!out.contains("mod b"));
    assert!(!out.contains("mod c"));
}

#[test]
fn nested_block_comments() {
    let out = strip("/* a /* mod x; */ mod y; */ mod z;", false);
    assert!(!out.contains("mod x"));
    assert!(!out.contains("mod y"));
    assert!(out.contains("mod z;"));
}

#[test]
fn strings_are_kept_or_blanked() {
    let src = r#"let s = "mod x;"; mod y;"#;
    assert!(strip(src, false).contains("mod x;"));
    let blank = strip(src, true);
    assert!(!blank.contains("mod x"));
    assert!(blank.contains("mod y;"));
}

#[test]
fn escaped_quote_does_not_end_the_string() {
    let blank = strip(r#"let s = "a \" mod x; "; mod y;"#, true);
    assert!(!blank.contains("mod x"));
    assert!(blank.contains("mod y;"));
}

#[test]
fn raw_strings() {
    let blank = strip("let s = r#\"mod x; \" still\"#; mod y;", true);
    assert!(!blank.contains("mod x"));
    assert!(blank.contains("mod y;"));
    // an identifier that merely ends with `r` is not a raw string
    let out = strip("let bar = \"q\"; mod z;", true);
    assert!(out.contains("mod z;"));
}

#[test]
fn chars_and_lifetimes() {
    let blank = strip(
        "let c = '{'; fn f<'a>(x: &'a str) {} let d = '\\''; mod y;",
        true,
    );
    // the brace in the char literal is gone, the lifetime is untouched
    assert_eq!(blank.matches('{').count(), 1);
    assert!(blank.contains("<'a>"));
    assert!(blank.contains("&'a str"));
    assert!(blank.contains("mod y;"));
}

#[test]
fn layout_is_preserved() {
    let src = "// комментарий\nlet s = \"héllo\"; /* ü\n ü */ x\n";
    for blank in [true, false] {
        let out = strip(src, blank);
        assert_eq!(out.len(), src.len(), "byte length must be kept");
        assert_eq!(out.matches('\n').count(), src.matches('\n').count());
    }
}
