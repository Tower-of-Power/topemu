// SPDX-License-Identifier: MPL-2.0
//! Atari 2600 (VCS) board. The 6507, 6532 and TIA share a 13-bit bus.
//!
//! # Register map
//!
//! - A12 high: cartridge window, read data only.
//! - A12 low and A7 low: TIA, A3–A0 on reads and A5–A0 on writes.
//! - A12 low and A7 high: RIOT, A9 selecting RAM or registers.
//!
//! # Behaviour and quirks
//!
//! 1. The local Md domain uses 45 ticks per colour clock and 135 per 6507
//!    cycle. RIOT updates before the bus strobe at g+134. A TIA write
//!    takes effect from g+135, before arbitration. \[1]
//! 2. At the strobe every granted cycle goes through the cartridge address
//!    and data phases, including discarded transfers and A12-low accesses.
//!    Held reads produce no transfer. \[1]
//! 3. Count wraps under the outgoing VSYNC level and qualify the next fall
//!    at the preceding strobe. The new CC and CPU completion remain pending
//!    at the field cut. \[1]
//! 4. Before the first reset transfer, the undefined data-bus residue comes
//!    from the configured ADR-0003 power-on seed (board path, scalar 1). The
//!    6507 reset receives this residue on any undriven pins. See [U-1404]
//!    for reset bus activity and [U-1414] for TIA read pin drive.
//!
//! # Known unknowns
//!
//! See the TIA, RIOT, 6507 and cartridge specifications for hardware unknowns.
//! The fixed trigger fixture leaves INPT4/5 high even with VBLANK D6
//! enabled. The trigger latches, including their cold low state, land in #374.
//!
//! [U-1404]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1404-nmos-reset-bus.md
//! [U-1414]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1414-tia-bus.md
//!
//! # References
//!
//! 1. ADR-0020, Composition and clocks, One bus cycle and its ties, and
//!    Amendment to ADR-0005 §2.1, docs/adr/0020-atari-2600-family.md:29–210.

pub mod cart;
mod debugger;
mod io;
mod state;
#[cfg(test)]
mod tests;

use alloc::boxed::Box;
use core::{convert::Infallible, num::NonZeroU64};

use sha2::{Digest, Sha256};
use top_6502::{AccessKind, Cpu, Direction, Lines, M6507, Proposal, Registers, Timing};
use top_bus::Size;
use top_state::{MachineIdentity, Pod, Slot, StateError, Synced, file::PowerOn};
use top_time::DomainId;

use crate::{
    Composition, CycleKind, CycleStatus, Event, Exec, Execution, Play, ProbeEvent, Reservation,
    Resource, ResourceTable, RunOutcome, SubmitError, System, TableKind, Time,
};
use cart::{Cartridge, Mapper, MapperError};
use top_bus::av::{Aperture, Field, FieldCut, FieldInfo, FieldWriter, FrameSink, Parity, SourceId};
pub use top_tia::{HBLANK, Revision, VBLANK};
use top_tia::{Tia, TimingShell};

pub use cart::Scheme;
pub use io::ConsoleSwitch;
pub use state::A2600FileTools;
pub use top_bus::av::VideoStandard;
pub use top_tia::{FieldBoundary, FieldEnd};

pub const COLOUR_TICKS: u64 = top_tia::PERIOD as u64;
pub const CPU_TICKS: u64 = 3 * COLOUR_TICKS;
pub const LINE_TICKS: u64 = top_tia::LINE_TICKS as u64;
pub const MAX_FIELD_TICKS: u64 = top_tia::FIELD_WRAP_LIMIT as u64 * LINE_TICKS;

const HOST_SLOTS: u16 = 32;
const MAX_CUT: u64 = u64::MAX - u64::MAX % CPU_TICKS;
const CPU_PATH: [u8; 4] = [1, 0, 0, 0];
const TIA_PATH: [u8; 4] = [2, 0, 0, 0];
const RIOT_PATH: [u8; 4] = [3, 0, 0, 0];
const CART_PATH: [u8; 4] = [4, 0, 0, 0];

