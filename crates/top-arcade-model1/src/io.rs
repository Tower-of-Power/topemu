// SPDX-License-Identifier: MPL-2.0
//! # First-generation I/O PCB
//!
//! ## Overview and register map
//! Z80 ROM 0000..3fff, SRAM 4000..5fff, 315-5338A at 8000..800f,
//! ADC at c000..c003. The V60 sees only the low lane of c00000..c00fff.
//!
//! ## Behaviour and quirks (single-source)
//! 1. Stage A then strobe command 9. Use the documented direct mailbox
//!    connection. Command 87 latches the byte for the next C read.
//! 2. A0 selects the second ADC bank and DIP pins here. Sample on read.
//!    A5..7 drive DI, CS and SK. G7 senses DO. The caller supplies write
//!    durations on the board grid. F is the local output latch.
//! 3. The optional comm interface has local shared memory, reset release
//!    and a flag with the peer disconnected. No motor or network responses.
//!
//! ## Known unknowns
//! U-5762 covers mux polarity, acknowledgement, ADC latency and EEPROM
//! type. U-5763/5764 cover link firmware timing and drive board traffic.
//!
//! ## References
//! - docs/research/model1/README.md:184-236
//! - MAME 163c0f30944484b8689670514e2d4e06ffbf1f40,
//!   src/mame/sega/model1io.cpp:133-154,195-290, 315_5338a.cpp:64-178,
//!   model1.cpp:407-453,610-620 and m1comm.cpp:63-125,185-277.
//! - crates/top-eeprom-93c46/src/lib.rs:3-45.

use crate::{Regions, ram};
use top_bus::{CycleKind, CycleReq};
use top_eeprom_93c46::{Eeprom93c46, Organization, Timing};
use top_state::{MemBlock, MemId, Pod, pod_struct};

/// Pressed bits are high in P, Q, R order. Analog values are the raw
/// eight-bit channel levels at the instant of the input event.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Inputs {
    #[id(1)]
    pub pressed: [u8; 3],
    #[id(2)]
    pub analog: [u8; 8],
}

#[derive(Clone, Copy)]
pub struct Pins {
    pub(crate) inputs: Inputs,
    ports: [u8; 7],
    direction: u8,
    address: [u8; 2],
    received: Option<u8>,
}

pod_struct!(Pins {
    1 => inputs: Inputs,
    2 => ports: [u8; 7],
    3 => direction: u8,
    4 => address: [u8; 2],
    5 => received: Option<u8>,
});

impl Pins {
    const RESET: Self = Self {
        inputs: Inputs {
            pressed: [0; 3],
            analog: [0; 8],
        },
        ports: [0; 7],
        direction: 0,
        address: [0; 2],
        received: None,
    };
}

pub(crate) struct Io {
    pub pins: Pins,
    pub comm: [u8; 2],
    pub ram: MemBlock,
    pub mailbox: MemBlock,
    pub eeprom: Eeprom93c46,
    pub link: Option<MemBlock>,
}

impl Io {
    pub fn new(rom: &Regions, timing: Timing) -> Self {
        Self {
            pins: Pins::RESET,
            comm: [0; 2],
            ram: ram(4, 1, 0x2000),
            mailbox: ram(4, 2, 0x800),
            eeprom: Eeprom93c46::new(
                MemId {
                    path: [1, 4, 0, 0],
                    key: 3,
                },
                Organization::X16,
                timing,
                rom.eeprom_seed.as_ref().unwrap_or(&[0xff; 128]),
            ),
            link: rom.comm.as_ref().map(|_| ram(5, 1, 0x1000)),
        }
    }

    pub fn outputs(&self) -> u8 {
        self.pins.ports[5]
    }

    pub fn reset(&mut self, tick: u64) {
        self.comm = [0; 2];
        self.pins = Pins {
            inputs: self.pins.inputs,
            ..Pins::RESET
        };
        self.eeprom.drive(tick, false, false, false);
    }

    fn command(&mut self, code: u8) {
        let p = &mut self.pins;
        let byte = p.ports[0];
        let index = usize::from(u16::from_le_bytes(p.address) & 0x7ff);
        match code {
            0 | 1 => p.address[usize::from(code)] = byte,
            7 => assert!(self.mailbox.set(index, byte)),
            0x70..=0x77 => assert!(self.mailbox.set(usize::from(code & 7), byte)),
            0x87 => p.received = Some(self.mailbox.bytes()[index]),
            _ => {}
        }
    }

    fn write(&mut self, tick: u64, addr: usize, v: u8) {
        match addr {
            0x4000..=0x5fff => assert!(self.ram.set(addr & 0x1fff, v)),
            0x8000..=0x8006 => {
                self.pins.ports[addr & 7] = v;
                if addr == 0x8000 {
                    self.eeprom
                        .drive(tick, v & 0x40 != 0, v & 0x80 != 0, v & 0x20 != 0);
                }
            }
            0x8008 => self.pins.direction = v,
            0x8009 => self.command(v),
            _ => {}
        }
    }

    fn read(&mut self, rom: &Regions, dips: [u8; 3], addr: usize) -> u8 {
        let p = &mut self.pins;
        let mux = p.ports[0] & 1 != 0;
        if addr == 0x8002 {
            if let Some(byte) = p.received.take() {
                return byte;
            }
        }
        match addr {
            0..=0x3fff => rom.io[addr],
            0x4000..=0x5fff => self.ram.bytes()[addr & 0x1fff],
            0x8000..=0x8006 if p.direction & (1 << (addr & 7)) == 0 => p.ports[addr & 7],
            0x8001..=0x8003 => {
                let i = addr - 0x8001;
                if mux { dips[i] } else { !p.inputs.pressed[i] }
            }
            0x8006 => 0x7f | (u8::from(self.eeprom.data_out()) << 7),
            0x8008 => p.direction,
            0x800d => 8,
            0xc000..=0xc003 => p.inputs.analog[(addr & 3) + usize::from(mux) * 4],
            _ => 0xff,
        }
    }

    pub fn access(&mut self, rom: &Regions, dips: [u8; 3], tick: u64, req: &CycleReq) -> u32 {
        let addr = req.addr as usize & 0xffff;
        match req.kind {
            CycleKind::IoRead | CycleKind::Iack => 0xff,
            CycleKind::IoWrite => req.data,
            CycleKind::Write => {
                self.write(tick, addr, req.data.to_le_bytes()[0]);
                req.data
            }
            _ => u32::from(self.read(rom, dips, addr)),
        }
    }
}
