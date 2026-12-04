//! IR body synthesis for *aggregate* clone / deep-copy / drop glue
//! (`Struct` / `Enum` / `Tuple` / `Union`). Given the operand type and the
//! program's decls, [`copy_body`] / [`drop_body`] build a
//! self-contained CFG that projects each constituent, acquires /
//! releases it (recursing into the constituent's own glue by
//! `Call`), and, for the copy family, rebuilds the aggregate.
//! [`immortal_body`] reuses the drop walk and calls the immortal glue
//! of each constituent.
//!
//! Every body's single parameter is [`SELF_VALUE`] (`ValueId(0)`),
//! typed as the operand. Fresh SSA values number from 1 and blocks
//! from 0, so the bodies stand alone (no lowering `FnLowerCtx`
//! counter to thread). The shapes mirror what lowering already emits
//! for field projection (`FieldGet` / `StructInit`), enum match
//! dispatch (`EnumTagGet` + `Int8` tag compare + `CondBranch`), and
//! union match dispatch (`UnionTagGet` / `UnionPayloadGet` /
//! `UnionWrap`), so they pass seal's SSA / block-param invariants the
//! same way hand-lowered bodies do.

use crate::cfg::CFGBuilder;
use crate::declarations::union_members_in;
use crate::enum_decl::{EnumPayloadInit, IRVariantPayload};
use crate::function::{
    BranchTarget, IRBasicBlock, IRBlockId, IRIndirectSlot, IRInstruction, IRSymbol, IRTerminator,
};
use crate::mangling::{
    clone_glue_symbol, deep_copy_glue_symbol, drop_glue_symbol, immortal_glue_symbol,
};
use crate::package::IRPackage;
use crate::struct_decl::StructFieldInit;
use crate::types::{ConstValue, IRBinOp, IRType, ValueId};

use super::{find_enum, find_struct, is_inline_managed, needs_drop, needs_glue};

/// The glue's sole parameter, `self`, typed as the operand. Both the
/// shell ([`super::glue_shell`]) and every synthesized body agree on
/// this id so projections read straight off it.
pub(super) const SELF_VALUE: ValueId = ValueId(0);

/// Which copy family an aggregate body belongs to. The projection /
/// rebuild walk is identical, and the mode only selects the inline
/// instruction for leaf / closure constituents and the glue symbol
/// composite ones `Call` into.
#[derive(Clone, Copy)]
pub(super) enum CopyMode {
    /// Intra-process acquisition: `rc++` sharing (copy-on-write).
    Clone,
    /// Process-boundary copy into physically independent storage.
    DeepCopy,
}

impl CopyMode {
    /// The inline acquisition instruction for a leaf / closure
    /// constituent.
    fn inline_acquire(self, dest: ValueId, source: ValueId, ty: IRType) -> IRInstruction {
        match self {
            Self::Clone => IRInstruction::Clone { dest, source, ty },
            Self::DeepCopy => IRInstruction::DeepCopy { dest, source, ty },
        }
    }

    /// The per-type glue symbol a composite constituent `Call`s into.
    fn glue_symbol(self, ty: &IRType) -> IRSymbol {
        match self {
            Self::Clone => clone_glue_symbol(ty),
            Self::DeepCopy => deep_copy_glue_symbol(ty),
        }
    }
}

/// Build the `clone_T` / `deep_copy_T` body for an aggregate `ty`.
/// Panics if `ty` is not a synthesizable aggregate. Callers gate on
/// [`super::is_aggregate`].
pub(super) fn copy_body(ty: &IRType, packages: &[IRPackage], mode: CopyMode) -> Vec<IRBasicBlock> {
    let mut synthesizer = Synthesizer::new(mode);
    match ty {
        IRType::Struct(symbol) => synthesizer.struct_copy(symbol, packages),
        IRType::Enum(symbol) => synthesizer.enum_copy(ty, symbol, packages),
        IRType::Tuple(elements) => synthesizer.tuple_copy(elements, packages),
        IRType::Union(_) => {
            let members = union_members_in(packages, ty).unwrap_or_default();
            synthesizer.union_copy(ty, members, packages)
        }
        other => panic!("elaborate synthesis: copy_body on non-aggregate {other:?}"),
    }
    synthesizer.finish()
}

