//! Coverage for every `Pattern` variant.
//!
//! Patterns appear in `match` arms, `for` loops, and destructuring
//! assignments. Each test exercises a representative source shape
//! and asserts the resulting AST variant. Combined, the tests pin
//! which syntactic shape maps to which pattern node.

use koja_ast::ast::{Literal, Pattern, TypeExpr, name_texts};

mod common;

use common::{first_match_arms, parse_failing_with};

/// True when `pattern` is the discard `_: type_name`.
fn is_discard(pattern: &Pattern, type_name: &str) -> bool {
    matches!(
        pattern,
        Pattern::TypedBinding {
            discard: true,
            name,
            type_expr: TypeExpr::Named { path, .. },
            ..
        } if name == "_" && name_texts(path) == [type_name]
    )
}

#[test]
fn wildcard_pattern() {
    let arms = first_match_arms(
        "
        def run
          match x
            _ -> 0
          end
        end
        ",
    );
    assert!(matches!(arms[0].pattern, Pattern::Wildcard { .. }));
}

#[test]
fn typed_binding_discard_pattern() {
    let arms = first_match_arms(
        "
        def run
          match pet
            _: Cat -> 1
            _: Dog -> 2
            _ -> 0
          end
        end
        ",
    );
    assert!(is_discard(&arms[0].pattern, "Cat"));
    assert!(is_discard(&arms[1].pattern, "Dog"));
    assert!(matches!(arms[2].pattern, Pattern::Wildcard { .. }));
}

#[test]
fn typed_binding_discard_of_a_union_type() {
    let arms = first_match_arms(
        "
        def run
          match value
            _: Bool | String -> 1
            _ -> 0
          end
        end
        ",
    );
    assert!(matches!(
        &arms[0].pattern,
        Pattern::TypedBinding {
            discard: true,
            type_expr: TypeExpr::Union { types, .. },
            ..
        } if types.len() == 2
    ));
}

#[test]
fn typed_binding_discard_in_an_enum_payload() {
    let arms = first_match_arms(
        "
        def run
          match found
            Option.Some(_: Int) -> 1
            _ -> 0
          end
        end
        ",
    );
    let Pattern::EnumTuple { elements, .. } = &arms[0].pattern else {
        panic!("expected EnumTuple, got {:?}", arms[0].pattern);
    };
    assert!(is_discard(&elements[0], "Int"));
}

#[test]
fn typed_binding_discard_in_a_tuple_element() {
    let arms = first_match_arms(
        "
        def run
          match pair
            (_: Int, rest) -> 1
            _ -> 0
          end
        end
        ",
    );
    let Pattern::Tuple { elements, .. } = &arms[0].pattern else {
        panic!("expected Tuple, got {:?}", arms[0].pattern);
    };
    assert!(is_discard(&elements[0], "Int"));
    assert!(matches!(elements[1], Pattern::Binding { .. }));
}

#[test]
fn typed_binding_discard_in_a_struct_field() {
    let arms = first_match_arms(
        "
        def run
          match home
            Home{pet: _: Cat, size: size} -> size
            _ -> 0
          end
        end
        ",
    );
    let Pattern::Struct { fields, .. } = &arms[0].pattern else {
        panic!("expected Struct, got {:?}", arms[0].pattern);
    };
    assert!(is_discard(&fields[0].pattern, "Cat"));
}

#[test]
fn typed_binding_with_a_name_is_not_a_discard() {
    // Only the bare `_` is a discard. A name such as `_dog` is a
    // name that the arm body can read.
    let arms = first_match_arms(
        "
        def run
          match pet
            cat: Cat -> 1
            _dog: Dog -> 2
          end
        end
        ",
    );
    for arm in &arms {
        assert!(matches!(
            arm.pattern,
            Pattern::TypedBinding { discard: false, .. }
        ));
    }
}

#[test]
fn binding_pattern() {
    let arms = first_match_arms(
        "
        def run
          match x
            n -> n
          end
        end
        ",
    );
    assert!(matches!(arms[0].pattern, Pattern::Binding { ref name, .. } if name == "n"));
}

#[test]
fn literal_int_pattern() {
    let arms = first_match_arms(
        "
        def run
          match x
            42 -> 1
            _ -> 0
          end
        end
        ",
    );
    assert!(matches!(arms[0].pattern, Pattern::Literal { .. }));
}

#[test]
fn literal_string_pattern() {
    let arms = first_match_arms(
        "
        def run
          match x
            \"hello\" -> 1
            _ -> 0
          end
        end
        ",
    );
    assert!(matches!(arms[0].pattern, Pattern::Literal { .. }));
}

/// Multiline string patterns share `parse_string_expr`'s dedent
/// semantics (closing-quote column is the indent oracle, leading /
/// trailing newlines stripped), so a pattern and an identical
/// expression always agree on the matched text.
#[test]
fn literal_multiline_string_pattern() {
    let arms = first_match_arms(
        r#"
        def run
          match x
            """
            hello
            world
            """ -> 1
            _ -> 0
          end
        end
        "#,
    );
    let Pattern::Literal {
        value: Literal::String(text),
        ..
    } = &arms[0].pattern
    else {
        panic!("expected string literal pattern, got {:?}", arms[0].pattern);
    };
    assert_eq!(text, "hello\nworld");
}

