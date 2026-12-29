// SPDX-License-Identifier: MPL-2.0
//! `PIC16C5x` execution core, ROM loader, timer/WDT, `/MCLR` reset, and
//! [`top_state::Stateful`] implementation (`P16C` v1).

use top_state::{MemBlock, StateError, Stateful};

use crate::bus::{Pic16c5xBus, Port};
use crate::state::{
    Config, MAX_ROM_WORDS, MIDWAY_U64_TRAILER_BYTES, OPTION_MASK, OPTION_PS_MASK, OPTION_PSA,
    OPTION_T0CS, OPTION_T0SE, RomLoadError, STATUS_C, STATUS_DC, STATUS_PD, STATUS_TO,
    STATUS_WRITABLE_MASK, STATUS_Z, State, Variant,
};

/// Mask applied to every 12-bit program memory instruction word.
const OPCODE_MASK: u16 = 0x0FFF;

/// Resolved target of a 5-bit file register operand (`f = 0x00..=0x1F`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RegTarget {
    /// Indirect `INDF` access with `(FSR & 0x1F) == 0`: reads `0`, writes ignored.
    NullIndf,
    /// `TMR0` / `RTCC` (`0x01`).
    Tmr0,
    /// `PCL` (`0x02`).
    Pcl,
    /// `STATUS` (`0x03`).
    Status,
    /// `FSR` (`0x04`).
    Fsr,
    /// `PORTA` (`0x05`).
    PortA,
    /// `PORTB` (`0x06`).
    PortB,
    /// `PORTC` on `PIC16C55`/`57`, or general-purpose RAM byte `gp07` on `PIC16C54`/`56`.
    Reg07,
    /// Index (`0..72`) into [`State::ram`].
    Ram(usize),
}

/// Side effects recorded when writing a file register.
#[derive(Clone, Copy, Debug)]
struct WriteEffect {
    wrote_pcl: bool,
    wrote_tmr0: bool,
}

impl WriteEffect {
    const NONE: Self = Self {
        wrote_pcl: false,
        wrote_tmr0: false,
    };
}

/// Execution result of one decoded instruction.
#[derive(Clone, Copy, Debug)]
struct StepOutcome {
    cycles: u32,
    wrote_tmr0: bool,
    cleared_wdt: bool,
}

/// Pure ALU output of a byte-oriented instruction (`group` in `0x02..=0x0F`).
#[derive(Clone, Copy, Debug)]
struct AluOutput {
    result: u8,
    skip: bool,
    update_z: bool,
    carry: Option<bool>,
    digit_carry: Option<bool>,
}

impl AluOutput {
    const fn z(result: u8) -> Self {
        Self {
            result,
            skip: false,
            update_z: true,
            carry: None,
            digit_carry: None,
        }
    }

    const fn plain(result: u8, skip: bool) -> Self {
        Self {
            result,
            skip,
            update_z: false,
            carry: None,
            digit_carry: None,
        }
    }

    const fn with_carry(result: u8, carry: bool) -> Self {
        Self {
            result,
            skip: false,
            update_z: false,
            carry: Some(carry),
            digit_carry: None,
        }
    }
}

fn compute_byte_alu(group: u16, val: u8, w: u8, old_c: bool) -> AluOutput {
    match group {
        0x02 => AluOutput {
            // SUBWF f, d: f - W (C = !borrow, DC = !digit_borrow).
            result: val.wrapping_sub(w),
            skip: false,
            update_z: true,
            carry: Some(val >= w),
            digit_carry: Some((val & 0x0F) >= (w & 0x0F)),
        },
        0x03 => AluOutput::z(val.wrapping_sub(1)), // DECF
        0x04 => AluOutput::z(val | w),             // IORWF
        0x05 => AluOutput::z(val & w),             // ANDWF
        0x06 => AluOutput::z(val ^ w),             // XORWF
        0x07 => {
            // ADDWF f, d
            let sum = u16::from(val) + u16::from(w);
            AluOutput {
                result: sum.to_le_bytes()[0],
                skip: false,
                update_z: true,
                carry: Some(sum > 0x00FF),
                digit_carry: Some((val & 0x0F) + (w & 0x0F) > 0x0F),
            }
        }
        0x08 => AluOutput::z(val),                 // MOVF
        0x09 => AluOutput::z(!val),                // COMF
        0x0A => AluOutput::z(val.wrapping_add(1)), // INCF
        0x0B => {
            // DECFSZ f, d
            let res = val.wrapping_sub(1);
            AluOutput::plain(res, res == 0)
        }
        0x0C => AluOutput::with_carry((val >> 1) | if old_c { 0x80 } else { 0 }, (val & 1) != 0),
        0x0D => AluOutput::with_carry((val << 1) | u8::from(old_c), (val & 0x80) != 0),
        0x0E => AluOutput::plain(val.rotate_left(4), false), // SWAPF
        _ => {
            // 0x0F: INCFSZ f, d
            let res = val.wrapping_add(1);
            AluOutput::plain(res, res == 0)
        }
    }
}

