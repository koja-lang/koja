//! Typecheck coverage for `match`. Pin the contract:
//!
//! - subject + arm bodies resolve under the same rules as anywhere else
//! - the surface expression's type is the join of every reaching arm tail
//!   (with `Never` as the lattice bottom: divergent arms don't constrain it)
//! - coverage is structural. Enum variants, `Bool`, tuples, structs and
//!   unions split into constructors and nested payload patterns combine,
//!   so `Some(Red)` + `Some(Green)` + `None` exhausts `Option<Color>`.
//!   Every other subject type needs a wildcard / binding catch-all
//! - a non-exhaustive match names a witness pattern for a missing case
//!   and carries a suggestion hint
//! - `pattern when expr -> body` guards resolve `expr` against `Bool` in
//!   the post-pattern-bind scope, and a guarded arm does not contribute
//!   to coverage
//! - struct destructure patterns (`Type{ field: x, ... }` for plain
//!   structs, `Type.Variant{ field: x, ... }` for struct-variant enums)
//!   resolve each named field against the declared roster, accept any
//!   nested pattern shape (wildcard / binding / literal / nested
//!   struct / nested enum), and stamp a `LocalId` on every binding.
//!   Omitted fields are implicit wildcards
//! - constructor shorthand (`Some(x)` / `None` against an enum subject)
//!   rewrites in place to the corresponding `EnumTuple` / `EnumUnit`,
//!   reusing every downstream invariant
//! - a typed binding (`name: Type`) narrows a union subject to one
//!   member or to a union of members. On any other subject the type
//!   must be the subject type, and the pattern binds the whole subject
//! - the unsupported pattern shape `Pattern::List` and literal patterns
//!   over non-primitive subjects diagnose feature gaps
//! - bindings stamp a `LocalId` on the AST node
//! - reachability fires warning-severity diagnostics for any arm (or
//!   or-pattern alternative) that earlier arms already cover, including
//!   nested payload coverage

use koja_ast::ast::{ExprKind, Pattern};
use koja_ast::identifier::{AnonymousKind, Resolution, ResolvedType};
use koja_ast::util::dedent;
use koja_typecheck::CheckedProgram;

mod common;

use common::{
    assert_script_fails_with, bool_type, function_body, global_named, int_type, last_expr,
    string_type, trailing_expr, trailing_resolution, typecheck_script as typecheck,
    typecheck_script_fail as typecheck_fail, warning_messages,
};

fn assert_missing_variant(source: &str, variant: &str) {
    let failure = typecheck_fail(&dedent(source));
    assert!(
        failure.diagnostics.iter().any(|diagnostic| {
            diagnostic.message.contains("not exhaustive") && diagnostic.message.contains(variant)
        }),
        "expected missing-{variant} diagnostic, got: {:?}",
        failure.diagnostics,
    );
}

#[test]
fn match_int_literal_arms_resolve_to_int() {
    let source = "
          match 1
            1 -> 10
            2 -> 20
            _ -> 30
          end
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
}

#[test]
fn match_string_literal_arms_resolve_to_int() {
    let source = "
          match \"hi\"
            \"hi\" -> 1
            _ -> 0
          end
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
}

#[test]
fn match_binding_arm_resolves_to_subject_type() {
    let source = "
          match 7
            x -> x
          end
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
}

#[test]
fn match_binding_stamps_local_id() {
    let source = "
          match 7
            x -> x
          end
        ";
    let checked = typecheck(&dedent(source));
    let match_expr = trailing_expr(&checked);
    let ExprKind::Match { arms, .. } = &match_expr.kind else {
        panic!("expected ExprKind::Match");
    };
    let Pattern::Binding { local_id, name, .. } = &arms[0].pattern else {
        panic!("expected Pattern::Binding for arm 0");
    };
    assert_eq!(name, "x");
    assert!(
        local_id.is_some(),
        "binding `x` should carry a stamped LocalId"
    );
}

#[test]
fn match_with_diverging_arms_resolves_to_else_type() {
    let source = "
        def pick -> Int
          match 1
            1 -> return 10
            _ -> 20
          end
        end

          pick()
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
}

#[test]
fn match_with_break_arm_resolves_to_the_other_arm_type() {
    let source = "
        def count -> Int
          total = 0
          while true
            step =
              match total
                3 -> break
                _ -> 1
              end
            total = total + step
          end
          total
        end

          count()
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
}

#[test]
fn match_without_catch_all_diagnoses() {
    let source = "
          match 1
            1 -> 10
            2 -> 20
          end
        ";
    assert_script_fails_with(source, &["must include a wildcard"]);
}

#[test]
fn match_with_mismatched_arms_diagnoses() {
    let source = "
          match 1
            1 -> 10
            _ -> false
          end
        ";
    assert_script_fails_with(source, &["match arms have inconsistent types"]);
}

#[test]
fn match_with_literal_type_mismatch_diagnoses() {
    let source = "
          match 1
            \"hi\" -> 10
            _ -> 20
          end
        ";
    assert_script_fails_with(source, &["does not match subject type"]);
}

#[test]
fn match_guard_resolves_against_pattern_locals() {
    let source = "
          match 7
            x when x > 0 -> 10
            _ -> 20
          end
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
    let match_expr = trailing_expr(&checked);
    let ExprKind::Match { arms, .. } = &match_expr.kind else {
        panic!("expected ExprKind::Match");
    };
    let Pattern::Binding { local_id, .. } = &arms[0].pattern else {
        panic!("expected Pattern::Binding for arm 0");
    };
    let binding_id = local_id.expect("binding should carry a stamped LocalId");
    let guard = arms[0].guard.as_ref().expect("arm 0 should carry a guard");
    let ExprKind::Binary { left, .. } = &guard.kind else {
        panic!("expected guard to be a Binary expression");
    };
    let ExprKind::Ident { resolution, .. } = &left.kind else {
        panic!("expected guard's left operand to be an Ident");
    };
    assert_eq!(
        *resolution,
        Resolution::Local(binding_id),
        "guard ident `x` should resolve to the arm's pattern binding",
    );
}

