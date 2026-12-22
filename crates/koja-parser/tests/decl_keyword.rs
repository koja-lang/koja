//! Coverage for the keyword that declares a function.
//!
//! Pins:
//! - `def` at each site that declares a function (package level,
//!   `struct`, `enum`, `builtin`, `impl`, `extend`, `protocol`, and
//!   the top level of a script)
//! - `priv def` and `@annotation def`
//! - a signature with no body before a sibling declaration
//! - the old `fn` spelling declares the same functions at each site
//! - `def` is a reserved word and does not start a closure
//!
//! Each source here uses `def`. [`assert_declares`] also parses the
//! source with `fn` in place of `def`.

use koja_ast::ast::{File, Function, ImplMember, Item, Visibility};

mod common;

use common::{
    assert_message_contains, parse_clean, parse_clean_script, parse_failing_script,
    parse_failing_with,
};

/// Name, visibility, and body presence of one declared function.
type Shape = (String, Visibility, bool);

const PUBLIC: Visibility = Visibility::Public;
const PRIVATE: Visibility = Visibility::Private;

fn function_shape(function: &Function) -> Shape {
    (
        function.name.text.clone(),
        function.visibility,
        function.body.is_some(),
    )
}

/// Every function that the top-level items of `file` declare, in
/// source order within each item. A protocol method has no
/// visibility of its own and reports as public.
fn declared(file: &File) -> Vec<Shape> {
    let mut shapes = Vec::new();
    for item in &file.items {
        match item {
            Item::Function(function) => shapes.push(function_shape(function)),
            Item::Struct(decl) => shapes.extend(decl.functions.iter().map(function_shape)),
            Item::Enum(decl) => shapes.extend(decl.functions.iter().map(function_shape)),
            Item::Builtin(decl) => shapes.extend(decl.functions.iter().map(function_shape)),
            Item::Impl(block) => shapes.extend(member_shapes(&block.members)),
            Item::Extend(block) => shapes.extend(member_shapes(&block.members)),
            Item::Protocol(decl) => shapes.extend(
                decl.methods
                    .iter()
                    .map(|method| (method.name.text.clone(), PUBLIC, method.body.is_some())),
            ),
            _ => {}
        }
    }
    shapes
}

fn member_shapes(members: &[ImplMember]) -> Vec<Shape> {
    members
        .iter()
        .filter_map(|member| match member {
            ImplMember::Function(function) => Some(function_shape(function)),
            ImplMember::TypeAlias(_) => None,
        })
        .collect()
}

/// The same source with the old `fn` spelling of each declaration.
fn old_spelling(source: &str) -> String {
    source.replace("def ", "fn ")
}

/// Asserts that `source` declares `expected`, and that the old `fn`
/// spelling of `source` declares the same functions.
fn assert_declares(source: &str, expected: &[(&str, Visibility, bool)]) {
    let expected: Vec<Shape> = expected
        .iter()
        .map(|(name, visibility, has_body)| (name.to_string(), *visibility, *has_body))
        .collect();
    assert_eq!(declared(&parse_clean(source)), expected, "with `def`");
    assert_eq!(
        declared(&parse_clean(&old_spelling(source))),
        expected,
        "with `fn`"
    );
}

#[test]
fn package_function() {
    assert_declares(
        "
        def add(a: Int, b: Int) -> Int
          a + b
        end

        priv def helper -> Int ! String
          1
        end

        def empty
        end
        ",
        &[
            ("add", PUBLIC, true),
            ("helper", PRIVATE, true),
            ("empty", PUBLIC, true),
        ],
    );
}

#[test]
fn struct_body() {
    assert_declares(
        "
        struct Point
          x: Int

          def new(x: Int) -> Point
            Point{x: x}
          end

          priv def double(self) -> Int
            self.x * 2
          end
        end
        ",
        &[("new", PUBLIC, true), ("double", PRIVATE, true)],
    );
}

#[test]
fn enum_body_after_variants() {
    assert_declares(
        "
        enum Color
          Red
          Green

          def name(self) -> String
            \"color\"
          end
        end
        ",
        &[("name", PUBLIC, true)],
    );
}

#[test]
fn builtin_body() {
    assert_declares(
        "
        builtin Int
          @intrinsic
          def abs(self) -> Int

          priv def helper(self) -> Int
            self
          end
        end
        ",
        &[("abs", PUBLIC, false), ("helper", PRIVATE, true)],
    );
}

#[test]
fn impl_and_extend_bodies() {
    assert_declares(
        "
        impl Display for Point
          def to_string(self) -> String
            \"p\"
          end
        end

        extend Point
          def double(self) -> Point
            self
          end

          priv def half(self) -> Point
            self
          end
        end
        ",
        &[
            ("to_string", PUBLIC, true),
            ("double", PUBLIC, true),
            ("half", PRIVATE, true),
        ],
    );
}

#[test]
fn protocol_methods() {
    assert_declares(
        "
        protocol Shape
          def area(self) -> Float
          def name(self) -> String
            \"shape\"
          end
          @deprecated \"use area\"
          def size(self) -> Float
        end
        ",
        &[
            ("area", PUBLIC, false),
            ("name", PUBLIC, true),
            ("size", PUBLIC, false),
        ],
    );
}

#[test]
fn signature_with_no_body_before_a_sibling() {
    assert_declares(
        "
        struct FFI
          @extern \"C\"
          def abs(x: Int32) -> Int32

          @extern \"C\"
          priv def labs(x: Int64) -> Int64

          def twice(x: Int32) -> Int32
            x * 2
          end
        end
        ",
        &[
            ("abs", PUBLIC, false),
            ("labs", PRIVATE, false),
            ("twice", PUBLIC, true),
        ],
    );
}

#[test]
fn both_spellings_in_one_file() {
    let file = parse_clean(
        "
        def first -> Int
          1
        end

        priv fn second -> Int
          2
        end

        protocol Shape
          fn area(self) -> Float
          def name(self) -> String
        end
        ",
    );
    assert_eq!(
        declared(&file),
        vec![
            ("first".to_string(), PUBLIC, true),
            ("second".to_string(), PRIVATE, true),
            ("area".to_string(), PUBLIC, false),
            ("name".to_string(), PUBLIC, false),
        ],
    );
}

#[test]
fn script_top_level() {
    let source = "def helper -> Int\n  2\nend\nhelper() + 1\n";
    for source in [source.to_string(), old_spelling(source)] {
        let file = parse_clean_script(&source);
        assert_eq!(
            declared(&file),
            vec![("helper".to_string(), PUBLIC, true)],
            "source:\n{source}",
        );
        let body = file.body.as_ref().expect("the script has one statement");
        assert_eq!(body.len(), 1, "source:\n{source}");
    }
}

#[test]
fn def_is_a_reserved_word() {
    let result = parse_failing_script("def = 1\n");
    assert_message_contains(&result, "expected identifier");
}

#[test]
fn def_does_not_start_a_closure() {
    parse_failing_with(
        "
        def run(xs: List<Int>) -> List<Int>
          xs.map(def (x: Int) -> Int x + 1 end)
        end
        ",
        &["keyword `def`"],
    );
}
