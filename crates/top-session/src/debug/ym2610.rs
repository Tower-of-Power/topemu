// SPDX-License-Identifier: MPL-2.0
//! YM2610 debugger snapshots, mute/solo projection and VGM write capture
//! shared by Neo Geo CD and cartridge boards (T-NEO-DBG5).

pub(crate) mod provenance;
pub(crate) mod samples;

use alloc::vec::Vec;

use top_core::neogeo::prelude::*;
use top_core::ngcd::prelude::*;
use top_core::{
    NeoBusEvent, System,
    neogeo::{Board, NeoGeo, OpnbSnapshot, StemMask},
    ngcd::{Ngcd, NgcdDebugMemory, NgcdTimebase},
};
use top_host_api::{
    MAX_YM2610_VGM_PAGE, MAX_YM2610_VGM_WRITES, MdFmChannel, MdFmEnvelopeStage, MdFmOperator,
    MdFmPitch, MdFmTimer, Time, Ym2610AdpcmADebug, Ym2610AdpcmAVoice, Ym2610AdpcmBDebug,
    Ym2610CommandLogEntry, Ym2610Debug, Ym2610MixControl, Ym2610SoundPlayerStatus,
    Ym2610SsgChannel, Ym2610SsgDebug, Ym2610VgmCapture, Ym2610VgmPage, Ym2610VgmStatus,
    Ym2610VgmWrite,
};

/// YM2610 input clock on Neo Geo CD (24,168,000 / 3 Hz).
pub const NGCD_YM2610_HZ: u32 = 8_056_000;
/// YM2610 input clock on MVS (24,000,000 / 3 Hz).
pub const MVS_YM2610_HZ: u32 = 8_000_000;
/// YM2610 input clock on AES (24,167,829 / 3 Hz).
pub const AES_YM2610_HZ: u32 = 8_055_943;

/// Convert a host-side [`Ym2610MixControl`] into the core [`StemMask`] and
/// whether any solo is active.
#[must_use]
pub const fn mix_to_stem_mask(mix: Ym2610MixControl) -> (StemMask, bool) {
    (StemMask::from_bits(mix.audible_bits()), mix.any_solo())
}

/// Opt-in YM2610 VGM register write log, fed by [`NeoBusEvent::YmWrite`] on
/// retained runs (T-NEO-DBG5).
pub(crate) struct Ym2610VgmLog {
    recording: bool,
    tick_hz: u64,
    chip_hz: u32,
    has_adpcm_b: bool,
    start_tick: u64,
    end_tick: u64,
    selected: Option<(u8, u8)>,
    writes: Vec<Ym2610VgmWrite>,
    dropped: u64,
}

impl Ym2610VgmLog {
    pub(crate) fn start(meta: BoardMeta, cut: u64, selected: (u8, u8)) -> Self {
        Self {
            recording: true,
            tick_hz: meta.tick_hz,
            chip_hz: meta.chip_hz,
            has_adpcm_b: meta.has_adpcm_b,
            start_tick: cut,
            end_tick: cut,
            selected: Some(selected),
            writes: Vec::new(),
            dropped: 0,
        }
    }

    pub(crate) fn stop(&mut self, cut: u64) {
        if self.recording {
            self.recording = false;
            self.end_tick = self.end_tick.max(cut);
        }
    }

    pub(crate) fn fold(&mut self, facts: &[NeoBusEvent], cut: u64) {
        if !self.recording {
            return;
        }
        for fact in facts.iter().filter(|f| f.at() < cut) {
            let NeoBusEvent::YmWrite { port, value, at } = *fact else {
                continue;
            };
            if at < self.start_tick {
                continue;
            }
            match port {
                0 => self.selected = Some((0, value)),
                2 => self.selected = Some((1, value)),
                1 | 3 => {
                    let bank = (port - 1) / 2;
                    if let Some((sel_bank, reg)) = self.selected
                        && sel_bank == bank
                    {
                        if self.writes.len() < MAX_YM2610_VGM_WRITES {
                            self.writes.push(Ym2610VgmWrite {
                                tick: at - self.start_tick,
                                bank,
                                reg,
                                value,
                            });
                        } else {
                            self.dropped = self.dropped.saturating_add(1);
                        }
                    }
                }
                _ => {}
            }
        }
        self.end_tick = self.end_tick.max(cut);
    }