/// Microchip `PIC16C54`/`55`/`56`/`57` baseline 12-bit microcontroller core.
pub struct Pic16c5x {
    config: Config,
    state: State,
    rom: [u16; MAX_ROM_WORDS],
}

impl Pic16c5x {
    /// Create a new `PIC16C5x` powered on with erased (`0x0FFF`) program ROM.
    #[must_use]
    pub const fn new(config: Config) -> Self {
        let sanitized = Config {
            variant: config.variant,
            wdt_enabled: config.wdt_enabled,
            wdt_period_cycles: config.effective_wdt_period(),
        };
        Self {
            config: sanitized,
            state: State::power_on(sanitized.variant),
            rom: [OPCODE_MASK; MAX_ROM_WORDS],
        }
    }

    /// Convenience constructor for a variant with default fuse configuration (WDT off).
    #[must_use]
    pub const fn for_variant(variant: Variant) -> Self {
        Self::new(Config::new(variant))
    }

    /// Configured silicon variant.
    #[must_use]
    pub const fn variant(&self) -> Variant {
        self.config.variant
    }

    /// Read-only view of the current architectural state.
    #[must_use]
    pub const fn state(&self) -> &State {
        &self.state
    }

    /// Program ROM slice sized to this variant's capacity (`512`, `1024`, or `2048` words).
    #[must_use]
    pub fn rom(&self) -> &[u16] {
        &self.rom[..self.config.variant.rom_words()]
    }

    /// Load 12-bit instruction words starting at address `0`.
    ///
    /// Every word is masked to 12 bits (`0x0FFF`); words beyond `words.len()`
    /// are reset to the erased EPROM value `0x0FFF`.
    ///
    /// # Errors
    /// Returns [`RomLoadError::TooManyWords`] if `words.len()` exceeds the
    /// configured variant's ROM capacity.
    pub fn load_rom_words(&mut self, words: &[u16]) -> Result<(), RomLoadError> {
        let capacity = self.config.variant.rom_words();
        if words.len() > capacity {
            return Err(RomLoadError::TooManyWords {
                capacity,
                actual: words.len(),
            });
        }
        self.rom.fill(OPCODE_MASK);
        for (dst, &word) in self.rom.iter_mut().zip(words.iter()) {
            *dst = word & OPCODE_MASK;
        }
        Ok(())
    }

    /// Write a single 12-bit instruction word at `address`, wrapping `address`
    /// with `& self.config.variant.pc_mask()` and masking `word` to 12 bits.
    pub fn write_rom_word(&mut self, address: u16, word: u16) {
        let index = usize::from(address & self.config.variant.pc_mask());
        self.rom[index] = word & OPCODE_MASK;
    }

