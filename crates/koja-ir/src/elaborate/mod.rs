//! The `elaborate` IR sub-pass (post-merge, post-monomorphize) is the
//! last refinement before seal. It synthesizes per-type *clone*,
//! *drop*, and *deep-copy* glue for every heap-managed **composite**
//! type the program acquires, releases, or copies across a process
//! boundary, and registers it on the package set so the backend can
//! emit (and `call`) the glue without lazy backfill (the northstar is
//! that codegen never invokes a planner).
//!
//! ## What counts as composite glue
//!
//! Lowering emits an
//! [`IRInstruction::Clone`] at every ownership acquisition and an
//! [`IRInstruction::DropLocal`] / [`IRInstruction::DropValue`] at every
//! release, for any `is_heap_managed` type. Two buckets bottom out
//! differently in the backend:
//!
//! - **Heap leaves** (`String` / `Binary` / `Bits`) and **closures**
//!   (`Function`): inline `rc++` / `rc--` (the closure env's
//!   per-capture teardown hides behind its header's `drop_fn`). No
//!   glue function, these are handled directly at the instruction.
//! - **Composites** (`List` / `Map` / `Set`, heap-owning structs /
//!   enums / tuples / unions): a `call` to the synthesized
//!   `<T>.$clone$` / `<T>.$drop$`. This pass registers those functions.
//!
//! The deep-copy family ([`IRInstruction::DeepCopy`] /
//! `<T>.$deep_copy$`, emitted at process-boundary sends) mirrors the
//! clone family bucket-for-bucket. Its discovery additionally seeds
//! from every [`FunctionKind::CopyClosureGlue`] env layout, whose
//! backend-synthesized body calls `deep_copy_T` per composite
//! capture.
//!
//! The boxed-recursive [`IRType::Indirect`] is reference-counted and
//! handled inline, like a leaf. The enclosing aggregate's clone glue
//! shares the box (`Clone` on the boxed projection is an `rc++`) and
//! its drop glue releases it rc-aware (`DropValue` drops the contents
//! and frees at rc 1, decrements otherwise). Only deep-copy glue
//! still unboxes, recurses, and re-boxes, keeping process isolation
//! physical. Field overwrites of boxed slots are rewritten by
//! [`overwrite`] to the same rc-aware release.
//!
//! A composite that turns out to own no heap (e.g. `struct Point { x:
//! Int, y: Int }`) has [`needs_drop`] `== false`, so no glue is
//! registered and the backend renders its `Clone` as a register copy
//! and its `Drop` as a no-op.
//!
//! ## Two ways a glue body is born
//!
//! - **Aggregates** (`Struct` / `Enum` / `Tuple` / `Union`):
//!   [`synthesis`] builds a full IR body: field / payload projection,
//!   per-constituent acquire / release (recursing into constituent
//!   glue via `Call`), and an aggregate rebuild for clone. These carry
//!   a non-empty CFG the backend walks like a
//!   [`FunctionKind::Regular`] body.
//! - **Collections** (`List` / `Map` / `Set`): the body is a
//!   runtime-shaped deep-copy / element-walk the LLVM backend
//!   synthesizes from the operand type at emit time, so the shell
//!   lowers with empty `blocks`. Eval reclaims via its host GC and
//!   never invokes either.
//!
//! ## Discovery
//!
//! Seeds are the composite operand types of every `Clone` /
//! `DropLocal` / `DropValue` across every function body (and, for
//! scripts, the inline script body). The worklist then transitively
//! pulls in each composite's heap-managed constituents (struct
//! fields, enum payloads, tuple elements, collection elements, union
//! members, and the inner type behind a transparent `Indirect` box),
//! because a composite's glue body recurses into its constituents'
//! glue. Leaves and `Indirect` boxes themselves carry no glue family.
//!
//! ## Immortal glue
//!
//! Every process reads a built constant, so its heap blocks must not
//! carry a live count. The backend calls `<T>.$immortal$` on the value
//! of each [`IRConstantValue::Built`] before a process can read it.
//! Discovery seeds from the constant types and keeps every
//! heap-managed constituent, leaves and boxes included. An aggregate
//! body is the drop walk of [`synthesis`] with a stamp in place of
//! each release. Every other shell is empty for the backend.

mod consume;
mod delivery;
mod exit_signal;
mod io_ready;
mod overwrite;
mod rewrite;
mod synthesis;

use std::collections::BTreeSet;

use delivery::DeliveryKind;

use crate::constant::IRConstantValue;
use crate::declarations::{find_in, union_members_in};
use crate::enum_decl::{IREnumDecl, IREnumVariant, IRVariantPayload};
use crate::function::{
    FunctionKind, IRBasicBlock, IRFunction, IRFunctionParam, IRInstruction, IRSymbol,
};
use crate::intrinsic_id::{
    IRIntrinsicId, LogRuntimeMethod, RefMethod, ReplyToMethod, TraceRuntimeMethod,
};
use crate::local::IRLocalId;
use crate::mangling::{
    clone_glue_symbol, deep_copy_glue_symbol, drop_glue_symbol, immortal_glue_symbol,
};
use crate::package::{IRPackage, insert_package_function};
use crate::struct_decl::IRStructDecl;
use crate::types::IRType;

