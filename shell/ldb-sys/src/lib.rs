//! Raw Linux x86-64 system calls for the debugger shell: the only crate of llmdbg that
//! contains `unsafe` code (PRD section 7.2, decision D1: no external crates).
//!
//! # Approach
//!
//! The needed glibc functions are declared by hand in an `extern "C"` block (`ffi`); the
//! standard library already links glibc, so nothing new is linked. The alternative, raw
//! `syscall` instructions through `core::arch::asm!`, was rejected: `fork` must go through
//! glibc so that glibc's at-fork handlers keep its internal locks (malloc arenas, stdio) in a
//! consistent state in the child of a multi-threaded process, and the glibc wrappers already
//! give the errno convention, `EINTR` behaviour and ABI details (variadic `ptrace`) for free.
//! Where the standard library has a safe API it is used instead (files, `/proc`, pipes,
//! threads); `/proc/<pid>/mem` access lives in `ldb-target` through `std::fs::File`.
//!
//! Every wrapper is safe: it takes and returns plain values or Rust references, and every
//! request that makes the kernel write into our memory is given a pointer to a correctly
//! sized local. Errors are `Errno`.
//!
//! # Layouts
//!
//! `UserRegs` (`struct user_regs_struct`), `UserFpRegs` (`struct user_fpregs_struct`) and
//! `SigInfo` (`siginfo_t`) are defined here with `#[repr(C)]`; the unit tests check their
//! sizes and field offsets and cross-check the values against a live traced process.

use std::ffi::{c_char, c_int, c_ulong, c_void, CStr, CString};
use std::fmt;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, RawFd};

mod ffi;
pub mod consts;

pub use consts::*;

/// A process or thread id.
pub type Pid = i32;

/// A Linux error number.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Errno(pub i32);

impl Errno {
    pub const EPERM: Errno = Errno(1);
    pub const ESRCH: Errno = Errno(3);
    pub const EINTR: Errno = Errno(4);
    pub const EIO: Errno = Errno(5);
    pub const ECHILD: Errno = Errno(10);
    pub const EAGAIN: Errno = Errno(11);
    pub const EFAULT: Errno = Errno(14);
    pub const EBUSY: Errno = Errno(16);
    pub const EINVAL: Errno = Errno(22);
    pub const ENOSPC: Errno = Errno(28);
    pub const ENOSYS: Errno = Errno(38);

    /// The calling thread's `errno`.
    pub fn last() -> Errno {
        // SAFETY: `__errno_location` returns a valid pointer to the calling thread's errno.
        Errno(unsafe { *ffi::__errno_location() })
    }

    fn clear() {
        // SAFETY: as in `last`; writing 0 to errno is always allowed.
        unsafe { *ffi::__errno_location() = 0 }
    }
}

impl fmt::Debug for Errno {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Errno({}: {})", self.0, std::io::Error::from_raw_os_error(self.0))
    }
}

impl fmt::Display for Errno {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", std::io::Error::from_raw_os_error(self.0))
    }
}

impl std::error::Error for Errno {}

impl From<Errno> for std::io::Error {
    fn from(e: Errno) -> std::io::Error {
        std::io::Error::from_raw_os_error(e.0)
    }
}

fn check(r: c_int) -> Result<c_int, Errno> {
    if r == -1 {
        Err(Errno::last())
    } else {
        Ok(r)
    }
}

// ---------------------------------------------------------------------------------------
// Kernel structures
// ---------------------------------------------------------------------------------------

/// `struct user_regs_struct` (x86-64): the `NT_PRSTATUS` register set, also the first 216
/// bytes of `struct user` as seen by `PTRACE_PEEKUSER`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UserRegs {
    pub r15: u64,
    pub r14: u64,
    pub r13: u64,
    pub r12: u64,
    pub rbp: u64,
    pub rbx: u64,
    pub r11: u64,
    pub r10: u64,
    pub r9: u64,
    pub r8: u64,
    pub rax: u64,
    pub rcx: u64,
    pub rdx: u64,
    pub rsi: u64,
    pub rdi: u64,
    pub orig_rax: u64,
    pub rip: u64,
    pub cs: u64,
    pub eflags: u64,
    pub rsp: u64,
    pub ss: u64,
    pub fs_base: u64,
    pub gs_base: u64,
    pub ds: u64,
    pub es: u64,
    pub fs: u64,
    pub gs: u64,
}

/// `struct user_fpregs_struct` (x86-64): the `NT_PRFPREG` register set, the FXSAVE layout.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UserFpRegs {
    pub cwd: u16,
    pub swd: u16,
    pub ftw: u16,
    pub fop: u16,
    pub rip: u64,
    pub rdp: u64,
    pub mxcsr: u32,
    pub mxcr_mask: u32,
    /// 8 x87 registers, 16 bytes each (10 used).
    pub st_space: [u32; 32],
    /// 16 XMM registers, 16 bytes each.
    pub xmm_space: [u32; 64],
    pub padding: [u32; 24],
}

