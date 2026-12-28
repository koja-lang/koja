//! Raw libc and platform FFI declarations used by the runtime.

use std::ffi::c_char;

/// IPv4 address family.
pub const AF_INET: i32 = 2;
/// Socket option level for TCP options.
pub const IPPROTO_TCP: i32 = 6;
/// TCP option that turns off Nagle's algorithm.
pub const TCP_NODELAY: i32 = 1;

#[cfg(target_os = "macos")]
mod platform {
    pub const SOL_SOCKET: i32 = 0xFFFF;
    pub const SO_REUSEADDR: i32 = 0x0004;
    pub const SO_ERROR: i32 = 0x1007;
    pub const O_NONBLOCK: i32 = 0x0004;
    pub const EAGAIN: i32 = 35;
    pub const EBADF: i32 = 9;
    pub const EINPROGRESS: i32 = 36;
    pub const EINTR: i32 = 4;
    pub const EINVAL: i32 = 22;
    pub const ENOTCONN: i32 = 57;
}

#[cfg(target_os = "linux")]
mod platform {
    pub const SOL_SOCKET: i32 = 1;
    pub const SO_REUSEADDR: i32 = 2;
    pub const SO_ERROR: i32 = 4;
    pub const O_NONBLOCK: i32 = 0x800;
    pub const EAGAIN: i32 = 11;
    pub const EBADF: i32 = 9;
    pub const EINPROGRESS: i32 = 115;
    pub const EINTR: i32 = 4;
    pub const EINVAL: i32 = 22;
    pub const ENOTCONN: i32 = 107;
}

pub use platform::*;

/// Get the flags of the descriptor itself, such as `FD_CLOEXEC`.
pub const F_GETFD: i32 = 1;
/// Set the flags of the descriptor itself.
pub const F_SETFD: i32 = 2;
/// Get file descriptor flags.
pub const F_GETFL: i32 = 3;
/// Set file descriptor flags.
pub const F_SETFL: i32 = 4;
/// Descriptor flag that closes the descriptor in a child program at
/// `exec`.
pub const FD_CLOEXEC: i32 = 1;

/// BSD `sockaddr_in` (macOS: includes `sin_len` field).
#[cfg(target_os = "macos")]
#[repr(C)]
pub struct SockaddrIn {
    pub sin_len: u8,
    pub sin_family: u8,
    pub sin_port: u16,
    pub sin_addr: u32,
    pub sin_zero: [u8; 8],
}

/// Linux `sockaddr_in` (no `sin_len` field, `sin_family` is `u16`).
#[cfg(target_os = "linux")]
#[repr(C)]
pub struct SockaddrIn {
    pub sin_family: u16,
    pub sin_port: u16,
    pub sin_addr: u32,
    pub sin_zero: [u8; 8],
}

/// POSIX `addrinfo` returned by `getaddrinfo`.
///
/// Field order differs between macOS and Linux:
/// - macOS: canonname, addr, next
/// - Linux: addr, canonname, next
#[cfg(target_os = "macos")]
#[repr(C)]
pub struct Addrinfo {
    pub ai_flags: i32,
    pub ai_family: i32,
    pub ai_socktype: i32,
    pub ai_protocol: i32,
    pub ai_addrlen: u32,
    pub ai_canonname: *mut u8,
    pub ai_addr: *mut u8,
    pub ai_next: *mut Addrinfo,
}

#[cfg(target_os = "linux")]
#[repr(C)]
pub struct Addrinfo {
    pub ai_flags: i32,
    pub ai_family: i32,
    pub ai_socktype: i32,
    pub ai_protocol: i32,
    pub ai_addrlen: u32,
    pub ai_addr: *mut u8,
    pub ai_canonname: *mut u8,
    pub ai_next: *mut Addrinfo,
}

