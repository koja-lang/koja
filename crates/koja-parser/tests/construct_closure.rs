//! Coverage for the block-form closure `fn params -> ... end`.
//!
//! Pins:
//! - the head from before 0.22, `fn(params) -> ReturnType` and
//!   `fn(params)` with no arrow
//! - the new head: `fn x ->`, `fn _ ->`, `fn ->`, and a list in
//!   parentheses with the arrow at the end of the line
//! - a function body, a protocol method body, and an arm body that
//!   start with a closure
//!
//! The short forms `x -> body` and `(a, b) -> body` are covered
//! alongside the Pratt loop in `tests/expr.rs`.

use koja_ast::ast::{ClosureParam, Expr, ExprKind, Statement, TypeExpr};

mod common;

use common::{
    assert_hint_contains, error_messages, first_function, first_function_expr, first_match_arms,
    first_protocol, first_script_expr, parse_failing, parse_failing_with,
};

/// The parameter names, the return type, and the body length of a
/// closure. A wildcard parameter reports as `_`.
fn closure_shape(expr: Expr) -> (Vec<String>, Option<TypeExpr>, usize) {
    let ExprKind::Closure {
        params,
        return_type,
        body,
    } = expr.kind
    else {
        panic!("expected Closure, got {:?}", expr.kind);
    };
    let names = params
        .iter()
        .map(|param| match param {
            ClosureParam::Name { name, .. } => name.text.clone(),
            ClosureParam::Wildcard { .. } => "_".to_string(),
        })
        .collect();
    (names, return_type, body.len())
}

/// Asserts that `body` is one statement, and that the statement is a
/// closure.
fn assert_one_closure(body: &[Statement]) {
    assert_eq!(body.len(), 1, "expected one statement, got {body:?}");
    assert!(
        matches!(
            &body[0],
            Statement::Expr(Expr {
                kind: ExprKind::Closure { .. },
                ..
            })
        ),
        "expected a closure, got {:?}",
        body[0],
    );
}

#[test]
fn empty_closure_no_params() {
    let expr = first_function_expr(
        "
        def run
          c = fn() -> Int
            42
          end
        end
        ",
    );
    match expr.kind {
        ExprKind::Closure {
            params,
            return_type,
            body,
        } => {
            assert!(params.is_empty());
            assert!(matches!(return_type, Some(TypeExpr::Named { .. })));
            assert_eq!(body.len(), 1);
        }
        other => panic!("expected Closure, got {other:?}"),
    }
}

#[test]
fn closure_with_typed_params() {
    let expr = first_function_expr(
        "
        def run
          add = fn(a: Int, b: Int) -> Int
            a + b
          end
        end
        ",
    );
    match expr.kind {
        ExprKind::Closure { params, .. } => {
            assert_eq!(params.len(), 2);
            for param in &params {
                assert!(matches!(
                    param,
                    ClosureParam::Name {
                        type_expr: Some(_),
                        ..
                    }
                ));
            }
        }
        other => panic!("expected Closure, got {other:?}"),
    }
}

#[test]
fn closure_with_inferred_params() {
    let expr = first_function_expr(
        "
        def run
          c = fn(x, y)
            x + y
          end
        end
        ",
    );
    match expr.kind {
        ExprKind::Closure { params, .. } => {
            assert_eq!(params.len(), 2);
            for param in &params {
                assert!(matches!(
                    param,
                    ClosureParam::Name {
                        type_expr: None,
                        ..
                    }
                ));
            }
        }
        other => panic!("expected Closure, got {other:?}"),
    }
}

/// Destructured params were removed from the grammar. Re-introduce
/// them if anonymous tuples ever land. Until then `(a, b)` in param
/// position diagnoses with a pointer at named params.
#[test]
fn closure_with_destructured_param_is_diagnosed() {
    let result = parse_failing_with(
        "
        def run
          c = fn((a, b))
            a + b
          end
        end
        ",
        &["expected closure parameter"],
    );
    assert_hint_contains(&result, "Destructuring patterns are not valid here");
}

#[test]
fn closure_without_return_type() {
    let expr = first_function_expr(
        "
        def run
          c = fn(x)
            x
          end
        end
        ",
    );
    match expr.kind {
        ExprKind::Closure { return_type, .. } => assert!(return_type.is_none()),
        other => panic!("expected Closure, got {other:?}"),
    }
}