#[test]
fn string_pattern_with_interpolation_is_diagnosed() {
    parse_failing_with(
        "
        def run
          match x
            \"a#{y}b\" -> 1
            _ -> 0
          end
        end
        ",
        &["string patterns cannot contain"],
    );
}

#[test]
fn literal_bool_pattern() {
    let arms = first_match_arms(
        "
        def run
          match x
            true -> 1
            false -> 0
          end
        end
        ",
    );
    assert!(matches!(arms[0].pattern, Pattern::Literal { .. }));
    assert!(matches!(arms[1].pattern, Pattern::Literal { .. }));
}

#[test]
fn or_pattern() {
    let arms = first_match_arms(
        "
        def run
          match x
            1 | 2 | 3 -> \"small\"
            _ -> \"big\"
          end
        end
        ",
    );
    match &arms[0].pattern {
        Pattern::Or { patterns, .. } => assert_eq!(patterns.len(), 3),
        other => panic!("expected Or, got {other:?}"),
    }
}

#[test]
fn list_pattern() {
    let arms = first_match_arms(
        "
        def run
          match items
            [a, b] -> a
            _ -> 0
          end
        end
        ",
    );
    match &arms[0].pattern {
        Pattern::List { elements, .. } => assert_eq!(elements.len(), 2),
        other => panic!("expected List, got {other:?}"),
    }
}

#[test]
fn enum_unit_variant_pattern() {
    let arms = first_match_arms(
        "
        def run
          match c
            Color.Red -> 1
            _ -> 0
          end
        end
        ",
    );
    match &arms[0].pattern {
        Pattern::EnumUnit {
            type_path, variant, ..
        } => {
            assert_eq!(name_texts(type_path), ["Color"]);
            assert_eq!(variant, "Red");
        }
        other => panic!("expected EnumUnit, got {other:?}"),
    }
}

#[test]
fn enum_tuple_variant_pattern() {
    let arms = first_match_arms(
        "
        def run
          match o
            Option.Some(x) -> x
            Option.None -> 0
          end
        end
        ",
    );
    match &arms[0].pattern {
        Pattern::EnumTuple {
            variant, elements, ..
        } => {
            assert_eq!(variant, "Some");
            assert_eq!(elements.len(), 1);
        }
        other => panic!("expected EnumTuple, got {other:?}"),
    }
}

#[test]
fn enum_struct_variant_pattern() {
    let arms = first_match_arms(
        "
        def run
          match s
            Shape.Rect { width: w, height: h } -> w * h
            _ -> 0
          end
        end
        ",
    );
    match &arms[0].pattern {
        Pattern::EnumStruct {
            variant, fields, ..
        } => {
            assert_eq!(variant, "Rect");
            assert_eq!(fields.len(), 2);
        }
        other => panic!("expected EnumStruct, got {other:?}"),
    }
}

#[test]
fn constructor_shorthand_pattern() {
    let arms = first_match_arms(
        "
        def run
          match r
            Ok(x) -> x
            Err(_) -> 0
          end
        end
        ",
    );
    match &arms[0].pattern {
        Pattern::Constructor { name, elements, .. } => {
            assert_eq!(name, "Ok");
            assert_eq!(elements.len(), 1);
        }
        other => panic!("expected Constructor, got {other:?}"),
    }
}

#[test]
fn struct_destructure_pattern() {
    let arms = first_match_arms(
        "
        def run
          match p
            Point { x: a, y: b } -> a + b
            _ -> 0
          end
        end
        ",
    );
    match &arms[0].pattern {
        Pattern::Struct {
            type_path, fields, ..
        } => {
            assert_eq!(name_texts(type_path), ["Point"]);
            assert_eq!(fields.len(), 2);
        }
        other => panic!("expected Struct, got {other:?}"),
    }
}

#[test]
fn binary_pattern() {
    let arms = first_match_arms(
        "
        def run
          match data
            <<header::8, payload::16 big>> -> header
            <<>> -> 0
          end
        end
        ",
    );
    match &arms[0].pattern {
        Pattern::Binary { segments, .. } => assert_eq!(segments.len(), 2),
        other => panic!("expected Binary, got {other:?}"),
    }
}

#[test]
fn package_qualified_enum_unit_pattern() {
    let arms = first_match_arms(
        "
        def run
          match c
            Pkg.Color.Red -> 1
            _ -> 0
          end
        end
        ",
    );
    match &arms[0].pattern {
        Pattern::EnumUnit {
            type_path, variant, ..
        } => {
            assert_eq!(name_texts(type_path), ["Pkg", "Color"]);
            assert_eq!(variant, "Red");
        }
        other => panic!("expected EnumUnit, got {other:?}"),
    }
}
