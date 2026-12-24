// SPDX-License-Identifier: MPL-2.0
//! Tests of the opt-in Play schedule (ADR-0026): a run gives the same result
//! however it is cut, field edges stay settled, bus waits match Exact, and
//! Exact states, stops and traces are refused.
//!
//! The inline `ARMv3` words were assembled by hand from the encodings used in
//! `video_tests.rs` and `cel_tests.rs`.

extern crate std;

use alloc::{vec, vec::Vec};
use core::{cell::RefCell, num::NonZeroU64};

use top_bus::av::{AudioSink, PcmBatch};
use top_madam::ccb_flags;
use top_state::xxh64;
use top_time::Time;

use super::{
    Tdo, TdoConfig, TdoController, TdoExecutionProfile, TdoFirmware, TdoProfile, TdoVideoArena,
    audio_tests::ROM_END_TO_END_AUDIO,
    debug::{Access, Cpu, Debugger, Error, Phase, Rule, Space, Step},
    machine::play,
    prelude::*,
    tests::{file_bytes, positional_bytes, run_to, tamper},
    video_tests::{DotLog, ROM_ENTER_DRAM, build_rom, install_rich_vdl_fixture, write_vram_word},
};
use top_core::{Play, RunOutcome, System};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

/// A CEL pixel step: its tick, when the engine is done with it and whether it
/// took a bus beat.
type CelStep = (u64, u64, bool);

std::thread_local! {
    static CEL_STEPS: RefCell<Vec<CelStep>> = const { RefCell::new(vec![]) };
}

pub(super) fn log_cel_step(at: u64, end: u64, beat: bool) {
    CEL_STEPS.with_borrow_mut(|steps| steps.push((at, end, beat)));
}

const CCB: u32 = 0x200;
const CEL_PIXELS: u32 = 0x3000;
/// Index of the HCNT write in [`GUEST`].
const HCNT_WRITE: usize = 19;

// Reads the raster into displayed RAM, changes a displayed palette entry,
// restarts a CEL over the same picture and moves the raster, for ever.
const GUEST: [u32; 27] = [
    0xE59F_1050, // ldr r1, [pc, #80]     ; CLIO
    0xE59F_2050, // ldr r2, [pc, #80]     ; framebuffer
    0xE59F_3050, // ldr r3, [pc, #80]     ; palette command of the VDL
    0xE59F_4050, // ldr r4, [pc, #80]     ; its value
    0xE59F_8050, // ldr r8, [pc, #80]     ; MADAM
    0xE3A0_9C02, // mov r9, #0x200        ; CCB
    0xE3A0_5000, // mov r5, #0
    0xE591_6030, // loop: ldr r6, [r1, #0x30] ; HCNT
    0xE582_6010, // str r6, [r2, #16]
    0xE591_7034, // ldr r7, [r1, #0x34]   ; VCNT
    0xE582_7014, // str r7, [r2, #20]
    0xE224_40FF, // eor r4, r4, #0xff
    0xE583_4000, // str r4, [r3]
    0xE588_95A4, // str r9, [r8, #0x5A4]  ; NEXTCCB
    0xE588_9100, // str r9, [r8, #0x100]  ; SPRSTRT
    0xE285_5007, // add r5, r5, #7
    0xE205_503F, // and r5, r5, #0x3f
    0xE581_5080, // str r5, [r1, #0x80]   ; HDELAY
    0xE286_6018, // add r6, r6, #24
    0xE581_6030, // str r6, [r1, #0x30]   ; HCNT
    0xEAFF_FFF1, // b loop
    0xE1A0_0000, // nop
    0x0340_0000,
    0x0020_0000,
    0x0021_0010,
    0x0160_6000,
    0x0330_0000,
];

fn write_dram(sys: &mut System<Tdo>, address: u32, words: &[u32]) {
    let start = usize::try_from(address).unwrap();
    for (i, word) in words.iter().enumerate() {
        assert!(tamper(sys, |m| m
            .bus
            .dram
            .write(start + i * 4, &word.to_be_bytes())));
    }
}