#[test]
fn match_guard_non_bool_diagnoses() {
    let source = "
          match 1
            x when x -> 10
            _ -> 20
          end
        ";
    assert_script_fails_with(source, &["`match arm guard` condition must be `Bool`"]);
}

#[test]
fn match_guarded_catch_all_does_not_close_chain() {
    let source = "
          match 1
            _ when 1 > 0 -> 10
          end
        ";
    assert_script_fails_with(
        source,
        &["must include a wildcard `_` or binding catch-all arm"],
    );
}

#[test]
fn match_guarded_enum_arm_does_not_count_as_coverage() {
    let source = "
        enum Color
          Red
          Green
        end

        def pick(c: Color) -> Int
          match c
            Color.Red when 1 > 0 -> 1
            Color.Green -> 2
          end
        end
        ";
    assert_missing_variant(source, "Red");
}

#[test]
fn match_string_subject_resolves() {
    let source = "
          match \"hi\"
            \"hi\" -> \"yes\"
            _ -> \"no\"
          end
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), string_type(&checked));
}

#[test]
fn match_unit_only_enum_no_catch_all_resolves() {
    let source = "
        enum Color
          Red
          Green
        end

        def pick(c: Color) -> Int
          match c
            Color.Red -> 1
            Color.Green -> 2
          end
        end

          pick(Color.Red)
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
}

#[test]
fn match_enum_missing_variant_diagnoses() {
    let source = "
        enum Color
          Red
          Green
          Blue
        end

        def pick(c: Color) -> Int
          match c
            Color.Red -> 1
            Color.Green -> 2
          end
        end
        ";
    assert_missing_variant(source, "Blue");
}

#[test]
fn match_enum_tuple_binding_stamps_local_id() {
    let source = "
        enum Box
          Some(Int)
          None
        end

        def unwrap(b: Box) -> Int
          match b
            Box.Some(x) -> x
            Box.None -> 0
          end
        end

          unwrap(Box.Some(7))
        ";
    let checked = typecheck(&dedent(source));
    let match_expr = last_expr(function_body(&checked, "unwrap"));
    let ExprKind::Match { arms, .. } = &match_expr.kind else {
        panic!("expected ExprKind::Match");
    };
    let Pattern::EnumTuple { elements, .. } = &arms[0].pattern else {
        panic!("expected Pattern::EnumTuple for arm 0");
    };
    let Pattern::Binding { local_id, name, .. } = &elements[0] else {
        panic!("expected Pattern::Binding inside the tuple");
    };
    assert_eq!(name, "x");
    assert!(
        local_id.is_some(),
        "payload binding `x` should carry a stamped LocalId"
    );
}

#[test]
fn match_enum_tuple_arity_mismatch_diagnoses() {
    let source = "
        enum Box
          Pair(Int, Int)
          None
        end

        def first(b: Box) -> Int
          match b
            Box.Pair(x) -> x
            Box.None -> 0
          end
        end
        ";
    assert_script_fails_with(source, &["expects 2 positional element"]);
}

#[test]
fn match_or_of_strings_resolves() {
    let source = "
          match \"a\"
            \"a\" | \"b\" | \"c\" -> 1
            _ -> 0
          end
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
}

#[test]
fn match_or_of_enum_units_resolves() {
    let source = "
        enum Lifecycle
          Shutdown
          Interrupt
          Reload
        end

        def classify(e: Lifecycle) -> Int
          match e
            Lifecycle.Shutdown | Lifecycle.Interrupt -> 0
            Lifecycle.Reload -> 1
          end
        end

          classify(Lifecycle.Reload)
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
}

#[test]
fn match_or_with_binding_diagnoses() {
    let source = "
          match 1
            x | 2 -> 0
            _ -> 0
          end
        ";
    assert_script_fails_with(source, &["only admits literal / enum-unit alternatives"]);
}

#[test]
fn match_arm_binding_does_not_leak_to_following_arm() {
    let source = "
          match 1
            x -> 0
            y -> y
          end
        ";
    let checked = typecheck(&dedent(source));
    let match_expr = trailing_expr(&checked);
    let ExprKind::Match { arms, .. } = &match_expr.kind else {
        panic!("expected ExprKind::Match");
    };
    let Pattern::Binding { local_id: x_id, .. } = &arms[0].pattern else {
        panic!("arm 0 should be a binding");
    };
    let Pattern::Binding { local_id: y_id, .. } = &arms[1].pattern else {
        panic!("arm 1 should be a binding");
    };
    assert!(x_id.is_some(), "binding `x` should have a LocalId");
    assert!(y_id.is_some(), "binding `y` should have a LocalId");
    assert_ne!(
        x_id, y_id,
        "per-arm bindings must mint distinct LocalIds (the snapshot/restore unwound `x`)",
    );
}

#[test]
fn match_struct_destructure_binds_resolve_against_field_types() {
    let source = "
        struct Point
          x: Int
          y: Int
        end

          match Point{x: 1, y: 2}
            Point{x: a, y: b} -> a + b
          end
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
    let match_expr = trailing_expr(&checked);
    let ExprKind::Match { arms, .. } = &match_expr.kind else {
        panic!("expected ExprKind::Match");
    };
    let Pattern::Struct { fields, .. } = &arms[0].pattern else {
        panic!("expected Pattern::Struct for arm 0");
    };
    assert_eq!(fields.len(), 2);
    for field in fields {
        let Pattern::Binding { local_id, .. } = &field.pattern else {
            panic!("expected Pattern::Binding inside the struct destructure");
        };
        assert!(
            local_id.is_some(),
            "field-pattern binding `{}` should carry a stamped LocalId",
            field.name,
        );
    }
}

