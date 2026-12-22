// SPDX-License-Identifier: MPL-2.0
//! Atari 8-bit motherboard bus and pin timing (ADR-0039 §§2–3, 5).
//!
//! 1. Select the transaction using the published PORTB and cartridge claims.
//!    Do the selected chip or cartridge strobe, then publish the new pins.
//! 2. A write drives all main-bus bits even when nothing accepts it. A read
//!    drives only the mask returned by the selected device. Refresh leaves
//!    both latches alone, as does a debugger peek.
//! 3. The 800 split-bus route covers $C000–CFFF, $D100–D3FF, $D500–FFFF,
//!    and cartridge selects. Its right slot and the arbitration between the
//!    two slots are in [`crate::early_board`].
//!
//! See the address map and board notes 1–5 in `top-machine-a8/src/lib.rs`.
//! The XE pull-up and PIA decay choices follow U-3301 and U-3303.

use top_cart::a8::{CartEdge, Claims, Driven, Slot, SlotConstraint};
use top_pia::{Pia, Samples, Side};
use top_state::{MemBlock, MemId, StateError, file::PowerOn, pod_struct};

use crate::{
    console::{ConsoleKey, ConsolePanel},
    controller::ControllerDevice,
    early_board::{self, RightSlot},
    keyboard::KeyboardConnector,
    mmu::{BusMaster, Io, Mmu, Region, RomImages},
    pia_wiring,
    profile::{BoardProfile, Boot, LaunchError, OpenBus, ResetCircuit},
    xegs::{self, MissingGameRom},
};

/// Latched bus data and published mapping pins. The live PIA and cartridge
/// can differ between a strobe and pin publication. Their state is kept by
/// the respective devices.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BoardState {
    main: u8,
    secondary: u8,
    portb: u8,
    rd4: bool,
    rd5: bool,
}

