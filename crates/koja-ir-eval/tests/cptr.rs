//! Eval coverage for the `CPtr<T>` / `CString` family. Eval backs
//! `CPtr<T>` with a raw [`*mut u8`] so the same FFI paths the LLVM
//! backend emits run in-process: `CPtr.address` / `alloc` / `free` /
//! `null` / `null?` / `offset` / `read` / `write` route through
//! libc, and `String.to_cstring` + `CString.to_string` round-trip a
//! String through a null-terminated `malloc` copy.
//!
//! Runtime-produced block adoption is covered separately through
//! `Random.bytes`.

use koja_ast::util::dedent;
use koja_ir_eval::{RuntimeError, Value};

mod common;

use common::evaluate_script;

#[test]
fn cptr_null_returns_a_null_pointer() {
    // Type-annotated binding pins `T = UInt8` for `CPtr.null`.
    // Bidirectional inference reads it off the lhs.
    let outcome = evaluate_script(&dedent(
        r#"
        p: CPtr<UInt8> = CPtr.null()
        p.null?()
        "#,
    ))
    .expect("CPtr.null<UInt8>() should evaluate");
    assert_eq!(outcome, Value::Bool(true));
}

#[test]
fn cptr_alloc_then_free_round_trips_without_panicking() {
    // The script returns `true` if everything ran. We can't assert
    // pointer values (they're entropy-dependent), but allocating a
    // buffer and freeing it without panicking pins the libc seam.
    let outcome = evaluate_script(&dedent(
        r#"
        ptr: CPtr<UInt8> = CPtr.alloc(16)
        is_null = ptr.null?()
        ptr.free()
        not is_null
        "#,
    ))
    .expect("alloc -> null? -> free chain should evaluate cleanly");
    assert_eq!(outcome, Value::Bool(true));
}

#[test]
fn cptr_alloc_rejects_negative_count() {
    let error = evaluate_script(&dedent(
        r#"
        ptr: CPtr<UInt8> = CPtr.alloc(-1)
        ptr.null?()
        "#,
    ))
    .expect_err("negative CPtr.alloc count must panic");
    assert_eq!(
        error,
        RuntimeError::Panicked {
            message: "CPtr.alloc count cannot be negative".to_string(),
        },
    );
}

#[test]
fn cptr_to_binary_rejects_negative_length() {
    let error = evaluate_script(&dedent(
        r#"
        ptr: CPtr<UInt8> = CPtr.null()
        ptr.to_binary(-1)
        "#,
    ))
    .expect_err("negative CPtr.to_binary length must panic");
    assert_eq!(
        error,
        RuntimeError::Panicked {
            message: "CPtr.to_binary length cannot be negative".to_string(),
        },
    );
}

#[test]
fn cptr_write_then_read_round_trips_a_byte() {
    // Allocate a single-byte buffer, write a UInt8 marker, read it
    // back. Round-tripping a primitive value through a raw pointer
    // pins the `CPtr.read` / `CPtr.write` size-aware shims. The
    // write goes through a helper fn so the `byte: UInt8` arg slot
    // exercises narrow-int call-site coercion on the literal.
    let outcome = evaluate_script(&dedent(
        r#"
        def poke(p: CPtr<UInt8>, byte: UInt8)
          p.write(byte)
        end

        ptr: CPtr<UInt8> = CPtr.alloc(1)
        poke(ptr, 0x42)
        v = ptr.read()
        ptr.free()
        v
        "#,
    ))
    .expect("write -> read -> free chain should evaluate cleanly");
    assert_eq!(outcome, Value::Int(0x42));
}

#[test]
fn cptr_borrow_reads_underlying_bytes_in_statement() {
    // `CPtr.borrow` results cannot be bound, so consumption happens
    // within the borrowing statement (chained receiver position).
    let outcome = evaluate_script(&dedent(
        r#"
        bytes: Binary = <<10, 20>>
        CPtr.borrow(bytes).offset(1).read()
        "#,
    ))
    .expect("CPtr.borrow should view readable bytes");
    assert_eq!(outcome, Value::Int(20));
}

#[test]
fn cptr_copy_is_independent_and_nameable() {
    // `CPtr.copy` mallocs an owned copy. Bind it, read through it,
    // free it, and confirm the source Binary is untouched.
    let outcome = evaluate_script(&dedent(
        r#"
        bytes: Binary = <<10, 20>>
        owned = CPtr.copy(bytes)
        first = owned.read()
        owned.free()
        first == 10 and bytes.byte_size() == 2
        "#,
    ))
    .expect("CPtr.copy chain should evaluate cleanly");
    assert_eq!(outcome, Value::Bool(true));
}

