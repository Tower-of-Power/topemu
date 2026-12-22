// SPDX-License-Identifier: MPL-2.0
//! XL/XE motherboard assembly. The board owns the address map and the
//! distinction between retained bus data and the byte sampled by ANTIC.

use core::num::NonZeroU32;

use top_6502::{Cpu, Direction, Registers, Sally};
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
use top_antic::{Antic, Beam, SLOTS_PER_LINE, Timing};
use top_cart::a8::{CartEdge, Driven, Slot};
use top_core::{Resource, ResourceTable};
use top_gtia::{Gtia, Standard, Variant};
use top_pia::{C2Drive, Side};
use top_pokey::{Pokey, PotInput};
use top_sio::bus::HostLines;
use top_state::{MemId, file::PowerOn, xxh64};
use top_time::Time;

use crate::{
    BoardProfile, Boot, BusMaster, BusSample, LaunchError, Model, Parameters, Region, RomImages,
    VideoStandard,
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
    pub(super) inputs: Inputs,
    pub(super) output: OutputState,
    // Both phases of a strobe run at the same tick. This flag is clear at
    // every exclusive cut, including cuts between the two slot edges.
    pub(super) publish_pins: bool,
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
            inputs: Inputs::COLD,
            output: OutputState::COLD,
            publish_pins: false,
        };
        apply_boot_inputs(profile, config.boot, machine.keyboard, &mut machine.console);
        // The computer starts with the CONSOL latch clear (GTIA note 31).
        let _ = machine.gtia.write(0, 0x1f, 0);
        machine.publish_console();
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
            |io| read_chip(&self.gtia, &self.pokey, &self.antic, io),
        )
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
        let inputs = pot_lines(self.profile(), self.ports).map(|line| match line {
            PotLine::Grounded => PotInput::Grounded,
            PotLine::Jack(PotDrive::Open) => PotInput::Open,
            PotLine::Jack(PotDrive::Position(position)) => PotInput::from_position(position),
        });
        self.pokey.set_pot_inputs(inputs);
    }

    #[inline]
    pub(super) fn read_bus(&mut self, master: BusMaster, at: u64, address: u16) -> BusSample {
        let edge = CartEdge {
            time: Time::md(at),
            address,
        };
        let samples = pia_wiring::samples(self.profile(), self.ports);
        self.board.read(master, edge, samples, |io| {
            read_chip(&self.gtia, &self.pokey, &self.antic, io)
        })
    }

    #[inline]
    pub(super) fn cpu_transfer(&mut self, at: u64, address: u16, direction: Direction) -> u8 {
        let (region, value) = match direction {
            Direction::Read => {
                let sample = self.read_bus(BusMaster::Cpu, at, address);
                (sample.region, sample.value)
            }
            Direction::Write(value) => {
                let edge = CartEdge {
                    time: Time::md(at),
                    address,
                };
                let region = self.board.write(edge, value, |io, byte| match io {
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
                (region, value)
            }
        };
        self.publish_pins |= changes_pins(region);
        self.bus.shared = value;
        value
    }

    pub(super) fn publish_mapping(&mut self) {
        self.board.publish_after_strobe();
        self.publish_triggers();
    }

    pub(super) fn sio_transmit(&mut self, at: u64) {
        let sid = self.sio.transmit(at);
        self.pokey.set_serial_inputs(sid, true);
    }

    pub(super) fn sio_receive(&mut self, at: u64) {
        let pia = self.board.pia();
        let sid = self.sio.receive(
            at,
            HostLines {
                sod: self.pokey.serial_output(),
                command: pia.c2(Side::B) != C2Drive::Low,
                motor: pia.c2(Side::A) != C2Drive::Low,
            },
        );
        self.pokey.set_serial_inputs(sid, true);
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
