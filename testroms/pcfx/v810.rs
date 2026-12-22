// SPDX-License-Identifier: MPL-2.0
//! V810 fixture encoder for the NEC PC-FX.
//!
//! The PC-FX loader maps a 1 MiB synthetic boot ROM at `0xfff0_0000`. The
//! fixture jumps from the V810 reset PC to its first byte and reports to main
//! RAM. See the [fixture contract](README.md) for mailbox offsets and values.
//!
//! ## Register map
//!
//! Instructions use five-bit GPR fields. R0 reads as zero. The low field in
//! format II can also hold an immediate, system-register ID or bit-string
//! sub-opcode. The fixture uses r1 for the mailbox base and r2–r3 for values.
//!
//! ## Encoding
//!
//! 1. Emit the first halfword first and write each halfword in little-endian
//!    order. Formats I, II, V, VI and VII have a six-bit opcode above two
//!    five-bit fields in the first halfword. (Official, \[1] §5.1.)
//! 2. Format III uses a signed, even nine-bit byte displacement relative to
//!    the branch instruction's PC. Format IV splits a signed, even 26-bit
//!    byte displacement across two halfwords. (Official, \[1] §§4.2.1, 5.1.)
//! 3. Reset begins at `0xffff_fff0`. Only r0 has a defined GPR value at
//!    reset, so the trampoline initializes its jump register. (Official,
//!    \[1] §§9.1–9.2.) The board mapping comes from \[2].
//!
//! ## Known unknowns
//!
//! None for the encodings used here. SDK output and emulator execution are
//! covered by the final fixture qualification pass.
//!
//! ## References
//!
//! 1. NEC, *V810 Family 32-bit Microprocessor Architecture User's Manual*,
//!    U10082EJ1V0UM00, 1st ed., October 1995, §§2, 4.2, 5.1, 5.3, 9.
//!    <https://files.virtual-boy.com/download/978644/u10082ej1v0um00.pdf>
//! 2. *PC-FX Programming Notes*, main RAM and BIOS ROM entries in the
//!    [memory map](https://github.com/pcfx-devel/PC-FX_Programming_Notes/blob/276ed1ccf348c90f17b4e6b1944c932399fcb824/README.md#pcfx-memory-map).
//!
//! Provenance: instruction encodings come from the NEC manual.

#![allow(
    dead_code,
    reason = "Fixture consumers use different subsets of the encoder"
)]

extern crate alloc;

use alloc::{vec, vec::Vec};

pub const BOOT_BASE: u32 = 0xfff0_0000;
pub const BOOT_SIZE: usize = 0x10_0000;
pub const RESET_PC: u32 = 0xffff_fff0;
const RESET_OFFSET: usize = (RESET_PC - BOOT_BASE) as usize;

pub const MAILBOX_ADDR: u32 = 0x1000;
pub const MAILBOX_MAGIC: u32 = 0x5846_4350;
pub const MAILBOX_PASS: u32 = 1;
pub const MAILBOX_FAIL: u32 = 2;
pub const MAILBOX_RESULT: u32 = 42;

#[derive(Default)]
pub struct Asm {
    bytes: Vec<u8>,
}

impl Asm {
    pub fn new() -> Self {
        Self::default()
    }

    /// Byte offset from the beginning of this program.
    pub fn offset(&self) -> usize {
        self.bytes.len()
    }

    pub fn finish(self) -> Vec<u8> {
        self.bytes
    }

    /// Append a literal halfword, including reserved encodings for trap tests.
    pub fn halfword(&mut self, bits: u16) {
        self.bytes.extend_from_slice(&bits.to_le_bytes());
    }

    /// Encode format I or II. The low field is reg1 or a raw five-bit operand.
    ///
    /// # Panics
    ///
    /// Panics if the opcode or either operand exceeds its field width.
    pub fn op16(&mut self, opcode: u8, low: u8, high: u8) {
        assert!(opcode < 64 && low < 32 && high < 32);
        self.halfword(u16::from(opcode) << 10 | u16::from(high) << 5 | u16::from(low));
    }

    /// Encode format V, VI or VII. Supply the entire second halfword in
    /// `tail`, including any displacement or shifted extended sub-opcode.
    ///
    /// # Panics
    ///
    /// Panics if the opcode or either register exceeds its field width.
    pub fn op32(&mut self, opcode: u8, reg1: u8, reg2: u8, tail: u16) {
        self.op16(opcode, reg1, reg2);
        self.halfword(tail);
    }

