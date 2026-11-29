//! Emit-time verification of the wire-byte enum contracts.
//!
//! The native runtime stamps `Process.ExitReason`, `Process.Lifecycle`,
//! and `IO.Ready` wire bytes straight into envelope payloads, and the
//! emitted receive code loads those bytes directly as enum tags (zero
//! copy). The `Ref.call` / `Ref.cast` envelope packers write `Option`
//! tag words the same way. Those paths only work while wire byte ==
//! declared tag, so this check turns a stdlib variant reorder into a
//! build failure instead of silent value corruption.
//!
//! The same check covers `Process.Context`. `Process.context` and
//! `TraceRuntime.install` move the whole struct through one pointer as
//! raw bytes, so the Koja declaration must keep the word count and
//! widths the runtime's `Context` has.
//!
//! The check also covers the two payloads the runtime builds field by
//! field, `IO.Ready` and `Process.ExitSignal`. The runtime writes each
//! field at a fixed byte offset, and the emitted receive code reads
//! the payload as the LLVM type of the declaration. The check measures
//! that type and compares each offset and size with the bytes the
//! runtime writes, so a changed field fails the build.
//!
//! The tables mirror ABI.md by spec, not via a shared runtime type,
//! the same policy as `ReceiveTag::wire_byte` (see
//! `koja-runtime-core`'s `wire` module doc). The Rust side of each
//! contract is pinned by unit tests in `koja-runtime-core`, and a
//! unit test here pins the payload offsets against its `wire` module.

use inkwell::types::StructType;
use koja_ir::{IREnumVariant, IRType};

use crate::ctx::EmitContext;
use crate::layout::enums::COMPLETE_PAYLOAD_INDEX;

const CRASH_INFO_SYMBOL: &str = "Global.Process.CrashInfo";
const EXIT_REASON_SYMBOL: &str = "Global.Process.ExitReason";
const EXIT_SIGNAL_SYMBOL: &str = "Global.Process.ExitSignal";
const IO_READY_SYMBOL: &str = "Global.IO.Ready";
const LIFECYCLE_SYMBOL: &str = "Global.Process.Lifecycle";

/// Wire-ordered variant names per ABI.md's envelope catalog.
const WIRE_ORDERED_ENUMS: &[(&str, &[&str])] = &[
    (IO_READY_SYMBOL, &["Read", "Write", "Error"]),
    (
        EXIT_REASON_SYMBOL,
        &["Normal", "Shutdown", "Killed", "Crashed"],
    ),
    (LIFECYCLE_SYMBOL, &["Shutdown", "Interrupt", "Reload"]),
];

/// Wire-ordered `Option` variant names. Checked against every
/// monomorphized instantiation because the envelope packers stamp the
/// tag word without a symbol in hand.
const OPTION_WIRE_ORDER: &[&str] = &["Some", "None"];

/// `Option<ReplyTo<R>>` wire tag words the envelope packers stamp
/// into send payloads. The receive side loads them as the enum tag,
/// so they must equal the `Option` layout tags, which
/// [`assert_wire_enum_order`] pins to [`OPTION_WIRE_ORDER`].
pub(crate) const OPTION_SOME_TAG: u64 = 0;
pub(crate) const OPTION_NONE_TAG: u64 = 1;

/// Mangled-name prefix every monomorphized `Option` symbol carries.
const OPTION_SYMBOL_PREFIX: &str = "Global.Option_$";

/// Field types of the structs the runtime copies as raw bytes, per
/// ABI.md's context layout. Names and meaning are pinned by the stdlib
/// tests, this table pins the byte layout.
const WIRE_STRUCT_FIELDS: &[(&str, &[IRType])] = &[(
    "Global.Process.Context",
    &[IRType::Int64, IRType::Int64, IRType::Int64, IRType::Int64],
)];

/// Bytes of an `IO.Ready` payload, and the offset of the descriptor in
/// it. The variant byte is at offset 0. These mirror the `IO_READY_*`
/// constants of the runtime with the tag header taken off.
const IO_READY_SIZE: u64 = 8;
const IO_READY_DESCRIPTOR_OFFSET: u64 = 4;

/// Bytes of a `Process.ExitSignal` payload, and the offsets of the
/// fields the runtime writes in it. These mirror the `EXIT_SIGNAL_*`
/// constants of the runtime with the tag header taken off.
const EXIT_SIGNAL_SIZE: u64 = 32;
const EXIT_SIGNAL_PID_OFFSET: u64 = 0;
const EXIT_SIGNAL_REASON_OFFSET: u64 = 8;
const EXIT_SIGNAL_MESSAGE_OFFSET: u64 = 16;
const EXIT_SIGNAL_BACKTRACE_OFFSET: u64 = 24;

