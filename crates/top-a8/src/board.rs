// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS motherboard bus and pin timing (ADR-0039 §§2–3, 5).
//!
//! 1. Select the transaction using the published PORTB and cartridge claims.
//!    Do the selected chip or cartridge strobe, then publish the new pins.
//! 2. A write drives all main-bus bits even when nothing accepts it. A read
//!    drives only the mask returned by the selected device. Refresh and
//!    debugger peeks leave the main bus latch alone.
//!
//! See the address map and board notes in `top-machine-a8/src/lib.rs`.
//! PIA decay follows U-3303.

use top_cart::a8::{CartEdge, Claims, Driven, Slot};
use top_pia::{Pia, Samples, Side};
use top_state::{MemBlock, MemId, StateError, file::PowerOn, pod_struct};

use crate::{
    console::{ConsoleKey, ConsolePanel},
    controller::ControllerDevice,
    keyboard::KeyboardConnector,
    mmu::{Io, Mmu, Region, RomImages},
    pia_wiring,
    profile::{BoardProfile, Boot, LaunchError, ResetCircuit},
    xegs::{self, MissingGameRom},
};

/// Latched bus data and published mapping pins. The live PIA and cartridge
/// can differ between a strobe and pin publication. Their state is kept by
/// the respective devices.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BoardState {
    main: u8,
    portb: u8,
    rd4: bool,
    rd5: bool,
}

pod_struct!(BoardState {
    1 => main: u8,
    3 => portb: u8,
    4 => rd4: bool,
    5 => rd5: bool,
});

impl BoardState {
    /// Validate the mapping levels without consulting the live drive state.
    ///
    /// # Errors
    ///
    /// Refuses a low level on a bit outside the board's MMU mapping mask.
    pub fn validate(self) -> Result<(), StateError> {
        if self.portb | pia_wiring::MAPPING_MASK != 0xff {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    #[must_use]
    pub const fn portb(self) -> u8 {
        self.portb
    }

    #[must_use]
    pub const fn claims(self) -> Claims {
        Claims {
            rd4: self.rd4,
            rd5: self.rd5,
        }
    }
}

/// Physical select, device drive, and resolved value sampled by the bus master.
/// A selected device can return no driven bits or actively drive $FF.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BusSample {
    pub region: Region,
    pub driven: Driven,
    pub value: u8,
}

pub struct Board {
    profile: BoardProfile,
    state: BoardState,
    mmu: Mmu,
    pia: Pia,
    primary: Slot,
}

impl Board {
    /// Build the motherboard before any vector read. Paths identify the
    /// physical board RAM block and PIA instance for indexed power-on fill.
    ///
    /// # Errors
    ///
    /// Refuses missing or wrong-size resolved firmware.
    pub fn new(
        profile: BoardProfile,
        boot: Boot,
        rom: RomImages,
        primary: Slot,
        power: PowerOn,
        ram_id: MemId,
        pia_path: [u8; 4],
    ) -> Result<Self, LaunchError> {
        let mmu = Mmu::new(boot, rom, power, ram_id)?;
        let pia = Pia::new(pia_wiring::config(pia_path, power));
        let claims = primary.claims();
        Ok(Self {
            profile,
            state: BoardState {
                main: power.byte(ram_id.path, 2, u16::from(ram_id.key), 0),
                portb: 0xff,
                rd4: claims.rd4,
                rd5: claims.rd5,
            },
            mmu,
            pia,
            primary,
        })
    }

    /// Resolved firmware slices for a fresh power-on of this board.
    #[must_use]
    pub const fn rom_images(&self) -> &RomImages {
        self.mmu.rom_images()
    }

    /// What the host should tell the player about this launch.
    #[must_use]
    pub const fn warning(&self) -> Option<MissingGameRom> {
        xegs::missing_game_rom(self.mmu.has_game_image())
    }

    #[must_use]
    pub const fn profile(&self) -> BoardProfile {
        self.profile
    }

    #[must_use]
    pub const fn state(&self) -> BoardState {
        self.state
    }

    /// Restore the published snapshot, preserving a pending pin change
    /// until the run loop's next publication edge.
    ///
    /// # Errors
    ///
    /// Refuses a low level on a bit outside the board's MMU mapping mask.
    pub fn restore_state(&mut self, state: BoardState) -> Result<(), StateError> {
        state.validate()?;
        self.state = state;
        Ok(())
    }

    #[must_use]
    pub const fn ram(&self) -> &MemBlock {
        self.mmu.ram()
    }

