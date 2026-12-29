//! Eval's cooperative implementation of the `koja-runtime-core`
//! scheduler protocol, the second implementor after the native
//! `koja-runtime-posix` adapter. Docs here name the native counterpart
//! they mirror where one exists.
//!
//! Eval's [`Executor`] **is** the interpreter, the defining asymmetry
//! with native. A process is an `async` interpreter future owned here in
//! [`EvalExecutor`], and [`resume`](EvalExecutor::resume) polls it until
//! it next awaits (a `receive` park) or completes. Because the suspended
//! state lives inside the boxed future rather than a saved stack pointer,
//! the protocol's `Execution` and `Continuation` are both `()`. There is
//! nothing for the driver to marshal across the resume, which is exactly
//! the [`CooperativeDriver`]'s `Continuation = ()` contract.
//!
//! The run loop itself is the shared [`CooperativeDriver`]. This module
//! supplies the capabilities behind it. The running process reaches back
//! into the core table through the `RUNTIME` and `CURRENT_PID`
//! thread-locals, so `receive` and `spawn` need no parameter threading
//! through the interpreter. `spawn` requests are staged in
//! [`PENDING_SPAWNS`] and fulfilled by the executor (which holds the
//! program) right after the spawning resume.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use koja_ir::IRSymbol;
use koja_runtime_core::Context as ProcessContext;
use koja_runtime_core::span_ids::SpanIds;
use koja_runtime_core::{
    Clock, CooperativeDriver, CooperativeRuntime, CrashInfo, Executor, ExitReason, ExportQueue,
    IoPark, Lifecycle, MailPark, Message, MessageSource, Pid, Priority, ProcessState, ProcessTable,
    Readiness, SignalSource, Tag, TimerService, WaitTarget, Wake,
};

use crate::interpreter::{CallResolver, build_exit_signal_value};
use crate::reactor::EvalReactor;
use crate::value::Value;

unsafe extern "C" {
    /// The runtime's OS entropy source (`Random.int`), used once to
    /// seed the span id generator.
    fn koja_random_int(min: i64, max: i64) -> i64;
}

/// Eval's per-process execution state. The process body itself lives
/// in the executor as a future, so the table slot only carries what
/// the runtime holds on the process's behalf between resumes.
#[derive(Debug, Default)]
pub(crate) struct EvalExecution {
    /// Open span records held for the stdlib `Trace`, innermost last.
    /// The handle `Trace` holds is the index. A slot is `None` while
    /// the record is moved out for an attribute write. Mirrors native
    /// `NativeExecution.spans`.
    spans: Vec<Option<Value>>,
    /// The log configuration held for the stdlib `Log`, a clone of the
    /// spawner's at spawn and replaced by `Log.configure`. `None` until
    /// some ancestor configured. Mirrors native `NativeExecution.log`.
    log: Option<Value>,
}

/// The cooperative process table: agnostic control blocks plus
/// [`EvalExecution`], keyed against eval's typed message repr.
pub(crate) type EvalTable = ProcessTable<EvalExecution, EvalMessage>;

/// The shared runtime state for one eval run: the table plus the
/// driver's ready queue and timer service. The driver loop and the
/// per-process await points (which park / peek the mailbox and raise
/// wakes) all reach the state through clones of this bundle.
pub(crate) type EvalRuntime = CooperativeRuntime<EvalExecution, EvalMessage>;

/// A suspended process body, the interpreter's `async` call tree boxed
/// so the executor can store and re-poll it across suspensions. Borrows
/// the program for the run (`'a`), so it is not `'static`.
pub(crate) type ProcessFuture<'a> = Pin<Box<dyn Future<Output = ()> + 'a>>;

/// The fully-applied cooperative driver for eval, generic over the
/// [`CallResolver`] backing the run: an `IRProgram` in project mode, an
/// `IRScript` in script mode. Both can `spawn` processes, so the executor
/// builds children's futures off whichever resolver it holds.
pub(crate) type EvalDriver<'a, R> =
    CooperativeDriver<EvalExecutor<'a, R>, EvalReactor, EvalClock, EvalSignals>;

