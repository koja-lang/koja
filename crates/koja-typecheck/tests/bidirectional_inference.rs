//! Pin typecheck's bidirectional expected-type propagation:
//!
//! - The function-body trailing expression sees the declared return
//!   type as expected.
//! - `match` / `if` / `cond` / `ternary` arm tails inherit the same
//!   expected from the enclosing position.
//! - `return expr` threads the enclosing function's declared return
//!   type into `expr` so an early-return value gets the same
//!   bidirectional treatment as the trailing tail.
//! - Generic enum unit variants (`Option.None`) get their type args
//!   from the expected type when payload-driven inference can't
//!   constrain them.
//! - Generic enum tuple variants whose payload only constrains a
//!   subset of params (`Result.Ok(x)` pinning `T` but not `E`,
//!   `Result.Err(e)` pinning `E` but not `T`) fill the unconstrained
//!   slots from expected before the "cannot infer" diagnostic fires.
//! - The payload values of a variant take the declared payload types
//!   as expected, after the enclosing expected type fills the type
//!   params, so `Result.Ok(Option.None)` infers the inner `Option`.
//! - A closure argument sees the type params that the expected type
//!   of its call fills, so `xs.map(x -> Result.Ok(x))` infers `E`
//!   under `List<Result<Int, String>>`. A short closure body widens
//!   into the return type that the call expects.
//!
//! The kernel.koja `Option.map` / `Result.map` shapes are the real-
//! world driver. These tests recreate them in a hermetic fixture so
//! a failure points squarely at the bidirectional plumbing.

use koja_ast::util::dedent;

mod common;

use common::{assert_script_fails_with, typecheck_script as typecheck};

#[test]
fn unit_variant_inferred_from_function_return_type() {
    let source = "
        enum Maybe<T>
          Some(T)
          None
        end

        def empty<T>() -> Maybe<T>
          Maybe.None
        end
        ";
    typecheck(&dedent(source));
}

#[test]
fn unit_variant_in_generic_static_call_arg_from_return_hint() {
    let source = "
        struct Thing
        end

        struct Duo<A, B>
          first: A
          second: B

          def new(first: A, second: B) -> Duo<A, B>
            Duo{first: first, second: second}
          end
        end

        def build(thing: Thing) -> Duo<Thing, Option<String>>
          Duo.new(thing, Option.None)
        end
        ";
    typecheck(&dedent(source));
}

#[test]
fn unit_variant_in_generic_free_call_arg_from_return_hint() {
    let source = "
        struct Duo<A, B>
          first: A
          second: B
        end

        def pair<A, B>(first: A, second: B) -> Duo<A, B>
          Duo{first: first, second: second}
        end

        def build() -> Duo<Int, Option<String>>
          pair(1, Option.None)
        end
        ";
    typecheck(&dedent(source));
}

