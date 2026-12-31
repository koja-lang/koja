//! Typecheck coverage for call resolution: bare-identifier
//! `f(args)` calls. Exercises the full
//! `collect -> lift_signatures -> resolve -> seal` path on zero-arg,
//! arg-taking, arity-mismatched, type-mismatched, unknown,
//! non-identifier, and wrong-kind callees, plus return-type
//! propagation through arithmetic. Also covers a call that names a
//! local closure or a closure in a field, which has to use `apply`.

use koja_ast::ast::{Diagnostic, ExprKind, Literal};
use koja_ast::identifier::{Identifier, Resolution, ResolvedType};
use koja_ast::util::dedent;
use koja_typecheck::GlobalKind;

mod common;

use common::{
    PACKAGE, assert_script_fails_with, diagnostic_messages, global_leaf, registry_id,
    trailing_expr, typecheck_script as typecheck, typecheck_script_fail as typecheck_fail,
};

#[test]
fn zero_arg_call_resolves_to_callee_return_type() {
    let source = "
        def answer -> Int
          42
        end

        answer()
        ";

    let checked = typecheck(&dedent(source));
    let int = global_leaf(&checked, "Int");

    let call = trailing_expr(&checked);
    assert_eq!(
        call.resolution, int,
        "call site should resolve to `answer`'s return type (Int)",
    );

    let ExprKind::Call { callee, args, .. } = &call.kind else {
        panic!("expected Call expression, got {:?}", call.kind);
    };
    assert!(args.is_empty(), "zero-arg call should carry zero args");

    let ExprKind::Ident {
        name, resolution, ..
    } = &callee.kind
    else {
        panic!("expected bare-Ident callee, got {:?}", callee.kind,);
    };
    assert_eq!(name, "answer");
    let answer_id = registry_id(&checked, PACKAGE, &["answer"]);
    assert_eq!(*resolution, Resolution::Global(answer_id));

    // Outer callee Expr.resolution stays Unresolved (carve-out).
    assert_eq!(callee.resolution, ResolvedType::Unresolved);
}

#[test]
fn arg_taking_call_resolves_and_registers_signature() {
    let source = "
        def add(a: Int, b: Int) -> Int
          1
        end

        add(2, 3)
        ";

    let checked = typecheck(&dedent(source));
    let int = global_leaf(&checked, "Int");

    let call = trailing_expr(&checked);
    assert_eq!(call.resolution, int);

    let ExprKind::Call { args, .. } = &call.kind else {
        panic!("expected Call expression");
    };
    assert_eq!(args.len(), 2);
    for (arg, expected_text) in args.iter().zip(["2", "3"]) {
        match &arg.value.kind {
            ExprKind::Literal {
                value: Literal::Int(text),
            } => {
                assert_eq!(text, expected_text);
            }
            other => panic!("expected Int literal arg, got {other:?}"),
        }
        assert_eq!(arg.value.resolution, int);
    }

    let add_ident = Identifier::single(PACKAGE, "add");
    let (_, add_entry) = checked
        .registry
        .lookup(&add_ident)
        .expect("TestApp.add missing from registry");

    match &add_entry.kind {
        GlobalKind::Function(definition) => {
            let sig = definition
                .signature
                .as_ref()
                .expect("expected lifted signature");
            assert_eq!(sig.params.len(), 2);
            assert_eq!(sig.params[0].name, "a");
            assert_eq!(sig.params[1].name, "b");
            assert_eq!(sig.params[0].ty, int);
            assert_eq!(sig.params[1].ty, int);
            assert_eq!(sig.return_type, int);
        }
        other => panic!("expected function, got {other:?}"),
    }
}

#[test]
fn return_type_propagates_through_arithmetic() {
    // Exercises `resolve_call` returning a `ResolvedType` that the
    // surrounding expression (`+ 1`) then type-checks against.
    let source = "
        def answer -> Int
          42
        end

        answer() + 1
        ";

    let checked = typecheck(&dedent(source));
    let int = global_leaf(&checked, "Int");
    let trailing = trailing_expr(&checked);
    assert_eq!(trailing.resolution, int);
}