    /// Encode format III using a signed byte displacement from this branch.
    ///
    /// # Panics
    ///
    /// Panics if the condition exceeds four bits or the displacement is odd
    /// or outside -256..=254.
    pub fn branch(&mut self, condition: u8, displacement: i16) {
        assert!(condition < 16 && (-256..=254).contains(&displacement) && displacement % 2 == 0);
        let bits = u16::from_le_bytes(displacement.to_le_bytes()) & 0x01ff;
        self.halfword(0x8000 | u16::from(condition) << 9 | bits);
    }

    /// Encode JR or JAL using a signed byte displacement from this instruction.
    ///
    /// # Panics
    ///
    /// Panics if the displacement is odd or outside -33,554,432..=33,554,430.
    pub fn jump_relative(&mut self, displacement: i32, link: bool) {
        assert!((-0x0200_0000..=0x01ff_fffe).contains(&displacement) && displacement % 2 == 0);
        let [lo, hi, upper_lo, upper_hi] = displacement.to_le_bytes();
        let opcode = if link { 0xac00 } else { 0xa800 };
        self.halfword(opcode | (u16::from_le_bytes([upper_lo, upper_hi]) & 0x03ff));
        self.halfword(u16::from_le_bytes([lo, hi]));
    }
}

/// Wrap a program linked at `BOOT_BASE` in a zero-filled PC-FX boot image.
///
/// # Panics
///
/// Panics if the program is empty, odd-sized or overlaps the reset vector.
pub fn boot_image(program: &[u8]) -> Vec<u8> {
    assert!(!program.is_empty() && program.len() & 1 == 0 && program.len() <= RESET_OFFSET);
    let mut image = vec![0; BOOT_SIZE];
    image[..program.len()].copy_from_slice(program);

    // MOVHI hi(BOOT_BASE), r0, r1; MOVEA lo(BOOT_BASE), r1, r1; JMP [r1].
    let [lo, hi, upper_lo, upper_hi] = BOOT_BASE.to_le_bytes();
    let mut reset = Asm::new();
    reset.op32(0x2f, 0, 1, u16::from_le_bytes([upper_lo, upper_hi]));
    reset.op32(0x28, 1, 1, u16::from_le_bytes([lo, hi]));
    reset.op16(0x06, 1, 0);
    let reset = reset.finish();
    image[RESET_OFFSET..RESET_OFFSET + reset.len()].copy_from_slice(&reset);
    image
}

/// Payload of `mailbox.s` for direct CPU injection at `BOOT_BASE`.
pub fn mailbox_program() -> Vec<u8> {
    const MOVEA: u8 = 0x28;
    const ST_W: u8 = 0x37;

    let [address_lo, address_hi, _, _] = MAILBOX_ADDR.to_le_bytes();
    let [magic_lo, magic_hi, magic_upper_lo, magic_upper_hi] = MAILBOX_MAGIC.to_le_bytes();

    let mut asm = Asm::new();
    asm.op32(MOVEA, 0, 1, u16::from_le_bytes([address_lo, address_hi]));
    asm.op32(ST_W, 1, 0, 4);
    asm.op32(
        0x2f,
        0,
        2,
        u16::from_le_bytes([magic_upper_lo, magic_upper_hi]),
    ); // MOVHI
    asm.op32(0x2c, 2, 2, u16::from_le_bytes([magic_lo, magic_hi])); // ORI
    asm.op32(ST_W, 1, 2, 0);

    asm.op32(MOVEA, 0, 2, 19);
    asm.op32(0x29, 2, 2, 23); // ADDI
    asm.op32(ST_W, 1, 2, 8);
    asm.op32(MOVEA, 0, 3, 42);
    asm.op16(0x03, 3, 2); // CMP
    asm.op16(0x10, 1, 3); // MOV 1
    asm.branch(2, 4); // BE skips MOV 2
    asm.op16(0x10, 2, 3); // MOV 2
    asm.op32(ST_W, 1, 3, 4);
    asm.branch(5, 0); // BR to self
    asm.finish()
}

/// The bootable mailbox fixture, independent of external tools.
pub fn mailbox_image() -> Vec<u8> {
    boot_image(&mailbox_program())
}

/// A single `HuEXE001` segment with no symbols and an optional zero-filled tail.
pub fn huexe_image(address: u32, size: u32, data: &[u8]) -> Vec<u8> {
    let mut image = vec![0; 0x70];
    image[..8].copy_from_slice(b"HuEXE001");
    image[0x0c..0x10].copy_from_slice(&1u32.to_be_bytes());
    if !data.is_empty() {
        image[0x50..0x54].copy_from_slice(&0x70u32.to_be_bytes());
    }
    image[0x54..0x58].copy_from_slice(&size.to_be_bytes());
    image[0x64..0x68].copy_from_slice(&address.to_be_bytes());
    image.extend_from_slice(data);
    image
}
