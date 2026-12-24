//! Typecheck coverage for closure expression resolution.
//!
//! Pins the resolver's behavior on the closure surface that drives
//! the higher-order stdlib (`list.map`/`filter`, `option.then`,
//! `result.map`): block (`fn x -> body end`) and short (`x -> body`,
//! `() -> body`) forms, explicit param annotations vs context-driven inference,
//! capture of outer locals, nested closures, and "value-of-fn-type"
//! storage in a local binding.

use koja_ast::ast::{ClosureParam, Expr, ExprKind, Statement};
use koja_ast::coercion::Coercion;
use koja_ast::identifier::{AnonymousKind, Resolution, ResolvedType};
use koja_ast::util::dedent;
use koja_typecheck::CheckedProgram;

mod common;

use common::{
    assert_script_fails_with, diagnostic_messages, function_body, global_leaf, last_expr,
    package_leaf, script_body, typecheck_script as typecheck,
    typecheck_script_fail as typecheck_fail,
};

fn fn_type(params: Vec<ResolvedType>, ret: ResolvedType) -> ResolvedType {
    ResolvedType::Anonymous(AnonymousKind::Function {
        params,
        ret: Box::new(ret),
    })
}

#[test]
fn block_closure_with_annotated_params_resolves_to_function_type() {
    let source = "
        def make -> Int
          f = fn (x: Int) -> Int
            x + 1
          end
          5
        end
        ";

    let checked = typecheck(&dedent(source));
    let int = global_leaf(&checked, "Int");
    let body = function_body(&checked, "make");
    let Statement::Assignment { value, .. } = &body[0] else {
        panic!("expected assignment, got {:?}", body[0]);
    };
    let expected = fn_type(vec![int.clone()], int);
    assert_eq!(value.resolution, expected);

    let ExprKind::Closure { params, .. } = &value.kind else {
        panic!("expected ExprKind::Closure, got {:?}", value.kind);
    };
    let ClosureParam::Name { local_id, .. } = &params[0] else {
        panic!("expected named closure param, got {:?}", params[0]);
    };
    assert!(local_id.is_some(), "closure param missing local_id stamp");
}

#[test]
fn short_closure_with_unannotated_param_uses_context() {
    // `f: fn (Int) -> Int` lets `x -> x + 1` infer `x: Int`.
    let source = "
        def apply(f: fn (Int) -> Int, value: Int) -> Int
          value
        end

        def make -> Int
          apply(x -> x + 1, 5)
        end
        ";

    let checked = typecheck(&dedent(source));
    let int = global_leaf(&checked, "Int");
    let body = function_body(&checked, "make");
    let trailing = last_expr(body);
    let ExprKind::Call { args, .. } = &trailing.kind else {
        panic!("expected Call, got {:?}", trailing.kind);
    };
    let closure = &args[0].value;
    let expected = fn_type(vec![int.clone()], int);
    assert_eq!(closure.resolution, expected);
}

#[test]
fn zero_param_short_closure_resolves_to_thunk_type() {
    let source = "
        def run(f: fn () -> Int) -> Int
          f()
        end

        def make -> Int
          run(() -> 42)
        end
        ";

    let checked = typecheck(&dedent(source));
    let int = global_leaf(&checked, "Int");
    let body = function_body(&checked, "make");
    let trailing = last_expr(body);
    let ExprKind::Call { args, .. } = &trailing.kind else {
        panic!("expected Call, got {:?}", trailing.kind);
    };
    let closure = &args[0].value;
    assert_eq!(closure.resolution, fn_type(Vec::new(), int));
}

#[test]
fn zero_param_short_closure_against_unary_slot_reports_count() {
    let source = "
        def apply(f: fn (Int) -> Int, value: Int) -> Int
          f(value)
        end

        def make -> Int
          apply(() -> 42, 5)
        end
        ";

    let failure = typecheck_fail(&dedent(source));
    let messages = diagnostic_messages(&failure);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("closure expects 1 parameter, got 0")),
        "expected parameter count diagnostic, got {messages:?}",
    );
}

