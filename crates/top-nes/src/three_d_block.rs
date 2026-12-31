// SPDX-License-Identifier: MPL-2.0
//! `PIC16C54` protection microcontroller of the Hwang Shinwei `3D-BLOCK`
//! cartridge (NES 2.0 mapper `355.0`).
//!
//! # Overview
//!
//! The cartridge is NROM-256 with 8 KiB CHR-RAM plus one `PIC16C54`. The
//! microcontroller watches CPU `A4`..`A14` and drives the cartridge `/IRQ`
//! line \[1]\[2]. It runs its own 512-word program, which a NES 2.0 image
//! carries as one miscellaneous ROM of 1024 little-endian bytes \[1].
//! `top-cart` holds that ROM and the memory map
//! (`crates/top-cart/src/nes/tier2/three_d_block.rs`); this unit runs the
//! program. The split keeps `top-cart` free of a CPU core.
//!
//! # Pin map
//!
//! ```text
//! PIC pin   Cartridge signal   PIC pin   Cartridge signal
//! RA0       /IRQ               RB2       CPU A10
//! RA1       CPU A6             RB3       CPU A11
//! RA2       CPU A5             RB4       CPU A9
//! RA3       CPU A4             RB5       CPU A8
//! RB0       CPU A12            RB6       CPU A13
//! RB1       CPU A7             RB7       CPU A14
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **No data lines (`single-source` \[1]).** CPU `D0`..`D7` do not reach the
//!    microcontroller. The games write to `$4xxx`, but only the address counts.
//!    `A15` and R/W do not reach it either, so `$0xxx` and `$8xxx` look alike.
//! 2. **Every bus cycle counts.** Reads, writes, internal `$4015` reads and
//!    the cycles of OAM and DMC DMA all put an address on the bus.
//! 3. **Clock (`single-source` \[1]; `U-3926`).** The page says that the PIC runs
//!    at a quarter of the M2 rate. One instruction cycle of this family is four
//!    oscillator clocks \[3], so the model takes M2 as the oscillator: one
//!    instruction cycle for each four CPU cycles.
//! 4. **Sample and drive points (\[3], figure "Clock/Instruction Cycle").** Ports
//!    are read in Q2 and written in Q4. The model latches the address in the
//!    second CPU cycle of each group of four and moves `/IRQ` in the fourth.
//! 5. **Two-cycle instructions.** A taken jump or skip acts in its first
//!    instruction cycle and spends the second one idle.
//! 6. **Open `/IRQ`.** `RA0` pulls the line low only while it is an output with
//!    a cleared latch. As an input it releases the line, which then reads high.
//! 7. **Console reset (`TopEmu policy`, `U-3926`).** The microcontroller keeps
//!    running through a console reset and starts again only at power-on.
//!
//! # Known unknowns
//!
//! `U-3926` (`docs/unknowns/U-3926-nes-3d-block-pic-clock.md`): the clock source and
//! its phase, the reset wiring and delay, the fuses and the `T0CKI` level.
//!
//! # References
//!
//! 1. `NESdev` Wiki, NES 2.0 Mapper 355,
//!    <https://www.nesdev.org/wiki/NES_2.0_Mapper_355>.
//! 2. `NESdev` Forums, PCB photographs and analysis,
//!    <https://forums.nesdev.org/viewtopic.php?f=3&t=16267#p222579>.
//! 3. Microchip, *PIC16C5X Data Sheet* (`DS30453D`), sections 3.1 and 5, as
//!    specified in `crates/top-pic16c5x/src/lib.rs`.

use top_pic16c5x::{Config, Pic16c5x, Pic16c5xBus, Port, State, Variant};
use top_state::{Pod, StateError, Stateful};

/// File chunk tag for the `PIC16C54` of mapper 355.
pub const NPIC_CHUNK: [u8; 4] = *b"NPIC";
/// Initial `NPIC` chunk layout version.
pub const NPIC_VERSION: u16 = 1;

/// Size of the program image: 512 little-endian words.
pub const PROGRAM_BYTES: usize = 1024;

const CONFIG: Config = Config::new(Variant::Pic16c54);
/// `/IRQ` on `PORTA`.
const IRQ_PIN: u8 = 1;
/// CPU cycle of each group of four in which the ports are read (Q2).
const SAMPLE_PHASE: u8 = 1;
/// CPU cycle of each group of four in which the ports are written (Q4).
const EXECUTE_PHASE: u8 = 3;

