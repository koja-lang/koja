//! Typecheck pins for the `! E` error channel: `-> T ! E` lifting,
//! `Result.Ok` auto-wrapping, and the `try` / `fail` / `rescue`
//! desugars.
//!
//! - **Lift**: `-> T ! E` lifts to `Result<T, E>` with
//!   `declared_fallible` stamped, and `! A | B` folds the union in.
//!   The explicit `-> Result<T, E>` spelling stays non-fallible.
//! - **Ok-wrapping**: trailing expressions and `return` values in a
//!   `!`-spelled function check against the unwrapped success type
//!   and wrap in `Result.Ok`. A `-> () ! E` body gets
//!   `Result.Ok(())` appended when it can fall off the end.
//! - **Desugars**: `try` and `rescue` rewrite to a `match` over the
//!   subject, `fail` rewrites to `return Result.Err(...)`, and
//!   error payloads widen into a declared union at the boundary.
//!   `try` inside a closure targets the closure's own return type.
//! - **Diagnostics**: each misuse surfaces its teacher hint (no
//!   channel, non-`Result` subject, `Option` subject, an error type
//!   that doesn't widen, embedded `fail`, hand-wrapped `Result`).
//! - **Closures**: a closure that states no return type and uses
//!   `try` or `fail` takes its channel from its destination, or from
//!   its body when no destination gives a return type. A destination
//!   with no `!` is an error.

use koja_ast::ast::{EnumConstructionData, Expr, ExprKind, Literal, Statement};
use koja_ast::coercion::Coercion;
use koja_ast::identifier::{AnonymousKind, ResolvedType};
use koja_ast::util::dedent;
use koja_typecheck::CheckedProgram;

mod common;

use common::{
    PACKAGE, assert_script_fails_with, function_body, function_signature, global_named, int_type,
    last_expr, never_type, package_leaf, script_body, string_type, trailing_expr,
    trailing_resolution, typecheck_script as typecheck, typecheck_script_fail as typecheck_fail,
    unit_type,
};

/// Typecheck `source` (dedented) expecting failure, and assert one
/// diagnostic carries both the message and the hint needle. The
/// shared `assert_script_fails_with` only scans messages, and the
/// teacher guidance under test lives in the hint.
fn assert_fails_with_hint(source: &str, message_needle: &str, hint_needle: &str) {
    let failure = typecheck_fail(&dedent(source));
    let found = failure.diagnostics.iter().any(|d| {
        d.message.contains(message_needle)
            && d.hint.as_deref().is_some_and(|h| h.contains(hint_needle))
    });
    assert!(
        found,
        "expected a diagnostic with message containing `{message_needle}` and hint \
         containing `{hint_needle}`, got: {:#?}",
        failure.diagnostics,
    );
}

/// The error enum + `!`-spelled producer shared by most tests.
const PRELUDE: &str = "
    enum MyError
      Nope
    end

    def parse(s: String) -> Int ! MyError
      if s == \"1\"
        1
      else
        fail MyError.Nope
      end
    end
";

fn with_prelude(body: &str) -> String {
    format!("{}\n{}", dedent(PRELUDE), dedent(body))
}

fn assert_ok_construction(expr: &Expr) {
    assert!(
        matches!(
            &expr.kind,
            ExprKind::EnumConstruction { variant, .. } if variant == "Ok"
        ),
        "expected a `Result.Ok` construction, got {:?}",
        expr.kind,
    );
}

/// The last expression of the package function `name`, which must
/// have the `Result` that the function returns.
fn result_tail<'a>(checked: &'a CheckedProgram, name: &str) -> &'a Expr {
    let tail = last_expr(function_body(checked, name));
    let signature = function_signature(checked, PACKAGE, &[name]);
    assert_eq!(tail.resolution, signature.return_type);
    tail
}

// Lift

#[test]
fn fallible_signature_lifts_to_result() {
    let checked = typecheck(&with_prelude("  parse(\"1\")"));
    let signature = function_signature(&checked, PACKAGE, &["parse"]);
    assert!(signature.declared_fallible);
    let expected = global_named(
        &checked,
        "Result",
        vec![int_type(&checked), package_leaf(&checked, "MyError")],
    );
    assert_eq!(signature.return_type, expected);
    // Callers see an ordinary `Result` value.
    assert_eq!(trailing_resolution(&checked), expected);
}

#[test]
fn explicit_result_spelling_is_not_fallible() {
    let source = "
        def wrapped() -> Result<Int, String>
          Result.Ok(1)
        end

          wrapped()
        ";
    let checked = typecheck(&dedent(source));
    let signature = function_signature(&checked, PACKAGE, &["wrapped"]);
    assert!(!signature.declared_fallible);
}

#[test]
fn fallible_union_error_lifts_into_result() {
    let source = "
        enum ParseError
          Bad
        end

        enum NetError
          Timeout
        end

        def combined() -> Int ! ParseError | NetError
          1
        end

          combined()
        ";
    let checked = typecheck(&dedent(source));
    let signature = function_signature(&checked, PACKAGE, &["combined"]);
    assert!(signature.declared_fallible);
}

/// The type of the first parameter of the package function `name`.
fn first_param_type(checked: &CheckedProgram, name: &str) -> ResolvedType {
    function_signature(checked, PACKAGE, &[name]).params[0]
        .ty
        .clone()
}

fn function_type(params: Vec<ResolvedType>, ret: ResolvedType) -> ResolvedType {
    ResolvedType::Anonymous(AnonymousKind::Function {
        params,
        ret: Box::new(ret),
    })
}

#[test]
fn function_type_error_lifts_to_result() {
    let source = "
        def short(f: (String -> Int ! MyError)) -> Int
          0
        end

        def long(f: (String -> Result<Int, MyError>)) -> Int
          0
        end

          short(&parse/1) + long(&parse/1)
        ";
    let checked = typecheck(&with_prelude(source));
    let result = global_named(
        &checked,
        "Result",
        vec![int_type(&checked), package_leaf(&checked, "MyError")],
    );
    let expected = function_type(vec![string_type(&checked)], result);
    assert_eq!(first_param_type(&checked, "short"), expected);
    assert_eq!(first_param_type(&checked, "long"), expected);
}

#[test]
fn function_type_with_only_an_error_lifts_to_result_of_unit() {
    let source = "
        def note(s: String) ! MyError
          if s == \"\"
            fail MyError.Nope
          end
        end

        def short(f: (String -> ! MyError)) -> Int
          0
        end

        def long(f: (String -> () ! MyError)) -> Int
          0
        end

          short(&note/1) + long(&note/1)
        ";
    let checked = typecheck(&with_prelude(source));
    let result = global_named(
        &checked,
        "Result",
        vec![unit_type(&checked), package_leaf(&checked, "MyError")],
    );
    let expected = function_type(vec![string_type(&checked)], result);
    assert_eq!(first_param_type(&checked, "short"), expected);
    assert_eq!(first_param_type(&checked, "long"), expected);
}