/// Build the `drop_T` body for an aggregate `ty`. Panics if `ty` is
/// not a synthesizable aggregate. Callers gate on [`super::is_aggregate`].
pub(super) fn drop_body(ty: &IRType, packages: &[IRPackage]) -> Vec<IRBasicBlock> {
    release_body(ty, packages, ReleaseMode::Drop)
}

/// Build the `immortal_T` body for an aggregate `ty`, with the same
/// walk as [`drop_body`]. Panics if `ty` is not a synthesizable
/// aggregate.
pub(super) fn immortal_body(ty: &IRType, packages: &[IRPackage]) -> Vec<IRBasicBlock> {
    release_body(ty, packages, ReleaseMode::Immortal)
}

/// What the release walk does at each heap-managed constituent.
#[derive(Clone, Copy)]
enum ReleaseMode {
    /// Hand the reference back.
    Drop,
    /// Make the blocks of the constituent immortal through its
    /// `immortal_T` glue.
    Immortal,
}

fn release_body(ty: &IRType, packages: &[IRPackage], mode: ReleaseMode) -> Vec<IRBasicBlock> {
    let mut synthesizer = Synthesizer::new(CopyMode::Clone);
    synthesizer.release_mode = mode;
    match ty {
        IRType::Struct(symbol) => synthesizer.struct_drop(symbol, packages),
        IRType::Enum(symbol) => synthesizer.enum_drop(symbol, packages),
        IRType::Tuple(elements) => synthesizer.tuple_drop(elements, packages),
        IRType::Union(_) => {
            let members = union_members_in(packages, ty).unwrap_or_default();
            synthesizer.union_drop(ty, members, packages)
        }
        other => panic!("elaborate synthesis: release body on non-aggregate {other:?}"),
    }
    synthesizer.finish()
}

/// How a single constituent is acquired at a copy boundary / released
/// at a drop boundary.
enum Disposition {
    /// `Copy` scalar (or a no-glue aggregate), where copy is the same
    /// SSA value and drop is a no-op.
    Trivial,
    /// Heap leaf or closure, where the backend renders the inline
    /// `Clone` / `DeepCopy` / `DropValue` directly (rc traffic or
    /// runtime copy helpers on the block / env base).
    Inline,
    /// Heap-managed composite: `Call` its own per-type glue.
    Glue,
}

fn disposition(ty: &IRType, packages: &[IRPackage]) -> Disposition {
    if is_inline_managed(ty) {
        Disposition::Inline
    } else if needs_glue(ty, packages) {
        Disposition::Glue
    } else {
        Disposition::Trivial
    }
}

/// Self-contained CFG accumulator for one glue body: a [`CFGBuilder`]
/// plus the fresh-value / fresh-block counters lowering would
/// otherwise own on its `FnLowerCtx`. `mode` selects the copy
/// family [`Self::acquire`] emits. Drop bodies never consult it.
/// `release_mode` selects what [`Self::release`] emits.
struct Synthesizer {
    cfg: CFGBuilder,
    mode: CopyMode,
    next_block: u32,
    next_value: u32,
    release_mode: ReleaseMode,
}

impl Synthesizer {
    fn new(mode: CopyMode) -> Self {
        Self {
            cfg: CFGBuilder::new(),
            mode,
            next_block: 0,
            // 0 is the `self` parameter, so bodies number from 1.
            next_value: 1,
            release_mode: ReleaseMode::Drop,
        }
    }

    fn finish(self) -> Vec<IRBasicBlock> {
        self.cfg.into_blocks_with_closed().0
    }

