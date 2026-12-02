//! Single-threaded behaviour: exits, breakpoints, registers, memory, stepping, signals,
//! hardware breakpoints and watchpoints, exec and fork events, introspection.

mod common;

use common::*;
use ldb_target::{BpKind, Error, SignalAction, StopEvent, WatchKind};
use std::time::{Duration, Instant};

#[test]
fn launch_and_exit_code() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || {
        for code in [0, 3, 77] {
            let mut t = launch(&exe, &["exit", &code.to_string()]);
            assert!(all_traced_stopped(t.pid()), "stopped at exec");
            assert_eq!(run_to_exit(&mut t), code);
            assert!(matches!(t.resume(deadline()), Err(Error::ProcessGone)));
        }
    });
}

#[test]
fn launch_failure_is_reported() {
    with_timeout(60, || {
        match ldb_target::Target::launch(ldb_target::LaunchOptions::new("/nonexistent/prog")) {
            Err(Error::Spawn(e)) => assert_eq!(e.0, 2),
            Err(e) => panic!("unexpected error {e:?}"),
            Ok(_) => panic!("launch of a missing program succeeded"),
        }
        assert!(matches!(
            ldb_target::Target::launch(ldb_target::LaunchOptions::new("no-such-program-in-path")),
            Err(Error::Spawn(_))
        ));
    });
}

#[test]
fn exit_by_signal() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || {
        let mut t = launch(&exe, &["abort"]);
        match resume(&mut t) {
            StopEvent::Signal { info, .. } => assert_eq!(info.sig, ldb_sys::SIGABRT),
            e => panic!("{e:?}"),
        }
        match resume(&mut t) {
            StopEvent::Killed { sig, .. } => assert_eq!(sig, ldb_sys::SIGABRT),
            e => panic!("{e:?}"),
        }
    });
}

#[test]
fn breakpoint_hit_count_in_loop() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || {
        let hit = sym(&exe, "hit");
        let mut t = launch(&exe, &["loop", "50"]);
        let id = t.insert_breakpoint(hit).unwrap();
        for i in 0..50u64 {
            match resume(&mut t) {
                StopEvent::Breakpoint { tid, id: b, addr } => {
                    assert_eq!((b, addr, tid), (id, hit, t.pid()));
                    let r = t.regs(tid).unwrap();
                    assert_eq!(r.rip, hit, "pc rewound to the breakpoint");
                    assert_eq!(r.rdi, i, "first argument");
                    assert!(all_traced_stopped(t.pid()));
                }
                e => panic!("hit {i}: {e:?}"),
            }
        }
        assert_eq!(t.breakpoints().unwrap()[0].hits, 50);
        assert_eq!(run_to_exit(&mut t), 0, "the inferior's own checksum");
    });
}

#[test]
fn registers_and_arguments() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || {
        let f = sym(&exe, "add_args");
        let g = sym(&exe, "fp_fn");
        let mut t = launch(&exe, &["args"]);
        t.insert_breakpoint(f).unwrap();
        t.insert_breakpoint(g).unwrap();
        let StopEvent::Breakpoint { tid, .. } = resume(&mut t) else { panic!() };
        let r = t.regs(tid).unwrap();
        assert_eq!((r.rdi, r.rsi, r.rdx, r.rcx, r.r8, r.r9), (1, 2, 3, 4, 5, 6));
        assert_eq!(r.cs, 0x33);
        assert_ne!(r.fs_base, 0, "TLS base set up by glibc");
        // The return address on the stack lies in main.
        let ret = t.read_memory(r.rsp, 8).unwrap();
        let ret = u64::from_le_bytes(ret.data.try_into().unwrap());
        let main = sym(&exe, "main");
        assert!(ret > main && ret < main + sym_size(&exe, "main"), "return address {ret:#x}");
        // Change an argument: add_args returns 21 + 100, so the inferior exits 1.
        let mut r2 = r;
        r2.rdi = 101;
        t.set_regs(tid, &r2).unwrap();
        assert_eq!(t.regs(tid).unwrap().rdi, 101);
        let StopEvent::Breakpoint { tid, .. } = resume(&mut t) else { panic!() };
        // fp_fn(1.5): xmm0 holds 1.5.
        let fp = t.fpregs(tid).unwrap();
        assert_eq!(&fp.xmm(0)[..8], &1.5f64.to_le_bytes());
        let xs = t.xstate(tid).unwrap();
        assert_eq!(&xs[160..168], &1.5f64.to_le_bytes(), "XSAVE legacy area, xmm0");
        // Set xmm0 = 4.0: fp_fn returns 8.0 and the check fails too (still exit 1).
        let mut fp2 = fp;
        fp2.xmm_space[0..2].copy_from_slice(&[0, 0x4010_0000]);
        t.set_fpregs(tid, &fp2).unwrap();
        assert_eq!(&t.fpregs(tid).unwrap().xmm(0)[..8], &4.0f64.to_le_bytes());
        assert_eq!(run_to_exit(&mut t), 1);
    });
}

