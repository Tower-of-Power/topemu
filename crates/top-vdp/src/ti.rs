// SPDX-License-Identifier: MPL-2.0
//! Standalone discrete TI A-family VDP with 16 KiB fitted DRAM.
//! Behaviour source: docs/specs/sg1000/vdp.md and ADR-0015 (I-SG1a).
//! The board supplies its tick grid and already-decoded port strobes.

mod picture;
#[cfg(test)]
mod tests;

use core::num::NonZeroU32;
use top_state::{MemBlock, MemClass, MemId, StateError, Stateful, file, pod_enum, pod_struct};

use crate::sms::VideoSample;
use crate::{HackId, VideoHacks};
pub use picture::PICTURE_DOTS;
use picture::{Mode, SpriteLine};

pub const DOTS_PER_LINE: u16 = 342;
pub const ACTIVE_LINES: u16 = 192;
const INPUT_HZ: u64 = 10_738_635;
const VRAM_MASK: u16 = 0x3fff;
const FRAME: u8 = 0x80;
const OVERFLOW: u8 = 0x40;
const COLLISION: u8 = 0x20;
const TIMING: HackId = HackId::TiVdpAccessPhase;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum TiPart {
    Tms9918a,
    Tms9928a,
    Tms9929a,
}

pod_enum!(TiPart: u8 { Tms9918a = 0, Tms9928a = 1, Tms9929a = 2 });

impl TiPart {
    #[must_use]
    pub const fn lines_per_field(self) -> u16 {
        match self {
            Self::Tms9918a | Self::Tms9928a => 262,
            Self::Tms9929a => 313,
        }
    }

