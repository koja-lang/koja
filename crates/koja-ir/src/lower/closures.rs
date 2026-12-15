//! Closure-expression lowering. Three responsibilities:
//!
//! 1. **Capture analysis**: walk the closure body, collect the
//!    outer-scope [`LocalId`]s referenced (deduped, in encounter
//!    order). A local is an outer local when it has a value in the
//!    enclosing context at the point that makes the closure. Nested
//!    closures contribute their own captures up to this closure's
//!    scope.
//! 2. **Body synthesis**: mint a `<enclosing>__closure<N>` symbol
//!    and a [`FunctionKind::Closure`] [`IRFunction`] whose body
//!    lowers under a fresh ctx whose [`super::ctx::ClosureState::set_captures`]
//!    redirects outer-local idents through env-loads. A capture that
//!    the body assigns is copied into a local slot at entry, so the
//!    assignment changes the copy and not the env.
//! 3. **Fn-as-value adapter**: wrap a named function in a
//!    captureless [`FunctionKind::Closure`] so it can flow through
//!    closure-typed slots ([`synthesize_fn_as_closure_wrapper`]).
//!
//! [`IRInstruction::MakeClosure`] is then emitted in the outer block, reading each
//! capture through the outer ctx's normal local-or-capture path.
//! Captures copy into the env (value semantics, so the outer binding
//! stays live).

use std::collections::{BTreeMap, BTreeSet};

use koja_ast::ast::{ClosureParam, Expr, ExprKind, LValue, Pattern, Statement};
use koja_ast::identifier::{AnonymousKind, LocalId, Resolution, ResolvedType};
use koja_ast::visit::{self, Visitor};
use koja_typecheck::{FunctionSignature, GlobalRegistry};

use crate::function::{
    FunctionKind, IRBlockId, IRFunction, IRFunctionParam, IRInstruction, IRSymbol, IRTerminator,
};
use crate::local::IRLocalId;
use crate::mangling::{closure_copy_env_symbol, closure_drop_env_symbol, closure_eq_env_symbol};
use crate::types::{IRType, ValueId};

use super::body::{finalize_open_flow, lower_body};
use super::ctx::{FnLowerCtx, LowerOutput};
use super::drops::emit_function_exit_drops;
use super::equality::{Conjunction, lower_value_equality};
use super::ownership::{materialize_owned, promote_capture, promote_param};
use super::package::resolved_type_to_ir_type;
use super::patterns::pattern_binding_ids;

/// Lower a `fn (x: T) -> U ... end` closure expression.
pub(super) fn lower_block_closure(
    params: &[ClosureParam],
    body: &[Statement],
    closure_resolution: &ResolvedType,
    ctx: &mut FnLowerCtx<'_>,
    block: IRBlockId,
) -> Result<(ValueId, IRBlockId), ()> {
    let fn_params = expect_function_params(closure_resolution);
    let fn_ret = expect_function_return(closure_resolution);
    let captures_with_types = collect_captures(BodyShape::Block(body), ctx);

    let symbol = ctx.closures_mut().mint_symbol();
    let synthesized = synthesize_body(
        &symbol,
        ClosureSig {
            body: BodyShape::Block(body),
            closure_params: params,
            fn_params,
            fn_ret,
        },
        &captures_with_types,
        ctx.registry,
        ctx.output,
    )?;
    ctx.output.synthesized_functions.push(synthesized);
    synthesize_env_glue(
        &symbol,
        &captures_with_types,
        closure_resolution,
        ctx.registry,
        ctx.output,
    );

    emit_make_closure(symbol, &captures_with_types, closure_resolution, ctx, block)
}

