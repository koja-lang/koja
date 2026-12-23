//! Test discovery and harness synthesis for `koja test`.
//!
//! The driver feeds a parsed project (sources + test fixtures) into
//! [`discover_tests`] to enumerate every `test "..."` block
//! belonging to the current project.
//! [`generate_harness`] then
//! produces a Koja source string for a synthetic
//! [`HARNESS_ENTRY`] type implementing
//! `Process<(), Process.ExitSignal, ()>` whose `run` registers every
//! test as a `Test.Spec`, hands the plan to `Test.run`, and maps the
//! runner's exit into `StopReason`. Running and reporting live in the
//! `Test` package (`lib/test`). The driver splices the harness into
//! the parsed program and lowers with [`HARNESS_ENTRY`] as the
//! project's Process entry.
//!
//! Kept backend-agnostic on purpose: this crate only depends on
//! the AST + parser surface, so any backend can share the same
//! harness shape.

use std::path::Path;

use koja_ast::ast::{Item, Name, TestDecl, TypeExpr, name_texts, synthesized_test_name};
use koja_parser::ParsedProgram;

/// Name of the synthesized test-harness entry type. Reserved for
/// the test runner. The driver passes this as the project's
/// Process entry when lowering test builds, so it must match the
/// struct name emitted by [`generate_harness`].
pub const HARNESS_ENTRY: &str = "KojaTestHarness";

/// A discovered test, registered as `Outer.Inner.fn_name` or bare
/// `fn_name` by the generated harness. `fn_name` is the function the
/// `test` block desugars to, which already has the `Test.Spec.run`
/// shape `fn () -> Result<(), Test.Failure>`. `file` and `line`
/// record the source location (`file` is rendered relative to the
/// project root) for navigable trace and failure output.
#[derive(Clone, Debug)]
pub struct TestCase {
    pub description: String,
    pub file: String,
    pub fn_name: String,
    pub line: u32,
    /// `None` for a top-level `test` block.
    pub owner: Option<Owner>,
}

/// The type a member test became a method on.
#[derive(Clone, Debug)]
pub struct Owner {
    /// The trace group header. The type path for a struct, enum, or
    /// builtin body, `Type: Protocol` for an `impl` block, and the
    /// target type for an `extend` block.
    pub group: String,
    /// The qualified type path the harness calls through,
    /// `["Outer", "Inner"]` for a nested type.
    pub path: Vec<String>,
}

impl TestCase {
    /// The `file:line` spec id, the same one the JSON reporter
    /// prints and `koja test --only` accepts.
    pub fn id(&self) -> String {
        format!("{}:{}", self.file, self.line)
    }

    /// The qualified function the harness registers.
    fn call_path(&self) -> String {
        match &self.owner {
            Some(owner) => format!("{}.{}", owner.path.join("."), self.fn_name),
            None => self.fn_name.clone(),
        }
    }

    /// The trace group header. Member tests group under their owner,
    /// top-level tests under their file.
    fn group(&self) -> String {
        match &self.owner {
            Some(owner) => owner.group.clone(),
            None => self.file.clone(),
        }
    }
}

/// Walks the parsed program and collects top-level `test` blocks and
/// member `test` blocks in struct, enum, impl, extend, and builtin
/// bodies (through nested types). Only scans files belonging to the
/// current project (matched by the per-file `package` field), so
/// deps' fixtures don't sneak into the harness. `root` relativizes
/// each test's source path for clean, navigable `path:line` output.
pub fn discover_tests(parsed: &ParsedProgram, project_name: &str, root: &Path) -> Vec<TestCase> {
    let mut tests = Vec::new();

    for file in parsed.iter() {
        if file.package != project_name {
            continue;
        }

        let display_path = file
            .path
            .strip_prefix(root)
            .unwrap_or(&file.path)
            .to_string_lossy()
            .into_owned();
        let mut collector = Collector {
            file: &display_path,
            path: file.ast.path.as_deref(),
            tests: &mut tests,
        };

        for item in &file.ast.items {
            match item {
                Item::Test(t) => collector.push(t.description.clone(), None, t.span.start.line),
                _ => collector.nested(item, &[]),
            }
        }
    }

    tests
}

struct Collector<'a> {
    file: &'a str,
    path: Option<&'a Path>,
    tests: &'a mut Vec<TestCase>,
}

impl Collector<'_> {
    fn push(&mut self, description: String, owner: Option<&Owner>, line: u32) {
        self.tests.push(TestCase {
            description,
            file: self.file.to_string(),
            fn_name: synthesized_test_name(self.path, line),
            line,
            owner: owner.cloned(),
        });
    }

    fn member_tests(&mut self, tests: &[TestDecl], owner: &Owner) {
        for test in tests {
            self.push(test.description.clone(), Some(owner), test.span.start.line);
        }
    }

    fn nested(&mut self, item: &Item, outer: &[String]) {
        match item {
            Item::Builtin(b) => {
                let owner = Owner::type_path(qualify(outer, &b.path));
                self.member_tests(&b.tests, &owner);
            }
            Item::Enum(e) => {
                let owner = Owner::type_path(qualify(outer, &e.path));
                self.member_tests(&e.tests, &owner);
                for nested in &e.nested {
                    self.nested(nested, &owner.path);
                }
            }
            Item::Extend(block) => {
                if let Some(path) = type_expr_path(&block.target) {
                    let owner = Owner::type_path(path);
                    self.member_tests(&block.tests, &owner);
                }
            }
            Item::Impl(block) => {
                if let Some(path) = type_expr_path(&block.target) {
                    let group = match type_expr_path(&block.trait_expr) {
                        Some(protocol) => format!("{}: {}", path.join("."), protocol.join(".")),
                        None => path.join("."),
                    };
                    let owner = Owner { group, path };
                    self.member_tests(&block.tests, &owner);
                }
            }
            Item::Struct(s) => {
                let owner = Owner::type_path(qualify(outer, &s.path));
                self.member_tests(&s.tests, &owner);
                for nested in &s.nested {
                    self.nested(nested, &owner.path);
                }
            }
            _ => {}
        }
    }
}

