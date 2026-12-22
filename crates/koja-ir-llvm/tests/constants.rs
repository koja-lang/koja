//! IR-text coverage for pooled constants. A pooled enum variant
//! materializes as a true LLVM constant, so it can sit inside a
//! constant struct and be shared by every function that reads it.
//! Both shapes failed module verification before the constant
//! emitter stopped building enum values through an alloca. A
//! cycle-broken field of a constant struct points at a static box.
//! A built constant instead gets one internal global that
//! `__koja_const_init` fills from PID 1's entry code before any user
//! code runs.

use koja_ast::util::dedent;
use koja_ir_llvm::{emit_llvm_ir, emit_script_llvm_ir};

mod common;

use common::{
    APP_NAME, assert_contains, assert_not_contains, extract_function_body, lower_program_source,
    lower_script_source,
};

#[test]
fn enum_constant_read_from_two_functions_is_one_constant() {
    let source = "
        enum Color
          Red
          Green
        end

        const DEFAULT = Color.Green

        def a() -> Color
          DEFAULT
        end

        def b() -> Color
          DEFAULT
        end

        def main() -> Int
          match a()
            Color.Green -> match b()
              Color.Green -> 0
              _ -> 1
            end
            _ -> 1
          end
        end
        ";

    let program = lower_program_source(&dedent(source));
    let ir_text = emit_llvm_ir(&program, APP_NAME).expect("emit_llvm_ir should succeed");

    assert_contains(&ir_text, "ret %TestApp.Color { [1 x i8] c\"\\01\" }");
}

#[test]
fn struct_constant_with_an_enum_field_is_a_constant_aggregate() {
    let source = "
        enum Unit
          Seconds
          Minutes
        end

        struct Span
          value: Int
          unit: Unit
        end

        const ONE_MINUTE = Span{value: 1, unit: Unit.Minutes}

        def value_of(span: Span) -> Int
          span.value
        end

        value_of(ONE_MINUTE)
        ";

    let script = lower_script_source(&dedent(source));
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    // The constant travels whole into the call, so the aggregate
    // stays visible. A direct `.value` read would fold to `i64 1`.
    assert_contains(
        &ir_text,
        "(%TestApp.Span { i64 1, %TestApp.Unit { [1 x i8] c\"\\01\" } })",
    );
}

#[test]
fn nested_constant_lowers_like_a_package_constant() {
    let source = "
        struct Span
          value: Int
          unit: Span.Unit

          enum Unit
            Seconds
            Minutes
          end

          const ZERO = Span{value: 0, unit: Span.Unit.Minutes}
        end

        struct Summary
          elapsed: Span = Span.ZERO
        end

        def value_of(span: Span) -> Int
          span.value
        end

        value_of(Summary{}.elapsed) + value_of(Span.ZERO)
        ";

    let script = lower_script_source(&dedent(source));
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    assert_contains(
        &ir_text,
        "(%TestApp.Span { i64 0, %TestApp.Span.Unit { [1 x i8] c\"\\01\" } })",
    );
}

#[test]
fn struct_constant_with_a_cycle_broken_field_points_at_an_immortal_box() {
    let source = "
        struct Node
          value: Int
          next: Option<Node>
        end

        const LEAF: Node = Node{value: 1, next: Option.None}

        def value_of(node: Node) -> Int
          node.value
        end

        value_of(LEAF)
        ";

    let script = lower_script_source(&dedent(source));
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    // The cycle pass boxes `Node.next`, so the struct stores a
    // pointer in that slot.
    assert_contains(&ir_text, "%TestApp.Node = type { i64, ptr }");
    // The box is static data. Its header holds the immortal count
    // and the size of the `Option` value.
    let box_global = ir_text
        .lines()
        .find(|line| line.starts_with("@koja_box."))
        .expect("the constant should emit a box global");
    assert_contains(
        box_global,
        "= private constant { i64, i64, %\"Global.Option_$TestApp.Node$\" } \
         { i64 -9223372036854775808, i64 24, ",
    );
    // The field holds the payload pointer, 16 bytes past the block
    // base, and the read allocates nothing.
    let user_main = extract_function_body(&ir_text, "__koja_user_main");
    assert_contains(
        user_main,
        "(%TestApp.Node { i64 1, ptr getelementptr (i8, ptr @koja_box.",
    );
    assert_not_contains(user_main, "malloc");
}