/// Run the elaborate sub-pass over a package set. It first rewrites
/// boxed-slot overwrites ([`overwrite`]), then fuses dead-receiver
/// mutator calls and byte concats into their consuming forms
/// ([`consume`], before discovery so deleted drops seed no glue),
/// discovers the heap-managed composites that need glue, synthesizes
/// and registers it, rewrites every composite acquisition and release
/// into a glue `Call`, and last splices the `IOReady` and `ExitSignal`
/// delivery arms into process loops ([`delivery`]).
///
/// `body` is a script's inline top-level body, which carries its own
/// `Clone` / `Drop` sites outside any package function. Discovery
/// scans it and the rewrite covers it. Programs pass an empty `body`.
pub(crate) fn elaborate(packages: &mut [IRPackage], body: &mut [IRBasicBlock]) {
    overwrite::rewrite_indirect_overwrites(packages, body);
    consume::fuse_consuming_sites(packages, body);
    let needed = discover_glue_types(packages, body);
    let deep_needed = discover_deep_copy_types(packages, body);
    let immortal_needed = discover_immortal_types(packages);
    register_all(packages, &needed, &deep_needed);
    for ty in &immortal_needed {
        register_immortal_glue(packages, ty);
    }
    rewrite_all(packages, &needed, &deep_needed);
    rewrite::rewrite_blocks_standalone(body, &needed, &deep_needed);
    delivery::deliver(packages, DeliveryKind::IoReady);
    delivery::deliver(packages, DeliveryKind::ExitSignal);
}

fn register_all(
    packages: &mut [IRPackage],
    needed: &BTreeSet<IRType>,
    deep_needed: &BTreeSet<IRType>,
) {
    for ty in needed {
        register_glue(packages, ty);
    }
    for ty in deep_needed {
        register_deep_copy_glue(packages, ty);
    }
}

fn rewrite_all(
    packages: &mut [IRPackage],
    needed: &BTreeSet<IRType>,
    deep_needed: &BTreeSet<IRType>,
) {
    for pkg in packages.iter_mut() {
        for function in pkg.functions.values_mut() {
            rewrite::rewrite_function(function, needed, deep_needed);
        }
    }
}

/// True when `ty` owns heap storage that a `Drop` must release,
/// the precise predicate the conservative lowering-side
/// `is_heap_managed` defers to once the fully-monomorphized struct /
/// enum decls exist on the program.
///
/// Leaves and the always-heap collections answer `true` by shape.
/// Aggregates (`Struct` / `Enum` / `Union`) answer `true` iff some
/// field / payload / member does, and a `struct` of scalars needs
/// nothing. Recursion is bounded. Value-level cycles are always
/// broken by an [`IRType::Indirect`] box (stamped by
/// [`crate::cycle::break_type_cycles`]), which answers `true`
/// without recursing through the named type again, and a `visited`
/// set guards against any residual revisit.
pub(crate) fn needs_drop(ty: &IRType, packages: &[IRPackage]) -> bool {
    needs_drop_seen(ty, packages, &mut BTreeSet::new())
}

fn needs_drop_seen(ty: &IRType, packages: &[IRPackage], visited: &mut BTreeSet<IRSymbol>) -> bool {
    match ty {
        IRType::Binary | IRType::Bits | IRType::String => true,
        IRType::List(_) | IRType::Map { .. } | IRType::Set(_) => true,
        // The wrapper is value-transparent, but its declaration slot
        // owns a reference on the rc-counted box block independently
        // of the inner value.
        IRType::Indirect(_) => true,
        IRType::Struct(symbol) => {
            if !visited.insert(symbol.clone()) {
                return false;
            }
            find_struct(packages, symbol).is_some_and(|decl| {
                decl.fields
                    .iter()
                    .any(|field| needs_drop_seen(&field.ir_type, packages, visited))
            })
        }
        IRType::Enum(symbol) => {
            if !visited.insert(symbol.clone()) {
                return false;
            }
            find_enum(packages, symbol).is_some_and(|decl| {
                decl.variants
                    .iter()
                    .any(|variant| variant_needs_drop(variant, packages, visited))
            })
        }
        IRType::Tuple(elements) => elements
            .iter()
            .any(|element| needs_drop_seen(element, packages, visited)),
        // The members of a union can hold the union again.
        IRType::Union(symbol) => {
            if !visited.insert(symbol.clone()) {
                return false;
            }
            union_members_in(packages, ty)
                .unwrap_or_default()
                .iter()
                .any(|member| needs_drop_seen(member, packages, visited))
        }
        // A closure owns its heap env block. Acquisition / release is
        // always inline (`rc++` / `koja_closure_rc_dec` on the env
        // base, while the per-instance capture teardown lives behind
        // the env header's `drop_fn`, not behind per-type glue), so it
        // counts as needing drop without ever getting glue of its
        // own. See [`is_inline_managed`].
        IRType::Function { .. } => true,
        IRType::Bool
        | IRType::CPtr(_)
        | IRType::Float32
        | IRType::Float64
        | IRType::Int8
        | IRType::Int16
        | IRType::Int32
        | IRType::Int64
        | IRType::UInt8
        | IRType::UInt16
        | IRType::UInt32
        | IRType::UInt64
        | IRType::Unit => false,
    }
}

fn variant_needs_drop(
    variant: &IREnumVariant,
    packages: &[IRPackage],
    visited: &mut BTreeSet<IRSymbol>,
) -> bool {
    match &variant.payload {
        IRVariantPayload::Unit => false,
        IRVariantPayload::Tuple(types) => types
            .iter()
            .any(|ty| needs_drop_seen(ty, packages, visited)),
        IRVariantPayload::Struct(fields) => fields
            .iter()
            .any(|field| needs_drop_seen(&field.ir_type, packages, visited)),
    }
}

/// A heap-managed composite needs drop *and* is not handled inline
/// by the backend. Only these get per-type glue functions.
fn needs_glue(ty: &IRType, packages: &[IRPackage]) -> bool {
    !is_inline_managed(ty) && needs_drop(ty, packages)
}

fn is_leaf(ty: &IRType) -> bool {
    matches!(ty, IRType::Binary | IRType::Bits | IRType::String)
}

