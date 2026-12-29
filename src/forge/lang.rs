//! Languages and build systems: detection by the files in the project root, the shell scripts for
//! `build` / `test` (profile, features and extra flags are translated per language) and for the
//! backup archive.
//!
//! Every value that comes from the user is quoted, so a flag can never break out of its argument.
//! The scripts are POSIX `sh`; they run on the client machine through the agent's Script event.
//! They are plain text built here, so that they can be tested without a client.

use crate::utils::shell_quote;
use std::fmt::Write;

const PY_FIND: &str = "PY=$(command -v python3 || command -v python) || { echo 'python not found in PATH' >&2; exit 127; }\n";

pub const EXIT_MARK: &str = "###FORGE_EXIT=";
pub const LINES_MARK: &str = "###FORGE_LINES=";
pub const MATCHES_MARK: &str = "###FORGE_MATCHES";
pub const TAIL_MARK: &str = "###FORGE_TAIL";

const SCRIPT: &str = r#"BASE=$(basename "$PWD")
STAMP=$(date +%Y-%m-%d_%H-%M-%S)
OUT_DIR=@@DEST@@
mkdir -p "$OUT_DIR" || { echo "cannot create $OUT_DIR" >&2; exit 1; }
OUT_DIR=$(cd "$OUT_DIR" && pwd) || exit 1
OUT="$OUT_DIR/@@NAME@@-$STAMP.zip"
LIST=$(mktemp 2>/dev/null || echo "/tmp/forge_list_$$")
cat > "$LIST" <<'@@EOF@@'
@@FILES@@
@@EOF@@
cd .. || exit 1
while IFS= read -r f; do [ -n "$f" ] && printf '%s/%s\n' "$BASE" "$f"; done < "$LIST" > "$LIST.p"
if command -v zip >/dev/null 2>&1; then
  zip -q "$OUT" -@ < "$LIST.p"
  CODE=$?
elif command -v python3 >/dev/null 2>&1; then
  python3 - "$OUT" "$LIST.p" <<'PY'
import sys, os, zipfile
out, lst = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z, open(lst, encoding="utf-8", errors="surrogateescape") as f:
    for line in f:
        p = line.rstrip("\n")
        if p and os.path.isfile(p):
            z.write(p)
PY
  CODE=$?
elif command -v bsdtar >/dev/null 2>&1; then
  bsdtar -a -cf "$OUT" -T "$LIST.p"
  CODE=$?
else
  echo 'no zip tool found (zip, python3 or bsdtar)' >&2
  CODE=127
fi
rm -f "$LIST" "$LIST.p"
if [ "$CODE" -ne 0 ]; then rm -f "$OUT"; echo "FORGE_FAIL=$CODE"; exit 0; fi
echo "FORGE_OUT=$OUT"
echo "FORGE_SIZE=$(wc -c < "$OUT" | tr -d ' ')"
exit 0
"#;

/// Language (build system) of a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Rust,
    Node,
    Go,
    Python,
    Maven,
    Gradle,
    DotNet,
    CMake,
    Make,
    Zig,
    Swift,
}

impl Lang {
    /// Name of the language for reports.
    pub fn label(self) -> &'static str {
        match self {
            Lang::Rust => "Rust (cargo)",
            Lang::Node => "JavaScript/TypeScript (node)",
            Lang::Go => "Go",
            Lang::Python => "Python",
            Lang::Maven => "Java (maven)",
            Lang::Gradle => "Java/Kotlin (gradle)",
            Lang::DotNet => ".NET",
            Lang::CMake => "C/C++ (cmake)",
            Lang::Make => "make",
            Lang::Zig => "Zig",
            Lang::Swift => "Swift",
        }
    }

    /// Reads the language from its name or a common alias.
    pub fn parse(s: &str) -> Option<Lang> {
        Some(match s.trim().to_lowercase().as_str() {
            "rust" | "cargo" | "rs" => Lang::Rust,
            "node" | "nodejs" | "js" | "javascript" | "ts" | "typescript" | "npm" => Lang::Node,
            "go" | "golang" => Lang::Go,
            "python" | "py" => Lang::Python,
            "maven" | "java" | "mvn" => Lang::Maven,
            "gradle" | "kotlin" => Lang::Gradle,
            "dotnet" | ".net" | "csharp" | "c#" | "cs" => Lang::DotNet,
            "cmake" | "c" | "cpp" | "c++" => Lang::CMake,
            "make" | "makefile" => Lang::Make,
            "zig" => Lang::Zig,
            "swift" => Lang::Swift,
            _ => return None,
        })
    }

    pub const NAMES: &'static str =
        "rust, node, go, python, maven, gradle, dotnet, cmake, make, zig, swift";
}

/// Options of a build or test run.
#[derive(Debug, Clone, Default)]
pub struct BuildOpts {
    /// `debug` (default), `release` or the name of a custom profile.
    pub profile: Option<String>,
    /// Features to enable.
    pub features: Vec<String>,
    /// Enable all features.
    pub all_features: bool,
    /// Build without the default features.
    pub no_default_features: bool,
    /// Build only this package.
    pub package: Option<String>,
    /// Every crate of a Rust workspace (`--workspace`); other languages build everything anyway.
    pub workspace: bool,
    /// With `workspace`: only these crates (the project directory is a part of a bigger workspace).
    pub scope: Vec<String>,
    /// Target triple (Rust, .NET runtime) or `os/arch` (Go).
    pub target: Option<String>,
    /// Extra arguments passed to the build tool.
    pub args: Vec<String>,
}