#[test]
fn function_type_union_error_lifts_into_result() {
    let source = "
        enum ParseError
          Bad
        end

        enum NetError
          Timeout
        end

        def short(f: (-> Int ! ParseError | NetError)) -> Int
          0
        end

        def long(f: (-> Result<Int, ParseError | NetError>)) -> Int
          0
        end

          0
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(
        first_param_type(&checked, "short"),
        first_param_type(&checked, "long"),
    );
}

#[test]
fn function_type_error_mismatch_is_diagnosed() {
    let source = "
        enum OtherError
          Bad
        end

        def run(f: (String -> Int ! OtherError)) -> Int
          0
        end

          run(&parse/1)
        ";
    assert_script_fails_with(
        &with_prelude(source),
        &[
            "expects `(String -> Result<Int, TestApp.OtherError>)`, got `(String -> Result<Int, \
             TestApp.MyError>)`",
        ],
    );
}

// Ok-wrapping

#[test]
fn trailing_expr_wraps_in_ok() {
    let checked = typecheck(&with_prelude("  parse(\"1\")"));
    // The trailing `if` is the return value. The arm that gives a
    // value wraps, and the `fail` arm stays a `return`.
    let ExprKind::If {
        then_body,
        else_body: Some(else_body),
        ..
    } = &result_tail(&checked, "parse").kind
    else {
        panic!("expected a trailing `if` with an `else`");
    };
    assert_ok_construction(last_expr(then_body));
    assert_err_return(else_body.last());
}

#[test]
fn explicit_return_wraps_in_ok() {
    let source = "
        enum MyError
          Nope
        end

        def double(n: Int) -> Int ! MyError
          return n * 2
        end

          double(2)
        ";
    let checked = typecheck(&dedent(source));
    let body = function_body(&checked, "double");
    let Some(Statement::Return {
        value: Some(value), ..
    }) = body.last()
    else {
        panic!("expected a trailing return");
    };
    assert_ok_construction(value);
}

#[test]
fn unit_success_appends_ok_unit_on_fall_off() {
    let source = "
        enum MyError
          Nope
        end

        def note() -> () ! MyError
          x = 1
        end

          note()
        ";
    let checked = typecheck(&dedent(source));
    let body = function_body(&checked, "note");
    assert_eq!(body.len(), 2, "expected an appended `Result.Ok(())`");
    let Some(Statement::Expr(appended)) = body.last() else {
        panic!("expected a trailing expression");
    };
    assert_ok_construction(appended);
    let ExprKind::EnumConstruction {
        data: EnumConstructionData::Tuple(payload),
        ..
    } = &appended.kind
    else {
        panic!("expected a tuple payload");
    };
    assert!(matches!(
        payload[0].kind,
        ExprKind::Literal {
            value: Literal::Unit
        }
    ));
}

#[test]
fn bare_error_signature_lifts_to_result_of_unit() {
    let source = "
        enum MyError
          Nope
        end

        def note(flag: Bool) ! MyError
          if not flag
            fail MyError.Nope
          end
        end

          note(true)
        ";
    let checked = typecheck(&dedent(source));
    let signature = function_signature(&checked, PACKAGE, &["note"]);
    assert!(signature.declared_fallible);
    let expected = global_named(
        &checked,
        "Result",
        vec![unit_type(&checked), package_leaf(&checked, "MyError")],
    );
    assert_eq!(signature.return_type, expected);
    // The body can fall off the end, so a `Result.Ok(())` appends.
    let body = function_body(&checked, "note");
    let Some(Statement::Expr(appended)) = body.last() else {
        panic!("expected a trailing expression");
    };
    assert_ok_construction(appended);
}

#[test]
fn bare_return_in_unit_success_wraps_ok_unit() {
    let source = "
        enum MyError
          Nope
        end

        def quit(flag: Bool) -> () ! MyError
          if flag
            return
          end
          x = 1
        end

          quit(true)
        ";
    let checked = typecheck(&dedent(source));
    let body = function_body(&checked, "quit");
    let Some(Statement::Expr(Expr {
        kind: ExprKind::If { then_body, .. },
        ..
    })) = body.first()
    else {
        panic!("expected a leading `if`");
    };
    let Some(Statement::Return {
        value: Some(value), ..
    }) = then_body.first()
    else {
        panic!("expected the bare return to gain a value");
    };
    assert_ok_construction(value);
}

// Desugars

