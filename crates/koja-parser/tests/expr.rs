//! Pratt-precedence and prefix-dispatch coverage for the expression
//! parser. Pins:
//!
//! - associativity for `+`/`-`, `*`/`/`/`%`, `==`/`!=`/`<`/`>`/`<=`/`>=`,
//!   `and`/`or`, and the `?:` ternary
//! - the precedence ladder: postfix > unary/`try` > mul > add > cmp >
//!   and > or > ternary > `rescue` > short-closure arrow
//! - postfix forms (field access, method call, call, ternary)
//! - the `expr -> expr` short-closure shape and its single-param /
//!   wildcard / parenthesized variants, and the `(a, b) -> expr`
//!   parameter list with optional types
//! - the error-channel forms `try expr`, `fail expr`, and
//!   `expr rescue e -> handler`

use koja_ast::ast::{
    BinOp, ClosureParam, EnumConstructionData, Expr, ExprKind, Item, Literal, Statement, TypeExpr,
    UnaryOp,
};
use koja_ast::identifier::Resolution;

mod common;

use common::{first_function_expr, first_script_expr};

fn is_binop(expr: &Expr, expected_op: BinOp) -> bool {
    matches!(expr.kind, ExprKind::Binary { op, .. } if op == expected_op)
}

fn first_call_argument(source: &str) -> Expr {
    let expr = first_script_expr(source);
    let ExprKind::Call { args, .. } = expr.kind else {
        panic!("expected call, got {expr:?}");
    };
    args.into_iter().next().expect("call argument").value
}

#[test]
fn named_function_references_carry_path_and_arity() {
    let cases = [
        ("&name/2", vec!["name"], 2),
        ("&Package.name/1", vec!["Package", "name"], 1),
        ("&Type.function/3", vec!["Type", "function"], 3),
    ];

    for (source, expected_path, expected_arity) in cases {
        let expr = first_script_expr(source);
        let ExprKind::NamedFunctionReference {
            path,
            arity,
            target,
        } = expr.kind
        else {
            panic!("expected named function reference, got {expr:?}");
        };
        assert_eq!(path, expected_path);
        assert_eq!(arity, expected_arity);
        assert_eq!(target, Resolution::Unresolved);
    }
}

// ---- Arithmetic precedence ----

#[test]
fn mul_binds_tighter_than_add() {
    let expr = first_script_expr("1 + 2 * 3");
    let ExprKind::Binary {
        op, left, right, ..
    } = &expr.kind
    else {
        panic!("expected Binary, got {expr:?}");
    };
    assert_eq!(*op, BinOp::Add);
    assert!(matches!(left.kind, ExprKind::Literal { .. }));
    assert!(is_binop(right, BinOp::Mul));
}

#[test]
fn sub_and_div_precedence() {
    let expr = first_script_expr("a - b / c");
    let ExprKind::Binary { op, right, .. } = &expr.kind else {
        panic!("expected Binary, got {expr:?}");
    };
    assert_eq!(*op, BinOp::Sub);
    assert!(is_binop(right, BinOp::Div));
}

#[test]
fn left_associativity_add() {
    let expr = first_script_expr("1 + 2 + 3");
    let ExprKind::Binary { op, left, .. } = &expr.kind else {
        panic!("expected Binary, got {expr:?}");
    };
    assert_eq!(*op, BinOp::Add);
    assert!(is_binop(left, BinOp::Add));
}

// ---- Comparison ----

#[test]
fn comparison_parses() {
    let expr = first_script_expr("a == b");
    assert!(is_binop(&expr, BinOp::Eq));

    let expr2 = first_script_expr("x != y");
    assert!(is_binop(&expr2, BinOp::NotEq));

    let expr3 = first_script_expr("a < b");
    assert!(is_binop(&expr3, BinOp::Lt));
}

#[test]
fn comparison_lower_than_arithmetic() {
    let expr = first_script_expr("a + 1 == b * 2");
    let ExprKind::Binary {
        op, left, right, ..
    } = &expr.kind
    else {
        panic!("expected Binary, got {expr:?}");
    };
    assert_eq!(*op, BinOp::Eq);
    assert!(is_binop(left, BinOp::Add));
    assert!(is_binop(right, BinOp::Mul));
}