impl Default for UserFpRegs {
    fn default() -> UserFpRegs {
        UserFpRegs {
            cwd: 0,
            swd: 0,
            ftw: 0,
            fop: 0,
            rip: 0,
            rdp: 0,
            mxcsr: 0,
            mxcr_mask: 0,
            st_space: [0; 32],
            xmm_space: [0; 64],
            padding: [0; 24],
        }
    }
}

impl UserFpRegs {
    /// XMM register `n` (0 to 15) as 16 little-endian bytes.
    pub fn xmm(&self, n: usize) -> [u8; 16] {
        let mut out = [0u8; 16];
        for i in 0..4 {
            out[i * 4..i * 4 + 4].copy_from_slice(&self.xmm_space[n * 4 + i].to_le_bytes());
        }
        out
    }
}

/// `siginfo_t` (128 bytes). The union starts at offset 16; the accessors read the members
/// the debugger needs.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct SigInfo {
    pub si_signo: i32,
    pub si_errno: i32,
    pub si_code: i32,
    _pad: i32,
    pub fields: [u64; 14],
}

impl SigInfo {
    /// `si_addr` (SIGSEGV, SIGBUS, SIGILL, SIGFPE, SIGTRAP): the fault address.
    pub fn addr(&self) -> u64 {
        self.fields[0]
    }
    /// `si_pid` (signals sent by `kill`, `tgkill`, `sigqueue`, and SIGCHLD).
    pub fn pid(&self) -> i32 {
        self.fields[0] as u32 as i32
    }
    /// `si_uid`.
    pub fn uid(&self) -> u32 {
        (self.fields[0] >> 32) as u32
    }
    /// `si_status` (SIGCHLD).
    pub fn status(&self) -> i32 {
        self.fields[1] as u32 as i32
    }
}

impl fmt::Debug for SigInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SigInfo")
            .field("si_signo", &self.si_signo)
            .field("si_errno", &self.si_errno)
            .field("si_code", &self.si_code)
            .field("addr_or_pid", &format_args!("{:#x}", self.fields[0]))
            .finish()
    }
}

// ---------------------------------------------------------------------------------------
// ptrace
// ---------------------------------------------------------------------------------------

/// The requests whose `addr` and `data` arguments are plain integers (never pointers the
/// kernel writes through). `PTRACE_PEEKUSER` is included because glibc's wrapper passes its
/// own local as the result pointer and ignores `data`.
fn ptrace_scalar(request: c_int, pid: Pid, addr: u64, data: u64) -> Result<i64, Errno> {
    debug_assert!(matches!(
        request,
        PTRACE_PEEKUSER
            | PTRACE_POKEUSER
            | PTRACE_CONT
            | PTRACE_KILL
            | PTRACE_SINGLESTEP
            | PTRACE_ATTACH
            | PTRACE_DETACH
            | PTRACE_SETOPTIONS
            | PTRACE_SEIZE
            | PTRACE_INTERRUPT
            | PTRACE_LISTEN
    ));
    Errno::clear();
    // SAFETY: for the requests above the kernel reads `addr`/`data` as integers only (and
    // for PEEKUSER glibc substitutes a pointer to its own local), so no memory of this
    // process is written through them.
    let r = unsafe { ffi::ptrace(request, pid, addr as usize as *mut c_void, data as usize as *mut c_void) };
    if r == -1 {
        let e = Errno::last();
        // PEEKUSER can legitimately return -1; glibc sets errno to 0 on success.
        if e.0 != 0 {
            return Err(e);
        }
    }
    Ok(r)
}

/// `PTRACE_SEIZE` with the given `PTRACE_O_*` options: trace `pid` without stopping it.
pub fn ptrace_seize(pid: Pid, options: u64) -> Result<(), Errno> {
    ptrace_scalar(PTRACE_SEIZE, pid, 0, options).map(drop)
}

/// `PTRACE_ATTACH` (sends SIGSTOP). Prefer `ptrace_seize`.
pub fn ptrace_attach(pid: Pid) -> Result<(), Errno> {
    ptrace_scalar(PTRACE_ATTACH, pid, 0, 0).map(drop)
}

/// `PTRACE_INTERRUPT`: make a seized tracee stop (`PTRACE_EVENT_STOP`).
pub fn ptrace_interrupt(tid: Pid) -> Result<(), Errno> {
    ptrace_scalar(PTRACE_INTERRUPT, tid, 0, 0).map(drop)
}

/// `PTRACE_DETACH`, delivering `sig` (0 for none).
pub fn ptrace_detach(tid: Pid, sig: i32) -> Result<(), Errno> {
    ptrace_scalar(PTRACE_DETACH, tid, 0, sig as u64).map(drop)
}

/// `PTRACE_CONT`, delivering `sig` (0 for none).
pub fn ptrace_cont(tid: Pid, sig: i32) -> Result<(), Errno> {
    ptrace_scalar(PTRACE_CONT, tid, 0, sig as u64).map(drop)
}

/// `PTRACE_SINGLESTEP`, delivering `sig` (0 for none).
pub fn ptrace_singlestep(tid: Pid, sig: i32) -> Result<(), Errno> {
    ptrace_scalar(PTRACE_SINGLESTEP, tid, 0, sig as u64).map(drop)
}