    fn value(&mut self) -> ValueId {
        let id = ValueId(self.next_value);
        self.next_value += 1;
        id
    }

    fn block(&mut self, label: impl Into<String>) -> IRBlockId {
        let id = IRBlockId(self.next_block);
        self.next_block += 1;
        self.cfg.add_block(id, label);
        id
    }

    fn append(&mut self, block: IRBlockId, instruction: IRInstruction) {
        self.cfg.append(block, instruction);
    }

    /// The projection view of a declared constituent type. Clone
    /// keeps an [`IRType::Indirect`] slot boxed, because the box
    /// pointer itself is what gets shared (`rc++`). DeepCopy unboxes
    /// so the copy recurses into the inner value and re-boxes fresh.
    fn projection_type(&self, declared: &IRType) -> IRType {
        match self.mode {
            CopyMode::Clone => declared.clone(),
            CopyMode::DeepCopy => declared.unboxed().clone(),
        }
    }

    /// Acquire `value` (typed `ty`) into `block`, returning the owned
    /// SSA value to store into the rebuilt aggregate.
    ///
    /// `ty` is viewed through [`Self::projection_type`], so a boxed
    /// [`IRType::Indirect`] stays boxed under Clone (acquired inline
    /// as an `rc++` on the box) and peels to the inner value under
    /// DeepCopy (the rebuild re-boxes the fresh copy).
    fn acquire(
        &mut self,
        block: IRBlockId,
        value: ValueId,
        ty: &IRType,
        packages: &[IRPackage],
    ) -> ValueId {
        let ty = &self.projection_type(ty);
        match disposition(ty, packages) {
            Disposition::Trivial => value,
            Disposition::Inline => {
                let dest = self.value();
                self.append(block, self.mode.inline_acquire(dest, value, ty.clone()));
                dest
            }
            Disposition::Glue => {
                let dest = self.value();
                self.append(
                    block,
                    IRInstruction::Call {
                        dest,
                        callee: self.mode.glue_symbol(ty),
                        args: vec![value],
                    },
                );
                dest
            }
        }
    }

    /// Release `value` (typed `ty`) in `block`. A no-op for `Copy`
    /// constituents. An [`IRType::Indirect`] `ty` is the boxed
    /// projection, released inline as an rc-aware `DropValue` (drop
    /// contents + free at rc 1, decrement otherwise).
    ///
    /// Under [`ReleaseMode::Immortal`] every heap-managed constituent
    /// calls its `immortal_T` glue, leaves and boxes included.
    fn release(&mut self, block: IRBlockId, value: ValueId, ty: &IRType, packages: &[IRPackage]) {
        let callee = match (disposition(ty, packages), self.release_mode) {
            (Disposition::Trivial, _) => return,
            (Disposition::Inline, ReleaseMode::Drop) => {
                self.append(
                    block,
                    IRInstruction::DropValue {
                        value,
                        ty: ty.clone(),
                    },
                );
                return;
            }
            (Disposition::Glue, ReleaseMode::Drop) => drop_glue_symbol(ty),
            (Disposition::Inline | Disposition::Glue, ReleaseMode::Immortal) => {
                immortal_glue_symbol(ty)
            }
        };
        let dest = self.value();
        self.append(
            block,
            IRInstruction::Call {
                dest,
                callee,
                args: vec![value],
            },
        );
    }

    // --- struct ----------------------------------------------------