// ---- Logical operators ----

#[test]
fn and_binds_tighter_than_or() {
    let expr = first_script_expr("a or b and c");
    let ExprKind::Binary { op, right, .. } = &expr.kind else {
        panic!("expected Binary, got {expr:?}");
    };
    assert_eq!(*op, BinOp::Or);
    assert!(is_binop(right, BinOp::And));
}

#[test]
fn logical_lower_than_comparison() {
    let expr = first_script_expr("x > 0 and y < 10");
    let ExprKind::Binary {
        op, left, right, ..
    } = &expr.kind
    else {
        panic!("expected Binary, got {expr:?}");
    };
    assert_eq!(*op, BinOp::And);
    assert!(is_binop(left, BinOp::Gt));
    assert!(is_binop(right, BinOp::Lt));
}

// ---- Unary ----

#[test]
fn unary_neg() {
    let expr = first_script_expr("-x");
    let ExprKind::Unary { op, .. } = &expr.kind else {
        panic!("expected Unary, got {expr:?}");
    };
    assert_eq!(*op, UnaryOp::Neg);
}

#[test]
fn unary_binds_tighter_than_binary() {
    let expr = first_script_expr("-a + b");
    let ExprKind::Binary { op, left, .. } = &expr.kind else {
        panic!("expected Binary, got {expr:?}");
    };
    assert_eq!(*op, BinOp::Add);
    assert!(matches!(
        left.kind,
        ExprKind::Unary {
            op: UnaryOp::Neg,
            ..
        }
    ));
}

// ---- Ternary ----

#[test]
fn ternary_parses() {
    let expr = first_script_expr("x ? 1 : 0");
    assert!(matches!(expr.kind, ExprKind::Ternary { .. }));
}

#[test]
fn ternary_lower_than_comparison() {
    let expr = first_script_expr("a > b ? 1 : 0");
    let ExprKind::Ternary { condition, .. } = &expr.kind else {
        panic!("expected Ternary, got {expr:?}");
    };
    assert!(is_binop(condition, BinOp::Gt));
}

// ---- Field access and method call ----

#[test]
fn field_access() {
    let expr = first_script_expr("point.x");
    let ExprKind::FieldAccess { field, .. } = &expr.kind else {
        panic!("expected FieldAccess, got {expr:?}");
    };
    assert_eq!(field, "x");
}

#[test]
fn chained_field_access() {
    let expr = first_script_expr("a.b.c");
    let ExprKind::FieldAccess {
        field, receiver, ..
    } = &expr.kind
    else {
        panic!("expected FieldAccess, got {expr:?}");
    };
    assert_eq!(field, "c");
    assert!(matches!(receiver.kind, ExprKind::FieldAccess { ref field, .. } if field == "b"));
}

#[test]
fn method_call() {
    let expr = first_script_expr("list.push(42)");
    let ExprKind::MethodCall { method, args, .. } = &expr.kind else {
        panic!("expected MethodCall, got {expr:?}");
    };
    assert_eq!(method, "push");
    assert_eq!(args.len(), 1);
}

// ---- Modulus ----

#[test]
fn modulus_same_precedence_as_mul() {
    let expr = first_script_expr("a * b % c");
    let ExprKind::Binary { op, left, .. } = &expr.kind else {
        panic!("expected Binary, got {expr:?}");
    };
    assert_eq!(*op, BinOp::Mod);
    assert!(is_binop(left, BinOp::Mul));
}

// ---- Short closures ----

#[test]
fn short_closure_single_param() {
    let expr = first_call_argument("apply(x -> x * 2)");
    let ExprKind::ShortClosure { params, body, .. } = &expr.kind else {
        panic!("expected ShortClosure, got {expr:?}");
    };
    assert_eq!(params.len(), 1);
    assert!(matches!(&params[0], ClosureParam::Name { name, type_expr: None, .. } if name == "x"));
    assert!(is_binop(body, BinOp::Mul));
}

#[test]
fn short_closure_wildcard_param() {
    let expr = first_call_argument("apply(_ -> 42)");
    let ExprKind::ShortClosure { params, body, .. } = &expr.kind else {
        panic!("expected ShortClosure, got {expr:?}");
    };
    assert_eq!(params.len(), 1);
    assert!(matches!(&params[0], ClosureParam::Wildcard { .. }));
    assert!(matches!(
        body.kind,
        ExprKind::Literal {
            value: Literal::Int(_)
        }
    ));
}

