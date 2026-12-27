// SPDX-License-Identifier: MPL-2.0
//! Single-bit and bit-field instruction sequencing on the MC68EC020 operand bus.
//!
//! # Operand fields
//!
//! ```text
//! dynamic bit    0000 Dn:3 1 op:2 EA:6                 (op: 00 BTST, 01 BCHG, 10 BCLR, 11 BSET)
//! static bit     0000 1000 0 op:2 EA:6; word 1: 00000000 bit:8
//! bit field      1110 1 op:3 11 EA:6;  word 1: 0 reg:3 Do off:5 Dw wid:5
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Single-bit instructions number bits from the least significant bit
//!    (modulo 32 on `Dn`, modulo 8 on memory or immediate bytes) and
//!    update only `Z`, leaving `X`, `N`, `V` and `C` unchanged. Dynamic
//!    forms take the bit number from `D[(op >> 9) & 7]`; static forms
//!    take the low byte of the second word, ignoring bits 15..8
//!    (`U-4965`). Dynamic `BTST` accepts an immediate byte operand;
//!    static `BTST` does not. (Official \[1] pp. 4-25, 4-27, 4-31, 4-62.)
//! 2. Memory single-bit operations transfer a single byte using the
//!    operand's address space (`PROGRAM` for PC-relative `BTST`, `DATA`
//!    otherwise). `BCHG`, `BCLR` and `BSET` write the modified byte back
//!    to the same address without asserting `RMC`. Byte `(An)+` / `-(An)`
//!    step `A0..A6` by one and `A7` by two. (Official \[1] §§2.2.4–2.2.5,
//!    pp. 4-25–4-31 and \[2] §§5.3.3, 8.2.13.)
//! 3. Bit-field instructions (`BFTST`, `BFEXTU`, `BFCHG`, `BFEXTS`,
//!    `BFCLR`, `BFFFO`, `BFSET`, `BFINS`) number bits from the most
//!    significant bit. Width is 1..=32 (immediate or modulo-32 register
//!    value 0 selects 32). On `Dn`, the offset wraps modulo 32 when
//!    selecting or replacing the field. On memory, the signed 32-bit
//!    offset splits by floor division by 8 into a byte displacement from
//!    the effective address and a starting bit in `0..=7`, spanning 1 to
//!    5 consecutive bytes. (Official \[1] §3.1.6, pp. 4-33–4-52.)
//! 4. `N` reflects the most significant bit of the field and `Z` is set
//!    when all bits of the field are zero; `V` and `C` always clear and
//!    `X` survives. `BFCHG`, `BFCLR` and `BFSET` test the field before
//!    modification; `BFINS` tests the low `width` inserted bits. `BFFFO`
//!    writes the original offset plus the first-one index (or `offset +
//!    width` when all bits are zero) using the unmasked 32-bit register
//!    offset on `Dn` (single source \[3] for the unmasked register
//!    offset). Reserved extension-word bits are ignored (`U-4965`).
//!    (Official \[1] pp. 4-33–4-52.)
//! 5. Memory bit fields issue a 1..=4 byte transfer (using `SIZ` for
//!    three-byte fields) and, for five-byte spans, a second single-byte
//!    transfer at `address + 4`. `BFTST`, `BFEXTU`, `BFEXTS` and `BFFFO`
//!    never write memory and use `PROGRAM` space for PC-relative modes.
//!    `BFCHG`, `BFCLR`, `BFSET` and `BFINS` always read before writing —
//!    including whole-byte `BFINS` — and never assert `RMC`. (Official
//!    \[2] §§5.2.1–5.2.3, 5.3.3, 8.2.14 and \[1] p. 4-33.)
//!
//! # Known unknowns
//!
//! `U-4973` covers bit and bit-field instruction clock counts and
//! operand-dependent timing (including `BFFFO` scan length and the
//! manual's `BFCLR` example discrepancy). `U-4965` covers reserved bits
//! in the second word. `U-4908` covers overlap and Chip RAM waits. Bus
//! fault restart belongs to C-17.
//!
//! # References
//!
//! - \[1] Motorola, *M68000 Family Programmer's Reference Manual*,
//!   M68000PM/AD Rev. 1.
//! - \[2] Motorola, *MC68020 / MC68EC020 Microprocessors User's Manual*,
//!   M68020UM/AD Rev. 2.
//! - \[3] `WinUAE`, `gencpu.cpp` at
//!   `07491870b61a20a4b6febf977dacbc2bec25437e`, lines 9137–9147 and
//!   9171–9174.