/// Verify every registered wire-coupled enum declares its variants in
/// the ABI.md wire order. Runs once per compile, after enum
/// registration. Skips enums the program never instantiated. Absent
/// from the binary means no wire coupling to protect.
pub(crate) fn assert_wire_enum_order(ctx: &EmitContext<'_>) {
    let mut violation = None;
    ctx.layouts.for_each_enum(|symbol, variants| {
        if violation.is_some() {
            return;
        }
        let mangled = symbol.mangled();
        let expected = if mangled.starts_with(OPTION_SYMBOL_PREFIX) {
            OPTION_WIRE_ORDER
        } else {
            match WIRE_ORDERED_ENUMS.iter().find(|(name, _)| *name == mangled) {
                Some((_, expected)) => expected,
                None => return,
            }
        };
        if let Some(mismatch) = wire_order_mismatch(variants, expected) {
            violation = Some(format!(
                "enum `{mangled}` breaks its wire contract: {mismatch}. The runtime stamps \
                 these variants as raw wire bytes, so the declaration must keep the order \
                 cataloged in design/ABI.md (expected {expected:?})",
            ));
        }
    });
    if let Some(message) = violation {
        panic!("{message}");
    }
}

/// Verify every registered wire-copied struct declares the field
/// types in [`WIRE_STRUCT_FIELDS`]. Runs once per compile, after
/// struct registration. Skips structs the program never instantiated.
pub(crate) fn assert_wire_struct_layout(ctx: &EmitContext<'_>) {
    let mut violation = None;
    ctx.layouts.for_each_struct(|symbol, fields| {
        if violation.is_some() {
            return;
        }
        let mangled = symbol.mangled();
        let Some((_, expected)) = WIRE_STRUCT_FIELDS.iter().find(|(name, _)| *name == mangled)
        else {
            return;
        };
        if let Some(mismatch) = wire_layout_mismatch(fields, expected) {
            violation = Some(format!(
                "struct `{mangled}` breaks its wire contract: {mismatch}. The runtime copies \
                 it as raw bytes, so the declaration must keep the layout cataloged in \
                 design/ABI.md (expected {expected:?})",
            ));
        }
    });
    if let Some(message) = violation {
        panic!("{message}");
    }
}

/// Verify the LLVM layout of `IO.Ready` and `Process.ExitSignal`
/// against the bytes the runtime writes into their envelopes. Runs
/// once per compile, after every struct and enum body is set. Skips a
/// type the program never instantiated.
pub(crate) fn assert_wire_payload_layout(ctx: &EmitContext<'_>) {
    assert_io_ready_layout(ctx);
    assert_exit_signal_layout(ctx);
}

/// Verify the size of `Process.ExitSignal` and the offsets of the
/// fields the runtime writes in it.
fn assert_exit_signal_layout(ctx: &EmitContext<'_>) {
    let Some(signal) = registered_struct(ctx, EXIT_SIGNAL_SYMBOL) else {
        return;
    };
    let target = &ctx.layouts.target_data;
    let size = target.get_abi_size(&signal);
    let pid = target.offset_of_element(&signal, 0);
    let reason = target.offset_of_element(&signal, 1);
    let crash_info = reason.zip(crash_info_offsets(ctx));
    let message = crash_info.map(|(reason, [message, _])| reason + message);
    let backtrace = crash_info.map(|(reason, [_, backtrace])| reason + backtrace);
    let expect = |what: &str, actual: Option<u64>, expected: u64| {
        expect_wire_bytes(EXIT_SIGNAL_SYMBOL, what, actual, expected);
    };
    expect("the size of the struct", Some(size), EXIT_SIGNAL_SIZE);
    expect("the offset of `pid`", pid, EXIT_SIGNAL_PID_OFFSET);
    expect("the offset of `reason`", reason, EXIT_SIGNAL_REASON_OFFSET);
    expect(
        "the offset of `CrashInfo.message`",
        message,
        EXIT_SIGNAL_MESSAGE_OFFSET,
    );
    expect(
        "the offset of `CrashInfo.backtrace`",
        backtrace,
        EXIT_SIGNAL_BACKTRACE_OFFSET,
    );
}

