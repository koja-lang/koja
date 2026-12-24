//! Typecheck coverage for bare-identifier resolution.
//!
//! Local-binding success-path coverage lives in `tests/locals.rs`.
//! This file pins the resolver's edge cases. An unbound name gives
//! the "unknown identifier" diagnostic. A local whose type is a hole
//! reads as failed, and the call that left the hole reports the one
//! error.

use koja_ast::util::dedent;

mod common;

use common::{diagnostic_messages, typecheck_script_fail as typecheck_fail};

#[test]
fn unknown_identifier_diagnoses() {
    let source = "
        undefined
        ";

    let failure = typecheck_fail(&dedent(source));
    let messages = diagnostic_messages(&failure);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("undefined") || m.contains("unknown")),
        "expected unknown-identifier diagnostic, got {messages:?}",
    );
}

/// A debug build asserts that no walked node stays unresolved, so
/// the read of `a` must give a failed node.
#[test]
fn closure_parameter_with_an_empty_type_parameter_reads_as_failed() {
    let source = "
        def feed<U>(f: (U -> Int)) -> Int
          0
        end

        x = feed(a -> a + 1)
        ";

    let failure = typecheck_fail(&dedent(source));
    assert_eq!(
        diagnostic_messages(&failure),
        [
            "typecheck cannot infer type parameter `U` of `TestApp.feed` \
             from the supplied arguments"
        ],
    );
}

/// The payload of `Option<?>` has no type, so the read of `value`
/// must give a failed node.
#[test]
fn pattern_binding_over_an_empty_type_parameter_reads_as_failed() {
    let source = "
        def none<T> -> Option<T>
          Option.None
        end

        y = match none()
          Option.Some(value) -> value
          Option.None -> 0
        end
        ";

    let failure = typecheck_fail(&dedent(source));
    assert_eq!(
        diagnostic_messages(&failure),
        [
            "typecheck cannot infer type parameter `T` of `TestApp.none` \
             from the supplied arguments"
        ],
    );
}