static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        top_state::xxh64(seed, b"A2600/6507/TIA/6532 phase and field v1")
    });
static AUDIT: ResourceTable = ResourceTable {
    audit: true,
    ..TABLE
};

/// Native Atari 2600 family.
pub enum A2600 {}

/// Cartridge bank selection at power-on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum BootBanks {
    Documented = 0,
    Seeded = 1,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Config {
    pub standard: VideoStandard,
    pub scheme: Scheme,
    pub seed: u64,
    pub boot_banks: BootBanks,
    pub revision: Revision,
    pub colour: bool,
    pub left_difficulty_a: bool,
    pub right_difficulty_a: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            standard: VideoStandard::Ntsc,
            scheme: Scheme::Rom4K,
            seed: PowerOn::default().seed,
            boot_banks: BootBanks::Documented,
            revision: Revision::default(),
            colour: true,
            left_difficulty_a: true,
            right_difficulty_a: true,
        }
    }
}

impl Config {
    #[must_use]
    pub const fn ticks_per_second(self) -> u64 {
        match self.standard {
            VideoStandard::Ntsc => 161_079_525,
            VideoStandard::Pal => 159_610_272,
            VideoStandard::Secam => 160_312_500,
        }
    }

    const fn switch_pins(self) -> u8 {
        let pins = io::set_switch(0xff, ConsoleSwitch::LeftDifficulty, self.left_difficulty_a);
        let pins = io::set_switch(
            pins,
            ConsoleSwitch::RightDifficulty,
            self.right_difficulty_a,
        );
        io::set_switch(
            pins,
            ConsoleSwitch::Colour,
            self.colour && !matches!(self.standard, VideoStandard::Secam),
        )
    }
}

#[derive(Clone, Copy, Pod)]
struct SwitchChange {
    #[id(1)]
    at: Option<u64>,
    #[id(2)]
    switch: ConsoleSwitch,
    #[id(3)]
    active: bool,
}

impl SwitchChange {
    const VACANT: Self = Self {
        at: None,
        switch: ConsoleSwitch::Reset,
        active: false,
    };
}

#[derive(Clone, Copy, Pod)]
struct A2600BoardState {
    #[id(1)]
    residue: u8,
    #[id(2)]
    switch_pins: u8,
    #[id(3)]
    events: [SwitchChange; HOST_SLOTS as usize],
    #[id(4)]
    requested_at: Option<u64>,
    #[id(5)]
    tia_write: Option<[u8; 2]>,
}

pub struct Machine {
    parameters: state::Parameters,
    medium: top_state::file::Medium,
    cpu: Cpu<M6507>,
    tia: Tia,
    riot: top_riot::Riot,
    cart: Mapper,
    board: A2600BoardState,
    #[cfg(test)]
    controller_pins: u8,
}

/// A normal field completion can shorten a run's horizon.
#[derive(Debug, PartialEq, Eq)]
pub struct FrameRun<R> {
    pub outcome: RunOutcome<R>,
    pub end: Option<FieldEnd>,
}

/// Capture metadata at the opening cut. Keep it with the output
/// arenas across split runs. It is not part of machine state.
#[derive(Clone, Copy)]
pub struct VideoStart {
    at: u64,
    offset: u32,
    raster: u16,
    sequence: u64,
    complete: bool,
}

impl VideoStart {
    /// Finalize once the board has reached the next detected field cut.
    #[must_use]
    pub fn finish<'a>(self, system: &System<A2600>, writer: FieldWriter<'a>) -> Field<'a> {
        let end = system.cut().edge;
        let boundary = system.a2600_timing().boundary();
        let info = FieldInfo {
            index: self.sequence,
            complete: self.complete
                && boundary.is_some_and(|b| b.sequence == self.sequence + 1 && b.at == end),
            aperture: Aperture::FullRaster,
            standard: system.a2600_config().standard,
            start: self.at,
            end,
            parity: Parity::Progressive,
            aligned: boundary.is_some_and(|b| b.aligned),
            start_cut: (self.offset != 0).then_some(FieldCut {
                raster: self.raster,
                offset: self.offset,
                line_ticks: top_tia::LINE_TICKS,
            }),
        };
        writer.finish_source(
            info,
            SourceId::Tia,
            self.at.saturating_sub(u64::from(self.offset)),
        )
    }
}