    /// Load program ROM from little-endian 16-bit word bytes.
    ///
    /// Accepts either an exact raw image (`2 * variant.rom_words()` bytes, e.g.
    /// 4,096 bytes on `PIC16C57`) or a Midway `.u64` image with 9 trailing
    /// programmer/config bytes (`2 * variant.rom_words() + 9` bytes, e.g. 4,105
    /// bytes for `463_mk3_ultimate.u64`). Returns the 9 trailing bytes when
    /// present (`U-6485`).
    ///
    /// # Errors
    /// Returns [`RomLoadError::InvalidByteLength`] when `bytes.len()` does not
    /// match either accepted length.
    pub fn load_rom_le_bytes(
        &mut self,
        bytes: &[u8],
    ) -> Result<Option<[u8; MIDWAY_U64_TRAILER_BYTES]>, RomLoadError> {
        let words = self.config.variant.rom_words();
        let expected_raw = words * 2;
        let expected_with_trailer = expected_raw + MIDWAY_U64_TRAILER_BYTES;
        if bytes.len() != expected_raw && bytes.len() != expected_with_trailer {
            return Err(RomLoadError::InvalidByteLength {
                expected_raw,
                expected_with_trailer,
                actual: bytes.len(),
            });
        }
        self.rom.fill(OPCODE_MASK);
        let (word_bytes, tail) = bytes.split_at(expected_raw);
        for (dst, chunk) in self.rom[..words].iter_mut().zip(word_bytes.chunks_exact(2)) {
            *dst = u16::from_le_bytes([chunk[0], chunk[1]]) & OPCODE_MASK;
        }
        let trailer: Option<[u8; MIDWAY_U64_TRAILER_BYTES]> = tail.try_into().ok();
        Ok(trailer)
    }

    /// Perform a full power-on reset (clears RAM and latches; sets `/TO = 1`, `/PD = 1`).
    pub fn power_on_reset(&mut self, bus: &mut impl Pic16c5xBus) {
        self.state = State::power_on(self.config.variant);
        self.notify_all_ports(bus);
    }

    /// Drive the active-low `/MCLR` reset pin (`false` = hold in reset, `true` = run).
    ///
    /// A falling edge (`true -> false`) performs a `/MCLR` reset immediately:
    /// `PC` returns to the reset vector, `OPTION` resets to `0x3F`, `TRIS`
    /// registers return to all inputs, `STATUS[7:5]` clear, and `/TO`/`/PD`
    /// reflect normal vs `SLEEP` wake-up per DS30453D Table 7-1. While held low,
    /// [`Self::step`] remains idle without executing instructions (`U-6484`).
    pub fn set_mclr(&mut self, mclr_high: bool, bus: &mut impl Pic16c5xBus) {
        let hold = !mclr_high;
        if hold && !self.state.mclr_held {
            self.apply_mclr_reset(bus);
        }
        self.state.mclr_held = hold;
    }

    /// Pulse `/MCLR` low and release immediately.
    pub fn mclr_reset(&mut self, bus: &mut impl Pic16c5xBus) {
        self.apply_mclr_reset(bus);
        self.state.mclr_held = false;
    }

    /// Drive the external `T0CKI` timer clock pin.
    ///
    /// When `OPTION.T0CS == 1`, a transition matching `OPTION.T0SE` (`0` =
    /// rising edge, `1` = falling edge) advances `TMR0` (through the prescaler
    /// when `OPTION.PSA == 0`) unless halted or within a 2-cycle `TMR0` write
    /// inhibit window.
    pub fn set_t0cki(&mut self, high: bool) {
        let prev = self.state.t0cki_prev;
        self.state.t0cki_prev = high;
        if self.state.mclr_held || self.state.sleeping {
            return;
        }
        if (self.state.option & OPTION_T0CS) == 0 {
            return;
        }
        let falling_select = (self.state.option & OPTION_T0SE) != 0;
        let edge = if falling_select {
            prev && !high
        } else {
            !prev && high
        };
        if edge && self.state.tmr0_inhibit == 0 {
            self.clock_tmr0();
        }
    }

    /// Execute one instruction (or one idle cycle while held in `/MCLR` or `SLEEP`).
    ///
    /// Returns the number of instruction cycles consumed (`1` or `2`). Multiply
    /// by [`crate::OSCILLATOR_CYCLES_PER_INSTRUCTION`] (`4`) to convert to
    /// oscillator clocks.
    pub fn step(&mut self, bus: &mut impl Pic16c5xBus) -> u32 {
        if self.state.mclr_held {
            return 1;
        }
        if self.state.sleeping {
            self.tick_wdt(bus);
            return 1;
        }
        let pc_mask = self.config.variant.pc_mask();
        let fetch_pc = self.state.pc & pc_mask;
        let opcode = self.rom[usize::from(fetch_pc)] & OPCODE_MASK;
        self.state.pc = fetch_pc.wrapping_add(1) & pc_mask;

        let outcome = self.execute(opcode, bus);
        self.advance_timers(outcome, bus);
        outcome.cycles
    }

