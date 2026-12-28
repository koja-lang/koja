//! Child program runtime functions for `System.Command`.
//!
//! None of these functions blocks. [`koja_command_start`] spawns the
//! child and a helper thread that owns it. The helper thread reads
//! stdout and stderr, enforces the deadline, reaps the child, and then
//! writes one byte to the notify socket. The Koja process parks on its
//! end of that socket with an ordinary descriptor read, so the reactors
//! and the scheduler know nothing about child programs.
//!
//! The caller collects the result with [`koja_command_finish`] or gives
//! it up with [`koja_command_abandon`]. Both close the caller's end of
//! the notify socket, and that close is what tells a helper thread with
//! a live child to stop. Only the helper thread signals the child, and
//! it does so before it reaps the child, so a signal never reaches a
//! reused process id. A handle comes from a counter and is never
//! reused, so a stale handle cannot name a later child.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read, Write};
use std::mem;
use std::os::fd::{AsRawFd, IntoRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::slice;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use koja_runtime_core::deadline_from_user_millis;

use crate::ffi::{EINTR, get_errno, last_os_error, set_nonblocking};
use crate::reactor::release_fd_and_close;
use crate::util::{FAILURE_NO_ERRNO, alloc_binary, failure};

/// The notify byte for a child that ended by itself.
const NOTIFY_EXITED: u8 = 0;
/// The notify byte for a child that the deadline ended.
const NOTIFY_TIMED_OUT: u8 = 1;

/// The most bytes one pass reads from one pipe, so a child that writes
/// without end cannot keep the helper thread from its deadline.
const READ_LIMIT: u64 = 1024 * 1024;

/// The first and the longest pause between exit checks. The helper
/// thread checks for the exit only after both pipes closed, which a
/// child does a moment before it exits.
const FIRST_EXIT_CHECK: Duration = Duration::from_micros(50);
const LONGEST_EXIT_CHECK: Duration = Duration::from_millis(50);

/// The source of handles. A handle is never reused.
static NEXT_HANDLE: AtomicI64 = AtomicI64::new(1);

/// Every command that is started and not yet finished or abandoned.
static COMMANDS: LazyLock<Mutex<HashMap<i64, Arc<Entry>>>> = LazyLock::new(Mutex::default);

/// One started command, shared by the handle table and the helper
/// thread.
struct Entry {
    /// The caller's end of the notify socket.
    notify_fd: i32,
    state: Mutex<State>,
}

/// Where a command stands.
enum State {
    /// The helper thread owns a child that is not reaped.
    Running,
    /// The child is reaped. The result waits for the caller, and a
    /// failure is held as its failure value.
    Finished(Result<Output, i64>),
    /// The caller gave the command up, so the helper thread keeps no
    /// result.
    Abandoned,
}

/// What a reaped child left.
struct Output {
    exit_code: i64,
    stderr: Vec<u8>,
    stdout: Vec<u8>,
}

/// Why the helper thread stopped watching the child.
enum End {
    Abandoned,
    Exited(ExitStatus),
    Failed(io::Error),
    TimedOut,
}

/// A child that is killed and reaped when it drops before its exit is
/// collected. This covers a helper thread that does not start.
struct OwnedChild {
    child: Child,
    reaped: bool,
}

impl OwnedChild {
    /// Kills the process group of the child and reaps the child. The
    /// group is killed even when the child has exited, because a
    /// grandchild can still run in it.
    fn stop(&mut self) -> io::Result<ExitStatus> {
        if !self.reaped {
            unsafe { libc::kill(-(self.child.id() as libc::pid_t), libc::SIGKILL) };
        }
        let status = self.child.wait()?;
        self.reaped = true;
        Ok(status)
    }

    /// Reaps the child if it has exited.
    fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        let status = self.child.try_wait()?;
        self.reaped |= status.is_some();
        Ok(status)
    }
}

impl Drop for OwnedChild {
    fn drop(&mut self) {
        if !self.reaped {
            let _ = self.stop();
        }
    }
}

/// One output pipe of the child and the bytes read from it.
struct Capture {
    bytes: Vec<u8>,
    /// `None` after end of input.
    pipe: Option<File>,
}

impl Capture {
    fn new(pipe: Option<impl Into<OwnedFd>>) -> Self {
        let pipe = pipe.map(|pipe| File::from(pipe.into()));
        if let Some(pipe) = &pipe {
            set_nonblocking(pipe.as_raw_fd());
        }
        Self {
            bytes: Vec::new(),
            pipe,
        }
    }

    /// The descriptor to poll, or -1, which `poll(2)` skips.
    fn poll_fd(&self) -> i32 {
        self.pipe.as_ref().map_or(-1, AsRawFd::as_raw_fd)
    }

    /// Reads the bytes the pipe holds now, up to [`READ_LIMIT`]. Closes
    /// the pipe at end of input.
    fn read_available(&mut self) {
        let Some(pipe) = &self.pipe else {
            return;
        };
        match pipe.take(READ_LIMIT).read_to_end(&mut self.bytes) {
            Ok(count) if count as u64 == READ_LIMIT => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            Ok(_) | Err(_) => self.pipe = None,
        }
    }
}

