#!/usr/bin/env python3
"""Generates core/ldb-disasm/src/tables.rs from the hand-written opcode
tables in this directory (*.tab).

    python3 core/ldb-disasm/gen/gen.py          # writes src/tables.rs
    python3 core/ldb-disasm/gen/gen.py --check  # fails if it is stale

The .tab files are the source of truth: one line per encoding, written by
hand from the Intel SDM (volume 2, appendix A and the instruction pages)
and the AMD APM (volume 3, appendix A; volume 5 for x87, 3DNow! in the
AMD 3DNow! manual, XOP and FMA4 in volume 6). This script only packs them
into literal arrays the core crate can index (Aeneas translates 256-entry
literal arrays cheaply; larger literals exceed Lean's recursion limit, so
every table is cut into 256-entry chunks).

Line format (fields separated by blanks; `#` starts a comment):

    <space>.<map> <pp> <opcode> [conditions] <mnemonic> [operands] [| flags]

space: L legacy (and REX2), V VEX, E EVEX, X XOP (map 8-10), N 3DNow!
       (opcode = the suffix byte), R REX2 only (tried before L for REX2
       encodings).
pp:    `-` none, `66`, `F3`, `F2` (the mandatory prefix; for legacy
       entries a prefix-sensitive opcode), `*` (legacy only: the opcode
       ignores mandatory prefixes; 66 is the operand size, F2/F3 print as
       repnz/repz), or `n` (legacy only: no F2/F3; 66 is the operand
       size).
opcode: a hex byte, or a range `B8-BF` (one entry per opcode).
conditions: /0../7 (ModRM.reg), m (memory form), r (register form),
       rm=N (ModRM.rm, register form), W0 W1, L0 L1 L2 L1+ (256 or 512)
       L01 (128 or 256), o16 o32 o64 (effective operand size), B0 B1
       (REX.B clear or set; only `90`), a64 a32 (address size).
operands: comma-separated, see OPERAND below.
flags: rep repz bnd notrack (prefix words), cmp vpcmp pclmul vpcom
       (predicate aliases), distinct (in the alias field: the destination
       register must differ from the sources, the complex FP16 FMAs), nomask
       (in the alias field: EVEX masking is invalid, the compares into
       EFLAGS), b4 b8 b2 (EVEX broadcast element size),
       er sae (EVEX rounding control / suppress-all-exceptions),
       bx (print {1toN} after a broadcast operand), vexp (print the {vex}
       pseudo-prefix), hlex hlel hles (F2/F3 print as xacquire/xrelease:
       xchg with memory; with lock; F3 on a store), d16 (a 66 prefix is
       consumed even when REX.W sets the operand size; implied by the `n`
       column), noevex (no {evex} pseudo-prefix although a VEX form
       exists), bxa (print {1toN} after any broadcast operand: the
       destination is a mask register), t1b t1w t1 (EVEX compressed
       displacement scaled by the element size: byte, word, dword/qword by
       W), norip (a RIP-relative memory operand is invalid: MPX).
"""

import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "src", "tables.rs")

# ---------------------------------------------------------------------------
# Operand locations and sizes. The same numbers are emitted as `pub const`
# items into tables.rs, so the Rust code names them.

LOCS = [
    "NONE",
    "E",      # ModRM.rm: register or memory
    "M",      # ModRM.rm: memory only
    "R",      # ModRM.rm: register only
    "G",      # ModRM.reg
    "H",      # VEX/EVEX/XOP vvvv
    "Z",      # opcode bits 0-2 (+ REX.B)
    "L",      # register in immediate bits 7-4 (is4)
    "I",      # immediate
    "I2",     # second immediate byte (enter, extrq, insertq)
    "J",      # relative branch target
    "O",      # absolute memory offset (moffs)
    "A",      # accumulator al/ax/eax/rax
    "FIX",    # fixed operand, the size field names it (FIX_*)
    "X",      # string source [rsi]
    "Y",      # string destination [rdi]
    "VS",     # vector-SIB memory, index register as wide as the vector
    "VSH",    # vector-SIB memory, index half as wide (qword elements, dword indices)
]