    /// Advance internal `TMR0` and `WDT` for the instruction's elapsed cycles.
    fn advance_timers(&mut self, outcome: StepOutcome, bus: &mut impl Pic16c5xBus) {
        for cycle_index in 0..outcome.cycles {
            // Writing TMR0 in Q4 of cycle 0 inhibits increments for the next 2
            // cycles without ticking TMR0 on cycle 0 itself. SLEEP stops TMR0.
            if !(self.state.sleeping || outcome.wrote_tmr0 && cycle_index == 0) {
                self.tick_tmr0_cycle();
            }
            if !(outcome.cleared_wdt && cycle_index == 0) {
                self.tick_wdt(bus);
            }
            if self.state.mclr_held {
                break;
            }
        }
    }

    fn tick_tmr0_cycle(&mut self) {
        if self.state.tmr0_inhibit > 0 {
            self.state.tmr0_inhibit -= 1;
            return;
        }
        if (self.state.option & OPTION_T0CS) == 0 {
            self.clock_tmr0();
        }
    }

    fn clock_tmr0(&mut self) {
        if (self.state.option & OPTION_PSA) == 0 {
            let rate = 2u16 << (self.state.option & OPTION_PS_MASK);
            let next = u16::from(self.state.prescaler) + 1;
            if next >= rate {
                self.state.prescaler = 0;
                self.state.tmr0 = self.state.tmr0.wrapping_add(1);
            } else {
                self.state.prescaler = next.to_le_bytes()[0];
            }
        } else {
            self.state.tmr0 = self.state.tmr0.wrapping_add(1);
        }
    }

    fn tick_wdt(&mut self, bus: &mut impl Pic16c5xBus) {
        if !self.config.wdt_enabled {
            return;
        }
        self.state.wdt_counter += 1;
        if self.state.wdt_counter < self.config.effective_wdt_period() {
            return;
        }
        self.state.wdt_counter = 0;
        if (self.state.option & OPTION_PSA) != 0 {
            let rate = 1u16 << (self.state.option & OPTION_PS_MASK);
            let next = u16::from(self.state.prescaler) + 1;
            if next < rate {
                self.state.prescaler = next.to_le_bytes()[0];
                return;
            }
            self.state.prescaler = 0;
        }
        self.apply_wdt_reset(bus);
    }

    fn apply_mclr_reset(&mut self, bus: &mut impl Pic16c5xBus) {
        let was_sleeping = self.state.sleeping;
        self.state.sleeping = false;
        self.state.pc = self.config.variant.reset_vector();
        self.state.option = OPTION_MASK;
        self.state.tmr0_inhibit = 0;
        self.state.wdt_counter = 0;
        self.state.prescaler = 0;
        // Clear PA2:PA0; on wake-up from SLEEP set /TO = 1 and /PD = 0,
        // otherwise leave /TO, /PD, Z, DC, C unchanged (DS30453D Table 7-1).
        if was_sleeping {
            self.state.status = (self.state.status & 0x07) | STATUS_TO;
        } else {
            self.state.status &= 0x1F;
        }
        self.reset_tris(bus);
    }

    fn apply_wdt_reset(&mut self, bus: &mut impl Pic16c5xBus) {
        let was_sleeping = self.state.sleeping;
        self.state.sleeping = false;
        self.state.pc = self.config.variant.reset_vector();
        self.state.option = OPTION_MASK;
        self.state.tmr0_inhibit = 0;
        // Clear PA2:PA0 and /TO = 0; /PD = 0 on SLEEP wake-up, /PD = 1 otherwise.
        self.state.status &= 0x07;
        if !was_sleeping {
            self.state.status |= STATUS_PD;
        }
        self.reset_tris(bus);
    }

    fn reset_tris(&mut self, bus: &mut impl Pic16c5xBus) {
        self.state.tris = [0x0F, 0xFF, 0xFF];
        self.notify_all_ports(bus);
    }

    fn notify_all_ports(&self, bus: &mut impl Pic16c5xBus) {
        bus.write_port(Port::A, self.state.port_latch[0], self.state.tris[0]);
        bus.write_port(Port::B, self.state.port_latch[1], self.state.tris[1]);
        if self.config.variant.has_port_c() {
            bus.write_port(Port::C, self.state.port_latch[2], self.state.tris[2]);
        }
    }