thread_local! {
    /// The shared state (table, ready queue, timers) for the in-flight
    /// `run_program`, installed for the duration of the run. Per-thread
    /// so parallel test runs stay isolated. Mirrors native `TABLE`, the
    /// deques, and `TIMERS`.
    static RUNTIME: RefCell<Option<EvalRuntime>> = const { RefCell::new(None) };
    /// The PID the executor is currently resuming, set around each
    /// `resume`. Mirrors native per-worker `CURRENT_PID`.
    static CURRENT_PID: Cell<Pid> = const { Cell::new(0) };
    /// Reductions the resuming process may still spend before a `YieldCheck`
    /// forces it to yield. Seeded from the PCB's budget on each resume so the
    /// per-check decrement is a plain `Cell` write, never a table borrow.
    /// Mirrors native `REDUCTIONS_LEFT`.
    static REDUCTIONS_LEFT: Cell<u32> = const { Cell::new(0) };
    /// `spawn` requests raised during a resume, drained and fulfilled by
    /// the executor before the driver claims the next process.
    static PENDING_SPAWNS: RefCell<Vec<PendingSpawn>> = const { RefCell::new(Vec::new()) };
    /// Monotonic `Ref.call` correlation-token source. Reset per run so
    /// token values stay deterministic across parallel tests. Mirrors
    /// native `koja_rt_call_token`.
    static NEXT_TOKEN: Cell<i64> = const { Cell::new(1) };
    /// Finished span records waiting for an exporter. Per run, so a
    /// test's records never leak into the next. Mirrors native
    /// `trace::EXPORTS`.
    static EXPORTS: ExportQueue<Value> = const { ExportQueue::new() };
    /// The span id generator, seeded on first use from the OS. Mirrors
    /// native `trace::SPAN_IDS`.
    static SPAN_IDS: RefCell<Option<SpanIds>> = const { RefCell::new(None) };
}

/// A staged `spawn`: the child PID is already allocated in the table (so
/// the spawning process can return a stable `Ref`), and the executor
/// builds and installs the child's future from `wrapper` + `config` right
/// after the resume that raised it.
struct PendingSpawn {
    config: Value,
    pid: Pid,
    wrapper: IRSymbol,
}

/// Clears the per-run thread-local state on drop, so a panic mid-run
/// cannot leak the installed core (test threads are reused).
pub(crate) struct RuntimeGuard;

impl Drop for RuntimeGuard {
    fn drop(&mut self) {
        RUNTIME.with(|runtime| *runtime.borrow_mut() = None);
        CURRENT_PID.with(|pid| pid.set(0));
        REDUCTIONS_LEFT.with(|remaining| remaining.set(0));
        PENDING_SPAWNS.with(|queue| queue.borrow_mut().clear());
        NEXT_TOKEN.with(|token| token.set(1));
        EXPORTS.with(|exports| while exports.pop().is_some() {});
    }
}

/// Installs `runtime` as the running runtime for the current
/// `run_program`. The returned guard restores the thread-locals when
/// dropped.
pub(crate) fn install_runtime(runtime: EvalRuntime) -> RuntimeGuard {
    RUNTIME.with(|slot| *slot.borrow_mut() = Some(runtime));
    CURRENT_PID.with(|pid| pid.set(0));
    REDUCTIONS_LEFT.with(|remaining| remaining.set(0));
    PENDING_SPAWNS.with(|queue| queue.borrow_mut().clear());
    NEXT_TOKEN.with(|token| token.set(1));
    RuntimeGuard
}

/// The PID of the process the executor is currently resuming.
pub(crate) fn current_pid() -> Pid {
    CURRENT_PID.with(Cell::get)
}

/// Mark the currently-running process `Crashed` with its rendered
/// [`CrashInfo`], so the `mark_dead_if_alive` on resume reports a crash
/// rather than the default `Normal`.
pub(crate) fn record_crash(crash_info: CrashInfo) {
    let pid = current_pid();
    with_table(|table| {
        table.set_exit_reason(pid, ExitReason::Crashed);
        table.set_crash_info(pid, crash_info);
    });
}

/// Runs `f` against the installed runtime state. Panics if no runtime is
/// installed, since `receive` / `spawn` only run inside a driven process.
fn with_runtime<T>(f: impl FnOnce(&EvalRuntime) -> T) -> T {
    RUNTIME.with(|slot| {
        let guard = slot.borrow();
        let runtime = guard
            .as_ref()
            .expect("eval runtime not installed: receive/spawn ran outside a process");
        f(runtime)
    })
}

/// Runs `f` against the installed core table.
fn with_table<T>(f: impl FnOnce(&EvalTable) -> T) -> T {
    with_runtime(|runtime| f(&runtime.core))
}

/// Pushes a wake fact onto the installed driver's ready queue. Mirrors
/// native `route_wake`.
fn push_wake(wake: Wake) {
    with_runtime(|runtime| runtime.ready.borrow_mut().push(wake));
}

/// Runs `f` against the installed timer service. Same install lifetime
/// as [`with_table`], and the two borrows are never held together.
fn with_timers<T>(f: impl FnOnce(&mut TimerService<EvalMessage>) -> T) -> T {
    with_runtime(|runtime| f(&mut runtime.timers.borrow_mut()))
}

