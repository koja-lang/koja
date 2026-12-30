//! Phase 4 typecheck coverage for `spawn` / `receive` and the
//! `Global.process` surface. Pins the contract:
//!
//! - `spawn Type.start(config)` resolves to `Ref<M, R>` picked off
//!   the receiver's `impl Process<C, M, R>`. Non-`start` callees,
//!   non-method-call inner expressions, and receivers without a
//!   `Process` impl all diagnose.
//! - `receive` arms must use a `Pattern::TypedBinding` whose
//!   annotation is either a business envelope
//!   (`(M, Option<ReplyTo<R>>)`) or `Lifecycle`. Arm bodies +
//!   the `after` body join under the same lattice as `match`.
//! - `receive after timeout body end` requires `Int` for the
//!   timeout (no arrow on the `after` clause, body follows directly).
//! - The receive arm binding stamps a `LocalId` on the typed
//!   binding so IR lower can reach it.
//!
//! Fixtures typecheck against the real autoimported `Global` package,
//! including the full `process.koja` surface.

use std::path::PathBuf;

use koja_ast::ast::{ExprKind, Function, Pattern, Statement};
use koja_ast::identifier::{GlobalRegistryId, Resolution, ResolvedType};
use koja_ast::util::dedent;
use koja_parser::{ParseMode, SourceFile, parse_program};
use koja_typecheck::{CheckFailure, CheckedProgram, check_program};

mod common;

use common::{PACKAGE, diagnostic_messages, find_function, global_id, registry_id};

/// Aliases injected at the top of every fixture source so test bodies
/// can spell the nested `Process.*` types with their bare leaf names.
const PROCESS_ALIASES: &str = "\
alias Process.CallError
alias Process.Lifecycle
alias Process.Step
alias Process.StopReason
";

fn typecheck(source: &str) -> CheckedProgram {
    parse_and_check(source).unwrap_or_else(|failure| {
        panic!(
            "typecheck failed: {} diagnostic(s):\n{}",
            failure.diagnostics.len(),
            failure
                .diagnostics
                .iter()
                .map(|d| d.message.clone())
                .collect::<Vec<_>>()
                .join("\n"),
        )
    })
}

fn typecheck_fail(source: &str) -> CheckFailure {
    parse_and_check(source).expect_err("expected typecheck to fail")
}

fn parse_and_check(source: &str) -> Result<CheckedProgram, CheckFailure> {
    let mut sources = koja_stdlib::autoimport_sources();
    sources.push(SourceFile {
        package: PACKAGE.to_string(),
        path: PathBuf::from("test.koja"),
        source: format!("{PROCESS_ALIASES}{source}"),
    });
    let parsed = parse_program(sources, ParseMode::File);
    check_program(parsed)
}

fn main_fn(checked: &CheckedProgram) -> &Function {
    find_function(checked, "main")
}

fn trailing_resolution(checked: &CheckedProgram) -> ResolvedType {
    let body = main_fn(checked).body.as_deref().expect("main body");
    let trailing = body.last().expect("non-empty body");
    match trailing {
        Statement::Expr(expr) => expr.resolution.clone(),
        other => panic!("expected trailing Statement::Expr, got {other:?}"),
    }
}

/// Registry id for a nested `Global.Process.<name>` type (the cluster
/// now lives under the `Process` owner rather than at `Global` root).
fn process_id(checked: &CheckedProgram, name: &str) -> GlobalRegistryId {
    registry_id(checked, "Global", &["Process", name])
}

