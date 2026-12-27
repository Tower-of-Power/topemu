// SPDX-License-Identifier: MPL-2.0
//! Deterministic media-free tests for 3DO CEL draw-list presentation
//! enhancements (ADR-0044, ADR-0005, issue #907).

use alloc::vec::Vec;
use core::{
    num::NonZeroU64,
    sync::atomic::{AtomicUsize, Ordering},
};
use top_core::tdo::{TdoConfig, TdoExecutionProfile, TdoFirmware, TdoProfile};
use top_host_api::{
    CoreSession, DebugError, EnhancementClass, EventError, ExecutionPhase, FrameOutputs, HostEvent,
    HostEventKind, RunControl, RunOutcome, StateContext, Time, VideoOut,
};

use super::{
    IgnoreEffects, Output, TDO_CEL_RESOLUTION_CLAIM_REFUSAL, TDO_CEL_RESOLUTION_KEY, TdoSession,
    boot, firmware,
};
use crate::{FrameDigests, IntegrityClaim};

const BLUE: u32 = 0x0000_00F8;
const RED: u32 = 0x00F8_0000;

fn set_cel_resolution(session: &mut TdoSession, value: &str) -> Result<(), EventError> {
    session.push_event(HostEvent {
        at: None,
        kind: HostEventKind::Option {
            key: TDO_CEL_RESOLUTION_KEY.into(),
            value: value.into(),
        },
    })
}

const CEL_ROM_PROGRAM: [u32; 39] = [
    0xe28f_f403, // 0:  add pc, pc, #0x03000000
    0xe1a0_0000, // 1:  nop
    0xe3a0_0000, // 2:  mov r0, #0
    0xe580_0100, // 3:  str r0, [r0, #0x100] ; drop reset overlay
    0xe28f_8084, // 4:  adr r8, consts (word 39 -> (39 - 6) * 4 = 0x84)
    0xe8b8_00ff, // 5:  ldmia r8!, {r0-r7}
    0xe1a0_9002, // 6:  mov r9, r2
    0xe1a0_a002, // 7:  mov r10, r2
    0xe1a0_b002, // 8:  mov r11, r2
    0xe8a0_0e04, // 9:  fill: stmia r0!, {r2, r9-r11}
    0xe150_0001, // 10: cmp r0, r1
    0x3aff_fffc, // 11: blo fill
    0xe1a0_9003, // 12: mov r9, r3
    0xe3a0_a018, // 13: mov r10, #24
    0xe498_b004, // 14: copy_vdl: ldr r11, [r8], #4
    0xe489_b004, // 15: str r11, [r9], #4
    0xe25a_a001, // 16: subs r10, r10, #1
    0x1aff_fffb, // 17: bne copy_vdl
    0xe1a0_9004, // 18: mov r9, r4
    0xe3a0_a01d, // 19: mov r10, #29
    0xe498_b004, // 20: copy_ccb: ldr r11, [r8], #4
    0xe489_b004, // 21: str r11, [r9], #4
    0xe25a_a001, // 22: subs r10, r10, #1
    0x1aff_fffb, // 23: bne copy_ccb
    0xe498_b004, // 24: ldr r11, [r8], #4 ; CEL source word
    0xe585_b000, // 25: str r11, [r5]
    0xe8b8_0607, // 26: ldmia r8!, {r0-r2, r9, r10}
    0xe3a0_b020, // 27: mov r11, #32 ; HDELAY
    0xe587_b080, // 28: str r11, [r7, #0x80]
    0xe586_3580, // 29: str r3, [r6, #0x580] ; VDLP
    0xe586_a008, // 30: str r10, [r6, #8] ; MCTL
    0xe586_0130, // 31: str r0, [r6, #0x130] ; REGCTL0
    0xe586_1134, // 32: str r1, [r6, #0x134] ; REGCTL1
    0xe586_213c, // 33: str r2, [r6, #0x13C] ; REGCTL3
    0xe586_9110, // 34: str r9, [r6, #0x110] ; CCOBCTL0
    0xe586_45a4, // 35: str r4, [r6, #0x5A4] ; NEXTCCB
    0xe3a0_b001, // 36: mov r11, #1
    0xe586_b100, // 37: str r11, [r6, #0x100] ; SPRSTRT
    0xeaff_fffe, // 38: b .
];

