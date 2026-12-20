// SPDX-License-Identifier: MPL-2.0
//! Integration tests for the Game Boy / Game Boy Color 456 × 154 event viewer
//! and per-line PPU Mode-3 growth timeline (`#828`).

use core::num::NonZeroU64;

use top_core::gb::GbConfig;
use top_host_api::{
    CoreSession, DebugError, ExecutionPhase, FrameOutputs, GB_BASE_MODE2_DOTS, GB_BASE_MODE3_DOTS,
    GB_FRAME_DOTS, GB_FRAME_LINES, GbBlockReason, GbBlockedTarget, GbEventKind, Probe, Rule,
    RuleOptions, RuleSelector, RuleTrigger, RunControl, RunOutcome, StateContext, StateSource,
    Time, VideoOut, WorkspaceCommand, gb_stat_source,
};
use top_session::{FrameDigests, GbSession, gb::GB_SM83};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const FIELD_TICKS: u64 = 280_896;

struct Sink;

impl top_host_api::AudioSink for Sink {
    fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
}

impl top_host_api::EffectSink for Sink {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

struct VecStateSink(Vec<u8>);

impl top_host_api::StateSink for VecStateSink {
    fn write(&mut self, bytes: &[u8]) -> Result<(), top_host_api::StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

fn finalize_header(rom: &mut [u8], cgb_flag: u8) {
    rom[0x0143] = cgb_flag;
    rom[0x0147] = 0x00;
    rom[0x0148] = 0x00;
    rom[0x0149] = 0x00;
    rom[0x014d] = rom[0x0134..0x014d]
        .iter()
        .fold(0u8, |sum, &byte| sum.wrapping_sub(byte).wrapping_sub(1));
}

fn make_rom(code_at_0150: &[u8], cgb_flag: u8) -> Box<[u8]> {
    let mut rom = vec![0u8; 0x8000];
    rom[0x0100..0x0103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150
    rom[0x0150..0x0150 + code_at_0150.len()].copy_from_slice(code_at_0150);
    finalize_header(&mut rom, cgb_flag);
    rom.into_boxed_slice()
}

fn boot_dmg(code_at_0150: &[u8]) -> GbSession {
    GbSession::boot(
        GbConfig::dmg_handover(),
        make_rom(code_at_0150, 0x00),
        INSTANCE,
    )
    .unwrap()
}

fn boot_cgb(code_at_0150: &[u8]) -> GbSession {
    GbSession::boot(
        GbConfig::cgb_handover(),
        make_rom(code_at_0150, 0x80),
        INSTANCE,
    )
    .unwrap()
}

fn run_play_frame(session: &mut GbSession) {
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Sink,
        effects: &mut Sink,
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
        RunOutcome::FrameDone
    );
}

fn run_debug_frame(session: &mut GbSession) -> RunOutcome {
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Sink,
        effects: &mut Sink,
    };
    session.run_frame_debug(
        RunControl {
            video: true,
            audio: true,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        },
        &mut out,
    )
}

fn evidence(session: &mut GbSession) -> (Time, u64, Option<FrameDigests>) {
    (
        session.cut(),
        session.state_hash().unwrap(),
        session.digests(),
    )
}

#[test]
fn opt_in_gate_zero_overhead_and_bit_identical_digests() {
    let code: &[u8] = &[
        0x3e, 0x03, // $0150: LD A, $03
        0xe0, 0x43, // $0152: LDH ($FF43), A (SCX = 3)
        0x3e, 0xe4, // $0154: LD A, $E4
        0xe0, 0x47, // $0156: LDH ($FF47), A (BGP = $E4)
        0x18, 0xfe, // $0158: JR $0158
    ];

    let mut baseline = boot_dmg(code);
    assert_eq!(baseline.gb_events_tracking(), None);
    assert_eq!(baseline.set_gb_events(true), Err(DebugError::Refused));
    assert_eq!(baseline.gb_events_view(), Err(DebugError::Refused));

    let mut baseline_evidence = Vec::new();
    for _ in 0..3 {
        run_play_frame(&mut baseline);
        baseline_evidence.push(evidence(&mut baseline));
    }

    let mut observed = boot_dmg(code);
    observed.attach_debugger().unwrap();
    assert_eq!(observed.gb_events_tracking(), Some(false));
    assert_eq!(observed.gb_events_view(), Err(DebugError::Unavailable));
    assert!(!observed.armed());

    WorkspaceCommand::GbEvents(true)
        .apply(&mut observed)
        .unwrap();
    assert_eq!(observed.gb_events_tracking(), Some(true));
    assert!(observed.armed());

    for expected in &baseline_evidence {
        assert_eq!(run_debug_frame(&mut observed), RunOutcome::FrameDone);
        assert_eq!(evidence(&mut observed), *expected);
    }

    let view = observed.gb_events_view().unwrap();
    assert_eq!(view.gaps, 0);
    assert_eq!(view.evicted_frames, 1);
    assert_eq!(view.frames.len(), 2);
    assert_eq!(view.frames[0].frame_index, Some(2));
    assert_eq!(view.frames[1].frame_index, Some(3));
    assert!(view.frames[1].complete);

    let prev_epoch = view.epoch;
    WorkspaceCommand::ClearGbEvents
        .apply(&mut observed)
        .unwrap();
    let cleared = observed.gb_events_view().unwrap();
    assert_eq!(cleared.epoch, prev_epoch + 1);
    assert!(cleared.frames.is_empty());

    observed.set_gb_events(false).unwrap();
    assert_eq!(observed.gb_events_tracking(), Some(false));
    assert!(!observed.armed());
    assert_eq!(observed.gb_events_view(), Err(DebugError::Unavailable));
}

#[test]
fn captures_io_writes_with_exact_issuing_pc() {
    let code: &[u8] = &[
        0x3e, 0x05, // $0150: LD A, $05
        0xe0, 0x43, // $0152: LDH ($FF43), A (SCX = 5)
        0x3e, 0x01, // $0154: LD A, $01
        0xe0, 0xff, // $0156: LDH ($FFFF), A (IE = 1)
        0x18, 0xfe, // $0158: JR $0158
    ];

    let mut session = boot_dmg(code);
    session.attach_debugger().unwrap();
    session.set_gb_events(true).unwrap();
    assert_eq!(run_debug_frame(&mut session), RunOutcome::FrameDone);

    let view = session.gb_events_view().unwrap();
    let frame = view.frames.last().expect("finalized frame");

    let scx_write = frame
        .events
        .iter()
        .find(|ev| {
            matches!(
                ev.kind,
                GbEventKind::IoWrite {
                    address: 0xff43,
                    value: 0x05
                }
            )
        })
        .expect("SCX write must be captured");
    assert_eq!(scx_write.pc, 0x0152);
    assert_eq!(scx_write.bank, 0);
    assert_eq!(scx_write.register(), Some("SCX"));
    assert!(u16::from(scx_write.line) < GB_FRAME_LINES);
    assert!(scx_write.dot < GB_FRAME_DOTS);

    let ie_write = frame
        .events
        .iter()
        .find(|ev| {
            matches!(
                ev.kind,
                GbEventKind::IoWrite {
                    address: 0xffff,
                    value: 0x01
                }
            )
        })
        .expect("IE write must be captured");
    assert_eq!(ie_write.pc, 0x0156);
    assert_eq!(ie_write.register(), Some("IE"));
}

#[test]
fn captures_blocked_vram_and_oam_accesses() {
    let code: &[u8] = &[
        // Wait for Mode 3 (STAT & 3 == 3):
        0xf0, 0x41, // $0150: LDH A, ($FF41)
        0xe6, 0x03, // $0152: AND $03
        0xfe, 0x03, // $0154: CP $03
        0x20, 0xf8, // $0156: JR NZ, $0150
        // Issue VRAM write, VRAM read, OAM write, and OAM read while PPU is in Mode 3:
        0x21, 0x00, 0x80, // $0158: LD HL, $8000
        0x77, // $015B: LD (HL), A (blocked VRAM write)
        0x7e, // $015C: LD A, (HL) (blocked VRAM read)
        0x21, 0x00, 0xfe, // $015D: LD HL, $FE00
        0x77, // $0160: LD (HL), A (blocked OAM write)
        0x7e, // $0161: LD A, (HL) (blocked OAM read)
        0x18, 0xfe, // $0162: JR $0162
    ];

    let mut session = boot_dmg(code);
    session.attach_debugger().unwrap();
    session.set_gb_events(true).unwrap();
    assert_eq!(run_debug_frame(&mut session), RunOutcome::FrameDone);

    let view = session.gb_events_view().unwrap();
    let frame = view.frames.last().expect("finalized frame");

    let blocked_vram_write = frame
        .events
        .iter()
        .find(|ev| {
            matches!(
                ev.kind,
                GbEventKind::BlockedAccess {
                    target: GbBlockedTarget::Vram,
                    address: 0x8000,
                    write: true,
                    reason: GbBlockReason::Ppu,
                    ..
                }
            )
        })
        .expect("blocked VRAM write during Mode 3");
    assert_eq!(blocked_vram_write.pc, 0x015b);

    let blocked_vram_read = frame
        .events
        .iter()
        .find(|ev| {
            matches!(
                ev.kind,
                GbEventKind::BlockedAccess {
                    target: GbBlockedTarget::Vram,
                    address: 0x8000,
                    write: false,
                    reason: GbBlockReason::Ppu,
                    ..
                }
            )
        })
        .expect("blocked VRAM read during Mode 3");
    assert_eq!(blocked_vram_read.pc, 0x015c);

    let blocked_oam_write = frame
        .events
        .iter()
        .find(|ev| {
            matches!(
                ev.kind,
                GbEventKind::BlockedAccess {
                    target: GbBlockedTarget::Oam,
                    address: 0xfe00,
                    write: true,
                    ..
                }
            )
        })
        .expect("blocked OAM write during Mode 3");
    assert_eq!(blocked_oam_write.pc, 0x0160);

    let blocked_oam_read = frame
        .events
        .iter()
        .find(|ev| {
            matches!(
                ev.kind,
                GbEventKind::BlockedAccess {
                    target: GbBlockedTarget::Oam,
                    address: 0xfe00,
                    write: false,
                    ..
                }
            )
        })
        .expect("blocked OAM read during Mode 3");
    assert_eq!(blocked_oam_read.pc, 0x0161);
}

#[test]
fn captures_stat_sources_vblank_irq_and_stat_or_gate_blocking() {
    let code: &[u8] = &[
        0x3e, 0x0a, // $0150: LD A, 10
        0xe0, 0x45, // $0152: LDH ($FF45), A (LYC = 10)
        0x3e, 0x48, // $0154: LD A, $48 (enable LYC + HBlank STAT sources)
        0xe0, 0x41, // $0156: LDH ($FF41), A
        0x18, 0xfe, // $0158: JR $0158
    ];

    let mut session = boot_dmg(code);
    session.attach_debugger().unwrap();
    session.set_gb_events(true).unwrap();
    assert_eq!(run_debug_frame(&mut session), RunOutcome::FrameDone);
    assert_eq!(run_debug_frame(&mut session), RunOutcome::FrameDone);

    let view = session.gb_events_view().unwrap();
    let frame = view.frames.last().expect("second finalized frame");

    // Line 10 LYC == LY coincidence fires STAT.
    let lyc_event = frame
        .events
        .iter()
        .find(|ev| {
            ev.line == 10
                && matches!(
                    ev.kind,
                    GbEventKind::StatSource { sources, lyc: 10, .. }
                        if (sources & gb_stat_source::LYC) != 0
                )
        })
        .expect("LYC=10 STAT source event on line 10");
    assert_eq!(lyc_event.register(), Some("STAT"));

    // On line 10, HBlank starts while LYC=10 is still holding the STAT OR-gate wire high.
    let blocked_hblank = frame.events.iter().find(|ev| {
        ev.line == 10
            && matches!(
                ev.kind,
                GbEventKind::StatSource {
                    sources,
                    blocked_by_wire: true,
                    ..
                } if (sources & gb_stat_source::HBLANK) != 0
            )
    });
    assert!(
        blocked_hblank.is_some(),
        "HBlank STAT source on line 10 must be flagged as blocked by the STAT OR-gate wire"
    );

    // Line 144 dot 5 emits VBlank IRQ (IF.0).
    let vblank_event = frame.events.iter().find(|ev| {
        ev.line == 144
            && ev.dot == 5
            && matches!(
                ev.kind,
                GbEventKind::StatSource {
                    sources,
                    irq_fired: true,
                    ..
                } if (sources & gb_stat_source::VBLANK_IRQ) != 0
            )
    });
    assert!(
        vblank_event.is_some(),
        "VBlank IRQ edge must be captured at line 144 dot 5"
    );
}

#[test]
fn captures_dmg_oam_dma_block() {
    let mut dmg_rom = vec![0u8; 0x8000];
    dmg_rom[0x0100..0x0103].copy_from_slice(&[0xc3, 0x50, 0x01]);
    let dmg_main: &[u8] = &[
        0x21, 0x00, 0x02, // $0150: LD HL, $0200
        0x0e, 0x80, // $0153: LD C, $80
        0x06, 0x0a, // $0155: LD B, 10
        0x2a, // $0157: LD A, (HL+)
        0xe2, // $0158: LDH ($FF00+C), A
        0x0c, // $0159: INC C
        0x05, // $015A: DEC B
        0x20, 0xfa, // $015B: JR NZ, $0157
        0xcd, 0x80, 0xff, // $015D: CALL $FF80
        0x18, 0xfe, // $0160: JR $0160
    ];
    let hram_dma: &[u8] = &[
        0x3e, 0xc0, // $FF80: LD A, $C0
        0xe0, 0x46, // $FF82: LDH ($FF46), A
        0x06, 0x2d, // $FF84: LD B, 45
        0x05, // $FF86: DEC B
        0x20, 0xfd, // $FF87: JR NZ, $FF86
        0xc9, // $FF89: RET
    ];
    dmg_rom[0x0150..0x0150 + dmg_main.len()].copy_from_slice(dmg_main);
    dmg_rom[0x0200..0x0200 + hram_dma.len()].copy_from_slice(hram_dma);
    finalize_header(&mut dmg_rom, 0x00);

    let mut dmg = GbSession::boot(
        GbConfig::dmg_handover(),
        dmg_rom.into_boxed_slice(),
        INSTANCE,
    )
    .unwrap();
    dmg.attach_debugger().unwrap();
    dmg.set_gb_events(true).unwrap();
    assert_eq!(run_debug_frame(&mut dmg), RunOutcome::FrameDone);

    let dmg_view = dmg.gb_events_view().unwrap();
    let dmg_frame = dmg_view.frames.last().expect("DMG frame");
    let oam_dma = dmg_frame
        .events
        .iter()
        .find(|ev| {
            matches!(
                ev.kind,
                GbEventKind::OamDma {
                    source_page: 0xc0,
                    bytes: 160,
                    completed: true,
                    ..
                }
            )
        })
        .expect("completed 160-byte OAM DMA block must be captured");
    assert_eq!(oam_dma.pc, 0xff82);
    assert_eq!(oam_dma.register(), Some("DMA"));
    assert!(oam_dma.kind.span_dots() >= 640);
}

#[test]
fn captures_cgb_gdma_and_hdma_blocks() {
    let cgb_code: &[u8] = &[
        // Program GDMA: $C000 -> $8000, 2 blocks ($01)
        0x3e, 0xc0, 0xe0, 0x51, // HDMA1 = $C0
        0x3e, 0x00, 0xe0, 0x52, // HDMA2 = $00
        0x3e, 0x80, 0xe0, 0x53, // HDMA3 = $80
        0x3e, 0x00, 0xe0, 0x54, // HDMA4 = $00
        0x3e, 0x01, 0xe0, 0x55, // HDMA5 = $01 (GDMA, 2 blocks)
        // Wait for line 5 then arm HDMA (2 blocks = $81)
        0xf0, 0x44, 0xfe, 0x05, 0x20, 0xfa, // wait LY == 5
        0x3e, 0xc1, 0xe0, 0x51, // HDMA1 = $C1
        0x3e, 0x00, 0xe0, 0x52, // HDMA2 = $00
        0x3e, 0x81, 0xe0, 0x53, // HDMA3 = $81
        0x3e, 0x00, 0xe0, 0x54, // HDMA4 = $00
        0x3e, 0x81, 0xe0, 0x55, // HDMA5 = $81 (HDMA, 2 HBlank blocks)
        0x18, 0xfe, // JR self
    ];
    let mut cgb = boot_cgb(cgb_code);
    cgb.attach_debugger().unwrap();
    cgb.set_gb_events(true).unwrap();
    assert_eq!(run_debug_frame(&mut cgb), RunOutcome::FrameDone);

    let cgb_view = cgb.gb_events_view().unwrap();
    let cgb_frame = cgb_view.frames.last().expect("CGB frame");
    let gdma = cgb_frame
        .events
        .iter()
        .find(|ev| {
            matches!(
                ev.kind,
                GbEventKind::Gdma {
                    src: 0xc000,
                    dst: 0x8000,
                    vbk: 0,
                    blocks: 2,
                    bytes: 32,
                    completed: true,
                    ..
                }
            )
        })
        .expect("GDMA burst must be captured");
    assert_eq!(gdma.register(), Some("HDMA5"));

    let hdma_blocks: Vec<_> = cgb_frame
        .events
        .iter()
        .filter(|ev| {
            matches!(
                ev.kind,
                GbEventKind::HdmaBlock {
                    vbk: 0,
                    bytes: 16,
                    completed: true,
                    ..
                }
            )
        })
        .collect();
    assert_eq!(hdma_blocks.len(), 2, "expected two 16-byte HDMA blocks");
    for block in hdma_blocks {
        assert_eq!(block.kind.span_dots(), 36);
        assert!(block.line < 144);
    }
}

#[test]
fn per_line_ppu_mode_bands_and_mode3_growth_penalties_for_scx_window_and_sprites() {
    // Frame setup:
    // - SCX = 5 (fine scroll penalty = 5 dots on every visible line)
    // - WY = 30, WX = 7, LCDC = $B3 (BG + OBJ + Window enabled -> +6 dots on lines >= 30)
    // - One sprite in OAM at Y = 36 (visible lines 20..28), X = 8 (OBJ penalty on lines 20..27)
    let code: &[u8] = &[
        // Wait for VBlank (LY == 144) so OAM writes are unblocked:
        0xf0, 0x44, 0xfe, 144, 0x20, 0xfa,
        // Clear all 160 bytes of seeded OAM ($FE00..$FE9F) so only sprite 0 is active:
        0x21, 0x00, 0xfe, // LD HL, $FE00
        0x06, 160, // LD B, 160
        0x3e, 0x00, // LD A, 0
        0x22, // LD (HL+), A
        0x05, // DEC B
        0x20, 0xfc, // JR NZ, -4
        // Write sprite 0 at $FE00: Y = 36, X = 8, tile = 0, flags = 0
        0x21, 0x00, 0xfe, // LD HL, $FE00
        0x3e, 36, 0x22, // LD (HL+), 36
        0x3e, 8, 0x22, // LD (HL+), 8
        0x3e, 0, 0x22, // LD (HL+), 0
        0x22, // LD (HL+), 0
        // Set SCX = 5, WY = 30, WX = 7, LCDC = $B3 (LCD + Window + BG/Win unsigned + OBJ + BG)
        0x3e, 5, 0xe0, 0x43, // SCX = 5
        0x3e, 30, 0xe0, 0x4a, // WY = 30
        0x3e, 7, 0xe0, 0x4b, // WX = 7
        0x3e, 0xb3, 0xe0, 0x40, // LCDC = $B3
        0x18, 0xfe, // JR self
    ];

    let mut session = boot_dmg(code);
    session.attach_debugger().unwrap();
    session.set_gb_events(true).unwrap();
    // Run 3 frames so frame 3 runs cleanly with SCX=5, WY=30/WX=7, and sprite at Y=36,X=8.
    for _ in 0..3 {
        assert_eq!(run_debug_frame(&mut session), RunOutcome::FrameDone);
    }

    let view = session.gb_events_view().unwrap();
    let frame = view.frames.last().expect("steady frame 3");
    assert_eq!(frame.lines.len(), usize::from(GB_FRAME_LINES));

    // Line 10: SCX=5 only (no sprite, before WY=30).
    let scx_line = frame.line_timeline(10).expect("line 10");
    assert!(scx_line.complete);
    assert_eq!(scx_line.total_dots, GB_FRAME_DOTS);
    assert_eq!(scx_line.mode2_dots, GB_BASE_MODE2_DOTS);
    assert_eq!(scx_line.mode3_dots, GB_BASE_MODE3_DOTS + 5);
    assert_eq!(scx_line.mode0_dots, GB_FRAME_DOTS - 80 - (172 + 5));
    assert_eq!(scx_line.mode3_growth(), 5);
    assert_eq!(scx_line.penalties.scx_dots, 5);
    assert_eq!(scx_line.penalties.window_dots, 0);
    assert_eq!(scx_line.penalties.sprite_dots, 0);
    assert_eq!(scx_line.penalties.total_growth(), scx_line.mode3_growth());

    // Line 20: SCX=5 + 1 sprite at X=8 (Y=36 covers lines 20..28).
    let spr_line = frame.line_timeline(20).expect("line 20");
    assert_eq!(spr_line.total_dots, GB_FRAME_DOTS);
    assert_eq!(spr_line.penalties.scx_dots, 5);
    assert_eq!(spr_line.penalties.sprites_selected, 1);
    assert_eq!(spr_line.penalties.sprites_fetched, 1);
    assert!(spr_line.penalties.sprite_dots >= 6);
    assert_eq!(spr_line.penalties.window_dots, 0);
    assert_eq!(
        spr_line.mode2_dots + spr_line.mode3_dots + spr_line.mode0_dots,
        GB_FRAME_DOTS
    );
    assert_eq!(spr_line.penalties.total_growth(), spr_line.mode3_growth());

    // Line 35: SCX=5 + window (WX=7, WY=30), no sprite.
    let win_line = frame.line_timeline(35).expect("line 35");
    assert_eq!(win_line.total_dots, GB_FRAME_DOTS);
    assert_eq!(win_line.penalties.scx_dots, 5);
    assert_eq!(win_line.penalties.window_triggers, 1);
    assert_eq!(win_line.penalties.window_dots, 6);
    assert_eq!(win_line.penalties.sprite_dots, 0);
    assert_eq!(win_line.mode3_growth(), 11);
    assert_eq!(win_line.penalties.total_growth(), win_line.mode3_growth());

    // Line 144: VBlank line (Mode 1 = 456 dots).
    let vb_line = frame.line_timeline(144).expect("line 144");
    assert!(vb_line.is_vblank());
    assert_eq!(vb_line.mode1_dots, GB_FRAME_DOTS);
    assert_eq!(vb_line.mode2_dots, 0);
    assert_eq!(vb_line.mode3_dots, 0);
    assert_eq!(vb_line.mode0_dots, 0);
}

#[test]
fn mid_frame_stop_resumes_without_duplicates_and_savestate_excludes_events() {
    let code: &[u8] = &[
        0x3e, 0x00, // $0150: LD A, $00
        0x3c, // $0152: INC A
        0xe0, 0x42, // $0153: LDH ($FF42), A (SCY)
        0x18, 0xfb, // $0155: JR $0152
    ];

    // Reference uninterrupted run.
    let mut uninterrupted = boot_dmg(code);
    uninterrupted.attach_debugger().unwrap();
    uninterrupted.set_gb_events(true).unwrap();
    assert_eq!(run_debug_frame(&mut uninterrupted), RunOutcome::FrameDone);
    let expected_evidence = evidence(&mut uninterrupted);
    let expected_view = uninterrupted.gb_events_view().unwrap();
    let expected_frame = expected_view.frames.last().expect("reference frame");

    // Same run with a mid-frame breakpoint at LY == 40.
    let mut stopped = boot_dmg(code);
    stopped.attach_debugger().unwrap();
    stopped.set_gb_events(true).unwrap();
    let bp = stopped
        .set_rule(Rule {
            source: GB_SM83,
            selector: RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(0x0152),
                options: RuleOptions {
                    condition: Some("LY == 40".into()),
                    once: true,
                    ..RuleOptions::default()
                },
            },
        })
        .unwrap();

