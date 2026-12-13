// SPDX-License-Identifier: MPL-2.0
//! # Z80 index prefixes: DD/FD redirection and prefix sequencing
//!
//! Spec sections 5.3 and 5.4. The other opcode spaces are in `actions.rs`.
//! ### 5.3 DD / FD spaces (index prefixes)
//!
//! A `DD` byte makes the following instruction behave as if `HL` were `IX`;
//! `FD` likewise with `IY` (Sean Young §§3.2–3.3) [A-05]:
//!
//! - Any use of the 16-bit `HL` pair (in `LD HL,nn`, `ADD HL,rr`,
//!   `INC/DEC HL`, `PUSH/POP HL`, `EX (SP),HL`, `LD (nn),HL`, `LD HL,(nn)`,
//!   `JP (HL)`, `LD SP,HL`) becomes the index register instead.
//! - Any use of `(HL)` becomes `(IX+d)` / `(IY+d)`; the signed displacement
//!   byte `d` is inserted in the instruction stream immediately after the
//!   opcode byte (for `DD CB`, after the `DD CB` pair — §5.5).
//! - Accesses to `H`/`L` become `IXh`/`IXl` (resp. `IYh`/`IYl`) — **except**
//!   when the same instruction also uses the `(IX+d)` memory operand, in
//!   which case `H`/`L` refer to the true HL halves (e.g. `DD 66` =
//!   `LD H,(IX+d)`, `DD 74` = `LD (IX+d),H` with true H). `EX DE,HL`, `EXX`,
//!   and all `ED`-space instructions that name HL are **not** redirected.
//!   `JP (HL)` under prefix is `JP (IX)` — a register jump, no displacement.
//! - An instruction that uses none of HL/H/L/(HL) executes unchanged apart
//!   from the prefix cost (e.g. `DD 00` = `NOP` preceded by a wasted prefix).
//! - Timing: each prefix byte costs one extra M1 fetch (4 T) on top of the
//!   base instruction, *except* that instructions whose base form uses
//!   `(HL)` absorb the displacement fetch into the totals of Table B's
//!   indexed column (19 T loads/ALU, 23 T `INC/DEC (IX+d)`, etc., §9.4).
//!   Chained prefixes (`DD DD … FD …`) each cost 4 T and each increment `R`;
//!   only the last determines IX vs IY.
//! - `R` accounting: see §8 — a single `DD`/`FD` before an instruction
//!   raises the instruction's total R increment to 2 (3+ prefix bytes: one
//!   per byte). The SST/z80 files prefixed `dd `/`fd ` cover every second
//!   byte including no-op-prefix cases; implementers must not special-case
//!   "meaningless" prefixes away, because their cycles and R increments are
//!   observable.
//!
//! ### 5.4 Prefix sequencing and interrupts
//!
//! `DD`/`FD` are prefix state for register meaning, not a separate
//! instruction and not an interrupt boundary (Sean Young §5.5, §3.7)
//! \[A-16]. For the `Q` latch only, each `DD` or `FD` opcode fetch acts as
//! an instruction that does not modify flags and clears `Q` (§3.3). That
//! does not leave prefix state pending, and it does not open an interrupt
//! window.
//!
//! - In a run of `DD`/`FD` bytes the last one wins; any `CB`/`ED`/base byte
//!   consumes and clears the prefix state. The consuming instruction,
//!   including `EX DE,HL` (`EB`), `EXX` and every `ED` opcode, does not
//!   leave the prefix for a later instruction. `EB` under `DD`/`FD`
//!   exchanges the real `DE` and `HL` (Sean Young v0.91 §3.2: "Any usage of
//!   HL is treated as an access to IX (except EX DE,HL and EXX and the ED
//!   prefixed instructions that use HL)"). The prefix still costs one M1
//!   (4 T) and one extra `R` increment. `EB` modifies no flags, so it also
//!   leaves `Q` clear by the ordinary rule. Confidence: `consensus` (Young
//!   §3.2 plus this section; ZEXALL's prefix and exchange tests). The
//!   pinned `dd eb` / `fd eb` files are not in prior discussion's failure list.
//! - Interrupts (maskable and, by the same reasoning, non-maskable) are
//!   **never** accepted in the middle of a prefix run, nor between a prefix
//!   and its instruction, nor in the middle of any instruction. Acceptance
//!   happens only at instruction boundaries (§7.3). Consequently prefix
//!   state never needs to survive an interrupt in the architectural model;
//!   a core that samples interrupts per-T-state must suppress sampling from
//!   the first prefix M1 until the consuming instruction retires.
use crate::{Space, Z80};

