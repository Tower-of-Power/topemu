// SPDX-License-Identifier: MPL-2.0
//! Retained connector and TIA write candidates, with Sally pin samples.

use top_core::a7800::{A7800DebugExt, A7800Ext, BoardEvent, PokeyDebugView, bupchip::BupChip};
use top_host_api::{
    A7800AudioMix, A7800AudioView, A7800BupChipAudio, A7800BupChipVoice, A7800Page,
    A7800PokeyAudio, A7800Probe, A7800Ym2151Audio, A7800Ym2151Channel, DebugError,
};
use top_time::A7800Timebase;

use super::collect::{Capture, Collect, page_capture};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Event(pub BoardEvent);

pub(super) type Collector = Capture<Event>;

/// The capture registered to this workspace page, when subscribed.
#[must_use]
pub fn capture(probe: &dyn A7800Probe) -> Option<&Capture<Event>> {
    page_capture(probe, A7800Page::Audio)
}

impl Collect for Event {
    const LIMIT: usize = 96 * 1024;

    fn capture(event: BoardEvent) -> Option<Self> {
        match event {
            BoardEvent::CpuStrobe {
                proposal:
                    top_core::a7800::SallyProposal {
                        direction: top_core::a7800::SallyDirection::Write(_),
                        ..
                    },
                ..
            }
            | BoardEvent::CpuSample { .. } => Some(Self(event)),
            _ => None,
        }
    }
}

impl super::A7800Session {
    /// Current TIA channel and fitted cartridge POKEY views at the same cut.
    ///
    /// # Errors
    /// Refuses debug access under an integrity claim.
    pub fn a7800_debug_sound(
        &self,
    ) -> Result<
        (
            top_core::a7800::TiaSoundView,
            [Option<top_core::a7800::PokeyDebugView>; 2],
        ),
        top_host_api::DebugError,
    > {
        self.admit_debug()?;
        Ok((
            self.system.a7800_tia_sound(),
            self.system.a7800_pokey_debug(),
        ))
    }
}

impl super::A7800Session {
    pub(super) fn audio_view(&self) -> Result<A7800AudioView, DebugError> {
        let (tia, pokey) = self.a7800_debug_sound()?;
        let hz = self.system.a7800_timebase().ticks_per_second();
        Ok(A7800AudioView {
            tia: crate::tia::sound(&tia, hz, A7800Timebase::TIA_COLOUR),
            pokey: pokey
                .map(|chip| chip.map(|chip| pokey_view(chip, hz * 1000 / A7800Timebase::CPU_FAST))),
            xm_pokey: self
                .system
                .a7800_xm_pokey_debug()
                .map(|(chip, rate)| pokey_view(chip, rate)),
            ym2151: self
                .system
                .a7800_xm_ym2151()
                .zip(self.system.a7800_xm_ym2151_audio())
                .map(|(ym, stereo)| {
                    let registers = ym.registers();
                    let (timers, key_on) = ym.debug_status();
                    A7800Ym2151Audio {
                        channels: core::array::from_fn(|i| A7800Ym2151Channel {
                            routing: registers[0x20 + i],
                            key_code: registers[0x28 + i],
                            key_fraction: registers[0x30 + i] >> 2,
                            key_on: key_on[i],
                        }),
                        timers,
                        status: ym.read(1),
                        stereo,
                    }
                }),
            bupchip: self.system.a7800_bupchip().map(bupchip_view),
            mix: self.capture.audio_mix().unwrap_or_default(),
        })
    }

    pub(super) fn set_audio_panel(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled {
            self.admit_debug()?;
            if self.capture.audio_mix().is_none() {
                self.debugger();
                self.capture
                    .configure_listening(Some(A7800AudioMix::default()), None);
            }
        } else {
            self.capture.configure_listening(None, None);
        }
        Ok(())
    }

    pub(super) fn set_audio_mix(&mut self, mix: A7800AudioMix) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.capture.audio_mix().is_none() {
            return Err(DebugError::Unavailable);
        }
        let pokey = self.system.a7800_pokey_debug();
        let fitted = 3
            | (u32::from(pokey[0].is_some()) * 0x3c)
            | (u32::from(pokey[1].is_some()) * 0x3c0)
            | (u32::from(self.system.a7800_xm_ym2151().is_some()) * 0x003f_fc00)
            | (u32::from(self.system.a7800_bupchip().is_some()) << 22);
        let mix = A7800AudioMix {
            muted: mix.muted & fitted,
            solo: mix.solo & fitted,
        };
        let enabled = mix.enabled(fitted);
        self.capture
            .configure_listening(Some(mix), (enabled != fitted).then_some(enabled));
        Ok(())
    }
}

fn bupchip_view(chip: &BupChip) -> A7800BupChipAudio {
    let player = chip.player();
    A7800BupChipAudio {
        song: player.song(),
        volume: player.amplitude(),
        paused: player.paused(),
        voices: player.voices().map(|voice| A7800BupChipVoice {
            active: voice.active,
            sounding: voice.sounding,
            instrument: voice.instrument,
            level: voice.level,
            pan: voice.pan,
            position: voice.position,
        }),
        stereo: chip.stereo(),
    }
}

fn pokey_view(chip: PokeyDebugView, clock_millihertz: u64) -> A7800PokeyAudio {
    A7800PokeyAudio {
        audctl: chip.audctl,
        audf: chip.audf,
        audc: chip.audc,
        counters: chip.counters,
        stems: chip.output.stems,
        pitch_millihertz: core::array::from_fn(|i| pokey_pitch(&chip, i, clock_millihertz)),
    }
}

// Timer periods and waveform routing follow POKEY quirks 2, 3 and 6.
// Use the fitted chip's nominal input clock. Cartridge Φ2 can stretch,
// while XM POKEY runs at a fixed crystal-derived rate.
fn pokey_pitch(chip: &PokeyDebugView, i: usize, clock_millihertz: u64) -> Option<u64> {
    let control = chip.audctl;
    let audc = chip.audc[i];
    if chip.skctl.trailing_zeros() >= 2
        || (i < 2 && chip.skctl & 8 != 0)
        || audc & 0xa0 != 0xa0
        || audc.trailing_zeros() >= 4
        || audc & 0x10 != 0
        || (i < 2 && control & (4 >> i) != 0)
    {
        return None;
    }
    let low = i & !1;
    let joined = control & (0x10 >> (low / 2)) != 0;
    let fast = control & (0x40 >> (low / 2)) != 0 && (i == low || joined);
    let divisor = if control & 1 == 0 { 28 } else { 114 };
    let period = if joined && i == low {
        if chip.audf[low + 1] != 0 {
            return None;
        }
        // Every low pulse belongs to a paired reload, with the extra
        // three clocks before the high borrow completes.
        if fast {
            u64::from(chip.audf[low]) + 7
        } else {
            (u64::from(chip.audf[low]) + 1) * divisor
        }
    } else if joined {
        let count = u64::from(u16::from_le_bytes([chip.audf[low], chip.audf[i]]));
        if fast {
            count + 7
        } else {
            (count + 1) * divisor
        }
    } else if fast {
        u64::from(chip.audf[i]) + 4
    } else {
        (u64::from(chip.audf[i]) + 1) * divisor
    };
    Some(clock_millihertz / (2 * period))
}
