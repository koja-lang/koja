//! Typecheck coverage for a generic call whose return type is a type
//! parameter that no argument fills, as in `hold(nope)` for
//! `def hold<T>(value: T) -> T`. `finalize_inference` in
//! `pipeline::resolve::inference` reports the parameter, and
//! `substitute_return` marks the call as failed. A debug build
//! asserts that no walked node stays unresolved, so each call here
//! fails that assertion when the mark is missing.
//!
//! The second half covers the places where an expected type does
//! not reach a value. Each of those tests is a limit of inference
//! that `design/TYPES.md` lists, so a change to a limit fails a test
//! here.
//!
//! Each test lists every error in order, so a new error in the
//! cascade also fails the test. `resolve_idents.rs` covers a local
//! whose type is a hole.

use koja_ast::util::dedent;

mod common;

use common::{diagnostic_messages, typecheck_script_fail};

const UNKNOWN_NOPE: &str = "unknown identifier `nope` in this scope";

const EMPTY_LIST: &str = "list literal `[]` has no element type. Annotate the binding or pass \
     a context that determines the slot (e.g. `result: List<Int> = []`)";

const EMPTY_MAP_VALUE: &str = "map literal `[]` has no value type. Annotate the binding or pass \
     a context that determines the slot (e.g. `result: Map<String, Int> = [\"a\": 1]`)";

fn errors(source: &str) -> Vec<String> {
    diagnostic_messages(&typecheck_script_fail(&dedent(source)))
}

fn cannot_infer(type_param: &str, callee: &str) -> String {
    cannot_infer_from(type_param, callee, "the supplied arguments")
}

fn cannot_infer_from(type_param: &str, callee: &str, source: &str) -> String {
    format!("typecheck cannot infer type parameter `{type_param}` of `{callee}` from {source}")
}

/// The error for `Option.None` with no type for `T`.
fn cannot_infer_none() -> String {
    cannot_infer_from("T", "Option", "unit variant `None`")
}

#[test]
fn function_call_that_returns_an_empty_type_parameter_fails() {
    let source = "
        def hold<T>(value: T) -> T
          value
        end

        x = hold(nope)
        ";
    assert_eq!(
        errors(source),
        [UNKNOWN_NOPE.to_string(), cannot_infer("T", "TestApp.hold")],
    );
}

#[test]
fn failed_call_as_an_operand_fails_once() {
    let source = "
        def hold<T>(value: T) -> T
          value
        end

        x = hold(nope) + 1
        ";
    assert_eq!(
        errors(source),
        [UNKNOWN_NOPE.to_string(), cannot_infer("T", "TestApp.hold")],
    );
}

#[test]
fn method_call_that_returns_an_empty_type_parameter_fails() {
    let source = "
        struct Box<T>
          value: T

          def swap<U>(self, other: U) -> U
            other
          end
        end

        box = Box{value: 1}
        x = box.swap(nope)
        ";
    assert_eq!(
        errors(source),
        [
            UNKNOWN_NOPE.to_string(),
            cannot_infer("U", "TestApp.Box.swap"),
        ],
    );
}

#[test]
fn stdlib_method_call_that_returns_an_empty_type_parameter_fails() {
    let source = "
        total = [1, 2].reduce(nope, (acc, value) -> value)
        ";
    assert_eq!(
        errors(source),
        [UNKNOWN_NOPE.to_string(), cannot_infer("U", "List.reduce")],
    );
}

#[test]
fn closure_argument_with_no_parameter_type_fails_the_call() {
    let source = "
        def hold<T>(value: T) -> T
          value
        end

        double = hold(fn x -> x * 2 end)
        ";
    assert_eq!(
        errors(source),
        [
            "closure parameter `x` needs a type annotation \
             (no surrounding context to infer from)"
                .to_string(),
            cannot_infer("T", "TestApp.hold"),
        ],
    );
}

#[test]
fn cannot_infer_error_has_a_hint_that_names_the_annotation() {
    let failure = typecheck_script_fail("x = Option.None\n");
    let hints: Vec<Option<&str>> = failure
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.hint.as_deref())
        .collect();
    assert_eq!(
        hints,
        [Some(
            "annotate the binding that takes the value, as in `name: Type = value`"
        )],
    );
}

// The tests from here to the end each pin one place where an
// expected type does not reach a value.

#[test]
fn list_element_gets_no_hint_from_an_element_type_with_a_hole() {
    let source = "
        struct Batch<T>
          items: List<Result<T, String>>
        end

        batch = Batch{items: [Result.Ok(1)]}
        ";
    assert_eq!(
        errors(source),
        [
            cannot_infer_from("E", "Result", "the supplied `Ok` payload"),
            EMPTY_LIST.to_string(),
            cannot_infer_from("T", "TestApp.Batch", "the supplied fields"),
        ],
    );
}

