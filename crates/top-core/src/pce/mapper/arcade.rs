// SPDX-License-Identifier: MPL-2.0
//! Arcade Card Pro and Duo: 2 MiB of DRAM behind four indirect ports and a
//! 32-bit shift/rotate unit. Both cards share this logic. The register map
//! and arithmetic are note 11 of [`crate::pce::cd::board`], and the parts
//! each card brings are note 2 of [`crate::pce::board`].
//!
//! Banks `$40..$43` are the data apertures of ports 0 to 3 at every offset.
//! The registers sit in page `FF` at `$1A00..$1AFF`. Addresses the card does
//! not decode keep their ordinary open-bus behavior. Peeks never advance a
//! port. Reset clears the DRAM, the ports and the arithmetic latches.
//!
//! Known unknowns: U-1672 (reserved bits and readback).

use top_bus::pce_observe::StorageByte;
use top_state::{MemBlock, MemClass, MemId, Pod};

use crate::pce::decode::{PortRead, PortWrite};

pub(in crate::pce) const PATH: [u8; 4] = *b"ARCD";
pub(in crate::pce) const CHUNK: [u8; 4] = *b"PCAE";
pub(in crate::pce) const RAM: MemId = MemId { path: PATH, key: 1 };
pub(in crate::pce) const RAM_LEN: usize = 0x20_0000;
const RAM_MASK: u32 = 0x1f_ffff;
const BASE_MASK: u32 = 0xff_ffff;

const DATA_START: u32 = 0x08_0000;
const DATA_END: u32 = 0x08_7fff;
/// Physical address of register offset 0, CPU page `FF` offset `$1A00`.
pub(in crate::pce) const REGISTERS: u32 = 0x1f_fa00;
/// Bytes of the register window.
pub(in crate::pce) const REGISTERS_LEN: u32 = 0x100;

const INCREMENT: u8 = 0x01;
const ADD_OFFSET: u8 = 0x02;
const SIGNED_OFFSET: u8 = 0x08;
const INCREMENT_BASE: u8 = 0x10;
const CONTROL: u8 = 0x7f;

/// Offset add selected by control D6:D5.
const COMMIT_LOW: u8 = 1;
const COMMIT_HIGH: u8 = 2;
const COMMIT_MANUAL: u8 = 3;

/// Registers of one indirect port.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub struct PceArcadePort {
    /// 24-bit base address.
    #[id(1)]
    pub base: u32,
    #[id(2)]
    pub offset: u16,
    #[id(3)]
    pub increment: u16,
    /// D6:D0 of the control register.
    #[id(4)]
    pub control: u8,
}

impl PceArcadePort {
    /// The DRAM offset the next data access reaches.
    #[must_use]
    pub fn address(&self) -> u32 {
        let address = if self.control & ADD_OFFSET == 0 {
            self.base
        } else {
            self.base.wrapping_add(self.signed_offset())
        };
        address & RAM_MASK
    }

    /// The offset as it is added: 16 bits, or with D3 set, less 65536.
    fn signed_offset(&self) -> u32 {
        let offset = u32::from(self.offset);
        if self.control & SIGNED_OFFSET == 0 {
            offset
        } else {
            offset.wrapping_sub(0x1_0000)
        }
    }

    fn advance(&mut self) {
        if self.control & INCREMENT == 0 {
            return;
        }
        if self.control & INCREMENT_BASE == 0 {
            self.offset = self.offset.wrapping_add(self.increment);
        } else {
            self.base = self.base.wrapping_add(u32::from(self.increment)) & BASE_MASK;
        }
    }

    /// Add the offset into the base if `trigger` is the selected one.
    fn commit(&mut self, trigger: u8) {
        if (self.control >> 5) & 3 == trigger {
            self.base = self.base.wrapping_add(self.signed_offset()) & BASE_MASK;
        }
    }

    fn register(&self, register: u8) -> u8 {
        match register {
            2..=4 => self.base.to_le_bytes()[usize::from(register - 2)],
            5 | 6 => self.offset.to_le_bytes()[usize::from(register - 5)],
            7 | 8 => self.increment.to_le_bytes()[usize::from(register - 7)],
            9 => self.control,
            10 => 0,
            _ => 0xff,
        }
    }

