// SPDX-License-Identifier: MPL-2.0
//! Stock FZ-1 USA Road Rash (USA) Milestone D gate (ADR-0026).

extern crate std;

use alloc::boxed::Box;
use core::num::NonZeroU64;

use sha1::{Digest as _, Sha1};
use sha2::Sha256;
use top_state::{Xxh64, xxh64};
use top_time::Time;

use super::{
    Tdo, TdoConfig, TdoFirmware, TdoFrameDisposition, TdoNvramProfiles, TdoProfile, TdoVideoArena,
    audio_tests::PcmCollector, drive_tests::load_cd2_data_disc_from_path, tests::file_bytes,
};
use crate::{RunOutcome, System};

const PROFILE: TdoProfile = TdoProfile::Fz1Usa;
const RACE_CHECKPOINT: u32 = 2880;
const RACE_VID2: u64 = 0x43cd_4c70_e4fd_bd6d;
const RACE_FIELDS: u32 = 90;

// Host RetroPad bits, mapped onto the retail 3DO pad.
const A: u16 = 1 << 1;
const B: u16 = 1 << 0;
const C: u16 = 1 << 8;
const PLAY: u16 = 1 << 3;
const LEFT: u16 = 1 << 6;
const RIGHT: u16 = 1 << 7;

// First field of each press. Release after 20 fields to let the guest
// register another press. The script skips the intro and selects Thrash
// Mode and The City, the defaults on the two menus.
const BOOT_PRESSES: &[(u32, u16)] = &[
    (1080, A),
    (1200, PLAY),
    (1320, A),
    (1440, PLAY),
    (1560, A),
    (1680, PLAY),
    (1800, A),
    (1920, PLAY),
    (2040, A),
    (2160, PLAY),
    (2280, A),
];

#[derive(Clone, Copy)]
enum FieldRun {
    Uninterrupted,
    Split,
    Restored,
}

#[derive(Debug, PartialEq, Eq)]
struct FieldEvidence {
    vid2: u64,
    visible_dots: usize,
    aud1: u64,
    first_sample: Option<u64>,
    samples: usize,
    active_samples: usize,
    file: u64,
}

#[test]
#[ignore = "needs hash-pinned BIOS and disc via TOP_3DO_FZ1_BIOS and TOP_3DO_ROADRASH_DISC"]
fn fz1_usa_stock_bios_roadrash_milestone_d() {
    let bios = stock_bios();
    let disc_path = std::env::var("TOP_3DO_ROADRASH_DISC").expect("set TOP_3DO_ROADRASH_DISC");
    let (disc, sha256) = load_cd2_data_disc_from_path(&disc_path);
    assert_eq!(
        sha256,
        "17dc1b9e05d6fc454b5581c318901a1b7f0ce898b680d59f5c782f9645468df7"
    );
    let mut system = System::<Tdo>::tdo_power_on_with_disc(
        TdoConfig::stock(PROFILE),
        firmware(bios.clone()),
        disc,
        NonZeroU64::MIN,
    )
    .unwrap();
    let initial_nvram = Box::<[u8]>::from(system.tdo_nvram());
    let mut profiles = TdoNvramProfiles::default();
    profiles.finish_frame(&system, TdoFrameDisposition::Confirmed);
    let mut arena = TdoVideoArena::new();
    run_to_race(&mut system, &mut arena, &mut profiles);

    let checkpoint = file_bytes(&system);
    let mut tools = system.tdo_file_tools().unwrap();
    let race = capture_field(&mut system, &mut arena, FieldRun::Uninterrupted);
    assert_eq!(race.vid2, RACE_VID2, "expected the starting race scene");

    let mut run = |held| {
        system.tdo_load_file(&checkpoint, &mut tools).unwrap();
        assert!(profiles.import(PROFILE, system.tdo_nvram()));
        let evidence = race_branch(&mut system, &mut arena, &mut profiles, held);
        let raw = profiles.image(PROFILE).unwrap();
        assert_eq!(raw, system.tdo_nvram());
        let nvram = xxh64(0, raw);
        assert_eq!(nvram, 0xf997_4309_7774_fc4d, "epoch 15 NVRAM, held={held}");
        let restored = profiles
            .power_on(
                TdoConfig::stock(PROFILE),
                firmware(bios.clone()),
                NonZeroU64::MIN.saturating_add(1),
            )
            .unwrap();
        assert_eq!(restored.tdo_nvram(), raw);
        std::eprintln!(
            "Road Rash NVRAM held={held} cold reload matched ({:016x} -> {nvram:016x})",
            xxh64(0, &initial_nvram),
        );
        evidence
    };
    let neutral = run(false);
    let controlled = run(true);
    // ADR-0026 GAME1 fixed points at field 2970, measured in epoch 15.
    assert_eq!(
        (neutral.vid2, neutral.aud1, neutral.file),
        (
            0x4625_df11_0d77_de2b,
            0xe35a_dec7_67d9_b976,
            0xa6f7_8fbf_6ab0_f01a
        ),
        "epoch 15 neutral race"
    );
    assert_eq!(
        (controlled.vid2, controlled.aud1, controlled.file),
        (
            0x16c4_a090_0864_de83,
            0xf75c_58d2_7c1a_619c,
            0xdd4c_f206_6cb2_943b
        ),
        "epoch 15 controlled race"
    );
    assert_ne!(controlled.vid2, neutral.vid2);
    assert_ne!(controlled.aud1, neutral.aud1);
    assert_ne!(controlled.file, neutral.file);
}

