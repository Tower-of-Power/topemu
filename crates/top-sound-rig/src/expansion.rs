// SPDX-License-Identifier: MPL-2.0
//! Mega Drive expansion feeds on the canonical board audio grid.

pub use top_audio::pwm::PwmPort;
use top_audio::{
    PcmInput, PwmReconstruction,
    pwm::Pwm,
    rf5c164::{self, Pcm, WAVE_BYTES},
};
use top_state::{MemBlock, MemClass, MemId};
use top_time::Epoch;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PcmWrite {
    Register {
        reg: u8,
        value: u8,
    },
    /// One wave-RAM byte at its absolute 16-bit address
    /// (`bank << 12 | aperture offset`), exactly as
    /// `rf5c164::Pcm::write_wave` expects. This is not the bank-relative
    /// Sub-bus aperture offset the core's `Pcm::access` translates: callers
    /// bridging bus strobes must apply `(bank << 12) | (offset & 4095)`
    /// themselves before constructing this write.
    Wave {
        address: u16,
        value: u8,
    },
}

/// RF5C164 with its independent oscillator and the Mega CD reconstruction.
pub struct PcmFeed {
    chip: Pcm,
    wave: MemBlock,
    input: PcmInput,
    epoch: Epoch,
    mask: u8,
}

impl PcmFeed {
    /// Build the same nominal CD clock as the core with the supplied reset phase.
    /// # Panics
    /// Panics if the phase is outside the oscillator ratio.
    #[must_use]
    pub fn new(pal: bool, phase: u64) -> Self {
        Self {
            chip: Pcm::POWER,
            wave: MemBlock::new(
                MemId {
                    path: *b"RIG ",
                    key: 1,
                },
                MemClass::Volatile,
                WAVE_BYTES,
            ),
            input: PcmInput::SILENT,
            epoch: rf5c164::epoch(pal, phase).expect("live CD oscillator phase"),
            mask: u8::MAX,
        }
    }

    pub fn set_mask(&mut self, mask: u8) {
        self.mask = mask;
    }

    /// Apply a write at an MD reference tick, rounding back to the last CD edge.
    /// # Panics
    /// Panics if the tick exceeds the supported CD clock range.
    pub fn write_md(&mut self, at: u64, write: PcmWrite) {
        let (num, den) = self.epoch.ratio();
        let subtick =
            (u128::from(at) * u128::from(den)).saturating_sub(u128::from(self.epoch.phase()));
        self.write(u64::try_from(subtick / u128::from(num)).unwrap(), write);
    }

    fn frame(&mut self) {
        let edge = self.chip.next;
        self.chip.frame_selected(&self.wave, self.mask);
        self.input.change(edge, self.epoch, self.chip.held);
    }

    /// Apply a strobe on the native CD timeline after emitting MD grid points
    /// strictly before its instant. A coincident chip frame sees pre-write data.
    pub fn write(&mut self, edge: u64, write: PcmWrite) {
        while self.chip.next <= edge {
            self.frame();
        }
        match write {
            PcmWrite::Register { reg, value } => {
                self.chip.write_register(usize::from(reg), value, edge);
            }
            PcmWrite::Wave { address, value } => {
                self.chip.write_wave(&mut self.wave, address, value, edge);
            }
        }
    }

    /// Render one MD grid point after applying preceding CD writes.
    #[must_use]
    pub fn sample(&mut self, at: u64) -> [i32; 2] {
        while self.epoch.md_ceiling(self.chip.next) <= at {
            self.frame();
        }
        self.input.sample(at, self.epoch)
    }
}

/// 32X PWM and its reconstruction. Both use MD reference ticks.
pub struct PwmFeed {
    chip: Pwm,
    audio: PwmReconstruction,
    pal: bool,
}

impl PwmFeed {
    #[must_use]
    pub const fn new(pal: bool) -> Self {
        Self {
            chip: Pwm::POWER,
            audio: PwmReconstruction::new(0),
            pal,
        }
    }

    fn through(&mut self, at: u64) {
        loop {
            let edge = self.chip.deadline();
            if edge > at || edge == u64::MAX {
                break;
            }
            let _ = self.chip.sample_request(edge);
            if self.chip.period_due(edge) {
                self.chip.tick(edge);
                self.audio.frame(
                    edge,
                    self.chip.audio_period(),
                    self.chip.audio_source(),
                    self.pal,
                );
            }
        }
    }

    /// Apply one atomic port strobe after any coincident SH-2 timer edge.
    pub fn write_word(&mut self, at: u64, port: PwmPort, value: u16, md: bool) {
        self.through(at);
        self.chip.write_word(port, value, at, md);
        self.audio.configure(
            at,
            self.chip.audio_period(),
            self.chip.audio_source(),
            self.chip.audio_next(),
            self.pal,
        );
    }

    #[must_use]
    pub fn sample(&mut self, at: u64) -> [i32; 2] {
        self.through(at);
        self.audio.sample(at, self.pal)
    }
}