/// Verify the size of `IO.Ready` and the offset of the descriptor in
/// each variant. Every variant must carry the descriptor at the same
/// offset, because the runtime writes it without regard to the variant.
/// The size and the offset together leave 4 bytes for the descriptor.
fn assert_io_ready_layout(ctx: &EmitContext<'_>) {
    let Some(variants) = registered_enum(ctx, IO_READY_SYMBOL) else {
        return;
    };
    let target = &ctx.layouts.target_data;
    let outer = ctx.context.get_struct_type(IO_READY_SYMBOL);
    expect_wire_bytes(
        IO_READY_SYMBOL,
        "the size of the enum",
        outer.map(|outer| target.get_abi_size(&outer)),
        IO_READY_SIZE,
    );
    for variant in &variants {
        let (complete, payload) = ctx.layouts.enum_variant_types(IO_READY_SYMBOL, variant.tag);
        expect_wire_bytes(
            IO_READY_SYMBOL,
            &format!("the offset of the descriptor in `{}`", variant.name),
            payload.and_then(|_| target.offset_of_element(&complete, COMPLETE_PAYLOAD_INDEX)),
            IO_READY_DESCRIPTOR_OFFSET,
        );
    }
}

/// Offsets of `CrashInfo.message` and `CrashInfo.backtrace` from the
/// start of a `Process.ExitReason`, through the payload of its
/// `Crashed` variant. `None` when the declarations do not have them.
fn crash_info_offsets(ctx: &EmitContext<'_>) -> Option<[u64; 2]> {
    let target = &ctx.layouts.target_data;
    let variants = registered_enum(ctx, EXIT_REASON_SYMBOL)?;
    let crashed = variants.iter().find(|variant| variant.name == "Crashed")?;
    let (complete, payload) = ctx
        .layouts
        .enum_variant_types(EXIT_REASON_SYMBOL, crashed.tag);
    let info = registered_struct(ctx, CRASH_INFO_SYMBOL)?;
    let info_offset = target.offset_of_element(&complete, COMPLETE_PAYLOAD_INDEX)?
        + target.offset_of_element(&payload?, 0)?;
    let message = info_offset + target.offset_of_element(&info, 0)?;
    let backtrace = info_offset + target.offset_of_element(&info, 1)?;
    Some([message, backtrace])
}

/// Panic when one offset or size of the payload `name` differs from
/// the bytes the runtime writes. `actual` is what the LLVM layout of
/// the declaration gives, or `None` when the declaration has no such
/// part.
fn expect_wire_bytes(name: &str, what: &str, actual: Option<u64>, expected: u64) {
    if actual == Some(expected) {
        return;
    }
    let actual = actual.map_or("missing".to_string(), |actual| actual.to_string());
    panic!(
        "`{name}` breaks its wire contract: {what} is {actual}, the runtime expects \
         {expected}. The runtime writes this payload field by field, so the declaration \
         must keep the layout cataloged in design/ABI.md",
    );
}

/// The variants of the enum at `mangled`, or `None` when the program
/// never instantiated it.
fn registered_enum(ctx: &EmitContext<'_>, mangled: &str) -> Option<Vec<IREnumVariant>> {
    let mut found = None;
    ctx.layouts.for_each_enum(|symbol, variants| {
        if symbol.mangled() == mangled {
            found = Some(variants.to_vec());
        }
    });
    found
}

/// The LLVM type of the struct at `mangled`, or `None` when the
/// program never instantiated it.
fn registered_struct<'ctx>(ctx: &EmitContext<'ctx>, mangled: &str) -> Option<StructType<'ctx>> {
    let mut registered = false;
    ctx.layouts.for_each_struct(|symbol, _| {
        registered |= symbol.mangled() == mangled;
    });
    registered.then(|| ctx.layouts.struct_type(mangled))
}

/// Description of the first field type divergence from `expected`, or
/// `None` when the declaration matches the wire layout exactly.
fn wire_layout_mismatch(fields: &[IRType], expected: &[IRType]) -> Option<String> {
    if fields.len() != expected.len() {
        return Some(format!(
            "{} field(s) declared, wire catalog has {}",
            fields.len(),
            expected.len(),
        ));
    }
    for (index, (field, expected_type)) in fields.iter().zip(expected).enumerate() {
        if field != expected_type {
            return Some(format!(
                "field at position {index} is `{field:?}`, wire layout has `{expected_type:?}`",
            ));
        }
    }
    None
}

