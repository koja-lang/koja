use koja_ast::ast::{
    BinOp, Expr, ExprKind, ImplBlock, ImplMember, Item, Literal, Name, Statement, TypeExpr,
};
use koja_ast::identifier::Identifier;
use koja_ast::util::dedent;
use koja_parser::ParseMode;
use koja_typecheck::CheckedProgram;

mod common;

use common::{PACKAGE, check_multi_file, global_id, registry_id, typecheck_script as typecheck};

fn equality_impl<'a>(checked: &'a CheckedProgram, type_name: &str) -> Option<&'a ImplBlock> {
    let package = checked
        .packages
        .iter()
        .find(|package| package.package == PACKAGE)
        .expect("test package should be present");
    package
        .files
        .iter()
        .flat_map(|file| &file.items)
        .find_map(|item| match item {
            Item::Impl(block)
                if type_expr_head(&block.trait_expr) == Some("Equality")
                    && type_expr_head(&block.target) == Some(type_name) =>
            {
                Some(block)
            }
            _ => None,
        })
}

fn equality_body<'a>(checked: &'a CheckedProgram, type_name: &str) -> &'a Expr {
    if let Some(block) = equality_impl(checked, type_name) {
        for member in &block.members {
            let ImplMember::Function(function) = member else {
                continue;
            };
            if function.name != "equals?" {
                continue;
            }
            let body = function.body.as_ref().expect("eq should have a body");
            let Statement::Expr(expression) = &body[0] else {
                panic!("eq body should contain one expression");
            };
            return expression;
        }
    }
    panic!("no synthesized `Equality for {type_name}` impl found");
}

/// Whether the test package's `type_name` records an `Equality`
/// conformance and still registers `equals?/2`.
fn derives_equality(checked: &CheckedProgram, type_name: &str) -> bool {
    let target_id = registry_id(checked, PACKAGE, &[type_name]);
    let equality_id = global_id(checked, "Equality");
    let method = Identifier::new(PACKAGE, vec![type_name.to_string(), "equals?".to_string()]);
    let conforms = checked.registry.conforms_any(target_id, equality_id);
    let registered = checked.registry.lookup_function(&method, 2).is_some();
    assert_eq!(
        conforms, registered,
        "conformance fact and `equals?` registration must agree for `{type_name}`"
    );
    conforms
}

fn type_expr_head(type_expr: &TypeExpr) -> Option<&str> {
    match type_expr {
        TypeExpr::Generic { path, .. } | TypeExpr::Named { path, .. } => {
            path.last().map(Name::as_str)
        }
        _ => None,
    }
}

fn count_eq_calls(expression: &Expr) -> usize {
    match &expression.kind {
        ExprKind::Binary { left, right, .. } => count_eq_calls(left) + count_eq_calls(right),
        ExprKind::MethodCall { method, .. } if method == "equals?" => 1,
        _ => 0,
    }
}

#[test]
fn enum_synthesizes_one_outer_arm_per_variant() {
    let source = "
        enum Shape
          Point
          Tagged(Int)
          Labeled{name: String}
        end

        1
        ";

    let checked = typecheck(&dedent(source));
    let ExprKind::Match { arms, .. } = &equality_body(&checked, "Shape").kind else {
        panic!("Shape.eq should use an outer match");
    };
    assert_eq!(arms.len(), 3);
}

#[test]
fn generic_struct_uses_universal_equality_dispatch() {
    let source = "
        struct Pair<A, B>
          first: A
          second: B
        end

        1
        ";

    let checked = typecheck(&dedent(source));
    assert_eq!(count_eq_calls(equality_body(&checked, "Pair")), 2);
}