const CEL_ROM_CONSTS: [u32; 8] = [
    0x0020_0000, // r0: framebuffer start
    0x0020_1400, // r1: top 8 rows (320 x 4 pairs x 4 bytes) so init finishes in field 0
    0x801F_801F, // r2: bypass blue
    0x0025_0000, // r3: VDL destination
    0x0000_0200, // r4: CCB destination
    0x0000_1000, // r5: CEL source destination
    0x0330_0000, // r6: MADAM
    0x0340_0000, // r7: CLIO
];

/// Synthetic ARM60 ROM that fills the 320x240 VRAM framebuffer (`0x0020_0000`)
/// with bypass blue (`0x801F`), installs a bypass VDL covering lines `21..261`,
/// and submits two flat opaque red (`0x7C00` -> `0xFC00` via `CCOBCTL0`) CELs:
///
/// - CCB #1 covers `[10.5, 12.5) x [4.5, 6.5)` with `ACW | ACCW` (`spread`),
///   producing fractional horizontal and vertical edges on dots `(10, 5)`,
///   `(11, 4)`, and `(10, 4)`.
/// - CCB #2 covers `[20.0, 22.0) x [4.0, 6.0)` so line `y = 4` also carries a
///   native red colour witness (ADR-0044 rule 20).
fn cel_enhancement_firmware() -> TdoFirmware {
    const BITMAP: u32 = 1 << 21;
    const DISPLAY_BYPASS: u32 = 0xC000_0000 | (1 << 25) | (2 << 15) | (2 << 4);
    const BASE_FLAGS: u32 = (1 << 28) // SPABS
        | (1 << 26) // LDSIZE
        | (1 << 24) // LDPPMP
        | (1 << 22) // CCBPRE
        | (1 << 21) // YOXY
        | (1 << 18) // ACW
        | (1 << 17); // ACCW
    const CCB1_FLAGS: u32 = BASE_FLAGS | (1 << 29); // NPABS
    const CCB2_FLAGS: u32 = BASE_FLAGS | (1 << 30); // LAST

    let mut words = CEL_ROM_PROGRAM.to_vec();
    words.extend(CEL_ROM_CONSTS);

    // 3 VDL entries x 8 words = 24 words: 16 blank lines (5..21), 240 bitmap lines (21..261), hold.
    for (lines, bitmap) in [(16_u32, 0_u32), (240, BITMAP), (0, 0)] {
        words.extend([
            bitmap | (1 << 18) | (1 << 16) | (1 << 15) | (4 << 9) | lines,
            0x0020_0000,
            0x0020_0000,
            16,
            0x1eff_ffff,
            0x1fff_ffff,
            0xe000_0000,
            DISPLAY_BYPASS,
        ]);
    }

    // CCB #1 (13 words + 3 padding words = 16 words at 0x0200): [10.5, 12.5) x [4.5, 6.5).
    words.extend([
        CCB1_FLAGS,
        0x0000_0240,
        0x0000_1000,
        0,
        (10 << 16) + 0x8000,
        (4 << 16) + 0x8000,
        2 << 20,
        0,
        0,
        2 << 16,
        0x1F00_1F00,
        (1 << 4) | 6,
        1 << 12,
        0,
        0,
        0,
    ]);

    // CCB #2 (13 words at 0x0240): [20.0, 22.0) x [4.0, 6.0).
    words.extend([
        CCB2_FLAGS,
        0,
        0x0000_1000,
        0,
        20 << 16,
        4 << 16,
        2 << 20,
        0,
        0,
        2 << 16,
        0x1F00_1F00,
        (1 << 4) | 6,
        1 << 12,
    ]);

    // 1x1 16bpp uncoded bright red source texel at DRAM 0x1000, then MADAM regs.
    words.extend([
        0x7C00_0000,
        0x0000_1414,
        0x00EF_013F,
        0x0020_0000,
        0x6000_0000,
        0x0000_6000,
    ]);

    firmware(&words)
}

