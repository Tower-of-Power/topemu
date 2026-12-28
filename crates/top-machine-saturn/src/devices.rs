// SPDX-License-Identifier: MPL-2.0
//! The chips and memories of the board, and the order in which they run.
//!
//! All of them share one position, [`BoardScalars::now`], a count of system
//! clocks. The counters of the video chips and of the SCU take a dot of four
//! clocks and an instruction of two from it. The sound chip, the SMPC and the
//! CD block count periods of their own grid, taken from its tick. Nobody keeps
//! a remainder: the periods in an interval are the difference between those
//! that ended before its two ends.
//!
//! The devices are lazy. They stay behind until a processor, an SCU transfer
//! or one of their own events needs them, and [`Devices::due`] is the next such
//! event. An advance never passes an event without serving it.

use alloc::boxed::Box;

use top_cdblock::CdBlock;
use top_m68000::M68000;
use top_saturn::backup;
use top_saturn::bus::{self, Access, Width};
use top_saturn::controller::ControlPad;
use top_saturn::map::{self, Region, decode};
use top_saturn::profile::{COMMAND_PERIODS, Profile, SCU_VERSION, VDP2_VERSION};
use top_saturn::wiring;
use top_scsp::Scsp;
use top_scu::dma::{DmaBus, on_a_bus, on_b_bus};
use top_scu::{Scu, Source};
use top_smpc::rtc::Start;
use top_smpc::{Effect, Inputs, Smpc};
use top_state::{MemBlock, MemClass, MemId};
use top_time::{SaturnClock, SaturnTimebase, Time};
use top_vdp1::{Vdp1, draw};
use top_vdp2::{Edge, LineKind, Vdp2};

use crate::machine::dma_start;
use crate::processor::{LocalTime, SystemClock};
use crate::sound;
use crate::state::{BACKUP_PATH, BOARD_PATH, BoardScalars};
use crate::video::Capture;

/// Order of the units inside one tick, and of the owners of the bus on a tie
/// (ADR-0056 §4). Part of the machine identity: a change of
/// [`Devices::serve`] or of the ranks in [`crate::machine`] is a new revision.
pub const TIE_REVISION: u16 = 1;

/// Clocks between two command tables of the VDP1: the time to read one. The
/// drawing itself takes none yet (U-4812).
const TABLE_CLOCKS: u64 = 16;
/// The external interrupt of the SCU that the CD block drives.
const CD_INTERRUPT: u32 = 0;
/// Clocks for one long word of a DSP transfer on the bus of the processors.
const DSP_WORD_CLOCKS: u32 = 2;

/// What the board has to do between two steps (ADR-0056 §4.5).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    /// Switch the slave on or off.
    Slave(bool),
    ClockChange(SaturnClock),
    SystemReset,
    Nmi,
}

/// Settings of the chips of a console.
pub const SCU_CONFIG: top_scu::Config = top_scu::Config {
    version: SCU_VERSION,
};

pub const fn smpc_config(profile: Profile) -> top_smpc::Config {
    top_smpc::Config {
        area: profile.area,
        durations: COMMAND_PERIODS,
    }
}

pub const fn vdp2_config(profile: Profile) -> top_vdp2::Config {
    top_vdp2::Config {
        pal: profile.area.is_pal(),
        version: VDP2_VERSION,
    }
}

/// Everything behind the bus but the SCU, which is itself an owner of it.
pub struct Hardware {
    pub board: BoardScalars,
    pub smpc: Smpc,
    pub vdp1: Vdp1,
    pub vdp2: Vdp2,
    pub scsp: Scsp,
    pub sound_cpu: M68000,
    pub cd: CdBlock,
    pub ram_low: MemBlock,
    pub ram_high: MemBlock,
    pub backup: MemBlock,
    pub(crate) boot_rom: Box<[u8]>,
    /// An input capture pulse for the master and the slave.
    pub pulses: [Option<LocalTime>; 2],
    /// The blank sampler can request NMI on the same tick a command ends.
    /// Both effects are consumed by the end of this step, before any cut.
    pub button_nmi: bool,
    pub action: Option<Action>,
    /// Session storage attached only for a field run.
    pub capture: Option<Capture>,
    /// What the processors were granted, with the start of each access.
    #[cfg(test)]
    pub log: alloc::vec::Vec<(crate::processor::Request, LocalTime)>,
}

