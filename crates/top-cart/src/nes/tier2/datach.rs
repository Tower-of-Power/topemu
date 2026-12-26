// SPDX-License-Identifier: MPL-2.0
//! Bandai Datach Joint ROM System (LZ93D50, mapper 157.0).
//!
//! # Used in
//!
//! Seven licensed Famicom subcartridges. All plug into the same reader.
//! Only one also carries its own EEPROM \[1] (single-source).
//!
//! # Overview
//!
//! The adapter supplies a barcode sensor, 8 KiB of linear CHR-RAM and a
//! 256-byte X24C02. A cartridge supplies PRG-ROM and optionally a 128-byte
//! X24C01. The CPU sees a selected 16 KiB bank at $8000 and the final one
//! at $C000. M2 clocks the IRQ counter. There is no parallel work RAM
//! or ROM contention on register writes \[1]\[2] (single-source).
//!
//! # Register map
//!
//! Writes select on A15 and A3..0. Reads select on A15..13 \[1]\[2].
//!
//! ```text
//! $6000-$7FFF R  ...SB...   S = shared SDA, B = scanner output, dots float
//! $8000-$8003 W  ....C...   four sources for the cartridge clock
//! $8008       W  ....PPPP   lower PRG bank
//! $8009       W  ......NN   vertical, horizontal, single low, single high
//! $800A       W  .......E   acknowledge, copy latch to counter, enable
//! $800B/C     W  LLLLLLLL   IRQ reload value, low then high byte
//! $800D       W  RDC.....   release SDA, SDA output, adapter clock
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. The NES 2.0 PRG-NVRAM size describes the subcartridge alone. The
//!    adapter has a separate save key independent of the inserted program.
//!    Legacy headers lack a size in bytes. Use the battery flag for the
//!    optional chip unless a higher-priority board record specifies it
//!    (loader policy, U-3903). Both arrays start erased \[1]\[3].
//! 2. The two clocks are independent. Either chip or the host can pull
//!    SDA low. The main chip has address straps 000. The other accepts a
//!    seven-bit address and a direction bit immediately after START. Both
//!    shift MSB first. PPU A11:A10 select which register drives CHR A13
//!    (external SCL), even on nametable accesses because the ASIC sees
//!    A13:A12 grounded. A change of PPU address can thus clock a bit.
//!    None of these pins banks the RAM \[1]\[2] (single-source).
//! 3. As on 16.5 the counter requests IRQ on the M2 edge sampling zero,
//!    then wraps. M2-only reset clears the IRQ logic and preserves banking,
//!    serial transactions and sensor input \[2]\[3] (policy, U-1148, U-3903).
//! 4. The sensor supplies levels, without a digit decoder \[1] (single-source).
//!    The host supplies D3 samples and their width in M2 cycles. Repeating
//!    samples represent wider bars or spaces. A scan starts at the input
//!    cut and returns to low when exhausted (host convention, U-3903).
//! 5. NESC v13 holds the board registers, IRQ and cartridge serial pins.
//!    Only this board adds NDAT v1 for the adapter serial device and
//!    in-flight scan. Cartridge memory keys 1, 2 and 3 hold the optional
//!    EEPROM, CHR-RAM and adapter EEPROM respectively (state policy).
//!
//! # Known unknowns
//!
//! - U-3903 tracks sensor polarity, startup pins, reset and legacy headers.
//! - U-1148 tracks LZ93D50 direction control and IRQ edge timing.
//!
//! # References
//!
//! 1. NESdev, [iNES Mapper 157](https://www.nesdev.org/w/index.php?title=INES_Mapper_157&oldid=21310),
//!    Banks and Registers, including External EEPROM Clock.
//! 2. NESdev, [iNES Mapper 016](https://www.nesdev.org/w/index.php?title=INES_Mapper_016&oldid=24671),
//!    LZ93D50 register descriptions.
//! 3. Bandai family conventions, `crates/top-cart/src/nes/tier2.rs:263-355`,
//!    Xicor serial protocol, `crates/top-cart/src/eeprom.rs:145-171,224-464`.

