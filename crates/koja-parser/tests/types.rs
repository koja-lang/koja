//! Coverage for the type-expression grammar.
//!
//! Pins every `TypeExpr` variant: Named (single + dotted),
//! Generic, Function, Union, Self_, Unit, and the `>>` ambiguity
//! when nested generics close two levels at once
//! (`Map<String, List<Int>>`). Also pins the error and the fix for
//! the function type from before 0.22, `fn (A) -> B`.

use koja_ast::ast::{Item, TypeExpr, name_texts};
use koja_parser::{ParseMode, parse};

mod common;

use common::{
    error_hints, error_messages, first_field_type, first_function, first_protocol,
    parse_failing_with,
};

const OLD_FUNCTION_TYPE_MESSAGE: &str = "a function type is written `(A -> B)`";
const OLD_FUNCTION_TYPE_FIX: &str = "Write the type as `(A -> B)`";

#[test]
fn named_single_segment() {
    let ty = first_field_type(
        "
        struct S
          x: Int
        end
        ",
    );
    assert!(matches!(ty, TypeExpr::Named { path, .. } if path == vec!["Int"]));
}

#[test]
fn named_dotted_path() {
    // Package names are PascalCase, so a qualified type is two
    // `TypeIdent` segments stitched together with a dot.
    let ty = first_field_type(
        "
        struct S
          x: JSON.Decoder
        end
        ",
    );
    assert!(matches!(ty, TypeExpr::Named { path, .. } if name_texts(&path) == ["JSON", "Decoder"]));
}

#[test]
fn generic_single_arg() {
    let ty = first_field_type(
        "
        struct S
          x: List<Int>
        end
        ",
    );
    match ty {
        TypeExpr::Generic { path, args, .. } => {
            assert_eq!(path, vec!["List"]);
            assert_eq!(args.len(), 1);
        }
        other => panic!("expected Generic, got {other:?}"),
    }
}

#[test]
fn generic_multiple_args() {
    let ty = first_field_type(
        "
        struct S
          x: Map<String, Int>
        end
        ",
    );
    match ty {
        TypeExpr::Generic { args, .. } => assert_eq!(args.len(), 2),
        other => panic!("expected Generic, got {other:?}"),
    }
}

#[test]
fn nested_generics_close_with_gtgt() {
    let ty = first_field_type(
        "
        struct S
          x: Map<String, List<Int>>
        end
        ",
    );
    match ty {
        TypeExpr::Generic { args, .. } => {
            assert_eq!(args.len(), 2);
            assert!(matches!(args[1], TypeExpr::Generic { .. }));
        }
        other => panic!("expected Generic, got {other:?}"),
    }
}

#[test]
fn function_type_no_params() {
    let ty = first_field_type(
        "
        struct S
          callback: (-> Int)
        end
        ",
    );
    match ty {
        TypeExpr::Function { params, .. } => {
            assert!(params.is_empty());
        }
        other => panic!("expected Function, got {other:?}"),
    }
}

#[test]
fn function_type_with_params() {
    let ty = first_field_type(
        "
        struct S
          callback: (Int, String -> Bool)
        end
        ",
    );
    match ty {
        TypeExpr::Function { params, .. } => {
            assert_eq!(params.len(), 2);
        }
        other => panic!("expected Function, got {other:?}"),
    }
}

/// The parts of a function type, as `(params, return_type, error_type)`.
type FunctionParts = (Vec<TypeExpr>, TypeExpr, Option<TypeExpr>);

/// Parses `type_source` as the type of a struct field and returns the
/// parts of the function type.
fn function_type_parts(type_source: &str) -> FunctionParts {
    let source = format!("struct S\n  callback: {type_source}\nend\n");
    match first_field_type(&source) {
        TypeExpr::Function {
            params,
            return_type,
            error_type,
            ..
        } => (params, *return_type, error_type.map(|error| *error)),
        other => panic!("expected Function, got {other:?}"),
    }
}

fn is_named(ty: &TypeExpr, expected: &str) -> bool {
    matches!(ty, TypeExpr::Named { path, .. } if name_texts(path) == [expected])
}

#[test]
fn arrow_function_type_with_one_param() {
    let (params, return_type, error_type) = function_type_parts("(Int -> Bool)");
    assert_eq!(params.len(), 1);
    assert!(is_named(&params[0], "Int"));
    assert!(is_named(&return_type, "Bool"));
    assert!(error_type.is_none());
}

#[test]
fn arrow_function_type_with_many_params() {
    let (params, return_type, error_type) = function_type_parts("(Int, String -> Bool)");
    assert_eq!(params.len(), 2);
    assert!(is_named(&params[0], "Int"));
    assert!(is_named(&params[1], "String"));
    assert!(is_named(&return_type, "Bool"));
    assert!(error_type.is_none());
}