    pub const fn ram_mut(&mut self) -> &mut MemBlock {
        self.mmu.ram_mut()
    }

    #[must_use]
    pub const fn pia(&self) -> &Pia {
        &self.pia
    }

    /// Access for external control pin edges and the chip state visitor.
    pub const fn pia_mut(&mut self) -> &mut Pia {
        &mut self.pia
    }

    #[must_use]
    pub const fn primary(&self) -> &Slot {
        &self.primary
    }

    /// Access the slot for the cartridge state visitor.
    pub const fn primary_mut(&mut self) -> &mut Slot {
        &mut self.primary
    }

    /// The published mapping remains stable through the current strobe.
    #[must_use]
    pub fn decode(&self, address: u16) -> Region {
        self.mmu
            .decode(address, self.state.portb, self.state.claims())
    }

    /// Try a granted read from fully driven RAM or OS ROM. On a miss the
    /// caller must perform the normal strobe. Never use for a held read.
    #[inline]
    pub fn read_memory(&mut self, address: u16) -> Option<u8> {
        let value = self.mmu.direct_read(address, self.state.portb)?;
        self.state.main = value;
        Some(value)
    }

    /// Read on a real granted CPU or ANTIC slot. The callback services
    /// CTIA/GTIA, POKEY or ANTIC when selected. The caller publishes pins
    /// after the transaction, including CCTL reads with no byte driven.
    pub fn read(
        &mut self,
        edge: CartEdge,
        samples: Samples,
        read_io: impl FnOnce(Io) -> Driven,
    ) -> BusSample {
        self.read_selected(edge, self.decode(edge.address), || samples, read_io)
    }

    /// Read using the region selected for this edge, before publishing any
    /// pin changes from the transaction. Only a PIA read requests samples.
    pub fn read_selected(
        &mut self,
        edge: CartEdge,
        region: Region,
        sample_pia: impl FnOnce() -> Samples,
        read_io: impl FnOnce(Io) -> Driven,
    ) -> BusSample {
        let driven = match region {
            Region::Io(Io::Pia(rs)) => {
                Driven::byte(self.pia.read(rs, edge.time.edge, sample_pia()))
            }
            Region::Io(Io::Expansion) => Driven::OPEN,
            Region::Io(io) => read_io(io),
            Region::Cartridge(_) => self.primary.read(edge),
            _ => self.mmu.peek(region),
        };
        let sample = self.resolve(region, driven);
        if driven.mask != 0 {
            self.state.main = sample.value;
        }
        sample
    }

    /// Strobe a real CPU write. The data bus is driven even for a rejected
    /// write to firmware or an absent device. Pin publication is separate.
    pub fn write(&mut self, edge: CartEdge, value: u8, write_io: impl FnOnce(Io, u8)) -> Region {
        let region = self.decode(edge.address);
        self.write_selected(edge, region, value, write_io);
        region
    }

    /// Write using the region selected for this edge, before publishing any
    /// pin changes from the transaction.
    pub fn write_selected(
        &mut self,
        edge: CartEdge,
        region: Region,
        value: u8,
        write_io: impl FnOnce(Io, u8),
    ) {
        match region {
            Region::Io(Io::Pia(rs)) => self.pia.write(rs, edge.time.edge, value),
            Region::Io(Io::Expansion) => {}
            Region::Io(io) => write_io(io, value),
            Region::Cartridge(_) => self.primary.write(edge, value),
            _ => self.mmu.write(region, value),
        }
        self.state.main = value;
    }

    /// Inspect or supply a stalled CPU read for virtual DMA without
    /// acknowledging PIA IRQs, strobing hotspots or driving the bus.
    #[must_use]
    pub fn peek(
        &self,
        edge: CartEdge,
        samples: Samples,
        peek_io: impl FnOnce(Io) -> Driven,
    ) -> BusSample {
        self.peek_with_pia(edge, || samples, peek_io)
    }

    /// Peek without side effects, requesting pin samples only for the PIA.
    #[must_use]
    pub fn peek_with_pia(
        &self,
        edge: CartEdge,
        sample_pia: impl FnOnce() -> Samples,
        peek_io: impl FnOnce(Io) -> Driven,
    ) -> BusSample {
        let region = self.decode(edge.address);
        let driven = match region {
            Region::Io(Io::Pia(rs)) => {
                Driven::byte(self.pia.peek(rs, edge.time.edge, sample_pia()))
            }
            Region::Io(Io::Expansion) => Driven::OPEN,
            Region::Io(io) => peek_io(io),
            Region::Cartridge(_) => self.primary.peek(edge.address),
            _ => self.mmu.peek(region),
        };
        self.resolve(region, driven)
    }

