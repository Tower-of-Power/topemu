// SPDX-License-Identifier: MPL-2.0
//! Stock FZ-1 USA real-media gameplay gates (ADR-0026).

extern crate std;

use alloc::boxed::Box;
use core::num::NonZeroU64;

use sha1::{Digest as _, Sha1};
use sha2::Sha256;
use top_state::{Xxh64, xxh64};
use top_time::Time;

use super::{
    Tdo, TdoConfig, TdoController, TdoFirmware, TdoFrameDisposition, TdoNvramProfiles, TdoProfile,
    TdoVideoArena, audio_tests::PcmCollector, drive_tests::load_cd2_data_disc_from_path,
    prelude::*, tests::file_bytes,
};
use top_core::{Play, RunOutcome, System};

const PROFILE: TdoProfile = TdoProfile::Fz1Usa;
const RACE_CHECKPOINT: u32 = 2880;
const RACE_VID2: u64 = 0x1109_0854_6fff_1966;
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
        assert_eq!(nvram, 0xf997_4309_7774_fc4d, "epoch 17 NVRAM, held={held}");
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
    // ADR-0026 GAME1 fixed points at field 2970, measured in epoch 17.
    assert_eq!(
        (neutral.vid2, neutral.aud1, neutral.file),
        (
            0x663c_5896_e5f4_403e,
            0xfda3_d8ea_23ef_f1e7,
            0x31e2_02fd_3920_af25
        ),
        "epoch 17 neutral race"
    );
    assert_eq!(
        (controlled.vid2, controlled.aud1, controlled.file),
        (
            0x562f_2399_0be8_2d91,
            0x2a06_5b69_ea9f_1c3f,
            0xb65b_1aec_8be8_3059
        ),
        "epoch 17 controlled race"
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

struct GameplayGate {
    disc_env: &'static str,
    disc_sha256: &'static str,
    checkpoint: u32,
    checkpoint_vid2: u64,
    branch_fields: u32,
    expected: [FieldEvidence; 2],
    pbus: [&'static [u8]; 2],
    nvram: u64,
}

#[test]
#[ignore = "needs hash-pinned BIOS and disc via TOP_3DO_FZ1_BIOS and TOP_3DO_NFS_DISC"]
fn fz1_usa_stock_bios_nfs_gameplay() {
    // Skip the intros and accept the default race selections with the stock pad.
    const PRESSES: &[(u32, u16)] = &[
        (1450, PLAY),
        (1560, A),
        (1680, PLAY),
        (1800, A),
        (1920, PLAY),
        (2040, A),
    ];
    run_gameplay_gate(
        &GameplayGate {
            disc_env: "TOP_3DO_NFS_DISC",
            disc_sha256: "f852481f203c60c4b648d510d6adcd2f1e7a4551ac1da1d5df31f55e7f8660ee",
            checkpoint: 2640,
            checkpoint_vid2: 0x35c9_f404_556d_b400,
            branch_fields: 90,
            expected: [
                FieldEvidence {
                    vid2: 0xe42e_125b_67a7_4bb9,
                    visible_dots: 153_403,
                    aud1: 0x9f7a_125a_edb9_9eb4,
                    first_sample: Some(2_185_385),
                    samples: 799,
                    active_samples: 799,
                    file: 0x45b3_0f5f_8a8a_8249,
                },
                FieldEvidence {
                    vid2: 0x4f04_cb52_8a0b_1a74,
                    visible_dots: 153_403,
                    aud1: 0x42af_936e_aba6_4038,
                    first_sample: Some(2_185_385),
                    samples: 799,
                    active_samples: 799,
                    file: 0xea87_6bc1_4c70_19a3,
                },
            ],
            pbus: [&[0x80, 0x00], &[0x85, 0x00]],
            nvram: 0xa43c_f2ea_e958_f24b,
        },
        |field| TdoController::Pad {
            buttons: pressed(PRESSES, field),
        },
        |field, held| TdoController::Pad {
            buttons: if held {
                A | if field < 30 { LEFT } else { RIGHT }
            } else {
                0
            },
        },
    );
}

#[test]
#[ignore = "needs hash-pinned BIOS and disc via TOP_3DO_FZ1_BIOS and TOP_3DO_MADDOG_DISC"]
fn fz1_usa_stock_bios_maddog_gameplay() {
    // Keep the gun aimed at the same point in both branches. The controlled
    // branch fires three shots, which consume three of the six rounds.
    const AIM: Option<[u16; 2]> = Some([160, 100]);
    run_gameplay_gate(
        &GameplayGate {
            disc_env: "TOP_3DO_MADDOG_DISC",
            disc_sha256: "118f9bf87a06a0f617c518411dcb54292697aea0d12fc65fd7f68e7a96792289",
            checkpoint: 1200,
            checkpoint_vid2: 0xabda_e1dc_d9a2_9c5a,
            branch_fields: 90,
            expected: [
                FieldEvidence {
                    vid2: 0x7f1a_b977_443b_d85c,
                    visible_dots: 151_297,
                    aud1: 0xbfca_4d68_19c2_c500,
                    first_sample: Some(1_032_233),
                    samples: 799,
                    active_samples: 798,
                    file: 0x0369_30ce_4943_1c40,
                },
                FieldEvidence {
                    vid2: 0xb916_2dd8_8043_9073,
                    visible_dots: 151_054,
                    aud1: 0xa5c5_6d20_df8c_df07,
                    first_sample: Some(1_032_233),
                    samples: 799,
                    active_samples: 798,
                    file: 0x7db0_bbc5_5e7d_b6da,
                },
            ],
            pbus: [
                &[0x4d, 0x00, 0x44, 0x90, 0x9f],
                &[0x4d, 0x80, 0x44, 0x90, 0x9f],
            ],
            nvram: 0x9a53_6771_6d1e_9ad4,
        },
        |_| TdoController::LightGun {
            buttons: 0,
            aim: AIM,
        },
        |field, held| TdoController::LightGun {
            buttons: u8::from(held && field % 40 < 20),
            aim: AIM,
        },
    );
}

#[test]
#[ignore = "needs hash-pinned BIOS and disc via TOP_3DO_FZ1_BIOS and TOP_3DO_SSF2T_DISC"]
fn fz1_usa_stock_bios_ssf2t_gameplay() {
    const X_STOP: u16 = 1 << 2;
    const L: u16 = 1 << 10;
    const R: u16 = 1 << 11;
    // Physical X exits the animated logo. A selects Super Battle, Turbo 1,
    // and Ryu. The retail fighting stick is connected at the title menu.
    // This route starts a human-controlled Ryu–Ken match on epoch 17.
    const PRESSES: &[(u32, u16)] = &[(3242, X_STOP), (3422, A), (3660, A), (3962, A)];
    run_gameplay_gate(
        &GameplayGate {
            disc_env: "TOP_3DO_SSF2T_DISC",
            disc_sha256: "be7fa7077f08f9763a2446673505bbeb629d597b62835e71cd5f3603201b3ecb",
            checkpoint: 5220,
            checkpoint_vid2: 0x6090_7b8a_7483_9f48,
            branch_fields: 120,
            expected: [
                FieldEvidence {
                    vid2: 0x1b00_911e_8d6f_fe2c,
                    visible_dots: 130_404,
                    aud1: 0x1cab_31b6_3213_35ed,
                    first_sample: Some(4_275_473),
                    samples: 799,
                    active_samples: 799,
                    file: 0xc8f8_b626_079a_19b7,
                },
                FieldEvidence {
                    vid2: 0xdba6_52c7_99d2_4fee,
                    visible_dots: 130_404,
                    aud1: 0x8a28_3594_da98_411a,
                    first_sample: Some(4_275_473),
                    samples: 799,
                    active_samples: 799,
                    file: 0x7b36_99a2_14d9_03ba,
                },
            ],
            pbus: [&[0x80, 0x00], &[0x80, 0x4c]],
            nvram: 0xf997_4309_7774_fc4d,
        },
        |field| {
            let buttons = pressed(PRESSES, field);
            if field < 3420 {
                TdoController::Pad { buttons }
            } else {
                TdoController::ArcadeStick { buttons }
            }
        },
        |field, held| TdoController::ArcadeStick {
            buttons: match (held, field) {
                (true, 0..=29) => RIGHT,
                (true, 30..=44) => RIGHT | R,
                (true, 55..=69) => L,
                (true, 80..=89) => A,
                (true, 90..=99) => B,
                (true, 100..=119) => C | L | R,
                _ => 0,
            },
        },
    );
}

fn pressed(pulses: &[(u32, u16)], field: u32) -> u16 {
    pulses
        .iter()
        .find_map(|&(on, buttons)| (on..on + 20).contains(&field).then_some(buttons))
        .unwrap_or(0)
}

fn run_gameplay_gate(
    gate: &GameplayGate,
    boot_input: impl Fn(u32) -> TdoController,
    branch_input: impl Fn(u32, bool) -> TdoController,
) {
    let bios = stock_bios();
    let disc_path = std::env::var(gate.disc_env).expect(gate.disc_env);
    let (disc, sha256) = load_cd2_data_disc_from_path(&disc_path);
    assert_eq!(sha256, gate.disc_sha256);
    let mut system = System::<Tdo>::tdo_power_on_with_disc(
        TdoConfig::stock(PROFILE),
        firmware(bios.clone()),
        disc,
        NonZeroU64::MIN,
    )
    .unwrap();
    let mut recovery = system.slot();
    let mut arena = TdoVideoArena::new();
    let mut profiles = TdoNvramProfiles::default();
    profiles.finish_frame(&system, TdoFrameDisposition::Confirmed);
    // Capture only the fields used for gameplay evidence.
    for field in 0..gate.checkpoint {
        assert!(system.tdo_set_controller(0, Some(boot_input(field))));
        let target = system.next_tdo_field_cut();
        assert_eq!(
            system.run_until(&mut Play, target, &mut recovery),
            RunOutcome::Reached(target)
        );
        profiles.finish_frame(&system, TdoFrameDisposition::Confirmed);
    }

    let checkpoint = file_bytes(&system);
    let at = system.cut().edge;
    let first = capture_field(&mut system, &mut arena, FieldRun::Uninterrupted);
    assert_eq!(
        first.vid2, gate.checkpoint_vid2,
        "expected the gameplay scene"
    );
    std::eprintln!(
        "{} checkpoint after {} fields at {at} ticks, next VID2={:016x}",
        gate.disc_env,
        gate.checkpoint,
        first.vid2
    );
    let mut tools = system.tdo_file_tools().unwrap();
    let [neutral, controlled] = [false, true].map(|held| {
        system.tdo_load_file(&checkpoint, &mut tools).unwrap();
        assert!(profiles.import(PROFILE, system.tdo_nvram()));
        for field in 0..gate.branch_fields - 1 {
            assert!(system.tdo_set_controller(0, Some(branch_input(field, held))));
            let target = system.next_tdo_field_cut();
            assert_eq!(
                system.run_until(&mut Play, target, &mut recovery),
                RunOutcome::Reached(target)
            );
            profiles.finish_frame(&system, TdoFrameDisposition::Confirmed);
        }
        assert!(system.tdo_set_controller(0, Some(branch_input(gate.branch_fields - 1, held))));
        let start = file_bytes(&system);
        let actual = capture_field(&mut system, &mut arena, FieldRun::Uninterrupted);
        assert_eq!(actual, gate.expected[usize::from(held)], "epoch 17 gameplay, held={held}");
        for mode in [FieldRun::Split, FieldRun::Restored] {
            system.tdo_load_file(&start, &mut tools).unwrap();
            assert_eq!(capture_field(&mut system, &mut arena, mode), actual);
        }
        let (_, packet_len, packet) = system.tdo_pbus().peek_latched_packet(0).unwrap();
        assert_eq!(&packet[..packet_len], gate.pbus[usize::from(held)]);

        profiles.finish_frame(&system, TdoFrameDisposition::Confirmed);
        let image = profiles.image(PROFILE).unwrap();
        assert_eq!(image, system.tdo_nvram());
        assert_eq!(xxh64(0, image), gate.nvram);
        let reopened = profiles
            .power_on(
                TdoConfig::stock(PROFILE),
                firmware(bios.clone()),
                NonZeroU64::MIN.saturating_add(1),
            )
            .unwrap();
        assert_eq!(reopened.tdo_nvram(), image);
        std::eprintln!(
            "{} field {} held={held}: VID2={:016x} ({} visible dots), AUD1={:016x} ({} active of {} samples), File={:016x}, NVRAM={:016x}; replay and cold reopen matched",
            gate.disc_env,
            gate.checkpoint + gate.branch_fields,
            actual.vid2,
            actual.visible_dots,
            actual.aud1,
            actual.active_samples,
            actual.samples,
            actual.file,
            gate.nvram,
        );
        actual
    });
    assert_ne!(controlled.vid2, neutral.vid2);
    assert_ne!(controlled.aud1, neutral.aud1);
    assert_ne!(controlled.file, neutral.file);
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
            system.run_tdo_until_av(&mut Play, middle, &mut recovery, &mut writer, &mut audio),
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
        system.run_tdo_until_av(
            &mut Play,
            spec.target,
            &mut recovery,
            &mut writer,
            &mut audio
        ),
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
