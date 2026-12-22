// SPDX-License-Identifier: MPL-2.0
//! XL/XE motherboard assembly. The board owns the address map and the
//! distinction between retained bus data and the byte sampled by ANTIC.

use top_6502::{Cpu, Registers, Sally};
use top_a8::{
    board::{Board, apply_boot_inputs},
    console::ConsolePanel,
    controller::{ControllerDevice, PotDrive},
    drive::DiskShelf,
    early_board::{PotLine, pot_lines},
    keyboard::{KeyboardConnector, KeyboardMatrix},
    mmu::Io,
    pia_wiring,
    sio_port::SioPort,
};
use top_antic::{Antic, Timing};
use top_cart::a8::{CartEdge, Driven, Slot};
use top_core::{Resource, ResourceTable};
use top_gtia::{Gtia, Standard, Variant};
use top_pokey::{Pokey, PotInput};
use top_state::{MemId, file::PowerOn, xxh64};
use top_time::Time;

use crate::{
    BoardProfile, Boot, BusMaster, BusSample, LaunchError, Model, Parameters, RomImages,
    VideoStandard, state::BusCycle,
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

/// The XL/XE motherboard, its chips and their physical connections.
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
    pub(super) ports: [ControllerDevice; 4],
    pub(super) sio: SioPort,
}

impl Machine {
    /// Assemble the motherboard with normalized firmware slices and drive the
    /// boot contacts before SALLY begins its reset sequence. The content layer
    /// resolves firmware identity before calling this constructor.
    ///
    /// # Errors
    ///
    /// Refuses unimplemented board models or RAM upgrades, and absent or
    /// incompatible firmware for the selected boot.
    pub fn new(config: Config, rom: RomImages) -> Result<Self, LaunchError> {
        let profile = config.profile;
        match profile.model() {
            Model::Atari800Xl | Model::Atari65Xe | Model::Atari800Xe | Model::Atari130Xe => {}
            _ => return Err(LaunchError::UnsupportedModel),
        }
        if profile.expansion().is_some() {
            return Err(LaunchError::InvalidRamProfile {
                model: profile.model(),
                kib: profile.ram_kib(),
            });
        }

        let params = Parameters::new(config, &rom);
        let board = Board::new(
            profile,
            config.boot,
            rom,
            Slot::Empty,
            config.power,
            RAM,
            PIA_PATH,
        )?;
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
            keyboard: KeyboardConnector::Fixed(KeyboardMatrix::default()),
            ports: [ControllerDevice::Empty; 4],
            sio: SioPort::new(DiskShelf::default()),
        };
        apply_boot_inputs(profile, config.boot, machine.keyboard, &mut machine.console);
        // The computer starts with the CONSOL latch clear (GTIA note 31).
        let _ = machine.gtia.write(0, 0x1f, 0);
        machine
            .gtia
            .set_console_inputs(machine.console.consol_levels() | 8);
        machine.publish_triggers();
        machine.drive_pots();
        machine.pokey.set_serial_inputs(machine.sio.data_in(), true);
        Ok(machine)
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

    /// Inspect the given CPU or ANTIC view at a local tick. The peek never
    /// acknowledges a PIA flag, strobes a mapper or changes bus retention.
    #[must_use]
    pub fn peek(&self, master: BusMaster, at: u64, address: u16) -> BusSample {
        self.board.peek(
            master,
            CartEdge {
                time: Time::md(at),
                address,
            },
            pia_wiring::samples(self.profile(), self.ports),
            |io| self.peek_chip(io),
        )
    }

    fn peek_chip(&self, io: Io) -> Driven {
        match io {
            Io::Gtia(reg) => Driven::byte(self.gtia.read(u16::from(reg))),
            Io::Pokey(reg) => Driven::byte(self.pokey.read(reg)),
            Io::Antic(reg) => Driven::byte(self.antic.read(u16::from(reg))),
            Io::Pia(_) | Io::Expansion => Driven::OPEN,
        }
    }