impl Owner {
    fn type_path(path: Vec<String>) -> Self {
        Owner {
            group: path.join("."),
            path,
        }
    }
}

fn qualify(outer: &[String], path: &[Name]) -> Vec<String> {
    outer.iter().cloned().chain(name_texts(path)).collect()
}

/// The type path of an `impl` or `extend` target. Type arguments are
/// dropped because the harness calls the static method through the
/// bare type. Targets that are not named types have no path.
fn type_expr_path(target: &TypeExpr) -> Option<Vec<String>> {
    match target {
        TypeExpr::Named { path, .. } | TypeExpr::Generic { path, .. } => Some(name_texts(path)),
        _ => None,
    }
}

/// Escape a Rust string for embedding inside a double-quoted Koja
/// string literal in the generated harness source.
fn escape_koja_string(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Keep the tests whose [`TestCase::id`] is in `only`, in discovery
/// order. An id that names no test is a user error, so the unmatched
/// ids come back as `Err` for the caller to report.
pub fn select_tests(tests: Vec<TestCase>, only: &[String]) -> Result<Vec<TestCase>, Vec<String>> {
    let unmatched: Vec<String> = only
        .iter()
        .filter(|id| !tests.iter().any(|test| test.id() == **id))
        .cloned()
        .collect();
    if !unmatched.is_empty() {
        return Err(unmatched);
    }
    Ok(tests
        .into_iter()
        .filter(|test| only.contains(&test.id()))
        .collect())
}

/// Generate the Koja source for the test harness file: a
/// [`HARNESS_ENTRY`] struct implementing
/// `Process<(), Process.ExitSignal, ()>` whose `run` registers the
/// tests and waits for the runner.
///
/// Each test becomes one `Test.Spec` with its description, location,
/// group (the owner type, or the file for a top-level block), and a
/// `run` that references the test function. The harness hands the plan to
/// `Test.run` with `Test.Options.from_env`, so every flag the driver
/// resolved arrives through `KOJA_TEST_*` variables, then monitors
/// the runner and maps its exit to the process result. A `Normal`
/// exit means every spec passed or was skipped, and anything else is
/// `StopReason.Shutdown` (exit 1).
///
/// No imports are needed, since the gather-then-check pipeline makes
/// every project type visible to every file automatically, and the
/// `Test` package is linked into every test build.
pub fn generate_harness(tests: &[TestCase]) -> String {
    let mut specs = String::new();
    for test in tests {
        specs.push_str(&format!(
            r#"      Test.Spec{{
        description: "{description}",
        file: "{file}",
        group: "{group}",
        line: {line},
        run: &{call}/0,
      }},
"#,
            description = escape_koja_string(&test.description),
            file = escape_koja_string(&test.file),
            group = escape_koja_string(&test.group()),
            line = test.line,
            call = test.call_path(),
        ));
    }

    format!(
        r#"struct {HARNESS_ENTRY}
end

impl Process<(), Process.ExitSignal, ()> for {HARNESS_ENTRY}
  def start(config: ()) -> Self ! Process.StopReason
    {HARNESS_ENTRY}{{}}
  end

  def handle(self, msg: Process.ExitSignal, from: Option<ReplyTo<()>>) -> Process.Step<Self>
    Process.Step.Continue(self)
  end

  def run(self) -> Process.StopReason
    specs: List<Test.Spec> = [
{specs}    ]
    runner = Test.run(Test.Plan{{specs: specs}}, Test.Options.from_env())
    Process.monitor(runner.pid())

    receive
      envelope: (Process.ExitSignal, Option<ReplyTo<()>>) ->
        (signal, _) = envelope

        match signal.reason
          Process.ExitReason.Normal -> Process.StopReason.Normal
          _ -> Process.StopReason.Shutdown
        end

      event: Process.Lifecycle ->
        Process.StopReason.Shutdown
    end
  end
end
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn case(file: &str, line: u32) -> TestCase {
        TestCase {
            description: String::new(),
            file: file.to_string(),
            fn_name: String::new(),
            line,
            owner: None,
        }
    }

    #[test]
    fn select_keeps_matching_ids_in_discovery_order() {
        let tests = vec![
            case("test/a_test.koja", 3),
            case("test/a_test.koja", 9),
            case("test/b_test.koja", 3),
        ];
        let only = vec![
            "test/b_test.koja:3".to_string(),
            "test/a_test.koja:3".to_string(),
        ];
        let kept: Vec<String> = select_tests(tests, &only)
            .unwrap()
            .iter()
            .map(TestCase::id)
            .collect();
        assert_eq!(kept, ["test/a_test.koja:3", "test/b_test.koja:3"]);
    }

    #[test]
    fn select_reports_every_unmatched_id() {
        let tests = vec![case("test/a_test.koja", 3)];
        let only = vec![
            "test/a_test.koja:4".to_string(),
            "test/zz.koja:1".to_string(),
        ];
        let unmatched = select_tests(tests, &only).unwrap_err();
        assert_eq!(unmatched, only);
    }
}
