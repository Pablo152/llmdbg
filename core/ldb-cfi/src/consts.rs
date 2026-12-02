//! Constants: call-frame instructions (DWARF 5 section 6.4.2 and the GNU
//! and vendor extensions), pointer encodings (`DW_EH_PE_*`, Linux Standard
//! Base), and the x86-64 DWARF register numbers (System V psABI, table
//! "DWARF Register Number Mapping").

// ---------------------------------------------------- call-frame opcodes

/// The high two bits of an opcode that carries an operand in its low six.
pub const DW_CFA_HIGH_MASK: u8 = 0xc0;
pub const DW_CFA_LOW_MASK: u8 = 0x3f;
pub const DW_CFA_ADVANCE_LOC: u8 = 0x40;
pub const DW_CFA_OFFSET: u8 = 0x80;
pub const DW_CFA_RESTORE: u8 = 0xc0;

pub const DW_CFA_NOP: u8 = 0x00;
pub const DW_CFA_SET_LOC: u8 = 0x01;
pub const DW_CFA_ADVANCE_LOC1: u8 = 0x02;
pub const DW_CFA_ADVANCE_LOC2: u8 = 0x03;
pub const DW_CFA_ADVANCE_LOC4: u8 = 0x04;
pub const DW_CFA_OFFSET_EXTENDED: u8 = 0x05;
pub const DW_CFA_RESTORE_EXTENDED: u8 = 0x06;
pub const DW_CFA_UNDEFINED: u8 = 0x07;
pub const DW_CFA_SAME_VALUE: u8 = 0x08;
pub const DW_CFA_REGISTER: u8 = 0x09;
pub const DW_CFA_REMEMBER_STATE: u8 = 0x0a;
pub const DW_CFA_RESTORE_STATE: u8 = 0x0b;
pub const DW_CFA_DEF_CFA: u8 = 0x0c;
pub const DW_CFA_DEF_CFA_REGISTER: u8 = 0x0d;
pub const DW_CFA_DEF_CFA_OFFSET: u8 = 0x0e;
pub const DW_CFA_DEF_CFA_EXPRESSION: u8 = 0x0f;
pub const DW_CFA_EXPRESSION: u8 = 0x10;
pub const DW_CFA_OFFSET_EXTENDED_SF: u8 = 0x11;
pub const DW_CFA_DEF_CFA_SF: u8 = 0x12;
pub const DW_CFA_DEF_CFA_OFFSET_SF: u8 = 0x13;
pub const DW_CFA_VAL_OFFSET: u8 = 0x14;
pub const DW_CFA_VAL_OFFSET_SF: u8 = 0x15;
pub const DW_CFA_VAL_EXPRESSION: u8 = 0x16;
/// MIPS: `DW_CFA_advance_loc8`. Recognised, not supported.
pub const DW_CFA_MIPS_ADVANCE_LOC8: u8 = 0x1d;
/// AArch64: `DW_CFA_AARCH64_negate_ra_state_with_pc`. Recognised, not
/// supported.
pub const DW_CFA_AARCH64_NEGATE_RA_STATE_WITH_PC: u8 = 0x2c;
/// SPARC `DW_CFA_GNU_window_save`; the same opcode is
/// `DW_CFA_AARCH64_negate_ra_state` on AArch64. Recognised, not supported.
pub const DW_CFA_GNU_WINDOW_SAVE: u8 = 0x2d;
pub const DW_CFA_GNU_ARGS_SIZE: u8 = 0x2e;
pub const DW_CFA_GNU_NEGATIVE_OFFSET_EXTENDED: u8 = 0x2f;

// ---------------------------------------------------- pointer encodings

/// No value is present.
pub const DW_EH_PE_OMIT: u8 = 0xff;
/// Mask of the value format (low four bits).
pub const DW_EH_PE_FORMAT_MASK: u8 = 0x0f;
/// Mask of the application (bits 4 to 6).
pub const DW_EH_PE_APPLICATION_MASK: u8 = 0x70;

// Value formats.
pub const DW_EH_PE_ABSPTR: u8 = 0x00;
pub const DW_EH_PE_ULEB128: u8 = 0x01;
pub const DW_EH_PE_UDATA2: u8 = 0x02;
pub const DW_EH_PE_UDATA4: u8 = 0x03;
pub const DW_EH_PE_UDATA8: u8 = 0x04;
/// A signed value of the target's address size.
pub const DW_EH_PE_SIGNED: u8 = 0x08;
pub const DW_EH_PE_SLEB128: u8 = 0x09;
pub const DW_EH_PE_SDATA2: u8 = 0x0a;
pub const DW_EH_PE_SDATA4: u8 = 0x0b;
pub const DW_EH_PE_SDATA8: u8 = 0x0c;

// Applications.
pub const DW_EH_PE_PCREL: u8 = 0x10;
pub const DW_EH_PE_TEXTREL: u8 = 0x20;
pub const DW_EH_PE_DATAREL: u8 = 0x30;
pub const DW_EH_PE_FUNCREL: u8 = 0x40;
pub const DW_EH_PE_ALIGNED: u8 = 0x50;
/// The decoded value is the address of the pointer, not the pointer.
pub const DW_EH_PE_INDIRECT: u8 = 0x80;

// ----------------------------------------- x86-64 DWARF register numbers

pub const X86_64_RAX: u64 = 0;
pub const X86_64_RDX: u64 = 1;
pub const X86_64_RCX: u64 = 2;
pub const X86_64_RBX: u64 = 3;
pub const X86_64_RSI: u64 = 4;
pub const X86_64_RDI: u64 = 5;
pub const X86_64_RBP: u64 = 6;
pub const X86_64_RSP: u64 = 7;
pub const X86_64_R8: u64 = 8;
pub const X86_64_R9: u64 = 9;
pub const X86_64_R10: u64 = 10;
pub const X86_64_R11: u64 = 11;
pub const X86_64_R12: u64 = 12;
pub const X86_64_R13: u64 = 13;
pub const X86_64_R14: u64 = 14;
pub const X86_64_R15: u64 = 15;
/// The return address column (`RA`); holds `rip` after unwinding.
pub const X86_64_RIP: u64 = 16;
/// `xmm0` to `xmm15` are 17 to 32.
pub const X86_64_XMM0: u64 = 17;
pub const X86_64_XMM15: u64 = 32;
/// `st0` to `st7` are 33 to 40.
pub const X86_64_ST0: u64 = 33;
/// `mm0` to `mm7` are 41 to 48.
pub const X86_64_MM0: u64 = 41;
pub const X86_64_RFLAGS: u64 = 49;
pub const X86_64_ES: u64 = 50;
pub const X86_64_CS: u64 = 51;
pub const X86_64_SS: u64 = 52;
pub const X86_64_DS: u64 = 53;
pub const X86_64_FS: u64 = 54;
pub const X86_64_GS: u64 = 55;
pub const X86_64_FS_BASE: u64 = 58;
pub const X86_64_GS_BASE: u64 = 59;
pub const X86_64_TR: u64 = 62;
pub const X86_64_LDTR: u64 = 63;
pub const X86_64_MXCSR: u64 = 64;
pub const X86_64_FCW: u64 = 65;
pub const X86_64_FSW: u64 = 66;
/// `xmm16` to `xmm31` (AVX-512) are 67 to 82.
pub const X86_64_XMM16: u64 = 67;
/// `k0` to `k7` (AVX-512 mask registers) are 118 to 125.
pub const X86_64_K0: u64 = 118;
