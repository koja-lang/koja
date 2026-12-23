//! Coverage for `@extern "C"` lowering in `src/lower/package.rs`:
//!
//! - a bodyless `@extern "C"` decl lowers to an [`IRFunction`] with
//!   [`FunctionKind::Extern(attrs)`] carrying the AST's `link_name` /
//!   `link_lib` payloads, and zero basic blocks (the LLVM backend
//!   declares the C symbol, and eval refuses to call into them)
//! - per-function attrs survive lowering, so `@link "lib:sym"`
//!   produces both `link_lib` and `link_name` while bare
//!   `@extern "C"` produces no link metadata
//! - the program-level `link_libraries` is deduped + sorted across
//!   every `@extern "C"` function, regardless of which package or
//!   `@link "lib:sym"` shape contributed
//!
//! [`IRFunction`]: koja_ir::IRFunction
//! [`FunctionKind::Extern(attrs)`]: koja_ir::FunctionKind::Extern

use koja_ir::{FunctionKind, IRExternAttrs, IRScript, IRType};

mod common;

use common::{lower_script_source as lower, script_function};

/// Fetch the [`IRExternAttrs`] of `name`, panicking if it didn't
/// lower to [`FunctionKind::Extern`].
fn extern_attrs<'a>(script: &'a IRScript, name: &str) -> &'a IRExternAttrs {
    let function = script_function(script, name);
    let FunctionKind::Extern(attrs) = &function.kind else {
        panic!(
            "expected FunctionKind::Extern for `{name}`; got {:?}",
            function.kind,
        );
    };
    attrs
}

#[test]
fn bare_extern_c_lowers_to_function_kind_extern_with_empty_blocks() {
    let source = "
        @extern \"C\"
        def cosf(x: Float32) -> Float32
        ";

    let script = lower(source);
    let function = script_function(&script, "cosf");

    let attrs = extern_attrs(&script, "cosf");
    assert_eq!(
        attrs.link_lib, None,
        "bare @extern \"C\" carries no library"
    );
    assert_eq!(
        attrs.link_name, None,
        "bare @extern \"C\" carries no symbol override",
    );
    assert!(
        function.blocks.is_empty(),
        "extern fn body should lower to zero blocks; got {}",
        function.blocks.len(),
    );
    assert_eq!(function.return_type, IRType::Float32);
    assert_eq!(function.params.len(), 1);
    assert_eq!(function.params[0].ty, IRType::Float32);
}

#[test]
fn link_lib_only_populates_link_lib_field() {
    let source = "
        @extern \"C\"
        @link \"m\"
        def cosf(x: Float32) -> Float32
        ";

    let script = lower(source);
    let attrs = extern_attrs(&script, "cosf");
    assert_eq!(attrs.link_lib.as_deref(), Some("m"));
    assert_eq!(attrs.link_name, None);
}

#[test]
fn link_lib_with_symbol_alias_populates_both_fields() {
    let source = "
        @extern \"C\"
        @link \"m:cos\"
        def cosf(x: Float32) -> Float32
        ";

    let script = lower(source);
    let attrs = extern_attrs(&script, "cosf");
    assert_eq!(attrs.link_lib.as_deref(), Some("m"));
    assert_eq!(attrs.link_name.as_deref(), Some("cos"));
}

#[test]
fn link_libraries_are_deduped_and_sorted() {
    // `crypto` referenced twice (with two different aliases) should
    // collapse into a single `-lcrypto`. `m` and `crypto` should
    // surface in lexical order.
    let source = "
        @extern \"C\"
        @link \"m:cos\"
        def cosf(x: Float32) -> Float32

        @extern \"C\"
        @link \"crypto:SHA256_Init\"
        def sha_init(ctx: CPtr<UInt8>) -> Int32

        @extern \"C\"
        @link \"crypto:SHA256_Update\"
        def sha_update(ctx: CPtr<UInt8>) -> Int32

        @extern \"C\"
        def unlibbed(x: Int32) -> Int32
        ";

    let script = lower(source);
    assert_eq!(
        script.link_libraries,
        vec!["crypto".to_string(), "m".to_string()],
        "expected sorted, deduped libraries; bare @extern \"C\" with no @link contributes nothing",
    );
}

#[test]
fn link_libraries_empty_without_any_extern_c() {
    let source = "
        def helper -> Int
          1
        end

        helper()
        ";

    let script = lower(source);
    assert!(
        script.link_libraries.is_empty(),
        "no @extern \"C\" decls should leave link_libraries empty; got {:?}",
        script.link_libraries,
    );
}

#[test]
fn extern_c_with_cptr_param_lowers_pointee_into_irtype_cptr() {
    let source = "
        @extern \"C\"
        @link \"c\"
        def malloc(size: UInt64) -> CPtr<UInt8>
        ";

    let script = lower(source);
    let function = script_function(&script, "malloc");
    assert_eq!(function.params.len(), 1);
    assert_eq!(function.params[0].ty, IRType::UInt64);
    assert_eq!(
        function.return_type,
        IRType::CPtr(Box::new(IRType::UInt8)),
        "CPtr<UInt8> should lower to IRType::CPtr carrying the pointee",
    );
}

#[test]
fn last_link_wins_across_multiple_link_annotations() {
    // `@link "a:foo"` then `@link "b:bar"`: the second should win
    // for both fields (pins the AST `AnnotationKind::Link`
    // walk in `IRExternAttrs::from_annotations`).
    let source = "
        @extern \"C\"
        @link \"a:foo\"
        @link \"b:bar\"
        def handle -> Int32
        ";

    let script = lower(source);
    let attrs = extern_attrs(&script, "handle");
    assert_eq!(attrs.link_lib.as_deref(), Some("b"));
    assert_eq!(attrs.link_name.as_deref(), Some("bar"));
    assert_eq!(script.link_libraries, vec!["b".to_string()]);
}