/// Description of the first tag/name divergence from `expected`, or
/// `None` when the declaration matches the wire order exactly.
fn wire_order_mismatch(variants: &[IREnumVariant], expected: &[&str]) -> Option<String> {
    if variants.len() != expected.len() {
        return Some(format!(
            "{} variant(s) declared, wire catalog has {}",
            variants.len(),
            expected.len(),
        ));
    }
    for (index, (variant, expected_name)) in variants.iter().zip(expected).enumerate() {
        if variant.name != *expected_name || usize::from(variant.tag.0) != index {
            return Some(format!(
                "variant at position {index} is `{}` (tag {}), wire byte {index} means \
                 `{expected_name}`",
                variant.name, variant.tag,
            ));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use koja_ir::{IREnumVariant, IRType, IRVariantPayload, IRVariantTag};
    use koja_runtime_core::wire;

    use super::{
        EXIT_SIGNAL_BACKTRACE_OFFSET, EXIT_SIGNAL_MESSAGE_OFFSET, EXIT_SIGNAL_PID_OFFSET,
        EXIT_SIGNAL_REASON_OFFSET, EXIT_SIGNAL_SIZE, IO_READY_DESCRIPTOR_OFFSET, IO_READY_SIZE,
        wire_layout_mismatch, wire_order_mismatch,
    };

    /// A payload offset as the runtime numbers it, from the start of
    /// the envelope.
    fn in_envelope(payload_offset: u64) -> usize {
        wire::TAG_HEADER_SIZE + payload_offset as usize
    }

    /// The payload offsets mirror the runtime's envelope constants by
    /// spec. This dev-dependency-only check turns drift into a test
    /// failure without coupling the compiled crate to the runtime.
    #[test]
    fn payload_offsets_match_the_runtime() {
        assert_eq!(in_envelope(IO_READY_SIZE), wire::IO_READY_BUF_SIZE);
        assert_eq!(in_envelope(0), wire::IO_READY_VARIANT_OFFSET);
        assert_eq!(
            in_envelope(IO_READY_DESCRIPTOR_OFFSET),
            wire::IO_READY_FD_OFFSET,
        );
        assert_eq!(in_envelope(EXIT_SIGNAL_SIZE), wire::EXIT_SIGNAL_BUF_SIZE);
        assert_eq!(
            in_envelope(EXIT_SIGNAL_PID_OFFSET),
            wire::EXIT_SIGNAL_PID_OFFSET,
        );
        assert_eq!(
            in_envelope(EXIT_SIGNAL_REASON_OFFSET),
            wire::EXIT_SIGNAL_REASON_OFFSET,
        );
        assert_eq!(
            in_envelope(EXIT_SIGNAL_MESSAGE_OFFSET),
            wire::EXIT_SIGNAL_MESSAGE_OFFSET,
        );
        assert_eq!(
            in_envelope(EXIT_SIGNAL_BACKTRACE_OFFSET),
            wire::EXIT_SIGNAL_BACKTRACE_OFFSET,
        );
    }

    fn variant(name: &str, tag: u8) -> IREnumVariant {
        IREnumVariant {
            name: name.to_string(),
            payload: IRVariantPayload::Unit,
            tag: IRVariantTag(tag),
        }
    }

    #[test]
    fn matching_wire_order_passes() {
        let variants = [variant("Read", 0), variant("Write", 1), variant("Error", 2)];
        assert_eq!(
            wire_order_mismatch(&variants, &["Read", "Write", "Error"]),
            None,
        );
    }

    #[test]
    fn reordered_variants_are_reported() {
        let variants = [variant("Write", 0), variant("Read", 1), variant("Error", 2)];
        let mismatch = wire_order_mismatch(&variants, &["Read", "Write", "Error"]);
        assert!(mismatch.unwrap().contains("position 0"));
    }

    #[test]
    fn added_variant_is_reported() {
        let variants = [
            variant("Read", 0),
            variant("Write", 1),
            variant("Error", 2),
            variant("Hangup", 3),
        ];
        let mismatch = wire_order_mismatch(&variants, &["Read", "Write", "Error"]);
        assert!(mismatch.unwrap().contains("wire catalog has 3"));
    }

    const FOUR_WORDS: [IRType; 4] = [IRType::Int64, IRType::Int64, IRType::Int64, IRType::Int64];

    #[test]
    fn matching_wire_layout_passes() {
        assert_eq!(wire_layout_mismatch(&FOUR_WORDS, &FOUR_WORDS), None);
    }

    #[test]
    fn narrowed_field_is_reported() {
        let fields = [IRType::Int64, IRType::Int32, IRType::Int64, IRType::Int64];
        let mismatch = wire_layout_mismatch(&fields, &FOUR_WORDS);
        assert!(mismatch.unwrap().contains("position 1"));
    }

    #[test]
    fn added_field_is_reported() {
        let fields = [
            IRType::Int64,
            IRType::Int64,
            IRType::Int64,
            IRType::Int64,
            IRType::Int64,
        ];
        let mismatch = wire_layout_mismatch(&fields, &FOUR_WORDS);
        assert!(mismatch.unwrap().contains("wire catalog has 4"));
    }
}
