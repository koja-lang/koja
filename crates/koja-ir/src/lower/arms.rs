//! Shared arm-lowering helpers used by `if` / `cond` / `unless` /
//! ternary / `match`. Each construct synthesizes a merge block with
//! one [`crate::function::BlockParam`] per join and routes its
//! reaching arms here so coercion + the fall-through `Branch`
//! terminator land in one place.
//!
//! Pulled out of [`super::control_flow`] so [`super::match_expr`]
//! can reuse the same exit pattern without re-importing private
//! helpers.

use koja_ast::ast::{Expr, Statement};
use koja_ast::identifier::ResolvedType;

use crate::function::{BranchTarget, IRBlockId, IRInstruction, IRTerminator};
use crate::types::{ConstValue, IRBinOp, IRType, ValueId};

use super::body::lower_body;
use super::ctx::{FlowResult, FnLowerCtx, SlotStateSnapshot};
use super::expr::lower_expr;
use super::ownership::{drop_discarded_temp, materialize_owned};
use super::package::resolved_type_to_ir_type;

/// One lowered arm's join inputs, the open tail block and the
/// post-body slot state. The tail is `None` when the arm closed its
/// flow with a `return`, a `break`, or a `Never` statement. A closed
/// arm never reaches the join, and its exit drops already released
/// its slots.
pub(super) type ArmJoinState = (Option<IRBlockId>, SlotStateSnapshot);

/// Merge per-arm post-states into the construct's post-join slot
/// state, releasing arm-scoped heap bindings on the way out.
///
/// Only a path that reaches the join takes part in the merge. That
/// is each arm with an open tail, plus `bypass`, the slot state of
/// an edge that skips every arm (an `if` with no `else`). A closed
/// arm does not take part, so a slot that every open arm wrote stays
/// live after the join. The definite-assignment pass in the
/// typecheck joins arms by the same rule.
///
/// A slot declared in only some arms does not survive
/// [`FnLowerCtx::merge_slot_states`], so function-exit drops never
/// free it. Exactly one arm executes, so its bindings leave scope at
/// the join and are released in that arm's tail block. The tail's
/// branch arg is already an owned value ([`finalize_arm_value`]) and
/// appended instructions land before the terminator, so the drop is
/// safe on the merge edge.
///
/// Returns true when a path reaches the join.
pub(super) fn join_arm_states(
    ctx: &mut FnLowerCtx<'_>,
    arms: Vec<ArmJoinState>,
    bypass: Option<SlotStateSnapshot>,
) -> bool {
    let mut states: Vec<SlotStateSnapshot> = arms
        .iter()
        .filter(|(tail, _)| tail.is_some())
        .map(|(_, state)| state.clone())
        .collect();
    states.extend(bypass);
    let reached = !states.is_empty();
    // No path reaches the join, so the code after it is unreachable.
    // Merge the closed arms to keep one defined state for it.
    if !reached {
        states = arms.iter().map(|(_, state)| state.clone()).collect();
    }
    ctx.merge_slot_states(states);
    let merged = ctx.snapshot_slot_states();
    for (tail, state) in arms {
        let Some(tail) = tail else { continue };
        let mut orphaned: Vec<_> = state
            .into_iter()
            .filter(|(local, ty)| {
                !merged.contains_key(local)
                    && ty.is_heap_managed()
                    // Pattern-bind slots borrow the subject's payload
                    // storage, which the subject's release covers.
                    && !ctx.slot_is_borrowed(*local)
            })
            .collect();
        // LIFO drop order, matching function-exit drops.
        orphaned.reverse();
        for (local, ty) in orphaned {
            ctx.cfg.append(tail, IRInstruction::DropLocal { local, ty });
        }
    }
    reached
}

/// Lower a statement-body arm into `arm_block`, then unconditionally
/// jump to `merge_block` when flow stays open. Closed flow (early
/// `return`) leaves the existing terminator in place, and the merge
/// block tolerates one fewer incoming edge.
///
/// Returns the arm's open tail block (where the merge branch landed)
/// so callers can append end-of-arm cleanup (e.g. `match` releasing
/// its consumed subject temp) after the tail value has been
/// acquired. `None` when the arm closed flow with an early `return`.
pub(super) fn lower_arm_into(
    body: &[Statement],
    ctx: &mut FnLowerCtx<'_>,
    arm_block: IRBlockId,
    merge_block: IRBlockId,
    result_ty: &IRType,
) -> Result<Option<IRBlockId>, ()> {
    match lower_body(body, ctx, arm_block)? {
        FlowResult::Open { block, value } => {
            let arg = match value {
                Some(id) => finalize_arm_value(ctx, block, id, result_ty),
                None => emit_unit(ctx, block),
            };
            ctx.cfg.set_terminator(
                block,
                IRTerminator::Branch(BranchTarget::with_args(merge_block, vec![arg])),
            );
            Ok(Some(block))
        }
        FlowResult::Closed => Ok(None),
    }
}