pub struct Devices {
    pub time: SaturnTimebase,
    pub scu: Scu,
    pub hw: Hardware,
    due: LocalTime,
}

fn stored(done: bool) {
    debug_assert!(done, "an aligned access inside the memory");
}

/// The lanes of `width` at `address` in 32 data lines, low-aligned.
const fn pick(lines: u32, address: u32, width: Width) -> u32 {
    match width {
        Width::Long => lines,
        Width::Word => lines >> (16 * (1 - (address >> 1 & 1))) & 0xFFFF,
        Width::Byte => lines >> (8 * (3 - (address & 3))) & 0xFF,
    }
}

/// A written value as the processor drives it on all 32 lines.
const fn spread(data: u32, width: Width) -> u32 {
    match width {
        Width::Long => data,
        Width::Word => (data & 0xFFFF) * 0x1_0001,
        Width::Byte => (data & 0xFF) * 0x0101_0101,
    }
}

const fn length(width: Width) -> usize {
    match width {
        Width::Long => 4,
        Width::Word => 2,
        Width::Byte => 1,
    }
}

fn word_at(bytes: &[u8], at: u32) -> u16 {
    let at = at as usize & !1;
    u16::from_be_bytes([bytes[at], bytes[at + 1]])
}

/// The register of the CD block at an offset into its window. Reading of
/// reference 5 of `top-saturn`.
pub(crate) const fn cd_register(offset: u32) -> Option<u32> {
    if offset & 0x7FFF < 0x1000 {
        Some(offset & 0x3C)
    } else {
        None
    }
}

impl Hardware {
    /// A read as the bus carries it, low-aligned. The SCU answers its own
    /// registers before this.
    pub fn read(&mut self, access: Access) -> u32 {
        let region = decode(access.address);
        let lines = match region {
            Region::WorkRamHigh(at) => {
                let at = at as usize & !3;
                let bytes = self.ram_high.bytes();
                u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
            }
            _ => match bus::halves(region, access) {
                (first, Some(second)) => {
                    let upper = self.read_half(first);
                    // The second half of a CD block read gives the first again.
                    let lower = if matches!(region, Region::CdBlock(_)) {
                        upper
                    } else {
                        self.read_half(second)
                    };
                    u32::from(upper) << 16 | u32::from(lower)
                }
                (_, None) if matches!(region, Region::Gap | Region::ScuRegisters(_)) => {
                    bus::undriven(region, access.address, self.board.data)
                }
                (only, None) => u32::from(self.read_half(only)) * 0x1_0001,
            },
        };
        self.board.data = lines;
        pick(lines, access.address, access.width)
    }

    fn read_half(&mut self, address: u32) -> u16 {
        let region = decode(address);
        let lane = |lines: u32| {
            let [_, _, high, low] = pick(lines, address, Width::Word).to_be_bytes();
            u16::from_be_bytes([high, low])
        };
        let open = lane(bus::undriven(region, address, self.board.data));
        match region {
            Region::BootRom(at) => word_at(&self.boot_rom, at),
            Region::Smpc(at) => {
                let [high, low] = open.to_be_bytes();
                u16::from_be_bytes([high, self.smpc.read(at | 1).unwrap_or(low)])
            }
            Region::BackupRam(at) => {
                let cell = |at| backup::cell(at).map_or(0xFF, |cell| self.backup.bytes()[cell]);
                u16::from_be_bytes([cell(at & !1), cell(at | 1)])
            }
            Region::WorkRamLow(at) => word_at(self.ram_low.bytes(), at),
            // The empty cartridge slot and the unused chip select.
            Region::AbusCs0(_) | Region::AbusCs1(_) | Region::AbusDummy(_) => 0xFFFF,
            Region::CdBlock(at) => cd_register(at)
                .and_then(|register| self.cd.read(register))
                .unwrap_or(open),
            Region::SoundRam(at) => word_at(self.scsp.sound_ram(), at),
            Region::ScspRegisters(at) => self.scsp.read(at).unwrap_or(open),
            Region::Vdp1Vram(at) => word_at(self.vdp1.vram(), at),
            Region::Vdp1FrameBuffer(at) => word_at(self.vdp1.draw_buffer(), at),
            Region::Vdp1Registers(at) => self.vdp1.read(at).unwrap_or(open),
            Region::Vdp2Vram(at) => word_at(self.vdp2.vram(), at),
            Region::Vdp2ColourRam(at) => self.vdp2.read_colour_ram(at),
            Region::Vdp2Registers(at) => self.vdp2.read(at).unwrap_or(open),
            Region::WorkRamHigh(_)
            | Region::ScuRegisters(_)
            | Region::Gap
            | Region::WorkRamLowGap
            | Region::Minit
            | Region::Sinit
            | Region::Unmapped => open,
        }
    }