#[test]
fn arity_mismatch_diagnoses() {
    let source = "
        def add(a: Int) -> Int
          1
        end

        def add(a: Int, b: Int, c: Int) -> Int
          3
        end

        add(1, 2)
        ";

    let failure = typecheck_fail(&dedent(source));
    let diagnostic = failure
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.message.contains("has no arity 2"))
        .expect("expected arity diagnostic");
    assert_eq!(diagnostic.hint.as_deref(), Some("did you mean `add(_)`?"));
}

#[test]
fn arg_type_mismatch_diagnoses() {
    let source = "
        def only_int(a: Int) -> Int
          1
        end

        only_int(true)
        ";

    assert_script_fails_with(source, &["expects `Int`", "got `Bool`"]);
}

#[test]
fn unknown_callee_diagnoses() {
    assert_script_fails_with("missing()\n", &["unknown function `missing`"]);
}

#[test]
fn wrong_kind_callee_diagnoses() {
    let source = "
        Int()
        ";

    let failure = typecheck_fail(&dedent(source));
    let messages = diagnostic_messages(&failure);
    // `Int` is a struct (stdlib stub), so calling it should fail
    // the wrong-kind branch. The resolver sees `Int` as an Ident
    // resolving to `Global.Int` under the current lookup, but
    // since we only look up in `PACKAGE`, this actually surfaces
    // as unknown-callee (no `TestApp.Int`). That's the expected
    // behaviour for this slice: primitives are only visible to
    // the signature resolver. The test documents that `Int()` is
    // diagnosed one way or another.
    assert!(
        messages
            .iter()
            .any(|m| m.contains("unknown function `Int`") || m.contains("not a function")),
        "expected wrong-kind-or-unknown diagnostic, got {messages:?}",
    );
}

#[test]
fn a_callee_that_is_not_a_function_diagnoses() {
    assert_script_fails_with(
        "(42)()\n",
        &["cannot call this value because it is `Int`, not a function"],
    );
}

/// The one error that `source` reports.
fn only_error(source: &str) -> Diagnostic {
    let failure = typecheck_fail(&dedent(source));
    let [diagnostic] = failure.diagnostics.as_slice() else {
        panic!("expected one error, got {:?}", failure.diagnostics);
    };
    diagnostic.clone()
}

/// The text a fix inserts. The edit must not remove source text.
fn inserted_text(diagnostic: &Diagnostic) -> &str {
    let fix = diagnostic.fix.as_ref().expect("the error carries a fix");
    let [edit] = fix.edits.as_slice() else {
        panic!("expected one edit, got {:?}", fix.edits);
    };
    assert_eq!(edit.span.start, edit.span.end, "the edit only inserts");
    &edit.replacement
}

#[test]
fn a_second_argument_list_needs_apply() {
    let diagnostic = only_error(
        "
        def add(a: Int) -> (Int -> Int)
          fn b -> a + b end
        end

        add(1)(2)
        ",
    );
    assert_eq!(
        diagnostic.message,
        "only a function can be called with `(...)`"
    );
    assert_eq!(
        diagnostic.hint.as_deref(),
        Some("call this closure with `.apply(...)`")
    );
    assert_eq!(inserted_text(&diagnostic), ".apply");
}

#[test]
fn a_closure_in_a_field_is_not_a_method() {
    let diagnostic = only_error(
        "
        struct Button
          on_click: (Int -> Int)
        end

        button = Button{on_click: fn x -> x end}
        button.on_click(5)
        ",
    );
    assert_eq!(
        diagnostic.message,
        "`on_click` is a field of `TestApp.Button`, not a method"
    );
    assert_eq!(
        diagnostic.hint.as_deref(),
        Some("call the closure in it with `button.on_click.apply(_)`")
    );
    assert_eq!(inserted_text(&diagnostic), ".apply");
}