#[test]
fn two_param_short_closure_takes_each_type_from_context() {
    let source = "
        def fold(start: String, f: fn (String, Int) -> String) -> String
          f(start, 1)
        end

        def make -> String
          fold(\"\", (acc, x) -> acc)
        end
        ";

    let checked = typecheck(&dedent(source));
    let string = global_leaf(&checked, "String");
    let int = global_leaf(&checked, "Int");
    let body = function_body(&checked, "make");
    let trailing = last_expr(body);
    let ExprKind::Call { args, .. } = &trailing.kind else {
        panic!("expected Call, got {:?}", trailing.kind);
    };
    let closure = &args[1].value;
    assert_eq!(
        closure.resolution,
        fn_type(vec![string.clone(), int], string)
    );
}

#[test]
fn typed_short_closure_param_needs_no_context() {
    let source = "
        def apply<T>(f: fn (T) -> T, value: T) -> T
          f(value)
        end

        def make -> Int
          apply((x: Int) -> x + 5, 1)
        end
        ";

    let checked = typecheck(&dedent(source));
    let int = global_leaf(&checked, "Int");
    let body = function_body(&checked, "make");
    let trailing = last_expr(body);
    let ExprKind::Call { args, .. } = &trailing.kind else {
        panic!("expected Call, got {:?}", trailing.kind);
    };
    let closure = &args[0].value;
    assert_eq!(closure.resolution, fn_type(vec![int.clone()], int));
}

#[test]
fn three_param_short_closure_against_binary_slot_reports_count() {
    let source = "
        def fold(start: Int, f: fn (Int, Int) -> Int) -> Int
          f(start, 1)
        end

        def make -> Int
          fold(0, (a, b, c) -> a)
        end
        ";

    let failure = typecheck_fail(&dedent(source));
    let messages = diagnostic_messages(&failure);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("closure expects 2 parameters, got 3")),
        "expected parameter count diagnostic, got {messages:?}",
    );
}

/// The first argument of the call that ends the body of `make`.
fn first_argument_of_make(checked: &CheckedProgram) -> &Expr {
    let trailing = last_expr(function_body(checked, "make"));
    let ExprKind::Call { args, .. } = &trailing.kind else {
        panic!("expected Call, got {:?}", trailing.kind);
    };
    &args[0].value
}

#[test]
fn block_closure_with_a_bare_name_takes_its_type_from_the_slot() {
    let source = "
        def apply(f: (Int -> Int), value: Int) -> Int
          f(value)
        end

        def make -> Int
          apply(fn x -> x + 1 end, 5)
        end
        ";

    let checked = typecheck(&dedent(source));
    let int = global_leaf(&checked, "Int");
    let closure = first_argument_of_make(&checked);
    assert_eq!(closure.resolution, fn_type(vec![int.clone()], int));

    let ExprKind::Closure { params, .. } = &closure.kind else {
        panic!("expected ExprKind::Closure, got {:?}", closure.kind);
    };
    let ClosureParam::Name { local_id, .. } = &params[0] else {
        panic!("expected named closure param, got {:?}", params[0]);
    };
    assert!(local_id.is_some(), "closure param missing local_id stamp");
}

#[test]
fn block_closure_with_no_parameters_resolves_to_thunk_type() {
    let source = "
        def run(f: (-> Int)) -> Int
          f()
        end

        def make -> Int
          run(fn -> 42 end)
        end
        ";

    let checked = typecheck(&dedent(source));
    let int = global_leaf(&checked, "Int");
    let closure = first_argument_of_make(&checked);
    assert_eq!(closure.resolution, fn_type(Vec::new(), int));
}

#[test]
fn block_closure_with_a_list_takes_each_type_from_the_slot() {
    let source = "
        def fold(f: (String, Int -> String), start: String) -> String
          f(start, 1)
        end

        def make -> String
          fold(
            fn (acc, _) ->
              acc
            end,
            \"\"
          )
        end
        ";

    let checked = typecheck(&dedent(source));
    let string = global_leaf(&checked, "String");
    let int = global_leaf(&checked, "Int");
    let closure = first_argument_of_make(&checked);
    assert_eq!(
        closure.resolution,
        fn_type(vec![string.clone(), int], string)
    );
}