/// Heap-managed types the backends acquire / release / copy inline
/// rather than through per-type glue: the leaves (`rc++` / `rc--` /
/// `koja_heap_deep_copy` on the block base), closures (`rc++` /
/// `koja_closure_rc_dec` / `koja_closure_deep_copy` on the env base,
/// with per-capture work behind the env header's glue pointers), and
/// `Indirect` boxes (`rc++` on clone, an rc-aware release on drop
/// that calls the inner type's drop glue at rc 1). Deep copy never
/// sees a boxed operand, since deep-copy glue unboxes first.
fn is_inline_managed(ty: &IRType) -> bool {
    is_leaf(ty) || matches!(ty, IRType::Function { .. } | IRType::Indirect(_))
}

/// An aggregate whose glue body [`synthesis`] builds in IR (as opposed to
/// the collection family, whose body the backend synthesizes from the
/// operand type at emit time).
fn is_aggregate(ty: &IRType) -> bool {
    matches!(
        ty,
        IRType::Enum(_) | IRType::Struct(_) | IRType::Tuple(_) | IRType::Union(_)
    )
}

/// Walk every `Clone` / `DropLocal` / `DropValue` to seed the set of
/// composite types that need glue, then transitively close over each
/// composite's heap-managed constituents (whose glue its body calls).
fn discover_glue_types(packages: &[IRPackage], body: &[IRBasicBlock]) -> BTreeSet<IRType> {
    let mut work: Vec<IRType> = Vec::new();
    let function_blocks = packages
        .iter()
        .flat_map(|pkg| pkg.functions.values())
        .flat_map(|function| function.blocks.iter());
    for block in function_blocks.chain(body.iter()) {
        for instruction in &block.instructions {
            // A boxed operand (`Clone` / `DropValue` on `Indirect(T)`)
            // is handled inline, but its rc-zero release calls the
            // inner type's drop glue, so seed the unboxed inner.
            if let Some(ty) = clone_or_drop_type(instruction).map(IRType::unboxed)
                && needs_glue(ty, packages)
            {
                work.push(ty.clone());
            }
        }
    }

    // The message / reply send intrinsics copy their payload across a
    // process boundary, and the runtime releases an undelivered copy
    // through the synthesized `drop_T`. Seed each send's payload type
    // so its glue is registered even when it is only ever sent as a
    // fresh owned temp (which emits no `Clone` to discover from).
    for function in packages.iter().flat_map(|pkg| pkg.functions.values()) {
        if let Some(payload) = send_intrinsic_payload(function)
            && needs_glue(payload, packages)
        {
            work.push(payload.clone());
        }
    }

    close_over_constituents(work, packages)
}

/// Walk every [`IRInstruction::DeepCopy`] to seed the set of
/// composite types that need deep-copy glue, plus every
/// [`FunctionKind::CopyClosureGlue`] env layout (the backend-
/// synthesized `$copy_env$` body calls `deep_copy_T` for each
/// composite capture), then transitively close like
/// [`discover_glue_types`].
fn discover_deep_copy_types(packages: &[IRPackage], body: &[IRBasicBlock]) -> BTreeSet<IRType> {
    let mut work: Vec<IRType> = Vec::new();
    let function_blocks = packages
        .iter()
        .flat_map(|pkg| pkg.functions.values())
        .flat_map(|function| function.blocks.iter());
    for block in function_blocks.chain(body.iter()) {
        for instruction in &block.instructions {
            if let IRInstruction::DeepCopy { ty, .. } = instruction
                && needs_glue(ty, packages)
            {
                work.push(ty.clone());
            }
        }
    }

    for function in packages.iter().flat_map(|pkg| pkg.functions.values()) {
        if let FunctionKind::CopyClosureGlue { env_layout } = &function.kind {
            for capture in env_layout {
                let capture = capture.unboxed();
                if needs_glue(capture, packages) {
                    work.push(capture.clone());
                }
            }
        }
    }

    // The runtime copies a stored log configuration at `spawn` and on
    // `LogRuntime.config`, through glue no Koja `DeepCopy` names. Seed
    // the payload type so the glue exists even when every `configure`
    // call passes a fresh temp.
    for function in packages.iter().flat_map(|pkg| pkg.functions.values()) {
        if let Some(payload) = runtime_copied_payload(function)
            && needs_glue(payload, packages)
        {
            work.push(payload.clone());
        }
    }

    close_over_constituents(work, packages)
}

/// Seed from the type of every [`IRConstantValue::Built`] and close
/// over the constituents, to get the types that need immortal glue.
/// Unlike [`discover_glue_types`], the set keeps leaves, closures,
/// and `Indirect` boxes, because each one owns a block to stamp.
fn discover_immortal_types(packages: &[IRPackage]) -> BTreeSet<IRType> {
    let mut work: Vec<IRType> = packages
        .iter()
        .flat_map(|pkg| pkg.constants.values())
        .filter_map(|value| match value {
            IRConstantValue::Built { ty, .. } => Some(ty.clone()),
            _ => None,
        })
        .collect();
    let mut needed: BTreeSet<IRType> = BTreeSet::new();
    while let Some(ty) = work.pop() {
        if !needs_drop(&ty, packages) || !needed.insert(ty.clone()) {
            continue;
        }
        work.extend(constituent_types(&ty, packages));
    }
    needed
}

/// Transitively close a seed worklist over each composite's
/// heap-managed constituents (whose glue its body calls), keeping
/// only the types that actually carry glue.
fn close_over_constituents(mut work: Vec<IRType>, packages: &[IRPackage]) -> BTreeSet<IRType> {
    let mut needed: BTreeSet<IRType> = BTreeSet::new();
    while let Some(ty) = work.pop() {
        if !needs_glue(&ty, packages) || !needed.insert(ty.clone()) {
            continue;
        }
        for constituent in constituent_types(&ty, packages) {
            // A boxed-recursive field is inline-managed, but its
            // rc-zero release and deep copy recurse into the inner
            // type's glue, so close over `inner` with no standalone
            // `Indirect` glue.
            let constituent = constituent.unboxed().clone();
            if needs_glue(&constituent, packages) {
                work.push(constituent);
            }
        }
    }
    needed
}

