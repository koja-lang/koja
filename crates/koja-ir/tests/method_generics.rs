//! IR-lowering coverage for method-level type parameters
//! (`def map<U>(self, f: (T -> U)) -> Box<U>` etc.).
//!
//! Methods on a generic type that *only* use the type's params
//! (`def first(self) -> T` on `Pair<T, U>`) are pinned by
//! `generic_functions.rs`. This file pins the orthogonal case: a
//! method that introduces its own type parameters on top of (or
//! independent of) the receiver's. Symbol shape is
//! `<receiver-mangled>.<method>_$<method-args>$`, minted by
//! [`koja_ir::mangling::mangled_method_name`] at both the
//! call site and during monomorphization so the two agree.

mod common;

use common::{lower_script_source, mangled_function, script_function_names};

#[test]
fn method_with_own_type_param_monomorphizes_with_receiver_and_method_args() {
    let source = "
        struct Box<T>
          value: T

          def map<U>(self, f: (T -> U)) -> Box<U>
            Box{value: f.apply(self.value)}
          end
        end

        def to_string(x: Int) -> String
          \"x\"
        end

        b = Box{value: 1}
        b.map(&to_string/1)
        ";

    let script = lower_script_source(source);
    let names = script_function_names(&script);

    let mangled = "TestApp.Box_$Int64$.map/2_$String$";
    assert!(
        names.contains(&mangled.to_string()),
        "expected monomorphized method `{mangled}`; got {names:?}",
    );
    assert!(
        !names.iter().any(|n| n == "TestApp.Box.map/2"),
        "unspecialized template `TestApp.Box.map` must not appear in IRPackage.functions",
    );

    let method = mangled_function(&script, mangled);
    assert_eq!(method.symbol.mangled(), mangled);
}

#[test]
fn distinct_method_args_mint_distinct_specializations() {
    let source = "
        struct Box<T>
          value: T

          def map<U>(self, f: (T -> U)) -> Box<U>
            Box{value: f.apply(self.value)}
          end
        end

        def to_string(x: Int) -> String
          \"x\"
        end

        def double(x: Int) -> Int
          x + x
        end

        b = Box{value: 1}
        b.map(&to_string/1)
        b.map(&double/1)
        ";

    let script = lower_script_source(source);
    let names = script_function_names(&script);

    assert!(
        names.contains(&"TestApp.Box_$Int64$.map/2_$String$".to_string()),
        "expected `Box<Int>::map<String>` specialization; got {names:?}",
    );
    assert!(
        names.contains(&"TestApp.Box_$Int64$.map/2_$Int64$".to_string()),
        "expected `Box<Int>::map<Int>` specialization; got {names:?}",
    );
}

#[test]
fn method_with_no_type_params_is_unaffected_by_method_args_lookup() {
    let source = "
        struct Pair<T, U>
          a: T
          b: U

          def first(self) -> T
            self.a
          end
        end

        p = Pair{a: 1, b: \"x\"}
        p.first()
        ";

    let script = lower_script_source(source);
    let names = script_function_names(&script);

    let mangled = "TestApp.Pair_$Int64.String$.first/1";
    assert!(
        names.contains(&mangled.to_string()),
        "expected struct-level-only method specialization `{mangled}`; got {names:?}",
    );
}