#[test]
fn cptr_copy_of_empty_binary_is_null() {
    let outcome = evaluate_script(&dedent(
        r#"
        bytes: Binary = <<>>
        CPtr.copy(bytes).null?()
        "#,
    ))
    .expect("CPtr.copy of an empty Binary should evaluate");
    assert_eq!(outcome, Value::Bool(true));
}

#[test]
fn cptr_offset_steps_by_element_width_for_uint8() {
    // `UInt8`'s element size is 1, so `ptr.offset(3)` lands 3 bytes
    // past the base. Write distinct markers at each step, then
    // verify the byte at offset 3 matches what we poked there.
    // Eval reads UInt8 into `Value::Int` (no distinct narrow
    // variant), so a successful round-trip lands as `Int(40)`.
    let outcome = evaluate_script(&dedent(
        r#"
        def poke(p: CPtr<UInt8>, byte: UInt8)
          p.write(byte)
        end

        ptr: CPtr<UInt8> = CPtr.alloc(4)
        poke(ptr, 10)
        poke(ptr.offset(1), 20)
        poke(ptr.offset(2), 30)
        poke(ptr.offset(3), 40)
        v = ptr.offset(3).read()
        ptr.free()
        v
        "#,
    ))
    .expect("offset / read / write across 4 bytes should evaluate");
    assert_eq!(outcome, Value::Int(40));
}

#[test]
fn cptr_address_of_null_is_zero() {
    let outcome = evaluate_script(&dedent(
        r#"
        p: CPtr<UInt8> = CPtr.null()
        p.address()
        "#,
    ))
    .expect("CPtr.address on null should evaluate");
    assert_eq!(outcome, Value::Int(0));
}

#[test]
fn cptr_address_tracks_offset_stride() {
    // Absolute addresses are entropy-dependent, but the distance
    // between a base pointer and its `offset(3)` is exactly 3 bytes
    // for a `UInt8` pointee.
    let outcome = evaluate_script(&dedent(
        r#"
        ptr: CPtr<UInt8> = CPtr.alloc(4)
        base = ptr.address()
        stepped = ptr.offset(3).address()
        ptr.free()
        stepped - base
        "#,
    ))
    .expect("address arithmetic across offset should evaluate");
    assert_eq!(outcome, Value::Int(3));
}

#[test]
fn cptr_format_renders_null_as_hex_zero() {
    // Pins the stdlib `impl Debug for CPtr<T>` end to end. The null
    // pointer is the only address with a stable rendering.
    let outcome = evaluate_script(&dedent(
        r#"
        p: CPtr<UInt8> = CPtr.null()
        p.format()
        "#,
    ))
    .expect("CPtr.format on null should evaluate");
    assert_eq!(outcome, Value::string("CPtr(0x0)"));
}

#[test]
fn string_to_cstring_then_to_string_round_trips_utf8() {
    // `String.to_cstring` allocates a null-terminated copy and
    // wraps `(ptr, byte_len)` in a CString. `CString.to_string`
    // reads `byte_len` bytes back into a fresh String. Pin the
    // round-trip for an ASCII string (every byte is its own
    // codepoint, so byte_len == char count).
    let outcome = evaluate_script(&dedent(
        r#"
        cstr = "hello".to_cstring().unwrap()
        copy = cstr.to_string().unwrap()
        cstr.free()
        copy
        "#,
    ))
    .expect("to_cstring -> to_string -> free chain should evaluate");
    assert_eq!(outcome, Value::string("hello"));
}

#[test]
fn string_to_cstring_round_trips_multibyte_utf8() {
    // Non-ASCII codepoints take >1 byte each. `to_cstring` carries
    // byte_len, so the round-trip preserves the original payload
    // verbatim because `to_string` reads exactly byte_len bytes.
    let outcome = evaluate_script(&dedent(
        r#"
        cstr = "héllo".to_cstring().unwrap()
        copy = cstr.to_string().unwrap()
        cstr.free()
        copy
        "#,
    ))
    .expect("multibyte to_cstring -> to_string round-trip");
    assert_eq!(outcome, Value::string("héllo"));
}
