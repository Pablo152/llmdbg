//! Re-entries of a function through a tail call from a helper it tail-jumps to.
//!
//! Some functions leave by a tail jump to a helper that jumps back to their entry, with
//! the stack exactly as their caller left it: glibc 2.44's `free` jumps to
//! `tcache_free_init` on the first free of a thread (and to `tcache_double_free_verify`
//! when a chunk carries the tcache key), and both end with `jmp free`. The function's
//! first instruction then runs twice for one call, with the same arguments and return
//! address, so a breakpoint there is hit twice (gdb's too) and a probe would count one
//! `free(p)` as two calls with the same `p`, a double free that is not there.
//!
//! An experiment finds those jumps when it places a probe on a function: it decodes the
//! function (its DWARF range or ELF symbol), takes the targets of its direct jumps that
//! leave it (tail calls), decodes each target function, and keeps its direct jumps to
//! the function's entry. A breakpoint on each such jump tells the experiment that a
//! thread is about to re-enter; the next probe hit in that thread is a re-entry when the
//! function's entry stack pointer and return address are those of an entry already seen
//! in that thread (the helper was reached from that call, not called on its own).

use crate::modules::Module;

/// Functions longer than this are not decoded.
const MAX_FUNCTION: u64 = 1 << 16;
/// Tail-call targets of one function examined.
const MAX_HELPERS: usize = 16;

/// A jump back to the entry of a probed function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Jump {
    /// Link-time address of the jump instruction.
    pub site: u64,
    /// The helper it is in (its name, else its address).
    pub from: String,
}

/// The jumps back to the entry `entry` (link-time) of a function of `m` from the
/// functions it tail-jumps to. Empty when the function's code cannot be found.
pub fn jumps_back(m: &Module, entry: u64) -> Vec<Jump> {
    let Some(code) = function_code(m, entry) else { return Vec::new() };
    let mut out = Vec::new();
    for g in tail_targets(code, entry).into_iter().take(MAX_HELPERS) {
        let Some(gcode) = function_code(m, g) else { continue };
        let from = m.index.function_at(&m.elf, g).map(|h| h.name).unwrap_or_else(|| format!("{g:#x}"));
        for site in jumps_to(gcode, g, entry) {
            out.push(Jump { site, from: from.clone() });
        }
    }
    out
}

/// The bytes of the function that starts at `low` (link-time), from the file.
fn function_code(m: &Module, low: u64) -> Option<&[u8]> {
    let (lo, hi) = m.index.function_bounds(low)?;
    if lo != low || hi <= lo || hi - lo > MAX_FUNCTION {
        return None;
    }
    let code = m.elf.read_link(lo, (hi - lo) as usize)?;
    (code.len() as u64 == hi - lo).then_some(code)
}

/// The direct jump targets of `code` (at `lo`), decoded linearly, and the address of each
/// jump: `(insn, target)`.
fn direct_jumps(code: &[u8], lo: u64) -> Vec<(u64, u64)> {
    let mut out = Vec::new();
    let mut off = 0usize;
    while off < code.len() {
        let addr = lo + off as u64;
        match ldb_x86::decode(code, off) {
            Ok(x) => {
                match ldb_x86::flow(x, addr) {
                    ldb_x86::Flow::Jump(t) | ldb_x86::Flow::CondJump(t) | ldb_x86::Flow::JumpAbs(t) => out.push((addr, t)),
                    _ => {}
                }
                off += x.len.max(1);
            }
            Err(_) => off += 1,
        }
    }
    out
}

/// The targets of the direct jumps in `code` (at `lo`) that leave it: its tail calls.
pub fn tail_targets(code: &[u8], lo: u64) -> Vec<u64> {
    let hi = lo + code.len() as u64;
    let mut out: Vec<u64> = Vec::new();
    for (_, t) in direct_jumps(code, lo) {
        if (t < lo || t >= hi) && !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

/// The addresses of the direct jumps in `code` (at `lo`) to `target`.
pub fn jumps_to(code: &[u8], lo: u64, target: u64) -> Vec<u64> {
    direct_jumps(code, lo).into_iter().filter(|&(_, t)| t == target).map(|(a, _)| a).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `rel32` of a 5-byte `jmp` at `at` to `to`.
    fn jmp(at: u64, to: u64) -> Vec<u8> {
        let mut v = vec![0xe9];
        v.extend_from_slice(&((to.wrapping_sub(at + 5)) as i32).to_le_bytes());
        v
    }

    #[test]
    fn tail_targets_and_jumps_back() {
        // f at 0x1000: endbr64; test rdi,rdi; je +2 (inside); jmp 0x2000 (a tail call);
        // ret; jne 0x3000 (a conditional tail call).
        let mut f = vec![0xf3, 0x0f, 0x1e, 0xfa, 0x48, 0x85, 0xff, 0x74, 0x05];
        let at = 0x1000 + f.len() as u64;
        f.extend(jmp(at, 0x2000));
        f.push(0xc3);
        let at = 0x1000 + f.len() as u64;
        f.extend_from_slice(&[0x0f, 0x85]);
        f.extend_from_slice(&((0x3000u64.wrapping_sub(at + 6)) as i32).to_le_bytes());
        assert_eq!(tail_targets(&f, 0x1000), vec![0x2000, 0x3000]);
        // g at 0x2000: push rbp; mov rbp,rsp; pop rbp; jmp 0x1000 (back to f's entry).
        let mut g = vec![0x55, 0x48, 0x89, 0xe5, 0x5d];
        g.extend(jmp(0x2005, 0x1000));
        assert_eq!(jumps_to(&g, 0x2000, 0x1000), vec![0x2005]);
        assert_eq!(jumps_to(&g, 0x2000, 0x1004), Vec::<u64>::new());
        // A call to the entry is not a jump back.
        let mut h = vec![0xe8];
        h.extend_from_slice(&((0x1000u64.wrapping_sub(0x4005)) as i32).to_le_bytes());
        assert_eq!(jumps_to(&h, 0x4000, 0x1000), Vec::<u64>::new());
    }
}