pod_struct!(BoardState {
    1 => main: u8,
    2 => secondary: u8,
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
    pub fn validate(self, profile: BoardProfile) -> Result<(), StateError> {
        if self.portb | pia_wiring::mapping_mask(profile) != 0xff {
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
    right: RightSlot,
}

impl Board {
    /// Build the motherboard before any vector read. Paths identify the
    /// physical board RAM block and PIA instance for indexed power-on fill.
    ///
    /// # Errors
    ///
    /// Refuses incompatible cartridge wiring or invalid resolved firmware.
    pub fn new(
        profile: BoardProfile,
        boot: Boot,
        rom: RomImages,
        primary: Slot,
        power: PowerOn,
        ram_id: MemId,
        pia_path: [u8; 4],
    ) -> Result<Self, LaunchError> {
        if let Slot::Mounted(cart) = &primary {
            let required = cart.scheme().geometry().slot;
            if required != SlotConstraint::Primary {
                return Err(LaunchError::WrongConnector {
                    model: profile.model(),
                    required,
                });
            }
        }
        let mmu = Mmu::new(profile, boot, rom, power, ram_id)?;
        let pia = Pia::new(pia_wiring::config(profile, pia_path, power));
        let claims = primary.claims();
        let seed_bus = |index| power.byte(ram_id.path, 2, u16::from(ram_id.key), index);
        Ok(Self {
            profile,
            state: BoardState {
                main: seed_bus(0),
                secondary: seed_bus(1),
                portb: 0xff,
                rd4: claims.rd4,
                rd5: claims.rd5,
            },
            mmu,
            pia,
            primary,
            right: RightSlot::default(),
        })
    }

    /// Fit the 800's right slot before any vector read.
    ///
    /// # Errors
    ///
    /// Refuses a cartridge this board or connector cannot take.
    pub fn mount_right(&mut self, slot: Slot) -> Result<(), LaunchError> {
        self.right = RightSlot::mount(self.profile, slot)?;
        self.publish_claims();
        Ok(())
    }

    #[must_use]
    pub const fn right(&self) -> &Slot {
        self.right.slot()
    }

    /// What the host should tell the player about this launch.
    #[must_use]
    pub const fn warning(&self) -> Option<MissingGameRom> {
        xegs::missing_game_rom(self.profile, self.mmu.has_game_image())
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
        state.validate(self.profile)?;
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
    pub fn decode(&self, master: BusMaster, address: u16) -> Region {
        self.mmu
            .decode(master, address, self.state.portb, self.state.claims())
    }

    /// Read on a real granted CPU or ANTIC slot. The callback services
    /// CTIA/GTIA, POKEY or ANTIC when selected. The caller publishes pins
    /// after the transaction, including CCTL reads with no byte driven.
    pub fn read(
        &mut self,
        master: BusMaster,
        edge: CartEdge,
        samples: Samples,
        read_io: impl FnOnce(Io) -> Driven,
    ) -> BusSample {
        let region = self.decode(master, edge.address);
        let driven = match region {
            Region::Io(Io::Pia(rs)) => Driven::byte(self.pia.read(rs, edge.time.edge, samples)),
            Region::Io(Io::Expansion) => Driven::OPEN,
            Region::Io(io) => read_io(io),
            Region::Cartridge(_) => {
                early_board::arbitrate(self.primary.read(edge), self.right.read(edge))
            }
            _ => self.mmu.peek(region),
        };
        let sample = self.resolve(edge.address, region, driven);
        if driven.mask != 0 {
            self.retain(edge.address, region, sample.value);
        }
        sample
    }

    /// Strobe a real CPU write. The data bus is driven even for a rejected
    /// write to firmware or an absent device. Pin publication is separate.
    pub fn write(&mut self, edge: CartEdge, value: u8, write_io: impl FnOnce(Io, u8)) -> Region {
        let region = self.decode(BusMaster::Cpu, edge.address);
        match region {
            Region::Io(Io::Pia(rs)) => self.pia.write(rs, edge.time.edge, value),
            Region::Io(Io::Expansion) => {}
            Region::Io(io) => write_io(io, value),
            Region::Cartridge(_) => {
                self.primary.write(edge, value);
                self.right.write(edge, value);
            }
            _ => self.mmu.write(region, value),
        }
        self.retain(edge.address, region, value);
        region
    }

    /// Inspect or supply a stalled CPU read for virtual DMA without
    /// acknowledging PIA IRQs, strobing hotspots or driving either bus.
    #[must_use]
    pub fn peek(
        &self,
        master: BusMaster,
        edge: CartEdge,
        samples: Samples,
        peek_io: impl FnOnce(Io) -> Driven,
    ) -> BusSample {
        let region = self.decode(master, edge.address);
        let driven = match region {
            Region::Io(Io::Pia(rs)) => Driven::byte(self.pia.peek(rs, edge.time.edge, samples)),
            Region::Io(Io::Expansion) => Driven::OPEN,
            Region::Io(io) => peek_io(io),
            Region::Cartridge(_) => early_board::arbitrate(
                self.primary.peek(edge.address),
                self.right.peek(edge.address),
            ),
            _ => self.mmu.peek(region),
        };
        self.resolve(edge.address, region, driven)
    }

    /// Publish once the strobe and its sample have completed. Read C2 with
    /// the PIA pin API and sample IRQ after the run loop settles SIO.
    pub fn publish_after_strobe(&mut self) {
        self.state.portb = pia_wiring::mapping_levels(self.profile, self.pia.port(Side::B));
        self.publish_claims();
    }

    /// RD4 and RD5 as the connectors drive them now.
    fn publish_claims(&mut self) {
        let left = self.primary.claims();
        self.state.rd4 = left.rd4 || self.right.claims().rd4;
        self.state.rd5 = left.rd5;
    }

    /// Board-facing part of a button reset. For RNMI the caller schedules
    /// the ANTIC edge. For hardware reset it also resets CPU and ANTIC.
    pub fn reset_button(&mut self, tick: u64) -> ResetCircuit {
        let circuit = self.profile.reset_circuit();
        if circuit == ResetCircuit::HardwareReset {
            self.pia.reset(tick);
            self.publish_after_strobe();
        }
        circuit
    }

    /// Active-low GTIA trigger levels, with the late-board pin reuse.
    #[must_use]
    pub fn trigger_levels(
        &self,
        ports: [ControllerDevice; 4],
        keyboard: KeyboardConnector,
    ) -> [bool; 4] {
        let mut pins = ports.map(ControllerDevice::trigger_level);
        if self.profile.has_mmu() {
            [pins[2], pins[3]] = xegs::sense_levels(self.profile, keyboard, self.state.rd5);
        }
        pins
    }

    /// Combine the asserted active-low PIA and POKEY interrupt outputs.
    #[must_use]
    pub const fn irq_asserted(&self, pokey: bool) -> bool {
        pokey || self.pia.irq(Side::A) || self.pia.irq(Side::B)
    }

    /// With every select suppressed, refresh only samples the main bus.
    #[must_use]
    pub fn refresh_sample(&self) -> u8 {
        match self.profile.open_bus() {
            OpenBus::PullUps => 0xff,
            OpenBus::Main | OpenBus::Split800 => self.state.main,
        }
    }

    fn resolve(&self, address: u16, region: Region, driven: Driven) -> BusSample {
        let idle = if self.uses_secondary_bus(address, region) {
            self.state.secondary
        } else {
            self.refresh_sample()
        };
        let value = (driven.value & driven.mask) | (idle & !driven.mask);
        BusSample {
            region,
            driven,
            value,
        }
    }

    fn retain(&mut self, address: u16, region: Region, value: u8) {
        self.state.main = value;
        if self.uses_secondary_bus(address, region) {
            self.state.secondary = value;
        }
    }

    fn uses_secondary_bus(&self, address: u16, region: Region) -> bool {
        self.profile.open_bus() == OpenBus::Split800 && early_board::on_io_bus(address, region)
    }
}

/// Drive the firmware's startup choice through the console contacts. The
/// run loop owns when the boot hold is released. XEGS reverses Select's
/// BASIC/game sense when the panel is detached.
pub fn apply_boot_inputs(
    profile: BoardProfile,
    boot: Boot,
    keyboard: KeyboardConnector,
    panel: &mut ConsolePanel,
) {
    if profile.has_mmu() {
        panel.set_key(ConsoleKey::Option, boot == Boot::BasicOff);
    }
    if profile.has_game_rom() && boot != Boot::BasicOff {
        panel.set_key(ConsoleKey::Select, xegs::select_held(boot, keyboard));
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use super::*;
    use crate::profile::{Model, VideoStandard};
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

    fn board(model: Model, primary: Slot) -> Board {
        let profile = BoardProfile::new(model, VideoStandard::Ntsc, None).unwrap();
        let rom = RomImages {
            os: Some(vec![0xa0; if profile.has_mmu() { 0x4000 } else { 0x2800 }].into()),
            basic: profile.has_mmu().then(|| vec![0xba; 0x2000].into()),
            game: profile.has_game_rom().then(|| vec![0x6a; 0x2000].into()),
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

    fn sample(board: &Board, master: BusMaster, address: u16) -> BusSample {
        board.peek(master, edge(address), PINS, |io| {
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
    fn portb_changes_only_the_access_after_publication() {
        let mut board = board(Model::Atari800Xl, Slot::Empty);
        write(&mut board, 0xd303, 4);
        write(&mut board, 0xd301, 0); // ORB low, DDR still input.
        board.publish_after_strobe();
        assert_eq!(board.state().portb(), 0xff);

        write(&mut board, 0xd303, 0);
        write(&mut board, 0xd301, 1); // Drive OS enable low.
        assert_eq!(board.pia().port(Side::B).mask, 1);
        assert_eq!(board.state().portb(), 0xff);
        for master in [BusMaster::Cpu, BusMaster::Antic] {
            assert_eq!(board.decode(master, 0xfffc), Region::Os(0x3ffc));
        }
        board.publish_after_strobe();
        assert_eq!(board.state().portb(), 0xfe);
        for master in [BusMaster::Cpu, BusMaster::Antic] {
            assert_eq!(board.decode(master, 0xfffc), Region::Ram(0xfffc));
        }

        write(&mut board, 0xd303, 4);
        write(&mut board, 0xd301, 1); // Drive OS enable high through ORB.
        assert_eq!(board.decode(BusMaster::Cpu, 0xfffc), Region::Ram(0xfffc));
        board.publish_after_strobe();
        assert_eq!(board.decode(BusMaster::Cpu, 0xfffc), Region::Os(0x3ffc));
    }

    #[test]
    fn writes_through_selected_firmware_leave_underlying_ram_intact() {
        let mut board = board(Model::Xegs, Slot::Empty);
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
            assert_eq!(sample(&board, BusMaster::Cpu, address).value, value);
        }
        set_portb(&mut board, 0x3f); // Game replaces BASIC.
        write(&mut board, 0xa000, 0x45);
        assert_eq!(sample(&board, BusMaster::Antic, 0xa000).value, 0x6a);
        set_portb(&mut board, 0xfe);
        for address in [0x5000, 0xa000, 0xc000, 0xd800] {
            assert_eq!(sample(&board, BusMaster::Antic, address).value, 0x37);
        }
    }

    #[test]
    fn extended_banks_have_disjoint_storage_and_split_enables() {
        let mut board = board(Model::Atari130Xe, Slot::Empty);
        write(&mut board, 0x5000, 0x11);
        for (selector, value) in [(0x0c, 0x20), (8, 0x21), (4, 0x22), (0, 0x23)] {
            set_portb(&mut board, 0xc3 | selector | 0x20); // CPU only.
            write(&mut board, 0x5000, value);
            assert_eq!(sample(&board, BusMaster::Cpu, 0x5000).value, value);
            assert_eq!(sample(&board, BusMaster::Antic, 0x5000).value, 0x11);
        }
        for (selector, value) in [(0x0c, 0x20), (8, 0x21), (4, 0x22), (0, 0x23)] {
            set_portb(&mut board, 0xc3 | selector | 0x10); // ANTIC only.
            assert_eq!(sample(&board, BusMaster::Cpu, 0x5000).value, 0x11);
            assert_eq!(sample(&board, BusMaster::Antic, 0x5000).value, value);
            set_portb(&mut board, 0x43 | selector); // Self-test over both.
            write(&mut board, 0x5000, 0x45);
            assert_eq!(sample(&board, BusMaster::Cpu, 0x5000).value, 0xa0);
            assert_eq!(sample(&board, BusMaster::Antic, 0x5000).value, 0xa0);
            set_portb(&mut board, 0xc3 | selector); // Both masters use the same bank.
            assert_eq!(sample(&board, BusMaster::Cpu, 0x5000).value, value);
            assert_eq!(sample(&board, BusMaster::Antic, 0x5000).value, value);
        }
    }

    #[test]
    fn reset_releases_mapping_and_c2_without_touching_ram_or_bus_history() {
        let mut board = board(Model::Atari130Xe, Slot::Empty);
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
        assert_eq!(sample(&board, BusMaster::Cpu, 0xfffc).value, 0xa0);
        assert_eq!(sample(&board, BusMaster::Cpu, 0x2000).value, 0x7d);
        assert_eq!(board.refresh_sample(), 0x30);

        let mut early = self::board(Model::Atari800, Slot::Empty);
        write(&mut early, 0xd303, 0x30);
        let before = early.state();
        assert_eq!(early.reset_button(180), ResetCircuit::AnticRnmi);
        assert_eq!(early.state(), before);
        assert_eq!(early.pia().c2(Side::B), C2Drive::Low);
    }

    #[test]
    fn unused_pb_input_decays_without_changing_map() {
        let mut board = board(Model::Atari130Xe, Slot::Empty);
        set_portb(&mut board, 0xff);
        write(&mut board, 0xd303, 0);
        write(&mut board, 0xd301, 0);
        write(&mut board, 0xd303, 4);
        board.publish_after_strobe();
        let before = sample(&board, BusMaster::Cpu, 0xd301);
        let late = board.peek(
            BusMaster::Cpu,
            CartEdge {
                time: Time::md(80_000_000),
                address: 0xd301,
            },
            PINS,
            |_| Driven::OPEN,
        );
        assert_eq!(before.value, 0xff);
        assert_eq!(late.value, 0xbf);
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
        let mut board = board(Model::Atari65Xe, Slot::Mounted(cart));
        write(&mut board, 0xd302, 5);
        board.pia_mut().set_controls(Side::A, false, true);
        let before = board.state();

        assert!(board.irq_asserted(false));
        assert_eq!(sample(&board, BusMaster::Cpu, 0xd300).value, 0xff);
        assert!(board.irq_asserted(false));
        assert_eq!(
            sample(&board, BusMaster::Antic, 0xd501).driven,
            Driven::OPEN
        );
        assert_eq!(sample(&board, BusMaster::Cpu, 0xa000).value, 0xaa);
        assert_eq!(board.state(), before);

        board.read(BusMaster::Cpu, edge(0xd300), PINS, |_| Driven::OPEN);
        assert!(!board.irq_asserted(false));
        let before_hotspot = board.state();
        let cctl = board.read(BusMaster::Antic, edge(0xd501), PINS, |_| Driven::OPEN);
        assert_eq!(cctl.region, Region::Cartridge(Select::Control));
        assert_eq!(cctl.driven, Driven::OPEN);
        assert_eq!(board.state(), before_hotspot);
        assert_eq!(sample(&board, BusMaster::Cpu, 0xa000).value, 0xcc);

        write(&mut board, 0xd508, 0);
        assert!(board.state().claims().rd5);
        board.publish_after_strobe();
        assert!(!board.state().claims().rd5);
        assert_eq!(board.decode(BusMaster::Cpu, 0xa000), Region::Ram(0xa000));
    }

    #[test]
    fn refresh_and_undriven_reads_use_profile_retention() {
        for (model, expected) in [
            (Model::Atari400, 0x73),
            (Model::Atari600Xl, 0xff),
            (Model::Atari800Xl, 0xff),
            (Model::Atari65Xe, 0x73),
            (Model::Atari800Xe, 0x73),
            (Model::Atari130Xe, 0x73),
            (Model::Xegs, 0x73),
        ] {
            let mut board = board(model, Slot::Empty);
            write(&mut board, 0xd600, 0x73);
            assert_eq!(board.refresh_sample(), expected);
            let empty = board.read(BusMaster::Cpu, edge(0xd500), PINS, |_| Driven::byte(0xff));
            assert_eq!(empty.driven, Driven::OPEN);
            assert_eq!(empty.value, expected);
        }
        let mut board = board(Model::Atari800, Slot::Empty);
        write(&mut board, 0xd100, 0x53);
        write(&mut board, 0x1000, 0xa5);
        let antic = board.read(BusMaster::Antic, edge(0x1000), PINS, |_| Driven::OPEN);
        assert_eq!(antic.driven, Driven::byte(0xa5));
        assert_eq!(board.refresh_sample(), 0xa5);
        assert_eq!(sample(&board, BusMaster::Cpu, 0xd500).value, 0x53);
        assert_eq!(sample(&board, BusMaster::Antic, 0xc000).value, 0x53);
        let driven = board.read(BusMaster::Cpu, edge(0xd2fe), PINS, |io| {
            assert_eq!(io, Io::Pokey(14));
            Driven {
                value: 0xf0,
                mask: 0xf0,
            }
        });
        assert_eq!(driven.value, 0xf3);
        assert_eq!(board.refresh_sample(), 0xf3);
        assert_eq!(sample(&board, BusMaster::Cpu, 0xd100).value, 0xf3);
        let driven_ff = board.read(BusMaster::Cpu, edge(0xd0ff), PINS, |_| Driven::byte(0xff));
        assert_eq!(driven_ff.driven, Driven::byte(0xff));
        assert_eq!(board.refresh_sample(), 0xff);
        assert_eq!(sample(&board, BusMaster::Cpu, 0xd100).value, 0xf3);
    }
}
