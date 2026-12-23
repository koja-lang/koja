//! Coverage for the eval-side `Bitwise` intrinsic family in
//! `src/intrinsics/bitwise.rs`. The unsigned right-shift divergence
//! is pinned at the LLVM emitter layer, where `lshr` vs `ashr` is
//! observable.

use koja_ast::util::dedent;
use koja_ir_eval::Value;

mod common;

use common::evaluate_script;

fn run_int(source: &str) -> i64 {
    match evaluate_script(&dedent(source)).unwrap() {
        Value::Int(v) => v,
        other => panic!("expected Value::Int, got {other:?}"),
    }
}

#[test]
fn int_band_returns_bitwise_and() {
    // `0b1100 & 0b1010 = 0b1000`. Binary literals exercise the
    // IR `lower/ops.rs` radix-aware parser end-to-end.
    let v = run_int("0b1100.band(0b1010)");
    assert_eq!(v, 0b1000);
}

#[test]
fn int_bor_returns_bitwise_or() {
    let v = run_int("0b1100.bor(0b0011)");
    assert_eq!(v, 0b1111);
}

#[test]
fn int_bxor_returns_bitwise_xor() {
    let v = run_int("0b1100.bxor(0b1010)");
    assert_eq!(v, 0b0110);
}

#[test]
fn int_bnot_flips_every_bit_signed() {
    // i64 NOT of 0 = -1. Eval doesn't mask to a narrower width.
    let v = run_int("0.bnot()");
    assert_eq!(v, -1);
}

#[test]
fn int_bsl_shifts_left() {
    let v = run_int("1.bsl(4)");
    assert_eq!(v, 16);
}

#[test]
fn int_bsr_signed_receiver_arithmetic_shift() {
    // Negative i64 right-shifts arithmetically. The sign bit
    // propagates, so the result stays negative. Pins the
    // signed-receiver branch of the eval dispatch.
    let v = run_int("(-8).bsr(1)");
    assert_eq!(v, -4);
}

#[test]
fn int_bsr_positive_value_matches_arithmetic_shift() {
    // Sanity: `Int.bsr` on a non-negative receiver behaves like a
    // logical shift since there's no sign bit to propagate.
    let v = run_int("16.bsr(2)");
    assert_eq!(v, 4);
}

// Narrow-width receivers: the narrow `Bitwise` impls (`UInt8` /
// `Int32` / etc.) only become reachable from a script body via the
// literal-fit coercion at sized param / return slots. Dispatching
// through a typed wrapper exercises both the recorded coercion at
// IR lower time AND the narrow-typed bitwise dispatch at eval time.
// Eval flattens every integer width to `Value::Int(i64)`, so the
// asserted result mirrors the operator's mathematical semantics.
//
// Driven through the wrapper rather than `0xFF.band(0x0F)` so the
// receiver actually flows through a `UInt8` slot instead of `Int`.

#[test]
fn uint8_band_dispatches_through_narrow_impl() {
    let v = run_int(
        "
        def band_u8(x: UInt8, y: UInt8) -> UInt8
          x.band(y)
        end

        band_u8(0xFF, 0x0F)
        ",
    );
    assert_eq!(v, 0x0F);
}

#[test]
fn int8_negative_literal_folds_through_narrow_band() {
    // `-1: Int8` flows in via the `-1` literal-fit coercion (typecheck
    // records the negation fold at the call-site span). Pinned here
    // through a narrow-typed wrapper.
    let v = run_int(
        "
        def band_i8(x: Int8, y: Int8) -> Int8
          x.band(y)
        end

        band_i8(-1, 5)
        ",
    );
    assert_eq!(v, 5);
}

#[test]
fn int32_bsl_dispatches_through_narrow_impl() {
    let v = run_int(
        "
        def shifted(x: Int32) -> Int32
          x.bsl(8)
        end

        shifted(1)
        ",
    );
    assert_eq!(v, 256);
}
