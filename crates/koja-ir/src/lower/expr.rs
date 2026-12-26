//! Expression-level lowering. Dispatch on [`ExprKind`], lower each
//! supported variant into a `(ValueId, IRBlockId)` (the produced
//! value plus the block it sits in), and surface a feature-gap
//! diagnostic for any unsupported variant.
//!
//! [`lower_expr_flow`] is the entry for a caller that must know if a
//! path reaches that block. It lowers `cond`, `if`, `loop`, `match`,
//! and `receive`, and [`lower_expr`] drops the answer.
//!
//! Call-site lowering (`f(args)` / `recv.m(args)`) lives in
//! [`super::calls`]. Only the dispatcher entries live here, which fan
//! out to it.

use koja_ast::ast::{BinOp, Diagnostic, Expr, ExprKind, Literal, StringPart, UnaryOp, path_text};
use koja_ast::coercion::Coercion;
use koja_ast::identifier::{GlobalRegistryId, LocalId, Resolution, ResolvedType};
use koja_ast::labels::expr_kind_label;
use koja_typecheck::{GlobalKind, LiteralCoercion, NumericLiteralWidth};

use crate::function::{IRBlockId, IRInstruction, IRSymbol};
use crate::local::IRLocalId;
use crate::mangling::source_function_symbol;
use crate::types::{ConcatKind, ConstValue, IRType, ValueId};

use super::arms::lower_result_ty;
use super::binary_literal::lower_binary_literal;
use super::calls::{lower_call, lower_method_call};
use super::closures::{lower_block_closure, lower_short_closure, synthesize_fn_as_closure_wrapper};
use super::collection_literal::{lower_list_literal, lower_map_literal};
use super::constants::{ConstantRead, constant_read_shape};
use super::control_flow::{
    CondLowering, IfLowering, TernaryLowering, lower_cond, lower_if, lower_short_circuit,
    lower_ternary,
};
use super::ctx::{ExprFlow, FnLowerCtx};
use super::enums::lower_enum_construction;
use super::loops::{lower_loop, lower_while};
use super::match_expr::{MatchLowering, lower_match};
use super::ops::{
    bin_op_result_type, int_const_at_width, lower_bin_op, lower_literal, lower_unary_op,
    parse_int_literal, unary_op_result_type,
};
use super::ownership::drop_discarded_temp;
use super::package::resolved_type_to_ir_type;
use super::process::{lower_receive, lower_spawn};
use super::structs::{lower_field_access, lower_struct_construction};
use super::tuples::lower_tuple_literal;
use super::unions::{emit_union_widen, emit_union_wrap};

pub(super) fn lower_expr(
    expr: &Expr,
    ctx: &mut FnLowerCtx<'_>,
    block: IRBlockId,
) -> Result<(ValueId, IRBlockId), ()> {
    let flow = lower_expr_flow(expr, ctx, block)?;
    Ok((flow.value, flow.block))
}

