//! Languages and build systems: detection by the files in the project root, the shell scripts for
//! `build` / `test` (profile, features and extra flags are translated per language) and for the
//! backup archive.
//!
//! Every value that comes from the user is quoted, so a flag can never break out of its argument.
//! The scripts are POSIX `sh`; they run on the client machine through the agent's Script event.
//! They are plain text built here, so that they can be tested without a client.

use std::fmt::Write;

// ---------- languages and build scripts ----------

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

// ---------- quoting and arguments ----------

pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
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

// ---------- options ----------

#[derive(Debug, Clone, Default)]
pub struct BuildOpts {
    /// `debug` (default), `release` or the name of a custom profile.
    pub profile: Option<String>,
    pub features: Vec<String>,
    pub all_features: bool,
    pub no_default_features: bool,
    pub package: Option<String>,
    /// Every crate of a Rust workspace (`--workspace`); other languages build everything anyway.
    pub workspace: bool,
    /// With `workspace`: only these crates (the project directory is a part of a bigger workspace).
    pub scope: Vec<String>,
    /// Target triple (Rust, .NET runtime) or `os/arch` (Go).
    pub target: Option<String>,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Profile {
    Debug,
    Release,
    Custom(String),
}

impl BuildOpts {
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

/// A shell script and the remarks about flags that the language cannot honour.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub script: String,
    pub notes: Vec<String>,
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

const PY_FIND: &str = "PY=$(command -v python3 || command -v python) || { echo 'python not found in PATH' >&2; exit 127; }\n";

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

// ---------- build ----------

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

// ---------- test (every language except Rust: see `testplan`) ----------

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

// ---------- running with a bounded output ----------

pub const EXIT_MARK: &str = "###FORGE_EXIT=";
pub const LINES_MARK: &str = "###FORGE_LINES=";
pub const MATCHES_MARK: &str = "###FORGE_MATCHES";
pub const TAIL_MARK: &str = "###FORGE_TAIL";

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

#[derive(Debug, Clone)]
pub struct Logged {
    pub code: i32,
    pub total_lines: usize,
    /// Lines that matched the pattern given to `wrap_logged`.
    pub matches: String,
    pub tail: String,
}

impl Logged {
    pub fn ok(&self) -> bool {
        self.code == 0
    }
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

// ---------- backup archive ----------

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