SIZES = [
    "NONE",   # no size keyword (lea, fxsave, ...)
    "B", "W", "D", "Q",
    "V",      # operand size: 16/32/64
    "Z",      # 16/32 (immediates, ins/outs)
    "V64",    # 64 by default, 16 with 66 (push, pop, near branches)
    "Y",      # 32, or 64 with REX.W
    "VW",     # register: operand size; memory: word (mov sreg, sldt)
    "DW",     # register: 32 (64 with W); memory: word (pinsrw, pextrw)
    "DB",     # register: 32 (64 with W); memory: byte (pinsrb, pextrb)
    "T",      # tbyte (x87 80-bit)
    "O",      # oword (cmpxchg16b)
    "F",      # fword (far pointer m16:32; tbyte with REX.W)
    "SREG", "CR", "DR", "ST",
    "MM",     # MMX register, qword memory
    "MMD",    # MMX register, dword memory
    "X",      # vector register by vector length, memory as wide
    "DQ",     # xmm, xmmword
    "QQ",     # ymm, ymmword
    "SS",     # xmm, dword
    "SD",     # xmm, qword
    "SH",     # xmm, word
    "SB",     # xmm, byte
    "XH",     # half vector: xmm (ymm for 512), memory half as wide
    "XQ",     # quarter vector: xmm, memory a quarter as wide
    "XO",     # eighth: xmm, memory an eighth as wide
    "K",      # mask register (memory: by the K* sizes)
    "KB", "KW", "KD", "KQ",
    "BS",     # immediate byte sign-extended to the operand size
    "BS64",   # immediate byte sign-extended to the V64 size (push)
    "Z64",    # immediate 16/32 sign-extended to the V64 size (push)
    "BND",    # MPX bound register
    "XS",     # vector register by vector length, xmm minimum 256 (vextractf128 source)
    "YX",     # ymm for 512-bit, else xmm (vcvtpd2ps destination)
    "GD",     # register: 32 (64 with W); memory: dword (extractps)
    "VQ",     # register: osz; memory: qword with W else dword ... (movsxd)
    "MMQ",    # register: mm; memory: qword (cvtpi2ps)
    "XL",     # vector register one size up from VL (vpmovqb source etc.)
    "Q32",    # register: 32 with no W, 64 with W; memory: qword (vmovq mem? no)
    "DQ64",   # register: 64; memory: xmmword (invept)
    "FP",     # far pointer: dword with operand size 16, else fword
    "ASZ",    # register as wide as the address size (movdir64b)
    "XZ",     # register zmm only (512-bit operand regardless of L)
    "YY",     # ymm, ymmword regardless of L
    "XD",     # vector by L; memory qword for 128 bits, else as wide (movddup)
]

FIXED = ["NONE", "CL", "DX", "ST", "ONE", "FS", "GS", "XMM0", "AX", "XLAT"]

LOC = {n: i for i, n in enumerate(LOCS)}
SIZE = {n: i for i, n in enumerate(SIZES)}
FIX = {n: i for i, n in enumerate(FIXED)}
assert len(LOCS) <= 32 and len(SIZES) <= 64

def opcode_of(loc, size):
    return LOC[loc] | (SIZE[size] << 5)

def fixed(name):
    return LOC["FIX"] | (FIX[name] << 5)

SPECIAL_TOKENS = {
    "CL": fixed("CL"),
    "DX": fixed("DX"),
    "ST": fixed("ST"),
    "1": fixed("ONE"),
    "FS": fixed("FS"),
    "GS": fixed("GS"),
    "XMM0": fixed("XMM0"),
    "AX": fixed("AX"),
    "Xlat": fixed("XLAT"),
    "STi": opcode_of("R", "ST"),
    "Sw": opcode_of("G", "SREG"),
    "Cq": opcode_of("G", "CR"),
    "Dq": opcode_of("G", "DR"),
    "Pq": opcode_of("G", "MM"),
    "Qq": opcode_of("E", "MM"),
    "Qd": opcode_of("E", "MMD"),
    "Nq": opcode_of("R", "MM"),
    "Mmmq": opcode_of("E", "MMQ"),
    "KG": opcode_of("G", "K"),
    "KR": opcode_of("R", "K"),
    "KH": opcode_of("H", "K"),
    "KEb": opcode_of("E", "KB"),
    "KEw": opcode_of("E", "KW"),
    "KEd": opcode_of("E", "KD"),
    "KEq": opcode_of("E", "KQ"),
    "BG": opcode_of("G", "BND"),
    "BE": opcode_of("E", "BND"),
}