struct CapturedFrame {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    canonical_pixels: Vec<u8>,
    hash: top_core::StateHash,
    digests: Option<FrameDigests>,
}

impl CapturedFrame {
    fn pixel(&self, x: u32, y: u32) -> u32 {
        let offset = usize::try_from((y * self.width + x) * 4).unwrap();
        u32::from_ne_bytes(self.pixels[offset..offset + 4].try_into().unwrap())
    }
}

fn run_captured(session: &mut TdoSession) -> CapturedFrame {
    let mut audio = Output::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut IgnoreEffects,
    };
    assert_eq!(
        session.run_frame(
            RunControl {
                video: true,
                audio: true,
                audio_never_needed: false,
                phase: ExecutionPhase::Retained,
            },
            &mut out,
        ),
        RunOutcome::FrameDone,
    );
    let VideoOut::Software(frame) = out.video else {
        panic!("expected software frame");
    };
    let width = frame.width;
    let height = frame.height;
    let pixels = frame.pixels.to_vec();
    let canonical_pixels = session.retained_picture().unwrap().pixels.to_vec();
    let hash = session.state_hash().unwrap();
    let digests = session.digests();
    CapturedFrame {
        width,
        height,
        pixels,
        canonical_pixels,
        hash,
        digests,
    }
}

fn boot_cel_session(execution: TdoExecutionProfile, resolution: &str) -> TdoSession {
    let mut session = TdoSession::boot(
        TdoConfig::stock(TdoProfile::Fz1Usa).with_execution(execution),
        cel_enhancement_firmware(),
        None,
        NonZeroU64::MIN,
        None,
    )
    .unwrap();
    if resolution != "off" {
        set_cel_resolution(&mut session, resolution).unwrap();
    }
    session
}

#[test]
fn cel_resolution_option_is_locked_by_integrity_gate_and_reported_only_when_on() {
    let claims = [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ];

    // Default-off is omitted from IntegrityReport and raises no enhancement class.
    let mut session = boot(0, None, None, 1);
    assert_eq!(session.options().value(TDO_CEL_RESOLUTION_KEY), Some("off"));
    let off_report = session.integrity();
    assert!(
        !off_report
            .options
            .iter()
            .any(|(key, _)| key == TDO_CEL_RESOLUTION_KEY)
    );
    assert!(
        !off_report
            .enhancements
            .contains(&EnhancementClass::InformedPresentation)
    );

    // Invalid value and future timestamps are rejected without changing state.
    assert_eq!(
        set_cel_resolution(&mut session, "8x"),
        Err(EventError::Unsupported)
    );
    assert_eq!(
        session.push_event(HostEvent {
            at: Some(Time::tdo(1)),
            kind: HostEventKind::Option {
                key: TDO_CEL_RESOLUTION_KEY.into(),
                value: "2x".into(),
            },
        }),
        Err(EventError::Unsupported)
    );
    assert_eq!(session.options().value(TDO_CEL_RESOLUTION_KEY), Some("off"));

    // Turning on 2x or 4x lists InformedPresentation (never MachineAltering)
    // and refuses entry into every integrity claim.
    for value in ["2x", "4x"] {
        set_cel_resolution(&mut session, value).unwrap();
        assert_eq!(session.options().value(TDO_CEL_RESOLUTION_KEY), Some(value));
        let report = session.integrity();
        assert!(
            report
                .options
                .contains(&(TDO_CEL_RESOLUTION_KEY.into(), value.into()))
        );
        assert!(
            report
                .enhancements
                .contains(&EnhancementClass::InformedPresentation)
        );
        assert!(
            !report
                .enhancements
                .contains(&EnhancementClass::MachineAltering)
        );
        let entries = top_host_api::entry_list(session.options().schema(), &report);
        assert!(
            entries
                .iter()
                .any(|entry| entry.id == TDO_CEL_RESOLUTION_KEY
                    && entry.class == EnhancementClass::InformedPresentation)
        );
        for claim in claims {
            assert_eq!(
                session.enter_integrity_claim(claim),
                Err(DebugError::IntegrityOption(
                    TDO_CEL_RESOLUTION_CLAIM_REFUSAL
                ))
            );
        }
    }

    // Returning to off removes it from the report again.
    set_cel_resolution(&mut session, "off").unwrap();
    assert_eq!(session.options().value(TDO_CEL_RESOLUTION_KEY), Some("off"));
    assert!(
        !session
            .integrity()
            .enhancements
            .contains(&EnhancementClass::InformedPresentation)
    );

    // While an integrity claim is held, changing the option is refused.
    for claim in claims {
        let mut claimed = boot(0, None, None, 2);
        claimed.gate.enter(claim);
        for value in ["2x", "4x", "off"] {
            assert_eq!(
                set_cel_resolution(&mut claimed, value),
                Err(EventError::Refused)
            );
        }
        assert_eq!(claimed.options().value(TDO_CEL_RESOLUTION_KEY), Some("off"));
    }
}