/// Lower `expr` and report if a path reaches the block after it. A
/// `cond`, `if`, `match`, or `receive` whose arms all leave early and
/// a `loop` with no lowered `break` leave that block with no edge
/// into it.
pub(super) fn lower_expr_flow(
    expr: &Expr,
    ctx: &mut FnLowerCtx<'_>,
    block: IRBlockId,
) -> Result<ExprFlow, ()> {
    let flow = match &expr.kind {
        ExprKind::Cond { arms, else_body } => {
            let result_ty = lower_result_ty(&expr.resolution, ctx);
            lower_cond(
                CondLowering {
                    arms,
                    else_body: else_body.as_deref(),
                    result_ty,
                },
                ctx,
                block,
            )?
        }
        ExprKind::Group { expr: inner } => lower_expr_flow(inner, ctx, block)?,
        ExprKind::If {
            condition,
            then_body,
            else_body,
        } => {
            let result_ty = lower_result_ty(&expr.resolution, ctx);
            lower_if(
                IfLowering {
                    condition,
                    else_body: else_body.as_deref(),
                    result_ty,
                    then_body,
                },
                ctx,
                block,
            )?
        }
        ExprKind::Loop { body } => lower_loop(body, ctx, block)?,
        ExprKind::Match { subject, arms } => {
            let result_ty = lower_result_ty(&expr.resolution, ctx);
            lower_match(
                MatchLowering {
                    subject,
                    arms,
                    result_ty,
                },
                ctx,
                block,
            )?
        }
        ExprKind::Receive {
            arms,
            after_timeout,
            after_body,
        } => lower_receive(
            arms,
            after_timeout.as_deref(),
            after_body,
            &expr.resolution,
            expr.span,
            ctx,
            block,
        )?,
        _ => {
            let (value, block) = lower_expr_inner(expr, ctx, block)?;
            ExprFlow {
                block,
                reached: true,
                value,
            }
        }
    };
    // No value arrives at a block that no path reaches, so there is
    // nothing to coerce.
    if !flow.reached {
        return Ok(flow);
    }
    let (value, block) = apply_value_coercion(expr, flow.value, ctx, flow.block);
    Ok(ExprFlow {
        block,
        reached: true,
        value,
    })
}

/// Apply `expr.coercion` (if any) to a freshly lowered value. Each
/// [`Coercion`] variant pairs 1:1 with an `IRInstruction::*`
/// emission per the northstar coercion contract:
/// [`Coercion::NumericWiden`] maps to [`IRInstruction::NumericWiden`]
/// and [`Coercion::UnionWiden`] maps to [`IRInstruction::UnionWrap`].
/// A [`Coercion::UnionWiden`] whose target equals the type of the
/// value emits nothing.
fn apply_value_coercion(
    expr: &Expr,
    value: ValueId,
    ctx: &mut FnLowerCtx<'_>,
    block: IRBlockId,
) -> (ValueId, IRBlockId) {
    let Some(coercion) = &expr.coercion else {
        return (value, block);
    };
    match coercion {
        Coercion::NumericWiden(target) => {
            let target_ir = resolved_type_to_ir_type(target, ctx.registry, ctx.output);
            let from = ctx.type_of(value).clone();
            let dest = ctx.fresh_value(target_ir.clone());
            ctx.cfg.append(
                block,
                IRInstruction::NumericWiden {
                    dest,
                    from,
                    to: target_ir,
                    value,
                },
            );
            (dest, block)
        }
        Coercion::UnionWiden(target) => {
            let target_ir = resolved_type_to_ir_type(target, ctx.registry, ctx.output);
            let value_ir = ctx.type_of(value);
            // A type argument can make the target equal to the type
            // of the value, as in `Int` into `Int | T` at `T = Int`.
            // The value is then already in the target shape.
            if value_ir == target_ir {
                return (value, block);
            }
            if matches!(value_ir, IRType::Union(_)) {
                return emit_union_widen(expr, value, target_ir, ctx, block);
            }
            let dest = emit_union_wrap(value, &target_ir, ctx, block);
            (dest, block)
        }
    }
}