#[test]
fn short_closure_zero_params() {
    let expr = first_call_argument("run(() -> 42)");
    let ExprKind::ShortClosure { params, body, .. } = &expr.kind else {
        panic!("expected ShortClosure, got {expr:?}");
    };
    assert!(params.is_empty());
    assert!(matches!(
        body.kind,
        ExprKind::Literal {
            value: Literal::Int(_)
        }
    ));
}

#[test]
fn short_closure_body_is_full_expr() {
    let expr = first_call_argument("apply(x -> x + 1 * 2)");
    let ExprKind::ShortClosure { body, .. } = &expr.kind else {
        panic!("expected ShortClosure, got {expr:?}");
    };
    assert!(is_binop(body, BinOp::Add));
}

#[test]
fn short_closure_lower_precedence_than_arithmetic() {
    let expr = first_call_argument("apply(a -> a + b)");
    let ExprKind::ShortClosure { params, body, .. } = &expr.kind else {
        panic!("expected ShortClosure, got {expr:?}");
    };
    assert_eq!(params.len(), 1);
    assert!(matches!(&params[0], ClosureParam::Name { name, .. } if name == "a"));
    assert!(is_binop(body, BinOp::Add));
}

#[test]
fn short_closure_in_parenthesized_context() {
    let expr = first_script_expr("apply(5, x -> x + 1)");
    let ExprKind::Call { args, .. } = expr.kind else {
        panic!("expected a call expression, got {expr:?}");
    };
    assert_eq!(args.len(), 2);
    assert!(matches!(args[1].value.kind, ExprKind::ShortClosure { .. }));
}

fn short_closure_params(source: &str) -> Vec<ClosureParam> {
    let expr = first_call_argument(source);
    let ExprKind::ShortClosure { params, .. } = expr.kind else {
        panic!("expected ShortClosure, got {expr:?}");
    };
    params
}

fn is_untyped(param: &ClosureParam, expected: &str) -> bool {
    matches!(param, ClosureParam::Name { name, type_expr: None, .. } if name == expected)
}

fn is_typed(param: &ClosureParam, expected: &str) -> bool {
    matches!(param, ClosureParam::Name { name, type_expr: Some(_), .. } if name == expected)
}

#[test]
fn short_closure_two_params() {
    let expr = first_call_argument("fold((acc, x) -> acc + x)");
    let ExprKind::ShortClosure { params, body, .. } = &expr.kind else {
        panic!("expected ShortClosure, got {expr:?}");
    };
    assert_eq!(params.len(), 2);
    assert!(is_untyped(&params[0], "acc"));
    assert!(is_untyped(&params[1], "x"));
    assert!(is_binop(body, BinOp::Add));
}

#[test]
fn short_closure_three_params() {
    let params = short_closure_params("fold((a, b, c) -> a)");
    assert_eq!(params.len(), 3);
    assert!(is_untyped(&params[2], "c"));
}

#[test]
fn short_closure_wildcard_in_param_list() {
    let params = short_closure_params("fold((acc, _) -> acc)");
    assert_eq!(params.len(), 2);
    assert!(is_untyped(&params[0], "acc"));
    assert!(matches!(
        &params[1],
        ClosureParam::Wildcard {
            type_expr: None,
            ..
        }
    ));
}

#[test]
fn short_closure_typed_single_param() {
    let params = short_closure_params("apply((x: Int) -> x + 5)");
    assert_eq!(params.len(), 1);
    assert!(is_typed(&params[0], "x"));
}

#[test]
fn short_closure_all_typed_params() {
    let params = short_closure_params("fold((acc: Int, x: Int) -> acc + x)");
    assert_eq!(params.len(), 2);
    assert!(is_typed(&params[0], "acc"));
    assert!(is_typed(&params[1], "x"));
}