    pub(crate) fn status(&self, current_cut: u64) -> Ym2610VgmStatus {
        let end = if self.recording {
            self.end_tick.max(current_cut)
        } else {
            self.end_tick
        };
        Ym2610VgmStatus {
            recording: self.recording,
            write_count: self.writes.len(),
            duration_ticks: end.saturating_sub(self.start_tick),
            tick_hz: self.tick_hz,
            chip_hz: self.chip_hz,
            has_adpcm_b: self.has_adpcm_b,
            dropped: self.dropped,
        }
    }

    pub(crate) fn export(
        &self,
        current_cut: u64,
        board_name: &'static str,
        board_name_ja: &'static str,
        adpcm_a: &[u8],
        adpcm_b: &[u8],
    ) -> Ym2610VgmCapture {
        let status = self.status(current_cut);
        Ym2610VgmCapture {
            board_name,
            board_name_ja,
            tick_hz: status.tick_hz,
            chip_hz: status.chip_hz,
            duration_ticks: status.duration_ticks,
            writes: self.writes.clone(),
            adpcm_a: trim_adpcm_blocks(adpcm_a),
            adpcm_b: trim_adpcm_blocks(adpcm_b),
            dropped: status.dropped,
        }
    }
}

/// Trim trailing all-zero 256-byte ADPCM blocks so VGM files do not embed
/// megabytes of unused blank RAM/ROM.
fn trim_adpcm_blocks(bytes: &[u8]) -> Vec<u8> {
    let Some(last_nonzero) = bytes.iter().rposition(|&b| b != 0) else {
        return Vec::new();
    };
    let len = (last_nonzero + 1)
        .div_ceil(256)
        .saturating_mul(256)
        .min(bytes.len());
    bytes[..len].to_vec()
}

#[derive(Clone, Copy)]
pub(crate) struct BoardMeta {
    name: &'static str,
    tick_hz: u64,
    chip_hz: u32,
    has_adpcm_b: bool,
}

impl BoardMeta {
    pub(crate) const NGCD: Self = Self {
        name: "Neo Geo CD",
        tick_hz: NgcdTimebase::TICKS_PER_SECOND,
        chip_hz: NGCD_YM2610_HZ,
        has_adpcm_b: false,
    };

    pub(crate) fn cartridge(system: &System<NeoGeo>) -> Self {
        let (name, chip_hz) = match system.neogeo_board() {
            Board::Mvs => ("Neo Geo MVS", MVS_YM2610_HZ),
            Board::Aes => ("Neo Geo AES", AES_YM2610_HZ),
        };
        Self {
            name,
            tick_hz: system.neogeo_grid().ticks_per_second(),
            chip_hz,
            has_adpcm_b: true,
        }
    }

    fn status(self, log: Option<&Ym2610VgmLog>, cut: Time) -> Ym2610VgmStatus {
        log.map_or(
            Ym2610VgmStatus {
                tick_hz: self.tick_hz,
                chip_hz: self.chip_hz,
                has_adpcm_b: self.has_adpcm_b,
                ..Ym2610VgmStatus::default()
            },
            |log| log.status(cut.edge),
        )
    }

    pub(crate) fn vgm_page(
        self,
        log: Option<&Ym2610VgmLog>,
        cut: Time,
        offset: usize,
        limit: usize,
    ) -> Ym2610VgmPage<'_> {
        let remaining = log
            .and_then(|log| log.writes.get(offset..))
            .unwrap_or_default();
        Ym2610VgmPage {
            cut,
            board_name: self.name,
            available: log.is_some(),
            status: self.status(log, cut),
            writes: &remaining[..limit.min(MAX_YM2610_VGM_PAGE).min(remaining.len())],
        }
    }
}