fn lower_expr_inner(
    expr: &Expr,
    ctx: &mut FnLowerCtx<'_>,
    block: IRBlockId,
) -> Result<(ValueId, IRBlockId), ()> {
    match &expr.kind {
        ExprKind::Binary { op, left, right } => {
            if matches!(op, BinOp::And | BinOp::Or) {
                return lower_short_circuit(*op, left, right, ctx, block);
            }
            let (lhs, block) = lower_expr(left, ctx, block)?;
            let (rhs, block) = lower_expr(right, ctx, block)?;
            if matches!(op, BinOp::Concat) {
                let kind = concat_kind_from_operand(ctx.type_of(lhs)).ok_or_else(|| {
                    ctx.output.diagnostics.push(Diagnostic::error(
                        format!(
                            "IR lower: `<>` operands must be String / Binary / Bits, got `{:?}`",
                            ctx.type_of(lhs),
                        ),
                        expr.span,
                    ));
                })?;
                let dest = ctx.fresh_value(kind.ir_type());
                ctx.cfg.append(
                    block,
                    IRInstruction::Concat {
                        consumes_lhs: false,
                        dest,
                        kind,
                        lhs,
                        rhs,
                    },
                );
                ctx.mark_owned(dest);
                // `Concat` copies both operands into the fresh result, so
                // any owned operand temp is dead now. Mirror the
                // interpolation fold in `lower_string`.
                drop_discarded_temp(ctx, block, lhs);
                drop_discarded_temp(ctx, block, rhs);
                return Ok((dest, block));
            }
            let ir_op = lower_bin_op(*op, expr.span, &mut ctx.output.diagnostics)?;
            let operand_ty = ctx.type_of(lhs);
            let result_ty = bin_op_result_type(ir_op, operand_ty.clone());
            let dest = ctx.fresh_value(result_ty);
            ctx.cfg.append(
                block,
                IRInstruction::BinaryOp {
                    dest,
                    lhs,
                    op: ir_op,
                    operand_ty,
                    rhs,
                },
            );
            // The op reads its operands and produces an independent
            // result (heap operands only occur for `==` / `!=`, which
            // yield a Bool), so owned operand temps like
            // `s.slice(r) == sep` are dead here. Without this release
            // every comparison against a fresh String leaks its temp.
            drop_discarded_temp(ctx, block, lhs);
            drop_discarded_temp(ctx, block, rhs);
            Ok((dest, block))
        }
        ExprKind::BinaryLiteral { segments } => {
            lower_binary_literal(segments, expr.span, ctx, block)
        }
        ExprKind::Call {
            callee,
            args,
            type_args,
        } => lower_call(callee, args, type_args, ctx, block),
        ExprKind::Closure { params, body } => {
            lower_block_closure(params, body, &expr.resolution, ctx, block)
        }
        ExprKind::EnumConstruction { variant, data, .. } => {
            lower_enum_construction(variant, data, &expr.resolution, ctx, block)
        }
        ExprKind::FieldAccess { receiver, field } => {
            lower_field_access(receiver, field, &expr.resolution, ctx, block)
        }
        ExprKind::Ident { resolution, name } => match resolution {
            Resolution::Local(local_id) => {
                Ok(lower_local_read(*local_id, &expr.resolution, ctx, block))
            }
            Resolution::Global(global_id) => Ok(lower_global_ident(
                *global_id,
                name,
                &expr.resolution,
                ctx,
                block,
            )),
            other => panic!(
                "IR lower: bare `Ident` `{name}` reaches lower with non-Local/Global \
                 resolution {other:?}, typecheck seal must have rejected this",
            ),
        },
        ExprKind::ShortClosure { params, body } => {
            lower_short_closure(params, body, &expr.resolution, ctx, block)
        }
        ExprKind::Self_ { local_id } => {
            let local_id = local_id.unwrap_or_else(|| {
                panic!(
                    "IR lower: `self` reaches lower without a stamped LocalId \
                     (typecheck resolve invariant violation)",
                );
            });
            Ok(lower_local_read(local_id, &expr.resolution, ctx, block))
        }
        ExprKind::Literal { value } => {
            let target = literal_width(expr);
            let const_value = lower_literal(value, expr.span, target, &mut ctx.output.diagnostics)?;
            let ty = const_value.ir_type();
            let dest = ctx.fresh_value(ty);
            ctx.cfg.append(
                block,
                IRInstruction::Const {
                    dest,
                    value: const_value,
                },
            );
            Ok((dest, block))
        }
        ExprKind::NamedFunctionReference {
            path,
            arity,
            target,
        } => {
            let Resolution::Global(function_id) = target else {
                panic!(
                    "IR lower: named function reference `&{}/{arity}` has no exact target",
                    path_text(path)
                )
            };
            Ok(lower_fn_as_value(
                *function_id,
                &path_text(path),
                &expr.resolution,
                ctx,
                block,
            ))
        }
        ExprKind::MethodCall {
            receiver,
            method,
            args,
            target,
            type_args,
        } => lower_method_call(receiver, method, args, type_args, *target, ctx, block),
        ExprKind::String { parts, .. } => lower_string(parts, ctx, block),
        ExprKind::Tuple { elements } => lower_tuple_literal(elements, ctx, block),
        ExprKind::StructConstruction { fields, .. } => {
            lower_struct_construction(fields, &expr.resolution, ctx, block)
        }
        ExprKind::Ternary {
            condition,
            then_expr,
            else_expr,
        } => {
            let result_ty = lower_result_ty(&expr.resolution, ctx);
            lower_ternary(
                TernaryLowering {
                    condition,
                    then_expr,
                    else_expr,
                    result_ty,
                },
                ctx,
                block,
            )
        }
        ExprKind::Unary { op, operand } => {
            // `-N` against a narrow target folds to a single typed
            // `Const` at the recorded width. The typecheck pass
            // stamps a coercion on the *outer* `Unary`'s span when
            // the negated literal flows into a sized slot. Without
            // a coercion record (or against a non-literal operand)
            // lowering falls through to the regular UnaryOp emission.
            //
            // An unstamped `-9223372036854775808` folds too. It is
            // the one `Int` whose magnitude does not fit on its own,
            // so lowering the operand first would reject it. Every
            // other unstamped `-N` keeps the runtime `Neg`.
            if matches!(op, UnaryOp::Neg)
                && let Some(folded) = literal_width(expr)
                    .and_then(|target| fold_negated_literal_const(operand, target))
                    .or_else(|| fold_int_min_literal(operand))
            {
                let ty = folded.ir_type();
                let dest = ctx.fresh_value(ty);
                ctx.cfg.append(
                    block,
                    IRInstruction::Const {
                        dest,
                        value: folded,
                    },
                );
                return Ok((dest, block));
            }
            let (operand, block) = lower_expr(operand, ctx, block)?;
            let ir_op = lower_unary_op(*op);
            let operand_ty = ctx.type_of(operand);
            let result_ty = unary_op_result_type(ir_op, operand_ty.clone());
            let dest = ctx.fresh_value(result_ty);
            ctx.cfg.append(
                block,
                IRInstruction::UnaryOp {
                    dest,
                    op: ir_op,
                    operand,
                    operand_ty,
                },
            );
            Ok((dest, block))
        }
        ExprKind::While { condition, body } => lower_while(condition, body, ctx, block),
        ExprKind::List { elements } => {
            lower_list_literal(elements, &expr.resolution, expr.span, ctx, block)
        }
        ExprKind::Map { entries } => {
            lower_map_literal(entries, &expr.resolution, expr.span, ctx, block)
        }
        ExprKind::Spawn { expr: inner } => {
            lower_spawn(inner, expr.span, &expr.resolution, ctx, block)
        }
        ExprKind::Cond { .. }
        | ExprKind::Group { .. }
        | ExprKind::If { .. }
        | ExprKind::Loop { .. }
        | ExprKind::Match { .. }
        | ExprKind::Receive { .. } => panic!(
            "IR lower: `lower_expr_flow` lowers this expression kind ({}), so it must not \
             reach `lower_expr_inner`",
            expr_kind_label(&expr.kind),
        ),
        other => {
            ctx.output.diagnostics.push(Diagnostic::error(
                format!(
                    "IR does not yet lower this expression kind ({})",
                    expr_kind_label(other),
                ),
                expr.span,
            ));
            Err(())
        }
    }
}