    fn publish_triggers(&mut self) {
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

    fn drive_pots(&mut self) {
        let inputs = pot_lines(self.profile(), self.ports).map(|line| match line {
            PotLine::Grounded => PotInput::Grounded,
            PotLine::Jack(PotDrive::Open) => PotInput::Open,
            PotLine::Jack(PotDrive::Position(position)) => PotInput::from_position(position),
        });
        self.pokey.set_pot_inputs(inputs);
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
    use top_state::{Slot as StateSlot, Synced, load, save};

    use super::*;

    fn fixture(model: Model, boot: Boot) -> Machine {
        let config = Config {
            profile: BoardProfile::new(model, VideoStandard::Ntsc, None).unwrap(),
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
                game: None,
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

    fn views(machine: &Machine, address: u16) -> [u8; 2] {
        [BusMaster::Cpu, BusMaster::Antic].map(|master| machine.peek(master, 90, address).value)
    }

    #[test]
    fn stock_xl_xe_boot_pins_and_overlays() {
        for model in [
            Model::Atari800Xl,
            Model::Atari65Xe,
            Model::Atari800Xe,
            Model::Atari130Xe,
        ] {
            let mut machine = fixture(model, Boot::BasicOff);
            assert_eq!(views(&machine, 0xfffc), [0; 2]);
            assert_eq!(views(&machine, 0xfffd), [0xd8; 2]);
            assert_eq!(views(&machine, 0x033d), [0; 2]);
            assert_eq!(views(&machine, 0xd01f), [0x0b; 2]); // Boot Option is held.
            assert_eq!(views(&machine, 0xd013), [0; 2]); // Empty cart does not claim RD5.
            assert_eq!(views(&machine, 0xd014), [0x0f; 2]);
            assert_eq!(views(&machine, 0xd40f), [0x7f; 2]);

            portb(&mut machine, 0xfe);
            for address in [0x5000, 0xa000, 0xc000, 0xd800] {
                write(&mut machine, address, 0x55);
            }
            portb(&mut machine, 0x7d); // OS, BASIC and self-test on, neither master extended.
            for (address, expected) in [
                (0x5000, 0x22),
                (0xa000, 0x44),
                (0xc000, 0x11),
                (0xd800, 0x33),
            ] {
                assert_eq!(views(&machine, address), [expected; 2]);
                write(&mut machine, address, 0x66);
            }
            portb(&mut machine, 0x7e); // OS off suppresses self-test even with PB7 low.
            for address in [0x5000, 0xa000, 0xc000, 0xd800] {
                assert_eq!(views(&machine, address), [0x55; 2]);
            }
        }
    }

    #[test]
    fn xe_130_banks_use_one_selector_and_independent_enables() {
        let mut machine = fixture(Model::Atari130Xe, Boot::Basic);
        write(&mut machine, 0x4000, 0xa0);
        write(&mut machine, 0x7fff, 0xb0);
        for bank in 0..4 {
            let selector = (!bank & 3) << 2;
            portb(&mut machine, 0xe3 | selector); // CPU only.
            write(&mut machine, 0x4000, 0xa1 + bank);
            write(&mut machine, 0x7fff, 0xb1 + bank);
        }
        for bank in 0..4 {
            let selector = (!bank & 3) << 2;
            for (enable, cpu, antic) in [
                (0x30, 0, 0),
                (0x20, bank + 1, 0),
                (0x10, 0, bank + 1),
                (0x00, bank + 1, bank + 1),
            ] {
                portb(&mut machine, 0xc3 | selector | enable);
                assert_eq!(views(&machine, 0x4000), [0xa0 + cpu, 0xa0 + antic]);
                assert_eq!(views(&machine, 0x7fff), [0xb0 + cpu, 0xb0 + antic]);
            }
        }
    }

    #[test]
    fn cold_slot_restores_ram_and_published_portb() {
        let machine = fixture(Model::Atari130Xe, Boot::BasicOff);
        let identity = machine.identity();
        let mut synced = Synced::new(machine, NonZeroU64::MIN, &identity).unwrap();
        synced.set_cut(Time::md(0));
        let mut slot = StateSlot::new(&synced, synced.sys.scalars());
        let original = views(&synced.sys, 0x4000);
        save(&mut synced, &mut slot).unwrap();

        write(&mut synced.sys, 0x4000, original[0] ^ 0xff);
        portb(&mut synced.sys, 0xfe);
        assert_ne!(views(&synced.sys, 0x4000), original);

        load(&mut synced, &mut slot).unwrap();
        assert_eq!(views(&synced.sys, 0x4000), original);
        assert_eq!(views(&synced.sys, 0xc000), [0x11; 2]);
    }
}