#[test]
fn match_struct_destructure_unknown_field_diagnoses() {
    let source = "
        struct Point
          x: Int
          y: Int
        end

          match Point{x: 1, y: 2}
            Point{z: a} -> a
          end
        ";
    assert_script_fails_with(source, &["has no field `z`"]);
}

#[test]
fn match_struct_destructure_literal_field_resolves() {
    // Inverted from the old "non-binding field diagnoses": literal
    // patterns inside struct fields are accepted post Phase 4
    // follow-on. The arm's coverage is `Other` (not `CatchAll`) so
    // the outer match needs an explicit catch-all to typecheck.
    let source = "
        struct Point
          x: Int
          y: Int
        end

          match Point{x: 1, y: 2}
            Point{x: 1, y: b} -> b
            _other -> 0
          end
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
    let match_expr = trailing_expr(&checked);
    let ExprKind::Match { arms, .. } = &match_expr.kind else {
        panic!("expected ExprKind::Match");
    };
    let Pattern::Struct { fields, .. } = &arms[0].pattern else {
        panic!("expected Pattern::Struct for arm 0");
    };
    assert_eq!(fields.len(), 2);
    assert!(
        matches!(fields[0].pattern, Pattern::Literal { .. }),
        "field `x` should preserve the literal pattern shape",
    );
    let Pattern::Binding { local_id: y_id, .. } = &fields[1].pattern else {
        panic!("field `y` should be a binding");
    };
    assert!(y_id.is_some(), "binding `y` should have a stamped LocalId");
}

#[test]
fn match_struct_partial_omitted_fields_match_anything() {
    // `Point{x: 5}` lists only `x`, so `y` is an implicit wildcard.
    // The empty `Point{}` arm is the explicit full catch-all.
    let source = "
        struct Point
          x: Int
          y: Int
        end

        def classify(p: Point) -> Int
          match p
            Point{x: 5} -> 1
            Point{y: 9} -> 2
            Point{} -> 3
          end
        end

          classify(Point{x: 5, y: 1})
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
}

#[test]
fn match_nested_struct_inside_enum_tuple_resolves() {
    // `Option.Some(Point{x: 5})` nests a partial struct pattern
    // inside the tuple payload of an enum variant. Resolver must
    // recurse through both layers with the correct types.
    let source = "
        struct Point
          x: Int
          y: Int
        end

        def label(op: Option<Point>) -> Int
          match op
            Option.Some(Point{x: 5}) -> 1
            Option.Some(Point{x: x, y: y}) -> x + y
            Option.None -> 0
          end
        end

          label(Option.Some(Point{x: 5, y: 9}))
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
}

