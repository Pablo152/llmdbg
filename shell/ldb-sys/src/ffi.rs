//! The glibc symbols this crate calls, declared by hand (no `libc` crate, PRD D1).
//!
//! Types follow the x86-64 Linux ABI: `int` is `i32`, `long` and `size_t` are 64 bits,
//! `pid_t` is `int`. Every function here is a plain glibc wrapper around one system call,
//! except `fork` (glibc's, so that its at-fork handlers keep glibc's own state, such as the
//! malloc arenas, consistent in the child) and `__errno_location`.

use std::ffi::{c_char, c_int, c_long, c_ulong, c_void};

/// `struct iovec`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct IoVec {
    pub base: *mut c_void,
    pub len: usize,
}

/// glibc's `sigset_t`: 1024 bits.
#[repr(C)]
pub struct SigSet {
    pub bits: [u64; 16],
}

/// glibc's `struct termios` (x86-64): 60 bytes.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Termios {
    pub c_iflag: u32,
    pub c_oflag: u32,
    pub c_cflag: u32,
    pub c_lflag: u32,
    pub c_line: u8,
    pub c_cc: [u8; 32],
    pub c_ispeed: u32,
    pub c_ospeed: u32,
}

extern "C" {
    pub fn __errno_location() -> *mut c_int;

    /// `long ptrace(enum __ptrace_request request, pid_t pid, void *addr, void *data)`,
    /// variadic in glibc's prototype, so declared variadic here (the x86-64 variadic call
    /// sequence sets `%al`).
    pub fn ptrace(request: c_int, ...) -> c_long;

    pub fn wait4(pid: c_int, status: *mut c_int, options: c_int, rusage: *mut c_void) -> c_int;
    pub fn kill(pid: c_int, sig: c_int) -> c_int;
    pub fn tgkill(tgid: c_int, tid: c_int, sig: c_int) -> c_int;
    pub fn personality(persona: c_ulong) -> c_int;
    pub fn gettid() -> c_int;

    pub fn process_vm_readv(
        pid: c_int,
        local_iov: *const IoVec,
        liovcnt: c_ulong,
        remote_iov: *const IoVec,
        riovcnt: c_ulong,
        flags: c_ulong,
    ) -> isize;
    pub fn process_vm_writev(
        pid: c_int,
        local_iov: *const IoVec,
        liovcnt: c_ulong,
        remote_iov: *const IoVec,
        riovcnt: c_ulong,
        flags: c_ulong,
    ) -> isize;

    // Used by `spawn` only; everything after `fork` in the child is async-signal-safe.
    pub fn fork() -> c_int;
    pub fn execve(path: *const c_char, argv: *const *const c_char, envp: *const *const c_char) -> c_int;
    pub fn _exit(status: c_int) -> !;
    pub fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    pub fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    pub fn dup2(oldfd: c_int, newfd: c_int) -> c_int;
    pub fn chdir(path: *const c_char) -> c_int;
    pub fn signal(sig: c_int, handler: usize) -> usize;
    pub fn sigprocmask(how: c_int, set: *const SigSet, old: *mut SigSet) -> c_int;

    // Pseudo-terminals for the inferior's output (the daemon).
    pub fn grantpt(fd: c_int) -> c_int;
    pub fn unlockpt(fd: c_int) -> c_int;
    pub fn ptsname_r(fd: c_int, buf: *mut c_char, len: usize) -> c_int;
    pub fn tcgetattr(fd: c_int, t: *mut Termios) -> c_int;
    pub fn tcsetattr(fd: c_int, action: c_int, t: *const Termios) -> c_int;
    pub fn cfmakeraw(t: *mut Termios);

    // Used by the daemon (ldbd): its own session and signal handling.
    pub fn setsid() -> c_int;
    /// Returns an error number (not -1 and errno).
    pub fn pthread_sigmask(how: c_int, set: *const SigSet, old: *mut SigSet) -> c_int;
    /// Returns an error number (not -1 and errno).
    pub fn sigwait(set: *const SigSet, sig: *mut c_int) -> c_int;

    // Read-only file mappings (the symbol index cache, ELF and .dwo files).
    pub fn mmap(addr: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, offset: i64) -> *mut c_void;
    pub fn munmap(addr: *mut c_void, len: usize) -> c_int;
    pub fn madvise(addr: *mut c_void, len: usize, advice: c_int) -> c_int;
}