#[test]
fn remove_breakpoint_and_many_breakpoints() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || {
        let addrs: Vec<u64> = (0..24).map(|i| sym(&exe, &format!("f{i}"))).collect();
        let mut t = launch(&exe, &["many"]);
        let ids: Vec<_> = addrs.iter().map(|&a| t.insert_breakpoint(a).unwrap()).collect();
        // A second breakpoint at the same address shares the site.
        let dup = t.insert_breakpoint(addrs[5]).unwrap();
        t.remove_breakpoint(dup).unwrap();
        // Remove every third one before running.
        for i in (0..24).step_by(3) {
            t.remove_breakpoint(ids[i]).unwrap();
        }
        assert!(matches!(t.remove_breakpoint(ids[0]), Err(Error::NoSuchBreakpoint(_))));
        // The code reads back unchanged where breakpoints were removed and where they are.
        for (i, &a) in addrs.iter().enumerate() {
            let m = t.read_memory(a, 1).unwrap();
            assert_ne!(m.data[0], 0xCC, "f{i}: breakpoint byte visible");
        }
        let mut seen = Vec::new();
        loop {
            match resume(&mut t) {
                StopEvent::Breakpoint { addr, id, .. } => {
                    let i = addrs.iter().position(|&a| a == addr).unwrap();
                    assert_eq!(id, ids[i]);
                    seen.push(i);
                    // Remove each one when hit.
                    t.remove_breakpoint(id).unwrap();
                }
                StopEvent::Exited { code } => {
                    assert_eq!(code, 0);
                    break;
                }
                e => panic!("{e:?}"),
            }
        }
        let want: Vec<usize> = (0..24).filter(|i| i % 3 != 0).collect();
        assert_eq!(seen, want);
    });
}

#[test]
fn step_over_breakpoint_repeatedly_with_hardware_breakpoint() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || {
        let hit = sym(&exe, "hit");
        let mut t = launch(&exe, &["loop", "100"]);
        let hw = t.insert_hw_breakpoint(hit).unwrap();
        let mut cur = hw;
        let mut n = 0;
        loop {
            match resume(&mut t) {
                StopEvent::Breakpoint { id, addr, tid } => {
                    assert_eq!((id, addr), (cur, hit));
                    assert_eq!(t.regs(tid).unwrap().rip, hit);
                    if n < 60 {
                        assert_eq!(t.debug_reg(tid, 0).unwrap(), hit);
                    } else {
                        assert_eq!(t.debug_reg(tid, 7).unwrap() & 0xff, 0, "slot freed");
                    }
                    n += 1;
                    if n == 60 {
                        // Switch to a software breakpoint at the same address.
                        t.remove_breakpoint(hw).unwrap();
                        cur = t.insert_breakpoint(hit).unwrap();
                    }
                }
                StopEvent::Exited { code } => {
                    assert_eq!(code, 0);
                    break;
                }
                e => panic!("{e:?}"),
            }
        }
        assert_eq!(n, 100);
    });
}

#[test]
fn single_step_matches_decoder() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(180, move || {
        let body = sym(&exe, "step_body");
        let mut t = launch(&exe, &["step", "40"]);
        t.insert_breakpoint(body).unwrap();
        let StopEvent::Breakpoint { tid, .. } = resume(&mut t) else { panic!() };
        let mut checked = 0;
        for _ in 0..400 {
            let r = t.regs(tid).unwrap();
            let pc = r.rip;
            let code = t.read_memory(pc, 15).unwrap();
            let insn = ldb_x86::decode(&code.data, 0).expect("decodable");
            let flow = ldb_x86::flow(insn, pc);
            let next = pc + insn.len as u64;
            // The return address for ret is read before the step.
            let top = u64::from_le_bytes(t.read_memory(r.rsp, 8).unwrap().data.try_into().unwrap());
            match t.step(tid, deadline()).unwrap() {
                StopEvent::Step { tid: s } => assert_eq!(s, tid),
                e => panic!("{e:?}"),
            }
            let npc = t.regs(tid).unwrap().rip;
            use ldb_x86::Flow;
            match flow {
                Flow::Sequential => assert_eq!(npc, next, "at {pc:#x}: {insn:?}"),
                Flow::Jump(x) | Flow::Call(x) => assert_eq!(npc, x, "at {pc:#x}"),
                Flow::CondJump(x) => assert!(npc == x || npc == next, "at {pc:#x}"),
                Flow::Ret(_) => assert_eq!(npc, top, "at {pc:#x}"),
                _ => {}
            }
            checked += 1;
            // Stop once step_body returned to main.
            if matches!(flow, Flow::Ret(_)) && npc < body {
                break;
            }
        }
        assert!(checked > 100, "only {checked} steps");
        let code = run_to_exit(&mut t);
        assert!((0..64).contains(&code));
    });
}

