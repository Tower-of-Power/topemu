// SPDX-License-Identifier: MPL-2.0
//! SMS, Game Gear and discrete SG/SC board audio.
//!
//! Used in Master System, Mark III, Game Gear, SG-1000 and SC-3000.
//!
//! The PSG runs at the Z80 input rate. The Japanese SMS clocks its YM2413
//! at that rate and accumulates one rotation of multiplexed pins before
//! holding the resulting sample alongside the PSG on the 48 kHz grid.
//!
//! | Write port | Function |
//! |------------|----------|
//! | $7E/$7F and mirrors | PSG data |
//! | $06 (GG) | Headphone mask, left high nibble and right low nibble |
//! | $F0/$F1 (Japanese SMS) | YM2413 address/data |
//! | $F2 (Japanese SMS) | FM unit audio control |
//!
//! 1. Sega VDP PSG boards use the direct-boot seed. Discrete boards use
//!    the SN76489A power-on state. PAL SC has an independent PSG oscillator.
//! 2. Mono feeds both sides. GG headphones mask channels independently.
//!    On the Japanese SMS, control bit 0 enables FM. Values 1 and 2 mute PSG.
//! 3. Advance through the effect tick before a coincident CPU port write.
//!    A sample at the strobe uses the signal integrated up to that edge.
//! 4. Digital full scale reserves four PSG channels plus the maximum
//!    YM2413 contribution when fitted. Keep the gain fixed across $F2
//!    writes, including writes inside an output interval (project policy).
//!    Enhanced PSG uses the same gain for native stems. An echo that
//!    drives the sum above full scale saturates at the final conversion.
//!
//! Known unknowns: U-0449 tracks relative FM gain on the Japanese board.
//!
//! References: `SMS system, §§4–6` (`crates/top-core/src/sms/mod.rs`),
//! `SG/SC system` (`crates/top-core/src/sms/mod.rs`),
//! `YM2413` (`crates/top-ym2413/src/lib.rs`), and the previous board feed
//! in `128aff7:crates/top-core/src/sms/audio.rs:150–275`.

mod fm;

pub use fm::{Fm, MAX_LEVEL};
use top_psg::{Psg, PsgConfig, Variant};
use top_time::{PalScClock, Z80_TICKS};
pub use top_ym2413::OutputSource;

use crate::PsgMixer;

const Z: u64 = Z80_TICKS as u64;

/// Audio profiles shared by the console and sound rig.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Board {
    SmsNtsc,
    SmsPal,
    SmsFm,
    GameGear,
    Sg1000,
    Sc3000Pal,
}

impl Board {
    #[must_use]
    pub const fn has_fm(self) -> bool {
        matches!(self, Self::SmsFm)
    }

    #[must_use]
    pub const fn ticks_per_second(self) -> u64 {
        match self {
            Self::Sg1000 => 10_738_635 * 15,
            Self::Sc3000Pal => PalScClock::TICKS_PER_SECOND,
            _ => crate::md::ticks_per_second(matches!(self, Self::SmsPal)),
        }
    }

    #[must_use]
    pub const fn psg_config(self) -> PsgConfig {
        PsgConfig {
            variant: match self {
                Self::Sg1000 | Self::Sc3000Pal => Variant::Sn76489A,
                _ => Variant::SegaVdp,
            },
        }
    }

    #[must_use]
    pub const fn boot_psg(self) -> Psg {
        let config = self.psg_config();
        match config.variant {
            Variant::Sn76489A => Psg::power_on(config),
            _ => Psg::sms_direct_boot(config),
        }
    }

    #[must_use]
    pub const fn psg_routes(self, gg_stereo: u8, fm_control: u8) -> [u8; 2] {
        if matches!(self, Self::GameGear) {
            [gg_stereo >> 4, gg_stereo & 0x0f]
        } else {
            let mute = self.has_fm() && matches!(fm_control, 1 | 2);
            [if mute { 0 } else { 0x0f }; 2]
        }
    }
}

#[must_use]
pub const fn fm_enabled(control: u8) -> bool {
    control & 1 != 0
}

/// Optional host projection. Canonical playback supplies no effects.
pub trait PsgEffects {
    fn before_span(&mut self, psg: &Psg, hz: u64);
    fn project(&self, levels: &mut [i16; 4]);
    fn clock(&mut self, psg: &mut Psg, elapsed: u64);
    fn sampled(&mut self);
}

impl PsgEffects for () {
    fn before_span(&mut self, _: &Psg, _: u64) {}
    fn project(&self, _: &mut [i16; 4]) {}
    fn clock(&mut self, psg: &mut Psg, elapsed: u64) {
        psg.advance_master_ticks(elapsed);
    }
    fn sampled(&mut self) {}
}