impl BuildOpts {
    /// The build profile chosen by `profile`.
    pub fn profile(&self) -> Profile {
        match self
            .profile
            .as_deref()
            .map(|p| p.trim().to_lowercase())
            .as_deref()
        {
            None | Some("") | Some("debug") | Some("dev") => Profile::Debug,
            Some("release") | Some("prod") | Some("production") => Profile::Release,
            Some(_) => Profile::Custom(self.profile.clone().unwrap_or_default().trim().to_string()),
        }
    }

    fn args_str(&self) -> String {
        self.args.iter().map(|a| format!(" {}", q(a))).collect()
    }
}

/// Build profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Profile {
    Debug,
    Release,
    Custom(String),
}

/// A shell script and the remarks about flags that the language cannot honour.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    /// Shell script that does the work.
    pub script: String,
    /// Flags that were ignored or changed, and why.
    pub notes: Vec<String>,
}

/// The result of a script whose output was written to a log.
#[derive(Debug, Clone)]
pub struct Logged {
    /// Exit code of the script.
    pub code: i32,
    /// Number of lines in the log.
    pub total_lines: usize,
    /// Lines that matched the pattern given to `wrap_logged`.
    pub matches: String,
    /// Last lines of the log.
    pub tail: String,
}

impl Logged {
    /// Did the script succeed?
    pub fn ok(&self) -> bool {
        self.code == 0
    }
}

/// Build systems found among the files of the project root (names only, not paths).
pub fn detect(root_files: &[String]) -> Vec<Lang> {
    let has = |n: &str| root_files.iter().any(|f| f == n);
    let ends = |e: &str| root_files.iter().any(|f| f.ends_with(e));
    let mut out = Vec::new();

    if has("Cargo.toml") {
        out.push(Lang::Rust);
    }
    if has("package.json") {
        out.push(Lang::Node);
    }
    if has("go.mod") {
        out.push(Lang::Go);
    }
    if has("pyproject.toml") || has("setup.py") || has("setup.cfg") || has("requirements.txt") {
        out.push(Lang::Python);
    }
    if has("pom.xml") {
        out.push(Lang::Maven);
    }
    if has("build.gradle") || has("build.gradle.kts") {
        out.push(Lang::Gradle);
    }
    if ends(".sln") || ends(".csproj") || ends(".fsproj") {
        out.push(Lang::DotNet);
    }
    if has("CMakeLists.txt") {
        out.push(Lang::CMake);
    } else if has("Makefile") || has("makefile") || has("GNUmakefile") {
        // a Makefile next to CMakeLists.txt is usually a wrapper around it
        out.push(Lang::Make);
    }
    if has("build.zig") {
        out.push(Lang::Zig);
    }
    if has("Package.swift") {
        out.push(Lang::Swift);
    }
    out
}

/// Quotes only when needed (keeps the logged command readable).
pub fn q(s: &str) -> String {
    let plain = !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c));
    if plain { s.to_string() } else { shell_quote(s) }
}

/// Do the extra cargo arguments already choose the packages (`-p x`, `--workspace`, ...)?
/// Then no default package is added.
pub fn selects_packages(args: &[String]) -> bool {
    args.iter().any(|a| {
        matches!(
            a.as_str(),
            "-p" | "--package" | "--workspace" | "--all" | "--exclude"
        ) || a.starts_with("--package=")
            || a.starts_with("--exclude=")
            || (a.starts_with("-p") && a.len() > 2 && !a.starts_with("--"))
    })
}

fn node_pm(files: &[String]) -> &'static str {
    let has = |n: &str| files.iter().any(|f| f == n);
    if has("pnpm-lock.yaml") {
        "pnpm"
    } else if has("yarn.lock") {
        "yarn"
    } else if has("bun.lockb") || has("bun.lock") {
        "bun"
    } else {
        "npm"
    }
}

fn unsupported(
    plan: &mut Plan,
    o: &BuildOpts,
    lang: Lang,
    features: bool,
    package: bool,
    target: bool,
) {
    if !features && (!o.features.is_empty() || o.all_features || o.no_default_features) {
        plan.notes.push(format!(
            "feature flags are not supported for {} and were ignored",
            lang.label()
        ));
    }
    if !package && o.package.is_some() {
        plan.notes.push(format!(
            "`package` is not supported for {} and was ignored",
            lang.label()
        ));
    }
    if !target && o.target.is_some() {
        plan.notes.push(format!(
            "`target` is not supported for {} and was ignored",
            lang.label()
        ));
    }
}