#[test]
fn step_over_call_and_recursion() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || {
        let caller = sym(&exe, "caller");
        let leaf = sym(&exe, "leaf");
        let mut t = launch(&exe, &["calls"]);
        t.insert_breakpoint(caller).unwrap();
        let StopEvent::Breakpoint { tid, .. } = resume(&mut t) else { panic!() };
        // Step through `caller` with step_over_call: never enter leaf.
        let end = caller + sym_size(&exe, "caller");
        let mut calls = 0;
        loop {
            let pc = t.regs(tid).unwrap().rip;
            if pc < caller || pc >= end {
                break;
            }
            let code = t.read_memory(pc, 15).unwrap();
            let insn = ldb_x86::decode(&code.data, 0).unwrap();
            if matches!(ldb_x86::flow(insn, pc), ldb_x86::Flow::Call(_)) {
                calls += 1;
            }
            match t.step_over_call(tid, deadline()).unwrap() {
                StopEvent::Step { .. } => {}
                e => panic!("{e:?}"),
            }
            let npc = t.regs(tid).unwrap().rip;
            assert!(!(leaf..leaf + sym_size(&exe, "leaf")).contains(&npc), "stepped into leaf");
        }
        assert_eq!(calls, 2);
        // A breakpoint inside the callee stops step_over_call.
        let rec = sym(&exe, "recurse");
        let b = t.insert_breakpoint(rec).unwrap();
        let StopEvent::Breakpoint { .. } = resume(&mut t) else { panic!() };
        // We are at recurse(5)'s entry; step into the body until its recursive call, then
        // step over it: the recursion (which passes the same return address) must not
        // end the step early.
        t.remove_breakpoint(b).unwrap();
        let rec_end = rec + sym_size(&exe, "recurse");
        let sp0 = t.regs(tid).unwrap().rsp;
        loop {
            let pc = t.regs(tid).unwrap().rip;
            let code = t.read_memory(pc, 15).unwrap();
            let insn = ldb_x86::decode(&code.data, 0).unwrap();
            if matches!(ldb_x86::flow(insn, pc), ldb_x86::Flow::Call(x) if x == rec) {
                let next = pc + insn.len as u64;
                match t.step_over_call(tid, deadline()).unwrap() {
                    StopEvent::Step { .. } => {}
                    e => panic!("{e:?}"),
                }
                let r = t.regs(tid).unwrap();
                assert_eq!(r.rip, next);
                assert!(r.rsp < sp0, "in the outer frame of recurse");
                assert_eq!(r.rax, 4, "recurse(4) returned 4");
                break;
            }
            assert!((rec..rec_end).contains(&pc));
            t.step(tid, deadline()).unwrap();
        }
        assert_eq!(run_to_exit(&mut t), 0);
    });
}

#[test]
fn memory_round_trip_data_and_text() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || {
        let data = sym(&exe, "rw_data");
        let mut t = launch(&exe, &["data"]);
        let m = t.read_memory(data, 16).unwrap();
        assert!(m.is_complete());
        assert_eq!(&m.data[..13], b"initial data\0");
        t.write_memory(data, b"patched!\0").unwrap();
        assert_eq!(&t.read_memory(data, 9).unwrap().data, b"patched!\0");
        assert_eq!(run_to_exit(&mut t), 42);

        // Text: replace text_fn by `mov eax, 2222; ret`; also put a breakpoint in the
        // middle of the written range, which must survive the write.
        let f = sym(&exe, "text_fn");
        let mut t = launch(&exe, &["text"]);
        let orig = t.read_memory(f, 6).unwrap().data;
        let bp = t.insert_breakpoint(f).unwrap();
        assert_eq!(t.read_memory(f, 6).unwrap().data, orig, "int3 hidden from reads");
        let code = [0xB8, 0xAE, 0x08, 0x00, 0x00, 0xC3];
        t.write_memory(f, &code).unwrap();
        assert_eq!(t.read_memory(f, 6).unwrap().data, code);
        let StopEvent::Breakpoint { id, .. } = resume(&mut t) else { panic!() };
        assert_eq!(id, bp);
        t.remove_breakpoint(bp).unwrap();
        assert_eq!(t.read_memory(f, 6).unwrap().data, code);
        // text_fn() == 2222 now: exit code 2222 % 100.
        assert_eq!(run_to_exit(&mut t), 22);
    });
}