/// Lower a short closure expression, `x -> body` or `(a, b) -> body`.
pub(super) fn lower_short_closure(
    params: &[ClosureParam],
    body: &Expr,
    closure_resolution: &ResolvedType,
    ctx: &mut FnLowerCtx<'_>,
    block: IRBlockId,
) -> Result<(ValueId, IRBlockId), ()> {
    let fn_params = expect_function_params(closure_resolution);
    let fn_ret = expect_function_return(closure_resolution);
    let captures_with_types = collect_captures(BodyShape::Short(body), ctx);

    let symbol = ctx.closures_mut().mint_symbol();
    let synthesized = synthesize_body(
        &symbol,
        ClosureSig {
            body: BodyShape::Short(body),
            closure_params: params,
            fn_params,
            fn_ret,
        },
        &captures_with_types,
        ctx.registry,
        ctx.output,
    )?;
    ctx.output.synthesized_functions.push(synthesized);
    synthesize_env_glue(
        &symbol,
        &captures_with_types,
        closure_resolution,
        ctx.registry,
        ctx.output,
    );

    emit_make_closure(symbol, &captures_with_types, closure_resolution, ctx, block)
}

/// Register the synthesized glue siblings (`$drop_env$` /
/// `$copy_env$` / `$eq_env$`) a capturing closure's env block needs.
/// Shared by the block- and short-closure lowerings.
fn synthesize_env_glue(
    symbol: &IRSymbol,
    captures: &[CaptureInfo],
    closure_resolution: &ResolvedType,
    registry: &GlobalRegistry,
    output: &mut LowerOutput,
) {
    if let Some(drop_env) = synthesize_drop_env(symbol, captures, registry, output) {
        output.synthesized_functions.push(drop_env);
    }
    if let Some(copy_env) = synthesize_copy_env(symbol, captures) {
        output.synthesized_functions.push(copy_env);
    }
    if let Some(eq_env) = synthesize_eq_env(symbol, captures, closure_resolution, registry, output)
    {
        output.synthesized_functions.push(eq_env);
    }
}

/// Build the `<body>.$eq_env$` capture-equality glue
/// ([`FunctionKind::EqClosureGlue`]) for a closure that captures.
/// Returns `None` for captureless closures, whose equality is settled
/// by the site id alone.
///
/// The body takes the other closure as its one param and, for each
/// capture, reads its own slot via [`IRInstruction::LoadCapture`]
/// and the other's via [`IRInstruction::LoadCaptureOf`], then
/// short-circuit-conjoins the pairwise equality through
/// [`lower_value_equality`]. Both reads are borrowed, so nothing is
/// acquired or dropped.
fn synthesize_eq_env(
    body_symbol: &IRSymbol,
    captures: &[CaptureInfo],
    closure_resolution: &ResolvedType,
    registry: &GlobalRegistry,
    output: &mut LowerOutput,
) -> Option<IRFunction> {
    let last = captures.len().checked_sub(1)?;
    let env_layout: Vec<IRType> = captures.iter().map(|c| c.ir_type.clone()).collect();
    let closure_ty = resolved_type_to_ir_type(closure_resolution, registry, output);
    let mut ctx = FnLowerCtx::new(registry, output);
    let other = ctx.fresh_value(closure_ty.clone());
    let entry = ctx.fresh_block("entry");
    let conjunction = Conjunction::new("eq_env", &mut ctx);
    let mut current = entry;
    for (index, capture) in captures.iter().enumerate() {
        let own = ctx.fresh_value(capture.ir_type.clone());
        ctx.cfg.append(
            current,
            IRInstruction::LoadCapture {
                capture_index: index as u32,
                dest: own,
                ty: capture.ir_type.clone(),
            },
        );
        let theirs = ctx.fresh_value(capture.ir_type.clone());
        ctx.cfg.append(
            current,
            IRInstruction::LoadCaptureOf {
                capture_index: index as u32,
                closure: other,
                dest: theirs,
                ty: capture.ir_type.clone(),
            },
        );
        let (cond, after) =
            lower_value_equality(own, theirs, &capture.resolution, &mut ctx, current);
        if index == last {
            let (result, merge) = conjunction.finish(cond, &mut ctx, after);
            ctx.cfg.set_terminator(
                merge,
                IRTerminator::Return {
                    value: Some(result),
                },
            );
            break;
        }
        current = conjunction.gate(cond, &mut ctx, after);
    }
    Some(IRFunction {
        blocks: ctx.into_blocks(),
        def_location: None,
        kind: FunctionKind::EqClosureGlue { env_layout },
        params: vec![IRFunctionParam {
            id: other,
            local_id: IRLocalId::synthetic_placeholder(),
            ty: closure_ty,
        }],
        return_type: IRType::Bool,
        symbol: closure_eq_env_symbol(body_symbol),
    })
}

