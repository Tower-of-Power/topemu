// SPDX-License-Identifier: MPL-2.0
//! APU composition and canonical scalar continuation.

use core::ops::{Deref, DerefMut};
use top_state::{Pod, StateError, Xxh64};
use top_time::NesTimingProfile;

use crate::{
    ApuStems, DmcDmaAction, FrameState,
    dmc::Dmc,
    frame::{FrameClock, length_reload},
    noise::Noise,
    pulse::Pulse,
    triangle::Triangle,
};

/// Digital APU silicon selection (S-NES-APU §7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum NesApuRevision {
    /// Baseline NTSC G silicon.
    Rp2a03G = 0,
    /// Late G / H silicon with the one-byte DMC duplication window.
    Rp2a03H = 1,
    /// Earliest revisionless NTSC silicon.
    Rp2a03Rev0 = 2,
    /// PAL Ricoh silicon.
    Rp2a07 = 3,
    /// Dendy clone with NTSC APU tables.
    Ua6527p = 4,
    /// Clone with exchanged 25% and 50% pulse duty selections.
    DendySwappedDuty = 5,
}

impl NesApuRevision {
    pub(crate) const fn pal(self) -> bool {
        matches!(self, Self::Rp2a07)
    }

    /// The crystal/tick profile associated with this revision.
    #[must_use]
    pub const fn timing(self) -> NesTimingProfile {
        match self {
            Self::Rp2a03G | Self::Rp2a03H | Self::Rp2a03Rev0 => NesTimingProfile::Ntsc,
            Self::Rp2a07 => NesTimingProfile::Pal,
            Self::Ua6527p | Self::DendySwappedDuty => NesTimingProfile::Dendy,
        }
    }
}

/// Serializable digital APU continuation. The board saves its PCM integrator alongside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct ApuState {
    #[id(1)]
    pub(crate) revision: u8,
    #[id(2)]
    pub(crate) frame: FrameState,
    #[id(3)]
    pub(crate) pulse: [Pulse; 2],
    #[id(4)]
    pub(crate) triangle: Triangle,
    #[id(5)]
    pub(crate) noise: Noise,
    #[id(6)]
    pub(crate) dmc: Dmc,
    #[id(7)]
    pub(crate) pending_length: [u8; 4],
}

impl ApuState {
    /// Cold power-on scalar seed.
    #[must_use]
    pub const fn cold(revision: NesApuRevision) -> Self {
        Self {
            revision: revision as u8,
            frame: FrameState::cold(),
            pulse: [Pulse::cold(); 2],
            triangle: Triangle::cold(),
            noise: Noise::cold(),
            dmc: Dmc::cold(revision),
            pending_length: [0; 4],
        }
    }

    /// Verify the encoding and the silicon-dependent timer ranges.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] on invalid or foreign state.
    pub fn validate(&self, revision: NesApuRevision) -> Result<(), StateError> {
        self.frame.validate(revision.pal())?;
        if self.revision != revision as u8
            || self.pulse.iter().any(|pulse| !pulse.valid())
            || !self.triangle.valid()
            || !self.noise.valid(revision)
            || !self.dmc.valid(revision)
            || self
                .pending_length
                .iter()
                .enumerate()
                .any(|(channel, &value)| {
                    value != 0
                        && (self.frame.channel_enable & (1 << channel) == 0
                            || !crate::frame::valid_length_reload(value))
                })
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Hash the canonical scalar encoding.
    #[must_use]
    pub fn digest(&self) -> u64 {
        let mut hash = Xxh64::new(0);
        self.put(&mut hash);
        hash.finish()
    }
}

/// Five-channel NES APU with a bus-independent DMA reader.
pub struct NesApu {
    revision: NesApuRevision,
    state: ApuState,
}

// The Core1 split-decode fixtures directly inspect the shared frame latches.
impl Deref for NesApu {
    type Target = FrameState;

    fn deref(&self) -> &FrameState {
        &self.state.frame
    }
}

impl DerefMut for NesApu {
    fn deref_mut(&mut self) -> &mut FrameState {
        &mut self.state.frame
    }
}

impl NesApu {
    /// Cold baseline G silicon, retained for the Core1 frame-counter fixtures.
    #[must_use]
    pub const fn cold() -> Self {
        Self::new(NesApuRevision::Rp2a03G)
    }

    /// Cold power-on for a selected revision.
    #[must_use]
    pub const fn new(revision: NesApuRevision) -> Self {
        Self {
            revision,
            state: ApuState::cold(revision),
        }
    }

    /// Capture all digital state, including in-flight DMC and delayed writes.
    #[must_use]
    pub const fn snapshot(&self) -> ApuState {
        self.state
    }

    /// Restore a continuation for the active revision.
    ///
    /// # Errors
    /// Rejects invalid state and foreign silicon revisions.
    pub fn restore(&mut self, state: &ApuState) -> Result<(), StateError> {
        state.validate(self.revision)?;
        self.state = *state;
        Ok(())
    }

    /// Apply warm reset, preserving the documented register and length latches.
    pub fn reset_warm(&mut self) {
        let triangle_length = self.state.frame.length_counter[2];
        let triangle_halt = self.state.frame.length_halt & 4;
        let triangle_control = self.state.triangle.control & 0x80;
        self.state.frame.reset_warm();
        self.state.frame.length_counter[2] = triangle_length;
        self.state.frame.length_halt = triangle_halt;
        self.state.pending_length = [0; 4];
        self.state.pulse = [Pulse::cold(); 2];
        self.state.triangle = Triangle::cold();
        self.state.triangle.control = triangle_control;
        self.state.noise = Noise::cold();
        self.state.dmc.reset(self.revision);
    }

