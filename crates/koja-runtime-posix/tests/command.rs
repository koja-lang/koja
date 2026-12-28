//! Child programs through the runtime's C surface.
//!
//! Starts a child, waits on the notify descriptor from the test thread
//! with `poll(2)`, and collects the result. No call parks, so the
//! scheduler is never started and the file can hold more than one
//! `#[test]`.

mod common;

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::ptr;
use std::slice;
use std::thread;
use std::time::{Duration, Instant};

extern crate koja_runtime;

unsafe extern "C" {
    fn koja_command_abandon(handle: i64);
    fn koja_command_finish(handle: i64, outputs: *mut *mut u8) -> i64;
    fn koja_command_notify_fd(handle: i64) -> i32;
    fn koja_command_start(
        argv_ptr: *const u8,
        argv_len: i64,
        cwd_ptr: *const u8,
        cwd_len: i64,
        env_ptr: *const u8,
        env_len: i64,
        timeout_ms: i64,
    ) -> i64;
    fn koja_rc_dec(base: *mut u8);
}

/// Cause codes from `error_kind_code` in the runtime. A failed call
/// returns the negated cause code.
const NOT_A_DIRECTORY: i64 = 15;
const NOT_FOUND: i64 = 16;
/// The failure value of a cause with no errno.
const NO_ERRNO: i64 = -1000;

/// The notify bytes.
const EXITED: u8 = 0;
const TIMED_OUT: u8 = 1;

/// The distance from a Binary payload back to its length word and to
/// the base of its block.
const LENGTH_OFFSET: usize = 8;
const BLOCK_HEADER_SIZE: usize = 16;

/// How long a test waits for a result or for a process to end.
const PATIENCE: Duration = Duration::from_secs(10);

/// A request for one child. `None` inherits the setting.
#[derive(Default)]
struct Request<'a> {
    argv: &'a [&'a str],
    cwd: Option<&'a str>,
    env: Option<&'a [&'a str]>,
    timeout_ms: Option<i64>,
}

/// A collected result.
struct Finished {
    exit_code: i64,
    notify: u8,
    stderr: Vec<u8>,
    stdout: Vec<u8>,
}

/// Joins fields, each with a NUL terminator.
fn packed(fields: &[&str]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for field in fields {
        bytes.extend_from_slice(field.as_bytes());
        bytes.push(0);
    }
    bytes
}

/// Starts a child and returns its handle or the failure value.
fn start(request: &Request) -> i64 {
    let argv = packed(request.argv);
    let env = request.env.map(packed);
    let (cwd_ptr, cwd_len) = match request.cwd {
        Some(cwd) => (cwd.as_ptr(), cwd.len() as i64),
        None => (ptr::null(), -1),
    };
    let (env_ptr, env_len) = match &env {
        Some(env) => (env.as_ptr(), env.len() as i64),
        None => (ptr::null(), -1),
    };
    unsafe {
        koja_command_start(
            argv.as_ptr(),
            argv.len() as i64,
            cwd_ptr,
            cwd_len,
            env_ptr,
            env_len,
            request.timeout_ms.unwrap_or(-1),
        )
    }
}

/// Copies a Binary the runtime allocated and frees it.
fn take_binary(payload: *mut u8) -> Vec<u8> {
    unsafe {
        let bits = *payload.sub(LENGTH_OFFSET).cast::<i64>();
        let bytes = slice::from_raw_parts(payload, (bits / 8) as usize).to_vec();
        koja_rc_dec(payload.sub(BLOCK_HEADER_SIZE));
        bytes
    }
}

/// Waits for the notify byte of `handle` and collects the result.
fn finish(handle: i64) -> Finished {
    let fd = unsafe { koja_command_notify_fd(handle) };
    assert!(fd >= 0, "notify descriptor");

    let mut pollfd = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    let ready = unsafe { libc::poll(&mut pollfd, 1, PATIENCE.as_millis() as i32) };
    assert_eq!(ready, 1, "the result arrives in time");

    let mut notify = [0xFFu8; 1];
    let read = unsafe { libc::read(fd, notify.as_mut_ptr().cast(), 1) };
    assert_eq!(read, 1, "one notify byte");

    let mut outputs = [ptr::null_mut::<u8>(); 2];
    let exit_code = unsafe { koja_command_finish(handle, outputs.as_mut_ptr()) };
    assert!(exit_code >= 0, "finish failed with {exit_code}");

    Finished {
        exit_code,
        notify: notify[0],
        stderr: take_binary(outputs[1]),
        stdout: take_binary(outputs[0]),
    }
}

/// Runs a child to its end.
fn run(request: &Request) -> Finished {
    let handle = start(request);
    assert!(handle > 0, "start failed with {handle}");
    finish(handle)
}

/// Whether process `pid` still runs. A zombie counts as ended, so the
/// answer does not depend on how soon its new parent reaps it.
fn running(pid: &str) -> bool {
    let ps = Command::new("ps")
        .args(["-o", "stat=", "-p", pid])
        .output()
        .expect("run ps");
    let state = String::from_utf8_lossy(&ps.stdout);
    ps.status.success() && !state.trim_start().starts_with('Z')
}

