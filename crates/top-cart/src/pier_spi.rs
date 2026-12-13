// SPDX-License-Identifier: MPL-2.0
//! The P6 single-source Pier Solar compatibility device.
//! Pier Solar SPI/register behaviour is specified in the `crate::mapper` module header (§Pier Solar).
//! Pier Solar SPI/register behaviour is specified in the `crate::mapper` module header (§Pier Solar).
//! Pier Solar SPI/register behaviour is specified in the `crate::mapper` module header (§Pier Solar).

use top_state::{MemBlock, pod_enum, pod_struct};

pub(crate) const CAPACITY: usize = 0x1_0000;
const WRITE_ENABLE: u8 = 2;
const PROTECTION: u8 = 0x0c;
const PAGE_MASK: u16 = 127;

#[derive(Clone, Copy)]
#[repr(u8)]
enum Phase {
    Command,
    WriteStatus,
    WriteAddrHigh,
    WriteAddrLow,
    WriteData,
    ReadAddrHigh,
    ReadAddrLow,
    ReadData,
    ReadStatus,
    Ignore,
}

pod_enum!(Phase: u8 {
    Command = 0, WriteStatus = 1, WriteAddrHigh = 2, WriteAddrLow = 3,
    WriteData = 4, ReadAddrHigh = 5, ReadAddrLow = 6, ReadData = 7, ReadStatus = 8,
    Ignore = 9,
});

#[derive(Clone, Copy)]
pub(crate) struct Spi {
    phase: Phase,
    status: u8,
    pins: u8,
    input: u8,
    bits: u8,
    address: u16,
    pub(crate) output: bool,
}

pod_struct!(Spi { 1 => phase: Phase, 2 => status: u8, 3 => pins: u8, 4 => input: u8,
    5 => bits: u8 => 0..8, 6 => address: u16, 7 => output: bool });

impl Spi {
    pub(crate) const fn cold() -> Self {
        Self {
            phase: Phase::Command,
            status: 0,
            pins: 0x0c,
            input: 0,
            bits: 0,
            address: 0,
            output: true,
        }
    }

    pub(crate) fn valid(self) -> bool {
        self.bits < 8 && self.pins <= 15 && self.status & !(WRITE_ENABLE | PROTECTION) == 0
    }

    pub(crate) fn drive(&mut self, pins: u8, mem: &mut MemBlock) {
        let rising = pins & 2 != 0 && self.pins & 2 == 0;
        self.pins = pins & 15;
        if pins & 8 != 0 {
            *self = Self {
                status: self.status,
                pins: self.pins,
                ..Self::cold()
            };
        } else if rising && pins & 4 != 0 {
            self.clock(pins & 1, mem);
        }
    }

    fn clock(&mut self, bit: u8, mem: &mut MemBlock) {
        match self.phase {
            Phase::ReadData | Phase::ReadStatus => {
                let value = if matches!(self.phase, Phase::ReadData) {
                    mem.get(usize::from(self.address)).unwrap_or(0xff)
                } else {
                    self.status
                };
                self.output = value & (0x80 >> self.bits) != 0;
                self.bits = (self.bits + 1) & 7;
                if self.bits == 0 && matches!(self.phase, Phase::ReadData) {
                    self.address = self.address.wrapping_add(1);
                }
            }
            Phase::Ignore => {}
            _ => {
                self.input = (self.input << 1) | bit;
                self.bits += 1;
                if self.bits == 8 {
                    let byte = self.input;
                    self.input = 0;
                    self.bits = 0;
                    self.receive(byte, mem);
                }
            }
        }
    }

    fn receive(&mut self, byte: u8, mem: &mut MemBlock) {
        self.phase = match self.phase {
            Phase::Command => match byte {
                1 => Phase::WriteStatus,
                2 => Phase::WriteAddrHigh,
                3 => Phase::ReadAddrHigh,
                4 | 6 => {
                    self.status = (self.status & !WRITE_ENABLE) | (byte & WRITE_ENABLE);
                    Phase::Ignore
                }
                5 => Phase::ReadStatus,
                _ => Phase::Ignore,
            },
            Phase::WriteStatus => {
                self.status = (self.status & WRITE_ENABLE) | (byte & PROTECTION);
                Phase::Ignore
            }
            Phase::WriteAddrHigh | Phase::ReadAddrHigh => {
                self.address = u16::from(byte) << 8;
                if matches!(self.phase, Phase::ReadAddrHigh) {
                    Phase::ReadAddrLow
                } else {
                    Phase::WriteAddrLow
                }
            }
            Phase::WriteAddrLow | Phase::ReadAddrLow => {
                self.address |= u16::from(byte);
                if matches!(self.phase, Phase::ReadAddrLow) {
                    Phase::ReadData
                } else {
                    Phase::WriteData
                }
            }
            Phase::WriteData => {
                let start_of_protection = match self.status & PROTECTION {
                    0 => CAPACITY,
                    4 => 0xc000,
                    8 => 0x8000,
                    _ => 0,
                };
                let address = usize::from(self.address);
                if self.status & WRITE_ENABLE != 0 && address < start_of_protection {
                    let _ = mem.set(address, byte);
                }
                self.address =
                    (self.address & !PAGE_MASK) | (self.address.wrapping_add(1) & PAGE_MASK);
                Phase::WriteData
            }
            phase => phase,
        };
    }
}