    /// A write. The SCU takes those to its own registers before this.
    pub fn write(&mut self, access: Access, data: u32) {
        let region = decode(access.address);
        let lines = spread(data, access.width);
        self.board.data = lines;
        if bus::pulses(region, access) {
            let slave = usize::from(matches!(region, Region::Minit));
            self.pulses[slave] = Some(self.board.now);
        }
        let bytes = lines.to_be_bytes();
        let whole = &bytes[..length(access.width)];
        match region {
            // Memories with a line for each byte.
            Region::WorkRamHigh(at) => stored(self.ram_high.write(at as usize, whole)),
            Region::WorkRamLow(at) => stored(self.ram_low.write(at as usize, whole)),
            Region::SoundRam(at) => stored(self.scsp.write_sound_ram(at, whole)),
            Region::Vdp1Vram(at) => stored(self.vdp1.write_vram(at, whole)),
            Region::Vdp1FrameBuffer(at) => stored(self.vdp1.write_draw_buffer(at, whole)),
            Region::Vdp2Vram(at) => stored(self.vdp2.write_vram(at, whole)),
            _ => {
                let mask = match (access.width, access.address & 1) {
                    (Width::Byte, 0) => 0xFF00,
                    (Width::Byte, _) => 0x00FF,
                    _ => 0xFFFF,
                };
                let (first, second) = bus::halves(region, access);
                for half in [Some(first), second].into_iter().flatten() {
                    let [_, _, high, low] = pick(lines, half, Width::Word).to_be_bytes();
                    self.write_half(half, u16::from_be_bytes([high, low]), mask);
                }
            }
        }
    }

    fn write_half(&mut self, address: u32, value: u16, lanes: u16) {
        let low = value.to_be_bytes()[1];
        match decode(address) {
            Region::Smpc(at) if lanes & 0xFF != 0 => {
                self.with_pads(|smpc, ports| smpc.write(at | 1, low, ports));
            }
            Region::BackupRam(at) if lanes & 0xFF != 0 => {
                if let Some(cell) = backup::cell(at | 1) {
                    stored(self.backup.write(cell, &[low]));
                }
            }
            Region::CdBlock(at) => {
                if let Some(register) = cd_register(at) {
                    // The commands have no answer yet.
                    let _ = self.cd.write_lanes(register, value, lanes);
                }
            }
            Region::ScspRegisters(at) => self.scsp.write_lanes(at, value, lanes),
            // The video chips take a whole word from the lines.
            Region::Vdp1Registers(at) => {
                if self.vdp1.write(at & !1, value) == top_vdp1::Effect::StartDrawing {
                    self.board.draw_at = None;
                }
            }
            Region::Vdp2ColourRam(at) => stored(self.vdp2.write_colour_ram(at, value)),
            Region::Vdp2Registers(at) => {
                self.vdp2.write(at & !1, value);
                let off = at & !1 == top_vdp2::reg::TVMD && !self.vdp2.state().registers.display();
                if let Some(capture) = self.capture.as_mut().filter(|_| off) {
                    capture.display_off(self.board.clock.origin().time_of(self.board.now).edge);
                }
            }
            _ => {}
        }
    }