#[test]
fn short_closure_typed_wildcard_param() {
    let params = short_closure_params("fold((_: Int, x: Int) -> x)");
    assert_eq!(params.len(), 2);
    assert!(matches!(
        &params[0],
        ClosureParam::Wildcard {
            type_expr: Some(_),
            ..
        }
    ));
    assert!(is_typed(&params[1], "x"));
}

#[test]
fn short_closure_union_typed_param() {
    let params = short_closure_params("apply((x: Int | String) -> 1)");
    assert!(matches!(
        &params[0],
        ClosureParam::Name {
            type_expr: Some(TypeExpr::Union { types, .. }),
            ..
        } if types.len() == 2
    ));
}

#[test]
fn short_closure_function_typed_param() {
    let params = short_closure_params("apply((f: fn (Int) -> Int, x: Int) -> f(x))");
    assert_eq!(params.len(), 2);
    assert!(matches!(
        &params[0],
        ClosureParam::Name {
            type_expr: Some(TypeExpr::Function { .. }),
            ..
        }
    ));
}

#[test]
fn short_closure_arrow_function_typed_param() {
    let params = short_closure_params("apply((f: (Int -> Int)) -> f(1))");
    assert_eq!(params.len(), 1);
    assert!(matches!(
        &params[0],
        ClosureParam::Name {
            type_expr: Some(TypeExpr::Function { .. }),
            ..
        }
    ));
}

#[test]
fn short_closure_parenthesized_single_param() {
    let params = short_closure_params("apply((x) -> x)");
    assert_eq!(params.len(), 1);
    assert!(is_untyped(&params[0], "x"));
}

#[test]
fn parenthesized_tuple_argument_stays_a_tuple() {
    let expr = first_call_argument("apply((a, b))");
    assert!(matches!(expr.kind, ExprKind::Tuple { .. }));
}

// ---- Short closures in a named argument and in a tuple variant ----

fn is_short_closure(expr: &Expr) -> bool {
    matches!(expr.kind, ExprKind::ShortClosure { .. })
}

/// The arguments of the tuple variant that `source` constructs.
fn tuple_variant_arguments(source: &str) -> Vec<Expr> {
    let expr = first_script_expr(source);
    let ExprKind::EnumConstruction {
        data: EnumConstructionData::Tuple(args),
        ..
    } = expr.kind
    else {
        panic!("expected a tuple variant, got {expr:?}");
    };
    args
}

#[test]
fn short_closure_is_a_named_argument() {
    let expr = first_script_expr("apply(x: 5, f: n -> n + 1)");
    let ExprKind::Call { args, .. } = expr.kind else {
        panic!("expected a call expression, got {expr:?}");
    };
    assert_eq!(args.len(), 2);
    assert_eq!(args[1].name.as_deref(), Some("f"));
    assert!(is_short_closure(&args[1].value));
}

#[test]
fn short_closure_is_a_tuple_variant_argument() {
    let args = tuple_variant_arguments("Option.Some(x -> x + 1)");
    assert_eq!(args.len(), 1);
    assert!(is_short_closure(&args[0]));
}

#[test]
fn short_closure_with_a_list_is_a_tuple_variant_argument() {
    let args = tuple_variant_arguments("Hook.Both((a, b) -> a + b, 5)");
    assert_eq!(args.len(), 2);
    assert!(is_short_closure(&args[0]));
    assert!(!is_short_closure(&args[1]));
}

#[test]
fn short_closure_is_an_argument_of_a_variant_with_a_package_path() {
    let args = tuple_variant_arguments("Hooks.Hook.Each(_ -> 0)");
    assert_eq!(args.len(), 1);
    assert!(is_short_closure(&args[0]));
}

#[test]
fn block_closure_is_the_body_of_a_short_closure_in_a_call_argument() {
    let expr = first_call_argument("apply(a -> fn b -> a + b end)");
    let ExprKind::ShortClosure { params, body } = &expr.kind else {
        panic!("expected ShortClosure, got {expr:?}");
    };
    assert!(is_untyped(&params[0], "a"));
    assert!(matches!(body.kind, ExprKind::Closure { .. }));
}