#[cfg(any(feature = "board-exceptions", feature = "identify"))]
use alloc::boxed::Box;
use top_state::{MemBlock, Pod};

use super::{Registers, Tier2Board, Tier2State};
use crate::eeprom::{Eeprom, Part, Serial, Wiring};

/// Adapter-only continuation. Bit zero of the shift register drives D3.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct DatachState {
    #[id(1)]
    serial: Serial,
    #[id(2)]
    levels: [u8; 16],
    #[id(3)]
    width: u16,
    #[id(4)]
    ticks: u16,
    #[id(5)]
    modules: u8,
}

impl Default for DatachState {
    fn default() -> Self {
        Self {
            serial: Serial::cold(),
            levels: [0; 16],
            width: 0,
            ticks: 0,
            modules: 0,
        }
    }
}

impl DatachState {
    fn valid(&self) -> bool {
        let unused = u128::from_le_bytes(self.levels)
            .checked_shr(u32::from(self.modules))
            .unwrap_or(0);
        self.serial.valid(Part::X24c02)
            && self.modules <= 128
            && unused == 0
            && self.ticks <= self.width
            && (self.modules == 0) == (self.ticks == 0)
            && (self.modules == 0) == (self.width == 0)
    }

    fn tick(&mut self) {
        if self.ticks == 0 {
            return;
        }
        self.ticks -= 1;
        if self.ticks == 0 {
            self.levels = (u128::from_le_bytes(self.levels) >> 1).to_le_bytes();
            self.modules -= 1;
            if self.modules == 0 {
                self.width = 0;
            }
            self.ticks = self.width;
        }
    }
}

pub(super) struct Datach {
    state: DatachState,
    chip: Eeprom,
    memory: MemBlock,
    confirmed: [u8; 256],
}

impl Datach {
    #[cfg(any(feature = "board-exceptions", feature = "identify"))]
    pub(super) fn new() -> Box<Self> {
        let mut memory = super::ram_block(3, true, 256).expect("nonzero EEPROM capacity");
        let _ = memory.fill(0, memory.len(), 0xff);
        Box::new(Self {
            state: DatachState::default(),
            chip: Eeprom::new(Part::X24c02, Wiring::Sega, 0, 1790),
            memory,
            confirmed: [0xff; 256],
        })
    }

    pub(super) fn configure_m2(&mut self, ticks_per_ms: u32) {
        self.chip = Eeprom::new(Part::X24c02, Wiring::Sega, 0, ticks_per_ms);
    }

    fn advance(&mut self, cycle: u64) {
        self.state
            .serial
            .advance(self.chip, cycle, &mut self.memory);
    }

    pub(super) fn dirty(&self) -> bool {
        self.memory.bytes() != self.confirmed
    }

    pub(super) fn confirm(&mut self) {
        self.confirmed.copy_from_slice(self.memory.bytes());
    }
}

impl Registers {
    pub(super) fn valid_datach(self) -> bool {
        self.select < 4
            && self.chr[..4].iter().all(|&pin| pin <= 1)
            && self.chr[4..] == [0; 4]
            && Self {
                select: 0,
                chr: [0; 8],
                ..self
            }
            .only_latches(15, [0; 2])
    }

    fn cartridge_clock(&self) -> bool {
        self.chr[usize::from(self.select & 3)] != 0
    }
}

impl Tier2State {
    /// Check the optional adapter against the board tag.
    #[must_use]
    pub fn valid_datach(&self, adapter: Option<&DatachState>) -> bool {
        match (self.mapper, adapter) {
            (157, Some(state)) => state.valid(),
            (157, None) | (_, Some(_)) => false,
            (_, None) => true,
        }
    }
}