    /// The digital pads are combinational. Updating the wires does not
    /// clock a command, change the select lines or consume a frame.
    pub(crate) fn refresh_pads(&mut self) {
        self.with_pads(|smpc, ports| smpc.refresh_ports(ports));
    }

    fn with_pads<T>(
        &mut self,
        run: impl FnOnce(&mut Smpc, &mut (&mut ControlPad, &mut ControlPad)) -> T,
    ) -> T {
        let [mut first, mut second] = [ControlPad::default(); 2];
        first.set_pressed(self.board.pads[0]);
        second.set_pressed(self.board.pads[1]);
        run(&mut self.smpc, &mut (&mut first, &mut second))
    }
}

/// The bus of an SCU transfer. It adds up what each side waits for.
struct Transfer<'a> {
    hw: &'a mut Hardware,
    a_bus_set: u32,
    read: u32,
    write: u32,
}

impl DmaBus for Transfer<'_> {
    fn read(&mut self, address: u32) -> u32 {
        let access = Access::read(address, Width::Long);
        self.read += bus::dma_cost(decode(address), access, self.a_bus_set);
        self.hw.read(access)
    }

    fn write(&mut self, address: u32, bytes: &[u8]) {
        let mut address = address;
        let mut left = bytes;
        while !left.is_empty() {
            let width = match (address & 3, left.len()) {
                (0, 4..) => Width::Long,
                (0 | 2, 2..) => Width::Word,
                _ => Width::Byte,
            };
            let (now, later) = left.split_at(length(width));
            let value = now
                .iter()
                .fold(0, |value, &byte| value << 8 | u32::from(byte));
            let access = Access::write(address, width);
            self.write += bus::dma_cost(decode(address), access, self.a_bus_set);
            self.hw.write(access, value);
            address += u32::try_from(now.len()).unwrap_or(0);
            left = later;
        }
    }
}

impl Devices {
    pub fn new(time: SaturnTimebase, profile: Profile, boot_rom: Box<[u8]>, start: Start) -> Self {
        let clock = SystemClock::power_on(time, SaturnClock::Dots320);
        let memory =
            |path, key, class, len: u32| MemBlock::new(MemId { path, key }, class, len as usize);
        let mut devices = Self {
            time,
            scu: Scu::new(SCU_CONFIG),
            hw: Hardware {
                board: BoardScalars::power_on(clock),
                smpc: Smpc::new(smpc_config(profile)),
                vdp1: Vdp1::new(top_vdp1::Config),
                vdp2: Vdp2::new(vdp2_config(profile)),
                scsp: Scsp::new(top_scsp::Config),
                sound_cpu: sound::processor(time),
                cd: CdBlock::new(top_cdblock::Config),
                ram_low: memory(BOARD_PATH, 1, MemClass::Volatile, map::WORK_RAM_BYTES),
                ram_high: memory(BOARD_PATH, 2, MemClass::Volatile, map::WORK_RAM_BYTES),
                backup: memory(BACKUP_PATH, 1, MemClass::Durable, map::BACKUP_RAM_BYTES),
                boot_rom,
                pulses: [None; 2],
                button_nmi: false,
                action: None,
                capture: None,
                #[cfg(test)]
                log: alloc::vec::Vec::new(),
            },
            due: LocalTime::from_clocks(0),
        };
        devices.hw.smpc.start(start);
        devices.hw.refresh_pads();
        devices.sync();
        devices
    }

    /// The next event of a device, at or after the position.
    pub const fn due(&self) -> LocalTime {
        self.due
    }

    /// The scalars were replaced.
    pub fn restored(&mut self) {
        self.due = self.next_due();
    }

    /// The tick of an instant.
    fn tick(&self, at: LocalTime) -> u64 {
        self.hw.board.clock.origin().time_of(at).edge
    }

    /// The first clock at which `count` more periods of `period` ticks ended.
    fn after_periods(&self, period: u64, count: u32) -> LocalTime {
        let ended = self.tick(self.hw.board.now) / period + u64::from(count);
        let at = Time::saturn(ended.saturating_mul(period));
        self.hw.board.clock.origin().clock_at(at)
    }

