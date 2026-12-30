//! Coverage for `spawn` / `receive` lowering in
//! `src/lower/process.rs`. Pins:
//!
//! - `spawn S.start(config)` lowers to a single
//!   [`IRInstruction::Spawn`] in the host block, producing a
//!   `Ref<M, R>`-typed value, plus a synthesized
//!   [`FunctionKind::SpawnWrapper`] shim keyed by the state symbol
//!   whose IR body calls the IR-synthesized `<state>.__spawn_body`
//!   carrying the `start` -> `run` dispatch with ownership markers.
//! - `receive` lowers to a host block that ends with
//!   [`IRInstruction::Receive`] + [`IRTerminator::Unreachable`],
//!   one body block per arm carrying its lattice-coerced tail
//!   into a synthesized merge block.
//!
//! Fixtures lower against the real autoimported `Global` package,
//! including the full `process.koja` surface.

use std::path::PathBuf;

use koja_ast::identifier::Identifier;
use koja_ast::util::dedent;
use koja_ir::{
    FunctionKind, IRBasicBlock, IRFunction, IRInstruction, IRProgram, IRTerminator, IRType,
    ReceiveTag, ValueId, lower_program,
};
use koja_parser::{ParseMode, SourceFile, parse_program};
use koja_typecheck::{CheckedProgram, check_program};

mod common;

use common::{
    PACKAGE, all_instructions, block_labeled, function, stamp_diverging_statement_as_unit,
};

/// Aliases injected at the top of every fixture's `TestApp` source so
/// the test bodies (and `TEST_ENTRY_SNIPPET`) can spell the nested
/// `Process.*` types with their bare leaf names, mirroring how real
/// consumer code aliases the cluster.
const PROCESS_ALIASES: &str = "\
    alias Process.Lifecycle\n\
    alias Process.Priority\n\
    alias Process.Step\n\
    alias Process.StopReason\n\n";

/// Synthetic Process state appended by [`lower`] so fixtures that
/// only exercise spawn/receive lowering still give `lower_program`
/// a valid entry. Spells out `run` so the entry exits immediately
/// instead of inheriting the protocol's default receive loop.
const TEST_ENTRY_SNIPPET: &str = "
    struct TestEntry
    end

    impl Process<(), (), ()> for TestEntry
      def start(config: ()) -> Result<Self, StopReason>
        Result.Ok(TestEntry{})
      end

      def handle(self, msg: (), from: Option<ReplyTo<()>>) -> Step<Self>
        Step.Continue(self)
      end

      def run(self) -> StopReason
        StopReason.Normal
      end
    end
    ";

fn lower(source: &str) -> IRProgram {
    let with_entry = format!("{}\n{}", dedent(source), dedent(TEST_ENTRY_SNIPPET));
    lower_process_entry(&with_entry, "TestEntry")
}

fn lower_process_entry(source: &str, state_name: &str) -> IRProgram {
    let state = Identifier::single(PACKAGE, state_name);
    let checked = check_process_source(source);
    lower_program(&checked, &state).expect("lowering should succeed")
}