    /// Decode and execute one 12-bit instruction word.
    fn execute(&mut self, opcode: u16, bus: &mut impl Pic16c5xBus) -> StepOutcome {
        match opcode >> 10 {
            0 => self.exec_byte_or_control(opcode, bus),
            1 => self.exec_bit_op(opcode, bus),
            _ => self.exec_literal_or_branch(opcode),
        }
    }

    /// Execute `00xx_xxxx_xxxx` (`0x000..=0x3FF`): control and byte-oriented ops.
    fn exec_byte_or_control(&mut self, opcode: u16, bus: &mut impl Pic16c5xBus) -> StepOutcome {
        let group = opcode >> 6;
        if group == 0 {
            return self.exec_group_zero(opcode, bus);
        }
        if group == 1 {
            // 0000_01df_ffff: CLRW (d = 0) / CLRF f (d = 1).
            return if (opcode & 0x0020) == 0 {
                self.state.w = 0;
                self.set_z(true);
                StepOutcome {
                    cycles: 1,
                    wrote_tmr0: false,
                    cleared_wdt: false,
                }
            } else {
                let target = self.resolve_reg((opcode & 0x1F).to_le_bytes()[0]);
                let effect = self.write_reg(target, 0, bus);
                self.set_z(true);
                StepOutcome {
                    cycles: if effect.wrote_pcl { 2 } else { 1 },
                    wrote_tmr0: effect.wrote_tmr0,
                    cleared_wdt: false,
                }
            };
        }
        self.exec_byte_alu(group, opcode, bus)
    }

    /// Execute `0000_00xx_xxxx` (`0x000..=0x03F`): `NOP`, `OPTION`, `SLEEP`, `CLRWDT`, `TRIS`, `MOVWF`.
    fn exec_group_zero(&mut self, opcode: u16, bus: &mut impl Pic16c5xBus) -> StepOutcome {
        if (opcode & 0x0020) != 0 {
            // 0000_001f_ffff: MOVWF f.
            let target = self.resolve_reg((opcode & 0x1F).to_le_bytes()[0]);
            let effect = self.write_reg(target, self.state.w, bus);
            return StepOutcome {
                cycles: if effect.wrote_pcl { 2 } else { 1 },
                wrote_tmr0: effect.wrote_tmr0,
                cleared_wdt: false,
            };
        }
        let mut cleared_wdt = false;
        match opcode {
            0x0002 => {
                // OPTION
                self.state.option = self.state.w & OPTION_MASK;
            }
            0x0003 => {
                // SLEEP: clear WDT (and prescaler if PSA == 1), /TO = 1, /PD = 0.
                self.state.wdt_counter = 0;
                if (self.state.option & OPTION_PSA) != 0 {
                    self.state.prescaler = 0;
                }
                self.state.status = (self.state.status | STATUS_TO) & !STATUS_PD;
                self.state.sleeping = true;
                cleared_wdt = true;
            }
            0x0004 => {
                // CLRWDT: clear WDT (and prescaler if PSA == 1), /TO = 1, /PD = 1.
                self.state.wdt_counter = 0;
                if (self.state.option & OPTION_PSA) != 0 {
                    self.state.prescaler = 0;
                }
                self.state.status |= STATUS_TO | STATUS_PD;
                cleared_wdt = true;
            }
            0x0005 => {
                // TRIS 5 (PORTA)
                let tris = self.state.w & 0x0F;
                self.state.tris[0] = tris;
                bus.write_port(Port::A, self.state.port_latch[0], tris);
            }
            0x0006 => {
                // TRIS 6 (PORTB)
                let tris = self.state.w;
                self.state.tris[1] = tris;
                bus.write_port(Port::B, self.state.port_latch[1], tris);
            }
            0x0007 if self.config.variant.has_port_c() => {
                // TRIS 7 (PORTC on PIC16C55/57)
                let tris = self.state.w;
                self.state.tris[2] = tris;
                bus.write_port(Port::C, self.state.port_latch[2], tris);
            }
            _ => {
                // 0x0000 (NOP), TRIS 7 on PIC16C54/56, and unimplemented
                // 0x0001 / 0x0008..=0x001F decode as NOP (Microchip DS30453D Table 9-1).
            }
        }
        StepOutcome {
            cycles: 1,
            wrote_tmr0: false,
            cleared_wdt,
        }
    }

