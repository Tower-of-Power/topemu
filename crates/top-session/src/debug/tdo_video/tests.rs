// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_core::{
    Apply, ApplyClass, CycleStatus, Inspect, Observer, Play, Rewind, RunOutcome, SourceId, System,
    TableKind, Time,
    av::{AudioSink, PcmBatch, audio_digest},
    tdo::{
        AUDIO_RATE, MADAM_CEL_MASTER_ID, ROM_LEN, Tdo, TdoConfig, TdoFirmware, TdoProfile,
        TdoVideoArena, prelude::*,
    },
};
use top_host_api::{
    TDO_VRAM_PAGE_COUNT, TdoCelDisposition, TdoSportFunction, TdoVdlLineHighlight, tdo_vram_role,
};

use super::{TdoVideoObserver, tdo_video_view};

const MADAM: u32 = 0x0330_0000;
const SPORT: u32 = 0x0320_0000;
const VRAM: u32 = 0x0020_0000;
const VDL1_ADDR: u32 = 0x0021_0000;
const VDL2_ADDR: u32 = 0x0021_0024;
const CCB0_ADDR: u32 = 0x0000_0200;
const CCB1_ADDR: u32 = 0x0000_0260;
const SRC0_ADDR: u32 = 0x0000_0300;
const SRC1_ADDR: u32 = 0x0000_0340;
const PLUT1_ADDR: u32 = 0x0000_0380;

// CCB0: unpacked 16-bpp linear 4x2 red sprite at (10, 0), chaining to CCB1.
const CCB0_FLAGS: u32 = (1 << 29)
    | (1 << 28)
    | (1 << 26)
    | (1 << 25)
    | (1 << 24)
    | (1 << 22)
    | (1 << 21)
    | (1 << 18)
    | (1 << 17);

// CCB1: unpacked 4-bpp coded 2x2 green sprite at (12, 0), inheriting size/PIXC, LAST.
const CCB1_FLAGS: u32 = (1 << 30)
    | (1 << 29)
    | (1 << 28)
    | (1 << 27)
    | (1 << 23)
    | (1 << 22)
    | (1 << 21)
    | (1 << 18)
    | (1 << 17);

fn emit_store(arm: &mut Vec<u32>, address: u32, value: u32) {
    arm.extend([
        0xe59f_0008, // ldr r0, [pc, #8]
        0xe59f_1008, // ldr r1, [pc, #8]
        0xe580_1000, // str r1, [r0]
        0xea00_0001, // b past both literals
        address,
        value,
    ]);
}

fn emit_load(arm: &mut Vec<u32>, address: u32) {
    arm.extend([
        0xe59f_0004, // ldr r0, [pc, #4]
        0xe590_1000, // ldr r1, [r0]
        0xea00_0000, // b past literal
        address,
    ]);
}

fn emit_sport_and_vdl(arm: &mut Vec<u32>) {
    // SPORT sequence before enabling VDL serial scanout clocks.
    emit_store(arm, VRAM + 2 * 2048, 0x0421_0842);
    emit_load(arm, SPORT + (2 << 2));
    emit_store(arm, SPORT + (3 << 2), 0xFFFF_FFFF);
    emit_store(arm, SPORT + (1 << 13), 0x7C00_03E0);
    emit_store(arm, SPORT + (2 << 13) + (4 << 2), 0xFFFF_0000);

    let vdl1_display =
        0xC000_0000 | (1 << 25) | (1 << 11) | (2 << 15) | (2 << 4) | (1 << 3) | (1 << 2);
    let vdl1_dma = (1 << 21) | (1 << 18) | (1 << 16) | (1 << 15) | (5 << 9) | 2;
    for (idx, word) in [
        vdl1_dma,
        VRAM,
        VRAM,
        20,
        0x0160_6000,
        0x02C0_C000,
        0x0330_3000,
        0xE010_2030,
        vdl1_display,
    ]
    .into_iter()
    .enumerate()
    {
        emit_store(arm, VDL1_ADDR + u32::try_from(idx * 4).unwrap(), word);
    }

    for (idx, word) in [2u32 << 9, VRAM, VRAM, 0, 0xE011_2233, 0xC000_0000]
        .into_iter()
        .enumerate()
    {
        emit_store(arm, VDL2_ADDR + u32::try_from(idx * 4).unwrap(), word);
    }

    emit_store(arm, MADAM + 0x0580, VDL1_ADDR);
    emit_store(arm, MADAM + 0x0008, (1 << 13) | (1 << 14));
}

