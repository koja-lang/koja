//! End-to-end pinning for parser error messages.
//!
//! These tests are intentionally substring-based (via `contains`)
//! rather than exact-equality so the wording of any single message
//! can be tightened without invalidating dozens of unrelated tests.
//! If a message moves materially, update the substring here so the
//! test still pins the *spirit* of the diagnostic.

use koja_ast::ast::{ExprKind, Item, Literal, Statement};
use koja_parser::ParseResult;

mod common;

use common::{
    assert_hint_contains, error_messages, parse_failing, parse_failing_script, parse_failing_with,
};

#[test]
fn unterminated_struct_emits_error() {
    parse_failing(
        "
        struct Open
          x: Int
        ",
    );
}

#[test]
fn priv_before_impl_is_rejected() {
    let result = parse_failing_with(
        "
        struct Point
          x: Int
        end

        priv impl Debug for Point
          def format(self) -> String
            \"p\"
          end
        end
        ",
        &["`priv` must be followed by"],
    );
    // Recovery still works. The impl block itself parses on the next pass.
    assert!(
        result
            .ast
            .items
            .iter()
            .any(|item| matches!(item, Item::Impl(_))),
        "expected the impl block to survive recovery",
    );
}

#[test]
fn priv_before_non_declaration_is_rejected() {
    parse_failing_with(
        "
        priv 42
        ",
        &["`priv` must be followed by"],
    );
}

#[test]
fn else_if_pins_user_facing_message() {
    let result = parse_failing_with(
        "
        def run
          if x
            1
          else if y
            2
          end
        end
        ",
        &["`else if` is not valid"],
    );
    assert_hint_contains(&result, "cond");
}

#[test]
fn tuple_trailing_comma_diagnostic_is_actionable() {
    parse_failing_with(
        "
        def run
          (1, 2,)
        end
        ",
        &["tuples do not allow trailing commas"],
    );
}

#[test]
fn cond_without_else_message() {
    parse_failing_with(
        "
        def run
          cond
            x > 0 -> 1
          end
        end
        ",
        &["cond requires an `else ->` arm"],
    );
}

#[test]
fn rescue_without_binder_diagnostic() {
    let result = parse_failing_with(
        "
        def run
          f() rescue -> 0 end
        end
        ",
        &["expected error binding after `rescue`"],
    );
    assert_hint_contains(&result, "rescue _ -> handler end");
}

#[test]
fn alias_path_must_be_qualified() {
    parse_failing_with(
        "
        alias tcp
        ",
        &["alias path must be `Package.Name`"],
    );
}

#[test]
fn annotation_without_declaration_diagnostic() {
    parse_failing_with(
        "
        @doc \"oops\"
        \"not a decl\"
        ",
        &["annotation must be followed by a declaration"],
    );
}

#[test]
fn annotation_in_protocol_must_precede_fn() {
    parse_failing_with(
        "
        protocol P
          @doc \"oops\"
          struct Bad
          end
        end
        ",
        &["annotation in protocol must be followed by a function signature"],
    );
}

#[test]
fn impl_body_rejects_random_decl() {
    parse_failing_with(
        "
        extend Foo
          struct Nested
          end
        end
        ",
        &["nested type and constant declarations are not valid in `impl` or `extend` blocks"],
    );
}

#[test]
fn invalid_assignment_target_emits_hint() {
    let result = parse_failing_with(
        "
        def run
          1 + 2 = 5
        end
        ",
        &["invalid assignment target"],
    );
    assert_hint_contains(&result, "variables and fields");
}

#[test]
fn diagnostics_have_well_formed_spans() {
    let result = parse_failing("def x\n  (1, 2,)\nend\n");
    for diag in &result.errors {
        assert!(
            diag.span.end.offset >= diag.span.start.offset,
            "span has end before start: {:?}",
            diag.span,
        );
    }
}

#[test]
fn top_level_bare_expression_in_file_mode_is_an_error() {
    parse_failing(
        "
        42 + 17
        ",
    );
}

#[test]
fn diagnostic_messages_are_non_empty() {
    // Sanity: no diagnostic ever ships with an empty message.
    let result = parse_failing("def x\n  (1, 2)\nend\n@@@");
    for diag in &result.errors {
        assert!(!diag.message.is_empty());
    }
}

