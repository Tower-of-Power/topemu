// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS motherboard assembly. The board owns the address map and the
//! distinction between retained bus data and the byte sampled by ANTIC.

use core::num::NonZeroU32;

use top_6502::{Cpu, Direction, Registers, Sally};
use top_a8::{
    board::{Board, apply_boot_inputs},
    console::ConsolePanel,
    controller::ControllerDevice,
    keyboard::KeyboardConnector,
    mmu::Io,
    pia_wiring,
};
use top_antic::{Antic, Beam, SLOTS_PER_LINE, Timing};
use top_cart::a8::{CartEdge, Driven, Resolution, Slot};
use top_core::{Resource, ResourceTable};
use top_gtia::{Gtia, Standard, Variant};
use top_pokey::Pokey;
use top_state::{MemId, file::PowerOn, xxh64};
use top_time::Time;

use crate::{
    BoardProfile, Boot, BusSample, LaunchError, MissingGameRom, Parameters, Region, RomImages,
    VideoStandard,
    cartridge::CartIdentity,
    controllers::{Controllers, pot_inputs},
    input::Inputs,
    state::{BusCycle, OutputState},
};

pub(super) const BOARD_PATH: [u8; 4] = [0; 4];
pub(super) const CPU_PATH: [u8; 4] = [1, 0, 0, 0];
pub(super) const PIA_PATH: [u8; 4] = [5, 0, 0, 0];
pub(super) const RAM: MemId = MemId {
    path: BOARD_PATH,
    key: 1,
};
pub(super) const COLOUR_TICKS: u64 = 45;
pub(super) const SLOT_TICKS: u64 = 2 * COLOUR_TICKS;
pub(super) const LINE_TICKS: u64 = SLOTS_PER_LINE as u64 * SLOT_TICKS;
pub(super) const MAX_CUT: u64 = u64::MAX - SLOT_TICKS;

static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        xxh64(seed, b"A8PC SALLY/ANTIC/GTIA/POKEY/PIA, tie revision 1")
    });

/// Cold configuration after profile and firmware selection.
#[derive(Clone, Copy, Debug, Default)]
pub struct Config {
    pub profile: BoardProfile,
    pub boot: Boot,
    pub power: PowerOn,
}

/// The Atari XEGS motherboard, its chips and their physical connections.
pub struct Machine {
    pub(super) params: Parameters,
    pub(super) board: Board,
    pub(super) cpu: Cpu<Sally>,
    pub(super) antic: Antic,
    pub(super) gtia: Gtia,
    pub(super) pokey: Pokey,
    pub(super) bus: BusCycle,
    pub(super) console: ConsolePanel,
    pub(super) keyboard: KeyboardConnector,
    /// The devices of `controllers`, kept for the pin reads.
    pub(super) ports: [ControllerDevice; 2],
    pub(super) controllers: Controllers,
    pub(super) inputs: Inputs,
    pub(super) output: OutputState,
    // Both phases of a strobe run at the same tick. This flag is clear at
    // every exclusive cut, including cuts between the two slot edges.
    pub(super) publish_pins: bool,
    /// Next light gun deadline, or `u64::MAX`. `schedule_guns` derives it
    /// from the controllers and the beam.
    pub(super) gun_edge: u64,
}

impl Machine {
    /// Assemble the motherboard with normalized firmware slices and drive the
    /// boot contacts before SALLY begins its reset sequence. The content layer
    /// resolves firmware identity before calling this constructor.
    ///
    /// # Errors
    ///
    /// Refuses missing or wrong-size firmware for the selected boot.
    pub fn new(config: Config, rom: RomImages) -> Result<Self, LaunchError> {
        Self::with_slot(config, rom, CartIdentity::default(), Slot::Empty)
    }

    /// Assemble the XEGS with a resolved cartridge in its primary slot.
    ///
    /// # Errors
    /// Refuses incompatible firmware or a payload with the wrong mapper geometry.
    pub fn with_cartridge(
        config: Config,
        rom: RomImages,
        cartridge: &Resolution<'_>,
    ) -> Result<Self, LaunchError> {
        let (identity, slot) = CartIdentity::mount(cartridge)?;
        Self::with_slot(config, rom, identity, slot)
    }