/// Materialize a local-slot read. Used for both bare-`Ident` and
/// `self` references, since both flow through the same per-function slot
/// table. Closure-body ctxs intercept captured-outer-local ids and
/// emit a [`IRInstruction::LoadCapture`] indexed into the enclosing
/// closure's env layout.
fn lower_local_read(
    local_id: LocalId,
    resolution: &ResolvedType,
    ctx: &mut FnLowerCtx<'_>,
    block: IRBlockId,
) -> (ValueId, IRBlockId) {
    let ty = resolved_type_to_ir_type(resolution, ctx.registry, ctx.output);
    if let Some(capture_index) = ctx.closures().capture_index(local_id) {
        let dest = ctx.fresh_value(ty.clone());
        ctx.cfg.append(
            block,
            IRInstruction::LoadCapture {
                capture_index,
                dest,
                ty,
            },
        );
        return (dest, block);
    }
    let ir_local = IRLocalId::from_local_id(local_id);
    let dest = ctx.fresh_value(ty.clone());
    ctx.cfg.append(
        block,
        IRInstruction::LocalRead {
            dest,
            local: ir_local,
            ty,
        },
    );
    (dest, block)
}

/// Dispatch a bare ident with [`Resolution::Global`] on the
/// resolved entry's kind. Constants flow through
/// [`lower_constant_ident`], and non-generic functions used as values
/// flow through [`lower_fn_as_value`] (synthesizing a captureless
/// closure wrapper and emitting [`IRInstruction::MakeClosure`]).
fn lower_global_ident(
    global_id: GlobalRegistryId,
    name: &str,
    expr_resolution: &ResolvedType,
    ctx: &mut FnLowerCtx<'_>,
    block: IRBlockId,
) -> (ValueId, IRBlockId) {
    let entry = ctx.registry.get(global_id).unwrap_or_else(|| {
        panic!("IR lower: global id {global_id} missing from registry (seal violation)",)
    });
    match &entry.kind {
        GlobalKind::Constant(_) => lower_constant_ident(global_id, name, ctx, block),
        GlobalKind::Function(_) => lower_fn_as_value(global_id, name, expr_resolution, ctx, block),
        other => panic!(
            "IR lower: bare `Ident` `{name}` (id {global_id}) registers as {}, \
             typecheck seal violation",
            other.label(),
        ),
    }
}