    /// The first clock at which `count` more units of `clocks` clocks ended.
    const fn after_units(&self, clocks: u64, count: u32) -> LocalTime {
        let ended = self.hw.board.now.clocks() / clocks + count as u64;
        LocalTime::from_clocks(ended.saturating_mul(clocks))
    }

    fn next_due(&self) -> LocalTime {
        let hw = &self.hw;
        let dots = |count| self.after_units(4, count);
        let dsp = &self.scu.state().dsp;
        let timer = self.scu.state().timer1;
        let runs = dsp.step || dsp.executing() && !dsp.paused;
        let periods = |period, count| self.after_periods(period, count);
        [
            Some(dots(hw.vdp2.dots_to_edge())),
            (timer != 0).then(|| dots(timer)),
            hw.board.draw_at,
            hw.board.word_at,
            Some(periods(self.time.sound_sample(), 1)),
            hw.board
                .cd_on
                .then(|| periods(self.time.sound_cpu_clock(), hw.cd.next_report())),
            hw.smpc
                .next_event()
                .map(|count| periods(self.time.smpc_clock(), count)),
            runs.then(|| self.after_units(2, 1)),
        ]
        .into_iter()
        .flatten()
        .fold(LocalTime::from_clocks(u64::MAX), LocalTime::min)
        .max(hw.board.now)
    }

    /// Bring every device to `to`, which is no later than the next event, and
    /// serve what falls on it.
    ///
    /// This is the order of ADR-0056 §4.6 for the devices: VDP2 counters, VDP1,
    /// the sound processor and the SCSP, CD block, SMPC, SCU timers and DSP. [`Self::sync`] then has the
    /// interrupt lines and the start of a transfer.
    fn serve(&mut self, to: LocalTime) {
        let from = self.hw.board.now;
        debug_assert!(from <= to && to <= self.due);
        let ticks = [from, to].map(|at| self.tick(at));
        let periods = |period: u64| low(ticks[1] / period - ticks[0] / period);
        let units = |clocks: u64| low(to.clocks() / clocks - from.clocks() / clocks);
        self.hw.board.now = to;

        let timer_runs = self.scu.state().timer1 != 0;
        let dots = units(4);
        let mut left = dots;
        while let Some(edge) = self.hw.vdp2.advance(&mut left) {
            self.raster(edge);
        }
        if self.hw.board.draw_at == Some(to) {
            self.hw.board.draw_at = None;
            if self.hw.vdp1.step_list() == draw::Step::Ended {
                self.scu.raise(Source::SpriteDrawEnd);
            }
        }
        let hw = &mut self.hw;
        let pins = &mut hw.board.sound;
        sound::run(&mut hw.sound_cpu, pins, &mut hw.scsp, self.time, ticks[1]);
        for _ in 0..periods(self.time.sound_sample()) {
            // No disc source yet (CDB-06). Clock silence into EXTS here,
            // before a CD block event on the same tick.
            let period = self.time.sound_sample();
            let index = ticks[1] / period;
            if let Some(capture) = &mut hw.capture {
                capture.audio().until(&hw.board, index * period);
            }
            hw.board.latch(index, hw.scsp.run_sample());
        }
        if self.hw.board.cd_on {
            let clocks = periods(self.time.sound_cpu_clock());
            self.hw.cd.advance_report(clocks);
        }
        // The calendar goes first: a report that ends now has the new second.
        let ticks = periods(self.time.smpc_rtc_clock());
        self.hw.smpc.advance_clock(ticks);
        self.run_smpc(periods(self.time.smpc_clock()));
        if timer_runs {
            self.scu.advance_timer1(dots);
        }
        self.run_dsp(units(2));
        self.sync();
    }