    /// Publish once the strobe and its sample have completed. Read C2 with
    /// the PIA pin API and sample IRQ after the strobe.
    pub fn publish_after_strobe(&mut self) {
        self.state.portb = pia_wiring::mapping_levels(self.pia.port(Side::B));
        self.publish_claims();
    }

    /// RD4 and RD5 as the connectors drive them now.
    fn publish_claims(&mut self) {
        let left = self.primary.claims();
        self.state.rd4 = left.rd4;
        self.state.rd5 = left.rd5;
    }

    /// Reset the PIA and publish the resulting mapping. The caller also
    /// resets the CPU and ANTIC.
    pub fn reset_button(&mut self, tick: u64) -> ResetCircuit {
        self.pia.reset(tick);
        self.publish_after_strobe();
        ResetCircuit::HardwareReset
    }

    /// Active-low GTIA trigger levels and the XEGS sense lines.
    #[must_use]
    pub fn trigger_levels(
        &self,
        ports: [ControllerDevice; 2],
        keyboard: KeyboardConnector,
    ) -> [bool; 4] {
        let [one, two] = ports.map(ControllerDevice::trigger_level);
        let [keyboard, rd5] = xegs::sense_levels(keyboard, self.state.rd5);
        [one, two, keyboard, rd5]
    }

    /// Combine the asserted active-low PIA and POKEY interrupt outputs.
    #[must_use]
    pub const fn irq_asserted(&self, pokey: bool) -> bool {
        pokey || self.pia.irq(Side::A) || self.pia.irq(Side::B)
    }

    /// With every select suppressed, refresh only samples the main bus.
    #[must_use]
    pub fn refresh_sample(&self) -> u8 {
        self.state.main
    }