    fn struct_copy(&mut self, symbol: &IRSymbol, packages: &[IRPackage]) {
        let decl = find_struct(packages, symbol)
            .unwrap_or_else(|| panic!("elaborate synth: copy of unregistered struct `{symbol}`"));
        let fields = decl.fields.clone();
        let entry = self.block("entry");
        let mut inits = Vec::with_capacity(fields.len());
        for field in &fields {
            let projected = self.value();
            self.append(
                entry,
                IRInstruction::FieldGet {
                    base: SELF_VALUE,
                    dest: projected,
                    field_index: field.index,
                    field_type: self.projection_type(&field.ir_type),
                    struct_symbol: symbol.clone(),
                },
            );
            let owned = self.acquire(entry, projected, &field.ir_type, packages);
            inits.push(StructFieldInit {
                index: field.index,
                value: owned,
            });
        }
        let result = self.value();
        self.append(
            entry,
            IRInstruction::StructInit {
                dest: result,
                fields: inits,
                ty: symbol.clone(),
            },
        );
        self.cfg.set_terminator(
            entry,
            IRTerminator::Return {
                value: Some(result),
            },
        );
    }

    fn struct_drop(&mut self, symbol: &IRSymbol, packages: &[IRPackage]) {
        let decl = find_struct(packages, symbol)
            .unwrap_or_else(|| panic!("elaborate synth: drop of unregistered struct `{symbol}`"));
        let fields = decl.fields.clone();
        let entry = self.block("entry");
        let mut current = entry;
        for field in &fields {
            if !needs_drop(&field.ir_type, packages) {
                continue;
            }
            let release_block = if matches!(&field.ir_type, IRType::Indirect(_)) {
                let slot = IRIndirectSlot::StructField {
                    field_index: field.index,
                    struct_symbol: symbol.clone(),
                };
                let present = self.value();
                self.append(
                    current,
                    IRInstruction::IndirectPresent {
                        base: SELF_VALUE,
                        dest: present,
                        slot: slot.clone(),
                    },
                );
                let release = self.block(format!("field{}_drop", field.index));
                let next = self.block(format!("field{}_done", field.index));
                self.cfg.set_terminator(
                    current,
                    IRTerminator::CondBranch {
                        cond: present,
                        else_target: BranchTarget::to(next),
                        then_target: BranchTarget::to(release),
                    },
                );
                current = next;
                release
            } else {
                current
            };
            // An `Indirect` field projects boxed and releases rc-aware
            // (the `DropValue` frees contents + box at rc 1). Other
            // fields project their declared value type.
            let projected = self.value();
            self.append(
                release_block,
                IRInstruction::FieldGet {
                    base: SELF_VALUE,
                    dest: projected,
                    field_index: field.index,
                    field_type: field.ir_type.clone(),
                    struct_symbol: symbol.clone(),
                },
            );
            self.release(release_block, projected, &field.ir_type, packages);
            if matches!(&field.ir_type, IRType::Indirect(_)) {
                self.cfg.set_terminator(
                    release_block,
                    IRTerminator::Branch(BranchTarget::to(current)),
                );
            }
        }
        self.cfg
            .set_terminator(current, IRTerminator::Return { value: None });
    }

    // --- tuple -----------------------------------------------------

    /// Tuple analog of [`Self::struct_copy`]. Elements come straight
    /// off the structural type, so there is no decl to consult.
    fn tuple_copy(&mut self, elements: &[IRType], packages: &[IRPackage]) {
        let entry = self.block("entry");
        let mut owned = Vec::with_capacity(elements.len());
        for (index, element_ty) in elements.iter().enumerate() {
            let projected = self.value();
            self.append(
                entry,
                IRInstruction::TupleGet {
                    base: SELF_VALUE,
                    dest: projected,
                    element_type: element_ty.clone(),
                    index: index as u32,
                },
            );
            owned.push(self.acquire(entry, projected, element_ty, packages));
        }
        let result = self.value();
        self.append(
            entry,
            IRInstruction::TupleInit {
                dest: result,
                elements: owned,
                ty: elements.to_vec(),
            },
        );
        self.cfg.set_terminator(
            entry,
            IRTerminator::Return {
                value: Some(result),
            },
        );
    }