/// Pops the next received message (system traffic before business) for
/// `pid`, or `None` when its receive queues are empty.
pub(crate) fn pop_received(pid: Pid) -> Option<EvalMessage> {
    with_table(|table| table.pop_received(pid))
}

/// Parks `pid` as `Blocked` on `target`, recording (and arming) an
/// optional wake deadline. The caller then yields ([`YieldOnce`]) so the
/// driver regains control until a delivery or the deadline promotes the
/// process. A refused park (killed mid-run) arms nothing.
fn park(pid: Pid, target: WaitTarget, deadline: Option<Instant>) {
    let parked = with_table(|table| table.try_park(pid, target, deadline));
    if parked && let Some(deadline) = deadline {
        with_timers(|timers| timers.arm_deadline(pid, deadline));
    }
}

/// Parks `pid` on its receive queues (`receive` / `receive after`).
pub(crate) fn park_receive(pid: Pid, deadline: Option<Instant>) {
    park(pid, WaitTarget::Receive, deadline);
}

/// Parks `pid` until `deadline` with no wait target (`Process.sleep`),
/// arming the wake deadline on a park. No delivery wakes the process.
pub(crate) fn park_until(pid: Pid, deadline: Instant) {
    let parked = with_table(|table| table.park_until(pid, deadline));
    if parked {
        with_timers(|timers| timers.arm_deadline(pid, deadline));
    }
}

/// Takes the reply for the in-flight call `token`, or parks `pid` on its
/// one-shot reply slot, arming the wake deadline on a park (`Ref.call`).
/// Calls are atomic, so only a reply delivery (not queued business or
/// lifecycle traffic) wakes the caller. The take maintains the
/// death-edge waiter index itself, so a callee that dies mid-park wakes
/// the caller instead of leaving it to its timeout.
pub(crate) fn take_reply_or_park(
    pid: Pid,
    token: i64,
    deadline: Option<Instant>,
    callee: Pid,
) -> MailPark<EvalMessage> {
    let park = with_table(|table| table.take_reply_or_park(pid, token, deadline, callee));
    if matches!(park, MailPark::Parked)
        && let Some(deadline) = deadline
    {
        with_timers(|timers| timers.arm_deadline(pid, deadline));
    }
    park
}

/// Disarms `pid`'s wake deadline, clearing the recorded instant and
/// cancelling the timer entry. Called on the wake paths (message
/// arrival or timeout expiry) so completed waits leave nothing behind.
pub(crate) fn clear_deadline(pid: Pid) {
    with_table(|table| table.clear_deadline(pid));
    with_timers(|timers| timers.cancel_deadline(pid));
}

/// Parks `pid` as `WaitingIO` for the reactor (`io_block`), arming an
/// optional wake deadline. The system-mail check and the park happen in
/// one table hold, so a signal can never be stranded behind the wait.
pub(crate) fn park_io(pid: Pid, deadline: Option<Instant>) -> IoPark {
    let park = with_table(|table| table.try_park_io(pid, deadline));
    if matches!(park, IoPark::Parked)
        && let Some(deadline) = deadline
    {
        with_timers(|timers| timers.arm_deadline(pid, deadline));
    }
    park
}

/// Whether a cooperative run is in flight on this thread (the driver is
/// looping over an installed core). The reactor consults this to choose
/// its `io_block` strategy: cooperative park (process mode) vs. blocking
/// the single thread on the fd (function mode, no driver).
pub(crate) fn runtime_installed() -> bool {
    RUNTIME.with(|slot| slot.borrow().is_some())
}

/// Illegal state-transition count for the installed cooperative core,
/// eval's analog of the native `koja_rt_sched_violations` oracle. Reads
/// eval's own `ProcessTable` (not the native table, which never runs
/// under eval) so the kill/park race fixtures actually exercise the
/// cooperative scheduler's transition guard.
pub(crate) fn sched_violations() -> i64 {
    with_table(|table| table.counters().violations as i64)
}

/// Live process count of the installed cooperative core
/// (`Runtime.process_count`).
pub(crate) fn process_count() -> i64 {
    with_table(|table| table.process_count() as i64)
}

/// Live process count in the state a `Process.State` wire index names
/// (`Runtime.process_count(state)`). An unknown index counts zero.
pub(crate) fn process_count_by_state(state: i64) -> i64 {
    ProcessState::from_wire_index(state).map_or(0, |state| {
        with_table(|table| table.process_count_in(state)) as i64
    })
}

/// Scheduler count (`Runtime.scheduler_count`). Always 1 because the
/// cooperative backend runs one scheduler.
pub(crate) fn scheduler_count() -> i64 {
    1
}