impl Tier2Board {
    /// Check pins shared between NESC and NDAT against the mounted chips.
    #[must_use]
    pub fn valid_datach_pins(&self, cart: &Tier2State, adapter: Option<&DatachState>) -> bool {
        if self.datach.is_none() {
            return adapter.is_none();
        }
        let Some(unit) = adapter else {
            return false;
        };
        if self.eeprom.is_some() {
            cart.serial.sda == unit.serial.sda && cart.serial.scl == cart.regs.cartridge_clock()
        } else {
            cart.regs.select == 0 && cart.regs.chr[..4] == [1; 4]
        }
    }

    /// The main unit's nonvolatile memory, independent of the subcartridge.
    #[must_use]
    pub fn datach_memory(&self) -> Option<&MemBlock> {
        self.datach.as_ref().map(|unit| &unit.memory)
    }

    pub fn datach_memory_mut(&mut self) -> Option<&mut MemBlock> {
        self.datach.as_mut().map(|unit| &mut unit.memory)
    }

    #[must_use]
    pub fn datach_state(&self) -> Option<DatachState> {
        self.datach.as_ref().map(|unit| unit.state)
    }

    /// Install a previously validated NDAT continuation alongside NESC.
    pub fn restore_datach(&mut self, state: DatachState) {
        if let Some(unit) = &mut self.datach {
            unit.state = state;
        }
    }

    /// Submit up to 128 consecutive D3 levels, each held for `width` M2 cycles.
    /// Refuse invalid, overlapping or unattached scans without changing state.
    #[must_use]
    pub fn datach_scan(&mut self, levels: &[bool], width: u16) -> bool {
        let Some(unit) = &mut self.datach else {
            return false;
        };
        if !(1..=128).contains(&levels.len()) || width == 0 || unit.state.modules != 0 {
            return false;
        }
        let bits = levels
            .iter()
            .rev()
            .fold(0_u128, |bits, &level| (bits << 1) | u128::from(level));
        unit.state.levels = bits.to_le_bytes();
        unit.state.width = width;
        unit.state.ticks = width;
        unit.state.modules = levels.len().to_le_bytes()[0];
        true
    }

    pub(super) fn serial_output(&self) -> bool {
        self.state.serial.line()
            && self
                .datach
                .as_ref()
                .is_none_or(|unit| unit.state.serial.line())
    }

    pub(super) fn scanner_output(&self) -> u8 {
        self.datach
            .as_ref()
            .map_or(0, |unit| (unit.state.levels[0] & 1) << 3)
    }

    pub(super) fn tick_datach(&mut self, cycle: u64) {
        self.advance_eeprom(cycle);
        if let Some(unit) = &mut self.datach {
            unit.advance(cycle);
            unit.state.tick();
        }
    }

    pub(super) fn datach_control(&mut self, value: u8, cycle: u64) {
        let Some(unit) = &mut self.datach else {
            return;
        };
        unit.advance(cycle);
        let release = value & 0xc0 != 0;
        unit.state
            .serial
            .lines(unit.chip, value & 0x20 != 0, release, cycle, &unit.memory);
        self.datach_cartridge_lines(release, cycle);
    }

    pub(super) fn datach_select(&mut self, addr: u16, cycle: u64) {
        let select = ((addr >> 10) & 3).to_le_bytes()[0];
        if self.eeprom.is_some() && self.state.regs.select != select {
            self.state.regs.select = select;
            self.datach_cartridge_lines(self.state.serial.sda, cycle);
        }
    }

    pub(super) fn datach_clock(&mut self, register: u16, value: u8, cycle: u64) {
        if register < 4 && self.eeprom.is_some() {
            self.state.regs.chr[usize::from(register)] = (value >> 3) & 1;
            self.datach_cartridge_lines(self.state.serial.sda, cycle);
        }
    }

    fn datach_cartridge_lines(&mut self, release: bool, cycle: u64) {
        self.advance_eeprom(cycle);
        if let Some((chip, mem)) = self.eeprom.zip(self.prg_ram.as_ref()) {
            self.state
                .serial
                .lines(chip, self.state.regs.cartridge_clock(), release, cycle, mem);
        }
    }
}
