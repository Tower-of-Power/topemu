// SPDX-License-Identifier: MPL-2.0
//! Project passive `SoundBox` and KING snapshots into the shared audio/CD UI.

use top_core::{
    System,
    pcfx::{Pcfx, Playback, ScsiPhase, soundbox},
};
use top_host_api::{
    PceAudioView, PceCdPhase, PceCdPlayback, PcfxAdpcmChannel, PcfxAudioCdCounters, PcfxAudioView,
    PcfxCdView,
};

use super::pce_audio_cd::{cd_tracks, psg_voice};

pub(crate) fn audio(system: &System<Pcfx>, counters: Option<PcfxAudioCdCounters>) -> PcfxAudioView {
    let psg = system.pcfx_psg();
    let mix = system.pcfx_audio_mix();
    let sound = system.pcfx_soundbox();
    PcfxAudioView {
        psg: PceAudioView {
            cut: system.cut(),
            selected: psg.selected(),
            global_volume: psg.global_volume(),
            lfo_frequency: psg.lfo_frequency(),
            lfo_control: psg.lfo_control(),
            stem: soundbox::psg_level(psg, soundbox::AudioMix::ALL.psg),
            voices: core::array::from_fn(|i| {
                let voice = psg.channel(i).expect("the chip has six channels");
                let mut wave = [0; 32];
                if let Some(entries) = psg.wave(i) {
                    wave.copy_from_slice(entries);
                }
                psg_voice(voice, wave, psg.channel_output(i))
            }),
            muted: core::array::from_fn(|i| mix.psg & (1 << i) == 0),
            adpcm: None,
        },
        control: sound.control,
        channels: sound.channels.map(|channel| PcfxAdpcmChannel {
            predictor: channel.predictor,
            dac_code: channel.dac_code,
            step_index: channel.step_index,
            word: channel.word,
            nibble: channel.nibble,
            pending: channel.pending,
            volume: channel.volume,
            level: channel.level,
        }),
        line_volume: sound.line_volume,
        line: sound.line,
        countdown: sound.countdown,
        next_due_half: sound.next_due_half,
        counters,
    }
}

pub(crate) fn cd(system: &System<Pcfx>, counters: Option<PcfxAudioCdCounters>) -> PcfxCdView {
    let (drive, pins, registers) = system.pcfx_cd_debug();
    let [scsi_lines, subcode] = pins.to_le_bytes();
    let toc = system.pcfx_cd_toc();
    PcfxCdView {
        cut: system.cut(),
        phase: match drive.phase {
            ScsiPhase::BusFree => PceCdPhase::BusFree,
            ScsiPhase::Command => PceCdPhase::Command,
            ScsiPhase::DataIn => PceCdPhase::DataIn,
            ScsiPhase::DataOut => PceCdPhase::DataOut,
            ScsiPhase::Status => PceCdPhase::Status,
            ScsiPhase::MessageIn => PceCdPhase::MessageIn,
            ScsiPhase::MessageOut => PceCdPhase::MessageOut,
        },
        playback: match drive.playback {
            Playback::Stopped => PceCdPlayback::Stopped,
            Playback::Playing => PceCdPlayback::Playing,
            Playback::Paused => PceCdPlayback::Paused,
            Playback::Scanning => PceCdPlayback::Scanning,
        },
        disc: system.pcfx_drive().0,
        tray_open: drive.tray_open,
        scsi_lines,
        subcode,
        registers,
        status: drive.status,
        sense: drive.sense,
        cdb: drive.cdb,
        cdb_len: drive.cdb_len,
        command_name: top_probe::listing::pcfx::cd_command(drive.cdb[0]),
        next_read_lba: drive.next_read_lba,
        sectors_remaining: drive.sectors_remaining,
        read_timer: drive.read_timer,
        fifo_bytes: drive.fifo_bytes,
        next_audio_lba: drive.next_audio_lba,
        sample_index: drive.sample_index,
        lead_out: toc.map(top_core::CdToc::lead_out),
        tracks: cd_tracks(toc),
        counters,
    }
}
