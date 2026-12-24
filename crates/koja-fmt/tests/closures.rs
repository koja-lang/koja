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
    assert_unchanged_script("total = fold(items, (acc: Int, _: Int) -> acc + 1)");
}

#[test]
fn typed_wildcard_keeps_its_type_and_its_parens() {
    assert_unchanged_script("zero = items.map((_: Int) -> 0)");
    assert_unchanged_script("zero = fn (_: Int) -> 0 end");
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

#[test]
fn closure_with_no_return_type_prints_the_new_head() {
    assert_fmt_script(
        "
        f = fn () 42 end
        g = fn (x) x + 1 end
        h = fn (_) 0 end
        ",
        "
        f = fn -> 42 end

        g = fn x -> x + 1 end

        h = fn _ -> 0 end
        ",
    );
}

#[test]
fn new_head_with_no_parentheses_round_trips() {
    assert_unchanged_script("f = fn -> 42 end");
    assert_unchanged_script("g = fn x -> x + 1 end");
    assert_unchanged_script("h = fn _ -> 0 end");
    assert_unchanged_script("pair = fn x -> (x, x) end");
}

#[test]
fn new_head_drops_parentheses_it_does_not_need() {
    assert_fmt_script(
        "
        f = fn () ->
          42
        end
        g = fn (x) ->
          x + 1
        end
        ",
        "
        f = fn -> 42 end

        g = fn x -> x + 1 end
        ",
    );
}

#[test]
fn new_head_with_parentheses_stays_on_one_line() {
    // A type, or a second parameter, keeps the parentheses.
    assert_fmt_script(
        "
        add = fn (a: Int, b: Int) a + b end
        ",
        "
        add = fn (a: Int, b: Int) -> a + b end
        ",
    );
    assert_fmt_script(
        "
        typed =
          fn (n: Int) ->
            n + 1
          end
        ",
        "
        typed = fn (n: Int) -> n + 1 end
        ",
    );
    assert_unchanged_script("sum = fn (a, b) -> a + b end");
    assert_unchanged_script("pair = fn (a, b) -> [a, b] end");
    assert_unchanged_script("diff = fn (a, b) -> -a + b end");
    assert_unchanged_script("text = fn (a, b) -> \"#{a} #{b}\" end");
    assert_unchanged_script("most = fn (a, b) -> a.max(b) end");
    assert_unchanged_script("pick = fn (a, b) -> a > b ? a : b end");
    assert_unchanged_script("keep = fn (a, b) -> total = a + b end");
}

#[test]
fn new_head_with_parentheses_ends_the_line_before_a_type_name() {
    // On one line, the body would read as the return type of the old
    // head.
    assert_unchanged_script(
        "
        point =
          fn (a, b) ->
            Point{x: a, y: b}
          end
        ",
    );
    assert_unchanged_script(
        "
        some =
          fn (a, b) ->
            Option.Some(a + b)
          end
        ",
    );
    assert_unchanged_script(
        "
        most =
          fn (a, b) ->
            Math.max(a, b) > 3 ? a : b
          end
        ",
    );
}

#[test]
fn new_head_with_parentheses_ends_the_line_before_a_parenthesis() {
    assert_unchanged_script(
        "
        pair =
          fn (a, b) ->
            (a, b)
          end
        ",
    );
    assert_unchanged_script(
        "
        twice =
          fn (a, b) ->
            (a + b) * 2
          end
        ",
    );
    assert_unchanged_script(
        "
        unit =
          fn (a, b) ->
            ()
          end
        ",
    );
    assert_unchanged_script(
        "
        parts =
          fn (a, b) ->
            (x, y) = split(a, b)
          end
        ",
    );
}

#[test]
fn long_new_head_with_parentheses_breaks_after_the_arrow() {
    assert_fmt_script(
        "
        scale = fn (input_value, scaling_factor) -> input_value * scaling_factor + another_rather_long_offset_name end
        ",
        "
        scale =
          fn (input_value, scaling_factor) ->
            input_value * scaling_factor + another_rather_long_offset_name
          end
        ",
    );
}

#[test]
fn closure_with_a_return_type_keeps_the_old_head() {
    assert_unchanged_script("f = fn () -> Int 42 end");
    assert_unchanged_script("g = fn (x: Int) -> Int x + 1 end");
}

#[test]
fn new_head_with_statements_takes_the_broken_layout() {
    assert_unchanged_script(
        "
        scale =
          fn x ->
            y = x + 1
            y * 10
          end
        ",
    );
    assert_unchanged_script(
        "
        each(items, fn item ->
            IO.puts(item)
            IO.puts(\"done\")
          end)
        ",
    );
}

#[test]
fn sole_new_head_closure_arg_hugs_the_call() {
    assert_fmt_script(
        "
        run(fn (a: Int, b: Int)
          sum = a + b
          sum * 2
        end)
        ",
        "
        run(fn (a: Int, b: Int) ->
          sum = a + b
          sum * 2
        end)
        ",
    );
}

#[test]
fn block_closure_with_one_expression_in_a_call_argument_prints_short() {
    assert_fmt_script(
        "
        titles = issues.map(fn issue -> issue.title end)
        doubled = apply(5, fn x -> x * 2 end)
        named = run(job: fn n -> n + 1 end)
        ",
        "
        titles = issues.map(issue -> issue.title)
        doubled = apply(5, x -> x * 2)
        named = run(job: n -> n + 1)
        ",
    );
}

#[test]
fn block_closure_in_a_call_argument_keeps_the_parentheses_it_needs() {
    assert_fmt_script(
        "
        seven = run(fn -> 7 end)
        typed = run(fn (a: Int, b: Int) -> a + b end)
        total = items.reduce(0, fn (acc, x) -> acc + x end)
        ",
        "
        seven = run(() -> 7)
        typed = run((a: Int, b: Int) -> a + b)
        total = items.reduce(0, (acc, x) -> acc + x)
        ",
    );
}

#[test]
fn block_closure_written_across_lines_in_a_call_argument_prints_short() {
    assert_fmt_script(
        "
        names = items.map(fn item ->
          item.name
        end)
        ",
        "
        names = items.map(item -> item.name)
        ",
    );
}

#[test]
fn block_closure_with_the_old_head_in_a_call_argument_prints_short() {
    assert_fmt_script(
        "
        sum = run(fn (a: Int, b: Int) a + b end)
        ",
        "
        sum = run((a: Int, b: Int) -> a + b)
        ",
    );
}

#[test]
fn block_closure_with_one_expression_in_a_tuple_variant_prints_short() {
    assert_fmt_script(
        "
        each = Hook.Each(fn x -> x + 1 end)
        both = Hook.Both(fn x -> x * 2 end, 5)
        ",
        "
        each = Hook.Each(x -> x + 1)
        both = Hook.Both(x -> x * 2, 5)
        ",
    );
}

#[test]
fn block_closures_in_a_method_chain_print_short() {
    assert_fmt_script(
        "
        sum = items.map(fn x -> x + 1 end).filter(fn x -> x > 2 end)
        ",
        "
        sum = items.map(x -> x + 1).filter(x -> x > 2)
        ",
    );
}

#[test]
fn short_closure_from_a_block_closure_is_stable() {
    let once = fmt_script("run(fn (a, b) ->\n  a + b\nend)\n");
    assert_eq!(once, "run((a, b) -> a + b)\n");
    assert_eq!(fmt_script(&once), once);
}

#[test]
fn block_closure_with_a_return_type_in_a_call_argument_stays() {
    assert_unchanged_script("next = run(fn (x: Int) -> Int x + 1 end)");
}

#[test]
fn block_closure_with_statements_in_a_call_argument_stays() {
    assert_unchanged_script(
        "
        run(fn x ->
          y = x + 1
          y * 2
        end)
        ",
    );
    assert_unchanged_script("run(fn x -> total = x end)");
}

#[test]
fn block_closure_with_a_block_body_in_a_call_argument_stays() {
    assert_unchanged_script(
        r#"
        run(fn x ->
          match x
            1 -> "a"
            _ -> "b"
          end
        end)
        "#,
    );
    assert_unchanged_script(
        r#"
        run(fn ->
          """
          text
          """
        end)
        "#,
    );
}

#[test]
fn block_closure_with_a_statement_keyword_in_a_call_argument_stays() {
    // `fail` and `assert` are valid only as a statement. The body of a
    // short closure is not a statement.
    assert_unchanged_script(r#"run(fn x -> fail "no" end)"#);
    assert_unchanged_script("check(fn x -> assert x > 0 end)");
}

#[test]
fn block_closure_with_a_comment_in_a_call_argument_stays() {
    assert_unchanged_script(
        "
        run(fn x ->
          # note
          x + 1
        end)
        ",
    );
    assert_unchanged_script(
        "
        run(fn x -> # note
          x + 1
        end)
        ",
    );
    assert_unchanged_script(
        "
        run(fn x ->
          x + 1 # note
        end)
        ",
    );
    assert_unchanged_script(
        "
        run(fn x ->
          x + 1
          # note
        end)
        ",
    );
}

#[test]
fn comment_after_the_call_does_not_keep_the_block_closure() {
    assert_fmt_script("run(fn -> 7 end) # after", "run(() -> 7) # after");
}

#[test]
fn block_closure_outside_a_call_argument_stays() {
    assert_unchanged_script("in_list = [fn x -> x + 1 end]");
    assert_unchanged_script("in_field = Point{f: fn x -> x + 1 end}");
    assert_unchanged_script("in_variant_field = Shape.Circle{f: fn x -> x + 1 end}");
    assert_unchanged_script("in_group = (fn x -> x + 1 end)");
    assert_unchanged_script("in_ternary = flag ? fn x -> x + 1 end : fn x -> x end");
}

#[test]
fn block_closure_in_the_body_of_a_short_closure_stays() {
    assert_unchanged_script("curried = f(a -> fn b -> a + b end)");
    assert_unchanged_script(
        "
        curried =
          f(fn a ->
            fn b -> a + b end
          end)
        ",
    );
}

#[test]
fn long_short_closure_from_a_block_closure_breaks_like_a_short_closure() {
    assert_fmt_script(
        "
        each(fn item -> do_something_rather_long_with(item, and_another_argument, and_more_again) end)
        ",
        "
        each(item -> do_something_rather_long_with(
          item,
          and_another_argument,
          and_more_again,
        ))
        ",
    );
}

#[test]
fn long_new_head_closure_breaks_after_the_arrow() {
    assert_fmt_script(
        "
        transform = fn input_value -> input_value * some_scaling_factor_with_a_long_name + another_long_offset_name end
        ",
        "
        transform =
          fn input_value ->
            input_value * some_scaling_factor_with_a_long_name +
              another_long_offset_name
          end
        ",
    );
}

#[test]
fn comment_after_the_arrow_of_a_new_head_stays_on_the_head() {
    assert_unchanged_script(
        "
        note =
          fn x -> # note
            x + 1
          end
        ",
    );
}

#[test]
fn nested_new_heads_round_trip() {
    assert_unchanged_script(
        "
        curried =
          fn a ->
            fn b -> a + b end
          end
        ",
    );
}
