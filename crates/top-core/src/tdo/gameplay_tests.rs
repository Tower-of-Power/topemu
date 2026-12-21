// SPDX-License-Identifier: MPL-2.0
//! Stock FZ-1 USA boot gate for the Road Rash milestone (ADR-0026).
//!
//! The U-1078 handoff reaches the Electronic Arts splash. The field replay
//! checks the earlier boot checkpoint while U-1039 tracks the later SPORT gate.

extern crate std;

use core::num::NonZeroU64;

use sha1::{Digest as _, Sha1};
use sha2::Sha256;
use top_state::{Xxh64, xxh64};
use top_time::Time;

use super::{
    DriveMotion, PREGAP_FRAMES, Tdo, TdoConfig, TdoFirmware, TdoProfile, TdoVideoArena,
    audio_tests::PcmCollector, drive_tests::load_cd2_data_disc_from_path, tests::file_bytes,
};
use crate::{RunOutcome, System};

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
fn fz1_usa_stock_bios_roadrash_boot_gate() {
    const FIELD_BUDGET: u32 = 300;
    let bios_path = std::env::var_os("TOP_3DO_FZ1_BIOS").expect("set TOP_3DO_FZ1_BIOS");
    let bios = std::fs::read(bios_path).expect("read FZ-1 USA BIOS");
    assert_eq!(
        alloc::format!("{:x}", Sha1::digest(&bios)),
        "34bf189111295f74d7b7dfc1f304d98b8d36325a"
    );
    assert_eq!(
        alloc::format!("{:x}", Sha256::digest(&bios)),
        "41b5b8e7c44e55eaf5cfd4f2a58df42f4a1bbc776723368fb25bf118dd631b1b"
    );
    let disc_path = std::env::var("TOP_3DO_ROADRASH_DISC").expect("set TOP_3DO_ROADRASH_DISC");
    let (disc, sha256) = load_cd2_data_disc_from_path(&disc_path);
    assert_eq!(
        sha256,
        "17dc1b9e05d6fc454b5581c318901a1b7f0ce898b680d59f5c782f9645468df7"
    );
    let firmware =
        TdoFirmware::from_stock_bytes(TdoProfile::Fz1Usa, bios.into_boxed_slice(), None).unwrap();
    let mut system = System::<Tdo>::tdo_power_on_with_disc(
        TdoConfig::stock(TdoProfile::Fz1Usa),
        firmware,
        disc,
        NonZeroU64::MIN,
    )
    .unwrap();
    let initial_nvram = xxh64(0, system.tdo_nvram());
    let mut recovery = system.slot();
    let mut saw_read = false;
    for _ in 1..FIELD_BUDGET {
        let target = system.next_tdo_field_cut();
        assert_eq!(
            system.run_tdo_until_video(target, &mut recovery, &mut ()),
            RunOutcome::Reached(target)
        );
        saw_read |= disc_read_reached(&system);
    }

    let field_start = file_bytes(&system);
    let mut tools = system.tdo_file_tools().unwrap();
    let mut arena = TdoVideoArena::new();
    let uninterrupted = capture_field(&mut system, &mut arena, FieldRun::Uninterrupted);
    for replay in [FieldRun::Split, FieldRun::Restored] {
        system.tdo_load_file(&field_start, &mut tools).unwrap();
        assert_eq!(
            capture_field(&mut system, &mut arena, replay),
            uninterrupted
        );
    }
    let target = system.cut().edge;
    let millis = target * 1000 / system.tdo_timebase().ticks_per_second();
    let drive = system.tdo_drive();
    let pc = system.tdo_registers().r[15];
    let msysbits = system.tdo_madam().peek_word(4);
    let vdl = system.tdo_madam().vdl_head();
    saw_read |= disc_read_reached(&system);
    let video_setup = system.tdo_video_setup_reached();
    let nvram_unchanged = xxh64(0, system.tdo_nvram()) == initial_nvram;
    std::eprintln!(
        "Road Rash cold boot after {FIELD_BUDGET} fields ({target} ticks, {millis} ms): \
         VID2={:016x} ({} visible dots), AUD1={:016x} (sample {:?}, {} active of {}), \
         File={:016x} (uninterrupted, split and restored agree), NVRAM unchanged={nvram_unchanged}, \
         video setup={video_setup}, PC={pc:08x}, MSYSBits={msysbits:08x}, VDL={vdl:08x}, drive={:?} at frame {}",
        uninterrupted.vid2,
        uninterrupted.visible_dots,
        uninterrupted.aud1,
        uninterrupted.first_sample,
        uninterrupted.active_samples,
        uninterrupted.samples,
        uninterrupted.file,
        drive.peek_motion(),
        drive.peek_head_frame(),
    );
    assert!(
        video_setup && saw_read,
        "stock FZ-1 did not reach video setup and a disc read within {FIELD_BUDGET} fields"
    );
}

fn disc_read_reached(system: &System<Tdo>) -> bool {
    let drive = system.tdo_drive();
    drive.peek_motion() == DriveMotion::Reading || drive.peek_head_frame() > PREGAP_FRAMES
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