#[test]
fn block_closure_with_a_typed_list_needs_no_slot() {
    let source = "
        add = fn (a: Int, b: Int) ->
          a + b
        end
        ";

    let checked = typecheck(&dedent(source));
    let int = global_leaf(&checked, "Int");
    assert_eq!(
        last_closure_type(&checked),
        fn_type(vec![int.clone(), int.clone()], int)
    );
}

#[test]
fn block_closure_with_a_bare_name_against_a_thunk_slot_reports_count() {
    let source = "
        def run(f: (-> Int)) -> Int
          f()
        end

        def make -> Int
          run(fn x -> 42 end)
        end
        ";

    let failure = typecheck_fail(&dedent(source));
    let messages = diagnostic_messages(&failure);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("closure expects 0 parameters, got 1")),
        "expected parameter count diagnostic, got {messages:?}",
    );
}

#[test]
fn typed_wildcard_in_a_generic_call_argument_needs_no_slot() {
    let source = "
        def hold<T>(value: T) -> T
          value
        end

        def make -> (String, Int -> Int)
          hold((_: String, y: Int) -> y)
        end
        ";

    let checked = typecheck(&dedent(source));
    let int = global_leaf(&checked, "Int");
    let string = global_leaf(&checked, "String");
    assert_eq!(
        first_argument_of_make(&checked).resolution,
        fn_type(vec![string, int.clone()], int)
    );
}

#[test]
fn typed_wildcard_in_a_block_closure_needs_no_slot() {
    let source = "
        ignore = fn (_: String) ->
          0
        end
        ";

    let checked = typecheck(&dedent(source));
    let int = global_leaf(&checked, "Int");
    let string = global_leaf(&checked, "String");
    assert_eq!(last_closure_type(&checked), fn_type(vec![string], int));
}

#[test]
fn typed_wildcard_is_checked_against_its_slot() {
    let source = "
        def apply(f: (Int -> Int)) -> Int
          f(1)
        end

        apply((_: String) -> 0)
        ";

    let failure = typecheck_fail(&dedent(source));
    let messages = diagnostic_messages(&failure);
    assert!(
        messages.iter().any(|m| m.contains("String")),
        "expected a type mismatch that names `String`, got {messages:?}",
    );
}

#[test]
fn block_closure_with_a_bare_name_and_no_slot_needs_a_type() {
    let source = "
        double = fn x -> x * 2 end
        ";

    let failure = typecheck_fail(&dedent(source));
    let messages = diagnostic_messages(&failure);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("closure parameter `x` needs a type annotation")),
        "expected the missing type diagnostic, got {messages:?}",
    );
}

#[test]
fn closure_captures_outer_local_with_local_resolution() {
    // The body's reference to outer `factor` resolves to
    // `Resolution::Local(<factor's local id>)`. Capture analysis at
    // IR time will derive the capture set from this.
    let source = "
        def make_scaler -> Int
          factor = 3
          scaler = fn (x: Int) ->
            x * factor
          end
          5
        end
        ";

    let checked = typecheck(&dedent(source));
    let outer = function_body(&checked, "make_scaler");
    let Statement::Assignment { value: closure, .. } = &outer[1] else {
        panic!("expected scaler assignment");
    };
    let ExprKind::Closure { body, .. } = &closure.kind else {
        panic!("expected Closure, got {:?}", closure.kind);
    };
    let trailing = last_expr(body);
    let ExprKind::Binary { right, .. } = &trailing.kind else {
        panic!("expected Binary in closure body, got {:?}", trailing.kind);
    };
    let ExprKind::Ident { resolution, name } = &right.kind else {
        panic!("expected Ident on Binary RHS, got {:?}", right.kind);
    };
    assert_eq!(name, "factor");
    assert!(
        matches!(resolution, Resolution::Local(_)),
        "expected Local resolution for captured `factor`, got {resolution:?}",
    );
}