    fn with_slot(
        config: Config,
        rom: RomImages,
        cartridge: CartIdentity,
        slot: Slot,
    ) -> Result<Self, LaunchError> {
        let profile = config.profile;
        let params = Parameters::new(config, &rom, cartridge);
        let board = Board::new(profile, config.boot, rom, slot, config.power, RAM, PIA_PATH)?;
        let scalar = |offset| config.power.byte(CPU_PATH, 2, 1, offset);
        let mut cpu = Cpu::new(Registers {
            pc: u16::from_le_bytes([scalar(0), scalar(1)]),
            a: scalar(2),
            x: scalar(3),
            y: scalar(4),
            s: scalar(5),
            p: scalar(6),
        });
        cpu.reset(true);
        cpu.reset(false);

        let mut machine = Self {
            params,
            cpu,
            antic: Antic::new(antic_timing(profile.video())),
            gtia: Gtia::power_on(gtia_config(profile.video())),
            pokey: Pokey::new(),
            bus: BusCycle::cold(board.refresh_sample()),
            board,
            console: ConsolePanel::default(),
            keyboard: KeyboardConnector::default(),
            ports: Controllers::COLD.devices(),
            controllers: Controllers::COLD,
            inputs: Inputs::COLD,
            output: OutputState::COLD,
            publish_pins: false,
            gun_edge: u64::MAX,
        };
        apply_boot_inputs(config.boot, machine.keyboard, &mut machine.console);
        // The XEGS starts with the CONSOL latch clear (GTIA note 31).
        let _ = machine.gtia.write(0, 0x1f, 0);
        machine.publish_console();
        machine.publish_triggers();
        machine.drive_pots();
        machine.pokey.set_serial_inputs(true, true);
        Ok(machine)
    }

    pub(super) fn cold_boot(&self) -> Result<Self, LaunchError> {
        let mut slot = self.board.primary().clone();
        if let Slot::Mounted(cartridge) = &mut slot {
            cartridge.reset();
        }
        Self::with_slot(
            self.params.config(),
            self.board.rom_images().clone(),
            self.params.cartridge(),
            slot,
        )
    }

    /// The one static Exact resource table for this serial bus.
    #[must_use]
    pub const fn resource_table() -> &'static ResourceTable {
        &TABLE
    }

    /// Resolved physical motherboard, RAM and clock profile.
    #[must_use]
    pub const fn profile(&self) -> BoardProfile {
        self.board.profile()
    }

    /// The SALLY register file at the retained cut.
    #[must_use]
    pub fn cpu_registers(&self) -> Registers {
        self.cpu.registers()
    }

    /// The slot currently offered by ANTIC.
    #[must_use]
    pub const fn beam(&self) -> Beam {
        self.antic.beam()
    }

    /// Inspect the map shared by SALLY and ANTIC at a local tick. A peek never
    /// acknowledges a PIA flag, strobes a mapper or changes bus retention.
    #[must_use]
    pub fn peek(&self, at: u64, address: u16) -> BusSample {
        self.board.peek_with_pia(
            CartEdge {
                time: Time::md(at),
                address,
            },
            || pia_wiring::samples(self.ports),
            |io| read_chip(&self.gtia, &self.pokey, &self.antic, io),
        )
    }

    /// Missing built-in game firmware when a different boot was requested.
    #[must_use]
    pub const fn warning(&self) -> Option<MissingGameRom> {
        self.board.warning()
    }

    /// The bytes ANTIC has fetched for the current text or bitmap line.
    #[must_use]
    pub const fn line_buffer(&self) -> &[u8; 48] {
        self.antic.line_buffer()
    }

    pub(super) fn publish_console(&mut self) {
        self.gtia
            .set_console_inputs(self.console.consol_levels() | 8);
    }

    pub(super) fn publish_triggers(&mut self) {
        let mut levels = 0;
        for (port, level) in self
            .board
            .trigger_levels(self.ports, self.keyboard)
            .into_iter()
            .enumerate()
        {
            levels |= u8::from(level) << port;
        }
        self.gtia.set_triggers(levels);
    }

    pub(super) fn drive_pots(&mut self) {
        self.pokey.set_pot_inputs(pot_inputs(self.ports));
    }

    #[inline]
    pub(super) fn read_bus(&mut self, at: u64, selected: Region, address: u16) -> u8 {
        let edge = CartEdge {
            time: Time::md(at),
            address,
        };
        self.board
            .read_selected(
                edge,
                selected,
                || pia_wiring::samples(self.ports),
                |io| read_chip(&self.gtia, &self.pokey, &self.antic, io),
            )
            .value
    }

    #[inline]
    pub(super) fn cpu_transfer(
        &mut self,
        at: u64,
        selected: Region,
        address: u16,
        direction: Direction,
    ) -> u8 {
        let value = match direction {
            Direction::Read => self.read_bus(at, selected, address),
            Direction::Write(value) => {
                let edge = CartEdge {
                    time: Time::md(at),
                    address,
                };
                self.board
                    .write_selected(edge, selected, value, |io, byte| match io {
                        Io::Gtia(reg) => {
                            let cycle = self.antic.beam().cycle;
                            if let Some(latch) = self.gtia.write(cycle, u16::from(reg), byte) {
                                self.output.audio.set_speaker(latch & 8 != 0);
                            }
                        }
                        Io::Pokey(reg) => self.pokey.write(reg, byte),
                        Io::Antic(reg) => self.antic.write(u16::from(reg), byte),
                        Io::Pia(_) | Io::Expansion => {}
                    });
                value
            }
        };
        self.publish_pins |= changes_pins(selected);
        self.bus.shared = value;
        value
    }

    pub(super) fn publish_mapping(&mut self) {
        self.board.publish_after_strobe();
        self.publish_triggers();
    }
}

