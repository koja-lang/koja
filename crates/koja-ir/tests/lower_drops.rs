//! Pins that heap-managed locals carry a `DropLocal` at scope exit
//! while purely scalar functions carry none.

use koja_ir::{IRBasicBlock, IRFunction, IRInstruction, IRTerminator};

mod common;

use common::{all_instructions, block_labeled, lower_script_source as lower, script_function};

/// Assert `blocks` emit at least one `DropLocal` (rc drop glue is
/// active for the body's heap-leaf locals).
fn assert_has_drop(blocks: &[IRBasicBlock], name: &str) {
    let has_drop =
        all_instructions(blocks).any(|inst| matches!(inst, IRInstruction::DropLocal { .. }));
    assert!(
        has_drop,
        "`{name}` should emit a DropLocal for its heap-leaf local under the rc baseline",
    );
}

/// Assert `blocks` carry no `DropLocal`, the shape a purely scalar
/// body must keep (no heap slots to reclaim).
fn assert_no_drops(blocks: &[IRBasicBlock], name: &str) {
    for inst in all_instructions(blocks) {
        assert!(
            !matches!(inst, IRInstruction::DropLocal { .. }),
            "`{name}` should emit no DropLocal (no heap locals); got {inst:?}",
        );
    }
}

#[test]
fn reassigned_heap_local_emits_droplocal() {
    let source = "
        def taker(prefix: String) -> String
          s = prefix <> \"!\"
          s = \"literal\"
          s
        end

        taker(\"hi\")
    ";

    let script = lower(source);
    assert_has_drop(&script_function(&script, "taker").blocks, "taker");
}

#[test]
fn returned_heap_local_emits_droplocal() {
    let source = "
        def shout(prefix: String) -> String
          s = prefix <> \"!\"
          s
        end

        shout(\"hi\")
    ";

    let script = lower(source);
    assert_has_drop(&script_function(&script, "shout").blocks, "shout");
}

#[test]
fn match_arms_writing_heap_emit_droplocal() {
    let source = "
        def render(c: String) -> String
          result = \"\"
          match c
            \"a\" -> result = result <> \"A\"
            \"b\" -> result = result <> \"B\"
            _ -> result = result <> c
          end
          result
        end

        render(\"a\")
    ";

    let script = lower(source);
    assert_has_drop(&script_function(&script, "render").blocks, "render");
}

#[test]
fn cond_arms_writing_heap_emit_droplocal() {
    let source = "
        def classify(n: Int) -> String
          result = \"\"
          cond
            n < 0 -> result = result <> \"neg\"
            n > 0 -> result = result <> \"pos\"
            else -> result = result <> \"zero\"
          end
          result
        end

        classify(0)
    ";

    let script = lower(source);
    assert_has_drop(&script_function(&script, "classify").blocks, "classify");
}

#[test]
fn struct_field_init_from_heap_local_emits_droplocal() {
    let source = "
        struct Box
          body: String
        end

        def build -> Box
          text = \"hi\" <> \"!\"
          Box{body: text}
        end

        build()
    ";

    let script = lower(source);
    assert_has_drop(&script_function(&script, "build").blocks, "build");
}

#[test]
fn heap_local_passed_as_arg_emits_droplocal() {
    let source = "
        def examine(s: String) -> Int
          s.length()
        end

        def build -> Int
          text = \"hi\" <> \"!\"
          examine(text)
        end

        build()
    ";

    let script = lower(source);
    assert_has_drop(&script_function(&script, "build").blocks, "build");
}

#[test]
fn owned_string_comparison_operand_emits_dropvalue() {
    // `s <> "!"` produces an owned temp consumed by `==`, which
    // yields a Bool. The temp must be released at the comparison or
    // it leaks (regression: `String.split`'s slice-and-compare loop
    // leaked one block per scanned character).
    let source = "
        def check(s: String) -> Bool
          s <> \"!\" == \"hi!\"
        end

        check(\"hi\")
    ";

    let script = lower(source);
    let blocks = &script_function(&script, "check").blocks;
    let has_value_drop =
        all_instructions(blocks).any(|inst| matches!(inst, IRInstruction::DropValue { .. }));
    assert!(
        has_value_drop,
        "`check` should release the owned concat temp consumed by `==`",
    );
}

#[test]
fn arm_scoped_heap_binding_dropped_at_join() {
    // `line` exists only inside the match arm, so it doesn't survive
    // the post-match slot merge and function-exit drops never see it.
    // The arm's tail must release it before branching to the merge
    // (regression: every HTTP.Parser `read_line` leaked its line).
    let source = "
        def make(n: Int, raw: String) -> Option<String>
          match n > 0
            true ->
              line = raw <> \"!\"
              Option.Some(line)
            false ->
              Option.None
          end
        end

        make(1, \"hello\")
    ";

    let script = lower(source);
    let function = script_function(&script, "make");
    let arm_drops_line = function
        .blocks
        .iter()
        .filter(|block| block.label.starts_with("match_body"))
        .flat_map(|block| &block.instructions)
        .any(|inst| matches!(inst, IRInstruction::DropLocal { .. }));
    assert!(
        arm_drops_line,
        "`make` should release the arm-scoped `line` slot at the arm tail",
    );
}

/// The blocks of `function` that end in a branch to the block
/// labeled `merge_label`.
fn blocks_branching_to<'a>(function: &'a IRFunction, merge_label: &str) -> Vec<&'a IRBasicBlock> {
    let merge = block_labeled(&function.blocks, merge_label).id;
    function
        .blocks
        .iter()
        .filter(
            |block| matches!(&block.terminator, IRTerminator::Branch(edge) if edge.block == merge),
        )
        .collect()
}

#[test]
fn heap_local_survives_join_with_returning_else_arm() {
    // The `else` arm returns, so only the `then` arm reaches the
    // join and `s` stays live after it. The arm tail must not
    // release `s`. Before the fix, the read after the `if` saw freed
    // memory on the LLVM backend. The function exit releases `s`.
    let source = "
        def pick(flag: Bool, n: Int) -> Int
          if flag
            s = \"item-\" <> \"#{n}\"
          else
            return 0
          end

          s.length()
        end

        pick(true, 1)
    ";

    let script = lower(source);
    let function = script_function(&script, "pick");
    for block in blocks_branching_to(function, "if_merge") {
        assert_no_drops(std::slice::from_ref(block), "the `then` arm tail of `pick`");
    }
    assert_has_drop(&function.blocks, "pick");
}

#[test]
fn heap_local_survives_join_with_returning_cond_arm() {
    // The first arm returns. Each other arm writes `s`, so `s` stays
    // live after the join and no arm tail releases it. The function
    // exit releases it.
    let source = "
        def size(n: Int) -> Int
          cond
            n > 10 -> return 0
            n > 5 -> s = \"mid-\" <> \"#{n}\"
            else -> s = \"small-\" <> \"#{n}\"
          end

          s.length()
        end

        size(1)
    ";

    let script = lower(source);
    let function = script_function(&script, "size");
    let tails = blocks_branching_to(function, "cond_merge");
    assert_eq!(tails.len(), 2, "two `cond` arms of `size` reach the join");
    for block in tails {
        assert_no_drops(std::slice::from_ref(block), "an open arm tail of `size`");
    }
    assert_has_drop(&function.blocks, "size");
}

#[test]
fn heap_local_of_one_arm_is_dropped_when_no_else_bypasses_it() {
    // With no `else`, one path skips the body, so `s` does not
    // survive the join and the `then` arm tail releases it.
    let source = "
        def show(flag: Bool, n: Int) -> Int
          if flag
            s = \"item-\" <> \"#{n}\"
            s.print()
          end

          n
        end

        show(true, 1)
    ";

    let script = lower(source);
    let function = script_function(&script, "show");
    let tail_drops_s = blocks_branching_to(function, "if_merge")
        .iter()
        .flat_map(|block| &block.instructions)
        .any(|inst| matches!(inst, IRInstruction::DropLocal { .. }));
    assert!(
        tail_drops_s,
        "`show` should release the arm-scoped `s` slot at the `then` arm tail",
    );
}

#[test]
fn early_return_from_match_arm_releases_owned_subject() {
    // `self.get(i).unwrap()` produces an owned temp subject. The
    // `return` arm exits before the arm tail's subject release runs,
    // so the exit path must carry a DropValue for it (regression:
    // `String.trim_start` leaked one char per scanned byte).
    let source = "
        def first_word(s: String) -> String
          match s <> \"!\"
            \" \" -> return \"space\"
            _ -> ()
          end
          \"other\"
        end

        first_word(\"hi\")
    ";

    let script = lower(source);
    let function = script_function(&script, "first_word");
    let return_arm_drops_subject = function
        .blocks
        .iter()
        .filter(|block| {
            block
                .instructions
                .iter()
                .any(|inst| matches!(inst, IRInstruction::DropValue { .. }))
        })
        .any(|block| matches!(block.terminator, koja_ir::IRTerminator::Return { .. }));
    assert!(
        return_arm_drops_subject,
        "the `return` arm should release the owned match subject on its exit path",
    );
}

#[test]
fn pattern_bind_slot_is_never_dropped() {
    // `Option.Some(v)` writes the subject's payload storage into `v`
    // without a Clone, so the slot borrows and no drop site may free
    // it (regression: arm-join drops double-freed every bind payload).
    let source = "
        def take(o: Option<String>) -> Int
          match o
            Option.Some(v) -> v.length()
            Option.None -> 0
          end
        end

        take(Option.Some(\"hello\"))
    ";

    let script = lower(source);
    let function = script_function(&script, "take");
    // The `o` param slot's release elaborates into a `$drop$` call
    // (composite enum), so any remaining `DropLocal` could only be
    // the heap-leaf `v` slot, which must never be freed.
    let drops_bind_slot = all_instructions(&function.blocks)
        .any(|inst| matches!(inst, IRInstruction::DropLocal { .. }));
    assert!(
        !drops_bind_slot,
        "`take` must never drop the borrowed bind `v`",
    );
}

#[test]
fn union_widened_owned_arg_is_released_after_call() {
    // Widening moves the owned `String` temp into the union without
    // an acquire, so the ownership stamp must transfer. The call's
    // temp-release site then frees the union and with it the payload
    // (regression: every `socket.write(serialized)` against a
    // `Binary | String` param leaked the widened string).
    let source = "
        def sink(data: Binary | String) -> Int
          match data
            b: Binary -> b.byte_size()
            s: String -> s.length()
          end
        end

        def go(prefix: String) -> Int
          sink(prefix <> \"!\")
        end

        go(\"hi\")
    ";

    let script = lower(source);
    let function = script_function(&script, "go");
    // Elaborate has already rewritten the composite `DropValue` into
    // the synthesized `$drop$` call by the time the script seals.
    let drops_union_temp = all_instructions(&function.blocks).any(|inst| {
        matches!(
            inst,
            IRInstruction::Call { callee, .. }
                if callee.mangled().starts_with("Union_") && callee.mangled().ends_with(".$drop$")
        )
    });
    assert!(
        drops_union_temp,
        "`go` should release the owned union temp after the `sink` call",
    );
}

#[test]
fn scalar_program_emits_no_droplocal() {
    let source = "
        def add(a: Int, b: Int) -> Int
          a + b
        end

        add(1, 2)
    ";

    let script = lower(source);
    assert_no_drops(&script_function(&script, "add").blocks, "add");
    assert_no_drops(&script.blocks, "script body");
}