/// Mailbox depth of the currently-resuming process
/// (`Runtime.mailbox_depth`).
pub(crate) fn self_mailbox_depth() -> i64 {
    with_table(|table| table.mailbox_depth(current_pid())).map_or(0, |depth| depth as i64)
}

/// Mailbox depth of `pid`, or `-1` when it is dead or unknown
/// (`pid.mailbox_depth()`).
pub(crate) fn mailbox_depth(pid: Pid) -> i64 {
    with_table(|table| table.mailbox_depth(pid)).map_or(-1, |depth| depth as i64)
}

/// The lifecycle state of `pid` as a `Process.State` wire index, or
/// `-1` when it is dead or unknown (`pid.state()`).
pub(crate) fn process_state(pid: Pid) -> i64 {
    with_table(|table| table.process_state(pid))
        .and_then(ProcessState::wire_index)
        .unwrap_or(-1)
}

/// Routes `message` into `pid`'s mailbox, forwarding the wake it may
/// produce to the driver's ready queue. A bounced (target gone) or
/// displaced (stale reply) message is dropped here, off the table's
/// locks.
pub(crate) fn deliver(pid: Pid, message: EvalMessage) {
    let delivery = with_table(|table| table.deliver(pid, message));
    if let Some(wake) = delivery.wake {
        push_wake(wake);
    }
    drop(delivery.leftover);
}

/// Schedules `message` for delivery to `pid` at `fire_at` (`Ref.send_after`).
pub(crate) fn schedule_timer(pid: Pid, fire_at: Instant, message: EvalMessage) {
    with_timers(|timers| timers.schedule_deliver(fire_at, pid, message));
}

/// Registers `pid` as awaiting the reply for `token` (`Ref.call`), so
/// `reply` can tell whether the caller is still listening.
pub(crate) fn set_awaiting_reply(pid: Pid, token: i64) {
    with_table(|table| table.set_awaiting_reply(pid, token));
}

/// Clears `pid`'s awaited-reply token (and its death-edge waiter entry)
/// once its call completes.
pub(crate) fn clear_awaiting_reply(pid: Pid) {
    with_table(|table| table.clear_awaiting_reply(pid));
}

/// Routes `value` to `coords.caller_pid`'s reply slot if that process is
/// still awaiting `coords.token`, returning whether it was delivered. A
/// reply for a caller that already gave up is dropped here (`false`).
/// Mirrors native `reply_or_expire`.
pub(crate) fn reply(coords: ReplyInfo, value: Value) -> bool {
    let caller = coords.caller_pid;
    let token = coords.token;
    let message = EvalMessage {
        context: ProcessContext::ZERO,
        reply: Some(coords),
        tag: Tag::Reply,
        value,
    };
    let delivery = with_table(|table| table.deliver_reply(caller, token, message));
    if let Some(wake) = delivery.wake {
        push_wake(wake);
    }
    drop(delivery.leftover);
    delivery.delivered
}

/// Terminates `pid` (`Ref.kill`), dropping any reclaimed resources here.
/// A reclaimed target may have died parked with a deadline armed, so
/// cancel it too.
pub(crate) fn kill(pid: Pid) {
    let reclaim = with_table(|table| table.kill(pid));
    if reclaim.is_some() {
        with_timers(|timers| timers.cancel_deadline(pid));
    }
    drop(reclaim);
}

/// Registers the currently-resuming process as a monitor of `target`
/// (`Process.monitor`). Staged `ExitSignal`s are delivered by the
/// executor at the end of the current resume.
pub(crate) fn monitor(target: Pid) -> i64 {
    let watcher = current_pid();
    with_table(|table| table.monitor(watcher, target))
}

/// Removes the monitor identified by `token` (`Process.demonitor`).
pub(crate) fn demonitor(token: i64) {
    with_table(|table| table.demonitor(token));
}

/// Whether `pid` resolves to a live process (`Ref.alive?`).
pub(crate) fn is_alive(pid: Pid) -> bool {
    with_table(|table| table.is_alive(pid))
}

/// The currently-resuming process's parent (`Process.parent`), `None`
/// for the entry process.
pub(crate) fn parent() -> Option<Pid> {
    let pid = current_pid();
    with_table(|table| table.parent(pid))
}

/// The currently-resuming process's request context (`Process.context`),
/// as stamped onto every business message it sends. Mirrors native
/// `koja_rt_context_get`.
pub(crate) fn context() -> ProcessContext {
    let pid = current_pid();
    with_table(|table| table.context(pid))
}

/// Installs `context` on the currently-resuming process, at business
/// dequeue and from the stdlib `Trace` closures. Mirrors native
/// `koja_rt_trace_install`.
pub(crate) fn set_context(context: ProcessContext) {
    let pid = current_pid();
    with_table(|table| table.set_context(pid, context));
}