#[test]
fn ternary_that_ends_a_cond_condition_stops_before_the_arm_arrow() {
    let expr = first_function_expr(
        "
        def pick(strict: Bool, a: Bool, b: Bool) -> Int
          cond
            strict ? a : b -> 1
            else -> 0
          end
        end
        ",
    );
    let ExprKind::Cond { arms, .. } = expr.kind else {
        panic!("expected Cond, got {expr:?}");
    };
    assert_eq!(arms.len(), 1);
    assert!(matches!(arms[0].condition.kind, ExprKind::Ternary { .. }));
}

// ---- `not` unary operator ----

#[test]
fn not_unary() {
    let expr = first_script_expr("not x");
    let ExprKind::Unary { op, .. } = &expr.kind else {
        panic!("expected Unary, got {expr:?}");
    };
    assert_eq!(*op, UnaryOp::Not);
}

#[test]
fn not_binds_tighter_than_and() {
    let expr = first_script_expr("not a and b");
    let ExprKind::Binary { op, left, .. } = &expr.kind else {
        panic!("expected Binary, got {expr:?}");
    };
    assert_eq!(*op, BinOp::And);
    assert!(matches!(
        left.kind,
        ExprKind::Unary {
            op: UnaryOp::Not,
            ..
        }
    ));
}

// ---- Concat (`<>`) ----

#[test]
fn concat_parses() {
    let expr = first_script_expr("\"a\" <> \"b\"");
    assert!(is_binop(&expr, BinOp::Concat));
}

// ---- Calls and chaining ----

#[test]
fn function_call_with_args() {
    let expr = first_script_expr("f(1, 2, 3)");
    let ExprKind::Call { args, .. } = &expr.kind else {
        panic!("expected Call, got {expr:?}");
    };
    assert_eq!(args.len(), 3);
}

#[test]
fn method_call_chains_through_field() {
    let expr = first_script_expr("a.b.push(1)");
    let ExprKind::MethodCall {
        receiver, method, ..
    } = &expr.kind
    else {
        panic!("expected MethodCall, got {expr:?}");
    };
    assert_eq!(method, "push");
    assert!(matches!(receiver.kind, ExprKind::FieldAccess { .. }));
}

#[test]
fn call_result_chains_into_field_access() {
    let expr = first_script_expr("f().x");
    let ExprKind::FieldAccess {
        receiver, field, ..
    } = &expr.kind
    else {
        panic!("expected FieldAccess, got {expr:?}");
    };
    assert_eq!(field, "x");
    assert!(matches!(receiver.kind, ExprKind::Call { .. }));
}

// ---- Error channel: try / fail / rescue ----

#[test]
fn try_parses_prefix() {
    let expr = first_script_expr("try f()");
    let ExprKind::Try { expr: inner } = &expr.kind else {
        panic!("expected Try, got {expr:?}");
    };
    assert!(matches!(inner.kind, ExprKind::Call { .. }));
}

#[test]
fn try_binds_the_postfix_chain() {
    let expr = first_script_expr("try socket.read(4)");
    let ExprKind::Try { expr: inner } = &expr.kind else {
        panic!("expected Try, got {expr:?}");
    };
    assert!(matches!(inner.kind, ExprKind::MethodCall { .. }));
}

#[test]
fn try_lower_than_binary_operators() {
    let expr = first_script_expr("try f() + 1");
    let ExprKind::Binary { op, left, .. } = &expr.kind else {
        panic!("expected Binary, got {expr:?}");
    };
    assert_eq!(*op, BinOp::Add);
    assert!(matches!(left.kind, ExprKind::Try { .. }));
}

#[test]
fn fail_takes_a_full_expression() {
    let expr = first_script_expr("fail Error.NotFound(name)");
    let ExprKind::Fail { value } = &expr.kind else {
        panic!("expected Fail, got {expr:?}");
    };
    assert!(matches!(value.kind, ExprKind::EnumConstruction { .. }));
}

#[test]
fn assert_takes_a_condition_and_captures_its_source() {
    let expr = first_script_expr("assert popped == 3");
    let ExprKind::Assert {
        condition,
        message,
        source,
    } = &expr.kind
    else {
        panic!("expected Assert, got {expr:?}");
    };
    assert!(is_binop(condition, BinOp::Eq));
    assert!(message.is_none());
    assert_eq!(source.expression, "popped == 3");
    assert_eq!(source.source_line, "assert popped == 3");
    assert_eq!(source.file, "<unknown>");
}