#[test]
fn unclosed_paren_renders_both_tokens_readably() {
    parse_failing_with("def foo(", &["expected `)`, found end of file"]);
}

#[test]
fn missing_end_renders_keyword_and_keeps_hint() {
    let result = parse_failing_with(
        "
        def foo
          1
        ",
        &["keyword `end`"],
    );
    assert_hint_contains(&result, "must be closed with 'end'");
}

#[test]
fn lowercase_struct_name_includes_found_identifier() {
    parse_failing_with(
        "
        struct point
        end
        ",
        &["expected type identifier, found identifier `point`"],
    );
}

#[test]
fn keyword_as_function_name_renders_keyword() {
    parse_failing_with(
        "
        def match(x: Int)
        end
        ",
        &["expected identifier, found keyword `match`"],
    );
}

#[test]
fn unclosed_generic_renders_expected_gt() {
    parse_failing_with(
        "
        def f(x: List<Int)
        end
        ",
        &["expected `>`, found `)`"],
    );
}

#[test]
fn stray_token_at_top_level_renders_lexeme() {
    parse_failing_with("}\n", &["unexpected token at top level: `}`"]);
}

#[test]
fn diagnostics_never_leak_debug_token_names() {
    // Guard against a `{:?}` regression: none of the internal enum
    // variant names may appear in any message across these fixtures.
    let sources = [
        "def foo(",
        "def foo\n  1\n",
        "struct point\nend\n",
        "def match(x: Int)\nend\n",
        "def f(x: List<Int)\nend\n",
        "}\n",
        "const = 1\n",
        "def run\n  x = match\nend\n",
    ];
    let debug_names = [
        "EndOfFile",
        "Newline",
        "RParen",
        "LParen",
        "RBrace",
        "LBrace",
        "TypeIdent",
        "Ident(",
        "IntLit",
    ];
    for src in sources {
        let result = parse_failing(src);
        for message in error_messages(&result) {
            for name in debug_names {
                assert!(
                    !message.contains(name),
                    "debug token name `{name}` leaked into message: {message}",
                );
            }
        }
    }
}

#[test]
fn break_in_assignment_is_rejected() {
    parse_failing_with(
        "
        def run
          value = break
        end
        ",
        &["`break` is only valid as a statement"],
    );
}

#[test]
fn return_in_call_argument_is_rejected() {
    parse_failing_with(
        "
        def run
          consume(return 1)
        end
        ",
        &["`return` is only valid as a statement"],
    );
}

#[test]
fn return_in_grouped_expression_is_rejected() {
    parse_failing_with(
        "
        def run
          (return 1)
        end
        ",
        &["`return` is only valid as a statement"],
    );
}

#[test]
fn return_in_ternary_branch_is_rejected() {
    parse_failing_with(
        "
        def run
          ready ? return 1 : 0
        end
        ",
        &["`return` is only valid as a statement"],
    );
}

#[test]
fn return_prefix_preserves_assignment_recovery() {
    let result = parse_failing_with(
        "
        def run
          value = return 1
        end
        ",
        &["`return` is only valid as a statement"],
    );
    let Item::Function(function) = &result.ast.items[0] else {
        panic!("expected function");
    };
    let Statement::Assignment { value, .. } = &function.body.as_ref().expect("body")[0] else {
        panic!("expected assignment");
    };
    assert!(matches!(
        value.kind,
        ExprKind::Literal {
            value: Literal::Int(_)
        }
    ));
}

/// Asserts that `result` holds one error for each entry of `heads`,
/// each for a short closure that is not a call argument, and that each
/// hint shows its block closure head.
fn assert_short_closure_outside_call(result: &ParseResult, heads: &[&str]) {
    assert_eq!(
        error_messages(result),
        vec!["short closures are only valid as call arguments"; heads.len()],
    );
    for head in heads {
        assert_hint_contains(result, &format!("write `{head} ... end` here"));
    }
}

#[test]
fn short_closure_in_a_binding_gives_one_error() {
    let result = parse_failing_script("transform = x -> x * 2");
    assert_short_closure_outside_call(&result, &["fn x ->"]);
}

#[test]
fn short_closure_in_parentheses_in_a_binding_gives_one_error() {
    let result = parse_failing_script("transform = (x -> x * 2)");
    assert_short_closure_outside_call(&result, &["fn x ->"]);
}

