//! DWARF constants used by line-number programs (DWARF 5, section 7.22, and
//! section 7.5.6 for the forms).

/// Standard opcodes.
pub const DW_LNS_COPY: u8 = 0x01;
pub const DW_LNS_ADVANCE_PC: u8 = 0x02;
pub const DW_LNS_ADVANCE_LINE: u8 = 0x03;
pub const DW_LNS_SET_FILE: u8 = 0x04;
pub const DW_LNS_SET_COLUMN: u8 = 0x05;
pub const DW_LNS_NEGATE_STMT: u8 = 0x06;
pub const DW_LNS_SET_BASIC_BLOCK: u8 = 0x07;
pub const DW_LNS_CONST_ADD_PC: u8 = 0x08;
pub const DW_LNS_FIXED_ADVANCE_PC: u8 = 0x09;
pub const DW_LNS_SET_PROLOGUE_END: u8 = 0x0a;
pub const DW_LNS_SET_EPILOGUE_BEGIN: u8 = 0x0b;
pub const DW_LNS_SET_ISA: u8 = 0x0c;

/// Extended opcodes (introduced by a 0 byte and a ULEB128 length).
pub const DW_LNE_END_SEQUENCE: u8 = 0x01;
pub const DW_LNE_SET_ADDRESS: u8 = 0x02;
/// DWARF 2 to 4 only; reserved in DWARF 5.
pub const DW_LNE_DEFINE_FILE: u8 = 0x03;
pub const DW_LNE_SET_DISCRIMINATOR: u8 = 0x04;

/// Line-number header entry content types (DWARF 5).
pub const DW_LNCT_PATH: u64 = 0x1;
pub const DW_LNCT_DIRECTORY_INDEX: u64 = 0x2;
pub const DW_LNCT_TIMESTAMP: u64 = 0x3;
pub const DW_LNCT_SIZE: u64 = 0x4;
pub const DW_LNCT_MD5: u64 = 0x5;

/// Attribute forms accepted in DWARF 5 entry formats.
pub const DW_FORM_BLOCK2: u64 = 0x03;
pub const DW_FORM_BLOCK4: u64 = 0x04;
pub const DW_FORM_DATA2: u64 = 0x05;
pub const DW_FORM_DATA4: u64 = 0x06;
pub const DW_FORM_DATA8: u64 = 0x07;
pub const DW_FORM_STRING: u64 = 0x08;
pub const DW_FORM_BLOCK: u64 = 0x09;
pub const DW_FORM_BLOCK1: u64 = 0x0a;
pub const DW_FORM_DATA1: u64 = 0x0b;
pub const DW_FORM_SDATA: u64 = 0x0d;
pub const DW_FORM_STRP: u64 = 0x0e;
pub const DW_FORM_UDATA: u64 = 0x0f;
pub const DW_FORM_STRX: u64 = 0x1a;
pub const DW_FORM_DATA16: u64 = 0x1e;
pub const DW_FORM_LINE_STRP: u64 = 0x1f;
pub const DW_FORM_STRX1: u64 = 0x25;
pub const DW_FORM_STRX2: u64 = 0x26;
pub const DW_FORM_STRX3: u64 = 0x27;
pub const DW_FORM_STRX4: u64 = 0x28;
