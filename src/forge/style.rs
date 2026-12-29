//! Style rules checked on the syntax tree: doc comments of public items, no types in `utils`
//! and the order of the items of a file. Inline tests are only checked for their place.

use syn::{
    Attribute, Expr, Fields, ImplItem, Item, Lit, Meta, Type, Visibility,
    visit::{self, Visit},
};

/// Longer source snippets are cut.
const SNIPPET_CHARS: usize = 100;
/// Names of the ordered groups of items, in the order they must appear in.
pub(super) const GROUPS: [&str; 8] = [
    "imports",
    "type aliases",
    "constants",
    "statics",
    "types",
    "impls of external types",
    "functions",
    "tests",
];
/// Group of `struct`, `enum`, `union` and `trait` declarations.
const TYPES: usize = 4;
/// Group of `impl` blocks of types that are not declared in the file.
const EXTERNAL_IMPLS: usize = 5;
/// Group of the inline tests.
const TESTS: usize = 7;

/// The rule that is broken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// A public item without a meaningful doc comment.
    Doc,
    /// A `struct` or `enum` inside of a `utils` module.
    UtilsType,
    /// An item in the wrong place of its file.
    Order,
}

/// One broken rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// The broken rule.
    pub rule: Rule,
    /// 1-based line of the item.
    pub line: usize,
    /// The source line of the item.
    pub code: String,
    /// What is wrong with the place of the item (only for [`Rule::Order`]).
    pub note: String,
}

/// Collects the findings of one file.
struct Checker<'s> {
    lines: Vec<&'s str>,
    in_utils: bool,
    findings: Vec<Finding>,
}

impl Checker<'_> {
    fn add(&mut self, rule: Rule, line: usize, note: String) {
        let raw = self
            .lines
            .get(line.saturating_sub(1))
            .copied()
            .unwrap_or("");
        self.findings.push(Finding {
            rule,
            line,
            code: snippet(raw),
            note,
        });
    }

    fn require_doc(&mut self, vis: &Visibility, attrs: &[Attribute], line: usize) {
        if matches!(vis, Visibility::Public(_)) && !is_documented(attrs) {
            self.add(Rule::Doc, line, String::new());
        }
    }

    fn require_field_docs<'a>(&mut self, fields: impl IntoIterator<Item = &'a syn::Field>) {
        for f in fields {
            if let Some(name) = &f.ident {
                self.require_doc(&f.vis, &f.attrs, name.span().start().line);
            }
        }
    }

    fn forbid_in_utils(&mut self, line: usize) {
        if self.in_utils {
            self.add(Rule::UtilsType, line, String::new());
        }
    }

    /// Checks the order of the items of one module.
    fn check_order(&mut self, items: &[Item]) {
        let local: Vec<String> = items.iter().filter_map(type_name).collect();
        // `(group, line)` of the items that have a fixed place
        let mut placed: Vec<(usize, usize)> = Vec::new();

        for (i, item) in items.iter().enumerate() {
            if let Item::Mod(m) = item
                && !is_test(item)
                && let Some((_, inner)) = &m.content
            {
                self.check_order(inner);
            }
            if let Item::Impl(imp) = item
                && !is_test(item)
                && let Some(name) = self_name(&imp.self_ty).filter(|n| local.contains(n))
            {
                self.check_impl(imp, &name, i.checked_sub(1).map(|p| &items[p]));
                continue;
            }
            if let Some(found) = place_of(item) {
                placed.push(found);
            }
        }

        let groups: Vec<usize> = placed.iter().map(|p| p.0).collect();
        let keep = in_order(&groups);
        for (i, &(group, line)) in placed.iter().enumerate() {
            if keep[i] {
                continue;
            }
            let below = (i + 1..placed.len()).find(|&k| keep[k] && groups[k] < group);
            let note = match below {
                Some(k) => format!("{} go below {}", GROUPS[group], GROUPS[groups[k]]),
                None => {
                    let above = (0..i).rev().find(|&k| keep[k] && groups[k] > group);
                    let other = above.map(|k| GROUPS[groups[k]]).unwrap_or_default();
                    format!("{} go above {other}", GROUPS[group])
                }
            };
            self.add(Rule::Order, line, note);
        }
    }

    /// An `impl` of a local type stands right under the type or under its other `impl` blocks,
    /// inherent blocks first.
    fn check_impl(&mut self, imp: &syn::ItemImpl, name: &str, previous: Option<&Item>) {
        let line = imp.impl_token.span.start().line;
        match previous {
            Some(Item::Impl(p)) if self_name(&p.self_ty).as_deref() == Some(name) => {
                if imp.trait_.is_none() && p.trait_.is_some() {
                    let note = format!("`impl {name}` goes above the trait impls");
                    self.add(Rule::Order, line, note);
                }
            }
            Some(p) if type_name(p).as_deref() == Some(name) => {}
            _ => {
                let note = format!("goes right under `{name}`");
                self.add(Rule::Order, line, note);
            }
        }
    }
}