    /// Tuple analog of [`Self::struct_drop`].
    fn tuple_drop(&mut self, elements: &[IRType], packages: &[IRPackage]) {
        let entry = self.block("entry");
        for (index, element_ty) in elements.iter().enumerate() {
            if !needs_drop(element_ty, packages) {
                continue;
            }
            let projected = self.value();
            self.append(
                entry,
                IRInstruction::TupleGet {
                    base: SELF_VALUE,
                    dest: projected,
                    element_type: element_ty.clone(),
                    index: index as u32,
                },
            );
            self.release(entry, projected, element_ty, packages);
        }
        self.cfg
            .set_terminator(entry, IRTerminator::Return { value: None });
    }

    // --- enum ------------------------------------------------------

    fn enum_copy(&mut self, enum_ty: &IRType, symbol: &IRSymbol, packages: &[IRPackage]) {
        let decl = find_enum(packages, symbol)
            .unwrap_or_else(|| panic!("elaborate synth: copy of unregistered enum `{symbol}`"));
        let variants = decl.variants.clone();
        let entry = self.block("entry");
        let tag = self.value();
        self.append(
            entry,
            IRInstruction::EnumTagGet {
                dest: tag,
                value: SELF_VALUE,
                ty: symbol.clone(),
            },
        );
        let (bodies, join) = self.tag_dispatch(entry, tag, variants.len());
        let join_param = self.value();
        self.cfg
            .declare_block_param(join, join_param, enum_ty.clone());
        self.cfg.set_terminator(
            join,
            IRTerminator::Return {
                value: Some(join_param),
            },
        );

        for (variant, &body) in variants.iter().zip(&bodies) {
            let payload = match &variant.payload {
                IRVariantPayload::Unit => EnumPayloadInit::Unit,
                IRVariantPayload::Tuple(types) => {
                    let mut values = Vec::with_capacity(types.len());
                    for (payload_index, field_ty) in types.iter().enumerate() {
                        let projection = self.projection_type(field_ty);
                        let projected = self.enum_payload_get(
                            body,
                            symbol,
                            variant.tag,
                            payload_index as u32,
                            projection,
                        );
                        values.push(self.acquire(body, projected, field_ty, packages));
                    }
                    EnumPayloadInit::Tuple(values)
                }
                IRVariantPayload::Struct(fields) => {
                    let mut inits = Vec::with_capacity(fields.len());
                    for field in fields {
                        let projection = self.projection_type(&field.ir_type);
                        let projected = self.enum_payload_get(
                            body,
                            symbol,
                            variant.tag,
                            field.index,
                            projection,
                        );
                        let owned = self.acquire(body, projected, &field.ir_type, packages);
                        inits.push(StructFieldInit {
                            index: field.index,
                            value: owned,
                        });
                    }
                    EnumPayloadInit::Struct(inits)
                }
            };
            let result = self.value();
            self.append(
                body,
                IRInstruction::EnumConstruct {
                    dest: result,
                    payload,
                    tag: variant.tag,
                    ty: symbol.clone(),
                },
            );
            self.cfg.set_terminator(
                body,
                IRTerminator::Branch(BranchTarget::with_args(join, vec![result])),
            );
        }
    }