#[test]
fn match_enum_tuple_literal_payload_resolves() {
    // String + int literal payloads inside enum tuple patterns.
    // Mirrors the `nested_enum_pattern_literal` lang golden's
    // outer/inner discrimination shape.
    let source = "
        enum TokenKind
          Ident(String)
          Number(Int)
        end

        def classify(t: TokenKind) -> Int
          match t
            TokenKind.Ident(\"and\") -> 1
            TokenKind.Ident(_n) -> 2
            TokenKind.Number(0) -> 3
            TokenKind.Number(_v) -> 4
          end
        end

          classify(TokenKind.Ident(\"and\"))
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
}

#[test]
fn match_enum_tuple_with_literal_payload_requires_full_variant_coverage() {
    let source = "
        def classify(op: Option<Int>) -> Int
          match op
            Option.Some(5) -> 1
            Option.None -> 0
          end
        end

          classify(Option.Some(5))
        ";
    assert_missing_variant(source, "Some");
}

#[test]
fn match_enum_struct_with_literal_field_requires_full_variant_coverage() {
    let source = "
        enum Shape
          Rect{w: Int, h: Int}
          Circle{r: Int}
        end

        def classify(s: Shape) -> Int
          match s
            Shape.Rect{w: 1, h: 2} -> 10
            Shape.Circle{r: r} -> r
          end
        end

          classify(Shape.Circle{r: 7})
        ";
    assert_missing_variant(source, "Rect");
}

#[test]
fn match_nested_enum_payload_requires_full_outer_variant_coverage() {
    let source = "
        enum Color
          Red
          Green
        end

        def classify(op: Option<Color>) -> Int
          match op
            Option.Some(Color.Red) -> 1
            Option.None -> 0
          end
        end

          classify(Option.Some(Color.Green))
        ";
    assert_missing_variant(source, "Some");
}

#[test]
fn match_guarded_full_payload_does_not_exhaust_outer_variant() {
    let source = "
        def classify(op: Option<Int>) -> Int
          match op
            Option.Some(value) when value > 0 -> value
            Option.None -> 0
          end
        end

          classify(Option.Some(1))
        ";
    assert_missing_variant(source, "Some");
}

#[test]
fn match_some_with_distinct_enum_payloads_does_not_warn_unreachable() {
    // Narrowing inner patterns under the same outer variant
    // (`Some(Color.Red)` / `Some(Color.Green)`) are distinct rows,
    // and together with `None` they exhaust the subject without a
    // catch-all.
    let source = "
        enum Color
          Red
          Green
        end

        def classify(op: Option<Color>) -> Int
          match op
            Option.Some(Color.Red) -> 1
            Option.Some(Color.Green) -> 2
            Option.None -> 0
          end
        end

          classify(Option.Some(Color.Red))
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
    let warnings = warning_messages(&checked);
    assert!(
        warnings.is_empty(),
        "narrowing arms under the same outer variant should not warn, got: {warnings:?}",
    );
}

#[test]
fn match_some_binding_then_none_exhausts_without_catch_all() {
    let source = "
        def classify(op: Option<Int>) -> Int
          match op
            Option.Some(_) -> 1
            Option.None -> 0
          end
        end

          classify(Option.None)
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
    let warnings = warning_messages(&checked);
    assert!(
        warnings.is_empty(),
        "Some(_) + None should be exhaustive without warnings, got: {warnings:?}",
    );
}

#[test]
fn match_some_binding_then_narrow_some_warns_unreachable() {
    // `Some(x)` is a full witness for `Some` (binding is a
    // catch-all), so the narrower `Some(Color.Red)` arm is dead.
    let source = "
        enum Color
          Red
          Green
        end

        def classify(op: Option<Color>) -> Int
          match op
            Option.Some(x) -> 1
            Option.Some(Color.Red) -> 2
            _ -> 0
          end
        end

          classify(Option.Some(Color.Red))
        ";
    let checked = typecheck(&dedent(source));
    let warnings = warning_messages(&checked);
    assert!(
        warnings
            .iter()
            .any(|m| m.contains("unreachable") && m.contains("already match every value")),
        "expected unreachable-variant warning after Some(x), got: {warnings:?}",
    );
}

#[test]
fn match_distinct_some_literal_payloads_require_full_variant_coverage() {
    // `Some(1)` and `Some(2)` narrow on disjoint primitive
    // literals but do not cover every possible `Some`.
    let source = "
        def classify(op: Option<Int>) -> Int
          match op
            Option.Some(1) -> 1
            Option.Some(2) -> 2
            Option.None -> 0
          end
        end

          classify(Option.Some(1))
        ";
    assert_missing_variant(source, "Some");
}

#[test]
fn match_enum_tuple_with_bindings_only_still_covers_variant() {
    // `Option.Some(x)` with a plain binding does cover every
    // Some, since bindings are catch-alls. The match is exhaustive
    // without an extra catch-all arm.
    let source = "
        def classify(op: Option<Int>) -> Int
          match op
            Option.Some(x) -> x
            Option.None -> 0
          end
        end

          classify(Option.Some(5))
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
}

#[test]
fn match_struct_with_only_literal_fields_is_not_catch_all() {
    // `Point{x: 5, y: 2}` is no longer treated as a catch-all
    // (Phase 3 coverage refinement). With no explicit catch-all the
    // match must diagnose missing coverage.
    let source = "
        struct Point
          x: Int
          y: Int
        end

          match Point{x: 5, y: 2}
            Point{x: 5, y: 2} -> 1
          end
        ";
    let failure = typecheck_fail(&dedent(source));
    assert!(
        failure
            .diagnostics
            .iter()
            .any(|d| d.message.contains("catch-all") || d.message.contains("exhaustive")),
        "expected missing-catch-all diagnostic, got: {:?}",
        failure.diagnostics,
    );
}

#[test]
fn match_enum_struct_destructure_binds_resolve() {
    let source = "
        enum Shape
          Rect{w: Int, h: Int}
          Circle{r: Int}
        end

        def area(s: Shape) -> Int
          match s
            Shape.Rect{w: w, h: h} -> w * h
            Shape.Circle{r: r} -> r * r
          end
        end

          area(Shape.Rect{w: 3, h: 4})
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
}

#[test]
fn match_enum_struct_destructure_against_tuple_variant_diagnoses() {
    let source = "
        enum Box
          Some(Int)
          None
        end

          match Box.Some(7)
            Box.Some{x: x} -> x
            Box.None -> 0
          end
        ";
    assert_script_fails_with(source, &["not a struct variant"]);
}

#[test]
fn match_struct_destructure_acts_as_catch_all() {
    let source = "
        struct Point
          x: Int
          y: Int
        end

          match Point{x: 1, y: 2}
            Point{x: a, y: _} -> a
          end
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
}

#[test]
fn match_arm_after_catch_all_warns_unreachable() {
    let source = "
          match 1
            _ -> 10
            2 -> 20
          end
        ";
    let checked = typecheck(&dedent(source));
    let warnings = warning_messages(&checked);
    assert!(
        warnings
            .iter()
            .any(|m| m.contains("unreachable") && m.contains("matches every value")),
        "expected arm-after-catch-all warning, got: {warnings:?}",
    );
}

#[test]
fn match_duplicate_literal_arm_warns_unreachable() {
    let source = "
          match 1
            1 -> 10
            1 -> 11
            _ -> 20
          end
        ";
    let checked = typecheck(&dedent(source));
    let warnings = warning_messages(&checked);
    assert!(
        warnings
            .iter()
            .any(|m| m.contains("unreachable") && m.contains("already match every value")),
        "expected duplicate-literal warning, got: {warnings:?}",
    );
}

#[test]
fn match_duplicate_enum_variant_arm_warns_unreachable() {
    let source = "
        enum Color
          Red
          Green
        end

        def pick(c: Color) -> Int
          match c
            Color.Red -> 1
            Color.Red -> 11
            Color.Green -> 2
          end
        end

          pick(Color.Red)
        ";
    let checked = typecheck(&dedent(source));
    let warnings = warning_messages(&checked);
    assert!(
        warnings
            .iter()
            .any(|m| m.contains("unreachable") && m.contains("already match every value")),
        "expected duplicate-variant warning, got: {warnings:?}",
    );
}

#[test]
fn match_overlapping_or_alternative_warns_unreachable() {
    let source = "
          match 1
            1 | 1 -> 10
            _ -> 20
          end
        ";
    let checked = typecheck(&dedent(source));
    let warnings = warning_messages(&checked);
    assert!(
        warnings
            .iter()
            .any(|m| m.contains("or-pattern alternative is unreachable")),
        "expected overlapping or-alternative warning, got: {warnings:?}",
    );
}

#[test]
fn match_multiple_catch_alls_warns_on_each_extra() {
    let source = "
          match 1
            _ -> 10
            _ -> 20
            _ -> 30
          end
        ";
    let checked = typecheck(&dedent(source));
    let warnings = warning_messages(&checked);
    let unreachable_count = warnings
        .iter()
        .filter(|m| m.contains("unreachable") && m.contains("matches every value"))
        .count();
    assert_eq!(
        unreachable_count, 2,
        "expected one warning per extra catch-all, got: {warnings:?}",
    );
}

#[test]
fn match_missing_variant_diagnostic_carries_hint() {
    let source = "
        enum Color
          Red
          Green
          Blue
        end

        def pick(c: Color) -> Int
          match c
            Color.Red -> 1
            Color.Green -> 2
          end
        end

          pick(Color.Red)
        ";
    let failure = typecheck_fail(&dedent(source));
    let with_hint = failure
        .diagnostics
        .iter()
        .find(|d| d.message.contains("not exhaustive") && d.message.contains("Blue"));
    let diag = with_hint.expect("expected missing-variant diagnostic");
    let hint = diag
        .hint
        .as_deref()
        .expect("missing-variant diagnostic should carry a hint");
    assert!(
        hint.contains("`_ -> ...`") && hint.contains("Blue"),
        "hint should suggest catch-all and list the missing variant, got: {hint:?}",
    );
}

#[test]
fn match_missing_catch_all_diagnostic_carries_hint_with_subject_type() {
    let source = "
          match 1
            1 -> 10
            2 -> 20
          end
        ";
    let failure = typecheck_fail(&dedent(source));
    let with_hint = failure
        .diagnostics
        .iter()
        .find(|d| d.message.contains("must include a wildcard"));
    let diag = with_hint.expect("expected missing-catch-all diagnostic");
    let hint = diag
        .hint
        .as_deref()
        .expect("missing-catch-all diagnostic should carry a hint");
    assert!(
        hint.contains("`Int`") && hint.contains("`_ -> ...`"),
        "hint should mention the subject type and catch-all syntax, got: {hint:?}",
    );
}

#[test]
fn match_bool_exhaustive_without_catch_all_typechecks() {
    let source = "
          match true
            true -> 1
            false -> 0
          end
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
    let warnings = warning_messages(&checked);
    assert!(
        warnings.is_empty(),
        "exhaustive Bool match should not emit warnings, got: {warnings:?}",
    );
}

#[test]
fn match_bool_only_true_arm_reports_missing_false() {
    let source = "
          match true
            true -> 1
          end
        ";
    assert_script_fails_with(source, &["not exhaustive", "`false`"]);
}

#[test]
fn match_constructor_unit_resolves() {
    let source = "
        enum Box
          Some(Int)
          None
        end

        def pick(b: Box) -> Int
          match b
            None -> 0
            Box.Some(x) -> x
          end
        end

          pick(Box.None)
        ";
    let checked = typecheck(&dedent(source));
    let match_expr = last_expr(function_body(&checked, "pick"));
    let ExprKind::Match { arms, .. } = &match_expr.kind else {
        panic!("expected ExprKind::Match");
    };
    assert!(
        matches!(arms[0].pattern, Pattern::EnumUnit { .. }),
        "expected `None` constructor to be rewritten to Pattern::EnumUnit, got: {:?}",
        arms[0].pattern,
    );
}

#[test]
fn match_constructor_tuple_resolves_and_binds() {
    let source = "
        enum Box
          Some(Int)
          None
        end

        def unwrap(b: Box) -> Int
          match b
            Some(x) -> x
            None -> 0
          end
        end

          unwrap(Box.Some(7))
        ";
    let checked = typecheck(&dedent(source));
    let match_expr = last_expr(function_body(&checked, "unwrap"));
    let ExprKind::Match { arms, .. } = &match_expr.kind else {
        panic!("expected ExprKind::Match");
    };
    let Pattern::EnumTuple { elements, .. } = &arms[0].pattern else {
        panic!(
            "expected `Some(x)` constructor to rewrite to Pattern::EnumTuple, got: {:?}",
            arms[0].pattern,
        );
    };
    let Pattern::Binding { local_id, name, .. } = &elements[0] else {
        panic!("expected payload binding inside the rewritten EnumTuple");
    };
    assert_eq!(name, "x");
    assert!(
        local_id.is_some(),
        "constructor-shorthand payload binding `x` should carry a stamped LocalId",
    );
}

#[test]
fn match_constructor_unknown_variant_diagnoses() {
    let source = "
        enum Box
          Some(Int)
          None
        end

        def unwrap(b: Box) -> Int
          match b
            Foo(x) -> x
            _ -> 0
          end
        end

          unwrap(Box.None)
        ";
    assert_script_fails_with(source, &["has no variant `Foo`"]);
}

#[test]
fn match_constructor_arity_mismatch_diagnoses() {
    let source = "
        enum Box
          Some(Int)
          None
        end

        def unwrap(b: Box) -> Int
          match b
            Some(x, y) -> x + y
            _ -> 0
          end
        end

          unwrap(Box.None)
        ";
    assert_script_fails_with(source, &["expects 1 positional element"]);
}

#[test]
fn match_constructor_struct_variant_diagnoses() {
    let source = "
        enum Shape
          Rect{w: Int, h: Int}
          Circle(Int)
        end

        def area(s: Shape) -> Int
          match s
            Rect(w) -> w
            _ -> 0
          end
        end

          area(Shape.Circle(3))
        ";
    let failure = typecheck_fail(&dedent(source));
    assert!(
        failure
            .diagnostics
            .iter()
            .any(|d| d.message.contains("is a struct variant")
                && d.hint
                    .as_deref()
                    .is_some_and(|h| h.contains("Shape.Rect{...}"))),
        "expected struct-variant shorthand redirect diagnostic, got: {:?}",
        failure.diagnostics,
    );
}

#[test]
fn match_constructor_unit_variant_with_payload_diagnoses() {
    let source = "
        enum Box
          Some(Int)
          None
        end

        def unwrap(b: Box) -> Int
          match b
            None(x) -> x
            _ -> 0
          end
        end

          unwrap(Box.None)
        ";
    assert_script_fails_with(source, &["is a unit variant and takes no payload"]);
}

#[test]
fn match_constructor_non_enum_subject_diagnoses() {
    let source = "
          match 1
            Some(x) -> x
            _ -> 0
          end
        ";
    assert_script_fails_with(source, &["requires an enum subject"]);
}

#[test]
fn match_list_pattern_still_diagnoses_feature_gap() {
    let source = "
          match 1
            [a, b] -> a + b
            _ -> 0
          end
        ";
    assert_script_fails_with(source, &["does not yet support list patterns"]);
}

#[test]
fn match_typed_binding_against_non_union_diagnoses() {
    // Typed-binding patterns (`p: T -> ...`) only narrow over union
    // subjects. Pointing one at a non-union (here: `Int`) emits a
    // precise diagnostic naming the actual subject type rather than
    // the legacy "feature gap" stub the resolver carried
    // before unions landed. The companion missing-binding error
    // for `p` falls out of the failed declaration. Both diagnostics
    // are pinned so a future binding-rescue rewrite still flags the
    // narrowing site directly.
    let source = "
        struct Post
          id: Int
        end

          match 1
            p: Post -> p.id
            _ -> 0
          end
        ";
    let failure = typecheck_fail(&dedent(source));
    assert!(
        failure.diagnostics.iter().any(|d| d
            .message
            .contains("typed-binding pattern requires a union subject")
            && d.message.contains("Int")),
        "expected typed-binding-against-non-union diagnostic, got: {:?}",
        failure.diagnostics,
    );
}

#[test]
fn match_typed_binding_of_the_subject_type_binds() {
    // The subject is an `Int`, not a union, and the typed binding
    // names that same type. The arm is a catch-all that binds the
    // value, so one arm makes the match exhaustive.
    let source = "
          match 7
            x: Int -> x
          end
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
    let match_expr = trailing_expr(&checked);
    let ExprKind::Match { arms, .. } = &match_expr.kind else {
        panic!("expected ExprKind::Match");
    };
    let Pattern::TypedBinding {
        local_id,
        resolved_type,
        ..
    } = &arms[0].pattern
    else {
        panic!("expected Pattern::TypedBinding for arm 0");
    };
    assert!(
        local_id.is_some(),
        "typed binding `x` should carry a stamped LocalId"
    );
    assert_eq!(
        resolved_type.as_ref(),
        Some(&int_type(&checked)),
        "typed binding `x` should carry its annotation as the resolved type",
    );
}

#[test]
fn match_typed_binding_of_a_sub_union_binds_and_covers_its_members() {
    // `rest: Bool | String` names two members of the subject. The arm
    // covers both, so the match needs no catch-all, and the body sees
    // `rest` as a `Bool | String`.
    let source = "
          x: Bool | Int | String = 1
          match x
            n: Int -> \"int\"
            rest: Bool | String ->
              narrow: Bool | String = rest
              \"rest\"
          end
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), string_type(&checked));
    let ExprKind::Match { arms, .. } = &trailing_expr(&checked).kind else {
        panic!("expected ExprKind::Match");
    };
    let Pattern::TypedBinding { resolved_type, .. } = &arms[1].pattern else {
        panic!("expected Pattern::TypedBinding for arm 1");
    };
    assert_eq!(
        resolved_type.as_ref(),
        Some(&ResolvedType::Anonymous(AnonymousKind::Union {
            members: vec![bool_type(&checked), string_type(&checked)],
        })),
    );
}

#[test]
fn match_typed_binding_of_a_sub_union_leaves_other_members_missing() {
    let source = "
          x: Bool | Float | Int | String = 1
          match x
            n: Int -> \"int\"
            rest: Bool | Float -> \"rest\"
          end
        ";
    assert_script_fails_with(source, &["Missing pattern(s) `String`"]);
}

#[test]
fn match_arm_after_a_sub_union_binding_warns_unreachable() {
    let source = "
          x: Bool | Int | String = 1
          match x
            rest: Bool | String -> \"rest\"
            b: Bool -> \"bool\"
            n: Int -> \"int\"
          end
        ";
    let checked = typecheck(&dedent(source));
    let warnings = warning_messages(&checked);
    assert!(
        warnings.iter().any(|m| m.contains("unreachable")),
        "expected an unreachable warning for the `Bool` arm, got {warnings:?}",
    );
}

#[test]
fn match_typed_binding_of_a_sub_union_rejects_a_type_outside_the_subject() {
    let source = "
          x: Bool | Int | String = 1
          match x
            rest: Bool | Float -> \"rest\"
            n: Int -> \"int\"
            s: String -> s
          end
        ";
    assert_script_fails_with(
        source,
        &["type `Float` is not a member of union `Bool | Int | String`"],
    );
}

#[test]
fn match_typed_binding_discard_arms_cover_a_union() {
    // Each `_: T` arm covers its member, so the match needs no
    // catch-all. Resolve stamps a slot that no name can reach.
    let source = "
          x: Int | String = 1
          match x
            _: Int -> \"int\"
            _: String -> \"string\"
          end
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), string_type(&checked));
    let ExprKind::Match { arms, .. } = &trailing_expr(&checked).kind else {
        panic!("expected ExprKind::Match");
    };
    let expected = [int_type(&checked), string_type(&checked)];
    for (arm, member) in arms.iter().zip(&expected) {
        let Pattern::TypedBinding {
            discard: true,
            local_id,
            resolved_type,
            ..
        } = &arm.pattern
        else {
            panic!("expected a discard, got {:?}", arm.pattern);
        };
        assert!(local_id.is_some(), "discard should carry a stamped LocalId");
        assert_eq!(resolved_type.as_ref(), Some(member));
    }
    assert!(
        warning_messages(&checked).is_empty(),
        "expected no warning, got {:?}",
        warning_messages(&checked),
    );
}

