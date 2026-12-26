// SPDX-License-Identifier: MPL-2.0
//! ADR-0017 T3. Find an observable response to the first pad, then compare
//! uninterrupted play with a portable restore into a fresh PAC and decoder.
//! See docs/tools/MEGA-LD-REPLAY.md for the owner-media run.
//!
//! The authored 68000 program holds TH high and sounds a PSG tone while
//! Right pulls port 1 D3 low. It uses the existing hardware contracts.
//!
//! # References
//!
//! 1. `crates/top-io/src/lib.rs:17-33` and `crates/top-io/src/pad.rs:13-18`
//!    (official, Sega pad table).
//! 2. `crates/top-psg/src/lib.rs:48-74` (official port, consensus latch encoding).

use super::*;
use crate::{content_key::hex, input::Button};
use std::{env, path::PathBuf};
use top_content::mmi::LdSystem;
use top_host_api::{EffectKind, SourceId};

const CONTROL_LIMIT: usize = 3_600;
const SEGMENT: usize = 600;

fn boot_inputs(script: &str) -> Vec<u16> {
    let spans: Vec<(usize, Vec<Button>)> =
        serde_json::from_str(script).expect("invalid boot input");
    let mut inputs = Vec::new();
    for (fields, buttons) in spans {
        assert!(
            fields > 0 && fields < CONTROL_LIMIT - inputs.len(),
            "leave at least one field for the control probe"
        );
        let mut mask = 0;
        for button in buttons {
            assert!(button.is_basic(), "unsupported PAC button {button:?}");
            mask |= 1 << (button as u8);
        }
        inputs.resize(inputs.len() + fields, mask);
    }
    inputs
}

fn pattern(offset: usize) -> u16 {
    let direction = if offset % 60 < 30 {
        Button::Right
    } else {
        Button::Left
    };
    let fire = if offset % 15 < 5 {
        1 << (Button::B as u8)
    } else {
        0
    };
    (1 << (direction as u8)) | fire
}

// A 32X search is a once-per-session host notice. The fresh session can
// issue it even if the original already did so before the save.
struct ReplayEffects;

impl EffectSink for ReplayEffects {
    fn stage(&mut self, effect: Effect) {
        assert_eq!(effect.kind, EffectKind::X32Sought);
    }
}

fn step(session: &mut MldSession, buttons: u16, video: bool) -> Sample {
    session
        .push_event(HostEvent {
            at: Some(session.cut()),
            kind: HostEventKind::Pad { port: 0, buttons },
        })
        .unwrap();
    let sample = run_with_effects(session, video, &mut ReplayEffects);
    let cut = sample.checkpoint.cut;
    assert!(
        sample.checkpoint.evidence.is_some_and(Evidence::complete),
        "incomplete MLD1/AUD1 at {cut:?}"
    );
    assert!(!sample.pcm.is_empty(), "missing PCM at {cut:?}");
    assert!(!video || sample.rgb.is_some(), "missing RGB at {cut:?}");
    sample
}

// A pad latch alone changes the state hash. Only count a change the player
// can see or hear, at the same field on two otherwise identical boots.
fn response(
    active: &mut MldSession,
    neutral: &mut MldSession,
    boot: &[u16],
    limit: usize,
) -> Option<usize> {
    assert_eq!(active.replay_identity(), neutral.replay_identity());
    for &buttons in boot {
        let a = step(active, buttons, false);
        let b = step(neutral, buttons, false);
        assert_eq!(a.checkpoint, b.checkpoint, "different boot traces");
    }
    for field in boot.len()..limit {
        let a = step(active, pattern(field - boot.len()), true);
        let b = step(neutral, 0, true);
        if a.rgb != b.rgb || a.pcm != b.pcm {
            return Some(field + 1);
        }
    }
    None
}

fn compare_segment(start: impl Fn() -> MldSession, boot: &[u16], count: usize) -> usize {
    let mut original = start();
    let control = response(&mut original, &mut start(), boot, CONTROL_LIMIT)
        .expect("no pad-dependent picture or sound in the first 3,600 fields");
    let identity = original.replay_identity();
    let anchor = original.checkpoint().unwrap();
    let file = save(&mut original, StateContext::File);
    let requests = original.decode_stats().requests;
    let expected: Vec<_> = (0..count)
        .map(|offset| step(&mut original, pattern(offset), true))
        .collect();
    assert!(
        original.decode_stats().requests > requests,
        "no LaserDisc picture requested during the segment"
    );
    drop(original);

    let mut restored = start();
    assert_eq!(restored.replay_identity(), identity);
    restored
        .load_state(StateContext::File, StateSource::Bytes(&file.0))
        .unwrap();
    assert_eq!(restored.cut(), anchor.cut);
    assert_eq!(restored.state_hash().unwrap(), anchor.state);
    for (offset, sample) in expected.iter().enumerate() {
        let field = control + offset + 1;
        let actual = step(&mut restored, pattern(offset), true);
        restored
            .check_replay(identity, sample.checkpoint)
            .unwrap_or_else(|error| panic!("field {field}: {error:?}"));
        assert_eq!(actual.rgb, sample.rgb, "RGB at field {field}");
        assert!(actual.pcm == sample.pcm, "PCM at field {field}");
    }
    assert!(restored.decode_stats().requests > 0);
    println!(
        "first response {control}, matched {count} fields from {anchor:?} to {:?}",
        restored.checkpoint().unwrap()
    );
    control
}