    fn raster(&mut self, edge: Edge) {
        let hw = &mut self.hw;
        match edge {
            Edge::LineStart => {
                if let Some(capture) = &mut hw.capture {
                    let clock = hw.board.clock.origin();
                    let start = clock.time_of(hw.board.now).edge;
                    capture.line(start, clock.ticks_per_clock(), &hw.vdp1, &hw.vdp2);
                }
            }
            Edge::HBlankStart => {
                self.scu.h_blank_in();
                if hw.smpc.state().blank {
                    if hw.board.blank_from.is_none() {
                        hw.board.blank_from = Some(hw.board.now);
                        hw.vdp1.start_blank();
                    }
                } else if hw.vdp2.line_kind() == LineKind::Active {
                    hw.vdp1.end_line();
                }
            }
            Edge::LineStep => {
                if let Some(capture) = &mut hw.capture {
                    capture.sync(hw.board.clock.origin().time_of(hw.board.now).edge);
                }
                let blank = hw.vdp2.vblank_out();
                // The SMPC has the level of the last change.
                if blank == hw.smpc.state().blank {
                    return;
                }
                let effect = hw.smpc.set_blank(blank, hw.board.reset_button);
                hw.button_nmi |= matches!(effect, Effect::Nmi);
                if blank {
                    self.scu.raise(Source::VBlankIn);
                    return;
                }
                self.scu.v_blank_out();
                let from = hw.board.blank_from.take().unwrap_or(hw.board.now);
                let clocks = low(hw.board.now.clocks() - from.clocks());
                if hw.vdp1.end_blank(clocks) {
                    // The change starts a new list or none.
                    hw.board.draw_at = None;
                }
            }
        }
    }

    fn run_smpc(&mut self, periods: u32) {
        let board = &self.hw.board;
        let fast = self.time.system_clock(SaturnClock::Dots352);
        let inputs = Inputs {
            dots_352: board.clock.origin().ticks_per_clock() == fast,
            sound_reset: board.sound.is_held(),
            cd_reset: !board.cd_on,
            cartridge: 0,
        };
        let effect = self
            .hw
            .with_pads(|smpc, ports| smpc.advance(periods, inputs, ports));
        let action = match effect {
            // The master is always on.
            Effect::None | Effect::Master(_) => return,
            Effect::SystemManagerInterrupt => return self.scu.raise(Source::SystemManager),
            Effect::Sound(on) => {
                self.reset_sound(on);
                return;
            }
            Effect::CdBlock(on) => {
                if on != self.hw.board.cd_on {
                    self.hw.board.cd_on = on;
                    self.hw.cd = CdBlock::new(top_cdblock::Config);
                }
                return;
            }
            Effect::Slave(on) => Action::Slave(on),
            Effect::SystemReset => Action::SystemReset,
            Effect::ClockChange(true) => Action::ClockChange(SaturnClock::Dots352),
            Effect::ClockChange(false) => Action::ClockChange(SaturnClock::Dots320),
            Effect::Nmi => Action::Nmi,
        };
        debug_assert!(self.hw.action.is_none(), "two actions in one step");
        self.hw.action = Some(action);
    }

    /// Reset the sound processor, and let it go if `on`.
    fn reset_sound(&mut self, on: bool) {
        let tick = self.tick(self.hw.board.now);
        self.hw.board.sound.reset(self.time, on, tick);
    }

    fn run_dsp(&mut self, instructions: u32) {
        if self.hw.board.word_at == Some(self.hw.board.now) {
            self.hw.board.word_at = None;
            let transfer = self.scu.state().dsp.transfer;
            let address = transfer.address << 2 & map::ADDRESS_MASK;
            if !transfer.to_bus {
                let value = self.hw.read(Access::read(address, Width::Long));
                self.scu.dsp_mut().transfer_write(value);
            } else if let Some(value) = self.scu.dsp_mut().transfer_read() {
                self.hw.write(Access::write(address, Width::Long), value);
            }
        }
        for _ in 0..instructions {
            self.scu.step_dsp();
        }
    }

    /// The time that the next long word of a DSP transfer takes. Reading of
    /// reference 5 of `top-saturn` (U-4831).
    fn word_clocks(&self) -> u64 {
        let transfer = &self.scu.state().dsp.transfer;
        let access = Access {
            address: transfer.address << 2 & map::ADDRESS_MASK,
            width: Width::Long,
            write: transfer.to_bus,
        };
        let cost = bus::dma_cost(decode(access.address), access, self.a_bus_set());
        u64::from(cost.max(DSP_WORD_CLOCKS))
    }

