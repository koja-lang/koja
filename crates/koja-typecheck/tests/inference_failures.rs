//! Typecheck coverage for a generic call whose return type is a type
//! parameter that no argument fills, as in `hold(nope)` for
//! `def hold<T>(value: T) -> T`. `finalize_inference` in
//! `pipeline::resolve::inference` reports the parameter, and
//! `substitute_return` marks the call as failed. A debug build
//! asserts that no walked node stays unresolved, so each call here
//! fails that assertion when the mark is missing.
//!
//! Each test lists every error in order, so a new error in the
//! cascade also fails the test. `resolve_idents.rs` covers a local
//! whose type is a hole.

use koja_ast::util::dedent;

mod common;

use common::{diagnostic_messages, typecheck_script_fail};

const UNKNOWN_NOPE: &str = "unknown identifier `nope` in this scope";

fn errors(source: &str) -> Vec<String> {
    diagnostic_messages(&typecheck_script_fail(&dedent(source)))
}

fn cannot_infer(type_param: &str, callee: &str) -> String {
    format!(
        "typecheck cannot infer type parameter `{type_param}` of `{callee}` \
         from the supplied arguments"
    )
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
