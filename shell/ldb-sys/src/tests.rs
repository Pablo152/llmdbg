//! Layout checks of the kernel structures, and a cross-check of the wrappers against a
//! live traced process.

use super::*;
use std::mem::{offset_of, size_of};
use std::time::{Duration, Instant};

#[test]
fn user_regs_layout() {
    assert_eq!(size_of::<UserRegs>(), 27 * 8);
    assert_eq!(offset_of!(UserRegs, r15), 0);
    assert_eq!(offset_of!(UserRegs, rbp), 4 * 8);
    assert_eq!(offset_of!(UserRegs, rax), 10 * 8);
    assert_eq!(offset_of!(UserRegs, rdi), 14 * 8);
    assert_eq!(offset_of!(UserRegs, orig_rax), 15 * 8);
    assert_eq!(offset_of!(UserRegs, rip), 16 * 8);
    assert_eq!(offset_of!(UserRegs, eflags), 18 * 8);
    assert_eq!(offset_of!(UserRegs, rsp), 19 * 8);
    assert_eq!(offset_of!(UserRegs, fs_base), 21 * 8);
    assert_eq!(offset_of!(UserRegs, gs_base), 22 * 8);
    assert_eq!(offset_of!(UserRegs, gs), 26 * 8);
}

#[test]
fn user_fpregs_layout() {
    assert_eq!(size_of::<UserFpRegs>(), 512);
    assert_eq!(offset_of!(UserFpRegs, cwd), 0);
    assert_eq!(offset_of!(UserFpRegs, fop), 6);
    assert_eq!(offset_of!(UserFpRegs, rip), 8);
    assert_eq!(offset_of!(UserFpRegs, rdp), 16);
    assert_eq!(offset_of!(UserFpRegs, mxcsr), 24);
    assert_eq!(offset_of!(UserFpRegs, mxcr_mask), 28);
    assert_eq!(offset_of!(UserFpRegs, st_space), 32);
    assert_eq!(offset_of!(UserFpRegs, xmm_space), 160);
    assert_eq!(offset_of!(UserFpRegs, padding), 416);
}

#[test]
fn siginfo_layout() {
    assert_eq!(size_of::<SigInfo>(), 128);
    assert_eq!(offset_of!(SigInfo, si_signo), 0);
    assert_eq!(offset_of!(SigInfo, si_errno), 4);
    assert_eq!(offset_of!(SigInfo, si_code), 8);
    assert_eq!(offset_of!(SigInfo, fields), 16);
}

/// `struct user` from <sys/user.h>, only to check `USER_DEBUGREG_OFFSET` by the compiler's
/// layout rather than by hand.
#[allow(dead_code)]
#[repr(C)]
struct User {
    regs: UserRegs,
    u_fpvalid: i32,
    i387: UserFpRegs,
    u_tsize: u64,
    u_dsize: u64,
    u_ssize: u64,
    start_code: u64,
    start_stack: u64,
    signal: i64,
    reserved: i32,
    u_ar0: u64,
    u_fpstate: u64,
    magic: u64,
    u_comm: [u8; 32],
    u_debugreg: [u64; 8],
}

#[test]
fn user_debugreg_offset() {
    assert_eq!(offset_of!(User, u_debugreg) as u64, USER_DEBUGREG_OFFSET);
}

#[test]
fn wait_status_decoding() {
    // exit(3)
    assert!(wifexited(3 << 8) && wexitstatus(3 << 8) == 3 && !wifsignaled(3 << 8));
    // killed by SIGKILL, with and without a core
    assert!(wifsignaled(9) && wtermsig(9) == 9 && !wcoredump(9));
    assert!(wifsignaled(0x80 | 11) && wcoredump(0x80 | 11) && wtermsig(0x80 | 11) == 11);
    // stopped by SIGTRAP with PTRACE_EVENT_EXEC
    let s = 0x7f | (SIGTRAP << 8) | (PTRACE_EVENT_EXEC << 16);
    assert!(wifstopped(s) && wstopsig(s) == SIGTRAP && wptrace_event(s) == PTRACE_EVENT_EXEC);
    assert!(!wifexited(s) && !wifsignaled(s));
}

fn true_path() -> CString {
    for p in ["/usr/bin/true", "/bin/true"] {
        if std::path::Path::new(p).exists() {
            return CString::new(p).unwrap();
        }
    }
    panic!("no true(1) found");
}