    /// Carry the outputs of the chips to whoever sees them, after an event and
    /// after an access.
    pub fn sync(&mut self) {
        let tick = self.tick(self.hw.board.now);
        self.hw.board.sound.drive(self.time, &self.hw.scsp, tick);
        let sound = self.hw.scsp.main_interrupt();
        if sound && !self.hw.board.sound_line {
            self.scu.raise(Source::SoundRequest);
        }
        self.hw.board.sound_line = sound;
        let cd = self.hw.board.cd_on && self.hw.cd.interrupt();
        if cd && !self.hw.board.cd_line {
            self.scu.raise_external(CD_INTERRUPT);
        }
        self.hw.board.cd_line = cd;

        let now = self.hw.board.now;
        let word = self.word_clocks();
        let transfers = self.scu.state().dsp.transferring();
        let board = &mut self.hw.board;
        follow(&mut board.dma_at, self.scu.dma_active(), now);
        follow(
            &mut board.draw_at,
            self.hw.vdp1.state().drawing,
            now.after(TABLE_CLOCKS),
        );
        follow(&mut board.word_at, transfers, now.after(word));

        let master = wiring::master(&self.scu);
        let slave = wiring::slave(self.hw.vdp2.hblank(), self.hw.vdp2.vblank_out());
        for (line, request) in board.irl.iter_mut().zip([master, slave]) {
            line.set(15 - request.map_or(0, |request| request.level), now);
        }
        self.due = self.next_due();
    }

    /// Serve the events up to `limit`, inclusive. `false`: something else has
    /// to happen first, an action or the first unit of a new transfer. With
    /// `locked` no transfer can take the bus.
    pub fn events(&mut self, limit: LocalTime, locked: bool) -> bool {
        loop {
            if self.hw.button_nmi || self.hw.action.is_some() {
                return false;
            }
            if !locked && self.dma_start().is_some_and(|start| start <= limit) {
                return false;
            }
            if self.due > limit {
                return true;
            }
            self.serve(self.due);
        }
    }

    /// Bring the devices to `at`, or let them stop earlier like
    /// [`Self::events`]. A device that is ahead stays there.
    pub fn reach(&mut self, at: LocalTime, locked: bool) -> bool {
        if !self.events(at, locked) {
            return false;
        }
        if self.hw.board.now < at {
            self.serve(at);
        }
        true
    }

    pub const fn a_bus_set(&self) -> u32 {
        self.scu.state().abus_set[0]
    }

    /// When the next unit of an SCU transfer has its bus.
    pub fn dma_start(&self) -> Option<LocalTime> {
        dma_start(&self.hw.board, &self.scu)
    }

    /// Move one unit of an SCU transfer.
    pub fn run_dma(&mut self) {
        let Some(start) = self.dma_start() else {
            return;
        };
        // An event before the start may bring another level to the front.
        if !self.reach(start, true) || self.dma_start() != Some(start) {
            return;
        }
        let on_cpu_bus = self.scu.dma_on_cpu_bus();
        let mut transfer = Transfer {
            a_bus_set: self.scu.state().abus_set[0],
            hw: &mut self.hw,
            read: 0,
            write: 0,
        };
        self.scu.step_dma(&mut transfer);
        let cost = transfer.read.max(transfer.write).max(1);
        let end = start.after(u64::from(cost));
        if on_cpu_bus {
            self.hold_bus(start, end);
        } else {
            self.hw.board.scu_free = end;
        }
        self.hw.board.dma_at = Some(end);
        self.sync();
    }

    /// The bus of the processors is in use from `start` to `end`.
    fn hold_bus(&mut self, start: LocalTime, end: LocalTime) {
        let board = &mut self.hw.board;
        debug_assert!(board.bus_free <= start);
        let passed = low(end.clocks() - board.bus_free.clocks());
        board.b_bus_busy = board.b_bus_busy.saturating_sub(passed);
        board.ram_busy = board.ram_busy.saturating_sub(passed);
        board.bus_free = end;
    }

