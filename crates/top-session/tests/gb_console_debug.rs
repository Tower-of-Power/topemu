// SPDX-License-Identifier: MPL-2.0
//! Synthetic integration tests for the Game Boy / Game Boy Color homebrew
//! debug console (`#835`): opt-in `ld b,b` (`$40`) source breakpoints and
//! `ld d,d` (`$52`) inline (`$0000`) & banked-pointer (`$0001`) debug messages.

use core::num::NonZeroU64;

use top_core::gb::{CartInspect, GbConfig, GbExt};
use top_host_api::{
    CoreSession, DebugError, DomainId, ExecutionPhase, FrameOutputs, GbConsoleConfig, Probe,
    RunControl, RunOutcome, StopDetail, Time, VideoOut, WorkspaceCommand,
};
use top_session::{FrameDigests, GbSession, gb::GB_SM83};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const FIELD_TICKS: u64 = 280_896;
const MAX_MESSAGE_BYTES: usize = 4_096;

struct Sink;

impl top_host_api::AudioSink for Sink {
    fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
}

impl top_host_api::EffectSink for Sink {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

fn finalize_header(rom: &mut [u8], cart_type: u8, rom_size_code: u8, ram_code: u8) {
    rom[0x0147] = cart_type;
    rom[0x0148] = rom_size_code;
    rom[0x0149] = ram_code;
    rom[0x014d] = rom[0x0134..0x014d]
        .iter()
        .fold(0u8, |sum, &byte| sum.wrapping_sub(byte).wrapping_sub(1));
}

fn make_dmg_rom(code_at_0150: &[u8]) -> Box<[u8]> {
    let mut rom = vec![0u8; 0x8000];
    rom[0x0100..0x0103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150
    rom[0x0150..0x0150 + code_at_0150.len()].copy_from_slice(code_at_0150);
    finalize_header(&mut rom, 0x00, 0x00, 0x00);
    rom.into_boxed_slice()
}

fn emit_ld_dd_inline(code: &mut Vec<u8>, payload: &[u8], nul_terminated: bool) {
    let payload_len = payload.len() + usize::from(nul_terminated);
    let disp = u8::try_from(4 + payload_len).expect("inline payload fits jr +N");
    assert!(disp <= 0x7f, "inline jr displacement must be positive");
    code.extend_from_slice(&[0x52, 0x18, disp, 0x64, 0x64, 0x00, 0x00]);
    code.extend_from_slice(payload);
    if nul_terminated {
        code.push(0x00);
    }
}

fn emit_ld_dd_pointer(code: &mut Vec<u8>, addr: u16, bank: u16) {
    let [addr_lo, addr_hi] = addr.to_le_bytes();
    let [bank_lo, bank_hi] = bank.to_le_bytes();
    code.extend_from_slice(&[
        0x52, 0x18, 0x08, 0x64, 0x64, 0x01, 0x00, addr_lo, addr_hi, bank_lo, bank_hi,
    ]);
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
fn ld_bb_opt_in_off_by_default_stops_when_enabled_and_ignores_cb_40() {
    let code: &[u8] = &[
        0xcb, 0x40, // $0150: BIT 0, B (CB-prefixed $40 must never trigger ld b,b)
        0x3e, 0x12, // $0152: LD A, $12
        0x40, // $0154: LD B, B (first source breakpoint)
        0x3c, // $0155: INC A
        0x40, // $0156: LD B, B (second source breakpoint)
        0x18, 0xfe, // $0157: JR $0157
    ];
    let rom = make_dmg_rom(code);

    let mut baseline = GbSession::boot(GbConfig::dmg_handover(), rom.clone(), INSTANCE).unwrap();
    run_play_frame(&mut baseline);
    let expected = evidence(&mut baseline);

    // Opt-in off by default: attached debugger does not arm or stop on ld b,b.
    let mut off = GbSession::boot(GbConfig::dmg_handover(), rom.clone(), INSTANCE).unwrap();
    off.attach_debugger().unwrap();
    assert!(!off.armed());
    assert_eq!(off.gb_console_config(), Some(GbConsoleConfig::OFF));
    assert!(!off.kdebug_console().unwrap().enabled);
    assert_eq!(run_debug_frame(&mut off), RunOutcome::FrameDone);
    assert_eq!(evidence(&mut off), expected);

    // Opt-in on for ld b,b only: stops at $0154 and $0156, never at $0150 (CB 40).
    let mut on = GbSession::boot(GbConfig::dmg_handover(), rom, INSTANCE).unwrap();
    on.attach_debugger().unwrap();
    on.set_gb_console(GbConsoleConfig {
        ld_bb_break: true,
        ld_dd_messages: false,
    })
    .unwrap();
    assert!(on.armed());

    let mut hit_pcs = Vec::new();
    loop {
        match run_debug_frame(&mut on) {
            RunOutcome::FrameDone => break,
            RunOutcome::Stopped(reason) => {
                assert_eq!(reason.stops.len(), 1);
                let hit = &reason.stops[0];
                assert_eq!(hit.source, GB_SM83);
                assert_eq!(hit.rule_id, 0);
                assert_eq!(
                    hit.detail,
                    StopDetail::Event {
                        kind: 0x0040,
                        claim: "ld b,b",
                    }
                );
                let loc = hit.location.as_ref().expect("location present");
                assert_eq!(loc.bytes, [0x40]);
                hit_pcs.push(loc.pc);
            }
        }
    }
    assert_eq!(hit_pcs, [0x0154, 0x0156]);
    assert_eq!(on.system().gb_registers().a, 0x13);
    assert_eq!(evidence(&mut on), expected);
}

#[test]
fn ld_bb_at_initial_cut_stops_pending_and_resumes_cleanly() {
    let mut rom = vec![0u8; 0x8000];
    rom[0x0100] = 0x40; // $0100: LD B, B at t = 0
    rom[0x0101..0x0104].copy_from_slice(&[0x3e, 0x77, 0x18]);
    rom[0x0104] = 0xfe; // JR $0103
    finalize_header(&mut rom, 0x00, 0x00, 0x00);

    let mut session =
        GbSession::boot(GbConfig::dmg_handover(), rom.into_boxed_slice(), INSTANCE).unwrap();
    session.attach_debugger().unwrap();
    session
        .set_gb_console(GbConsoleConfig {
            ld_bb_break: true,
            ld_dd_messages: false,
        })
        .unwrap();

    let stop = session
        .debug_run_until(Time::gb(FIELD_TICKS))
        .unwrap()
        .expect("must stop at initial ld b,b");
    assert_eq!(stop.cut, Time::gb(0));
    assert_eq!(stop.stops.len(), 1);
    assert!(stop.stops[0].pending);
    assert_eq!(stop.stops[0].location.as_ref().unwrap().pc, 0x0100);

    // Resuming waives the pending stop at t = 0 and reaches the loop.
    assert!(session.debug_run_until(Time::gb(4_000)).unwrap().is_none());
    assert_eq!(session.system().gb_registers().a, 0x77);
}

#[test]
fn ld_dd_inline_messages_format_specifiers_clocks_and_digest_parity() {
    let mut code = Vec::new();
    // Bare ld d,d ($52) followed by NOP (not jr +N; $64 $64) must be ignored.
    code.extend_from_slice(&[0x52, 0x00]);
    // CB-prefixed $52 (BIT 2, D) must be ignored.
    code.extend_from_slice(&[0xcb, 0x52]);
    // Set deterministic registers & flags: A=$42, Z=1, C=1, BC=$1234, DE=$5678, HL=$9ABC, IME=0.
    code.extend_from_slice(&[
        0xf3, // DI
        0xaf, // XOR A (A=0, Z=1, N=0, H=0, C=0)
        0x37, // SCF (Z=1, N=0, H=0, C=1 => F=$90)
        0x3e, 0x42, // LD A, $42 (flags preserved: F=$90)
        0x01, 0x34, 0x12, // LD BC, $1234
        0x11, 0x78, 0x56, // LD DE, $5678
        0x21, 0xbc, 0x9a, // LD HL, $9ABC
    ]);
    // Inline without NUL terminator (bounded by jr +N).
    emit_ld_dd_inline(&mut code, b"Hello inline", false);
    // Inline with NUL terminator and register/flag/bank/escape specifiers.
    emit_ld_dd_inline(
        &mut code,
        b"50% A=%A% BC=%BC% DE=%DE% HL=%HL% Z=%Z% CY=%CY% IME=%IME% BANK=%ROMBANK% %% %UNKNOWN%",
        true,
    );
    // Reset profiling clock (%ZEROCLKS% alone emits no blank line), then 2 NOPs (8 T-cycles).
    emit_ld_dd_inline(&mut code, b"%ZEROCLKS%", true);
    code.extend_from_slice(&[0x00, 0x00]); // 2x NOP = 8 T-cycles; prior ld d,d (4) + jr (12) = 24 T-cycles
    emit_ld_dd_inline(&mut code, b"DELTA=%LASTCLKS% TOTAL=%TOTALCLKS%", false);
    // Infinite loop.
    code.extend_from_slice(&[0x18, 0xfe]);

    let rom = make_dmg_rom(&code);
    let mut baseline = GbSession::boot(GbConfig::dmg_handover(), rom.clone(), INSTANCE).unwrap();
    run_play_frame(&mut baseline);
    let expected = evidence(&mut baseline);

    // With ld d,d off, nothing is captured.
    let mut off = GbSession::boot(GbConfig::dmg_handover(), rom.clone(), INSTANCE).unwrap();
    off.attach_debugger().unwrap();
    assert_eq!(run_debug_frame(&mut off), RunOutcome::FrameDone);
    assert!(off.kdebug_console().unwrap().lines.is_empty());

    // With ld d,d on, messages are decoded and digests remain bit-identical to Play.
    let mut on = GbSession::boot(GbConfig::dmg_handover(), rom, INSTANCE).unwrap();
    on.attach_debugger().unwrap();
    on.set_gb_console(GbConsoleConfig {
        ld_bb_break: false,
        ld_dd_messages: true,
    })
    .unwrap();
    assert_eq!(run_debug_frame(&mut on), RunOutcome::FrameDone);
    assert_eq!(evidence(&mut on), expected);

    let view = on.kdebug_console().unwrap();
    assert!(view.enabled);
    assert_eq!(view.dropped, 0);
    assert_eq!(view.lines.len(), 3);
    assert_eq!(view.lines[0].at.domain, DomainId::Gb);
    assert_eq!(view.lines[0].text.as_ref(), "Hello inline");
    assert_eq!(
        view.lines[1].text.as_ref(),
        "50% A=42 BC=1234 DE=5678 HL=9ABC Z=1 CY=1 IME=0 BANK=01 % %UNKNOWN%"
    );
    let expected_total = view.lines[2].at.edge / 4;
    assert_eq!(
        view.lines[2].text.as_ref(),
        format!("DELTA=24 TOTAL={expected_total}")
    );
}

#[test]
fn ld_dd_pointer_messages_peek_unmapped_rom_banks_and_wram_safely() {
    // 64 KiB MBC1 ROM: 4 banks (0..=3). Active ROMX bank stays 1 throughout.
    let mut rom = vec![0u8; 0x1_0000];
    rom[0x0100..0x0103].copy_from_slice(&[0xc3, 0x50, 0x01]);

    // Bank 2 ($8000 physical -> $4000 logical): NUL-terminated string.
    let bank2_msg = b"From ROM bank 2\0";
    rom[0x8000..0x8000 + bank2_msg.len()].copy_from_slice(bank2_msg);
    // Bank 2 tail ($BFFC physical -> $7FFC logical): no NUL before $8000 boundary.
    let edge_msg = b"EDGE";
    rom[0xbffc..0xbffc + edge_msg.len()].copy_from_slice(edge_msg);
    // Bank 3 ($C000 physical -> $4000 logical): formatted string.
    let bank3_msg = b"Bank3 A=%A% Cur=%ROMBANK%\0";
    rom[0xc000..0xc000 + bank3_msg.len()].copy_from_slice(bank3_msg);

    let mut code = Vec::new();
    // Write "RAM!" + NUL into WRAM0 at $C000.
    code.extend_from_slice(&[
        0x21, 0x00, 0xc0, // LD HL, $C000
        0x3e, b'R', 0x22, // LD A, 'R'; LD (HL+), A
        0x3e, b'A', 0x22, // LD A, 'A'; LD (HL+), A
        0x3e, b'M', 0x22, // LD A, 'M'; LD (HL+), A
        0x3e, b'!', 0x22, // LD A, '!'; LD (HL+), A
        0xaf, 0x22, // XOR A; LD (HL+), A
        0x3e, 0x5a, // LD A, $5A
    ]);
    emit_ld_dd_pointer(&mut code, 0x4000, 2);
    emit_ld_dd_pointer(&mut code, 0x4000, 3);
    emit_ld_dd_pointer(&mut code, 0x7ffc, 2);
    emit_ld_dd_pointer(&mut code, 0x4000, 99); // Out-of-range bank: ignored cleanly.
    emit_ld_dd_pointer(&mut code, 0xc000, 0);
    code.extend_from_slice(&[0x18, 0xfe]);

    rom[0x0150..0x0150 + code.len()].copy_from_slice(&code);
    finalize_header(&mut rom, 0x01, 0x01, 0x00);

    let mut session =
        GbSession::boot(GbConfig::dmg_handover(), rom.into_boxed_slice(), INSTANCE).unwrap();
    session.attach_debugger().unwrap();
    session
        .set_gb_console(GbConsoleConfig {
            ld_bb_break: false,
            ld_dd_messages: true,
        })
        .unwrap();

    assert_eq!(run_debug_frame(&mut session), RunOutcome::FrameDone);
    // Active ROMX bank remained 1; bank-safe peeking never mutated mapper registers.
    assert_eq!(session.system().gb_cart().active_rom_banks(), [0, 1]);

    let view = session.kdebug_console().unwrap();
    let texts: Vec<&str> = view.lines.iter().map(|line| line.text.as_ref()).collect();
    assert_eq!(
        texts,
        ["From ROM bank 2", "Bank3 A=5A Cur=01", "EDGE", "RAM!",]
    );
}

#[test]
fn cgb_pointer_messages_peek_unmapped_wramx_banks_and_report_cgb_banks() {
    let mut rom = vec![0u8; 0x8000];
    rom[0x0143] = 0x80; // CGB compatible
    rom[0x0100..0x0103].copy_from_slice(&[0xc3, 0x50, 0x01]);

    let mut code = Vec::new();
    // Write "W2\0" into CGB WRAMX bank 2 at $D000.
    code.extend_from_slice(&[
        0x3e, 0x02, 0xe0, 0x70, // SVBK = 2
        0x21, 0x00, 0xd0, // LD HL, $D000
        0x3e, b'W', 0x22, // 'W'
        0x3e, b'2', 0x22, // '2'
        0xaf, 0x22, // NUL
    ]);
    // Write "W3\0" into CGB WRAMX bank 3 at $D000.
    code.extend_from_slice(&[
        0x3e, 0x03, 0xe0, 0x70, // SVBK = 3
        0x21, 0x00, 0xd0, // LD HL, $D000
        0x3e, b'W', 0x22, // 'W'
        0x3e, b'3', 0x22, // '3'
        0xaf, 0x22, // NUL
    ]);
    // Switch active banks to SVBK=1, VBK=1, then log pointers to WRAM banks 2 and 3.
    code.extend_from_slice(&[
        0x3e, 0x01, 0xe0, 0x70, // SVBK = 1
        0x3e, 0x01, 0xe0, 0x4f, // VBK = 1
    ]);
    emit_ld_dd_pointer(&mut code, 0xd000, 2);
    emit_ld_dd_pointer(&mut code, 0xd000, 3);
    emit_ld_dd_inline(&mut code, b"WB=%WRAMBANK% VB=%VRAMBANK%", true);
    code.extend_from_slice(&[0x18, 0xfe]);

    rom[0x0150..0x0150 + code.len()].copy_from_slice(&code);
    finalize_header(&mut rom, 0x00, 0x00, 0x00);

    let mut session =
        GbSession::boot(GbConfig::cgb_handover(), rom.into_boxed_slice(), INSTANCE).unwrap();
    session.attach_debugger().unwrap();
    session
        .set_gb_console(GbConsoleConfig {
            ld_bb_break: false,
            ld_dd_messages: true,
        })
        .unwrap();

    assert_eq!(run_debug_frame(&mut session), RunOutcome::FrameDone);
    let view = session.kdebug_console().unwrap();
    let texts: Vec<&str> = view.lines.iter().map(|line| line.text.as_ref()).collect();
    assert_eq!(texts, ["W2", "W3", "WB=01 VB=01"]);
}

#[test]
fn ld_dd_truncates_oversized_messages_and_splits_utf8_lines() {
    let mut rom = vec![0u8; 0x8000];
    rom[0x0100..0x0103].copy_from_slice(&[0xc3, 0x50, 0x01]);

    // Place a 4100-byte non-NUL 'A' string in ROMX bank 1 at $4000 (exceeds 4096-byte cap).
    rom[0x4000..0x4000 + MAX_MESSAGE_BYTES + 4].fill(b'A');
    rom[0x4000 + MAX_MESSAGE_BYTES + 4] = 0x00;

    // Place invalid UTF-8 and CRLF/LF multiline string at $5200.
    let multi = b"first\xff\r\nsecond\n\0";
    rom[0x5200..0x5200 + multi.len()].copy_from_slice(multi);

    let mut code = Vec::new();
    emit_ld_dd_pointer(&mut code, 0x4000, 1);
    emit_ld_dd_pointer(&mut code, 0x5200, 1);
    code.extend_from_slice(&[0x18, 0xfe]);

    rom[0x0150..0x0150 + code.len()].copy_from_slice(&code);
    finalize_header(&mut rom, 0x00, 0x00, 0x00);

    let mut session =
        GbSession::boot(GbConfig::dmg_handover(), rom.into_boxed_slice(), INSTANCE).unwrap();
    session.attach_debugger().unwrap();
    session
        .set_gb_console(GbConsoleConfig {
            ld_bb_break: false,
            ld_dd_messages: true,
        })
        .unwrap();

    assert_eq!(run_debug_frame(&mut session), RunOutcome::FrameDone);
    let view = session.kdebug_console().unwrap();
    assert_eq!(view.lines.len(), 3);
    assert_eq!(
        view.lines[0].text.as_ref(),
        format!("{} … [message truncated]", "A".repeat(MAX_MESSAGE_BYTES))
    );
    assert_eq!(view.lines[1].text.as_ref(), "first\u{fffd}");
    assert_eq!(view.lines[2].text.as_ref(), "second");
}

#[test]
fn probe_kdebug_console_lifecycle_workspace_command_checkpoint_and_integrity_gate() {
    let mut code = Vec::new();
    emit_ld_dd_inline(&mut code, b"boot ok", true);
    code.push(0x40); // ld b,b
    code.extend_from_slice(&[0x18, 0xfe]);

    let mut session =
        GbSession::boot(GbConfig::dmg_handover(), make_dmg_rom(&code), INSTANCE).unwrap();

    // Detached debugger refuses console access.
    assert_eq!(session.kdebug_console(), None);
    assert_eq!(session.gb_console_config(), None);
    assert_eq!(session.set_kdebug_console(true), Err(DebugError::Refused));
    assert_eq!(
        session.set_gb_console(GbConsoleConfig::ALL),
        Err(DebugError::Refused)
    );
    assert_eq!(session.clear_kdebug_console(), Err(DebugError::Refused));

    // Integrity mode refuses attach and console access.
    session.set_integrity_mode(true);
    assert_eq!(session.attach_debugger(), Err(DebugError::Refused));
    assert_eq!(session.set_kdebug_console(true), Err(DebugError::Refused));
    let _ = session.exit_integrity_claim();

    session.attach_debugger().unwrap();
    assert_eq!(session.clear_kdebug_console(), Err(DebugError::Unavailable));

    // Enable via Probe::set_kdebug_console(true) -> enables both ld d,d and ld b,b.
    session.set_kdebug_console(true).unwrap();
    assert_eq!(session.gb_console_config(), Some(GbConsoleConfig::ALL));
    let mut checkpoint = session.checkpoint().unwrap();

    let stop = session
        .debug_run_until(Time::gb(FIELD_TICKS))
        .unwrap()
        .expect("ld b,b must halt after ld d,d");
    assert_eq!(
        stop.stops[0].detail,
        StopDetail::Event {
            kind: 0x0040,
            claim: "ld b,b",
        }
    );
    let view = session.kdebug_console().unwrap();
    assert!(view.enabled);
    assert_eq!(view.lines.len(), 1);
    assert_eq!(view.lines[0].text.as_ref(), "boot ok");

    // Checkpoint restore triggers timeline change, clearing console history
    // while keeping opt-in configuration active.
    session.restore_checkpoint(&mut checkpoint).unwrap();
    assert_eq!(session.gb_console_config(), Some(GbConsoleConfig::ALL));
    assert!(session.kdebug_console().unwrap().lines.is_empty());

    // Running again re-emits the message, then clear removes lines while staying armed.
    let _ = session
        .debug_run_until(Time::gb(FIELD_TICKS))
        .unwrap()
        .expect("ld b,b must halt after checkpoint restore");
    assert_eq!(session.kdebug_console().unwrap().lines.len(), 1);
    session.clear_kdebug_console().unwrap();
    let cleared = session.kdebug_console().unwrap();
    assert!(cleared.enabled);
    assert!(cleared.lines.is_empty());

    // Configure via WorkspaceCommand::GbConsole and disable completely.
    WorkspaceCommand::GbConsole(GbConsoleConfig::OFF)
        .apply(&mut session)
        .unwrap();
    assert!(!session.armed());
    assert!(!session.kdebug_console().unwrap().enabled);
    assert_eq!(session.clear_kdebug_console(), Err(DebugError::Unavailable));
}