    fn resolve(&self, region: Region, driven: Driven) -> BusSample {
        let value = (driven.value & driven.mask) | (self.state.main & !driven.mask);
        BusSample {
            region,
            driven,
            value,
        }
    }
}

/// Drive the firmware's startup choice through the console contacts. The
/// run loop owns when the boot hold is released. XEGS reverses Select's
/// BASIC/game sense when the panel is detached.
pub fn apply_boot_inputs(boot: Boot, keyboard: KeyboardConnector, panel: &mut ConsolePanel) {
    panel.set_key(ConsoleKey::Option, boot == Boot::BasicOff);
    if boot != Boot::BasicOff {
        panel.set_key(ConsoleKey::Select, xegs::select_held(boot, keyboard));
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use super::*;
    use alloc::vec;
    use top_cart::a8::{Cartridge, Scheme, Select};
    use top_pia::C2Drive;
    use top_time::Time;

    const PINS: Samples = Samples { pa: 0xff, pb: 0xff };

    fn edge(address: u16) -> CartEdge {
        CartEdge {
            time: Time::md(90),
            address,
        }
    }

    fn board(primary: Slot) -> Board {
        board_with_os(primary, vec![0xa0; 0x4000])
    }

    fn board_with_os(primary: Slot, os: alloc::vec::Vec<u8>) -> Board {
        let profile = BoardProfile::default();
        let rom = RomImages {
            os: Some(os.into()),
            basic: Some(vec![0xba; 0x2000].into()),
            game: Some(vec![0x6a; 0x2000].into()),
        };
        Board::new(
            profile,
            Boot::BasicOff,
            rom,
            primary,
            PowerOn::default(),
            MemId {
                path: [1, 0, 0, 0],
                key: 1,
            },
            [2, 0, 0, 0],
        )
        .unwrap()
    }

    fn write(board: &mut Board, address: u16, value: u8) {
        board.write(edge(address), value, |io, _| {
            panic!("unexpected write to {io:?}")
        });
    }

    fn sample(board: &Board, address: u16) -> BusSample {
        board.peek(edge(address), PINS, |io| {
            panic!("unexpected peek at {io:?}")
        })
    }

    fn set_portb(board: &mut Board, value: u8) {
        write(board, 0xd303, 0);
        write(board, 0xd301, 0xff);
        write(board, 0xd303, 4);
        write(board, 0xd301, value);
        board.publish_after_strobe();
    }

    #[test]
    fn direct_reads_match_strobes_and_misses_preserve_the_bus() {
        let os = (0..0x4000_u16)
            .map(|offset| {
                let [lo, hi] = offset.to_le_bytes();
                lo ^ hi
            })
            .collect::<alloc::vec::Vec<_>>();
        let mut fast = board_with_os(Slot::Empty, os.clone());
        let mut model = board_with_os(Slot::Empty, os);
        for portb in (0..=u8::MAX).filter(|pins| pins | pia_wiring::MAPPING_MASK == 0xff) {
            for (rd4, rd5) in [(false, false), (true, false), (false, true), (true, true)] {
                let state = BoardState {
                    main: 0x35,
                    portb,
                    rd4,
                    rd5,
                };
                fast.restore_state(state).unwrap();
                model.restore_state(state).unwrap();
                for address in 0..=u16::MAX {
                    let before = fast.state();
                    let byte = fast.read_memory(address);
                    if matches!(address, 0x5000..=0x57ff | 0x8000..=0xbfff | 0xd000..=0xd7ff) {
                        assert_eq!(byte, None);
                        assert_eq!(fast.state(), before);
                        continue;
                    }
                    let sample = model.read(edge(address), PINS, |_| unreachable!());
                    assert_eq!(sample.driven, Driven::byte(sample.value));
                    assert_eq!(byte, Some(sample.value), "{address:04x} {state:?}");
                    assert_eq!(fast.state(), model.state());
                }
            }
        }
    }

    #[test]
    fn portb_changes_only_the_access_after_publication() {
        let mut board = board(Slot::Empty);
        assert!(board.mmu.ram_mut().set(0xfffc, 0x37));
        write(&mut board, 0xd303, 4);
        write(&mut board, 0xd301, 0); // ORB low, DDR still input.
        board.publish_after_strobe();
        assert_eq!(board.state().portb(), 0xff);

        let vector = edge(0xfffc);
        let selected = board.decode(vector.address);
        write(&mut board, 0xd303, 0);
        write(&mut board, 0xd301, 1); // Drive OS enable low.
        assert_eq!(board.pia().port(Side::B).mask, 1);
        assert_eq!(board.state().portb(), 0xff);
        assert_eq!(selected, Region::Os(0x3ffc));
        assert_eq!(board.decode(vector.address), selected);
        let read = board.read_selected(
            vector,
            selected,
            || panic!("OS read samples no PIA pins"),
            |io| panic!("unexpected I/O read {io:?}"),
        );
        assert_eq!(read.value, 0xa0);
        assert_eq!(board.read_memory(vector.address), Some(0xa0));
        board.publish_after_strobe();
        assert_eq!(board.state().portb(), 0xfe);
        assert_eq!(board.decode(vector.address), Region::Ram(0xfffc));
        assert_eq!(sample(&board, vector.address).value, 0x37);
        assert_eq!(board.read_memory(vector.address), Some(0x37));

        write(&mut board, 0xd303, 4);
        write(&mut board, 0xd301, 1); // Drive OS enable high through ORB.
        assert_eq!(board.decode(0xfffc), Region::Ram(0xfffc));
        board.publish_after_strobe();
        assert_eq!(board.decode(0xfffc), Region::Os(0x3ffc));
    }

    #[test]
    fn writes_through_selected_firmware_leave_underlying_ram_intact() {
        let mut board = board(Slot::Empty);
        set_portb(&mut board, 0xfe); // All ROMs off.
        for address in [0x5000, 0xa000, 0xc000, 0xd800] {
            write(&mut board, address, 0x37);
        }
        set_portb(&mut board, 0x3d); // OS and self-test on, BASIC ahead of game.
        for (address, value) in [
            (0x5000, 0xa0),
            (0xa000, 0xba),
            (0xc000, 0xa0),
            (0xd800, 0xa0),
        ] {
            write(&mut board, address, 0x98);
            assert_eq!(sample(&board, address).value, value);
        }
        set_portb(&mut board, 0x3f); // Game replaces BASIC.
        write(&mut board, 0xa000, 0x45);
        assert_eq!(sample(&board, 0xa000).value, 0x6a);
        set_portb(&mut board, 0xfe);
        for address in [0x5000, 0xa000, 0xc000, 0xd800] {
            assert_eq!(sample(&board, address).value, 0x37);
        }
    }

    #[test]
    fn reset_releases_mapping_and_c2_without_touching_ram_or_bus_history() {
        let mut board = board(Slot::Empty);
        assert_eq!(board.state().portb(), 0xff);
        assert_eq!(board.pia().c2(Side::A), C2Drive::Release);
        assert_eq!(board.pia().c2(Side::B), C2Drive::Release);
        assert!(!board.irq_asserted(false));
        write(&mut board, 0x2000, 0x7d);
        set_portb(&mut board, 0);
        write(&mut board, 0xd303, 0x30);
        assert_eq!(board.pia().c2(Side::B), C2Drive::Low);
        assert_eq!(board.reset_button(180), ResetCircuit::HardwareReset);
        assert_eq!(board.state().portb(), 0xff);
        assert_eq!(board.pia().port(Side::B).mask, 0);
        assert_eq!(board.pia().c2(Side::B), C2Drive::Release);
        assert_eq!(sample(&board, 0xfffc).value, 0xa0);
        assert_eq!(sample(&board, 0x2000).value, 0x7d);
        assert_eq!(board.refresh_sample(), 0x30);
    }

    #[test]
    fn unused_pb_input_decays_without_changing_map() {
        let mut board = board(Slot::Empty);
        set_portb(&mut board, 0xff);
        write(&mut board, 0xd303, 0);
        write(&mut board, 0xd301, 0);
        write(&mut board, 0xd303, 4);
        board.publish_after_strobe();
        let before = sample(&board, 0xd301);
        let late = board.peek(
            CartEdge {
                time: Time::md(80_000_000),
                address: 0xd301,
            },
            PINS,
            |_| Driven::OPEN,
        );
        assert_eq!(before.value, 0xff);
        assert_eq!(late.value, 0xc3);
        assert_eq!(board.state().portb(), 0xff);
    }

    #[test]
    fn peek_does_not_ack_irq_or_strobe_cartridge_hotspots() {
        let scheme = Scheme::Oss034M;
        let rom = [0xffu8, 0xcc, 0xaa, 0xf0]
            .into_iter()
            .flat_map(|byte| [byte; 4096])
            .collect();
        let cart = Cartridge::new(scheme, rom).unwrap();
        let mut board = board(Slot::Mounted(cart));
        write(&mut board, 0xd302, 5);
        board.pia_mut().set_controls(Side::A, false, true);
        let before = board.state();

        assert!(board.irq_asserted(false));
        assert_eq!(sample(&board, 0xd300).value, 0xff);
        assert!(board.irq_asserted(false));
        assert_eq!(sample(&board, 0xd501).driven, Driven::OPEN);
        assert_eq!(sample(&board, 0xa000).value, 0xaa);
        assert_eq!(board.state(), before);

        board.read(edge(0xd300), PINS, |_| Driven::OPEN);
        assert!(!board.irq_asserted(false));
        let before_hotspot = board.state();
        let cctl = board.read(edge(0xd501), PINS, |_| Driven::OPEN);
        assert_eq!(cctl.region, Region::Cartridge(Select::Control));
        assert_eq!(cctl.driven, Driven::OPEN);
        assert_eq!(board.state(), before_hotspot);
        assert_eq!(sample(&board, 0xa000).value, 0xcc);

        write(&mut board, 0xd508, 0);
        assert!(board.state().claims().rd5);
        board.publish_after_strobe();
        assert!(!board.state().claims().rd5);
        assert_eq!(board.decode(0xa000), Region::Ram(0xa000));
    }

    #[test]
    fn refresh_and_undriven_reads_use_main_bus_retention() {
        let mut board = board(Slot::Empty);
        write(&mut board, 0xd600, 0x73);
        assert_eq!(board.refresh_sample(), 0x73);
        let empty = board.read(edge(0xd500), PINS, |_| Driven::byte(0xff));
        assert_eq!(empty.driven, Driven::OPEN);
        assert_eq!(empty.value, 0x73);
        write(&mut board, 0x1000, 0xa5);
        let antic = board.read(edge(0x1000), PINS, |_| Driven::OPEN);
        assert_eq!(antic.driven, Driven::byte(0xa5));
        assert_eq!(board.refresh_sample(), 0xa5);
        assert_eq!(sample(&board, 0xd500).value, 0xa5);
        assert_eq!(sample(&board, 0xc000).value, 0xa0);
        let driven = board.read(edge(0xd2fe), PINS, |io| {
            assert_eq!(io, Io::Pokey(14));
            Driven {
                value: 0xf0,
                mask: 0xf0,
            }
        });
        assert_eq!(driven.value, 0xf5);
        assert_eq!(board.refresh_sample(), 0xf5);
        assert_eq!(sample(&board, 0xd100).value, 0xf5);
        let driven_ff = board.read(edge(0xd0ff), PINS, |_| Driven::byte(0xff));
        assert_eq!(driven_ff.driven, Driven::byte(0xff));
        assert_eq!(board.refresh_sample(), 0xff);
        assert_eq!(sample(&board, 0xd100).value, 0xff);
    }
}