/// Lower a bare ident that resolves to a package-level constant.
/// Primitives inline as [`IRInstruction::Const`], and everything
/// else emits a [`IRInstruction::LoadConst`] against the pool entry
/// minted in [`super::package::lower_package`], whether that entry
/// is a static value or a `Built` one. A read never synthesizes an
/// init of its own.
fn lower_constant_ident(
    constant_id: GlobalRegistryId,
    name: &str,
    ctx: &mut FnLowerCtx<'_>,
    block: IRBlockId,
) -> (ValueId, IRBlockId) {
    let registry = ctx.registry;
    let shape = constant_read_shape(constant_id, registry, ctx.output).unwrap_or_else(|| {
        panic!(
            "IR lower: constant `{name}` (id {constant_id}) reaches lower \
                 without a stamped definition, typecheck seal must have rejected this",
        );
    });
    let entry = registry.get(constant_id).unwrap_or_else(|| {
        panic!("IR lower: constant id {constant_id} missing from registry (seal violation)",)
    });
    let GlobalKind::Constant(Some(def)) = &entry.kind else {
        panic!(
            "IR lower: constant id {constant_id} ({name}) registers as {} (seal violation)",
            entry.kind.label(),
        );
    };
    match shape {
        ConstantRead::Inline(value) => {
            let dest = ctx.fresh_value(value.ir_type());
            ctx.cfg.append(block, IRInstruction::Const { dest, value });
            (dest, block)
        }
        ConstantRead::Pooled => {
            let ty = resolved_type_to_ir_type(&def.ty, registry, ctx.output);
            let const_id = IRSymbol::from_identifier(&entry.identifier);
            let dest = ctx.fresh_value(ty.clone());
            ctx.cfg
                .append(block, IRInstruction::LoadConst { const_id, dest, ty });
            (dest, block)
        }
    }
}