fn emit_cels(arm: &mut Vec<u32>) {
    emit_store(arm, MADAM + 0x0130, 0x0000_1414);
    emit_store(arm, MADAM + 0x0134, 0x00EF_013F);
    emit_store(arm, MADAM + 0x0138, VRAM);
    emit_store(arm, MADAM + 0x013C, VRAM);
    emit_store(arm, MADAM + 0x0110, 0x6000_0000);

    for idx in 0..4u32 {
        emit_store(arm, SRC0_ADDR + idx * 4, 0x7C00_7C00);
    }
    let ccb0_words: [u32; 15] = [
        CCB0_FLAGS,
        CCB1_ADDR,
        SRC0_ADDR,
        0,
        10 << 16,
        0,
        1 << 20,
        0,
        0,
        1 << 16,
        0,
        0,
        0x1F00_1F00,
        (1 << 6) | (1 << 4) | 6,
        (1 << 12) | 3,
    ];
    for (idx, word) in ccb0_words.into_iter().enumerate() {
        emit_store(arm, CCB0_ADDR + u32::try_from(idx * 4).unwrap(), word);
    }

    emit_store(arm, PLUT1_ADDR, 0x0000_03E0);
    emit_store(arm, SRC1_ADDR, 0x1100_0000);
    emit_store(arm, SRC1_ADDR + 8, 0x1100_0000);
    let ccb1_words: [u32; 8] = [
        CCB1_FLAGS,
        0,
        SRC1_ADDR,
        PLUT1_ADDR,
        12 << 16,
        0,
        (1 << 6) | 3,
        1,
    ];
    for (idx, word) in ccb1_words.into_iter().enumerate() {
        emit_store(arm, CCB1_ADDR + u32::try_from(idx * 4).unwrap(), word);
    }

    emit_store(arm, MADAM + 0x05A4, CCB0_ADDR);
    emit_store(arm, MADAM + 0x0100, 1);
}

/// Builds a deterministic synthetic `ARMv3` big-endian ROM exercising SPORT,
/// a 2-entry VDL display list, and a 2-CCB overlapping CEL chain.
fn synthetic_video_system() -> System<Tdo> {
    let mut arm: Vec<u32> = vec![
        0xe51f_f004, // ldr pc, [pc, #-4]
        0x0300_0008, // Execute from permanent ROM mapping.
    ];
    emit_store(&mut arm, 0x0000_0100, 0);
    emit_sport_and_vdl(&mut arm);
    emit_cels(&mut arm);
    arm.push(0xeaff_fffe); // b .

    let mut rom = vec![0u8; ROM_LEN];
    for (bytes, word) in rom.chunks_exact_mut(4).zip(arm) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    let firmware = TdoFirmware::synthetic(rom.into_boxed_slice(), None).unwrap();
    System::tdo_power_on(
        TdoConfig::stock(TdoProfile::Fz1Usa),
        firmware,
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn positional(system: &System<Tdo>) -> Vec<u8> {
    let mut bytes = vec![0u8; system.tdo_positional_len()];
    system
        .tdo_save_positional(&mut bytes, &mut system.state_scratch())
        .unwrap();
    bytes
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Pcm {
    first: Option<u64>,
    frames: Vec<[i16; 2]>,
}

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, AUDIO_RATE);
        let first = *self.first.get_or_insert(batch.first);
        assert_eq!(
            batch.first,
            first + u64::try_from(self.frames.len()).unwrap()
        );
        self.frames.extend_from_slice(batch.frames);
    }
}

fn run_two_fields_observed(system: &mut System<Tdo>) -> (TdoVideoObserver, u64) {
    let mut inspect = Inspect::trace(TdoVideoObserver::new(system), TableKind::Exact);
    let mut slot = system.slot();
    let mut arena = TdoVideoArena::new();
    let mut last_digest = 0;

    for _ in 0..2 {
        let field = system.tdo_field();
        let mut writer = arena.writer();
        assert_eq!(
            system.run_tdo_observed_with_video(&mut inspect, field.target, &mut slot, &mut writer),
            RunOutcome::Reached(field.target)
        );
        last_digest = system
            .finish_tdo_field(field, writer)
            .unwrap()
            .digest()
            .unwrap();
    }
    inspect.obs.commit();
    (inspect.obs, last_digest)
}