#[test]
fn short_closure_in_parentheses_in_a_call_argument_gives_one_error() {
    let result = parse_failing_script("apply(5, (x -> x * 2))");
    assert_short_closure_outside_call(&result, &["fn x ->"]);
}

#[test]
fn short_closure_in_a_list_gives_one_error() {
    let result = parse_failing_script("steps = [x -> x + 1]");
    assert_short_closure_outside_call(&result, &["fn x ->"]);
}

#[test]
fn short_closure_in_a_struct_field_gives_one_error() {
    let result = parse_failing_script("hooks = Hooks{each: x -> x + 1}");
    assert_short_closure_outside_call(&result, &["fn x ->"]);
}

#[test]
fn short_closure_in_a_struct_variant_field_gives_one_error() {
    let result = parse_failing_script("hook = Hook.Each{run: x -> x + 1}");
    assert_short_closure_outside_call(&result, &["fn x ->"]);
}

#[test]
fn short_closure_in_a_tuple_variant_argument_gives_one_error() {
    let result = parse_failing_script("hook = Hook.Each(x -> x + 1)");
    assert_short_closure_outside_call(&result, &["fn x ->"]);
    let result = parse_failing_script("hook = Hook.Both((a, b) -> a + b, 5)");
    assert_short_closure_outside_call(&result, &["fn (a, b) ->"]);
    let result = parse_failing_script("hook = Hooks.Hook.Each(_ -> 0)");
    assert_short_closure_outside_call(&result, &["fn _ ->"]);
}

#[test]
fn short_closure_after_return_gives_one_error() {
    let result = parse_failing(
        "
        def make() -> (Int -> Int)
          return x -> x + 1
        end
        ",
    );
    assert_short_closure_outside_call(&result, &["fn x ->"]);
}

#[test]
fn short_closure_in_the_body_of_a_short_closure_gives_one_error() {
    let result = parse_failing_script("apply(a -> b -> a + b)");
    assert_short_closure_outside_call(&result, &["fn b ->"]);
}

#[test]
fn short_closure_alone_in_a_function_body_gives_one_error() {
    let result = parse_failing(
        "
        def make() -> (Int -> Int)
          x -> x + 1
        end
        ",
    );
    assert_short_closure_outside_call(&result, &["fn x ->"]);
}

#[test]
fn short_closure_alone_on_a_line_of_a_block_closure_body_gives_one_error() {
    let result = parse_failing_script(
        "
        add = fn a ->
          b -> a + b
        end
        ",
    );
    assert_short_closure_outside_call(&result, &["fn b ->"]);
}

#[test]
fn short_closure_on_the_first_line_of_an_arm_body_gives_one_error() {
    let result = parse_failing(
        "
        def pick(double: Bool) -> (Int -> Int)
          match double
            true ->
              x -> x * 2

            false -> fn x -> x end
          end
        end
        ",
    );
    assert_short_closure_outside_call(&result, &["fn x ->"]);
}

#[test]
fn short_closure_on_the_line_of_a_match_arm_gives_one_error() {
    let result = parse_failing(
        "
        def pick(double: Bool) -> (Int -> Int)
          match double
            true -> x -> x * 2
            false -> fn x -> x end
          end
        end
        ",
    );
    assert_short_closure_outside_call(&result, &["fn x ->"]);
}

#[test]
fn short_closure_on_the_line_of_a_cond_arm_gives_one_error() {
    let result = parse_failing(
        "
        def sign(n: Int) -> (Int -> Int)
          cond
            n < 0 -> x -> 0 - x
            else -> fn x -> x end
          end
        end
        ",
    );
    assert_short_closure_outside_call(&result, &["fn x ->"]);
}

#[test]
fn short_closure_on_the_line_of_a_cond_else_gives_one_error() {
    let result = parse_failing(
        "
        def sign(n: Int) -> (Int -> Int)
          cond
            n < 0 -> fn x -> 0 - x end
            else -> x -> x
          end
        end
        ",
    );
    assert_short_closure_outside_call(&result, &["fn x ->"]);
}

#[test]
fn short_closure_on_the_line_of_a_block_closure_head_gives_one_error() {
    let result = parse_failing_script("add = fn a -> b -> a + b end");
    assert_short_closure_outside_call(&result, &["fn b ->"]);
}

