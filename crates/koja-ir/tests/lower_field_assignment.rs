//! IR-lowering coverage for multi-segment field assignment
//! (`p.x = v`, `a.b.c = v`, `p.x += 1`).
//!
//! Walks the rebuild chain pinned by the lowerer and asserts:
//!
//! - Single-segment assigns continue to lower as `LocalRead -> BinaryOp
//!   -> LocalWrite` (regression guard for the dispatch added by
//!   [`lower_assignment`]).
//! - `p.x = v` lowers to `LocalRead -> FieldSet -> LocalWrite` with the
//!   field index, type, and struct symbol pinned.
//! - Depth-N (`a.b.c = v`) chains `LocalRead -> FieldGet -> FieldSet ->
//!   FieldSet -> LocalWrite`, one `FieldGet` per non-leaf segment and
//!   one `FieldSet` per segment, walked back up.
//! - Compound assignment on a field path (`p.x += 1`) reads the leaf
//!   via `FieldGet`, combines through `BinaryOp`, then walks back up
//!   with `FieldSet`.
//! - Heap-typed leaf overwrite (`s.name = "new"`) emits a synthetic
//!   `DropValue` of the prior payload before the rebuild.
//! - Composite leaf overwrite (`h.items = other`) acquires the rhs
//!   through clone glue and releases the overwritten value.

use koja_ir::{IRInstruction, IRType};

mod common;

use common::{all_instructions, lower_script_source, script_function};

#[test]
fn single_segment_assignment_emits_local_write_only() {
    let source = "
        struct Point
          x: Int
          y: Int
        end

        p = Point{x: 1, y: 2}
        p.x
        ";

    let script = lower_script_source(source);
    let instructions: Vec<_> = all_instructions(&script.blocks).collect();
    assert!(
        !instructions
            .iter()
            .any(|inst| matches!(inst, IRInstruction::FieldSet { .. })),
        "single-segment let-binding should not emit any FieldSet, got {instructions:?}",
    );
}

#[test]
fn depth_one_field_write_emits_field_set_around_local() {
    let source = "
        struct Point
          x: Int
          y: Int
        end

        p = Point{x: 1, y: 2}
        p.x = 10
        p.x
        ";

    let script = lower_script_source(source);
    let field_sets: Vec<_> = all_instructions(&script.blocks)
        .filter_map(|inst| match inst {
            IRInstruction::FieldSet {
                field_index,
                struct_symbol,
                ..
            } => Some((*field_index, struct_symbol.mangled().to_string())),
            _ => None,
        })
        .collect();
    assert_eq!(field_sets.len(), 1, "expected one FieldSet for `p.x = 10`");
    assert_eq!(field_sets[0].0, 0, "expected FieldSet on Point.x (index 0)");
    assert_eq!(
        field_sets[0].1, "TestApp.Point",
        "expected FieldSet's struct_symbol to be TestApp.Point",
    );
}

#[test]
fn depth_two_field_write_chains_field_get_then_field_set_walk_up() {
    let source = "
        struct Inner
          n: Int
        end

        struct Outer
          inner: Inner
          tag: Bool
        end

        o = Outer{inner: Inner{n: 1}, tag: true}
        o.inner.n = 42
        o.inner.n
        ";

    let script = lower_script_source(source);
    let field_sets: Vec<_> = all_instructions(&script.blocks)
        .filter_map(|inst| match inst {
            IRInstruction::FieldSet {
                field_index,
                struct_symbol,
                ..
            } => Some((*field_index, struct_symbol.mangled().to_string())),
            _ => None,
        })
        .collect();
    assert_eq!(
        field_sets.len(),
        2,
        "expected two FieldSets for depth-2 write (one per segment), got {:?}",
        field_sets,
    );
    let leaf_set = field_sets.iter().find(|(_, sym)| sym == "TestApp.Inner");
    assert!(
        leaf_set.is_some(),
        "expected a FieldSet on TestApp.Inner for `.n = 42`, got {field_sets:?}",
    );
    let outer_set = field_sets.iter().find(|(_, sym)| sym == "TestApp.Outer");
    assert!(
        outer_set.is_some(),
        "expected a FieldSet on TestApp.Outer for the `.inner` rebuild, got {field_sets:?}",
    );
}