#[test]
fn cel_resolution_preserves_canonical_identity_and_sharpens_subdot_edges() {
    for execution in [TdoExecutionProfile::Exact, TdoExecutionProfile::Play] {
        let mut off = boot_cel_session(execution, "off");
        let mut x2 = boot_cel_session(execution, "2x");
        let mut x4 = boot_cel_session(execution, "4x");

        let mut last_off = None;
        let mut last_x2 = None;
        let mut last_x4 = None;
        for field in 0..3 {
            let f_off = run_captured(&mut off);
            let f_x2 = run_captured(&mut x2);
            let f_x4 = run_captured(&mut x4);

            // Canonical machine hash, VID2/AUD1 digests, retained picture, and
            // serialized state are bit-identical across off, 2x, and 4x.
            assert_eq!(f_x2.hash, f_off.hash, "{execution:?} 2x field {field}");
            assert_eq!(f_x4.hash, f_off.hash, "{execution:?} 4x field {field}");
            assert_eq!(
                f_x2.digests, f_off.digests,
                "{execution:?} 2x field {field}"
            );
            assert_eq!(
                f_x4.digests, f_off.digests,
                "{execution:?} 4x field {field}"
            );
            assert_eq!(
                f_x2.canonical_pixels, f_off.canonical_pixels,
                "{execution:?} 2x canonical field {field}"
            );
            assert_eq!(
                f_x4.canonical_pixels, f_off.canonical_pixels,
                "{execution:?} 4x canonical field {field}"
            );
            assert_eq!((f_off.width, f_off.height), (640, 240));
            assert_eq!((f_x2.width, f_x2.height), (640, 480));
            assert_eq!((f_x4.width, f_x4.height), (1280, 960));

            last_off = Some(f_off);
            last_x2 = Some(f_x2);
            last_x4 = Some(f_x4);
        }

        // Savestate bytes contain zero enhancement state.
        let bytes_off = off.save_bytes(StateContext::SameBinary).unwrap();
        let bytes_x2 = x2.save_bytes(StateContext::SameBinary).unwrap();
        let bytes_x4 = x4.save_bytes(StateContext::SameBinary).unwrap();
        assert_eq!(bytes_x2, bytes_off, "{execution:?} 2x savestate");
        assert_eq!(bytes_x4, bytes_off, "{execution:?} 4x savestate");

        assert_subdot_edges(&last_off.unwrap(), &last_x2.unwrap(), &last_x4.unwrap());
    }
}

