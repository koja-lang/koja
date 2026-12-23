//! Consume-fusion regressions (`elaborate::consume`). Pins that a
//! collection mutator call (`List.append`, `Map.put`, `Map.remove`,
//! `Set.insert`, `Set.remove`) whose receiver value dies at the call
//! site is rewritten to its `.$consume$` twin with the death deleted
//! (and a `ConsumeLocal` handing over the slot when the receiver came
//! from one), that the twin registers as an
//! empty-bodied `Consuming` intrinsic next to the original, that a
//! `String` / `Binary` `<>` whose lhs dies there is flagged
//! `consumes_lhs`, and that a receiver that stays live keeps the
//! copying form.

use koja_ir::{
    ConcatKind, ConsumingMethod, FunctionKind, IRBasicBlock, IRInstruction, IRIntrinsicId,
    IRLocalId, IRScript, ValueId,
};

mod common;

use common::{all_instructions, lower_script_source as lower, script_function};

/// Mangled callee names of every `Call` across `blocks`.
fn callees(blocks: &[IRBasicBlock]) -> Vec<&str> {
    all_instructions(blocks)
        .filter_map(|instruction| match instruction {
            IRInstruction::Call { callee, .. } => Some(callee.mangled()),
            _ => None,
        })
        .collect()
}

/// Callees of consuming-twin calls (`.$consume$` symbols) across
/// `blocks`.
fn consuming_callees(blocks: &[IRBasicBlock]) -> Vec<&str> {
    callees(blocks)
        .into_iter()
        .filter(|callee| callee.contains(".$consume$"))
        .collect()
}

/// Copying-intrinsic calls to `method` (an unfused mutator such as
/// `append` or `remove`) across `blocks`.
fn copying_calls(blocks: &[IRBasicBlock], method: &str) -> usize {
    callees(blocks)
        .into_iter()
        .filter(|callee| callee.contains(method) && !callee.contains(".$consume$"))
        .count()
}

/// `(consumes_lhs, kind)` of every `Concat` across `blocks`, in
/// emission order.
fn concats(blocks: &[IRBasicBlock]) -> Vec<(bool, ConcatKind)> {
    all_instructions(blocks)
        .filter_map(|instruction| match instruction {
            IRInstruction::Concat {
                consumes_lhs, kind, ..
            } => Some((*consumes_lhs, *kind)),
            _ => None,
        })
        .collect()
}

/// Count of consuming `Concat`s across `blocks`.
fn consuming_concats(blocks: &[IRBasicBlock]) -> usize {
    concats(blocks)
        .into_iter()
        .filter(|(consumes_lhs, _)| *consumes_lhs)
        .count()
}

/// The slots handed over by every `ConsumeLocal` across `blocks`, in
/// emission order.
fn consumed_slots(blocks: &[IRBasicBlock]) -> Vec<IRLocalId> {
    all_instructions(blocks)
        .filter_map(|instruction| match instruction {
            IRInstruction::ConsumeLocal { local } => Some(*local),
            _ => None,
        })
        .collect()
}

/// The slot handed over directly before the fused call at
/// `call_index`, or `None` when no `ConsumeLocal` sits there.
fn slot_consumed_before(block: &IRBasicBlock, call_index: usize) -> Option<IRLocalId> {
    match block.instructions.get(call_index.checked_sub(1)?) {
        Some(IRInstruction::ConsumeLocal { local }) => Some(*local),
        _ => None,
    }
}

/// The slot read into `value` within `block`, when its def is a
/// `LocalRead`.
fn slot_read_into(block: &IRBasicBlock, value: ValueId) -> Option<IRLocalId> {
    block
        .instructions
        .iter()
        .find_map(|instruction| match instruction {
            IRInstruction::LocalRead { dest, local, .. } if *dest == value => Some(*local),
            _ => None,
        })
}

/// The registered twin function whose symbol contains `needle`,
/// asserted to be an empty-bodied `Consuming` intrinsic for `method`.
fn assert_twin_registered(script: &IRScript, needle: &str, method: ConsumingMethod) {
    let twin = script
        .packages
        .iter()
        .flat_map(|package| package.functions.values())
        .find(|function| {
            let mangled = function.symbol.mangled();
            mangled.contains(needle) && mangled.contains(".$consume$")
        })
        .unwrap_or_else(|| panic!("no `.$consume$` twin containing `{needle}` was registered"));
    assert!(
        matches!(
            twin.kind,
            FunctionKind::Intrinsic(IRIntrinsicId::Consuming(m)) if m == method
        ),
        "twin `{}` should be a Consuming({method:?}) intrinsic, got {:?}",
        twin.symbol,
        twin.kind,
    );
    assert!(
        twin.blocks.is_empty(),
        "twin `{}` should have an empty body (backends synthesize it)",
        twin.symbol,
    );
    let original = script
        .function(twin.symbol.mangled().trim_end_matches(".$consume$"))
        .expect("twin's copying original should stay registered");
    assert_eq!(
        twin.params.len(),
        original.params.len(),
        "twin `{}` should keep the original's signature",
        twin.symbol,
    );
}

