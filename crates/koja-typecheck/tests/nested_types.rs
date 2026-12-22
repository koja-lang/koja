//! Typecheck coverage for nested type names (`Owner.Nested`): the
//! parser emits the same struct-shaped node for a nested-struct
//! construction (`Outer.Inner{...}`) and a struct-variant
//! construction (`Shape.Rect{...}`). Resolve disambiguates by kind,
//! rewriting the former to a `StructConstruction` / `Struct` pattern
//! in place. These tests pin that both readings keep working and that
//! `Owner.Nested` resolves in type position.
//!
//! Protocols nest the same way, in both spellings (`protocol
//! Owner.Format` at the top level, `protocol Format` inside the
//! owner's body). The tests at the bottom pin that a nested protocol
//! is implementable, usable as a generic bound, and that one type can
//! implement two nested protocols of the same leaf name.

use koja_ast::util::dedent;

mod common;

use common::{assert_script_fails_with, typecheck_script as typecheck};

#[test]
fn constructs_and_matches_nested_struct() {
    typecheck(&dedent(
        "
        struct Outer
          tag: Int
        end

        struct Outer.Inner
          x: Int
        end

        def make() -> Outer.Inner
          Outer.Inner{x: 5}
        end

        def read(v: Outer.Inner) -> Int
          match v
            Outer.Inner{x: n} -> n
          end
        end

          read(make())
        ",
    ));
}

#[test]
fn struct_variant_construction_still_resolves() {
    typecheck(&dedent(
        "
        enum Shape
          Rect{w: Int, h: Int}
          Circle
        end

        def area(s: Shape) -> Int
          match s
            Shape.Rect{w: w, h: h} -> w * h
            Shape.Circle -> 0
          end
        end

          area(Shape.Rect{w: 2, h: 3})
        ",
    ));
}

#[test]
fn generic_nested_struct_resolves_in_type_position() {
    typecheck(&dedent(
        "
        struct Box
          tag: Int
        end

        struct Box.Cell<T>
          value: T
        end

        def wrap(value: Int) -> Box.Cell<Int>
          Box.Cell{value: value}
        end

        def unwrap(cell: Box.Cell<Int>) -> Int
          match cell
            Box.Cell{value: v} -> v
          end
        end

          unwrap(wrap(7))
        ",
    ));
}

#[test]
fn deeply_nested_struct_constructs_and_matches() {
    typecheck(&dedent(
        "
        struct A
          tag: Int
        end

        struct A.B
          tag: Int
        end

        struct A.B.C
          x: Int
        end

        def make() -> A.B.C
          A.B.C{x: 5}
        end

        def read(v: A.B.C) -> Int
          match v
            A.B.C{x: n} -> n
          end
        end

          read(make())
        ",
    ));
}

#[test]
fn nested_type_under_protocol_owner_resolves() {
    typecheck(&dedent(
        "
        protocol Proc
          def run(self)
        end

        struct Proc.ExitSignal
          code: Int
        end

        def make() -> Proc.ExitSignal
          Proc.ExitSignal{code: 0}
        end

          make()
        ",
    ));
}

#[test]
fn alias_to_nested_type_resolves() {
    typecheck(&dedent(
        "
        struct Outer
          tag: Int
        end

        struct Outer.Inner
          x: Int
        end

        alias TestApp.Outer.Inner as Cell

        def make() -> Cell
          Cell{x: 9}
        end

          make()
        ",
    ));
}

#[test]
fn nested_struct_unknown_field_diagnoses_against_nested_name() {
    assert_script_fails_with(
        "
        struct Outer
          tag: Int
        end

        struct Outer.Inner
          x: Int
        end

          Outer.Inner{y: 1}
        ",
        &["has no field `y`"],
    );
}

#[test]
fn nested_protocol_in_both_spellings_implements_and_bounds() {
    typecheck(&dedent(
        "
        struct Date
          day: Int

          protocol Format
            def format_date(self, date: Date) -> String
          end
        end

        struct Clock
          hour: Int
        end

        protocol Clock.Format
          def format_clock(self, clock: Clock) -> String
        end

        enum ISO8601
          Basic
        end

        impl Date.Format for ISO8601
          def format_date(self, date: Date) -> String
            \"day #{date.day}\"
          end
        end

        impl Clock.Format for ISO8601
          def format_clock(self, clock: Clock) -> String
            \"hour #{clock.hour}\"
          end
        end

        def render<F: Date.Format>(date: Date, formatter: F) -> String
          formatter.format_date(date)
        end

        def render_clock<F: Clock.Format>(clock: Clock, formatter: F) -> String
          formatter.format_clock(clock)
        end

          render(Date{day: 3}, ISO8601.Basic)
          render_clock(Clock{hour: 7}, ISO8601.Basic)
          ISO8601.Basic.format_date(Date{day: 9})
        ",
    ));
}

#[test]
fn nested_protocol_requires_known_owner_in_same_package() {
    assert_script_fails_with(
        "
        protocol Missing.Format
          def f(self) -> String
        end
        ",
        &["nested protocol `Format` must be declared under a type in the same package"],
    );
}

#[test]
fn nested_protocol_cannot_shadow_enum_variant() {
    assert_script_fails_with(
        "
        enum Color
          Red
          Show

          protocol Show
            def show(self) -> String
          end
        end
        ",
        &["nested protocol `Show` collides with a variant of `Color`"],
    );
}

#[test]
fn unqualified_nested_protocol_name_does_not_resolve() {
    assert_script_fails_with(
        "
        struct Date
          day: Int

          protocol Format
            def format_date(self, date: Date) -> String
          end
        end

        enum ISO8601
          Basic
        end

        impl Format for ISO8601
          def format_date(self, date: Date) -> String
            \"\"
          end
        end
        ",
        &["does not recognize the type name `Format`"],
    );
}