#[test]
fn match_typed_binding_discard_of_the_subject_type_is_a_catch_all() {
    let source = "
          match 7
            _: Int -> 1
          end
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
}

#[test]
fn match_typed_binding_discard_against_non_union_diagnoses() {
    let source = "
          match 1
            _: String -> 0
            _ -> 1
          end
        ";
    assert_script_fails_with(
        source,
        &["typed-binding pattern requires a union subject", "Int"],
    );
}

#[test]
fn match_typed_binding_discard_of_a_sub_union_covers_its_members() {
    let source = "
          x: Bool | Int | String = 1
          match x
            _: Int -> \"int\"
            _: Bool | String -> \"rest\"
          end
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), string_type(&checked));
}

#[test]
fn match_typed_binding_discard_leaves_other_members_missing() {
    let source = "
          x: Bool | Int | String = 1
          match x
            _: Int -> \"int\"
            _: Bool -> \"bool\"
          end
        ";
    assert_script_fails_with(source, &["Missing pattern(s) `String`"]);
}

#[test]
fn match_typed_binding_discard_rejects_a_type_outside_the_subject() {
    let source = "
          x: Int | String = 1
          match x
            _: Float -> \"float\"
            _ -> \"other\"
          end
        ";
    assert_script_fails_with(
        source,
        &["type `Float` is not a member of union `Int | String`"],
    );
}

