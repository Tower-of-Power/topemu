// SPDX-License-Identifier: MPL-2.0
extern crate std;

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;

use top_bus::{
    Apply, Event, Flow, Observer, ProbeEvent, Reservation,
    av::{FieldWriter, PixelCode, SourceLine, SourceSpan},
};
use top_sm83::{BusEvent, Idu, Kind};
use top_state::StateError;
use top_time::{GbTimebase, Time};

use super::*;
use crate::{
    Inspect, Play, Rewind, RuleMatch, RunOutcome, StopSite, SubmitError, System, TableKind,
};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const FIELD: u64 = GbTimebase::FIELD;
const LINE: u64 = GbTimebase::LINE;
const M_CYCLE: u64 = 16;

#[test]
fn output_wrappers_forward_views() {
    top_bus::av::assert_forwards_views(|sink, produce| produce(&mut StandaloneOutput(sink)));
    top_bus::av::assert_forwards_views(|sink, produce| {
        produce(&mut PixelBatcher::new(&mut StandaloneOutput(sink)));
    });
}

/// Minimal project-authored 256-byte boot stub matching `testroms/gb/boot_stub.asm`.
/// Contains zero vendor or Nintendo logo bytes.
fn make_boot_stub(boot_a: u8) -> Box<[u8]> {
    let mut rom = vec![0x00_u8; MONO_BOOT_LEN];
    let code: &[u8] = &[
        0x31, 0xfe, 0xff, // ld sp, $fffe
        0x3e, 0xfc, // ld a, $fc
        0xe0, 0x47, // ldh [$ff47], a
        0x3e, 0x91, // ld a, $91
        0xe0, 0x40, // ldh [$ff40], a
        0x3e, 0x01, // ld a, $01
        0xe0, 0x0f, // ldh [$ff0f], a
        0x21, 0x4d, 0x01, // ld hl, $014d
        0x7e, // ld a, [hl]
        0xb7, // or a
        0x28, 0x04, // jr z, +4
        0x1e, 0xb0, // ld e, $b0
        0x18, 0x02, // jr +2
        0x1e, 0x80, // ld e, $80
        0x16, boot_a, // ld d, BOOT_A
        0xd5,   // push de
        0xf1,   // pop af
        0x01, 0x13, 0x00, // ld bc, $0013
        0x11, 0xd8, 0x00, // ld de, $00d8
        0x21, 0x4d, 0x01, // ld hl, $014d
    ];
    rom[..code.len()].copy_from_slice(code);
    // Final two bytes at $00FE..=$00FF: `ldh [$ff50], a`.
    rom[0xfe] = 0xe0;
    rom[0xff] = 0x50;
    rom.into_boxed_slice()
}

/// Build a 32 KiB synthetic ROM placing `code` at `$0100`. Zero copyrighted bytes.
fn make_rom(code: &[u8], cart_type: u8, ram_code: u8, header_checksum: u8) -> Box<[u8]> {
    let mut rom = vec![0x00_u8; 0x8000];
    rom[0x0147] = cart_type;
    rom[0x0148] = 0x00;
    rom[0x0149] = ram_code;
    rom[0x014d] = header_checksum;
    if !code.is_empty() {
        // Place code at $0150 and put `jp $0150` at $0100 unless code is tiny (<= 4 bytes).
        if code.len() <= 4 {
            rom[0x0100..0x0100 + code.len()].copy_from_slice(code);
        } else {
            rom[0x0100] = 0xc3; // jp $0150
            rom[0x0101] = 0x50;
            rom[0x0102] = 0x01;
            rom[0x0150..0x0150 + code.len()].copy_from_slice(code);
        }
    }
    rom.into_boxed_slice()
}

fn boot_dmg(code: &[u8]) -> System<Gb> {
    System::gb_power_on(
        GbConfig::dmg_handover(),
        make_rom(code, 0x00, 0x00, 0x01),
        None,
        INSTANCE,
    )
    .unwrap()
}

fn run_to(sys: &mut System<Gb>, edge: u64) {
    let target = Time::gb(edge);
    let mut slot = sys.slot();
    assert_eq!(
        sys.run_until(&mut Play, target, &mut slot),
        RunOutcome::Reached(target)
    );
}

fn hash_state(sys: &mut System<Gb>) -> u64 {
    let (mut scratch, mut cache) = sys.hash_tools();
    sys.state_hash(&mut scratch, &mut cache).unwrap()
}

fn encode_positional(sys: &System<Gb>) -> Vec<u8> {
    let mut out = vec![0u8; sys.gb_positional_len()];
    sys.gb_encode(&mut out, &mut sys.state_scratch()).unwrap();
    out
}

fn run_frame_with_video(
    sys: &mut System<Gb>,
    horizon: u64,
) -> (
    GbFrameRun<core::convert::Infallible>,
    Option<u64>,
    Vec<PixelCode>,
) {
    let start = sys.gb_video_start();
    let mut lines = vec![SourceLine::default(); 256];
    let mut spans = vec![SourceSpan::default(); 2048];
    let mut codes = vec![PixelCode(0); 32_768];
    let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    let mut rec = sys.slot();
    let mut eq = sys.slot();
    let mut ws = GbFrameWorkspace {
        recovery: &mut rec,
        equality: &mut eq,
    };
    let result = sys.gb_run_frame_video(&mut Play, Time::gb(horizon), &mut ws, &mut writer);
    let field = start.finish(sys, writer);
    let digest = field.digest();
    let emitted = field.codes.to_vec();
    (result, digest, emitted)
}

#[derive(Default, Debug, Eq, PartialEq)]
struct GbTrace {
    cycles: Vec<Event>,
    probes: Vec<(ProbeEvent, bool)>,
    grants: Vec<Reservation>,
    stop_at: Option<u64>,
}

impl Observer for GbTrace {
    type Reason = Vec<RuleMatch<&'static str>>;
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, event: &Event) {
        self.cycles.push(*event);
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn reserve(&mut self, _: u16, reservation: &Reservation) {
        self.grants.push(*reservation);
    }

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        self.probes.push((*event, resumed));
        match event {
            ProbeEvent::Insn { at, .. } | ProbeEvent::Before { at, .. }
                if Some(*at) == self.stop_at && !resumed =>
            {
                Flow::Stop(vec![RuleMatch {
                    rule_id: 1,
                    reason: "bp",
                }])
            }
            _ => Flow::Continue,
        }
    }
}

impl Rewind for GbTrace {
    type Mark = [usize; 3];

    fn mark(&mut self) -> Self::Mark {
        [self.cycles.len(), self.probes.len(), self.grants.len()]
    }

    fn rewind(&mut self, &[c, p, g]: &Self::Mark) {
        self.cycles.truncate(c);
        self.probes.truncate(p);
        self.grants.truncate(g);
    }
}

// ===========================================================================
// 1. All 6 ADR-0025 `gb_cut_*` frame-cut gates
// ===========================================================================

#[test]
fn gb_cut_on_to_off() {
    // Wait a few scanlines with LCD on (emitting visible pixels), then disable LCD (LCDC=0)
    // well before line 144 and spin forever.
    // Loop: 2000 iterations (~8000 M = 128,000 ticks ~ 70 lines), then `xor a; ldh [$40], a; jr -2`.
    let code: &[u8] = &[
        0x01, 0x00, 0x04, // ld bc, $0400 (1024 iterations * 6M = 98,304 ticks ~ 53 lines)
        0x0b, // dec bc
        0x78, // ld a, b
        0xb1, // or c
        0x20, 0xfb, // jr nz, -5
        0xaf, // xor a
        0xe0, 0x40, // ldh [$ff40], a  (LCD off!)
        0x18, 0xfe, // jr -2
    ];
    let mut sys = boot_dmg(code);
    let (r0, d0, codes0) = run_frame_with_video(&mut sys, FIELD * 2);
    // Frame 0 disabled LCD before line 144, so synthetic candidate `off_at + FIELD > FIELD`,
    // forcing a hard Ceiling cut at `D = 280_896` with earlier visible pixels retained and a blank marker.
    assert_eq!(r0.outcome, RunOutcome::Reached(Time::gb(FIELD)));
    let b0 = r0.boundary.expect("ceiling boundary");
    assert_eq!(b0.at, FIELD);
    assert_eq!(b0.reason, GbCutReason::Ceiling);
    assert!(b0.blanked);
    assert!(!b0.aligned);
    assert!(d0.is_some());
    assert!(codes0.iter().any(|&c| c != GB_PIXEL_BLANK));
    assert_eq!(codes0.last().copied(), Some(GB_PIXEL_BLANK));

    let off_at = sys.gb_board().lcd_off_at.expect("recorded off anchor");
    assert!(off_at > 0 && off_at < FIELD);

    // Frame 1 stays off and cuts at the off-grid synthetic anchor `off_at + FIELD`.
    let (r1, d1, codes1) = run_frame_with_video(&mut sys, off_at + FIELD * 2);
    let b1 = r1.boundary.expect("synthetic boundary 1");
    assert_eq!(b1.at, off_at + FIELD);
    assert_eq!(b1.reason, GbCutReason::SyntheticBlank);
    assert!(b1.blanked);
    assert!(!b1.aligned);
    assert!(d1.is_some());
    assert!(codes1.iter().all(|&c| c == GB_PIXEL_BLANK));

    // Frame 2 keeps the same off-grid origin `off_at + 2 * FIELD`.
    let (r2, _, codes2) = run_frame_with_video(&mut sys, off_at + FIELD * 3);
    let b2 = r2.boundary.expect("synthetic boundary 2");
    assert_eq!(b2.at, off_at + 2 * FIELD);
    assert_eq!(b2.reason, GbCutReason::SyntheticBlank);
    assert!(codes2.iter().all(|&c| c == GB_PIXEL_BLANK));
}