#[test]
fn arrow_function_type_with_no_params() {
    let (params, return_type, error_type) = function_type_parts("(-> Int)");
    assert!(params.is_empty());
    assert!(is_named(&return_type, "Int"));
    assert!(error_type.is_none());
}

#[test]
fn arrow_function_type_with_an_error_type() {
    let (params, return_type, error_type) = function_type_parts("(String -> Int ! ParseError)");
    assert_eq!(params.len(), 1);
    assert!(is_named(&return_type, "Int"));
    assert!(is_named(&error_type.expect("error type"), "ParseError"));
}

#[test]
fn arrow_function_type_with_a_union_of_error_types() {
    let (_, return_type, error_type) =
        function_type_parts("(String -> Int ! ParseError | IO.Error)");
    assert!(is_named(&return_type, "Int"));
    assert!(matches!(
        error_type,
        Some(TypeExpr::Union { types, .. }) if types.len() == 2
    ));
}

#[test]
fn arrow_function_type_with_only_an_error_type_returns_unit() {
    let (params, return_type, error_type) = function_type_parts("(String -> ! WriteError)");
    assert_eq!(params.len(), 1);
    assert!(matches!(return_type, TypeExpr::Unit { .. }));
    assert!(is_named(&error_type.expect("error type"), "WriteError"));
}

#[test]
fn arrow_function_type_with_no_params_and_only_an_error_type() {
    let (params, return_type, error_type) = function_type_parts("(-> ! WriteError)");
    assert!(params.is_empty());
    assert!(matches!(return_type, TypeExpr::Unit { .. }));
    assert!(is_named(&error_type.expect("error type"), "WriteError"));
}

#[test]
fn arrow_function_type_with_a_tuple_param() {
    let (params, return_type, _) = function_type_parts("((Int, Bool) -> Int)");
    assert_eq!(params.len(), 1);
    assert!(matches!(
        &params[0],
        TypeExpr::Tuple { elements, .. } if elements.len() == 2
    ));
    assert!(is_named(&return_type, "Int"));
}

#[test]
fn arrow_function_type_nests_in_a_param_and_a_return_type() {
    let (params, return_type, _) = function_type_parts("((Int -> Int) -> (String -> Bool))");
    assert_eq!(params.len(), 1);
    assert!(matches!(&params[0], TypeExpr::Function { .. }));
    assert!(matches!(return_type, TypeExpr::Function { .. }));
}

#[test]
fn arrow_function_type_reads_across_lines() {
    let (params, return_type, error_type) =
        function_type_parts("(\n    Int,\n    String\n    -> Bool\n    ! ParseError\n  )");
    assert_eq!(params.len(), 2);
    assert!(is_named(&return_type, "Bool"));
    assert!(is_named(&error_type.expect("error type"), "ParseError"));
}

#[test]
fn arrow_function_type_is_a_union_member() {
    let ty = first_field_type(
        "
        struct S
          callback: (Int -> Int) | Nil
        end
        ",
    );
    match ty {
        TypeExpr::Union { types, .. } => {
            assert_eq!(types.len(), 2);
            assert!(matches!(&types[0], TypeExpr::Function { .. }));
        }
        other => panic!("expected Union, got {other:?}"),
    }
}

#[test]
fn arrow_function_type_is_a_generic_argument() {
    let ty = first_field_type(
        "
        struct S
          callbacks: List<(Int -> Int)>
        end
        ",
    );
    match ty {
        TypeExpr::Generic { args, .. } => {
            assert!(matches!(&args[0], TypeExpr::Function { .. }));
        }
        other => panic!("expected Generic, got {other:?}"),
    }
}

#[test]
fn paren_type_with_no_arrow_stays_a_tuple() {
    let ty = first_field_type(
        "
        struct S
          pair: (Int, String)
        end
        ",
    );
    assert!(matches!(
        ty,
        TypeExpr::Tuple { elements, .. } if elements.len() == 2
    ));
}

#[test]
fn arrow_function_type_rejects_a_comma_before_the_arrow() {
    parse_failing_with(
        "
        struct S
          callback: (Int, -> Int)
        end
        ",
        &["function types do not allow a trailing comma before `->`"],
    );
}

/// The source of a struct with one field of type `type_source`.
fn field_source(type_source: &str) -> String {
    format!("struct S\n  callback: {type_source}\nend\n")
}

/// `source` with each fix applied. An editor applies one fix and
/// parses again, so this does the same until no error has a fix.
fn apply_fixes(source: &str) -> String {
    let mut text = source.to_string();
    for _ in 0..8 {
        let result = parse(&text, ParseMode::File);
        let Some(fix) = result.errors.iter().find_map(|error| error.fix.as_deref()) else {
            return text;
        };
        text = fix.apply(&text);
    }
    panic!("the fixes do not come to an end in `{text}`");
}

