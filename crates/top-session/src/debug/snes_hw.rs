// SPDX-License-Identifier: MPL-2.0
//! SNES register inspection, BRR preview and SPC v0.30 serialization.
//!
//! The core admits captures at a quiet SPC700 instruction boundary with a
//! fresh T0 DSP phase, no active voice/echo/noise and quiescent S-SMP I/O.
//! Intended for self-contained drivers before playback. The file format
//! recreates audio state from registers and RAM, with no future S-CPU input.
//!
//! References:
//! - Mesen-S public release notes (register viewer):
//!   <https://github.com/SourMesen/Mesen-S/releases>
//! - Mesen public release notes (SPC dumper):
//!   <https://github.com/nesdev-org/MesenCE/releases/tag/2.2.0>
//! - SPC v0.30 layout and text ID666:
//!   <https://wiki.superfamicom.org/spc-and-rsn-file-format>

use alloc::{format, vec, vec::Vec};

use top_core::{
    System,
    snes::{
        DebugObserver, EnvelopeMode, Memory, RasterEvent, Snes, SnesDebugExt, SnesSample,
        SpcCaptureError, SpcSnapshot, decode_brr_block,
    },
};
use top_host_api::{
    DebugError, SnesAudioView, SnesBrrBlock, SnesBrrEntry, SnesBrrSample, SnesCpuIoView,
    SnesDmaView, SnesEnvelopeMode, SnesPpuPortView, SnesRegisterView, SnesSpcStatus, SnesSpcTags,
    SnesVoiceMix, SnesVoiceView,
};

use super::snes_events::SnesEventsLog;

pub(crate) fn registers(system: &System<Snes>, events: Option<&SnesEventsLog>) -> SnesRegisterView {
    let math_start = events.map_or([None; 2], |events| events.math_start);
    let io = system.snes_cpu_io_view();
    let ppu = system.snes_ppu_latches();
    SnesRegisterView {
        cut: system.cut(),
        dma: system.snes_dma_channels().map(|channel| SnesDmaView {
            registers: channel.registers,
            mdma_enabled: channel.mdma_enabled,
            mdma_active: channel.mdma_active,
            hdma_enabled: channel.hdma_enabled,
            hdma_requested: channel.hdma_requested,
            hdma_active: channel.hdma_active,
            hdma_terminated: channel.hdma_finished,
            hdma_do_transfer: channel.hdma_transfer,
        }),
        io: SnesCpuIoView {
            wrmpya: io.factor,
            wrmpyb: math_start[0],
            wrdiv: io.dividend,
            wrdivb: math_start[1],
            rddiv: io.quotient,
            rdmpy: io.product_or_remainder,
            busy_cycles: io.busy_cycles,
            dividing: io.dividing,
            nmitimen: io.nmitimen,
            htime: io.htime,
            vtime: io.vtime,
            irq_pending: io.irq_pending,
        },
        ppu: SnesPpuPortView {
            bg_hofs: ppu.bg_hofs,
            bg_vofs: ppu.bg_vofs,
            bg_shared: ppu.bg_shared,
            bg_horizontal: ppu.bg_horizontal,
            mode7_select: ppu.mode7_select,
            mode7: ppu.mode7,
            mode7_shared: ppu.mode7_shared,
            cgram_address: ppu.cgram_address,
            cgram_high_next: ppu.cgram_high_next,
            cgram_latch: ppu.cgram_latch,
            oam_reload: ppu.oam_reload,
            oam_address: ppu.oam_address,
            oam_latch: ppu.oam_latch,
            oam_priority_rotation: ppu.oam_priority_rotation,
            vram_address: ppu.vram_address,
            vram_control: ppu.vram_control,
            vram_read_buffer: ppu.vram_read_buffer,
            last_writes: core::array::from_fn(|index| {
                let index = u16::try_from(index).unwrap_or_default();
                system
                    .snes_last_ppu_write(0x2100 + index)
                    .map(|write| write.value)
            }),
        },
    }
}

