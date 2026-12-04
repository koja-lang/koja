//! Emit-time bodies for [`FunctionKind::ImmortalGlue`] shells with
//! empty `blocks`. `__koja_const_init` calls the glue of each built
//! constant before a process can read the value, so no reader writes
//! a count that another worker shares.
//!
//! An aggregate carries an IR body from `elaborate`. This module
//! covers the types that own a block themselves:
//!
//! - **heap leaf** (`String` / `Binary` / `Bits`): stamp the block.
//! - **closure** (`Function`): stamp the env block. The captures
//!   inside the env keep their counts (see `design/GAPS.md`).
//! - **box** (`Indirect(T)`): stamp the box, then the contents
//!   through `T`.
//! - **collection** (`List` / `Map` / `Set`): the element walk in
//!   [`super::collection_glue`].
//!
//! `koja_rc_immortal` skips null and a block that is already
//! immortal, so a static block inside a built constant is never
//! written.

use inkwell::values::FunctionValue;
use koja_ir::{FunctionKind, IRFunction, IRType};

use crate::ctx::EmitContext;
use crate::error::{IceExt, LlvmError};
use crate::intrinsics::element::{ElementOp, apply_in_slot};
use crate::intrinsics::util::{nth_param, nth_pointer};
use crate::runtime::declare_rc_immortal_extern;

use super::closures::load_closure_env_ptr;
use super::collection_glue::emit_collection_glue_body;
use super::heap_layout::block_base;

/// Entry point from [`crate::function::define_function`] for an
/// empty-block [`FunctionKind::ImmortalGlue`] shell. Dispatches on the
/// operand type carried by `params[0]`.
pub(crate) fn emit_immortal_glue_body<'ctx>(
    ctx: &EmitContext<'ctx>,
    function: &IRFunction,
    llvm_function: FunctionValue<'ctx>,
) -> Result<(), LlvmError> {
    debug_assert!(matches!(function.kind, FunctionKind::ImmortalGlue));
    let operand = &function.params[0].ty;
    if matches!(
        operand,
        IRType::List(_) | IRType::Map { .. } | IRType::Set(_)
    ) {
        return emit_collection_glue_body(ctx, function, llvm_function);
    }
    let entry = ctx.context.append_basic_block(llvm_function, "entry");
    ctx.builder.position_at_end(entry);
    match operand {
        IRType::Binary | IRType::Bits | IRType::String => {
            let payload = nth_pointer(function, llvm_function, 0, "self");
            let base = block_base(ctx, payload, "immortal.base")?;
            ctx.call_rt_unit(declare_rc_immortal_extern, &[base.into()])?;
        }
        IRType::Function { .. } => {
            let closure = nth_param(function, llvm_function, 0, "self");
            let env = load_closure_env_ptr(ctx, closure, "immortal")?;
            ctx.call_rt_unit(declare_rc_immortal_extern, &[env.into()])?;
        }
        IRType::Indirect(inner) => immortal_box(ctx, function, llvm_function, inner)?,
        other => panic!(
            "immortal glue `{}`: unexpected operand {other:?}. An aggregate carries an IR \
             body, and a scalar owns no block",
            function.symbol,
        ),
    }
    ctx.builder.build_return(None).or_ice().map(|_| ())
}

/// Stamp the box behind the payload pointer `self`, then the contents
/// through `inner`. A null pointer is a slot that was never written.
/// Leaves the builder in the block that returns.
fn immortal_box<'ctx>(
    ctx: &EmitContext<'ctx>,
    function: &IRFunction,
    llvm_function: FunctionValue<'ctx>,
    inner: &IRType,
) -> Result<(), LlvmError> {
    let payload = nth_pointer(function, llvm_function, 0, "self");
    let stamp = ctx.context.append_basic_block(llvm_function, "stamp");
    let done = ctx.context.append_basic_block(llvm_function, "done");
    let is_null = ctx.builder.build_is_null(payload, "is_null").or_ice()?;
    ctx.builder
        .build_conditional_branch(is_null, done, stamp)
        .or_ice()?;

    ctx.builder.position_at_end(stamp);
    let base = block_base(ctx, payload, "immortal.base")?;
    ctx.call_rt_unit(declare_rc_immortal_extern, &[base.into()])?;
    // The payload pointer doubles as a `T` slot.
    apply_in_slot(ctx, ElementOp::Immortal, inner, payload)?;
    ctx.builder.build_unconditional_branch(done).or_ice()?;

    ctx.builder.position_at_end(done);
    Ok(())
}