    /// Execute byte-oriented ALU ops (`group` in `0x02..=0x0F`).
    fn exec_byte_alu(
        &mut self,
        group: u16,
        opcode: u16,
        bus: &mut impl Pic16c5xBus,
    ) -> StepOutcome {
        let dest_file = (opcode & 0x0020) != 0;
        let target = self.resolve_reg((opcode & 0x1F).to_le_bytes()[0]);
        let val = self.read_reg(target, bus);
        let old_c = (self.state.status & STATUS_C) != 0;
        let alu = compute_byte_alu(group, val, self.state.w, old_c);

        let effect = if dest_file {
            self.write_reg(target, alu.result, bus)
        } else {
            self.state.w = alu.result;
            WriteEffect::NONE
        };

        // Flag latches update after register write so STATUS-targeted ALU ops
        // reflect the instruction's flag results.
        if let Some(carry) = alu.carry {
            self.set_flag(STATUS_C, carry);
        }
        if let Some(digit_carry) = alu.digit_carry {
            self.set_flag(STATUS_DC, digit_carry);
        }
        if alu.update_z {
            self.set_z(alu.result == 0);
        }
        if alu.skip {
            self.state.pc = self.state.pc.wrapping_add(1) & self.config.variant.pc_mask();
        }
        StepOutcome {
            cycles: if alu.skip || effect.wrote_pcl { 2 } else { 1 },
            wrote_tmr0: effect.wrote_tmr0,
            cleared_wdt: false,
        }
    }

    /// Execute `01xx_xxxx_xxxx` (`0x400..=0x7FF`): `BCF`, `BSF`, `BTFSC`, `BTFSS`.
    fn exec_bit_op(&mut self, opcode: u16, bus: &mut impl Pic16c5xBus) -> StepOutcome {
        let bit = ((opcode >> 5) & 0x07).to_le_bytes()[0];
        let mask = 1u8 << bit;
        let target = self.resolve_reg((opcode & 0x1F).to_le_bytes()[0]);
        let val = self.read_reg(target, bus);

        match (opcode >> 8) & 0x03 {
            0 => {
                // BCF f, b
                let effect = self.write_reg(target, val & !mask, bus);
                StepOutcome {
                    cycles: if effect.wrote_pcl { 2 } else { 1 },
                    wrote_tmr0: effect.wrote_tmr0,
                    cleared_wdt: false,
                }
            }
            1 => {
                // BSF f, b
                let effect = self.write_reg(target, val | mask, bus);
                StepOutcome {
                    cycles: if effect.wrote_pcl { 2 } else { 1 },
                    wrote_tmr0: effect.wrote_tmr0,
                    cleared_wdt: false,
                }
            }
            2 => {
                // BTFSC f, b (skip if bit clear)
                let skip = (val & mask) == 0;
                if skip {
                    self.state.pc = self.state.pc.wrapping_add(1) & self.config.variant.pc_mask();
                }
                StepOutcome {
                    cycles: if skip { 2 } else { 1 },
                    wrote_tmr0: false,
                    cleared_wdt: false,
                }
            }
            _ => {
                // BTFSS f, b (skip if bit set)
                let skip = (val & mask) != 0;
                if skip {
                    self.state.pc = self.state.pc.wrapping_add(1) & self.config.variant.pc_mask();
                }
                StepOutcome {
                    cycles: if skip { 2 } else { 1 },
                    wrote_tmr0: false,
                    cleared_wdt: false,
                }
            }
        }
    }