/// `PTRACE_LISTEN`: restart a tracee in group-stop without letting it run.
pub fn ptrace_listen(tid: Pid) -> Result<(), Errno> {
    ptrace_scalar(PTRACE_LISTEN, tid, 0, 0).map(drop)
}

/// `PTRACE_KILL` (deprecated; `kill(pid, SIGKILL)` is preferred).
pub fn ptrace_kill(tid: Pid) -> Result<(), Errno> {
    ptrace_scalar(PTRACE_KILL, tid, 0, 0).map(drop)
}

/// `PTRACE_SETOPTIONS`.
pub fn ptrace_setoptions(tid: Pid, options: u64) -> Result<(), Errno> {
    ptrace_scalar(PTRACE_SETOPTIONS, tid, 0, options).map(drop)
}

/// `PTRACE_PEEKUSER`: the word at `offset` in `struct user` (registers, debug registers).
pub fn ptrace_peekuser(tid: Pid, offset: u64) -> Result<u64, Errno> {
    ptrace_scalar(PTRACE_PEEKUSER, tid, offset, 0).map(|v| v as u64)
}

/// `PTRACE_POKEUSER`.
pub fn ptrace_pokeuser(tid: Pid, offset: u64, value: u64) -> Result<(), Errno> {
    ptrace_scalar(PTRACE_POKEUSER, tid, offset, value).map(drop)
}

/// Debug register `n` (0-7) through `PTRACE_PEEKUSER`.
pub fn get_debugreg(tid: Pid, n: usize) -> Result<u64, Errno> {
    ptrace_peekuser(tid, USER_DEBUGREG_OFFSET + 8 * n as u64)
}

/// Writes debug register `n` (0-7) through `PTRACE_POKEUSER`.
pub fn set_debugreg(tid: Pid, n: usize, value: u64) -> Result<(), Errno> {
    ptrace_pokeuser(tid, USER_DEBUGREG_OFFSET + 8 * n as u64, value)
}

/// `PTRACE_GETEVENTMSG`: the new thread or child id after a clone/fork/vfork event, the
/// former thread id after an exec event, the exit status after an exit event.
pub fn ptrace_geteventmsg(tid: Pid) -> Result<u64, Errno> {
    let mut msg: u64 = 0;
    // SAFETY: the kernel writes one `unsigned long` (8 bytes) to `data`, which points to
    // the local `msg`.
    let r = unsafe { ffi::ptrace(PTRACE_GETEVENTMSG, tid, std::ptr::null_mut::<c_void>(), &mut msg as *mut u64) };
    if r == -1 {
        return Err(Errno::last());
    }
    Ok(msg)
}

/// `PTRACE_GETSIGINFO`.
pub fn ptrace_getsiginfo(tid: Pid) -> Result<SigInfo, Errno> {
    let mut si = SigInfo::default();
    // SAFETY: the kernel writes a 128-byte `siginfo_t` to `data`, which points to `si`,
    // a 128-byte `#[repr(C)]` struct (size checked by the tests).
    let r = unsafe { ffi::ptrace(PTRACE_GETSIGINFO, tid, std::ptr::null_mut::<c_void>(), &mut si as *mut SigInfo) };
    if r == -1 {
        return Err(Errno::last());
    }
    Ok(si)
}

/// `PTRACE_GETREGSET` of register set `nt` (`NT_*`) into `buf`; returns the number of bytes
/// the kernel filled in.
pub fn ptrace_getregset(tid: Pid, nt: u32, buf: &mut [u8]) -> Result<usize, Errno> {
    let mut iov = ffi::IoVec { base: buf.as_mut_ptr().cast(), len: buf.len() };
    // SAFETY: the kernel writes at most `iov.len` bytes to `iov.base`, which is `buf`, and
    // updates `iov.len`, a local.
    let r = unsafe { ffi::ptrace(PTRACE_GETREGSET, tid, nt as usize as *mut c_void, &mut iov as *mut ffi::IoVec) };
    if r == -1 {
        return Err(Errno::last());
    }
    Ok(iov.len)
}

/// `PTRACE_SETREGSET` of register set `nt` from `buf`.
pub fn ptrace_setregset(tid: Pid, nt: u32, buf: &[u8]) -> Result<(), Errno> {
    let mut iov = ffi::IoVec { base: buf.as_ptr() as *mut c_void, len: buf.len() };
    // SAFETY: the kernel only reads `iov.len` bytes from `iov.base` (`buf`) for SETREGSET;
    // it may write `iov.len`, a local.
    let r = unsafe { ffi::ptrace(PTRACE_SETREGSET, tid, nt as usize as *mut c_void, &mut iov as *mut ffi::IoVec) };
    if r == -1 {
        return Err(Errno::last());
    }
    Ok(())
}

/// Private marker for the register structs: `#[repr(C)]`, integers only, no padding
/// (sizes and offsets checked by the tests), so every byte pattern is a valid value.
trait PlainData: Copy {}
impl PlainData for UserRegs {}
impl PlainData for UserFpRegs {}