fn project_fm(snap: &OpnbSnapshot) -> ([MdFmChannel; 4], [MdFmPitch; 3]) {
    let fm_channels = snap.fm.map(|ch| MdFmChannel {
        pitch: MdFmPitch {
            f_number: ch.pitch.f_number,
            block: ch.pitch.block,
        },
        algorithm: ch.algorithm,
        feedback: ch.feedback,
        pan: ch.pan,
        am_sensitivity: ch.am_sensitivity,
        pm_sensitivity: ch.pm_sensitivity,
        output: ch.output,
        operators: ch.operators.map(|op| MdFmOperator {
            phase: op.phase,
            phase_increment: op.phase_increment,
            output: op.output,
            manual_key: op.manual_key,
            key: op.key,
            envelope_stage: match op.envelope_stage {
                top_core::OpnbFmEnvelopeStage::Attack => MdFmEnvelopeStage::Attack,
                top_core::OpnbFmEnvelopeStage::Decay => MdFmEnvelopeStage::Decay,
                top_core::OpnbFmEnvelopeStage::Sustain => MdFmEnvelopeStage::Sustain,
                top_core::OpnbFmEnvelopeStage::Release => MdFmEnvelopeStage::Release,
            },
            envelope_level: op.envelope_level,
            effective_attenuation: op.effective_attenuation,
            registers: op.registers,
        }),
    });
    let ch2_split_pitches = snap.ch2_split_pitches.map(|p| MdFmPitch {
        f_number: p.f_number,
        block: p.block,
    });
    (fm_channels, ch2_split_pitches)
}

fn project_ssg(snap: &OpnbSnapshot) -> Ym2610SsgDebug {
    Ym2610SsgDebug {
        channels: snap.ssg.channels.map(|ch| Ym2610SsgChannel {
            period: ch.period,
            counter: ch.counter,
            tone_enabled: ch.tone_enabled,
            noise_enabled: ch.noise_enabled,
            envelope_mode: ch.envelope_mode,
            volume: ch.volume,
            polarity: ch.polarity,
            output: ch.output,
        }),
        mixer_reg: snap.ssg.mixer_reg,
        noise_period: snap.ssg.noise_period,
        noise_counter: snap.ssg.noise_counter,
        noise_lfsr: snap.ssg.noise_lfsr,
        noise_output: snap.ssg.noise_output,
        env_period: snap.ssg.env_period,
        env_counter: snap.ssg.env_counter,
        env_shape: snap.ssg.env_shape,
        env_position: snap.ssg.env_position,
        env_level: snap.ssg.env_level,
    }
}

fn project_adpcm_a(snap: &OpnbSnapshot) -> Ym2610AdpcmADebug {
    Ym2610AdpcmADebug {
        master_level: snap.adpcm_a.master_level,
        end_flags: snap.adpcm_a.end_flags,
        end_mask: snap.adpcm_a.end_mask,
        voices: snap.adpcm_a.voices.map(|v| Ym2610AdpcmAVoice {
            active: v.active,
            level: v.level,
            pan: v.pan,
            start_addr: v.start_addr,
            end_addr: v.end_addr,
            current_addr: v.current_addr,
            predictor: v.predictor,
            step_index: v.step_index,
            end_flag: v.end_flag,
            masked: v.masked,
        }),
    }
}

fn project_adpcm_b(snap: &OpnbSnapshot) -> Option<Ym2610AdpcmBDebug> {
    snap.adpcm_b.map(|b| Ym2610AdpcmBDebug {
        active: b.active,
        repeat: b.repeat,
        pan: b.pan,
        level: b.level,
        delta_n: b.delta_n,
        start_addr: b.start_addr,
        end_addr: b.end_addr,
        play_start_addr: b.play_start_addr,
        play_end_addr: b.play_end_addr,
        current_addr: b.current_addr,
        output: b.output,
        step: b.step,
        end_flag: b.end_flag,
        masked: b.masked,
    })
}

