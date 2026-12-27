//! Coverage for closure runtime in the eval interpreter.
//!
//! Pins runtime behavior across the two dispatch shapes the lower
//! pass emits (direct user closures and named-fn-as-value adapters),
//! including capture lifetimes, env indexing through
//! [`koja_ir::IRInstruction::LoadCapture`], higher-order
//! parameter passing, and heap-typed captures whose outer slot is
//! moved into the env.

use koja_ast::util::dedent;
use koja_ir_eval::Value;

mod common;

use common::evaluate_script as evaluate;

#[test]
fn captureless_block_closure_invokes_through_local_call() {
    let source = "
        f = fn (x: Int) ->
          x + 1
        end
        f.apply(41)
        ";
    assert_eq!(evaluate(&dedent(source)).unwrap(), Value::Int(42));
}

#[test]
fn block_closure_with_int_capture_reads_through_load_capture() {
    let source = "
        y = 10
        f = fn (x: Int) ->
          x + y
        end
        f.apply(5)
        ";
    assert_eq!(evaluate(&dedent(source)).unwrap(), Value::Int(15));
}

#[test]
fn closure_capturing_two_locals_indexes_env_in_declaration_order() {
    let source = "
        a = 100
        b = 20
        f = fn (x: Int) ->
          a + b + x
        end
        f.apply(3)
        ";
    assert_eq!(evaluate(&dedent(source)).unwrap(), Value::Int(123));
}

#[test]
fn closure_invoked_twice_reuses_environment() {
    let source = "
        y = 7
        f = fn (x: Int) ->
          x + y
        end
        f.apply(1) + f.apply(2)
        ";
    assert_eq!(evaluate(&dedent(source)).unwrap(), Value::Int(17));
}

#[test]
fn heap_typed_capture_routes_through_env_and_runs_inside_body() {
    // The closure captures heap-typed `s`, copied into the env via a
    // LocalRead of the outer slot (value semantics). The body reads
    // `s` via LoadCapture and passes it to `length`, exercising the
    // env-allocation + capture-lookup contract end to end without
    // needing a real intrinsic.
    let source = "
        def length(_s: String) -> Int
          3
        end

        s = \"hi\" <> \"there\"
        f = fn (n: Int) ->
          length(s) + n
        end
        f.apply(10)
        ";
    assert_eq!(evaluate(&dedent(source)).unwrap(), Value::Int(13));
}

#[test]
fn heap_capture_is_independent_and_survives_repeated_invocation() {
    // The capture-acquire lowering clones the heap-typed `s` into the
    // env, so the env owns its own copy: invoking the closure twice
    // and using `s` again afterward must all see the same value
    // (eval reclaims via its host GC, but the value-semantics shape
    // must match the LLVM backend's rc path).
    let source = "
        def length(_s: String) -> Int
          5
        end

        s = \"hello\"
        f = fn (n: Int) ->
          length(s) + n
        end
        a = f.apply(1)
        b = f.apply(2)
        a + b + length(s)
        ";
    assert_eq!(evaluate(&dedent(source)).unwrap(), Value::Int(18));
}

#[test]
fn fn_as_value_adapter_dispatches_through_make_closure() {
    let source = "
        def add(x: Int, y: Int) -> Int
          x + y
        end

        def apply(f: (Int, Int -> Int), x: Int, y: Int) -> Int
          f.apply(x, y)
        end

        apply(&add/2, 40, 2)
        ";
    assert_eq!(evaluate(&dedent(source)).unwrap(), Value::Int(42));
}

#[test]
fn higher_order_function_invokes_user_closure_through_param_slot() {
    let source = "
        def apply(f: (Int -> Int), x: Int) -> Int
          f.apply(x)
        end

        y = 10
        g = fn (x: Int) ->
          x + y
        end
        apply(g, 5)
        ";
    assert_eq!(evaluate(&dedent(source)).unwrap(), Value::Int(15));
}

#[test]
fn short_closure_form_runs_with_capture() {
    let source = "
        def apply(f: (Int -> Int), x: Int) -> Int
          f.apply(x)
        end

        y = 3
        apply(x -> x * y, 14)
        ";
    assert_eq!(evaluate(&dedent(source)).unwrap(), Value::Int(42));
}

#[test]
fn cross_package_function_value_invokes_through_local() {
    let dep = "
        def double(x: Int) -> Int
          x * 2
        end
        ";
    let script = "
        f = &Dep.double/1
        f.apply(21)
        ";
    let value = common::evaluate_script_with_dep("Dep", &dedent(dep), &dedent(script))
        .expect("cross-package function value should evaluate");
    assert_eq!(value, Value::Int(42));
}

#[test]
fn closure_value_renders_through_display() {
    // A closure can be returned from a function. Its Display impl
    // must surface a recognizable shape so the REPL and Debug
    // rendering produce human-readable output for closure values.
    // Captures render inline. The body symbol stays mangled (matches
    // the LLVM backend's expected stdout).
    let source = "
        y = 7
        fn (x: Int) ->
          x + y
        end
        ";
    let value = evaluate(&dedent(source)).unwrap();
    let rendered = format!("{value}");
    assert!(
        rendered.starts_with("<closure "),
        "closure Display should be `<closure ...>`, got `{rendered}`",
    );
    assert!(
        rendered.contains("env=[7]"),
        "single Int capture should render as `env=[7]`, got `{rendered}`",
    );
}

#[test]
fn closure_equality_compares_body_then_captures() {
    // Same site with equal captures is `true`, same site with
    // different captures runs the `$eq_env$` glue and is `false`,
    // and two textually identical lambdas at different sites never
    // compare equal.
    let source = "
        def make(n: Int) -> (Int -> Int)
          adder = fn (x: Int) ->
            x + n
          end
          adder
        end

        a = make(1)
        b = make(1)
        c = make(2)
        d = fn (x: Int) ->
          x + 1
        end
        e = fn (x: Int) ->
          x + 1
        end
        \"#{a == b} #{a == c} #{d == e} #{d == d}\"
        ";
    assert_eq!(evaluate_string(source), "true false false true");
}

#[test]
fn named_function_references_compare_by_definition() {
    let source = "
        def double(x: Int) -> Int
          x * 2
        end

        def triple(x: Int) -> Int
          x * 3
        end

        \"#{&double/1 == &double/1} #{&double/1 == &triple/1}\"
        ";
    assert_eq!(evaluate_string(source), "true false");
}

fn evaluate_string(source: &str) -> String {
    let value = evaluate(&dedent(source)).unwrap();
    let Value::String(bytes) = value else {
        panic!("expected Value::String, got {value:?}");
    };
    String::from_utf8(bytes.to_vec()).unwrap()
}
