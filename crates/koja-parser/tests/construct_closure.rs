//! Coverage for the block-form closure `fn params -> ... end`.
//!
//! Pins:
//! - the head: `fn x ->`, `fn _ ->`, `fn ->`, and a list in
//!   parentheses
//! - a body on the line of the arrow that starts the way a type
//!   starts
//! - the two heads from before 0.22, `fn(params)` with no arrow and
//!   `fn(params) -> ReturnType`. Each gives one error with a fix and
//!   parses as the new head.
//! - a function body, a protocol method body, and an arm body that
//!   start with a closure
//!
//! The short forms `x -> body` and `(a, b) -> body` are covered
//! alongside the Pratt loop in `tests/expr.rs`.

use koja_ast::ast::{ClosureParam, Expr, ExprKind, Statement};
use koja_ast::util::dedent;
use koja_parser::{ParseMode, parse};

mod common;

use common::{
    assert_hint_contains, body_expr, error_hints, error_messages, first_function,
    first_function_expr, first_match_arms, first_protocol, first_script_expr, parse_failing,
    parse_failing_with,
};

const NO_ARROW_MESSAGE: &str = "a closure body starts after an arrow";
const NO_ARROW_FIX: &str = "Add `->` after the parameters";
const RETURN_TYPE_MESSAGE: &str = "a closure states no return type";
const RETURN_TYPE_FIX: &str = "Remove the return type";

/// The parameter names and the body length of a closure. A wildcard
/// parameter reports as `_`.
fn closure_shape(expr: Expr) -> (Vec<String>, usize) {
    let ExprKind::Closure { params, body, .. } = expr.kind else {
        panic!("expected Closure, got {:?}", expr.kind);
    };
    let names = params
        .iter()
        .map(|param| match param {
            ClosureParam::Name { name, .. } => name.text.clone(),
            ClosureParam::Wildcard { .. } => "_".to_string(),
        })
        .collect();
    (names, body.len())
}

/// Asserts that the script `old` has one error, for an old closure
/// head. The error has `message`, `hint`, and a fix with `title`. The
/// fix gives `new`, and `old` parses to the same closure as `new`.
fn assert_old_head(old: &str, new: &str, message: &str, hint: &str, title: &str) {
    let old = dedent(old);
    let result = parse(&old, ParseMode::Script);
    assert_eq!(error_messages(&result), vec![message], "in `{old}`");
    assert_eq!(error_hints(&result), vec![hint], "in `{old}`");
    let fix = result.errors[0].fix.as_ref().expect("the error has a fix");
    assert_eq!(fix.title, title, "in `{old}`");
    assert_eq!(fix.apply(&old), dedent(new));

    let recovered = body_expr(result.ast.body.unwrap_or_default()).expect("an expression");
    assert_eq!(
        closure_shape(recovered),
        closure_shape(first_script_expr(new)),
        "in `{old}`",
    );
}

/// [`assert_old_head`] for a head with no arrow.
fn assert_head_with_no_arrow(old: &str, new: &str, hint: &str) {
    assert_old_head(old, new, NO_ARROW_MESSAGE, hint, NO_ARROW_FIX);
}

/// [`assert_old_head`] for a head that states the return type
/// `stated`.
fn assert_stated_return_type(old: &str, new: &str, stated: &str) {
    let hint = format!(
        "remove `{stated}`. The body gives the return type, or the place the closure goes \
         gives it"
    );
    assert_old_head(old, new, RETURN_TYPE_MESSAGE, &hint, RETURN_TYPE_FIX);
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
          c = fn() ->
            42
          end
        end
        ",
    );
    match expr.kind {
        ExprKind::Closure { params, body, .. } => {
            assert!(params.is_empty());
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
          add = fn(a: Int, b: Int) ->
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
          c = fn(x, y) ->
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
          c = fn((a, b)) ->
            a + b
          end
        end
        ",
        &["expected closure parameter"],
    );
    assert_hint_contains(&result, "Destructuring patterns are not valid here");
}

#[test]
fn new_head_with_one_bare_name() {
    let (names, body) = closure_shape(first_script_expr("f = fn x -> x + 1 end"));
    assert_eq!(names, vec!["x"]);
    assert_eq!(body, 1);
}

#[test]
fn new_head_with_a_wildcard() {
    let (names, body) = closure_shape(first_script_expr("f = fn _ -> 0 end"));
    assert_eq!(names, vec!["_"]);
    assert_eq!(body, 1);
}

#[test]
fn new_head_with_no_parameters() {
    let (names, body) = closure_shape(first_script_expr("f = fn -> 42 end"));
    assert!(names.is_empty());
    assert_eq!(body, 1);
}

#[test]
fn new_head_body_holds_statements() {
    let (names, body) = closure_shape(first_script_expr(
        "
        f = fn x ->
          y = x + 1
          y * 2
        end
        ",
    ));
    assert_eq!(names, vec!["x"]);
    assert_eq!(body, 2);
}