/// Runs `f` over the currently-resuming process's open span stack.
fn with_spans<R>(f: impl FnOnce(&mut Vec<Option<Value>>) -> R) -> R {
    let pid = current_pid();
    // The driver claimed `pid` for this resume, which is what
    // `with_execution` requires.
    with_table(|table| unsafe { table.with_execution(pid, |execution| f(&mut execution.spans)) })
        .expect("a resuming process has an execution slot")
}

/// A fresh non-zero 64-bit span id. Mirrors native `koja_rt_span_id`.
pub(crate) fn span_id() -> i64 {
    SPAN_IDS.with(|cell| {
        let mut slot = cell.borrow_mut();
        let ids = slot.get_or_insert_with(|| {
            let mut seed = [0u8; 32];
            // The full `i64` range overflows `koja_random_int`'s width
            // arithmetic, so take 63 bits per word. Four words is far
            // more entropy than the generator state needs.
            for chunk in seed.chunks_exact_mut(8) {
                let word = unsafe { koja_random_int(0, i64::MAX) };
                chunk.copy_from_slice(&word.to_le_bytes());
            }
            SpanIds::from_seed(seed)
        });
        ids.next_id() as i64
    })
}

/// Pushes `record` onto the open span stack and returns its handle.
/// Mirrors native `koja_rt_span_open`.
pub(crate) fn span_open(record: Value) -> i64 {
    with_spans(|spans| {
        spans.push(Some(record));
        (spans.len() - 1) as i64
    })
}

/// Moves the open record at `handle` out, leaving the slot empty until
/// [`span_put`] fills it. Mirrors native `koja_rt_span_take`.
pub(crate) fn span_take(handle: i64) -> Value {
    with_spans(|spans| {
        spans
            .get_mut(handle as usize)
            .and_then(Option::take)
            .unwrap_or_else(|| panic!("Trace: span_take on handle {handle} with no open record"))
    })
}

/// Moves `record` back into the empty slot at `handle`. Mirrors native
/// `koja_rt_span_put`.
pub(crate) fn span_put(handle: i64, record: Value) {
    with_spans(|spans| {
        let slot = spans
            .get_mut(handle as usize)
            .unwrap_or_else(|| panic!("Trace: span_put on handle {handle} past the open stack"));
        assert!(
            slot.is_none(),
            "Trace: span_put on handle {handle} that still holds a record"
        );
        *slot = Some(record);
    });
}

/// Pops the innermost open record, which must be `handle`. Mirrors
/// native `koja_rt_span_close`.
pub(crate) fn span_close(handle: i64) -> Value {
    with_spans(|spans| {
        assert!(
            spans.len() == handle as usize + 1,
            "Trace: span_close on handle {handle} with {} open spans",
            spans.len()
        );
        spans
            .pop()
            .flatten()
            .unwrap_or_else(|| panic!("Trace: span_close on handle {handle} with no record"))
    })
}

/// Queues a finished record for the exporter. A full queue drops it
/// and counts the drop. Mirrors native `koja_rt_export_push`.
pub(crate) fn export_push(record: Value) {
    EXPORTS.with(|exports| exports.push(record));
}

/// The oldest queued record, or `None` when the queue is empty.
/// Mirrors native `koja_rt_export_pop`.
pub(crate) fn export_pop() -> Option<Value> {
    EXPORTS.with(ExportQueue::pop)
}

/// Records the export queue has dropped in this run. Mirrors native
/// `koja_rt_export_dropped`.
pub(crate) fn export_dropped() -> i64 {
    EXPORTS.with(|exports| exports.dropped() as i64)
}

/// Runs `f` over the currently-resuming process's stored log
/// configuration.
fn with_log<R>(f: impl FnOnce(&mut Option<Value>) -> R) -> R {
    let pid = current_pid();
    // The driver claimed `pid` for this resume, which is what
    // `with_execution` requires.
    with_table(|table| unsafe { table.with_execution(pid, |execution| f(&mut execution.log)) })
        .expect("a resuming process has an execution slot")
}

/// The currently-resuming process's log floor word. Mirrors native
/// `koja_rt_log_level`.
pub(crate) fn log_level() -> i64 {
    let pid = current_pid();
    with_table(|table| table.log_level(pid) as i64)
}

/// Stores `config` and the floor word `level` on the currently-resuming
/// process. Mirrors native `koja_rt_log_configure`.
pub(crate) fn log_configure(config: Value, level: i64) {
    with_log(|log| *log = Some(config));
    let pid = current_pid();
    with_table(|table| table.set_log_level(pid, level as u64));
}