#[test]
fn gb_cut_off_to_on() {
    // Turn LCD off immediately, wait ~300,000 ticks (past Frame 0 ceiling at 280,896,
    // before Frame 1 synthetic edge at off_at + 280,896? Wait: off_at is tiny (~144 ticks),
    // so wait ~100,000 ticks after off_at? No: put off_at near 100,000 ticks so Frame 0 hits
    // ceiling at 280,896, then re-enable LCD at ~290,000 ticks (before synthetic 380,896)!).
    let code: &[u8] = &[
        // Wait ~114,800 ticks (~63 lines), then turn LCD off.
        0x01, 0x00, 0x04, // ld bc, $0400 (1024 * 112 = 114,688 ticks; synthetic edge ~395.7k)
        0x0b, 0x78, 0xb1, 0x20, 0xfb, 0xaf, 0xe0, 0x40, // LCD off
        // Wait ~175,616 ticks (total ~290.4k: past 280,896 ceiling, before ~395.7k synthetic,
        // and early enough that restarted line 144 lands at ~553k < 561,792 = 2 * FIELD).
        0x01, 0x20, 0x06, // ld bc, $0620
        0x0b, 0x78, 0xb1, 0x20, 0xfb, // Turn LCD back on!
        0x3e, 0x91, 0xe0, 0x40, // LCD on (~290.4k ticks -> line 144 at ~553k < 561,792)
        0x18, 0xfe, // spin forever
    ];
    let mut sys = boot_dmg(code);

    // Frame 0 hits ceiling at 280,896.
    let (r0, _, _) = run_frame_with_video(&mut sys, FIELD * 2);
    assert_eq!(r0.boundary.unwrap().reason, GbCutReason::Ceiling);
    assert_eq!(sys.cut(), Time::gb(FIELD));

    // Frame 1 re-enables LCD before the synthetic edge (~379k), cancels it,
    // and cuts at the restarted physical line-144 VBlank as RealVBlankSuppressed (`LcdBlanked`).
    let (r1, d1, codes1) = run_frame_with_video(&mut sys, FIELD * 3);
    let b1 = r1.boundary.expect("suppressed real vblank");
    assert_eq!(b1.reason, GbCutReason::RealVBlankSuppressed);
    assert!(b1.blanked);
    assert!(b1.at < FIELD * 2);
    assert!(d1.is_some());
    // All emitted pixels of the suppressed restarted picture are GB_PIXEL_BLANK.
    assert!(codes1.iter().all(|&c| c == GB_PIXEL_BLANK));
    // Guest VBlank IRQ at the cut must remain pending until the next frame starts!
    assert_eq!(sys.gb_ppu().line, 144);
    assert_eq!(sys.gb_ppu().dot, 0);

    // Frame 2 starts by servicing the pending VBlank at line 144 (raising IF.0)
    // and produces a normal drawn frame (`RealVBlank`, not blanked).
    let (r2, d2, codes2) = run_frame_with_video(&mut sys, b1.at + FIELD * 2);
    let b2 = r2.boundary.expect("normal real vblank");
    assert_eq!(b2.reason, GbCutReason::RealVBlank);
    assert!(!b2.blanked);
    assert!(b2.aligned);
    assert_eq!(b2.at, b1.at + FIELD);
    assert!(d2.is_some());
    assert!(codes2.iter().any(|&c| c != GB_PIXEL_BLANK));
    assert_ne!(d1, d2);
}

#[test]
fn gb_cut_repeated_lcdc() {
    // Rapidly toggle LCDC.7 off and on in a tight loop across many deadlines.
    let code: &[u8] = &[
        0xaf, 0xe0, 0x40, // LCD off
        0x06, 0x40, 0x05, 0x20, 0xfd, // brief delay
        0x3e, 0x91, 0xe0, 0x40, // LCD on
        0x06, 0x80, 0x05, 0x20, 0xfd, // brief delay
        0x18, 0xee, // repeat forever
    ];
    let mut sys = boot_dmg(code);
    let mut rec = sys.slot();
    let mut eq = sys.slot();
    for _ in 0..8 {
        let f_start = sys.cut().edge;
        let mut ws = GbFrameWorkspace {
            recovery: &mut rec,
            equality: &mut eq,
        };
        let res = sys.gb_run_frame_bounded(&mut Play, Time::gb(f_start + FIELD * 2), &mut ws);
        let b = res.boundary.expect("bounded cut must fire");
        assert!(b.at > f_start, "cut must advance strictly past F");
        assert!(
            b.at <= f_start + FIELD,
            "every logical frame must be bounded by F + 280,896"
        );
    }
}

#[test]
fn gb_cut_deadline_ties() {
    // 1. Real beats Ceiling: after a RealVBlank cut, the next physical VBlank lands
    //    at exact `F + 280_896 == D`. Priority rule 1 requires RealVBlank to win over Ceiling.
    //    Clear boot IF.0 first so we can also assert VBlank IF.0 stays pending across the cut.
    let clear_and_spin: &[u8] = &[0xaf, 0xe0, 0x0f, 0x18, 0xfe];
    let mut sys = boot_dmg(clear_and_spin);
    let (r0, _, _) = run_frame_with_video(&mut sys, FIELD * 2);
    let b0 = r0.boundary.unwrap();
    assert_eq!(b0.reason, GbCutReason::RealVBlank);
    assert_eq!(
        sys.gb_board().if_reg & 0x01,
        0,
        "VBlank IF.0 must remain pending before the exclusive line-144 cut"
    );

    let (r1, _, _) = run_frame_with_video(&mut sys, b0.at + FIELD * 2);
    let b1 = r1.boundary.unwrap();
    assert_eq!(b1.at, b0.at + FIELD);
    assert_eq!(b1.reason, GbCutReason::RealVBlank);
    assert!(b1.aligned);
    assert_ne!(
        sys.gb_board().if_reg & 0x01,
        0,
        "VBlank IF.0 must be raised once execution enters line 144"
    );

    // Queue a host button press stamped AT the exact next real VBlank cut `b1.at + FIELD`.
    let tie_at = Time::gb(b1.at + FIELD);
    sys.gb_submit_input(tie_at, GbInput::Buttons(gb_buttons::A))
        .unwrap();
    let (r2, _, _) = run_frame_with_video(&mut sys, tie_at.edge + FIELD);
    assert_eq!(r2.boundary.unwrap().at, tie_at.edge);
    assert_eq!(r2.boundary.unwrap().reason, GbCutReason::RealVBlank);
    // Input stamped AT `tie_at` must STILL be pending (not applied before the exclusive cut)!
    assert_eq!(sys.gb_joypad().pressed, 0x00);

    // Advancing 16 ticks past `tie_at` applies the pending host input.
    run_to(&mut sys, tie_at.edge + M_CYCLE);
    assert_eq!(sys.gb_joypad().pressed, gb_buttons::A);

    // 2. Synthetic beats Ceiling: on cold boot with LCD off at `t = 0`, `off_at + FIELD == D`.
    let spin: &[u8] = &[0x18, 0xfe];
    let mut cold = System::gb_power_on(
        GbConfig {
            profile: GbProfile::DmgB,
            seed: 42,
            boot: BootSource::TestStub(vec![0x00; MONO_BOOT_LEN].into_boxed_slice()),
        },
        make_rom(spin, 0x00, 0x00, 0x01),
        None,
        INSTANCE,
    )
    .unwrap();
    let (rc, _, _) = run_frame_with_video(&mut cold, FIELD * 2);
    let bc = rc.boundary.unwrap();
    assert_eq!(bc.at, FIELD);
    assert_eq!(bc.reason, GbCutReason::SyntheticBlank);
}

#[test]
fn gb_cut_split_prefix() {
    let spin: &[u8] = &[0x18, 0xfe];
    // Reference unbroken frame 0.
    let mut unbroken = boot_dmg(spin);
    let (r_ref, d_ref, codes_ref) = run_frame_with_video(&mut unbroken, FIELD * 2);
    let cut = r_ref.boundary.unwrap().at;
    let h_ref = hash_state(&mut unbroken);

    // Split mid-line, at `cut - 1`, and then finish to `cut`.
    let mut split = boot_dmg(spin);
    let start = split.gb_video_start();
    let mut lines = vec![SourceLine::default(); 256];
    let mut spans = vec![SourceSpan::default(); 2048];
    let mut codes = vec![PixelCode(0); 32_768];
    let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);

    assert_eq!(
        split.gb_run_until_video(&mut Play, Time::gb(10 * LINE + 333), &mut writer),
        RunOutcome::Reached(Time::gb(10 * LINE + 333))
    );
    assert_eq!(
        split.gb_run_until_video(&mut Play, Time::gb(cut - 1), &mut writer),
        RunOutcome::Reached(Time::gb(cut - 1))
    );
    assert!(split.gb_last_frame_boundary().is_none());

    let mut rec = split.slot();
    let mut eq = split.slot();
    let mut ws = GbFrameWorkspace {
        recovery: &mut rec,
        equality: &mut eq,
    };
    let r_split = split.gb_run_frame_video(&mut Play, Time::gb(FIELD * 2), &mut ws, &mut writer);
    let f_split = start.finish(&split, writer);
    assert_eq!(r_split.boundary, r_ref.boundary);
    assert_eq!(f_split.digest(), d_ref);
    assert_eq!(f_split.codes, codes_ref.as_slice());
    assert_eq!(hash_state(&mut split), h_ref);

    // Also advance both to `cut + 1` and verify identical post-cut transition.
    run_to(&mut unbroken, cut + 1);
    run_to(&mut split, cut + 1);
    assert_eq!(hash_state(&mut unbroken), hash_state(&mut split));
}

#[test]
fn gb_cut_split_prefix_debugger_stop() {
    let spin: &[u8] = &[0x18, 0xfe];
    let mut unbroken = boot_dmg(spin);
    let (r_ref, d_ref, _) = run_frame_with_video(&mut unbroken, FIELD * 2);
    let cut = r_ref.boundary.unwrap().at;
    let h_ref = hash_state(&mut unbroken);

    // Debugger stop mid-frame followed by frame step (`StopSite::FieldEnd`).
    let mut dbg = boot_dmg(spin);
    let dbg_start = dbg.gb_video_start();
    let mut d_lines = vec![SourceLine::default(); 256];
    let mut d_spans = vec![SourceSpan::default(); 2048];
    let mut d_codes = vec![PixelCode(0); 32_768];
    let mut d_writer = FieldWriter::new(&mut d_lines, &mut d_spans, &mut d_codes);
    let mut trace = Inspect::trace(
        GbTrace {
            stop_at: Some(6 * M_CYCLE),
            ..GbTrace::default()
        },
        TableKind::Exact,
    );
    trace.stopping = true;
    let mut recovery_slot = dbg.slot();
    let mut equality_slot = dbg.slot();
    {
        let mut ws = GbFrameWorkspace {
            recovery: &mut recovery_slot,
            equality: &mut equality_slot,
        };
        let stopped = dbg.gb_run_frame_stoppable(
            &mut trace,
            Time::gb(FIELD * 2),
            &mut ws,
            Some(RuleMatch {
                rule_id: 99,
                reason: "frame",
            }),
            Some(&mut d_writer),
        );
        assert!(
            matches!(stopped.outcome, RunOutcome::Stopped { cut: t, .. } if t == Time::gb(6 * M_CYCLE))
        );
        assert!(stopped.boundary.is_none());
    }
    trace.obs.stop_at = None;
    {
        let mut ws = GbFrameWorkspace {
            recovery: &mut recovery_slot,
            equality: &mut equality_slot,
        };
        let step_end = dbg.gb_run_frame_stoppable(
            &mut trace,
            Time::gb(FIELD * 2),
            &mut ws,
            Some(RuleMatch {
                rule_id: 99,
                reason: "frame",
            }),
            Some(&mut d_writer),
        );
        assert_eq!(step_end.boundary, r_ref.boundary);
        match step_end.outcome {
            RunOutcome::Stopped { cut: t, stops } => {
                assert_eq!(t, Time::gb(cut));
                assert!(stops.iter().any(|s| s.site == StopSite::FieldEnd));
            }
            other => panic!("expected FieldEnd stop, got {other:?}"),
        }
    }
    let d_field = dbg_start.finish(&dbg, d_writer);
    assert_eq!(d_field.digest(), d_ref);
    assert_eq!(hash_state(&mut dbg), h_ref);
}