fn stock_bios() -> Box<[u8]> {
    let path = std::env::var_os("TOP_3DO_FZ1_BIOS").expect("set TOP_3DO_FZ1_BIOS");
    let bios = std::fs::read(path).expect("read FZ-1 USA BIOS");
    assert_eq!(
        alloc::format!("{:x}", Sha1::digest(&bios)),
        "34bf189111295f74d7b7dfc1f304d98b8d36325a"
    );
    assert_eq!(
        alloc::format!("{:x}", Sha256::digest(&bios)),
        "41b5b8e7c44e55eaf5cfd4f2a58df42f4a1bbc776723368fb25bf118dd631b1b"
    );
    bios.into_boxed_slice()
}

fn firmware(bios: Box<[u8]>) -> TdoFirmware {
    TdoFirmware::from_stock_bytes(PROFILE, bios, None).unwrap()
}

fn run_to_race(
    system: &mut System<Tdo>,
    arena: &mut TdoVideoArena,
    profiles: &mut TdoNvramProfiles,
) {
    let mut recovery = system.slot();
    for field in 0..RACE_CHECKPOINT {
        let buttons = BOOT_PRESSES
            .iter()
            .find_map(|&(on, pad)| (on..on + 20).contains(&field).then_some(pad))
            .unwrap_or(0);
        assert!(system.tdo_set_pad(0, Some(buttons)));
        let completed = field + 1;
        if matches!(completed, 840 | 1320 | 1680 | 1920) {
            let frame = capture_field(system, arena, FieldRun::Uninterrupted);
            assert!(
                frame.visible_dots > 0,
                "blank boot scene after {completed} fields"
            );
            std::eprintln!("Road Rash boot field {completed}: VID2={:016x}", frame.vid2);
        } else {
            let target = system.next_tdo_field_cut();
            assert_eq!(
                system.run_tdo_until_video(target, &mut recovery, &mut ()),
                RunOutcome::Reached(target)
            );
        }
        if profiles.finish_frame(system, TdoFrameDisposition::Confirmed) {
            std::eprintln!("Road Rash boot NVRAM changed at field {completed}");
        }
    }
    let cut = system.cut().edge;
    let ticks_per_sec = system.tdo_timebase().ticks_per_second();
    let millis = cut / (ticks_per_sec / 1000);
    std::eprintln!(
        "Road Rash race checkpoint after {RACE_CHECKPOINT} fields at {cut} ticks ({millis} ms)"
    );
}