#[test]
fn assert_takes_an_optional_message_after_a_comma() {
    let expr = first_script_expr("assert stack.empty?(), \"drained #{n}\"");
    let ExprKind::Assert {
        condition,
        message,
        source,
    } = &expr.kind
    else {
        panic!("expected Assert, got {expr:?}");
    };
    assert!(matches!(condition.kind, ExprKind::MethodCall { .. }));
    let message = message.as_ref().expect("message");
    assert!(matches!(message.kind, ExprKind::String { .. }));
    assert_eq!(source.expression, "stack.empty?()");
    assert_eq!(
        source.source_line,
        "assert stack.empty?(), \"drained #{n}\""
    );
}

#[test]
fn assert_source_line_keeps_indentation_and_is_the_holding_line() {
    let file = common::parse_clean(
        "def check ! Test.Failure\n  x = 2\n  assert x ==\n    3, \"two lines\"\n  ()\nend\n",
    );
    let Item::Function(function) = &file.items[0] else {
        panic!("expected a function");
    };
    let body = function.body.as_ref().expect("body");
    let Statement::Expr(expr) = &body[1] else {
        panic!("expected an expression statement");
    };
    let ExprKind::Assert { source, .. } = &expr.kind else {
        panic!("expected Assert, got {expr:?}");
    };
    assert_eq!(source.expression, "x ==\n    3");
    assert_eq!(source.source_line, "  assert x ==");
}

#[test]
fn rescue_parses_with_binder() {
    let expr = first_script_expr("f() rescue e -> 0");
    let ExprKind::Rescue {
        subject,
        binder,
        handler,
        ..
    } = &expr.kind
    else {
        panic!("expected Rescue, got {expr:?}");
    };
    assert!(matches!(subject.kind, ExprKind::Call { .. }));
    assert_eq!(binder.as_deref(), Some("e"));
    assert!(matches!(
        handler.kind,
        ExprKind::Literal {
            value: Literal::Int(_)
        }
    ));
}

#[test]
fn rescue_wildcard_binder_is_none() {
    let expr = first_script_expr("f() rescue _ -> 0");
    let ExprKind::Rescue { binder, .. } = &expr.kind else {
        panic!("expected Rescue, got {expr:?}");
    };
    assert!(binder.is_none());
}

#[test]
fn rescue_continues_across_a_newline() {
    let expr = first_script_expr("f()\n  rescue e -> fallback");
    assert!(matches!(expr.kind, ExprKind::Rescue { .. }));
}

#[test]
fn rescue_lower_than_ternary() {
    let expr = first_script_expr("c ? a : b rescue e -> h");
    let ExprKind::Rescue { subject, .. } = &expr.kind else {
        panic!("expected Rescue, got {expr:?}");
    };
    assert!(matches!(subject.kind, ExprKind::Ternary { .. }));
}

#[test]
fn rescue_handler_takes_fail() {
    let expr = first_script_expr("f() rescue e -> fail Error.Wrapped(e)");
    let ExprKind::Rescue { handler, .. } = &expr.kind else {
        panic!("expected Rescue, got {expr:?}");
    };
    assert!(matches!(handler.kind, ExprKind::Fail { .. }));
}

#[test]
fn rescue_handler_takes_try() {
    let expr = first_script_expr("fetch(primary) rescue _ -> try fetch(mirror)");
    let ExprKind::Rescue { handler, .. } = &expr.kind else {
        panic!("expected Rescue, got {expr:?}");
    };
    assert!(matches!(handler.kind, ExprKind::Try { .. }));
}

// ---- Literals ----

#[test]
fn int_literal() {
    let expr = first_script_expr("42");
    assert!(matches!(
        expr.kind,
        ExprKind::Literal {
            value: Literal::Int(_)
        }
    ));
}

#[test]
fn bool_literal_true() {
    let expr = first_script_expr("true");
    assert!(matches!(
        expr.kind,
        ExprKind::Literal {
            value: Literal::Bool(true)
        }
    ));
}

#[test]
fn bool_literal_false() {
    let expr = first_script_expr("false");
    assert!(matches!(
        expr.kind,
        ExprKind::Literal {
            value: Literal::Bool(false)
        }
    ));
}
