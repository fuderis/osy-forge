//! Housekeeping checks that need no extra tools:
//!   * unused dependencies — a dependency whose crate name never appears as a path root in the
//!     package's sources (`use x::..`, `x::f()`, `x::m!`, `#[x::attr]`, `extern crate x`);
//!   * unused source files — `.rs` files that no `mod` declaration of any target reaches.
//!
//! Both are heuristics (see the note rendered into `analysis.md`).

use super::model::*;
use crate::prelude::*;

/// Name under which the dependency is imported in the code.
fn import_name(d: &DepInfo) -> String {
    d.rename.as_deref().unwrap_or(&d.name).replace('-', "_")
}

/// Unused dependencies of the selected packages (all their targets must have been walked).
pub fn dependencies(
    ws: &Workspace,
    selected: &HashSet<String>,
    refs: &HashMap<String, PackageRefs>,
) -> Vec<DepFinding> {
    let mut out = Vec::new();

    for pkg in ws.packages.iter().filter(|p| selected.contains(&p.name)) {
        let Some(r) = refs.get(&pkg.name) else {
            continue;
        };

        for d in &pkg.dependencies {
            let name = import_name(d);
            let (in_runtime, in_tests, in_build) = (
                r.runtime.contains(&name),
                r.tests.contains(&name),
                r.build.contains(&name),
            );

            let reason = match d.kind.as_str() {
                "dev" => {
                    // inline `#[cfg(test)]` modules live in runtime files
                    if in_runtime || in_tests {
                        continue;
                    }
                    "never referenced in the sources — remove from [dev-dependencies]"
                }
                "build" => {
                    if in_build {
                        continue;
                    }
                    "never referenced in build.rs — remove from [build-dependencies]"
                }
                _ => {
                    if in_runtime {
                        continue;
                    }
                    if in_tests {
                        "only used by tests/examples/benches — consider moving to [dev-dependencies]"
                    } else if in_build {
                        "only used by build.rs — consider moving to [build-dependencies]"
                    } else {
                        "never referenced in the sources — remove from [dependencies]"
                    }
                }
            };

            out.push(DepFinding {
                package: pkg.name.clone(),
                name: d.name.clone(),
                kind: d.kind.clone(),
                reason: reason.to_string(),
            });
        }
    }
    out
}

/// `.rs` files not declared by any `mod` (names starting with `_` were already excluded).
pub fn files(crates: &[CrateSyntax]) -> Vec<String> {
    crates
        .iter()
        .filter(|c| c.kind == "unreached")
        .flat_map(|c| c.files.iter().map(|f| f.path.clone()))
        .collect()
}