/// The payload type a runtime-owning intrinsic copies out of the
/// caller's frame: `M` or `R` at `params[1].ty` of `Ref.cast` /
/// `Ref.call` / `Ref.send_after` / `ReplyTo.send` (`params[0]` is the
/// `self` `Ref` / `ReplyTo`), the span record the `TraceRuntime`
/// stack and export queue hold (`params[0]` of `span_open` /
/// `export_push`, `params[1]` of `span_put` after the handle), and
/// the log configuration the per-process slot holds (`params[0]` of
/// `LogRuntime.configure`). `None` for any other function.
fn send_intrinsic_payload(function: &IRFunction) -> Option<&IRType> {
    let payload_index = match function.kind {
        FunctionKind::Intrinsic(IRIntrinsicId::Ref(
            RefMethod::Call | RefMethod::Cast | RefMethod::SendAfter,
        ))
        | FunctionKind::Intrinsic(IRIntrinsicId::ReplyTo(ReplyToMethod::Send))
        | FunctionKind::Intrinsic(IRIntrinsicId::TraceRuntime(TraceRuntimeMethod::SpanPut)) => 1,
        FunctionKind::Intrinsic(IRIntrinsicId::TraceRuntime(
            TraceRuntimeMethod::ExportPush | TraceRuntimeMethod::SpanOpen,
        ))
        | FunctionKind::Intrinsic(IRIntrinsicId::LogRuntime(LogRuntimeMethod::Configure)) => 0,
        _ => return None,
    };
    function.params.get(payload_index).map(|p| &p.ty)
}

/// The payload type the runtime deep-copies on its own, outside any
/// [`IRInstruction::DeepCopy`] in Koja code: the log configuration
/// `LogRuntime.configure` stores, which `spawn` clones into the child
/// and `LogRuntime.config` copies back out. `None` for any other
/// function.
fn runtime_copied_payload(function: &IRFunction) -> Option<&IRType> {
    match function.kind {
        FunctionKind::Intrinsic(IRIntrinsicId::LogRuntime(LogRuntimeMethod::Configure)) => {
            function.params.first().map(|p| &p.ty)
        }
        _ => None,
    }
}

/// The operand type of a `Clone` / `DropLocal` / `DropValue`, or
/// `None` for any other instruction.
fn clone_or_drop_type(instruction: &IRInstruction) -> Option<&IRType> {
    match instruction {
        IRInstruction::Clone { ty, .. }
        | IRInstruction::DropLocal { ty, .. }
        | IRInstruction::DropValue { ty, .. } => Some(ty),
        _ => None,
    }
}

/// The heap-managed sub-types that `ty`'s glue body recurses into.
/// Includes aggregate members, collection elements, and transparent
/// boxes.
fn constituent_types(ty: &IRType, packages: &[IRPackage]) -> Vec<IRType> {
    match ty {
        IRType::Indirect(inner) | IRType::List(inner) | IRType::Set(inner) => {
            vec![inner.as_ref().clone()]
        }
        IRType::Map { key, value } => vec![key.as_ref().clone(), value.as_ref().clone()],
        IRType::Tuple(elements) => elements.clone(),
        IRType::Union(_) => union_members_in(packages, ty).unwrap_or_default().to_vec(),
        IRType::Struct(symbol) => find_struct(packages, symbol)
            .map(|decl| decl.fields.iter().map(|f| f.ir_type.clone()).collect())
            .unwrap_or_default(),
        IRType::Enum(symbol) => find_enum(packages, symbol)
            .map(|decl| {
                decl.variants
                    .iter()
                    .flat_map(|variant| match &variant.payload {
                        IRVariantPayload::Unit => Vec::new(),
                        IRVariantPayload::Tuple(types) => types.clone(),
                        IRVariantPayload::Struct(fields) => {
                            fields.iter().map(|f| f.ir_type.clone()).collect()
                        }
                    })
                    .collect()
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn find_struct<'a>(packages: &'a [IRPackage], symbol: &IRSymbol) -> Option<&'a IRStructDecl> {
    find_in(packages, |pkg| &pkg.structs, symbol.mangled())
}

fn find_enum<'a>(packages: &'a [IRPackage], symbol: &IRSymbol) -> Option<&'a IREnumDecl> {
    find_in(packages, |pkg| &pkg.enums, symbol.mangled())
}

fn glue_registered(packages: &[IRPackage], symbol: &IRSymbol) -> bool {
    find_in(packages, |pkg| &pkg.functions, symbol.mangled()).is_some()
}

/// Register the clone + drop glue shells for `ty` (idempotent, as
/// re-registering a symbol already present is a no-op). Aggregate
/// bodies are synthesized here, while collection bodies stay empty for
/// the backend to synthesize. `Indirect` never reaches here, since it
/// is inline-managed and discovery closes over its inner type instead.
fn register_glue(packages: &mut [IRPackage], ty: &IRType) {
    let (clone_blocks, drop_blocks) = if is_aggregate(ty) {
        (
            synthesis::copy_body(ty, packages, synthesis::CopyMode::Clone),
            synthesis::drop_body(ty, packages),
        )
    } else {
        (Vec::new(), Vec::new())
    };
    insert_glue(
        packages,
        ty,
        glue_shell(
            clone_glue_symbol(ty),
            FunctionKind::CloneGlue,
            ty.clone(),
            ty.clone(),
            clone_blocks,
        ),
    );
    insert_glue(
        packages,
        ty,
        glue_shell(
            drop_glue_symbol(ty),
            FunctionKind::DropGlue,
            ty.clone(),
            IRType::Unit,
            drop_blocks,
        ),
    );
}

