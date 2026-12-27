// SPDX-License-Identifier: MPL-2.0
//! Packed decimal instruction sequencing on the MC68EC020 operand bus.
//!
//! # Operand fields
//!
//! ```text
//! ABCD   1100 Rx:3 1 0000 R/M:1 Ry:3
//! SBCD   1000 Rx:3 1 0000 R/M:1 Ry:3
//! PACK   1000 Rx:3 1 0100 R/M:1 Ry:3;  word 1: adjustment:16
//! UNPK   1000 Rx:3 1 1000 R/M:1 Ry:3;  word 1: adjustment:16
//! NBCD   0100 1000 00 EA:6
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. `ABCD` and `SBCD` have register (`R/M = 0`: `Dy,Dx`) and
//!    pre-decrement memory (`R/M = 1`: `-(Ay),-(Ax)`) forms. Both operate
//!    on bytes. Register mode replaces only bits `7..0` of `Dx` and leaves
//!    bits `31..8` intact. Memory mode decrements and reads `-(Ay)` before
//!    decrementing and reading `-(Ax)`, then writes the byte result back
//!    to `(Ax)` in `DATA` space without asserting `RMC`. Byte pre-decrement
//!    steps `A0..A6` by one and `A7` by two. (Official \[1] §§2.2.5,
//!    pp. 4-2, 4-170 and \[2] §§5.3.3, 8.2.10.)
//! 2. `NBCD` operates on any data-alterable byte effective address (`Dn`,
//!    `(An)`, `(An)+`, `-(An)`, `(d16,An)`, brief/full indexed, `(xxx).W`,
//!    `(xxx).L`). `An` in this opcode slot is `LINK.L`, and PC-relative or
//!    immediate modes decode as undefined. Register mode updates only the
//!    low byte of `Dn`; memory mode reads one byte in `DATA` space and
//!    writes the negated byte back to the same address without asserting
//!    `RMC`. Byte `(A7)+` and `-(A7)` step by two. (Official \[1]
//!    §§2.2.4–2.2.5, p. 4-141 and \[2] §§5.3.3, 8.2.11.)
//! 3. `ABCD`, `SBCD` and `NBCD` set `C` and `X` together from decimal
//!    carry or borrow, clear `Z` when the result is non-zero and leave `Z`
//!    unchanged when the result is zero. The manual leaves `N` and `V`
//!    undefined; [`crate::kernel::bcd`] sets `N` from bit 7 of the
//!    corrected byte, clears `V`, and applies the 68020 nibble/byte
//!    corrections to invalid digits (`> 9`). (Official \[1] pp. 4-2,
//!    4-141, 4-170; single source \[3] for `N`, `V` and invalid digits.)
//! 4. `PACK` and `UNPK` take a 16-bit immediate adjustment word in
//!    `words[1]` and never modify `CCR`. `PACK` adds the 16-bit adjustment
//!    (wrapping modulo `2^16`) to the 16-bit source and concatenates bits
//!    `11..8` and `3..0` into one byte; `UNPK` expands the two nibbles of
//!    the source byte into the low nibbles of two zero-extended bytes and
//!    adds the 16-bit adjustment (wrapping modulo `2^16`). Register mode
//!    leaves the upper 24 (`PACK`) or 16 (`UNPK`) bits of `Dx` intact.
//!    Memory mode pre-decrements and reads the source first (`Size::Word`
//!    for `PACK`, `Size::Byte` for `UNPK`), then pre-decrements and writes
//!    the destination (`Size::Byte` for `PACK`, `Size::Word` for `UNPK`),
//!    stepping `A7` by two even on byte accesses and splitting word
//!    transfers at dynamic port boundaries. (Official \[1] pp. 4-156–4-157,
//!    4-195–4-196 and \[2] §§5.2.1–5.2.3, 8.2.10.)
//!
//! # Known unknowns
//!
//! `U-4974` covers decimal instruction clock counts, overlap tails,
//! memory `PACK`/`UNPK` bus-cycle breakdown, and silicon verification of
//! undefined `N`/`V` flags and invalid-digit results. `U-4908` covers
//! overlap and Chip RAM waits. Bus fault restart belongs to C-17.
//!
//! # References
//!
//! - \[1] Motorola, *M68000 Family Programmer's Reference Manual*,
//!   M68000PM/AD Rev. 1.
//! - \[2] Motorola, *MC68020 / MC68EC020 Microprocessors User's Manual*,
//!   M68020UM/AD Rev. 2.
//! - \[3] `WinUAE`, `gencpu.cpp` at
//!   `07491870b61a20a4b6febf977dacbc2bec25437e`, lines 29–30, 5790–5823,
//!   6006–6040 and 6119–6147.