#[test]
fn expected_return_can_seed_one_param_while_an_arg_infers_another() {
    let source = "
        def keep_first<A, B>(first: Option<A>, _second: B) -> Option<A>
          first
        end

        def build() -> Option<Int>
          keep_first(Option.None, \"unused\")
        end
        ";
    typecheck(&dedent(source));
}

#[test]
fn unit_variant_inferred_from_match_arm_in_function_tail() {
    let source = "
        enum Maybe<T>
          Some(T)
          None
        end

        def map_to_string<T>(m: Maybe<T>) -> Maybe<String>
          match m
            Maybe.Some(_) -> Maybe.Some(\"x\")
            Maybe.None -> Maybe.None
          end
        end
        ";
    typecheck(&dedent(source));
}

#[test]
fn tuple_variant_partial_inference_filled_from_expected_first_param() {
    let source = "
        enum Outcome<T, E>
          Ok(T)
          Err(E)
        end

        def always_err<T>(reason: String) -> Outcome<T, String>
          Outcome.Err(reason)
        end
        ";
    typecheck(&dedent(source));
}

#[test]
fn tuple_variant_partial_inference_in_match_arm() {
    let source = "
        enum Outcome<T, E>
          Ok(T)
          Err(E)
        end

        def map_ok<T, E, U>(x: Outcome<T, E>, val: U) -> Outcome<U, E>
          match x
            Outcome.Ok(_) -> Outcome.Ok(val)
            Outcome.Err(e) -> Outcome.Err(e)
          end
        end
        ";
    typecheck(&dedent(source));
}

#[test]
fn ternary_arm_propagates_expected_type() {
    let source = "
        enum Maybe<T>
          Some(T)
          None
        end

        def cond_or_none(flag: Bool, val: Int) -> Maybe<Int>
          flag ? Maybe.Some(val) : Maybe.None
        end
        ";
    typecheck(&dedent(source));
}

#[test]
fn if_else_arm_propagates_expected_type() {
    let source = "
        enum Maybe<T>
          Some(T)
          None
        end

        def pick_or_none(flag: Bool, val: Int) -> Maybe<Int>
          if flag
            Maybe.Some(val)
          else
            Maybe.None
          end
        end
        ";
    typecheck(&dedent(source));
}

#[test]
fn cond_arm_propagates_expected_type() {
    let source = "
        enum Maybe<T>
          Some(T)
          None
        end

        def first_match(a: Bool, b: Bool, val: Int) -> Maybe<Int>
          cond
            a -> Maybe.Some(val)
            b -> Maybe.Some(val)
            else -> Maybe.None
          end
        end
        ";
    typecheck(&dedent(source));
}

#[test]
fn nested_match_arm_inherits_outer_expected_type() {
    let source = "
        enum Maybe<T>
          Some(T)
          None
        end

        def collapse(outer: Maybe<Int>, inner: Maybe<Int>) -> Maybe<Int>
          match outer
            Maybe.None -> Maybe.None
            Maybe.Some(_) ->
              match inner
                Maybe.Some(v) -> Maybe.Some(v)
                Maybe.None -> Maybe.None
              end
          end
        end
        ";
    typecheck(&dedent(source));
}

#[test]
fn return_value_inherits_function_return_type() {
    let source = "
        enum Maybe<T>
          Some(T)
          None
        end

        def early_none<T>(flag: Bool) -> Maybe<T>
          if flag
            return Maybe.None
          end
          Maybe.None
        end
        ";
    typecheck(&dedent(source));
}

#[test]
fn return_inside_closure_uses_closure_return_type_not_outer_fn() {
    // The outer `def` returns `Maybe<Int>`, the inner closure returns
    // `Maybe<String>`. The closure's `return Maybe.None` must pin the
    // unit variant against `Maybe<String>` (the closure's return),
    // not the outer fn's `Maybe<Int>`.
    let source = "
        enum Maybe<T>
          Some(T)
          None
        end

        def outer(flag: Bool) -> Maybe<Int>
          inner: (Bool -> Maybe<String>) = fn b ->
            if b
              return Maybe.None
            end
            Maybe.Some(\"x\")
          end
          inner.apply(flag)
          Maybe.Some(1)
        end
        ";
    typecheck(&dedent(source));
}

#[test]
fn unit_variant_without_expected_still_diagnoses() {
    // Bare assignment inside a Unit-returning function: the rhs
    // sits outside any expected-type position, so the unit-variant
    // diagnostic still fires (vs. the function-tail / arm-tail
    // shapes above where bidirectional inference fills the slot).
    let source = "
        enum Maybe<T>
          Some(T)
          None
        end

        def standalone()
          x = Maybe.None
        end
        ";
    assert_script_fails_with(source, &["cannot infer type parameter"]);
}

#[test]
fn unit_variant_under_mismatched_expected_names_the_mismatch() {
    let source = "
        enum Maybe<T>
          Some(T)
          None
        end

        enum Other<T>
          Just(T)
        end

        def weird<T>() -> Other<T>
          Maybe.None
        end
        ";
    // Expected type's head differs from the unit variant's enum, so
    // the hint can never fill `T`. The diagnostic names that mismatch
    // instead of the inference gap it causes.
    assert_script_fails_with(
        source,
        &["`Maybe.None` is a `TestApp.Maybe` value, but `TestApp.Other<T>` is expected"],
    );
}

#[test]
fn generic_return_hint_widens_int_literal_arg_to_int32() {
    let source = "
        def identity<T>(x: T) -> T
          x
        end

        x: Int32 = identity(42)
        ";
    typecheck(&dedent(source));
}

#[test]
fn generic_return_hint_widens_int_literal_arg_to_int8() {
    let source = "
        def identity<T>(x: T) -> T
          x
        end

        x: Int8 = identity(7)
        ";
    typecheck(&dedent(source));
}

#[test]
fn variant_payload_hint_widens_int_literal_to_int32() {
    typecheck("x: Option<Int32> = Option.Some(42)\n");
}

#[test]
fn generic_return_hint_unrelated_to_arg_type_still_errors() {
    use common::typecheck_script_fail as typecheck_fail;

    // `identity(42)` returns `Int`, so annotating it as `String` must
    // still surface a diagnostic. The exact message may shift between
    // call-site (`T cannot be both`) and use-site (`expected String,
    // got Int`) depending on the speculative-pre-seed fallback path.
    // Either is acceptable as long as SOME diagnostic fires.
    let source = "
        def identity<T>(x: T) -> T
          x
        end

        x: String = identity(42)
        ";
    typecheck_fail(&dedent(source));
}

#[test]
fn option_none_in_struct_field_infers_from_declared_type() {
    let source = "
        struct Diagnostic
          message: String
          hint: Option<String>
        end

        d = Diagnostic{message: \"hi\", hint: Option.None}
        ";
    typecheck(&dedent(source));
}

#[test]
fn empty_list_in_struct_field_infers_from_declared_type() {
    let source = "
        struct Bag
          items: List<Int>
        end

        b = Bag{items: []}
        ";
    typecheck(&dedent(source));
}

#[test]
fn generic_struct_type_args_seed_field_inits_from_outer_annotation() {
    let source = "
        enum Maybe<T>
          Some(T)
          None
        end

        struct Bag<T>
          value: T
          alt: Maybe<T>
        end

        b: Bag<Int> = Bag{value: 1, alt: Maybe.None}
        ";
    typecheck(&dedent(source));
}

#[test]
fn nested_struct_field_propagates_through_two_levels() {
    let source = "
        struct Inner
          deep: Option<String>
        end

        struct Outer
          inner: Inner
        end

        o = Outer{inner: Inner{deep: Option.None}}
        ";
    typecheck(&dedent(source));
}

#[test]
fn option_none_in_enum_struct_variant_field_infers_from_declared_type() {
    let source = "
        enum Event
          Tick{at: Int, hint: Option<String>}
        end

        e = Event.Tick{at: 1, hint: Option.None}
        ";
    typecheck(&dedent(source));
}

#[test]
fn unit_variant_in_tuple_variant_payload_infers_from_annotation() {
    typecheck("x: Result<Option<Int>, String> = Result.Ok(Option.None)\n");
}

#[test]
fn unit_variant_in_tuple_variant_payload_infers_from_return_type() {
    let source = "
        def lookup(n: Int, found: Result<Option<Int>, String>)
          -> (Int, Result<Option<(Int, String)>, String>)

          id =
            match found
              Result.Err(e) -> return (n, Result.Err(e))
              Result.Ok(Option.None) -> return (n, Result.Ok(Option.None))
              Result.Ok(Option.Some(id)) -> id
            end

          (n, Result.Ok(Option.Some((id, \"found\"))))
        end
        ";
    typecheck(&dedent(source));
}

#[test]
fn unit_variant_in_non_generic_tuple_variant_payload_infers_from_declared_type() {
    let source = "
        enum Msg
          Reply(Option<Int>)
        end

        m = Msg.Reply(Option.None)
        ";
    typecheck(&dedent(source));
}

#[test]
fn unit_variant_in_generic_struct_variant_field_infers_from_annotation() {
    let source = "
        enum Wrap<T>
          Of{value: Option<T>}
        end

        w: Wrap<Int> = Wrap.Of{value: Option.None}
        ";
    typecheck(&dedent(source));
}

#[test]
fn empty_list_in_tuple_variant_payload_infers_from_annotation() {
    typecheck("x: Result<List<Int>, String> = Result.Ok([])\n");
}

#[test]
fn unit_variant_in_tuple_variant_payload_without_expected_still_diagnoses() {
    let source = "
        def standalone()
          x = Result.Ok(Option.None)
        end
        ";
    assert_script_fails_with(source, &["cannot infer type parameter"]);
}

#[test]
fn generic_return_hint_inside_unit_body_does_not_widen_unrelated_call() {
    // Regression for the trailing-`identity(1)` case in a Unit-typed
    // script body: the outer expected hint is `Unit`, but `T = Int`
    // from the arg must win. The speculative pre-seed would set
    // `T = Unit` then conflict on the arg unify, so the fallback path
    // runs and the call types as `Int`.
    let source = "
        def identity<T>(value: T) -> T
          value
        end

        identity(1)
        ";
    typecheck(&dedent(source));
}

#[test]
fn closure_body_variant_infers_from_annotated_binding() {
    let source = "
        xs = [1, 2, 3]
        r: List<Result<Int, String>> = xs.map(x -> Result.Ok(x))
        ";
    typecheck(&dedent(source));
}

#[test]
fn closure_body_variant_infers_from_call_argument() {
    let source = "
        def take(rs: List<Result<Int, String>>) -> Int
          rs.length()
        end

        xs = [1, 2, 3]
        take(xs.map(x -> Result.Ok(x)))
        ";
    typecheck(&dedent(source));
}

#[test]
fn closure_body_variant_infers_from_function_return() {
    let source = "
        def all(xs: List<Int>) -> List<Result<Int, String>>
          xs.map(x -> Result.Ok(x))
        end
        ";
    typecheck(&dedent(source));
}

#[test]
fn closure_body_unit_variant_and_empty_list_infer_from_annotation() {
    let source = "
        xs = [1, 2, 3]
        none: List<Option<Int>> = xs.map(x -> Option.None)
        some: List<Option<Int>> = xs.map(x -> x > 1 ? Option.Some(x) : Option.None)
        empty: List<List<Int>> = xs.map(x -> [])
        ";
    typecheck(&dedent(source));
}

#[test]
fn block_closure_returns_infer_from_function_return() {
    let source = "
        def build<U>(n: Int, f: (Int -> U)) -> U
          f.apply(n)
        end

        def go() -> Result<Int, String>
          build(1, fn x ->
            if x > 5
              return Result.Err(\"big\")
            end
            Result.Ok(x)
          end)
        end
        ";
    typecheck(&dedent(source));
}

#[test]
fn closure_param_takes_the_annotated_type_over_the_literal_default() {
    let source = "
        xs = [1, 2, 3]
        total: Int32 = xs.reduce(0, (acc, x) -> acc)
        ";
    typecheck(&dedent(source));
}

#[test]
fn unit_hint_does_not_pin_a_closure_return() {
    // The tail of a `Unit` body has the expected type `Unit`. That
    // hint must not make `return x` in the closure an error.
    let source = "
        def build<U>(n: Int, f: (Int -> U)) -> U
          f.apply(n)
        end

        def go()
          build(1, fn x ->
            if x > 5
              return x
            end
            0
          end)
        end
        ";
    typecheck(&dedent(source));
}

#[test]
fn block_closure_return_mismatch_under_a_generic_hint_diagnoses() {
    let source = "
        def build<U>(n: Int, f: (Int -> U)) -> U
          f.apply(n)
        end

        def go() -> Int
          build(1, fn x ->
            if x > 5
              return \"s\"
            end
            0
          end)
        end
        ";
    assert_script_fails_with(
        source,
        &["return type mismatch. Expected `Int`, found `String`"],
    );
}

#[test]
fn closure_body_variant_without_expected_still_diagnoses() {
    let source = "
        xs = [1, 2, 3]
        r = xs.map(x -> Result.Ok(x))
        ";
    assert_script_fails_with(source, &["cannot infer type parameter `E`"]);
}

#[test]
fn short_closure_literal_body_widens_into_a_sized_return() {
    let source = "
        def pick32(f: (Int -> Int32)) -> Int32
          f.apply(1)
        end

        xs = [1, 2, 3]
        a = pick32(x -> 1)
        narrow: List<Int32> = xs.map(x -> 1)
        ";
    typecheck(&dedent(source));
}

#[test]
fn short_closure_body_widens_into_a_union_return() {
    let source = "
        def pick(f: (Int -> Int | String)) -> Int | String
          f.apply(1)
        end

        xs = [1, 2, 3]
        a = pick(x -> x)
        mixed: List<Int | String> = xs.map(x -> x)
        ";
    typecheck(&dedent(source));
}

#[test]
fn short_closure_body_does_not_narrow_into_the_expected_return() {
    let source = "
        def pick32(f: (Int -> Int32)) -> Int32
          f.apply(1)
        end

        a = pick32(x -> x)
        ";
    assert_script_fails_with(source, &["expects `(Int -> Int32)`, got `(Int -> Int)`"]);
}

#[test]
fn closure_in_a_generic_struct_field_takes_the_known_part_of_the_field_type() {
    let source = "
        struct Config<T>
          create: (-> Result<T, String>)
          size: Int
        end

        config = Config{create: fn -> Result.Ok(7) end, size: 1}
        typed: Config<Int> = config
        ";
    typecheck(&dedent(source));
}

#[test]
fn closure_argument_takes_the_known_part_of_a_generic_parameter_type() {
    let source = "
        enum NetError
          Down
        end

        def run<T>(n: Int, f: (Int -> Result<T, NetError>)) -> Result<T, NetError>
          f.apply(n)
        end

        r = run(1, x -> Result.Ok(x))
        typed: Result<Int, NetError> = r
        ";
    typecheck(&dedent(source));
}

#[test]
fn match_arms_fill_each_other_under_a_hint_with_a_hole() {
    // The field type gives `E` to each arm. Only the `Ok` arm has a
    // value for `T`, and the `Err` arm reads it from that arm.
    let source = "
        struct Config<T>
          create: (-> Result<T, String>)
        end

        flag = true
        config = Config{
          create: fn ->
            match flag
              true -> Result.Ok(7)
              false -> Result.Err(\"boom\")
            end
          end,
        }
        typed: Config<Int> = config
        ";
    typecheck(&dedent(source));
}

#[test]
fn match_arms_that_conflict_under_a_hint_with_a_hole_still_diagnose() {
    let source = "
        struct Config<T>
          create: (-> Result<T, String>)
        end

        flag = true
        config = Config{
          create: fn ->
            match flag
              true -> Result.Ok(7)
              false -> Result.Err(5)
            end
          end,
        }
        ";
    assert_script_fails_with(source, &["cannot infer type parameter `T` of `Result`"]);
}

#[test]
fn plain_argument_takes_the_known_part_of_a_generic_parameter_type() {
    let source = "
        def wrap<T>(r: Result<T, String>) -> Result<T, String>
          r
        end

        r = wrap(Result.Ok(1))
        typed: Result<Int, String> = r
        ";
    typecheck(&dedent(source));
}

#[test]
fn value_that_conflicts_with_the_known_part_of_a_hint_still_diagnoses() {
    let source = "
        struct Config<T>
          create: (-> Result<T, String>)
        end

        config = Config{create: fn -> Result.Err(5) end}
        ";
    assert_script_fails_with(source, &["cannot infer type parameter `T` of `Result`"]);
}

#[test]
fn hint_with_a_hole_inside_a_type_argument_does_not_fill_that_slot() {
    // The field type arrives as `Result<List<?>, String>`. `E` fills
    // from it, and `T` stays empty because `List<?>` is not a whole
    // type. The empty list then has no element type.
    let source = "
        struct Holder<U>
          items: Result<List<U>, String>
          other: U
        end

        holder = Holder{items: Result.Ok([]), other: 1}
        ";
    assert_script_fails_with(source, &["list literal `[]` has no element type"]);
}