#[test]
fn built_constant_has_one_global_one_init_call_and_a_load_per_read() {
    let source = "
        const PRIMES = [2, 3, 5]

        def a() -> Int
          PRIMES.length()
        end

        def b() -> Int
          PRIMES.length()
        end

        def main() -> Int
          a() + b()
        end
        ";

    let program = lower_program_source(&dedent(source));
    let ir_text = emit_llvm_ir(&program, APP_NAME).expect("emit_llvm_ir should succeed");

    // A `List` is a `{ ptr, i64, i64 }` value in this backend.
    assert_contains(
        &ir_text,
        "@koja_const.TestApp.PRIMES = internal global { ptr, i64, i64 } zeroinitializer",
    );
    assert_eq!(
        ir_text.matches("@koja_const.TestApp.PRIMES = ").count(),
        1,
        "one global per built constant",
    );
    // No static constructor. The init runs inside PID 1, called once
    // from the process entry wrapper and nowhere else.
    assert_not_contains(&ir_text, "llvm.global_ctors");
    assert_contains(&ir_text, "define internal void @__koja_const_init()");
    let entry_wrapper = extract_function_body(&ir_text, "TestApp.TestEntry.__entry_wrapper");
    assert_contains(entry_wrapper, "call void @__koja_const_init()");
    assert_eq!(
        ir_text.matches("call void @__koja_const_init()").count(),
        1,
        "only the entry wrapper calls the init",
    );
    let init = extract_function_body(&ir_text, "__koja_const_init");
    assert!(
        init.contains("call { ptr, i64, i64 } @TestApp.PRIMES__init()")
            && init.contains("store { ptr, i64, i64 } %built, ptr @koja_const.TestApp.PRIMES"),
        "the init should call each constant's init and store its result:\n{init}",
    );
    assert_eq!(
        ir_text
            .matches("load { ptr, i64, i64 }, ptr @koja_const.TestApp.PRIMES")
            .count(),
        2,
        "each read loads the global",
    );
}