    fn enum_drop(&mut self, symbol: &IRSymbol, packages: &[IRPackage]) {
        let decl = find_enum(packages, symbol)
            .unwrap_or_else(|| panic!("elaborate synth: drop of unregistered enum `{symbol}`"));
        let variants = decl.variants.clone();
        let entry = self.block("entry");
        let tag = self.value();
        self.append(
            entry,
            IRInstruction::EnumTagGet {
                dest: tag,
                value: SELF_VALUE,
                ty: symbol.clone(),
            },
        );
        let (bodies, join) = self.tag_dispatch(entry, tag, variants.len());
        self.cfg
            .set_terminator(join, IRTerminator::Return { value: None });

        for (variant, &body) in variants.iter().zip(&bodies) {
            let mut current = body;
            match &variant.payload {
                IRVariantPayload::Unit => {}
                IRVariantPayload::Tuple(types) => {
                    for (payload_index, field_ty) in types.iter().enumerate() {
                        if !needs_drop(field_ty, packages) {
                            continue;
                        }
                        current = self.release_enum_field(
                            current,
                            symbol,
                            variant.tag,
                            payload_index as u32,
                            field_ty,
                            packages,
                        );
                    }
                }
                IRVariantPayload::Struct(fields) => {
                    for field in fields {
                        if !needs_drop(&field.ir_type, packages) {
                            continue;
                        }
                        current = self.release_enum_field(
                            current,
                            symbol,
                            variant.tag,
                            field.index,
                            &field.ir_type,
                            packages,
                        );
                    }
                }
            }
            self.cfg
                .set_terminator(current, IRTerminator::Branch(BranchTarget::to(join)));
        }
    }

    /// Project payload slot `payload_index` off `self`, typed exactly
    /// `field_type` (callers pass the boxed or unboxed view).
    fn enum_payload_get(
        &mut self,
        block: IRBlockId,
        symbol: &IRSymbol,
        tag: crate::enum_decl::IRVariantTag,
        payload_index: u32,
        field_type: IRType,
    ) -> ValueId {
        let dest = self.value();
        self.append(
            block,
            IRInstruction::EnumPayloadFieldGet {
                dest,
                value: SELF_VALUE,
                tag,
                payload_index,
                field_type,
                ty: symbol.clone(),
            },
        );
        dest
    }

    fn release_enum_field(
        &mut self,
        block: IRBlockId,
        symbol: &IRSymbol,
        tag: crate::enum_decl::IRVariantTag,
        payload_index: u32,
        field_type: &IRType,
        packages: &[IRPackage],
    ) -> IRBlockId {
        if !matches!(field_type, IRType::Indirect(_)) {
            let projected =
                self.enum_payload_get(block, symbol, tag, payload_index, field_type.clone());
            self.release(block, projected, field_type, packages);
            return block;
        }

        // Boxed slot: guard on presence (a never-written slot holds a
        // null pointer), then project the box and release it rc-aware.
        let slot = IRIndirectSlot::EnumPayload {
            payload_index,
            tag,
            ty: symbol.clone(),
        };
        let present = self.value();
        self.append(
            block,
            IRInstruction::IndirectPresent {
                base: SELF_VALUE,
                dest: present,
                slot,
            },
        );
        let release = self.block(format!("payload{payload_index}_drop"));
        let next = self.block(format!("payload{payload_index}_done"));
        self.cfg.set_terminator(
            block,
            IRTerminator::CondBranch {
                cond: present,
                else_target: BranchTarget::to(next),
                then_target: BranchTarget::to(release),
            },
        );

        let projected =
            self.enum_payload_get(release, symbol, tag, payload_index, field_type.clone());
        self.release(release, projected, field_type, packages);
        self.cfg
            .set_terminator(release, IRTerminator::Branch(BranchTarget::to(next)));
        next
    }

    // --- union -----------------------------------------------------

    fn union_copy(&mut self, union_ty: &IRType, members: &[IRType], packages: &[IRPackage]) {
        let entry = self.block("entry");
        let tag = self.value();
        self.append(
            entry,
            IRInstruction::UnionTagGet {
                dest: tag,
                ty: union_ty.clone(),
                value: SELF_VALUE,
            },
        );
        let (bodies, join) = self.tag_dispatch(entry, tag, members.len());
        let join_param = self.value();
        self.cfg
            .declare_block_param(join, join_param, union_ty.clone());
        self.cfg.set_terminator(
            join,
            IRTerminator::Return {
                value: Some(join_param),
            },
        );

        for (member_index, member_ty) in members.iter().enumerate() {
            let body = bodies[member_index];
            let member_index = member_index as u8;
            let projected = self.union_payload_get(body, union_ty, member_index, member_ty);
            let owned = self.acquire(body, projected, member_ty, packages);
            let result = self.value();
            self.append(
                body,
                IRInstruction::UnionWrap {
                    dest: result,
                    member_index,
                    member_type: member_ty.clone(),
                    ty: union_ty.clone(),
                    value: owned,
                },
            );
            self.cfg.set_terminator(
                body,
                IRTerminator::Branch(BranchTarget::with_args(join, vec![result])),
            );
        }
    }