/// The currently-resuming process's stored log configuration, or `None`
/// when no ancestor configured. A `Value` clone shares the heap by
/// reference count, and eval values never mutate in place, so the
/// share is as independent as a native deep copy. Mirrors native
/// `koja_rt_log_config`.
pub(crate) fn log_config() -> Option<Value> {
    with_log(|log| log.clone())
}

/// Marks the currently-resuming process as running its log handlers.
/// `false` when it already was. Mirrors native `koja_rt_log_enter`.
pub(crate) fn log_enter() -> bool {
    let pid = current_pid();
    with_table(|table| table.log_enter(pid))
}

/// Clears the mark [`log_enter`] set. Mirrors native `koja_rt_log_leave`.
pub(crate) fn log_leave() {
    let pid = current_pid();
    with_table(|table| table.log_leave(pid));
}

/// Sets the currently-resuming process's scheduling priority from a
/// `Priority` variant index (0=Low, 1=Normal, 2=High). Mirrors
/// native `koja_rt_set_priority`.
pub(crate) fn set_priority(level: i64) {
    let pid = current_pid();
    with_table(|table| table.set_priority(pid, Priority::from_index(level)));
}

/// Records the currently-resuming process's exit reason from a wire code
/// (0=Normal, 1=Shutdown, ...). Runs in the process-body tail just
/// before the process completes, so the reason is set when
/// `mark_dead_if_alive` fires. Mirrors native `koja_rt_process_exit`.
pub(crate) fn process_exit(reason: i64) {
    let pid = current_pid();
    with_table(|table| table.set_exit_reason(pid, ExitReason::from_index(reason)));
}

/// The SIGTERM drain grace window, from `KOJA_GRACE_MS` (default 30s, to
/// match Kubernetes' `terminationGracePeriodSeconds`). After this elapses,
/// the driver force-kills any straggler. Read here so the core driver stays
/// env-free. The native adapter has its own copy.
pub(crate) fn grace_period() -> Duration {
    const DEFAULT_GRACE_MS: u64 = 30_000;
    let millis = std::env::var("KOJA_GRACE_MS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(DEFAULT_GRACE_MS);
    Duration::from_millis(millis)
}

/// Spends one reduction for the currently-resuming process. Returns `true`
/// when its budget is exhausted, having re-queued it (`Running -> Runnable`)
/// so the caller should yield ([`YieldOnce`]) and let the driver round-robin
/// to a peer. The common (not-exhausted) path is a lock-free
/// [`REDUCTIONS_LEFT`] decrement, touching the table only to re-queue at
/// zero. A no-op (`false`) in function mode, where IR runs with no driver
/// to yield to. Mirrors native `koja_rt_yield_check`.
pub(crate) fn reduce() -> bool {
    if !runtime_installed() {
        return false;
    }
    let exhausted = REDUCTIONS_LEFT.with(|remaining| {
        let next = remaining.get().saturating_sub(1);
        remaining.set(next);
        next == 0
    });
    if exhausted {
        let pid = current_pid();
        with_table(|table| table.yield_running(pid));
    }
    exhausted
}

/// Mints the next `Ref.call` correlation token. Monotonic within a run.
pub(crate) fn mint_token() -> i64 {
    NEXT_TOKEN.with(|cell| {
        let token = cell.get();
        cell.set(token + 1);
        token
    })
}

/// Allocates a child PCB and stages its `spawn` request. The PID is
/// returned immediately (for the `Ref` the spawning process produces).
/// The child's future is installed by the executor after this resume.
pub(crate) fn spawn_child(wrapper: IRSymbol, config: Value) -> Pid {
    // Refuse new processes once draining (SIGTERM seen). The program is
    // shutting down. The invalid pid 0 makes the returned `Ref` behave like
    // a ref to an already-dead process. Dropping `config` runs its glue.
    if with_table(|table| table.is_draining()) {
        return 0;
    }
    // The child inherits the spawner's log configuration.
    let child = EvalExecution {
        log: log_config(),
        ..EvalExecution::default()
    };
    // A refused spawn means a kill landed on the (still running) spawner.
    // Pid 0 keeps the child from outliving the already-settled cascade.
    let Ok(pid) = with_table(|table| table.spawn(child, Some(current_pid()))) else {
        return 0;
    };
    push_wake(Wake {
        pid,
        priority: Priority::default(),
    });
    PENDING_SPAWNS.with(|queue| {
        queue.borrow_mut().push(PendingSpawn {
            config,
            pid,
            wrapper,
        })
    });
    pid
}

/// A mailbox message carrying a typed [`Value`] (vs. the native byte
/// `Envelope`). `tag` is the routing class. `reply` carries the call/reply
/// correlation coordinates when present.
pub(crate) struct EvalMessage {
    /// The sender's request context, stamped on business traffic and
    /// installed on the receiver at dequeue. Zero on every other tag.
    /// Mirrors native `Envelope.context`.
    pub context: ProcessContext,
    /// The routing class (business / lifecycle / reply / IO-ready).
    pub tag: Tag,
    /// The payload: the message `M` for business traffic, the reply `R`
    /// for a reply, or the lifecycle variant index for a signal.
    pub value: Value,
    /// Correlation coordinates: `Some` for a `Ref.call` business request
    /// (the caller's `ReplyTo` coordinates, surfaced to the receiver as
    /// `Option::Some(ReplyTo { .. })`) and for a `ReplyTo.send` reply (the
    /// token the awaiting `call` matches on). `None` for cast / send_after
    /// business traffic and lifecycle signals.
    pub reply: Option<ReplyInfo>,
}

/// The `ReplyTo<R>` coordinates threaded through call/reply traffic: the
/// caller's PID plus a per-call correlation `token`. Mirrors the native
/// `ReplyTo` struct layout (`{ id, token }`) and the reply-token protocol
/// in `koja-ir-llvm/src/intrinsics/process.rs`.
pub(crate) struct ReplyInfo {
    pub caller_pid: Pid,
    pub token: i64,
}

impl Message for EvalMessage {
    fn tag(&self) -> Tag {
        self.tag
    }

    fn context(&self) -> ProcessContext {
        self.context
    }

    fn reply_token(&self) -> i64 {
        self.reply.as_ref().map_or(0, |info| info.token)
    }
}

/// Yields control back to the driver exactly once. The caller parks
/// itself in the table first. The first poll then returns `Pending` (the
/// driver will not re-resume a `Blocked` process), and the next poll, which
/// only happens after a delivery or deadline promotes the process,
/// returns `Ready`. The receive loop re-checks the mailbox after each.
pub(crate) struct YieldOnce {
    yielded: bool,
}

impl YieldOnce {
    pub(crate) fn new() -> Self {
        Self { yielded: false }
    }
}

impl Future for YieldOnce {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, _context: &mut Context<'_>) -> Poll<()> {
        if self.yielded {
            Poll::Ready(())
        } else {
            self.yielded = true;
            Poll::Pending
        }
    }
}