/// Lower a bare ident that resolves to a named function used as a
/// value (the resolver lifts every non-generic function ident to
/// [`koja_ast::identifier::AnonymousKind::Function`]). Synthesizes
/// a captureless wrapper closure and emits
/// [`IRInstruction::MakeClosure`] with no captures.
fn lower_fn_as_value(
    function_id: GlobalRegistryId,
    name: &str,
    expr_resolution: &ResolvedType,
    ctx: &mut FnLowerCtx<'_>,
    block: IRBlockId,
) -> (ValueId, IRBlockId) {
    let registry = ctx.registry;
    let entry = registry.get(function_id).unwrap_or_else(|| {
        panic!("IR lower: fn-as-value id {function_id} missing from registry (seal violation)",)
    });
    let definition = entry.expect_function_definition();
    let sig = entry.expect_function_signature();
    if !entry.type_params.is_empty() {
        panic!(
            "IR lower: fn-as-value `{name}` (id {function_id}) is generic, typecheck \
             must have diagnosed this before lowering",
        );
    }
    let target_symbol = source_function_symbol(&entry.identifier, definition.arity);
    let wrapper_symbol =
        synthesize_fn_as_closure_wrapper(&target_symbol, sig, registry, ctx.output);
    let ty = resolved_type_to_ir_type(expr_resolution, registry, ctx.output);
    let dest = ctx.fresh_value(ty.clone());
    ctx.cfg.append(
        block,
        IRInstruction::MakeClosure {
            body: wrapper_symbol,
            captures: Vec::new(),
            dest,
            ty,
        },
    );
    (dest, block)
}

/// Pull the typecheck-stamped numeric width off `expr`'s
/// `literal_coercion` slot, when present. Reserved for the leaf
/// sites that emit a typed `Const` opcode (literal, negated-literal
/// fold, pattern-equality). Every other position ignores the
/// annotation.
fn literal_width(expr: &Expr) -> Option<NumericLiteralWidth> {
    expr.literal_coercion
        .as_ref()
        .and_then(LiteralCoercion::numeric_width)
}

/// Fold a literal-arg to `UnaryOp::Neg` directly into a typed
/// `ConstValue` at the recorded coercion width. Returns `None` for
/// shapes the typecheck pass would never have stamped a coercion
/// on (non-literal operand, group-wrapped non-literal, etc.),
/// letting the caller fall back to the regular runtime negate.
/// Hex / binary literals reach this helper through `parse_int_literal`
/// for the unsigned escape hatch (`-1: UInt8` is rejected at
/// typecheck so it never reaches here, but `0xFF: Int8` does).
fn fold_negated_literal_const(operand: &Expr, target: NumericLiteralWidth) -> Option<ConstValue> {
    match &operand.kind {
        ExprKind::Group { expr } => fold_negated_literal_const(expr, target),
        ExprKind::Literal {
            value: Literal::Int(text),
        } => parse_int_literal(text)
            .ok()
            .and_then(i128::checked_neg)
            .map(|neg| int_const_at_width(neg, Some(target))),
        ExprKind::Literal {
            value: Literal::Float(text),
        } => text.parse::<f64>().ok().map(|f| match target {
            NumericLiteralWidth::Float32 => ConstValue::Float32(-f as f32),
            _ => ConstValue::Float64(-f),
        }),
        _ => None,
    }
}