pub(crate) fn audio(
    system: &System<Snes>,
    events: Option<&SnesEventsLog>,
    tools: &AudioTools,
) -> SnesAudioView {
    let aram = system.snes_memory(Memory::Aram);
    let dir = system.snes_dsp_peek(0x5d);
    let [
        keys_on,
        keys_off,
        echo_enable,
        noise_enable,
        pitch_modulation,
    ] = [0x4c, 0x5c, 0x4d, 0x3d, 0x2d].map(|register| system.snes_dsp_peek(register));
    let mut bits = (0u8..8).map(|voice| 1u8 << voice);
    let voices = system.snes_voice_views().map(|voice| {
        let bit = bits.next().unwrap_or_default();
        let [_, _, pitch_l, pitch_h, source, adsr1, adsr2, gain, _, _] = voice.registers;
        SnesVoiceView {
            pitch: u16::from_le_bytes([pitch_l, pitch_h & 0x3f]),
            envelope: envelope_mode(voice.envelope, adsr1, gain),
            level: voice.level,
            adsr: [adsr1, adsr2],
            gain,
            source,
            directory: entry(aram, dir, source),
            brr_address: voice.brr_address,
            brr_offset: voice.brr_offset,
            key_delay: voice.key_delay,
            key_on: keys_on & bit != 0,
            key_off: keys_off & bit != 0,
            echo: echo_enable & bit != 0,
            noise: noise_enable & bit != 0,
            pitch_mod: pitch_modulation & bit & 0xfe != 0,
        }
    });
    let ports = system.snes_apu_ports();
    let mut port_events: Vec<_> = events
        .into_iter()
        .flat_map(|events| events.port_latest.iter().flatten().copied())
        .collect();
    port_events.sort_unstable_by_key(|event| event.seq);
    SnesAudioView {
        cut: system.cut(),
        voices,
        mix: tools.mix,
        directory: (0..=u8::MAX)
            .map(|source| entry(aram, dir, source))
            .collect(),
        cpu_to_smp: ports.cpu_to_smp,
        smp_to_cpu: ports.smp_to_cpu,
        pending_cpu_to_smp: ports.pending_cpu_to_smp,
        port_events,
        tracking: events.is_some(),
        spc_status: tools.status(),
        spc_ready: system.snes_spc_snapshot().map(drop).map_err(spc_error),
    }
}

fn envelope_mode(stage: EnvelopeMode, adsr1: u8, gain: u8) -> SnesEnvelopeMode {
    match (stage, adsr1 & 0x80 != 0) {
        (EnvelopeMode::Release, _) => SnesEnvelopeMode::Release,
        (EnvelopeMode::Attack, true) => SnesEnvelopeMode::Attack,
        (EnvelopeMode::Decay, true) => SnesEnvelopeMode::Decay,
        (EnvelopeMode::Sustain, true) => SnesEnvelopeMode::Sustain,
        (_, false) => match gain >> 5 {
            0..=3 => SnesEnvelopeMode::DirectGain,
            4 => SnesEnvelopeMode::LinearDecrease,
            5 => SnesEnvelopeMode::ExponentialDecrease,
            6 => SnesEnvelopeMode::LinearIncrease,
            _ => SnesEnvelopeMode::BentIncrease,
        },
    }
}

fn entry(aram: &[u8], dir: u8, source: u8) -> SnesBrrEntry {
    let address = (u16::from(dir) << 8).wrapping_add(u16::from(source) * 4);
    let data = aram_bytes::<4>(aram, address);
    SnesBrrEntry {
        address,
        start: u16::from_le_bytes([data[0], data[1]]),
        loop_point: u16::from_le_bytes([data[2], data[3]]),
    }
}

fn aram_bytes<const N: usize>(aram: &[u8], address: u16) -> [u8; N] {
    core::array::from_fn(|offset| {
        let offset = u16::try_from(offset).unwrap_or_default();
        aram.get(usize::from(address.wrapping_add(offset)))
            .copied()
            .unwrap_or_default()
    })
}

pub(crate) fn brr(system: &System<Snes>, source: u8) -> SnesBrrSample {
    decode_sample(
        system.snes_memory(Memory::Aram),
        system.snes_dsp_peek(0x5d),
        source,
    )
}