#[test]
fn manual_impl_in_sibling_file_suppresses_synthesis() {
    let checked = check_multi_file(
        &[
            (
                "custom.koja",
                "
                struct Custom
                  value: Int
                end
                ",
            ),
            (
                "equality.koja",
                "
                impl Equality for Custom
                  def equals?(self, other: Custom) -> Bool
                    self.value == other.value
                  end
                end
                ",
            ),
        ],
        ParseMode::File,
    )
    .expect("manual Equality impl should typecheck");

    let count = checked
        .packages
        .iter()
        .flat_map(|package| &package.files)
        .flat_map(|file| &file.items)
        .filter(|item| {
            let Item::Impl(block) = item else {
                return false;
            };
            type_expr_head(&block.trait_expr) == Some("Equality")
                && type_expr_head(&block.target) == Some("Custom")
        })
        .count();
    assert_eq!(count, 1);
}

#[test]
fn opaque_fields_collapse_to_true() {
    let source = "
        struct Handle
          pointer: CPtr<Int32>
        end

        1
        ";

    let checked = typecheck(&dedent(source));
    assert!(matches!(
        equality_body(&checked, "Handle").kind,
        ExprKind::Literal {
            value: Literal::Bool(true)
        }
    ));
}

#[test]
fn struct_fields_synthesize_conjunction() {
    let source = "
        struct Point
          x: Int
          y: Int
        end

        1
        ";

    let checked = typecheck(&dedent(source));
    let body = equality_body(&checked, "Point");
    assert!(matches!(body.kind, ExprKind::Binary { op: BinOp::And, .. }));
    assert_eq!(count_eq_calls(body), 2);
}

#[test]
fn generic_derive_is_unconditional() {
    let source = "
        struct Pair<A, B>
          first: A
          second: B
        end

        1
        ";

    let checked = typecheck(&dedent(source));
    let block = equality_impl(&checked, "Pair").expect("Pair should derive Equality");
    assert!(block.target_bounds.is_empty());
}

#[test]
fn function_fields_derive_equality() {
    let source = "
        struct Holder
          hook: fn (Int) -> Int
          n: Int
        end

        struct Optional
          hook: Option<fn (Int) -> Int>
        end

        struct Registry
          hooks: List<fn (Int) -> Int>
        end

        1
        ";

    let checked = typecheck(&dedent(source));
    assert!(derives_equality(&checked, "Holder"));
    assert!(derives_equality(&checked, "Optional"));
    assert!(derives_equality(&checked, "Registry"));
    assert_eq!(count_eq_calls(equality_body(&checked, "Holder")), 2);
}

#[test]
fn function_payload_derives_enum_equality() {
    let source = "
        enum Event
          Hook(fn (Int) -> Int)
          Nothing
        end

        1
        ";

    let checked = typecheck(&dedent(source));
    assert!(derives_equality(&checked, "Event"));
}

#[test]
fn union_field_derives_equality() {
    let source = "
        struct Cat
          name: String
        end

        struct Dog
          name: String
        end

        type Pet = Cat | Dog

        struct Owner
          pet: Pet
        end

        1
        ";

    let checked = typecheck(&dedent(source));
    assert!(derives_equality(&checked, "Owner"));
    assert_eq!(count_eq_calls(equality_body(&checked, "Owner")), 1);
}

#[test]
fn equality_on_function_holding_types_resolves_to_bool() {
    let source = "
        struct Holder
          hook: Option<fn (Int) -> Int>
        end

        def double(x: Int) -> Int
          x * 2
        end

        def same(a: Holder, b: Holder) -> Bool
          a == b
        end

        a: Option<fn (Int) -> Int> = Option.Some(&double/1)
        b: Option<fn (Int) -> Int> = Option.Some(&double/1)
        a == b
        ";

    typecheck(&dedent(source));
}

#[test]
fn conditional_protocol_method_is_unavailable_on_unmet_instantiation() {
    let source = "
        protocol Show
          def show(self) -> String
        end

        struct Box<T>
          value: T
        end

        impl Show for Box<T: Show>
          def show(self) -> String
            self.value.show()
          end
        end

        b = Box{value: 1}
        b.show()
        ";

    common::assert_script_fails_with(
        source,
        &["`TestApp.Box<Int>` does not implement `TestApp.Show`, so `show` is unavailable"],
    );
}