#[test]
fn a_method_wins_over_a_closure_field_of_the_same_name() {
    let source = "
        struct Hooks
          run: (Int -> String)

          def run(self, x: Int) -> Int
            x
          end
        end

        hooks = Hooks{run: fn x -> \"#{x}\" end}
        hooks.run(1)
        ";

    let checked = typecheck(&dedent(source));
    let call = trailing_expr(&checked);
    assert!(matches!(call.kind, ExprKind::MethodCall { .. }));
    assert_eq!(call.resolution, global_leaf(&checked, "Int"));
}

/// `source` reports only `message` with `hint`, and the fix adds
/// `.apply`.
fn assert_needs_apply(source: &str, message: &str, hint: &str) {
    let diagnostic = only_error(source);
    assert_eq!(diagnostic.message, message);
    assert_eq!(diagnostic.hint.as_deref(), Some(hint));
    assert!(diagnostic.related.is_none(), "no function takes the call");
    assert_eq!(inserted_text(&diagnostic), ".apply");
}

/// `source` reports only `message` with `hint`. The error shows the
/// function that the local hides, and it has no fix.
fn assert_hides_function(source: &str, message: &str, hint: &str) {
    let diagnostic = only_error(source);
    assert_eq!(diagnostic.message, message);
    assert_eq!(diagnostic.hint.as_deref(), Some(hint));
    assert!(diagnostic.fix.is_none(), "the call has two repairs");
    let related = diagnostic.related.expect("the error shows the function");
    assert_eq!(related.message, "the function is declared here");
}

#[test]
fn a_local_closure_needs_apply() {
    assert_needs_apply(
        "
        inc = fn (x: Int) -> x + 1 end
        inc(1)
        ",
        "`inc` is a closure, not a function",
        "call it with `inc.apply(_)`",
    );
}

#[test]
fn a_local_closure_with_no_parameters_needs_apply() {
    assert_needs_apply(
        "
        answer = fn -> 42 end
        answer()
        ",
        "`answer` is a closure, not a function",
        "call it with `answer.apply()`",
    );
}

#[test]
fn a_direct_call_of_a_closure_keeps_the_type_the_closure_returns() {
    assert_needs_apply(
        "
        inc = fn (x: Int) -> x + 1 end
        total: Int = inc(1) + 1
        total.print()
        ",
        "`inc` is a closure, not a function",
        "call it with `inc.apply(_)`",
    );
}

#[test]
fn a_direct_call_with_a_wrong_number_of_arguments_gives_one_error() {
    assert_needs_apply(
        "
        inc = fn (x: Int) -> x + 1 end
        inc(1, 2)
        ",
        "`inc` is a closure, not a function",
        "call it with `inc.apply(_)`",
    );
}

#[test]
fn a_local_closure_hides_a_package_function() {
    assert_hides_function(
        "
        def inc(x: Int) -> Int
          x + 1
        end

        inc = fn (x: Int) -> x + 100 end
        inc(1)
        ",
        "`inc` is a closure, not a function",
        "call the closure with `inc.apply(_)`, or the function with `TestApp.inc(_)`",
    );
}

#[test]
fn a_local_closure_hides_a_function_of_another_arity() {
    assert_hides_function(
        "
        def inc(x: Int, by: Int) -> Int
          x + by
        end

        inc = fn (x: Int) -> x + 100 end
        inc(1, 2)
        ",
        "`inc` is a closure, not a function",
        "call the function with `TestApp.inc(_, _)`",
    );
}

#[test]
fn a_local_that_is_not_a_closure_hides_a_package_function() {
    assert_hides_function(
        "
        def count(x: Int) -> Int
          x
        end

        count = 3
        count(1)
        ",
        "cannot call `count` because it is `Int`, not a function",
        "call the function with `TestApp.count(_)`",
    );
}

#[test]
fn a_local_closure_hides_a_method_of_the_type() {
    assert_hides_function(
        "
        struct Tracker
          id: Int

          def score(self) -> Int
            self.id
          end

          def rank(self, score: (Tracker -> Int)) -> Int
            score(self)
          end
        end
        ",
        "`score` is a closure, not a function",
        "call the closure with `score.apply(_)`, or the function with `self.score()`",
    );
}

#[test]
fn a_local_closure_hides_a_function_that_fills_a_default() {
    assert_hides_function(
        "
        def scale(x: Int, by: Int = 2) -> Int
          x * by
        end

        scale = fn (x: Int) -> x end
        scale(1)
        ",
        "`scale` is a closure, not a function",
        "call the closure with `scale.apply(_)`, or the function with `TestApp.scale(_)`",
    );
}

#[test]
fn a_new_function_does_not_change_a_call_of_a_local_closure() {
    let call = "
        show = fn (x: Int) -> \"#{x}\" end
        show.apply(1)
        ";
    let function = "
        def show(x: Int) -> Int
          x
        end
        ";

    for source in [dedent(call), dedent(&format!("{function}{call}"))] {
        let checked = typecheck(&source);
        assert_eq!(
            trailing_expr(&checked).resolution,
            global_leaf(&checked, "String"),
            "the closure returns `String` and the function returns `Int`",
        );
    }
}

#[test]
fn a_local_can_share_a_name_with_a_function() {
    let source = "
        def port(x: Int) -> Int
          x
        end

        def same(x: Int) -> Int
          x
        end

        def twice(f: (Int -> Int)) -> Int
          f.apply(f.apply(1))
        end

        port = 3
        port + 1
        same = fn (x: Int) -> x end
        twice(same)
        TestApp.same(1)
        ";

    typecheck(&dedent(source));
}

#[test]
fn named_args_diagnoses() {
    let source = "
        def add(a: Int, b: Int) -> Int
          1
        end

        add(a: 1, b: 2)
        ";

    let failure = typecheck_fail(&dedent(source));
    let messages = diagnostic_messages(&failure);
    assert!(
        messages.iter().any(|m| m.contains("named arguments")),
        "expected named-args diagnostic, got {messages:?}",
    );
    // Expect one diagnostic per named arg (2 in this test).
    let named_count = messages
        .iter()
        .filter(|m| m.contains("named arguments"))
        .count();
    assert_eq!(
        named_count, 2,
        "one diagnostic per named arg; got {messages:?}"
    );
}

#[test]
fn package_constant_called_as_function_diagnoses() {
    let failure = common::check_packages(
        &[
            ("Lib", "lib.koja", "const answer = 42\n"),
            ("TestApp", "main.kojs", "Lib.answer()\n"),
        ],
        koja_parser::ParseMode::Script,
    )
    .expect_err("calling a constant must fail");
    let messages = diagnostic_messages(&failure);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("cannot call `Lib.answer` because it is a constant")),
        "expected constant-callee diagnostic, got {messages:?}",
    );
}

