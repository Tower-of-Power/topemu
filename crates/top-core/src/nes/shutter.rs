// SPDX-License-Identifier: MPL-2.0
//! Famicom 3D System (HVC-031 glasses and HVC-032 adapter)
//!
//! The adapter uses DA-15 pin 11 to open one LCD shutter at a time.
//!
//! Register map:
//! `$4016` write D1 / OUT1: 0 opens the left eye, 1 opens the right eye.
//!
//! 1. `OUT1` reaches the adapter at the APU GET-to-PUT boundary. Until the
//!    first committed write there is no shutter selection for presentation.
//! 2. Presentation samples the eye at scanline 0, dot 0. Writes during active
//!    video affect the live selection and apply to the next picture tag.
//!
//! U-1179 tracks LCD response, static drive, and DA-15 pass-through. The
//! session attaches the presentation adapter through its 3-D viewing option.
//!
//! Reference: the Stage 1 spec in `crates/top-io/src/nes_famibasic.rs:370`, section 6.
//! `OUT1` polarity is single-source. Picture tagging follows U-1179.

use top_state::Pod;

use crate::sms::ShutterEye;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(super) struct Shutter {
    #[id(1)]
    pub(super) write_pending: bool,
    #[id(2)]
    pub(super) write_seen: bool,
    #[id(3)]
    pub(super) picture_eye: Option<ShutterEye>,
    #[id(4)]
    pub(super) reset_generation: u64,
}

impl Shutter {
    /// Start with no committed write or sampled picture eye.
    pub(super) const fn cold() -> Self {
        Self {
            write_pending: false,
            write_seen: false,
            picture_eye: None,
            reset_generation: 0,
        }
    }

    /// Clear the latches and invalidate presentation history.
    pub(super) fn reset(&mut self) {
        let reset_generation = self.reset_generation.wrapping_add(1);
        *self = Self::cold();
        self.reset_generation = reset_generation;
    }

    /// Record any pending write when the board commits the `OUT` lines.
    pub(super) fn commit(&mut self) {
        self.write_seen |= core::mem::take(&mut self.write_pending);
    }

    /// Decode the committed `OUT1` level once the game has driven the latch.
    pub(super) const fn live_eye(self, out_latched: u8) -> Option<ShutterEye> {
        if !self.write_seen {
            None
        } else if out_latched & 0x02 == 0 {
            Some(ShutterEye::Left)
        } else {
            Some(ShutterEye::Right)
        }
    }
}
