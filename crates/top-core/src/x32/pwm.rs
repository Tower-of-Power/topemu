// SPDX-License-Identifier: MPL-2.0
//! 32X save compatibility and core re-exports for the shared PWM device.
//!
//! Register, FIFO and timer semantics live in `crates/top-audio/src/pwm/chip.rs`;
//! output reconstruction lives in `crates/top-audio/src/pwm.rs`.

pub use top_audio::pwm::PwmView;
pub(crate) use top_audio::pwm::{Programming, Pwm};
use top_state::{StateError, pod_struct};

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
    pub(super) fn restart(self, pwm: Pwm) -> Result<Integration, StateError> {
        let period = pwm.audio_period();
        let next = pwm.audio_next();
        if let Some(next) = next {
            // Validate the legacy deadline before configure re-anchors the clock.
            next.checked_sub(u64::from(period) * u64::from(top_time::SH2_TICKS))
                .ok_or(StateError::InvalidScalar)?;
        }
        let mut audio = Integration::new(self.start);
        audio.configure(self.start, period, pwm.audio_source(), next, false);
        Ok(audio)
    }
}

pub(crate) type Integration = top_audio::PwmReconstruction;