/// The build script of the language.
pub fn build_plan(lang: Lang, o: &BuildOpts, root_files: &[String]) -> Plan {
    let mut p = Plan::default();
    let profile = o.profile();
    let mut s = String::new();

    match lang {
        Lang::Rust => {
            s.push_str("cargo build");
            match &profile {
                Profile::Release => s.push_str(" --release"),
                Profile::Custom(n) => {
                    let _ = write!(s, " --profile {}", q(n));
                }
                Profile::Debug => {}
            }
            if o.workspace {
                if o.scope.is_empty() {
                    s.push_str(" --workspace");
                } else {
                    for name in &o.scope {
                        let _ = write!(s, " -p {}", q(name));
                    }
                }
                if o.package.is_some() {
                    p.notes
                        .push("`package` was ignored: `workspace` builds every crate".into());
                }
            } else if let Some(pkg) = &o.package {
                let _ = write!(s, " -p {}", q(pkg));
            }
            if o.all_features {
                s.push_str(" --all-features");
            } else if !o.features.is_empty() {
                let _ = write!(s, " --features {}", q(&o.features.join(",")));
            }
            if o.no_default_features {
                s.push_str(" --no-default-features");
            }
            if let Some(t) = &o.target {
                let _ = write!(s, " --target {}", q(t));
            }
            s.push_str(&o.args_str());
        }
        Lang::Node => {
            let pm = node_pm(root_files);
            unsupported(&mut p, o, lang, false, false, false);
            let env = match &profile {
                Profile::Release => "NODE_ENV=production ",
                Profile::Debug => "NODE_ENV=development ",
                Profile::Custom(_) => "",
            };
            let sep = if pm == "npm" && !o.args.is_empty() {
                " --"
            } else {
                ""
            };
            let _ = write!(
                s,
                "grep -q '\"build\"' package.json || {{ echo 'package.json has no \"build\" script' >&2; exit 2; }}\n\
                 [ -d node_modules ] || {pm} install || exit $?\n\
                 {env}{pm} run build{sep}{}",
                o.args_str()
            );
        }
        Lang::Go => {
            unsupported(&mut p, o, lang, true, true, true);
            let mut env = String::new();
            if let Some((os, arch)) = o.target.as_deref().and_then(|t| t.split_once('/')) {
                let _ = write!(env, "GOOS={} GOARCH={} ", q(os), q(arch));
            } else if o.target.is_some() {
                p.notes.push("Go `target` must look like `os/arch` (for example `linux/amd64`); it was ignored".into());
            }
            let _ = write!(s, "{env}go build");
            if profile == Profile::Release {
                s.push_str(" -ldflags='-s -w'");
            }
            if !o.features.is_empty() {
                let _ = write!(s, " -tags {}", q(&o.features.join(",")));
            }
            s.push_str(&o.args_str());
            let _ = write!(
                s,
                " {}",
                o.package
                    .as_deref()
                    .map(q)
                    .unwrap_or_else(|| "./...".into())
            );
        }
        Lang::Python => {
            unsupported(&mut p, o, lang, false, false, false);
            s.push_str(PY_FIND);
            let _ = write!(
                s,
                "if \"$PY\" -c 'import build' >/dev/null 2>&1 && {{ [ -f pyproject.toml ] || [ -f setup.py ]; }}; then\n\
                 \x20 \"$PY\" -m build{}\n\
                 else\n\
                 \x20 echo 'python `build` module or project metadata not found: checking syntax with compileall'\n\
                 \x20 \"$PY\" -m compileall -q -x '(^|/)(\\.venv|venv|node_modules|\\.git)/' .\n\
                 fi",
                o.args_str()
            );
        }
        Lang::Maven => {
            unsupported(&mut p, o, lang, true, true, true);
            s.push_str("MVN=mvn; [ -x ./mvnw ] && MVN=./mvnw\n");
            s.push_str("\"$MVN\" -B package -DskipTests");
            if !o.features.is_empty() {
                let _ = write!(s, " -P {}", q(&o.features.join(",")));
            }
            if let Some(pkg) = &o.package {
                let _ = write!(s, " -pl {}", q(pkg));
            }
            s.push_str(&o.args_str());
        }
        Lang::Gradle => {
            unsupported(&mut p, o, lang, false, true, false);
            s.push_str("GR=gradle; [ -x ./gradlew ] && GR=./gradlew\n");
            s.push_str("\"$GR\" build -x test");
            if let Some(pkg) = &o.package {
                let _ = write!(s, " -p {}", q(pkg));
            }
            s.push_str(&o.args_str());
        }
        Lang::DotNet => {
            unsupported(&mut p, o, lang, false, true, true);
            s.push_str("dotnet build");
            if let Some(pkg) = &o.package {
                let _ = write!(s, " {}", q(pkg));
            }
            match &profile {
                Profile::Release => s.push_str(" -c Release"),
                Profile::Debug => s.push_str(" -c Debug"),
                Profile::Custom(n) => {
                    let _ = write!(s, " -c {}", q(n));
                }
            }
            if let Some(t) = &o.target {
                let _ = write!(s, " -r {}", q(t));
            }
            s.push_str(&o.args_str());
        }
        Lang::CMake => {
            unsupported(&mut p, o, lang, false, false, false);
            let cfg = match &profile {
                Profile::Release => "Release".to_string(),
                Profile::Debug => "Debug".to_string(),
                Profile::Custom(n) => n.clone(),
            };
            let _ = write!(
                s,
                "cmake -S . -B build -DCMAKE_BUILD_TYPE={c} || exit $?\n\
                 cmake --build build --config {c} --parallel{}",
                o.args_str(),
                c = q(&cfg)
            );
        }
        Lang::Make => {
            unsupported(&mut p, o, lang, false, false, false);
            let _ = write!(s, "make{}", o.args_str());
        }
        Lang::Zig => {
            unsupported(&mut p, o, lang, false, false, true);
            s.push_str("zig build");
            if profile == Profile::Release {
                s.push_str(" -Doptimize=ReleaseFast");
            }
            if let Some(t) = &o.target {
                let _ = write!(s, " -Dtarget={}", q(t));
            }
            s.push_str(&o.args_str());
        }
        Lang::Swift => {
            unsupported(&mut p, o, lang, false, false, false);
            s.push_str("swift build");
            match &profile {
                Profile::Release => s.push_str(" -c release"),
                Profile::Debug => {}
                Profile::Custom(n) => {
                    let _ = write!(s, " -c {}", q(n));
                }
            }
            s.push_str(&o.args_str());
        }
    }
    p.script = s;
    p
}

