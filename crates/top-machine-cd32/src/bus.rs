// SPDX-License-Identifier: MPL-2.0
//! The bus of the processor, and the registers of Paula on the bus of the
//! custom chips.

use top_aga::regs::{Access, Reg};
use top_akiko::{I2C_CLOCK, I2C_DATA};
use top_akiko::{IDENTIFICATION, OFFSET_CHUNKY_TO_PLANAR, OFFSET_IDENTIFICATION};
use top_cd32::map::{Region, UNANSWERED, cia_register, custom_register, decode};
use top_cd32::ram;
use top_cia8520::Register;
use top_cia8520::access::{RELEASE_DELAY, access};
use top_m68020::bus::{FC_CPU, Port, Transfer};
use top_paula::pot::{DISCHARGE_LINES_NTSC, DISCHARGE_LINES_PAL};

use crate::Standard;
use crate::machine::{AdapterAccess, CIA_A, CIA_B, Machine};
use crate::slot::write_ram;

/// Crystal periods in a step and in a clock of the processor.
const STEP: u8 = 8;
const CPU_CLOCK: u8 = 2;
/// Steps from the register access of an adapter to the end of the transfer.
const RELEASE_STEPS: u8 = RELEASE_DELAY / STEP;

/// `DMACON`: the master enable, and the channels of Paula.
const DMAEN: u16 = top_aga::slot::DMAEN;
const PAULA_CHANNELS: u16 = 0x001F;

/// The bits of the identification port (crate note 5).
const BOARD_IDENTIFICATION: u8 = 0xF1;
const IDENTIFICATION_PORT: u32 = 0x1000;

/// Offset of the long word with the two I²C registers: levels in its first
/// byte, directions in its third.
const OFFSET_I2C: u8 = 0x30;

/// What ends a transfer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Way {
    /// A slot of Alice.
    Slot,
    /// The E clock.
    Adapter,
    /// Its own shortest time.
    Direct,
}

/// What ends the transfer.
pub(crate) fn way(transfer: Transfer, overlay: bool) -> Way {
    if transfer.function_code == FC_CPU {
        return Way::Direct;
    }
    match decode(transfer.driven_address(), overlay) {
        Region::ChipRam | Region::Custom | Region::Identification => Way::Slot,
        Region::CiaA | Region::CiaB => Way::Adapter,
        _ => Way::Direct,
    }
}

/// The word that the processor drives on a port of 16 bits. A single byte is on
/// both halves (crate notes 2 and 3).
fn written_word(transfer: Transfer) -> u16 {
    let [first, second, ..] = transfer.cycle_write_bytes(Port::Word);
    let second = if transfer.cycle_bytes(Port::Word) == 1 {
        first
    } else {
        second
    };
    u16::from_be_bytes([first, second])
}

/// A word on the upper half of the data bus, where a port of 16 bits is.
fn upper(word: u16) -> u32 {
    u32::from(word) << 16
}

impl Machine {
    /// Follows the open transfer after `clock` processor clocks of the step: a
    /// new one asks for its slot or waits for the E clock, and one that needs
    /// neither ends as soon as it waits.
    pub(crate) fn follow(&mut self, clock: u8) {
        while let Some(transfer) = self.cpu.bus.transfer {
            if self.alice.access.open || self.board.adapter.left > 0 {
                return;
            }
            match way(transfer, self.board.overlay) {
                Way::Slot => {
                    self.alice.access.open(clock);
                    return;
                }
                Way::Adapter => {
                    let phase = STEP * self.board.e_phase + CPU_CLOCK * clock;
                    let register = access(phase).register + CPU_CLOCK * clock;
                    self.board.adapter.left = register / STEP + RELEASE_STEPS;
                    return;
                }
                Way::Direct => {
                    if !transfer.waiting {
                        return;
                    }
                    // CPU space never selects the ROM at $FFFFFx or RAM at
                    // a breakpoint number. Only the sequencer can identify
                    // a real acknowledge, since MOVES can also drive FC=7.
                    if transfer.function_code == FC_CPU {
                        if !self.cpu.autovector_interrupt() && !self.cpu.reject_breakpoint() {
                            self.cpu.complete_waiting_transfer(UNANSWERED, Port::Long);
                        }
                        continue;
                    }
                    let (data, port) = self.direct_access(transfer);
                    self.cpu.complete_waiting_transfer(data, port);
                }
            }
        }
    }