/// Fold an unstamped `-N` into `Int64::MIN` when `N` is exactly one
/// past `Int64::MAX`. Returns `None` for every other operand. A
/// smaller magnitude keeps the runtime `Neg`, and a larger one falls
/// through so the regular path reports the range error.
fn fold_int_min_literal(operand: &Expr) -> Option<ConstValue> {
    match &operand.kind {
        ExprKind::Group { expr } => fold_int_min_literal(expr),
        ExprKind::Literal {
            value: Literal::Int(text),
        } => parse_int_literal(text)
            .ok()
            .filter(|magnitude| *magnitude == -i128::from(i64::MIN))
            .map(|_| ConstValue::Int64(i64::MIN)),
        _ => None,
    }
}

/// Pick the [`ConcatKind`] that matches a `<>` operand's IR type.
/// Typecheck guarantees both operands share a heap-payload type
/// (`String`, `Binary`, `Bits`), so the lowerer just transcribes that
/// into an [`IRInstruction::Concat`]'s `kind`. Any other type
/// surfaces `None` so the call site can emit a clear lower-layer
/// diagnostic (defense-in-depth, since the only path that reaches
/// here is a typecheck-passed `BinOp::Concat`).
fn concat_kind_from_operand(ty: IRType) -> Option<ConcatKind> {
    match ty {
        IRType::String => Some(ConcatKind::String),
        IRType::Binary => Some(ConcatKind::Binary),
        IRType::Bits => Some(ConcatKind::Bits),
        _ => None,
    }
}

/// Lower a (possibly interpolated) string literal into a single
/// `String`-typed value.
///
/// Each part lowers to its own `String` value
/// ([`emit_string_const`] for literals, recursive [`lower_expr`] for
/// interpolations, where the typecheck synthesizer wraps every
/// interpolated expression in `.format()` so it is already
/// `String`-typed by the time the lowerer sees it). N parts then fold into
/// N-1 chained binary [`IRInstruction::Concat`] instructions, and
/// empty parts produces a single empty-string const.
///
/// Single-part strings take a fast path. A lone literal emits one
/// `Const`, and a lone interpolation emits no `Concat` at all.
fn lower_string(
    parts: &[StringPart],
    ctx: &mut FnLowerCtx<'_>,
    block: IRBlockId,
) -> Result<(ValueId, IRBlockId), ()> {
    if parts.is_empty() {
        return Ok((emit_string_const(String::new(), ctx, block), block));
    }
    let mut iter = parts.iter();
    let first = iter.next().expect("non-empty parts");
    let (mut acc, mut block) = lower_string_part(first, ctx, block)?;
    for part in iter {
        let (next_value, next_block) = lower_string_part(part, ctx, block)?;
        block = next_block;
        let dest = ctx.fresh_value(IRType::String);
        ctx.cfg.append(
            block,
            IRInstruction::Concat {
                consumes_lhs: false,
                dest,
                kind: ConcatKind::String,
                lhs: acc,
                rhs: next_value,
            },
        );
        ctx.mark_owned(dest);
        // `Concat` copies both operands, so the running accumulator and
        // any owned operand (e.g. a `Debug.format` result for `{x}`)
        // are dead after this step. Free them so interpolation
        // intermediates do not leak.
        drop_discarded_temp(ctx, block, acc);
        drop_discarded_temp(ctx, block, next_value);
        acc = dest;
    }
    Ok((acc, block))
}

fn lower_string_part(
    part: &StringPart,
    ctx: &mut FnLowerCtx<'_>,
    block: IRBlockId,
) -> Result<(ValueId, IRBlockId), ()> {
    match part {
        StringPart::Literal { value, .. } => {
            Ok((emit_string_const(value.clone(), ctx, block), block))
        }
        StringPart::Interpolation { expr, .. } => lower_expr(expr, ctx, block),
    }
}

pub(super) fn emit_string_const(
    value: String,
    ctx: &mut FnLowerCtx<'_>,
    block: IRBlockId,
) -> ValueId {
    let dest = ctx.fresh_value(IRType::String);
    ctx.cfg.append(
        block,
        IRInstruction::Const {
            dest,
            value: ConstValue::String(value),
        },
    );
    dest
}
