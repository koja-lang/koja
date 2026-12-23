//! IR-text snapshot tests for `@intrinsic` body emission in
//! `src/intrinsics/`, driven against the real stdlib declarations
//! (no fixture decls). Pins the LLVM-side dispatch contract:
//!
//! - the raw socket intrinsics from the real `Net` package emit
//!   bodies that call the `koja_socket_*` runtime helpers without
//!   materializing domain address structs
//! - the spawn-driven main trampoline lands `ret i64 0` after the
//!   user body completes, regardless of the trailing expression's
//!   value (scripts always exit 0 on normal completion)
//! - the hashtable intrinsics resolve `hash` / `equals?` by symbol
//!   for every key type the `Hash & Equality` bound admits (union,
//!   enum, conditional impl on a generic struct), not only
//!   primitives and concrete structs
//!
//! Byte-for-byte stdout coverage lives in the lang golden suite.
//! Here we pin the static IR shape.

use koja_ast::util::dedent;
use koja_ir::IRScript;
use koja_ir_llvm::emit_script_llvm_ir;

mod common;

use common::{assert_contains, extract_function_body};

const APP_NAME: &str = "intrinsics_test";

fn lower_as_script(source: &str) -> IRScript {
    common::lower_script_source(&dedent(source))
}

#[test]
fn socket_intrinsics_emit_only_raw_result_shapes() {
    // Any script body works. The qualified bundle lowers the whole
    // `Net` package, so the raw socket intrinsics emit regardless
    // of reachability.
    let script = common::lower_script_source_qualified("1");
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    let recv_from_body = extract_function_body(&ir_text, "Net.Socket.recv_from_raw/2");
    let resolve_body = extract_function_body(&ir_text, "Net.Socket.resolve_raw/1");
    assert_contains(recv_from_body, "call i64 @koja_socket_recv_from(");
    assert_contains(resolve_body, "call i64 @koja_socket_resolve(");
    for body in [recv_from_body, resolve_body] {
        assert!(
            !body.contains("IPAddress") && !body.contains("Socket.Address"),
            "socket intrinsic IR must not materialize domain address structs:\n{body}",
        );
    }
}

#[test]
fn string_next_emits_utf8_runtime_call_and_option_branches() {
    let source = "
        \"é\".next(0)
        ";

    let script = lower_as_script(source);
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    assert_contains(&ir_text, "call ptr @koja_string_next(");
    assert_contains(&ir_text, "with_character");
    assert_contains(&ir_text, "with_next");
}