pub struct FrameWorkspace<'a> {
    pub recovery: &'a mut Slot<Machine>,
    pub equality: &'a mut Slot<Machine>,
}

impl Composition for A2600 {
    type Machine = Machine;

    fn table(kind: TableKind) -> &'static ResourceTable {
        match kind {
            TableKind::Fast | TableKind::Exact => &TABLE,
            TableKind::Audit => &AUDIT,
        }
    }

    fn reference_bounds(_: &Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        (from.domain == DomainId::Md
            && target.domain == DomainId::Md
            && from.edge <= target.edge
            && target.edge <= MAX_CUT)
            .then_some((from.edge, target.edge))
    }

    fn scalar_seed(m: &Machine) -> state::Scalars {
        m.scalars()
    }

    fn run<X: Exec>(m: &mut Machine, exec: &mut Execution<'_, X>, from: u64) {
        m.advance(exec, from, false);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerOnError {
    Mapper(MapperError),
    State(StateError),
}

impl core::fmt::Display for PowerOnError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Mapper(error) => error.fmt(f),
            Self::State(error) => write!(f, "invalid Atari 2600 state layout: {error:?}"),
        }
    }
}

impl core::error::Error for PowerOnError {}

impl System<A2600> {
    /// Power on a console with an explicitly selected cartridge scheme.
    ///
    /// # Errors
    /// Refuses unsupported schemes, malformed images and invalid state layouts.
    pub fn a2600_power_on(
        config: Config,
        rom: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, PowerOnError> {
        let medium = top_state::file::Medium {
            hash: Sha256::digest(&rom).into(),
            len: rom.len() as u64,
        };
        let power = PowerOn {
            seed: config.seed,
            ..PowerOn::default()
        };
        let cart = Mapper::new(
            config.scheme,
            rom,
            CART_PATH,
            power,
            config.boot_banks == BootBanks::Seeded,
        )
        .map_err(PowerOnError::Mapper)?;
        let byte = |field, offset| power.byte(CPU_PATH, 2, field, offset);
        let mut cpu = Cpu::new(Registers {
            pc: u16::from_be_bytes([byte(1, 0), byte(1, 1)]),
            a: byte(2, 0),
            x: byte(3, 0),
            y: byte(4, 0),
            s: byte(5, 0),
            p: byte(6, 0),
        });
        cpu.reset(true);
        cpu.reset(false);
        let machine = Machine {
            parameters: state::Parameters {
                config,
                bank_count: cart.bank_count(),
            },
            medium,
            cpu,
            tia: Tia::COLD,
            riot: top_riot::Riot::power_on(RIOT_PATH, power),
            cart,
            #[cfg(test)]
            controller_pins: 0xff,
            board: A2600BoardState {
                // ADR-0003's seeded undefined latch, before any reset transfer.
                residue: power.byte([0; 4], 2, 1, 0),
                switch_pins: config.switch_pins(),
                events: [SwitchChange::VACANT; HOST_SLOTS as usize],
                requested_at: None,
                tia_write: None,
            },
        };
        let mut digest = Sha256::new();
        digest.update(state::POLICY);
        digest.update(state::config_bytes(config));
        digest.update(config.seed.to_le_bytes());
        digest.update(machine.medium.len.to_le_bytes());
        digest.update(machine.medium.hash);
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&digest.finalize()[..16]);
        Synced::new(
            machine,
            instance,
            &MachineIdentity {
                fingerprint,
                behaviour_epoch: 2,
                tables: TABLE.fingerprint(),
                continuations: &[],
                host_event_capacity: HOST_SLOTS,
            },
        )
        .map(Self::new)
        .map_err(PowerOnError::State)
    }