fn boot(move_raster: bool, execution: TdoExecutionProfile) -> System<Tdo> {
    let config = TdoConfig::stock(TdoProfile::Fz1Usa).with_execution(execution);
    let firmware = TdoFirmware::synthetic(build_rom(ROM_ENTER_DRAM), None).unwrap();
    let mut sys = System::<Tdo>::tdo_power_on(config, firmware, INSTANCE).unwrap();
    install_rich_vdl_fixture(&mut sys, false);
    // Repeat the first VDL entry, so palette writes keep mattering.
    write_vram_word(&mut sys, 0x0001_000C, 0x0021_0000);
    let mut guest = GUEST;
    if !move_raster {
        guest[HCNT_WRITE] = 0xE1A0_0000;
    }
    write_dram(&mut sys, 0x1000, &guest);
    write_dram(&mut sys, CEL_PIXELS, &[0x7C01_03E0; 64]);
    // A 64x2 uncoded 16-bit CEL.
    write_dram(
        &mut sys,
        CCB,
        &[
            ccb_flags::LAST
                | ccb_flags::SPABS
                | ccb_flags::LDSIZE
                | ccb_flags::CCBPRE
                | ccb_flags::YOXY
                | ccb_flags::ACW,
            0,
            CEL_PIXELS,
            0,
            0,
            0,
            1 << 20,
            0,
            0,
            1 << 16,
            (1 << 6) | (1 << 4) | 6,
            (30 << 16) | (1 << 12) | 63,
        ],
    );
    tamper(&mut sys, |m| {
        for (register, value) in [
            (0x0130, 0x0000_1414),
            (0x0134, 0x00EF_013F),
            (0x013C, 0x0020_0000),
            (0x0110, 0x2000_0000),
            (0x0120, 0x1F00_1F00),
        ] {
            m.bus.madam.write_word(register, value);
        }
    });
    sys
}

#[derive(Default)]
struct Pcm {
    next: Option<u64>,
    frames: Vec<[i16; 2]>,
}

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert!(self.next.is_none_or(|next| next == batch.first));
        self.next = Some(batch.first + u64::try_from(batch.frames.len()).unwrap());
        self.frames.extend_from_slice(batch.frames);
    }
}

#[derive(Default)]
struct Output {
    dots: DotLog,
    pcm: Pcm,
}

impl Output {
    fn run(&mut self, sys: &mut System<Tdo>, edge: u64) {
        let target = Time::tdo(edge);
        let mut slot = sys.slot();
        assert_eq!(
            sys.run_tdo_until_av(&mut Play, target, &mut slot, &mut self.dots, &mut self.pcm),
            RunOutcome::Reached(target)
        );
        assert_eq!(sys.cut(), target);
    }
}

fn digest(sys: &System<Tdo>) -> u64 {
    xxh64(0, &positional_bytes(sys))
}

/// Effect tick of the ARM60 register access in flight at the cut.
fn pending_access(sys: &System<Tdo>) -> Option<u64> {
    let board = &sys.machine().bus.board;
    (board.in_flight_active && board.in_flight_addr >= 0x0320_0000)
        .then_some(board.in_flight_effect)
}

/// Uneven cuts up to `end`: in turns, around register accesses and in CEL
/// lists. Returns the cuts and how many of each of the last two there are.
fn uneven_cuts(sys: &mut System<Tdo>, from: u64, end: u64) -> (Vec<u64>, usize, usize) {
    let tick = u64::from(sys.tdo_timebase().dspp());
    let turn = tick * play::TURN_TICKS;
    let (mut cuts, mut accesses, mut busy) = (vec![], 0, 0);
    let mut edge = from;
    let mut step = 0;
    while edge < end {
        run_to(sys, edge);
        cuts.push(edge);
        busy += usize::from(sys.tdo_cel_busy() && edge % turn != 0);
        if let Some(at) = pending_access(sys).filter(|&at| at > edge + 1) {
            // The access completes at `at`: before, between and after it.
            cuts.extend([at - 1, at, at + 1]);
            accesses += 1;
            edge = at + 1;
        }
        step += 1;
        edge += match step % 4 {
            0 => 1,
            1 => tick * 5 + 1,
            2 => turn - edge % turn,
            _ => tick * 13 + 7,
        };
    }
    (cuts, accesses, busy)
}