/// Polls `waitpid(pid, __WALL | WNOHANG)` until a status arrives or 60 s pass.
fn wait_status(pid: Pid) -> i32 {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some((p, s)) = waitpid(pid, __WALL | WNOHANG).unwrap() {
            assert_eq!(p, pid);
            return s;
        }
        assert!(Instant::now() < end, "timed out waiting for {pid}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Launch true(1) seized, stop at the exec event, and check every structure against
/// independent sources: PEEKUSER (the kernel's `struct user` view), the default FPU and SSE
/// control words, the XSAVE legacy area, the exec event's siginfo, /proc/<pid>/maps and
/// /proc/<pid>/mem.
#[test]
fn live_cross_check() {
    let path = true_path();
    let argv = [path.clone()];
    let env: [CString; 0] = [];
    let spec = SpawnSpec { path: &path, argv: &argv, envp: &env, cwd: None, stdio: [None; 3], disable_aslr: true };
    let mut child = spawn_paused(&spec).unwrap();
    let pid = child.pid();
    ptrace_seize(pid, PTRACE_O_TRACEEXEC | PTRACE_O_EXITKILL).unwrap();
    child.release().unwrap();
    let s = wait_status(pid);
    assert!(wifstopped(s), "status {s:#x}");
    assert_eq!(wstopsig(s), SIGTRAP);
    assert_eq!(wptrace_event(s), PTRACE_EVENT_EXEC);
    assert_eq!(child.exec_error(), None);
    assert_eq!(ptrace_geteventmsg(pid).unwrap(), pid as u64, "former tid of the exec'ing thread");

    let si = ptrace_getsiginfo(pid).unwrap();
    assert_eq!(si.si_signo, SIGTRAP);
    assert_eq!(si.si_code, SIGTRAP | (PTRACE_EVENT_EXEC << 8));

    let regs = get_regs(pid).unwrap();
    assert_eq!(regs.orig_rax, 59, "stopped at the end of execve");
    assert_eq!(regs.rip, ptrace_peekuser(pid, offset_of!(UserRegs, rip) as u64).unwrap());
    assert_eq!(regs.rsp, ptrace_peekuser(pid, offset_of!(UserRegs, rsp) as u64).unwrap());
    assert_eq!(regs.eflags, ptrace_peekuser(pid, offset_of!(UserRegs, eflags) as u64).unwrap());
    assert_eq!(regs.cs, 0x33, "64-bit user code segment");
    assert_eq!(regs.ss, 0x2b, "user data segment");
    // rip lies in an executable mapping.
    let maps = std::fs::read_to_string(format!("/proc/{pid}/maps")).unwrap();
    let in_exec = maps.lines().any(|l| {
        let mut it = l.split_whitespace();
        let range = it.next().unwrap();
        let perms = it.next().unwrap();
        let (a, b) = range.split_once('-').unwrap();
        let (a, b) = (u64::from_str_radix(a, 16).unwrap(), u64::from_str_radix(b, 16).unwrap());
        perms.contains('x') && regs.rip >= a && regs.rip < b
    });
    assert!(in_exec, "rip {:#x} not in an executable mapping:\n{maps}", regs.rip);

    // Writing a register round-trips through PEEKUSER.
    let mut r2 = regs;
    r2.r12 = 0x1122_3344_5566_7788;
    set_regs(pid, &r2).unwrap();
    assert_eq!(ptrace_peekuser(pid, offset_of!(UserRegs, r12) as u64).unwrap(), 0x1122_3344_5566_7788);
    set_regs(pid, &regs).unwrap();

    // Fresh process: default x87 control word 0x37f and MXCSR 0x1f80.
    let fp = get_fpregs(pid).unwrap();
    assert_eq!(fp.cwd, 0x37f);
    assert_eq!(fp.mxcsr, 0x1f80);
    // The first 512 bytes of the XSAVE area are the FXSAVE image NT_PRFPREG returns.
    let xs = get_xstate(pid).unwrap();
    assert!(xs.len() >= 576, "xsave area of {} bytes", xs.len());
    assert_eq!(&xs[..160], &as_bytes(&fp)[..160]);
    assert_eq!(&xs[160..416], &as_bytes(&fp)[160..416]);
    // Round trip an XMM register through NT_PRFPREG.
    let mut fp2 = fp;
    fp2.xmm_space[4] = 0xdead_beef;
    set_fpregs(pid, &fp2).unwrap();
    assert_eq!(get_fpregs(pid).unwrap().xmm(1)[..4], 0xdead_beefu32.to_le_bytes());
    let xs2 = get_xstate(pid).unwrap();
    assert_eq!(xs2[160 + 16..160 + 20], 0xdead_beefu32.to_le_bytes());
    set_xstate(pid, &xs).unwrap();
    assert_eq!(get_fpregs(pid).unwrap().xmm_space[4], fp.xmm_space[4]);

    // Debug registers: DR7 starts clear, DR0 round-trips, an offset inside u_comm (not a
    // register) is refused, so 848 is where the kernel puts u_debugreg.
    assert_eq!(get_debugreg(pid, 7).unwrap(), 0);
    set_debugreg(pid, 0, 0x1000).unwrap();
    assert_eq!(get_debugreg(pid, 0).unwrap(), 0x1000);
    assert_eq!(ptrace_peekuser(pid, USER_DEBUGREG_OFFSET), Ok(0x1000));
    assert_eq!(ptrace_pokeuser(pid, USER_DEBUGREG_OFFSET - 8, 1), Err(Errno::EIO));
    set_debugreg(pid, 0, 0).unwrap();

    // Memory: process_vm_readv and /proc/<pid>/mem agree on the bytes at rip.
    let mut a = [0u8; 32];
    assert_eq!(process_vm_readv(pid, &mut a, &[(regs.rip, 32)]).unwrap(), 32);
    let mem = std::fs::File::open(format!("/proc/{pid}/mem")).unwrap();
    let mut b = [0u8; 32];
    std::os::unix::fs::FileExt::read_exact_at(&mem, &mut b, regs.rip).unwrap();
    assert_eq!(a, b);
    // Unmapped memory fails.
    assert_eq!(process_vm_readv(pid, &mut a, &[(8, 8)]), Err(Errno::EFAULT));
    // Read-only text cannot be written by process_vm_writev.
    assert_eq!(process_vm_writev(pid, &b[..1], &[(regs.rip, 1)]), Err(Errno::EFAULT));

    // tgkill reaches the thread: SIGKILL ends it.
    tgkill(pid, pid, SIGKILL).unwrap();
    let s = wait_status(pid);
    assert!(wifsignaled(s) && wtermsig(s) == SIGKILL, "status {s:#x}");
    assert_eq!(waitpid(pid, __WALL | WNOHANG), Err(Errno::ECHILD));
}

/// A failing execve is reported through the error pipe.
#[test]
fn exec_failure_reported() {
    let path = CString::new("/nonexistent/program").unwrap();
    let argv = [path.clone()];
    let env: [CString; 0] = [];
    let spec = SpawnSpec { path: &path, argv: &argv, envp: &env, cwd: None, stdio: [None; 3], disable_aslr: false };
    let mut child = spawn_paused(&spec).unwrap();
    let pid = child.pid();
    child.release().unwrap();
    let s = wait_status(pid);
    assert!(wifexited(s) && wexitstatus(s) == 127, "status {s:#x}");
    assert_eq!(child.exec_error(), Some(Errno(2)));
}

/// personality(ADDR_NO_RANDOMIZE) is visible in /proc/<pid>/personality of the child.
#[test]
fn aslr_disabled_in_child() {
    let path = CString::new("/bin/sh").unwrap();
    let argv = [path.clone(), CString::new("-c").unwrap(), CString::new("exit 0").unwrap()];
    let env: [CString; 0] = [];
    let spec = SpawnSpec { path: &path, argv: &argv, envp: &env, cwd: None, stdio: [None; 3], disable_aslr: true };
    let mut child = spawn_paused(&spec).unwrap();
    let pid = child.pid();
    ptrace_seize(pid, PTRACE_O_TRACEEXEC | PTRACE_O_EXITKILL).unwrap();
    child.release().unwrap();
    let s = wait_status(pid);
    assert_eq!(wptrace_event(s), PTRACE_EVENT_EXEC);
    let p = std::fs::read_to_string(format!("/proc/{pid}/personality")).unwrap();
    let p = u64::from_str_radix(p.trim(), 16).unwrap();
    assert_ne!(p & ADDR_NO_RANDOMIZE, 0);
    kill(pid, SIGKILL).unwrap();
    let s = wait_status(pid);
    assert!(wifsignaled(s));
}

/// A signal blocked in a thread stays pending for it and `wait_signal` takes it; signals
/// outside the 1..=1024 range are refused.
#[test]
fn block_and_wait_signal() {
    let me = std::process::id() as Pid;
    std::thread::spawn(move || {
        block_signals(&[SIGUSR2, SIGWINCH]).unwrap();
        tgkill(me, gettid(), SIGWINCH).unwrap();
        assert_eq!(wait_signal(&[SIGUSR2, SIGWINCH]).unwrap(), SIGWINCH);
        tgkill(me, gettid(), SIGUSR2).unwrap();
        assert_eq!(wait_signal(&[SIGUSR2]).unwrap(), SIGUSR2);
    })
    .join()
    .unwrap();
    assert_eq!(block_signals(&[0]), Err(Errno::EINVAL));
    assert_eq!(wait_signal(&[2000]), Err(Errno::EINVAL));
}

/// `setsid` succeeding would move the test process out of its session, so the success path
/// is tested by `shell/ldb`'s daemon tests (`ldbd` runs in a session of its own). Here: a
/// process group leader gets EPERM as an error, and nothing changes.
#[test]
fn setsid_reports_errors() {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap();
    let rest = &stat[stat.rfind(')').unwrap() + 2..];
    let f: Vec<&str> = rest.split(' ').collect();
    let pgrp: i32 = f[2].parse().unwrap();
    if pgrp == std::process::id() as i32 {
        assert_eq!(setsid(), Err(Errno::EPERM));
    }
}

/// What is written to the slave of a pty comes out of the master unchanged (raw mode: no
/// `\r` added); the master is non-blocking; closing the slave makes the master fail with EIO.
#[test]
fn pty_pair() {
    use std::io::{Read, Write};
    use std::os::fd::AsRawFd;
    let (master, slave) = open_pty().unwrap();
    let mut m = std::fs::File::from(master);
    let mut s = std::fs::File::from(slave);
    let mut buf = [0u8; 64];
    assert_eq!(m.read(&mut buf).unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
    s.write_all(b"one\ntwo\n").unwrap();
    // The kernel moves pty data to the master side asynchronously (a work queue): poll.
    let t = std::time::Instant::now();
    let mut got = Vec::new();
    while got.len() < 8 && t.elapsed() < std::time::Duration::from_secs(10) {
        match m.read(&mut buf) {
            Ok(n) => got.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(std::time::Duration::from_millis(1)),
            Err(e) => panic!("{e}"),
        }
    }
    assert_eq!(got, b"one\ntwo\n");
    let fd = s.as_raw_fd();
    assert!(fd > 2);
    drop(s);
    let t = std::time::Instant::now();
    let err = loop {
        match m.read(&mut buf) {
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && t.elapsed() < std::time::Duration::from_secs(10) => {
                std::thread::sleep(std::time::Duration::from_millis(1))
            }
            other => break other,
        }
    };
    assert_eq!(err.unwrap_err().raw_os_error(), Some(5));
}

fn scratch_file(tag: &str, bytes: &[u8]) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("ldb-sys-mmap-{}-{tag}", std::process::id()));
    std::fs::write(&p, bytes).unwrap();
    p
}

/// The process maps `p` (an entry of `/proc/self/maps` names it).
fn mapped(p: &std::path::Path) -> bool {
    std::fs::read_to_string("/proc/self/maps").unwrap().lines().any(|l| l.ends_with(p.to_str().unwrap()))
}

#[test]
fn mmap_reads_the_file_and_unmaps_on_drop() {
    let bytes: Vec<u8> = (0..3 * 4096 + 17).map(|i| (i * 7 % 251) as u8).collect();
    let p = scratch_file("whole", &bytes);
    let m = Mmap::open(&p).unwrap();
    assert_eq!(m.len(), bytes.len());
    assert_eq!(&m[..], &bytes[..]);
    assert!(mapped(&p));
    // Advice on any range (clamped, page-widened) succeeds; DONTNEED keeps the contents.
    m.advise(5000, 100, MADV_WILLNEED).unwrap();
    m.advise(0, usize::MAX, MADV_SEQUENTIAL).unwrap();
    m.advise(1, 9000, MADV_DONTNEED).unwrap();
    m.advise(1 << 40, 1, MADV_DONTNEED).unwrap();
    assert_eq!(&m[..], &bytes[..]);
    drop(m);
    assert!(!mapped(&p));
    std::fs::remove_file(&p).unwrap();
}

#[test]
fn mmap_empty_missing_and_unlinked() {
    let p = scratch_file("empty", b"");
    let m = Mmap::open(&p).unwrap();
    assert!(m.is_empty());
    assert_eq!(m.as_slice(), b"");
    std::fs::remove_file(&p).unwrap();
    assert_eq!(Mmap::open(&p).unwrap_err(), Errno(2)); // ENOENT
    // A directory cannot be mapped.
    assert!(Mmap::open(&std::env::temp_dir()).is_err());
    // An unlinked file stays readable through its mapping.
    let p = scratch_file("unlinked", b"still here");
    let m = Mmap::open(&p).unwrap();
    std::fs::remove_file(&p).unwrap();
    assert_eq!(&m[..], b"still here");
}

#[test]
fn mmap_shared_between_threads() {
    let bytes: Vec<u8> = (0..1 << 20).map(|i| (i % 253) as u8).collect();
    let p = scratch_file("threads", &bytes);
    let m = std::sync::Arc::new(Mmap::open(&p).unwrap());
    std::fs::remove_file(&p).unwrap();
    let hs: Vec<_> = (0..4)
        .map(|k| {
            let m = m.clone();
            std::thread::spawn(move || m.iter().skip(k).step_by(4).map(|&b| b as u64).sum::<u64>())
        })
        .collect();
    let total: u64 = hs.into_iter().map(|h| h.join().unwrap()).sum();
    assert_eq!(total, bytes.iter().map(|&b| b as u64).sum::<u64>());
}