#[test]
fn spawn_start_resolves_to_ref_of_msg_and_reply() {
    // `Counter` implements `Process<Int, CounterMsg, Int>` so
    // `spawn Counter.start(0)` types as `Ref<CounterMsg, Int>`.
    let source = "
        enum CounterMsg
          Bump
          Reset
        end

        struct Counter
          count: Int
        end

        impl Process<Int, CounterMsg, Int> for Counter
          def start(config: Int) -> Result<Counter, StopReason>
            Result.Ok(Counter{count: config})
          end

          def handle(self, msg: CounterMsg, from: Option<ReplyTo<Int>>) -> Step<Self>
            Step.Continue(self)
          end
        end

        def main
          spawn Counter.start(0)
        end
        ";
    let checked = typecheck(&dedent(source));
    let resolved = trailing_resolution(&checked);
    let ResolvedType::Named {
        resolution: Resolution::Global(head_id),
        type_args,
    } = &resolved
    else {
        panic!("expected Ref<_, _>, got {resolved:?}");
    };
    assert_eq!(*head_id, global_id(&checked, "Ref"));
    assert_eq!(type_args.len(), 2);
    let counter_msg = match &type_args[0] {
        ResolvedType::Named {
            resolution: Resolution::Global(id),
            ..
        } => *id,
        other => panic!("expected `CounterMsg` enum, got {other:?}"),
    };
    let counter_msg_entry = checked.registry.get(counter_msg).expect("CounterMsg entry");
    assert_eq!(counter_msg_entry.identifier.last(), "CounterMsg");
    let int_id = global_id(&checked, "Int");
    let ResolvedType::Named {
        resolution: Resolution::Global(reply_id),
        ..
    } = &type_args[1]
    else {
        panic!("expected reply `Int`, got {:?}", type_args[1]);
    };
    assert_eq!(*reply_id, int_id);
}

#[test]
fn spawn_inner_must_be_method_call_to_start() {
    // `spawn 1` is a shape error, there's nothing to spawn.
    let source = "
        def main
          spawn 1
        end
        ";
    let failure = typecheck_fail(&dedent(source));
    let messages = diagnostic_messages(&failure);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("requires `Type.start(config)`")),
        "expected spawn shape diagnostic, got {messages:?}",
    );
}

#[test]
fn spawn_receiver_without_process_impl_diagnoses() {
    // `Bag` declares a `start` method but does not implement
    // `Process`, so `spawn Bag.start(config)` must be rejected.
    let source = "
        struct Bag
          n: Int
        end

        extend Bag
          def start(config: Int) -> Result<Bag, StopReason>
            Result.Ok(Bag{n: config})
          end
        end

        def main
          spawn Bag.start(0)
        end
        ";
    let failure = typecheck_fail(&dedent(source));
    let messages = diagnostic_messages(&failure);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("does not implement `Process`")),
        "expected `does not implement Process` diagnostic, got {messages:?}",
    );
}

#[test]
fn receive_business_arm_resolves_with_typed_binding() {
    // The arm pattern's typed-binding annotation is the arm subject
    // type. `(Int, Option<ReplyTo<String>>)` is a business
    // envelope. The body sees `envelope` as that type.
    let source = "
        def main -> StopReason
          receive
            envelope: (Int, Option<ReplyTo<String>>) ->
              StopReason.Normal
          end
        end
        ";
    let checked = typecheck(&dedent(source));
    let resolved = trailing_resolution(&checked);
    let ResolvedType::Named {
        resolution: Resolution::Global(id),
        ..
    } = &resolved
    else {
        panic!("expected `StopReason`, got {resolved:?}");
    };
    assert_eq!(*id, process_id(&checked, "StopReason"));

    // The bound envelope should have a `local_id` stamped on the
    // typed-binding pattern.
    let main = main_fn(&checked);
    let body = main.body.as_deref().expect("main body");
    let receive = match body.last().expect("non-empty body") {
        Statement::Expr(expr) => match &expr.kind {
            ExprKind::Receive { arms, .. } => arms,
            other => panic!("expected receive, got {other:?}"),
        },
        other => panic!("expected trailing Statement::Expr, got {other:?}"),
    };
    let arm = receive.first().expect("at least one arm");
    let Pattern::TypedBinding { local_id, .. } = &arm.pattern else {
        panic!("expected typed-binding, got {:?}", arm.pattern);
    };
    assert!(
        local_id.is_some(),
        "typed-binding `local_id` must be stamped",
    );
}

#[test]
fn receive_lifecycle_arm_resolves() {
    let source = "
        def main -> StopReason
          receive
            event: Lifecycle ->
              StopReason.Shutdown
          end
        end
        ";
    let checked = typecheck(&dedent(source));
    let resolved = trailing_resolution(&checked);
    let ResolvedType::Named {
        resolution: Resolution::Global(id),
        ..
    } = &resolved
    else {
        panic!("expected `StopReason`, got {resolved:?}");
    };
    assert_eq!(*id, process_id(&checked, "StopReason"));
}

