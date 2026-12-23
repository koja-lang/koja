//! Shared test scaffolding for the ir-llvm integration test
//! suite. Each `tests/*.rs` file is its own Cargo test binary, so
//! anything pulled in here lives behind a `mod common;` in the test
//! file. The directory form (`tests/common/mod.rs`) keeps Cargo from
//! picking this up as a test target itself.
//!
//! Every llvm test shape drives `parse -> check -> lower -> emit_*` and
//! asserts substrings of the produced IR text, so we expose:
//!
//! - [`PACKAGE`] / [`APP_NAME`]: defaults every test source registers
//!   under (`"TestApp"` / `"emit_test"`).
//! - [`typecheck`] / [`typecheck_in`]: `parse_program -> check_program`
//!   shorthands, parameterized by `ParseMode` (and optionally package
//!   name for tests that target `Global` directly, e.g.
//!   `intrinsics.rs`).
//! - [`lower_program_source`] / [`lower_script_source`] /
//!   [`lower_script_source_in`]: happy-path lowering shorthands.
//!   Program-shaped fixtures get the synthetic [`TEST_ENTRY_NAME`]
//!   Process state appended so `lower_program` always has a valid
//!   Process entry. Fixture functions (`def main` and friends) emit
//!   as plain package helpers alongside it.
//! - [`assert_contains`]: substring assertion whose panic message
//!   names the needle and the module's line count on miss, never the
//!   module text.
//! - [`assert_not_contains`]: the negative twin. On a hit the panic
//!   message shows the first matching line, never the module text.
//! - [`assert_main_shape`]: pin the script-mode wrapper invariants,
//!   `define i64 @main()`, `ret i64 0`, and the `@__koja_app_name`
//!   global.
//! - [`assert_program_shape`]: pin the program-mode (Process entry)
//!   trampoline invariants: `define i32 @main()`, the exit-code
//!   global, and the scheduler boot calls.

// Each `tests/*.rs` file is its own Cargo test binary that only
// pulls a subset of the helpers below, so `dead_code` would fire on
// every helper for every test that doesn't happen to use it. Silence
// it once at the module level rather than peppering individual fns.
#![allow(dead_code)]

use std::path::PathBuf;

use koja_ast::identifier::Identifier;
use koja_ir::{IRProgram, IRScript, lower_program, lower_script};
use koja_parser::{ParseMode, SourceFile, parse_program};
use koja_typecheck::{CheckedProgram, check_program};

pub const PACKAGE: &str = "TestApp";
pub const APP_NAME: &str = "emit_test";

/// Name of the synthetic Process state appended to program fixtures.
pub const TEST_ENTRY_NAME: &str = "TestEntry";

/// Minimal `Process` impl appended to every program-shaped fixture
/// so `lower_program` has a valid entry. The state is never spawned
/// or executed by these tests. It only satisfies the entry staging.
const TEST_ENTRY_SNIPPET: &str = "
struct TestEntry
end

impl Process<(), (), ()> for TestEntry
  def start(config: ()) -> Result<Self, Process.StopReason>
    Result.Ok(TestEntry{})
  end

  def handle(self, msg: (), from: Option<ReplyTo<()>>) -> Process.Step<Self>
    Process.Step.Continue(self)
  end
end
";

pub fn typecheck(source: &str, mode: ParseMode) -> CheckedProgram {
    typecheck_in(PACKAGE, source, mode)
}

pub fn typecheck_in(package: &str, source: &str, mode: ParseMode) -> CheckedProgram {
    typecheck_sources(koja_stdlib::autoimport_sources(), package, source, mode)
}

fn typecheck_sources(
    mut sources: Vec<SourceFile>,
    package: &str,
    source: &str,
    mode: ParseMode,
) -> CheckedProgram {
    sources.push(SourceFile {
        package: package.to_string(),
        path: PathBuf::from("test.koja"),
        source: source.to_string(),
    });
    let parsed = parse_program(sources, mode);
    check_program(parsed).unwrap_or_else(|f| panic!("typecheck failed:\n{f}"))
}

pub fn lower_program_source(source: &str) -> IRProgram {
    let with_entry = format!("{source}\n{TEST_ENTRY_SNIPPET}");
    let checked = typecheck(&with_entry, ParseMode::File);
    let entry = Identifier::single(PACKAGE, TEST_ENTRY_NAME);
    lower_program(&checked, &entry).expect("lowering should succeed")
}

pub fn lower_script_source(source: &str) -> IRScript {
    lower_script_source_in(PACKAGE, source)
}

pub fn lower_script_source_in(package: &str, source: &str) -> IRScript {
    let checked = typecheck_in(package, source, ParseMode::Script);
    lower_script(&checked).expect("script lowering should succeed")
}

/// [`lower_script_source`] variant that additionally bundles the
/// qualified stdlib packages (`Net`, …), for tests that pin the
/// emission of qualified-package intrinsics against the real
/// declarations instead of a hand-written fixture.
pub fn lower_script_source_qualified(source: &str) -> IRScript {
    let mut sources = koja_stdlib::autoimport_sources();
    sources.extend(koja_stdlib::qualified_sources());
    let checked = typecheck_sources(sources, PACKAGE, source, ParseMode::Script);
    lower_script(&checked).expect("script lowering should succeed")
}