#[test]
fn unreadable_memory_reported() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || {
        let t = launch(&exe, &["exit"]);
        let maps = t.memory_map().unwrap();
        // A readable mapping followed by a hole.
        let (i, m) = maps
            .iter()
            .enumerate()
            .find(|(i, m)| m.read && maps.get(i + 1).is_none_or(|n| n.start > m.end))
            .expect("a mapping followed by a gap");
        let _ = i;
        let start = m.end - 16;
        let r = t.read_memory(start, 64).unwrap();
        assert_eq!(r.unreadable, vec![(m.end, m.end + 48)]);
        assert!(r.data[16..].iter().all(|&b| b == 0));
        // A wholly unmapped range, and one spanning several pages with a hole in the middle.
        let r = t.read_memory(0x10, 32).unwrap();
        assert_eq!(r.unreadable, vec![(0x10, 0x30)]);
        let r = t.read_memory(m.end - 4096, 3 * 4096).unwrap();
        assert_eq!(r.unreadable.first().map(|u| u.0), Some(m.end));
        assert!(t.read_memory(0, 0).unwrap().data.is_empty());
        // Writes to unmapped memory fail.
        let mut t = t;
        assert!(t.write_memory(0x10, &[1]).is_err());
        assert!(t.insert_breakpoint(0x10).is_err());
    });
}

#[test]
fn watchpoint_on_global() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || {
        let w = sym(&exe, "watched");
        let f = sym(&exe, "write_watched");
        let mut t = launch(&exe, &["watch"]);
        let id = t.insert_watchpoint(w, 8, WatchKind::Write).unwrap();
        assert!(matches!(t.insert_watchpoint(w + 1, 8, WatchKind::Write), Err(Error::Hardware(_))));
        for v in 100..103u64 {
            match resume(&mut t) {
                StopEvent::Watchpoint { tid, id: i, addr, pc } => {
                    assert_eq!((i, addr), (id, w));
                    assert!(pc > f && pc < f + sym_size(&exe, "write_watched"), "pc {pc:#x} in write_watched");
                    let val = t.read_memory(w, 8).unwrap().data;
                    assert_eq!(u64::from_le_bytes(val.try_into().unwrap()), v);
                    assert_eq!(t.debug_reg(tid, 7).unwrap() & 1, 1);
                }
                e => panic!("{e:?}"),
            }
        }
        assert_eq!(t.breakpoints().unwrap()[0].kind, BpKind::Watch { len: 8, kind: WatchKind::Write });
        assert_eq!(run_to_exit(&mut t), 0);
    });
}

#[test]
fn four_debug_register_slots() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || {
        let mut t = launch(&exe, &["exit"]);
        let base = sym(&exe, "f0");
        let ids: Vec<_> = (0..4).map(|i| t.insert_hw_breakpoint(base + i).unwrap()).collect();
        assert!(matches!(t.insert_watchpoint(sym(&exe, "watched"), 8, WatchKind::Write), Err(Error::Hardware(_))));
        t.remove_breakpoint(ids[2]).unwrap();
        t.insert_watchpoint(sym(&exe, "watched"), 4, WatchKind::ReadWrite).unwrap();
        assert!(matches!(t.insert_hw_breakpoint(0xffff_ffff_ff60_0000), Err(Error::Hardware(_))));
        assert_eq!(run_to_exit(&mut t), 0);
    });
}