#[test]
fn a_bare_call_reaches_a_sibling_in_an_extend_of_a_foreign_type() {
    let source = "
        extend String
          def twice(self) -> String
            doubled(self)
          end

          def doubled(s: String) -> String
            \"#{s}#{s}\"
          end
        end

        \"ab\".twice()
        ";

    typecheck(&dedent(source));
}

#[test]
fn a_bare_call_reaches_a_private_sibling_in_an_impl_of_a_foreign_type() {
    let source = "
        protocol Shout
          def shout(self) -> String
        end

        impl Shout for String
          def shout(self) -> String
            loud(self)
          end

          priv def loud(s: String) -> String
            \"#{s}!\"
          end
        end

        \"ab\".shout()
        ";

    typecheck(&dedent(source));
}

#[test]
fn a_sibling_on_a_foreign_type_wins_over_a_package_function() {
    // `twice` returns `String`, so the call typechecks only when it
    // reaches the sibling and not the package function.
    let source = "
        def doubled(s: String) -> Int
          0
        end

        extend String
          def twice(self) -> String
            doubled(self)
          end

          def doubled(s: String) -> String
            \"#{s}#{s}\"
          end
        end

        \"ab\".twice()
        ";

    typecheck(&dedent(source));
}

#[test]
fn a_sibling_on_a_foreign_type_with_another_arity_hides_a_package_function() {
    let source = "
        def doubled(s: String, times: Int) -> String
          s
        end

        extend String
          def twice(self) -> String
            doubled(self, 2)
          end

          def doubled(s: String) -> String
            \"#{s}#{s}\"
          end
        end
        ";

    assert_script_fails_with(source, &["function `String.doubled` has no arity 2"]);
}