    /// The access to Chip RAM or to a custom register, in the granted slot.
    /// Returns the data for a read and the port.
    pub(crate) fn slot_access(&mut self) -> (u32, Port) {
        let Some(transfer) = self.cpu.bus.transfer else {
            return (UNANSWERED, Port::Long);
        };
        let address = transfer.driven_address();
        match decode(address, self.board.overlay) {
            Region::Custom => {
                let reg = custom_register(address);
                if transfer.write {
                    self.write_register(reg, written_word(transfer));
                    (UNANSWERED, Port::Word)
                } else {
                    (upper(self.read_register(reg)), Port::Word)
                }
            }
            Region::Identification => (
                self.identification(address, transfer.write) << 24,
                Port::Word,
            ),
            _ => {
                let port = Port::Long;
                if transfer.write {
                    let bytes = transfer.cycle_write_bytes(port);
                    let count = usize::from(transfer.cycle_bytes(port));
                    write_ram(&mut self.ram, address, &bytes[..count]);
                }
                (ram::read_long(self.ram.bytes(), address), port)
            }
        }
    }

    /// The identification port (crate note 5): the byte at an even address.
    fn identification(&mut self, address: u32, write: bool) -> u32 {
        let count = &mut self.board.identification;
        if address & 0xFFFF != IDENTIFICATION_PORT {
            return UNANSWERED;
        }
        if write {
            *count = 0;
            return UNANSWERED;
        }
        let bit = (u32::from(BOARD_IDENTIFICATION) << *count) & 0x80;
        *count = (*count + 1).min(8);
        bit
    }

    /// The start of a step for a transfer to an adapter: its register access
    /// or its end can be due.
    pub(crate) fn adapter_step(&mut self) {
        let left = &mut self.board.adapter.left;
        if *left == 0 {
            return;
        }
        *left -= 1;
        match *left {
            RELEASE_STEPS => self.adapter_access(),
            0 => {
                let AdapterAccess { data, .. } = core::mem::take(&mut self.board.adapter);
                self.cpu.complete_waiting_transfer(upper(data), Port::Word);
            }
            _ => {}
        }
    }

    /// The access to a register of an adapter (crate note 2).
    fn adapter_access(&mut self) {
        let Some(transfer) = self.cpu.bus.transfer else {
            return;
        };
        let address = transfer.driven_address();
        let register = Register::from_select(cia_register(address));
        let unit = match decode(address, self.board.overlay) {
            Region::CiaA => CIA_A,
            _ => CIA_B,
        };
        if transfer.write {
            let [even, odd] = written_word(transfer).to_be_bytes();
            let value = if unit == CIA_A { odd } else { even };
            self.cias[unit].write(register, value);
            if unit == CIA_A {
                self.board.overlay = false;
                self.connect();
            }
            return;
        }
        // CIA-A answers when the cycle has an odd byte, CIA-B an even one.
        let single = transfer.cycle_bytes(Port::Word) == 1;
        if single && (address & 1 == 0) != (unit == CIA_B) {
            return;
        }
        let external = if unit == CIA_A {
            [0x3F | self.board.fire, 0xFF]
        } else {
            [0xFF; 2]
        };
        let value = u16::from(self.cias[unit].read(register, external));
        self.board.adapter.data = if unit == CIA_A { value } else { value << 8 };
    }

    /// The access to a unit that needs neither a slot nor the E clock.
    fn direct_access(&mut self, transfer: Transfer) -> (u32, Port) {
        let address = transfer.driven_address();
        let rom = match decode(address, self.board.overlay) {
            Region::Overlay | Region::Kickstart => &self.kickstart,
            Region::ExtendedRom => &self.extended,
            Region::Akiko => return (self.akiko_access(transfer), Port::Long),
            _ => return (UNANSWERED, Port::Long),
        };
        // The images have a power of two as their length.
        let at = address as usize & (rom.len() - 2);
        (
            upper(u16::from_be_bytes([rom[at], rom[at + 1]])),
            Port::Word,
        )
    }