#[test]
fn nested_closures_resolve_through_layers() {
    let source = "
        def apply(f: fn (Int) -> Int, value: Int) -> Int
          value
        end

        def make -> Int
          outer = 10
          stage1 = fn (x: Int) ->
            x + outer
          end
          apply(stage1, 5)
        end
        ";

    typecheck(&dedent(source));
}

#[test]
fn closure_value_stored_in_local_resolves_to_function_type() {
    let source = "
        def make -> Int
          f = fn (x: Int) ->
            x * 2
          end
          5
        end
        ";

    let checked = typecheck(&dedent(source));
    let int = global_leaf(&checked, "Int");
    let body = function_body(&checked, "make");
    let Statement::Assignment { value, .. } = &body[0] else {
        panic!("expected assignment, got {:?}", body[0]);
    };
    let expected = fn_type(vec![int.clone()], int);
    assert_eq!(value.resolution, expected);
}

#[test]
fn closure_param_local_ids_stamped_for_seal() {
    let source = "
        def caller -> Int
          adder = fn (a: Int, b: Int) ->
            a + b
          end
          5
        end
        ";

    let checked = typecheck(&dedent(source));
    let body = function_body(&checked, "caller");
    let Statement::Assignment { value, .. } = &body[0] else {
        panic!("expected assignment");
    };
    let ExprKind::Closure { params, .. } = &value.kind else {
        panic!("expected Closure");
    };
    for (idx, param) in params.iter().enumerate() {
        let ClosureParam::Name { local_id, .. } = param else {
            panic!("param {idx} is not Name");
        };
        assert!(local_id.is_some(), "param {idx} missing local_id");
    }
}

#[test]
fn block_closure_return_annotation_threads_to_trailing_expr() {
    // `Result.Ok(v)` in a closure whose return type is annotated
    // `Result<Int, Int>` must let the `E` slot fill from the
    // surrounding annotation. Without the return-hint plumbing
    // used to fire "cannot infer type parameter `E` of
    // `Global.Result` from the supplied `Ok` payload" inside
    // `result.then`-style higher-order callers.
    typecheck(&dedent(
        "
        def run -> Int
          step = fn (v: Int) -> Result<Int, Int>
            Result.Ok(v * 3)
          end
          step
          0
        end
        ",
    ));
}

#[test]
fn closure_capture_of_heap_local_resolves_through_string() {
    let source = "
        def apply(f: fn (Int) -> String, value: Int) -> String
          \"x\"
        end

        def make -> String
          prefix = \"hello\"
          apply(x -> prefix, 1)
        end
        ";

    let checked = typecheck(&dedent(source));
    let string = global_leaf(&checked, "String");
    let int = global_leaf(&checked, "Int");
    let body = function_body(&checked, "make");
    let trailing = last_expr(body);
    let ExprKind::Call { args, .. } = &trailing.kind else {
        panic!("expected Call, got {:?}", trailing.kind);
    };
    let closure = &args[0].value;
    let expected = fn_type(vec![int], string);
    assert_eq!(closure.resolution, expected);
}

/// The last expression of the block closure that the last statement
/// of the script assigns to a local.
fn closure_last_expr(checked: &CheckedProgram) -> &Expr {
    let Some(Statement::Assignment { value, .. }) = script_body(checked).last() else {
        panic!("expected the script to end with an assignment");
    };
    let ExprKind::Closure { body, .. } = &value.kind else {
        panic!("expected a block closure, got {:?}", value.kind);
    };
    last_expr(body)
}

#[test]
fn annotated_closure_widens_a_member_into_its_union_return() {
    let source = "
        struct Cat
          name: String
        end

        struct Dog
          name: String
        end

        type Pet = Cat | Dog

        adopt = fn (name: String) -> Pet
          Cat{name: name}
        end
        ";

    let checked = typecheck(&dedent(source));
    let pet = package_leaf(&checked, "Pet");
    assert_eq!(
        closure_last_expr(&checked).coercion,
        Some(Coercion::UnionWiden(pet)),
    );
}

#[test]
fn annotated_closure_widens_a_sized_number_into_its_return() {
    let source = "
        widen = fn (n: Int32) -> Int
          n
        end
        ";

    let checked = typecheck(&dedent(source));
    let int = global_leaf(&checked, "Int");
    assert_eq!(
        closure_last_expr(&checked).coercion,
        Some(Coercion::NumericWiden(int)),
    );
}