    fn union_drop(&mut self, union_ty: &IRType, members: &[IRType], packages: &[IRPackage]) {
        let entry = self.block("entry");
        let tag = self.value();
        self.append(
            entry,
            IRInstruction::UnionTagGet {
                dest: tag,
                ty: union_ty.clone(),
                value: SELF_VALUE,
            },
        );
        let (bodies, join) = self.tag_dispatch(entry, tag, members.len());
        self.cfg
            .set_terminator(join, IRTerminator::Return { value: None });

        for (member_index, member_ty) in members.iter().enumerate() {
            let body = bodies[member_index];
            if needs_drop(member_ty, packages) {
                let projected =
                    self.union_payload_get(body, union_ty, member_index as u8, member_ty);
                self.release(body, projected, member_ty, packages);
            }
            self.cfg
                .set_terminator(body, IRTerminator::Branch(BranchTarget::to(join)));
        }
    }

    fn union_payload_get(
        &mut self,
        block: IRBlockId,
        union_ty: &IRType,
        member_index: u8,
        member_type: &IRType,
    ) -> ValueId {
        let dest = self.value();
        self.append(
            block,
            IRInstruction::UnionPayloadGet {
                dest,
                member_index,
                member_type: member_type.clone(),
                ty: union_ty.clone(),
                value: SELF_VALUE,
            },
        );
        dest
    }

    // --- shared tag dispatch --------------------------------------

    /// Build the tag-dispatch skeleton for an `arm_count`-way enum /
    /// union switch keyed on the already-projected `tag` (`Int8`) in
    /// `entry`. Returns one (open) body block per arm plus the shared
    /// `join` block. The caller fills each body and terminates it with
    /// a branch to `join`, and sets `join`'s terminator.
    ///
    /// Arms `0..arm_count-1` are reached by an equality gate. The last
    /// arm is the final `else`, since the tag is statically one of the
    /// arms (typecheck-exhaustive). A single-arm switch branches to its
    /// body unconditionally.
    fn tag_dispatch(
        &mut self,
        entry: IRBlockId,
        tag: ValueId,
        arm_count: usize,
    ) -> (Vec<IRBlockId>, IRBlockId) {
        let join = self.block("glue_join");
        let bodies: Vec<IRBlockId> = (0..arm_count)
            .map(|index| self.block(format!("arm{index}")))
            .collect();

        if arm_count == 1 {
            self.cfg
                .set_terminator(entry, IRTerminator::Branch(BranchTarget::to(bodies[0])));
            return (bodies, join);
        }

        let mut check = entry;
        for index in 0..arm_count - 1 {
            let constant = self.value();
            self.append(
                check,
                IRInstruction::Const {
                    dest: constant,
                    value: ConstValue::Int8(index as i8),
                },
            );
            let matches = self.value();
            self.append(
                check,
                IRInstruction::BinaryOp {
                    dest: matches,
                    lhs: tag,
                    op: IRBinOp::Eq,
                    operand_ty: IRType::Int8,
                    rhs: constant,
                },
            );
            let next = if index < arm_count - 2 {
                self.block("check")
            } else {
                bodies[arm_count - 1]
            };
            self.cfg.set_terminator(
                check,
                IRTerminator::CondBranch {
                    cond: matches,
                    then_target: BranchTarget::to(bodies[index]),
                    else_target: BranchTarget::to(next),
                },
            );
            check = next;
        }
        (bodies, join)
    }
}
