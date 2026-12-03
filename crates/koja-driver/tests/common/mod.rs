//! Helpers shared by `lang_suite.rs` and `lang_fixtures.rs`, which
//! both run the `koja` binary against fixtures under `tests/lang`.

// Each test binary uses a subset of these helpers.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The two execution backends every parity-eligible fixture runs under.
/// Both must produce the fixture's golden stdout, which (transitively)
/// pins interpreter <-> LLVM output parity.
pub const BACKENDS: [&str; 2] = ["llvm", "interpreter"];

/// Fixtures (by file stem) that run under LLVM only. Add a stem here
/// only for a genuinely backend-specific fixture.
///
/// - The stack overflow fixtures need fixed process stacks and the
///   fault handler. The interpreter recurses on the host Rust stack
///   instead.
/// - `append_linear` and `concat_linear` pin the consume-fusion fast
///   path's complexity class against the 45s timeout. The interpreter
///   is linear on these loops too, but its constant at 200k steps
///   runs about 30s in a debug build, too close to the timeout.
/// - `tree_insert_linear` pins the rc-shared recursive-box complexity
///   class the same way. Eval shares enum payloads and matches the
///   complexity class, but the interpreter constant at 100k inserts
///   blows the timeout, and a smaller n would not pin the native
///   regression.
pub const LLVM_ONLY: &[&str] = &[
    "append_linear",
    "concat_linear",
    "stack_overflow",
    "stack_overflow_big_frame",
    "tree_insert_linear",
];

pub const TEST_TIMEOUT: Duration = Duration::from_secs(45);

/// The backends a single-file fixture runs under: both, unless it is an
/// [`LLVM_ONLY`] fixture.
pub fn backends_for(file: &Path) -> &'static [&'static str] {
    if eval_eligible(file) {
        &BACKENDS
    } else {
        &BACKENDS[..1]
    }
}

pub fn collect_test_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir).expect("failed to read test dir") {
        let entry = entry.unwrap();
        let path = entry.path();
        if path.is_file() && path.extension().is_some_and(|e| e == "koja" || e == "kojs") {
            files.push(path);
        }
    }
    files.sort();
    files
}

pub fn diff_lines(actual: &str, expected: &str) -> String {
    let actual_lines: Vec<&str> = actual.lines().collect();
    let expected_lines: Vec<&str> = expected.lines().collect();
    let mut diff = String::new();
    let max = actual_lines.len().max(expected_lines.len());
    for i in 0..max {
        let a = actual_lines.get(i).unwrap_or(&"<missing>");
        let e = expected_lines.get(i).unwrap_or(&"<missing>");
        if a != e {
            diff.push_str(&format!(
                "  line {}: expected {:?}, got {:?}\n",
                i + 1,
                e,
                a
            ));
        }
    }
    diff
}

/// Whether `file` runs under the interpreter in addition to LLVM.
pub fn eval_eligible(file: &Path) -> bool {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    !LLVM_ONLY.contains(&stem.as_ref())
}

pub fn koja_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_koja"))
}

pub fn lang_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/lang")
        .canonicalize()
        .expect("tests/lang directory not found")
}

pub fn library_path() -> Option<String> {
    if let Ok(val) = std::env::var("LIBRARY_PATH") {
        return Some(val);
    }
    if cfg!(target_os = "macos") {
        for candidate in ["/opt/homebrew/lib", "/usr/local/lib"] {
            if Path::new(candidate).is_dir() {
                return Some(candidate.to_string());
            }
        }
    }
    None
}

pub fn run_koja_backend(file: &Path, backend: &str) -> (String, String, i32) {
    let backend_flag = format!("--backend={backend}");
    run_with_timeout(|cmd| {
        cmd.arg("run").arg(&backend_flag).arg(file);
    })
}

pub fn run_with_timeout(configure: impl FnOnce(&mut Command)) -> (String, String, i32) {
    let mut cmd = Command::new(koja_bin());
    configure(&mut cmd);
    if let Some(lib_path) = library_path() {
        cmd.env("LIBRARY_PATH", &lib_path);
    }
    spawn_and_wait(cmd, None)
}

/// Spawn `cmd`, feed `stdin` when given, and wait up to `TEST_TIMEOUT`.
/// A timeout or wait error kills the child and yields code `-1` with
/// the reason in the stderr slot, so callers only assert on the code.
pub fn spawn_and_wait(mut cmd: Command, stdin: Option<&[u8]>) -> (String, String, i32) {
    use std::io::Write;

    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    if stdin.is_some() {
        cmd.stdin(Stdio::piped());
    }

    let mut child = cmd.spawn().expect("failed to execute koja");
    if let Some(bytes) = stdin {
        child
            .stdin
            .take()
            .expect("child stdin already taken")
            .write_all(bytes)
            .expect("failed to pre-fill stdin");
    }

    let deadline = Instant::now() + TEST_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return (
                    String::new(),
                    format!("test timed out (killed after {}s)", TEST_TIMEOUT.as_secs()),
                    -1,
                );
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return (String::new(), format!("wait error: {e}"), -1),
        }
    }

    let output = child.wait_with_output().expect("failed to collect output");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    let code = output.status.code().unwrap_or(-1);
    (stdout, stderr, code)
}
