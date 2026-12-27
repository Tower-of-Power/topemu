// SPDX-License-Identifier: MPL-2.0
//! Tests of the opt-in Play schedule (ADR-0026): a run gives the same result
//! however it is cut, field edges stay settled, bus waits match Exact, and
//! Exact states, stops and traces are refused.
//!
//! The inline `ARMv3` words were assembled by hand from the encodings used in
//! `video_tests.rs` and `cel_tests.rs`.

extern crate std;

use alloc::{vec, vec::Vec};
use core::{
    cell::{Cell, RefCell},
    num::NonZeroU64,
};

use top_bus::av::{AudioSink, PcmBatch};
use top_dspp::DsppObserver;
use top_madam::ccb_flags;
use top_state::xxh64;
use top_time::Time;

use super::{
    Tdo, TdoCelSpeed, TdoConfig, TdoController, TdoExecutionProfile, TdoFaultProbe, TdoFirmware,
    TdoMachine, TdoProfile, TdoVideoArena,
    audio_tests::{AudioDmaTrace, load_dspp_program},
    debug::{Access, Cpu, Debugger, Error, Phase, Rule, Space, Step, Tap},
    machine::play,
    prelude::*,
    tests::{file_bytes, positional_bytes, run_faults_to, run_to, tamper},
    video_tests::{DotLog, ROM_ENTER_DRAM, build_rom, install_rich_vdl_fixture, write_vram_word},
};
use top_core::{Inspect, Play, RunOutcome, System};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

/// A CEL pixel step: its tick, when the engine is done with it and whether it
/// took a bus beat.
type CelStep = (u64, u64, bool);

std::thread_local! {
    static CEL_STEPS: RefCell<Vec<CelStep>> = const { RefCell::new(vec![]) };
    static EVERY_ACCESS_FLUSHES: Cell<bool> = const { Cell::new(false) };
    static WAITED_ACCESSES: Cell<u32> = const { Cell::new(0) };
    static DOTS_WAIT_AT_CUTS: Cell<bool> = const { Cell::new(false) };
    static CEL_STEPS_ONE_BY_ONE: Cell<bool> = const { Cell::new(false) };
}

/// Lets a test make a state from before the rule that settles a cut.
pub(super) fn leaves_dots_waiting() -> bool {
    DOTS_WAIT_AT_CUTS.get()
}

/// Lets a test take the CEL engine through the board after every beat, as a
/// debug tap does.
pub(super) fn steps_cel_beats() -> bool {
    CEL_STEPS_ONE_BY_ONE.get()
}

/// Lets a test produce the line's dots before every register access.
pub(super) fn counts_as_raster_access(meets: bool) -> bool {
    WAITED_ACCESSES.set(WAITED_ACCESSES.get() + u32::from(!meets));
    meets || EVERY_ACCESS_FLUSHES.get()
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
    boot_with(move_raster, |config| config.with_execution(execution))
}