/// The test script of the language; `name` limits it to the matching tests.
pub fn test_plan(lang: Lang, name: Option<&str>, o: &BuildOpts, root_files: &[String]) -> Plan {
    let mut p = Plan::default();
    let profile = o.profile();
    let name = name.map(str::trim).filter(|n| !n.is_empty());
    let mut s = String::new();

    match lang {
        Lang::Rust => {
            // the real planning is in `testplan`; this is the plain fallback
            s.push_str("cargo test");
            if let Some(n) = name {
                let _ = write!(s, " {}", q(n));
            }
            s.push_str(&o.args_str());
        }
        Lang::Node => {
            let pm = node_pm(root_files);
            unsupported(&mut p, o, lang, false, false, false);
            let sep = if pm == "npm" && (name.is_some() || !o.args.is_empty()) {
                " --"
            } else {
                ""
            };
            let n = name.map(|n| format!(" {}", q(n))).unwrap_or_default();
            let _ = write!(
                s,
                "grep -q '\"test\"' package.json || {{ echo 'package.json has no \"test\" script' >&2; exit 2; }}\n\
                 [ -d node_modules ] || {pm} install || exit $?\n\
                 {pm} test{sep}{n}{}",
                o.args_str()
            );
        }
        Lang::Go => {
            unsupported(&mut p, o, lang, true, true, true);
            s.push_str("go test -count=1");
            if !o.features.is_empty() {
                let _ = write!(s, " -tags {}", q(&o.features.join(",")));
            }
            if let Some(n) = name {
                let _ = write!(s, " -run {}", q(n));
            }
            s.push_str(&o.args_str());
            let _ = write!(
                s,
                " {}",
                o.package
                    .as_deref()
                    .map(q)
                    .unwrap_or_else(|| "./...".into())
            );
        }
        Lang::Python => {
            unsupported(&mut p, o, lang, false, false, false);
            s.push_str(PY_FIND);
            let k = name.map(|n| format!(" -k {}", q(n))).unwrap_or_default();
            let un = name
                .map(|n| format!(" {}", q(n)))
                .unwrap_or_else(|| " discover".into());
            let _ = write!(
                s,
                "if \"$PY\" -c 'import pytest' >/dev/null 2>&1; then\n\
                 \x20 \"$PY\" -m pytest{k}{}\n\
                 else\n\
                 \x20 \"$PY\" -m unittest{un}{}\n\
                 fi",
                o.args_str(),
                o.args_str()
            );
        }
        Lang::Maven => {
            unsupported(&mut p, o, lang, true, true, true);
            s.push_str("MVN=mvn; [ -x ./mvnw ] && MVN=./mvnw\n\"$MVN\" -B test");
            if let Some(n) = name {
                let _ = write!(s, " -Dtest={}", q(n));
            }
            if !o.features.is_empty() {
                let _ = write!(s, " -P {}", q(&o.features.join(",")));
            }
            if let Some(pkg) = &o.package {
                let _ = write!(s, " -pl {}", q(pkg));
            }
            s.push_str(&o.args_str());
        }
        Lang::Gradle => {
            unsupported(&mut p, o, lang, false, true, false);
            s.push_str("GR=gradle; [ -x ./gradlew ] && GR=./gradlew\n\"$GR\" test");
            if let Some(n) = name {
                let _ = write!(s, " --tests {}", q(n));
            }
            if let Some(pkg) = &o.package {
                let _ = write!(s, " -p {}", q(pkg));
            }
            s.push_str(&o.args_str());
        }
        Lang::DotNet => {
            unsupported(&mut p, o, lang, false, true, true);
            s.push_str("dotnet test");
            if let Some(pkg) = &o.package {
                let _ = write!(s, " {}", q(pkg));
            }
            if profile == Profile::Release {
                s.push_str(" -c Release");
            }
            if let Some(n) = name {
                let _ = write!(s, " --filter {}", q(&format!("FullyQualifiedName~{n}")));
            }
            s.push_str(&o.args_str());
        }
        Lang::CMake => {
            unsupported(&mut p, o, lang, false, false, false);
            let cfg = match &profile {
                Profile::Release => "Release".to_string(),
                Profile::Debug => "Debug".to_string(),
                Profile::Custom(n) => n.clone(),
            };
            let r = name.map(|n| format!(" -R {}", q(n))).unwrap_or_default();
            let _ = write!(
                s,
                "cmake -S . -B build -DCMAKE_BUILD_TYPE={c} || exit $?\n\
                 cmake --build build --config {c} --parallel || exit $?\n\
                 cd build && ctest -C {c} --output-on-failure{r}{}",
                o.args_str(),
                c = q(&cfg)
            );
        }
        Lang::Make => {
            unsupported(&mut p, o, lang, false, false, false);
            if name.is_some() {
                p.notes
                    .push("`make test` cannot filter by name: the whole suite was run".into());
            }
            let _ = write!(s, "make test{}", o.args_str());
        }
        Lang::Zig => {
            unsupported(&mut p, o, lang, false, false, false);
            if name.is_some() {
                p.notes.push(
                    "`zig build test` cannot filter by name here: the whole suite was run".into(),
                );
            }
            let _ = write!(s, "zig build test{}", o.args_str());
        }
        Lang::Swift => {
            unsupported(&mut p, o, lang, false, false, false);
            s.push_str("swift test");
            if let Some(n) = name {
                let _ = write!(s, " --filter {}", q(n));
            }
            s.push_str(&o.args_str());
        }
    }
    p.script = s;
    p
}