#[test]
fn init_makes_a_built_constant_immortal_before_the_store() {
    // Every process reads `TREE` and `LABEL`. The init hands each
    // value to the `$immortal$` glue of its type before the store.
    let source = "
        enum Bst
          Empty
          Node(Int, Bst, Bst)
        end

        struct Label
          text: String
        end

        impl IntLiteral for Label
          def from_int(value: Int) -> Self
            Label{text: \"id-#{value}\"}
          end
        end

        const TREE = Bst.Node(1, Bst.Empty, Bst.Empty)
        const LABEL: Label = 42

        def size(tree: Bst) -> Int
          match tree
            Bst.Empty -> 0
            Bst.Node(_, left, right) -> 1 + size(left) + size(right)
          end
        end

        size(TREE) + LABEL.text.byte_length()
        ";

    let script = lower_script_source(&dedent(source));
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    let init = extract_function_body(&ir_text, "__koja_const_init");
    for (init_call, glue_call, store) in [
        (
            "@TestApp.TREE__init()",
            "call void @\"TestApp.Bst.$immortal$\"(",
            "ptr @koja_const.TestApp.TREE",
        ),
        (
            "@TestApp.LABEL__init()",
            "call void @\"TestApp.Label.$immortal$\"(",
            "ptr @koja_const.TestApp.LABEL",
        ),
    ] {
        let built = init.find(init_call).expect("init calls the constant init");
        let glue = init.find(glue_call).expect("init calls the immortal glue");
        let stored = init.find(store).expect("init stores the value");
        assert!(
            built < glue && glue < stored,
            "the glue call sits between the init call and the store:\n{init}",
        );
    }

    // The enum glue is IR. It hands each boxed payload to the box
    // shell, which stamps the box and then walks the contents.
    let enum_glue = extract_function_body(&ir_text, "\"TestApp.Bst.$immortal$\"");
    assert_contains(
        enum_glue,
        "call void @\"Indirect_$TestApp.Bst$.$immortal$\"(",
    );
    let box_glue = extract_function_body(&ir_text, "\"Indirect_$TestApp.Bst$.$immortal$\"");
    let stamp = box_glue
        .find("call void @koja_rc_immortal(")
        .expect("the box shell stamps the box");
    let walk = box_glue
        .find("call void @\"TestApp.Bst.$immortal$\"(")
        .expect("the box shell walks the contents");
    assert!(
        stamp < walk,
        "stamp the box before the contents:\n{box_glue}"
    );
    assert_not_contains(box_glue, "koja_rc_dec");
    assert_not_contains(box_glue, "free");

    // The string shell stamps the block of the string.
    let string_glue = extract_function_body(&ir_text, "\"String.$immortal$\"");
    assert_contains(string_glue, "call void @koja_rc_immortal(");
}

#[test]
fn init_walks_the_elements_of_a_built_collection_constant() {
    // A collection buffer has no count. The shell walks the elements
    // and frees nothing.
    let source = "
        const NAMES = [\"a\", \"b\"]
        const PORTS = [\"http\": 80]

        NAMES.length() + PORTS.length()
        ";

    let script = lower_script_source(&dedent(source));
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    let init = extract_function_body(&ir_text, "__koja_const_init");
    assert_contains(init, "call void @\"List_$String$.$immortal$\"(");
    assert_contains(init, "call void @\"Map_$String.Int64$.$immortal$\"(");

    for glue in [
        "\"List_$String$.$immortal$\"",
        "\"Map_$String.Int64$.$immortal$\"",
    ] {
        let body = extract_function_body(&ir_text, glue);
        assert_contains(body, "call void @koja_rc_immortal(");
        assert_not_contains(body, "koja_rc_dec");
        assert_not_contains(body, "@free");
    }
}

#[test]
fn built_constant_that_owns_no_heap_has_no_immortal_call() {
    let source = "
        enum Shape
          Dot
          Circle(Float)
        end

        const UNIT = Shape.Circle(1.0)

        match UNIT
          Shape.Dot -> 0
          Shape.Circle(_) -> 1
        end
        ";

    let script = lower_script_source(&dedent(source));
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    let init = extract_function_body(&ir_text, "__koja_const_init");
    assert_contains(init, "@TestApp.UNIT__init()");
    assert_not_contains(init, "$immortal$");
}

#[test]
fn init_calls_inits_in_built_constant_order_from_user_main() {
    // `ALL` sorts before `BASE` but reads it, so the IR order puts
    // `BASE` first and `__koja_const_init` must follow that order.
    // The script thunk that runs as PID 1 calls it once.
    let source = "
        const ALL = [BASE]
        const BASE = [1, 2]

        ALL.length()
        ";

    let script = lower_script_source(&dedent(source));
    let ir_text =
        emit_script_llvm_ir(&script, APP_NAME).expect("emit_script_llvm_ir should succeed");

    let names: Vec<&str> = script
        .built_constant_order
        .iter()
        .map(|symbol| symbol.mangled())
        .collect();
    assert_eq!(names, ["TestApp.BASE", "TestApp.ALL"]);
    let init = extract_function_body(&ir_text, "__koja_const_init");
    let base = init
        .find("@TestApp.BASE__init()")
        .expect("init calls BASE init");
    let all = init
        .find("@TestApp.ALL__init()")
        .expect("init calls ALL init");
    assert!(base < all, "BASE must build before ALL:\n{init}");

    let user_main = extract_function_body(&ir_text, "__koja_user_main");
    assert_contains(user_main, "call void @__koja_const_init()");
    assert_eq!(
        ir_text.matches("call void @__koja_const_init()").count(),
        1,
        "only the user-main thunk calls the init",
    );
}