fn boot_with(move_raster: bool, set: impl Fn(TdoConfig) -> TdoConfig) -> System<Tdo> {
    let config = set(TdoConfig::stock(TdoProfile::Fz1Usa));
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

/// Stops inside displayed lines, at uneven places of a line and of a turn.
fn stops_inside_lines(line: u64) -> Vec<u64> {
    (0..40).map(|i| 24 * line + i * (line / 13 + 101)).collect()
}

#[test]
fn a_run_of_cel_beats_takes_the_same_steps_as_single_ones() {
    for (move_raster, cel_speed) in [
        (false, TdoCelSpeed::Exact),
        (true, TdoCelSpeed::Exact),
        (false, TdoCelSpeed::Fast),
    ] {
        let run = |single| {
            CEL_STEPS_ONE_BY_ONE.set(single);
            CEL_STEPS.with_borrow_mut(Vec::clear);
            let mut sys = boot_with(move_raster, |config| {
                config
                    .with_execution(TdoExecutionProfile::Play)
                    .with_cel_speed(cel_speed)
            });
            let line = u64::from(sys.tdo_timebase().line());
            let field = sys.next_tdo_field_cut().edge;
            let mut stops = stops_inside_lines(line);
            stops.extend([field, field + 30 * line + 1000]);
            let mut output = Output::default();
            let states: Vec<_> = stops
                .into_iter()
                .map(|stop| {
                    output.run(&mut sys, stop);
                    digest(&sys)
                })
                .collect();
            CEL_STEPS_ONE_BY_ONE.set(false);
            (states, output, CEL_STEPS.take())
        };
        let (states, alone, steps) = run(false);
        let (single_states, single, single_steps) = run(true);
        assert!(steps.len() > 1000, "{} pixel steps", steps.len());
        assert_eq!(states, single_states);
        assert!(steps.iter().eq(&single_steps));
        assert!(alone.dots.0.iter().eq(&single.dots.0));
    }
}

#[test]
fn profiling_keeps_cel_batches_and_counts_the_same_beats_as_single_steps() {
    use top_core::{
        ProfiledPlay,
        profile::{Hooks, Stage},
    };

    #[derive(Clone, Copy)]
    struct Counts<'a>(&'a Cell<u64>, &'a Cell<u64>, &'a Cell<u64>);

    impl Hooks for Counts<'_> {
        type Guard = ();
        fn scope(self, stage: Stage) {
            match stage {
                Stage::TdoCel => self.0.set(self.0.get() + 1),
                Stage::Video => self.1.set(self.1.get() + 1),
                _ => {}
            }
        }
        fn work(self, stage: Stage, count: u64) {
            if stage == Stage::TdoCel {
                self.2.set(self.2.get() + count);
            }
        }
    }

    let make = || boot(false, TdoExecutionProfile::Play);
    let mut plain = make();
    let target = plain.next_tdo_field_cut();
    let mut expected = Output::default();
    expected.run(&mut plain, target.edge);
    let measure = |single| {
        let mut sys = make();
        let mut slot = sys.slot();
        let mut output = Output::default();
        let (visits, scanout, beats) = (Cell::new(0), Cell::new(0), Cell::new(0));
        CEL_STEPS_ONE_BY_ONE.set(single);
        let outcome = sys.run_tdo_until_av(
            &mut ProfiledPlay(Counts(&visits, &scanout, &beats)),
            target,
            &mut slot,
            &mut output.dots,
            &mut output.pcm,
        );
        CEL_STEPS_ONE_BY_ONE.set(false);
        assert_eq!(outcome, RunOutcome::Reached(target));
        assert!(
            output.dots.0.iter().eq(&expected.dots.0),
            "scanout differs with single steps set to {single}"
        );
        assert_eq!(output.pcm.frames, expected.pcm.frames);
        assert_eq!(digest(&sys), digest(&plain));
        assert!(scanout.get() > 0);
        (visits.get(), beats.get())
    };
    let (batches, beats) = measure(false);
    let (steps, reference) = measure(true);
    assert!(beats > 0 && batches > 0 && batches < steps);
    assert_eq!(beats, reference);
}

#[test]
fn a_cut_does_not_show_how_long_dots_waited() {
    for move_raster in [false, true] {
        let run = |flush| {
            EVERY_ACCESS_FLUSHES.set(flush);
            WAITED_ACCESSES.set(0);
            let mut sys = boot(move_raster, TdoExecutionProfile::Play);
            let line = u64::from(sys.tdo_timebase().line());
            let field = sys.next_tdo_field_cut().edge;
            let mut stops = stops_inside_lines(line);
            // The picture of the second field reads what the first one drew.
            stops.extend([field, field + 30 * line + 1000, 2 * field + 1000]);
            let mut output = Output::default();
            let states: Vec<_> = stops
                .into_iter()
                .map(|stop| {
                    output.run(&mut sys, stop);
                    digest(&sys)
                })
                .collect();
            EVERY_ACCESS_FLUSHES.set(false);
            (states, output, WAITED_ACCESSES.get())
        };
        let (states, lazy, waited) = run(false);
        let (flushed_states, flushed, _) = run(true);
        assert!(waited > 1000, "{waited} accesses left the dots waiting");
        assert_eq!(states, flushed_states, "moved: {move_raster}");
        // Without `assert_eq!`, which would print every dot of two fields.
        assert!(lazy.dots.0.iter().eq(&flushed.dots.0));
        assert!(lazy.pcm.frames.iter().eq(&flushed.pcm.frames));
    }
}

#[test]
fn a_state_with_dots_waiting_goes_on_the_same_way() {
    for move_raster in [false, true] {
        let make = || boot(move_raster, TdoExecutionProfile::Play);
        let line = u64::from(make().tdo_timebase().line());
        let field = make().next_tdo_field_cut().edge;
        let mut waited = 0;
        for stop in stops_inside_lines(line).into_iter().step_by(9) {
            // Saves at `stop`, loads into a new machine and goes on.
            let run = |waiting| {
                let mut sys = make();
                let mut output = Output::default();
                DOTS_WAIT_AT_CUTS.set(waiting);
                output.run(&mut sys, stop);
                DOTS_WAIT_AT_CUTS.set(false);
                let saved = file_bytes(&sys);
                let mut next = make();
                let mut tools = next.tdo_file_tools().unwrap();
                next.tdo_load_file(&saved, &mut tools).unwrap();
                output.run(&mut next, field);
                (saved, digest(&next), output)
            };
            let (old, old_end, old_output) = run(true);
            let (new, new_end, new_output) = run(false);
            waited += u32::from(old != new);
            assert_eq!(old_end, new_end, "stop {stop}, moved: {move_raster}");
            assert!(old_output.dots.0.iter().eq(&new_output.dots.0));
            assert!(old_output.pcm.frames.iter().eq(&new_output.pcm.frames));
        }
        assert!(waited > 2, "{waited} states had dots waiting");
    }
}