#[test]
fn gb_cut_restored_prefix() {
    let spin: &[u8] = &[0x18, 0xfe];
    let mut straight = boot_dmg(spin);
    let (r0, d0, _) = run_frame_with_video(&mut straight, FIELD * 2);
    let cut0 = r0.boundary.unwrap().at;
    let (r1, d1, _) = run_frame_with_video(&mut straight, cut0 + FIELD * 2);
    let h_straight = hash_state(&mut straight);

    // Run halfway through frame 0, save Positional + File, restore into fresh machine,
    // finish frame 0, save/restore AT cut0 with pending VBlank, then run frame 1.
    let mut part = boot_dmg(spin);
    let mid = cut0 / 2 + 7;
    let start0 = part.gb_video_start();
    let mut lines = vec![SourceLine::default(); 256];
    let mut spans = vec![SourceSpan::default(); 2048];
    let mut codes = vec![PixelCode(0); 32_768];
    let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    part.gb_run_until_video(&mut Play, Time::gb(mid), &mut writer);

    let pos_mid = encode_positional(&part);
    let mut restored = boot_dmg(spin);
    restored
        .gb_decode(&pos_mid, &mut restored.state_scratch())
        .unwrap();

    let mut rec = restored.slot();
    let mut eq = restored.slot();
    let mut ws = GbFrameWorkspace {
        recovery: &mut rec,
        equality: &mut eq,
    };
    let rr0 = restored.gb_run_frame_video(&mut Play, Time::gb(FIELD * 2), &mut ws, &mut writer);
    let f0 = start0.finish(&restored, writer);
    assert_eq!(rr0.boundary, r0.boundary);
    assert_eq!(f0.digest(), d0);

    // Save/restore via File format AT the exact cut0 with pending line-144 VBlank transition.
    let mut tools = restored.gb_file_tools().unwrap();
    let mut file_buf = vec![0u8; tools.size_bound()];
    let used = restored.gb_save_file(&mut file_buf, &mut tools).unwrap();

    let mut restored2 = boot_dmg(spin);
    let mut tools2 = restored2.gb_file_tools().unwrap();
    restored2
        .gb_load_file(&file_buf[..used], &mut tools2)
        .unwrap();
    let (rr1, rd1, _) = run_frame_with_video(&mut restored2, cut0 + FIELD * 2);
    assert_eq!(rr1.boundary, r1.boundary);
    assert_eq!(rd1, d1);
    assert_eq!(hash_state(&mut restored2), h_straight);
}

// ===========================================================================
// 2. DMG0, DMG-B and MGB boot handover, overlay and reset acceptance
// ===========================================================================

#[test]
fn dmg_and_mgb_deterministic_handover_registers_and_io() {
    for (profile, hdr_chk, exp_a, exp_f, exp_div_hi, exp_ly, exp_stat) in [
        (GbProfile::Dmg0, 0x01, 0x01, 0x00, 0x18, 0x91, 0x81),
        (GbProfile::DmgB, 0x00, 0x01, 0x80, 0xab, 0x00, 0x85),
        (GbProfile::DmgB, 0x42, 0x01, 0xb0, 0xab, 0x00, 0x85),
        (GbProfile::Mgb, 0x00, 0xff, 0x80, 0xab, 0x00, 0x85),
        (GbProfile::Mgb, 0x42, 0xff, 0xb0, 0xab, 0x00, 0x85),
    ] {
        let sys = System::gb_power_on(
            GbConfig {
                profile,
                seed: 7,
                boot: BootSource::DeterministicHandover,
            },
            make_rom(&[0x18, 0xfe], 0x00, 0x00, hdr_chk),
            None,
            INSTANCE,
        )
        .unwrap();
        let r = sys.gb_registers();
        assert_eq!((r.a, r.f, r.sp, r.pc), (exp_a, exp_f, 0xfffe, 0x0100));
        assert_eq!(sys.gb_peek(0xff00), 0xcf);
        assert_eq!(sys.gb_peek(0xff02), 0x7e);
        assert_eq!(sys.gb_peek(0xff04), exp_div_hi);
        assert_eq!(sys.gb_peek(0xff07), 0xf8);
        assert_eq!(sys.gb_peek(0xff0f), 0xe1);
        assert_eq!(sys.gb_peek(0xff26), 0xf1);
        assert_eq!(sys.gb_peek(0xff40), 0x91);
        assert_eq!(sys.gb_peek(0xff41), exp_stat);
        assert_eq!(sys.gb_peek(0xff44), exp_ly);
        assert_eq!(sys.gb_peek(0xff46), 0xff);
        assert_eq!(sys.gb_peek(0xff47), 0xfc);
        assert_eq!(sys.gb_peek(0xff50), 0xff);
        assert_eq!(sys.gb_peek(0xffff), 0x00);
    }
}

#[test]
fn dmg_and_mgb_boot_stub_overlay_and_ff50_handover() {
    // Cartridge at $0100: try writing $00 to $FF50 (must NOT remap overlay!), then spin.
    let cart_code: &[u8] = &[0xaf, 0xe0, 0x50, 0x18, 0xfe];
    for (profile, boot_a, hdr_chk, exp_f) in [
        (GbProfile::DmgB, 0x01_u8, 0x00_u8, 0x80_u8),
        (GbProfile::DmgB, 0x01_u8, 0x99_u8, 0xb0_u8),
        (GbProfile::Mgb, 0xff_u8, 0x00_u8, 0x80_u8),
        (GbProfile::Mgb, 0xff_u8, 0x99_u8, 0xb0_u8),
    ] {
        let mut rom = make_rom(cart_code, 0x00, 0x00, hdr_chk);
        rom[0x0000] = 0xaa; // sentinel cartridge byte hidden by boot overlay
        let mut sys = System::gb_power_on(
            GbConfig {
                profile,
                seed: 1234,
                boot: BootSource::TestStub(make_boot_stub(boot_a)),
            },
            rom,
            None,
            INSTANCE,
        )
        .unwrap();

        // Before handover: boot overlay active, $0000 reads boot stub ($31 = ld sp), $FF50 = $FE.
        assert!(sys.gb_board().boot_overlay);
        assert_eq!(sys.gb_peek(0x0000), 0x31);
        assert_eq!(sys.gb_peek(0x014d), hdr_chk);
        assert_eq!(sys.gb_peek(0xff50), 0xfe);

        // Run until PC reaches $0100 (overlay disables via `ldh [$ff50], a` at $00FE).
        let mut tick = 0u64;
        while sys.gb_board().boot_overlay && tick < 20_000 {
            tick += M_CYCLE;
            run_to(&mut sys, tick);
        }
        assert!(!sys.gb_board().boot_overlay);
        assert_eq!(sys.gb_peek(0xff50), 0xff);
        assert_eq!(sys.gb_peek(0x0000), 0xaa); // cartridge now visible at $0000!

        let r = sys.gb_registers();
        assert_eq!(r.pc, 0x0100);
        assert_eq!(r.sp, 0xfffe);
        assert_eq!(r.a, boot_a);
        assert_eq!(r.f, exp_f);
        assert_eq!(
            (r.b, r.c, r.d, r.e, r.h, r.l),
            (0x00, 0x13, 0x00, 0xd8, 0x01, 0x4d)
        );

        // Let cartridge execute `xor a; ldh [$ff50], a`: overlay must remain permanently disabled.
        run_to(&mut sys, tick + 16 * M_CYCLE);
        assert!(!sys.gb_board().boot_overlay);
        assert_eq!(sys.gb_peek(0xff50), 0xff);
    }
}

#[test]
fn mgb_distinct_power_on_ram_and_reset_preserves_durable_sram() {
    let rom_dmg = make_rom(&[0x18, 0xfe], 0x03, 0x02, 0x01); // MBC1 + 8 KiB battery SRAM
    let rom_mgb = rom_dmg.clone();
    let mut save = vec![0x5a_u8; 8192];
    save[0] = 0xde;
    save[1] = 0xad;

    let dmg = System::gb_power_on(
        GbConfig {
            profile: GbProfile::DmgB,
            seed: 0x1234_5678,
            boot: BootSource::DeterministicHandover,
        },
        rom_dmg,
        Some(&save),
        INSTANCE,
    )
    .unwrap();
    let mut mgb = System::gb_power_on(
        GbConfig {
            profile: GbProfile::Mgb,
            seed: 0x1234_5678,
            boot: BootSource::DeterministicHandover,
        },
        rom_mgb,
        Some(&save),
        INSTANCE,
    )
    .unwrap();

    // Distinct MGB vs DMG power-on WRAM and wave RAM distributions for identical seed.
    assert_ne!(dmg.gb_wram(), mgb.gb_wram());
    assert_ne!(dmg.gb_board().wave_ram, mgb.gb_board().wave_ram);
    // Loaded durable SRAM preserved verbatim on power-on.
    assert_eq!(mgb.gb_cart().ram_bytes()[0], 0xde);
    assert_eq!(mgb.gb_cart().ram_bytes()[1], 0xad);

    // Stamped reset preserves durable cart SRAM while resetting CPU/registers.
    mgb.gb_submit_input(Time::gb(4 * M_CYCLE), GbInput::Reset)
        .unwrap();
    run_to(&mut mgb, 8 * M_CYCLE);
    assert_eq!(mgb.gb_cart().ram_bytes()[0], 0xde);
    assert_eq!(mgb.gb_cart().ram_bytes()[1], 0xad);
    assert_eq!(mgb.gb_registers().a, 0xff);
}

#[test]
fn official_boot_rom_resolution_rejects_wrong_length_or_digest() {
    assert_eq!(
        resolve_official(BootRole::Cgb, &[0u8; 2048]),
        Err(BootError::WrongLength {
            expected: COLOR_BOOT_LEN,
            found: 2048,
        })
    );
    assert_eq!(
        resolve_official(BootRole::Dmg, &[0u8; COLOR_BOOT_LEN]),
        Err(BootError::WrongLength {
            expected: MONO_BOOT_LEN,
            found: COLOR_BOOT_LEN,
        })
    );
    assert!(matches!(
        resolve_official(BootRole::Dmg, &[0u8; MONO_BOOT_LEN]),
        Err(BootError::UnknownDigest(_))
    ));
    assert_eq!(
        System::gb_power_on(
            GbConfig {
                profile: GbProfile::Sgb,
                seed: 1,
                boot: BootSource::DeterministicHandover,
            },
            make_rom(&[0x18, 0xfe], 0x00, 0x00, 0x01),
            None,
            INSTANCE,
        )
        .err(),
        Some(GbPowerOnError::UnsupportedProfile(GbProfile::Sgb))
    );
}

// ===========================================================================
// 3. Timer falling-edge detector, reload delay and STOP DIV reset
// ===========================================================================