    /// Execute `1xxx_xxxx_xxxx` (`0x800..=0xFFF`): `RETLW`, `CALL`, `GOTO`, literal ALU ops.
    fn exec_literal_or_branch(&mut self, opcode: u16) -> StepOutcome {
        let lit = opcode.to_le_bytes()[0];
        let pc_mask = self.config.variant.pc_mask();
        let page = u16::from((self.state.status >> 5) & 0x03) << 9;

        match opcode >> 8 {
            0x08 => {
                // RETLW k: load W = k, pop 2-level stack into PC (Level 2 retained).
                self.state.w = lit;
                self.state.pc = self.state.stack[0] & pc_mask;
                self.state.stack[0] = self.state.stack[1];
                StepOutcome {
                    cycles: 2,
                    wrote_tmr0: false,
                    cleared_wdt: false,
                }
            }
            0x09 => {
                // CALL k: push PC, clear PC[8], load PC[10:9] from STATUS[6:5].
                self.state.stack[1] = self.state.stack[0];
                self.state.stack[0] = self.state.pc & pc_mask;
                self.state.pc = (page | u16::from(lit)) & pc_mask;
                StepOutcome {
                    cycles: 2,
                    wrote_tmr0: false,
                    cleared_wdt: false,
                }
            }
            0x0A | 0x0B => {
                // GOTO k (9-bit literal k[8:0] + STATUS[6:5]).
                self.state.pc = (page | (opcode & 0x01FF)) & pc_mask;
                StepOutcome {
                    cycles: 2,
                    wrote_tmr0: false,
                    cleared_wdt: false,
                }
            }
            0x0C => {
                // MOVLW k (no flags).
                self.state.w = lit;
                StepOutcome {
                    cycles: 1,
                    wrote_tmr0: false,
                    cleared_wdt: false,
                }
            }
            0x0D => {
                // IORLW k (sets Z).
                self.state.w |= lit;
                self.set_z(self.state.w == 0);
                StepOutcome {
                    cycles: 1,
                    wrote_tmr0: false,
                    cleared_wdt: false,
                }
            }
            0x0E => {
                // ANDLW k (sets Z).
                self.state.w &= lit;
                self.set_z(self.state.w == 0);
                StepOutcome {
                    cycles: 1,
                    wrote_tmr0: false,
                    cleared_wdt: false,
                }
            }
            _ => {
                // 0x0F: XORLW k (sets Z).
                self.state.w ^= lit;
                self.set_z(self.state.w == 0);
                StepOutcome {
                    cycles: 1,
                    wrote_tmr0: false,
                    cleared_wdt: false,
                }
            }
        }
    }

    fn resolve_reg(&self, raw_f: u8) -> RegTarget {
        let f = raw_f & 0x1F;
        let reg = if f == 0 {
            let indirect = self.state.fsr & 0x1F;
            if indirect == 0 {
                return RegTarget::NullIndf;
            }
            indirect
        } else {
            f
        };
        match reg {
            0x01 => RegTarget::Tmr0,
            0x02 => RegTarget::Pcl,
            0x03 => RegTarget::Status,
            0x04 => RegTarget::Fsr,
            0x05 => RegTarget::PortA,
            0x06 => RegTarget::PortB,
            0x07 => RegTarget::Reg07,
            0x08..=0x0F => RegTarget::Ram(usize::from(reg - 0x08)),
            _ => {
                let bank = if self.config.variant.has_banks() {
                    usize::from((self.state.fsr >> 5) & 0x03)
                } else {
                    0
                };
                RegTarget::Ram(8 + bank * 16 + usize::from(reg - 0x10))
            }
        }
    }

    fn read_reg(&self, target: RegTarget, bus: &mut impl Pic16c5xBus) -> u8 {
        match target {
            RegTarget::NullIndf => 0,
            RegTarget::Tmr0 => self.state.tmr0,
            RegTarget::Pcl => self.state.pc.to_le_bytes()[0],
            RegTarget::Status => self.state.status,
            RegTarget::Fsr => self.state.fsr | self.config.variant.fsr_ones_mask(),
            RegTarget::PortA => self.read_port_pins(Port::A, bus),
            RegTarget::PortB => self.read_port_pins(Port::B, bus),
            RegTarget::Reg07 => {
                if self.config.variant.has_port_c() {
                    self.read_port_pins(Port::C, bus)
                } else {
                    self.state.gp07
                }
            }
            RegTarget::Ram(index) => self.state.ram[index],
        }
    }