    #[must_use]
    pub const fn a2600_config(&self) -> Config {
        self.machine.sys.parameters.config
    }

    #[must_use]
    pub const fn a2600_timing(&self) -> TimingShell {
        self.machine.sys.tia.timing
    }

    #[must_use]
    pub fn a2600_registers(&self) -> Registers {
        self.machine.sys.cpu.registers()
    }

    /// Inspect live cartridge mappings, RAM and optional hotspot history.
    #[must_use]
    pub const fn a2600_cartridge(&self) -> &Mapper {
        &self.machine.sys.cart
    }

    /// Enable or discard the bounded debugger history.
    pub fn a2600_log_hotspots(&mut self, enabled: bool) {
        self.machine.sys.cart.set_hotspot_logging(enabled);
    }

    /// Read the current board decode without clearing RIOT flags or changing
    /// open bus. The TIA input fixture leaves triggers released.
    #[must_use]
    pub fn a2600_peek(&self, address: u16) -> u8 {
        let m = &self.machine.sys;
        let address = address & 0x1fff;
        match Target::decode(address) {
            Target::Cart => m.cart.peek(address, m.board.residue),
            Target::Riot => m.riot.peek(address, m.port_a(), m.board.switch_pins),
            Target::Tia => m.tia.read(address, m.board.residue),
        }
    }

    /// Enqueue a console switch transition at an exclusive Md tick.
    ///
    /// # Errors
    /// Rejects foreign or past ticks and a full input queue.
    pub fn a2600_submit_switch(
        &mut self,
        at: Time,
        switch: ConsoleSwitch,
        active: bool,
    ) -> Result<(), SubmitError> {
        if at.domain != DomainId::Md || at.edge >= MAX_CUT {
            return Err(SubmitError::Invalid);
        }
        if at.edge < self.cut().edge {
            return Err(SubmitError::Past);
        }
        self.machine.canonical().map_err(|_| SubmitError::Invalid)?;
        let events = &mut self.machine.sys.board.events;
        let free = events
            .iter()
            .position(|event| event.at.is_none())
            .ok_or(SubmitError::Full)?;
        let position =
            events[..free].partition_point(|event| event.at.is_some_and(|tick| tick <= at.edge));
        events[position..=free].rotate_right(1);
        events[position] = SwitchChange {
            at: Some(at.edge),
            switch,
            active,
        };
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
    }

    /// Advance up to the first detected field edge or the exclusive horizon.
    pub fn run_frame_bounded(
        &mut self,
        exec: &mut Play,
        horizon: Time,
        workspace: &mut FrameWorkspace<'_>,
    ) -> FrameRun<Infallible> {
        self.run_frame_video(exec, horizon, workspace, &mut ())
    }

    #[must_use]
    pub fn a2600_video_start(&self) -> VideoStart {
        let timing = self.a2600_timing();
        let at = self.cut().edge;
        let boundary = timing.boundary();
        VideoStart {
            at,
            offset: u32::from(timing.position()) * top_tia::PERIOD
                + u32::try_from(at % COLOUR_TICKS).unwrap_or_default(),
            raster: timing.raster(),
            sequence: boundary.map_or(0, |b| b.sequence),
            complete: at == 0 || boundary.is_some_and(|b| b.at == at),
        }
    }