/// The cooperative executor owns the per-process interpreter futures and
/// the [`CallResolver`] (to build spawned children's futures and mint
/// `IOReady` values). Process execution state and the resume token both
/// stay `()`.
pub(crate) struct EvalExecutor<'a, R: CallResolver> {
    core: Rc<EvalTable>,
    futures: RefCell<HashMap<Pid, ProcessFuture<'a>>>,
    resolver: &'a R,
}

impl<'a, R: CallResolver> EvalExecutor<'a, R> {
    pub(crate) fn new(core: Rc<EvalTable>, resolver: &'a R) -> Self {
        Self {
            core,
            futures: RefCell::new(HashMap::new()),
            resolver,
        }
    }

    /// Register a process's body. The entry future is installed here by
    /// `run_program`. Children are installed by `install_pending_spawns`.
    pub(crate) fn install_future(&self, pid: Pid, future: ProcessFuture<'a>) {
        self.futures.borrow_mut().insert(pid, future);
    }

    /// Builds and installs the futures for every `spawn` raised during the
    /// resume that just finished. Runs before the driver claims the next
    /// process, so a child's future is always present by the time it is
    /// picked up.
    fn install_pending_spawns(&self) {
        let pending: Vec<PendingSpawn> =
            PENDING_SPAWNS.with(|queue| queue.borrow_mut().drain(..).collect());
        for spawn in pending {
            let future =
                crate::interpreter::build_spawn_future(self.resolver, &spawn.wrapper, spawn.config);
            self.futures.borrow_mut().insert(spawn.pid, future);
        }
    }

    /// Settles the death edges from the resume that just finished:
    /// force-kills the staged kill-cascade targets until none remain
    /// (each kill can stage grandchildren), dropping their futures and
    /// reclaimed resources, then delivers the staged `ExitSignal`s and
    /// wakes callers whose callee died. Mirrors the native per-death-site
    /// settles.
    fn settle_exits(&self) {
        loop {
            let staged = self.core.take_pending_kills();
            if staged.is_empty() {
                break;
            }
            for pid in staged {
                // The module-level kill also cancels a parked target's
                // armed deadline via the installed timer service.
                kill(pid);
                self.futures.borrow_mut().remove(&pid);
            }
        }
        self.deliver_exit_signals();
        self.wake_call_waiters();
    }

