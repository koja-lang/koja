//! Typecheck coverage for trailing-expression-vs-declared-return
//! checking. When the
//! declared return type is non-Unit, the body's trailing statement
//! must be a `return` or a `Statement::Expr` whose resolution equals
//! the declared return type. Unit-returning functions skip the check, and
//! upstream-failed expressions stay quiet to avoid pile-on
//! diagnostics.

use koja_ast::util::dedent;

mod common;

use common::{
    assert_script_fails_with, diagnostic_messages, typecheck_file_fail,
    typecheck_script as typecheck, typecheck_script_fail as typecheck_fail,
};

#[test]
fn matching_trailing_expr_type_succeeds() {
    let source = "
        def answer -> Int
          42
        end
        ";

    typecheck(&dedent(source));
}

#[test]
fn unit_return_accepts_arbitrary_trailing_expr() {
    let source = "
        def ignore_value
          42
        end
        ";

    typecheck(&dedent(source));
}

#[test]
fn mismatched_trailing_expr_type_diagnoses() {
    let source = "
        def answer -> Int
          \"forty-two\"
        end
        ";

    assert_script_fails_with(source, &["return type mismatch", "answer"]);
}

#[test]
fn empty_body_with_non_unit_return_diagnoses() {
    let source = "
        def answer -> Int
        end
        ";

    assert_script_fails_with(source, &["return type mismatch", "empty body"]);
}

#[test]
fn trailing_assignment_with_non_unit_return_diagnoses() {
    let source = "
        def answer -> Int
          x = 42
        end
        ";

    assert_script_fails_with(source, &["return type mismatch", "non-expression"]);
}

#[test]
fn function_can_end_with_a_return() {
    let source = "
        def answer -> Int
          return 42
        end
        ";

    typecheck(&dedent(source));
}

#[test]
fn trailing_return_of_another_type_diagnoses_once() {
    // The `return` site reports the mismatch. The check of the last
    // statement adds no second diagnostic.
    let source = "
        def answer -> Int
          return \"forty-two\"
        end
        ";

    let failure = typecheck_fail(&dedent(source));
    assert_eq!(
        diagnostic_messages(&failure),
        vec!["return type mismatch. Expected `Int`, found `String`"],
    );
}

#[test]
fn valued_return_in_unit_function_fix_drops_the_value() {
    let source = dedent(
        "
        def shout(flag: Bool)
          if flag
            return 42
          end
        end
        ",
    );
    let failure = typecheck_file_fail(&source);
    let diagnostic = failure
        .diagnostics
        .iter()
        .find(|d| d.message.contains("cannot return a value"))
        .expect("valued return diagnoses");
    let fix = diagnostic
        .fix
        .as_ref()
        .expect("valued return carries a fix");
    assert_eq!(fix.title, "Drop the return value");
    assert_eq!(
        fix.apply(&source),
        dedent(
            "
            def shout(flag: Bool)
              if flag
                return
              end
            end
            ",
        )
    );
}

#[test]
fn valued_return_in_script_body_has_no_fix() {
    let failure = typecheck_fail(&dedent("return 42\n"));
    let diagnostic = failure
        .diagnostics
        .iter()
        .find(|d| d.message.contains("scripts do not return a value"))
        .expect("script return diagnoses");
    assert!(diagnostic.fix.is_none());
}

#[test]
fn upstream_unresolved_trailing_expr_does_not_pile_on() {
    // The trailing expression fails to resolve (`undefined`) which
    // emits its own diagnostic. The return-type check should stay
    // quiet so the user doesn't see a redundant mismatch.
    let source = "
        def answer -> Int
          undefined
        end
        ";

    let failure = typecheck_fail(&dedent(source));
    let messages = diagnostic_messages(&failure);
    assert!(
        !messages.iter().any(|m| m.contains("return type mismatch")),
        "return-type check should defer to the upstream diagnostic, got {messages:?}",
    );
}

#[test]
fn declared_return_matches_called_function_return_type() {
    let source = "
        def helper -> Int
          1
        end

        def caller -> Int
          helper()
        end
        ";

    typecheck(&dedent(source));
}

#[test]
fn declared_return_mismatches_called_function_return_type_diagnoses() {
    let source = "
        def helper -> Int
          1
        end

        def caller -> String
          helper()
        end
        ";

    assert_script_fails_with(source, &["return type mismatch", "caller"]);
}
