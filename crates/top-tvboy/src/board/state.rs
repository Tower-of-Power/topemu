// SPDX-License-Identifier: MPL-2.0
//! A cut between arbitrary crystal edges. The pending physical address
//! and port levels must agree with the cartridge, and the beam and pulse
//! with elapsed time. The 6116 has its own write-tracked block.

use top_m6801::{M6801, Phase, Target};
use top_mc6847::{FS_LOW_START_LINE, Mc6847};
use top_state::{Pod, StateError};

use super::Board;
use crate::{
    CLOCK_TICKS, DECAY_TICKS, DOT_TICKS, FIELD_TICKS, IRQ_TICKS, Inputs, LINE_TICKS, Sound, Variant,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct BoardState {
    #[id(1)]
    tick: u64,
    #[id(2)]
    phase_origin: u8,
    #[id(3)]
    pending: Option<u16>,
    #[id(4)]
    irq_end: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Contacts {
    #[id(1)]
    closed: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Scalars {
    #[id(1)]
    pub board: BoardState,
    #[id(2)]
    pub cpu: top_m6801::Snapshot,
    #[id(3)]
    pub video: top_mc6847::Snapshot,
    #[id(4)]
    pub sound: Sound,
    #[id(5)]
    pub inputs: Contacts,
}

impl Scalars {
    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.board.tick
    }

    fn devices(&self, part: Variant) -> Result<(M6801, Mc6847), StateError> {
        let cpu = M6801::from_snapshot(part, &self.cpu)?;
        let video = Mc6847::from_snapshot(&self.video)?;
        let tick = self.tick();
        if tick > u64::MAX - DECAY_TICKS || self.board.phase_origin >= 4 {
            return Err(StateError::InvalidScalar);
        }

        let clocks = tick.div_ceil(CLOCK_TICKS);
        let origin = u64::from(self.board.phase_origin);
        let bus = cpu.signals();
        let pending = (bus.target == Target::External && bus.phase != Phase::Address)
            .then(|| bus.external_address(0xff));
        let next = tick.next_multiple_of(DOT_TICKS) % FIELD_TICKS;
        let beam = u64::from(video.line()) * LINE_TICKS + u64::from(video.dot()) * DOT_TICKS;
        let fs = u64::from(FS_LOW_START_LINE) * LINE_TICKS;
        let position = tick % FIELD_TICKS;
        let irq_end =
            (position > fs && position <= fs + IRQ_TICKS).then(|| tick - position + fs + IRQ_TICKS);

        if clocks < origin
            || (clocks - origin) % 4 != u64::from(bus.phase as u8)
            || self.board.pending != pending
            || self.board.irq_end != irq_end
            || video.ms_low()
            || video.pins().gm2()
            || video.pins().inv()
            || next != beam
            || (beam == 0 && video.signals().hs_low != (tick != 0))
            || self.inputs.closed & 8 != 0
            || !self.sound.valid(tick, bus.p1.resolve(0))
        {
            return Err(StateError::InvalidScalar);
        }
        Ok((cpu, video))
    }

    /// # Errors
    /// Rejects inconsistent phases, wiring, pulse or sample deadlines.
    pub fn validate(&self, part: Variant) -> Result<(), StateError> {
        self.devices(part).map(|_| ())
    }
}

impl Board {
    #[must_use]
    pub fn scalars(&self) -> Scalars {
        Scalars {
            board: BoardState {
                tick: self.tick,
                phase_origin: self.phase_origin,
                pending: self.pending,
                irq_end: self.irq_end,
            },
            cpu: self.mcu().snapshot(),
            video: self.vdg.snapshot(),
            sound: self.sound,
            inputs: Contacts {
                closed: self.inputs.0,
            },
        }
    }

    /// Load the powered devices without touching either attachment or VRAM.
    ///
    /// # Errors
    /// Leaves the board unchanged if any scalar fails validation.
    pub fn restore_scalars(&mut self, s: &Scalars) -> Result<(), StateError> {
        let (cpu, video) = s.devices(self.slot.variant())?;
        self.slot.mcu = cpu;
        self.vdg = video;
        self.tick = s.tick();
        self.next_dot = self.tick.next_multiple_of(DOT_TICKS);
        self.phase_origin = s.board.phase_origin;
        self.pending = s.board.pending;
        self.irq_end = s.board.irq_end;
        self.inputs = Inputs(s.inputs.closed);
        self.sound = s.sound;
        Ok(())
    }
}