#[inline]
fn read_chip(gtia: &Gtia, pokey: &Pokey, antic: &Antic, io: Io) -> Driven {
    match io {
        Io::Gtia(reg) => Driven::byte(gtia.read(u16::from(reg))),
        Io::Pokey(reg) => Driven::byte(pokey.read(reg)),
        Io::Antic(reg) => Driven::byte(antic.read(u16::from(reg))),
        Io::Pia(_) | Io::Expansion => Driven::OPEN,
    }
}

#[inline]
pub(super) const fn changes_pins(region: Region) -> bool {
    matches!(region, Region::Io(Io::Pia(_)) | Region::Cartridge(_))
}

pub(super) const fn grid(standard: VideoStandard) -> NonZeroU32 {
    match standard {
        VideoStandard::Ntsc => NonZeroU32::new(161_079_525).unwrap(),
        VideoStandard::Pal => NonZeroU32::new(159_610_272).unwrap(),
    }
}

pub(super) const fn previous(beam: Beam, standard: VideoStandard) -> Beam {
    if beam.cycle != 0 {
        Beam {
            line: beam.line,
            cycle: beam.cycle - 1,
        }
    } else {
        let line = if beam.line == 0 {
            match standard {
                VideoStandard::Ntsc => 261,
                VideoStandard::Pal => 311,
            }
        } else {
            beam.line - 1
        };
        Beam {
            line,
            cycle: SLOTS_PER_LINE - 1,
        }
    }
}

pub(super) const fn antic_timing(standard: VideoStandard) -> Timing {
    match standard {
        VideoStandard::Ntsc => Timing::ntsc(251..254),
        VideoStandard::Pal => Timing::pal(275..278),
    }
}