    fn write_reg(
        &mut self,
        target: RegTarget,
        value: u8,
        bus: &mut impl Pic16c5xBus,
    ) -> WriteEffect {
        match target {
            RegTarget::NullIndf => WriteEffect::NONE,
            RegTarget::Tmr0 => {
                self.state.tmr0 = value;
                self.state.tmr0_inhibit = 2;
                if (self.state.option & OPTION_PSA) == 0 {
                    self.state.prescaler = 0;
                }
                WriteEffect {
                    wrote_pcl: false,
                    wrote_tmr0: true,
                }
            }
            RegTarget::Pcl => {
                let page = u16::from((self.state.status >> 5) & 0x03) << 9;
                self.state.pc = (page | u16::from(value)) & self.config.variant.pc_mask();
                WriteEffect {
                    wrote_pcl: true,
                    wrote_tmr0: false,
                }
            }
            RegTarget::Status => {
                self.state.status =
                    (self.state.status & !STATUS_WRITABLE_MASK) | (value & STATUS_WRITABLE_MASK);
                WriteEffect::NONE
            }
            RegTarget::Fsr => {
                self.state.fsr = value | self.config.variant.fsr_ones_mask();
                WriteEffect::NONE
            }
            RegTarget::PortA => {
                let masked = value & 0x0F;
                self.state.port_latch[0] = masked;
                bus.write_port(Port::A, masked, self.state.tris[0]);
                WriteEffect::NONE
            }
            RegTarget::PortB => {
                self.state.port_latch[1] = value;
                bus.write_port(Port::B, value, self.state.tris[1]);
                WriteEffect::NONE
            }
            RegTarget::Reg07 => {
                if self.config.variant.has_port_c() {
                    self.state.port_latch[2] = value;
                    bus.write_port(Port::C, value, self.state.tris[2]);
                } else {
                    self.state.gp07 = value;
                }
                WriteEffect::NONE
            }
            RegTarget::Ram(index) => {
                self.state.ram[index] = value;
                WriteEffect::NONE
            }
        }
    }

    fn read_port_pins(&self, port: Port, bus: &mut impl Pic16c5xBus) -> u8 {
        let index = port.index();
        let mask = port.pin_mask();
        let tris = self.state.tris[index];
        let latch = self.state.port_latch[index];
        let external = bus.read_port(port) & mask;
        ((external & tris) | (latch & !tris)) & mask
    }

    fn set_z(&mut self, zero: bool) {
        self.set_flag(STATUS_Z, zero);
    }

    fn set_flag(&mut self, mask: u8, on: bool) {
        if on {
            self.state.status |= mask;
        } else {
            self.state.status &= !mask;
        }
    }
}

impl Stateful for Pic16c5x {
    type Scalars = State;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"P16C";
    const VERSION: u16 = 1;

    fn config(&self) -> &Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut State) {
        *out = self.state;
    }

    fn load_scalars(&mut self, src: &State) {
        self.state = *src;
    }

    fn validate(scalars: &State, config: &Config) -> Result<(), StateError> {
        if scalars.variant != config.variant {
            return Err(StateError::Identity);
        }
        let variant = config.variant;
        let pc_mask = variant.pc_mask();
        let valid_pc =
            scalars.pc <= pc_mask && scalars.stack[0] <= pc_mask && scalars.stack[1] <= pc_mask;
        let valid_fsr = (scalars.fsr & variant.fsr_ones_mask()) == variant.fsr_ones_mask();
        let valid_option = scalars.option <= OPTION_MASK;
        let valid_inhibit = scalars.tmr0_inhibit <= 2;
        let valid_wdt = if config.wdt_enabled {
            scalars.wdt_counter < config.effective_wdt_period()
        } else {
            scalars.wdt_counter == 0
        };
        let valid_ports = scalars.tris[0] <= 0x0F
            && scalars.port_latch[0] <= 0x0F
            && (variant.has_port_c() || (scalars.tris[2] == 0xFF && scalars.port_latch[2] == 0));
        let valid_gp07 = !variant.has_port_c() || scalars.gp07 == 0;
        let valid_ram = variant.has_banks() || scalars.ram[24..].iter().all(|&byte| byte == 0);
        let valid_sleep = !(scalars.mclr_held && scalars.sleeping);
        if valid_pc
            && valid_fsr
            && valid_option
            && valid_inhibit
            && valid_wdt
            && valid_ports
            && valid_gp07
            && valid_ram
            && valid_sleep
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _visit: F) {}

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _visit: F) {}
}