    fn set_register(&mut self, register: u8, data: u8) {
        match register {
            2..=4 => {
                let mut bytes = self.base.to_le_bytes();
                bytes[usize::from(register - 2)] = data;
                self.base = u32::from_le_bytes(bytes);
            }
            5 | 6 => {
                let mut bytes = self.offset.to_le_bytes();
                bytes[usize::from(register - 5)] = data;
                self.offset = u16::from_le_bytes(bytes);
                self.commit(if register == 5 {
                    COMMIT_LOW
                } else {
                    COMMIT_HIGH
                });
            }
            7 | 8 => {
                let mut bytes = self.increment.to_le_bytes();
                bytes[usize::from(register - 7)] = data;
                self.increment = u16::from_le_bytes(bytes);
            }
            9 => self.control = data & CONTROL,
            10 => self.commit(COMMIT_MANUAL),
            _ => {}
        }
    }
}

/// Port and arithmetic registers of an installed card. A board without one
/// holds the default value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub struct PceArcadeView {
    #[id(1)]
    fitted: bool,
    #[id(2)]
    pub ports: [PceArcadePort; 4],
    /// The 32-bit arithmetic latch.
    #[id(3)]
    pub alu: u32,
    /// Last byte written to the shift register.
    #[id(4)]
    pub shift: u8,
    /// Last byte written to the rotate register.
    #[id(5)]
    pub rotate: u8,
}

impl PceArcadeView {
    pub(in crate::pce) const fn present(self) -> bool {
        self.fitted
    }

    pub(in crate::pce) fn valid(self, fitted: bool) -> bool {
        if fitted {
            self.fitted
                && self
                    .ports
                    .iter()
                    .all(|port| port.base <= BASE_MASK && port.control <= CONTROL)
        } else {
            self == Self::default()
        }
    }

    fn power_on() -> Self {
        Self {
            fitted: true,
            ports: [PceArcadePort::default(); 4],
            alu: 0,
            shift: 0,
            rotate: 0,
        }
    }
}

#[derive(Clone, Copy)]
enum Register {
    Port { port: usize, register: u8 },
    Alu(usize),
    Shift,
    Rotate,
    VersionHigh,
    Id,
}

fn data_port(address: u32) -> Option<usize> {
    (DATA_START..=DATA_END)
        .contains(&address)
        .then_some(((address >> 13) & 3) as usize)
}

fn register(address: u32) -> Option<Register> {
    let offset = address.checked_sub(REGISTERS)?;
    Some(match offset {
        0..=0x7f => Register::Port {
            port: ((offset >> 4) & 3) as usize,
            register: (offset & 15) as u8,
        },
        0xe0..=0xe3 => Register::Alu((offset & 3) as usize),
        0xe4 => Register::Shift,
        0xe5 => Register::Rotate,
        0xfe => Register::VersionHigh,
        0xff => Register::Id,
        _ => return None,
    })
}

/// The installed card.
pub(in crate::pce) struct ArcadeCard {
    pub state: PceArcadeView,
    pub ram: MemBlock,
}

impl ArcadeCard {
    pub fn new() -> Self {
        Self {
            state: PceArcadeView::power_on(),
            ram: MemBlock::new(RAM, MemClass::Volatile, RAM_LEN),
        }
    }

    pub fn reset(&mut self) {
        self.state = PceArcadeView::power_on();
        assert!(self.ram.fill(0, RAM_LEN, 0));
    }

    /// Whether the card takes a physical address away from the slot's ROM.
    pub fn claims_slot_page(address: u32) -> bool {
        data_port(address).is_some()
    }

    fn stored(&self, port: usize) -> PortRead {
        let offset = self.state.ports[port].address();
        PortRead::stored(self.ram.bytes()[offset as usize], storage(offset))
    }

    /// `None` when the card does not decode the address.
    pub fn peek(&self, address: u32) -> Option<PortRead> {
        if let Some(port) = data_port(address) {
            return Some(self.stored(port));
        }
        let state = &self.state;
        Some(PortRead::driven(match register(address)? {
            Register::Port {
                port,
                register: 0 | 1,
            } => return Some(self.stored(port)),
            Register::Port { port, register } => state.ports[port].register(register),
            Register::Alu(byte) => state.alu.to_le_bytes()[byte],
            Register::Shift => state.shift,
            Register::Rotate => state.rotate,
            Register::VersionHigh => 0x10,
            Register::Id => 0x51,
        }))
    }

