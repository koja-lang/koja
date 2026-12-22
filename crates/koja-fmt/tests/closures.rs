mod common;

use common::*;

#[test]
fn short_closure_inline() {
    assert_fmt_script(
        "
        def apply(f: fn(Int) -> Int, x: Int) -> Int
          f(x)
        end

        apply(x -> x * 2, 5)
        ",
        "
        def apply(f: (Int -> Int), x: Int) -> Int
          f(x)
        end

        apply(x -> x * 2, 5)
        ",
    );
}

#[test]
fn zero_param_short_closure_round_trips() {
    assert_fmt_script(
        "
        def run(f: fn () -> Int) -> Int
          f()
        end

        run((  ) -> 42)
        ",
        "
        def run(f: (-> Int)) -> Int
          f()
        end

        run(() -> 42)
        ",
    );
}

#[test]
fn short_closure_param_list_keeps_parens() {
    assert_unchanged_script("total = items.reduce(0, (acc, x) -> acc + x)");
    assert_unchanged_script("total = fold(items, (acc: Int, _) -> acc + 1)");
}

#[test]
fn typed_short_closure_param_keeps_parens() {
    assert_unchanged_script("shifted = items.map((x: Int) -> x + 5)");
}

#[test]
fn untyped_single_short_closure_param_drops_parens() {
    assert_fmt_script(
        "
        same = items.map((x) -> x)
        zero = items.map((_) -> 0)
        ",
        "
        same = items.map(x -> x)
        zero = items.map(_ -> 0)
        ",
    );
}

#[test]
fn comment_in_short_closure_param_list_leads_the_argument() {
    assert_fmt_script(
        "
        total = items.reduce(0, (acc, # running sum
          x) -> acc + x)
        ",
        "
        total = items.reduce(
          0,
          # running sum
          (acc, x) -> acc + x,
        )
        ",
    );
}

#[test]
fn short_block_closure_assignment_stays_inline() {
    assert_fmt_script(
        "
        f =
          fn (x: Int, y: Int) -> Int x + y end
        ",
        "
        f = fn (x: Int, y: Int) -> Int x + y end
        ",
    );
}

#[test]
fn long_block_closure_assignment_breaks_after_eq() {
    assert_fmt_script(
        "
        transform = fn (input_value: Int, scaling_factor: Int) -> Int input_value * scaling_factor + 1 end
        ",
        "
        transform =
          fn (input_value: Int, scaling_factor: Int) -> Int
            input_value * scaling_factor + 1
          end
        ",
    );
}

#[test]
fn closure_body_trailing_comment_forces_broken_layout() {
    assert_fmt_script(
        "
        add = fn (a: Int32) -> Int32
          a # body comment
        end
        ",
        "
        add =
          fn (a: Int32) -> Int32
            a # body comment
          end
        ",
    );
    assert_unchanged_script(
        "
        add =
          fn (a: Int32) -> Int32
            a # body comment
          end
        ",
    );
}

#[test]
fn closure_body_leading_comment_forces_broken_layout() {
    assert_unchanged_script(
        "
        g =
          fn (x: Int32) -> Int32
            # double it
            x * 2
          end
        ",
    );
}

#[test]
fn closure_end_line_comment_stays_inline() {
    assert_unchanged_script("f = fn () -> Int 42 end # note");
}

#[test]
fn sole_short_closure_arg_does_not_explode() {
    // An overflowing single call with a sole short-closure argument stays
    // hugged on one line rather than exploding the arg list.
    assert_fmt(
        r#"
        def f(opt: Option<Int>) -> Option<Int>
          some_extremely_long_receiver_variable_name_here.map(value -> value_plus_something)
        end
        "#,
        r#"
        def f(opt: Option<Int>) -> Option<Int>
          some_extremely_long_receiver_variable_name_here.map(value -> value_plus_something)
        end
        "#,
    );
}

#[test]
fn sole_block_closure_arg_hugs_and_breaks_internally() {
    // A sole block-closure argument hugs the parens and breaks inside the
    // closure body, with `end)` closing both the closure and the call.
    assert_fmt(
        r#"
        def f(nums: List<Int>) -> List<Int>
          nums.map(fn (n: Int) -> Int compute_a_doubled_display_value_for_each_number(n) end)
        end
        "#,
        r#"
        def f(nums: List<Int>) -> List<Int>
          nums.map(fn (n: Int) -> Int
            compute_a_doubled_display_value_for_each_number(n)
          end)
        end
        "#,
    );
}

#[test]
fn short_call_with_inline_closure_stays_glued() {
    // The assignment only breaks when the value renders as a
    // multi-line block. An inline-fitting closure does not count.
    assert_unchanged_script("ref = Task.async(fn () -> Int 42 end)");
}

#[test]
fn call_with_multiline_closure_breaks_after_equals() {
    assert_fmt_script(
        "
        ref = Task.async(fn () -> Int
          a = 1
          a + 1
        end)
        ",
        "
        ref =
          Task.async(fn () -> Int
            a = 1
            a + 1
          end)
        ",
    );
}

#[test]
fn closure_with_block_body_takes_broken_layout() {
    // A single-statement body that is itself a block never
    // collapses onto the signature line.
    assert_unchanged_script(
        r#"
        g =
          fn () -> String
            match 1
              1 -> "a"
              _ -> "b"
            end
          end
        "#,
    );
}

#[test]
fn comment_between_equals_and_closure_leads_the_statement() {
    assert_fmt_script(
        "
        failing =
        # note
          fn () -> Bool
            false
          end
        ",
        "
        # note
        failing = fn () -> Bool false end
        ",
    );
}

#[test]
fn comment_before_closure_in_compound_assignment_leads_the_statement() {
    assert_fmt_script(
        "
        handlers +=
        # note
          fn (n: Int) -> Int n + 1 end
        ",
        "
        # note
        handlers += fn (n: Int) -> Int n + 1 end
        ",
    );
}

#[test]
fn comment_before_closure_in_destructure_leads_the_statement() {
    assert_fmt_script(
        "
        (first, second) =
        # note
          fn () -> (Int, Int) (1, 2) end
        ",
        "
        # note
        (first, second) = fn () -> (Int, Int) (1, 2) end
        ",
    );
}

#[test]
fn comment_between_argument_name_and_closure_leads_the_argument() {
    assert_fmt_script(
        "
        run(job:
        # note
          fn (n: Int) -> Int n + 1 end)
        ",
        "
        run(
          # note
          job: fn (n: Int) -> Int n + 1 end,
        )
        ",
    );
}

#[test]
fn comment_before_closure_in_ternary_branch_leads_the_statement() {
    assert_fmt_script(
        "
        pick = fast ?
        # note
          fn (n: Int) -> Int n end : fn (n: Int) -> Int n + 1 end
        ",
        "
        # note
        pick = fast ? fn (n: Int) -> Int n end : fn (n: Int) -> Int n + 1 end
        ",
    );
}

#[test]
fn comment_before_closure_in_group_leads_the_statement() {
    assert_fmt_script(
        "
        wrapped = (
        # note
          fn (n: Int) -> Int n + 1 end)
        ",
        "
        # note
        wrapped = (fn (n: Int) -> Int n + 1 end)
        ",
    );
}
