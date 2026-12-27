// SPDX-License-Identifier: MPL-2.0
//! Session-level tests for the TopEmu open Jaguar boot ROM (`Console::TopEmu`,
//! issue #791, cut J4): integrity claim refusals, cross-ROM state/movie/peer
//! isolation and start-screen savestate round-trips.

use core::num::NonZeroU64;
use std::sync::Arc;

use top_core::jag::{
    Cartridge, CartridgeFormat, ClockScale, ExecutionProfile, Firmware, JagOptions, JagStandard,
};
use top_host_api::{
    AudioSink, CoreSession, DebugError, Effect, EffectSink, ExecutionPhase, FrameOutputs, PcmBatch,
    Probe, RunControl, RunOutcome, StateContext, StateError, StateSink, StateSource, VideoOut,
};
use top_session::{
    IntegrityClaim, M68K_SPACE,
    jag::{JagSession, OPEN_BOOT_CLAIM_REFUSAL, STATE_SETTINGS},
};

const RESULT_BASE: u64 = 0x10_0000;
const JTOK: [u8; 4] = 0x4A54_4F4B_u32.to_be_bytes();

/// Captures `A0`, `SR`, `SP` and writes `"JTOK"` to `$100000`, then loops.
const HANDOFF_PROBE: [u8; 34] = [
    0x23, 0xc8, 0x00, 0x10, 0x00, 0x04, // MOVE.L A0,$100004
    0x40, 0xf9, 0x00, 0x10, 0x00, 0x08, // MOVE.W SR,$100008
    0x23, 0xcf, 0x00, 0x10, 0x00, 0x0c, // MOVE.L SP,$10000C
    0x23, 0xfc, 0x4a, 0x54, 0x4f, 0x4b, 0x00, 0x10, 0x00, 0x00, // MOVE.L #'JTOK',$100000
    0x60, 0xfe, 0x00, 0x00, 0x00, 0x00, // BRA.S .
];

#[derive(Default)]
struct DiscardAudio;