#[test]
fn segv_reported_with_fault_address_then_passed() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || {
        let mut t = launch(&exe, &["segv"]);
        let (tid, info) = match resume(&mut t) {
            StopEvent::Signal { tid, info } => (tid, info),
            e => panic!("{e:?}"),
        };
        assert_eq!(info.sig, ldb_sys::SIGSEGV);
        assert_eq!(info.fault_addr, Some(0x1234));
        assert_eq!(info.code, ldb_sys::SEGV_MAPERR);
        assert_eq!(t.pending_signal(tid).unwrap(), ldb_sys::SIGSEGV);
        let main = sym(&exe, "main");
        let pc = t.regs(tid).unwrap().rip;
        assert!(pc > main && pc < main + sym_size(&exe, "main"));
        match resume(&mut t) {
            StopEvent::Killed { sig, .. } => assert_eq!(sig, ldb_sys::SIGSEGV),
            e => panic!("{e:?}"),
        }
    });
}

#[test]
fn signals_passed_to_handlers() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || {
        // Default policy: stop and pass. Three reports, then usr1 = 2, int = 1: exit 21.
        let mut t = launch(&exe, &["signals"]);
        let mut sigs = Vec::new();
        loop {
            match resume(&mut t) {
                StopEvent::Signal { info, .. } => {
                    sigs.push(info.sig);
                    let me = t.pid();
                    assert_eq!(info.sender.map(|s| s.0), Some(me), "sent by the inferior itself");
                }
                StopEvent::Exited { code } => {
                    assert_eq!(code, 21);
                    break;
                }
                e => panic!("{e:?}"),
            }
        }
        assert_eq!(sigs, vec![ldb_sys::SIGUSR1, ldb_sys::SIGINT, ldb_sys::SIGUSR1]);

        // nostop/pass for SIGUSR1; SIGINT suppressed by the user after its report.
        let mut t = launch(&exe, &["signals"]);
        t.set_signal_action(ldb_sys::SIGUSR1, SignalAction { stop: false, pass: true }).unwrap();
        let StopEvent::Signal { tid, info } = resume(&mut t) else { panic!() };
        assert_eq!(info.sig, ldb_sys::SIGINT);
        t.set_pending_signal(tid, 0).unwrap();
        assert_eq!(run_to_exit(&mut t), 20);

        // SIGINT not passed by policy.
        let mut t = launch(&exe, &["signals"]);
        t.set_signal_action(ldb_sys::SIGUSR1, SignalAction { stop: false, pass: true }).unwrap();
        t.set_signal_action(ldb_sys::SIGINT, SignalAction { stop: false, pass: false }).unwrap();
        assert_eq!(run_to_exit(&mut t), 20);
    });
}

#[test]
fn exec_event() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || {
        let mut t = launch(&exe, &["exec"]);
        let hit = sym(&exe, "hit");
        t.insert_breakpoint(hit).unwrap();
        match resume(&mut t) {
            StopEvent::Exec { tid, former_tid } => {
                assert_eq!(tid, t.pid());
                assert_eq!(former_tid, t.pid());
            }
            e => panic!("{e:?}"),
        }
        assert!(t.breakpoints().unwrap().is_empty(), "cleared by exec");
        assert!(all_traced_stopped(t.pid()));
        assert_eq!(t.exe_path().unwrap(), exe);
        // Breakpoints work in the new image.
        let f = sym(&exe, "main");
        t.insert_breakpoint(f).unwrap();
        assert!(matches!(resume(&mut t), StopEvent::Breakpoint { addr, .. } if addr == f));
        assert_eq!(run_to_exit(&mut t), 5);
    });
}

#[test]
fn fork_and_vfork_events() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || {
        let hit = sym(&exe, "hit");
        let mut t = launch(&exe, &["fork"]);
        // The child calls hit(1): it must not die of our int3 after being detached.
        let b = t.insert_breakpoint(hit).unwrap();
        let child = match resume(&mut t) {
            StopEvent::Forked { tid, child, vfork } => {
                assert_eq!(tid, t.pid());
                assert!(!vfork);
                child
            }
            e => panic!("{e:?}"),
        };
        assert!(child > 0 && child != t.pid());
        // The parent then hits hit(2) once; the child's hit(1) is not reported.
        match resume(&mut t) {
            StopEvent::Breakpoint { id, tid, .. } => {
                assert_eq!(id, b);
                assert_eq!(t.regs(tid).unwrap().rdi, 2);
            }
            e => panic!("{e:?}"),
        }
        assert_eq!(run_to_exit(&mut t), 8, "child exited normally with 7");

        let mut t = launch(&exe, &["vfork"]);
        t.insert_breakpoint(hit).unwrap();
        match resume(&mut t) {
            StopEvent::Forked { vfork, .. } => assert!(vfork),
            e => panic!("{e:?}"),
        }
        match resume(&mut t) {
            StopEvent::Breakpoint { tid, .. } => assert_eq!(t.regs(tid).unwrap().rdi, 3),
            e => panic!("{e:?}"),
        }
        assert_eq!(run_to_exit(&mut t), 10);
    });
}