fn assert_subdot_edges(f_off: &CapturedFrame, f_x2: &CapturedFrame, f_x4: &CapturedFrame) {
    // Native picture: dot (10, 5) and dot (11, 4) are blue; dot (11, 5) and
    // witness dot (20, 4) are red.
    assert_eq!(f_off.pixel(20, 5), BLUE);
    assert_eq!(f_off.pixel(21, 5), BLUE);
    assert_eq!(f_off.pixel(22, 5), RED);
    assert_eq!(f_off.pixel(22, 4), BLUE);
    assert_eq!(f_off.pixel(40, 4), RED);

    // 2x (640x480):
    // - Horizontal sub-dot edge on dot (10, 5): left half BLUE, right half RED.
    assert_eq!(f_x2.pixel(20, 10), BLUE);
    assert_eq!(f_x2.pixel(21, 10), RED);
    assert_eq!(f_x2.pixel(20, 11), BLUE);
    assert_eq!(f_x2.pixel(21, 11), RED);
    // - Vertical sub-dot edge on dot (11, 4): top half BLUE, bottom half RED.
    assert_eq!(f_x2.pixel(22, 8), BLUE);
    assert_eq!(f_x2.pixel(23, 8), BLUE);
    assert_eq!(f_x2.pixel(22, 9), RED);
    assert_eq!(f_x2.pixel(23, 9), RED);
    // - Corner sub-dot on dot (10, 4): only bottom-right quadrant is RED.
    assert_eq!(f_x2.pixel(20, 8), BLUE);
    assert_eq!(f_x2.pixel(21, 8), BLUE);
    assert_eq!(f_x2.pixel(20, 9), BLUE);
    assert_eq!(f_x2.pixel(21, 9), RED);

    // 4x (1280x960):
    // - Horizontal edge on dot (10, 5): columns 40..42 BLUE, 42..44 RED.
    for row in 20..24 {
        assert_eq!(f_x4.pixel(40, row), BLUE);
        assert_eq!(f_x4.pixel(41, row), BLUE);
        assert_eq!(f_x4.pixel(42, row), RED);
        assert_eq!(f_x4.pixel(43, row), RED);
    }
    // - Vertical edge on dot (11, 4): rows 16..18 BLUE, 18..20 RED.
    for col in 44..48 {
        assert_eq!(f_x4.pixel(col, 16), BLUE);
        assert_eq!(f_x4.pixel(col, 17), BLUE);
        assert_eq!(f_x4.pixel(col, 18), RED);
        assert_eq!(f_x4.pixel(col, 19), RED);
    }
}

#[test]
fn cel_canvas_is_forgotten_on_state_load_checkpoint_and_rewind() {
    let mut session = boot_cel_session(TdoExecutionProfile::Exact, "2x");
    assert!(session.configure_rewind(24 * 1024 * 1024, 4));

    for _ in 0..3 {
        let _ = run_captured(&mut session);
        let _ = session.capture_rewind().unwrap();
    }
    assert!(
        session
            .cel_enhance
            .as_deref()
            .is_some_and(|cel| cel.surface_count() > 0)
    );

    let saved = session.save_bytes(StateContext::SameBinary).unwrap();
    let mut checkpoint = session.checkpoint().unwrap();

    // State load forgets the shadow canvas; the spinning ROM draws no new CEL,
    // so the next field falls back cleanly to the enlarged native picture.
    session
        .load_bytes(StateContext::SameBinary, &saved)
        .unwrap();
    assert_eq!(session.cel_enhance.as_deref().unwrap().surface_count(), 0);
    let after_load = run_captured(&mut session);
    assert_eq!((after_load.width, after_load.height), (640, 480));
    assert_eq!(after_load.pixel(20, 10), BLUE);
    assert_eq!(after_load.pixel(21, 10), BLUE);

    // Checkpoint restore forgets the canvas as well.
    session.restore_checkpoint(&mut checkpoint).unwrap();
    assert_eq!(session.cel_enhance.as_deref().unwrap().surface_count(), 0);

    // Rewind also forgets the canvas.
    let mut rewound = boot_cel_session(TdoExecutionProfile::Exact, "2x");
    assert!(rewound.configure_rewind(24 * 1024 * 1024, 4));
    for _ in 0..3 {
        let _ = run_captured(&mut rewound);
        let _ = rewound.capture_rewind().unwrap();
    }
    assert!(rewound.cel_enhance.as_deref().unwrap().surface_count() > 0);
    rewound.rewind(1).unwrap();
    assert_eq!(rewound.cel_enhance.as_deref().unwrap().surface_count(), 0);
    let after_rewind = run_captured(&mut rewound);
    assert_eq!(after_rewind.pixel(20, 10), BLUE);
    assert_eq!(after_rewind.pixel(21, 10), BLUE);
}

