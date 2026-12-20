// SPDX-License-Identifier: MPL-2.0

use alloc::vec::Vec;

use crate::Time;

/// Host playback controls for Mikey channels A through D. Any solo overrides mutes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LynxAudioMix {
    pub muted: [bool; 4],
    pub solo: [bool; 4],
}

impl LynxAudioMix {
    #[must_use]
    pub fn audible(self) -> [bool; 4] {
        if self.solo.contains(&true) {
            self.solo
        } else {
            self.muted.map(|muted| !muted)
        }
    }
}

/// At the selected cut, one Mikey audio channel's registers and derived clock rates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LynxAudioVoice {
    pub lfsr: u16,
    pub tap_mask: u16,
    pub feedback: u8,
    /// `AUDxCTL`. Bits 0–2 select the prescaler or link.
    pub control: u8,
    /// `AUDxMISC` low nibble, including the DONE and borrow flags.
    pub status: u8,
    pub backup: u8,
    pub count: u8,
    pub queued_links: u32,
    pub volume: i8,
    pub output: i8,
    pub lfsr_period: u16,
    /// Steady borrow frequency, if there is a recurring source clock.
    pub shift_millihz: Option<u32>,
    /// Fundamental of the repeating LFSR pattern. Fixed points have no pitch.
    pub pattern_millihz: Option<u32>,
}

/// Recent unmasked signed DAC waveforms on the canonical 48 kHz sample grid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LynxAudioScope {
    pub first: u64,
    pub samples: Vec<[i8; 4]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LynxAudioView {
    pub cut: Time,
    pub voices: [LynxAudioVoice; 4],
    pub lynx_ii: bool,
    pub mstereo: u8,
    pub mpan: u8,
    pub atten: [u8; 4],
    pub ultrasonic_mute: u8,
    /// Effective hardware weights in left/right order, before host controls.
    pub weights: [[u8; 4]; 2],
    pub mix: LynxAudioMix,
    /// Present while the audio monitor is enabled.
    pub scope: Option<LynxAudioScope>,
}