    /// A guest read: a data access also advances its port.
    pub fn read(&mut self, address: u32) -> Option<PortRead> {
        let value = self.peek(address)?;
        let port = data_port(address).or_else(|| match register(address) {
            Some(Register::Port {
                port,
                register: 0 | 1,
            }) => Some(port),
            _ => None,
        });
        if let Some(port) = port {
            self.state.ports[port].advance();
        }
        Some(value)
    }

    pub fn write(&mut self, address: u32, data: u8) -> Option<PortWrite> {
        if let Some(port) = data_port(address) {
            return Some(self.write_data(port, data));
        }
        match register(address)? {
            Register::Port {
                port,
                register: 0 | 1,
            } => return Some(self.write_data(port, data)),
            Register::Port { port, register } => {
                self.state.ports[port].set_register(register, data);
            }
            Register::Alu(byte) => {
                let mut bytes = self.state.alu.to_le_bytes();
                bytes[byte] = data;
                self.state.alu = u32::from_le_bytes(bytes);
            }
            // The low nibble is a signed count, positive to the left.
            Register::Shift => {
                self.state.shift = data;
                let count = u32::from(data & 15);
                self.state.alu = if count < 8 {
                    self.state.alu << count
                } else {
                    self.state.alu >> (16 - count)
                };
            }
            Register::Rotate => {
                self.state.rotate = data;
                let count = u32::from(data & 15);
                self.state.alu = if count < 8 {
                    self.state.alu.rotate_left(count)
                } else {
                    self.state.alu.rotate_right(16 - count)
                };
            }
            Register::VersionHigh | Register::Id => {}
        }
        Some(PortWrite::IGNORED)
    }

    fn write_data(&mut self, port: usize, data: u8) -> PortWrite {
        let offset = self.state.ports[port].address();
        assert!(
            self.ram.write(offset as usize, &[data]),
            "the port address is masked to the DRAM"
        );
        self.state.ports[port].advance();
        PortWrite {
            storage: Some(storage(offset)),
            pins: None,
        }
    }
}

fn storage(offset: u32) -> StorageByte {
    StorageByte {
        id: RAM,
        offset,
        lane: 0,
    }
}

#[cfg(test)]
mod tests {
    use alloc::{boxed::Box, vec};
    use core::num::NonZeroU64;

    use top_huc6280::Read;

    use super::{
        super::harness::{byte, copy, image, map_window, run, store},
        *,
    };
    use crate::{
        System,
        pce::{
            Pce, PceError, PceMapper, PceProfile, PceSpace,
            cd::{CdBoard, CdBoot, CdUnit, FirmwareRole},
        },
    };

    const PORT: u32 = REGISTERS;
    const FIRMWARE_LEN: usize = 0x4_0000;

    fn poke(card: &mut ArcadeCard, offset: u32, data: u8) {
        card.write(REGISTERS + offset, data).unwrap();
    }

    fn get(card: &ArcadeCard, offset: u32) -> u8 {
        match card.peek(REGISTERS + offset).unwrap().value {
            Read::Driven(value) => value,
            Read::OpenBus(value) => panic!("open {offset:#x}, {value:#x}"),
        }
    }

    fn setup(card: &mut ArcadeCard, base: u32, offset: u16, increment: u16, control: u8) {
        // Control last and the trigger off while the values load.
        poke(card, 9, 0);
        for (register, byte) in (2..).zip(base.to_le_bytes().into_iter().take(3)) {
            poke(card, register, byte);
        }
        for (register, byte) in (5..).zip(offset.to_le_bytes()) {
            poke(card, register, byte);
        }
        for (register, byte) in (7..).zip(increment.to_le_bytes()) {
            poke(card, register, byte);
        }
        poke(card, 9, control);
    }

    fn port(card: &ArcadeCard) -> PceArcadePort {
        card.state.ports[0]
    }