#[test]
fn new_head_with_one_bare_name() {
    let (names, return_type, body) = closure_shape(first_script_expr("f = fn x -> x + 1 end"));
    assert_eq!(names, vec!["x"]);
    assert!(return_type.is_none());
    assert_eq!(body, 1);
}

#[test]
fn new_head_with_a_wildcard() {
    let (names, return_type, body) = closure_shape(first_script_expr("f = fn _ -> 0 end"));
    assert_eq!(names, vec!["_"]);
    assert!(return_type.is_none());
    assert_eq!(body, 1);
}

#[test]
fn new_head_with_no_parameters() {
    let (names, return_type, body) = closure_shape(first_script_expr("f = fn -> 42 end"));
    assert!(names.is_empty());
    assert!(return_type.is_none());
    assert_eq!(body, 1);
}

#[test]
fn new_head_body_holds_statements() {
    let (names, return_type, body) = closure_shape(first_script_expr(
        "
        f = fn x ->
          y = x + 1
          y * 2
        end
        ",
    ));
    assert_eq!(names, vec!["x"]);
    assert!(return_type.is_none());
    assert_eq!(body, 2);
}

#[test]
fn new_head_with_parentheses_ends_the_line_with_the_arrow() {
    let (names, return_type, body) = closure_shape(first_script_expr(
        "
        f = fn (a, b) ->
          a + b
        end
        ",
    ));
    assert_eq!(names, vec!["a", "b"]);
    assert!(return_type.is_none());
    assert_eq!(body, 1);
}

#[test]
fn new_head_with_typed_parameters_ends_the_line_with_the_arrow() {
    let expr = first_script_expr(
        "
        f = fn (n: Int, _: Int) ->
          # the body starts on the next line
          n
        end
        ",
    );
    let ExprKind::Closure {
        params,
        return_type,
        ..
    } = &expr.kind
    else {
        panic!("expected Closure, got {:?}", expr.kind);
    };
    assert!(return_type.is_none());
    assert!(matches!(
        &params[..],
        [
            ClosureParam::Name {
                type_expr: Some(_),
                ..
            },
            ClosureParam::Wildcard {
                type_expr: Some(_),
                ..
            },
        ]
    ));
}

#[test]
fn new_head_with_empty_parentheses_ends_the_line_with_the_arrow() {
    let (names, return_type, body) = closure_shape(first_script_expr(
        "
        f = fn () ->
          42
        end
        ",
    ));
    assert!(names.is_empty());
    assert!(return_type.is_none());
    assert_eq!(body, 1);
}

/// A type after the arrow on the same line makes the head the old
/// one, so the type is the return type and not the body.
#[test]
fn head_with_parentheses_and_a_type_on_the_line_is_the_old_head() {
    let (names, return_type, body) =
        closure_shape(first_script_expr("f = fn (n: Int) -> Int n end"));
    assert_eq!(names, vec!["n"]);
    assert!(matches!(return_type, Some(TypeExpr::Named { .. })));
    assert_eq!(body, 1);
}

/// A type never starts with a lowercase name, a literal, or `fn` and
/// a name, so each of these starts the body.
#[test]
fn new_head_with_parentheses_takes_a_body_on_the_same_line() {
    for source in [
        "f = fn (a, b) -> a + b end",
        "f = fn (a, b) -> 42 end",
        "f = fn (a, b) -> \"text\" end",
        "f = fn (a, b) -> fn c -> a + b + c end end",
    ] {
        let (names, return_type, body) = closure_shape(first_script_expr(source));
        assert_eq!(names, vec!["a", "b"], "in `{source}`");
        assert!(return_type.is_none(), "in `{source}`");
        assert_eq!(body, 1, "in `{source}`");
    }
}

/// A tuple and a struct value start the way a type starts. On the
/// line of the arrow they read as the return type of the old head
/// until that head is removed.
#[test]
fn body_that_starts_like_a_type_on_the_same_line_reads_as_the_old_head() {
    let (names, return_type, body) =
        closure_shape(first_script_expr("f = fn (a, b) -> (b, a) end"));
    assert_eq!(names, vec!["a", "b"]);
    assert!(matches!(return_type, Some(TypeExpr::Tuple { .. })));
    assert_eq!(body, 0);
}

#[test]
fn new_head_nests() {
    let (names, _, body) = closure_shape(first_script_expr(
        "
        f = fn a ->
          fn b -> a + b end
        end
        ",
    ));
    assert_eq!(names, vec!["a"]);
    assert_eq!(body, 1);
}