#[test]
fn timer_falling_edge_taps_and_div_tac_spurious_edges() {
    // Verify all 4 TAC periods (1024, 16, 64, 256 T-cycles).
    for (tac_sel, period_t) in [(0u8, 1024u16), (1, 16), (2, 64), (3, 256)] {
        let mut t = GbTimerState::cold();
        t.tac = 0x04 | tac_sel;
        for _ in 0..period_t {
            let _ = t.tick_t_cycle(false);
        }
        assert_eq!(
            t.tima, 1,
            "TAC {tac_sel} should increment once per {period_t} T"
        );
    }

    // Spurious TIMA increment on DIV write while selected tap bit is high.
    let mut t = GbTimerState::cold();
    t.tac = 0x05; // enabled, tap bit 3 (value >= 8 has bit 3 high)
    t.div_counter = 0x000a;
    t.stage_div_reset();
    let _ = t.tick_t_cycle(false);
    assert_eq!(t.div_counter, 0);
    assert_eq!(t.tima, 1);

    // Spurious TIMA increment when TAC disables timer while old tap bit is high.
    let mut t2 = GbTimerState::cold();
    t2.tac = 0x05;
    t2.div_counter = 0x0008;
    t2.stage_tac_write(0x01); // disable bit 2
    let _ = t2.tick_t_cycle(false);
    assert_eq!(t2.tima, 1);

    // Spurious TIMA increment when TAC switches from high tap to low tap while enabled.
    let mut t3 = GbTimerState::cold();
    t3.tac = 0x05; // bit 3
    t3.div_counter = 0x0008; // bit 3 = 1, bit 5 = 0
    t3.stage_tac_write(0x06); // switch to bit 5 while staying enabled
    let _ = t3.tick_t_cycle(false);
    assert_eq!(t3.tima, 1);
}

#[test]
fn timer_reload_delay_abort_ignore_and_tma_override() {
    // Trigger overflow ($FF -> $00) at tick 0 -> opens 4-T Pending window.
    let make_overflowed = || {
        let mut t = GbTimerState::cold();
        t.tac = 0x05; // bit 3
        t.tma = 0x42;
        t.tima = 0xff;
        t.div_counter = 0x000f;
        let edges = t.tick_t_cycle(false);
        assert!(!edges.tima_irq);
        assert_eq!(t.reload_phase, ReloadPhase::Pending);
        assert_eq!(t.read_tima(), 0x00);
        t
    };

    // Case A: Natural reload after 4 T-cycles loads TMA and raises IF.2.
    let mut a = make_overflowed();
    for _ in 0..3 {
        let e = a.tick_t_cycle(false);
        assert!(!e.tima_irq);
        assert_eq!(a.read_tima(), 0x00);
    }
    let e = a.tick_t_cycle(false);
    assert!(e.tima_irq);
    assert_eq!(a.reload_phase, ReloadPhase::Reloading);
    assert_eq!(a.read_tima(), 0x42);

    // Case B: TIMA write during Pending cancels BOTH reload and IF.2!
    let mut b = make_overflowed();
    let _ = b.tick_t_cycle(false);
    b.write_tima(0x99);
    assert_eq!(b.reload_phase, ReloadPhase::Idle);
    for _ in 0..4 {
        assert!(!b.tick_t_cycle(false).tima_irq);
    }
    assert_eq!(b.read_tima(), 0x99);

    // Case C: TIMA write during Reloading is ignored; TMA write during Reloading overrides TIMA!
    let mut c = make_overflowed();
    for _ in 0..4 {
        let _ = c.tick_t_cycle(false);
    }
    assert_eq!(c.reload_phase, ReloadPhase::Reloading);
    c.write_tima(0x11);
    assert_eq!(c.read_tima(), 0x42); // ignored!
    c.write_tma(0x77);
    assert_eq!(c.read_tima(), 0x77); // TMA override!
    assert_eq!(c.read_tma(), 0x77);
}

#[test]
fn timer_stop_resets_and_holds_div_until_joypad_wake() {
    // Program: enable P1 direction row ($20), execute STOP ($10 $00), then set A=$5A and spin.
    let code: &[u8] = &[
        0x3e, 0x20, 0xe0, 0x00, // ldh [$ff00], a (select directions)
        0x10, 0x00, // stop
        0x3e, 0x5a, // ld a, $5a
        0x18, 0xfe, // jr -2
    ];
    let mut sys = boot_dmg(code);
    run_to(&mut sys, 20 * M_CYCLE);
    assert_eq!(sys.gb_dormant(), Some(Dormant::Stopped));
    assert_eq!(sys.gb_timer().div_counter, 0);
    assert!(sys.gb_timer().stopped);

    // While stopped, DIV remains frozen at 0.
    run_to(&mut sys, 100 * M_CYCLE);
    assert_eq!(sys.gb_dormant(), Some(Dormant::Stopped));
    assert_eq!(sys.gb_timer().div_counter, 0);

    // Pressing Right pulls a selected P1 line low -> wakes STOP and runs `ld a, $5a`!
    sys.gb_submit_input(Time::gb(100 * M_CYCLE), GbInput::Buttons(gb_buttons::RIGHT))
        .unwrap();
    run_to(&mut sys, 120 * M_CYCLE);
    assert_eq!(sys.gb_dormant(), None);
    assert!(!sys.gb_timer().stopped);
    assert!(sys.gb_timer().div_counter > 0);
    assert_eq!(sys.gb_registers().a, 0x5a);
}

// ===========================================================================
// 4. Joypad matrix, IF.4 and DMG vs MGB settling
// ===========================================================================

#[test]
fn joypad_matrix_active_low_if4_and_dmg_vs_mgb_settling() {
    let mut j = GbJoypadState::cold();
    assert_eq!(j.read_p1(), 0xcf);
    assert!(!j.stop_wake());

    // Deselect both rows ($30) -> reads $FF, pressing keys neither triggers IF.4 nor STOP wake.
    assert!(!j.write_p1(0x30, GbProfile::DmgB));
    assert_eq!(j.read_p1(), 0xff);
    assert!(!j.set_buttons(gb_buttons::A | gb_buttons::RIGHT));
    assert_eq!(j.read_p1(), 0xff);
    assert!(!j.stop_wake());

    // Select actions ($10): exposes A (bit 0 low), raises IF.4 once; holding again does not re-trigger.
    assert!(j.write_p1(0x10, GbProfile::DmgB));
    assert_eq!(j.read_p1(), 0xd0 | 0x0e);
    assert!(j.stop_wake());
    assert!(!j.set_buttons(gb_buttons::A | gb_buttons::RIGHT));

    // DMG settling $30 -> $20 is 24 base T-cycles; MGB is 16 base T-cycles.
    assert_eq!(
        GbJoypadState::settling_delay(GbProfile::DmgB, 0x30, 0x20),
        24
    );
    assert_eq!(
        GbJoypadState::settling_delay(GbProfile::Mgb, 0x30, 0x20),
        16
    );
    assert_eq!(
        GbJoypadState::settling_delay(GbProfile::DmgB, 0x20, 0x10),
        12
    );
    assert_eq!(GbJoypadState::settling_delay(GbProfile::Mgb, 0x20, 0x10), 4);
}

// ===========================================================================
// 5. Standalone Serial (SB/SC, DIV-coupled 8192 Hz, $FF shift-in, IF.3)
// ===========================================================================

#[test]
fn serial_internal_div_coupled_ff_shift_if3_and_sc_write_edge() {
    // Program: write $A5 to SB, write $81 to SC (internal clock), spin.
    let code: &[u8] = &[
        0x3e, 0xa5, 0xe0, 0x01, // ldh [$ff01], a
        0x3e, 0x81, 0xe0, 0x02, // ldh [$ff02], a
        0x18, 0xfe,
    ];
    let mut sys = boot_dmg(code);
    // 8 bits at 512 T-cycles/bit = 4096 T-cycles = 16,384 Gb ticks (plus ~100 ticks setup).
    run_to(&mut sys, 20_000);
    assert_eq!(sys.gb_serial().completed_count, 1);
    assert_eq!(sys.gb_serial().last_completed_tx, 0xa5);
    // Disconnected port shifts in $FF.
    assert_eq!(sys.gb_serial().read_sb(), 0xff);
    // SC bit 7 cleared on completion; IF.3 set.
    assert_eq!(sys.gb_serial().read_sc(false), 0x7f);
    assert_ne!(sys.gb_board().if_reg & 0x08, 0);

    // External clock waits indefinitely without autonomous shift, and responds to clock_external_bit.
    let mut sio = GbSerialState::cold();
    sio.write_sb(0x81);
    assert!(!sio.write_sc(0x80, false));
    for _ in 0..32 {
        assert!(!sio.tick_divider_edge());
    }
    assert_eq!(sio.read_sb(), 0x81);
    let mut out_byte = 0u8;
    for bit_idx in 0..8 {
        let (out_bit, done) = sio.clock_external_bit(false).expect("external armed");
        out_byte = (out_byte << 1) | u8::from(out_bit);
        assert_eq!(done, bit_idx == 7);
    }
    assert_eq!(out_byte, 0x81);
    assert_eq!(sio.read_sb(), 0x00);
}

// ===========================================================================
// 6. OAM DMA start/restart timing & pure bus-ownership predicates
// ===========================================================================

#[test]
fn oam_dma_start_restart_timing_and_mono_e000_mirror() {
    // Copy WRAM page $C0 (filled with $3C) via $E0 ($E000 mirrors $C000 on DMG!).
    // Run the wait loop from HRAM ($FF80) just like real GB software.
    let mut code = Vec::new();
    // Write $3C to $C000 and $C09F, copy HRAM routine at $FF80, jump to $FF80.
    code.extend_from_slice(&[
        0xaf, 0xe0, 0x40, // LCD off so OAM is open outside DMA
        0x3e, 0x3c, 0xea, 0x00, 0xc0, // ld [$c000], a
        0x3e, 0x7e, 0xea, 0x9f, 0xc0, // ld [$c09f], a
        // Trigger DMA directly from $E0 (mono echo mirror of $C0):
        // Put tiny HRAM stub at $FF80: `ld a, $e0; ldh [$46], a; ld b, 40; .l: dec b; jr nz, .l; jr .done`
        0x21, 0x80, 0xff, // ld hl, $ff80
        0x36, 0x3e, 0x23, 0x36, 0xe0, 0x23, // ld a, $e0
        0x36, 0xe0, 0x23, 0x36, 0x46, 0x23, // ldh [$ff46], a
        0x36, 0x06, 0x23, 0x36, 0x28, 0x23, // ld b, 40
        0x36, 0x05, 0x23, // dec b
        0x36, 0x20, 0x23, 0x36, 0xfd, 0x23, // jr nz, -3
        0x36, 0x18, 0x23, 0x36, 0xfe, // jr -2
        0xc3, 0x80, 0xff, // jp $ff80
    ]);
    let mut sys = boot_dmg(&code);
    run_to(&mut sys, 260 * M_CYCLE);
    assert!(!sys.gb_dma().transferring);
    assert_eq!(sys.gb_dma().read_ff46(), 0xe0);
    assert_eq!(sys.gb_oam()[0], 0x3c);
    assert_eq!(sys.gb_oam()[0x9f], 0x7e);

    // Direct unit check of M0/M1/M2..M161/M162 start and restart timing.
    let mut dma = GbDmaState::cold(GbProfile::DmgB);
    dma.write_ff46(0xc0);
    assert!(!dma.transferring);
    assert!(!dma.warmup_oam_write_blocked());
    dma.end_m_cycle(false); // end of M0 -> entering M1 warm-up
    assert!(!dma.transferring);
    assert!(dma.warmup_oam_write_blocked());
    dma.end_m_cycle(false); // end of M1 -> entering M2 (byte 0)
    assert!(dma.transferring);
    assert_eq!(dma.byte_index, 0);

    // Copy 5 bytes, then restart with page $C1: old DMA keeps running through M0 and M1!
    for i in 0u8..5 {
        assert_eq!(
            dma.begin_slot_copy(GbProfile::DmgB),
            Some((Some(0xc000 + u16::from(i)), i))
        );
        dma.end_m_cycle(false);
    }
    dma.write_ff46(0xc1); // M0 of restart
    assert!(dma.transferring);
    assert_eq!(
        dma.begin_slot_copy(GbProfile::DmgB),
        Some((Some(0xc005), 5))
    );
    dma.end_m_cycle(false); // M1 of restart: old DMA STILL copies byte 6!
    assert!(dma.transferring);
    assert_eq!(
        dma.begin_slot_copy(GbProfile::DmgB),
        Some((Some(0xc006), 6))
    );
    dma.end_m_cycle(false); // M2 of restart: new DMA ($C1) takes over at byte 0!
    assert!(dma.transferring);
    assert_eq!(dma.active_page, 0xc1);
    assert_eq!(dma.byte_index, 0);
}

