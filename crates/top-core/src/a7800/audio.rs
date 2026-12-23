// SPDX-License-Identifier: MPL-2.0
//! Board side of the canonical mono projection: the mixer itself is
//! `top_a7800::audio`.

use super::Machine;
use top_a7800::audio::RATE;
use top_bus::av::{FrameSink, PcmBatch};

pub(super) use top_a7800::audio::Mixer;

/// Bit of the listening mask above the TIA, POKEY and YM2151 lanes.
const BUPCHIP_LANE: u32 = 1 << 22;

impl Machine {
    pub(super) fn audio_edge(
        &mut self,
        at: u64,
        pcm_edge: u64,
        hz: u64,
        xm_edge: &mut u64,
        listening: Option<u32>,
        output: &mut Option<&mut dyn FrameSink>,
    ) {
        self.integrate_audio(at, listening, output);
        if at == pcm_edge {
            if listening.is_some()
                && let Some(sink) = output.as_deref_mut()
            {
                sink.a7800_listening_sample(self.mixer.width(hz));
            }
            let (first, sample) = self.mixer.close(hz);
            if let Some(sink) = output.as_deref_mut() {
                sink.pcm(PcmBatch {
                    first,
                    rate: RATE,
                    frames: &[sample],
                });
            }
            // The device's frames coincide with the board's (BupChip §13).
            if let Some(chip) = &mut self.bus.bupchip {
                chip.clock();
            }
        }
        if at == *xm_edge
            && let Some(xm) = self.bus.xm.as_mut()
        {
            xm.clock(listening.map(|mask| (mask >> 14).to_le_bytes()[0]), output);
            *xm_edge = xm.next_edge(hz);
        }
    }

    pub(super) fn integrate_audio(
        &mut self,
        at: u64,
        listening: Option<u32>,
        output: &mut Option<&mut dyn FrameSink>,
    ) {
        if let Some(mask) = listening
            && at > self.mixer.at
            && let Some(sink) = output.as_deref_mut()
        {
            let [tia0, tia1] = self.bus.tia.audio.stems();
            let tia = tia0 * u8::from(mask & 1 != 0) + tia1 * u8::from(mask & 2 != 0);
            let connector = if self.bus.control.fallback() {
                0
            } else {
                let pokey = (mask >> 2).to_le_bytes();
                let xm_pokey = (mask >> 10).to_le_bytes();
                let ym = (mask >> 14).to_le_bytes()[0];
                self.bus
                    .sound
                    .listening_level(u16::from_le_bytes([pokey[0], 0]))
                    + self.bus.xm.as_ref().map_or(0, |xm| {
                        xm.listening_level(
                            u16::from(xm_pokey[0] & 15),
                            ym,
                            sink.a7800_listening_ym(),
                        )
                    })
                    + self
                        .bus
                        .bupchip
                        .as_ref()
                        .filter(|_| mask & BUPCHIP_LANE != 0)
                        .map_or(0, |chip| chip.level())
            };
            sink.a7800_listening_interval(
                at - self.mixer.at,
                i32::from(top_tia::audio::mono_level(tia)) + connector,
            );
        }
        // The held POKEY levels are derived from the native chip states.
        let connector = if self.bus.control.fallback() {
            0
        } else {
            self.bus.sound.level()
                + self.bus.xm.as_ref().map_or(0, |xm| xm.level())
                + self.bus.bupchip.as_ref().map_or(0, |chip| chip.level())
        };
        self.mixer.integrate(at, connector);
    }
}