use super::{
    BusUnit, Cpu, EXECUTE, Effective, Mnemonic, PLACE_UNSUPPORTED, READ_DESTINATION, READ_OPERAND,
    Size, low_word, predec,
};
use crate::exec_bcd::execute_bcd;
use crate::kernel::bcd;

impl Cpu {
    /// Sequences `NBCD` on a data-alterable byte operand.
    pub(super) fn nbcd(&mut self, op: u16) {
        let target = self.target(op);
        if let (EXECUTE, Effective::Memory(address)) = (self.sequencer.mode_field, target) {
            self.read_operand(
                address,
                Size::Byte,
                BusUnit::data_space(&self.registers),
                READ_OPERAND,
            );
            return;
        }
        if !matches!(self.sequencer.mode_field, EXECUTE | READ_OPERAND) {
            self.sequencer.place = PLACE_UNSUPPORTED;
            return;
        }
        let [.., byte] = self.sequencer.operand.to_be_bytes();
        let mut write = None;
        let access = |address, value: Option<u8>| {
            write = value.map(|data| (address, data));
            byte
        };
        if execute_bcd(
            Mnemonic::Nbcd,
            op,
            None,
            target,
            &mut self.registers,
            access,
        )
        .is_err()
        {
            self.sequencer.place = PLACE_UNSUPPORTED;
        } else if let Some((address, data)) = write {
            self.write_operand(address, Size::Byte, u32::from(data));
        } else {
            self.retire();
        }
    }

    /// Sequences `ABCD`, `SBCD`, `PACK` and `UNPK` in register or
    /// pre-decrement memory mode.
    pub(super) fn decimal_pair(&mut self, op: u16, mnemonic: Mnemonic) {
        let adjustment = self.sequencer.words[1];
        if op & 8 == 0 {
            if execute_bcd(
                mnemonic,
                op,
                Some(adjustment),
                Effective::DataRegister(0),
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
        }
        let space = BusUnit::data_space(&self.registers);
        let src = usize::from(op & 7);
        let dst = usize::from((op >> 9) & 7);
        match self.sequencer.mode_field {
            EXECUTE => {
                let size = if mnemonic == Mnemonic::Pack {
                    Size::Word
                } else {
                    Size::Byte
                };
                let address = predec(&mut self.registers, src, size);
                self.read_operand(address, size, space, READ_OPERAND);
            }
            READ_OPERAND => {
                let size = if mnemonic == Mnemonic::Unpk {
                    Size::Word
                } else {
                    Size::Byte
                };
                let address = predec(&mut self.registers, dst, size);
                let value = self.sequencer.operand;
                let [.., byte] = value.to_be_bytes();
                match mnemonic {
                    Mnemonic::Pack => self.write_operand(
                        address,
                        size,
                        u32::from(bcd::pack(low_word(value), adjustment)),
                    ),
                    Mnemonic::Unpk => {
                        self.write_operand(address, size, u32::from(bcd::unpack(byte, adjustment)));
                    }
                    _ => {
                        self.sequencer.words[2] = u16::from(byte);
                        self.sequencer.address = address;
                        self.read_operand(address, size, space, READ_DESTINATION);
                    }
                }
            }
            READ_DESTINATION => {
                let [_, source] = self.sequencer.words[2].to_be_bytes();
                let [.., destination] = self.sequencer.operand.to_be_bytes();
                let arithmetic = if mnemonic == Mnemonic::Abcd {
                    bcd::abcd
                } else {
                    bcd::sbcd
                };
                let (result, ccr) = arithmetic(source, destination, self.registers.sr);
                self.registers.set_ccr(ccr);
                self.write_operand(self.sequencer.address, Size::Byte, u32::from(result));
            }
            _ => self.sequencer.place = PLACE_UNSUPPORTED,
        }
    }
}