const fn sample_dmg_dma_strobe() -> ArbitrationStrobe {
    ArbitrationStrobe {
        profile: GbProfile::DmgB,
        double_speed: false,
        ppu_mode: 0,
        ppu_vram_read_open: true,
        ppu_vram_write_open: true,
        ppu_oam_read_open: true,
        ppu_oam_write_open: true,
        ppu_oam_row: None,
        oam_dma_transferring: true,
        oam_dma_warmup_oam_write_blocked: false,
        oam_dma_source_bus_addr: 0xc010,
        oam_dma_next_source: 0xc011,
        vram_dma_holding_cpu: false,
        vram_dma_source_addr: 0,
        ppu_fetching_vram: false,
        ppu_fetching_oam: false,
    }
}

#[test]
fn pure_bus_ownership_predicates_dmg() {
    // DMG shared Main bus: OAM DMA from $C000 conflicts with both cart ROM and WRAM,
    // while HRAM ($FF80) stays Grant and OAM reads return $FF.
    let dmg_strobe = sample_dmg_dma_strobe();
    assert_eq!(bus_of(GbProfile::DmgB, 0x0150), Bus::Main);
    assert_eq!(bus_of(GbProfile::DmgB, 0xc500), Bus::Main);
    assert_eq!(owner(&dmg_strobe, Bus::Main), BusOwner::OamDma);
    assert_eq!(owner(&dmg_strobe, Bus::Oam), BusOwner::OamDma);
    assert_eq!(owner(&dmg_strobe, Bus::Internal), BusOwner::Cpu);
    assert_eq!(
        cpu_access(&dmg_strobe, Kind::Read, 0xff80),
        CpuAccessDecision::Grant
    );
    assert_eq!(
        cpu_access(&dmg_strobe, Kind::Read, 0xfe00),
        CpuAccessDecision::ReadFf
    );
    assert_eq!(
        cpu_access(&dmg_strobe, Kind::Write, 0xfe00),
        CpuAccessDecision::Drop
    );
    assert_eq!(
        cpu_access(&dmg_strobe, Kind::Read, 0x0150),
        CpuAccessDecision::ReadAt(0xc010)
    );
    assert_eq!(
        cpu_access(&dmg_strobe, Kind::Write, 0xc500),
        CpuAccessDecision::DmaConflict {
            source_addr: 0xc010,
            oam_effect: OamWriteEffect::AndWithCpu,
            also_write_at: None,
        }
    );
}

#[test]
fn pure_bus_ownership_predicates_cgb_and_oam_corruption() {
    let base = sample_dmg_dma_strobe();
    // CGB split buses: cartridge DMA redirects WRAM to alias; VRAM DMA holds CPU globally.
    let cgb_cart_dma = ArbitrationStrobe {
        profile: GbProfile::CgbE,
        oam_dma_source_bus_addr: 0x3010,
        oam_dma_next_source: 0x3011,
        ..base
    };
    assert_eq!(bus_of(GbProfile::CgbE, 0x0150), Bus::Cartridge);
    assert_eq!(bus_of(GbProfile::CgbE, 0xc123), Bus::Wram);
    assert_eq!(
        cpu_access(&cgb_cart_dma, Kind::Read, 0xc123),
        CpuAccessDecision::ReadAt(0xd123) // C000 | ((3011-1) & 1000) | 0123 = D123
    );

    let hdma_strobe = ArbitrationStrobe {
        vram_dma_holding_cpu: true,
        ..cgb_cart_dma
    };
    assert!(cpu_held(&hdma_strobe));
    assert_eq!(
        cpu_access(&hdma_strobe, Kind::Fetch, 0xff80),
        CpuAccessDecision::Hold
    );

    // DMG mode-2 OAM corruption classification.
    let m2_strobe = ArbitrationStrobe {
        oam_dma_transferring: false,
        ppu_mode: 2,
        ppu_oam_read_open: false,
        ppu_oam_write_open: false,
        ppu_oam_row: Some(5),
        ..base
    };
    assert_eq!(
        oam_corruption(
            &m2_strobe,
            BusEvent {
                kind: Kind::Internal,
                addr: 0xfe10,
                idu: Idu::Inc,
            }
        ),
        OamCorruptionEvent::Write(5)
    );
    assert_eq!(
        oam_corruption(
            &m2_strobe,
            BusEvent {
                kind: Kind::Read,
                addr: 0xfe10,
                idu: Idu::None,
            }
        ),
        OamCorruptionEvent::Read(5)
    );
}

#[test]
fn device_if_edge_at_m_cycle_end_visible_in_same_commit() {
    // ADR-0025 §3.2 step 7: a device IF edge maturing at an exact M-cycle end
    // (STAT LYC=144 compare at line 144, dot 4 = `262_880 = 16_430 * 16` after DMG handover)
    // must be sampled by that same M-cycle's `Sm83::complete()` rather than delayed 1 M-cycle.
    let setup: &[u8] = &[
        0x3e, 0x90, 0xe0, 0x45, // ld a, 144; ldh [$ff45], a (LYC = 144)
        0x3e, 0x40, 0xe0, 0x41, // ld a, $40; ldh [$ff41], a (STAT = LYC int enable)
        0xaf, 0xe0, 0x0f, // xor a; ldh [$ff0f], a (clear boot IF.0 and DMG STAT-bug IF.1)
        0x3e, 0x02, 0xe0, 0xff, // ld a, $02; ldh [$ffff], a (IE = STAT)
        0xfb, // ei
        0x00, // nop (IME becomes true; remaining ROM bytes are $00 NOP sled)
    ];
    let mut rom = make_rom(setup, 0x00, 0x00, 0x01);
    // STAT handler at $0048: `ld a, $42; jr -2`.
    rom[0x0048..0x004c].copy_from_slice(&[0x3e, 0x42, 0x18, 0xfe]);

    let mut sys = System::gb_power_on(GbConfig::dmg_handover(), rom, None, INSTANCE).unwrap();
    // DMG handover starts at (line 153, dot 404); line 144 dot 4 lands at
    // (52 + 144 * 456 + 4) * 4 = 262_880 ticks = exact 16_430 * M_CYCLE.
    let stat_at: u64 = (52 + 144 * 456 + 4) * 4;
    assert_eq!(stat_at % M_CYCLE, 0);

    // Stop at the exclusive cut `stat_at`: Step 1 commits `[stat_at - 16, stat_at)` and grants
    // `[stat_at, stat_at + 16)` before Step 2 executes the PPU dot at `stat_at`, so IF.1 is
    // still 0 at the cut and rises at T0 of `[stat_at, stat_at + M_CYCLE)`.
    run_to(&mut sys, stat_at);
    assert_eq!(sys.gb_board().if_reg & 0x02, 0);
    assert!(sys.gb_ime());
    let pc_before_commit = sys.gb_registers().pc;
    let expected_return_pc = pc_before_commit.wrapping_add(2);

    // Step 1 at `stat_at + M_CYCLE` samples IF.1 raised at T0 of `[stat_at, stat_at + M_CYCLE)`
    // with no extra 1-M-cycle delay. Interrupt dispatch takes exactly 5 M-cycles (`DISPATCH[0..5]`),
    // finishing at `stat_at + 6 * M_CYCLE` and entering $0048 with `expected_return_pc` pushed on SP.
    // A 1-M-cycle delay would still be mid-dispatch at `stat_at + 6 * M_CYCLE + 1`.
    run_to(&mut sys, stat_at + 6 * M_CYCLE + 1);
    let r = sys.gb_registers();
    assert_eq!(r.pc, 0x0048);
    assert!(!sys.gb_ime());
    assert_eq!(sys.gb_board().if_reg & 0x02, 0);
    let pushed_pc = u16::from_le_bytes([sys.gb_peek(r.sp), sys.gb_peek(r.sp.wrapping_add(1))]);
    assert_eq!(pushed_pc, expected_return_pc);
}

// ===========================================================================
// 7. Same-tick `t-1/t/t+1` ties & DMG STAT-write bug / OR-gate blocking
// ===========================================================================

#[test]
fn same_tick_ties_split_at_t_minus_1_t_t_plus_1() {
    // Exercise timer reload + STAT write + LYC compare + serial transfer, splitting at
    // `t - 1`, `t`, and `t + 1` around hot transitions and verifying exact state-hash equality.
    let code: &[u8] = &[
        0x3e, 0x42, 0xe0, 0x06, // TMA = $42
        0x3e, 0xfe, 0xe0, 0x05, // TIMA = $FE
        0x3e, 0x05, 0xe0, 0x07, // TAC = $05 (every 16 T)
        0x3e, 0x00, 0xe0, 0x45, // LYC = 0
        0x3e, 0x48, 0xe0, 0x41, // STAT = LYC + HBlank enabled (DMG STAT bug check)
        0x3e, 0x99, 0xe0, 0x01, // SB = $99
        0x3e, 0x81, 0xe0, 0x02, // SC = $81 (internal clock)
        0x18, 0xfe,
    ];
    let target = 200 * M_CYCLE;
    let mut unbroken = boot_dmg(code);
    run_to(&mut unbroken, target);
    let expected = hash_state(&mut unbroken);

    for cut in [
        12 * M_CYCLE - 1,
        12 * M_CYCLE,
        12 * M_CYCLE + 1,
        40 * M_CYCLE - 1,
        40 * M_CYCLE,
        40 * M_CYCLE + 1,
    ] {
        let mut split = boot_dmg(code);
        run_to(&mut split, cut);
        run_to(&mut split, target);
        assert_eq!(
            hash_state(&mut split),
            expected,
            "mismatch when split at tick {cut}"
        );
    }
}