    /// Execute an APU register write on the specified GET/PUT phase.
    pub fn write_reg(&mut self, addr: u16, value: u8, is_put: bool) {
        match addr {
            0x4000..=0x4007 => {
                let channel = usize::from((addr >> 2) & 1);
                self.state.pulse[channel].write(addr & 3, value);
                if addr & 3 == 3 {
                    self.queue_length(channel, value);
                }
            }
            0x4008..=0x400b => {
                self.state.triangle.write(addr, value);
                if addr == 0x400b {
                    self.queue_length(2, value);
                }
            }
            0x400c => self.state.noise.envelope.control = value & 0x3f,
            0x400e => self.state.noise.control = value & 0x8f,
            0x400f => {
                self.state.noise.envelope.start = true;
                self.queue_length(3, value);
            }
            0x4010..=0x4013 => self.state.dmc.write(addr, value),
            0x4015 => {
                self.state.dmc.enable(value & 0x10 != 0, is_put);
                self.state.frame.write_reg(addr, value, is_put);
                for (channel, pending) in self.state.pending_length.iter_mut().enumerate() {
                    if value & (1 << channel) == 0 {
                        *pending = 0;
                    }
                }
            }
            0x4017 => self.state.frame.write_reg(addr, value, is_put),
            _ => {}
        }
    }

    fn queue_length(&mut self, channel: usize, value: u8) {
        if self.state.frame.channel_enable & (1 << channel) != 0 {
            self.state.pending_length[channel] = length_reload(value);
        }
    }

    /// Advance the trailing edge of one CPU cycle and return a due DMA action.
    #[must_use]
    pub fn clock(&mut self, is_put: bool) -> Option<DmcDmaAction> {
        let previous = self.state.frame.length_counter;
        let clock = self.state.frame.tick(self.revision.pal());
        if clock != FrameClock::None {
            self.state.pulse[0].envelope.quarter();
            self.state.pulse[1].envelope.quarter();
            self.state.noise.envelope.quarter();
            self.state.triangle.quarter();
        }
        if clock == FrameClock::Half {
            self.state.pulse[0].half(true);
            self.state.pulse[1].half(false);
        }

        // A length clock sees the old halt value. A reload commits only when
        // the clock left that counter untouched.
        for (channel, (counter, old)) in self
            .state
            .frame
            .length_counter
            .iter_mut()
            .zip(previous)
            .enumerate()
        {
            let reload = core::mem::take(&mut self.state.pending_length[channel]);
            if reload != 0 && *counter == old {
                *counter = reload;
            }
        }
        self.state.frame.length_halt = ((self.state.pulse[0].envelope.control >> 5) & 1)
            | ((self.state.pulse[1].envelope.control >> 4) & 2)
            | ((self.state.triangle.control >> 5) & 4)
            | ((self.state.noise.envelope.control >> 2) & 8);
        if !is_put {
            self.state.pulse[0].tick();
            self.state.pulse[1].tick();
            self.state.noise.tick(self.revision);
        }
        self.state.triangle.tick(self.state.frame.length_counter[2]);
        self.state.dmc.tick(self.revision, is_put)
    }

    /// Side-effect-free status, including the board's retained data-bus bit 5.
    #[must_use]
    pub const fn peek_status(&self, open_bus: u8) -> u8 {
        self.state.frame.peek_status(open_bus) | self.state.dmc.status()
    }

    /// Acknowledge frame IRQ and return status. DMC IRQ remains asserted.
    pub fn read_status(&mut self, open_bus: u8, is_put: bool) -> u8 {
        self.state.frame.read_status(open_bus, is_put) | self.state.dmc.status()
    }

    /// Wired OR of Frame and DMC interrupt sources.
    #[must_use]
    pub const fn irq_asserted(&self) -> bool {
        self.state.frame.irq_asserted() || self.state.dmc.irq()
    }

    /// Physical sample-reader address for a start action.
    #[must_use]
    pub const fn read_address(&self) -> u16 {
        self.state.dmc.address()
    }

    /// Receive the byte read by the arbiter, if the reader still owns the request.
    pub fn deliver_dma_byte(&mut self, byte: u8) {
        self.state.dmc.deliver(byte, self.revision);
    }

    /// Current native DAC codes, held until the next register or timer edge.
    #[must_use]
    pub fn stems(&self) -> ApuStems {
        let [p1, p2, _, noise] = self.state.frame.length_counter;
        let swapped = self.revision == NesApuRevision::DendySwappedDuty;
        ApuStems {
            pulse1: self.state.pulse[0].output(p1, true, swapped),
            pulse2: self.state.pulse[1].output(p2, false, swapped),
            triangle: self.state.triangle.level,
            noise: self.state.noise.output(noise),
            dmc: self.state.dmc.level,
        }
    }

    /// Side-effect-free inspection snapshot of all five channels and the frame counter.
    #[must_use]
    pub fn debug_snapshot(&self) -> crate::ApuDebugSnapshot {
        crate::debug::snapshot(self.revision, &self.state)
    }
}