/// Wraps a script so that its whole output goes to a log file and only a bounded part is printed:
/// the exit code, the total number of lines, the lines matching `grep_pattern` (at most 500, an
/// extended regex; they carry the test summary even when it is far from the end) and the last
/// `tail` lines. The wrapper itself always succeeds.
pub fn wrap_logged(script: &str, tail: usize, grep_pattern: Option<&str>) -> String {
    let matches = match grep_pattern {
        Some(p) => format!("grep -E {} \"$LOG\" | head -n 500\n", shell_quote(p)),
        None => String::new(),
    };
    format!(
        "LOG=$(mktemp 2>/dev/null || echo \"/tmp/forge_$$.log\")\n\
         (\n{script}\n) >\"$LOG\" 2>&1\n\
         CODE=$?\n\
         printf '{EXIT_MARK}%s\\n' \"$CODE\"\n\
         printf '{LINES_MARK}%s\\n' \"$(wc -l < \"$LOG\" | tr -d ' ')\"\n\
         echo '{MATCHES_MARK}'\n\
         {matches}\
         echo '{TAIL_MARK}'\n\
         tail -n {tail} \"$LOG\"\n\
         rm -f \"$LOG\"\n\
         exit 0\n"
    )
}

/// Parses the output of a script wrapped with `wrap_logged`.
pub fn parse_logged(stdout: &str) -> Option<Logged> {
    let mut code = None;
    let mut total = 0;
    let mut matches = Vec::new();
    let mut tail = Vec::new();
    let mut section = 0; // 0: header, 1: matches, 2: tail

    for line in stdout.lines() {
        if section < 2 {
            if let Some(c) = line.strip_prefix(EXIT_MARK) {
                code = c.trim().parse::<i32>().ok();
                continue;
            }
            if let Some(n) = line.strip_prefix(LINES_MARK) {
                total = n.trim().parse().unwrap_or(0);
                continue;
            }
            if line == MATCHES_MARK {
                section = 1;
                continue;
            }
        }
        if line == TAIL_MARK && section < 2 {
            section = 2;
            continue;
        }
        match section {
            1 => matches.push(line),
            2 => tail.push(line),
            _ => {}
        }
    }
    Some(Logged {
        code: code?,
        total_lines: total,
        matches: matches.join("\n"),
        tail: tail.join("\n"),
    })
}

// `<project>-<datetime>.zip` (with `zip`, or `python3`, or `bsdtar`), the destination and the
// names. The script is plain text built here, so that it can be tested without a client.

/// `~/x` -> `"$HOME"/'x'`, an absolute path is quoted as it is.
pub fn dest_expr(dest: &str) -> Result<String, String> {
    if dest == "~" {
        Ok("\"$HOME\"".into())
    } else if let Some(rest) = dest.strip_prefix("~/") {
        Ok(format!("\"$HOME\"/{}", shell_quote(rest)))
    } else if dest.starts_with('/') {
        Ok(shell_quote(dest))
    } else {
        Err(format!(
            "`dest` must be an absolute path or start with `~`, got `{dest}`."
        ))
    }
}

/// The name reduced to characters that are safe in a file name.
pub fn safe_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// The size in human readable units.
pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

/// The script for `files` (relative paths, one per line): the archive `<name>-<datetime>.zip`
/// with a top-level directory is created in `dest_sh` (a shell expression from `dest_expr`).
pub fn backup_script(dest_sh: &str, name: &str, files: &[String]) -> String {
    // the here-document delimiter must not be one of the file names
    let mut eof = String::from("FORGE_LIST_END");
    while files.iter().any(|f| f == &eof) {
        eof.push('X');
    }
    SCRIPT
        .replace("@@DEST@@", dest_sh)
        .replace("@@NAME@@", name)
        .replace("@@EOF@@", &eof)
        .replace("@@FILES@@", &files.join("\n"))
}

/// `(archive path, size in bytes)` from the output of the script; `None` if it failed.
pub fn parse_output(stdout: &str) -> Option<(String, Option<u64>)> {
    let path = stdout.lines().find_map(|l| l.strip_prefix("FORGE_OUT="))?;
    let size = stdout
        .lines()
        .find_map(|l| l.strip_prefix("FORGE_SIZE="))
        .and_then(|s| s.trim().parse::<u64>().ok());
    Some((path.to_string(), size))
}

#[cfg(test)]
mod tests {
    /// Tests of the backup script, the destination and the names. The script is run for real in a
    /// temporary directory (when `zip` or `python3` is available on the machine).
    mod backup {
        use crate::forge::lang::{backup_script, dest_expr, human_size, parse_output, safe_name};
        use std::{fs, path::PathBuf, process::Command};

        fn has(tool: &str) -> bool {
            Command::new("sh")
                .arg("-c")
                .arg(format!("command -v {tool}"))
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        }