    /// Charge an access of a processor that starts at `start` and return its
    /// end.
    pub fn charge(&mut self, access: Access, start: LocalTime) -> LocalTime {
        self.hold_bus(start, start);
        let set = self.a_bus_set();
        let board = &mut self.hw.board;
        let mut timing = bus::BusTiming {
            b_bus_busy: board.b_bus_busy,
            ram_busy: board.ram_busy,
        };
        let cycles = timing.charge(decode(access.address), access, set);
        board.b_bus_busy = timing.b_bus_busy;
        board.ram_busy = timing.ram_busy;
        board.bus_free = start.after(u64::from(cycles));
        board.bus_free
    }

    /// Carry out an access of a processor at the present position.
    pub fn transact(&mut self, access: Access, data: u32) -> u32 {
        let value = match decode(access.address) {
            Region::ScuRegisters(at) if access.write => {
                // The register has no lanes that are known of (U-4801).
                let lines = spread(data, access.width);
                self.hw.board.data = lines;
                self.scu.write(at & !3, lines);
                0
            }
            Region::ScuRegisters(at) => {
                let lines = self.scu.read(at & !3).unwrap_or(self.hw.board.data);
                self.hw.board.data = lines;
                pick(lines, access.address, access.width)
            }
            _ if access.write => {
                self.hw.write(access, data);
                0
            }
            _ => self.hw.read(access),
        };
        // Lets the SMPC see what was written.
        self.run_smpc(0);
        self.sync();
        value
    }

    /// The vector for a processor that has accepted its level pins.
    pub fn acknowledge(&mut self, slave: bool) -> u32 {
        let vector = if slave {
            Some(wiring::slave_vector(self.hw.vdp2.vblank_out()))
        } else {
            self.scu.acknowledge().map(|request| request.vector)
        };
        self.sync();
        // Only a reset of the SCU takes a request back. Then nothing drives the
        // lines (U-4833).
        vector.map_or(self.hw.board.data & 0xFF, u32::from)
    }

    /// What a clock change does to the chips (SMPC manual, pp. 30-31): VDP1,
    /// VDP2, the SCU and the SCSP start afresh. The contents of the video
    /// memories are lost, which here means zero.
    pub fn reset_chips(&mut self) {
        self.scu.reset();
        let hw = &mut self.hw;
        if let Some(capture) = &mut hw.capture {
            capture.interrupt();
        }
        hw.vdp1 = Vdp1::new(top_vdp1::Config);
        hw.vdp2.reset();
        for at in (0..map::ADDRESS_MASK).step_by(PAGE.len()).take(VRAM_PAGES) {
            stored(hw.vdp2.write_vram(at, &PAGE));
        }
        hw.scsp.reset();
        hw.board.draw_at = None;
        self.reset_sound(false);
        self.sync();
    }

    /// Make a clock change that waits, if it can be made (see
    /// [`SystemClock::settle`]).
    pub fn settle(&mut self, reached: [LocalTime; 2], slave_on: bool) {
        let board = &mut self.hw.board;
        if board
            .clock
            .settle(self.time, reached, slave_on, board.now)
            .is_some()
        {
            self.due = self.next_due();
        }
    }
}

const PAGE: [u8; 4096] = [0; 4096];
const VRAM_PAGES: usize = top_vdp2::VRAM_BYTES / PAGE.len();

/// Keep a deadline while its unit runs, and give one to a unit that starts.
fn follow(deadline: &mut Option<LocalTime>, runs: bool, first: LocalTime) {
    *deadline = if runs {
        Some(deadline.unwrap_or(first))
    } else {
        None
    };
}

/// A difference inside one step, which is far below 2^32.
fn low(count: u64) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// Whether an access goes through the SCU to the A-bus or the B-bus.
pub const fn behind_scu(address: u32) -> bool {
    let address = address & map::ADDRESS_MASK;
    on_a_bus(address) || on_b_bus(address)
}