    let outcome = run_debug_frame(&mut stopped);
    let RunOutcome::Stopped(reason) = outcome else {
        panic!("expected mid-frame stop at LY == 40");
    };
    assert!(!reason.field_finalized);
    assert!(reason.stops.iter().any(|s| s.rule_id == bp));

    // Mid-frame inspection exposes the open partial frame immediately.
    let partial_view = stopped.gb_events_view().unwrap();
    assert_eq!(partial_view.frames.len(), 1);
    assert_eq!(partial_view.frames[0].frame_index, None);
    assert!(!partial_view.frames[0].complete);
    assert!(!partial_view.frames[0].events.is_empty());

    // Resume to frame completion and verify bit-exact match with uninterrupted run.
    assert_eq!(run_debug_frame(&mut stopped), RunOutcome::FrameDone);
    assert_eq!(evidence(&mut stopped), expected_evidence);
    let resumed_view = stopped.gb_events_view().unwrap();
    let resumed_frame = resumed_view.frames.last().expect("resumed frame");
    assert_eq!(resumed_frame.events.len(), expected_frame.events.len());
    assert_eq!(resumed_frame.lines.len(), expected_frame.lines.len());
    for (a, b) in resumed_frame
        .events
        .iter()
        .zip(expected_frame.events.iter())
    {
        assert_eq!(
            (a.tick, a.line, a.dot, a.pc, a.bank, a.kind),
            (b.tick, b.line, b.dot, b.pc, b.bank, b.kind)
        );
    }

    // Savestate round-trip does not serialize event history and bumps capture epoch.
    let mut saved = VecStateSink(Vec::new());
    stopped
        .save_state(StateContext::SameInstance, &mut saved)
        .unwrap();
    let epoch_before_load = stopped.gb_events_view().unwrap().epoch;
    let _ = stopped
        .debug_run_until(Time::gb(stopped.cut().edge + FIELD_TICKS))
        .unwrap();
    stopped
        .load_state(StateContext::SameInstance, StateSource::Bytes(&saved.0))
        .unwrap();
    let after_load = stopped.gb_events_view().unwrap();
    assert!(after_load.epoch > epoch_before_load);
    assert!(after_load.frames.is_empty());
}