#[test]
fn receive_typed_binding_discard_arms_resolve() {
    // `_: T` picks the envelope by its type, and resolve stamps a
    // slot that no name can reach.
    let source = "
        def main -> StopReason
          receive
            _: (Int, Option<ReplyTo<String>>) -> StopReason.Normal
            _: Lifecycle -> StopReason.Shutdown
          end
        end
        ";
    let checked = typecheck(&dedent(source));
    let body = main_fn(&checked).body.as_deref().expect("main body");
    let Some(Statement::Expr(expr)) = body.last() else {
        panic!("expected a trailing expression");
    };
    let ExprKind::Receive { arms, .. } = &expr.kind else {
        panic!("expected receive, got {:?}", expr.kind);
    };
    assert_eq!(arms.len(), 2);
    for arm in arms {
        let Pattern::TypedBinding {
            discard: true,
            local_id,
            resolved_type,
            ..
        } = &arm.pattern
        else {
            panic!("expected a discard, got {:?}", arm.pattern);
        };
        assert!(local_id.is_some(), "discard should carry a stamped LocalId");
        assert!(resolved_type.is_some());
    }
}

#[test]
fn receive_typed_binding_discard_with_unsupported_envelope_diagnoses() {
    let source = "
        def main -> StopReason
          receive
            _: Int ->
              StopReason.Normal
          end
        end
        ";
    let failure = typecheck_fail(&dedent(source));
    let messages = diagnostic_messages(&failure);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("only supports business")),
        "expected an unsupported-envelope diagnostic, got {messages:?}",
    );
}

#[test]
fn receive_arm_without_typed_binding_diagnoses() {
    // A regular `match`-style binding is not allowed in a receive
    // arm. The arm needs the type annotation to discriminate.
    let source = "
        def main -> StopReason
          receive
            x ->
              StopReason.Normal
          end
        end
        ";
    let failure = typecheck_fail(&dedent(source));
    let messages = diagnostic_messages(&failure);
    assert!(
        messages.iter().any(|m| m.contains("typed-binding pattern")),
        "expected typed-binding-required diagnostic, got {messages:?}",
    );
}

#[test]
fn receive_arm_with_unsupported_envelope_diagnoses() {
    // A typed-binding against `Int` is not a business envelope
    // (`(M, Option<ReplyTo<R>>)`), and not `Lifecycle`.
    let source = "
        def main -> StopReason
          receive
            n: Int ->
              StopReason.Normal
          end
        end
        ";
    let failure = typecheck_fail(&dedent(source));
    let messages = diagnostic_messages(&failure);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("only supports business")),
        "expected envelope shape diagnostic, got {messages:?}",
    );
}

#[test]
fn receive_arm_with_struct_envelope_diagnoses() {
    // A struct-typed envelope (the legacy pre-tuple `Pair` shape) is
    // not a business envelope either.
    let source = "
        struct Duo<A, B>
          first: A
          second: B
        end

        def main -> StopReason
          receive
            envelope: Duo<Int, Option<ReplyTo<String>>> ->
              StopReason.Normal
          end
        end
        ";
    let failure = typecheck_fail(&dedent(source));
    let messages = diagnostic_messages(&failure);
    assert!(
        messages
            .iter()
            .any(|message| message.contains("only supports business")),
        "expected tuple-envelope diagnostic, got {messages:?}",
    );
}

#[test]
fn receive_after_timeout_must_be_int() {
    let source = "
        def main -> StopReason
          receive
            event: Lifecycle -> StopReason.Shutdown
          after \"slow\"
            StopReason.Normal
          end
        end
        ";
    let failure = typecheck_fail(&dedent(source));
    let messages = diagnostic_messages(&failure);
    assert!(
        messages.iter().any(|m| m.contains("timeout must be `Int`")),
        "expected timeout-int diagnostic, got {messages:?}",
    );
}

#[test]
fn receive_arms_join_under_same_lattice_as_match() {
    // Business arm yields `StopReason`, lifecycle arm also yields
    // `StopReason`. The join is `StopReason`.
    let source = "
        def main -> StopReason
          receive
            envelope: (Int, Option<ReplyTo<Int>>) -> StopReason.Normal
            event: Lifecycle -> StopReason.Shutdown
          end
        end
        ";
    let checked = typecheck(&dedent(source));
    let resolved = trailing_resolution(&checked);
    let ResolvedType::Named {
        resolution: Resolution::Global(id),
        ..
    } = &resolved
    else {
        panic!("expected `StopReason`, got {resolved:?}");
    };
    assert_eq!(*id, process_id(&checked, "StopReason"));
}