#[test]
fn play_result_does_not_depend_on_cuts() {
    for move_raster in [false, true] {
        let make = || boot(move_raster, TdoExecutionProfile::Play);
        let line = u64::from(make().tdo_timebase().line());
        // The displayed lines around 24, then the end of the field.
        let field = make().next_tdo_field_cut().edge;
        let windows = [(24 * line, 27 * line), (field - 2 * line, field + 2 * line)];
        let end = field + 3 * line;

        let mut straight = make();
        let mut whole = Output::default();
        whole.run(&mut straight, end);

        let mut cuts = vec![];
        let mut scout = make();
        for (from, to) in windows {
            let (found, accesses, busy) = uneven_cuts(&mut scout, from, to);
            assert!(accesses > 5, "{accesses} cuts at a register access");
            assert!(busy > 5, "{busy} cuts in a CEL list and a turn");
            cuts.extend(found);
        }
        if !move_raster {
            cuts.push(field);
        }
        assert!(
            cuts.iter().any(|cut| cut % line != 0),
            "no cut inside a line"
        );
        cuts.sort_unstable();
        cuts.dedup();

        let mut split = make();
        let mut parts = Output::default();
        for (i, &cut) in cuts.iter().enumerate() {
            parts.run(&mut split, cut);
            // Move to a new machine through both durable forms, by turns.
            if i % 48 == 0 {
                let mut next = make();
                if i % 96 == 0 {
                    let mut tools = next.tdo_file_tools().unwrap();
                    next.tdo_load_file(&file_bytes(&split), &mut tools).unwrap();
                } else {
                    let mut scratch = next.state_scratch();
                    next.tdo_load_positional(&positional_bytes(&split), &mut scratch)
                        .unwrap();
                }
                assert_eq!(digest(&next), digest(&split));
                split = next;
            }
        }
        parts.run(&mut split, end);

        assert!(whole.dots.0 == parts.dots.0, "dots differ");
        assert!(whole.pcm.frames == parts.pcm.frames, "PCM differs");
        assert_eq!(
            digest(&straight),
            digest(&split),
            "state differs, move_raster {move_raster}"
        );
    }
}

// Starts a CEL list, then works in DRAM for ever. A counter without a short
// period picks the accesses, so that the loop cannot lock to the engine.
const WORKER: [u32; 16] = [
    0xE59F_8030, // ldr r8, [pc, #48]     ; MADAM
    0xE3A0_9C02, // mov r9, #0x200        ; CCB
    0xE59F_A02C, // ldr r10, [pc, #44]    ; data
    0xE588_95A4, // str r9, [r8, #0x5A4]  ; NEXTCCB
    0xE588_9100, // str r9, [r8, #0x100]  ; SPRSTRT
    0xE59A_6000, // loop: ldr r6, [r10]
    0xE085_5105, // add r5, r5, r5, lsl #2
    0xE285_5007, // add r5, r5, #7
    0xE315_0201, // tst r5, #0x10000000
    0x158A_6010, // strne r6, [r10, #16]
    0xE315_0101, // tst r5, #0x40000000
    0x0286_6018, // addeq r6, r6, #24
    0x159A_6004, // ldrne r6, [r10, #4]
    0xEAFF_FFF6, // b loop
    0x0330_0000,
    0x0000_8000,
];

/// What the engine did in one list, and its mean waits in
/// thousandths of a bus tick.
#[derive(Debug)]
struct CelWaits {
    beats: usize,
    clipped: usize,
    transparent: usize,
    yields: usize,
    after_clipped: u64,
    after_transparent: u64,
}

/// Draws three CELs with clipped, transparent and opaque runs in each row.
fn cel_waits(execution: TdoExecutionProfile) -> CelWaits {
    const ROWS: u32 = 64;
    const NEXT: u32 = 0x40;
    let mut sys = boot(false, execution);
    write_dram(&mut sys, 0x1000, &WORKER);
    let mut pixels = vec![];
    for i in 0..ROWS as usize {
        // Another transparent run in every row.
        let (from, len) = (6 + i * 5 % 8, 4 + i * 7 % 12);
        let mut row = [0x7C01_03E0; 32];
        row[from..from + len].fill(0);
        pixels.extend(row);
    }
    write_dram(&mut sys, CEL_PIXELS, &pixels);
    for (i, left) in [16_u32, 12, 8].into_iter().enumerate() {
        let ccb = CCB + NEXT * u32::try_from(i).unwrap();
        let last = if i == 2 { ccb_flags::LAST } else { 0 };
        let flags = last
            | ccb_flags::NPABS
            | ccb_flags::SPABS
            | ccb_flags::LDSIZE
            | ccb_flags::CCBPRE
            | ccb_flags::YOXY
            | ccb_flags::ACW;
        let left = (left << 16).wrapping_neg();
        #[rustfmt::skip]
        let words = [
            flags, ccb + NEXT, CEL_PIXELS, 0, left, 0, 1 << 20, 0, 0, 1 << 16,
            ((ROWS - 1) << 6) | (1 << 4) | 6, (30 << 16) | (1 << 12) | 63,
        ];
        write_dram(&mut sys, ccb, &words);
    }

    CEL_STEPS.with_borrow_mut(Vec::clear);
    let field = sys.next_tdo_field_cut().edge;
    run_to(&mut sys, field);
    assert!(!sys.tdo_cel_busy());
    let steps = CEL_STEPS.take();
    let tick = u64::from(sys.tdo_timebase().dspp());
    let mean = |pause: u64| {
        let waits = steps.windows(2).filter_map(|pair| {
            let [(at, end, beat), (next, ..)] = pair else {
                return None;
            };
            (!beat && end - at == pause * tick).then_some(next - at)
        });
        let (count, sum) = waits.fold((0, 0), |(n, sum), wait| (n + 1, sum + wait));
        (count, sum * 1_000 / (count * tick))
    };
    let (clipped, after_clipped) = mean(1);
    let (transparent, after_transparent) = mean(2);
    CelWaits {
        beats: steps.iter().filter(|step| step.2).count(),
        clipped: usize::try_from(clipped).unwrap(),
        transparent: usize::try_from(transparent).unwrap(),
        yields: steps
            .windows(2)
            .filter(|pair| pair[0].2 && pair[1].0 > pair[0].1)
            .count(),
        after_clipped,
        after_transparent,
    }
}