/// Waits for process `pid` to end.
fn assert_ends(pid: &str) {
    let started = Instant::now();
    while running(pid) {
        assert!(started.elapsed() < PATIENCE, "process {pid} still runs");
        thread::sleep(Duration::from_millis(20));
    }
}

/// A path under the temporary directory that no other test uses.
fn scratch_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("koja_command_{}_{name}", std::process::id()))
}

#[test]
fn captures_both_streams_past_the_pipe_capacity() {
    let script = "head -c 300000 /dev/zero >&2; head -c 200000 /dev/zero";
    let finished = run(&Request {
        argv: &["sh", "-c", script],
        ..Request::default()
    });

    assert_eq!(finished.notify, EXITED);
    assert_eq!(finished.exit_code, 0);
    assert_eq!(finished.stdout.len(), 200_000);
    assert_eq!(finished.stderr.len(), 300_000);
}

#[test]
fn reports_the_exit_code() {
    let finished = run(&Request {
        argv: &["sh", "-c", "echo out; echo err >&2; exit 7"],
        ..Request::default()
    });

    assert_eq!(finished.notify, EXITED);
    assert_eq!(finished.exit_code, 7);
    assert_eq!(finished.stdout, b"out\n");
    assert_eq!(finished.stderr, b"err\n");
}

#[test]
fn reports_a_signal_death_as_128_plus_the_signal() {
    let finished = run(&Request {
        argv: &["sh", "-c", "kill -9 $$"],
        ..Request::default()
    });

    assert_eq!(finished.notify, EXITED);
    assert_eq!(finished.exit_code, 137);
}

#[test]
fn runs_in_the_working_directory_with_the_given_environment() {
    let finished = run(&Request {
        argv: &[
            "sh",
            "-c",
            "pwd; echo ${KOJA_COMMAND_TEST}; echo ${HOME-unset}",
        ],
        cwd: Some("/"),
        env: Some(&["KOJA_COMMAND_TEST", "given"]),
        ..Request::default()
    });

    assert_eq!(finished.exit_code, 0);
    assert_eq!(finished.stdout, b"/\ngiven\nunset\n");
}

#[test]
fn timeout_kills_the_child_and_its_grandchild() {
    let started = Instant::now();
    let finished = run(&Request {
        argv: &["sh", "-c", "sleep 30 & echo $!; wait"],
        timeout_ms: Some(300),
        ..Request::default()
    });

    assert_eq!(finished.notify, TIMED_OUT);
    assert_eq!(finished.exit_code, 137);
    assert!(started.elapsed() < PATIENCE, "the deadline ended the wait");

    let grandchild = String::from_utf8(finished.stdout).expect("pid text");
    assert_ends(grandchild.trim());
}

#[test]
fn timeout_ends_a_child_that_closed_its_pipes() {
    let finished = run(&Request {
        argv: &["sh", "-c", "exec >/dev/null 2>&1; sleep 30"],
        timeout_ms: Some(300),
        ..Request::default()
    });

    assert_eq!(finished.notify, TIMED_OUT);
    assert_eq!(finished.exit_code, 137);
}

#[test]
fn missing_program_fails_with_not_found() {
    let missing = Request {
        argv: &["koja-command-test-no-such-program"],
        ..Request::default()
    };
    assert_eq!(start(&missing), -NOT_FOUND);
}

/// `posix_spawnp` in older macOS releases reports a path through a
/// file as a missing program, so either cause is correct.
#[test]
fn program_path_through_a_file_fails_to_start() {
    let through_a_file = Request {
        argv: &["/dev/null/program"],
        ..Request::default()
    };
    let failure = start(&through_a_file);
    assert!(
        failure == -NOT_A_DIRECTORY || failure == -NOT_FOUND,
        "unexpected failure {failure}"
    );
}

#[test]
fn abandon_kills_the_child() {
    let pid_file = scratch_path("abandon_pid");
    let _ = fs::remove_file(&pid_file);
    let script = format!("echo $$ > {}; exec sleep 30", pid_file.display());

    let handle = start(&Request {
        argv: &["sh", "-c", &script],
        ..Request::default()
    });
    assert!(handle > 0, "start failed with {handle}");

    let started = Instant::now();
    let pid = loop {
        let text = fs::read_to_string(&pid_file).unwrap_or_default();
        if text.ends_with('\n') {
            break text.trim().to_owned();
        }
        assert!(started.elapsed() < PATIENCE, "the child wrote its pid");
        thread::sleep(Duration::from_millis(10));
    };
    let _ = fs::remove_file(&pid_file);
    assert!(running(&pid), "the child runs before the abandon");

    unsafe { koja_command_abandon(handle) };

    assert_ends(&pid);
    assert_eq!(unsafe { koja_command_notify_fd(handle) }, NO_ERRNO as i32);
}

#[test]
fn unknown_handle_fails_and_abandon_ignores_it() {
    let unknown = i64::MAX;
    let mut outputs = [ptr::null_mut::<u8>(); 2];

    assert_eq!(unsafe { koja_command_notify_fd(unknown) }, NO_ERRNO as i32);
    assert_eq!(
        unsafe { koja_command_finish(unknown, outputs.as_mut_ptr()) },
        NO_ERRNO,
    );
    unsafe { koja_command_abandon(unknown) };
}