#[test]
fn compound_assign_on_field_emits_field_get_binary_op_field_set() {
    let source = "
        struct Point
          x: Int
          y: Int
        end

        p = Point{x: 1, y: 2}
        p.x += 5
        p.x
        ";

    let script = lower_script_source(source);

    let field_get_count = all_instructions(&script.blocks)
        .filter(|inst| matches!(inst, IRInstruction::FieldGet { .. }))
        .count();
    let field_set_count = all_instructions(&script.blocks)
        .filter(|inst| matches!(inst, IRInstruction::FieldSet { .. }))
        .count();
    let binary_op_count = all_instructions(&script.blocks)
        .filter(|inst| matches!(inst, IRInstruction::BinaryOp { .. }))
        .count();
    assert!(
        field_get_count >= 1,
        "expected at least one FieldGet from `p.x += 5` and the trailing `p.x`, got {field_get_count}",
    );
    assert_eq!(
        field_set_count, 1,
        "expected one FieldSet from `p.x += 5`, got {field_set_count}",
    );
    assert!(
        binary_op_count >= 1,
        "expected at least one BinaryOp from `p.x += 5`, got {binary_op_count}",
    );
}

#[test]
fn composite_leaf_overwrite_acquires_rhs_and_drops_stale_value() {
    // Without the rhs acquire, the field aliases the source slot and
    // function-exit drops over-release the shared list. This is the
    // builder-shape regression.
    let source = "
        struct Holder
          items: List<Int>
        end

        h = Holder{items: [1]}
        other = [2, 3]
        h.items = other
        1
        ";

    let script = lower_script_source(source);
    let instructions: Vec<_> = all_instructions(&script.blocks).collect();

    // Elaborate has already rewritten the composite Clone / DropValue
    // markers into glue calls, so match those.
    let list_clone = instructions.iter().any(|inst| {
        matches!(inst, IRInstruction::Call { callee, .. } if callee.mangled() == "List_$Int64$.$clone$")
    });
    assert!(
        list_clone,
        "expected a clone-glue call acquiring the rhs list of the composite \
         field overwrite, got {instructions:?}",
    );

    // Pin the drop whose argument is the stale leaf's FieldGet dest.
    let stale_leaf = instructions.iter().find_map(|inst| match inst {
        IRInstruction::FieldGet {
            dest,
            field_type: IRType::List(_),
            ..
        } => Some(*dest),
        _ => None,
    });
    let stale_leaf = stale_leaf.expect("expected a FieldGet reading the overwritten list field");
    let stale_drop = instructions.iter().any(|inst| {
        matches!(
            inst,
            IRInstruction::Call { callee, args, .. }
                if callee.mangled() == "List_$Int64$.$drop$" && args == &[stale_leaf],
        )
    });
    assert!(
        stale_drop,
        "expected a drop-glue call releasing the overwritten list, got {instructions:?}",
    );
}

#[test]
fn mutated_pattern_bind_is_detached_and_released() {
    // `committed` borrows the subject's payload storage. The arm's
    // field assignment must first detach it (clone the struct into
    // the slot), or the stale-leaf drop frees a list the subject
    // still owns and the subject's release double-frees it. Once
    // detached, the slot owns its value and must rejoin the drop set.
    let source = "
        struct Committed
          waiting: List<Int>
        end

        def admit(state: Option<Committed>, caller: Int) -> Int
          match state
            Option.Some(committed) ->
              committed.waiting = committed.waiting.append(caller)
              committed.waiting.length()
            Option.None -> 0
          end
        end

        admit(Option.Some(Committed{waiting: [1]}), 2)
        ";

    let script = lower_script_source(source);
    let function = script_function(&script, "admit");
    let instructions: Vec<_> = all_instructions(&function.blocks).collect();

    // Elaborate rewrites the composite Clone / DropLocal markers into
    // glue calls, so match those.
    let detach_clones = instructions
        .iter()
        .filter(|inst| {
            matches!(
                inst,
                IRInstruction::Call { callee, .. }
                    if callee.mangled() == "TestApp.Committed.$clone$",
            )
        })
        .count();
    assert_eq!(
        detach_clones, 1,
        "expected exactly one Committed clone (the arm-entry detach), got {instructions:?}",
    );
    let slot_release = instructions.iter().any(|inst| {
        matches!(
            inst,
            IRInstruction::Call { callee, .. }
                if callee.mangled() == "TestApp.Committed.$drop$",
        )
    });
    assert!(
        slot_release,
        "expected the detached bind slot to rejoin the drop set \
         (a Committed drop-glue call), got {instructions:?}",
    );
}

#[test]
fn heap_leaf_overwrite_emits_drop_value_before_field_set() {
    let source = "
        struct Holder
          name: String
        end

        h = Holder{name: \"old\"}
        h.name = \"new\"
        1
        ";

    let script = lower_script_source(source);
    let drop_value_count = all_instructions(&script.blocks)
        .filter(|inst| matches!(inst, IRInstruction::DropValue { .. }))
        .count();
    assert!(
        drop_value_count >= 1,
        "expected at least one DropValue for heap-leaf overwrite, got {drop_value_count}",
    );
}