fn as_bytes_mut<T: PlainData>(v: &mut T) -> &mut [u8] {
    // SAFETY: `T: PlainData` has no padding and accepts any bytes; the slice covers exactly
    // the object and borrows it mutably for its lifetime.
    unsafe { std::slice::from_raw_parts_mut((v as *mut T).cast::<u8>(), std::mem::size_of::<T>()) }
}

fn as_bytes<T: PlainData>(v: &T) -> &[u8] {
    // SAFETY: as in `as_bytes_mut`, read-only.
    unsafe { std::slice::from_raw_parts((v as *const T).cast::<u8>(), std::mem::size_of::<T>()) }
}

/// The general registers (`NT_PRSTATUS`).
pub fn get_regs(tid: Pid) -> Result<UserRegs, Errno> {
    let mut regs = UserRegs::default();
    let n = ptrace_getregset(tid, NT_PRSTATUS, as_bytes_mut(&mut regs))?;
    if n != std::mem::size_of::<UserRegs>() {
        return Err(Errno::EIO);
    }
    Ok(regs)
}

/// Writes the general registers (`NT_PRSTATUS`).
pub fn set_regs(tid: Pid, regs: &UserRegs) -> Result<(), Errno> {
    ptrace_setregset(tid, NT_PRSTATUS, as_bytes(regs))
}

/// The x87/SSE registers (`NT_PRFPREG`, FXSAVE layout).
pub fn get_fpregs(tid: Pid) -> Result<UserFpRegs, Errno> {
    let mut regs = UserFpRegs::default();
    let n = ptrace_getregset(tid, NT_PRFPREG, as_bytes_mut(&mut regs))?;
    if n != std::mem::size_of::<UserFpRegs>() {
        return Err(Errno::EIO);
    }
    Ok(regs)
}

/// Writes the x87/SSE registers (`NT_PRFPREG`).
pub fn set_fpregs(tid: Pid, regs: &UserFpRegs) -> Result<(), Errno> {
    ptrace_setregset(tid, NT_PRFPREG, as_bytes(regs))
}

/// The XSAVE area (`NT_X86_XSTATE`), raw, as long as the kernel reports it.
pub fn get_xstate(tid: Pid) -> Result<Vec<u8>, Errno> {
    let mut buf = vec![0u8; XSTATE_MAX];
    let n = ptrace_getregset(tid, NT_X86_XSTATE, &mut buf)?;
    buf.truncate(n);
    Ok(buf)
}

/// Writes the XSAVE area (`NT_X86_XSTATE`); `area` must be the size `get_xstate` returned.
pub fn set_xstate(tid: Pid, area: &[u8]) -> Result<(), Errno> {
    ptrace_setregset(tid, NT_X86_XSTATE, area)
}

// ---------------------------------------------------------------------------------------
// Waiting, signals, personality
// ---------------------------------------------------------------------------------------

/// `wait4(pid, &status, options, NULL)`, retried on `EINTR`. `Ok(None)` when `WNOHANG` is
/// given and nothing is ready; otherwise `Ok(Some((pid, status)))`.
pub fn waitpid(pid: Pid, options: i32) -> Result<Option<(Pid, i32)>, Errno> {
    loop {
        let mut status: c_int = 0;
        // SAFETY: `status` is a valid `int` to write; `rusage` may be NULL.
        let r = unsafe { ffi::wait4(pid, &mut status, options, std::ptr::null_mut()) };
        if r > 0 {
            return Ok(Some((r, status)));
        }
        if r == 0 {
            return Ok(None);
        }
        let e = Errno::last();
        if e != Errno::EINTR {
            return Err(e);
        }
    }
}

/// `kill(pid, sig)`.
pub fn kill(pid: Pid, sig: i32) -> Result<(), Errno> {
    // SAFETY: plain integer arguments.
    check(unsafe { ffi::kill(pid, sig) }).map(drop)
}

/// `tgkill(tgid, tid, sig)`: signal one thread.
pub fn tgkill(tgid: Pid, tid: Pid, sig: i32) -> Result<(), Errno> {
    // SAFETY: plain integer arguments.
    check(unsafe { ffi::tgkill(tgid, tid, sig) }).map(drop)
}