#[must_use]
pub fn levels(
    psg: &Psg,
    effects: Option<&impl PsgEffects>,
    fm: Option<&Fm>,
    routes: [u8; 2],
    fm_on: bool,
) -> [i16; 2] {
    let mut psg = psg.channel_levels_milli();
    if let Some(effects) = effects {
        effects.project(&mut psg);
    }
    let fm = fm.filter(|_| fm_on).map_or(0, Fm::level);
    routes.map(|mask| {
        psg.into_iter()
            .enumerate()
            .filter(|(channel, _)| mask & (1 << channel) != 0)
            .map(|(_, level)| level)
            .sum::<i16>()
            + fm
    })
}

/// Borrows chips and mixer history so state and resets remain host owned.
pub struct SmsAudioFrontEnd<'a, E> {
    pub psg: &'a mut Psg,
    pub fm: Option<&'a mut Fm>,
    pub fm_solo: Option<OutputSource>,
    pub mixer: &'a mut PsgMixer,
    pub effects: Option<&'a mut E>,
    pub hz: u64,
}

impl<E: PsgEffects> SmsAudioFrontEnd<'_, E> {
    /// Clock the board through `to` and emit frames, including a grid tie.
    pub fn advance_through(
        &mut self,
        to: u64,
        routes: [u8; 2],
        fm_on: bool,
        reset_at: u64,
        mut emit: impl FnMut(u64, [i16; 2]),
    ) {
        if self.hz == PalScClock::TICKS_PER_SECOND {
            self.advance_pal_sc(to, routes, reset_at, emit);
            return;
        }
        let full_scale = if self.fm.is_some() {
            PsgMixer::FULL_SCALE + MAX_LEVEL.unsigned_abs()
        } else {
            PsgMixer::FULL_SCALE
        };
        let mut fm_at = self.fm.as_deref().map_or(u64::MAX, Fm::next_sample);
        loop {
            let sample_at = self.mixer.next_tick(self.hz);
            let end = sample_at.min(to);
            while self.mixer.at() < end {
                if let Some(effects) = &mut self.effects {
                    effects.before_span(self.psg, self.hz);
                }
                let at = self.mixer.at();
                let elapsed = (end.min(fm_at) - at).min(self.psg.ticks_until_input());
                let levels = levels(
                    self.psg,
                    self.effects.as_deref(),
                    self.fm.as_deref(),
                    routes,
                    fm_on,
                );
                self.mixer.hold_until(at + elapsed, levels);
                if let Some(effects) = &mut self.effects {
                    effects.clock(self.psg, elapsed);
                } else {
                    self.psg.advance_master_ticks(elapsed);
                }
                if at + elapsed == fm_at
                    && let Some(fm) = &mut self.fm
                {
                    fm.advance_through(fm_at, self.fm_solo);
                    fm_at = fm.next_sample();
                }
            }
            if end == sample_at {
                let index = self.mixer.index();
                let frame = self.mixer.sample_with_full_scale(self.hz, full_scale);
                if let Some(effects) = &mut self.effects {
                    effects.sampled();
                }
                emit(index, frame);
            }
            if end == to {
                break;
            }
        }
        if let Some(fm) = &mut self.fm {
            fm.advance_through(to, self.fm_solo);
        }
    }

    fn advance_pal_sc(
        &mut self,
        to: u64,
        routes: [u8; 2],
        reset_at: u64,
        mut emit: impl FnMut(u64, [i16; 2]),
    ) {
        let period = u64::from(PalScClock::CPU_PSG_PERIOD.get());
        // Admit only complete PSG inputs. Keep fractional phase in the cursor.
        let mut input = self
            .mixer
            .at()
            .checked_add(period - self.mixer.at().saturating_sub(reset_at) % period);
        loop {
            let sample = self.mixer.next_tick(self.hz);
            let end = sample.min(to);
            while self.mixer.at() < end {
                let at = input.unwrap_or(u64::MAX).min(end);
                let levels = levels(self.psg, self.effects.as_deref(), None, routes, false);
                self.mixer.hold_until(at, levels);
                if input == Some(at) {
                    self.psg.advance_master_ticks(Z);
                    input = at.checked_add(period);
                }
            }
            if end == sample {
                emit(self.mixer.index(), self.mixer.sample(self.hz));
            }
            if end == to {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn japanese_sms_reserves_fm_headroom_across_routing_changes() {
        let hz = Board::SmsFm.ticks_per_second();
        let mut mixer = PsgMixer::SILENT;
        assert_eq!(mixer.sample(hz), [0; 2]);
        // Finish a held interval at a routing write. Even when the next
        // span mutes FM, the previous sum must keep the same scale.
        for (level, expected) in [(4000, 16221), (8079, 32762), (8080, 32767)] {
            let edge = mixer.next_tick(hz);
            mixer.hold_until(edge, [level; 2]);
            let mut fm = Fm::power_on(edge);
            let mut feed = SmsAudioFrontEnd::<()> {
                psg: &mut Board::SmsFm.boot_psg(),
                fm: Some(&mut fm),
                fm_solo: None,
                mixer: &mut mixer,
                effects: None,
                hz,
            };
            let mut frame = None;
            feed.advance_through(edge, [15; 2], false, 0, |_, pcm| frame = Some(pcm));
            assert_eq!(frame, Some([expected; 2]));
        }
    }
}
