//! Coverage for `extend Type ... end` blocks (inherent methods).
//!
//! Pins:
//! - bare extend on a named target
//! - generic targets (`extend Box<Int>`)
//! - dotted targets (`extend Net.TCPSocket`)
//! - `priv def` members
//! - inline `type Alias = TypeExpr` members

use koja_ast::ast::{ImplMember, TypeExpr, Visibility, name_texts};

mod common;

use common::first_extend;

#[test]
fn extend_block_parses() {
    let block = first_extend(
        "
        extend Point
          def origin() -> Point
            Point { x: 0, y: 0 }
          end
        end
        ",
    );
    assert!(matches!(block.target, TypeExpr::Named { ref path, .. } if path == &["Point"]));
    assert_eq!(block.members.len(), 1);
    assert!(matches!(block.members[0], ImplMember::Function(_)));
}

#[test]
fn extend_with_priv_fn_parses() {
    let block = first_extend(
        "
        extend Counter
          priv def helper(self) -> Int
            self.value
          end
        end
        ",
    );
    let ImplMember::Function(function) = &block.members[0] else {
        panic!("expected function member, got {:?}", block.members[0]);
    };
    assert_eq!(function.visibility, Visibility::Private);
    assert_eq!(function.name, "helper");
}

#[test]
fn extend_with_generic_target() {
    let block = first_extend(
        "
        extend Box<Int>
          def unwrap(self) -> Int
            self.inner
          end
        end
        ",
    );
    assert!(matches!(
        &block.target,
        TypeExpr::Generic { path, .. } if path == &["Box"]
    ));
}

#[test]
fn extend_with_dotted_target() {
    // Cross-package extends use the dotted form to name the target's
    // owning package: `extend Net.TCPSocket` adds methods to the
    // `TCPSocket` struct defined in the `Net` package.
    let block = first_extend(
        "
        extend Net.TCPSocket
          def read_line(self) -> String
            \"line\"
          end
        end
        ",
    );
    match &block.target {
        TypeExpr::Named { path, .. } => {
            assert_eq!(name_texts(path), ["Net", "TCPSocket"]);
        }
        other => panic!("expected dotted Named target, got {other:?}"),
    }
}

#[test]
fn extend_with_type_alias_member() {
    let block = first_extend(
        "
        extend Counter
          type Snapshot = Int

          def snapshot(self) -> Snapshot
            self.value
          end
        end
        ",
    );
    assert_eq!(block.members.len(), 2);
    assert!(matches!(block.members[0], ImplMember::TypeAlias(_)));
    assert!(matches!(block.members[1], ImplMember::Function(_)));
}