#[test]
fn introspection() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || {
        let t = launch(&exe, &["exit"]);
        assert_eq!(t.exe_path().unwrap(), exe);
        let maps = t.memory_map().unwrap();
        assert!(maps.iter().any(|m| m.exec && m.path == exe.to_str().unwrap()));
        assert!(maps.iter().any(|m| m.path == "[stack]"));
        let auxv = t.auxv().unwrap();
        let get = |k: u64| auxv.iter().find(|p| p.0 == k).map(|p| p.1);
        assert_eq!(get(6), Some(4096), "AT_PAGESZ");
        // AT_ENTRY is _start of the non-PIE executable.
        assert_eq!(get(9), Some(sym(&exe, "_start")));
        let th = t.threads().unwrap();
        assert_eq!(th.len(), 1);
        assert_eq!(th[0].tid, t.pid());
        assert_eq!(th[0].name, "inferior");
        assert_eq!(th[0].state, 't');
        // ASLR is disabled by default: the stack is at the top of the address space.
        let stack = maps.iter().find(|m| m.path == "[stack]").unwrap();
        assert_eq!(stack.end, 0x7fff_ffff_f000);
    });
}

#[test]
fn aslr_option() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || {
        let ends: Vec<u64> = (0..3)
            .map(|_| {
                let t = launch_with(&exe, &["exit"], |o| o.aslr = true);
                let maps = t.memory_map().unwrap();
                maps.iter().find(|m| m.path == "[stack]").unwrap().end
            })
            .collect();
        assert!(ends.iter().any(|&e| e != 0x7fff_ffff_f000), "randomised stacks {ends:x?}");
    });
}

#[test]
fn killed_externally_while_stopped() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || {
        let hit = sym(&exe, "hit");
        let mut t = launch(&exe, &["loop", "10"]);
        t.insert_breakpoint(hit).unwrap();
        let StopEvent::Breakpoint { tid, .. } = resume(&mut t) else { panic!() };
        ldb_sys::kill(t.pid(), ldb_sys::SIGKILL).unwrap();
        // Give the kernel a moment; the stopped thread is woken by SIGKILL and dies.
        std::thread::sleep(Duration::from_millis(50));
        let _ = t.regs(tid); // may fail or succeed; must not hang
        match resume(&mut t) {
            StopEvent::Killed { sig, .. } => assert_eq!(sig, ldb_sys::SIGKILL),
            e => panic!("{e:?}"),
        }
        assert!(matches!(t.regs(tid), Err(Error::ProcessGone)));
    });
}

#[test]
fn killed_externally_while_running() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || {
        let mut t = launch(&exe, &["spin_threads", "3"]);
        let pid = t.pid();
        let k = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            ldb_sys::kill(pid, ldb_sys::SIGKILL).unwrap();
        });
        let start = Instant::now();
        match t.resume(Instant::now() + Duration::from_secs(60)).unwrap() {
            StopEvent::Killed { sig, .. } => assert_eq!(sig, ldb_sys::SIGKILL),
            e => panic!("{e:?}"),
        }
        assert!(start.elapsed() < Duration::from_secs(30));
        k.join().unwrap();
    });
}

#[test]
fn launch_with_cwd_env_and_stdio() {
    let exe = need_inferior!().to_path_buf();
    with_timeout(120, move || {
        // /bin/sh prints its working directory and an environment variable into a pipe.
        let (r, w) = std::io::pipe().unwrap();
        let mut o = ldb_target::LaunchOptions::new("sh");
        o.args = vec!["-c".into(), "echo \"$PWD $LDB_TEST_VAR\"; exit 4".into()];
        o.env = Some(vec![("LDB_TEST_VAR".into(), "hello".into()), ("PATH".into(), "/usr/bin:/bin".into())]);
        o.cwd = Some("/tmp".into());
        o.stdout = ldb_target::Stdio::Fd(w.into());
        let mut t = ldb_target::Target::launch(o).unwrap();
        assert_eq!(run_to_exit(&mut t), 4);
        drop(t);
        let mut s = String::new();
        std::io::Read::read_to_string(&mut { r }, &mut s).unwrap();
        assert_eq!(s.trim(), "/tmp hello");
        let _ = exe;
    });
}