#[test]
fn ppu_stat_or_gate_blocking_and_dmg_stat_write_bug() {
    let mut ppu = GbPpuShellState::handover(0x91, 0x00, 0, 260, 0, 0xfc, [0xff, 0xff]);
    // In HBlank (mode 0) with LY == LYC == 0: DMG STAT write triggers transient all-enabled rising edge.
    ppu.write_stat(0x08, GbProfile::DmgB); // enable HBlank only
    let (_, stat_irq) = ppu.flush_irqs();
    assert!(stat_irq);
    assert!(ppu.stat_wire);

    // While stat_wire is already high (HBlank active), enabling LYC=0 MUST NOT raise a second STAT IRQ!
    ppu.write_stat(0x48, GbProfile::DmgB);
    let (_, stat_irq_blocked) = ppu.flush_irqs();
    assert!(!stat_irq_blocked);
}

// ===========================================================================
// 8. Cartridge starter mappers (ROM-only, ROM+RAM, MBC1, MBC1M)
// ===========================================================================

#[test]
fn cart_mbc1_and_mbc1m_banking_quirks() {
    // 1 MiB (64-bank) MBC1 ROM with each bank tagged by its bank number at offset 0.
    let mut rom = vec![0u8; 64 * 0x4000];
    for bank in 0u8..64 {
        rom[usize::from(bank) * 0x4000] = bank;
    }
    rom[0x0147] = 0x03; // MBC1+RAM+BATTERY
    rom[0x0149] = 0x03; // 32 KiB RAM (4 banks)

    let id = top_state::MemId {
        path: [7, 0, 0, 0],
        key: 1,
    };
    let mut cart = GbCart::new(rom.into_boxed_slice(), None, id).unwrap();
    assert_eq!(cart.config().mapper, GbMapperKind::Mbc1);
    assert_eq!(cart.read_rom(0x0000), 0);
    assert_eq!(cart.read_rom(0x4000), 1); // bank1=0 translates to 1

    // BANK1=$00 with BANK2=$01 maps bank $21 in $4000..$7FFF, and $20 in $0000..$3FFF only in mode 1!
    cart.write_rom(0x4000, 0x01);
    assert_eq!(cart.read_rom(0x0000), 0x00);
    assert_eq!(cart.read_rom(0x4000), 0x21);
    cart.write_rom(0x6000, 0x01); // mode 1 immediate switch
    assert_eq!(cart.read_rom(0x0000), 0x20);

    // RAM disabled reads open bus; low nibble $xA enables; mode 1 selects RAM bank via BANK2.
    assert_eq!(cart.read_ram(0xa000, 0xde), 0xde);
    cart.write_ram(0xa000, 0x11);
    cart.write_rom(0x0000, 0xfa); // low nibble $A enables
    cart.write_ram(0xa000, 0x77);
    assert_eq!(cart.read_ram(0xa000, 0xff), 0x77);
    assert!(cart.battery_dirty());
}

// ===========================================================================
// 9. Mid-line / mid-DMA savestate round-trip & hostile snapshot rejection
// ===========================================================================

#[test]
fn savestate_mid_line_and_mid_dma_roundtrip_and_hostile_rejection() {
    let code: &[u8] = &[
        0x3e, 0xc0, 0xe0, 0x46, // start OAM DMA from $C000
        0x18, 0xfe,
    ];
    let mut live = boot_dmg(code);
    // Stop mid-DMA and mid-line (odd tick!).
    run_to(&mut live, 25 * M_CYCLE + 5);
    assert!(live.gb_dma().transferring);
    let before = encode_positional(&live);
    let before_hash = hash_state(&mut live);

    // Positional round-trip into a fresh machine matches unbroken continuation.
    let mut restored = boot_dmg(code);
    restored
        .gb_decode(&before, &mut restored.state_scratch())
        .unwrap();
    run_to(&mut live, 300 * M_CYCLE);
    run_to(&mut restored, 300 * M_CYCLE);
    assert_eq!(hash_state(&mut live), hash_state(&mut restored));

    // Hostile/corrupted Positional buffer is rejected atomically without altering live state.
    let mut check = boot_dmg(code);
    run_to(&mut check, 25 * M_CYCLE + 5);
    let mut bad = before.clone();
    // Corrupt last byte / header envelope / invalid length.
    bad[0] ^= 0xff;
    assert_eq!(
        check.gb_decode(&bad, &mut check.state_scratch()),
        Err(StateError::Envelope)
    );
    assert_eq!(hash_state(&mut check), before_hash);
    assert_eq!(
        check.gb_decode(&before[..before.len() - 1], &mut check.state_scratch()),
        Err(StateError::Layout)
    );
    assert_eq!(hash_state(&mut check), before_hash);

    // Foreign-domain inputs are rejected without mutating machine state.
    for foreign in [Time::md(100), Time::jag(100)] {
        assert_eq!(
            check.gb_submit_input(foreign, GbInput::Buttons(gb_buttons::A)),
            Err(SubmitError::Invalid)
        );
    }
    assert_eq!(
        check.gb_submit_input(Time::gb(0), GbInput::Buttons(gb_buttons::A)),
        Err(SubmitError::Past)
    );
    assert_eq!(
        check.gb_submit_input(
            Time::gb(GbTimebase::HORIZON),
            GbInput::Buttons(gb_buttons::A)
        ),
        Err(SubmitError::Invalid)
    );
    assert_eq!(hash_state(&mut check), before_hash);
}

// ===========================================================================
// 10. Game Boy Color (CGB1 #795): Double Speed, Banks, Palettes, HDMA, KEY0
// ===========================================================================

/// Build a 32 KiB synthetic CGB ROM (`$0143 = cgb_flag`) placing `code` at `$0150`.
fn make_cgb_rom(code: &[u8], cgb_flag: u8) -> Box<[u8]> {
    let mut rom = make_rom(code, 0x00, 0x00, 0x01);
    rom[0x0143] = cgb_flag;
    rom
}

fn boot_cgb(profile: GbProfile, code: &[u8], cgb_flag: u8) -> System<Gb> {
    System::gb_power_on(
        GbConfig::cgb_with_profile(profile),
        make_cgb_rom(code, cgb_flag),
        None,
        INSTANCE,
    )
    .unwrap()
}

#[test]
fn cgb_speed_switch_key1_stop_pause_and_double_speed_rates() {
    // Deselect P1 ($30 -> W=0), clear IE, arm KEY1 ($01), execute STOP 00,
    // then increment B in a tight loop (`inc b; jr -3` = 4 M-cycles/iter).
    let code: &[u8] = &[
        0xaf, // xor a
        0xe0, 0xff, // ldh [$ffff], a (IE=0 -> P=0 -> 131,080 T pause)
        0x3e, 0x30, // ld a, $30
        0xe0, 0x00, // ldh [$ff00], a (P1=$30 -> W=0)
        0x3e, 0x01, // ld a, $01
        0xe0, 0x4d, // ldh [$ff4d], a (arm KEY1)
        0x10, 0x00, // stop 0
        0x04, // inc b
        0x18, 0xfd, // jr -3
    ];
    let mut sys = boot_cgb(GbProfile::CgbE, code, 0xc0);
    assert!(!sys.gb_board().double_speed);
    assert_eq!(sys.gb_peek(0xff4d), 0x7e);

    // Run into the middle of the 131,080 double-speed T-cycle pause (262,160 Gb ticks).
    run_to(&mut sys, 20_000);
    assert!(sys.gb_board().double_speed);
    assert!(sys.gb_ppu().cgb.double_speed);
    assert!(!sys.gb_board().key1_arm);
    assert_eq!(sys.gb_peek(0xff4d), 0xfe);
    assert!(sys.gb_board().speed_switch_until > 20_000);
    assert_eq!(sys.gb_timer().div_counter, 0);
    assert_eq!(sys.gb_registers().b, 0);

    // Savestate round-trip mid-speed-switch-pause must validate and match unbroken run!
    let snap = encode_positional(&sys);
    let mut restored = boot_cgb(GbProfile::CgbE, code, 0xc0);
    restored
        .gb_decode(&snap, &mut restored.state_scratch())
        .unwrap();

    // Advance past pause end (~262,500) + 320 double-speed ticks (10 loop iters * 32 ticks).
    let resume = sys.gb_board().speed_switch_until;
    run_to(&mut sys, resume + 320);
    run_to(&mut restored, resume + 320);
    assert_eq!(hash_state(&mut sys), hash_state(&mut restored));
    assert_eq!(sys.gb_board().speed_switch_until, 0);
    // Double speed executes 4-M-cycle loop in 32 Gb ticks (10 iterations in 320 ticks)!
    assert_eq!(sys.gb_registers().b, 10);

    // With pending IRQ (IE & IF != 0), STOP switches speed with ZERO pause and consumes 1 byte!
    let fast_code: &[u8] = &[
        0x3e, 0x01, // ld a, $01
        0xe0, 0x0f, // ldh [$ff0f], a (IF=1)
        0xe0, 0xff, // ldh [$ffff], a (IE=1 -> P=1 -> no pause!)
        0x3e, 0x30, // ld a, $30
        0xe0, 0x00, // ldh [$ff00], a (P1=$30 -> W=0)
        0x3e, 0x01, // ld a, $01
        0xe0, 0x4d, // ldh [$ff4d], a (arm KEY1)
        0x10, // stop (1 byte consumed when P=1!)
        0x04, // inc b (executed immediately!)
        0x18, 0xfe, // jr -2
    ];
    let mut fast = boot_cgb(GbProfile::CgbE, fast_code, 0xc0);
    run_to(&mut fast, 600);
    assert!(fast.gb_board().double_speed);
    assert_eq!(fast.gb_board().speed_switch_until, 0);
    assert_eq!(fast.gb_registers().b, 1);
}