    #[test]
    fn offset_add_and_sign_select_the_address_and_wrap_to_21_bits() {
        let mut card = ArcadeCard::new();
        for (base, offset, control, address) in [
            (0x12_3456, 0x0010, 0x00, 0x12_3456),
            (0x12_3456, 0x0010, 0x02, 0x12_3466),
            (0x12_3456, 0x0010, 0x0a, 0x11_3466),
            (0x12_3456, 0xffff, 0x02, 0x13_3455),
            (0x12_3456, 0xffff, 0x0a, 0x12_3455),
            (0x12_3456, 0x0000, 0x0a, 0x11_3456),
            (0x00_0000, 0x0000, 0x0a, 0x1f_0000),
            (0xff_ffff, 0x0002, 0x02, 0x00_0001),
            (0x12_3456, 0x0010, 0x08, 0x12_3456),
        ] {
            setup(&mut card, base, offset, 0, control);
            assert_eq!(
                port(&card).address(),
                address,
                "{base:#x} {offset:#x} {control:#x}"
            );
        }
    }

    #[test]
    fn data_accesses_increment_the_selected_register_with_wrap() {
        let mut card = ArcadeCard::new();
        // D0 clear leaves both registers alone.
        setup(&mut card, 0x10, 0x20, 5, 0x10);
        card.read(DATA_START).unwrap();
        assert_eq!((port(&card).base, port(&card).offset), (0x10, 0x20));
        setup(&mut card, 0x10, 0xffff, 3, 0x01);
        card.read(DATA_START).unwrap();
        assert_eq!((port(&card).base, port(&card).offset), (0x10, 2));
        setup(&mut card, 0xff_fffe, 7, 3, 0x11);
        card.write(DATA_START, 0x5a).unwrap();
        assert_eq!((port(&card).base, port(&card).offset), (1, 7));
        assert_eq!(card.ram.bytes()[0x1f_fffe], 0x5a);
        // A 24-bit base adds $FFFF as 65535.
        setup(&mut card, 0, 0, 0xffff, 0x11);
        card.read(DATA_START).unwrap();
        assert_eq!(port(&card).base, 0xffff);
    }

    #[test]
    fn both_data_registers_and_every_bank_offset_are_the_same_port() {
        let mut card = ArcadeCard::new();
        for index in 0..4u8 {
            let block = u32::from(index) * 16;
            // Base is loaded through the $40 mirror.
            poke(&mut card, 0x40 + block + 3, index + 1);
            poke(&mut card, block + 7, 1);
            poke(&mut card, block + 9, 0x11);
            let bank = DATA_START + u32::from(index) * 0x2000;
            card.write(bank + 0x1fff, 1).unwrap();
            poke(&mut card, block, 2);
            poke(&mut card, 0x40 + block + 1, 3);
            let at = (usize::from(index) + 1) * 0x100;
            assert_eq!(card.ram.bytes()[at..at + 4], [1, 2, 3, 0]);
        }
        assert_eq!(card.state.ports[3].base, 0x403);
    }

    #[test]
    fn each_trigger_adds_the_new_offset_to_the_base() {
        let mut card = ArcadeCard::new();
        for (mode, write, expected) in [
            (0, 5, None),
            (0, 10, None),
            (1, 5, Some(0x1234)),
            (1, 6, None),
            (2, 6, Some(0x3478)),
            (2, 5, None),
            (3, 10, Some(0x1278)),
            (3, 6, None),
        ] {
            setup(&mut card, 0x1000, 0x1278, 0, mode << 5);
            let ram = card.ram.bytes()[0x1000];
            poke(&mut card, write, 0x34);
            let added = match (expected, mode) {
                (Some(_), 1) => 0x1000 + 0x1234,
                (Some(_), 2) => 0x1000 + 0x3478,
                (Some(_), _) => 0x1000 + 0x1278,
                (None, _) => 0x1000,
            };
            assert_eq!(port(&card).base, added, "mode {mode} write {write}");
            assert_eq!(card.ram.bytes()[0x1000], ram);
        }
        // The add ignores D1, applies D3 and wraps the base to 24 bits.
        setup(&mut card, 0x100, 0, 0, 0x68);
        poke(&mut card, 10, 0);
        assert_eq!(port(&card).base, 0xff_0100);
        assert_eq!(port(&card).offset, 0);
    }