unsafe extern "C" {
    pub fn koja_context_switch(save_sp: *mut *mut u8, load_sp: *mut u8);

    /// First-switch landing pad on a fresh process stack (`src/arch/*.s`).
    /// Never called from Rust. Its address seeds the fabricated frame's
    /// return slot in `init_process_stack`.
    pub fn koja_process_start();

    /// Seed this worker thread's `koja_reductions_left` budget. The counter
    /// is a C thread-local (`reductions.c`) so compiled x86_64 process code
    /// can decrement it inline. The runtime only ever writes it through
    /// here. aarch64 keeps the budget in a reserved register instead.
    #[cfg(target_arch = "x86_64")]
    pub fn koja_seed_reductions(budget: u32);

    pub fn fflush(stream: *mut u8) -> i32;
    pub fn setvbuf(stream: *mut u8, buf: *mut u8, mode: i32, size: usize) -> i32;

    #[link_name = "accept"]
    pub fn libc_accept(fd: i32, addr: *mut u8, addrlen: *mut u32) -> i32;
    #[link_name = "bind"]
    pub fn libc_bind(fd: i32, addr: *const u8, addrlen: u32) -> i32;
    #[link_name = "close"]
    pub fn libc_close(fd: i32) -> i32;
    #[link_name = "connect"]
    pub fn libc_connect(fd: i32, addr: *const u8, addrlen: u32) -> i32;
    #[link_name = "freeaddrinfo"]
    pub fn libc_freeaddrinfo(res: *mut Addrinfo);
    #[link_name = "getaddrinfo"]
    pub fn libc_getaddrinfo(
        node: *const c_char,
        service: *const c_char,
        hints: *const Addrinfo,
        res: *mut *mut Addrinfo,
    ) -> i32;
    #[link_name = "gethostname"]
    pub fn libc_gethostname(name: *mut c_char, len: usize) -> i32;
    #[link_name = "getpeername"]
    pub fn libc_getpeername(fd: i32, addr: *mut u8, addrlen: *mut u32) -> i32;
    #[link_name = "listen"]
    pub fn libc_listen(fd: i32, backlog: i32) -> i32;
    #[link_name = "read"]
    pub fn libc_read(fd: i32, buf: *mut u8, count: usize) -> isize;
    #[link_name = "recvfrom"]
    pub fn libc_recvfrom(
        fd: i32,
        buf: *mut u8,
        len: usize,
        flags: i32,
        addr: *mut u8,
        addrlen: *mut u32,
    ) -> isize;
    #[link_name = "sendto"]
    pub fn libc_sendto(
        fd: i32,
        buf: *const u8,
        len: usize,
        flags: i32,
        addr: *const u8,
        addrlen: u32,
    ) -> isize;
    #[link_name = "setsockopt"]
    pub fn libc_setsockopt(
        fd: i32,
        level: i32,
        optname: i32,
        optval: *const u8,
        optlen: u32,
    ) -> i32;
    #[link_name = "socket"]
    pub fn libc_socket(domain: i32, sock_type: i32, protocol: i32) -> i32;
    #[link_name = "write"]
    pub fn libc_write(fd: i32, buf: *const u8, count: usize) -> isize;
    #[link_name = "fcntl"]
    pub fn libc_fcntl(fd: i32, cmd: i32, ...) -> i32;
    #[cfg(target_os = "macos")]
    #[link_name = "getentropy"]
    pub fn libc_getentropy(buf: *mut u8, buflen: usize) -> i32;

    #[cfg(target_os = "linux")]
    #[link_name = "getrandom"]
    pub fn libc_getrandom(buf: *mut u8, buflen: usize, flags: u32) -> isize;

    #[link_name = "getsockopt"]
    pub fn libc_getsockopt(
        fd: i32,
        level: i32,
        optname: i32,
        optval: *mut u8,
        optlen: *mut u32,
    ) -> i32;
}

/// Returns the current `errno` value for this thread.
///
/// `#[inline(never)]` is load-bearing. `errno` is thread-local, and std
/// lets the compiler reuse its address for a whole function. Inlined
/// into a caller that waits in `io_block`, a read after the wait would
/// use the address of the worker the process ran on before. See the
/// TLS caching note in [`crate::scheduler`].
#[expect(clippy::disallowed_methods)]
#[inline(never)]
pub fn get_errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

/// Returns the current `errno` of this thread as an `io::Error`. The
/// runtime calls this in place of `io::Error::last_os_error`, which has
/// the hazard that [`get_errno`] describes.
pub fn last_os_error() -> std::io::Error {
    std::io::Error::from_raw_os_error(get_errno())
}

/// Marks a file descriptor close-on-exec via `fcntl`, so a child
/// program that `System.Command` starts does not inherit it.
///
/// The flag is set after the descriptor exists. A child that another
/// thread starts between the two calls still inherits the descriptor.
pub fn set_cloexec(fd: i32) {
    unsafe {
        let flags = libc_fcntl(fd, F_GETFD);
        if flags >= 0 {
            libc_fcntl(fd, F_SETFD, flags | FD_CLOEXEC);
        }
    }
}

/// Sets a file descriptor to non-blocking mode via `fcntl`.
pub fn set_nonblocking(fd: i32) {
    unsafe {
        let flags = libc_fcntl(fd, F_GETFL);
        if flags >= 0 {
            libc_fcntl(fd, F_SETFL, flags | O_NONBLOCK);
        }
    }
}