pub(super) const fn hi(word: u16) -> u8 {
    word.to_be_bytes()[0]
}

pub(super) const fn lo(word: u16) -> u8 {
    word.to_le_bytes()[0]
}

pub(super) const fn pair(high: u8, low: u8) -> u16 {
    u16::from_be_bytes([high, low])
}

impl Z80 {
    pub(super) fn y(&self) -> u8 {
        (self.st.opcode >> 3) & 7
    }

    pub(super) fn z(&self) -> u8 {
        self.st.opcode & 7
    }

    pub(super) fn pair_field(&self) -> u8 {
        self.y() >> 1
    }

    pub(super) fn indexed(&self) -> bool {
        matches!(
            self.st.space,
            Space::Dd | Space::Fd | Space::Ddcb | Space::Fdcb
        )
    }

    pub(super) fn indexed_cb(&self) -> bool {
        matches!(self.st.space, Space::Ddcb | Space::Fdcb)
    }

    pub(super) fn index_or_hl(&self) -> u16 {
        let r = &self.st.regs;
        match self.st.space {
            Space::Dd | Space::Ddcb => r.ix,
            Space::Fd | Space::Fdcb => r.iy,
            Space::Base | Space::Cb | Space::Ed => r.hl,
        }
    }

    pub(super) fn set_index_or_hl(&mut self, value: u16) {
        let r = &mut self.st.regs;
        match self.st.space {
            Space::Dd | Space::Ddcb => r.ix = value,
            Space::Fd | Space::Fdcb => r.iy = value,
            Space::Base | Space::Cb | Space::Ed => r.hl = value,
        }
    }

    pub(super) fn reg_pair(&self, field: u8, af: bool) -> u16 {
        let r = &self.st.regs;
        match field & 3 {
            0 => r.bc,
            1 => r.de,
            2 => self.index_or_hl(),
            _ if af => pair(r.a, r.f),
            _ => r.sp,
        }
    }

    pub(super) fn set_reg_pair(&mut self, field: u8, af: bool, value: u16) {
        let r = &mut self.st.regs;
        match field & 3 {
            0 => r.bc = value,
            1 => r.de = value,
            2 => self.set_index_or_hl(value),
            _ if af => [r.a, r.f] = value.to_be_bytes(),
            _ => r.sp = value,
        }
    }

    pub(super) fn reg_byte(&self, field: u8, redirect: bool) -> u8 {
        let r = &self.st.regs;
        let hl = if redirect { self.index_or_hl() } else { r.hl };
        match field & 7 {
            0 => hi(r.bc),
            1 => lo(r.bc),
            2 => hi(r.de),
            3 => lo(r.de),
            4 => hi(hl),
            5 => lo(hl),
            6 => self.st.byte,
            _ => r.a,
        }
    }

    pub(super) fn set_reg_byte(&mut self, field: u8, redirect: bool, value: u8) {
        let r = &mut self.st.regs;
        match field & 7 {
            0 => r.bc = pair(value, lo(r.bc)),
            1 => r.bc = pair(hi(r.bc), value),
            2 => r.de = pair(value, lo(r.de)),
            3 => r.de = pair(hi(r.de), value),
            4 | 5 => {
                let hl = if redirect {
                    self.index_or_hl()
                } else {
                    self.st.regs.hl
                };
                let value = if field & 1 == 0 {
                    pair(value, lo(hl))
                } else {
                    pair(hi(hl), value)
                };
                if redirect {
                    self.set_index_or_hl(value);
                } else {
                    self.st.regs.hl = value;
                }
            }
            6 => self.st.byte = value,
            _ => r.a = value,
        }
    }

    pub(super) fn indirect_hl(&self) -> u16 {
        if self.indexed() {
            self.st.regs.wz
        } else {
            self.st.regs.hl
        }
    }

    pub(super) fn indexed_address(&mut self, displacement: u8) {
        self.st.regs.wz = self.index_or_hl().wrapping_add_signed(signed(displacement));
    }

    pub(super) fn push(&mut self, value: u8) {
        let r = &mut self.st.regs;
        r.sp = r.sp.wrapping_sub(1);
        self.st.addr = r.sp;
        self.st.write = value;
    }
}

pub(super) const fn signed(byte: u8) -> i16 {
    let signed = i8::from_ne_bytes([byte]);
    // The byte is the two's-complement displacement on the instruction stream.
    signed as i16
}