#[rustfmt::skip]
const PAD_TONE: &[u16] = &[
    0x13fc, 0x0040, 0x00a1, 0x0009, // MOVE.B #$40,$A10009
    0x13fc, 0x0040, 0x00a1, 0x0003, // MOVE.B #$40,$A10003
    0x13fc, 0x0084, 0x00c0, 0x0011, // Tone 0 period $104
    0x13fc, 0x0010, 0x00c0, 0x0011,
    0x0839, 0x0003, 0x00a1, 0x0003, // press: BTST #3,$A10003
    0x66f6,                         // BNE.S press
    0x13fc, 0x0092, 0x00c0, 0x0011, // Tone 0 on
    0x0839, 0x0003, 0x00a1, 0x0003, // release: BTST #3,$A10003
    0x67f6,                         // BEQ.S release
    0x13fc, 0x009f, 0x00c0, 0x0011, // Tone 0 off
    0x60da,                         // BRA.S press
];

#[test]
fn pad_response_then_cold_replay_with_disc_video() {
    let fixture = Fixture::new();
    let start = || {
        let worker = DecodeWorker::new(Arc::clone(&fixture.media)).unwrap();
        MldSession::from_authored_pac(
            pac_video::with_main(false, PAD_TONE),
            instance(),
            fixture.sides(),
            Some(0),
            Some(Box::new(worker)),
        )
        .unwrap()
    };
    let boot = boot_inputs(r#"[[2,["Start"]],[6,[]]]"#);
    assert_eq!(compare_segment(start, &boot, 32), 9);
}

#[test]
fn identical_playback_ignoring_the_pad_is_not_control() {
    let fixture = Fixture::new();
    let (mut active, _) = fixture.start(false, true);
    let (mut neutral, _) = fixture.start(false, true);
    assert_eq!(response(&mut active, &mut neutral, &[], 3), None);
    assert_ne!(active.state_hash().unwrap(), neutral.state_hash().unwrap());
}

#[test]
fn boot_spans_replace_the_entire_pad_and_leave_the_final_probe_field() {
    let boot = boot_inputs(r#"[[3597,[]],[1,["Start","B"]],[1,[]]]"#);
    assert_eq!(boot.len(), CONTROL_LIMIT - 1);
    assert_eq!(&boot[3596..], &[0, 0b1001, 0]);
    assert_ne!(pattern(29), pattern(30));
    assert_eq!(pattern(0), pattern(SEGMENT));
}

#[test]
#[should_panic(expected = "leave at least one field")]
fn boot_cannot_consume_the_control_budget() {
    boot_inputs("[[3599,[]],[1,[]]]");
}

#[test]
fn replay_sink_accepts_the_session_local_32x_notice() {
    ReplayEffects.stage(Effect {
        time: Time::md(42),
        source: SourceId(0),
        ordinal: 0,
        kind: EffectKind::X32Sought,
    });
}

// As in the desktop's pac_region, only U and J override the selected
// board. The verified US firmware and settings supply the fallback here.
fn accepts_us_profile(system: LdSystem, region: Option<&str>) -> bool {
    system == LdSystem::MegaLd && region != Some("J")
}

#[test]
fn us_profile_allows_missing_region_but_refuses_a_conflict_or_another_pac() {
    for region in [Some("U"), None, Some("USA")] {
        assert!(accepts_us_profile(LdSystem::MegaLd, region));
    }
    assert!(!accepts_us_profile(LdSystem::MegaLd, Some("J")));
    assert!(!accepts_us_profile(LdSystem::LdRom2, Some("U")));
    assert!(!accepts_us_profile(LdSystem::Generic, None));
}

#[test]
#[ignore = "requires owner-supplied US Sega PAC firmware and Mega LD MMI"]
fn us_mega_ld_replay() {
    let bios = PathBuf::from(env::var_os("TOP_MLD_BIOS").expect("set TOP_MLD_BIOS"));
    let image = PathBuf::from(env::var_os("TOP_MLD_MMI").expect("set TOP_MLD_MMI"));
    let script = env::var("TOP_MLD_BOOT").expect("set TOP_MLD_BOOT");
    let boot = boot_inputs(&script);
    let (bios, _) = crate::firmware::sega_pac_bios(&bios, CdRegion::Usa).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let media = MmiSet::open(&image, dir.path()).unwrap();
    let region = media.region_code.as_deref();
    assert!(
        accepts_us_profile(media.system, region),
        "expected Mega LD media compatible with the US profile"
    );
    if region != Some("U") {
        eprintln!("No recognized region tag. Using the US profile. Verify the release by hash.");
    }
    println!(
        "PAC SHA-256 {}, ordered MMI SHA-256 {}, boot {script}",
        hex("", &bios.identity().sha256),
        hex("", &media.identity())
    );
    let mut settings = MdSettings::default();
    settings.set_cd_region(CdRegion::Usa);
    let prepared = Prepared::new(settings, bios, Some(Arc::new(media)));
    compare_segment(
        || prepared.clone().session(instance(), None).unwrap(),
        &boot,
        SEGMENT,
    );
}