    #[must_use]
    pub const fn output(self) -> TiOutput {
        match self {
            Self::Tms9918a => TiOutput::Composite,
            Self::Tms9928a | Self::Tms9929a => TiOutput::Component,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TiOutput {
    Composite,
    Component,
}

/// One period of the nominal 10.738635 MHz VDP input, in board ticks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Config {
    pub part: TiPart,
    pub input_ticks: NonZeroU32,
    pub hacks: VideoHacks,
}

impl Config {
    #[must_use]
    pub const fn new(part: TiPart, input_ticks: NonZeroU32) -> Self {
        Self {
            part,
            input_ticks,
            hacks: VideoHacks::TI_DEFAULT,
        }
    }

    #[must_use]
    pub const fn dot_ticks(self) -> u64 {
        self.input_ticks.get() as u64 * 2
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PortAccess {
    ReadData,
    WriteData(u8),
    ReadStatus,
    WriteControl(u8),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    Video(VideoSample),
    HackActivated { tick: u64, id: HackId },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Past,
    DeadlineOverflow,
    DisabledHack { tick: u64, id: HackId },
}

pub struct TiVdp {
    config: Config,
    state: Scalars,
    vram: MemBlock,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Transfer {
    deadline: u64,
    address: u16,
    write: Option<u8>,
}

pod_struct!(Transfer {
    1 => deadline: u64, 2 => address: u16 => 0..0x4000, 3 => write: Option<u8>,
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
enum Timing {
    Strict,
    Enabled,
    Fired,
}

pod_enum!(Timing: u8 { Strict = 0, Enabled = 1, Fired = 2 });

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Scalars {
    part: TiPart,
    input_ticks: u32,
    timing: Timing,
    registers: [u8; 8],
    address: u16,
    second: bool,
    buffer: u8,
    transfer: Option<Transfer>,
    status: u8,
    last_sprite: u8,
    sprites: SpriteLine,
    next_dot: u64,
    cursor: u64,
    consumed_cursor: bool,
}

pod_struct!(Scalars {
    1 => part: TiPart, 2 => input_ticks: u32, 3 => timing: Timing,
    4 => registers: [u8; 8], 5 => address: u16 => 0..0x4000,
    6 => second: bool, 7 => buffer: u8, 8 => transfer: Option<Transfer>,
    9 => status: u8, 10 => last_sprite: u8 => 0..32, 11 => sprites: SpriteLine,
    12 => next_dot: u64, 13 => cursor: u64, 14 => consumed_cursor: bool,
});

impl TiVdp {
    /// Deterministic zero-filled power-on preset for the undefined storage.
    #[must_use]
    pub fn new(config: Config) -> Self {
        Self::with_block_path(config, Self::CHUNK)
    }

    #[must_use]
    pub fn with_block_path(config: Config, path: [u8; 4]) -> Self {
        Self {
            config,
            state: Self::cold_state(config),
            vram: MemBlock::new(MemId { path, key: 1 }, MemClass::Volatile, 0x4000),
        }
    }

    fn cold_state(config: Config) -> Scalars {
        Scalars {
            part: config.part,
            input_ticks: config.input_ticks.get(),
            timing: if config.hacks.used(TIMING) {
                Timing::Enabled
            } else {
                Timing::Strict
            },
            registers: [0; 8],
            address: 0,
            second: false,
            buffer: 0,
            transfer: None,
            status: 0,
            last_sprite: 31,
            sprites: SpriteLine::EMPTY,
            next_dot: 0,
            cursor: 0,
            consumed_cursor: false,
        }
    }

    /// Reapply the cold preset, preserving this instance's tracked RAM block.
    pub fn cold_reset(&mut self) {
        self.state = Self::cold_state(self.config);
        let _ = self.vram.fill(0, self.vram.len(), 0);
    }

    #[must_use]
    pub fn vram(&self) -> &[u8] {
        self.vram.bytes()
    }

    #[must_use]
    pub const fn scalars(&self) -> Scalars {
        self.state
    }

    #[must_use]
    pub const fn peek_status(&self) -> u8 {
        self.state.status
    }

    /// Logical assertion of the active-low INT output. CPU acknowledge has
    /// no effect on the VDP. Only the status port clears a pending frame.
    #[must_use]
    pub const fn irq_asserted(&self) -> bool {
        self.state.irq_asserted()
    }

    #[must_use]
    pub const fn fired_hacks(&self) -> VideoHacks {
        VideoHacks::STRICT.with(TIMING, matches!(self.state.timing, Timing::Fired))
    }

    /// Tick and (line, dot) of the next raster event.
    #[must_use]
    pub fn next_dot(&self) -> (u64, u16, u16) {
        let tick = self.state.next_dot;
        let dots = tick / self.config.dot_ticks();
        let line =
            (dots / u64::from(DOTS_PER_LINE)) % u64::from(self.config.part.lines_per_field());
        let dot = dots % u64::from(DOTS_PER_LINE);
        (
            tick,
            u16::try_from(line).unwrap_or_default(),
            u16::try_from(dot).unwrap_or_default(),
        )
    }

    /// Earliest pending device deadline for a board driving INT independently
    /// of the CPU accesses. At a shared deadline, service runs before video.
    #[must_use]
    pub fn next_event(&self) -> u64 {
        self.state.transfer.map_or(self.state.next_dot, |transfer| {
            transfer.deadline.min(self.state.next_dot)
        })
    }

    /// Advance to an exclusive cut, leaving events at the cut pending.
    ///
    /// # Errors
    /// Stops before a disabled hypothesis or unrepresentable deadline.
    pub fn advance_until(&mut self, cut: u64, mut emit: impl FnMut(Event)) -> Result<(), Error> {
        self.advance(cut, false, &mut emit)
    }

    /// Advance through the specified timestamp before a board samples INT.
    ///
    /// # Errors
    /// Stops before a disabled hypothesis or unrepresentable deadline.
    pub fn advance_through(&mut self, tick: u64, mut emit: impl FnMut(Event)) -> Result<(), Error> {
        self.advance(tick, true, &mut emit)
    }

    /// Perform one decoded strobe after processing device events at its tick.
    /// The caller orders multiple strobes at the same tick.
    ///
    /// # Errors
    /// Stops before a disabled hypothesis or unrepresentable deadline.
    pub fn access(
        &mut self,
        tick: u64,
        access: PortAccess,
        mut emit: impl FnMut(Event),
    ) -> Result<Option<u8>, Error> {
        self.advance(tick, true, &mut emit)?;
        let address = self.state.address;
        match access {
            PortAccess::ReadStatus => {
                let value = self.state.status;
                self.state.status = self.state.last_sprite;
                self.state.second = false;
                Ok(Some(value))
            }
            PortAccess::ReadData => {
                let value = self.state.buffer;
                self.request(tick, address, None, &mut emit)?;
                self.state.second = false;
                Ok(Some(value))
            }
            PortAccess::WriteData(value) => {
                self.request(tick, address, Some(value), &mut emit)?;
                self.state.second = false;
                Ok(None)
            }
            PortAccess::WriteControl(value) => {
                self.control(tick, value, &mut emit)?;
                Ok(None)
            }
        }
    }

    fn control(&mut self, tick: u64, value: u8, emit: &mut impl FnMut(Event)) -> Result<(), Error> {
        // Low-address updates on the first byte and register commands follow
        // the spec's single-source host address side effects.
        let low = self.state.address & 0xff;
        if !self.state.second {
            self.state.address = (self.state.address & 0x3f00) | u16::from(value);
            self.state.second = true;
            return Ok(());
        }
        let address = (u16::from(value & 0x3f) << 8) | low;
        match value >> 6 {
            0 => self.request(tick, address, None, emit)?,
            1 => self.state.address = address,
            2 | 3 => {
                self.state.address = address;
                self.state.registers[usize::from(value & 7)] = low.to_le_bytes()[0];
            }
            _ => unreachable!(),
        }
        self.state.second = false;
        Ok(())
    }

    fn request(
        &mut self,
        tick: u64,
        address: u16,
        write: Option<u8>,
        emit: &mut impl FnMut(Event),
    ) -> Result<(), Error> {
        let budget_ns = if !self.display_enabled() || self.in_vertical_refresh_budget(tick) {
            2_000
        } else {
            match self.mode() {
                Mode::GraphicsI | Mode::GraphicsII => 8_000,
                Mode::Text => 3_100,
                Mode::Multicolor => 3_500,
                Mode::Mixed => 2_000,
            }
        };
        let duration = self.budget_ticks(budget_ns);
        let deadline = tick.checked_add(duration).ok_or(Error::DeadlineOverflow)?;
        self.require_timing(tick, emit)?;
        self.state.transfer = Some(Transfer {
            deadline,
            address,
            write,
        });
        self.state.address = (address + 1) & VRAM_MASK;
        Ok(())
    }

    fn budget_ticks(&self, nanoseconds: u64) -> u64 {
        let ticks = u128::from(nanoseconds)
            * u128::from(INPUT_HZ)
            * u128::from(self.config.input_ticks.get());
        u64::try_from(ticks.div_ceil(1_000_000_000)).unwrap()
    }

    fn in_vertical_refresh_budget(&self, tick: u64) -> bool {
        let line_ticks = self.config.dot_ticks() * u64::from(DOTS_PER_LINE);
        let phase = tick % (line_ticks * u64::from(self.config.part.lines_per_field()));
        let frame_edge = line_ticks * u64::from(ACTIVE_LINES);
        // TI's guaranteed fast interval begins at the frame interrupt.
        // Outside it, use the conservative budget for the display mode.
        (frame_edge..frame_edge + self.budget_ticks(4_300_000)).contains(&phase)
    }

    fn advance(
        &mut self,
        tick: u64,
        inclusive: bool,
        emit: &mut impl FnMut(Event),
    ) -> Result<(), Error> {
        if tick < self.state.cursor
            || tick == self.state.cursor && !inclusive && self.state.consumed_cursor
        {
            return Err(Error::Past);
        }
        loop {
            let at = self.next_event();
            if at > tick || (at == tick && !inclusive) {
                break;
            }
            let next_dot = if self.state.next_dot == at {
                Some(
                    at.checked_add(self.config.dot_ticks())
                        .ok_or(Error::DeadlineOverflow)?,
                )
            } else {
                None
            };
            if self
                .state
                .transfer
                .is_some_and(|pending| pending.deadline == at)
            {
                self.service_transfer();
            }
            if let Some(next) = next_dot {
                self.step_dot(next, emit)?;
            }
            self.set_cursor(at, true);
        }
        self.set_cursor(tick, inclusive);
        Ok(())
    }

    fn set_cursor(&mut self, tick: u64, inclusive: bool) {
        self.state.consumed_cursor = inclusive;
        self.state.cursor = tick;
    }

    fn service_transfer(&mut self) {
        let pending = self.state.transfer.take().unwrap();
        let physical = self.physical_address(usize::from(pending.address));
        self.state.buffer = if let Some(value) = pending.write {
            let _ = self.vram.write(physical, &[value]);
            value
        } else {
            self.vram.bytes()[physical]
        };
    }

    fn require_timing(&mut self, tick: u64, emit: &mut impl FnMut(Event)) -> Result<(), Error> {
        match self.state.timing {
            Timing::Strict => Err(Error::DisabledHack { tick, id: TIMING }),
            Timing::Enabled => {
                self.state.timing = Timing::Fired;
                emit(Event::HackActivated { tick, id: TIMING });
                Ok(())
            }
            Timing::Fired => Ok(()),
        }
    }

    fn read_vram(&self, address: usize) -> u8 {
        self.vram.bytes()[self.physical_address(address)]
    }

    fn physical_address(&self, address: usize) -> usize {
        let address = address & usize::from(VRAM_MASK);
        if self.state.registers[1] & 0x80 != 0 {
            address
        } else {
            // Column: VA0..5, VA12. Row: VA6..11, VA13.
            (address & 0x203f) | ((address & 0x1000) >> 6) | ((address & 0x0fc0) << 1)
        }
    }

    const fn display_enabled(&self) -> bool {
        self.state.registers[1] & 0x40 != 0
    }
}

impl Stateful for TiVdp {
    type Scalars = Scalars;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"TIVD";
    const VERSION: u16 = 1;

    fn config(&self) -> &Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.state;
    }

    fn load_scalars(&mut self, src: &Scalars) {
        self.state = *src;
    }

    fn validate(s: &Scalars, config: &Config) -> Result<(), StateError> {
        if (s.part, s.input_ticks, s.timing != Timing::Strict)
            != (
                config.part,
                config.input_ticks.get(),
                config.hacks.used(TIMING),
            )
        {
            return Err(StateError::IncompatibleOption("TI VDP configuration"));
        }
        let pending = |tick| tick > s.cursor || tick == s.cursor && !s.consumed_cursor;
        if s.address > VRAM_MASK
            || s.last_sprite >= 32
            || !s.sprites.valid()
            || !pending(s.next_dot)
            || s.next_dot - s.cursor > config.dot_ticks()
            || s.next_dot % config.dot_ticks() != 0
            || s.transfer.is_some_and(|transfer| {
                !pending(transfer.deadline)
                    || transfer.address > VRAM_MASK
                    || s.timing != Timing::Fired
            })
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.vram);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.vram);
    }
}

impl file::FileMachine for TiVdp {
    fn visit<V: file::Visitor>(state: &mut Scalars, visitor: &mut V) -> Result<(), file::Error> {
        state.visit_file(visitor)
    }
}

impl Scalars {
    #[must_use]
    pub const fn irq_asserted(&self) -> bool {
        self.status & FRAME != 0 && self.registers[1] & 0x20 != 0
    }

    /// The raster and the pending service must belong to this exclusive cut.
    #[must_use]
    pub fn valid_at_cut(&self, cut: u64, config: Config) -> bool {
        let period = config.dot_ticks();
        self.next_dot == cut.div_ceil(period).saturating_mul(period)
            && (self.cursor < cut || self.cursor == cut && !self.consumed_cursor)
            && self.transfer.is_none_or(|t| t.deadline >= cut)
    }

    /// Visit the TI instance in a File state, standalone or in a composition.
    ///
    /// # Errors
    /// Rejects incompatible chunk versions and invalid encodings.
    pub fn visit_file<V: file::Visitor>(&mut self, visitor: &mut V) -> Result<(), file::Error> {
        visitor.instance(
            TiVdp::CHUNK,
            &file::Schema {
                tag: TiVdp::CHUNK,
                version: 1,
                previous: None,
            },
            self,
        )
    }
}