/// Guards `ARM_CYCLE_TICKS` and `ARM_IDLE_SLOT` (U-1023). They are averages of
/// the Exact schedule over real scenes. This program has another mix of
/// accesses, so Play is only near Exact here. The narrow check is the one on
/// Exact itself: if it fails, its arbitration changed and the constants must be
/// derived again.
#[test]
fn cel_waits_for_arm60_as_long_as_under_exact() {
    let [exact, play] = [TdoExecutionProfile::Exact, TdoExecutionProfile::Play].map(cel_waits);
    let both = std::format!("{exact:?} {play:?}");
    assert!(exact.after_clipped.abs_diff(2_482) <= 30, "{both}");
    assert!(exact.after_transparent.abs_diff(2_718) <= 30, "{both}");

    assert_eq!(exact.beats, play.beats);
    assert_eq!(exact.clipped, play.clipped);
    assert_eq!(exact.transparent, play.transparent);
    // Exact does not wait after a burst that finds ARM60 off the bus.
    assert!(
        exact.yields.abs_diff(play.yields) * 100 <= exact.yields,
        "{both}"
    );
    // A fifth of a tick.
    assert!(
        exact.after_clipped.abs_diff(play.after_clipped) <= 200,
        "{both}"
    );
    assert!(
        exact.after_transparent.abs_diff(play.after_transparent) <= 200,
        "{both}"
    );
}

#[test]
fn a_dspp_program_run_whole_moves_the_same_words_and_samples() {
    let boot = |execution| {
        let config = TdoConfig::stock(TdoProfile::Fz1Usa).with_execution(execution);
        let firmware = TdoFirmware::synthetic(build_rom(ROM_END_TO_END_AUDIO), None).unwrap();
        System::<Tdo>::tdo_power_on(config, firmware, INSTANCE).unwrap()
    };
    let [mut exact, mut play, mut split] = [
        TdoExecutionProfile::Exact,
        TdoExecutionProfile::Play,
        TdoExecutionProfile::Play,
    ]
    .map(boot);
    let frame = u64::from(exact.tdo_timebase().cdda_pair());
    // After the program of frame 21 sleeps, so both stand at the same place.
    let end = 22 * frame - frame / 4;
    let [mut exact_out, mut play_out, mut split_out] = [(); 3].map(|()| Output::default());
    exact_out.run(&mut exact, end);
    play_out.run(&mut play, end);

    assert!(exact_out.pcm.frames.iter().any(|&[left, _]| left > 0x3000));
    assert_eq!(play_out.pcm.frames, exact_out.pcm.frames);
    assert_eq!(
        play.tdo_dram()[0x600..0x60C],
        exact.tdo_dram()[0x600..0x60C]
    );
    for register in [0x400, 0x404, 0x500, 0x504] {
        assert_eq!(
            play.tdo_madam().peek_word(register),
            exact.tdo_madam().peek_word(register),
            "DMA register {register:#x}"
        );
    }
    assert_eq!(
        play.tdo_clio().int0_pending_effective(),
        exact.tdo_clio().int0_pending_effective()
    );

    // The DSPP stands ahead of some of these cuts. States there load.
    let period = u64::from(split.tdo_timebase().dspp());
    let (mut edge, mut ahead) = (0, 0);
    while edge < end {
        edge = (edge + frame / 37 + 11).min(end);
        split_out.run(&mut split, edge);
        if split.machine().bus.audio.dspp_next_tick <= edge + period {
            continue;
        }
        ahead += 1;
        let mut tools = split.tdo_file_tools().unwrap();
        let state = file_bytes(&split);
        split.tdo_load_file(&state, &mut tools).unwrap();
    }
    assert!(ahead > 0, "no cut inside a program");
    assert_eq!(split_out.pcm.frames, play_out.pcm.frames);
    assert_eq!(digest(&split), digest(&play));
}