#[test]
fn rebind_loop_fuses_append_into_consuming_twin() {
    let source = "
        def build(n: Int) -> List<Int>
          xs: List<Int> = []
          i = 0
          while i < n
            xs = xs.append(i)
            i += 1
          end
          xs
        end

        build(3).length()
    ";

    let script = lower(source);
    let blocks = &script_function(&script, "build").blocks;
    assert_eq!(
        consuming_callees(blocks).len(),
        1,
        "the rebind loop's append should fuse",
    );
    assert_eq!(
        copying_calls(blocks, "append"),
        0,
        "no copying append call should remain in the loop",
    );
    assert_twin_registered(&script, "append", ConsumingMethod::ListAppend);
}

#[test]
fn fused_rebind_deletes_the_stale_read_and_drop() {
    let source = "
        def push(xs: List<Int>, item: Int) -> List<Int>
          out = xs.slice(0, xs.length())
          out = out.append(item)
          out
        end

        push([1], 2).length()
    ";

    let script = lower(source);
    let blocks = &script_function(&script, "push").blocks;
    let consuming = consuming_callees(blocks);
    assert_eq!(consuming.len(), 1, "the rebind append should fuse");

    // The receiver's death was fused away, so no `DropValue` of a
    // list-typed value may remain between the consuming call and the
    // slot write (the whole trio collapsed to call + write).
    for block in &script_function(&script, "push").blocks {
        let Some(call_index) = block.instructions.iter().position(|instruction| {
            matches!(
                instruction,
                IRInstruction::Call { callee, .. } if callee.mangled().contains(".$consume$")
            )
        }) else {
            continue;
        };
        let Some(IRInstruction::LocalWrite { local: written, .. }) =
            block.instructions.get(call_index + 1)
        else {
            panic!("a fused rebind should be followed directly by the slot write");
        };
        assert_eq!(
            slot_consumed_before(block, call_index),
            Some(*written),
            "the fused rebind should hand over the slot it rewrites: {:#?}",
            block.instructions,
        );
    }
}

#[test]
fn owned_temp_chain_fuses_every_append() {
    let source = "
        def chain(seed: List<Int>) -> List<Int>
          seed.append(1).append(2)
        end

        chain([]).length()
    ";

    let script = lower(source);
    let blocks = &script_function(&script, "chain").blocks;
    assert_eq!(
        consuming_callees(blocks).len(),
        2,
        "the `seed` slot dies at the exit drop and the intermediate is an owned temp, so both fuse",
    );
    assert_eq!(copying_calls(blocks, "append"), 0);
    assert_eq!(
        consumed_slots(blocks).len(),
        1,
        "only the first link reads a slot, so only it hands one over",
    );
}

#[test]
fn append_passed_to_a_tail_call_fuses_at_the_slot_exit() {
    let source = "
        def build(n: Int, acc: List<Int>) -> List<Int>
          match n
            0 -> acc
            _ -> build(n - 1, acc.append(n))
          end
        end

        build(3, []).length()
    ";

    let script = lower(source);
    let blocks = &script_function(&script, "build").blocks;
    assert_eq!(
        consuming_callees(blocks).len(),
        1,
        "the receiver's slot dies at the exit drop before the back-edge, so the append fuses",
    );
    assert_eq!(copying_calls(blocks, "append"), 0);
    let fused_block = blocks
        .iter()
        .find(|block| {
            block.instructions.iter().any(|instruction| {
                matches!(
                    instruction,
                    IRInstruction::Call { callee, .. } if callee.mangled().contains(".$consume$")
                )
            })
        })
        .expect("a block holds the fused append");
    let list_drops = fused_block
        .instructions
        .iter()
        .filter(|instruction| {
            matches!(instruction, IRInstruction::DropLocal { ty, .. } if ty.is_heap_managed())
        })
        .count();
    assert_eq!(
        list_drops, 0,
        "the accumulator slot's exit drop is the death the fusion deleted",
    );
    let call_index = fused_block
        .instructions
        .iter()
        .position(|instruction| {
            matches!(
                instruction,
                IRInstruction::Call { callee, .. } if callee.mangled().contains(".$consume$")
            )
        })
        .expect("the fused append is in this block");
    let IRInstruction::Call { args, .. } = &fused_block.instructions[call_index] else {
        unreachable!("position matched a Call");
    };
    let receiver_slot = slot_read_into(fused_block, args[0]).expect("the receiver is a slot read");
    assert_eq!(
        slot_consumed_before(fused_block, call_index),
        Some(receiver_slot),
        "the exit drop is replaced by a handoff of the accumulator slot: {:#?}",
        fused_block.instructions,
    );
    // The fused result is an owned temp forwarded through the tail
    // call, so it moves through the back-edge with no clone glue.
    assert!(
        !fused_block.instructions.iter().any(|instruction| matches!(
            instruction,
            IRInstruction::Call { callee, .. } if callee.mangled().contains(".$clone$")
        )),
        "the appended list must not be cloned before the back-edge: {:#?}",
        fused_block.instructions,
    );
}