/// A pseudo-terminal pair in raw mode (no echo, no `\n` -> `\r\n`): `(master, slave)`.
/// The master is non-blocking. A program whose stdout is the slave sees a terminal, so
/// its C library line-buffers stdout; reading the master yields what it wrote, and fails
/// with `EIO` once every slave descriptor is closed. Both descriptors are close-on-exec.
pub fn open_pty() -> Result<(std::os::fd::OwnedFd, std::os::fd::OwnedFd), Errno> {
    use std::os::unix::fs::OpenOptionsExt;
    const O_NOCTTY: i32 = 0o400;
    const O_NONBLOCK: i32 = 0o4000;
    let io = |e: std::io::Error| Errno(e.raw_os_error().unwrap_or(5));
    let master = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(O_NOCTTY | O_NONBLOCK)
        .open("/dev/ptmx")
        .map_err(io)?;
    let fd = master.as_raw_fd();
    // SAFETY: `fd` is an open /dev/ptmx descriptor owned by `master`, alive for the calls.
    if unsafe { ffi::grantpt(fd) } != 0 || unsafe { ffi::unlockpt(fd) } != 0 {
        return Err(Errno::last());
    }
    let mut buf = [0 as c_char; 128];
    // SAFETY: `buf` is a writable buffer of `buf.len()` bytes; ptsname_r writes a
    // terminated string of at most that length.
    let r = unsafe { ffi::ptsname_r(fd, buf.as_mut_ptr(), buf.len()) };
    if r != 0 {
        return Err(Errno(r));
    }
    // SAFETY: ptsname_r succeeded, so `buf` holds a terminated string.
    let name = unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned();
    let slave = std::fs::OpenOptions::new().read(true).write(true).custom_flags(O_NOCTTY).open(&name).map_err(io)?;
    let mut t = std::mem::MaybeUninit::<ffi::Termios>::zeroed();
    // SAFETY: `t` is a correctly sized termios buffer; the slave descriptor is open.
    if unsafe { ffi::tcgetattr(slave.as_raw_fd(), t.as_mut_ptr()) } != 0 {
        return Err(Errno::last());
    }
    // SAFETY: tcgetattr filled `t`; cfmakeraw only edits the struct.
    let mut t = unsafe { t.assume_init() };
    // SAFETY: `t` is a valid termios.
    unsafe { ffi::cfmakeraw(&mut t) };
    // SAFETY: `t` is a valid termios; TCSANOW is 0.
    if unsafe { ffi::tcsetattr(slave.as_raw_fd(), 0, &t) } != 0 {
        return Err(Errno::last());
    }
    Ok((master.into(), slave.into()))
}

/// `setsid()`: makes the calling process the leader of a new session and process group,
/// detached from any controlling terminal (the daemon, so that the client's terminal or
/// process group going away does not signal it). Fails with `EPERM` for a process group
/// leader.
pub fn setsid() -> Result<Pid, Errno> {
    // SAFETY: no arguments; only changes the calling process's session.
    check(unsafe { ffi::setsid() })
}

fn sigset_of(sigs: &[i32]) -> Result<ffi::SigSet, Errno> {
    let mut set = ffi::SigSet { bits: [0; 16] };
    for &s in sigs {
        if !(1..=1024).contains(&s) {
            return Err(Errno::EINVAL);
        }
        let b = (s - 1) as usize;
        set.bits[b / 64] |= 1u64 << (b % 64);
    }
    Ok(set)
}

/// Blocks `sigs` in the calling thread. Threads created afterwards inherit the mask, so a
/// process that calls this first in `main` has the signals blocked everywhere and can take
/// them synchronously with `wait_signal`.
pub fn block_signals(sigs: &[i32]) -> Result<(), Errno> {
    let set = sigset_of(sigs)?;
    // SAFETY: `set` is a valid sigset_t; the old mask is not requested.
    let r = unsafe { ffi::pthread_sigmask(SIG_BLOCK, &set, std::ptr::null_mut()) };
    if r == 0 {
        Ok(())
    } else {
        Err(Errno(r))
    }
}

/// `sigwait`: waits until one of `sigs` (which must be blocked) is pending for the calling
/// thread or the process, takes it and returns its number.
pub fn wait_signal(sigs: &[i32]) -> Result<i32, Errno> {
    let set = sigset_of(sigs)?;
    let mut sig: c_int = 0;
    loop {
        // SAFETY: `set` is a valid sigset_t and `sig` a valid out-pointer to an int.
        let r = unsafe { ffi::sigwait(&set, &mut sig) };
        if r == 0 {
            return Ok(sig);
        }
        if r != Errno::EINTR.0 {
            return Err(Errno(r));
        }
    }
}

/// `gettid()`: the calling thread's id (the id `/proc/<pid>/status` shows as `TracerPid`
/// of the threads it traces).
pub fn gettid() -> Pid {
    // SAFETY: no arguments, cannot fail.
    unsafe { ffi::gettid() }
}

/// `personality(persona)`; `personality(0xffffffff)` queries without changing.
pub fn personality(persona: u64) -> Result<i32, Errno> {
    // SAFETY: plain integer argument; only changes the calling process's personality.
    check(unsafe { ffi::personality(persona as c_ulong) })
}

// ---------------------------------------------------------------------------------------
// Cross-process memory
// ---------------------------------------------------------------------------------------

/// `process_vm_readv` from the ranges `remote` (address, length) of process `pid` into
/// `local`, in order. Returns the number of bytes read: the transfer stops at the first
/// range element that cannot be read (partial transfers are at the granularity of the
/// elements, so callers wanting precise fault positions split ranges at page boundaries).
pub fn process_vm_readv(pid: Pid, local: &mut [u8], remote: &[(u64, usize)]) -> Result<usize, Errno> {
    let total: usize = remote.iter().map(|r| r.1).sum();
    if total > local.len() || remote.len() > IOV_MAX {
        return Err(Errno::EINVAL);
    }
    let liov = ffi::IoVec { base: local.as_mut_ptr().cast(), len: total };
    let riov: Vec<ffi::IoVec> =
        remote.iter().map(|&(a, n)| ffi::IoVec { base: a as usize as *mut c_void, len: n }).collect();
    // SAFETY: the kernel writes at most `liov.len` <= `local.len()` bytes into `local`; the
    // remote iovecs address the other process and are only read by the kernel.
    let r = unsafe { ffi::process_vm_readv(pid, &liov, 1, riov.as_ptr(), riov.len() as c_ulong, 0) };
    if r < 0 {
        return Err(Errno::last());
    }
    Ok(r as usize)
}