#[test]
fn live_option_switch_changes_output_without_restart_and_works_with_profiling() {
    static SCHEDULER_SCOPES: AtomicUsize = AtomicUsize::new(0);

    let mut plain = boot_cel_session(TdoExecutionProfile::Exact, "2x");
    let mut profiled = boot_cel_session(TdoExecutionProfile::Exact, "2x");
    profiled.set_profiling(Some(crate::profile::Callbacks {
        enter: |stage| {
            if stage == crate::profile::Stage::Scheduler {
                SCHEDULER_SCOPES.fetch_add(1, Ordering::Relaxed);
            }
        },
        exit: |_| {},
        work: |_, _| {},
        sampling: None,
        inclusive_regions: false,
    }));

    for _ in 0..3 {
        let a = run_captured(&mut plain);
        let b = run_captured(&mut profiled);
        assert_eq!(a.hash, b.hash);
        assert_eq!(a.digests, b.digests);
        assert_eq!(a.pixels, b.pixels);
    }
    assert!(SCHEDULER_SCOPES.load(Ordering::Relaxed) > 0);

    // Switching 2x -> 4x -> off takes effect on the next whole field without restart.
    set_cel_resolution(&mut plain, "4x").unwrap();
    let f4 = run_captured(&mut plain);
    assert_eq!((f4.width, f4.height), (1280, 960));

    set_cel_resolution(&mut plain, "off").unwrap();
    let f1 = run_captured(&mut plain);
    assert_eq!((f1.width, f1.height), (640, 240));
    assert!(plain.cel_enhance.is_none());
}

#[test]
fn speculative_replay_and_hidden_fields_run_native_without_tapping() {
    let mut session = boot_cel_session(TdoExecutionProfile::Exact, "2x");
    for _ in 0..3 {
        let _ = run_captured(&mut session);
    }
    let surfaces_before = session.cel_enhance.as_deref().unwrap().surface_count();
    assert!(surfaces_before > 0);

    // Caller-driven Speculative phase stays native and leaves the retained canvas untouched.
    let mut audio = Output::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut IgnoreEffects,
    };
    assert_eq!(
        session.run_frame(
            RunControl {
                video: true,
                audio: true,
                audio_never_needed: false,
                phase: ExecutionPhase::Speculative,
            },
            &mut out,
        ),
        RunOutcome::FrameDone,
    );
    let VideoOut::Software(spec_frame) = out.video else {
        panic!("expected speculative software frame");
    };
    assert_eq!((spec_frame.width, spec_frame.height), (640, 240));
    assert_eq!(
        session.cel_enhance.as_deref().unwrap().surface_count(),
        surfaces_before
    );

    // Caller-driven Replay phase stays native and forgets the shadow canvas.
    let mut audio = Output::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut IgnoreEffects,
    };
    assert_eq!(
        session.run_frame(
            RunControl {
                video: true,
                audio: true,
                audio_never_needed: false,
                phase: ExecutionPhase::Replay,
            },
            &mut out,
        ),
        RunOutcome::FrameDone,
    );
    let VideoOut::Software(replay_frame) = out.video else {
        panic!("expected replay software frame");
    };
    assert_eq!((replay_frame.width, replay_frame.height), (640, 240));
    assert_eq!(session.cel_enhance.as_deref().unwrap().surface_count(), 0);

    // Hidden field (video: false) skips tapping and drops any shadow surfaces.
    let mut hidden = boot_cel_session(TdoExecutionProfile::Exact, "2x");
    for _ in 0..3 {
        let _ = run_captured(&mut hidden);
    }
    assert!(hidden.cel_enhance.as_deref().unwrap().surface_count() > 0);
    let mut audio = Output::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut IgnoreEffects,
    };
    assert_eq!(
        hidden.run_frame(
            RunControl {
                video: false,
                audio: true,
                audio_never_needed: false,
                phase: ExecutionPhase::Retained,
            },
            &mut out,
        ),
        RunOutcome::FrameDone,
    );
    assert!(matches!(out.video, VideoOut::None));
    assert_eq!(hidden.cel_enhance.as_deref().unwrap().surface_count(), 0);
}