use super::{
    BusUnit, Cpu, EXECUTE, Effective, Mnemonic, PLACE_UNSUPPORTED, READ_FIFTH, READ_OPERAND,
    RETIRE, Size, WRITE_FIFTH, high_word, low_word,
};
use crate::exec_bit::{self, MemoryField};
use crate::second::BitField;

impl Cpu {
    /// Sequences `BTST`, `BCHG`, `BCLR` and `BSET`.
    pub(super) fn single_bit(&mut self, op: u16, mnemonic: Mnemonic) {
        let target = self.target(op);
        if let (EXECUTE, Effective::Memory(address)) = (self.sequencer.mode_field, target) {
            self.read_operand(address, Size::Byte, self.operand_space(op), READ_OPERAND);
            return;
        }
        let [.., byte] = self.sequencer.operand.to_be_bytes();
        let mut write = None;
        let access = |address, value: Option<u8>| {
            write = value.map(|data| (address, data));
            byte
        };
        let ok = exec_bit::execute_bit(
            mnemonic,
            op,
            Some(self.sequencer.words[1]),
            target,
            &mut self.registers,
            access,
        )
        .is_ok();
        if !ok {
            self.sequencer.place = PLACE_UNSUPPORTED;
        } else if let Some((address, data)) = write {
            self.write_operand(address, Size::Byte, u32::from(data));
        } else {
            self.retire();
        }
    }

    /// Sequences `BFTST`, `BFEXTU`, `BFCHG`, `BFEXTS`, `BFCLR`, `BFFFO`,
    /// `BFSET` and `BFINS`, including five-byte memory spans.
    pub(super) fn bit_field(&mut self, op: u16, mnemonic: Mnemonic) {
        let field = BitField::from_word(self.sequencer.words[1]);
        let target = self.target(op);
        let Effective::Memory(base) = target else {
            if exec_bit::execute_bitfield(
                mnemonic,
                field,
                target,
                &mut self.registers,
                |_, _| unreachable!(),
            )
            .is_ok()
            {
                self.retire();
            } else {
                self.sequencer.place = PLACE_UNSUPPORTED;
            }
            return;
        };
        let window = MemoryField::new(base, field, &self.registers);
        let space = self.operand_space(op);
        let last = window.address.wrapping_add(4);
        let mut bytes = [0; 5];
        let count = window.span.min(4);
        match self.sequencer.mode_field {
            EXECUTE => {
                self.sequencer.mode_field = READ_OPERAND;
                self.bus.open(window.request(space, None));
                return;
            }
            READ_OPERAND if window.span == 5 => {
                self.sequencer.words[2] = high_word(self.sequencer.operand);
                self.sequencer.words[3] = low_word(self.sequencer.operand);
                self.read_operand(last, Size::Byte, space, READ_FIFTH);
                return;
            }
            READ_OPERAND => {
                bytes[..count].copy_from_slice(&self.sequencer.operand.to_be_bytes()[4 - count..]);
            }
            READ_FIFTH => {
                bytes[..2].copy_from_slice(&self.sequencer.words[2].to_be_bytes());
                bytes[2..4].copy_from_slice(&self.sequencer.words[3].to_be_bytes());
                bytes[4] = self.sequencer.operand.to_be_bytes()[3];
            }
            WRITE_FIFTH => {
                self.write_operand(last, Size::Byte, u32::from(self.sequencer.words[2]));
                return;
            }
            _ => {
                self.sequencer.place = PLACE_UNSUPPORTED;
                return;
            }
        }
        match window.apply(mnemonic, bytes, &mut self.registers) {
            Ok(Some(replacement)) => {
                self.sequencer.mode_field = if window.span == 5 {
                    self.sequencer.words[2] = u16::from(replacement[4]);
                    WRITE_FIFTH
                } else {
                    RETIRE
                };
                self.bus.open(window.request(space, Some(replacement)));
            }
            Ok(None) => self.retire(),
            Err(_) => self.sequencer.place = PLACE_UNSUPPORTED,
        }
    }
}

impl MemoryField {
    /// SIZ can request three bytes as well as a byte, word or long.
    /// A fifth byte goes through a separate request.
    fn request(self, space: u8, write: Option<[u8; 5]>) -> crate::bus::Transfer {
        let count = self.span.min(4);
        let mut request = BusUnit::read_request(self.address, Size::Long, space);
        request.size = u8::try_from(count).unwrap_or(4);
        request.bytes_left = request.size;
        if let Some(bytes) = write {
            let mut data = [0; 4];
            data[4 - count..].copy_from_slice(&bytes[..count]);
            request.write = true;
            request.data = u32::from_be_bytes(data);
        }
        request
    }
}