        fn temp_dir(tag: &str) -> PathBuf {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir()
                .join(format!("forge_backup_{tag}_{}_{nanos}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            dir
        }

        #[test]
        fn destinations() {
            assert_eq!(dest_expr("~").unwrap(), "\"$HOME\"");
            assert_eq!(dest_expr("~/Backups").unwrap(), "\"$HOME\"/'Backups'");
            assert_eq!(dest_expr("~/my backups").unwrap(), "\"$HOME\"/'my backups'");
            assert_eq!(dest_expr("/var/backups").unwrap(), "'/var/backups'");
            assert_eq!(dest_expr("/it's here").unwrap(), r"'/it'\''s here'");
            assert!(dest_expr("relative/dir").unwrap_err().contains("absolute"));
            assert!(dest_expr("").is_err());
        }

        #[test]
        fn names_and_sizes() {
            assert_eq!(safe_name("osy-forge_1.0"), "osy-forge_1.0");
            assert_eq!(safe_name("my project/x"), "my_project_x");
            assert_eq!(human_size(12), "12 B");
            assert_eq!(human_size(2048), "2.0 KB");
            assert_eq!(human_size(5 * 1024 * 1024), "5.0 MB");
        }

        #[test]
        fn output_parsing() {
            assert_eq!(
                parse_output("noise\nFORGE_OUT=/b/p-2026.zip\nFORGE_SIZE=1234\n"),
                Some(("/b/p-2026.zip".to_string(), Some(1234)))
            );
            assert_eq!(
                parse_output("FORGE_OUT=/b/x.zip\n"),
                Some(("/b/x.zip".to_string(), None))
            );
            assert_eq!(parse_output("FORGE_FAIL=127\n"), None);
        }

        #[test]
        fn the_script_is_valid_shell() {
            let files = vec![
                "a.rs".to_string(),
                "dir with space/b.rs".to_string(),
                "it's.txt".to_string(),
            ];
            let s = backup_script("\"$HOME\"/'Backups'", "proj", &files);
            let out = Command::new("sh")
                .arg("-n")
                .arg("-c")
                .arg(&s)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }

        #[test]
        fn a_file_named_like_the_delimiter_does_not_break_the_list() {
            let files = vec!["FORGE_LIST_END".to_string(), "x.rs".to_string()];
            let s = backup_script("'/tmp'", "p", &files);
            assert!(
                s.contains("<<'FORGE_LIST_ENDX'"),
                "the delimiter must be extended"
            );
            let out = Command::new("sh")
                .arg("-n")
                .arg("-c")
                .arg(&s)
                .output()
                .unwrap();
            assert!(out.status.success());
        }

        #[test]
        fn creates_the_archive_with_a_top_level_directory() {
            if !(has("zip") || has("python3")) {
                eprintln!("skipped: neither zip nor python3 is installed");
                return;
            }
            let root = temp_dir("src").join("my-project");
            fs::create_dir_all(root.join("src")).unwrap();
            fs::create_dir_all(root.join("with space")).unwrap();
            fs::write(root.join("Cargo.toml"), "[package]\n").unwrap();
            fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
            fs::write(root.join("with space/it's here.txt"), "x\n").unwrap();
            let dest = temp_dir("dest");

            let files = vec![
                "Cargo.toml".to_string(),
                "src/main.rs".to_string(),
                "with space/it's here.txt".to_string(),
            ];
            let dest_sh = dest_expr(dest.to_str().unwrap()).unwrap();
            let s = backup_script(&dest_sh, "my-project", &files);

            let out = Command::new("sh")
                .arg("-c")
                .arg(format!("cd '{}' && {{\n{s}\n}}", root.display()))
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&out.stdout);
            let (path, size) = parse_output(&stdout).unwrap_or_else(|| {
                panic!(
                    "no archive: {stdout} {}",
                    String::from_utf8_lossy(&out.stderr)
                )
            });

            // `<project>-<datetime>.zip` in the destination
            let name = PathBuf::from(&path)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned();
            assert!(
                name.starts_with("my-project-") && name.ends_with(".zip"),
                "{name}"
            );
            let stamp = &name["my-project-".len()..name.len() - ".zip".len()];
            assert_eq!(stamp.len(), "2026-12-14_07-42-10".len(), "{stamp}");
            assert!(size.unwrap() > 0);

            if has("python3") {
                let listing = Command::new("python3")
            .arg("-c")
            .arg("import sys, zipfile; print('\\n'.join(sorted(zipfile.ZipFile(sys.argv[1]).namelist())))")
            .arg(&path)
            .output()
            .unwrap();
                let names = String::from_utf8_lossy(&listing.stdout).into_owned();
                assert_eq!(
                    names.lines().collect::<Vec<_>>(),
                    [
                        "my-project/Cargo.toml",
                        "my-project/src/main.rs",
                        "my-project/with space/it's here.txt"
                    ],
                    "{names}"
                );
            }
            let _ = fs::remove_dir_all(root.parent().unwrap());
            let _ = fs::remove_dir_all(dest);
        }
    }

    /// Tests of language detection, build / test scripts and the bounded-output wrapper.
    /// The generated scripts are also syntax-checked with `sh -n` (never executed).
    mod scripts {
        use crate::forge::lang::*;
        use std::process::Command;

        fn files(names: &[&str]) -> Vec<String> {
            names.iter().map(|s| s.to_string()).collect()
        }

