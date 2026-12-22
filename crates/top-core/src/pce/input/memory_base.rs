// SPDX-License-Identifier: MPL-2.0
//! Memory Base 128 / Save-Kun, board specification note 15.
//!
//! CLR rising edges clock SEL into an A8 detector, two echo bits, a command,
//! a 10-bit block number, a 20-bit bit count, and payload (all LSB first).
//! The device overrides D3–D0 during the command. Controller pins always
//! reach the downstream device. Framing is consensus (G1, H7 in the board
//! spec). The four read-tail and seven write-tail clocks follow G1 (U-1649).

use top_state::{MemBlock, MemClass, MemId, Pod};

pub(in crate::pce) const PATH: [u8; 4] = *b"MBAS";
pub(in crate::pce) const CHUNK: [u8; 4] = *b"PCMB";
pub(in crate::pce) const RAM: MemId = MemId { path: PATH, key: 1 };
const ADDRESS_BITS: u32 = 17;
pub(in crate::pce) const LEN: usize = 1 << ADDRESS_BITS;
const BIT_MASK: u32 = (1 << (ADDRESS_BITS + 3)) - 1;
const HEADER: u8 = 33;

#[derive(Clone, Copy, PartialEq, Eq, Pod)]
pub(in crate::pce) struct MemoryBaseState {
    #[id(1)]
    active: bool,
    #[id(2)]
    pins: u8,
    #[id(3)]
    detector: u8,
    #[id(4)]
    header: u8,
    #[id(5)]
    reading: bool,
    #[id(6)]
    address: u32,
    #[id(7)]
    remaining: u32,
    #[id(8)]
    tail: u8,
    #[id(9)]
    output: u8,
}

impl Default for MemoryBaseState {
    fn default() -> Self {
        Self {
            active: false,
            pins: 0,
            detector: 0xff,
            header: 0,
            reading: false,
            address: 0,
            remaining: 0,
            tail: 0,
            output: 0,
        }
    }
}

impl MemoryBaseState {
    pub fn valid(self, pins: u8) -> bool {
        self.pins == pins
            && self.header <= HEADER
            && self.address <= BIT_MASK
            && self.remaining <= BIT_MASK
            && self.tail < if self.reading { 4 } else { 7 }
            && matches!(self.output, 0 | 1 | 4)
            && if self.active {
                self.detector == 0xa8
                    && (self.tail == 0 || self.header == HEADER && self.remaining == 0)
                    && match self.header {
                        1 | 2 => self.output <= 4 && self.output != 1,
                        HEADER if self.reading => self.output <= 1,
                        _ => self.output == 0,
                    }
            } else {
                self == Self {
                    detector: self.detector,
                    pins,
                    ..Self::default()
                }
            }
    }
}

pub(in crate::pce) struct MemoryBase {
    pub state: MemoryBaseState,
    pub ram: MemBlock,
}

impl MemoryBase {
    pub fn new() -> Self {
        Self {
            state: MemoryBaseState::default(),
            ram: MemBlock::new(RAM, MemClass::Durable, LEN),
        }
    }

    pub fn read(&self, downstream: u8) -> u8 {
        if self.state.active {
            downstream & 0xf0 | self.state.output
        } else {
            downstream
        }
    }

    pub fn write(&mut self, pins: u8) {
        let s = &mut self.state;
        let rising = s.pins & 2 == 0 && pins & 2 != 0;
        s.pins = pins;
        if !rising {
            return;
        }
        let bit = pins & 1;
        if !s.active {
            s.detector = (s.detector >> 1) | (bit << 7);
            s.active = s.detector == 0xa8;
            return;
        }
        match s.header {
            0 | 1 => s.output = bit << 2,
            2 => {
                s.output = 0;
                s.reading = bit != 0;
            }
            3..=12 => s.address |= u32::from(bit) << (s.header + 7),
            13..=32 => s.remaining |= u32::from(bit) << (s.header - 13),
            _ => {
                if s.remaining == 0 {
                    s.tail += 1;
                    if s.tail == 2 {
                        s.output = 0;
                    }
                    if s.tail == if s.reading { 4 } else { 7 } {
                        *s = MemoryBaseState {
                            detector: s.detector,
                            pins,
                            ..MemoryBaseState::default()
                        };
                    }
                } else {
                    let byte = (s.address / 8) as usize;
                    let shift = s.address % 8;
                    let old = self.ram.bytes()[byte];
                    if s.reading {
                        s.output = old >> shift & 1;
                    } else {
                        let new = (old & !(1 << shift)) | (bit << shift);
                        assert!(self.ram.write(byte, &[new]));
                    }
                    s.address = (s.address + 1) & BIT_MASK;
                    s.remaining -= 1;
                }
                return;
            }
        }
        s.header += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        System,
        pce::{PceAccessories, PceProfile, PceSaveStore},
    };
    use alloc::vec;
    use core::num::NonZeroU64;

    fn clock(base: &mut MemoryBase, bit: u8) {
        base.write(bit);
        base.write(bit | 2);
    }

    fn send(base: &mut MemoryBase, value: u32, bits: u8) {
        for bit in 0..bits {
            clock(base, u8::from(value & (1 << bit) != 0));
        }
    }