/// Starts a child program and returns its handle, or the [`failure`]
/// value of the error. `argv` holds the program and then each argument,
/// each with a NUL terminator. `env` holds each variable as its name, a
/// NUL byte, its value, and a NUL byte. A negative `cwd_len` or
/// `env_len` inherits that setting from this program. A negative
/// `timeout_ms` sets no deadline.
///
/// The child runs in its own process group, reads end of input from
/// stdin, and writes stdout and stderr to pipes. The caller checks that
/// `cwd` is a directory, because the spawn reports a missing working
/// directory with the `NotFound` cause of a missing program.
///
/// # Safety
/// Each pointer must hold the number of readable bytes its length
/// gives.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn koja_command_start(
    argv_ptr: *const u8,
    argv_len: i64,
    cwd_ptr: *const u8,
    cwd_len: i64,
    env_ptr: *const u8,
    env_len: i64,
    timeout_ms: i64,
) -> i64 {
    let argv = unsafe { packed_fields(argv_ptr, argv_len) };
    let Some((program, args)) = argv.split_first() else {
        return FAILURE_NO_ERRNO;
    };

    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);

    if cwd_len >= 0 {
        let cwd = OsStr::from_bytes(unsafe { borrowed_bytes(cwd_ptr, cwd_len) });
        command.current_dir(cwd);
    }

    if env_len >= 0 {
        command.env_clear();
        for variable in unsafe { packed_fields(env_ptr, env_len) }.chunks_exact(2) {
            command.env(variable[0], variable[1]);
        }
    }

    match spawn(command, deadline_from_user_millis(timeout_ms)) {
        Ok(handle) => handle,
        Err(e) => failure(&e),
    }
}

/// Returns the descriptor that becomes readable when the result of
/// `handle` is ready, or a [`failure`] value for an unknown handle. The
/// descriptor is non-blocking. Its one byte is 0 when the child ended
/// by itself and 1 when the deadline ended it.
#[unsafe(no_mangle)]
pub extern "C" fn koja_command_notify_fd(handle: i64) -> i32 {
    match COMMANDS.lock().unwrap().get(&handle) {
        Some(entry) => entry.notify_fd,
        None => FAILURE_NO_ERRNO as i32,
    }
}

/// Collects the result of `handle` after its notify byte arrived, and
/// frees the handle. Writes the stdout Binary to `outputs[0]` and the
/// stderr Binary to `outputs[1]`, and returns the exit code. A child
/// that a signal ended has the exit code 128 plus the signal number.
/// On an error it returns the [`failure`] value and writes nothing.
///
/// A call before the notify byte gives the command up, as
/// [`koja_command_abandon`] does, and fails.
///
/// # Safety
/// `outputs` must point to two writable pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn koja_command_finish(handle: i64, outputs: *mut *mut u8) -> i64 {
    let Some(state) = release(handle) else {
        return FAILURE_NO_ERRNO;
    };
    match state {
        State::Finished(Ok(output)) => {
            unsafe {
                *outputs = alloc_binary(&output.stdout);
                *outputs.add(1) = alloc_binary(&output.stderr);
            }
            output.exit_code
        }
        State::Finished(Err(failed)) => failed,
        State::Running | State::Abandoned => FAILURE_NO_ERRNO,
    }
}

/// Gives up the command of `handle` and frees the handle. The helper
/// thread then kills the process group of a child that still runs, and
/// reaps the child. An unknown handle is ignored.
#[unsafe(no_mangle)]
pub extern "C" fn koja_command_abandon(handle: i64) {
    release(handle);
}

/// Removes `handle` from the table and closes the caller's end of its
/// notify socket. Returns the state the command was in, or `None` for
/// an unknown handle.
///
/// The state becomes `Abandoned` before the close, under the lock the
/// helper thread holds while it writes the notify byte. The helper
/// thread therefore never writes to a closed socket.
fn release(handle: i64) -> Option<State> {
    let entry = COMMANDS.lock().unwrap().remove(&handle)?;
    let state = mem::replace(&mut *entry.state.lock().unwrap(), State::Abandoned);
    let _ = release_fd_and_close(entry.notify_fd);
    Some(state)
}

/// Spawns the child and its helper thread, and returns the new handle.
fn spawn(mut command: Command, deadline: Option<Instant>) -> io::Result<i64> {
    let (caller_end, helper_end) = UnixStream::pair()?;
    let child = OwnedChild {
        child: command.spawn()?,
        reaped: false,
    };
    let entry = Arc::new(Entry {
        notify_fd: caller_end.as_raw_fd(),
        state: Mutex::new(State::Running),
    });

    let helper_entry = Arc::clone(&entry);
    thread::Builder::new()
        .name("koja-command".to_owned())
        .spawn(move || supervise(child, &helper_end, deadline, &helper_entry))?;

    // The entry owns the caller's end from here.
    set_nonblocking(caller_end.into_raw_fd());

    let handle = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
    COMMANDS.lock().unwrap().insert(handle, entry);
    Ok(handle)
}