    #[test]
    fn registers_read_back_and_reserved_and_id_bytes_are_fixed() {
        let mut card = ArcadeCard::new();
        setup(&mut card, 0xab_cdef, 0x1234, 0x5678, 0);
        poke(&mut card, 9, 0xff);
        assert_eq!(
            [2, 3, 4, 5, 6, 7, 8, 9, 10].map(|r| get(&card, r)),
            [0xef, 0xcd, 0xab, 0x34, 0x12, 0x78, 0x56, 0x7f, 0]
        );
        for register in 11..16 {
            poke(&mut card, register, 0);
            assert_eq!(get(&card, register), 0xff);
        }
        poke(&mut card, 0xfe, 0);
        poke(&mut card, 0xff, 0);
        assert_eq!([get(&card, 0xfe), get(&card, 0xff)], [0x10, 0x51]);
        for offset in [0x80, 0xdf, 0xe6, 0xfc, 0xfd, 0x100] {
            assert!(card.peek(REGISTERS + offset).is_none(), "{offset:#x}");
            assert!(card.write(REGISTERS + offset, 0).is_none(), "{offset:#x}");
        }
    }

    #[test]
    fn arithmetic_latch_shifts_and_rotates_by_a_signed_nibble() {
        let mut card = ArcadeCard::new();
        let start = 0x8123_4567_u32;
        let load = |card: &mut ArcadeCard| {
            for (offset, byte) in (0xe0..).zip(start.to_le_bytes()) {
                poke(card, offset, byte);
            }
        };
        let alu = |card: &ArcadeCard| {
            u32::from_le_bytes([0xe0, 0xe1, 0xe2, 0xe3].map(|offset| get(card, offset)))
        };
        for (command, shifted, rotated) in [
            (0x00, start, start),
            (0xa0, start, start),
            (0x01, start << 1, start.rotate_left(1)),
            (0x17, start << 7, start.rotate_left(7)),
            (0x0f, start >> 1, start.rotate_right(1)),
            (0x08, start >> 8, start.rotate_right(8)),
        ] {
            load(&mut card);
            assert_eq!(alu(&card), start);
            poke(&mut card, 0xe4, command);
            assert_eq!((alu(&card), get(&card, 0xe4)), (shifted, command));
            load(&mut card);
            poke(&mut card, 0xe5, command);
            assert_eq!((alu(&card), get(&card, 0xe5)), (rotated, command));
        }
    }

    fn board(unit: CdUnit, firmware: FirmwareRole) -> CdBoard {
        CdBoard { unit, firmware }
    }

    fn machine(profile: PceProfile, cd: CdBoard, firmware: &[u8]) -> Result<System<Pce>, PceError> {
        System::new_pce_cd(
            profile,
            CdBoot {
                board: cd,
                firmware,
                discs: Box::default(),
                bram: None,
            },
            NonZeroU64::MIN,
        )
    }

    const CARDS: [(CdUnit, FirmwareRole); 4] = [
        (CdUnit::Ifu30, FirmwareRole::ArcadePro),
        (CdUnit::Duo, FirmwareRole::ArcadePro),
        (CdUnit::SuperCd, FirmwareRole::ArcadeDuo),
        (CdUnit::Duo, FirmwareRole::ArcadeDuo),
    ];

    #[test]
    fn impossible_compositions_are_refused_by_name() {
        let rom = vec![0; FIRMWARE_LEN];
        for unit in [CdUnit::Ifu30, CdUnit::TurboGrafxCd] {
            assert_eq!(
                machine(
                    PceProfile::default(),
                    board(unit, FirmwareRole::ArcadeDuo),
                    &rom
                )
                .err(),
                Some(PceError::ArcadeDuoNeedsSuperCd)
            );
        }
        for (unit, firmware) in CARDS {
            for mapper in [PceMapper::Sf2, PceMapper::Populous] {
                let profile = PceProfile {
                    mapper,
                    ..PceProfile::default()
                };
                assert_eq!(
                    machine(profile, board(unit, firmware), &rom).err(),
                    Some(PceError::ArcadeSlotOccupied)
                );
            }
        }
    }