    fn header(base: &mut MemoryBase, reading: bool, block: u32, bits: u32) {
        send(base, 0xa8, 8);
        assert_eq!(base.read(0x7f), 0x70);
        clock(base, 1);
        assert_eq!(base.read(0x7f), 0x74);
        clock(base, 0);
        assert_eq!(base.read(0x7f), 0x70);
        clock(base, u8::from(reading));
        send(base, block, 10);
        send(base, bits, 20);
    }

    #[test]
    fn framing_passthrough_partial_write_wrap_and_read_tail() {
        let mut base = MemoryBase::new();
        assert_eq!(base.read(0x7f), 0x7f);
        header(&mut base, false, 1023, 1025);
        send(&mut base, 0, 7);
        clock(&mut base, 1);
        for _ in 8..1023 {
            clock(&mut base, 0);
        }
        clock(&mut base, 1);
        clock(&mut base, 1);
        assert_eq!(base.ram.bytes()[LEN - 128], 0x80);
        assert_eq!(base.ram.bytes()[LEN - 1], 0x80);
        assert_eq!(base.ram.bytes()[0], 1);
        for _ in 0..6 {
            clock(&mut base, 0);
            assert_eq!(base.read(0x7f), 0x70);
        }
        clock(&mut base, 0);
        assert_eq!(base.read(0x7f), 0x7f);
        header(&mut base, true, 0, 1);
        clock(&mut base, 0);
        assert_eq!(base.read(0x7f), 0x71);
        base.write(3); // SEL changes while CLR is held high.
        assert_eq!(base.read(0x7f), 0x71);
        clock(&mut base, 1);
        assert_eq!(base.read(0x7f), 0x71);
        clock(&mut base, 1);
        assert_eq!(base.read(0x7f), 0x70);
        clock(&mut base, 0);
        assert_eq!(base.read(0x7f), 0x70);
        clock(&mut base, 0);
        assert_eq!(base.read(0x7f), 0x7f);
    }

    #[test]
    fn in_flight_transfer_round_trips_all_state_forms() {
        use crate::{Play, RunOutcome};
        use top_time::{PceTimebase as Grid, Time};

        let mut rom = vec![0; 8192];
        rom[..2].copy_from_slice(&[0x80, 0xfe]);
        rom[8190..].copy_from_slice(&0xe000u16.to_le_bytes());
        let mut sys = System::new_pce_with_accessories(
            PceProfile::default(),
            &rom,
            PceAccessories {
                memory_base: true,
                ..PceAccessories::default()
            },
            NonZeroU64::MIN,
        )
        .unwrap();
        let cut = Time::pce(Grid::LINE);
        assert_eq!(
            sys.run_pce(&mut Play, cut, &mut ()),
            RunOutcome::Reached(cut)
        );

        // Drive the same board port as the guest. Save after the first bit
        // of a two-bit read while CLR remains high.
        let clock = |sys: &mut System<crate::pce::Pce>, bit| {
            let devices = &mut sys.machine.sys.devices;
            devices.write(0x1f_f000, bit, cut.edge);
            devices.write(0x1f_f000, bit | 2, cut.edge);
        };
        let kind = PceSaveStore::MemoryBase;
        let mut expected = vec![0; LEN];
        expected[0] = 1;
        sys.pce_import_save(kind, &expected).unwrap();
        for bit in [0, 0, 0, 1, 0, 1, 0, 1, 1, 0, 1] {
            clock(&mut sys, bit);
        }
        for _ in 0..10 {
            clock(&mut sys, 0);
        }
        clock(&mut sys, 0);
        clock(&mut sys, 1);
        for _ in 2..20 {
            clock(&mut sys, 0);
        }
        clock(&mut sys, 0);

        let assert_resume = |sys: &mut System<crate::pce::Pce>| {
            use top_huc6280::Read;
            assert_eq!(sys.pce_save_image(kind).unwrap(), expected);
            assert_eq!(sys.pce_peek_physical(0x1f_f000).value, Read::Driven(0xf1));
            sys.machine.sys.devices.write(0x1f_f000, 3, cut.edge);
            assert_eq!(sys.pce_peek_physical(0x1f_f000).value, Read::Driven(0xf1));
            clock(sys, 0);
            assert_eq!(sys.pce_peek_physical(0x1f_f000).value, Read::Driven(0xf0));
        };

        let mut slot = sys.slot();
        sys.save(&mut slot).unwrap();
        let mut scratch = sys.state_scratch();
        let mut positional = vec![0; sys.pce_positional_len()];
        sys.pce_encode(&mut positional, &mut scratch).unwrap();
        let mut tools = sys.pce_file_tools().unwrap();
        let mut file = vec![0; tools.bound];
        let len = sys.pce_save_file(&mut file, &mut tools).unwrap();

        let zero = vec![0; LEN];
        assert_resume(&mut sys);
        sys.pce_import_save(kind, &zero).unwrap();
        sys.load(&mut slot).unwrap();
        assert_resume(&mut sys);
        sys.pce_import_save(kind, &zero).unwrap();
        sys.pce_decode(&positional, &mut scratch).unwrap();
        assert_resume(&mut sys);
        sys.pce_import_save(kind, &zero).unwrap();
        sys.pce_load_file(&file[..len], &mut tools).unwrap();
        assert_resume(&mut sys);
    }
}