fn project_snapshot(
    cut: Time,
    meta: BoardMeta,
    snap: &OpnbSnapshot,
    mix: Ym2610MixControl,
    player: Ym2610SoundPlayerStatus,
    vgm: Ym2610VgmStatus,
) -> Ym2610Debug {
    let (fm_channels, ch2_split_pitches) = project_fm(snap);
    Ym2610Debug {
        cut,
        board_name: meta.name,
        tick_hz: meta.tick_hz,
        chip_hz: meta.chip_hz,
        selected_bank: snap.selected_bank,
        selected_reg: snap.selected_reg,
        busy: snap.busy,
        busy_clocks: snap.busy_clocks,
        irq: snap.irq,
        timer_control: snap.timer_control,
        timer_a: MdFmTimer {
            preload: snap.timer_a.preload,
            counter: snap.timer_a.counter,
            running: snap.timer_a.running,
            overflow: snap.timer_a.overflow,
        },
        timer_b: MdFmTimer {
            preload: snap.timer_b.preload,
            counter: snap.timer_b.counter,
            running: snap.timer_b.running,
            overflow: snap.timer_b.overflow,
        },
        lfo_enabled: snap.lfo.enabled,
        lfo_rate: snap.lfo.rate,
        lfo_phase: snap.lfo.phase,
        fm_channels,
        ch2_split_pitches,
        ssg: project_ssg(snap),
        adpcm_a: project_adpcm_a(snap),
        adpcm_b: project_adpcm_b(snap),
        mix,
        player,
        vgm,
    }
}

/// Build the Neo Geo CD YM2610 panel snapshot at the current cut.
pub(crate) fn ngcd_ym2610_view(
    system: &System<Ngcd>,
    mix: Ym2610MixControl,
    recent_commands: Vec<Ym2610CommandLogEntry>,
    vgm: Option<&Ym2610VgmLog>,
) -> Ym2610Debug {
    let cut = system.cut();
    let (command, reply, nmi_enabled, z80_released, sound_bus_held) = system.ngcd_sound_mailbox();
    let player = Ym2610SoundPlayerStatus {
        command,
        reply,
        nmi_enabled,
        z80_released,
        sound_bus_held,
        hold_68000: system.ngcd_debug_hold_68000(),
        recent_commands,
    };
    let vgm_status = BoardMeta::NGCD.status(vgm, cut);
    let snap = system.ngcd_ym2610_snapshot();
    project_snapshot(cut, BoardMeta::NGCD, &snap, mix, player, vgm_status)
}

/// Build the owned VGM capture payload for a Neo Geo CD system.
pub(crate) fn ngcd_ym2610_vgm_capture(
    system: &System<Ngcd>,
    log: &Ym2610VgmLog,
) -> Ym2610VgmCapture {
    let pcm = system.ngcd_debug_memory(NgcdDebugMemory::Pcm);
    log.export(system.cut().edge, "SNK Neo Geo CD", "ネオジオCD", pcm, &[])
}

/// Build the cartridge board (`System<NeoGeo>`) YM2610 panel snapshot at the
/// current cut, returned by `NeoGeoSession`'s `Ym2610ProbeExt::ym2610_view` alongside
/// [`crate::cartridge_lspc_view`].
#[must_use]
pub fn cartridge_ym2610_view(
    system: &System<NeoGeo>,
    mix: Ym2610MixControl,
    recent_commands: Vec<Ym2610CommandLogEntry>,
) -> Ym2610Debug {
    cartridge_ym2610_view_with_vgm(system, mix, recent_commands, None)
}

/// Build the cartridge board (`System<NeoGeo>`) YM2610 panel snapshot including
/// live VGM recording status.
pub(crate) fn cartridge_ym2610_view_with_vgm(
    system: &System<NeoGeo>,
    mix: Ym2610MixControl,
    recent_commands: Vec<Ym2610CommandLogEntry>,
    vgm: Option<&Ym2610VgmLog>,
) -> Ym2610Debug {
    let cut = system.cut();
    let meta = BoardMeta::cartridge(system);
    let (command, reply, nmi_enabled, _pending) = system.neogeo_sound_mailbox();
    let player = Ym2610SoundPlayerStatus {
        command,
        reply,
        nmi_enabled,
        z80_released: true,
        sound_bus_held: false,
        hold_68000: system.neogeo_debug_hold_68000(),
        recent_commands,
    };
    let vgm_status = meta.status(vgm, cut);
    let snap = system.neogeo_ym2610_snapshot();
    project_snapshot(cut, meta, &snap, mix, player, vgm_status)
}

