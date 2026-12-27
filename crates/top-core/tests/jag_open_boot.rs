// SPDX-License-Identifier: MPL-2.0
//! Host tests for the TopEmu open Jaguar boot ROM (`firmware/jag-open`) and
//! the project-authored J2 test cartridges (`testroms/jag`, #791).
//!
//! Build the cartridges with `testroms/jag/build.sh OUT` and run with
//! `TOP_JAG_FIXTURE_DIR=OUT cargo test -p top-core --test jag_open_boot -- --ignored`.

use std::{
    env, fs,
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use top_bus::av::{AudioSink, FrameSink, PcmBatch, PixelCode, Span, jag::JagSample};
use top_core::{
    Play, RunOutcome, System,
    jag::{Cartridge, CartridgeFormat, ExecutionProfile, Firmware, Jag, JagOptions, JagStandard},
};
use top_time::Time;

const RESULT_BASE: usize = 0x10_0000;
const HANDOFF_LEN: usize = 0x64;
const RESULT_LEN: usize = 0x68;
const JTOK: [u8; 4] = 0x4A54_4F4B_u32.to_be_bytes();
const RASTER_WHITE: u16 = 0x88FF;
const QUARTER_CLOCKS: u64 = (26_590_906 / 4) & !63;
const FIELD_CLOCKS: u64 = (26_590_906 / 50) & !63;

fn fixture_dir() -> PathBuf {
    PathBuf::from(
        env::var_os("TOP_JAG_FIXTURE_DIR")
            .expect("build testroms/jag first and set TOP_JAG_FIXTURE_DIR"),
    )
}

fn load_cartridge(dir: &Path, name: &str) -> Cartridge {
    let path = dir.join(format!("{name}.j64"));
    let bytes =
        fs::read(&path).unwrap_or_else(|err| panic!("failed to read {}: {err}", path.display()));
    Cartridge::parse(&bytes, CartridgeFormat::J64)
        .unwrap_or_else(|err| panic!("failed to parse {}: {err}", path.display()))
}

fn next_instance() -> NonZeroU64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NonZeroU64::new(NEXT.fetch_add(1, Ordering::Relaxed)).expect("instance counter wrapped")
}

fn power_on(
    cartridge: Cartridge,
    standard: JagStandard,
    execution: ExecutionProfile,
) -> System<Jag> {
    let firmware = Firmware::synthetic_topemu(standard);
    System::jag_power_on_with_options(
        firmware,
        Some(cartridge),
        Arc::from([]),
        0,
        next_instance(),
        JagOptions {
            execution,
            ..Default::default()
        },
    )
    .expect("TopEmu open boot ROM power-on should succeed")
}

fn run_to(system: &mut System<Jag>, edge: u64) -> u64 {
    let mut recovery = system.slot();
    let cut = Time::jag(edge);
    match system.run_until(&mut Play, cut, &mut recovery) {
        RunOutcome::Reached(reached) if reached.edge >= cut.edge => reached.edge,
        other => panic!("unexpected run outcome for {cut:?}: {other:?}"),
    }
}

fn run_until_jtok(system: &mut System<Jag>, start_edge: u64, max_quarters: u64) -> Option<u64> {
    let quarter = QUARTER_CLOCKS * system.jag_timebase().system_period().get();
    for n in 1..=max_quarters {
        let reached = run_to(system, start_edge + n * quarter);
        if system.jag_dram()[RESULT_BASE..RESULT_BASE + 4] == JTOK {
            return Some(reached);
        }
    }
    None
}

fn result_block(system: &System<Jag>) -> Vec<u8> {
    system.jag_dram()[RESULT_BASE..RESULT_BASE + RESULT_LEN].to_vec()
}

fn failures(block: &[u8]) -> u32 {
    u32::from_be_bytes([block[4], block[5], block[6], block[7]])
}

#[derive(Default)]
struct CryCount {
    white: usize,
}

impl FrameSink for CryCount {
    fn wants_pixels(&self) -> bool {
        true
    }