    /// Emit progressive TIA codes, including blanking, for the retained
    /// prefix. Append to the same writer across cuts and call
    /// [`VideoStart::finish`] to retain the opening raster offset in VID2.
    pub fn run_frame_video(
        &mut self,
        exec: &mut Play,
        horizon: Time,
        workspace: &mut FrameWorkspace<'_>,
        output: &mut impl FrameSink,
    ) -> FrameRun<Infallible> {
        let from = self.cut();
        let outcome = if A2600::reference_bounds(&self.machine.sys, from, horizon).is_none() {
            RunOutcome::InvalidTarget
        } else if let Err(error) = self
            .machine
            .canonical()
            .and_then(|()| workspace.recovery.check(&self.machine))
        {
            RunOutcome::StateError(error)
        } else if horizon == from {
            RunOutcome::Reached(from)
        } else {
            self.machine.begin_provisional();
            let mut run = Execution::new(exec, horizon.edge, &TABLE);
            self.machine.sys.render(&mut run, from.edge, true, output);
            let cut = Time::md(run.stop_at);
            self.machine.set_cut(cut);
            RunOutcome::Reached(cut)
        };
        self.frame_result(from, outcome)
    }

    fn frame_result<R>(&self, from: Time, outcome: RunOutcome<R>) -> FrameRun<R> {
        let end = match &outcome {
            RunOutcome::Reached(cut) | RunOutcome::Stopped { cut, .. } => self
                .a2600_timing()
                .boundary()
                .filter(|b| b.at > from.edge && b.at == cut.edge)
                .map(|b| b.reason),
            _ => None,
        };
        FrameRun { outcome, end }
    }
}

#[derive(Clone, Copy)]
#[repr(u16)]
enum Target {
    Tia = 0,
    Riot = 1,
    Cart = 2,
}

impl Target {
    const fn decode(address: u16) -> Self {
        if address & 0x1000 != 0 {
            Self::Cart
        } else if address & 0x80 != 0 {
            Self::Riot
        } else {
            Self::Tia
        }
    }
}

fn cycle_kind(proposal: Proposal) -> CycleKind {
    match (proposal.kind, proposal.direction) {
        (AccessKind::Opcode | AccessKind::DiscardedOpcode, _) => CycleKind::Fetch,
        (_, Direction::Read) => CycleKind::Read,
        (_, Direction::Write(_)) => CycleKind::Write,
    }
}

// The observer's bus sequence is a wrapping u32 token. The live CPU
// receipt keeps the full request ID.
#[allow(
    clippy::cast_possible_truncation,
    reason = "wrapping observation token"
)]
const fn observe_id(id: u64) -> u32 {
    id as u32
}

fn transfer(
    cart: &mut impl Cartridge,
    tia: &Tia,
    pins: u8,
    riot: &mut top_riot::Riot,
    board: &mut A2600BoardState,
    proposal: Proposal,
) -> u8 {
    cart.address(proposal);
    let addr = proposal.pin_address;
    let data = match proposal.direction {
        Direction::Write(data) => {
            match Target::decode(addr) {
                Target::Tia if addr & 0x3f <= 0x2c => {
                    board.tia_write = Some([(addr & 0x3f) as u8, data]);
                }
                Target::Riot => riot.write(addr, data),
                _ => {}
            }
            data
        }
        Direction::Read => match Target::decode(addr) {
            Target::Cart => cart.read(addr, board.residue),
            Target::Riot => riot.read(addr, pins, board.switch_pins),
            Target::Tia => tia.read(addr, board.residue),
        },
    };
    cart.data(proposal, data);
    board.residue = data;
    data
}