/// Build the `<body>.$drop_env$` capture-release glue
/// ([`FunctionKind::DropClosureGlue`]) for a closure that owns at
/// least one heap-managed capture. Returns `None` otherwise, and the env
/// is then freed without per-capture teardown (the runtime sees a
/// null glue pointer in the env header).
///
/// The body carries the same `env_layout` as the closure body and no
/// user-visible params. For each heap-managed capture it
/// [`IRInstruction::LoadCapture`]s the value and [`IRInstruction::DropValue`]s
/// it. Composite drops are rewritten into `drop_T` calls by
/// [`crate::elaborate`], while leaf drops stay inline `rc--` in the backend.
fn synthesize_drop_env(
    body_symbol: &IRSymbol,
    captures: &[CaptureInfo],
    registry: &GlobalRegistry,
    output: &mut LowerOutput,
) -> Option<IRFunction> {
    if !captures
        .iter()
        .any(|capture| capture.ir_type.is_heap_managed())
    {
        return None;
    }
    let env_layout: Vec<IRType> = captures.iter().map(|c| c.ir_type.clone()).collect();
    let mut ctx = FnLowerCtx::new(registry, output);
    let entry = ctx.fresh_block("entry");
    for (index, capture) in captures.iter().enumerate() {
        if !capture.ir_type.is_heap_managed() {
            continue;
        }
        let dest = ctx.fresh_value(capture.ir_type.clone());
        ctx.cfg.append(
            entry,
            IRInstruction::LoadCapture {
                capture_index: index as u32,
                dest,
                ty: capture.ir_type.clone(),
            },
        );
        ctx.cfg.append(
            entry,
            IRInstruction::DropValue {
                value: dest,
                ty: capture.ir_type.clone(),
            },
        );
    }
    ctx.cfg
        .set_terminator(entry, IRTerminator::Return { value: None });
    Some(IRFunction {
        blocks: ctx.into_blocks(),
        def_location: None,
        kind: FunctionKind::DropClosureGlue { env_layout },
        params: Vec::new(),
        return_type: IRType::Unit,
        symbol: closure_drop_env_symbol(body_symbol),
    })
}

/// Register the `<body>.$copy_env$` env deep-copy glue shell
/// ([`FunctionKind::CopyClosureGlue`]) for a closure that captures.
/// Every capturing closure gets one, since any closure value may flow
/// into a process-boundary send, and even an all-`Copy` env must be
/// re-allocated to avoid cross-process rc traffic on the block.
/// Returns `None` for captureless closures (null env, nothing to
/// copy).
///
/// The body returns a raw env pointer, which has no IR type, so
/// `blocks` stays empty and the LLVM backend synthesizes it from
/// `env_layout` at emit time. `elaborate` reads the layout to
/// register `deep_copy_T` for composite captures.
fn synthesize_copy_env(body_symbol: &IRSymbol, captures: &[CaptureInfo]) -> Option<IRFunction> {
    if captures.is_empty() {
        return None;
    }
    let env_layout: Vec<IRType> = captures.iter().map(|c| c.ir_type.clone()).collect();
    Some(IRFunction {
        blocks: Vec::new(),
        def_location: None,
        kind: FunctionKind::CopyClosureGlue { env_layout },
        params: Vec::new(),
        return_type: IRType::Unit,
        symbol: closure_copy_env_symbol(body_symbol),
    })
}