    fn span(&mut self, _span: Span, codes: &[PixelCode]) {
        for &code in codes {
            if JagSample::decode(code) == Some(JagSample::Cry16(RASTER_WHITE)) {
                self.white += 1;
            }
        }
    }
}

#[derive(Default)]
struct StereoBounds {
    min: [i16; 2],
    max: [i16; 2],
    frames: usize,
}

impl AudioSink for StereoBounds {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.frames += batch.frames.len();
        for &[left, right] in batch.frames {
            self.min[0] = self.min[0].min(left);
            self.max[0] = self.max[0].max(left);
            self.min[1] = self.min[1].min(right);
            self.max[1] = self.max[1].max(right);
        }
    }
}

#[test]
#[ignore = "needs TOP_JAG_FIXTURE_DIR from testroms/jag/build.sh"]
fn open_boot_j2_handoff_and_widths_match_in_exact_and_play() {
    let dir = fixture_dir();
    let cases = [
        ("handoff", 16),
        ("flag", 8),
        ("entry", 16),
        ("width8", 16),
        ("width16", 16),
        ("irq", 24),
        ("irq-default", 24),
    ];

    for standard in [JagStandard::Ntsc, JagStandard::Pal] {
        for (name, max_quarters) in cases {
            let cart = load_cartridge(&dir, name);
            let mut exact = power_on(cart.clone(), standard, ExecutionProfile::Exact);
            let mut play = power_on(cart, standard, ExecutionProfile::Play);

            assert!(
                run_until_jtok(&mut exact, 0, max_quarters).is_some(),
                "{name} ({standard:?}, Exact) did not reach JTOK"
            );
            assert!(
                run_until_jtok(&mut play, 0, max_quarters).is_some(),
                "{name} ({standard:?}, Play) did not reach JTOK"
            );

            let exact_block = result_block(&exact);
            let play_block = result_block(&play);
            assert_eq!(
                failures(&exact_block),
                0,
                "{name} ({standard:?}, Exact) reported failures"
            );
            assert_eq!(
                failures(&play_block),
                0,
                "{name} ({standard:?}, Play) reported failures"
            );
            assert_eq!(
                play_block[..HANDOFF_LEN],
                exact_block[..HANDOFF_LEN],
                "{name} ({standard:?}) hand-over state diverged between Exact and Play"
            );
        }
    }
}

#[test]
#[ignore = "needs TOP_JAG_FIXTURE_DIR from testroms/jag/build.sh"]
fn open_boot_j2_raster_and_tone_output_in_ntsc_and_pal() {
    let dir = fixture_dir();
    let raster_cart = load_cartridge(&dir, "raster");
    let tone_cart = load_cartridge(&dir, "tone");

    for standard in [JagStandard::Ntsc, JagStandard::Pal] {
        for execution in [ExecutionProfile::Exact, ExecutionProfile::Play] {
            let mut sys = power_on(raster_cart.clone(), standard, execution);
            let start = run_until_jtok(&mut sys, 0, 8).unwrap_or_else(|| {
                panic!("raster ({standard:?}, {execution:?}) did not reach JTOK")
            });
            assert_eq!(failures(&result_block(&sys)), 0);

            let field = FIELD_CLOCKS * sys.jag_timebase().system_period().get();
            let mut video = CryCount::default();
            let mut audio = StereoBounds::default();
            let mut recovery = sys.slot();
            let cut = Time::jag(start + 2 * field);
            assert!(matches!(
                sys.jag_run_until_av(&mut Play, cut, &mut recovery, &mut video, &mut audio),
                RunOutcome::Reached(reached) if reached.edge >= cut.edge
            ));
            assert!(
                video.white >= 32 * 16,
                "raster ({standard:?}, {execution:?}) drew only {} white CRY pixels",
                video.white
            );

            let mut sys = power_on(tone_cart.clone(), standard, execution);
            let start = run_until_jtok(&mut sys, 0, 8)
                .unwrap_or_else(|| panic!("tone ({standard:?}, {execution:?}) did not reach JTOK"));
            assert_eq!(failures(&result_block(&sys)), 0);

            let mut video = CryCount::default();
            let mut audio = StereoBounds::default();
            let mut recovery = sys.slot();
            let cut = Time::jag(start + field);
            assert!(matches!(
                sys.jag_run_until_av(&mut Play, cut, &mut recovery, &mut video, &mut audio),
                RunOutcome::Reached(reached) if reached.edge >= cut.edge
            ));
            assert!(
                audio.frames > 0
                    && audio.min[0] < 0
                    && audio.max[0] > 0
                    && audio.min[1] < 0
                    && audio.max[1] > 0,
                "tone ({standard:?}, {execution:?}) was silent: frames={} min={:?} max={:?}",
                audio.frames,
                audio.min,
                audio.max
            );
        }
    }
}