#[test]
fn new_head_with_parentheses_ends_the_line_with_the_arrow() {
    let (names, body) = closure_shape(first_script_expr(
        "
        f = fn (a, b) ->
          a + b
        end
        ",
    ));
    assert_eq!(names, vec!["a", "b"]);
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
    let ExprKind::Closure { params, .. } = &expr.kind else {
        panic!("expected Closure, got {:?}", expr.kind);
    };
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
    let (names, body) = closure_shape(first_script_expr(
        "
        f = fn () ->
          42
        end
        ",
    ));
    assert!(names.is_empty());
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
        "f = fn (a, b) -> fn (c) -> a + b + c end end",
    ] {
        let (names, body) = closure_shape(first_script_expr(source));
        assert_eq!(names, vec!["a", "b"], "in `{source}`");
        assert_eq!(body, 1, "in `{source}`");
    }
}

/// Each of these bodies starts the way a type starts. No expression
/// starts after the text that reads as a type, so the text is the
/// body.
#[test]
fn body_that_starts_like_a_type_on_the_same_line_is_the_body() {
    for source in [
        "f = fn (a, b) -> (b, a) end",
        "f = fn (a, b) -> Int.max(a, b) end",
        "f = fn (a, b) -> Point{x: a, y: b} end",
        "f = fn (a, b) -> Option.Some(a + b) end",
        "f = fn (a, b) -> Color.Red == a end",
        "f = fn (a, b) -> Flag.On and b end",
        "f = fn (a, b) -> Limits.MAX - a end",
        "f = fn (a, b) -> Color.Red end",
    ] {
        let (names, body) = closure_shape(first_script_expr(source));
        assert_eq!(names, vec!["a", "b"], "in `{source}`");
        assert_eq!(body, 1, "in `{source}`");
    }
}

/// A body that is only a value that reads as a type can end the line
/// of the arrow. No statement follows it, so it is the body.
#[test]
fn body_that_reads_as_a_type_and_ends_the_line_is_the_body() {
    for source in [
        "
        f = fn (a, b) -> Color.Red
        end
        ",
        "
        f = fn (a, b) -> Flag.On
          and b
        end
        ",
    ] {
        let (names, body) = closure_shape(first_script_expr(source));
        assert_eq!(names, vec!["a", "b"], "in `{source}`");
        assert_eq!(body, 1, "in `{source}`");
    }
}

#[test]
fn head_with_no_arrow_gives_one_error() {
    assert_head_with_no_arrow(
        "
        f = fn (x)
          x
        end
        ",
        "
        f = fn (x) ->
          x
        end
        ",
        "write `fn (x) ->`",
    );
}

#[test]
fn head_with_no_arrow_and_a_body_on_its_line_gives_one_error() {
    assert_head_with_no_arrow(
        "f = fn (a: Int, b: Int) a + b end",
        "f = fn (a: Int, b: Int) -> a + b end",
        "write `fn (a: Int, b: Int) ->`",
    );
}

#[test]
fn head_with_no_arrow_and_no_parameters_gives_one_error() {
    assert_head_with_no_arrow("f = fn() 42 end", "f = fn() -> 42 end", "write `fn () ->`");
}

#[test]
fn return_type_before_a_body_on_the_same_line_gives_one_error() {
    assert_stated_return_type(
        "f = fn (n: Int) -> Int n + 1 end",
        "f = fn (n: Int) -> n + 1 end",
        "Int",
    );
    assert_stated_return_type(
        "f = fn () -> String \"hi\" end",
        "f = fn () -> \"hi\" end",
        "String",
    );
}

#[test]
fn return_type_at_the_end_of_the_line_gives_one_error() {
    assert_stated_return_type(
        "
        f = fn (n: Int) -> Int
          n + 1
        end
        ",
        "
        f = fn (n: Int) ->
          n + 1
        end
        ",
        "Int",
    );
}

#[test]
fn return_type_of_each_shape_gives_one_error() {
    assert_stated_return_type(
        "f = fn (n: Int) -> Result<Int, String> Result.Ok(n) end",
        "f = fn (n: Int) -> Result.Ok(n) end",
        "Result<Int, String>",
    );
    assert_stated_return_type(
        "f = fn (n: Int) -> Int | String n end",
        "f = fn (n: Int) -> n end",
        "Int | String",
    );
    assert_stated_return_type(
        "f = fn (g: (Int -> Int)) -> (Int -> Int) g end",
        "f = fn (g: (Int -> Int)) -> g end",
        "(Int -> Int)",
    );
    assert_stated_return_type(
        "f = fn (pair: (Int, Int)) -> (Int, Int) pair end",
        "f = fn (pair: (Int, Int)) -> pair end",
        "(Int, Int)",
    );
}

/// The fix removes the type, so the old function type in it gets no
/// error of its own.
#[test]
fn return_type_that_is_an_old_function_type_gives_one_error() {
    assert_stated_return_type(
        "f = fn (n: Int) -> fn (Int) -> Int fn m -> n + m end end",
        "f = fn (n: Int) -> fn m -> n + m end end",
        "fn (Int) -> Int",
    );
}

#[test]
fn new_head_nests() {
    let (names, body) = closure_shape(first_script_expr(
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

/// One error is enough. The head gets no second error for the return
/// type or for the arrow that is not there.
#[test]
fn partly_typed_list_in_an_old_head_gives_one_error() {
    for head in [
        "fn (a, b: Int) -> Int a + b end",
        "fn (a, b: Int) a + b end",
    ] {
        let result = parse_failing(&format!("def run\n  f = {head}\nend\n"));
        assert_eq!(
            error_messages(&result),
            vec!["closure parameters are all typed or all untyped"],
            "in `{head}`",
        );
    }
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