#[test]
fn receive_with_inconsistent_arm_tails_diagnoses() {
    // Business arm yields `StopReason`, lifecycle arm yields `Int`.
    // The join must fail with the same message shape `match` uses.
    let source = "
        def main -> StopReason
          receive
            envelope: (Int, Option<ReplyTo<Int>>) -> StopReason.Normal
            event: Lifecycle -> 0
          end
        end
        ";
    let failure = typecheck_fail(&dedent(source));
    let messages = diagnostic_messages(&failure);
    assert!(
        messages.iter().any(|m| m.contains("inconsistent types")),
        "expected arm-join diagnostic, got {messages:?}",
    );
}

#[test]
fn receive_arm_that_breaks_gives_no_value() {
    // The lifecycle arm and the `after` body leave the loop, so the
    // business arm sets the type of the `receive`.
    let source = "
        def main -> StopReason
          total = 0
          loop
            step: Int = receive
              envelope: (Int, Option<ReplyTo<Int>>) -> 1
              event: Lifecycle -> break
            after 10
              break
            end
            total = total + step
          end
          StopReason.Normal
        end
        ";
    typecheck(&dedent(source));
}

#[test]
fn receive_arms_widen_into_an_expected_union() {
    // The two arms and the `after` body each yield one member of the
    // union that the local expects.
    let source = "
        def main -> StopReason
          outcome: Int | String | Bool = receive
            envelope: (Int, Option<ReplyTo<Int>>) -> 1
            event: Lifecycle -> \"stopped\"
          after 10
            false
          end
          StopReason.Normal
        end
        ";
    typecheck(&dedent(source));
}

#[test]
fn ref_call_accepts_union_member_arg() {
    // `impl Process<_, MsgA | MsgB, _>` makes `spawn`'s return
    // `Ref<MsgA | MsgB, _>`. Calling `.call(MsgA.Ping(...))` must
    // accept: the receiver's slot already pre-binds `M -> MsgA |
    // MsgB`, and the arg-driven unification of `M -> MsgA` is a
    // union-member compatibility, not a conflict.
    let source = "
        enum MsgA
          Ping(String)
        end

        enum MsgB
          Pong(Int)
        end

        struct ParentConfig
        end

        struct Parent
          count: Int
        end

        impl Process<ParentConfig, MsgA | MsgB, String> for Parent
          def start(config: ParentConfig) -> Result<Self, StopReason>
            Result.Ok(Parent{count: 0})
          end

          def handle(self, msg: MsgA | MsgB, from: Option<ReplyTo<String>>) -> Step<Self>
            Step.Continue(self)
          end
        end

        def main
          p = spawn Parent.start(ParentConfig{})
          p.call(MsgA.Ping(\"hello\"), 5000)
          p.call(MsgB.Pong(42), 5000)
        end
        ";
    // `typecheck` panics on any diagnostic. Reaching this point
    // means the union-member acceptance fired and the program
    // checked cleanly.
    let _checked = typecheck(&dedent(source));
}

#[test]
fn ref_call_rejects_non_member_arg() {
    // Negative pin: arg outside the declared union still produces
    // the operand-conflict diagnostic. The union-member relaxation
    // is one-direction-only. Random outsider types are not OK.
    let source = "
        enum MsgA
          Ping(String)
        end

        enum MsgB
          Pong(Int)
        end

        enum MsgC
          Other
        end

        struct ParentConfig
        end

        struct Parent
          count: Int
        end

        impl Process<ParentConfig, MsgA | MsgB, String> for Parent
          def start(config: ParentConfig) -> Result<Self, StopReason>
            Result.Ok(Parent{count: 0})
          end

          def handle(self, msg: MsgA | MsgB, from: Option<ReplyTo<String>>) -> Step<Self>
            Step.Continue(self)
          end
        end

        def main
          p = spawn Parent.start(ParentConfig{})
          p.call(MsgC.Other, 5000)
        end
        ";
    let failure = typecheck_fail(&dedent(source));
    let messages = diagnostic_messages(&failure);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("cannot be both") && m.contains("MsgC")),
        "expected operand-conflict diagnostic mentioning `MsgC`, got {messages:?}",
    );
}
