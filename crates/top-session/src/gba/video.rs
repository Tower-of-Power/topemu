// SPDX-License-Identifier: MPL-2.0
//! Live presentation of the canonical 240×160 GBA picture (ADR-0034).
//!
//! Everything here is downstream of the field digests, savestates and movies.
//! Changing it never changes the machine.
//!
//! # Screen models
//!
//! The session keeps the model the user selected, but every model currently
//! shows the unfiltered RGB555 picture: the panel colour transfer of AGB,
//! AGS-001, AGS-101, OXY and Game Boy Player output is not calibrated yet
//! (U-2643).
//!
//! A Game Boy cartridge on a GBA (ADR-0025 §5) reads the same setting and uses
//! [`GbaScreen::gb_correction`], the Game Boy family's integer GBA matrix.
//!
//! # Frame blending
//!
//! Each displayed channel is `(current * (256 - w) + previous * w + 128) >> 8`
//! over the five-bit native channels, with `w` in Q8 and `previous` the
//! unblended picture shown before this one. A restored or reconfigured
//! session has no previous picture, so its first field is unblended.
//!
//! # References
//!
//! 1. `docs/adr/0034-gba-family.md`, identity and screen model.
//! 2. `docs/unknowns/gba.md`, U-2643.

use alloc::vec::Vec;

use top_host_api::{FrameLayout, FrameRef};

use super::Picture;
use crate::gb::GbLcdCorrection;

/// Panel the user wants the picture to look like.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GbaScreen {
    /// The original front-light-less GBA.
    #[default]
    Agb,
    /// Game Boy Advance SP with the front light.
    Ags001,
    /// Game Boy Advance SP with the backlight.
    Ags101,
    /// Game Boy Micro.
    Oxy,
    /// Game Boy Player on a television.
    GameBoyPlayer,
}

impl GbaScreen {
    /// Colour correction of this screen for a Game Boy cartridge.
    ///
    /// The three handheld panels share one matrix until they are measured
    /// (U-2643), and the Game Boy Player draws on a television. The Micro
    /// cannot run Game Boy cartridges, so that choice reads as the first GBA's
    /// screen (AGB).
    #[must_use]
    pub const fn gb_correction(self) -> GbLcdCorrection {
        match self {
            Self::Agb | Self::Ags001 | Self::Ags101 | Self::Oxy => GbLcdCorrection::Agb,
            Self::GameBoyPlayer => GbLcdCorrection::Off,
        }
    }
}

/// Integer presentation controls downstream of the canonical A/V digests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GbaPresentation {
    pub screen: GbaScreen,
    /// Previous-picture weight in Q8, from 0 to 255.
    pub blend: u8,
}

/// Blending history and the composed output.
#[derive(Default)]
pub(super) struct Display {
    previous: Vec<u8>,
    pixels: Vec<u8>,
    layout: Option<FrameLayout>,
}

impl Display {
    pub(super) fn invalidate(&mut self) {
        self.previous.clear();
        self.layout = None;
    }

    /// Compose `source` over the previously shown picture. With no weight the
    /// source is shown as it is and no history is kept.
    pub(super) fn compose(&mut self, source: &Picture, settings: GbaPresentation) {
        if settings.blend == 0 || source.layout.is_none() {
            self.invalidate();
            return;
        }
        if self.previous.len() == source.pixels.len() {
            self.pixels.clear();
            self.pixels.extend(
                source
                    .pixels
                    .chunks_exact(2)
                    .zip(self.previous.chunks_exact(2))
                    .flat_map(|(current, previous)| {
                        mix(
                            u16::from_ne_bytes([current[0], current[1]]),
                            u16::from_ne_bytes([previous[0], previous[1]]),
                            settings.blend,
                        )
                        .to_ne_bytes()
                    }),
            );
        } else {
            self.pixels.clone_from(&source.pixels);
        }
        self.previous.clone_from(&source.pixels);
        self.layout = source.layout;
    }

    pub(super) fn frame(&self) -> Option<FrameRef<'_>> {
        Some(self.layout.as_ref()?.view(&self.pixels))
    }
}

/// Weighted RGB1555 mix, one five-bit channel at a time.
fn mix(current: u16, previous: u16, weight: u8) -> u16 {
    let w = u32::from(weight);
    [0, 5, 10].into_iter().fold(0, |out, shift| {
        let a = u32::from(current >> shift & 31);
        let b = u32::from(previous >> shift & 31);
        let channel = (a * (256 - w) + b * w + 128) >> 8;
        out | u16::try_from(channel).unwrap_or(31) << shift
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use top_host_api::{PixelFormat, Ratio};

    fn picture(colour: u16) -> Picture {
        Picture {
            pixels: colour.to_ne_bytes().to_vec(),
            layout: Some(FrameLayout {
                width: 1,
                height: 1,
                pitch: 2,
                format: PixelFormat::Rgb1555,
                aspect: Ratio {
                    numerator: 1,
                    denominator: core::num::NonZeroU64::MIN,
                },
                field: None,
            }),
        }
    }

    fn shown(display: &Display) -> Vec<u8> {
        display
            .frame()
            .map_or(vec![], |frame| frame.pixels.to_vec())
    }

    #[test]
    fn blending_mixes_five_bit_channels_and_rounds() {
        // Half of red 31 and blue 31 rounds up to 16 in each channel.
        assert_eq!(mix(31 << 10, 31, 128), 16 << 10 | 16);
        assert_eq!(mix(0x7fff, 0x7fff, 192), 0x7fff);
        assert_eq!(mix(0x1234, 0x7fff, 0), 0x1234);
        // 31 * 64 / 256 = 7.75, which rounds to 8.
        assert_eq!(mix(0, 31, 64), 8);
    }

    #[test]
    fn history_is_one_picture_deep_and_invalidation_drops_it() {
        let settings = GbaPresentation {
            blend: 128,
            ..GbaPresentation::default()
        };
        let mut display = Display::default();
        display.compose(&picture(31), settings);
        assert_eq!(shown(&display), 31u16.to_ne_bytes());
        display.compose(&picture(0), settings);
        assert_eq!(shown(&display), 16u16.to_ne_bytes());
        // The history holds the unblended picture, not the composed one.
        display.compose(&picture(0), settings);
        assert_eq!(shown(&display), 0u16.to_ne_bytes());
        display.invalidate();
        assert!(display.frame().is_none());
        display.compose(&picture(31), settings);
        assert_eq!(shown(&display), 31u16.to_ne_bytes());
        display.compose(&picture(31), GbaPresentation::default());
        assert!(display.frame().is_none());
    }
}