pub(super) const fn gtia_config(standard: VideoStandard) -> top_gtia::Config {
    top_gtia::Config {
        variant: Variant::Gtia,
        standard: match standard {
            VideoStandard::Ntsc => Standard::Ntsc,
            VideoStandard::Pal => Standard::Pal,
        },
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::vec;
    use core::num::NonZeroU64;
    use top_core::atari8_bus::Board as _;
    use top_state::{Slot as StateSlot, Synced, load, save};

    use super::*;

    fn fixture(boot: Boot) -> Machine {
        let config = Config {
            boot,
            ..Config::default()
        };
        let mut os = vec![0x11; 0x4000];
        os[0x1000..0x1800].fill(0x22);
        os[0x1800..].fill(0x33);
        os[0x3ffc..0x3ffe].copy_from_slice(&0xd800_u16.to_le_bytes());
        Machine::new(
            config,
            RomImages {
                os: Some(os.into()),
                basic: Some(vec![0x44; 0x2000].into()),
                game: Some(vec![0x77; 0x2000].into()),
            },
        )
        .unwrap()
    }

    fn write(machine: &mut Machine, address: u16, value: u8) {
        machine.board.write(
            CartEdge {
                time: Time::md(45),
                address,
            },
            value,
            |io, _| panic!("unexpected chip write {io:?}"),
        );
        machine.board.publish_after_strobe();
    }

    fn portb(machine: &mut Machine, value: u8) {
        write(machine, 0xd303, 0);
        write(machine, 0xd301, 0xff);
        write(machine, 0xd303, 4);
        write(machine, 0xd301, value);
    }

    fn peek(machine: &Machine, address: u16) -> u8 {
        machine.peek(90, address).value
    }

    #[test]
    fn arbiter_pages_match_full_decode_including_consol_mirrors() {
        let machine = fixture(Boot::BasicOff);
        for address in 0..=u16::MAX {
            let region = machine.board.decode(address);
            let gtia = matches!(region, Region::Io(Io::Gtia(_)));
            let pokey = matches!(region, Region::Io(Io::Pokey(_)));
            let consol = region == Region::Io(Io::Gtia(0x1f));
            let page = machine.antic_select(address);
            assert_eq!(Machine::is_gtia(page), gtia);
            assert_eq!(Machine::is_pokey(page), pokey);
            for direction in [Direction::Read, Direction::Write(0)] {
                assert_eq!(machine.cpu_select(address, direction), page);
                assert_eq!(
                    Machine::needs_eager_audio(page, address, direction),
                    pokey || (consol && direction != Direction::Read)
                );
            }
        }
    }

    #[test]
    fn xegs_boot_pins_and_portb_matrix() {
        let mut machine = fixture(Boot::BasicOff);
        for (address, value) in [
            (0xfffc, 0),
            (0xfffd, 0xd8),
            (0x033d, 0),
            (0xd01f, 0x0b), // Option held.
            (0xd012, 0),    // Keyboard detached.
            (0xd013, 0),    // Empty cartridge slot.
            (0xd014, 0x0f),
            (0xd40f, 0x7f),
        ] {
            assert_eq!(peek(&machine, address), value);
        }
        assert_eq!(peek(&fixture(Boot::Game), 0xd01f), 0x0f);
        assert_eq!(peek(&fixture(Boot::Basic), 0xd01f), 0x0d);

        portb(&mut machine, 0xfe);
        let addresses = [0x5000, 0xa000, 0xc000, 0xd800];
        for address in addresses {
            write(&mut machine, address, 0x55);
        }
        // Exercise all combinations of OS, BASIC, game and self-test selects,
        // with RAM sentinels behind every mapped ROM window.
        for flags in 0..16_u8 {
            let os = flags & 1 != 0;
            let basic = flags & 2 != 0;
            let game = flags & 4 != 0;
            let self_test = flags & 8 != 0;
            let pins = 0xff
                ^ u8::from(!os)
                ^ (u8::from(basic) << 1)
                ^ (u8::from(game) << 6)
                ^ (u8::from(self_test) << 7);
            portb(&mut machine, pins);
            let expected = [
                if os && self_test { 0x22 } else { 0x55 },
                if basic {
                    0x44
                } else if game {
                    0x77
                } else {
                    0x55
                },
                if os { 0x11 } else { 0x55 },
                if os { 0x33 } else { 0x55 },
            ];
            assert_eq!(addresses.map(|address| peek(&machine, address)), expected);
            for (address, value) in addresses.into_iter().zip(expected) {
                if value != 0x55 {
                    write(&mut machine, address, 0x66);
                    assert_eq!(peek(&machine, address), value);
                }
            }
        }
        portb(&mut machine, 0xfe);
        assert_eq!(addresses.map(|address| peek(&machine, address)), [0x55; 4]);
    }

    #[test]
    fn cold_slot_restores_ram_and_published_portb() {
        let machine = fixture(Boot::BasicOff);
        let identity = machine.identity();
        let mut synced = Synced::new(machine, NonZeroU64::MIN, &identity).unwrap();
        synced.set_cut(Time::md(0));
        let mut slot = StateSlot::new(&synced, synced.sys.scalars());
        let original = peek(&synced.sys, 0x4000);
        save(&mut synced, &mut slot).unwrap();

        write(&mut synced.sys, 0x4000, original ^ 0xff);
        portb(&mut synced.sys, 0xfe);
        assert_ne!(peek(&synced.sys, 0x4000), original);

        load(&mut synced, &mut slot).unwrap();
        assert_eq!(peek(&synced.sys, 0x4000), original);
        assert_eq!(peek(&synced.sys, 0xc000), 0x11);
    }
}