GPR_SIZES = {"b": "B", "w": "W", "d": "D", "q": "Q", "v": "V", "z": "Z", "v64": "V64",
             "y": "Y", "vw": "VW", "dw": "DW", "db": "DB", "t": "T", "o": "O", "f": "F",
             "": "NONE", "bs": "BS", "bs64": "BS64", "z64": "Z64", "gd": "GD", "vq": "VQ",
             "x": "X", "dq": "DQ", "qq": "QQ", "ss": "SS", "sd": "SD", "dq64": "DQ64",
             "fp": "FP", "a": "ASZ"}
VEC_SIZES = {"x": "X", "dq": "DQ", "qq": "QQ", "ss": "SS", "sd": "SD", "sh": "SH",
             "sb": "SB", "d": "SS", "q": "SD", "w": "SH", "b": "SB", "xh": "XH",
             "xq": "XQ", "xo": "XO", "xs": "XS", "yx": "YX", "xl": "XL", "xz": "XZ",
             "yy": "YY", "xd": "XD"}

def operand(tok):
    if tok in SPECIAL_TOKENS:
        return SPECIAL_TOKENS[tok]
    m = re.match(r"^(VSH|VS|I2|E|M|R|G|Z|I|J|O|A|X|Y|V|W|U|H|L|B)(.*)$", tok)
    if not m:
        raise ValueError(f"bad operand {tok!r}")
    loc, s = m.group(1), m.group(2)
    vec = {"V": "G", "W": "E", "U": "R", "H": "H", "L": "L"}
    if loc in vec:
        if s not in VEC_SIZES:
            raise ValueError(f"bad vector size in {tok!r}")
        size = VEC_SIZES[s]
        # Register-only locations: the scalar sizes only change the memory
        # size keyword, so they are all an xmm register.
        if vec[loc] in ("G", "R", "H", "L") and size in ("SS", "SD", "SH", "SB"):
            size = "DQ"
        return opcode_of(vec[loc], size)
    if loc == "B":  # vvvv as a general register (BMI)
        return opcode_of("H", GPR_SIZES[s])
    if loc in ("VS", "VSH"):
        return opcode_of(loc, GPR_SIZES[s])
    if s not in GPR_SIZES:
        raise ValueError(f"bad size in {tok!r}")
    return opcode_of(loc, GPR_SIZES[s])

# ---------------------------------------------------------------------------
# Entry values: see `lookup.rs` for the same layout (the operand form id is
# bits 12-19 and, for ids from 256 on, bit 54).

SPACES = {"L": 0, "V": 1, "E": 2, "X": 3, "N": 4, "R": 5}
PPS = {"-": 0, "66": 1, "F3": 2, "F2": 3, "*": 4, "N": 5}
ALIASES = {"cmp": 1, "vpcmp": 2, "pclmul": 3, "vpcom": 4, "distinct": 5, "nomask": 6}
FLAG_BITS = {"rep": 44, "repz": 45, "bnd": 46, "notrack": 47, "bx": 48, "vexp": 53,
             "hlex": 55, "hlel": 56, "hles": 58, "d16": 57, "noevex": 59, "bxa": 60,
             "norip": 63}
# EVEX compressed displacement by element (Tuple1 Scalar: expand, compress):
# bits 61-62 = 1 byte, 2 word, 3 dword (W0) or qword (W1).
T1S = {"t1b": 1, "t1w": 2, "t1": 3}

def key_of(space, mp, pp, op):
    return (space << 14) | (mp << 11) | (pp << 8) | op

NAME_CHARS = {c: i + 1 for i, c in enumerate("abcdefghijklmnopqrstuvwxyz")}
NAME_CHARS.update({c: 27 + i for i, c in enumerate("0123456789")})
NAME_CHARS["_"] = 37