#[test]
fn a_cut_leaves_the_beam_for_a_gun_that_is_not_armed_yet() {
    // CLIO line 20, dot 390, as in the PBUS tests.
    const BEAM: u64 = 15_990 * 21_560;
    let gun = Some(TdoController::LightGun {
        buttons: 1,
        aim: Some([160, 10]),
    });
    let make = || {
        let mut sys = boot(false, TdoExecutionProfile::Play);
        assert!(sys.tdo_set_controller(0, gun));
        let tb = sys.tdo_timebase();
        let clock = u64::from(tb.dspp());
        let load = BEAM - 3 * u64::from(tb.dot());
        let start = load - top_tdo::pbus_chain::LOAD_CLOCKS * clock;
        run_to(&mut sys, start);
        tamper(&mut sys, |m| {
            m.bus.pbus.exchange_word(start, clock, 0, true);
        });
        (sys, load, u64::from(tb.dot()), u64::from(tb.line()))
    };
    let (mut straight, load, dot, line) = make();
    let end = load + 2 * line + 1000;
    run_to(&mut straight, end);
    assert!(straight.tdo_pbus().latched[0].gun.hit.is_some());
    for step in 0..60 {
        let mut split = make().0;
        run_to(&mut split, load + step * dot);
        run_to(&mut split, end);
        assert_eq!(digest(&straight), digest(&split), "{step} dots after it");
    }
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
    assert_eq!(play.tdo_state_identity().1, 1002);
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

/// A DSPP that never sleeps and is somewhere else in its program on every
/// tick, and the tick `ticks` after the next one it runs. A Play turn is
/// served at its end, so there the DSPP stands behind the cut.
fn busy_dspp(execution: TdoExecutionProfile, ticks: u64) -> (System<Tdo>, u64) {
    let mut sys = boot(false, execution);
    // i[0] += 1, forty times, and again from the start.
    let mut program = [0x4620, 0x8900, 0xC001].repeat(40);
    program.push(0x8400);
    load_dspp_program(&mut sys, &program);
    tamper(&mut sys, |m| {
        let _ = m.bus.clio.write_word(0x0024, 0xC005_0F0F);
        m.bus.dspp.set_running(true);
        m.bus.sync_dspp_to_clio();
    });
    let tick = u64::from(sys.tdo_timebase().dspp());
    run_to(&mut sys, 40 * play::TURN_TICKS * tick + 3 * tick + 1);
    let next = sys.machine().bus.audio.dspp_next_tick;
    (sys, next + ticks * tick)
}

/// Runs over `edge` in one go, and with a listener, whose run always keeps the
/// DSPP tick at a deadline apart. In Exact a cut at `edge` does so too.
fn same_as_apart(prepare: impl Fn(&mut TdoMachine, u64)) {
    for execution in [TdoExecutionProfile::Exact, TdoExecutionProfile::Play] {
        for ticks in [9, 10, 11, 12] {
            let prepared = || {
                let (mut sys, edge) = busy_dspp(execution, ticks);
                tamper(&mut sys, |m| prepare(m, edge));
                // Over the end of the turn, which serves the edge in Play.
                let turn = play::TURN_TICKS * u64::from(sys.tdo_timebase().dspp());
                (sys, edge, edge + 2 * turn)
            };
            let (mut straight, edge, end) = prepared();
            run_to(&mut straight, end);
            assert!(straight.machine().bus.audio.dspp_next_tick > edge);
            let straight = digest(&straight);

            let (mut apart, _, _) = prepared();
            run_faults_to(&mut apart, end, &mut TdoFaultProbe::default());
            assert_eq!(
                straight,
                digest(&apart),
                "{execution:?}, {ticks} ticks ahead"
            );

            if execution == TdoExecutionProfile::Exact {
                let (mut cut, _, _) = prepared();
                run_to(&mut cut, edge);
                assert_eq!(cut.machine().bus.audio.dspp_next_tick, edge);
                run_to(&mut cut, end);
                assert_eq!(straight, digest(&cut), "cut, {ticks} ticks ahead");
            }
        }
    }
}

#[test]
fn the_dspp_tick_of_an_audio_frame_edge_follows_the_edge() {
    same_as_apart(|m, edge| {
        // The edge restarts the program, before the tick.
        m.bus.dspp.set_audlock(true);
        m.bus.audio.next_dac_tick = edge;
    });
}

#[test]
fn the_dspp_tick_of_a_reset_follows_the_reset() {
    same_as_apart(|m, edge| {
        m.bus.board.pending_soft_reset = true;
        m.bus.board.soft_reset_at = edge;
    });
}

#[test]
fn the_dspp_tick_of_a_watchdog_reset_follows_the_reset() {
    same_as_apart(|m, edge| {
        // Three dots before the end of the field, which is at `edge`.
        let clio = &mut m.bus.clio;
        let _ = clio.write_word(0x002C, 0x0B);
        let _ = clio.write_word(0x0084, 0x88);
        clio.set_vcnt(clio.field_lines() - 1);
        clio.set_hcnt(clio.line_dots() - 3);
        clio.discard_current_dot();
        m.bus.board.dot_epoch = edge - 3 * m.bus.dot_period;
    });
}

#[test]
fn the_dspp_tick_at_the_end_of_a_run_belongs_to_the_next_run() {
    for execution in [TdoExecutionProfile::Exact, TdoExecutionProfile::Play] {
        let (mut sys, first) = busy_dspp(execution, 0);
        let tick = u64::from(sys.tdo_timebase().dspp());
        // Over two ends of a turn. In Play only those are served.
        for edge in (1..=2 * play::TURN_TICKS).map(|n| first + n * tick) {
            let turn_end = edge % (play::TURN_TICKS * tick) == 0;
            if execution == TdoExecutionProfile::Exact || turn_end {
                run_to(&mut sys, edge);
                assert_eq!(sys.machine().bus.audio.dspp_next_tick, edge);
            }
        }
        // In Play the end of a turn is such an end too.
        let machine = sys.machine();
        let end = machine.bus.audio.dspp_next_tick;
        assert_eq!(machine.dspp_window_end::<Play, ()>(end, end), end);
    }
}

#[test]
fn only_a_run_without_a_listener_takes_the_dspp_tick_of_a_deadline() {
    struct Tapped;
    impl DsppObserver for Tapped {}
    impl Tap for Tapped {}

    let (sys, end) = busy_dspp(TdoExecutionProfile::Play, 9);
    let machine = sys.machine();
    assert_ne!(machine.bus.audio.next_dac_tick, end);
    let limit = end + 1;
    assert_eq!(machine.dspp_window_end::<Play, ()>(end, limit), end + 1);
    assert_eq!(machine.dspp_window_end::<Play, Tapped>(end, limit), end);
    assert_eq!(
        machine.dspp_window_end::<Inspect<AudioDmaTrace>, ()>(end, limit),
        end
    );
}

#[test]
fn the_host_sees_every_fifo_change_of_the_dspp() {
    // Pop EI 0 empty, push EO 0, flush it, and count for a while.
    let mut program = vec![0x9900, 0x80F0, 0x9BF0, 0xC123, 0x9BFD, 0xC001];
    program.extend([0x4620, 0x8900, 0xC001].repeat(20));
    program.push(0x8400);
    for execution in [TdoExecutionProfile::Exact, TdoExecutionProfile::Play] {
        let (mut sys, _) = busy_dspp(execution, 0);
        load_dspp_program(&mut sys, &program);
        let tick = u64::from(sys.tdo_timebase().dspp());
        let mut seen = Vec::new();
        let mut at = sys.cut().edge;
        let mut loaded = boot(false, execution);
        let mut tools = loaded.tdo_file_tools().unwrap();
        let shown = |sys: &System<Tdo>| {
            let (input, output) = sys.tdo_dspp().host_fifo_status();
            for (address, status) in (0x0340_0380..)
                .step_by(4)
                .zip(input)
                .chain((0x0340_03C0..).step_by(4).zip(output))
            {
                assert_eq!(
                    sys.tdo_peek_word(address),
                    u32::from(status),
                    "{execution:?}"
                );
            }
            (input, output)
        };
        for step in (1..=9).cycle().take(200) {
            at += step * tick;
            run_to(&mut sys, at);
            let (input, output) = shown(&sys);
            if step == 9 {
                // The same 17 registers after a save and a load.
                loaded.tdo_load_file(&file_bytes(&sys), &mut tools).unwrap();
                assert_eq!(shown(&loaded), (input, output), "{execution:?}");
            }
            if seen.last() != Some(&(input[0], output[0])) {
                seen.push((input[0], output[0]));
            }
        }
        // EI 0 underflowed and the queue of EO 0 filled up, then overflowed.
        assert!(seen.len() > 2, "{execution:?}: {seen:?}");
        let &(input, output) = seen.last().unwrap();
        assert!(input & output & 0x10 != 0, "{execution:?}: {seen:?}");
    }
}
