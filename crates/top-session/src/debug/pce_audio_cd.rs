// SPDX-License-Identifier: MPL-2.0
//! Project PC Engine snapshots into the host debugger vocabulary.

use top_core::{
    System,
    pce::{
        Pce,
        cd::{AdpcmView, BusPhase, PlayState},
        prelude::*,
    },
};
use top_host_api::{
    PceAdpcmView, PceArcadePort, PceArcadeView, PceAudioView, PceCdCommand, PceCdPhase,
    PceCdPlayback, PceCdSector, PceCdTrack, PceCdView, PcePsgNoise, PcePsgVoice,
};

pub(crate) fn audio(system: &System<Pce>, muted: [bool; 6]) -> PceAudioView {
    let psg = system.pce_psg();
    PceAudioView {
        cut: system.cut(),
        selected: psg.selected,
        global_volume: psg.global_volume,
        lfo_frequency: psg.lfo_frequency,
        lfo_control: psg.lfo_control,
        stem: psg.stem,
        muted,
        adpcm: system.pce_adpcm_view().map(adpcm),
        voices: core::array::from_fn(|i| {
            let voice = psg.channels[i];
            psg_voice(voice, psg.waves[i], psg.outputs[i])
        }),
    }
}

pub(super) fn psg_voice(
    voice: top_core::pce::PcePsgChannel,
    wave: [u8; 32],
    output: [i32; 2],
) -> PcePsgVoice {
    PcePsgVoice {
        frequency: voice.frequency,
        enabled: voice.enabled,
        dda_mode: voice.dda_mode,
        volume: voice.volume,
        balance: voice.balance,
        wave_address: voice.wave_address,
        dda_latch: voice.dda_latch,
        counter: voice.counter,
        sample: voice.sample,
        period: voice.period,
        noise: voice.noise.map(|noise| PcePsgNoise {
            enabled: noise.enabled,
            data: noise.data,
            lfsr: noise.lfsr,
            counter: noise.counter,
            output: noise.output,
        }),
        wave,
        output,
    }
}

pub(super) fn cd_tracks(toc: Option<&top_core::CdToc>) -> alloc::vec::Vec<PceCdTrack> {
    toc.map_or_else(alloc::vec::Vec::new, |toc| {
        toc.tracks()
            .iter()
            .map(|track| PceCdTrack {
                index_one: track.index_one,
                data: track.data,
            })
            .collect()
    })
}

fn adpcm(view: AdpcmView) -> PceAdpcmView {
    PceAdpcmView {
        address: view.address,
        read_pointer: view.read_pointer,
        write_pointer: view.write_pointer,
        length: view.length,
        control: view.control,
        rate: view.rate,
        divider_minus_one: view.divider_minus_one,
        flags: view.flags,
        playing: view.playing,
        low_nibble: view.low_nibble,
        predictor: view.predictor,
        step_index: view.step_index,
        read_buffer: view.read_buffer,
        write_buffer: view.write_buffer,
        read_at: view.read_at,
        write_at: view.write_at,
        dma_control: view.dma_control,
        dma_at: view.dma_at,
        phase_at: view.phase_at,
        phase: view.phase,
    }
}

fn phase(value: BusPhase) -> PceCdPhase {
    match value {
        BusPhase::BusFree => PceCdPhase::BusFree,
        BusPhase::Command => PceCdPhase::Command,
        BusPhase::Busy => PceCdPhase::Busy,
        BusPhase::DataIn => PceCdPhase::DataIn,
        BusPhase::Status => PceCdPhase::Status,
        BusPhase::MessageIn => PceCdPhase::MessageIn,
    }
}

pub(crate) fn cd(system: &System<Pce>) -> Option<PceCdView> {
    let view = system.pce_cd_view()?;
    let transfer = system.pce_cd_transfer()?;
    let toc = system.pce_cd_toc();
    let (fader, fade_left) = system.pce_fader();
    Some(PceCdView {
        cut: system.cut(),
        phase: phase(view.phase),
        registers: view.registers,
        playback: match view.play_state {
            PlayState::Playing => PceCdPlayback::Playing,
            PlayState::Inactive => PceCdPlayback::Inactive,
            PlayState::Paused => PceCdPlayback::Paused,
            PlayState::Stopped => PceCdPlayback::Stopped,
        },
        lba: view.lba,
        frame: view.frame,
        subcode_symbol: view.subcode_symbol,
        tray_open: view.tray_open,
        disc: view.disc,
        bram_locked: view.bram_locked,
        next_lba: transfer.next_lba,
        sectors_remaining: transfer.remaining,
        sector_deadline: transfer.deadline,
        fifo_bytes: transfer.fifo_bytes,
        fader,
        fade_left,
        lead_out: toc.map(top_core::CdToc::lead_out),
        tracks: cd_tracks(toc),
        tracing: system.pce_cd_tracing(),
        commands: system
            .pce_cd_commands()
            .map(|command| PceCdCommand {
                at: command.at,
                bytes: command.bytes,
                len: command.len,
                name: top_probe::listing::pce::cd_command(command.bytes[0]),
            })
            .collect(),
        phases: system
            .pce_cd_phases()
            .map(|row| (row.at, phase(row.phase)))
            .collect(),
        sectors: system
            .pce_cd_sectors()
            .map(|row| PceCdSector {
                at: row.at,
                lba: row.lba,
                readable: row.readable,
            })
            .collect(),
        arcade: system.pce_arcade().map(|card| PceArcadeView {
            ports: card.ports.map(|port| PceArcadePort {
                base: port.base,
                offset: port.offset,
                increment: port.increment,
                control: port.control,
                address: port.address(),
            }),
            alu: card.alu,
            shift: card.shift,
            rotate: card.rotate,
        }),
    })
}
