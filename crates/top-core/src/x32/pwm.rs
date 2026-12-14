// SPDX-License-Identifier: MPL-2.0
//! 32X save compatibility and core re-exports for the shared PWM device.
//!
//! Register, FIFO and timer semantics live in `crates/top-audio/src/pwm/chip.rs`;
//! output reconstruction lives in `crates/top-audio/src/pwm.rs`.

pub use top_audio::pwm::PwmView;
pub(crate) use top_audio::pwm::{Programming, Pwm};
use top_state::pod_struct;

#[derive(Clone, Copy, Default)]
pub(super) struct LegacyIntegration {
    start: u64,
    at: u64,
    fall: [Option<u64>; 2],
    area: [i64; 2],
}
pod_struct!(LegacyIntegration {1 => start: u64, 2 => at: u64, 3 => fall: [Option<u64>;2], 4 => area: [i64;2]});

impl LegacyIntegration {
    #[cfg(test)]
    pub(super) fn at_grid(start: u64) -> Self {
        Self {
            start,
            at: start,
            fall: [None; 2],
            area: [0; 2],
        }
    }
    pub(super) fn restart(self, pwm: Pwm) -> Integration {
        let mut audio = Integration::new(self.start);
        audio.configure(
            self.start,
            pwm.audio_period(),
            pwm.audio_source(),
            pwm.audio_next(),
            false,
        );
        audio
    }
}

pub(crate) type Integration = top_audio::PwmReconstruction;