/// The body of the helper thread. Watches the child to its end, then
/// stores the result and writes the notify byte.
fn supervise(mut child: OwnedChild, notify: &UnixStream, deadline: Option<Instant>, entry: &Entry) {
    let mut stdout = Capture::new(child.child.stdout.take());
    let mut stderr = Capture::new(child.child.stderr.take());

    let (signal, status) = match watch(&mut child, &mut stdout, &mut stderr, notify, deadline) {
        // The drop of `child` kills the process group and reaps it.
        End::Abandoned => return,
        End::Exited(status) => (NOTIFY_EXITED, Ok(status)),
        End::Failed(e) => {
            let _ = child.stop();
            (NOTIFY_EXITED, Err(e))
        }
        End::TimedOut => {
            let status = child.stop();
            // A grandchild outside the process group can hold the pipes
            // open, so take what they hold now and do not wait for more.
            stdout.read_available();
            stderr.read_available();
            (NOTIFY_TIMED_OUT, status)
        }
    };

    let result = match status {
        Ok(status) => Ok(Output {
            exit_code: exit_code(status),
            stderr: stderr.bytes,
            stdout: stdout.bytes,
        }),
        Err(e) => Err(failure(&e)),
    };

    let mut state = entry.state.lock().unwrap();
    if matches!(*state, State::Abandoned) {
        return;
    }
    *state = State::Finished(result);
    let mut notify = notify;
    let _ = notify.write(&[signal]);
}

/// Reads both pipes until the child ends. The child has ended when both
/// pipes are closed and it has exited. The wait also ends when the
/// deadline passes or the caller closes its end of the notify socket.
fn watch(
    child: &mut OwnedChild,
    stdout: &mut Capture,
    stderr: &mut Capture,
    notify: &UnixStream,
    deadline: Option<Instant>,
) -> End {
    let mut pause = FIRST_EXIT_CHECK;
    loop {
        let pipes_open = stdout.pipe.is_some() || stderr.pipe.is_some();
        if !pipes_open {
            match child.try_wait() {
                Ok(Some(status)) => return End::Exited(status),
                Ok(None) => {}
                Err(e) => return End::Failed(e),
            }
        }

        let remaining = deadline.map(|deadline| deadline.saturating_duration_since(Instant::now()));
        if remaining == Some(Duration::ZERO) {
            return End::TimedOut;
        }

        // No descriptor reports the exit of a child, so with both pipes
        // closed the thread checks again after a pause that grows.
        let wait = if pipes_open {
            remaining
        } else {
            let wait = remaining.map_or(pause, |remaining| remaining.min(pause));
            pause = (pause * 2).min(LONGEST_EXIT_CHECK);
            Some(wait)
        };

        let mut fds =
            [notify.as_raw_fd(), stdout.poll_fd(), stderr.poll_fd()].map(|fd| libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            });
        if let Err(e) = poll(&mut fds, wait) {
            return End::Failed(e);
        }

        // The caller never writes to the notify socket, so an event on
        // it means the caller closed its end.
        if fds[0].revents != 0 {
            return End::Abandoned;
        }
        if fds[1].revents != 0 {
            stdout.read_available();
        }
        if fds[2].revents != 0 {
            stderr.read_available();
        }
    }
}

/// `poll(2)` for up to `wait`, or with no limit. The timeout of
/// `poll(2)` counts whole milliseconds, so a shorter wait sleeps and
/// then polls once. An interrupted call reports no events.
fn poll(fds: &mut [libc::pollfd], wait: Option<Duration>) -> io::Result<()> {
    let timeout_ms = match wait {
        None => -1,
        Some(wait) if wait < Duration::from_millis(1) => {
            thread::sleep(wait);
            0
        }
        Some(wait) => wait.as_millis().min(i32::MAX as u128) as i32,
    };
    let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout_ms) };
    if ready < 0 && get_errno() != EINTR {
        return Err(last_os_error());
    }
    Ok(())
}

/// The exit code of a reaped child. A child that a signal ended has
/// 128 plus the signal number, as a shell reports it.
fn exit_code(status: ExitStatus) -> i64 {
    match status.code() {
        Some(code) => i64::from(code),
        None => 128 + i64::from(status.signal().unwrap_or(0)),
    }
}

/// Splits packed bytes into fields. Each field ends with a NUL byte.
///
/// # Safety
/// `ptr` must hold `len` readable bytes.
unsafe fn packed_fields<'a>(ptr: *const u8, len: i64) -> Vec<&'a OsStr> {
    let bytes = unsafe { borrowed_bytes(ptr, len) };
    let Some(fields) = bytes.strip_suffix(&[0]) else {
        return Vec::new();
    };
    fields
        .split(|byte| *byte == 0)
        .map(OsStr::from_bytes)
        .collect()
}

/// Borrows `len` bytes at `ptr`. A length of zero borrows nothing, so
/// `ptr` can then be null.
///
/// # Safety
/// `ptr` must hold `len` readable bytes.
unsafe fn borrowed_bytes<'a>(ptr: *const u8, len: i64) -> &'a [u8] {
    if len <= 0 || ptr.is_null() {
        return &[];
    }
    unsafe { slice::from_raw_parts(ptr, len as usize) }
}