#[test]
fn annotated_closure_rejects_a_last_expression_of_another_type() {
    // A closure has no name, so the message has no `on` part. There
    // is one diagnostic, because the local still gets the annotated
    // function type.
    let source = "
        label = fn (n: Int) -> String
          n
        end
        ";

    let failure = typecheck_fail(&dedent(source));
    assert_eq!(
        diagnostic_messages(&failure),
        vec!["return type mismatch. Expected `String`, found `Int`"],
    );
}

#[test]
fn annotated_closure_with_an_empty_body_diagnoses() {
    let source = "
        nothing = fn () -> Int
        end
        ";

    assert_script_fails_with(source, &["return type mismatch", "empty body"]);
}

#[test]
fn annotated_closure_that_ends_with_an_assignment_diagnoses() {
    let source = "
        bump = fn (n: Int) -> Int
          m = n + 1
        end
        ";

    assert_script_fails_with(source, &["return type mismatch", "non-expression"]);
}

#[test]
fn annotated_closure_that_ends_with_an_if_without_else_diagnoses() {
    let source = "
        pick = fn (flag: Bool) -> Int
          if flag
            1
          end
        end
        ";

    assert_script_fails_with(source, &["return type mismatch", "found `Unit`"]);
}

#[test]
fn annotated_closure_can_end_with_a_return() {
    let source = "
        answer = fn () -> Int
          return 42
        end
        ";

    typecheck(&dedent(source));
}