/// `process_vm_writev` of `local` to the ranges `remote` of process `pid`, in order.
/// Fails with `EFAULT` on read-only pages (use `/proc/<pid>/mem` for those).
pub fn process_vm_writev(pid: Pid, local: &[u8], remote: &[(u64, usize)]) -> Result<usize, Errno> {
    let total: usize = remote.iter().map(|r| r.1).sum();
    if total > local.len() || remote.len() > IOV_MAX {
        return Err(Errno::EINVAL);
    }
    let liov = ffi::IoVec { base: local.as_ptr() as *mut c_void, len: total };
    let riov: Vec<ffi::IoVec> =
        remote.iter().map(|&(a, n)| ffi::IoVec { base: a as usize as *mut c_void, len: n }).collect();
    // SAFETY: the kernel only reads `liov.len` <= `local.len()` bytes from `local`; the
    // remote iovecs address the other process.
    let r = unsafe { ffi::process_vm_writev(pid, &liov, 1, riov.as_ptr(), riov.len() as c_ulong, 0) };
    if r < 0 {
        return Err(Errno::last());
    }
    Ok(r as usize)
}

// ---------------------------------------------------------------------------------------
// Launching a process that waits to be seized
// ---------------------------------------------------------------------------------------

/// What to run in `spawn_paused`.
pub struct SpawnSpec<'a> {
    /// Path of the executable (no `PATH` search).
    pub path: &'a CStr,
    /// `argv`, including `argv[0]`.
    pub argv: &'a [CString],
    /// The complete environment, as `NAME=value` strings.
    pub envp: &'a [CString],
    /// Working directory for the child, if not inherited.
    pub cwd: Option<&'a CStr>,
    /// File descriptors to install as the child's 0, 1, 2 (`None`: inherit).
    pub stdio: [Option<RawFd>; 3],
    /// Set `ADDR_NO_RANDOMIZE` in the child's personality before `execve`.
    pub disable_aslr: bool,
}

/// A forked child blocked before `execve` until `release` is called. Dropping it without
/// releasing makes the child exit (status 126) without running the program.
pub struct PausedChild {
    pid: Pid,
    go: Option<std::io::PipeWriter>,
    err: std::io::PipeReader,
}

impl PausedChild {
    pub fn pid(&self) -> Pid {
        self.pid
    }

    /// Lets the child continue to `execve`.
    pub fn release(&mut self) -> std::io::Result<()> {
        if let Some(mut go) = self.go.take() {
            go.write_all(b"g")?;
        }
        Ok(())
    }

    /// The `execve` error of the child, if it failed. Blocks until the child has either
    /// exec'd (the error pipe is close-on-exec, so it reads end-of-file) or exited, so call
    /// it only after observing one of those.
    pub fn exec_error(&mut self) -> Option<Errno> {
        let mut buf = Vec::new();
        let _ = self.err.read_to_end(&mut buf);
        if buf.len() >= 4 {
            Some(Errno(i32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]])))
        } else {
            None
        }
    }
}

/// Everything the child needs, prepared before `fork` so the child never allocates.
struct ChildPlan {
    path: *const c_char,
    argv: Vec<*const c_char>,
    envp: Vec<*const c_char>,
    cwd: *const c_char,
    stdio: [RawFd; 3],
    disable_aslr: bool,
    go_fd: RawFd,
    err_fd: RawFd,
}