/// Complete serializable continuation of the microcontroller (`NPIC` v1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct ThreeDBlockState {
    /// CPU cycle inside the current instruction cycle (`0..=3`).
    #[id(1)]
    pub phase: u8,
    /// Instruction cycles left in a two-cycle instruction (`0..=1`).
    #[id(2)]
    pub wait: u8,
    /// CPU address latched at the last sample point.
    #[id(3)]
    pub address: u16,
    #[id(4)]
    pub mcu: State,
}

impl Default for ThreeDBlockState {
    fn default() -> Self {
        Self::cold()
    }
}

impl ThreeDBlockState {
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            phase: 0,
            wait: 0,
            address: 0,
            mcu: State::power_on(Variant::Pic16c54),
        }
    }

    /// Validate every field that the hardware bounds.
    ///
    /// # Errors
    /// Refuses out-of-range phases, malformed `PIC16C54` state and levels on
    /// pins that this board never drives.
    pub fn validate(&self) -> Result<(), StateError> {
        Pic16c5x::validate(&self.mcu, &CONFIG)?;
        if self.phase > EXECUTE_PHASE || self.wait > 1 || self.mcu.t0cki_prev || self.mcu.mclr_held
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// Cartridge side of the port pins for one latched CPU address.
struct Pins(u16);

impl Pins {
    /// Gather address lines into port bits, `RA0` or `RB0` first.
    fn gather(&self, lines: &[u8]) -> u8 {
        lines.iter().rev().fold(0, |bits, &line| {
            (bits << 1) | u8::from((self.0 >> line) & 1 != 0)
        })
    }
}

impl Pic16c5xBus for Pins {
    fn read_port(&mut self, port: Port) -> u8 {
        match port {
            // The console pulls /IRQ up; the APU interrupt never leaves the CPU.
            Port::A => (self.gather(&[6, 5, 4]) << 1) | IRQ_PIN,
            Port::B => self.gather(&[12, 7, 10, 11, 9, 8, 13, 14]),
            Port::C => port.pin_mask(),
        }
    }

    fn write_port(&mut self, _port: Port, _value: u8, _tris: u8) {}
}

/// Live microcontroller owned by `top_core::nes::NesMachine`.
pub struct ThreeDBlock {
    phase: u8,
    wait: u8,
    address: u16,
    mcu: Pic16c5x,
}

impl ThreeDBlock {
    /// Power on with a program image of 512 little-endian words.
    #[must_use]
    pub fn new(program: &[u8; PROGRAM_BYTES]) -> Self {
        let mut mcu = Pic16c5x::new(CONFIG);
        for (address, word) in (0..).zip(program.chunks_exact(2)) {
            mcu.write_rom_word(address, u16::from_le_bytes([word[0], word[1]]));
        }
        Self {
            phase: 0,
            wait: 0,
            address: 0,
            mcu,
        }
    }

    /// Advance by one CPU cycle with `address` on the bus.
    pub fn tick(&mut self, address: u16) {
        if self.phase == SAMPLE_PHASE {
            self.address = address;
        }
        if self.phase == EXECUTE_PHASE {
            if self.wait > 0 {
                self.wait -= 1;
            } else {
                let cycles = self.mcu.step(&mut Pins(self.address));
                self.wait = u8::from(cycles == 2);
            }
            self.phase = 0;
        } else {
            self.phase += 1;
        }
    }

    /// Whether `RA0` pulls the cartridge `/IRQ` line low.
    #[must_use]
    pub const fn irq_asserted(&self) -> bool {
        let state = self.mcu.state();
        (state.tris[0] | state.port_latch[0]) & IRQ_PIN == 0
    }

    #[must_use]
    pub const fn save_state(&self) -> ThreeDBlockState {
        ThreeDBlockState {
            phase: self.phase,
            wait: self.wait,
            address: self.address,
            mcu: *self.mcu.state(),
        }
    }

    pub fn load_state(&mut self, state: &ThreeDBlockState) {
        self.phase = state.phase;
        self.wait = state.wait;
        self.address = state.address;
        self.mcu.load_scalars(&state.mcu);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Assemble `words` at address 0 with a jump to them at the reset vector.
    fn program(words: &[u16]) -> [u8; PROGRAM_BYTES] {
        let mut image = [0xff; PROGRAM_BYTES];
        for (bytes, word) in image.chunks_exact_mut(2).zip(words) {
            bytes.copy_from_slice(&word.to_le_bytes());
        }
        image[PROGRAM_BYTES - 2..].copy_from_slice(&0xa00_u16.to_le_bytes());
        image
    }

    fn instruction_cycles(unit: &mut ThreeDBlock, count: usize, address: u16) {
        for _ in 0..count * 4 {
            unit.tick(address);
        }
    }

    #[test]
    fn address_lines_reach_the_documented_pins() {
        for (line, port, bit) in [
            (6, Port::A, 1),
            (5, Port::A, 2),
            (4, Port::A, 3),
            (12, Port::B, 0),
            (7, Port::B, 1),
            (10, Port::B, 2),
            (11, Port::B, 3),
            (9, Port::B, 4),
            (8, Port::B, 5),
            (13, Port::B, 6),
            (14, Port::B, 7),
        ] {
            let mut pins = Pins(1 << line);
            let (a, b) = (pins.read_port(Port::A), pins.read_port(Port::B));
            let expected = if port == Port::A {
                (IRQ_PIN | (1 << bit), 0)
            } else {
                (IRQ_PIN, 1 << bit)
            };
            assert_eq!((a, b), expected, "A{line}");
        }
        // A0..A3 and A15 are not connected.
        let mut pins = Pins(0x800f);
        assert_eq!(pins.read_port(Port::A), IRQ_PIN);
        assert_eq!(pins.read_port(Port::B), 0);
    }

    #[test]
    fn irq_moves_in_the_fourth_cycle_and_needs_an_output() {
        // BCF PORTA,0; MOVLW $0E; TRIS PORTA; BSF PORTA,0; BCF PORTA,0; SLEEP
        let mut unit = ThreeDBlock::new(&program(&[0x405, 0xc0e, 0x005, 0x505, 0x405, 0x003]));
        // GOTO at the vector takes two instruction cycles.
        instruction_cycles(&mut unit, 4, 0);
        // The latch is clear, but the pin is still an input.
        assert!(!unit.irq_asserted());
        for expected in [true, false, true] {
            for _ in 0..3 {
                unit.tick(0);
                assert_eq!(unit.irq_asserted(), !expected);
            }
            unit.tick(0);
            assert_eq!(unit.irq_asserted(), expected);
        }
        // SLEEP holds the outputs.
        instruction_cycles(&mut unit, 40, 0x7ff0);
        assert!(unit.irq_asserted());
        assert_eq!(unit.save_state().validate(), Ok(()));
    }

    #[test]
    fn ports_see_the_address_of_the_second_cycle_only() {
        // MOVLW 0; MOVF PORTB,W; SLEEP
        let image = program(&[0xc00, 0x206, 0x003]);
        for hot in 0..4 {
            let mut unit = ThreeDBlock::new(&image);
            instruction_cycles(&mut unit, 3, 0);
            for cycle in 0..4 {
                unit.tick(if cycle == hot { 0x4000 } else { 0 });
            }
            let expected = if hot == usize::from(SAMPLE_PHASE) {
                0x80
            } else {
                0
            };
            assert_eq!(unit.save_state().mcu.w, expected);
        }
    }

    #[test]
    fn state_restores_inside_an_instruction_and_refuses_bad_values() {
        // MOVLW $0E; TRIS PORTA; 2: BTFSS PORTB,7; GOTO 6; BCF PORTA,0; GOTO 2;
        // 6: BSF PORTA,0; GOTO 2
        let image = program(&[0xc0e, 0x005, 0x7e6, 0xa06, 0x405, 0xa02, 0x505, 0xa02]);
        let address = |cycle: u16| if cycle % 97 < 40 { 0x4000 } else { 0x0120 };
        let mut unit = ThreeDBlock::new(&image);
        let mut edges = 0;
        for cycle in 0..400 {
            let mut restored = ThreeDBlock::new(&image);
            let state = unit.save_state();
            assert_eq!(state.validate(), Ok(()));
            restored.load_state(&state);
            for next in cycle..cycle + 9 {
                restored.tick(address(next));
            }
            let mut straight = ThreeDBlock::new(&image);
            for past in 0..cycle + 9 {
                straight.tick(address(past));
            }
            assert_eq!(restored.save_state(), straight.save_state());
            let before = unit.irq_asserted();
            unit.tick(address(cycle));
            edges += usize::from(before != unit.irq_asserted());
        }
        assert!(edges >= 6);

        let good = unit.save_state();
        let changes: [fn(&mut ThreeDBlockState); 6] = [
            |state| state.phase = 4,
            |state| state.wait = 2,
            |state| state.mcu.pc = 0x200,
            |state| state.mcu.variant = Variant::Pic16c56,
            |state| state.mcu.t0cki_prev = true,
            |state| state.mcu.mclr_held = true,
        ];
        for change in changes {
            let mut bad = good;
            change(&mut bad);
            assert!(bad.validate().is_err());
        }
    }
}