/// Register the deep-copy glue shell for `ty`. Idempotent, with the
/// same two body shapes as [`register_glue`].
fn register_deep_copy_glue(packages: &mut [IRPackage], ty: &IRType) {
    let blocks = if is_aggregate(ty) {
        synthesis::copy_body(ty, packages, synthesis::CopyMode::DeepCopy)
    } else {
        Vec::new()
    };
    insert_glue(
        packages,
        ty,
        glue_shell(
            deep_copy_glue_symbol(ty),
            FunctionKind::DeepCopyGlue,
            ty.clone(),
            ty.clone(),
            blocks,
        ),
    );
}

/// Register the immortal glue shell for `ty`. Idempotent. An
/// aggregate gets a synthesized body, and every other type stays
/// empty for the backend to synthesize.
fn register_immortal_glue(packages: &mut [IRPackage], ty: &IRType) {
    let blocks = if is_aggregate(ty) {
        synthesis::immortal_body(ty, packages)
    } else {
        Vec::new()
    };
    insert_glue(
        packages,
        ty,
        glue_shell(
            immortal_glue_symbol(ty),
            FunctionKind::ImmortalGlue,
            ty.clone(),
            IRType::Unit,
            blocks,
        ),
    );
}

/// Build a glue function: one `self: operand_ty` parameter, the given
/// `return_type`, and `blocks` (empty for collection glue, a full CFG
/// for aggregate glue).
fn glue_shell(
    symbol: IRSymbol,
    kind: FunctionKind,
    operand_ty: IRType,
    return_type: IRType,
    blocks: Vec<IRBasicBlock>,
) -> IRFunction {
    IRFunction {
        blocks,
        def_location: None,
        kind,
        params: vec![IRFunctionParam {
            id: synthesis::SELF_VALUE,
            local_id: IRLocalId::synthetic_placeholder(),
            ty: operand_ty,
        }],
        return_type,
        symbol,
    }
}

/// Insert glue into the package that owns its concrete type.
fn insert_glue(packages: &mut [IRPackage], ty: &IRType, function: IRFunction) {
    if glue_registered(packages, &function.symbol) {
        return;
    }
    let owner = glue_owner(packages, ty);
    insert_package_function(packages, &owner, function);
}