impl<'ast> Visit<'ast> for Checker<'_> {
    fn visit_item(&mut self, item: &'ast Item) {
        if is_test(item) {
            return;
        }
        match item {
            Item::Struct(s) => {
                let line = s.ident.span().start().line;
                self.forbid_in_utils(line);
                self.require_doc(&s.vis, &s.attrs, line);
                if let Fields::Named(f) = &s.fields {
                    self.require_field_docs(&f.named);
                }
            }
            Item::Enum(e) => {
                let line = e.ident.span().start().line;
                self.forbid_in_utils(line);
                self.require_doc(&e.vis, &e.attrs, line);
            }
            Item::Union(u) => {
                let line = u.ident.span().start().line;
                self.forbid_in_utils(line);
                self.require_doc(&u.vis, &u.attrs, line);
                self.require_field_docs(&u.fields.named);
            }
            Item::Type(t) => self.require_doc(&t.vis, &t.attrs, t.ident.span().start().line),
            Item::Trait(t) => self.require_doc(&t.vis, &t.attrs, t.ident.span().start().line),
            Item::Fn(f) => self.require_doc(&f.vis, &f.attrs, f.sig.ident.span().start().line),
            _ => {}
        }

        let outer = self.in_utils;
        if matches!(item, Item::Mod(m) if m.ident == "utils") {
            self.in_utils = true;
        }
        visit::visit_item(self, item);
        self.in_utils = outer;
    }

    fn visit_impl_item(&mut self, item: &'ast ImplItem) {
        if let ImplItem::Fn(f) = item {
            if has_test_attr(&f.attrs) {
                return;
            }
            self.require_doc(&f.vis, &f.attrs, f.sig.ident.span().start().line);
        }
        visit::visit_impl_item(self, item);
    }
}

/// A source line for the report: trimmed and cut.
pub fn snippet(line: &str) -> String {
    let t = line.trim();
    if t.chars().count() <= SNIPPET_CHARS {
        t.to_string()
    } else {
        let cut: String = t.chars().take(SNIPPET_CHARS).collect();
        format!("{cut}...")
    }
}

/// Is there a doc comment with real text? Empty lines and "to do" notes do not count.
fn is_documented(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|a| {
        let Meta::NameValue(nv) = &a.meta else {
            return false;
        };
        if !nv.path.is_ident("doc") {
            return false;
        }
        let Expr::Lit(lit) = &nv.value else {
            return true; // `#[doc = include_str!(..)]`
        };
        let Lit::Str(text) = &lit.lit else {
            return false;
        };
        text.value().lines().any(|line| {
            line.split(|c: char| !c.is_alphanumeric())
                .find(|w| !w.is_empty())
                .is_some_and(|w| !w.eq_ignore_ascii_case("todo"))
        })
    })
}