fn race_branch(
    system: &mut System<Tdo>,
    arena: &mut TdoVideoArena,
    profiles: &mut TdoNvramProfiles,
    held: bool,
) -> FieldEvidence {
    let mut recovery = system.slot();
    for field in 0..RACE_FIELDS - 1 {
        assert!(system.tdo_set_pad(0, Some(race_buttons(field, held))));
        let target = system.next_tdo_field_cut();
        assert_eq!(
            system.run_tdo_until_video(target, &mut recovery, &mut ()),
            RunOutcome::Reached(target)
        );
        if profiles.finish_frame(system, TdoFrameDisposition::Confirmed) {
            let completed = RACE_CHECKPOINT + field + 1;
            std::eprintln!("Road Rash held={held} NVRAM changed at field {completed}");
        }
    }
    assert!(system.tdo_set_pad(0, Some(race_buttons(RACE_FIELDS - 1, held))));
    let field_start = file_bytes(system);
    let mut tools = system.tdo_file_tools().unwrap();
    let uninterrupted = capture_field(system, arena, FieldRun::Uninterrupted);
    assert!(uninterrupted.visible_dots > 0);
    assert!(uninterrupted.active_samples > 0);
    for mode in [FieldRun::Split, FieldRun::Restored] {
        system.tdo_load_file(&field_start, &mut tools).unwrap();
        assert_eq!(capture_field(system, arena, mode), uninterrupted);
    }
    profiles.finish_frame(system, TdoFrameDisposition::Confirmed);
    std::eprintln!(
        "Road Rash race field {} held={held}: VID2={:016x} ({} visible dots), AUD1={:016x} \
         ({} active of {} samples), File={:016x}, NVRAM={:016x}; uninterrupted, split and restored agree",
        RACE_CHECKPOINT + RACE_FIELDS,
        uninterrupted.vid2,
        uninterrupted.visible_dots,
        uninterrupted.aud1,
        uninterrupted.active_samples,
        uninterrupted.samples,
        uninterrupted.file,
        xxh64(0, system.tdo_nvram())
    );
    uninterrupted
}

fn race_buttons(field: u32, held: bool) -> u16 {
    if !held {
        return 0;
    }
    let steer = if field < 30 { LEFT } else { RIGHT };
    let attack = if field % 15 < 5 { C } else { 0 };
    B | steer | attack
}

fn capture_field(
    system: &mut System<Tdo>,
    arena: &mut TdoVideoArena,
    replay: FieldRun,
) -> FieldEvidence {
    let spec = system.tdo_field();
    let mut recovery = system.slot();
    let mut writer = arena.writer();
    let mut audio = PcmCollector::default();
    if matches!(replay, FieldRun::Split | FieldRun::Restored) {
        let middle = Time::tdo(spec.start.edge.midpoint(spec.target.edge));
        assert_eq!(
            system.run_tdo_until_av(middle, &mut recovery, &mut writer, &mut audio),
            RunOutcome::Reached(middle)
        );
        if matches!(replay, FieldRun::Restored) {
            let saved = file_bytes(system);
            let mut tools = system.tdo_file_tools().unwrap();
            // Advance the live machine, then restore while retaining the
            // already emitted field and PCM prefix in the host writers.
            assert_eq!(
                system.run_tdo_until_video(spec.target, &mut recovery, &mut ()),
                RunOutcome::Reached(spec.target)
            );
            system.tdo_load_file(&saved, &mut tools).unwrap();
        }
    }
    assert_eq!(
        system.run_tdo_until_av(spec.target, &mut recovery, &mut writer, &mut audio),
        RunOutcome::Reached(spec.target)
    );
    let field = system.finish_tdo_field(spec, writer).unwrap();
    let mut video = Xxh64::new(0);
    field.write_vid2(&mut video).expect("complete VID2 field");
    FieldEvidence {
        vid2: video.finish(),
        visible_dots: field
            .codes
            .iter()
            .filter(|&&code| {
                code.rgb_components(field.source)
                    .is_some_and(|rgb| rgb != [0, 0, 0])
            })
            .count(),
        aud1: audio.aud1(),
        first_sample: audio.first,
        samples: audio.frames.len(),
        active_samples: audio.frames.iter().filter(|&&pcm| pcm != [0, 0]).count(),
        file: xxh64(0, &file_bytes(system)),
    }
}