#[test]
fn match_arm_after_a_typed_binding_discard_of_its_member_warns_unreachable() {
    let source = "
          x: Int | String = 1
          match x
            _: Int -> \"int\"
            n: Int -> \"again\"
            _ -> \"other\"
          end
        ";
    let checked = typecheck(&dedent(source));
    let warnings = warning_messages(&checked);
    assert!(
        warnings.iter().any(|m| m.contains("unreachable")),
        "expected an unreachable warning for the second `Int` arm, got {warnings:?}",
    );
}

#[test]
fn match_typed_binding_discard_in_an_enum_payload_covers_its_member() {
    let source = "
        def classify(found: Option<Int | String>) -> Int
          match found
            Option.Some(_: Int) -> 1
            Option.Some(_: String) -> 2
            Option.None -> 0
          end
        end

          classify(Option.Some(1))
        ";
    typecheck(&dedent(source));
}

#[test]
fn match_typed_binding_discard_gives_the_value_no_name() {
    let source = "
          x: Int | String = 1
          match x
            _: Int -> _
            _: String -> 0
          end
        ";
    assert_script_fails_with(source, &["unknown identifier `_` in this scope"]);
}

#[test]
fn match_typed_binding_with_an_underscore_name_stays_readable() {
    // Only the bare `_` is a discard.
    let source = "
          x: Int | String = 1
          match x
            _n: Int -> _n
            _: String -> 0
          end
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
}