/// Build the owned VGM capture payload from the session's live log for a
/// cartridge `System<NeoGeo>` (including both ADPCM-A `$82` and ADPCM-B `$83`).
pub(crate) fn cartridge_ym2610_vgm_capture_from_log(
    system: &System<NeoGeo>,
    log: &Ym2610VgmLog,
) -> Ym2610VgmCapture {
    let board = system.neogeo_board();
    let (board_name, board_name_ja) = match board {
        Board::Mvs => ("SNK Neo Geo MVS", "ネオジオMVS"),
        Board::Aes => ("SNK Neo Geo AES", "ネオジオAES"),
    };
    let (va, vb) = system.neogeo_debug_pcm_regions();
    // OPNB §8.2: a cartridge with a single shared V ROM serves both ADPCM buses.
    let vb_effective = vb.unwrap_or(va);
    log.export(
        system.cut().edge,
        board_name,
        board_name_ja,
        va,
        vb_effective,
    )
}

/// Build the owned VGM capture payload (including both ADPCM-A `$82` and
/// ADPCM-B `$83` data blocks) for a cartridge `System<NeoGeo>`.
#[must_use]
pub fn cartridge_ym2610_vgm_capture(
    system: &System<NeoGeo>,
    duration_ticks: u64,
    writes: Vec<Ym2610VgmWrite>,
    dropped: u64,
) -> Ym2610VgmCapture {
    let board = system.neogeo_board();
    let (board_name, board_name_ja, chip_hz) = match board {
        Board::Mvs => ("SNK Neo Geo MVS", "ネオジオMVS", MVS_YM2610_HZ),
        Board::Aes => ("SNK Neo Geo AES", "ネオジオAES", AES_YM2610_HZ),
    };
    let (va, vb) = system.neogeo_debug_pcm_regions();
    let adpcm_a = trim_adpcm_blocks(va);
    // OPNB §8.2: a cartridge with a single shared V ROM serves both ADPCM buses.
    let adpcm_b = match vb {
        Some(b) => trim_adpcm_blocks(b),
        None => adpcm_a.clone(),
    };
    Ym2610VgmCapture {
        board_name,
        board_name_ja,
        tick_hz: system.neogeo_grid().ticks_per_second(),
        chip_hz,
        duration_ticks,
        writes,
        adpcm_a,
        adpcm_b,
        dropped,
    }
}

#[test]
fn vgm_page_bounds_and_drop_counts_match_the_retained_prefix() {
    let meta = BoardMeta::NGCD;
    let mut log = Ym2610VgmLog::start(meta, 100, (1, 8));
    let initial = Ym2610VgmWrite {
        tick: 0,
        bank: 1,
        reg: 8,
        value: 1,
    };
    log.writes.resize(MAX_YM2610_VGM_WRITES - 1, initial);
    let write = |port, value, at| NeoBusEvent::YmWrite { port, value, at };
    log.fold(
        &[
            write(3, 2, 99),  // before capture
            write(1, 3, 101), // wrong bank
            write(3, 4, 102), // final retained write
            write(3, 5, 103),
            write(1, 6, 104),
            write(3, 7, 105),
            write(3, 8, 106), // at the exclusive cut
        ],
        106,
    );
    let page = |offset, limit| meta.vgm_page(Some(&log), Time::ngcd(106), offset, limit);
    let first = page(0, usize::MAX);
    assert_eq!(first.writes.len(), MAX_YM2610_VGM_PAGE);
    assert_eq!(first.status.write_count, MAX_YM2610_VGM_WRITES);
    assert_eq!(first.status.dropped, 2);
    assert_eq!(first.status.duration_ticks, 6);
    let last = page(MAX_YM2610_VGM_WRITES - 1, 2);
    assert_eq!(
        last.writes,
        &[Ym2610VgmWrite {
            tick: 2,
            value: 4,
            ..initial
        }]
    );
    assert!(page(0, 0).writes.is_empty());
    assert!(page(usize::MAX, usize::MAX).writes.is_empty());
}