#[test]
fn annotated_closure_can_end_with_a_call_that_never_returns() {
    let source = "
        stop = fn (n: Int) -> Int
          Kernel.panic(\"no\")
        end
        ";

    typecheck(&dedent(source));
}

#[test]
fn unit_closure_discards_its_last_value() {
    let source = "
        ignore = fn (n: Int) -> ()
          n
        end
        ";

    typecheck(&dedent(source));
}

/// The type of the closure that the last statement of the script
/// assigns to a local.
fn last_closure_type(checked: &CheckedProgram) -> ResolvedType {
    let Some(Statement::Assignment { value, .. }) = script_body(checked).last() else {
        panic!("expected the script to end with an assignment");
    };
    value.resolution.clone()
}

#[test]
fn unannotated_closure_rejects_a_return_of_another_type() {
    let source = "
        pick = fn (n: Int)
          if n > 1
            return \"big\"
          end

          n
        end
        ";

    let failure = typecheck_fail(&dedent(source));
    assert_eq!(
        diagnostic_messages(&failure),
        vec!["return type mismatch. Expected `Int`, found `String`"],
    );
    assert_eq!(
        failure.diagnostics[0].hint.as_deref(),
        Some(
            "a closure takes its return type from its body. To state the type, annotate the \
             binding, as in `name: (A -> B) = fn ...`, or pass a named function with \
             `&name/arity`"
        ),
    );
}

#[test]
fn unannotated_closure_argument_rejects_a_return_of_another_type() {
    // The expected return of `map` is an open type parameter.
    let source = "
        nums = [1, 2, 3]
        out = nums.map(fn (x: Int)
          if x > 1
            return \"big\"
          end

          x
        end)
        ";

    assert_script_fails_with(
        source,
        &["return type mismatch. Expected `Int`, found `String`"],
    );
}

#[test]
fn unannotated_task_closure_rejects_a_return_of_another_type() {
    let source = "
        ref = Task.async(fn ()
          if true
            return \"early\"
          end

          1
        end)
        ";

    assert_script_fails_with(
        source,
        &["return type mismatch. Expected `Int`, found `String`"],
    );
}

#[test]
fn unannotated_closure_rejects_a_bare_return_before_a_value() {
    let source = "
        pick = fn (flag: Bool)
          if flag
            return
          end

          1
        end
        ";

    assert_script_fails_with(source, &["return is missing a value", "`Int`"]);
}

#[test]
fn unannotated_unit_closure_rejects_a_return_value() {
    let source = "
        show = fn (flag: Bool)
          if flag
            return 5
          end

          IO.puts(\"tail\")
        end
        ";

    assert_script_fails_with(source, &["cannot return a value", "`Unit`"]);
}

#[test]
fn unannotated_closure_accepts_returns_that_match_its_last_expression() {
    let source = "
        size = fn (n: Int)
          if n > 5
            return \"big\"
          end

          \"small\"
        end
        ";

    let checked = typecheck(&dedent(source));
    let int = global_leaf(&checked, "Int");
    let string = global_leaf(&checked, "String");
    assert_eq!(last_closure_type(&checked), fn_type(vec![int], string));
}

#[test]
fn unannotated_closure_that_ends_with_a_return_takes_its_type() {
    let source = "
        pick = fn (n: Int)
          return 2
        end
        ";

    let checked = typecheck(&dedent(source));
    let int = global_leaf(&checked, "Int");
    assert_eq!(last_closure_type(&checked), fn_type(vec![int.clone()], int));
}

#[test]
fn closure_that_ends_with_an_assignment_returns_unit() {
    let source = "
        keep = fn (n: Int) ->
          copy = n
        end
        ";

    let checked = typecheck(&dedent(source));
    let int = global_leaf(&checked, "Int");
    let unit = global_leaf(&checked, "Unit");
    assert_eq!(last_closure_type(&checked), fn_type(vec![int], unit));
}

#[test]
fn closure_that_ends_with_an_assignment_gives_a_generic_payload_its_type() {
    let source = "
        kept = Option.Some(fn (n: Int) -> _ = n end)
        ";

    typecheck(&dedent(source));
}

#[test]
fn closure_that_ends_with_an_assignment_rejects_a_return_value() {
    let source = "
        keep = fn (n: Int) ->
          if n > 0
            return 5
          end

          copy = n
        end
        ";

    assert_script_fails_with(source, &["cannot return a value", "`Unit`"]);
}

#[test]
fn closure_that_ends_with_an_assignment_does_not_fit_a_value_return() {
    let source = "
        def apply(n: Int, f: (Int -> Int)) -> Int
          f(n)
        end

        apply(5, fn (x: Int) -> copy = x end)
        ";

    assert_script_fails_with(source, &["expects `(Int -> Int)`, got `(Int -> Unit)`"]);
}

const UNIT_DESTINATION: &str = "
    def run(f: (Int -> ())) -> ()
      f(1)
    end
    ";

#[test]
fn closure_with_a_unit_destination_discards_its_last_value() {
    for call in [
        "run(n -> n + 1)",
        "run(fn n -> n + 1 end)",
        "run(fn n ->\n  IO.puts(\"side effect\")\n  \"text\"\nend)",
        "keep: (Int -> ()) = fn n -> n + 1 end",
    ] {
        let source = format!("{}{call}\n", dedent(UNIT_DESTINATION));
        let checked = typecheck(&source);
        let int = global_leaf(&checked, "Int");
        let unit = global_leaf(&checked, "Unit");
        let closure = match script_body(&checked).last() {
            Some(Statement::Assignment { value, .. }) => value,
            Some(Statement::Expr(Expr {
                kind: ExprKind::Call { args, .. },
                ..
            })) => &args[0].value,
            other => panic!("expected a call or an assignment in `{call}`, got {other:?}"),
        };
        assert_eq!(closure.resolution, fn_type(vec![int], unit), "in `{call}`");
    }
}

#[test]
fn closure_with_a_unit_destination_rejects_a_return_value() {
    let source = format!(
        "{}{}",
        dedent(UNIT_DESTINATION),
        dedent(
            "
            run(fn n ->
              if n > 0
                return 5
              end

              n
            end)
            "
        ),
    );

    assert_script_fails_with(&source, &["cannot return a value", "`Unit`"]);
}

#[test]
fn unannotated_closure_whose_arms_all_return_takes_the_first_return_type() {
    let source = "
        pick = fn (flag: Bool)
          if flag
            return 1
          else
            return 2
          end
        end
        ";

    let checked = typecheck(&dedent(source));
    let bool = global_leaf(&checked, "Bool");
    let int = global_leaf(&checked, "Int");
    assert_eq!(last_closure_type(&checked), fn_type(vec![bool], int));
}

#[test]
fn unannotated_closure_rejects_returns_that_disagree() {
    // No last expression, so the first `return` gives the type.
    let source = "
        pick = fn (flag: Bool)
          if flag
            return 1
          else
            return \"two\"
          end
        end
        ";

    let failure = typecheck_fail(&dedent(source));
    assert_eq!(
        diagnostic_messages(&failure),
        vec!["return type mismatch. Expected `Int`, found `String`"],
    );
}

#[test]
fn unannotated_closure_coerces_a_returned_literal_to_its_last_expression() {
    let source = "
        small: Int32 = 5
        pick = fn (flag: Bool)
          if flag
            return 0
          end

          small
        end
        ";

    let checked = typecheck(&dedent(source));
    let bool = global_leaf(&checked, "Bool");
    let int32 = global_leaf(&checked, "Int32");
    assert_eq!(last_closure_type(&checked), fn_type(vec![bool], int32));
}

#[test]
fn return_in_a_nested_closure_is_not_checked_against_the_outer_closure() {
    let source = "
        outer = fn (n: Int)
          inner = fn (m: Int)
            if m > 1
              return \"big\"
            end

            \"small\"
          end

          if n > 5
            return 0
          end

          inner(n).length()
        end
        ";

    let checked = typecheck(&dedent(source));
    let int = global_leaf(&checked, "Int");
    assert_eq!(last_closure_type(&checked), fn_type(vec![int.clone()], int));
}

// A block closure widens into the return type of its destination

const PETS: &str = "
    struct Cat
      name: String
    end

    struct Dog
      name: String
    end

    type Pet = Cat | Dog
";

fn with_pets(body: &str) -> String {
    format!("{}\n{}", dedent(PETS), dedent(body))
}

#[test]
fn block_closure_in_an_annotated_binding_widens_its_last_expression() {
    let source = "
        adopt: (Cat -> Pet) = fn cat -> cat end
        ";

    let checked = typecheck(&with_pets(source));
    let cat = package_leaf(&checked, "Cat");
    let pet = package_leaf(&checked, "Pet");
    assert_eq!(last_closure_type(&checked), fn_type(vec![cat], pet.clone()));
    assert_eq!(
        closure_last_expr(&checked).coercion,
        Some(Coercion::UnionWiden(pet)),
    );
}

#[test]
fn block_closure_argument_widens_its_last_expression() {
    let source = "
        def adopt_with(f: (Cat -> Pet)) -> Pet
          f(Cat{name: \"a\"})
        end

        def make -> Pet
          adopt_with(fn cat ->
            IO.puts(cat.name)
            cat
          end)
        end
        ";

    let checked = typecheck(&with_pets(source));
    let cat = package_leaf(&checked, "Cat");
    let pet = package_leaf(&checked, "Pet");
    let closure = first_argument_of_make(&checked);
    assert_eq!(closure.resolution, fn_type(vec![cat], pet));
}

#[test]
fn block_closure_widens_a_return_and_its_last_expression() {
    let source = "
        pick: (Bool -> Pet) = fn flag ->
          if flag
            return Cat{name: \"a\"}
          end

          Dog{name: \"b\"}
        end
        ";

    typecheck(&with_pets(source));
}

#[test]
fn block_closure_literal_widens_into_a_sized_return() {
    let source = "
        def pick32(f: (Int -> Int32)) -> Int32
          f(1)
        end

        xs = [1, 2, 3]
        a = pick32(fn x -> 1 end)
        narrow: List<Int32> = xs.map(fn x -> 1 end)
        ";

    typecheck(&dedent(source));
}

#[test]
fn block_closure_does_not_narrow_into_the_expected_return() {
    let source = "
        def pick32(f: (Int -> Int32)) -> Int32
          f(1)
        end

        a = pick32(fn x -> x end)
        ";

    assert_script_fails_with(source, &["expects `(Int -> Int32)`, got `(Int -> Int)`"]);
}