def pack_name(n):
    if len(n) > 20:
        raise ValueError(f"name too long: {n}")
    words = [0, 0]
    for i, c in enumerate(n):
        words[i // 10] |= NAME_CHARS[c] << (6 * (i % 10))
    return words

def parse(files):
    entries = []  # (key, seq, value-fields)
    names = {}
    forms = {(0, 0, 0, 0): 0}
    seq = 0
    for fn in files:
        for lineno, raw in enumerate(open(fn), 1):
            line = raw.split("#", 1)[0].strip()
            if not line:
                continue
            where = f"{os.path.basename(fn)}:{lineno}"
            flags = []
            if "|" in line:
                line, fl = line.split("|", 1)
                flags = fl.split()
            parts = line.split()
            try:
                sp, mp = parts[0].split(".")
                space = SPACES[sp]
                mp = int(mp)
                if space == 3:
                    mp -= 8
                pp = PPS[parts[1].upper() if parts[1] != "-" else "-"]
                ops = parts[2]
                if "-" in ops:
                    a, b = ops.split("-")
                    opcodes = list(range(int(a, 16), int(b, 16) + 1))
                else:
                    opcodes = [int(ops, 16)]
                i = 3
                cond = {"w": 0, "l": 0, "m": 0, "r": 0, "rm": 0, "o": 0, "b": 0, "a": 0}
                while True:
                    c = parts[i]
                    if re.match(r"^/[0-7]$", c):
                        cond["r"] = 8 + int(c[1])
                    elif c == "m":
                        cond["m"] = 1
                    elif c == "r":
                        cond["m"] = 2
                    elif c.startswith("rm="):
                        cond["rm"] = 8 + int(c[3:])
                        cond["m"] = 2
                    elif c in ("W0", "W1"):
                        cond["w"] = 1 + int(c[1])
                    elif c in ("L0", "L1", "L2", "L1+", "L01"):
                        cond["l"] = {"L0": 1, "L1": 2, "L2": 3, "L1+": 4, "L01": 5}[c]
                    elif c in ("a64", "a32"):
                        cond["a"] = {"a64": 1, "a32": 2}[c]
                    elif c in ("B0", "B1"):
                        cond["b"] = 1 + int(c[1])
                    elif c in ("o16", "o32", "o64"):
                        cond["o"] = {"o16": 1, "o32": 2, "o64": 3}[c]
                    else:
                        break
                    i += 1
                name = parts[i]
                opnds = []
                if i + 1 < len(parts):
                    opnds = "".join(parts[i + 1:]).split(",")
                if len(opnds) > 4:
                    raise ValueError("more than 4 operands")
                codes = [operand(t) for t in opnds] + [0] * (4 - len(opnds))
                form = tuple(codes)
                if form not in forms:
                    forms[form] = len(forms)
                if name not in names:
                    names[name] = None
                v = {"name": name, "form": forms[form], **cond, "alias": 0, "bcst": 0,
                     "rnd": 0, "flags": 0}
                for f in flags:
                    if f in ALIASES:
                        v["alias"] = ALIASES[f]
                    elif f in ("b4", "b8", "b2"):
                        v["bcst"] = {"b4": 1, "b8": 2, "b2": 3}[f]
                    elif f in ("sae", "er"):
                        v["rnd"] = {"sae": 1, "er": 2}[f]
                    elif f in T1S:
                        v["flags"] |= T1S[f] << 61
                    elif f in FLAG_BITS:
                        v["flags"] |= 1 << FLAG_BITS[f]
                    else:
                        raise ValueError(f"bad flag {f}")
                if pp == PPS["N"]:
                    v["flags"] |= 1 << FLAG_BITS["d16"]
                for op in opcodes:
                    entries.append((key_of(space, mp, pp, op), seq, v))
                    seq += 1
            except Exception as e:
                sys.exit(f"{where}: {e}: {raw.rstrip()}")
    return entries, names, forms

def main():
    files = sorted(os.path.join(HERE, f) for f in os.listdir(HERE) if f.endswith(".tab"))
    entries, names, forms = parse(files)
    name_list = ["(bad)"] + sorted(n for n in names)
    name_id = {n: i for i, n in enumerate(name_list)}
    if len(name_list) > 4096:
        sys.exit("too many names")
    if len(forms) > 512:
        sys.exit(f"too many forms: {len(forms)}")
    entries.sort(key=lambda e: (e[0], e[1]))
    keys = []
    vals = []
    for k, _, v in entries:
        val = (name_id[v["name"]] | ((v["form"] & 255) << 12) | ((v["form"] >> 8) << 54) | (v["w"] << 20) | (v["l"] << 22)
               | (v["m"] << 25) | (v["r"] << 27) | (v["rm"] << 31) | (v["o"] << 35)
               | (v["alias"] << 37) | (v["bcst"] << 40) | (v["rnd"] << 42) | v["flags"]
               | (v["b"] << 49) | (v["a"] << 51))
        keys.append(k)
        vals.append(val)
    form_list = [None] * len(forms)
    for f, i in forms.items():
        form_list[i] = f[0] | (f[1] << 16) | (f[2] << 32) | (f[3] << 48)
    out = []
    w = out.append
    w("//! Opcode tables, generated by `gen/gen.py` from the hand-written `gen/*.tab`")
    w("//! files. Do not edit; change the `.tab` files and run the script.")
    w("//!")
    w(f"//! {len(entries)} entries, {len(name_list)} mnemonics, {len(forms)} operand forms.")
    w("//! Every table is cut into 256-entry literal arrays (larger literals exceed")
    w("//! Lean's recursion limit when Aeneas translates them).")
    w("")
    w("// Operand locations (bits 0-4 of an operand code).")
    for i, n in enumerate(LOCS):
        w(f"pub const LOC_{n}: u16 = {i};")
    w("")
    w("// Operand sizes and register classes (bits 5-10 of an operand code).")
    for i, n in enumerate(SIZES):
        w(f"pub const SZ_{n}: u16 = {i};")
    w("")
    w("// Fixed operands (`LOC_FIX`; the size field names them).")
    for i, n in enumerate(FIXED):
        w(f"pub const FIX_{n}: u16 = {i};")
    w("")
    w(f"/// Number of entries in `KEYS*`/`VALS*`, sorted by key.")
    w(f"pub const NENTRIES: usize = {len(entries)};")
    w(f"/// Number of mnemonics; id 0 is `(bad)`.")
    w(f"pub const NNAMES: usize = {len(name_list)};")
    w("")

    def chunks(arr, pad):
        res = []
        for i in range(0, max(len(arr), 1), 256):
            c = arr[i:i + 256]
            c = c + [pad] * (256 - len(c))
            res.append(c)
        return res

    def emit(prefix, ty, arr, pad, doc):
        cs = chunks(arr, pad)
        for ci, c in enumerate(cs):
            w(f"/// {doc} ({ci * 256}..{ci * 256 + 255}).")
            w(f"pub const {prefix}{ci}: [{ty}; 256] = [")
            for r in range(0, 256, 8):
                w("    " + ", ".join(str(x) for x in c[r:r + 8]) + ",")
            w("];")
            w("")
        return len(cs)

    nk = emit("KEYS", "u32", keys, 0xFFFFFFFF, "Entry keys, sorted")
    nv = emit("VALS", "u64", vals, 0, "Entry values")
    packed = [pack_name(n) if n != "(bad)" else [0, 0] for n in name_list]
    na = emit("NAMES_A", "u64", [p[0] for p in packed], 0, "Mnemonic characters 0-9, 6 bits each")
    nb = emit("NAMES_B", "u64", [p[1] for p in packed], 0, "Mnemonic characters 10-19")
    nf = emit("FORMS", "u64", form_list, 0, "Operand forms: four 16-bit operand codes, first operand lowest")

    def accessor(fn, prefix, n, ty, default, doc):
        w(f"/// {doc}")
        w(f"pub fn {fn}(i: usize) -> {ty} {{")
        w("    let j = i & 255;")
        w("    match i >> 8 {")
        for k in range(n):
            w(f"        {k} => {prefix}{k}[j],")
        w(f"        _ => {default},")
        w("    }")
        w("}")
        w("")

    accessor("key_at", "KEYS", nk, "u32", "4294967295", "The key of entry `i` (`u32::MAX` past the end).")
    accessor("val_at", "VALS", nv, "u64", "0", "The value of entry `i` (0 past the end).")
    accessor("name_a", "NAMES_A", na, "u64", "0", "Characters 0-9 of mnemonic `i`.")
    accessor("name_b", "NAMES_B", nb, "u64", "0", "Characters 10-19 of mnemonic `i`.")
    accessor("form_at", "FORMS", nf, "u64", "0", "The operand form `i`.")
    text = "\n".join(out) + "\n"
    if "--check" in sys.argv:
        if open(OUT).read() != text:
            sys.exit("src/tables.rs is out of date: run gen/gen.py")
        return
    open(OUT, "w").write(text)
    # Name ids the Rust code refers to by name.
    print(f"{len(entries)} entries, {len(name_list)} names, {len(forms)} forms, "
          f"{nk} key chunks", file=sys.stderr)

if __name__ == "__main__":
    main()