impl AudioSink for DiscardAudio {
    fn push(&mut self, _: PcmBatch<'_>) {}
}

struct DiscardEffects;

impl EffectSink for DiscardEffects {
    fn stage(&mut self, _: Effect) {}
}

#[derive(Default)]
struct Bytes(Vec<u8>);

impl StateSink for Bytes {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

fn synthetic_cart(flags: u32) -> Cartridge {
    let mut rom = vec![0xff; 0x2_0000];
    rom[0x400..0x404].fill(0x04);
    rom[0x404..0x408].copy_from_slice(&0x0080_2000_u32.to_be_bytes());
    rom[0x408..0x40c].copy_from_slice(&flags.to_be_bytes());
    rom[0x2000..0x2000 + HANDOFF_PROBE.len()].copy_from_slice(&HANDOFF_PROBE);
    Cartridge::parse(&rom, CartridgeFormat::J64).expect("synthetic cart must parse")
}

fn boot_session(
    firmware: Firmware,
    cartridge: Option<Cartridge>,
    options: JagOptions,
    instance: u64,
) -> JagSession {
    let labels = std::array::from_fn(|_| String::new());
    JagSession::boot_with_options(
        firmware,
        cartridge,
        Arc::from([]),
        0,
        NonZeroU64::new(instance).expect("non-zero instance"),
        ("Jaguar", &labels),
        options,
    )
    .expect("session boot must succeed")
}

fn stub_open_firmware() -> Firmware {
    let console = &[0, 0x20, 0, 0, 0, 0xe0, 0, 8, 0x60, 0xfe, 0x4e, 0x71];
    Firmware::synthetic(console)
}

fn step_frame(session: &mut JagSession) {
    let mut audio = DiscardAudio;
    let mut effects = DiscardEffects;
    let mut outputs = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut effects,
    };
    let outcome = session.run_frame(
        RunControl {
            video: false,
            audio: false,
            audio_never_needed: true,
            phase: ExecutionPhase::Retained,
        },
        &mut outputs,
    );
    assert_eq!(outcome, RunOutcome::FrameDone);
}

fn save_bytes(session: &mut JagSession, context: StateContext) -> Vec<u8> {
    let mut out = Bytes::default();
    session.save_state(context, &mut out).unwrap();
    out.0
}

fn read_result(session: &JagSession) -> [u8; 16] {
    let mut buf = [0; 16];
    session.peek(M68K_SPACE, RESULT_BASE, &mut buf).unwrap();
    buf
}

#[test]
fn topemu_open_boot_refuses_all_three_integrity_claims_with_its_own_text() {
    let cart = synthetic_cart(1);
    let configs = [
        JagOptions::default(),
        JagOptions {
            execution: ExecutionProfile::Play,
            ..Default::default()
        },
        JagOptions {
            clock_scale: ClockScale::FiveFour,
            ..Default::default()
        },
        JagOptions {
            idle_loop_skip: true,
            ..Default::default()
        },
    ];
    for (idx, options) in configs.into_iter().enumerate() {
        let session = boot_session(
            Firmware::synthetic_topemu(JagStandard::Ntsc),
            Some(cart.clone()),
            options,
            u64::try_from(idx).unwrap() + 1,
        );
        assert_eq!(session.red_boot_screen_diagnostic(), None);
        for claim in [
            IntegrityClaim::Hardcore,
            IntegrityClaim::Ranked,
            IntegrityClaim::Verify,
        ] {
            assert_eq!(
                session.enter_integrity_claim(claim),
                Err(DebugError::IntegrityOption(OPEN_BOOT_CLAIM_REFUSAL))
            );
        }
    }
}

#[test]
fn states_movies_and_netplay_do_not_cross_between_open_and_other_boot_roms() {
    let cart = synthetic_cart(1);
    let options = JagOptions::default();

    let mut topemu_a = boot_session(
        Firmware::synthetic_topemu(JagStandard::Ntsc),
        Some(cart.clone()),
        options,
        1,
    );
    let mut topemu_b = boot_session(
        Firmware::synthetic_topemu(JagStandard::Ntsc),
        Some(cart.clone()),
        options,
        2,
    );
    let mut other = boot_session(stub_open_firmware(), Some(cart), options, 3);

    assert_eq!(topemu_a.replay_identity(), topemu_b.replay_identity());
    assert_ne!(
        topemu_a.replay_identity().machine,
        other.replay_identity().machine
    );

    let topemu_peer = topemu_a.netplay_identity().unwrap();
    let other_peer = other.netplay_identity().unwrap();
    assert_eq!(topemu_b.check_peer(&topemu_peer), Ok(()));
    assert_eq!(
        other.check_peer(&topemu_peer),
        Err(StateError::Incompatible)
    );
    assert_eq!(
        topemu_a.check_peer(&other_peer),
        Err(StateError::Incompatible)
    );

    for context in [
        StateContext::SameBinary,
        StateContext::File,
        StateContext::Netplay,
    ] {
        let from_topemu = save_bytes(&mut topemu_a, context);
        let from_other = save_bytes(&mut other, context);
        let other_before = save_bytes(&mut other, StateContext::SameBinary);
        let topemu_before = save_bytes(&mut topemu_b, StateContext::SameBinary);

        assert_eq!(
            other.load_state(context, StateSource::Bytes(&from_topemu)),
            Err(StateError::IncompatibleOption(STATE_SETTINGS))
        );
        assert_eq!(
            topemu_b.load_state(context, StateSource::Bytes(&from_other)),
            Err(StateError::IncompatibleOption(STATE_SETTINGS))
        );
        assert_eq!(
            save_bytes(&mut other, StateContext::SameBinary),
            other_before
        );
        assert_eq!(
            save_bytes(&mut topemu_b, StateContext::SameBinary),
            topemu_before
        );
        assert!(
            topemu_b
                .load_state(context, StateSource::Bytes(&from_topemu))
                .is_ok()
        );
    }

    topemu_a.begin_movie().unwrap();
    step_frame(&mut topemu_a);
    let movie = Arc::new(topemu_a.finish_movie().unwrap());
    let encoded = movie.encode().unwrap();

    assert_eq!(
        other.play_movie(Arc::clone(&movie)),
        Err(StateError::Incompatible)
    );
    assert!(matches!(
        other.decode_movie(&encoded),
        Err(StateError::Incompatible)
    ));
    let decoded = topemu_b.decode_movie(&encoded).unwrap();
    assert!(topemu_b.play_movie(Arc::new(decoded)).is_ok());
}

#[test]
fn fast_start_screen_state_continues_without_a_debugger() {
    let boot = |id| {
        boot_session(
            Firmware::synthetic_topemu(JagStandard::Ntsc),
            Some(synthetic_cart(0)),
            JagOptions {
                execution: ExecutionProfile::Play,
                ..Default::default()
            },
            id,
        )
    };
    let mut live = boot(10);
    for _ in 0..40 {
        step_frame(&mut live);
    }
    assert!(live.probe().is_none());
    let file = save_bytes(&mut live, StateContext::File);
    let positional = save_bytes(&mut live, StateContext::SameBinary);
    step_frame(&mut live);
    let expected = save_bytes(&mut live, StateContext::SameBinary);
    for (context, bytes) in [
        (StateContext::File, file),
        (StateContext::SameBinary, positional),
    ] {
        let mut restored = boot(20);
        restored
            .load_state(context, StateSource::Bytes(&bytes))
            .unwrap();
        step_frame(&mut restored);
        assert_eq!(
            save_bytes(&mut restored, StateContext::SameBinary),
            expected
        );
    }
}

#[test]
fn session_start_screen_savestate_restores_and_reaches_cartridge() {
    let cart = synthetic_cart(0);
    // Reading the handoff registers through the probe requires Accurate.
    let options = JagOptions::default();

    let mut live = boot_session(
        Firmware::synthetic_topemu(JagStandard::Ntsc),
        Some(cart.clone()),
        options,
        10,
    );
    // Advance ~0.65 s (40 frames): past blitter DRAM clear, squarely inside
    // the 1.5 s TopEmu tower start screen.
    for _ in 0..40 {
        step_frame(&mut live);
    }
    assert_eq!(
        &read_result(&live)[..4],
        &[0; 4],
        "cartridge must not have entered yet during the 1.5 s start screen"
    );

    let file_state = save_bytes(&mut live, StateContext::File);
    let binary_state = save_bytes(&mut live, StateContext::SameBinary);

    let run_to_jtok = |session: &mut JagSession| {
        for _ in 0..100 {
            step_frame(session);
            if read_result(session)[..4] == JTOK {
                return read_result(session);
            }
        }
        panic!("session did not reach cartridge JTOK within 100 frames");
    };

    let expected = run_to_jtok(&mut live);
    assert_eq!(&expected[4..8], &0x0080_2000_u32.to_be_bytes());
    assert_eq!(&expected[8..10], &[0x20, 0x00]);
    assert_eq!(&expected[12..16], &0x0000_4000_u32.to_be_bytes());

    for (idx, (context, bytes)) in [
        (StateContext::File, file_state),
        (StateContext::SameBinary, binary_state),
    ]
    .into_iter()
    .enumerate()
    {
        let mut restored = boot_session(
            Firmware::synthetic_topemu(JagStandard::Ntsc),
            Some(cart.clone()),
            options,
            20 + u64::try_from(idx).unwrap(),
        );
        restored
            .load_state(context, StateSource::Bytes(&bytes))
            .unwrap();
        assert_eq!(run_to_jtok(&mut restored), expected);
    }
}