    /// Wakes every caller whose in-flight call lost its callee to a
    /// death edge, so the call resolves to `ProcessDown` now instead of
    /// at its timeout. The promote re-validates each waiter, and the
    /// woken caller re-checks the callee itself.
    fn wake_call_waiters(&self) {
        for waiter in self.core.take_call_downs() {
            if let Some(wake) = self.core.promote_call_waiter(waiter.caller, waiter.token) {
                push_wake(wake);
            }
        }
    }

    /// Synthesizes and delivers every staged `ExitSignal`, waking
    /// parked watchers.
    fn deliver_exit_signals(&self) {
        let notices = self.core.take_exit_notices();
        for notice in notices {
            deliver(
                notice.watcher,
                EvalMessage {
                    context: ProcessContext::ZERO,
                    reply: None,
                    tag: Tag::ExitSignal,
                    value: build_exit_signal_value(self.resolver, &notice),
                },
            );
        }
    }
}

impl<R: CallResolver> Executor for EvalExecutor<'_, R> {
    type Continuation = ();
    type Execution = EvalExecution;
    type Message = EvalMessage;

    fn resume(&self, pid: Pid, _continuation: ()) {
        CURRENT_PID.with(|current| current.set(pid));
        // Seed this quantum's reduction budget (reset by `claim_next` on the
        // `-> Running` edge) so `reduce` decrements a `Cell` rather than the
        // table on every `YieldCheck`.
        let budget = self.core.reductions_left(pid);
        REDUCTIONS_LEFT.with(|remaining| remaining.set(budget));
        // Take the future out so the map is not borrowed across the poll.
        // A process whose future has already completed (or was killed) is
        // a no-op resume.
        let taken = self.futures.borrow_mut().remove(&pid);
        if let Some(mut future) = taken {
            // A noop waker is enough because the driver, not the
            // future, decides when to resume a process.
            let mut context = Context::from_waker(std::task::Waker::noop());
            // Backstop for an unexpected host unwind. A user `Kernel.panic` is
            // a `RuntimeError`, not a Rust panic, so it never reaches here.
            let poll = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                future.as_mut().poll(&mut context)
            }));
            match poll {
                Ok(Poll::Ready(())) => {
                    self.core.mark_dead_if_alive(pid);
                }
                Ok(Poll::Pending) => {
                    self.futures.borrow_mut().insert(pid, future);
                }
                Err(_payload) => {
                    self.core.set_exit_reason(pid, ExitReason::Crashed);
                    self.core.mark_dead_if_alive(pid);
                }
            }
        }
        self.install_pending_spawns();
        self.settle_exits();
    }
}

impl<R: CallResolver> MessageSource<EvalMessage> for EvalExecutor<'_, R> {
    fn lifecycle_message(&self, event: Lifecycle) -> EvalMessage {
        EvalMessage {
            context: ProcessContext::ZERO,
            reply: None,
            tag: Tag::Lifecycle,
            value: Value::Int(event as i64),
        }
    }

    fn io_ready_message(&self, readiness: Readiness, fd: i32) -> EvalMessage {
        EvalMessage {
            context: ProcessContext::ZERO,
            reply: None,
            tag: Tag::IOReady,
            value: crate::interpreter::build_io_ready_value(self.resolver, readiness, fd),
        }
    }
}

/// Monotonic time for receive deadlines and timer firing. Eval shares the
/// host clock with native, the same instant the LLVM backend would observe.
pub(crate) struct EvalClock;

impl Clock for EvalClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// OS lifecycle signals. Reuses the process-wide latching handlers shared
/// with the native scheduler ([`koja_runtime::signals`]). The driver
/// drains these into `Lifecycle` messages for the entry process, the
/// same way the native loop does.
///
/// The flags are process-global. Two eval runs in one host process
/// (parallel tests in one binary) share them, so a test that raises a
/// signal must not run beside another eval run.
pub(crate) struct EvalSignals;

impl SignalSource for EvalSignals {
    fn install(&self) {
        koja_runtime::signals::install();
    }

    fn drain(&self) -> Vec<Lifecycle> {
        koja_runtime::signals::drain()
            .into_iter()
            .filter_map(Lifecycle::from_index)
            .collect()
    }
}

/// Drive `future` to completion on the current thread, parking between
/// polls. The synchronous entry seams ([`crate::interpreter`]'s
/// `run_function` / `run_script`) use this to run a non-process body
/// (which never parks) to its value. The driver loop polls process
/// futures directly rather than through here.
pub(crate) fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = Box::pin(future);
    let waker = std::task::Waker::from(Arc::new(ThreadWaker(thread::current())));
    let mut context = Context::from_waker(&waker);
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(value) => return value,
            Poll::Pending => thread::park(),
        }
    }
}

/// A waker that unparks the thread blocked in [`block_on`].
struct ThreadWaker(Thread);

impl std::task::Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}