#[test]
fn map_next_emits_bucket_cursor_scan() {
    let source = "
        map: Map<String, Int> = [\"key\": 1]
        map.next(0)
        ";

    let script = lower_as_script(source);
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    assert_contains(&ir_text, "cursor.state");
    assert_contains(&ir_text, "cursor.occupied");
    assert_contains(&ir_text, "cursor.result_next");
}

#[test]
fn set_next_emits_bucket_cursor_scan() {
    let source = "
        set: Set<String> = [\"item\"]
        set.next(0)
        ";

    let script = lower_as_script(source);
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    assert_contains(&ir_text, "cursor.state");
    assert_contains(&ir_text, "cursor.occupied");
    assert_contains(&ir_text, "cursor.result_next");
}

#[test]
fn map_remove_shifts_entries_back() {
    let source = "
        map: Map<String, Int> = [\"key\": 1]
        map.remove(\"key\")
        ";

    let script = lower_as_script(source);
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    assert_contains(&ir_text, "shift_scan");
    assert_contains(&ir_text, "shift_move");
    assert_contains(&ir_text, "hole_state_ptr");
}

#[test]
fn set_remove_shifts_entries_back() {
    let source = "
        set: Set<String> = [\"item\"]
        set.remove(\"item\")
        ";

    let script = lower_as_script(source);
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    assert_contains(&ir_text, "shift_scan");
    assert_contains(&ir_text, "shift_move");
    assert_contains(&ir_text, "hole_state_ptr");
}

#[test]
fn user_main_runs_stdout_call_then_returns_void() {
    // The script body is a `Unit`-typed `IO.puts(...)` call.
    // `__koja_user_main` is the spawn thunk carrying the user body.
    // It should invoke `Global.IO.puts` and cap with `ret void`. The
    // trampoline `@main` separately holds `ret i64 0` and never
    // writes to stdout itself.
    let script = lower_as_script("IO.puts(\"silent\")");
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    assert_contains(&ir_text, "define i64 @main()");
    assert_contains(&ir_text, "ret i64 0");

    let user_main_body = extract_function_body(&ir_text, "__koja_user_main");
    assert!(
        user_main_body.contains("call void @\"Global.IO.puts/1\"(ptr"),
        "expected `__koja_user_main` to call `Global.IO.puts`; got:\n{user_main_body}",
    );
    assert!(
        user_main_body.contains("ret void"),
        "expected `__koja_user_main` to end with `ret void`; got:\n{user_main_body}",
    );

    let trampoline_body = extract_function_body(&ir_text, "main");
    assert!(
        !trampoline_body.contains("Global.IO.puts"),
        "expected `@main` trampoline not to write to stdout directly; got:\n{trampoline_body}",
    );
}

#[test]
fn log_configure_hands_the_runtime_both_payload_shims() {
    // `Log.Config` owns a list of closures, so the runtime needs a drop
    // shim to release a stored configuration and a copy shim to clone
    // it into a child at `spawn` and back out on `LogRuntime.config`.
    // The copy shim is the by-pointer analog of `$envdrop$`: load the
    // value, route it through `$deep_copy$`, store it back in place.
    let source = "
        handler = fn (record: Log.Record) -> Result<(), Log.Error> Result.Ok(()) end
        Log.configure(Log.Config{handlers: [handler]})
        ";

    let script = lower_as_script(source);
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    let configure_body = extract_function_body(&ir_text, "Global.LogRuntime.configure/2");
    assert_contains(
        configure_body,
        "call void @koja_rt_log_configure(ptr %log_config, i64 32, \
         ptr @\"Global.Log.Config.$envdrop$\", ptr @\"Global.Log.Config.$envcopy$\"",
    );

    let copy_shim = extract_function_body(&ir_text, "Global.Log.Config.$envcopy$");
    assert_contains(copy_shim, "load %Global.Log.Config, ptr %0");
    assert_contains(
        copy_shim,
        "call %Global.Log.Config @\"Global.Log.Config.$deep_copy$\"(%Global.Log.Config %elem)",
    );
    assert_contains(
        copy_shim,
        "store %Global.Log.Config %elem.deep_copy, ptr %0",
    );

    let config_body = extract_function_body(&ir_text, "Global.LogRuntime.config/0");
    assert_contains(config_body, "call i64 @koja_rt_log_config(ptr");
    assert_contains(config_body, "fill_some");
    assert_contains(config_body, "fill_none");
}

#[test]
fn union_key_table_calls_the_synthesized_hash_and_equals() {
    let source = "
        m: Map<Int | String, Int> = [:]
        m = m.put(1, 1)
        m.get(\"a\")
        ";

    let script = lower_as_script(source);
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    let get_body =
        extract_function_body(&ir_text, "Global.Map_$Union_Int64_or_String.Int64$.get/2");
    assert_contains(get_body, "call i64 @\"Union_Int64_or_String.hash/1\"(");
    assert_contains(get_body, "call i1 @\"Union_Int64_or_String.equals?/2\"(");
    extract_function_body(&ir_text, "Union_Int64_or_String.hash/1");
    extract_function_body(&ir_text, "Union_Int64_or_String.equals?/2");
}

#[test]
fn conditional_impl_key_table_calls_the_instantiated_hash_and_equals() {
    let source = "
        struct Pair<A, B>
          a: A
          b: B
        end

        impl Hash for Pair<A: Hash, B: Hash>
          def hash(self) -> Int
            self.a.hash().bxor(self.b.hash())
          end
        end

        impl Equality for Pair<A: Equality, B: Equality>
          def equals?(self, other: Pair<A, B>) -> Bool
            self.a == other.a and self.b == other.b
          end
        end

        m: Map<Pair<Int, String>, Int> = [:]
        m = m.put(Pair{a: 1, b: \"x\"}, 7)
        m.get(Pair{a: 1, b: \"x\"})
        ";

    let script = lower_as_script(source);
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    let get_body = extract_function_body(
        &ir_text,
        "Global.Map_$TestApp.Pair_$Int64.String$.Int64$.get/2",
    );
    assert_contains(
        get_body,
        "call i64 @\"TestApp.Pair_$Int64.String$.hash/1\"(",
    );
    assert_contains(
        get_body,
        "call i1 @\"TestApp.Pair_$Int64.String$.equals?/2\"(",
    );
}

#[test]
fn enum_key_table_calls_the_enum_hash_and_equals() {
    let source = "
        enum Color
          Red
          Green
        end

        impl Hash for Color
          def hash(self) -> Int
            match self
              Color.Red -> 1
              Color.Green -> 2
            end
          end
        end

        m: Map<Color, Int> = [:]
        m = m.put(Color.Red, 1)
        m.get(Color.Green)
        ";

    let script = lower_as_script(source);
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    let get_body = extract_function_body(&ir_text, "Global.Map_$TestApp.Color.Int64$.get/2");
    assert_contains(get_body, "call i64 @\"TestApp.Color.hash/1\"(");
    assert_contains(get_body, "call i1 @\"TestApp.Color.equals?/2\"(");
}