#[test]
fn slot_written_before_its_exit_drop_keeps_the_copying_intrinsic() {
    let source = "
        def reset(xs: List<Int>) -> List<Int>
          ys = xs.append(1)
          xs = ys
          ys
        end

        reset([2]).length()
    ";

    let script = lower(source);
    let blocks = &script_function(&script, "reset").blocks;
    assert!(
        consuming_callees(blocks).is_empty(),
        "a slot rewritten before its exit drop still holds live storage at the site",
    );
    assert_eq!(copying_calls(blocks, "append"), 1);
}

#[test]
fn live_receiver_keeps_the_copying_intrinsic() {
    let source = "
        def keep(xs: List<Int>) -> Int
          ys = xs.append(1)
          ys.length() + xs.length()
        end

        keep([2])
    ";

    let script = lower(source);
    let blocks = &script_function(&script, "keep").blocks;
    assert!(
        consuming_callees(blocks).is_empty(),
        "a receiver that stays live must not fuse",
    );
    assert_eq!(copying_calls(blocks, "append"), 1);
}

#[test]
fn map_put_and_set_insert_rebinds_fuse() {
    let source = "
        def tally(n: Int) -> Int
          m: Map<Int, Int> = Map.new()
          m = m.put(n, n * 2)
          s: Set<Int> = Set.new()
          s = s.insert(n)
          m.length() + s.length()
        end

        tally(4)
    ";

    let script = lower(source);
    let blocks = &script_function(&script, "tally").blocks;
    assert_eq!(
        consuming_callees(blocks).len(),
        2,
        "both the map put and the set insert rebinds should fuse",
    );
    assert_twin_registered(&script, "put", ConsumingMethod::MapPut);
    assert_twin_registered(&script, "insert", ConsumingMethod::SetInsert);
}

#[test]
fn map_remove_and_set_remove_rebinds_fuse() {
    let source = "
        def prune(n: Int) -> Int
          m: Map<Int, Int> = Map.new()
          m = m.remove(n)
          s: Set<Int> = Set.new()
          s = s.remove(n)
          m.length() + s.length()
        end

        prune(4)
    ";

    let script = lower(source);
    let blocks = &script_function(&script, "prune").blocks;
    assert_eq!(
        consuming_callees(blocks).len(),
        2,
        "both the map remove and the set remove rebinds should fuse",
    );
    assert_eq!(copying_calls(blocks, "remove"), 0);
    // Each collection has one twin here, so its name picks the twin.
    assert_twin_registered(&script, "Map_", ConsumingMethod::MapRemove);
    assert_twin_registered(&script, "Set_", ConsumingMethod::SetRemove);
}

#[test]
fn live_remove_receiver_keeps_the_copying_intrinsic() {
    let source = "
        def keep(m: Map<Int, Int>) -> Int
          rest = m.remove(1)
          rest.length() + m.length()
        end

        keep([1: 2])
    ";

    let script = lower(source);
    let blocks = &script_function(&script, "keep").blocks;
    assert!(
        consuming_callees(blocks).is_empty(),
        "a receiver that stays live must not fuse",
    );
    assert_eq!(copying_calls(blocks, "remove"), 1);
}

