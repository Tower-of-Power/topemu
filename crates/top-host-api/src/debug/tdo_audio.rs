// SPDX-License-Identifier: MPL-2.0
//! Passive 3DO DSPP and audio monitoring data.

use crate::Time;

/// Peak and RMS in signed 16-bit PCM magnitude units (`0..=32768`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TdoAudioMeter {
    pub peak: u16,
    /// Integer square root of the mean square, rounded down.
    pub rms: u16,
}

/// A channel's current monitoring sample and its meter window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TdoAudioSignal {
    pub sample: i16,
    pub meter: TdoAudioMeter,
}

/// DSPP execution and host interface at the current cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TdoDsppDebug {
    pub running: bool,
    pub sleeping: bool,
    pub pc: u16,
    /// Last fetched DSPP instruction word.
    pub nr: u16,
    /// Host mailbox status in bits `19:16` and data in bits `15:0`.
    pub semaphore: u32,
    pub reload: u16,
    pub counter: u16,
    /// Sticky overrun error from CLIO's `DSPPGW`.
    pub overrun: bool,
}

/// Audio DMA requester state for one MADAM channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TdoAudioDmaRequest {
    /// Channel is enabled by CLIO's `DMAREQEN`.
    pub enabled: bool,
    /// DSPP FIFO request before CLIO enable gating.
    pub requested: bool,
}

/// Current MADAM audio DMA burst.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TdoAudioDmaBurst {
    /// CRC channel number (`0..=12` for EI and `16..=19` for EO).
    pub channel: u8,
    pub beats_left: u8,
    /// Scheduled effect edge of a granted beat, in reference ticks.
    pub effect: Option<u64>,
}

/// RAM-to-DSPP input FIFO.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TdoAudioEiDebug {
    pub fill: u8,
    pub underflow: bool,
    pub end_of_dma: bool,
    pub dma: TdoAudioDmaRequest,
    /// True for end-of-loop IRQ mode. False for end-of-data plus empty FIFO.
    pub dma_eol_mode: bool,
    /// Presented EI latch and meter of occupied queue slots, interpreted as signed PCM.
    pub signal: TdoAudioSignal,
}

/// DSPP-to-RAM output FIFO.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TdoAudioEoDebug {
    pub fill: u8,
    pub overflow: bool,
    pub flush: bool,
    pub dma: TdoAudioDmaRequest,
    /// Oldest word (zero if empty) and meter of occupied slots, interpreted as signed PCM.
    pub signal: TdoAudioSignal,
}

/// Read-only 3DO audio snapshot at an exclusive emulation cut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TdoAudioDebug {
    pub cut: Time,
    pub dspp: TdoDsppDebug,
    pub ei: [TdoAudioEiDebug; 13],
    pub eo: [TdoAudioEoDebug; 4],
    /// Active MADAM audio DMA burst, if one is currently in flight.
    pub active_dma: Option<TdoAudioDmaBurst>,
    /// DSPP frame restarts are synchronized to `AUDWS`.
    pub audlock: bool,
    /// Live CLIO digital serial output enable.
    pub audout_enabled: bool,
    /// Effective DAC pair in left/right order. Meters use the most recent eight
    /// DAC slots in the resampler history, including silence and held samples.
    pub dac: [TdoAudioSignal; 2],
}

/// Presentation controls for one channel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TdoAudioChannelControl {
    pub muted: bool,
    pub solo: bool,
}

/// Viewer-only mute and solo controls. Mute wins over solo for the same
/// channel. Any solo restricts the projection to soloed channels.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TdoAudioMixControl {
    pub ei: [TdoAudioChannelControl; 13],
    pub eo: [TdoAudioChannelControl; 4],
    /// DAC left and right.
    pub dac: [TdoAudioChannelControl; 2],
}

/// Projected monitoring signal and gate state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TdoAudioChannelMonitor {
    /// The channel passes the mute and solo gate. FIFO taps enter stereo when soloed.
    pub audible: bool,
    pub signal: TdoAudioSignal,
}

/// View-only channel meters and instantaneous stereo monitoring mix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TdoAudioMonitor {
    pub ei: [TdoAudioChannelMonitor; 13],
    pub eo: [TdoAudioChannelMonitor; 4],
    pub dac: [TdoAudioChannelMonitor; 2],
    pub stereo: [i16; 2],
}

impl TdoAudioDebug {
    /// Project the monitoring channels from a snapshot. Muted or excluded
    /// channels produce zero samples and meters.
    ///
    /// The default stereo mix is the effective DAC pair. Soloed FIFO taps
    /// are auditioned in mono across both sides and summed with any soloed
    /// DAC sides, saturating once per side. FIFO taps are DSPP inputs and
    /// RAM-bound outputs, so their controls cannot isolate individual
    /// contributions to the guest's DAC mix.
    #[must_use]
    pub fn monitor(&self, mix: &TdoAudioMixControl) -> TdoAudioMonitor {
        let any_solo = mix
            .ei
            .iter()
            .chain(&mix.eo)
            .chain(&mix.dac)
            .any(|ch| ch.solo);
        let ei = project_channels(self.ei.each_ref().map(|ch| ch.signal), &mix.ei, any_solo);
        let eo = project_channels(self.eo.each_ref().map(|ch| ch.signal), &mix.eo, any_solo);
        let dac = project_channels(self.dac, &mix.dac, any_solo);

        let fifo_sum: i32 = ei
            .iter()
            .chain(&eo)
            .zip(mix.ei.iter().chain(&mix.eo))
            .filter(|(_, control)| control.solo)
            .map(|(channel, _)| i32::from(channel.signal.sample))
            .sum();
        let stereo = dac.map(|ch| {
            let sample = fifo_sum + i32::from(ch.signal.sample);
            let clamped = sample.clamp(i32::from(i16::MIN), i32::from(i16::MAX));
            i16::try_from(clamped).unwrap_or_default()
        });
        TdoAudioMonitor {
            ei,
            eo,
            dac,
            stereo,
        }
    }
}

fn project_channels<const N: usize>(
    channels: [TdoAudioSignal; N],
    controls: &[TdoAudioChannelControl; N],
    any_solo: bool,
) -> [TdoAudioChannelMonitor; N] {
    core::array::from_fn(|index| {
        let control = controls[index];
        let audible = !control.muted && (!any_solo || control.solo);
        TdoAudioChannelMonitor {
            audible,
            signal: if audible {
                channels[index]
            } else {
                TdoAudioSignal::default()
            },
        }
    })
}