#[test]
fn unchanged_input_at_a_cut_changes_nothing() {
    let pad = Some(TdoController::Pad { buttons: 0 });
    let make = || {
        let mut sys = boot(true, TdoExecutionProfile::Play);
        assert!(sys.tdo_set_controller(0, pad));
        sys
    };
    let turn = u64::from(make().tdo_timebase().dspp()) * play::TURN_TICKS;
    let mut plain = make();
    let mut touched = make();
    for step in 1..200 {
        run_to(&mut touched, step * (3 * turn + 11));
        assert!(touched.tdo_set_controller(0, pad));
    }
    run_to(&mut plain, 700 * turn);
    run_to(&mut touched, 700 * turn);
    assert_eq!(digest(&plain), digest(&touched));
}

#[test]
fn a_field_is_settled_at_its_edge() {
    let mut sys = boot(false, TdoExecutionProfile::Play);
    let turn = u64::from(sys.tdo_timebase().dspp()) * play::TURN_TICKS;
    let mut arena = TdoVideoArena::new();
    let mut slot = sys.slot();
    let mut off_grid = 0;
    for _ in 0..3 {
        let field = sys.tdo_field();
        let mut writer = arena.writer();
        assert_eq!(
            sys.run_tdo_until_video(field.target, &mut slot, &mut writer),
            RunOutcome::Reached(field.target)
        );
        let info = sys.tdo_field_info(field).unwrap();
        assert!(info.complete && info.aligned, "{info:?}");
        assert!(sys.finish_tdo_field(field, writer).is_some());
        off_grid += u32::from(field.target.edge % turn != 0);
    }
    assert!(off_grid > 0, "a field edge must fall inside a grid turn");
}

#[test]
fn arm60_requests_leave_no_edge_behind() {
    // Issue #2167: the field is normalised from the first Play epoch.
    let mut sys = boot(true, TdoExecutionProfile::Play);
    let line = u64::from(sys.tdo_timebase().line());
    for step in 1..300 {
        run_to(&mut sys, step * (line / 7 + 5));
        let arm = alloc::format!("{:?}", sys.tdo_registers());
        assert!(arm.contains("request_edge: 0 }"), "{arm}");
    }
}

#[test]
fn play_and_exact_refuse_each_others_states() {
    let edge = 1_000_000;
    let [mut exact, mut play] = [TdoExecutionProfile::Exact, TdoExecutionProfile::Play]
        .map(|execution| boot(false, execution));
    run_to(&mut exact, edge);
    run_to(&mut play, edge);
    assert_eq!(play.tdo_state_identity().1, 1001);
    assert_ne!(exact.tdo_state_identity().0, play.tdo_state_identity().0);
    assert_eq!(exact.tdo_state_identity().2, play.tdo_state_identity().2);

    let states = [&exact, &play].map(|sys| (positional_bytes(sys), file_bytes(sys)));
    for (sys, (positional, file)) in [(&mut exact, &states[1]), (&mut play, &states[0])] {
        let before = digest(sys);
        let mut scratch = sys.state_scratch();
        assert!(sys.tdo_load_positional(positional, &mut scratch).is_err());
        let mut tools = sys.tdo_file_tools().unwrap();
        assert!(sys.tdo_load_file(file, &mut tools).is_err());
        assert_eq!(digest(sys), before);
    }
}

#[test]
fn play_refuses_stops_and_traces_and_keeps_running() {
    let mut debug = Debugger::new(boot(false, TdoExecutionProfile::Play), false);
    let rule = Rule {
        space: Space::Arm,
        access: Access::Execute,
        addresses: 0..=u32::MAX,
        phase: Phase::Pre,
        value: None,
        status: None,
    };
    assert!(matches!(debug.set_rule(rule), Err(Error::PlayProfile)));
    assert!(matches!(
        debug.step(Cpu::Arm, Step::Into),
        Err(Error::PlayProfile)
    ));
    assert!(matches!(debug.record(true), Err(Error::PlayProfile)));
    let target = Time::tdo(1_000_000);
    assert!(debug.run_until(target).is_ok());
    assert_eq!(debug.cut(), target);
}