/// `#[cfg(test)]`, `#[test]` or `#[tokio::test]`.
fn has_test_attr(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|a| {
        if a.path().segments.last().is_some_and(|s| s.ident == "test") {
            return true;
        }
        a.path().is_ident("cfg")
            && matches!(&a.meta, Meta::List(l) if l.tokens.to_string() == "test")
    })
}

fn is_test(item: &Item) -> bool {
    let attrs = match item {
        Item::Const(i) => &i.attrs,
        Item::Enum(i) => &i.attrs,
        Item::Fn(i) => &i.attrs,
        Item::Impl(i) => &i.attrs,
        Item::Mod(i) => &i.attrs,
        Item::Static(i) => &i.attrs,
        Item::Struct(i) => &i.attrs,
        Item::Trait(i) => &i.attrs,
        Item::Type(i) => &i.attrs,
        _ => return false,
    };
    has_test_attr(attrs)
}

/// Name of a type or trait that the item declares.
fn type_name(item: &Item) -> Option<String> {
    match item {
        Item::Struct(i) => Some(i.ident.to_string()),
        Item::Enum(i) => Some(i.ident.to_string()),
        Item::Union(i) => Some(i.ident.to_string()),
        Item::Trait(i) => Some(i.ident.to_string()),
        _ => None,
    }
}

/// Name of the type of an `impl`, if it is written without a path.
fn self_name(ty: &Type) -> Option<String> {
    match ty {
        Type::Path(p) if p.qself.is_none() && p.path.segments.len() == 1 => {
            Some(p.path.segments[0].ident.to_string())
        }
        Type::Reference(r) => self_name(&r.elem),
        _ => None,
    }
}

/// `(group, line)` of an item; `None` for items that may stand anywhere (macros, inline modules).
fn place_of(item: &Item) -> Option<(usize, usize)> {
    let (group, span) = match item {
        Item::Use(i) => (0, i.use_token.span),
        Item::ExternCrate(i) => (0, i.extern_token.span),
        // `#[cfg(test)] mod tests;` is a declaration, not an inline test
        Item::Mod(i) if i.content.is_none() => (0, i.mod_token.span),
        Item::Mod(i) if is_test(item) => (TESTS, i.mod_token.span),
        Item::Const(i) => (2, i.const_token.span),
        Item::Static(i) => (3, i.static_token.span),
        Item::Type(i) => (1, i.type_token.span),
        Item::Struct(i) => (TYPES, i.struct_token.span),
        Item::Enum(i) => (TYPES, i.enum_token.span),
        Item::Union(i) => (TYPES, i.union_token.span),
        Item::Trait(i) => (TYPES, i.trait_token.span),
        Item::Impl(i) => (EXTERNAL_IMPLS, i.impl_token.span),
        Item::Fn(i) => (6, i.sig.fn_token.span),
        _ => return None,
    };
    let group = if is_test(item) { TESTS } else { group };
    Some((group, span.start().line))
}

/// Marks the longest non-decreasing subsequence: the rest are the items to move.
fn in_order(groups: &[usize]) -> Vec<bool> {
    let n = groups.len();
    let mut length = vec![1usize; n];
    let mut previous: Vec<Option<usize>> = vec![None; n];
    for i in 0..n {
        for j in 0..i {
            if groups[j] <= groups[i] && length[j] + 1 > length[i] {
                length[i] = length[j] + 1;
                previous[i] = Some(j);
            }
        }
    }
    let mut keep = vec![false; n];
    let mut current = (0..n).max_by_key(|&i| length[i]);
    while let Some(i) = current {
        keep[i] = true;
        current = previous[i];
    }
    keep
}

