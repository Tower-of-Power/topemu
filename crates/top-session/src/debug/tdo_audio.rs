// SPDX-License-Identifier: MPL-2.0
//! Passive 3DO DSPP and audio viewer snapshot (T-3DO-DBG2b).
//!
//! References:
//! - `crates/top-dspp/src/lib.rs:456` (FIFO status and CRC layout).
//! - `crates/top-clio/src/dspp_host.rs:19` (run-gate latches).
//! - `crates/top-clio/src/dspp_host.rs:101` (DMA enable and mode).
//! - `crates/top-core/src/tdo/audio.rs:71` (DAC resampler history).

use top_core::{
    System,
    tdo::{Tdo, prelude::*},
};
use top_host_api::{
    TdoAudioDebug, TdoAudioDmaBurst, TdoAudioDmaRequest, TdoAudioEiDebug, TdoAudioEoDebug,
    TdoAudioMeter, TdoAudioSignal, TdoDsppDebug,
};

const STATUS_ERROR: u16 = 1 << 4;
const STATUS_AUX: u16 = 1 << 5;
const EO_CRC_BASE: usize = 16;
const DSPPRLD: u16 = 0x3ef;
// Matches top_clio::DSPPGW_ERROR; duplicated because top-session does not depend on top-clio.
const DSPPGW_ERROR: u32 = 1 << 4;

/// Capture the passive DSPP and audio viewer at the current cut. FIFO
/// inspection uses peeks, and DAC inspection reuses the saved tap history.
/// The result owns its data and can be projected with different controls
/// independently of the machine.
///
/// # Panics
/// Never panics; stereo DAC channel indices are fixed to `0..2`.
#[must_use]
pub fn tdo_audio_view(system: &System<Tdo>) -> TdoAudioDebug {
    let clio = system.tdo_clio();
    let dspp = system.tdo_dspp();
    let pipe = dspp.peek_pipeline();
    let audio = system.tdo_audio();
    let madam = system.tdo_madam().state();

    let enabled = clio.audio_dma_enables();
    let requested = dspp.fifo_dma_requests();
    let dma = |crc: usize| TdoAudioDmaRequest {
        enabled: enabled & (1 << crc) != 0,
        requested: requested & (1 << crc) != 0,
    };
    let ei = core::array::from_fn(|index| {
        let status = dspp.peek_ei_status(index).unwrap_or_default();
        let fill = fifo_fill(status);
        let meter =
            measure((0..fill).filter_map(|offset| dspp.peek_ei_sample(index, offset).map(pcm)));
        TdoAudioEiDebug {
            fill,
            underflow: status & STATUS_ERROR != 0,
            end_of_dma: status & STATUS_AUX != 0,
            dma: dma(index),
            dma_eol_mode: u8::try_from(index).is_ok_and(|ch| clio.ei_dma_eol_mode(ch)),
            signal: TdoAudioSignal {
                sample: dspp.peek_ei_head(index).map_or(0, pcm),
                meter,
            },
        }
    });
    let eo = core::array::from_fn(|index| {
        let status = dspp.peek_eo_status(index).unwrap_or_default();
        let fill = fifo_fill(status);
        let meter =
            measure((0..fill).filter_map(|offset| dspp.peek_eo_sample(index, offset).map(pcm)));
        TdoAudioEoDebug {
            fill,
            overflow: status & STATUS_ERROR != 0,
            flush: status & STATUS_AUX != 0,
            dma: dma(EO_CRC_BASE + index),
            signal: TdoAudioSignal {
                sample: dspp.peek_eo_sample(index, 0).map_or(0, pcm),
                meter,
            },
        }
    });

    TdoAudioDebug {
        cut: system.cut(),
        dspp: TdoDsppDebug {
            running: dspp.running(),
            sleeping: pipe.sleeping(),
            pc: pipe.pc(),
            nr: pipe.nr(),
            semaphore: dspp.peek_semaphore(),
            reload: dspp.peek_eo(DSPPRLD),
            counter: dspp.peek_counter(),
            overrun: clio.dspp_gw() & DSPPGW_ERROR != 0,
        },
        ei,
        eo,
        active_dma: (madam.audio_beats_left() != 0).then_some(TdoAudioDmaBurst {
            channel: madam.audio_channel(),
            beats_left: madam.audio_beats_left(),
            effect: madam.audio_effect(),
        }),
        audlock: dspp.audlock(),
        audout_enabled: clio.audout_enabled(),
        dac: core::array::from_fn(|side| TdoAudioSignal {
            sample: audio.held[side],
            meter: measure(audio.taps.iter().map(|pair| pair[side])),
        }),
    }
}

fn fifo_fill(status: u16) -> u8 {
    status.to_le_bytes()[0] & 0x0f
}

fn pcm(word: u16) -> i16 {
    i16::from_ne_bytes(word.to_ne_bytes())
}

fn measure(samples: impl Iterator<Item = i16>) -> TdoAudioMeter {
    let mut peak = 0;
    let mut squares = 0u64;
    let mut count = 0u64;
    for sample in samples {
        let magnitude = sample.unsigned_abs();
        let amplitude = u64::from(magnitude);
        peak = peak.max(magnitude);
        squares += amplitude * amplitude;
        count += 1;
    }
    let mean = squares.checked_div(count).unwrap_or_default();
    TdoAudioMeter {
        peak,
        rms: u16::try_from(mean.isqrt()).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests;