#[test]
fn alias_taken_before_the_rebind_still_fuses() {
    // `b = a` deep-clones, so consuming `a`'s buffer afterward is
    // safe and the fusion must not be blocked by the earlier alias.
    let source = "
        def split(seed: Int) -> Int
          a: List<Int> = [seed]
          b = a
          a = a.append(seed)
          a.length() + b.length()
        end

        split(7)
    ";

    let script = lower(source);
    let blocks = &script_function(&script, "split").blocks;
    // Two fused sites, as the `[seed]` literal's construction append
    // is an owned temp and fuses as well.
    assert_eq!(
        consuming_callees(blocks).len(),
        2,
        "the rebind should fuse even with an earlier alias of the slot",
    );
    assert_eq!(copying_calls(blocks, "append"), 0);
}

#[test]
fn chained_rebind_fuses_every_append_link() {
    let source = "
        def twice(n: Int) -> List<Int>
          xs: List<Int> = []
          xs = xs.append(n).append(n + 1)
          xs
        end

        twice(1).length()
    ";

    let script = lower(source);
    let blocks = &script_function(&script, "twice").blocks;
    assert_eq!(
        consuming_callees(blocks).len(),
        2,
        "both links of the chained rebind should fuse",
    );
    assert_eq!(copying_calls(blocks, "append"), 0);
}

#[test]
fn concat_rebind_loop_consumes_lhs() {
    let source = "
        def build(n: Int) -> String
          result = \"\"
          i = 0
          while i < n
            result = result <> \"x\"
            i += 1
          end
          result
        end

        build(3).byte_length()
    ";

    let script = lower(source);
    let blocks = &script_function(&script, "build").blocks;
    assert_eq!(
        concats(blocks),
        vec![(true, ConcatKind::String)],
        "the rebind loop's concat should consume its lhs",
    );
}

#[test]
fn interpolation_accumulator_consumes_lhs() {
    let source = "
        def build(n: Int) -> String
          result = \"\"
          i = 0
          while i < n
            result = \"#{result}-#{i}\"
            i += 1
          end
          result
        end

        build(3).byte_length()
    ";

    let script = lower(source);
    let blocks = &script_function(&script, "build").blocks;
    // `result <> "-"` reads the slot and carries into `<> i.format()`,
    // so both links consume.
    assert_eq!(consuming_concats(blocks), 2);
    assert!(
        concats(blocks)
            .iter()
            .all(|(consumes_lhs, _)| *consumes_lhs),
        "every link of the interpolation chain should consume: {:?}",
        concats(blocks),
    );
}

#[test]
fn concat_chain_rebind_consumes_every_link() {
    let source = "
        def build(parts: List<String>) -> String
          result = \"\"
          for part in parts
            result = result <> \",\" <> part
          end
          result
        end

        build([\"a\"]).byte_length()
    ";

    let script = lower(source);
    let blocks = &script_function(&script, "build").blocks;
    assert_eq!(
        concats(blocks),
        vec![(true, ConcatKind::String), (true, ConcatKind::String)],
        "the slot read carries through the chain, so both links consume",
    );
}

#[test]
fn owned_temp_concat_consumes_lhs() {
    let source = "
        def wrap(s: String) -> String
          (s <> \"[\") <> \"]\"
        end

        wrap(\"a\").byte_length()
    ";

    let script = lower(source);
    let blocks = &script_function(&script, "wrap").blocks;
    assert_eq!(
        concats(blocks),
        vec![(true, ConcatKind::String), (true, ConcatKind::String)],
        "the `s` slot dies at the exit drop and the intermediate is an owned temp, so both consume",
    );
}

#[test]
fn live_concat_lhs_keeps_copying() {
    let source = "
        def keep(s: String) -> Int
          t = s <> \"!\"
          t.byte_length() + s.byte_length()
        end

        keep(\"a\")
    ";

    let script = lower(source);
    let blocks = &script_function(&script, "keep").blocks;
    assert_eq!(consuming_concats(blocks), 0, "a live lhs must not consume");
}

#[test]
fn self_concat_and_bits_keep_copying() {
    let source = "
        def double(s: String) -> String
          s = s <> s
          s
        end

        def bits(b: Bits) -> Bits
          b = b <> <<1::1>>
          b
        end

        double(\"a\").byte_length() + bits(<<1::1>>).bit_size()
    ";

    let script = lower(source);
    assert_eq!(
        consuming_concats(&script_function(&script, "double").blocks),
        0,
        "`s <> s` reads the lhs block as rhs, so it must not consume",
    );
    assert_eq!(
        concats(&script_function(&script, "bits").blocks),
        vec![(false, ConcatKind::Bits)],
        "Bits has no in-place form",
    );
}
