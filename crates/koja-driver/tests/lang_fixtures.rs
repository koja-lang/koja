//! Golden fixtures under `tests/lang`, one test per fixture file and
//! backend. A test name has the form `types::enum_basics::llvm`.

use std::fs;
use std::path::{Path, PathBuf};

use libtest_mimic::{Arguments, Failed, Trial};

mod common;

use common::{BACKENDS, backends_for, collect_test_files, diff_lines, lang_dir, run_koja_backend};

/// Directories of fixtures that must run and print their `.stdout` golden.
const PASS_DIRS: [&str; 11] = [
    "basics",
    "collections",
    "error_handling",
    "functions",
    "generics",
    "io",
    // The memory fixtures pin process payload lifecycles (spawn config
    // and state, delivered and undelivered messages, stale replies,
    // signal-only teardown) and the match-subject release. They assert
    // on `koja_rt_live_blocks` deltas.
    "memory",
    "protocols",
    "tuples",
    "types",
    "value_semantics",
];

fn main() {
    let args = Arguments::from_args();
    let mut trials: Vec<Trial> = PASS_DIRS.into_iter().flat_map(pass_trials).collect();
    trials.extend(compile_fail_trials());
    trials.extend(runtime_fail_trials());
    libtest_mimic::run(&args, trials).exit();
}

/// The compiler must reject `file` with the `.stdout` pattern in its stderr.
fn check_compile_fail(file: &Path, test_name: &str, backend: &str) -> Result<(), String> {
    let expected = read_golden(file, "stdout", test_name)?;
    let (_stdout, stderr, code) = run_koja_backend(file, backend);
    if code == 0 {
        return Err(format!(
            "{test_name}: expected compilation failure but succeeded"
        ));
    }
    check_stderr_pattern(test_name, &stderr, &expected)
}

/// `file` must exit with code 0 and print its `.stdout` golden. Both
/// backends match the same golden, which pins interpreter and LLVM parity.
fn check_pass(file: &Path, test_name: &str, backend: &str) -> Result<(), String> {
    let expected = read_golden(file, "stdout", test_name)?;
    let (stdout, stderr, code) = run_koja_backend(file, backend);
    if code != 0 {
        return Err(format!(
            "{test_name} ({backend}): exited with code {code}\nstderr:\n{stderr}"
        ));
    }
    if stdout != expected {
        let diff = diff_lines(&stdout, &expected);
        return Err(format!("{test_name} ({backend}): output mismatch\n{diff}"));
    }
    Ok(())
}

/// `file` must fail at run time with the `.stderr` pattern in its stderr.
fn check_runtime_fail(file: &Path, test_name: &str, backend: &str) -> Result<(), String> {
    let expected = read_golden(file, "stderr", test_name)?;
    let (_stdout, stderr, code) = run_koja_backend(file, backend);
    if code == 0 {
        return Err(format!(
            "{test_name} ({backend}): expected runtime failure but exited with 0"
        ));
    }
    check_stderr_pattern(&format!("{test_name} ({backend})"), &stderr, &expected)
}

fn check_stderr_pattern(subject: &str, stderr: &str, expected: &str) -> Result<(), String> {
    let pattern = expected.trim();
    if stderr.contains(pattern) {
        return Ok(());
    }
    Err(format!(
        "{subject}: stderr does not contain expected pattern\n\
         expected pattern: {pattern:?}\n\
         actual stderr:\n{stderr}"
    ))
}

/// Compile failures run under LLVM only. Typecheck or lowering raises the
/// failure before a backend runs, so the interpreter would assert the same stderr.
fn compile_fail_trials() -> Vec<Trial> {
    optional_files("compile_fail")
        .iter()
        .flat_map(|file| trials_for("compile_fail", file, &BACKENDS[..1], check_compile_fail))
        .collect()
}

/// The fixture files in the `label` directory, or none when it does not exist.
fn optional_files(label: &str) -> Vec<PathBuf> {
    let dir = lang_dir().join(label);
    if dir.exists() {
        collect_test_files(&dir)
    } else {
        Vec::new()
    }
}

fn pass_trials(label: &'static str) -> Vec<Trial> {
    let dir = lang_dir().join(label);
    let files = collect_test_files(&dir);
    assert!(
        !files.is_empty(),
        "no .koja/.kojs test files found in {label} ({})",
        dir.display()
    );
    files
        .iter()
        .flat_map(|file| trials_for(label, file, backends_for(file), check_pass))
        .collect()
}

fn read_golden(file: &Path, extension: &str, test_name: &str) -> Result<String, String> {
    let path = file.with_extension(extension);
    if !path.exists() {
        return Err(format!("{test_name}: missing .{extension} file"));
    }
    Ok(fs::read_to_string(&path).unwrap())
}

/// Runtime faults run under both backends, because both print the same
/// `** (panic) <message>` text. `lang_panic_backtrace_frames` in
/// `lang_suite.rs` asserts the backtrace frames under LLVM only.
fn runtime_fail_trials() -> Vec<Trial> {
    optional_files("runtime_fail")
        .iter()
        .flat_map(|file| trials_for("runtime_fail", file, backends_for(file), check_runtime_fail))
        .collect()
}

/// One trial for `file` under each backend in `backends`, each of which runs `check`.
fn trials_for(
    label: &str,
    file: &Path,
    backends: &'static [&'static str],
    check: fn(&Path, &str, &str) -> Result<(), String>,
) -> Vec<Trial> {
    let stem = file.file_stem().unwrap().to_string_lossy().into_owned();
    backends
        .iter()
        .map(|&backend| {
            let file = file.to_path_buf();
            let test_name = format!("{label}/{stem}");
            Trial::test(format!("{label}::{stem}::{backend}"), move || {
                check(&file, &test_name, backend).map_err(Failed::from)
            })
        })
        .collect()
}