#[test]
fn match_nested_enum_payload_arms_combine_into_outer_coverage() {
    // `Some(Red)` and `Some(Green)` together cover every `Some`, so
    // no catch-all is needed and nothing warns.
    let source = "
        enum Color
          Red
          Green
        end

        def classify(op: Option<Color>) -> Int
          match op
            Option.Some(Color.Red) -> 1
            Option.Some(Color.Green) -> 2
            Option.None -> 0
          end
        end

          classify(Option.Some(Color.Red))
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
    assert!(warning_messages(&checked).is_empty());
}

#[test]
fn match_nested_result_error_split_by_payload_is_exhaustive() {
    let source = "
        enum CallError
          Timeout
          ProcessDown
        end

        def classify(r: Result<Int, CallError>) -> Int
          match r
            Result.Ok(v) -> v
            Result.Err(CallError.Timeout) -> -1
            Result.Err(CallError.ProcessDown) -> -2
          end
        end

          classify(Result.Ok(1))
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
    assert!(warning_messages(&checked).is_empty());
}

#[test]
fn match_nested_missing_case_reports_witness_pattern() {
    let source = "
        enum Color
          Red
          Green
        end

        def classify(op: Option<Color>) -> Int
          match op
            Option.Some(Color.Red) -> 1
            Option.None -> 0
          end
        end

          classify(Option.None)
        ";
    assert_script_fails_with(
        source,
        &["not exhaustive", "`Option.Some(TestApp.Color.Green)`"],
    );
}

#[test]
fn match_bool_tuple_arms_combine_without_catch_all() {
    let source = "
        def classify(flags: (Bool, Bool)) -> Int
          match flags
            (true, true) -> 3
            (true, false) -> 2
            (false, _) -> 0
          end
        end

          classify((true, true))
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
    assert!(warning_messages(&checked).is_empty());
}