#[test]
fn observing_and_snapshotting_preserves_canonical_video_audio_and_state() {
    let mut baseline = synthetic_video_system();
    let mut observed = synthetic_video_system();
    let mut video_slot = baseline.slot();
    let mut video_arena = TdoVideoArena::new();
    let mut base_digest = 0;

    for _ in 0..2 {
        let field = baseline.tdo_field();
        let mut writer = video_arena.writer();
        assert_eq!(
            baseline.run_tdo_field(field, &mut video_slot, &mut writer),
            RunOutcome::Reached(field.target)
        );
        base_digest = baseline
            .finish_tdo_field(field, writer)
            .unwrap()
            .digest()
            .unwrap();
    }

    let (capture, obs_digest) = run_two_fields_observed(&mut observed);
    assert_eq!(obs_digest, base_digest);
    let baseline_pos = positional(&baseline);
    assert_eq!(positional(&observed), baseline_pos);

    // Repeated snapshots (both observed and pure passive) leave System<Tdo> untouched.
    let snap_a = capture.snapshot(&observed);
    let snap_b = capture.snapshot(&observed);
    assert_eq!(snap_a, snap_b);
    let passive_a = tdo_video_view(&observed);
    let passive_b = tdo_video_view(&observed);
    assert_eq!(passive_a, passive_b);
    assert_eq!(positional(&observed), baseline_pos);

    // Verify Play vs observed audio digest and positional state bit-identity.
    let mut audio_base = synthetic_video_system();
    let mut audio_obs = synthetic_video_system();
    let mut base_audio_slot = audio_base.slot();
    let mut obs_audio_slot = audio_obs.slot();
    let mut base_pcm = Pcm::default();
    let mut obs_pcm = Pcm::default();
    let mut audio_inspect = Inspect::trace(TdoVideoObserver::new(&audio_obs), TableKind::Exact);
    let target = Time::tdo(32 * u64::from(audio_base.tdo_timebase().cdda_pair()));
    assert_eq!(
        audio_base.tdo_run_until_audio(&mut Play, target, &mut base_audio_slot, &mut base_pcm),
        RunOutcome::Reached(target)
    );
    assert_eq!(
        audio_obs.tdo_run_until_audio(
            &mut audio_inspect,
            target,
            &mut obs_audio_slot,
            &mut obs_pcm
        ),
        RunOutcome::Reached(target)
    );
    assert_eq!(positional(&audio_obs), positional(&audio_base));
    assert_eq!(
        audio_digest(obs_pcm.first.unwrap(), &obs_pcm.frames).unwrap(),
        audio_digest(base_pcm.first.unwrap(), &base_pcm.frames).unwrap(),
    );
}

