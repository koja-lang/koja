//! Externs declared in `lib/global/src/system/command.koja`.
//!
//! None of these functions blocks, so each one passes straight through
//! to the runtime. The wait for a child is a read on the notify
//! descriptor, which parks through `koja_fd_read` on eval's reactor.

use crate::externs::marshal::pass_through_externs;

pass_through_externs! {
    abandon => fn koja_command_abandon(handle: Int64) -> ();
    finish => fn koja_command_finish(handle: Int64, outputs: CPtr) -> Int64;
    notify_fd => fn koja_command_notify_fd(handle: Int64) -> Int32;
    start => fn koja_command_start(
        argv: CPtr,
        argv_len: Int64,
        cwd: CPtr,
        cwd_len: Int64,
        env: CPtr,
        env_len: Int64,
        timeout_ms: Int64,
    ) -> Int64;
}