        fn sh_ok(script: &str) {
            let out = Command::new("sh")
                .arg("-n")
                .arg("-c")
                .arg(script)
                .output()
                .expect("sh");
            assert!(
                out.status.success(),
                "syntax error in:\n{script}\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }

        fn all_langs() -> [Lang; 11] {
            [
                Lang::Rust,
                Lang::Node,
                Lang::Go,
                Lang::Python,
                Lang::Maven,
                Lang::Gradle,
                Lang::DotNet,
                Lang::CMake,
                Lang::Make,
                Lang::Zig,
                Lang::Swift,
            ]
        }

        #[test]
        fn detection() {
            assert_eq!(
                detect(&files(&["Cargo.toml", "package.json"])),
                [Lang::Rust, Lang::Node]
            );
            assert_eq!(
                detect(&files(&["go.mod", "Makefile"])),
                [Lang::Go, Lang::Make]
            );
            // a Makefile next to CMakeLists.txt is just a wrapper
            assert_eq!(
                detect(&files(&["CMakeLists.txt", "Makefile"])),
                [Lang::CMake]
            );
            assert_eq!(detect(&files(&["App.sln"])), [Lang::DotNet]);
            assert_eq!(detect(&files(&["pyproject.toml"])), [Lang::Python]);
            assert!(detect(&files(&["README.md"])).is_empty());
        }

        #[test]
        fn language_names() {
            assert_eq!(Lang::parse("TypeScript"), Some(Lang::Node));
            assert_eq!(Lang::parse("c++"), Some(Lang::CMake));
            assert_eq!(Lang::parse("cobol"), None);
        }

        #[test]
        fn quoting() {
            assert_eq!(q("plain-1.0/x"), "plain-1.0/x");
            assert_eq!(q("it's"), r"'it'\''s'");
            assert_eq!(q(""), "''");
        }

        #[test]
        fn explicit_package_selection_in_args() {
            let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
            assert!(selects_packages(&a(&["--workspace"])));
            assert!(selects_packages(&a(&["--locked", "-p", "core"])));
            assert!(selects_packages(&a(&["-pcore"])));
            assert!(selects_packages(&a(&["--package=core"])));
            assert!(selects_packages(&a(&["--exclude", "x"])));
            assert!(!selects_packages(&a(&[
                "--locked",
                "-j4",
                "--features",
                "x"
            ])));
            assert!(!selects_packages(&[]));
        }

        #[test]
        fn rust_build_flags() {
            let o = BuildOpts {
                profile: Some("release".into()),
                features: vec!["a".into(), "b".into()],
                no_default_features: true,
                package: Some("core".into()),
                target: Some("x86_64-unknown-linux-musl".into()),
                args: vec!["--".into(), "-v".into()],
                ..Default::default()
            };
            let p = build_plan(Lang::Rust, &o, &[]);
            assert_eq!(
                p.script,
                "cargo build --release -p core --features a,b --no-default-features --target x86_64-unknown-linux-musl -- -v"
            );

            let all = BuildOpts {
                all_features: true,
                features: vec!["ignored".into()],
                ..Default::default()
            };
            assert_eq!(
                build_plan(Lang::Rust, &all, &[]).script,
                "cargo build --all-features"
            );

            let custom = BuildOpts {
                profile: Some("fast-dev".into()),
                ..Default::default()
            };
            assert_eq!(
                build_plan(Lang::Rust, &custom, &[]).script,
                "cargo build --profile fast-dev"
            );
            assert_eq!(
                build_plan(Lang::Rust, &BuildOpts::default(), &[]).script,
                "cargo build"
            );
        }

        #[test]
        fn user_values_cannot_break_out_of_the_command() {
            let o = BuildOpts {
                features: vec!["x; rm -rf /".into()],
                package: Some("$(reboot)".into()),
                args: vec!["a b".into(), "`id`".into()],
                ..Default::default()
            };
            let s = build_plan(Lang::Rust, &o, &[]).script;
            assert!(s.contains("--features 'x; rm -rf /'"), "{s}");
            assert!(s.contains("-p '$(reboot)'"));
            assert!(s.contains("'a b' '`id`'"));
            sh_ok(&s);
        }

        #[test]
        fn other_languages() {
            let release = BuildOpts {
                profile: Some("release".into()),
                ..Default::default()
            };

            let node = build_plan(
                Lang::Node,
                &release,
                &files(&["package.json", "pnpm-lock.yaml"]),
            );
            assert!(node.script.contains("NODE_ENV=production pnpm run build"));
            let npm = build_plan(
                Lang::Node,
                &BuildOpts {
                    args: vec!["--watch=false".into()],
                    ..Default::default()
                },
                &[],
            );
            assert!(
                npm.script
                    .contains("NODE_ENV=development npm run build -- --watch=false")
            );

            let go = BuildOpts {
                profile: Some("release".into()),
                features: vec!["pg".into()],
                target: Some("linux/amd64".into()),
                ..Default::default()
            };
            assert_eq!(
                build_plan(Lang::Go, &go, &[]).script,
                "GOOS=linux GOARCH=amd64 go build -ldflags='-s -w' -tags pg ./..."
            );

            assert!(
                build_plan(Lang::DotNet, &release, &[])
                    .script
                    .contains("dotnet build -c Release")
            );
            assert!(
                build_plan(Lang::CMake, &release, &[])
                    .script
                    .contains("-DCMAKE_BUILD_TYPE=Release")
            );
            assert!(
                build_plan(Lang::Zig, &release, &[])
                    .script
                    .contains("-Doptimize=ReleaseFast")
            );
            assert!(
                build_plan(Lang::Swift, &release, &[])
                    .script
                    .contains("swift build -c release")
            );
            assert!(
                build_plan(Lang::Maven, &BuildOpts::default(), &[])
                    .script
                    .contains("package -DskipTests")
            );
            assert!(
                build_plan(Lang::Gradle, &BuildOpts::default(), &[])
                    .script
                    .contains("build -x test")
            );
        }

        #[test]
        fn unsupported_flags_are_reported() {
            let o = BuildOpts {
                features: vec!["x".into()],
                target: Some("t".into()),
                ..Default::default()
            };
            let p = build_plan(Lang::Make, &o, &[]);
            assert_eq!(p.script, "make");
            assert_eq!(p.notes.len(), 2, "{:?}", p.notes);
            // Go wants `os/arch`
            let go = BuildOpts {
                target: Some("wasm".into()),
                ..Default::default()
            };
            assert!(!build_plan(Lang::Go, &go, &[]).notes.is_empty());
        }

        #[test]
        fn test_scripts() {
            let none = BuildOpts::default();
            assert!(
                test_plan(Lang::Go, Some("TestX"), &none, &[])
                    .script
                    .contains("go test -count=1 -run TestX ./...")
            );
            assert!(
                test_plan(Lang::Node, Some("login"), &none, &[])
                    .script
                    .contains("npm test -- login")
            );
            assert!(
                test_plan(Lang::Node, None, &none, &files(&["yarn.lock"]))
                    .script
                    .contains("yarn test")
            );
            assert!(
                test_plan(Lang::Maven, Some("FooTest"), &none, &[])
                    .script
                    .contains("-Dtest=FooTest")
            );
            assert!(
                test_plan(Lang::Gradle, Some("Foo*"), &none, &[])
                    .script
                    .contains("--tests 'Foo*'")
            );
            assert!(
                test_plan(Lang::DotNet, Some("Login"), &none, &[])
                    .script
                    .contains("--filter 'FullyQualifiedName~Login'")
            );
            assert!(
                test_plan(Lang::Swift, Some("A"), &none, &[])
                    .script
                    .contains("swift test --filter A")
            );
            assert!(
                test_plan(Lang::CMake, Some("unit"), &none, &[])
                    .script
                    .contains("ctest -C Debug --output-on-failure -R unit")
            );
            assert!(
                !test_plan(Lang::Make, Some("x"), &none, &[])
                    .notes
                    .is_empty()
            );
            assert!(
                test_plan(Lang::Python, Some("auth"), &none, &[])
                    .script
                    .contains("-m pytest -k auth")
            );
        }

        #[test]
        fn every_generated_script_is_valid_shell() {
            let rich = BuildOpts {
                profile: Some("release".into()),
                features: vec!["a".into(), "b".into()],
                package: Some("pkg name".into()),
                target: Some("linux/amd64".into()),
                args: vec!["--flag".into(), "va lue".into()],
                ..Default::default()
            };
            for opts in [BuildOpts::default(), rich] {
                for lang in all_langs() {
                    sh_ok(&build_plan(lang, &opts, &[]).script);
                    sh_ok(&test_plan(lang, Some("some name"), &opts, &[]).script);
                    sh_ok(&test_plan(lang, None, &opts, &[]).script);
                    sh_ok(&wrap_logged(
                        &build_plan(lang, &opts, &[]).script,
                        100,
                        Some("^error|a'b"),
                    ));
                }
            }
        }

        #[test]
        fn logged_wrapper_reports_exit_code_and_tail() {
            let script =
                "i=1; while [ $i -le 50 ]; do echo line$i; i=$((i+1)); done; echo oops >&2; exit 3";
            let out = Command::new("sh")
                .arg("-c")
                .arg(wrap_logged(script, 5, Some("^line(7|8)$")))
                .output()
                .unwrap();
            assert!(out.status.success(), "the wrapper itself always succeeds");

            let parsed = parse_logged(&String::from_utf8_lossy(&out.stdout)).expect("markers");
            assert_eq!(parsed.code, 3);
            assert!(!parsed.ok());
            assert_eq!(parsed.total_lines, 51);
            assert_eq!(parsed.tail.lines().count(), 5);
            assert!(parsed.tail.contains("line50"));
            assert!(parsed.tail.contains("oops"), "stderr is part of the log");
            assert!(!parsed.tail.contains("line10"));
            // lines far from the end are still found by the pattern
            assert_eq!(parsed.matches, "line7\nline8");

            let ok = Command::new("sh")
                .arg("-c")
                .arg(wrap_logged("echo hi", 5, None))
                .output()
                .unwrap();
            let parsed = parse_logged(&String::from_utf8_lossy(&ok.stdout)).unwrap();
            assert!(parsed.ok());
            assert_eq!(parsed.tail, "hi");
            assert!(parsed.matches.is_empty());
            assert!(parse_logged("garbage").is_none());
        }

        #[test]
        fn rust_workspace_build() {
            let o = BuildOpts {
                profile: Some("release".into()),
                workspace: true,
                ..Default::default()
            };
            let p = build_plan(Lang::Rust, &o, &[]);
            assert_eq!(p.script, "cargo build --release --workspace");
            assert!(p.notes.is_empty());

            // `workspace` wins over `package`, and says so
            let both = BuildOpts {
                workspace: true,
                package: Some("core".into()),
                ..Default::default()
            };
            let p = build_plan(Lang::Rust, &both, &[]);
            assert_eq!(p.script, "cargo build --workspace");
            assert_eq!(p.notes.len(), 1);

            // other languages build everything anyway: no flag, no complaint
            let node = build_plan(Lang::Node, &o, &[]);
            assert!(!node.script.contains("--workspace"));
            assert!(node.notes.is_empty());
        }

        #[test]
        fn rust_workspace_build_of_a_part() {
            let o = BuildOpts {
                profile: Some("release".into()),
                workspace: true,
                scope: vec!["core".into(), "util".into()],
                ..Default::default()
            };
            assert_eq!(
                build_plan(Lang::Rust, &o, &[]).script,
                "cargo build --release -p core -p util"
            );
        }
    }
}
