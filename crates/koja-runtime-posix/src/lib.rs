//! Koja process runtime. A cooperative coroutine scheduler with typed
//! mailboxes. Each process runs on its own stack and yields on
//! `receive` when its mailbox is empty.
//!
//! The [`intrinsics`] module holds C-ABI runtime helpers called
//! from LLVM-emitted IR (`Kernel.panic`, the `Bits` pack/concat
//! helpers).

mod command;
mod fault;
mod ffi;
mod format;
mod fs;
mod intrinsics;
mod log;
mod memory;
mod panic;
pub mod parse_text;
mod reactor;
mod scheduler;
pub mod signals;
mod socket;
mod string;
mod system;
mod trace;
mod tsan;
mod util;

// The wire message layer lives in the platform-agnostic core. This
// native adapter re-exports the module so `crate::wire` paths keep
// resolving.
pub(crate) use koja_runtime_core::wire;

// Shared with `koja-ir-eval` so both backends resolve codepoint
// ranges, search bytes, and check boundaries with identical semantics.
pub use string::{codepoint_range_to_bytes, find_bytes, is_utf8_boundary};

// Shared with `koja-ir-eval`, which drives the connect handshake and
// its deadline on its own reactor.
pub use socket::{ConnectProgress, connect_finish, connect_start};
// Shared with `koja-ir-eval`, whose own waits can fail a runtime call
// before the native function runs.
pub use util::failure;
