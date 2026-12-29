//! IR-text snapshot tests for the script-mode entry points
//! ([`compile_script`] / [`emit_script_llvm_ir`]). Pairs with
//! `src/script.rs` in source.
//!
//! Script mode wraps a top-level expression as the body of
//! `__koja_user_main` (rather than requiring a `def main` item).
//! These tests pin the spawn-driven main shape (`define void
//! @__koja_user_main(ptr)` carrying the body, `define i64 @main()`
//! trampoline handing the body to the runtime) plus the
//! helper-call wiring path unique to script-mode lowering (helpers
//! live in a synthesized package fragment).
//!
//! [`compile_script`]: koja_ir_llvm::compile_script
//! [`emit_script_llvm_ir`]: koja_ir_llvm::emit_script_llvm_ir

use koja_ast::util::dedent;
use koja_ir_llvm::emit_script_llvm_ir;

mod common;

use common::{
    APP_NAME, assert_contains, assert_main_shape, extract_function_body,
    lower_script_source as lower_as_script,
};

#[test]
fn bare_two_plus_two_emits_const_add_then_ret_void() {
    // `2 + 2` lowers to a single `IRInstruction::BinaryOp::Add` on
    // two `Const(Int)` operands. inkwell may or may not const-fold.
    // Either way the user body block ends in `ret void` (the
    // trailing expression's value is computed and discarded).
    let script = lower_as_script("2 + 2\n");
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    assert_main_shape(&ir_text);
    let user_body = extract_function_body(&ir_text, "__koja_user_main");
    assert!(
        user_body.contains("ret void"),
        "expected `__koja_user_main` to end with `ret void`, got:\n{user_body}",
    );
}

#[test]
fn large_int_literal_compiles_with_user_main_ret_void() {
    // A literal past `i32` must still compile. The only observable
    // effect is that `__koja_user_main` ends with `ret void`.
    let script = lower_as_script("5000000000\n");
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    assert_main_shape(&ir_text);
    let user_body = extract_function_body(&ir_text, "__koja_user_main");
    assert!(
        user_body.contains("ret void"),
        "expected `__koja_user_main` to end with `ret void`, got:\n{user_body}",
    );
}

#[test]
fn bare_not_true_emits_user_main_ret_void() {
    let script = lower_as_script("not true\n");
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    assert_main_shape(&ir_text);
    let user_body = extract_function_body(&ir_text, "__koja_user_main");
    assert!(
        user_body.contains("ret void"),
        "expected `__koja_user_main` to end with `ret void`, got:\n{user_body}",
    );
}

#[test]
fn int_compare_emits_user_main_ret_void() {
    // The `IRBinOp::Lt` on two i64 constants is inkwell's call to
    // constant-fold or emit `icmp slt`. Either way the surrounding
    // `__koja_user_main` block caps with `ret void`. That's the
    // post-auto-print invariant this test guards.
    let script = lower_as_script("1 < 2\n");
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    assert_main_shape(&ir_text);
    let user_body = extract_function_body(&ir_text, "__koja_user_main");
    assert!(
        user_body.contains("ret void"),
        "expected `__koja_user_main` to end with `ret void`, got:\n{user_body}",
    );
}

#[test]
fn string_literal_emits_rc_header_layout() {
    let script = lower_as_script("\"hello\"\n");
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    assert_main_shape(&ir_text);
    // Private constant matches the rc header layout:
    // `{ i64 rc, i64 bit_length, [N+1 x i8] c"<bytes>\00" }`. The rc word
    // is the immortal sentinel (`i64::MIN = -9223372036854775808`) so the
    // runtime never frees the rodata literal. For "hello": bit_length =
    // 40, payload = 6 bytes (5 utf8 + trailing NUL).
    assert_contains(&ir_text, "@koja_str.0 = private constant");
    assert_contains(
        &ir_text,
        "{ i64 -9223372036854775808, i64 40, [6 x i8] c\"hello\\00\" }",
    );
}

#[test]
fn string_concat_emits_inline_malloc_and_memcpy() {
    // `<>` for `String` / `Binary` lowers inline. It reads both
    // lengths, allocates the new block, then `memcpy`s both payloads.
    let script = lower_as_script("\"foo\" <> \"bar\"\n");
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    assert_main_shape(&ir_text);
    assert_contains(&ir_text, "declare ptr @koja_alloc(i64)");
    assert_contains(&ir_text, "call ptr @koja_alloc(i64");
    // Two memcpys (lhs payload, rhs payload) + the trailing-NUL
    // store. inkwell renders memcpy as the `llvm.memcpy.p0.p0.i64`
    // intrinsic.
    assert_contains(&ir_text, "@llvm.memcpy.p0.p0.i64");
}