#[test]
fn try_desugars_to_match_and_types_as_ok() {
    let source = "
        def caller() -> Int ! MyError
          n = try parse(\"1\")
          n + 1
        end

          caller()
        ";
    let checked = typecheck(&with_prelude(source));
    let body = function_body(&checked, "caller");
    let Some(Statement::Assignment { value, .. }) = body.first() else {
        panic!("expected the try binding");
    };
    assert!(
        matches!(value.kind, ExprKind::Match { .. }),
        "expected `try` to desugar to a match, got {:?}",
        value.kind,
    );
    assert_eq!(value.resolution, int_type(&checked));
}

#[test]
fn fail_desugars_to_return_err() {
    let source = "
        def boom() -> Int ! MyError
          fail MyError.Nope
        end

          boom()
        ";
    let checked = typecheck(&with_prelude(source));
    let body = function_body(&checked, "boom");
    let Some(Statement::Return {
        value: Some(value), ..
    }) = body.last()
    else {
        panic!("expected `fail` to desugar to a return");
    };
    assert!(
        matches!(
            &value.kind,
            ExprKind::EnumConstruction { variant, .. } if variant == "Err"
        ),
        "expected a `Result.Err` construction, got {:?}",
        value.kind,
    );
}

#[test]
fn try_and_fail_widen_errors_into_declared_union() {
    let source = "
        enum ParseError
          Bad
        end

        enum NetError
          Timeout
        end

        def fetch(ok: Bool) -> String ! NetError
          if not ok
            fail NetError.Timeout
          end
          \"1\"
        end

        def digit(s: String) -> Int ! ParseError
          if s == \"1\"
            1
          else
            fail ParseError.Bad
          end
        end

        def combined(ok: Bool) -> Int ! ParseError | NetError
          body = try fetch(ok)
          try digit(body)
        end

          combined(true)
        ";
    typecheck(&dedent(source));
}

#[test]
fn try_and_rescue_propagate_a_narrower_union() {
    // A `! A | B` callee flows through a `! A | B | C` caller. `try`
    // widens the callee's error union at the boundary, and a rescue
    // handler can `fail` the bound error for the same reason.
    let source = "
        enum ParseError
          Bad
        end

        enum NetError
          Timeout
        end

        enum AuthError
          Denied
        end

        def narrow(mode: Int) -> Int ! ParseError | NetError
          if mode == 1
            fail ParseError.Bad
          end

          if mode == 2
            fail NetError.Timeout
          end

          mode
        end

        def wide_try(mode: Int) -> Int ! ParseError | NetError | AuthError
          if mode == 3
            fail AuthError.Denied
          end

          try narrow(mode)
        end

        def wide_rescue(mode: Int) -> Int ! ParseError | NetError | AuthError
          narrow(mode) rescue e -> fail e end
        end

          wide_try(0)
          wide_rescue(0)
        ";
    typecheck(&dedent(source));
}

#[test]
fn rescue_types_as_subject_ok_type() {
    let checked = typecheck(&with_prelude("  parse(\"2\") rescue _ -> 0 end"));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
}

#[test]
fn rescue_binder_carries_the_error_type() {
    let source = "
        def describe(e: MyError) -> Int
          0
        end

          parse(\"2\") rescue e -> describe(e) end
        ";
    let checked = typecheck(&with_prelude(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
}

#[test]
fn rescue_handler_may_fail() {
    let source = "
        enum OtherError
          AlsoNope
        end

        def translated() -> Int ! OtherError
          parse(\"2\") rescue _ -> fail OtherError.AlsoNope end
        end

          translated()
        ";
    typecheck(&with_prelude(source));
}

#[test]
fn rescue_handler_may_return() {
    let source = "
        def or_zero() -> Int
          n = parse(\"2\") rescue _ -> return 0 end
          n + 1
        end

          or_zero()
        ";
    let checked = typecheck(&with_prelude(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
}

#[test]
fn rescue_handler_return_takes_the_success_type_of_a_fallible_function() {
    let source = "
        def or_zero() -> Int ! MyError
          n = parse(\"2\") rescue _ -> return 0 end
          n + 1
        end

          or_zero()
        ";
    typecheck(&with_prelude(source));
}

#[test]
fn rescue_handler_return_checks_against_the_function_return_type() {
    let source = "
        def or_zero() -> Int
          n = parse(\"2\") rescue _ -> return \"zero\" end
          n
        end

          or_zero()
        ";
    assert_script_fails_with(
        &with_prelude(source),
        &["return type mismatch. Expected `Int`, found `String`"],
    );
}

#[test]
fn rescue_handler_return_in_closure_leaves_the_closure() {
    // The function returns `String`. A `return 0` that left the
    // function would be a type error.
    let source = "
        def label() -> String
          read = fn (s: String) ->
            n = parse(s) rescue _ -> return 0 end
            n + 1
          end
          \"read #{read.apply(\"1\")}\"
        end

          label()
        ";
    let checked = typecheck(&with_prelude(source));
    assert_eq!(trailing_resolution(&checked), string_type(&checked));
}

#[test]
fn rescue_handler_may_break() {
    let source = "
        def count() -> Int
          total = 0
          while true
            n = parse(\"2\") rescue _ -> break end
            total = total + n
          end
          total
        end

          count()
        ";
    let checked = typecheck(&with_prelude(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
}

#[test]
fn rescue_block_handler_may_end_in_break() {
    let source = "
        def count() -> Int
          total = 0
          stops = 0
          while true
            n = parse(\"2\") rescue _ ->
              stops = stops + 1
              break
            end
            total = total + n
          end
          total + stops
        end

          count()
        ";
    let checked = typecheck(&with_prelude(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
}

#[test]
fn rescue_handler_break_outside_a_loop_is_rejected() {
    let source = "
        def caller() -> Int
          parse(\"2\") rescue _ -> break end
        end

          caller()
        ";
    assert_script_fails_with(&with_prelude(source), &["break outside of loop"]);
}

#[test]
fn rescue_block_handler_ends_in_the_success_type() {
    let source = "
        def describe(e: MyError) -> Int
          0
        end

          parse(\"2\") rescue e ->
            code = describe(e)
            code + 1
          end
        ";
    let checked = typecheck(&with_prelude(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
}

#[test]
fn rescue_block_handler_may_end_in_fail() {
    let source = "
        def checked() -> Int ! MyError
          n = parse(\"2\") rescue e ->
            seen = e
            fail seen
          end
          n + 1
        end

          checked()
        ";
    typecheck(&with_prelude(source));
}

#[test]
fn rescue_block_handler_type_mismatch_names_the_handler() {
    let source = "
        def caller() -> Int
          parse(\"2\") rescue _ ->
            label = \"zero\"
            label
          end
        end

          caller()
        ";
    assert_script_fails_with(
        &with_prelude(source),
        &["rescue arms have inconsistent types", "the rescue handler"],
    );
}

#[test]
fn rescue_empty_handler_takes_a_unit_subject() {
    let source = "
        def note(s: String) ! MyError
          if s == \"\"
            fail MyError.Nope
          end
        end

          note(\"a\") rescue _ -> end
        ";
    let checked = typecheck(&with_prelude(source));
    assert_eq!(trailing_resolution(&checked), unit_type(&checked));
}

#[test]
fn rescue_empty_handler_is_rejected_for_a_subject_with_a_value() {
    let source = "
        def caller() -> Int
          parse(\"2\") rescue _ -> end
        end

          caller()
        ";
    assert_script_fails_with(
        &with_prelude(source),
        &["rescue arms have inconsistent types", "got `Unit`"],
    );
}

#[test]
fn try_in_closure_targets_the_closure_channel() {
    // The enclosing function has no channel at all. The `try` and
    // `fail` inside the closure resolve against the closure's own
    // `Result` return type.
    let source = "
        def run() -> Int
          double = fn (n: Int) ->
            if n > 10
              fail MyError.Nope
            end
            v = try parse(\"1\")
            n * 2 + v
          end
          double.apply(3) rescue _ -> 0 end
        end

          run()
        ";
    typecheck(&with_prelude(source));
}

// Try forwarding

/// The forwarded shape: the bare subject call, with no `match`
/// desugar and no `Result.Ok` wrap.
fn assert_forwarded_call(expr: &Expr) {
    assert!(
        matches!(expr.kind, ExprKind::Call { .. }),
        "expected the forwarded subject call, got {:?}",
        expr.kind,
    );
}

#[test]
fn trailing_try_of_same_result_type_forwards() {
    let source = "
        def twice(s: String) -> Int ! MyError
          try parse(s)
        end

          twice(\"1\")
        ";
    let checked = typecheck(&with_prelude(source));
    assert_forwarded_call(result_tail(&checked, "twice"));
}

#[test]
fn explicit_return_try_of_same_result_type_forwards() {
    let source = "
        def twice(s: String) -> Int ! MyError
          if s == \"2\"
            return try parse(\"1\")
          end

          0
        end

          twice(\"1\")
        ";
    let checked = typecheck(&with_prelude(source));
    let body = function_body(&checked, "twice");
    let Some(Statement::Expr(Expr {
        kind: ExprKind::If { then_body, .. },
        ..
    })) = body.first()
    else {
        panic!("expected a leading `if`, got {:?}", body.first());
    };
    let Some(Statement::Return {
        value: Some(value), ..
    }) = then_body.last()
    else {
        panic!("expected a `return`, got {:?}", then_body.last());
    };
    assert_forwarded_call(value);
}

#[test]
fn trailing_try_of_unit_success_forwards_without_ok_unit() {
    let source = "
        def check(s: String) ! MyError
          try validate(s)
        end

        def validate(s: String) ! MyError
          if s != \"1\"
            fail MyError.Nope
          end
        end

          check(\"1\")
        ";
    let checked = typecheck(&with_prelude(source));
    let body = function_body(&checked, "check");
    assert_eq!(body.len(), 1, "no `Result.Ok(())` may be appended");
    assert_forwarded_call(result_tail(&checked, "check"));
}

#[test]
fn trailing_try_with_narrower_error_type_keeps_the_match() {
    let source = "
        enum NetError
          Timeout
        end

        def combined(s: String) -> Int ! MyError | NetError
          try parse(s)
        end

          combined(\"1\")
        ";
    let checked = typecheck(&with_prelude(source));
    let body = function_body(&checked, "combined");
    let Some(Statement::Expr(trailing)) = body.last() else {
        panic!("expected a trailing expression, got {:?}", body.last());
    };
    assert_ok_construction(trailing);
}

#[test]
fn non_trailing_try_is_not_forwarded() {
    let source = "
        def plus_one(s: String) -> Int ! MyError
          n = try parse(s)
          n + 1
        end

          plus_one(\"1\")
        ";
    let checked = typecheck(&with_prelude(source));
    let body = function_body(&checked, "plus_one");
    let Some(Statement::Assignment { value, .. }) = body.first() else {
        panic!("expected the try binding");
    };
    assert!(matches!(value.kind, ExprKind::Match { .. }));
}

// Tails

/// Typecheck the function `down(n: Int) -> Int ! MyError` with the
/// body `body`.
fn check_down(body: &str) -> CheckedProgram {
    let source = format!(
        "def down(n: Int) -> Int ! MyError\n{}\nend\n\ndown(3)\n",
        dedent(body),
    );
    typecheck(&with_prelude(&source))
}

/// The two arms of a tail. The first one wraps its value, and the
/// second one forwards the `Result` of its `try`.
fn assert_wraps_then_forwards(wraps: &Expr, forwards: &Expr) {
    assert_ok_construction(wraps);
    assert_forwarded_call(forwards);
}

#[test]
fn try_at_the_tail_of_an_if_arm_forwards() {
    let body = "
        if n == 0
          0
        else
          try down(n - 1)
        end
        ";
    let checked = check_down(body);
    let ExprKind::If {
        then_body,
        else_body: Some(else_body),
        ..
    } = &result_tail(&checked, "down").kind
    else {
        panic!("expected an `if` with an `else`");
    };
    assert_wraps_then_forwards(last_expr(then_body), last_expr(else_body));
}

#[test]
fn try_at_the_tail_of_a_cond_arm_forwards() {
    let body = "
        cond
          n == 0 -> 0
          else -> try down(n - 1)
        end
        ";
    let checked = check_down(body);
    let ExprKind::Cond {
        arms,
        else_body: Some(else_body),
    } = &result_tail(&checked, "down").kind
    else {
        panic!("expected a `cond` with an `else`");
    };
    assert_wraps_then_forwards(last_expr(&arms[0].body), last_expr(else_body));
}

#[test]
fn try_at_the_tail_of_a_match_arm_forwards() {
    let body = "
        match n
          0 -> 0
          _ -> try down(n - 1)
        end
        ";
    let checked = check_down(body);
    let ExprKind::Match { arms, .. } = &result_tail(&checked, "down").kind else {
        panic!("expected a `match`");
    };
    assert_wraps_then_forwards(last_expr(&arms[0].body), last_expr(&arms[1].body));
}

#[test]
fn try_at_the_tail_of_a_receive_arm_forwards() {
    let body = "
        receive
          envelope: (Int, Option<ReplyTo<Int>>) -> 0
        after 10
          try down(n - 1)
        end
        ";
    let checked = check_down(body);
    let ExprKind::Receive {
        arms, after_body, ..
    } = &result_tail(&checked, "down").kind
    else {
        panic!("expected a `receive`");
    };
    assert_wraps_then_forwards(last_expr(&arms[0].body), last_expr(after_body));
}

#[test]
fn try_in_a_ternary_arm_forwards() {
    let checked = check_down("n == 0 ? 0 : try down(n - 1)");
    let ExprKind::Ternary {
        then_expr,
        else_expr,
        ..
    } = &result_tail(&checked, "down").kind
    else {
        panic!("expected a ternary");
    };
    assert_wraps_then_forwards(then_expr, else_expr);
}

#[test]
fn try_at_a_tail_in_parentheses_forwards() {
    let checked = check_down("(n == 0 ? 0 : try down(n - 1))");
    let tail = result_tail(&checked, "down");
    let ExprKind::Group { expr: inner } = &tail.kind else {
        panic!("expected parentheses");
    };
    assert_eq!(inner.resolution, tail.resolution);
    let ExprKind::Ternary {
        then_expr,
        else_expr,
        ..
    } = &inner.kind
    else {
        panic!("expected a ternary");
    };
    assert_wraps_then_forwards(then_expr, else_expr);
}

#[test]
fn try_at_the_tail_of_a_nested_arm_forwards() {
    let body = "
        if n == 0
          0
        else
          match n
            1 -> 1
            _ -> try down(n - 1)
          end
        end
        ";
    let checked = check_down(body);
    let tail = result_tail(&checked, "down");
    let ExprKind::If {
        else_body: Some(else_body),
        ..
    } = &tail.kind
    else {
        panic!("expected an `if` with an `else`");
    };
    let nested = last_expr(else_body);
    assert_eq!(nested.resolution, tail.resolution);
    let ExprKind::Match { arms, .. } = &nested.kind else {
        panic!("expected a nested `match`");
    };
    assert_wraps_then_forwards(last_expr(&arms[0].body), last_expr(&arms[1].body));
}

#[test]
fn try_at_the_tail_of_a_rescue_handler_forwards() {
    let checked = check_down("parse(\"x\") rescue _ -> try down(n - 1) end");
    let ExprKind::Match { arms, .. } = &result_tail(&checked, "down").kind else {
        panic!("expected the `match` of a `rescue`");
    };
    assert_wraps_then_forwards(last_expr(&arms[0].body), last_expr(&arms[1].body));
}

#[test]
fn try_at_the_tail_of_a_returned_match_forwards() {
    let body = "
        return match n
          0 -> 0
          _ -> try down(n - 1)
        end
        ";
    let checked = check_down(body);
    let Some(Statement::Return {
        value: Some(value), ..
    }) = function_body(&checked, "down").last()
    else {
        panic!("expected a `return` with a value");
    };
    let signature = function_signature(&checked, PACKAGE, &["down"]);
    assert_eq!(value.resolution, signature.return_type);
    let ExprKind::Match { arms, .. } = &value.kind else {
        panic!("expected a `match`");
    };
    assert_wraps_then_forwards(last_expr(&arms[0].body), last_expr(&arms[1].body));
}

#[test]
fn try_with_narrower_error_type_at_a_tail_keeps_the_match() {
    let source = "
        enum NetError
          Timeout
        end

        def combined(n: Int) -> Int ! MyError | NetError
          n == 0 ? 0 : try parse(\"1\")
        end

          combined(1)
        ";
    let checked = typecheck(&with_prelude(source));
    let ExprKind::Ternary { else_expr, .. } = &result_tail(&checked, "combined").kind else {
        panic!("expected a ternary");
    };
    assert_ok_construction(else_expr);
    let ExprKind::EnumConstruction {
        data: EnumConstructionData::Tuple(payload),
        ..
    } = &else_expr.kind
    else {
        panic!("expected a tuple payload");
    };
    assert!(matches!(payload[0].kind, ExprKind::Match { .. }));
}

#[test]
fn widening_of_a_tail_with_arms_moves_to_each_arm() {
    let source = "
        def wide(flag: Bool, a: Int8, b: Int8) -> Int ! MyError
          flag ? a : b
        end

          wide(true, 1, 2)
        ";
    let checked = typecheck(&with_prelude(source));
    let tail = result_tail(&checked, "wide");
    assert_eq!(tail.coercion, None);
    let ExprKind::Ternary {
        then_expr,
        else_expr,
        ..
    } = &tail.kind
    else {
        panic!("expected a ternary");
    };
    let widen_to_int = Some(Coercion::NumericWiden(int_type(&checked)));
    for arm in [then_expr, else_expr] {
        let ExprKind::EnumConstruction {
            data: EnumConstructionData::Tuple(payload),
            ..
        } = &arm.kind
        else {
            panic!("expected a `Result.Ok` construction, got {:?}", arm.kind);
        };
        assert_eq!(payload[0].coercion, widen_to_int);
    }
}

/// Typecheck the function `drain(n: Int) ! MyError` with the body
/// `body`.
fn check_drain(body: &str) -> CheckedProgram {
    let source = format!(
        "def drain(n: Int) ! MyError\n{}\nend\n\ndrain(3)\n",
        dedent(body),
    );
    typecheck(&with_prelude(&source))
}

fn assert_ok_unit(expr: &Expr) {
    let ExprKind::EnumConstruction {
        variant,
        data: EnumConstructionData::Tuple(payload),
        ..
    } = &expr.kind
    else {
        panic!("expected a `Result.Ok` construction, got {:?}", expr.kind);
    };
    assert_eq!(*variant, "Ok");
    assert!(matches!(
        payload[0].kind,
        ExprKind::Literal {
            value: Literal::Unit
        }
    ));
}

#[test]
fn unit_success_gets_ok_unit_at_the_end_of_each_arm_body() {
    let body = "
        if n == 0
          IO.puts(\"done\")
        else
          try drain(n - 1)
        end
        ";
    let checked = check_drain(body);
    assert_eq!(function_body(&checked, "drain").len(), 1);
    let ExprKind::If {
        then_body,
        else_body: Some(else_body),
        ..
    } = &result_tail(&checked, "drain").kind
    else {
        panic!("expected an `if` with an `else`");
    };
    assert_eq!(then_body.len(), 2, "expected an appended `Result.Ok(())`");
    assert_ok_unit(last_expr(then_body));
    assert_eq!(else_body.len(), 1, "no `Result.Ok(())` may be appended");
    assert_forwarded_call(last_expr(else_body));
}

#[test]
fn unit_success_wraps_each_arm_of_a_unit_ternary() {
    let checked = check_drain("n == 0 ? () : try drain(n - 1)");
    assert_eq!(function_body(&checked, "drain").len(), 1);
    let ExprKind::Ternary {
        then_expr,
        else_expr,
        ..
    } = &result_tail(&checked, "drain").kind
    else {
        panic!("expected a ternary");
    };
    assert_ok_unit(then_expr);
    assert_forwarded_call(else_expr);
}

#[test]
fn unit_success_keeps_a_last_value_that_is_not_unit() {
    // The function discards the value of the ternary, so the ternary
    // stays as it is and `Result.Ok(())` goes after it.
    let checked = check_drain("n == 0 ? 1 : 2");
    let body = function_body(&checked, "drain");
    assert_eq!(body.len(), 2, "expected an appended `Result.Ok(())`");
    assert!(matches!(
        body[0],
        Statement::Expr(Expr {
            kind: ExprKind::Ternary { .. },
            ..
        })
    ));
    assert_ok_unit(last_expr(body));
}

// Diagnostics

#[test]
fn try_without_channel_is_rejected() {
    let source = "
        def caller() -> Int
          try parse(\"1\")
        end

          caller()
        ";
    assert_fails_with_hint(
        &with_prelude(source),
        "`try` needs an error channel",
        "-> T ! E",
    );
}

#[test]
fn try_on_non_result_is_rejected() {
    let source = "
        def caller() -> Int ! MyError
          try 42
        end

          caller()
        ";
    assert_fails_with_hint(
        &with_prelude(source),
        "`try` needs a `Result` subject",
        "fallible expression",
    );
}

#[test]
fn try_on_option_hints_or_err() {
    let source = "
        def caller(o: Option<Int>) -> Int ! MyError
          try o
        end

          caller(Option.Some(1))
        ";
    assert_fails_with_hint(
        &with_prelude(source),
        "`try` needs a `Result` subject",
        ".or_err(error)",
    );
}

#[test]
fn fail_without_channel_is_rejected() {
    let source = "
        def caller() -> Int
          fail MyError.Nope
        end

          caller()
        ";
    assert_fails_with_hint(
        &with_prelude(source),
        "`fail` needs an error channel",
        "-> T ! E",
    );
}

#[test]
fn fail_that_does_not_widen_is_rejected() {
    let source = "
        enum OtherError
          AlsoNope
        end

        def caller() -> Int ! MyError
          fail OtherError.AlsoNope
        end

          caller()
        ";
    assert_fails_with_hint(
        &with_prelude(source),
        "declares error type",
        "widen the declared error union",
    );
}

#[test]
fn embedded_fail_is_rejected() {
    let source = "
        def caller(flag: Bool) -> Int ! MyError
          flag ? 1 : fail MyError.Nope
        end

          caller(true)
        ";
    assert_fails_with_hint(
        &with_prelude(source),
        "cannot be embedded in a larger expression",
        "anywhere `return` does",
    );
}

#[test]
fn rescue_on_non_result_is_rejected() {
    let source = "
        def caller() -> Int
          42 rescue _ -> 0 end
        end

          caller()
        ";
    assert_fails_with_hint(
        &with_prelude(source),
        "`rescue` needs a `Result` subject",
        "fallible expression",
    );
}

#[test]
fn rescue_handler_type_mismatch_names_the_handler() {
    let source = "
        def caller() -> String
          parse(\"2\") rescue _ -> \"zero\" end
        end

          caller()
        ";
    assert_script_fails_with(
        &with_prelude(source),
        &["rescue arms have inconsistent types", "the rescue handler"],
    );
}

#[test]
fn hand_wrapped_return_gets_auto_wrap_hint() {
    let source = "
        def caller() -> Int ! MyError
          return Result.Ok(5)
        end

          caller()
        ";
    assert_fails_with_hint(
        &with_prelude(source),
        "return type mismatch",
        "wraps success values in `Result.Ok` automatically",
    );
}

#[test]
fn hand_wrapped_trailing_gets_auto_wrap_hint() {
    let source = "
        def caller() -> Int ! MyError
          Result.Ok(5)
        end

          caller()
        ";
    assert_fails_with_hint(
        &with_prelude(source),
        "return type mismatch",
        "wraps success values in `Result.Ok` automatically",
    );
}

// A closure that states no return type

/// A second error enum with a producer, and two functions that take
/// a closure. `run` names the `Result`, and `attempt` leaves both
/// types to the call.
const CLOSURE_PRELUDE: &str = "
    enum OtherError
      AlsoNope
    end

    def fetch(n: Int) -> Int ! OtherError
      if n > 10
        fail OtherError.AlsoNope
      end

      n
    end

    def run(f: (Int -> Int ! MyError)) -> Int
      f.apply(1) rescue _ -> 0 end
    end

    def plain(f: (Int -> Int)) -> Int
      f.apply(1)
    end

    def attempt<T, E>(f: (Int -> T ! E)) -> T ! E
      try f.apply(1)
    end
";

fn with_closure_prelude(body: &str) -> String {
    format!("{}\n{}", with_prelude(CLOSURE_PRELUDE), dedent(body))
}

const WRAP_HINT: &str = "a closure that uses `try` or `fail` wraps its success value in \
                         `Result.Ok`, so end in the plain value, or add `try` to forward a \
                         `Result`";
const REFUSED_HINT: &str = "that type has no `!`, so the closure cannot fail. Handle the error \
                            in the body with `rescue`";
const PLAIN_VALUE_HINT: &str = "a closure that uses neither `try` nor `fail` returns its last \
                                expression as written, so wrap the value in `Result.Ok(...)`";

/// The hint for a closure body with more than one error type.
/// `annotation` is the text from the function type to the end.
fn union_hint(annotation: &str) -> String {
    format!(
        "a closure takes its error type from its first `try` or `fail`. To fail with more \
         than one type, annotate the binding, as in `name: {annotation}"
    )
}

/// Typecheck `source` expecting exactly one diagnostic, and compare
/// its message and its hint with the full text.
fn assert_one_diagnostic(source: &str, message: &str, hint: &str) {
    let failure = typecheck_fail(source);
    let [diagnostic] = failure.diagnostics.as_slice() else {
        panic!("expected one diagnostic, got: {:#?}", failure.diagnostics);
    };
    assert_eq!(diagnostic.message, message);
    assert_eq!(diagnostic.hint.as_deref(), Some(hint));
}

fn result_of(checked: &CheckedProgram, ok: ResolvedType, error: &str) -> ResolvedType {
    global_named(checked, "Result", vec![ok, package_leaf(checked, error)])
}

/// The body of the block closure that statement `index` of the
/// script binds.
fn bound_closure_body(checked: &CheckedProgram, index: usize) -> &[Statement] {
    let Statement::Assignment { value, .. } = &script_body(checked)[index] else {
        panic!("expected a binding at statement {index}");
    };
    let ExprKind::Closure { body, .. } = &value.kind else {
        panic!("expected a block closure, got {:?}", value.kind);
    };
    body
}

/// The body of the short closure that is the first argument of the
/// call in the last statement of the script.
fn short_closure_argument(checked: &CheckedProgram) -> &Expr {
    let ExprKind::Call { args, .. } = &trailing_expr(checked).kind else {
        panic!("expected a call, got {:?}", trailing_expr(checked).kind);
    };
    let ExprKind::ShortClosure { body, .. } = &args[0].value.kind else {
        panic!("expected a short closure, got {:?}", args[0].value.kind);
    };
    body
}

fn assert_err_return(statement: Option<&Statement>) {
    let Some(Statement::Return {
        value: Some(value), ..
    }) = statement
    else {
        panic!("expected a `return`, got {statement:?}");
    };
    assert!(
        matches!(
            &value.kind,
            ExprKind::EnumConstruction { variant, .. } if variant == "Err"
        ),
        "expected a `Result.Err` construction, got {:?}",
        value.kind,
    );
}

// The destination gives the channel

#[test]
fn block_closure_takes_its_channel_from_an_annotated_binding() {
    let source = "
        f: (Int -> Int ! MyError) = fn n ->
          v = try parse(\"1\")
          v + n
        end
        f
        ";
    let checked = typecheck(&with_closure_prelude(source));
    assert_eq!(
        trailing_resolution(&checked),
        function_type(
            vec![int_type(&checked)],
            result_of(&checked, int_type(&checked), "MyError"),
        ),
    );
    let body = bound_closure_body(&checked, 0);
    assert_ok_construction(last_expr(body));
}

#[test]
fn block_closure_argument_takes_its_channel_from_the_parameter() {
    let source = "
        run(fn n ->
          if n > 10
            fail MyError.Nope
          end

          if n == 0
            return 5
          end

          try parse(\"1\")
        end)
        ";
    let checked = typecheck(&with_closure_prelude(source));
    let ExprKind::Call { args, .. } = &trailing_expr(&checked).kind else {
        panic!("expected a call");
    };
    let ExprKind::Closure { body, .. } = &args[0].value.kind else {
        panic!("expected a block closure");
    };
    let [
        Statement::Expr(Expr {
            kind: ExprKind::If {
                then_body: fails, ..
            },
            ..
        }),
        Statement::Expr(Expr {
            kind: ExprKind::If {
                then_body: returns, ..
            },
            ..
        }),
        forwarded,
    ] = body.as_slice()
    else {
        panic!("expected two `if` statements and a last statement, got {body:?}");
    };
    assert_err_return(fails.last());
    let Some(Statement::Return {
        value: Some(value), ..
    }) = returns.last()
    else {
        panic!("expected a `return`");
    };
    assert_ok_construction(value);
    // The last `try` has the `Result` of the destination, so it
    // forwards as in a `!` function.
    let Statement::Expr(forwarded) = forwarded else {
        panic!("expected a last expression, got {forwarded:?}");
    };
    assert_forwarded_call(forwarded);
}

#[test]
fn short_closure_takes_its_channel_from_the_parameter() {
    let checked = typecheck(&with_closure_prelude("run(n -> (try parse(\"1\")) + n)"));
    assert_ok_construction(short_closure_argument(&checked));
}

#[test]
fn short_closure_try_forwards_the_result_of_the_destination() {
    let checked = typecheck(&with_closure_prelude("run(n -> try parse(\"1\"))"));
    let body = short_closure_argument(&checked);
    assert!(
        matches!(body.kind, ExprKind::Call { .. }),
        "expected the forwarded subject call, got {:?}",
        body.kind,
    );
}

#[test]
fn closure_with_a_unit_success_gets_ok_unit_on_fall_off() {
    let source = "
        f: (Int -> () ! MyError) = fn n ->
          v = try parse(\"1\")
        end
        f
        ";
    let checked = typecheck(&with_closure_prelude(source));
    let body = bound_closure_body(&checked, 0);
    assert_eq!(body.len(), 2, "expected an appended `Result.Ok(())`");
    assert_ok_construction(last_expr(body));
}

#[test]
fn closure_fails_with_each_type_of_a_union_in_its_destination() {
    let source = "
        f: (Int -> Int ! MyError | OtherError) = fn n ->
          v = try parse(\"1\")
          w = try fetch(n)
          v + w
        end
        f
        ";
    typecheck(&with_closure_prelude(source));
}

#[test]
fn closure_without_try_or_fail_treats_a_result_as_data() {
    // The destination names a `Result`, and the body has no `try` or
    // `fail`. The closure has no channel, so it gives the `Result`
    // as a value.
    let source = "
        run(fn n -> parse(\"1\") end)
        run(n -> Result.Ok(n))
        ";
    typecheck(&with_closure_prelude(source));
    assert_script_fails_with(
        &with_closure_prelude("run(n -> n + 1)"),
        &["argument `f` to"],
    );
}

#[test]
fn plain_value_where_a_result_is_expected_gets_a_hint() {
    let expected = format!("(Int -> Result<Int, {PACKAGE}.MyError>)");
    assert_one_diagnostic(
        &with_closure_prelude("run(n -> n + 1)"),
        &format!("argument `f` to `{PACKAGE}.run` expects `{expected}`, got `(Int -> Int)`"),
        PLAIN_VALUE_HINT,
    );
    let field = "
        struct Command
          run: (Int -> Int ! MyError)
        end

        Command{run: fn n -> n + 1 end}
        ";
    assert_one_diagnostic(
        &with_closure_prelude(field),
        &format!("field `run` of `{PACKAGE}.Command` expects `{expected}`, got `(Int -> Int)`"),
        PLAIN_VALUE_HINT,
    );
}

#[test]
fn value_that_is_no_closure_gets_no_plain_value_hint() {
    let source = "
        def next(n: Int) -> Int
          n + 1
        end

        run(&next/1)
        ";
    let failure = typecheck_fail(&with_closure_prelude(source));
    let [diagnostic] = failure.diagnostics.as_slice() else {
        panic!("expected one diagnostic, got: {:#?}", failure.diagnostics);
    };
    assert_eq!(diagnostic.hint, None);
}

#[test]
fn error_that_does_not_fit_the_destination_is_rejected() {
    let source = "
        f: (Int -> Int ! MyError) = fn n ->
          v = try fetch(n)
          v + 1
        end
        ";
    assert_one_diagnostic(
        &with_closure_prelude(source),
        &format!(
            "`try` propagates `{PACKAGE}.OtherError`, but the closure fails with \
             `{PACKAGE}.MyError`"
        ),
        "a closure takes its error type from the place it goes. Widen the error type there \
         to include this type, or rescue it into that type",
    );
}

#[test]
fn result_at_the_end_of_a_destination_channel_is_rejected() {
    let block = "
        f: (Int -> Int ! MyError) = fn n ->
          v = try parse(\"1\")
          Result.Ok(v + n)
        end
        ";
    let message =
        format!("return type mismatch. Expected `Int`, found `Result<Int, {PACKAGE}.MyError>`");
    assert_one_diagnostic(&with_closure_prelude(block), &message, WRAP_HINT);
    let short = "run(n -> Result.Ok((try parse(\"1\")) + n))";
    assert_one_diagnostic(&with_closure_prelude(short), &message, WRAP_HINT);
}

// The destination has no `!`

#[test]
fn block_closure_cannot_fail_where_the_destination_has_no_channel() {
    // One error for the closure. The second `try`, the `fail`, and
    // the call stay quiet.
    let source = "
        plain(fn n ->
          v = try parse(\"1\")
          w = try fetch(n)
          if v > w
            fail MyError.Nope
          end

          v + w
        end)
        ";
    assert_one_diagnostic(
        &with_closure_prelude(source),
        "`try` needs an error channel, and this closure goes where `(Int -> Int)` is expected",
        REFUSED_HINT,
    );
}

#[test]
fn fail_names_itself_where_the_destination_has_no_channel() {
    let source = "
        f: (Int -> Int) = fn n ->
          if n > 10
            fail MyError.Nope
          end

          n
        end
        ";
    assert_one_diagnostic(
        &with_closure_prelude(source),
        "`fail` needs an error channel, and this closure goes where `(Int -> Int)` is expected",
        REFUSED_HINT,
    );
}

#[test]
fn short_closure_cannot_fail_where_the_destination_has_no_channel() {
    assert_one_diagnostic(
        &with_closure_prelude("plain(n -> try parse(\"1\"))"),
        "`try` needs an error channel, and this closure goes where `(Int -> Int)` is expected",
        REFUSED_HINT,
    );
}

// The body gives the channel

#[test]
fn closure_takes_its_error_type_from_its_first_try() {
    let source = "
        f = fn (n: Int) ->
          v = try parse(\"1\")
          v + n
        end
        f
        ";
    let checked = typecheck(&with_closure_prelude(source));
    assert_eq!(
        trailing_resolution(&checked),
        function_type(
            vec![int_type(&checked)],
            result_of(&checked, int_type(&checked), "MyError"),
        ),
    );
    let body = bound_closure_body(&checked, 0);
    assert_ok_construction(last_expr(body));
}

#[test]
fn closure_takes_its_error_type_from_its_first_fail() {
    let source = "
        f = fn (n: Int) ->
          if n > 10
            fail MyError.Nope
          end

          if n == 0
            return \"zero\"
          end

          \"some\"
        end
        f
        ";
    let checked = typecheck(&with_closure_prelude(source));
    assert_eq!(
        trailing_resolution(&checked),
        function_type(
            vec![int_type(&checked)],
            result_of(&checked, string_type(&checked), "MyError"),
        ),
    );
    let [
        Statement::Expr(Expr {
            kind: ExprKind::If {
                then_body: fails, ..
            },
            ..
        }),
        Statement::Expr(Expr {
            kind: ExprKind::If {
                then_body: returns, ..
            },
            ..
        }),
        Statement::Expr(last),
    ] = bound_closure_body(&checked, 0)
    else {
        panic!("expected two `if` statements and a last expression");
    };
    assert_err_return(fails.last());
    let Some(Statement::Return {
        value: Some(value), ..
    }) = returns.last()
    else {
        panic!("expected a `return`");
    };
    assert_ok_construction(value);
    assert_ok_construction(last);
}

#[test]
fn closure_with_a_channel_from_its_body_forwards_a_try_at_a_tail() {
    let source = "
        f = fn (n: Int) ->
          if n == 0
            0
          else
            try parse(\"1\")
          end
        end
        f
        ";
    let checked = typecheck(&with_closure_prelude(source));
    let result = result_of(&checked, int_type(&checked), "MyError");
    let tail = last_expr(bound_closure_body(&checked, 0));
    assert_eq!(tail.resolution, result);
    let ExprKind::If {
        then_body,
        else_body: Some(else_body),
        ..
    } = &tail.kind
    else {
        panic!("expected an `if` with an `else`");
    };
    assert_wraps_then_forwards(last_expr(then_body), last_expr(else_body));
}

#[test]
fn closure_that_ends_in_a_unit_value_succeeds_with_unit() {
    let source = "
        f = fn (n: Int) ->
          if n > 10
            fail MyError.Nope
          end
        end
        g = fn (n: Int) ->
          v = try parse(\"1\")
          w = v + n
        end
        f
        ";
    let checked = typecheck(&with_closure_prelude(source));
    let expected = function_type(
        vec![int_type(&checked)],
        result_of(&checked, unit_type(&checked), "MyError"),
    );
    assert_eq!(trailing_resolution(&checked), expected);
    // A last expression of unit wraps in place. A last statement
    // that is no expression gets `Result.Ok(())` after it.
    let f = bound_closure_body(&checked, 0);
    assert_eq!(f.len(), 1);
    assert_ok_construction(last_expr(f));
    let g = bound_closure_body(&checked, 1);
    assert_eq!(g.len(), 3);
    assert_ok_construction(last_expr(g));
}

#[test]
fn closure_that_only_fails_succeeds_with_never() {
    let source = "
        f = fn (n: Int) ->
          fail MyError.Nope
        end
        f
        ";
    let checked = typecheck(&with_closure_prelude(source));
    assert_eq!(
        trailing_resolution(&checked),
        function_type(
            vec![int_type(&checked)],
            result_of(&checked, never_type(&checked), "MyError"),
        ),
    );
    assert_err_return(bound_closure_body(&checked, 0).last());
}

#[test]
fn closure_gives_both_types_to_a_generic_destination() {
    let expected = |checked: &CheckedProgram| result_of(checked, int_type(checked), "MyError");
    let short = typecheck(&with_closure_prelude(
        "attempt(n -> (try parse(\"1\")) + n)",
    ));
    assert_eq!(trailing_resolution(&short), expected(&short));
    let block = "
        attempt(fn n ->
          if n > 10
            fail MyError.Nope
          end

          n
        end)
        ";
    let block = typecheck(&with_closure_prelude(block));
    assert_eq!(trailing_resolution(&block), expected(&block));
}

#[test]
fn nested_closure_has_its_own_channel() {
    // The `try` of `inner` gives `inner` a channel and leaves `outer`
    // with none. The `try` of `both` is its own.
    let source = "
        outer = fn (n: Int) ->
          inner = fn (s: String) ->
            try parse(s)
          end
          inner.apply(\"1\") rescue _ -> n end
        end
        both = fn (n: Int) ->
          inner = fn (m: Int) ->
            try fetch(m)
          end
          v = try parse(\"1\")
          v + (inner.apply(n) rescue _ -> 0 end)
        end
        outer.apply(1) + (both.apply(1) rescue _ -> 0 end)
        ";
    let checked = typecheck(&with_closure_prelude(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
}

#[test]
fn later_error_that_does_not_fit_the_first_is_rejected() {
    let hint = union_hint(&format!(
        "(Int -> Int ! {PACKAGE}.MyError | {PACKAGE}.OtherError) = fn ...`"
    ));
    let by_try = "
        f = fn (n: Int) ->
          v = try parse(\"1\")
          w = try fetch(n)
          v + w
        end
        ";
    assert_one_diagnostic(
        &with_closure_prelude(by_try),
        &format!(
            "`try` propagates `{PACKAGE}.OtherError`, but the closure fails with \
             `{PACKAGE}.MyError`"
        ),
        &hint,
    );
    let by_fail = "
        f = fn (n: Int) ->
          v = try fetch(n)
          if v > 10
            fail MyError.Nope
          end

          v
        end
        ";
    assert_one_diagnostic(
        &with_closure_prelude(by_fail),
        &format!(
            "`fail` sends `{PACKAGE}.MyError`, but the closure fails with \
             `{PACKAGE}.OtherError`"
        ),
        &hint,
    );
}

#[test]
fn each_error_type_of_the_body_is_in_one_hint() {
    // The second and the third error type do not fit the first. The
    // one error is at the second, and its hint names all three.
    let source = "
        f = fn (n: Int) ->
          if n > 3
            fail \"text\"
          end

          v = try parse(\"1\")
          w = try fetch(n)
          v + w
        end
        ";
    assert_one_diagnostic(
        &with_closure_prelude(source),
        &format!("`try` propagates `{PACKAGE}.MyError`, but the closure fails with `String`"),
        &union_hint(&format!(
            "(Int -> Int ! String | {PACKAGE}.MyError | {PACKAGE}.OtherError) = fn ...`"
        )),
    );
}

#[test]
fn union_hint_follows_the_success_type_of_the_body() {
    let errors = format!("{PACKAGE}.MyError | {PACKAGE}.OtherError");
    let message = format!(
        "`try` propagates `{PACKAGE}.OtherError`, but the closure fails with `{PACKAGE}.MyError`"
    );
    let unit = "
        f = fn (n: Int) ->
          v = try parse(\"1\")
          w = try fetch(n)
        end
        ";
    assert_one_diagnostic(
        &with_closure_prelude(unit),
        &message,
        &union_hint(&format!("(Int -> ! {errors}) = fn ...`")),
    );
    let no_value = "
        f = fn (n: Int) ->
          v = try parse(\"1\")
          w = try fetch(n)
          fail MyError.Nope
        end
        ";
    assert_one_diagnostic(
        &with_closure_prelude(no_value),
        &message,
        &union_hint(&format!(
            "(Int -> T ! {errors}) = fn ...`, where `T` is the success type"
        )),
    );
}

#[test]
fn result_at_the_end_of_a_channel_from_the_body_is_rejected() {
    let message = format!(
        "a closure that uses `try` or `fail` ends in the plain value, found \
         `Result<Int, {PACKAGE}.MyError>`"
    );
    let hand_written = "
        f = fn (n: Int) ->
          v = try parse(\"1\")
          Result.Ok(v + n)
        end
        ";
    assert_one_diagnostic(&with_closure_prelude(hand_written), &message, WRAP_HINT);
    let call = "
        f = fn (n: Int) ->
          v = try parse(\"1\")
          parse(\"2\")
        end
        ";
    assert_one_diagnostic(&with_closure_prelude(call), &message, WRAP_HINT);
    let returned = "
        f = fn (n: Int) ->
          v = try parse(\"1\")
          if v > n
            return Result.Ok(v)
          end

          n
        end
        ";
    assert_one_diagnostic(&with_closure_prelude(returned), &message, WRAP_HINT);
}

#[test]
fn result_before_the_first_try_is_rejected_without_its_type() {
    let source = "
        f = fn (n: Int) ->
          if n == 0
            return Result.Ok(5)
          end

          try parse(\"1\")
        end
        ";
    assert_one_diagnostic(
        &with_closure_prelude(source),
        "a closure that uses `try` or `fail` ends in the plain value, found a `Result`",
        WRAP_HINT,
    );
}