#[test]
fn cel_viewer_captures_ccbs_previews_quads_hit_map_and_cycle_costs() {
    let mut system = synthetic_video_system();
    let (observer, _) = run_two_fields_observed(&mut system);
    let view = observer.snapshot(&system);

    assert!(view.observed);
    assert_eq!(view.cels.len(), 2);

    let cel0 = &view.cels[0];
    assert_eq!(cel0.address, CCB0_ADDR);
    assert_eq!(cel0.flags, CCB0_FLAGS);
    assert_eq!(cel0.next_ptr, CCB1_ADDR);
    assert_eq!(cel0.source_ptr, SRC0_ADDR);
    assert_eq!(cel0.pre0, (1 << 6) | (1 << 4) | 6);
    assert_eq!(cel0.pre1, (1 << 12) | 3);
    assert_eq!(cel0.pixc, 0x1F00_1F00);
    assert_eq!(cel0.xpos, 10 << 16);
    assert_eq!(cel0.ypos, 0);
    assert_eq!(cel0.hdx, 1 << 20);
    assert_eq!(cel0.vdy, 1 << 16);
    assert_eq!(cel0.quad_corners, [[10, 0], [14, 0], [14, 2], [10, 2]]);
    assert_eq!(cel0.disposition, TdoCelDisposition::Completed);
    assert_eq!(cel0.cycles.fetch_beats, 1);
    assert_eq!(cel0.cycles.pixel_write_beats, 8);
    assert_eq!(cel0.cycles.total_beats, 9);
    assert!(cel0.cycles.elapsed_ticks > 0);
    assert!(cel0.cycles.elapsed_b_ticks >= 44);
    let preview0 = cel0.source_preview.as_ref().unwrap();
    assert_eq!((preview0.width, preview0.height), (4, 2));
    assert_eq!(preview0.pixel(0, 0), Some(([255, 0, 0], true)));
    assert_eq!(preview0.pixel(3, 1), Some(([255, 0, 0], true)));

    let cel1 = &view.cels[1];
    assert_eq!(cel1.address, CCB1_ADDR);
    assert_eq!(cel1.plut_ptr, PLUT1_ADDR);
    assert_eq!(cel1.plut[1], 0x03E0);
    assert_eq!(cel1.hdx, 1 << 20);
    assert_eq!(cel1.vdy, 1 << 16);
    assert_eq!(cel1.pixc, 0x1F00_1F00);
    assert_eq!(cel1.quad_corners, [[12, 0], [14, 0], [14, 2], [12, 2]]);
    assert_eq!(cel1.cycles.fetch_beats, 1);
    assert_eq!(cel1.cycles.pixel_write_beats, 4);
    assert_eq!(cel1.cycles.total_beats, 5);
    let preview1 = cel1.source_preview.as_ref().unwrap();
    assert_eq!((preview1.width, preview1.height), (2, 2));
    assert_eq!(preview1.pixel(0, 0), Some(([0, 255, 0], true)));

    assert_eq!(view.cel_at_pixel(10, 0).map(|c| c.index), Some(0));
    assert_eq!(view.cel_at_pixel(11, 1).map(|c| c.index), Some(0));
    assert_eq!(view.cel_at_pixel(12, 0).map(|c| c.index), Some(1));
    assert_eq!(view.cel_at_pixel(13, 1).map(|c| c.index), Some(1));
    assert!(view.cel_at_pixel(0, 0).is_none());
}

#[test]
fn vram_viewer_captures_pages_previews_and_sport_log() {
    let mut system = synthetic_video_system();
    let (observer, _) = run_two_fields_observed(&mut system);
    let view = observer.snapshot(&system);

    assert_eq!(view.vram.pages.len(), TDO_VRAM_PAGE_COUNT);
    assert_ne!(view.vram.pages[0].roles & tdo_vram_role::DISPLAY_BUFFER, 0);
    assert_ne!(view.vram.pages[0].roles & tdo_vram_role::WORK_BUFFER, 0);
    assert_ne!(view.vram.pages[2].roles & tdo_vram_role::SPORT_SRC, 0);
    assert_ne!(view.vram.pages[3].roles & tdo_vram_role::SPORT_DST, 0);
    assert_ne!(view.vram.pages[4].roles & tdo_vram_role::SPORT_DST, 0);
    assert_ne!(view.vram.pages[32].roles & tdo_vram_role::VDL_LIST, 0);

    assert_eq!(view.vram.sport_log.len(), 4);
    assert_eq!(view.vram.sport_log[0].function, TdoSportFunction::LoadSam);
    assert_eq!(view.vram.sport_log[0].source_page, Some(2));
    assert!(view.vram.sport_log[0].vram_committed && !view.vram.sport_log[0].aborted);
    assert_eq!(view.vram.sport_log[1].function, TdoSportFunction::Copy);
    assert_eq!(view.vram.sport_log[1].source_page, Some(2));
    assert_eq!(view.vram.sport_log[1].dest_page, Some(3));
    assert_eq!(view.vram.sport_log[1].mask, 0xFFFF_FFFF);
    assert_eq!(view.vram.sport_log[2].function, TdoSportFunction::SetColor);
    assert_eq!(view.vram.sport_log[2].flash_color, 0x7C00_03E0);
    assert_eq!(view.vram.sport_log[3].function, TdoSportFunction::FlashFill);
    assert_eq!(view.vram.sport_log[3].dest_page, Some(4));
    assert_eq!(view.vram.sport_log[3].mask, 0xFFFF_0000);
    assert_eq!(view.vram.sport_log[3].flash_color, 0x7C00_03E0);

    assert_eq!(view.vram.work_buffer.base_addr, VRAM);
    assert_eq!(view.vram.work_buffer.stride_words, 320);
    assert_eq!(
        view.vram.work_buffer.preview.pixel(10, 0),
        Some([255, 0, 0])
    );
    assert_eq!(
        view.vram.work_buffer.preview.pixel(12, 0),
        Some([0, 255, 0])
    );
    assert!(view.vram.display_buffer.uses_vdl_clut);
    assert_eq!(
        view.vram.display_buffer.preview.pixel(10, 0),
        Some([255, 0, 0])
    );
    assert_eq!(
        view.vram.display_buffer.preview.pixel(12, 0),
        Some([0, 255, 0])
    );
    assert_eq!(
        view.vram.display_buffer.preview.pixel(0, 0),
        Some([0x10, 0x20, 0x30])
    );
    assert_eq!(
        view.vram.display_buffer.preview.pixel(0, 2),
        Some([0x11, 0x22, 0x33])
    );
}