#[test]
fn function_body_starts_with_a_closure() {
    let function = first_function(
        "
        def adder(n: Int) -> (Int -> Int)
          fn x -> x + n end
        end
        ",
    );
    assert_one_closure(&function.body.expect("the function has a body"));
}

#[test]
fn function_with_no_parameters_starts_its_body_with_a_closure() {
    let function = first_function(
        "
        def one
          fn -> 1 end
        end
        ",
    );
    assert_one_closure(&function.body.expect("the function has a body"));

    let function = first_function(
        "
        def same -> (Int -> Int)
          fn x ->
            x
          end
        end
        ",
    );
    assert_one_closure(&function.body.expect("the function has a body"));
}

#[test]
fn protocol_method_body_starts_with_a_closure() {
    let protocol = first_protocol(
        "
        protocol Maker
          def make(self) -> (Int -> Int)
            fn x -> x + 1 end
          end

          def size(self) -> Int
        end
        ",
    );
    assert_eq!(protocol.methods.len(), 2);
    assert_one_closure(
        protocol.methods[0]
            .body
            .as_ref()
            .expect("the method has a default body"),
    );
    assert!(protocol.methods[1].body.is_none());
}

#[test]
fn arm_body_is_a_closure_alone() {
    let arms = first_match_arms(
        "
        def pick(double: Bool) -> (Int -> Int)
          match double
            true ->
              fn x -> x * 2 end

            false ->
              fn x ->
                x
              end
          end
        end
        ",
    );
    assert_eq!(arms.len(), 2);
    for arm in &arms {
        assert_one_closure(&arm.body);
    }
}

#[test]
fn typed_parameter_with_no_parentheses_gives_one_error() {
    let result = parse_failing(
        "
        def run
          f = fn n: Int -> n + 1 end
        end
        ",
    );
    assert_eq!(
        error_messages(&result),
        vec!["a closure parameter with a type takes parentheses"],
    );
    assert_hint_contains(&result, "write `fn (n: Int) ->`");
}

#[test]
fn typed_parameter_list_with_no_parentheses_gives_one_error() {
    let result = parse_failing(
        "
        def run
          f = fn a: Int, f: (Int -> Int) ->
            f(a)
          end
        end
        ",
    );
    assert_eq!(
        error_messages(&result),
        vec!["a closure parameter with a type takes parentheses"],
    );
    assert_hint_contains(&result, "write `fn (a: Int, f: (Int -> Int)) ->`");
}

#[test]
fn partly_typed_list_in_a_block_closure_gives_one_error() {
    let result = parse_failing(
        "
        def run
          f = fn (a: Int, b) ->
            a + b
          end
        end
        ",
    );
    assert_eq!(
        error_messages(&result),
        vec!["closure parameters are all typed or all untyped"],
    );
    assert_hint_contains(&result, "as in `(a: Int, b: Int)`, or none, as in `(a, b)`");
}

#[test]
fn partly_typed_list_in_the_old_head_gives_one_error() {
    let result = parse_failing(
        "
        def run
          f = fn (a, b: Int) -> Int a + b end
        end
        ",
    );
    assert_eq!(
        error_messages(&result),
        vec!["closure parameters are all typed or all untyped"],
    );
}

#[test]
fn partly_typed_list_with_a_wildcard_gives_one_error() {
    let result = parse_failing(
        "
        def run
          f = fn (n: Int, _) ->
            n
          end
        end
        ",
    );
    assert_eq!(
        error_messages(&result),
        vec!["closure parameters are all typed or all untyped"],
    );
}

#[test]
fn name_with_no_arrow_after_fn_gives_one_error() {
    let result = parse_failing(
        "
        def run
          x = 1
          fn helper(y: Int) -> Int
            y
          end
        end
        ",
    );
    assert_eq!(
        error_messages(&result),
        vec!["expected `->` in closure head, found `(`"],
    );
    assert_hint_contains(&result, "A function declaration starts with `def`");
}

#[test]
fn name_with_no_arrow_at_the_line_end_gives_one_error() {
    let result = parse_failing(
        "
        def run
          f = fn x
            x + 1
          end
        end
        ",
    );
    assert_eq!(
        error_messages(&result),
        vec!["expected `->` in closure head, found newline"],
    );
}