fn decode_sample(aram: &[u8], dir: u8, source: u8) -> SnesBrrSample {
    // Limit malformed samples to one ARAM's worth of data, rounded down.
    const MAX_BLOCKS: usize = 0x1_0000 / 9;
    let entry = entry(aram, dir, source);
    let mut sample = SnesBrrSample {
        source,
        entry,
        blocks: Vec::new(),
        pcm: Vec::new(),
        complete: false,
    };
    let mut history = [0; 2];
    let mut address = entry.start;
    for _ in 0..MAX_BLOCKS {
        let [header, data @ ..] = aram_bytes::<9>(aram, address);
        let end = header & 1 != 0;
        sample.blocks.push(SnesBrrBlock {
            address,
            range: header >> 4,
            filter: (header >> 2) & 3,
            end,
            looping: header & 2 != 0,
        });
        sample
            .pcm
            .extend(decode_brr_block(header, data, &mut history));
        if end {
            sample.complete = true;
            break;
        }
        address = address.wrapping_add(9);
    }
    sample
}

const fn spc_error(error: SpcCaptureError) -> DebugError {
    DebugError::RefusedBecause(match error {
        SpcCaptureError::InstructionBoundary => {
            "Capture requires a running SPC700 at an instruction boundary."
        }
        SpcCaptureError::DspWindow => {
            "Capture requires DSP T0 with released voices and inactive echo and noise."
        }
        SpcCaptureError::SmpIo => {
            "Capture requires cleared APU ports, disabled IPL and timers, and default TEST timing."
        }
    })
}

pub(crate) fn spc(system: &System<Snes>, tags: &SnesSpcTags) -> Result<Vec<u8>, DebugError> {
    system
        .snes_spc_snapshot()
        .map(|snapshot| encode_spc(snapshot, tags))
        .map_err(spc_error)
}

fn tag(field: &mut [u8], text: &str) {
    for (byte, ch) in field.iter_mut().zip(text.chars()) {
        *byte = if (' '..='~').contains(&ch) {
            u8::try_from(ch).unwrap_or(b'?')
        } else {
            b'?'
        };
    }
}

#[allow(clippy::needless_pass_by_value)]
pub(crate) fn encode_spc(snapshot: SpcSnapshot<'_>, tags: &SnesSpcTags) -> Vec<u8> {
    let mut bytes = vec![0; 0x10200];
    bytes[..33].copy_from_slice(b"SNES-SPC700 Sound File Data v0.30");
    bytes[0x21..0x25].copy_from_slice(&[0x1a, 0x1a, 0x1a, 30]);
    bytes[0x25..0x27].copy_from_slice(&snapshot.cpu.pc.to_le_bytes());
    bytes[0x27..0x2c].copy_from_slice(&[
        snapshot.cpu.a,
        snapshot.cpu.x,
        snapshot.cpu.y,
        snapshot.cpu.psw,
        snapshot.cpu.sp,
    ]);
    tag(&mut bytes[0x2e..0x4e], &tags.song);
    tag(&mut bytes[0x4e..0x6e], &tags.game);
    tag(&mut bytes[0x6e..0x7e], &tags.dumper);
    tag(&mut bytes[0x7e..0x9e], &tags.comments);
    tag(&mut bytes[0x9e..0xa9], &tags.date);
    tag(
        &mut bytes[0xa9..0xac],
        &format!("{:03}", tags.seconds.min(999)),
    );
    tag(
        &mut bytes[0xac..0xb1],
        &format!("{:05}", tags.fade_ms.min(99_999)),
    );
    tag(&mut bytes[0xb1..0xd1], &tags.artist);
    bytes[0xd2] = b'0'; // Unknown dumper emulator in text ID666.
    bytes[0x100..0x10100].copy_from_slice(snapshot.aram);
    bytes[0x1f0..0x200].copy_from_slice(&snapshot.io);
    bytes[0x10100..0x10180].copy_from_slice(snapshot.dsp);
    bytes[0x101c0..0x10200].copy_from_slice(&snapshot.aram[0xffc0..0x10000]);
    bytes
}

enum Capture {
    Armed(SnesSpcTags),
    Captured(Vec<u8>),
}

#[derive(Default)]
pub(crate) struct AudioTools {
    pub(crate) mix: SnesVoiceMix,
    capture: Option<alloc::boxed::Box<Capture>>,
}

impl AudioTools {
    fn status(&self) -> SnesSpcStatus {
        match self.capture.as_deref() {
            Some(Capture::Armed(_)) => SnesSpcStatus::Armed,
            Some(Capture::Captured(_)) => SnesSpcStatus::Captured,
            None => SnesSpcStatus::Idle,
        }
    }