#[test]
fn map_value_gets_no_hint_from_a_value_type_with_a_hole() {
    let source = "
        struct Table<T>
          rows: Map<String, Result<T, String>>
        end

        table = Table{rows: [\"a\": Result.Ok(1)]}
        ";
    assert_eq!(
        errors(source),
        [
            cannot_infer_from("E", "Result", "the supplied `Ok` payload"),
            EMPTY_MAP_VALUE.to_string(),
            cannot_infer_from("T", "TestApp.Table", "the supplied fields"),
        ],
    );
}

#[test]
fn closure_with_fail_gets_no_error_type_from_a_destination_with_a_hole() {
    // The body gives the whole error channel, so the error type is
    // `String` and not the union of the field type.
    let source = "
        struct Job<T>
          run: (Int -> T ! String | Int)
        end

        job = Job{run: fn n ->
          if n < 0
            fail \"negative\"
          end
          n
        end}
        ";
    assert_eq!(
        errors(source),
        [
            "field `run` of `TestApp.Job` expects `(Int -> Result<Int, Int | String>)`, \
          got `(Int -> Result<Int, String>)`"
        ],
    );
}

#[test]
fn arithmetic_operands_get_no_hint() {
    let source = "
        sum: Int32 = 1 + 2
        ";
    assert_eq!(
        errors(source),
        ["type annotation on `sum` says `Int32`, but the right-hand side has type `Int`"],
    );
}

#[test]
fn method_call_receiver_gets_no_hint() {
    let source = "
        n: Int = Option.None.unwrap_or(1)
        ";
    assert_eq!(errors(source), [cannot_infer_none()]);
}

#[test]
fn match_subject_gets_no_hint() {
    let source = "
        label: String =
          match Option.None
            Option.Some(_) -> \"some\"
            Option.None -> \"none\"
          end
        ";
    assert_eq!(errors(source), [cannot_infer_none()]);
}

#[test]
fn try_subject_gets_no_hint() {
    let source = "
        def go() -> Int ! String
          n = try Result.Ok(1)
          n
        end
        ";
    assert_eq!(
        errors(source),
        [
            cannot_infer_from("E", "Result", "the supplied `Ok` payload"),
            "unknown identifier `n` in this scope".to_string(),
        ],
    );
}

#[test]
fn rescue_subject_gets_no_hint() {
    let source = "
        n: Int = Result.Ok(1) rescue _ -> 0 end
        ";
    assert_eq!(
        errors(source),
        [cannot_infer_from(
            "E",
            "Result",
            "the supplied `Ok` payload"
        )],
    );
}

#[test]
fn struct_fields_do_not_hint_each_other() {
    let source = "
        struct Slot<T>
          first: T
          second: Option<T>
        end

        slot = Slot{first: 1, second: Option.None}
        ";
    assert_eq!(errors(source), [cannot_infer_none()]);
}

#[test]
fn closure_field_does_not_see_the_field_before_it() {
    let source = "
        struct Source<T>
          seed: T
          make: (-> Option<T>)
        end

        source = Source{seed: 1, make: fn -> Option.None end}
        ";
    assert_eq!(errors(source), [cannot_infer_none()]);
}

#[test]
fn variant_payloads_do_not_hint_each_other() {
    let source = "
        enum Both<T>
          Two(T, Option<T>)
        end

        both = Both.Two(1, Option.None)
        ";
    assert_eq!(errors(source), [cannot_infer_none()]);
}

#[test]
fn plain_arguments_do_not_hint_each_other() {
    let source = "
        def keep<T>(first: T, second: Option<T>) -> T
          first
        end

        kept = keep(1, Option.None)
        ";
    assert_eq!(errors(source), [cannot_infer_none()]);
}

#[test]
fn closure_arguments_do_not_hint_each_other() {
    let source = "
        def both<T>(f: (-> T), g: (-> Option<T>)) -> T
          f.apply()
        end

        n = both(fn -> 1 end, fn -> Option.None end)
        ";
    assert_eq!(errors(source), [cannot_infer_none()]);
}

#[test]
fn return_and_last_expression_of_a_closure_do_not_hint_each_other() {
    let source = "
        check = fn (n: Int) ->
          if n < 0
            return Result.Err(\"negative\")
          end
          Result.Ok(n)
        end
        ";
    assert_eq!(
        errors(source),
        [
            cannot_infer_from("T", "Result", "the supplied `Err` payload"),
            cannot_infer_from("E", "Result", "the supplied `Ok` payload"),
        ],
    );
}

#[test]
fn later_use_does_not_reach_back_to_a_binding() {
    let source = "
        xs = []
        xs = xs.append(1)
        ";
    assert_eq!(
        errors(source),
        [
            EMPTY_LIST.to_string(),
            "unknown identifier `xs` in this scope".to_string(),
        ],
    );
}

#[test]
fn union_with_two_members_of_one_head_gives_no_hint() {
    let source = "
        x: Option<Int> | Option<String> = Option.None
        ";
    assert_eq!(errors(source), [cannot_infer_none()]);
}