#[test]
fn short_closure_in_the_then_branch_of_a_ternary_gives_one_error() {
    let result = parse_failing_script("step = up ? x -> x + 1 : fn y -> y - 1 end");
    assert_short_closure_outside_call(&result, &["fn x ->"]);
}

#[test]
fn short_closure_in_the_else_branch_of_a_ternary_gives_one_error() {
    let result = parse_failing_script("step = up ? fn x -> x + 1 end : y -> y - 1");
    assert_short_closure_outside_call(&result, &["fn y ->"]);
}

#[test]
fn short_closure_list_in_the_else_branch_of_a_ternary_gives_one_error() {
    let result = parse_failing_script("step = up ? fn x -> x + 1 end : (y: Int) -> y - 1");
    assert_short_closure_outside_call(&result, &["fn (y: Int) ->"]);
}

#[test]
fn short_closure_in_both_branches_of_a_ternary_gives_one_error_each() {
    let result = parse_failing_script("step = up ? x -> x + 1 : y -> y - 1");
    assert_short_closure_outside_call(&result, &["fn x ->", "fn y ->"]);
}

#[test]
fn short_closure_in_a_ternary_in_a_call_argument_gives_one_error_each() {
    let result = parse_failing_script("apply(5, up ? x -> x + 1 : y -> y - 1)");
    assert_short_closure_outside_call(&result, &["fn x ->", "fn y ->"]);
}

#[test]
fn short_closure_outside_a_call_with_a_bad_parameter_gives_one_error() {
    let result = parse_failing_script("step = x + 1 -> x");
    assert_eq!(
        error_messages(&result),
        vec!["expected closure parameter before `->`"],
    );
}

#[test]
fn short_closure_outside_a_call_with_a_partly_typed_list_gives_one_error() {
    let result = parse_failing_script("add = (a: Int, b) -> a + b");
    assert_eq!(
        error_messages(&result),
        vec!["closure parameters are all typed or all untyped"],
    );
}

#[test]
fn short_closure_alone_at_the_top_level_of_a_script_gives_one_error() {
    let result = parse_failing_script("_ -> 42");
    assert_short_closure_outside_call(&result, &["fn _ ->"]);
}

#[test]
fn short_closure_alone_shows_its_parameter_list_in_the_hint() {
    let result = parse_failing_script("(a: Int, b: Int) -> a + b");
    assert_short_closure_outside_call(&result, &["fn (a: Int, b: Int) ->"]);
}

#[test]
fn short_closure_alone_with_no_parameters_shows_the_empty_head() {
    let result = parse_failing_script("() -> 42");
    assert_short_closure_outside_call(&result, &["fn ->"]);
}

#[test]
fn short_closure_partly_typed_list_gives_one_error() {
    let result = parse_failing_script("total = list.reduce(0, (acc: Int, x) -> acc + x)");
    assert_eq!(
        error_messages(&result),
        vec!["closure parameters are all typed or all untyped"],
    );
    assert_hint_contains(&result, "as in `(a: Int, b: Int)`, or none, as in `(a, b)`");
}

#[test]
fn short_closure_tuple_pattern_param_reports_one_error() {
    let result = parse_failing_script("pairs.map(((a, b)) -> a)");
    assert_eq!(
        error_messages(&result),
        vec!["expected closure parameter, found `(`"],
    );
    assert_hint_contains(&result, "Destructuring patterns are not valid here");
}

#[test]
fn short_closure_expression_param_reports_one_error() {
    let result = parse_failing_script("fold((a + 1, b) -> a)");
    assert_eq!(
        error_messages(&result),
        vec!["expected `,` or `)` after closure parameter, found `+`"],
    );
}

#[test]
fn short_closure_expression_before_arrow_is_rejected() {
    let result = parse_failing_script("apply(x + 1 -> x)");
    assert_eq!(
        error_messages(&result),
        vec!["expected closure parameter before `->`"],
    );
    assert_hint_contains(&result, "a closure parameter is a name");
}

#[test]
fn short_closure_stray_angle_in_param_type_reports_one_error() {
    let result = parse_failing_script("apply((x: List<Int>>) -> 1)");
    assert_eq!(
        error_messages(&result),
        vec!["expected `,` or `)` after closure parameter, found `>`"],
    );
}