#[test]
#[ignore = "needs TOP_JAG_FIXTURE_DIR from testroms/jag/build.sh"]
fn open_boot_j2_refusals_never_start_the_cartridge() {
    let dir = fixture_dir();
    for standard in [JagStandard::Ntsc, JagStandard::Pal] {
        for name in [
            "refuse-odd",
            "refuse-below",
            "refuse-above",
            "refuse-empty",
            "refuse-blank",
        ] {
            let cart = load_cartridge(&dir, name);
            for execution in [ExecutionProfile::Exact, ExecutionProfile::Play] {
                let mut sys = power_on(cart.clone(), standard, execution);
                assert!(
                    run_until_jtok(&mut sys, 0, 8).is_none(),
                    "{name} ({standard:?}, {execution:?}) unexpectedly reached JTOK"
                );
                assert_eq!(
                    result_block(&sys),
                    vec![0; RESULT_LEN],
                    "{name} ({standard:?}, {execution:?}) modified the result block"
                );
            }
        }
    }
}

#[test]
#[ignore = "needs TOP_JAG_FIXTURE_DIR from testroms/jag/build.sh"]
fn open_boot_start_screen_savestate_restores_and_reaches_cartridge() {
    let dir = fixture_dir();
    let cart = load_cartridge(&dir, "handoff");

    for execution in [ExecutionProfile::Exact, ExecutionProfile::Play] {
        let mut reference = power_on(cart.clone(), JagStandard::Ntsc, execution);
        assert!(run_until_jtok(&mut reference, 0, 16).is_some());
        let expected = result_block(&reference);
        assert_eq!(failures(&expected), 0);

        let mut saving = power_on(cart.clone(), JagStandard::Ntsc, execution);
        let period = saving.jag_timebase().system_period().get();
        // About 0.75s into boot: past blitter DRAM clear, squarely inside the 1.5s tower screen.
        let mid = run_to(&mut saving, (3 * QUARTER_CLOCKS) * period);
        assert_eq!(
            &saving.jag_dram()[RESULT_BASE..RESULT_BASE + 4],
            &[0; 4],
            "handoff should still be on the start screen at 0.75s ({execution:?})"
        );

        let mut slot = saving.slot();
        saving.save(&mut slot).unwrap();
        let mut tools = saving.jag_file_tools().unwrap();
        let mut file = vec![0; tools.bound];
        let len = saving.jag_save_file(&mut file, &mut tools).unwrap();

        // Slot restore into a fresh machine reaches the same hand-over state.
        let mut from_slot = power_on(cart.clone(), JagStandard::Ntsc, execution);
        from_slot.load(&mut slot).unwrap();
        assert!(run_until_jtok(&mut from_slot, mid, 12).is_some());
        assert_eq!(result_block(&from_slot), expected);

        // File restore into a fresh machine reaches the same hand-over state.
        let mut from_file = power_on(cart.clone(), JagStandard::Ntsc, execution);
        let mut load_tools = from_file.jag_file_tools().unwrap();
        from_file
            .jag_load_file(&file[..len], &mut load_tools)
            .unwrap();
        assert!(run_until_jtok(&mut from_file, mid, 12).is_some());
        assert_eq!(result_block(&from_file), expected);
    }
}