#[derive(Clone, Copy)]
enum BodyShape<'a> {
    Block(&'a [Statement]),
    Short(&'a Expr),
}

/// One capture, keyed by the outer [`LocalId`] it pulls from. The
/// resolved type stays alongside the IR type because the `$eq_env$`
/// glue dispatches capture equality on it. `assigned` is true when
/// the closure body assigns the local at its own level.
struct CaptureInfo {
    assigned: bool,
    ir_type: IRType,
    local_id: LocalId,
    resolution: ResolvedType,
}

fn expect_function_params(resolution: &ResolvedType) -> &[ResolvedType] {
    match resolution {
        ResolvedType::Anonymous(AnonymousKind::Function { params, .. }) => params,
        other => panic!(
            "IR lower: closure resolution must be Anonymous(Function), got {other:?} \
             (typecheck seal violation)",
        ),
    }
}

fn expect_function_return(resolution: &ResolvedType) -> &ResolvedType {
    match resolution {
        ResolvedType::Anonymous(AnonymousKind::Function { ret, .. }) => ret,
        other => panic!(
            "IR lower: closure resolution must be Anonymous(Function), got {other:?} \
             (typecheck seal violation)",
        ),
    }
}

/// Walk `body` and collect each outer local that the closure reads,
/// with no duplicates and in encounter order. A local is an outer
/// local when it has a value in `ctx`, the enclosing context, at the
/// point that makes the closure
/// ([`FnLowerCtx::local_has_value`]). A read inside a nested closure
/// counts, because this closure must forward the value.
fn collect_captures(body: BodyShape<'_>, ctx: &mut FnLowerCtx<'_>) -> Vec<CaptureInfo> {
    let mut walker = CaptureWalker {
        assigned: BTreeSet::new(),
        closure_depth: 0,
        enclosing: &*ctx,
        order: Vec::new(),
        seen: BTreeSet::new(),
        types: BTreeMap::new(),
    };
    match body {
        BodyShape::Block(statements) => visit::walk_body(&mut walker, statements),
        BodyShape::Short(expr) => walker.visit_expr(expr),
    }
    let CaptureWalker {
        assigned,
        order,
        mut types,
        ..
    } = walker;
    order
        .into_iter()
        .map(|local_id| {
            let resolution = types
                .remove(&local_id)
                .expect("each recorded capture has a type");
            let ir_type = resolved_type_to_ir_type(&resolution, ctx.registry, ctx.output);
            CaptureInfo {
                assigned: assigned.contains(&local_id),
                ir_type,
                local_id,
                resolution,
            }
        })
        .collect()
}

struct CaptureWalker<'a, 'ctx> {
    /// The locals that the closure body assigns at its own level. An
    /// assignment in a nested closure does not add to this set.
    assigned: BTreeSet<LocalId>,
    /// The number of nested closures around the current node. Zero
    /// in the body of the closure that the walk started from.
    closure_depth: u32,
    enclosing: &'a FnLowerCtx<'ctx>,
    order: Vec<LocalId>,
    seen: BTreeSet<LocalId>,
    types: BTreeMap<LocalId, ResolvedType>,
}

impl CaptureWalker<'_, '_> {
    /// A read of `id` is a capture when `id` has a value in the
    /// enclosing context. Later reads of the same id add nothing.
    fn record(&mut self, id: LocalId, resolution: &ResolvedType) {
        if !self.enclosing.local_has_value(id) || !self.seen.insert(id) {
            return;
        }
        self.order.push(id);
        self.types.insert(id, resolution.clone());
    }

    /// Note that the closure body assigns `id` at its own level.
    fn note_assigned(&mut self, id: LocalId) {
        if self.closure_depth == 0 {
            self.assigned.insert(id);
        }
    }
}

impl<'ast> Visitor<'ast> for CaptureWalker<'_, '_> {
    /// A destructure assigns each local that its pattern binds.
    fn visit_statement(&mut self, statement: &'ast Statement) {
        visit::walk_statement(self, statement);
        if let Statement::Destructure { pattern, .. } = statement {
            for id in pattern_binding_ids(pattern) {
                self.note_assigned(id);
            }
        }
    }

    /// A target that carries the type of its head reads the head
    /// before it writes (a field path, a compound assignment), so the
    /// head is a capture. A plain `x = value` reads nothing.
    fn visit_lvalue(&mut self, lvalue: &'ast LValue) {
        let Some(id) = lvalue.local_id else { return };
        if let Some(head_ty) = &lvalue.head_resolved_type {
            self.record(id, head_ty);
        }
        self.note_assigned(id);
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        match &expr.kind {
            ExprKind::Closure { .. } | ExprKind::ShortClosure { .. } => {
                self.closure_depth += 1;
                visit::walk_expr(self, expr);
                self.closure_depth -= 1;
            }
            ExprKind::Ident {
                resolution: Resolution::Local(id),
                ..
            } => self.record(*id, &expr.resolution),
            ExprKind::Self_ { local_id: Some(id) } => self.record(*id, &expr.resolution),
            _ => visit::walk_expr(self, expr),
        }
    }

    /// Patterns bind names and never read locals, so the walk does
    /// not go into them.
    fn visit_pattern(&mut self, _pattern: &'ast Pattern) {}
}

/// AST + lifted-signature view of one closure expression. Bundles
/// the four facets [`synthesize_body`] needs to materialize a body:
/// surface params (`ClosureParam` carries `local_id` stamps), the
/// statement / short-expr form, the resolver-stamped fn-type param
/// types, and the fn-type return.
struct ClosureSig<'a> {
    body: BodyShape<'a>,
    closure_params: &'a [ClosureParam],
    fn_params: &'a [ResolvedType],
    fn_ret: &'a ResolvedType,
}

/// Build the closure body's [`IRFunction`] under a fresh ctx. The
/// ctx is seeded with the captures map so outer-local idents
/// inside the body lower to [`IRInstruction::LoadCapture`]. A
/// capture that the body assigns is not in the map. The entry block
/// copies it into a local slot ([`promote_capture`]), and the body
/// reads and writes that slot.
fn synthesize_body(
    symbol: &IRSymbol,
    sig: ClosureSig<'_>,
    captures: &[CaptureInfo],
    registry: &GlobalRegistry,
    output: &mut LowerOutput,
) -> Result<IRFunction, ()> {
    let mut ctx = FnLowerCtx::new(registry, output);
    ctx.closures_mut().set_enclosing_symbol(symbol.clone());
    let redirected: Vec<(LocalId, u32)> = captures
        .iter()
        .enumerate()
        .filter(|(_, capture)| !capture.assigned)
        .map(|(index, capture)| (capture.local_id, index as u32))
        .collect();
    ctx.closures_mut().set_captures(&redirected);

    let entry = ctx.fresh_block("entry");
    let params = lower_closure_params(sig.closure_params, sig.fn_params, &mut ctx);
    for (index, capture) in captures.iter().enumerate() {
        if capture.assigned {
            let local = IRLocalId::from_local_id(capture.local_id);
            promote_capture(
                &mut ctx,
                entry,
                local,
                index as u32,
                capture.ir_type.clone(),
            );
        }
    }
    let body_statements = match sig.body {
        BodyShape::Block(stmts) => stmts.to_vec(),
        BodyShape::Short(expr) => vec![Statement::Expr(expr.clone())],
    };
    let flow = lower_body(&body_statements, &mut ctx, entry)?;
    let return_type = resolved_type_to_ir_type(sig.fn_ret, ctx.registry, ctx.output);
    finalize_open_flow(&mut ctx, flow, &return_type);
    let env_layout: Vec<IRType> = captures.iter().map(|c| c.ir_type.clone()).collect();
    Ok(IRFunction {
        blocks: ctx.into_blocks(),
        def_location: None,
        kind: FunctionKind::Closure { env_layout },
        params,
        return_type,
        symbol: symbol.clone(),
    })
}

/// Mint and promote the closure body's user-visible parameters,
/// mirroring `package::lower_params` but driven by
/// a [`ClosureParam`] / param-type pair instead of an AST
/// `Function`.
fn lower_closure_params(
    closure_params: &[ClosureParam],
    fn_params: &[ResolvedType],
    ctx: &mut FnLowerCtx<'_>,
) -> Vec<IRFunctionParam> {
    let mut params = Vec::with_capacity(closure_params.len());
    for (index, (closure_param, fn_param)) in
        closure_params.iter().zip(fn_params.iter()).enumerate()
    {
        let local_id = closure_param_local_id(closure_param, index);
        let ty = resolved_type_to_ir_type(fn_param, ctx.registry, ctx.output);
        let ir_local = IRLocalId::from_local_id(local_id);
        let entry = ctx.entry_block();
        params.push(promote_param(ctx, entry, ir_local, ty));
    }
    params
}

fn closure_param_local_id(param: &ClosureParam, index: usize) -> LocalId {
    match param {
        ClosureParam::Name {
            local_id: Some(id), ..
        }
        | ClosureParam::Wildcard {
            local_id: Some(id), ..
        } => *id,
        ClosureParam::Name { local_id: None, .. }
        | ClosureParam::Wildcard { local_id: None, .. } => panic!(
            "IR lower: closure param #{index} carries no LocalId \
             (typecheck resolve invariant violation)",
        ),
    }
}

/// Read each capture in the outer ctx then emit
/// [`IRInstruction::MakeClosure`]. Captures route through the
/// outer ctx's local-or-capture path so a closure built inside
/// another closure correctly forwards captures via
/// [`IRInstruction::LoadCapture`].
fn emit_make_closure(
    symbol: IRSymbol,
    captures: &[CaptureInfo],
    closure_resolution: &ResolvedType,
    ctx: &mut FnLowerCtx<'_>,
    block: IRBlockId,
) -> Result<(ValueId, IRBlockId), ()> {
    let mut capture_values = Vec::with_capacity(captures.len());
    for capture in captures {
        // The env owns its captures under value semantics, so acquire
        // each heap-managed capture into a fresh owned value before
        // it is stored, so the env can release it on teardown without
        // disturbing the outer binding (which the read borrowed).
        let borrowed = read_capture(capture, ctx, block);
        capture_values.push(materialize_owned(ctx, block, borrowed, &capture.ir_type));
    }
    let ty = resolved_type_to_ir_type(closure_resolution, ctx.registry, ctx.output);
    let dest = ctx.fresh_value(ty.clone());
    let captures_env = !capture_values.is_empty();
    ctx.cfg.append(
        block,
        IRInstruction::MakeClosure {
            body: symbol,
            captures: capture_values,
            dest,
            ty,
        },
    );
    // A capturing closure allocates a fresh heap env it owns, while a
    // captureless one carries no env (null pointer) and stays borrowed.
    // Marking only the capturing case keeps the result move-or-release
    // without a spurious drop of a null env.
    if captures_env {
        ctx.mark_owned(dest);
    }
    Ok((dest, block))
}

/// Read a single capture's current value in the outer ctx. Under
/// value semantics every capture copies into the env. The read is a
/// `LoadCapture` when the outer ctx is a closure body that reads the
/// local from its own env, otherwise a `LocalRead` of the outer slot.
/// The outer binding stays live.
fn read_capture(capture: &CaptureInfo, ctx: &mut FnLowerCtx<'_>, block: IRBlockId) -> ValueId {
    if let Some(capture_index) = ctx.closures().capture_index(capture.local_id) {
        let dest = ctx.fresh_value(capture.ir_type.clone());
        ctx.cfg.append(
            block,
            IRInstruction::LoadCapture {
                capture_index,
                dest,
                ty: capture.ir_type.clone(),
            },
        );
        return dest;
    }
    let ir_local = IRLocalId::from_local_id(capture.local_id);
    let dest = ctx.fresh_value(capture.ir_type.clone());
    ctx.cfg.append(
        block,
        IRInstruction::LocalRead {
            dest,
            local: ir_local,
            ty: capture.ir_type.clone(),
        },
    );
    dest
}

/// Look up (or mint and cache) the captureless wrapper closure that
/// adapts a named function to a closure value. The wrapper has the
/// same user-visible signature as `target` and a body that simply
/// forwards every param into a direct [`IRInstruction::Call`] of
/// `target`. Cached on `output.fn_as_closure_wrappers` so repeated
/// references to the same fn share a single synthesized body.
pub(super) fn synthesize_fn_as_closure_wrapper(
    target_symbol: &IRSymbol,
    sig: &FunctionSignature,
    registry: &GlobalRegistry,
    output: &mut LowerOutput,
) -> IRSymbol {
    if let Some(cached) = output.fn_as_closure_wrappers.get(target_symbol) {
        return cached.clone();
    }
    let wrapper_symbol = target_symbol.derived("__as_closure");
    let function = build_fn_as_closure_wrapper(
        target_symbol.clone(),
        wrapper_symbol.clone(),
        sig,
        registry,
        output,
    );
    output.synthesized_functions.push(function);
    output
        .fn_as_closure_wrappers
        .insert(target_symbol.clone(), wrapper_symbol.clone());
    wrapper_symbol
}

/// Hand-build the wrapper [`IRFunction`]. Mirrors
/// `package::lower_params` for parameter promotion, then
/// reads each slot back, calls `target_symbol`, and returns the
/// result. Owned heap params drop at fn exit through the standard
/// [`emit_function_exit_drops`] helper.
fn build_fn_as_closure_wrapper(
    target_symbol: IRSymbol,
    wrapper_symbol: IRSymbol,
    sig: &FunctionSignature,
    registry: &GlobalRegistry,
    output: &mut LowerOutput,
) -> IRFunction {
    let mut ctx = FnLowerCtx::new(registry, output);
    ctx.closures_mut()
        .set_enclosing_symbol(wrapper_symbol.clone());
    let entry = ctx.fresh_block("entry");

    let params = mint_wrapper_params(sig, &mut ctx, entry);
    let arg_values = read_wrapper_args(&params, &mut ctx, entry);

    let return_ty = resolved_type_to_ir_type(&sig.return_type, ctx.registry, ctx.output);
    let call_dest = ctx.fresh_value(return_ty.clone());
    ctx.cfg.append(
        entry,
        IRInstruction::Call {
            args: arg_values,
            callee: target_symbol,
            dest: call_dest,
        },
    );
    emit_function_exit_drops(&mut ctx, entry);
    ctx.cfg.set_terminator(
        entry,
        IRTerminator::Return {
            value: Some(call_dest),
        },
    );

    IRFunction {
        blocks: ctx.into_blocks(),
        def_location: None,
        kind: FunctionKind::Closure {
            env_layout: Vec::new(),
        },
        params,
        return_type: return_ty,
        symbol: wrapper_symbol,
    }
}

/// Mint a fresh slot per wrapped fn parameter. Each slot mirrors a
/// regular fn-param promotion: `LocalDecl` + `LocalWrite` in the
/// entry block.
fn mint_wrapper_params(
    sig: &FunctionSignature,
    ctx: &mut FnLowerCtx<'_>,
    entry: IRBlockId,
) -> Vec<IRFunctionParam> {
    let mut params = Vec::with_capacity(sig.params.len());
    for (index, param) in sig.params.iter().enumerate() {
        let ty = resolved_type_to_ir_type(&param.ty, ctx.registry, ctx.output);
        let local_id = LocalId::new(index as u32);
        let ir_local = IRLocalId::from_local_id(local_id);
        params.push(promote_param(ctx, entry, ir_local, ty));
    }
    params
}

/// Read each promoted slot back into a fresh `ValueId` for the
/// inner [`IRInstruction::Call`]. Mirrors `calls::emit_call`'s
/// arg-lowering shape (`LocalRead` per arg) so callee semantics
/// match a hand-written `fn (x) -> target(x) end` shim. Shared with
/// `hash_keys`, whose union functions promote params the same way.
pub(super) fn read_wrapper_args(
    params: &[IRFunctionParam],
    ctx: &mut FnLowerCtx<'_>,
    entry: IRBlockId,
) -> Vec<ValueId> {
    let mut values = Vec::with_capacity(params.len());
    for param in params {
        let dest = ctx.fresh_value(param.ty.clone());
        ctx.cfg.append(
            entry,
            IRInstruction::LocalRead {
                dest,
                local: param.local_id,
                ty: param.ty.clone(),
            },
        );
        values.push(dest);
    }
    values
}