fn glue_owner(packages: &[IRPackage], ty: &IRType) -> String {
    let owner = match ty {
        IRType::Enum(symbol) => packages
            .iter()
            .find(|package| package.enums.contains_key(symbol.mangled())),
        IRType::Struct(symbol) => packages
            .iter()
            .find(|package| package.structs.contains_key(symbol.mangled())),
        IRType::Union(symbol) => packages
            .iter()
            .find(|package| package.unions.contains_key(symbol.mangled())),
        _ => return "Global".to_string(),
    };
    owner
        .map(|package| package.package.clone())
        .unwrap_or_else(|| panic!("IR elaborate: no package owns glue type `{ty:?}`"))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::IRProgram;
    use crate::enum_decl::{EnumPayloadInit, IREnumVariant, IRVariantTag};
    use crate::function::{IRBasicBlock, IRBlockId, IRIndirectSlot, IRTerminator};
    use crate::seal::seal_program;
    use crate::struct_decl::{IRStructField, StructFieldInit};
    use crate::types::{ConstValue, ValueId};

    fn sym(name: &str) -> IRSymbol {
        IRSymbol::synthetic(name.to_string())
    }

    fn string_field(index: u32, name: &str) -> IRStructField {
        IRStructField {
            index,
            ir_type: IRType::String,
            name: name.to_string(),
        }
    }

    /// Install a minimal Process-entry scaffold satisfying the
    /// program-level seal checks. It is a `ProcessEntryWrapper` entry whose
    /// state has registered `start` / `run` / `priority` stubs.
    /// Returns the wrapper symbol to stamp on `IRProgram::entry_point`.
    fn install_entry_scaffold(pkg: &mut IRPackage) -> IRSymbol {
        let state = sym("Test.EntryState");
        for method in ["priority", "run", "start"] {
            let stub = seed_function(
                crate::mangling::mangled_method_name(&state, &[], method, 1, &[]),
                Vec::new(),
            );
            pkg.functions.insert(stub.symbol.clone(), stub);
        }
        let mut wrapper = seed_function(state.derived(".__entry_wrapper"), Vec::new());
        wrapper.kind = FunctionKind::ProcessEntryWrapper {
            state: IRType::Struct(state),
        };
        let wrapper_symbol = wrapper.symbol.clone();
        pkg.functions.insert(wrapper_symbol.clone(), wrapper);
        wrapper_symbol
    }

    /// Wrap one already-built block into a `Regular` seed function so
    /// `elaborate` discovers the `Clone` / `Drop` sites it carries and
    /// `seal_program` validates it alongside the synthesized glue.
    fn seed_function(symbol: IRSymbol, instructions: Vec<IRInstruction>) -> IRFunction {
        IRFunction {
            blocks: vec![IRBasicBlock {
                id: IRBlockId(0),
                label: "entry".to_string(),
                params: Vec::new(),
                instructions,
                terminator: IRTerminator::Return { value: None },
            }],
            def_location: None,
            kind: FunctionKind::Regular,
            params: Vec::new(),
            return_type: IRType::Unit,
            symbol,
        }
    }

    fn empty_package(name: &str) -> IRPackage {
        IRPackage {
            constants: BTreeMap::new(),
            enums: BTreeMap::new(),
            functions: BTreeMap::new(),
            package: name.to_string(),
            structs: BTreeMap::new(),
            unions: BTreeMap::new(),
        }
    }

    fn elaborate_and_seal(program: &mut IRProgram) {
        elaborate(&mut program.packages, &mut []);
        seal_program(program);
    }

    #[test]
    fn struct_glue_synthesizes_and_seals() {
        let point = sym("Test.Point");
        let point_ty = IRType::Struct(point.clone());
        let decl = IRStructDecl {
            fields: vec![string_field(0, "name"), string_field(1, "label")],
            symbol: point.clone(),
        };
        // Seed: `p = Point{ "", "" }; pc = clone(p); drop(p); drop(pc)`.
        let p = ValueId(0);
        let pc = ValueId(1);
        let s0 = ValueId(2);
        let s1 = ValueId(3);
        let seed = seed_function(
            sym("Test.seed"),
            vec![
                IRInstruction::Const {
                    dest: s0,
                    value: ConstValue::String(String::new()),
                },
                IRInstruction::Const {
                    dest: s1,
                    value: ConstValue::String(String::new()),
                },
                IRInstruction::StructInit {
                    dest: p,
                    fields: vec![
                        StructFieldInit {
                            index: 0,
                            value: s0,
                        },
                        StructFieldInit {
                            index: 1,
                            value: s1,
                        },
                    ],
                    ty: point.clone(),
                },
                IRInstruction::Clone {
                    dest: pc,
                    source: p,
                    ty: point_ty.clone(),
                },
                IRInstruction::DropValue {
                    value: p,
                    ty: point_ty.clone(),
                },
                IRInstruction::DropValue {
                    value: pc,
                    ty: point_ty.clone(),
                },
            ],
        );
        let mut pkg = empty_package("Test");
        pkg.structs.insert(point.clone(), decl);
        pkg.functions.insert(seed.symbol.clone(), seed);
        let entry_point = install_entry_scaffold(&mut pkg);
        let mut program = IRProgram {
            built_constant_order: Vec::new(),
            entry_point,
            link_libraries: Vec::new(),
            packages: vec![pkg],
        };

        elaborate_and_seal(&mut program);

        let clone_glue = program
            .function(clone_glue_symbol(&point_ty).mangled())
            .expect("clone glue registered");
        assert!(matches!(clone_glue.kind, FunctionKind::CloneGlue));
        assert!(!clone_glue.blocks.is_empty(), "aggregate clone has a body");
        let drop_glue = program
            .function(drop_glue_symbol(&point_ty).mangled())
            .expect("drop glue registered");
        assert!(matches!(drop_glue.kind, FunctionKind::DropGlue));
        assert!(!drop_glue.blocks.is_empty(), "aggregate drop has a body");
    }

    #[test]
    fn enum_glue_synthesizes_and_seals() {
        let option = sym("Test.Opt");
        let option_ty = IRType::Enum(option.clone());
        let decl = IREnumDecl {
            symbol: option.clone(),
            variants: vec![
                IREnumVariant {
                    name: "None".to_string(),
                    payload: IRVariantPayload::Unit,
                    tag: IRVariantTag(0),
                },
                IREnumVariant {
                    name: "Some".to_string(),
                    payload: IRVariantPayload::Tuple(vec![IRType::String]),
                    tag: IRVariantTag(1),
                },
            ],
        };
        // Seed: `payload = ""; e = Opt.Some(payload); ec = clone(e);
        // drop(e); drop(ec)`.
        let payload = ValueId(0);
        let e = ValueId(1);
        let ec = ValueId(2);
        let seed = seed_function(
            sym("Test.seed"),
            vec![
                IRInstruction::Const {
                    dest: payload,
                    value: ConstValue::String(String::new()),
                },
                IRInstruction::EnumConstruct {
                    dest: e,
                    payload: EnumPayloadInit::Tuple(vec![payload]),
                    tag: IRVariantTag(1),
                    ty: option.clone(),
                },
                IRInstruction::Clone {
                    dest: ec,
                    source: e,
                    ty: option_ty.clone(),
                },
                IRInstruction::DropValue {
                    value: e,
                    ty: option_ty.clone(),
                },
                IRInstruction::DropValue {
                    value: ec,
                    ty: option_ty.clone(),
                },
            ],
        );
        let mut pkg = empty_package("Test");
        pkg.enums.insert(option.clone(), decl);
        pkg.functions.insert(seed.symbol.clone(), seed);
        let entry_point = install_entry_scaffold(&mut pkg);
        let mut program = IRProgram {
            built_constant_order: Vec::new(),
            entry_point,
            link_libraries: Vec::new(),
            packages: vec![pkg],
        };

        elaborate_and_seal(&mut program);

        let clone_glue = program
            .function(clone_glue_symbol(&option_ty).mangled())
            .expect("clone glue registered");
        assert!(matches!(clone_glue.kind, FunctionKind::CloneGlue));
        // entry + join + one body per variant.
        assert_eq!(clone_glue.blocks.len(), 4);
        let drop_glue = program
            .function(drop_glue_symbol(&option_ty).mangled())
            .expect("drop glue registered");
        assert!(matches!(drop_glue.kind, FunctionKind::DropGlue));
    }

    #[test]
    fn nested_tuple_glue_synthesizes_transitive_families_and_seals() {
        let inner_ty = IRType::Tuple(vec![IRType::String, IRType::String]);
        let outer_ty = IRType::Tuple(vec![inner_ty.clone(), IRType::Int64]);
        let left = ValueId(0);
        let right = ValueId(1);
        let inner = ValueId(2);
        let number = ValueId(3);
        let outer = ValueId(4);
        let cloned = ValueId(5);
        let deep_copied = ValueId(6);
        let seed = seed_function(
            sym("Test.seed"),
            vec![
                IRInstruction::Const {
                    dest: left,
                    value: ConstValue::String("left".to_string()),
                },
                IRInstruction::Const {
                    dest: right,
                    value: ConstValue::String("right".to_string()),
                },
                IRInstruction::TupleInit {
                    dest: inner,
                    elements: vec![left, right],
                    ty: vec![IRType::String, IRType::String],
                },
                IRInstruction::Const {
                    dest: number,
                    value: ConstValue::Int64(7),
                },
                IRInstruction::TupleInit {
                    dest: outer,
                    elements: vec![inner, number],
                    ty: vec![inner_ty.clone(), IRType::Int64],
                },
                IRInstruction::Clone {
                    dest: cloned,
                    source: outer,
                    ty: outer_ty.clone(),
                },
                IRInstruction::DeepCopy {
                    dest: deep_copied,
                    source: outer,
                    ty: outer_ty.clone(),
                },
                IRInstruction::DropValue {
                    value: outer,
                    ty: outer_ty.clone(),
                },
                IRInstruction::DropValue {
                    value: cloned,
                    ty: outer_ty.clone(),
                },
                IRInstruction::DropValue {
                    value: deep_copied,
                    ty: outer_ty.clone(),
                },
            ],
        );
        let mut pkg = empty_package("Test");
        pkg.functions.insert(seed.symbol.clone(), seed);
        let entry_point = install_entry_scaffold(&mut pkg);
        let mut program = IRProgram {
            built_constant_order: Vec::new(),
            entry_point,
            link_libraries: Vec::new(),
            packages: vec![pkg, empty_package("Global")],
        };

        elaborate_and_seal(&mut program);

        for ty in [&inner_ty, &outer_ty] {
            let clone_glue = program
                .function(clone_glue_symbol(ty).mangled())
                .expect("clone glue registered");
            assert!(matches!(clone_glue.kind, FunctionKind::CloneGlue));
            assert!(!clone_glue.blocks.is_empty());

            let drop_glue = program
                .function(drop_glue_symbol(ty).mangled())
                .expect("drop glue registered");
            assert!(matches!(drop_glue.kind, FunctionKind::DropGlue));
            assert!(!drop_glue.blocks.is_empty());

            let deep_copy_glue = program
                .function(deep_copy_glue_symbol(ty).mangled())
                .expect("deep-copy glue registered");
            assert!(matches!(deep_copy_glue.kind, FunctionKind::DeepCopyGlue));
            assert!(!deep_copy_glue.blocks.is_empty());
        }
    }

    #[test]
    fn recursive_enum_drop_releases_boxes_rc_aware() {
        let tree = sym("Test.Tree");
        let tree_ty = IRType::Enum(tree.clone());
        let decl = IREnumDecl {
            symbol: tree.clone(),
            variants: vec![
                IREnumVariant {
                    name: "Leaf".to_string(),
                    payload: IRVariantPayload::Tuple(vec![IRType::Int64]),
                    tag: IRVariantTag(0),
                },
                IREnumVariant {
                    name: "Branch".to_string(),
                    payload: IRVariantPayload::Tuple(vec![
                        IRType::Indirect(Box::new(tree_ty.clone())),
                        IRType::Indirect(Box::new(tree_ty.clone())),
                    ]),
                    tag: IRVariantTag(1),
                },
            ],
        };
        let number = ValueId(0);
        let left = ValueId(1);
        let right = ValueId(2);
        let branch = ValueId(3);
        let cloned = ValueId(4);
        let deep_copied = ValueId(5);
        let seed = seed_function(
            sym("Test.seed"),
            vec![
                IRInstruction::Const {
                    dest: number,
                    value: ConstValue::Int64(1),
                },
                IRInstruction::EnumConstruct {
                    dest: left,
                    payload: EnumPayloadInit::Tuple(vec![number]),
                    tag: IRVariantTag(0),
                    ty: tree.clone(),
                },
                IRInstruction::EnumConstruct {
                    dest: right,
                    payload: EnumPayloadInit::Tuple(vec![number]),
                    tag: IRVariantTag(0),
                    ty: tree.clone(),
                },
                IRInstruction::EnumConstruct {
                    dest: branch,
                    payload: EnumPayloadInit::Tuple(vec![left, right]),
                    tag: IRVariantTag(1),
                    ty: tree.clone(),
                },
                IRInstruction::Clone {
                    dest: cloned,
                    source: branch,
                    ty: tree_ty.clone(),
                },
                IRInstruction::DeepCopy {
                    dest: deep_copied,
                    source: branch,
                    ty: tree_ty.clone(),
                },
                IRInstruction::DropValue {
                    value: branch,
                    ty: tree_ty.clone(),
                },
                IRInstruction::DropValue {
                    value: cloned,
                    ty: tree_ty.clone(),
                },
                IRInstruction::DropValue {
                    value: deep_copied,
                    ty: tree_ty.clone(),
                },
            ],
        );
        let mut pkg = empty_package("Test");
        pkg.enums.insert(tree.clone(), decl);
        pkg.functions.insert(seed.symbol.clone(), seed);
        let entry_point = install_entry_scaffold(&mut pkg);
        let mut program = IRProgram {
            built_constant_order: Vec::new(),
            entry_point,
            link_libraries: Vec::new(),
            packages: vec![pkg],
        };

        elaborate_and_seal(&mut program);

        for symbol in [clone_glue_symbol(&tree_ty), deep_copy_glue_symbol(&tree_ty)] {
            assert!(
                !program
                    .function(symbol.mangled())
                    .expect("copy glue registered")
                    .blocks
                    .is_empty()
            );
        }
        let boxed_ty = IRType::Indirect(Box::new(tree_ty.clone()));
        let drop_glue = program
            .function(drop_glue_symbol(&tree_ty).mangled())
            .expect("drop glue registered");
        // Each boxed payload releases as a boxed projection + rc-aware
        // `DropValue(Indirect)`, with no inner drop call and no raw free
        // (the release at rc 1 runs the inner drop glue in the backend).
        let release_blocks: Vec<&IRBasicBlock> = drop_glue
            .blocks
            .iter()
            .filter(|block| {
                block.instructions.iter().any(|instruction| {
                    matches!(
                        instruction,
                        IRInstruction::DropValue { ty, .. } if ty == &boxed_ty
                    )
                })
            })
            .collect();
        assert_eq!(release_blocks.len(), 2);
        for block in release_blocks {
            assert!(block.instructions.iter().any(|instruction| {
                matches!(
                    instruction,
                    IRInstruction::EnumPayloadFieldGet { field_type, .. } if field_type == &boxed_ty
                )
            }));
            assert!(!block.instructions.iter().any(|instruction| {
                matches!(instruction, IRInstruction::Call { callee, .. }
                    if callee == &drop_glue_symbol(&tree_ty))
            }));
        }
        assert_eq!(
            drop_glue
                .blocks
                .iter()
                .flat_map(|block| &block.instructions)
                .filter(|instruction| {
                    matches!(
                        instruction,
                        IRInstruction::IndirectPresent {
                            slot: IRIndirectSlot::EnumPayload { .. },
                            ..
                        }
                    )
                })
                .count(),
            2
        );
    }

    #[test]
    fn indirect_struct_overwrite_releases_replaced_box() {
        let boxed = sym("Test.Boxed");
        let boxed_ty = IRType::Struct(boxed.clone());
        let decl = IRStructDecl {
            fields: vec![IRStructField {
                index: 0,
                ir_type: IRType::Indirect(Box::new(IRType::Int64)),
                name: "value".to_string(),
            }],
            symbol: boxed.clone(),
        };
        let old_value = ValueId(0);
        let base = ValueId(1);
        let new_value = ValueId(2);
        let updated = ValueId(3);
        let seed = seed_function(
            sym("Test.seed"),
            vec![
                IRInstruction::Const {
                    dest: old_value,
                    value: ConstValue::Int64(1),
                },
                IRInstruction::StructInit {
                    dest: base,
                    fields: vec![StructFieldInit {
                        index: 0,
                        value: old_value,
                    }],
                    ty: boxed.clone(),
                },
                IRInstruction::Const {
                    dest: new_value,
                    value: ConstValue::Int64(2),
                },
                IRInstruction::FieldSet {
                    base,
                    dest: updated,
                    field_index: 0,
                    field_type: IRType::Int64,
                    struct_symbol: boxed.clone(),
                    value: new_value,
                },
                IRInstruction::DropValue {
                    value: updated,
                    ty: boxed_ty.clone(),
                },
            ],
        );
        let mut pkg = empty_package("Test");
        pkg.structs.insert(boxed.clone(), decl);
        pkg.functions.insert(seed.symbol.clone(), seed);
        let entry_point = install_entry_scaffold(&mut pkg);
        let mut program = IRProgram {
            built_constant_order: Vec::new(),
            entry_point,
            link_libraries: Vec::new(),
            packages: vec![pkg],
        };

        elaborate_and_seal(&mut program);

        let boxed_field_ty = IRType::Indirect(Box::new(IRType::Int64));
        let seed = program.function("Test.seed").expect("seed function");
        // The inner type owns no heap, so lowering emitted no stale
        // pair. The rewrite inserts a boxed projection + rc-aware
        // `DropValue` for the old box right before the `FieldSet`.
        let overwrite = seed.blocks[0]
            .instructions
            .windows(3)
            .find(|window| matches!(window[2], IRInstruction::FieldSet { .. }))
            .expect("field overwrite");
        assert!(matches!(
            &overwrite[0],
            IRInstruction::FieldGet {
                base: stale_base,
                field_type,
                field_index: 0,
                struct_symbol,
                ..
            } if *stale_base == base && field_type == &boxed_field_ty && struct_symbol == &boxed
        ));
        assert!(matches!(
            &overwrite[1],
            IRInstruction::DropValue { ty, .. } if ty == &boxed_field_ty
        ));

        let drop_glue = program
            .function(drop_glue_symbol(&boxed_ty).mangled())
            .expect("drop glue registered");
        assert!(
            drop_glue
                .blocks
                .iter()
                .flat_map(|block| &block.instructions)
                .any(|instruction| {
                    matches!(
                        instruction,
                        IRInstruction::DropValue { ty, .. } if ty == &boxed_field_ty
                    )
                })
        );
        assert!(
            drop_glue
                .blocks
                .iter()
                .flat_map(|block| &block.instructions)
                .any(|instruction| {
                    matches!(
                        instruction,
                        IRInstruction::IndirectPresent {
                            slot: IRIndirectSlot::StructField { .. },
                            ..
                        }
                    )
                })
        );
    }

    #[test]
    fn scalar_struct_needs_no_glue() {
        // A struct of scalars has needs_drop == false, so no glue and no
        // Clone/Drop seed is discoverable.
        let pair = sym("Test.IntPair");
        let pair_ty = IRType::Struct(pair.clone());
        assert!(!needs_drop(
            &pair_ty,
            &[{
                let mut pkg = empty_package("Test");
                pkg.structs.insert(
                    pair.clone(),
                    IRStructDecl {
                        fields: vec![
                            IRStructField {
                                index: 0,
                                ir_type: IRType::Int64,
                                name: "a".to_string(),
                            },
                            IRStructField {
                                index: 1,
                                ir_type: IRType::Int64,
                                name: "b".to_string(),
                            },
                        ],
                        symbol: pair.clone(),
                    },
                );
                pkg
            }],
        ));
    }

    #[test]
    fn glue_symbols_are_dollar_fenced_and_distinct() {
        let clone = clone_glue_symbol(&IRType::List(Box::new(IRType::String)));
        let drop = drop_glue_symbol(&IRType::List(Box::new(IRType::String)));
        assert!(clone.mangled().ends_with(".$clone$"));
        assert!(drop.mangled().ends_with(".$drop$"));
        assert_ne!(clone, drop);
    }
}