/// Checks one Rust file; `path` is relative to the project. `None` if the file cannot be parsed.
pub fn check(path: &str, source: &str) -> Option<Vec<Finding>> {
    let rooted = format!("/{path}");
    let mut checker = Checker {
        lines: source.lines().collect(),
        in_utils: rooted.contains("/src/utils/") || rooted.ends_with("/src/utils.rs"),
        findings: Vec::new(),
    };
    let parsed = syn::parse_file(source).map(|file| {
        checker.visit_file(&file);
        checker.check_order(&file.items);
    });
    // the agent is a long-running server: drop the source map that keeps the line numbers
    proc_macro2::extra::invalidate_current_thread_spans();
    parsed.ok()?;

    checker.findings.sort_by_key(|f| f.line);
    Some(checker.findings)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(path: &str, source: &str, rule: Rule) -> Vec<usize> {
        check(path, source)
            .expect("valid Rust")
            .into_iter()
            .filter(|f| f.rule == rule)
            .map(|f| f.line)
            .collect()
    }

    #[test]
    fn public_items_need_real_doc_comments() {
        let src = "\
pub struct A {
    pub x: u8,
    y: u8,
}
///
pub enum B {}
/// TODO
pub type C = u8;
/// TODO: describe
#[derive(Debug)]
pub fn d() {}
/// Documented.
pub struct E {
    /** Also documented. */
    pub x: u8,
}
pub(crate) fn private() {}
impl E {
    pub fn method(&self) {}
}
#[cfg(test)]
mod tests {
    pub fn helper() {}
}
";
        assert_eq!(lines("src/a.rs", src, Rule::Doc), [1, 2, 6, 8, 11, 19]);
    }

    #[test]
    fn utils_modules_hold_no_types() {
        let src =
            "struct A;\nfn f() {\n    enum B {}\n}\n#[cfg(test)]\nmod tests {\n    struct T;\n}\n";
        for path in ["src/utils/a.rs", "crates/x/src/utils.rs"] {
            assert_eq!(lines(path, src, Rule::UtilsType), [1, 3]);
        }
        assert!(lines("src/models/a.rs", src, Rule::UtilsType).is_empty());
        let inline = "mod utils {\n    struct A;\n}\n";
        assert_eq!(lines("src/lib.rs", inline, Rule::UtilsType), [2]);
    }

    #[test]
    fn a_correct_file_has_no_order_findings() {
        let src = "\
mod x;
use std::fmt;
type C = u8;
const A: u8 = 0;
static B: u8 = 0;
struct S;
impl S {}
impl S {}
impl fmt::Display for S {}
enum E {}
impl E {}
impl Clone for Foreign {}
fn f() {}
#[cfg(test)]
mod tests {}
";
        assert!(lines("src/a.rs", src, Rule::Order).is_empty());
    }

    #[test]
    fn only_the_misplaced_item_is_reported() {
        let src = "fn early() {}\nstruct A;\nstruct B;\nfn f() {}\n";
        let found = check("src/a.rs", src).expect("valid Rust");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].line, 1);
        assert_eq!(found[0].note, "functions go below types");

        let src = "use a::b;\nstruct A;\nconst X: u8 = 0;\nfn f() {}\n";
        assert_eq!(lines("src/a.rs", src, Rule::Order), [3]);
    }

    #[test]
    fn impls_stand_under_their_type() {
        // separated from the type, and an inherent impl under a trait impl
        let src = "struct A;\nstruct B;\nimpl A {}\nimpl Clone for B {}\nimpl B {}\n";
        assert_eq!(lines("src/a.rs", src, Rule::Order), [3, 4, 5]);
        let src = "struct A;\nimpl Clone for A {}\nimpl A {}\n";
        assert_eq!(lines("src/a.rs", src, Rule::Order), [3]);
        // an external type goes after all local types
        let src = "impl Clone for Foreign {}\nstruct A;\nimpl A {}\n";
        assert_eq!(lines("src/a.rs", src, Rule::Order), [1]);
    }

    #[test]
    fn inline_tests_close_the_file() {
        let src = "#[cfg(test)]\nmod tests {}\nfn f() {}\n";
        assert_eq!(lines("src/a.rs", src, Rule::Order), [2]);
    }

    #[test]
    fn broken_files_are_not_guessed() {
        assert!(check("src/a.rs", "fn (").is_none());
    }
}