#[test]
fn cgb_vbk_svbk_banking_and_echo_ram_mirroring() {
    let code: &[u8] = &[
        0xaf, // xor a
        0xe0, 0x40, // ldh [$ff40], a (LCD off for free VRAM access)
        // VRAM bank 0 ($8000) = $11, bank 1 ($8000) = $22.
        0xe0, 0x4f, // VBK = 0
        0x3e, 0x11, 0xea, 0x00, 0x80, // [$8000] = $11
        0x3e, 0x01, 0xe0, 0x4f, // VBK = 1
        0x3e, 0x22, 0xea, 0x00, 0x80, // [$8000] = $22
        // WRAM bank 0 ($C000) = $A0, SVBK=0 -> bank 1 ($D000) = $A1,
        // SVBK=3 ($D000) = $A3, echo write $F001 = $B3 (lands in bank 3 $D001!),
        // echo write $E001 = $B0 (lands in bank 0 $C001!).
        0x3e, 0xa0, 0xea, 0x00, 0xc0, // [$C000] = $A0
        0xaf, 0xe0, 0x70, // SVBK = 0 (reads $F8, maps bank 1!)
        0x3e, 0xa1, 0xea, 0x00, 0xd0, // [$D000] (bank 1) = $A1
        0x3e, 0x03, 0xe0, 0x70, // SVBK = 3
        0x3e, 0xa3, 0xea, 0x00, 0xd0, // [$D000] (bank 3) = $A3
        0x3e, 0xb3, 0xea, 0x01, 0xf0, // echo [$F001] -> bank 3 [$D001] = $B3
        0x3e, 0xb0, 0xea, 0x01, 0xe0, // echo [$E001] -> bank 0 [$C001] = $B0
        0x18, 0xfe, // jr -2
    ];
    let mut sys = boot_cgb(GbProfile::CgbE, code, 0xc0);
    assert_eq!(sys.gb_vram().len(), 16_384);
    assert_eq!(sys.gb_wram().len(), 32_768);
    run_to(&mut sys, 2000);

    assert_eq!(sys.gb_peek(0xff4f), 0xff); // VBK = 1
    assert_eq!(sys.gb_peek(0xff70), 0xfb); // SVBK = 3 ($F8 | 3)
    assert_eq!(sys.gb_vram()[0x0000], 0x11);
    assert_eq!(sys.gb_vram()[0x2000], 0x22);
    assert_eq!(sys.gb_wram()[0x0000], 0xa0);
    assert_eq!(sys.gb_wram()[0x0001], 0xb0);
    assert_eq!(sys.gb_wram()[0x1000], 0xa1); // SVBK=0 mapped to bank 1!
    assert_eq!(sys.gb_wram()[0x3000], 0xa3);
    assert_eq!(sys.gb_wram()[0x3001], 0xb3);
}

#[test]
fn cgb_gdma_transfer_timing_wrap_and_hdma_hblank_cancel_lcd_off() {
    // 1. GDMA: LCD off, write 32 bytes to WRAM $C000..$C020, VBK=1, GDMA 2 blocks to $8100.
    let gdma_code: &[u8] = &[
        0xaf, 0xe0, 0x40, // LCD off
        0x3e, 0x5a, 0xea, 0x00, 0xc0, // [$C000] = $5A
        0x3e, 0xa5, 0xea, 0x1f, 0xc0, // [$C01F] = $A5
        0x3e, 0x01, 0xe0, 0x4f, // VBK = 1
        0x3e, 0xc0, 0xe0, 0x51, // HDMA1 = $C0
        0x3e, 0x0f, 0xe0, 0x52, // HDMA2 = $0F (masked to $00!)
        0x3e, 0x81, 0xe0, 0x53, // HDMA3 = $81
        0x3e, 0x0f, 0xe0, 0x54, // HDMA4 = $0F (masked to $00!)
        0x3e, 0x01, 0xe0, 0x55, // HDMA5 = $01 (GDMA, 2 blocks = 32 bytes)
        0x04, // inc b (runs after GDMA releases CPU!)
        0x18, 0xfe, // jr -2
    ];
    let mut sys = boot_cgb(GbProfile::CgbE, gdma_code, 0xc0);
    run_to(&mut sys, 2500);
    assert_eq!(sys.gb_registers().b, 1);
    assert_eq!(sys.gb_peek(0xff55), 0xff); // idle & complete
    assert_eq!(sys.gb_vram()[0x2100], 0x5a);
    assert_eq!(sys.gb_vram()[0x211f], 0xa5);

    // 2. Destination 16-bit counter wrap ($FFF0 + 2 blocks stops after 16 bytes with FF55=$FF).
    let wrap_code: &[u8] = &[
        0xaf, 0xe0, 0x40, // LCD off
        0x3e, 0x77, 0xea, 0x00, 0xc0, // [$C000] = $77
        0x3e, 0x88, 0xea, 0x10, 0xc0, // [$C010] = $88 (must NOT copy after wrap!)
        0x3e, 0xc0, 0xe0, 0x51, 0xaf, 0xe0, 0x52, // src = $C000
        0x3e, 0xff, 0xe0, 0x53, 0x3e, 0xf0, 0xe0, 0x54, // dst = $FFF0 (effective $9FF0)
        0x3e, 0x03, 0xe0, 0x55, // GDMA 4 blocks (wraps after 1 block!)
        0x18, 0xfe,
    ];
    let mut wrap = boot_cgb(GbProfile::CgbE, wrap_code, 0xc0);
    run_to(&mut wrap, 2500);
    assert_eq!(wrap.gb_peek(0xff55), 0xff);
    assert_eq!(wrap.gb_vram()[0x1ff0], 0x77);
    assert_ne!(wrap.gb_vram()[0x0000], 0x88);

    // 3. HDMA armed in VBlank runs 1 block on first visible HBlank, then cancels on bit-7-clear write!
    let hdma_code: &[u8] = &[
        0x3e, 0x33, 0xea, 0x00, 0xc0, // [$C000] = $33
        0x3e, 0x44, 0xea, 0x10, 0xc0, // [$C010] = $44
        0x3e, 0xc0, 0xe0, 0x51, 0xaf, 0xe0, 0x52, // src = $C000
        0x3e, 0x82, 0xe0, 0x53, 0xaf, 0xe0, 0x54, // dst = $8200
        0x3e, 0x83, 0xe0,
        0x55, // HDMA 4 blocks (starts in VBlank LY=144 -> waits for line 0 HBlank)
        0x18, 0xfe,
    ];
    let mut hdma = boot_cgb(GbProfile::CgbE, hdma_code, 0xc0);
    // Right after arming in VBlank (still line 144): armed with 4 blocks remaining ($03), no bytes copied yet!
    run_to(&mut hdma, 1000);
    assert_eq!(hdma.gb_peek(0xff55), 0x03);
    assert_eq!(hdma.gb_vram()[0x0200], 0x00);

    // Advance across VBlank into line 1 (11 lines = ~20,064 ticks): line 0 HBlank transferred 1 block!
    run_to(&mut hdma, 11 * LINE);
    assert_eq!(hdma.gb_vram()[0x0200], 0x33);
    assert_eq!(hdma.gb_vram()[0x0210], 0x00); // block 2 waits for line 1 HBlank
    assert_eq!(hdma.gb_peek(0xff55), 0x02); // 3 blocks left

    // Mid-armed HDMA savestate round-trip matches unbroken continuation across next HBlank!
    let hdma_snap = encode_positional(&hdma);
    let mut hdma_restored = boot_cgb(GbProfile::CgbE, hdma_code, 0xc0);
    hdma_restored
        .gb_decode(&hdma_snap, &mut hdma_restored.state_scratch())
        .unwrap();
    run_to(&mut hdma, 12 * LINE);
    run_to(&mut hdma_restored, 12 * LINE);
    assert_eq!(hash_state(&mut hdma), hash_state(&mut hdma_restored));
    assert_eq!(hdma.gb_vram()[0x0210], 0x44);

    // HDMA cancel via bit-7-clear write sets FF55 = 0x80 | (written & 0x7f) without running GDMA.
    let cancel_code: &[u8] = &[
        0x3e, 0xc0, 0xe0, 0x51, 0xaf, 0xe0, 0x52, 0x3e, 0x82, 0xe0, 0x53, 0xaf, 0xe0, 0x54, 0x3e,
        0x85, 0xe0, 0x55, // arm 6 HDMA blocks in VBlank
        0x3e, 0x12, 0xe0, 0x55, // cancel with low bits $12 -> FF55 reads $92!
        0x18, 0xfe,
    ];
    let mut cancel = boot_cgb(GbProfile::CgbE, cancel_code, 0xc0);
    run_to(&mut cancel, 1200);
    assert_eq!(cancel.gb_peek(0xff55), 0x92);
    assert!(!cancel.gb_dma().vram.hdma_armed);
}

#[test]
fn cgb_boot_overlay_key0_dmg_compat_lock_and_profile_registers() {
    // Project-authored 2,304-byte CGB test boot stub (zero copyrighted bytes):
    // $0000 jumps to $0200 (testing the split $0200-$08FF boot window), populates BG0 CRAM,
    // selects DMG-compat KEY0=$04 and OPRI=$01, jumps back to $00FE (`ldh [$ff50], a`).
    let mut boot_rom = vec![0x00_u8; COLOR_BOOT_LEN];
    boot_rom[0x0000..0x0003].copy_from_slice(&[0xc3, 0x00, 0x02]); // jp $0200
    let stub_body: &[u8] = &[
        0x3e, 0x04, 0xe0, 0x4c, // KEY0 = $04 (DMG compat)
        0x3e, 0x01, 0xe0, 0x6c, // OPRI = $01 (coord priority)
        // Populate BG0 palette while boot overlay is still open (allowed after KEY0=$04!).
        0x3e, 0x80, 0xe0, 0x68, // BCPS = $80 (auto-inc)
        0x3e, 0x1f, 0xe0, 0x69, // colour 0 lo = $1F (red RGB555)
        0x3e, 0x00, 0xe0, 0x69, // colour 0 hi = $00
        0x3e, 0x11, // A = $11
        0xc3, 0xfe, 0x00, // jp $00FE
    ];
    boot_rom[0x0200..0x0200 + stub_body.len()].copy_from_slice(stub_body);
    boot_rom[0x00fe] = 0xe0; // ldh [$ff50], a
    boot_rom[0x00ff] = 0x50;

    // Cartridge code at $0150 tries to unlock KEY0 ($00), write VBK ($01), write BCPD ($FF), and write OPRI ($00).
    let cart_code: &[u8] = &[
        0xaf, 0xe0, 0x4c, // KEY0 = $00 (MUST be ignored after $FF50 lock!)
        0x3e, 0x01, 0xe0, 0x4f, // VBK = $01 (MUST be ignored in compat!)
        0x3e, 0x80, 0xe0, 0x68, // BCPS = $80
        0x3e, 0xff, 0xe0, 0x69, // BCPD = $FF (MUST be ignored without increment!)
        0xaf, 0xe0, 0x6c, // OPRI = $00 (MUST be discarded in compat!)
        0x18, 0xfe,
    ];
    let mut sys = System::gb_power_on(
        GbConfig {
            profile: GbProfile::CgbE,
            seed: 7,
            boot: BootSource::TestStub(boot_rom.into_boxed_slice()),
        },
        make_cgb_rom(cart_code, 0x00),
        None,
        INSTANCE,
    )
    .unwrap();
    run_to(&mut sys, 2500);

    assert!(!sys.gb_board().boot_overlay);
    assert!(sys.gb_ppu().cgb.boot_locked);
    assert!(!sys.gb_ppu().cgb.cgb_native);
    assert!(sys.gb_ppu().cgb.opri_coord);
    assert_eq!(sys.gb_ppu().cgb.bg_color(0, 0), 0x001f); // boot palette survived!
    assert_eq!(sys.gb_peek(0xff68), 0xc0); // BCPD write did NOT increment BCPS!
    assert_eq!(sys.gb_peek(0xff69), 0xff); // BCPD reads $FF in compat!
    assert_eq!(sys.gb_peek(0xff4f), 0xfe); // VBK stayed 0!
    assert_eq!(sys.gb_peek(0xff6c), 0xff); // OPRI stayed 1!
    assert_eq!(sys.gb_peek(0xff70), 0xff); // SVBK reads $FF in compat!
    assert_eq!(sys.gb_peek(0xff4d), 0xff); // KEY1 reads $FF in compat!
    assert_eq!(sys.gb_peek(0xff56), 0xff); // RP reads $FF in compat!

    // Verify revision-specific RP ($FF56), scratch ($FF72-$FF75), AGB native B=1, and $FEA0-$FEFF!
    let cgb_e = boot_cgb(GbProfile::CgbE, &[0x18, 0xfe], 0xc0);
    assert_eq!(cgb_e.gb_peek(0xff56), 0x2e); // CGB-E bit 4 low!
    assert_eq!(cgb_e.gb_peek(0xfea5), 0xaa); // CGB-E prohibited high-nibble repeat!
    assert_eq!(cgb_e.gb_peek(0xff75), 0x8f);

    let cgb_c = boot_cgb(GbProfile::CgbC, &[0x18, 0xfe], 0xc0);
    assert_eq!(cgb_c.gb_peek(0xff56), 0x3e); // CGB-C bit 4 high!

    let agb = boot_cgb(GbProfile::Agb, &[0x18, 0xfe], 0xc0);
    assert_eq!(agb.gb_registers().a, 0x11);
    assert_eq!(agb.gb_registers().b, 0x01); // GBA detection flag!
    assert_eq!(agb.gb_registers().f, 0x00);
    assert_eq!(agb.gb_peek(0xff56), 0x3e);
    assert_eq!(agb.gb_peek(0xfeb3), 0xbb);
}