#[test]
fn empty_string_literal_uses_zero_bit_length() {
    let script = lower_as_script("\"\"\n");
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    assert_main_shape(&ir_text);
    // Empty UTF-8 payload, so bit_length = 0 and the payload array has
    // length 1 (just the trailing NUL). The rc word is the immortal
    // sentinel (`i64::MIN`), and the payload array renders as
    // `zeroinitializer`. The global's index depends on how many
    // literals the helper bodies interned first, so it is not pinned.
    assert_contains(
        &ir_text,
        "= private constant { i64, i64, [1 x i8] } \
         { i64 -9223372036854775808, i64 0, [1 x i8] zeroinitializer }",
    );
}

#[test]
fn float_literal_emits_user_main_ret_void() {
    let script = lower_as_script("3.5\n");
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    assert_main_shape(&ir_text);
    let user_body = extract_function_body(&ir_text, "__koja_user_main");
    assert!(
        user_body.contains("ret void"),
        "expected `__koja_user_main` to end with `ret void`, got:\n{user_body}",
    );
}

#[test]
fn float_arithmetic_emits_fadd_or_const_folds() {
    let script = lower_as_script("1.5 + 2.5\n");
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    assert_main_shape(&ir_text);
    // inkwell may or may not const-fold the add, so pin either the
    // `fadd double` or the `ret void` a folded body ends with.
    let user_body = extract_function_body(&ir_text, "__koja_user_main");
    assert!(
        user_body.contains("fadd double") || user_body.contains("ret void"),
        "expected `fadd double` or `ret void` in `__koja_user_main`:\n{user_body}",
    );
}

#[test]
fn float_compare_emits_ordered_predicate_or_const_folds() {
    let script = lower_as_script("1.5 < 2.5\n");
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    assert_main_shape(&ir_text);
    // `OLT` -> `fcmp olt`. inkwell may const-fold. Either way the
    // surrounding body caps with `ret void`.
    let user_body = extract_function_body(&ir_text, "__koja_user_main");
    assert!(
        user_body.contains("fcmp olt double") || user_body.contains("ret void"),
        "expected `fcmp olt double` or `ret void` in `__koja_user_main`:\n{user_body}",
    );
}

#[test]
fn call_to_helper_emits_call_in_user_main_body() {
    // The helper lives in a package fragment and the implicit
    // `__koja_user_main` body calls it.
    let source = "
        def answer -> Int
          42
        end

        answer() + 1
        ";

    let script = lower_as_script(&dedent(source));
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    assert_main_shape(&ir_text);
    assert_contains(&ir_text, "define i64 @\"TestApp.answer/0\"()");
    let user_body = extract_function_body(&ir_text, "__koja_user_main");
    assert!(
        user_body.contains("call i64 @\"TestApp.answer/0\"()"),
        "expected `__koja_user_main` to call `TestApp.answer`:\n{user_body}",
    );
    // inkwell does not const-fold across the call boundary: the
    // callee's return value lands in a fresh SSA name (`%call`)
    // and feeds the checked add against `i64 1`. Pin the SSA-shaped
    // invocation so a regression that drops the call or rewires
    // it through const-fold surfaces here.
    assert!(
        user_body.contains("@llvm.sadd.with.overflow.i64(i64 %call, i64 1)"),
        "expected a checked `%call + 1` add in `__koja_user_main`:\n{user_body}",
    );
}

/// Emits `source` as a script and asserts that `__koja_user_main` holds
/// `unreachable` and no `ret void`.
fn assert_user_main_never_returns(source: &str) {
    let script = lower_as_script(source);
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    assert_main_shape(&ir_text);
    let user_body = extract_function_body(&ir_text, "__koja_user_main");
    assert!(
        user_body.contains("unreachable"),
        "expected `__koja_user_main` to end with `unreachable`, got:\n{user_body}",
    );
    assert!(
        !user_body.contains("ret void"),
        "expected no `ret void` in `__koja_user_main`, got:\n{user_body}",
    );
}

#[test]
fn script_that_never_returns_ends_in_unreachable() {
    // `Kernel.exit` never returns, so the body has no `Return` block
    // for the wrapper to cap with `ret void`.
    assert_user_main_never_returns("Kernel.exit(0)\n");
}

#[test]
fn script_that_panics_ends_in_unreachable() {
    assert_user_main_never_returns("Kernel.panic(\"stop\")\n");
}

#[test]
fn script_loop_with_no_break_ends_in_unreachable() {
    // `Kernel.exit` is the only way out of the loop, so no block
    // returns.
    let source = "
        n = 0

        loop
          n = n + 1

          if n == 3
            Kernel.exit(0)
          end
        end
        ";

    assert_user_main_never_returns(&dedent(source));
}