/// Forks a child that blocks reading a pipe and then `execve`s `spec.path`. The caller
/// traces it (for example `PTRACE_SEIZE` with `PTRACE_O_TRACEEXEC`) and calls `release`.
///
/// Why `fork` and not `vfork`/`clone(CLONE_VM | CLONE_VFORK)` or `PTRACE_TRACEME`: the child
/// must wait for the parent to seize it before it execs (a seized tracee supports
/// `PTRACE_INTERRUPT` and `PTRACE_LISTEN`; a `PTRACE_TRACEME` tracee does not), and a vfork
/// parent is suspended until the child execs, which would deadlock. `fork` copies the page
/// tables of a large debugger; that cost is accepted.
///
/// The parent is multi-threaded, so between `fork` and `execve` the child (one thread, a
/// copy of the caller) may only call async-signal-safe functions: it uses `read`, `write`,
/// `sigprocmask`, `signal`, `personality`, `chdir`, `dup2`, `execve` and `_exit`, touches
/// only memory prepared before the fork, never allocates, never panics and never unwinds.
pub fn spawn_paused(spec: &SpawnSpec<'_>) -> Result<PausedChild, Errno> {
    let (go_r, go_w) = std::io::pipe().map_err(io_errno)?;
    let (err_r, err_w) = std::io::pipe().map_err(io_errno)?;
    let mut argv: Vec<*const c_char> = spec.argv.iter().map(|a| a.as_ptr()).collect();
    argv.push(std::ptr::null());
    let mut envp: Vec<*const c_char> = spec.envp.iter().map(|a| a.as_ptr()).collect();
    envp.push(std::ptr::null());
    let plan = ChildPlan {
        path: spec.path.as_ptr(),
        argv,
        envp,
        cwd: spec.cwd.map_or(std::ptr::null(), |c| c.as_ptr()),
        stdio: [spec.stdio[0].unwrap_or(-1), spec.stdio[1].unwrap_or(-1), spec.stdio[2].unwrap_or(-1)],
        disable_aslr: spec.disable_aslr,
        go_fd: go_r.as_raw_fd(),
        err_fd: err_w.as_raw_fd(),
    };
    // SAFETY: `fork` has no preconditions. In the child only `child_exec` runs, which obeys
    // the async-signal-safety rules described above and never returns.
    let pid = unsafe { ffi::fork() };
    if pid == -1 {
        return Err(Errno::last());
    }
    if pid == 0 {
        child_exec(&plan);
    }
    drop(go_r);
    drop(err_w);
    Ok(PausedChild { pid, go: Some(go_w), err: err_r })
}

fn io_errno(e: std::io::Error) -> Errno {
    Errno(e.raw_os_error().unwrap_or(Errno::EIO.0))
}

/// The child side of `spawn_paused`. Async-signal-safe calls only; never returns.
fn child_exec(p: &ChildPlan) -> ! {
    let mut b: u8 = 0;
    loop {
        // SAFETY: reads one byte into the local `b`.
        let r = unsafe { ffi::read(p.go_fd, (&mut b as *mut u8).cast(), 1) };
        if r == 1 {
            break;
        }
        if r == -1 && Errno::last() == Errno::EINTR {
            continue;
        }
        // The parent dropped the PausedChild without releasing it.
        // SAFETY: `_exit` is async-signal-safe and does not run atexit handlers.
        unsafe { ffi::_exit(126) }
    }
    // Start from a clean signal state: unblock everything and restore default dispositions
    // (the Rust runtime ignores SIGPIPE, and ignored signals survive execve).
    let empty = ffi::SigSet { bits: [0; 16] };
    // SAFETY: `empty` is a valid sigset_t; the old mask is not requested.
    unsafe { ffi::sigprocmask(SIG_SETMASK, &empty, std::ptr::null_mut()) };
    for sig in 1..65 {
        if sig != SIGKILL && sig != SIGSTOP {
            // SAFETY: SIG_DFL (0) is a valid disposition; errors (glibc-reserved signals) are
            // ignored.
            unsafe { ffi::signal(sig, 0) };
        }
    }
    if p.disable_aslr {
        // SAFETY: integer arguments; 0xffffffff queries the current persona.
        unsafe {
            let cur = ffi::personality(0xffff_ffff);
            if cur != -1 {
                ffi::personality(cur as c_ulong | ADDR_NO_RANDOMIZE);
            }
        }
    }
    if !p.cwd.is_null() {
        // SAFETY: `cwd` points to a NUL-terminated string kept alive by the parent's frame,
        // which the child's copy of memory still holds.
        if unsafe { ffi::chdir(p.cwd) } == -1 {
            child_fail_with(p.err_fd);
        }
    }
    for (target, &fd) in p.stdio.iter().enumerate() {
        if fd >= 0 && fd != target as RawFd {
            // SAFETY: integer arguments.
            if unsafe { ffi::dup2(fd, target as c_int) } == -1 {
                child_fail_with(p.err_fd);
            }
        }
    }
    // SAFETY: `path`, `argv` and `envp` are NUL-terminated strings and NULL-terminated
    // pointer arrays prepared before the fork and still mapped in the child.
    unsafe { ffi::execve(p.path, p.argv.as_ptr(), p.envp.as_ptr()) };
    child_fail_with(p.err_fd);
}

/// Reports errno on the error pipe and exits (child side, async-signal-safe).
fn child_fail_with(err_fd: RawFd) -> ! {
    let e = Errno::last().0.to_ne_bytes();
    // SAFETY: writes 4 bytes from a local array; `_exit` is async-signal-safe.
    unsafe {
        ffi::write(err_fd, e.as_ptr().cast(), 4);
        ffi::_exit(127)
    }
}

// ---------------------------------------------------------------------------------------
// Read-only file mappings
// ---------------------------------------------------------------------------------------

/// A read-only, private mapping of a whole file (`mmap(PROT_READ, MAP_PRIVATE)`), unmapped
/// on drop. Used for ELF files, `.dwo` files and the symbol index cache, which are read in
/// place instead of being copied into memory.
///
/// The bytes are those of the file as it is on disk: another process changing the file
/// while it is mapped changes them (pages not yet read), and truncating it makes access
/// past the new end raise SIGBUS. The callers treat the bytes as untrusted input, read
/// files that are replaced by rename rather than rewritten in place (linkers, compilers,
/// the index cache), and never write to them.
pub struct Mmap {
    ptr: *const u8,
    len: usize,
}