fn check_process_source(source: &str) -> CheckedProgram {
    let mut sources = koja_stdlib::autoimport_sources();
    sources.push(SourceFile {
        package: PACKAGE.to_string(),
        path: PathBuf::from("test.koja"),
        source: format!("{PROCESS_ALIASES}{}", dedent(source)),
    });
    let parsed = parse_program(sources, ParseMode::File);
    check_program(parsed).unwrap_or_else(|failure| {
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

/// `stage_process_entry` re-enqueues the concrete entry methods the
/// package pass already lowered. Re-lowering `start` would mint its
/// closure a second time and panic on duplicate registration, so
/// mono must skip already-registered concrete symbols.
#[test]
fn entry_start_with_closure_lowers_without_duplicate_registration() {
    let source = "
        struct ClosureEntry
          value: Int
        end

        impl Process<(), (), ()> for ClosureEntry
          def start(config: ()) -> Result<Self, StopReason>
            make = fn () ->
              41 + 1
            end

            Result.Ok(ClosureEntry{value: make.apply()})
          end

          def handle(self, msg: (), from: Option<ReplyTo<()>>) -> Step<Self>
            Step.Continue(self)
          end

          def run(self) -> StopReason
            StopReason.Normal
          end
        end
        ";
    let program = lower_process_entry(source, "ClosureEntry");
    assert!(
        program
            .function(&format!("{PACKAGE}.ClosureEntry.start/1__closure0"))
            .is_some(),
        "start's closure should be registered exactly once",
    );
}

/// Under value semantics, returning a heap-managed value from `block`
/// acquires it via [`IRInstruction::Clone`] before the `Return` (block
/// params and call results are borrowed until acquired). Assert the
/// terminator returns that acquired value, not the borrowed source.
fn assert_return_acquires(block: &IRBasicBlock, source: ValueId) {
    let IRTerminator::Return {
        value: Some(returned),
    } = block.terminator
    else {
        panic!(
            "expected Return with a value on block `{}`, got {:?}",
            block.label, block.terminator,
        );
    };
    let acquired = block
        .instructions
        .iter()
        .find_map(|instruction| match instruction {
            IRInstruction::Clone {
                dest, source: src, ..
            } if *src == source => Some(*dest),
            _ => None,
        })
        .unwrap_or_else(|| {
            panic!(
                "expected a Clone acquiring {source} before return on block `{}`",
                block.label,
            );
        });
    assert_eq!(
        returned, acquired,
        "Return should target the acquired (cloned) value on block `{}`",
        block.label,
    );
}

/// Assert the wrapper shim's IR body is a single call into
/// `body_mangled`, and that the body function carries the full
/// dispatch shape: the `start` call, the `Result` tag branch, the
/// `run` call, and the Clone/Drop ownership markers (the test
/// states are all-`Copy`, so elaborate leaves the markers in place
/// rather than rewriting them into glue calls).
fn assert_process_body_shape(program: &IRProgram, wrapper: &IRFunction, state_mangled: &str) {
    let body_callee = all_instructions(&wrapper.blocks)
        .find_map(|instruction| match instruction {
            IRInstruction::Call { callee, .. } => Some(callee.clone()),
            _ => None,
        })
        .expect("wrapper shim's IR body should call the process body");
    let body = program
        .function(body_callee.mangled())
        .unwrap_or_else(|| panic!("process body `{body_callee}` should be registered"));

    assert!(
        matches!(body.kind, FunctionKind::Regular),
        "process body should be a Regular function, got {:?}",
        body.kind,
    );

    let callees: Vec<&str> = all_instructions(&body.blocks)
        .filter_map(|instruction| match instruction {
            IRInstruction::Call { callee, .. } => Some(callee.mangled()),
            _ => None,
        })
        .collect();
    assert!(
        callees.contains(&format!("{state_mangled}.start/1").as_str()),
        "process body should call `{state_mangled}.start`, calls: {callees:?}",
    );
    assert!(
        callees.contains(&format!("{state_mangled}.run/1").as_str()),
        "process body should call `{state_mangled}.run`, calls: {callees:?}",
    );

    let instructions: Vec<&IRInstruction> = all_instructions(&body.blocks).collect();
    assert!(
        instructions
            .iter()
            .any(|i| matches!(i, IRInstruction::EnumTagGet { .. })),
        "process body should read the start result's tag",
    );
    assert!(
        instructions
            .iter()
            .any(|i| matches!(i, IRInstruction::Clone { .. })),
        "process body should acquire the extracted payload via a Clone marker",
    );
    assert!(
        instructions
            .iter()
            .any(|i| matches!(i, IRInstruction::DropValue { .. })),
        "process body should release the start result via a DropValue marker",
    );
    assert!(
        instructions
            .iter()
            .any(|i| matches!(i, IRInstruction::ProcessExit { .. })),
        "process body should record its exit reason via ProcessExit on the run tail",
    );
    assert!(
        body.blocks
            .iter()
            .any(|block| matches!(block.terminator, IRTerminator::CondBranch { .. })),
        "process body should branch on the Result tag",
    );
}

#[test]
fn spawn_lowers_to_spawn_instruction_plus_wrapper_fn() {
    let program = lower(
        "
        struct Counter
          count: Int
        end

        impl Process<Int, Int, Int> for Counter
          def start(config: Int) -> Result<Counter, StopReason>
            Result.Ok(Counter{count: config})
          end

          def handle(self, msg: Int, from: Option<ReplyTo<Int>>) -> Step<Counter>
            Step.Done(StopReason.Normal)
          end

          def run(self) -> StopReason
            StopReason.Normal
          end
        end

        def run -> Ref<Int, Int>
          spawn Counter.start(0)
        end

        def main
          handle = run()
        end
        ",
    );
    let run = function(&program, "run");

    let entry = block_labeled(&run.blocks, "entry");
    let spawn = entry
        .instructions
        .iter()
        .find_map(|inst| match inst {
            IRInstruction::Spawn {
                config: _,
                config_type,
                dest,
                ref_type,
                wrapper,
            } => Some((
                config_type.clone(),
                *dest,
                ref_type.clone(),
                wrapper.clone(),
            )),
            _ => None,
        })
        .expect("entry block should carry a single Spawn instruction");
    let (config_type, dest, ref_type, wrapper) = spawn;

    assert_eq!(
        config_type,
        IRType::Int64,
        "Counter's config is Int -> Spawn.config_type should be Int64",
    );
    assert!(
        ref_type.mangled().contains(".Ref"),
        "Spawn.ref_type should reference the monomorphized Ref struct \
         (got `{}`)",
        ref_type.mangled(),
    );
    assert!(
        wrapper.mangled().ends_with(".__spawn_wrapper"),
        "Spawn.wrapper should be the synthesized `__spawn_wrapper` thunk (got `{}`)",
        wrapper.mangled(),
    );
    assert_eq!(
        run.return_type,
        IRType::Struct(ref_type.clone()),
        "`run`'s return type should be the same Ref struct Spawn produces",
    );

    assert_return_acquires(entry, dest);

    let wrapper_fn = program
        .function(wrapper.mangled())
        .expect("wrapper symbol should resolve to a synthesized function");
    let wrapper_package = program
        .packages
        .iter()
        .find(|package| package.functions.contains_key(wrapper.mangled()))
        .expect("wrapper should belong to one package");
    assert_eq!(wrapper_package.package, PACKAGE);
    assert!(
        matches!(wrapper_fn.kind, FunctionKind::SpawnWrapper { .. }),
        "wrapper kind should be SpawnWrapper, got {:?}",
        wrapper_fn.kind,
    );
    assert!(
        !wrapper_fn.blocks.is_empty(),
        "spawn wrapper must carry a non-empty block list (seal invariant)",
    );
    assert_process_body_shape(&program, wrapper_fn, &format!("{PACKAGE}.Counter"));
}

#[test]
fn spawn_dedupes_wrapper_across_call_sites() {
    let program = lower(
        "
        struct Counter
          count: Int
        end

        impl Process<Int, Int, Int> for Counter
          def start(config: Int) -> Result<Counter, StopReason>
            Result.Ok(Counter{count: config})
          end

          def handle(self, msg: Int, from: Option<ReplyTo<Int>>) -> Step<Counter>
            Step.Done(StopReason.Normal)
          end

          def run(self) -> StopReason
            StopReason.Normal
          end
        end

        def first -> Ref<Int, Int>
          spawn Counter.start(1)
        end

        def second -> Ref<Int, Int>
          spawn Counter.start(2)
        end

        def main
          a = first()
          b = second()
        end
        ",
    );
    // The stdlib mints its own wrappers (`Log.Capture.start` spawns a
    // collector), so count only the fixture package.
    let wrapper_count = program
        .packages
        .iter()
        .filter(|pkg| pkg.package == PACKAGE)
        .flat_map(|pkg| pkg.functions.values())
        .filter(|f| matches!(f.kind, FunctionKind::SpawnWrapper { .. }))
        .count();
    assert_eq!(
        wrapper_count, 1,
        "two spawn sites for the same state cell should share one SpawnWrapper",
    );
}

#[test]
fn receive_lowers_to_receive_instruction_with_one_arm_per_body_block() {
    let program = lower(
        "
        def drain -> StopReason
          receive
            event: Lifecycle ->
              StopReason.Shutdown
          end
        end

        def main
          reason = drain()
        end
        ",
    );
    let loop_fn = function(&program, "drain");

    let host = loop_fn
        .blocks
        .iter()
        .find(|b| {
            b.instructions
                .iter()
                .any(|i| matches!(i, IRInstruction::Receive { .. }))
        })
        .expect("missing host block for receive");
    let receive = host
        .instructions
        .iter()
        .find_map(|inst| match inst {
            IRInstruction::Receive {
                after,
                arms,
                dest: _,
                result_type,
            } => Some((after.clone(), arms.clone(), result_type.clone())),
            _ => None,
        })
        .expect("host block should carry a Receive instruction");
    let (after, arms, _result_type) = receive;

    assert!(after.is_none(), "receive without `after` should carry None");
    assert_eq!(
        arms.len(),
        1,
        "expected one Lifecycle arm in the lowered Receive",
    );
    assert!(
        matches!(arms[0].tag, ReceiveTag::Lifecycle),
        "arm should tag as Lifecycle, got {:?}",
        arms[0].tag,
    );
    assert_eq!(
        host.terminator,
        IRTerminator::Unreachable,
        "Receive's host block must end Unreachable, dispatch always exits via arm bodies",
    );

    let arm_block_id = arms[0].body;
    assert!(
        loop_fn.blocks.iter().any(|b| b.id == arm_block_id),
        "Receive arm body block id {arm_block_id} should exist in `loop`'s CFG",
    );

    let merge = block_labeled(&loop_fn.blocks, "receive_merge");
    assert_eq!(
        merge.params.len(),
        1,
        "receive_merge should declare exactly one BlockParam for the join value",
    );
    let merge_param = merge.params[0].dest;
    // Under the owned-merge-param model, each arm acquires its tail
    // value before branching to the join, so the merge param already owns the join
    // value and the Return moves it directly. The arm here yields
    // `StopReason.Shutdown`, owned from construction, so no Clone is
    // emitted and the merge block simply returns its param.
    assert_eq!(
        merge.terminator,
        IRTerminator::Return {
            value: Some(merge_param),
        },
        "receive_merge should return its owned join param directly",
    );
}

#[test]
fn receive_with_after_lowers_timeout_value_and_after_block() {
    let program = lower(
        "
        def drain -> StopReason
          receive
            event: Lifecycle ->
              StopReason.Shutdown
          after 100
            StopReason.Normal
          end
        end

        def main
          reason = drain()
        end
        ",
    );
    let loop_fn = function(&program, "drain");

    let after = all_instructions(&loop_fn.blocks)
        .find_map(|inst| match inst {
            IRInstruction::Receive { after, .. } => after.clone(),
            _ => None,
        })
        .expect("Receive should carry an after clause");

    let after_block_exists = loop_fn.blocks.iter().any(|b| b.id == after.body);
    assert!(
        after_block_exists,
        "after.body block id {} should resolve to a CFG block",
        after.body,
    );
    // `block_labeled` panics if lowering didn't mint a `receive_after` block.
    block_labeled(&loop_fn.blocks, "receive_after");

    // Timeout value rides through a regular IRInstruction::Const-typed
    // operand into Receive. We only need to confirm Receive sees it
    // and the merge block's param ties everything back together.
    let _ = after.timeout;
    let merge = block_labeled(&loop_fn.blocks, "receive_merge");
    assert_eq!(
        merge.params.len(),
        1,
        "after-style receive merges arm + after tails into one BlockParam",
    );

    // Sanity check that the receive's host block still terminates unreachable.
    let host = loop_fn
        .blocks
        .iter()
        .find(|b| {
            b.instructions
                .iter()
                .any(|i| matches!(i, IRInstruction::Receive { .. }))
        })
        .expect("missing host block for receive");
    assert_eq!(host.terminator, IRTerminator::Unreachable);
}

#[test]
fn receive_that_no_arm_leaves_open_closes_the_body_without_the_never_type() {
    // The arm and the `after` body both return, so no edge reaches
    // `receive_merge`. The stamp hides that from lowering, which must
    // read it from the arms.
    let source = "
        def drain -> Int
          receive
            event: Lifecycle -> return 1
          after 100
            return 2
          end

          3
        end

        def main
          count = drain()
        end
        ";
    let with_entry = format!("{}\n{}", dedent(source), dedent(TEST_ENTRY_SNIPPET));
    let mut checked = check_process_source(&with_entry);
    stamp_diverging_statement_as_unit(&mut checked);
    let program = lower_program(&checked, &Identifier::single(PACKAGE, "TestEntry"))
        .expect("lowering should succeed");

    let drain = function(&program, "drain");
    assert_eq!(
        block_labeled(&drain.blocks, "receive_merge").terminator,
        IRTerminator::Unreachable,
        "a merge block that no arm reaches should end in `Unreachable`",
    );
}

#[test]
fn receive_arm_payload_local_is_declared_with_resolved_type() {
    let program = lower(
        "
        def drain -> StopReason
          receive
            event: Lifecycle ->
              StopReason.Shutdown
          end
        end

        def main
          drain()
        end
        ",
    );
    let loop_fn = function(&program, "drain");

    let receive_arm = all_instructions(&loop_fn.blocks)
        .find_map(|inst| match inst {
            IRInstruction::Receive { arms, .. } => arms.first().cloned(),
            _ => None,
        })
        .expect("missing Receive arm");
    let payload_local = receive_arm.payload_local;

    let entry = block_labeled(&loop_fn.blocks, "entry");
    let payload_decl = entry.instructions.iter().any(|inst| match inst {
        IRInstruction::LocalDecl { local, .. } => *local == payload_local,
        _ => false,
    });
    assert!(
        payload_decl,
        "receive arm payload local {payload_local} should be declared in the entry block",
    );
}

#[test]
fn receive_arm_discard_payload_local_is_declared() {
    // `_: Lifecycle` has a slot with no name, and the arm still gets
    // its payload local.
    let program = lower(
        "
        def drain -> StopReason
          receive
            _: Lifecycle ->
              StopReason.Shutdown
          end
        end

        def main
          drain()
        end
        ",
    );
    let loop_fn = function(&program, "drain");

    let receive_arm = all_instructions(&loop_fn.blocks)
        .find_map(|inst| match inst {
            IRInstruction::Receive { arms, .. } => arms.first().cloned(),
            _ => None,
        })
        .expect("missing Receive arm");
    let payload_local = receive_arm.payload_local;

    let entry = block_labeled(&loop_fn.blocks, "entry");
    let payload_decl = entry.instructions.iter().any(|inst| match inst {
        IRInstruction::LocalDecl { local, .. } => *local == payload_local,
        _ => false,
    });
    assert!(
        payload_decl,
        "receive arm payload local {payload_local} should be declared in the entry block",
    );
}

#[test]
fn process_entry_lowers_to_process_entry_wrapper() {
    let program = lower_process_entry(
        "
        struct App
        end

        enum AppMsg
          Greet
        end

        impl Process<App, AppMsg, String> for App
          def start(config: App) -> Result<Self, StopReason>
            Result.Ok(config)
          end

          def handle(self, msg: AppMsg, from: Option<ReplyTo<String>>) -> Step<Self>
            Step.Continue(self)
          end

          def run(self) -> StopReason
            StopReason.Normal
          end
        end
        ",
        "App",
    );

    let wrapper_mangled = format!("{PACKAGE}.App.__entry_wrapper");
    assert_eq!(
        program.entry_point.mangled(),
        wrapper_mangled,
        "Process-entry should stamp entry_point on the synthesized `__entry_wrapper`",
    );
    let wrapper = program
        .function(&wrapper_mangled)
        .expect("entry wrapper must be registered as a function");
    let wrapper_package = program
        .packages
        .iter()
        .find(|package| package.functions.contains_key(wrapper_mangled.as_str()))
        .expect("entry wrapper should belong to one package");
    assert_eq!(wrapper_package.package, PACKAGE);
    match &wrapper.kind {
        FunctionKind::ProcessEntryWrapper { state } => {
            assert!(
                matches!(state, IRType::Struct(symbol) if symbol.mangled() == format!("{PACKAGE}.App")),
                "ProcessEntryWrapper.state should reference the App struct",
            );
        }
        other => panic!("expected ProcessEntryWrapper, got {other:?}"),
    }
    assert_eq!(
        wrapper.return_type,
        IRType::Unit,
        "entry wrapper's IR-level return type is Unit; the LLVM emitter \
         remaps to void(i8*)",
    );
    let config_param = wrapper
        .params
        .first()
        .expect("entry wrapper must declare its config parameter");
    assert!(
        matches!(&config_param.ty, IRType::Struct(symbol) if symbol.mangled() == format!("{PACKAGE}.App")),
        "entry wrapper's config type should match the App state",
    );

    // start/run must be registered so the synthesized entry body can
    // dispatch through them.
    assert!(
        program
            .function(&format!("{PACKAGE}.App.start/1"))
            .is_some(),
        "App.start must be registered when the entry is a Process state",
    );
    assert!(
        program.function(&format!("{PACKAGE}.App.run/1")).is_some(),
        "App.run must be registered when the entry is a Process state",
    );

    assert_process_body_shape(&program, wrapper, &format!("{PACKAGE}.App"));
    let body = program
        .function(&format!("{PACKAGE}.App.__entry_body"))
        .expect("entry body must be registered under `<state>.__entry_body`");
    assert_eq!(
        body.return_type,
        IRType::Int64,
        "entry body returns the exit code for the shim to store",
    );
    let routes_through_code = all_instructions(&body.blocks).any(|instruction| {
        matches!(
            instruction,
            IRInstruction::Call { callee, .. }
                if callee.mangled() == "Global.Process.StopReason.code/1"
        )
    });
    assert!(
        routes_through_code,
        "entry body should route both arms' StopReason through `Global.Process.StopReason.code`",
    );
}