    fn akiko_access(&mut self, transfer: Transfer) -> u32 {
        let address = transfer.driven_address();
        let [.., low] = address.to_be_bytes();
        let whole = transfer.cycle_bytes(Port::Long) == 4;
        let akiko = &mut self.akiko;
        match (low & 0x3C, transfer.write) {
            (OFFSET_IDENTIFICATION, false) => IDENTIFICATION,
            (OFFSET_CHUNKY_TO_PLANAR, false) if whole => akiko.converter.read(),
            (OFFSET_CHUNKY_TO_PLANAR, true) if whole => {
                let bytes = transfer.cycle_write_bytes(Port::Long);
                akiko.converter.write(u32::from_be_bytes(bytes));
                UNANSWERED
            }
            (OFFSET_I2C, false) => {
                let lines = akiko.lines;
                let mut levels = 0;
                if lines.clock_level() {
                    levels |= I2C_CLOCK;
                }
                if lines.data_level(self.save_chip.chip.pulls_low()) {
                    levels |= I2C_DATA;
                }
                u32::from_be_bytes([levels, 0, lines.direction, 0])
            }
            (OFFSET_I2C, true) => {
                let bytes = transfer.cycle_write_bytes(Port::Long);
                let count = usize::from(transfer.cycle_bytes(Port::Long));
                for (lane, &byte) in ((low & 3)..).zip(&bytes[..count]) {
                    match lane {
                        0 => akiko.lines.output = byte & (I2C_CLOCK | I2C_DATA),
                        2 => akiko.lines.direction = byte & (I2C_CLOCK | I2C_DATA),
                        _ => {}
                    }
                }
                self.save_lines();
                UNANSWERED
            }
            _ => UNANSWERED,
        }
    }

    /// A read of a custom register by the processor (crate note 4).
    pub(crate) fn read_register(&mut self, reg: Reg) -> u16 {
        if reg.info().access == Access::Strobe {
            self.write_register(reg, 0);
        }
        let paula = &mut self.paula;
        self.alice
            .read(reg)
            .or_else(|| self.lisa.read(reg))
            .or_else(|| {
                Some(match reg {
                    Reg::ADKCONR => paula.adkcon,
                    Reg::POT0DAT => paula.pot.counts(0),
                    Reg::POT1DAT => paula.pot.counts(1),
                    Reg::POTGOR => paula.pot.read(),
                    Reg::SERDATR => paula.serdatr(),
                    Reg::DSKBYTR => paula.read_dskbytr(),
                    Reg::INTENAR => paula.intena,
                    Reg::INTREQR => paula.intreq,
                    _ => return None,
                })
            })
            .unwrap_or(0)
    }

    /// The part of Paula in a register write. Alice has it before Paula.
    pub(crate) fn write_paula(&mut self, reg: Reg, value: u16) {
        let paula = &mut self.paula;
        match reg {
            Reg::DSKLEN => paula.write_dsklen(value),
            Reg::SERDAT => paula.write_serdat(value),
            Reg::SERPER => paula.serial.period = value,
            Reg::POTGO => {
                let lines = match self.params.standard() {
                    Standard::Pal => DISCHARGE_LINES_PAL,
                    Standard::Ntsc => DISCHARGE_LINES_NTSC,
                };
                paula.pot.write(value, lines);
                self.connect();
            }
            Reg::DSKSYNC => paula.write_dsksync(value),
            Reg::DMACON => {
                let dmacon = self.alice.dmacon;
                let enabled = dmacon & DMAEN != 0;
                paula.set_dma(if enabled { dmacon & PAULA_CHANNELS } else { 0 });
            }
            Reg::INTENA => paula.write_intena(value),
            Reg::INTREQ => paula.write_intreq(value),
            Reg::ADKCON => paula.write_adkcon(value),
            _ => {
                let offset = reg.offset();
                if !(0x0A0..0x0E0).contains(&offset) {
                    return;
                }
                let index = usize::from((offset >> 4) - 0xA);
                match offset & 0xE {
                    0x4 => paula.audio[index].length = value,
                    0x6 => paula.audio[index].period = value,
                    0x8 => paula.audio[index].write_volume(value),
                    0xA => paula.write_audio_data(index, value),
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "bus_tests.rs"]
mod tests;
