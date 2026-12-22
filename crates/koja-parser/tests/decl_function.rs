//! Coverage for top-level `def` declarations.
//!
//! Pins:
//! - bare fn with no params, no return type, no body
//! - parameter parsing (typed param, default value, self receiver)
//! - return-type parsing, including the `-> T ! E` error channel
//! - body presence detection (empty body, normal body, bodyless for
//!   `@extern` / `@intrinsic`, bodyless before a sibling `def`)
//! - visibility (`def` is Public, `priv def` is Private)

use koja_ast::ast::{Function, ImplMember, Item, Param, TypeExpr, Visibility};

mod common;

use common::{first_extend, first_function, parse_clean, parse_failing_with};

fn nth_function(source: &str, idx: usize) -> Function {
    parse_clean(source)
        .items
        .into_iter()
        .filter_map(|item| match item {
            Item::Function(f) => Some(f),
            _ => None,
        })
        .nth(idx)
        .unwrap_or_else(|| panic!("fewer than {} functions parsed", idx + 1))
}

#[test]
fn bare_fn_no_params() {
    let f = first_function(
        "
        def run
          42
        end
        ",
    );
    assert_eq!(f.name, "run");
    assert!(f.params.is_empty());
    assert!(f.return_type.is_none());
    assert!(f.body.is_some());
    assert_eq!(f.visibility, Visibility::Public);
}

#[test]
fn fn_with_typed_params() {
    let f = first_function(
        "
        def add(a: Int, b: Int) -> Int
          a + b
        end
        ",
    );
    assert_eq!(f.params.len(), 2);
    match &f.params[0] {
        Param::Regular { name, .. } => {
            assert_eq!(name, "a");
        }
        other => panic!("expected Regular param, got {other:?}"),
    }
    assert!(matches!(f.return_type, Some(TypeExpr::Named { ref path, .. }) if path == &["Int"]));
}

#[test]
fn fn_with_default_param() {
    let f = first_function(
        "
        def greet(name: String = \"world\") -> String
          name
        end
        ",
    );
    match &f.params[0] {
        Param::Regular { default, .. } => assert!(default.is_some()),
        other => panic!("expected Regular param, got {other:?}"),
    }
}

#[test]
fn required_param_after_default_is_rejected() {
    parse_failing_with(
        "
        def greet(greeting: String = \"hello\", name: String) -> String
          greeting <> name
        end
        ",
        &["required parameters must come before default parameters"],
    );
}

#[test]
fn fn_with_self_borrow() {
    let block = first_extend(
        "
        extend Counter
          def value(self) -> Int
            self.value
          end
        end
        ",
    );
    let func = match &block.members[0] {
        ImplMember::Function(f) => f,
        other => panic!("expected function member, got {other:?}"),
    };
    match &func.params[0] {
        Param::Self_ { .. } => {}
        other => panic!("expected Self_ param, got {other:?}"),
    }
}

#[test]
fn fn_empty_body_is_some_with_no_statements() {
    let f = first_function(
        "
        def noop
        end
        ",
    );
    assert!(f.body.as_ref().is_some_and(|b| b.is_empty()));
}

#[test]
fn fn_extern_has_no_body() {
    let f = first_function(
        "
        @extern \"C\"
        def libc_abs(n: Int32) -> Int32
        ",
    );
    assert!(f.body.is_none());
    assert_eq!(f.annotations.len(), 1);
}

#[test]
fn fn_intrinsic_has_no_body() {
    let f = first_function(
        "
        @intrinsic \"List.len\"
        def list_len(items: List<Int>) -> Int
        ",
    );
    assert!(f.body.is_none());
}

#[test]
fn priv_fn_is_private() {
    let f = first_function(
        "
        priv def helper
          1
        end
        ",
    );
    assert_eq!(f.visibility, Visibility::Private);
}

#[test]
fn fn_followed_by_fn_each_has_body() {
    let src = "
        def first
          1
        end

        def second
          2
        end
        ";
    let a = nth_function(src, 0);
    let b = nth_function(src, 1);
    assert_eq!(a.name, "first");
    assert_eq!(b.name, "second");
    assert!(a.body.is_some());
    assert!(b.body.is_some());
}

#[test]
fn fn_without_bang_has_no_error_type() {
    let f = first_function(
        "
        def add(a: Int, b: Int) -> Int
          a + b
        end
        ",
    );
    assert!(f.error_type.is_none());
}

#[test]
fn fn_with_error_type() {
    let f = first_function(
        "
        def read_config(path: String) -> Config ! String
          parse(path)
        end
        ",
    );
    assert!(matches!(f.return_type, Some(TypeExpr::Named { ref path, .. }) if path == &["Config"]));
    assert!(matches!(f.error_type, Some(TypeExpr::Named { ref path, .. }) if path == &["String"]));
}

#[test]
fn fn_with_error_type_on_continuation_line() {
    // The formatter wraps a long `-> T ! E` tail with `! E` on its own
    // continuation line.
    let f = first_function(
        "
        def read_config(path: String)
          -> Config
          ! String

          parse(path)
        end
        ",
    );
    assert!(matches!(f.return_type, Some(TypeExpr::Named { ref path, .. }) if path == &["Config"]));
    assert!(matches!(f.error_type, Some(TypeExpr::Named { ref path, .. }) if path == &["String"]));
    assert_eq!(f.body.as_ref().map(Vec::len), Some(1));
}

#[test]
fn fn_with_union_error_type() {
    let f = first_function(
        "
        def fetch(url: String) -> Limits ! SocketError | ParseError
          run(url)
        end
        ",
    );
    let Some(TypeExpr::Union { ref types, .. }) = f.error_type else {
        panic!("expected union error type, got {:?}", f.error_type);
    };
    assert_eq!(types.len(), 2);
}

#[test]
fn fn_with_unit_success_and_error_type() {
    let f = first_function(
        "
        def ping(host: String) -> () ! String
          send(host)
        end
        ",
    );
    assert!(matches!(f.return_type, Some(TypeExpr::Unit { .. })));
    assert!(f.error_type.is_some());
}

#[test]
fn fn_with_bare_error_type() {
    let f = first_function(
        "
        def ping(host: String) ! String
          send(host)
        end
        ",
    );
    assert!(f.return_type.is_none());
    assert!(matches!(f.error_type, Some(TypeExpr::Named { ref path, .. }) if path == &["String"]));
}

#[test]
fn fn_without_params_with_bare_error_type() {
    let f = first_function(
        "
        def flush ! IOError
          drain()
        end
        ",
    );
    assert!(f.return_type.is_none());
    assert!(matches!(f.error_type, Some(TypeExpr::Named { ref path, .. }) if path == &["IOError"]));
}

#[test]
fn fn_with_type_parameters() {
    let f = first_function(
        "
        def identity<T>(x: T) -> T
          x
        end
        ",
    );
    assert_eq!(f.type_params.len(), 1);
    assert_eq!(f.type_params[0].name, "T");
}