/// Lower an expression-shaped arm (ternary today, though this could
/// grow more callers later) into `arm_block`, then unconditionally
/// jump to `merge_block`. Mirrors [`lower_arm_into`] minus the
/// `lower_body` / `FlowResult` machinery, since an `Expr` arm cannot
/// syntactically `return`.
pub(super) fn lower_expr_arm_into(
    expr: &Expr,
    ctx: &mut FnLowerCtx<'_>,
    arm_block: IRBlockId,
    merge_block: IRBlockId,
    result_ty: &IRType,
) -> Result<(), ()> {
    let (value, after) = lower_expr(expr, ctx, arm_block)?;
    let arg = finalize_arm_value(ctx, after, value, result_ty);
    ctx.cfg.set_terminator(
        after,
        IRTerminator::Branch(BranchTarget::with_args(merge_block, vec![arg])),
    );
    Ok(())
}

/// Conform an arm tail value to the merge block's `BlockParam` type
/// and hand the merge an owned value it can release.
///
/// - When `result_ty == Unit` and the arm produced something else, the
///   tail value is discarded (a no-else `if`'s then-arm tails on a
///   non-Unit value the surrounding expression types as `Unit`), so
///   free it if it owns a heap temp and substitute a fresh
///   `Const::Unit` to keep the merge edge type-consistent.
/// - Otherwise (the arm produced a value of `result_ty`), *acquire*
///   it so the merge `BlockParam` (which the construct's lowering
///   marks `owned` for heap-managed results) owns an independent
///   reference. An owned tail moves, and a borrowed one clones.
///
/// Other mismatches indicate a typecheck/lowering disagreement and
/// surface at seal.
pub(super) fn finalize_arm_value(
    ctx: &mut FnLowerCtx<'_>,
    block: IRBlockId,
    value: ValueId,
    result_ty: &IRType,
) -> ValueId {
    if matches!(result_ty, IRType::Unit) && !matches!(ctx.type_of(value), IRType::Unit) {
        drop_discarded_temp(ctx, block, value);
        return emit_unit(ctx, block);
    }
    let ty = ctx.type_of(value);
    materialize_owned(ctx, block, value, &ty)
}

/// Map the typecheck-stamped result type on a control-flow
/// expression to its IR equivalent. Centralized so per-arm helpers
/// do not redo the registry walk.
pub(super) fn lower_result_ty(resolution: &ResolvedType, ctx: &mut FnLowerCtx<'_>) -> IRType {
    resolved_type_to_ir_type(resolution, ctx.registry, ctx.output)
}

/// Emit the comparison `lhs op rhs` over two `Int8` values in `block`
/// and return the `Bool` result.
fn emit_int8_compare(
    lhs: ValueId,
    rhs: ValueId,
    op: IRBinOp,
    ctx: &mut FnLowerCtx<'_>,
    block: IRBlockId,
) -> ValueId {
    let dest = ctx.fresh_value(IRType::Bool);
    ctx.cfg.append(
        block,
        IRInstruction::BinaryOp {
            dest,
            lhs,
            op,
            operand_ty: IRType::Int8,
            rhs,
        },
    );
    dest
}

/// Emit `lhs == rhs` over two `Int8` values in `block` and return
/// the `Bool` result.
pub(super) fn emit_int8_eq(
    lhs: ValueId,
    rhs: ValueId,
    ctx: &mut FnLowerCtx<'_>,
    block: IRBlockId,
) -> ValueId {
    emit_int8_compare(lhs, rhs, IRBinOp::Eq, ctx, block)
}

/// Emit the comparison `tag op const(index)` in `block` and return
/// the `Bool` result.
fn emit_tag_compare(
    tag: ValueId,
    index: u8,
    op: IRBinOp,
    ctx: &mut FnLowerCtx<'_>,
    block: IRBlockId,
) -> ValueId {
    let const_dest = ctx.fresh_value(IRType::Int8);
    ctx.cfg.append(
        block,
        IRInstruction::Const {
            dest: const_dest,
            value: ConstValue::Int8(index as i8),
        },
    );
    emit_int8_compare(tag, const_dest, op, ctx, block)
}

/// Emit `tag == const(expected)` in `block` and return the `Bool`
/// result. `tag` is an already extracted enum or union tag byte.
pub(super) fn emit_tag_eq(
    tag: ValueId,
    expected: u8,
    ctx: &mut FnLowerCtx<'_>,
    block: IRBlockId,
) -> ValueId {
    emit_tag_compare(tag, expected, IRBinOp::Eq, ctx, block)
}

/// Emit `tag != const(excluded)` in `block` and return the `Bool`
/// result. `tag` is an already extracted enum or union tag byte.
pub(super) fn emit_tag_ne(
    tag: ValueId,
    excluded: u8,
    ctx: &mut FnLowerCtx<'_>,
    block: IRBlockId,
) -> ValueId {
    emit_tag_compare(tag, excluded, IRBinOp::NotEq, ctx, block)
}

/// Emit a fresh `Const::Unit` in `block` and return its `ValueId`.
pub(super) fn emit_unit(ctx: &mut FnLowerCtx<'_>, block: IRBlockId) -> ValueId {
    let dest = ctx.fresh_value(IRType::Unit);
    ctx.cfg.append(
        block,
        IRInstruction::Const {
            dest,
            value: ConstValue::Unit,
        },
    );
    dest
}