#[test]
fn match_tuple_missing_case_reports_positional_witness() {
    let source = "
        def classify(flags: (Bool, Bool)) -> Int
          match flags
            (true, _) -> 1
            (false, true) -> 2
          end
        end

          classify((true, true))
        ";
    assert_script_fails_with(source, &["not exhaustive", "`(false, false)`"]);
}

#[test]
fn match_struct_bool_fields_combine_and_report_named_witness() {
    let source = "
        struct Flags
          a: Bool
          b: Bool
        end

        def classify(f: Flags) -> Int
          match f
            Flags{a: true} -> 1
            Flags{a: false, b: true} -> 2
          end
        end

          classify(Flags{a: true, b: true})
        ";
    assert_script_fails_with(
        source,
        &["not exhaustive", "`TestApp.Flags{a: false, b: false}`"],
    );
}

#[test]
fn match_or_pattern_alternatives_each_count_toward_coverage() {
    let source = "
        enum Color
          Red
          Green
          Blue
        end

        def classify(c: Color) -> Int
          match c
            Color.Red | Color.Green -> 1
            Color.Blue -> 2
          end
        end

          classify(Color.Blue)
        ";
    let checked = typecheck(&dedent(source));
    assert_eq!(trailing_resolution(&checked), int_type(&checked));
    assert!(warning_messages(&checked).is_empty());
}

#[test]
fn match_nested_full_coverage_makes_later_payload_arm_unreachable() {
    let source = "
        enum Color
          Red
          Green
        end

        def classify(op: Option<Color>) -> Int
          match op
            Option.Some(Color.Red) -> 1
            Option.Some(Color.Green) -> 2
            Option.Some(_) -> 3
            Option.None -> 0
          end
        end

          classify(Option.None)
        ";
    let checked = typecheck(&dedent(source));
    let warnings = warning_messages(&checked);
    assert_eq!(
        warnings.len(),
        1,
        "expected exactly the `Some(_)` arm to warn, got: {warnings:?}",
    );
    assert!(warnings[0].contains("already match every value"));
}

#[test]
fn match_guarded_nested_arm_does_not_count_toward_coverage() {
    let source = "
        enum Color
          Red
          Green
        end

        def classify(op: Option<Color>) -> Int
          match op
            Option.Some(Color.Red) -> 1
            Option.Some(Color.Green) when 1 > 0 -> 2
            Option.None -> 0
          end
        end

          classify(Option.None)
        ";
    assert_script_fails_with(
        source,
        &["not exhaustive", "`Option.Some(TestApp.Color.Green)`"],
    );
}

/// Typecheck a script and return the type of its trailing expression.
fn binding_type(source: &str) -> (CheckedProgram, ResolvedType) {
    let checked = typecheck(&dedent(source));
    let ty = trailing_resolution(&checked);
    (checked, ty)
}

#[test]
fn match_binding_joins_result_payloads_across_arms() {
    let (checked, ty) = binding_type(
        "
        flag = true
        r = match flag
          true -> Result.Ok(true)
          false -> Result.Err(\"nope\")
        end
        r
        ",
    );
    assert_eq!(
        ty,
        global_named(
            &checked,
            "Result",
            vec![bool_type(&checked), string_type(&checked)]
        )
    );
}

#[test]
fn match_binding_fills_unit_variant_from_sibling_arm() {
    let (checked, ty) = binding_type(
        "
        flag = true
        o = match flag
          true -> Option.Some(1)
          false -> Option.None
        end
        o
        ",
    );
    assert_eq!(
        ty,
        global_named(&checked, "Option", vec![int_type(&checked)])
    );
}

#[test]
fn match_binding_merges_holes_inside_tuples() {
    let (checked, ty) = binding_type(
        "
        flag = true
        t = match flag
          true -> (1, Option.None)
          false -> (2, Option.Some(\"x\"))
        end
        t
        ",
    );
    let option_string = global_named(&checked, "Option", vec![string_type(&checked)]);
    assert_eq!(
        ty,
        ResolvedType::Anonymous(AnonymousKind::Tuple {
            elements: vec![int_type(&checked), option_string],
        })
    );
}

#[test]
fn match_binding_with_conflicting_partial_payloads_keeps_first_pass_errors() {
    let failure = typecheck_fail(&dedent(
        "
        flag = true
        r = match flag
          true -> Result.Ok(1)
          false -> Result.Ok(\"s\")
        end
        ",
    ));
    let messages: Vec<&str> = failure
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.message.as_str())
        .collect();
    assert_eq!(messages.len(), 2, "got {messages:?}");
    assert!(
        messages
            .iter()
            .all(|message| message.contains("cannot infer type parameter `E`")),
        "got {messages:?}"
    );
}

#[test]
fn match_binding_with_holes_in_every_arm_still_cannot_infer() {
    assert_script_fails_with(
        "
        flag = true
        o = match flag
          true -> Option.None
          false -> Option.None
        end
        o
        ",
        &["cannot infer type parameter `T` of `Option`"],
    );
}

#[test]
fn match_many_missing_cases_lists_three_then_counts_the_rest() {
    let source = "
        enum Suit
          Clubs
          Diamonds
          Hearts
          Spades
          Stars
        end

        def classify(s: Suit) -> Int
          match s
            Suit.Clubs -> 1
          end
        end

          classify(Suit.Clubs)
        ";
    assert_script_fails_with(
        source,
        &["`TestApp.Suit.Diamonds`, `TestApp.Suit.Hearts`, `TestApp.Suit.Spades` and 1 more"],
    );
}