pub fn assert_contains(ir_text: &str, needle: &str) {
    assert!(
        ir_text.contains(needle),
        "expected `{needle}` in {}",
        module_summary(ir_text),
    );
}

/// Pin the script-mode wrapper invariants every emitted module must
/// satisfy:
///
/// - `define void @__koja_user_main(ptr)` carrying the script body
///   (always returns `ret void` since the trailing expression's value is
///   computed for side effects and discarded).
/// - `define i64 @main()` trampoline that hands the script body to
///   the runtime as PID 1 via `koja_rt_spawn`, blocks on
///   `koja_rt_main_done`, and returns `ret i64 0`.
/// - `@__koja_app_name` global that `koja-runtime`'s panic handler
///   links against.
pub fn assert_main_shape(ir_text: &str) {
    assert_contains(ir_text, "define void @__koja_user_main(ptr");
    assert_contains(ir_text, "define i64 @main()");
    assert_contains(ir_text, "call i64 @koja_rt_spawn(");
    assert_contains(ir_text, "call void @koja_rt_main_done()");
    assert_contains(ir_text, "ret i64 0");
    assert_contains(ir_text, "@__koja_app_name");
}

pub fn assert_not_contains(ir_text: &str, needle: &str) {
    if let Some(line) = ir_text.lines().find(|line| line.contains(needle)) {
        panic!(
            "did not expect `{needle}` in {}, found:\n{line}",
            module_summary(ir_text),
        );
    }
}

/// Pin the program-mode (Process entry) trampoline invariants every
/// emitted module must satisfy:
///
/// - `define i32 @main()` trampoline that spawns the synthetic
///   entry wrapper, blocks on `koja_rt_main_done`, and returns the
///   `@__koja_exit_code` global's value.
/// - the entry wrapper define for [`TEST_ENTRY_NAME`].
/// - `@__koja_app_name` global that `koja-runtime`'s panic handler
///   links against.
pub fn assert_program_shape(ir_text: &str) {
    assert_contains(ir_text, "define i32 @main()");
    assert_contains(ir_text, "call i64 @koja_rt_spawn(");
    assert_contains(ir_text, "call void @koja_rt_main_done()");
    assert_contains(ir_text, "@__koja_exit_code");
    assert_contains(
        ir_text,
        &format!("define void @{PACKAGE}.{TEST_ENTRY_NAME}.__entry_wrapper(ptr"),
    );
    assert_contains(ir_text, "@__koja_app_name");
}

/// Slice the LLVM textual IR for one function so substring asserts
/// don't accidentally pick up matches from other defs in the same
/// module, relevant for any test where the auto-import pulls
/// stdlib functions (`Global.Int.band`, `Timestamp.now`, …) into the
/// emitted IR alongside the user's `main`. Returns the body between
/// the `define ... @<name>(...) {` opening brace and the matching
/// `}` (assumes well-formed LLVM IR with no nested `}` lines, which
/// holds for everything we emit today).
///
/// Anchored on the `define ` prefix so substring searches don't
/// snap to call sites. A symbol like `@Global.Int.format(` appears
/// as both a `define` line and a `call` line once auto-derived
/// `Debug` impls invoke it from synthesized bodies.
pub fn extract_function_body<'a>(ir_text: &'a str, name: &str) -> &'a str {
    let header = "define ";
    let needle = format!("@{name}(");
    let quoted_needle = format!("@\"{name}\"(");
    let quoted_arity_prefix = format!("@\"{name}/");
    let unquoted_arity_prefix = format!("@{name}/");
    let mut search_from = 0;
    let header_idx = loop {
        let Some(rel) = ir_text[search_from..].find(header) else {
            panic!(
                "function `@{name}` not found in {}",
                module_summary(ir_text),
            );
        };
        let define_idx = search_from + rel;
        let line_end = ir_text[define_idx..]
            .find('\n')
            .map(|i| define_idx + i)
            .unwrap_or(ir_text.len());
        let line = &ir_text[define_idx..line_end];
        if line.contains(&needle)
            || line.contains(&quoted_needle)
            || line.contains(&quoted_arity_prefix)
            || line.contains(&unquoted_arity_prefix)
        {
            break define_idx;
        }
        search_from = line_end;
    };
    let open = ir_text[header_idx..].find('{').unwrap_or_else(|| {
        panic!(
            "opening brace of `@{name}` missing in {}",
            module_summary(ir_text),
        )
    }) + header_idx;
    let close = ir_text[open..].find("\n}").unwrap_or_else(|| {
        panic!(
            "closing brace of `@{name}` missing in {}",
            module_summary(ir_text),
        )
    }) + open;
    &ir_text[open..close]
}

/// Describe the IR text in a failure message by its line count. A
/// test module runs to tens of thousands of lines, almost all
/// auto-imported prelude, so a panic that prints the whole module
/// buries the one line that matters. For the full module, write the
/// fixture to a `.kojs` file and run `koja build --emit-llvm` on it.
fn module_summary(ir_text: &str) -> String {
    format!(
        "the emitted module ({} lines, build the fixture with `koja build --emit-llvm` to see it)",
        ir_text.lines().count(),
    )
}