/// Asserts that `old` as a field type gives one error for each old
/// function type in it, with `hints` in source order. The fixes give
/// `new`, and `old` parses to a function type.
fn assert_old_function_type(old: &str, new: &str, hints: &[&str]) {
    let source = field_source(old);
    let result = parse(&source, ParseMode::File);
    assert_eq!(
        error_messages(&result),
        vec![OLD_FUNCTION_TYPE_MESSAGE; hints.len()],
        "in `{old}`",
    );
    assert_eq!(error_hints(&result), hints, "in `{old}`");
    for error in &result.errors {
        let fix = error.fix.as_ref().expect("the error has a fix");
        assert_eq!(fix.title, OLD_FUNCTION_TYPE_FIX, "in `{old}`");
    }
    assert_eq!(apply_fixes(&source), field_source(new));
}

#[test]
fn old_function_type_gives_one_error() {
    assert_old_function_type(
        "fn (Int) -> Bool",
        "(Int -> Bool)",
        &["write `(Int -> Bool)`"],
    );
    assert_old_function_type(
        "fn (Int, String) -> Bool",
        "(Int, String -> Bool)",
        &["write `(Int, String -> Bool)`"],
    );
    assert_old_function_type("fn () -> Int", "(-> Int)", &["write `(-> Int)`"]);
    assert_old_function_type(
        "List<fn (Int) -> Int>",
        "List<(Int -> Int)>",
        &["write `(Int -> Int)`"],
    );
}

#[test]
fn old_function_type_parses_as_the_new_spelling() {
    let source = field_source("fn (Int, String) -> Bool");
    let result = parse(&source, ParseMode::File);
    let Some(Item::Struct(decl)) = result.ast.items.first() else {
        panic!("expected a struct, got {:?}", result.ast.items);
    };
    let TypeExpr::Function {
        params,
        return_type,
        error_type,
        ..
    } = &decl.fields[0].type_expr
    else {
        panic!("expected Function, got {:?}", decl.fields[0].type_expr);
    };
    assert_eq!(params.len(), 2);
    assert!(is_named(return_type, "Bool"));
    assert!(error_type.is_none());
}

/// Each old function type gets its own error. The hint for the outer
/// type shows the inner type in the new spelling too.
#[test]
fn old_function_type_inside_another_gives_two_errors() {
    assert_old_function_type(
        "fn (fn (Int) -> Int) -> Bool",
        "((Int -> Int) -> Bool)",
        &["write `((Int -> Int) -> Bool)`", "write `(Int -> Int)`"],
    );
    assert_old_function_type(
        "fn (Int) -> fn (Int) -> Int",
        "(Int -> (Int -> Int))",
        &["write `(Int -> (Int -> Int))`", "write `(Int -> Int)`"],
    );
}

#[test]
fn old_function_type_with_a_list_across_lines_gives_one_error() {
    assert_old_function_type(
        "fn (\n    Int,\n    String,\n  ) -> Bool",
        "(\n    Int,\n    String -> Bool)",
        &["write `(Int, String -> Bool)`"],
    );
}

#[test]
fn old_function_type_with_no_arrow_gives_only_the_error_for_the_arrow() {
    let result = parse_failing_with(&field_source("fn (Int) Bool"), &["expected `->`"]);
    let messages = error_messages(&result);
    assert!(
        !messages.contains(&OLD_FUNCTION_TYPE_MESSAGE.to_string()),
        "{messages:?}",
    );
}

#[test]
fn union_type() {
    let ty = first_field_type(
        "
        struct S
          x: Int | String | Bool
        end
        ",
    );
    match ty {
        TypeExpr::Union { types, .. } => assert_eq!(types.len(), 3),
        other => panic!("expected Union, got {other:?}"),
    }
}

#[test]
fn self_type_inside_protocol() {
    let p = first_protocol(
        "
        protocol Show
          def show(self) -> Self
        end
        ",
    );
    assert!(matches!(
        p.methods[0].return_type,
        Some(TypeExpr::Self_ { .. })
    ));
}

#[test]
fn unit_return_type() {
    let f = first_function(
        "
        def run() -> ()
          ()
        end
        ",
    );
    assert!(matches!(f.return_type, Some(TypeExpr::Unit { .. })));
}

#[test]
fn package_qualified_generic_type() {
    let ty = first_field_type(
        "
        struct S
          x: Pkg.Container<Int>
        end
        ",
    );
    match ty {
        TypeExpr::Generic { path, .. } => {
            assert_eq!(name_texts(&path), ["Pkg", "Container"]);
        }
        other => panic!("expected Generic, got {other:?}"),
    }
}
