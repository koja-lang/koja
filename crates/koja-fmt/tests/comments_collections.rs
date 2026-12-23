mod common;

use common::*;

#[test]
fn list_comments_stay_with_elements() {
    assert_fmt_script(
        "
        list = [
          # first element
          1,
          2, # trailing
          3,
        ]
        ",
        "
        list = [
          # first element
          1,
          2, # trailing
          3
        ]
        ",
    );
}

#[test]
fn list_comment_keeps_one_element_per_line() {
    // A comment never brings back packing. Every element takes its
    // own line, also the elements that carry no comment.
    assert_fmt_script(
        "
        big = [
          1, 2, # two
          3, 4, 5, 6,
          # header values start here
          7, 8
        ]
        ",
        "
        big = [
          1,
          2, # two
          3,
          4,
          5,
          6,
          # header values start here
          7,
          8
        ]
        ",
    );
}

#[test]
fn binary_packing_resumes_around_comments() {
    assert_unchanged_script(
        "
        big = <<
          1, 2, # two
          3, 4, 5, 6,
          # header values start here
          7, 8
        >>
        ",
    );
}

#[test]
fn list_comment_before_closing_bracket_stays_inside() {
    assert_unchanged_script(
        "
        closed = [
          1,
          2
          # before the bracket
        ]
        ",
    );
}

#[test]
fn comment_inside_empty_literal_keeps_it_open() {
    assert_unchanged_script(
        "
        list = [
          # nothing yet
        ]
        map = [
          # nothing yet
        :]
        summary = Summary{
          # nothing yet
        }
        ",
    );
}

#[test]
fn map_entry_trailing_comment_stays_with_entry() {
    assert_unchanged_script(
        "
        m = [
          \"a\": 1, # first
          \"b\": 2
        ]
        ",
    );
}

#[test]
fn binary_literal_comment_breaks_its_line() {
    assert_unchanged_script(
        "
        b = <<
          1, 2, # second
          3
        >>
        ",
    );
}

#[test]
fn construction_field_comments_stay_with_fields() {
    assert_unchanged_script(
        "
        p = Point{
          # horizontal
          x: 1,
          y: 2, # vertical
        }
        ",
    );
}

#[test]
fn call_arg_comments_stay_with_args() {
    assert_unchanged_script(
        "
        r = compute(
          # first arg
          2,
          3, # second
        )
        ",
    );
}

#[test]
fn param_comments_force_broken_signature() {
    assert_unchanged(
        "
        def compute(
          # the base value
          base: Int32,
          scale: Int32, # multiplier
        ) -> Int32

          base * scale
        end
        ",
    );
}

#[test]
fn chain_comment_anchors_to_its_link() {
    assert_unchanged_script(
        "
        out =
          [3, 1, 2]
          .map(v -> v * 2)
          # drop the small ones
          .filter(v -> v > 2)
        ",
    );
}

#[test]
fn comment_between_equals_and_chain_root_leads_the_statement() {
    assert_fmt_script(
        r#"
        h =
        # a
          HTTP.Headers.new()
          .set("Content-Type", "text/plain")
          .set("Connection", "close")
        "#,
        r#"
        # a
        h =
          HTTP.Headers.new()
          .set("Content-Type", "text/plain")
          .set("Connection", "close")
        "#,
    );
}

#[test]
fn struct_literal_field_trailing_comment_survives() {
    assert_unchanged(
        "
        def f -> Point
          Point{
            x: 1, # horizontal
            y: 2,
          }
        end
        ",
    );
}

#[test]
fn enum_struct_literal_field_trailing_comment_survives() {
    assert_unchanged(
        "
        def f -> Shape
          Shape.Rect{
            width: 1, # px
            height: 2,
          }
        end
        ",
    );
}

#[test]
fn chain_statement_leading_comment_stays_above_statement() {
    assert_fmt(
        r#"
        def f(code: Int32) -> String
          match code
            1 ->
              # wrap and copy, never free
              error_string(code).to_cstring().to_string().unwrap()
            _ -> "other"
          end
        end
        "#,
        r#"
        def f(code: Int32) -> String
          match code
            1 ->
              # wrap and copy, never free
              error_string(code).to_cstring().to_string().unwrap()

            _ ->
              "other"
          end
        end
        "#,
    );
}

#[test]
fn broken_assignment_head_comment_hoists_above_statement() {
    assert_fmt(
        r#"
        def f -> String
          r = # note
            match 1
              _ -> "x"
            end
          r
        end
        "#,
        r#"
        def f -> String
          # note
          r =
            match 1
              _ -> "x"
            end

          r
        end
        "#,
    );
}

#[test]
fn comment_between_equals_and_list_leads_the_statement() {
    assert_fmt_script(
        "
        total =
        # note
          [1, 2, 3]
        ",
        "
        # note
        total = [1, 2, 3]
        ",
    );
}

#[test]
fn comment_between_equals_and_call_leads_the_statement() {
    assert_fmt_script(
        "
        ref =
        # note
          Task.async(fn () -> Int 42 end)
        ",
        "
        # note
        ref = Task.async(fn () -> Int 42 end)
        ",
    );
}

#[test]
fn comment_before_value_adds_no_blank_line_above_statement() {
    assert_fmt_script(
        "
        first = 1
        second =
        # note
          compute(first)
        third = 3
        ",
        "
        first = 1
        # note
        second = compute(first)
        third = 3
        ",
    );
}

#[test]
fn comment_between_field_name_and_value_leads_the_field() {
    assert_fmt_script(
        "
        p = Point{x:
        # note
          1, y: 2}
        ",
        "
        p = Point{
          # note
          x: 1,
          y: 2,
        }
        ",
    );
}

#[test]
fn comment_between_map_key_and_value_leads_the_entry() {
    assert_fmt_script(
        "
        m = [\"a\":
        # note
          1, \"b\": 2]
        ",
        "
        m = [
          # note
          \"a\": 1,
          \"b\": 2
        ]
        ",
    );
}

#[test]
fn comment_before_parameter_default_leads_the_parameter() {
    assert_fmt(
        "
        def compute(base: Int32 =
        # note
          1, scale: Int32 = 2) -> Int32
          base * scale
        end
        ",
        "
        def compute(
          # note
          base: Int32 = 1,
          scale: Int32 = 2,
        ) -> Int32

          base * scale
        end
        ",
    );
}