    #[test]
    fn only_arcade_boards_fit_the_dram_ports_and_spaces() {
        let rom = vec![0; FIRMWARE_LEN];
        for (unit, firmware) in CARDS {
            let sys = machine(PceProfile::default(), board(unit, firmware), &rom).unwrap();
            assert_eq!(sys.pce_arcade_ram().unwrap().len(), RAM_LEN);
            assert_eq!(sys.pce_super_ram().unwrap().len(), 192 * 1024);
            assert_eq!(byte(&sys, PORT + 0xff), 0x51);
            let spaces = sys.pce_spaces();
            for (space, len) in [
                (PceSpace::ArcadeRam, 0x20_0000),
                (PceSpace::ArcadePorts, 0x100),
            ] {
                assert!(spaces.iter().any(|s| s.id == space && s.len == len));
            }
        }
        let sys = machine(
            PceProfile::default(),
            board(CdUnit::Duo, FirmwareRole::IntegratedSystem3),
            &rom,
        )
        .unwrap();
        assert!(sys.pce_arcade().is_none() && sys.pce_arcade_ram().is_none());
        assert_eq!(
            sys.pce_peek_physical(PORT + 0xff).value,
            Read::OpenBus(0xff)
        );
        assert!(sys.pce_spaces().iter().all(|s| s.id != PceSpace::ArcadeRam));
    }

    /// Firmware that writes through bank `$40` and reads back through the
    /// `$1A00` data register, leaving what it saw in work RAM.
    fn program() -> vec::Vec<u8> {
        // MPR1 work RAM, MPR2 bank $40, MPR3 I/O.
        let mut code = vec![0xa9, 0xf8, 0x53, 0x02];
        code.extend(map_window(0x40));
        code.extend([0xa9, 0xff, 0x53, 0x08]);
        code.extend(store(1, 0x7a07));
        code.extend(store(0x11, 0x7a09));
        code.extend(store(0xc3, 0x4123));
        code.extend(store(0x3c, 0x5fff));
        code.extend(store(0, 0x7a02));
        code.extend(copy(0x7a00, 0x2000));
        code.extend(copy(0x4000, 0x2001));
        image(FIRMWARE_LEN / 0x2000, |_| 0xee, &code)
    }

    #[test]
    fn firmware_reaches_the_dram_and_peeks_do_not_advance() {
        for (unit, firmware) in CARDS {
            let mut sys =
                machine(PceProfile::default(), board(unit, firmware), &program()).unwrap();
            run(&mut sys);
            assert_eq!(&sys.pce_arcade_ram().unwrap()[..3], &[0xc3, 0x3c, 0]);
            assert_eq!([byte(&sys, 0x1f_0000), byte(&sys, 0x1f_0001)], [0xc3, 0x3c]);
            let base = sys.pce_arcade().unwrap().ports[0].base;
            assert_eq!(base, 2);
            for address in [DATA_START, PORT, PORT + 1] {
                assert_eq!(byte(&sys, address), 0);
                let peek = sys.pce_peek_physical(address);
                assert_eq!(peek.storage.map(|s| (s.id, s.offset)), Some((RAM, 2)));
            }
            assert_eq!(sys.pce_arcade().unwrap().ports[0].base, base);
        }
    }

    #[test]
    fn states_restore_the_dram_and_registers_and_reset_clears_them() {
        let mut sys = machine(
            PceProfile::default(),
            board(CdUnit::Duo, FirmwareRole::ArcadeDuo),
            &program(),
        )
        .unwrap();
        run(&mut sys);
        let dev = &mut sys.machine.sys.devices;
        dev.write(PORT + 0xe1, 0x12, 0);
        dev.write(PORT + 0xe5, 4, 0);
        let view = sys.pce_arcade().unwrap();
        let mut scratch = sys.state_scratch();
        let mut positional = vec![0; sys.pce_positional_len()];
        sys.pce_encode(&mut positional, &mut scratch).unwrap();
        let mut tools = sys.pce_file_tools().unwrap();
        let mut file = vec![0; tools.bound];
        let len = sys.pce_save_file(&mut file, &mut tools).unwrap();

        sys.machine.sys.devices.reset(0);
        assert_eq!(sys.pce_arcade().unwrap(), PceArcadeView::power_on());
        assert!(sys.pce_arcade_ram().unwrap().iter().all(|&b| b == 0));
        sys.pce_load_file(&file[..len], &mut tools).unwrap();
        assert_eq!(sys.pce_arcade().unwrap(), view);
        assert_eq!(&sys.pce_arcade_ram().unwrap()[..2], &[0xc3, 0x3c]);
        sys.machine.sys.devices.reset(0);
        sys.pce_decode(&positional, &mut scratch).unwrap();
        assert_eq!(sys.pce_arcade().unwrap(), view);
        assert_eq!(&sys.pce_arcade_ram().unwrap()[..2], &[0xc3, 0x3c]);
    }
}