#[test]
fn cgb_split_bus_oam_dma_and_serial_fast_clock() {
    // On CGB native: SC=$83 selects fast internal clock (16 T-cycles/bit -> 128 T-cycles = 512 Gb ticks),
    // and SC reads $7F after completion on $83 (or $7D on $81).
    let code: &[u8] = &[
        0x3e, 0xa5, 0xe0, 0x01, // SB = $A5
        0x3e, 0x83, 0xe0, 0x02, // SC = $83 (arm + CGB fast internal clock!)
        0x18, 0xfe,
    ];
    let mut sys = boot_cgb(GbProfile::CgbE, code, 0xc0);
    run_to(&mut sys, 1200);
    assert_eq!(sys.gb_serial().last_completed_tx, 0xa5);
    assert_eq!(sys.gb_peek(0xff01), 0xff); // disconnected port shifts in ones
    assert_eq!(sys.gb_peek(0xff02), 0x7f); // completed, fast bit still set
    assert_ne!(sys.gb_board().if_reg & 0x08, 0); // IF.3 serial IRQ raised!

    // CGB split bus arbitration during WRAM-source OAM DMA leaves cartridge ROM free!
    let mut strobe = sys.gb_arbitration_strobe();
    strobe.oam_dma_transferring = true;
    strobe.oam_dma_next_source = 0xc010;
    strobe.oam_dma_source_bus_addr = 0xc00f;
    assert_eq!(
        cpu_access(&strobe, Kind::Read, 0x0150),
        CpuAccessDecision::Grant
    );
    assert_eq!(
        cpu_access(&strobe, Kind::Read, 0xc050),
        CpuAccessDecision::ReadAt(0xc00f)
    );
    // During cart-source OAM DMA, CGB WRAM access uses the WRAM alias formula!
    strobe.oam_dma_next_source = 0x1010;
    strobe.oam_dma_source_bus_addr = 0x100f;
    assert_eq!(
        cpu_access(&strobe, Kind::Read, 0xc123),
        CpuAccessDecision::ReadAt(0xd123)
    );
}

#[test]
fn fast_path_matches_slow_path_on_boundary_button_event() {
    let setup: &[u8] = &[
        0x3e, 0x10, 0xe0, 0x00, // ld a, $10; ldh [$ff00], a (select buttons: P15=0, P14=1)
        0xaf, 0xe0, 0x0f, // xor a; ldh [$ff0f], a (clear pending IF)
        0x3e, 0x10, 0xe0, 0xff, // ld a, $10; ldh [$ffff], a (IE = Joypad)
        0xfb, // ei
        0x00, // nop (IME becomes active; remaining bytes are $00 NOP sled)
    ];
    let mut rom = make_rom(setup, 0x00, 0x00, 0x01);
    // Joypad ISR at $0060: `ld a, $77; jr -2`.
    rom[0x0060..0x0064].copy_from_slice(&[0x3e, 0x77, 0x18, 0xfe]);

    let mut fast = System::gb_power_on(GbConfig::dmg_handover(), rom.clone(), None, INSTANCE)
        .expect("fast power on");
    let mut slow =
        System::gb_power_on(GbConfig::dmg_handover(), rom, None, INSTANCE).expect("slow power on");

    let press_at = 20 * M_CYCLE;
    let at_entry = Time::gb(press_at + 5 * M_CYCLE + 1);
    let after_load = Time::gb(press_at + 8 * M_CYCLE + 1);

    run_to(&mut fast, press_at);
    run_to(&mut slow, press_at);
    fast.gb_submit_input(Time::gb(press_at), GbInput::Buttons(gb_buttons::A))
        .expect("submit fast button");
    slow.gb_submit_input(Time::gb(press_at), GbInput::Buttons(gb_buttons::A))
        .expect("submit slow button");

    let mut observer = GbSharedObserver::new();
    observer.set_collectors(GbCollectorFlags::INTERRUPTS);
    let mut recovery = slow.slot();
    let mut equality = slow.slot();
    let mut workspace = GbFrameWorkspace {
        recovery: &mut recovery,
        equality: &mut equality,
    };

    // Fast path enters `run_fast_m_cycles` at `press_at` and must yield before its prelude so
    // Step 0b applies the button press before Step 1 completes the M-cycle.
    run_to(&mut fast, at_entry.edge);
    assert_eq!(
        slow.gb_run_frame_debug(
            &mut observer,
            at_entry,
            &mut workspace,
            None::<&mut FieldWriter<'_>>
        )
        .outcome,
        GbDebugOutcome::Reached(at_entry)
    );
    assert_eq!(fast.gb_registers().pc, 0x0060);
    assert_eq!(slow.gb_registers().pc, 0x0060);
    assert_eq!(fast.gb_board().if_reg, slow.gb_board().if_reg);
    assert_eq!(fast.gb_registers().sp, slow.gb_registers().sp);
    assert_eq!(hash_state(&mut fast), hash_state(&mut slow));

    run_to(&mut fast, after_load.edge);
    assert_eq!(
        slow.gb_run_frame_debug(
            &mut observer,
            after_load,
            &mut workspace,
            None::<&mut FieldWriter<'_>>
        )
        .outcome,
        GbDebugOutcome::Reached(after_load)
    );
    assert_eq!(fast.gb_registers().a, 0x77);
    assert_eq!(fast.gb_registers().pc, 0x0063);
    assert_eq!(slow.gb_registers().pc, 0x0063);
    assert_eq!(fast.gb_board().if_reg, slow.gb_board().if_reg);
    assert_eq!(fast.gb_registers().sp, slow.gb_registers().sp);
    assert_eq!(hash_state(&mut fast), hash_state(&mut slow));
}

/// #602 gate. A GBA-aware colour game tests bit 0 of `B` at its entry point
/// and takes one of two paths. The GBC and AGB host profiles must end in the
/// same state except for what that branch and the profile's own identity
/// touch.
#[test]
fn gba_detection_branches_and_leaves_the_rest_of_the_state_alike() {
    // Save B, clear all of work RAM (its power-on bytes are seeded per
    // profile), then branch and leave a marker at $C000.
    let code: &[u8] = &[
        0x78, 0xe0, 0x80, // ld a,b ; ldh [$80],a
        0x16, 0x07, // ld d,7
        0x7a, 0xe0, 0x70, // bank: ld a,d ; ldh [SVBK],a
        0x21, 0x00, 0xc0, // ld hl,$c000
        0xaf, 0x22, 0x7c, 0xfe, 0xe0, 0x20, 0xf9, // fill up to $dfff
        0x15, 0x20, 0xf0, // dec d ; jr nz,bank
        0xf0, 0x80, 0xe6, 0x01, 0x28, 0x07, // ldh a,[$80] ; and 1 ; jr z,gbc
        0x3e, 0xa5, 0xea, 0x00, 0xc0, 0x18, 0x05, // gba: marker $a5
        0x3e, 0x5a, 0xea, 0x00, 0xc0, // gbc: marker $5a
        0x18, 0xfe,
    ];
    let run = |profile| {
        let mut rom = make_cgb_rom(&[0x00, 0xc3, 0x50, 0x01], 0x80);
        rom[0x0150..0x0150 + code.len()].copy_from_slice(code);
        let mut sys =
            System::gb_power_on(GbConfig::cgb_with_profile(profile), rom, None, INSTANCE).unwrap();
        run_to(&mut sys, 40 * FIELD);
        sys
    };
    let mut gbc = run(GbProfile::CgbE);
    let mut agb = run(GbProfile::Agb);

    let (gbc_regs, agb_regs) = (gbc.gb_registers(), agb.gb_registers());
    assert_eq!((gbc.gb_peek(0xff80), agb.gb_peek(0xff80)), (0, 1));
    assert_eq!((gbc_regs.a, agb_regs.a), (0x5a, 0xa5));
    assert_eq!((gbc_regs.b, agb_regs.b), (0, 1));
    // `and 1` leaves H set, with Z only when the flag bit was clear.
    assert_eq!((gbc_regs.f, agb_regs.f), (0xa0, 0x20));
    assert_eq!(
        (gbc_regs.c, gbc_regs.d, gbc_regs.e, gbc_regs.h, gbc_regs.l),
        (agb_regs.c, agb_regs.d, agb_regs.e, agb_regs.h, agb_regs.l)
    );
    assert_eq!(gbc_regs.sp, agb_regs.sp);
    // The two branches differ in length, so the final `jr` is at another phase.
    let spin = 0x0150 + u16::try_from(code.len()).unwrap() - 2;
    for pc in [gbc_regs.pc, agb_regs.pc] {
        assert!((spin..=spin + 2).contains(&pc), "pc {pc:#06x}");
    }

    assert_eq!((gbc.gb_wram()[0], agb.gb_wram()[0]), (0x5a, 0xa5));
    assert_eq!(gbc.gb_wram()[1..], agb.gb_wram()[1..]);
    for palette in 0..8 {
        for colour in 0..4 {
            assert_eq!(
                gbc.gb_ppu().cgb.bg_color(palette, colour),
                agb.gb_ppu().cgb.bg_color(palette, colour)
            );
        }
    }

    // The whole-state digests name the profile, so they differ, and each
    // profile reproduces its own.
    let (gbc_hash, agb_hash) = (hash_state(&mut gbc), hash_state(&mut agb));
    assert_ne!(gbc_hash, agb_hash);
    assert_eq!(hash_state(&mut run(GbProfile::CgbE)), gbc_hash);
    assert_eq!(hash_state(&mut run(GbProfile::Agb)), agb_hash);
}