// SAFETY: the mapping is read-only and owned by this value: nothing writes through `ptr`,
// so sharing `&Mmap` between threads (Sync) or moving it to another thread (Send) cannot
// race on Rust-visible state; `munmap` runs once, in `drop`, when no borrow is left.
unsafe impl Send for Mmap {}
// SAFETY: see `Send` above.
unsafe impl Sync for Mmap {}

impl Mmap {
    /// Maps the whole of `file` (its current size), read-only. An empty file gives an
    /// empty mapping without calling `mmap` (which refuses length 0).
    pub fn map(file: &std::fs::File) -> Result<Mmap, Errno> {
        let len = file.metadata().map_err(|e| Errno(e.raw_os_error().unwrap_or(Errno::EIO.0)))?.len();
        let len = usize::try_from(len).map_err(|_| Errno::EINVAL)?;
        if len == 0 {
            return Ok(Mmap { ptr: std::ptr::NonNull::<u8>::dangling().as_ptr(), len: 0 });
        }
        // SAFETY: a fresh mapping chosen by the kernel (addr NULL), of `len` bytes of an open
        // descriptor, read-only and private: it cannot overlap any memory Rust already owns.
        let p = unsafe { ffi::mmap(std::ptr::null_mut(), len, PROT_READ, MAP_PRIVATE, file.as_raw_fd(), 0) };
        if p as usize == usize::MAX {
            return Err(Errno::last());
        }
        Ok(Mmap { ptr: p as *const u8, len })
    }

    /// Opens and maps the file at `path`.
    pub fn open(path: &std::path::Path) -> Result<Mmap, Errno> {
        let f = std::fs::File::open(path).map_err(|e| Errno(e.raw_os_error().unwrap_or(Errno::EIO.0)))?;
        Mmap::map(&f)
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The mapped bytes.
    pub fn as_slice(&self) -> &[u8] {
        if self.len == 0 {
            return &[];
        }
        // SAFETY: `ptr` is the start of a live mapping of `len` readable bytes (from `map`),
        // unmapped only in `drop`, which cannot run while this borrow of `self` lives.
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }

    /// `madvise` over the byte range `[off, off + len)` of the mapping (clamped to it and
    /// widened to whole pages): `MADV_WILLNEED` to read ahead, `MADV_SEQUENTIAL`,
    /// `MADV_DONTNEED` to drop the pages from this process (they stay in the page cache
    /// and are read again on the next access).
    pub fn advise(&self, off: usize, len: usize, advice: i32) -> Result<(), Errno> {
        if off >= self.len || len == 0 {
            return Ok(());
        }
        let start = off & !4095;
        let end = off.saturating_add(len).min(self.len);
        // SAFETY: `[start, end)` lies inside the live mapping (start is `off` rounded down to
        // the page, and the mapping starts on a page); `madvise` with these advices does not
        // change the contents a reader of a read-only private file mapping sees.
        let r = unsafe { ffi::madvise(self.ptr.add(start) as *mut c_void, end - start, advice) };
        check(r).map(drop)
    }
}

impl std::ops::Deref for Mmap {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl fmt::Debug for Mmap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Mmap({:p}, {} bytes)", self.ptr, self.len)
    }
}

impl Drop for Mmap {
    fn drop(&mut self) {
        if self.len > 0 {
            // SAFETY: unmaps exactly the mapping `map` created; no borrow of it outlives
            // `self` (every slice borrows `self`).
            unsafe { ffi::munmap(self.ptr as *mut c_void, self.len) };
        }
    }
}

// ---------------------------------------------------------------------------------------
// Wait status decoding (pure)
// ---------------------------------------------------------------------------------------

/// `WIFEXITED`.
pub fn wifexited(s: i32) -> bool {
    s & 0x7f == 0
}
/// `WEXITSTATUS`.
pub fn wexitstatus(s: i32) -> i32 {
    (s >> 8) & 0xff
}
/// `WIFSIGNALED`.
pub fn wifsignaled(s: i32) -> bool {
    let t = s & 0x7f;
    t != 0 && t != 0x7f
}
/// `WTERMSIG`.
pub fn wtermsig(s: i32) -> i32 {
    s & 0x7f
}
/// `WCOREDUMP`.
pub fn wcoredump(s: i32) -> bool {
    s & 0x80 != 0
}
/// `WIFSTOPPED`.
pub fn wifstopped(s: i32) -> bool {
    s & 0xff == 0x7f
}
/// `WSTOPSIG`.
pub fn wstopsig(s: i32) -> i32 {
    (s >> 8) & 0xff
}
/// The `PTRACE_EVENT_*` of a ptrace event stop (`status >> 16`), 0 for other stops.
pub fn wptrace_event(s: i32) -> i32 {
    (s >> 16) & 0xff
}

#[cfg(test)]
mod tests;