#[test]
fn vdl_viewer_captures_lines_highlight_passive_fallback_and_rewind() {
    let mut system = synthetic_video_system();
    let (mut observer, _) = run_two_fields_observed(&mut system);
    let view = observer.snapshot(&system);

    assert!(view.vdl.observed);
    assert_eq!(view.vdl.lines.len(), 256);
    assert_eq!(view.vdl.lines[0].line, 5);
    assert_eq!(view.vdl.lines[0].entry_addr, VDL1_ADDR);
    assert!(view.vdl.lines[0].fetched_on_line);
    assert_eq!(view.vdl.lines[0].source_addr, VRAM);
    assert_eq!(view.vdl.lines[0].clut[1], [0x60, 0x60, 0x00]);
    assert_eq!(view.vdl.lines[0].clut[2], [0xC0, 0xC0, 0x00]);
    assert_eq!(view.vdl.lines[0].background, [0x10, 0x20, 0x30]);
    assert!(view.vdl.lines[0].interp.h_normal && view.vdl.lines[0].interp.v_normal);
    assert_eq!(view.vdl.lines[1].line, 6);
    assert!(!view.vdl.lines[1].fetched_on_line);
    assert_eq!(view.vdl.lines[1].source_addr, VRAM + 2);
    assert_eq!(view.vdl.lines[2].line, 7);
    assert_eq!(view.vdl.lines[2].entry_addr, VDL2_ADDR);
    assert!(view.vdl.lines[2].fetched_on_line);
    assert!(!view.vdl.lines[2].bitmap_dma);
    assert_eq!(view.vdl.lines[2].background, [0x11, 0x22, 0x33]);
    assert!(!view.vdl.lines[2].interp.h_normal && !view.vdl.lines[2].interp.v_normal);

    assert_eq!(
        view.vdl_highlight(5),
        Some(TdoVdlLineHighlight {
            line: 5,
            display_row: 0,
            h_start: 120,
            active_dots: 640,
            source_width: 320,
            entry_addr: VDL1_ADDR,
            source_addr: VRAM,
        })
    );

    let passive = tdo_video_view(&system);
    assert!(!passive.observed);
    assert!(!passive.vdl.observed);
    assert_eq!(passive.vdl.lines, view.vdl.lines);
    assert_eq!(
        passive.vram.display_buffer.preview,
        view.vram.display_buffer.preview
    );
    assert_eq!(
        passive.vram.work_buffer.preview,
        view.vram.work_buffer.preview
    );

    let before_rewind = observer.snapshot(&system);
    let mark = observer.mark();
    Observer::apply(
        &mut observer,
        0,
        &Apply {
            source: SourceId::Master(MADAM_CEL_MASTER_ID),
            class: ApplyClass::Start,
            at: system.cut(),
            order: 4,
            addr: 0x0000_0400,
            written: CCB0_FLAGS,
            sampled: 0,
            status: CycleStatus::Ok,
        },
    );
    assert_eq!(observer.snapshot(&system).cels.len(), 3);
    observer.rewind(&mark);
    assert_eq!(observer.snapshot(&system), before_rewind);

    observer.begin_frame(&system);
    assert!(observer.snapshot(&system).cels.is_empty());
    assert_eq!(observer.snapshot(&system).vram.sport_log.len(), 4);
    observer.clear_sport_log();
    assert!(observer.snapshot(&system).vram.sport_log.is_empty());
}