impl Machine {
    // The test harness can drive static RIOT pins before #374 connects controllers.
    #[cfg_attr(
        not(test),
        allow(
            clippy::unused_self,
            reason = "only the test fixture drives port A before #374"
        )
    )]
    fn port_a(&self) -> u8 {
        #[cfg(test)]
        {
            self.controller_pins
        }
        #[cfg(not(test))]
        {
            0xff
        }
    }

    fn advance<X: Exec>(&mut self, exec: &mut Execution<'_, X>, from: u64, bounded: bool) {
        self.render(exec, from, bounded, &mut ());
    }

    fn catch_up(&mut self, cursor: &mut u64, to: u64, output: &mut impl FrameSink) -> bool {
        if *cursor >= to {
            return false;
        }
        let pending = self.board.tia_write.take().map(|[r, d]| (r, d));
        let end = self.tia.run(
            *cursor,
            to,
            pending,
            self.parameters.config.revision,
            output,
        );
        *cursor = to;
        end.is_some()
    }

    fn render<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        from: u64,
        bounded: bool,
        output: &mut impl FrameSink,
    ) {
        let mut cursor = from;
        let mut wrap = (from - from % COLOUR_TICKS)
            .saturating_add(u64::from(top_tia::LINE_CLOCKS - self.tia.timing.h()) * COLOUR_TICKS);
        let phase = from % CPU_TICKS;
        let mut bus = if phase == 0 {
            from
        } else {
            from - phase + (CPU_TICKS - 1)
        };
        loop {
            let at = self.board.events[0].at.map_or(bus, |tick| tick.min(bus));
            if at >= exec.stop_at {
                break;
            }
            exec.verify_cut(at);
            if self.board.events[0].at == Some(at) {
                self.catch_up(&mut cursor, at, output);
                self.apply_switches(exec, at);
                if at != bus {
                    continue;
                }
            }
            if at % CPU_TICKS == 0 {
                // Only horizontal strobes can affect arbitration or the
                // next wrap. Other writes stay at the catch-up cursor.
                if let Some([r @ (2 | 3), _]) = self.board.tia_write {
                    self.catch_up(&mut cursor, at + 1, output);
                    if r == 3 {
                        wrap = at + CPU_TICKS;
                    }
                }
                self.arbitrate(exec, at);
                bus += CPU_TICKS - 1;
                continue;
            }
            let next = at + 1;
            let access = self
                .cpu
                .in_flight()
                .is_some_and(|(p, _, _)| matches!(Target::decode(p.pin_address), Target::Tia));
            if access {
                self.catch_up(&mut cursor, at, output);
            }
            self.strobe(exec, at);
            let boundary = if access {
                // The final CC has already sampled collisions. Count its
                // wrap under the old VSYNC level before qualifying a fall.
                cursor = next;
                self.tia
                    .timing
                    .end_clock(next, self.board.tia_write.map(|[r, d]| (r, d)))
                    .is_some()
            } else {
                next == wrap && self.catch_up(&mut cursor, next, output)
            };
            if boundary && bounded {
                exec.stop_at = exec.stop_at.min(next);
            }
            if next == wrap {
                wrap = next.saturating_add(LINE_TICKS);
            }
            bus = next;
        }
        self.catch_up(&mut cursor, exec.stop_at, output);
    }

    #[cfg(test)]
    fn reference<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        from: u64,
        bounded: bool,
        output: &mut impl FrameSink,
    ) {
        let phase = from % COLOUR_TICKS;
        let mut beam = if phase == 0 {
            from
        } else {
            from - phase + (COLOUR_TICKS - 1)
        };
        loop {
            let at = self.board.events[0].at.map_or(beam, |tick| tick.min(beam));
            if at >= exec.stop_at {
                break;
            }
            exec.verify_cut(at);
            self.apply_switches(exec, at);
            if at != beam {
                continue;
            }

            if at % COLOUR_TICKS == 0 {
                let write = self
                    .board
                    .tia_write
                    .take()
                    .map(|[register, data]| (register, data));
                let raster = self.tia.timing.raster();
                let pixel = self.tia.start_clock(write, self.parameters.config.revision);
                output.span(
                    top_bus::av::Span {
                        raster,
                        start: at,
                        period: top_tia::PERIOD,
                    },
                    &[pixel],
                );
                if at % CPU_TICKS == 0 {
                    self.arbitrate(exec, at);
                }
                beam += COLOUR_TICKS - 1;
            } else {
                let next = at + 1;
                if next % CPU_TICKS == 0 {
                    self.strobe(exec, at);
                }
                let write = self
                    .board
                    .tia_write
                    .map(|[register, data]| (register, data));
                if self.tia.timing.end_clock(next, write).is_some() && bounded {
                    exec.stop_at = exec.stop_at.min(next);
                }
                if self.tia.timing.h() == 0 {
                    debug_assert_eq!(next % CPU_TICKS, 0);
                }
                beam = next;
            }
        }
    }

    fn apply_switches<X: Exec>(&mut self, exec: &mut Execution<'_, X>, at: u64) {
        let mut order = 0;
        while self.board.events[0].at == Some(at) {
            let input = core::mem::replace(&mut self.board.events[0], SwitchChange::VACANT);
            self.board.events.rotate_left(1);
            self.board.switch_pins = io::set_switch(
                self.board.switch_pins,
                input.switch,
                input.active
                    && !(input.switch == ConsoleSwitch::Colour
                        && self.parameters.config.standard == VideoStandard::Secam),
            );
            if X::OBSERVED {
                let mut payload = [0; 16];
                payload[..2].copy_from_slice(&[input.switch as u8, u8::from(input.active)]);
                exec.event(
                    0,
                    &Event::HostInput {
                        port: 0,
                        payload,
                        at,
                        order,
                    },
                );
                order += 1;
            }
        }
    }

    fn arbitrate<X: Exec>(&mut self, exec: &mut Execution<'_, X>, at: u64) {
        if let Some((request, _, _)) = self.cpu.in_flight() {
            self.cpu
                .complete(request.id, at)
                .expect("completed 6507 receipt");
            self.board.requested_at = None;
        }
        let request = self.cpu.proposal().expect("RES released");
        self.board.requested_at.get_or_insert(at);
        if self.tia.timing.held() && request.would_read_now() {
            // Report the denied arbitration once. The request remains pending
            // and its CPU phase stays fixed until horizontal release.
            if !self.cpu.was_held() {
                self.cpu
                    .hold(request.id, Lines::default())
                    .expect("read can wait");
            }
            return;
        }
        let end = at + CPU_TICKS;
        self.cpu
            .grant(request.id, at, Timing::timed(end - 1, end - 1, end))
            .expect("free 6507 bus");
        if X::OBSERVED {
            let addr = u32::from(request.logical_address);
            if request.kind == AccessKind::Opcode {
                exec.probe(&ProbeEvent::Insn {
                    master: 0,
                    pc: addr,
                    at,
                });
            }
            exec.probe(&ProbeEvent::Before {
                master: 0,
                addr,
                kind: cycle_kind(request),
                at,
            });
            exec.reserve(
                Resource::Global as u16,
                &Reservation {
                    master: 0,
                    seq: observe_id(request.id),
                    grant: Time::md(at),
                    end: Some(Time::md(end)),
                },
            );
        }
        exec.count(|c| c.masters[0].cycles += 1);
    }

    fn strobe<X: Exec>(&mut self, exec: &mut Execution<'_, X>, at: u64) {
        let pins = self.port_a();
        self.riot.clock(pins);
        let Some((request, grant, _)) = self.cpu.in_flight() else {
            return;
        };
        let result = self
            .cpu
            .effect(request.id, at, |cycle| {
                transfer(
                    &mut self.cart,
                    &self.tia,
                    pins,
                    &mut self.riot,
                    &mut self.board,
                    cycle,
                )
            })
            .expect("one strobe per grant");
        self.cpu
            .sample(request.id, at, Lines::default())
            .expect("one sample per grant");
        if X::OBSERVED {
            let kind = cycle_kind(request);
            let addr = u32::from(request.logical_address);
            let data = u32::from(result.data);
            exec.event(
                0,
                &Event::Cycle {
                    seq: observe_id(request.id),
                    target: Target::decode(request.pin_address) as u16,
                    kind,
                    addr,
                    data,
                    status: CycleStatus::Ok,
                    request: self.board.requested_at.expect("occupied bus"),
                    grant,
                    effect: at,
                    end: at + 1,
                },
            );
            exec.probe(&ProbeEvent::After {
                master: 0,
                addr,
                size: Size::Byte,
                pc: None,
                data,
                kind,
                at,
            });
        }
    }
}