    pub(crate) fn set_capture(&mut self, system: &System<Snes>, tags: Option<SnesSpcTags>) {
        self.capture = tags.map(|tags| {
            alloc::boxed::Box::new(match spc(system, &tags) {
                Ok(bytes) => Capture::Captured(bytes),
                Err(_) => Capture::Armed(tags),
            })
        });
    }

    pub(crate) fn clear_capture(&mut self) {
        self.capture = None;
    }

    pub(crate) fn download(&self) -> Result<Vec<u8>, DebugError> {
        match self.capture.as_deref() {
            Some(Capture::Captured(bytes)) => Ok(bytes.clone()),
            _ => Err(DebugError::Unavailable),
        }
    }

    pub(crate) fn armed(&self) -> bool {
        matches!(self.capture.as_deref(), Some(Capture::Armed(_)))
    }

    pub(crate) fn capture(&mut self, snapshot: SpcSnapshot<'_>) {
        if let Some(capture) = self.capture.as_deref_mut()
            && let Capture::Armed(tags) = capture
        {
            *capture = Capture::Captured(encode_spc(snapshot, tags));
        }
    }
}

pub(crate) struct HardwareObserver<'a> {
    pub(crate) tools: &'a mut AudioTools,
    pub(crate) events: Option<&'a mut SnesEventsLog>,
    pub(crate) monitor: Option<&'a mut Vec<[i16; 2]>>,
}

impl DebugObserver for HardwareObserver<'_> {
    fn wants_raster_events(&self) -> bool {
        self.events.is_some()
    }

    fn raster_event(&mut self, event: RasterEvent) {
        if let Some(events) = self.events.as_deref_mut() {
            events.record(event);
        }
    }

    fn audio_voice_mask(&self) -> u8 {
        self.monitor
            .as_ref()
            .map_or(u8::MAX, |_| self.tools.mix.audible())
    }

    fn monitor_pcm(&mut self, sample: SnesSample) {
        if let Some(monitor) = self.monitor.as_deref_mut() {
            monitor.push(sample.stereo);
        }
    }

    fn wants_spc_capture(&self) -> bool {
        self.tools.armed()
    }

    fn spc_capture(&mut self, snapshot: SpcSnapshot<'_>) {
        self.tools.capture(snapshot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The core skips its per-edge hooks for a quiet observer, so no debugger
    /// observer may claim to be one, with or without a tool armed.
    #[test]
    fn debugger_observers_are_never_quiet() {
        use super::super::access_observer::SharedObserver;

        let mut audio = AudioTools::default();
        let mut hardware = HardwareObserver {
            tools: &mut audio,
            events: None,
            monitor: None,
        };
        assert!(!hardware.is_quiet());
        assert!(!SharedObserver::snes(&mut hardware).is_quiet());
        assert!(
            !SharedObserver::snes(&mut ()).is_quiet(),
            "the wrapper does not vouch for its inner observer"
        );
    }

    #[test]
    fn brr_directory_wrap_decode_and_wave_export() {
        let mut aram = vec![0; 0x1_0000];
        aram[0x300..0x304].copy_from_slice(&[0xfd, 0xff, 0xfd, 0xff]);
        aram[0xfffd..].copy_from_slice(&[0x13, 0x71, 0xf8]);
        let sample = decode_sample(&aram, 3, 0);
        assert!(sample.complete);
        assert_eq!(sample.blocks.len(), 1);
        assert_eq!(sample.entry.loop_point, 0xfffd);
        assert_eq!(
            sample.blocks[0],
            SnesBrrBlock {
                address: 0xfffd,
                range: 1,
                filter: 0,
                end: true,
                looping: true,
            }
        );
        assert_eq!(&sample.pcm[..4], &[14, 2, -2, -16]);
        let pcm = sample.pcm_le();
        let wav = sample.wav().unwrap();
        assert_eq!(wav, sample.wav().unwrap());
        assert_eq!(&wav[..12], b"RIFFD\0\0\0WAVE");
        assert_eq!(&wav[24..28], &32_000u32.to_le_bytes());
        assert_eq!(&wav[36..44], b"data \0\0\0");
        assert_eq!(&wav[44..], pcm);
    }
}
