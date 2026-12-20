// SPDX-License-Identifier: MPL-2.0
//! Synthetic SM83 programs exercising the retained Game Boy fault path.

use core::num::NonZeroU64;
use top_core::gb::GbConfig;
use top_host_api::{
    CoreSession, Probe, Time, WorkspaceCommand,
    guest::{
        GuestCpu, GuestDiagnostic, GuestDiagnosticKind as Kind, PromptContext, notice, prompt,
    },
};
use top_session::GbSession;

const DMG: GbConfig = GbConfig::dmg_handover();
const CGB: GbConfig = GbConfig::cgb_handover();
const HORIZON: u64 = 2 * 280_896;

fn session(code: &[u8], config: GbConfig, cgb: bool, cart: u8, ram: u8, bad: bool) -> GbSession {
    let mut rom = vec![0u8; 0x8000];
    rom[0x38..0x3a].copy_from_slice(&[0x18, 0xfe]); // RST vector loops.
    rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150
    rom[0x150..0x150 + code.len()].copy_from_slice(code);
    let end = 0x150 + code.len();
    rom[end..end + 2].copy_from_slice(&[0x18, 0xfe]);
    rom[0x143] = if cgb { 0x80 } else { 0 };
    rom[0x147] = cart;
    rom[0x149] = ram;
    let checksum = rom[0x134..0x14d]
        .iter()
        .fold(0u8, |sum, &byte| sum.wrapping_sub(byte).wrapping_sub(1));
    rom[0x14d] = checksum ^ u8::from(bad);
    let mut session = GbSession::boot(config, rom.into_boxed_slice(), NonZeroU64::MIN).unwrap();
    session.attach_debugger().unwrap();
    WorkspaceCommand::GbFaults(true)
        .apply(&mut session)
        .unwrap();
    session
}

fn assert_fault(mut session: GbSession, kind: Kind, expected: bool) {
    assert!(
        session
            .debug_run_until(Time::gb(HORIZON))
            .unwrap()
            .is_none()
    );
    let found = session.take_guest_diagnostics();
    assert_eq!(found, session.gb_faults_view().unwrap().found);
    let matching: Vec<&GuestDiagnostic> = found.iter().filter(|d| d.kind == kind).collect();
    assert_eq!(matching.len(), usize::from(expected), "{kind:?}: {found:?}");
    assert!(session.take_guest_diagnostics().is_empty());
    assert!(
        session
            .debug_run_until(Time::gb(HORIZON + 280_896))
            .unwrap()
            .is_none()
    );
    assert!(
        session
            .take_guest_diagnostics()
            .iter()
            .all(|d| d.kind != kind)
    );
    if let Some(d) = matching.first() {
        assert_eq!(d.cpu, GuestCpu::Sm83);
        let notice = notice(d);
        assert!(notice.body.contains("Fix:"));
        let text = prompt(
            d,
            &PromptContext {
                rom_sha1: Some("synthetic-fixture"),
                symbol: &|_, _| None,
            },
        );
        assert!(text.contains("Game Boy"));
        assert!(text.contains("synthetic-fixture"));
        assert!(text.contains(&notice.body));
    }
}

fn dmg(kind: Kind, yes: &[u8], no: &[u8]) {
    assert_fault(session(yes, DMG, false, 0, 0, false), kind, true);
    assert_fault(session(no, DMG, false, 0, 0, false), kind, false);
}

fn wait_mode(code: &mut Vec<u8>, mode: u8) {
    // LDH A,($41); AND 3; CP mode; JR NZ,back
    code.extend_from_slice(&[0xf0, 0x41, 0xe6, 3, 0xfe, mode, 0x20, 0xf8]);
}

fn wait_not_mode(code: &mut Vec<u8>, mode: u8) {
    // LDH A,($41); AND 3; CP mode; JR Z,back
    code.extend_from_slice(&[0xf0, 0x41, 0xe6, 3, 0xfe, mode, 0x28, 0xf8]);
}

fn ppu_access(config: GbConfig, cgb: bool, mode: u8, access: &[u8]) -> GbSession {
    let mut code = Vec::new();
    if mode == 1 {
        wait_not_mode(&mut code, 1);
    }
    wait_mode(&mut code, mode);
    code.extend_from_slice(access);
    session(&code, config, cgb, 0, 0, false)
}

#[test]
fn vram_write_in_mode_three() {
    for (mode, expected) in [(3, true), (1, false)] {
        assert_fault(
            ppu_access(DMG, false, mode, &[0xea, 0x00, 0x80]),
            Kind::GbVramWriteInMode3,
            expected,
        );
    }
}

#[test]
fn oam_write_while_the_ppu_owns_oam() {
    for (mode, expected) in [(3, true), (1, false)] {
        assert_fault(
            ppu_access(DMG, false, mode, &[0xea, 0x00, 0xfe]),
            Kind::GbOamWriteInLockedMode,
            expected,
        );
    }
}

#[test]
fn lcd_disabled_outside_vblank() {
    for (mode, expected) in [(3, true), (1, false)] {
        assert_fault(
            ppu_access(DMG, false, mode, &[0xaf, 0xe0, 0x40]),
            Kind::GbLcdOffOutsideVblank,
            expected,
        );
    }
}

#[test]
fn dma_ownership_depends_on_model_and_source_bus() {
    // Both CPUs keep fetching ROM after starting DMA from WRAM. DMG shares the
    // bus. CGB can still fetch ROM while DMA owns the WRAM side.
    let code = [0x3e, 0xc0, 0xe0, 0x46];
    assert_fault(
        session(&code, DMG, false, 0, 0, false),
        Kind::GbDmaBusConflict,
        true,
    );
    assert_fault(
        session(&code, CGB, true, 0, 0, false),
        Kind::GbDmaBusConflict,
        false,
    );
}

#[test]
fn oam_corruption_needs_an_idu_drive_in_the_oam_window() {
    for (high, expected) in [(0xfe, true), (0xfd, false)] {
        let mut code = vec![0x21, 0x20, high]; // LD HL,$xx20
        wait_mode(&mut code, 0);
        wait_mode(&mut code, 2);
        code.push(0x23); // INC HL
        assert_fault(
            session(&code, DMG, false, 0, 0, false),
            Kind::GbOamCorruption,
            expected,
        );
    }
}

#[test]
fn halt_bug_suppresses_the_next_fetch_increment() {
    dmg(
        Kind::GbHaltBug,
        &[0x3e, 1, 0xe0, 0x0f, 0xea, 0xff, 0xff, 0x76, 0],
        &[0x3e, 1, 0xe0, 0x0f, 0x76, 0],
    );
}

#[test]
fn sram_access_requires_an_enabled_gate() {
    assert_fault(
        session(&[0xfa, 0x00, 0xa0], DMG, false, 3, 2, false),
        Kind::GbSramDisabledAccess,
        true,
    );
    assert_fault(
        session(
            &[0x3e, 0x0a, 0xea, 0, 0, 0xfa, 0, 0xa0],
            DMG,
            false,
            3,
            2,
            false,
        ),
        Kind::GbSramDisabledAccess,
        false,
    );
}

#[test]
fn sram_gate_left_open_at_the_end_of_a_frame() {
    let enable_then_write = [0x3e, 0x0a, 0xea, 0, 0, 0xea, 0, 0xa0];
    let mut close_gate = enable_then_write.to_vec();
    close_gate.extend_from_slice(&[0xaf, 0xea, 0, 0]);
    assert_fault(
        session(&enable_then_write, DMG, false, 3, 2, false),
        Kind::GbSramLeftEnabled,
        true,
    );
    assert_fault(
        session(&close_gate, DMG, false, 3, 2, false),
        Kind::GbSramLeftEnabled,
        false,
    );
}

#[test]
fn cgb_stop_with_and_without_speed_switch_setup() {
    assert_fault(
        session(&[0x10, 0], CGB, true, 0, 0, false),
        Kind::GbInvalidSpeedSwitch,
        true,
    );
    let code = [
        0x3e, 0x30, 0xe0, 0, 0xaf, 0xea, 0xff, 0xff, 0x3c, 0xe0, 0x4d, 0x10, 0,
    ];
    assert_fault(
        session(&code, CGB, true, 0, 0, false),
        Kind::GbInvalidSpeedSwitch,
        false,
    );
}

#[test]
fn stop_on_monochrome() {
    // HALT's dummy fetch sees $10, but does not execute STOP.
    dmg(Kind::GbStopOnDmg, &[0x10, 0], &[0x76, 0x10]);
}

#[test]
fn palette_data_gate_uses_cgb_mode_three_timing() {
    for (mode, expected) in [(3, true), (1, false)] {
        assert_fault(
            ppu_access(CGB, true, mode, &[0xe0, 0x69]),
            Kind::GbCgbPaletteInMode3,
            expected,
        );
    }
}

#[test]
fn rst_38_requires_an_undriven_fetch() {
    // LD HL,$A000; LD A,$E9; LDH ($80),A; JP $FF80. The HRAM JP (HL)
    // leaves $FF on the external bus or lets it decay before the unmapped fetch.
    dmg(
        Kind::GbOpenBusRst38,
        &[0x21, 0, 0xa0, 0x3e, 0xe9, 0xe0, 0x80, 0xc3, 0x80, 0xff],
        &[0xff],
    );
}

#[test]
fn illegal_base_opcode_locks_but_cb_opcode_does_not() {
    dmg(Kind::GbIllegalOpcode, &[0xd3], &[0xcb, 0xd3]);
}

#[test]
fn uninitialised_ram_resolves_echo_and_distinguishes_hram() {
    dmg(
        Kind::GbUninitialisedRam,
        &[0xfa, 0x00, 0xc0],
        &[0xea, 0, 0xe0, 0xfa, 0, 0xc0],
    );
    dmg(
        Kind::GbUninitialisedRam,
        &[0xf0, 0x80],
        &[0xe0, 0x80, 0xf0, 0x80],
    );
}

#[test]
fn declared_bank_limit_checks_before_rom_and_ram_mirroring() {
    for (bank, expected) in [(3, true), (1, false)] {
        let code = [0x3e, bank, 0xea, 0x00, 0x20, 0xfa, 0x00, 0x40];
        assert_fault(
            session(&code, DMG, false, 0x19, 0, false),
            Kind::GbBankOutOfRange,
            expected,
        );
    }
    for (bank, expected) in [(1, true), (0, false)] {
        let code = [
            0x3e, 0x0a, 0xea, 0, 0, 0x3e, bank, 0xea, 0, 0x40, 0xfa, 0, 0xa0,
        ];
        assert_fault(
            session(&code, DMG, false, 0x1b, 2, false),
            Kind::GbBankOutOfRange,
            expected,
        );
    }
}

#[test]
fn bad_header_checksum_detected_even_with_handover_boot() {
    for bad in [true, false] {
        assert_fault(
            session(&[], DMG, false, 0, 0, bad),
            Kind::GbBadHeaderChecksum,
            bad,
        );
    }
}

#[test]
fn a_load_discards_findings_and_invalidates_cold_ram_history() {
    let mut session = session(&[0xf0, 0x80], DMG, false, 0, 0, false);
    assert!(session.gb_faults_view().unwrap().ram_armed);
    let mut checkpoint = session.checkpoint().unwrap();
    assert!(
        session
            .debug_run_until(Time::gb(HORIZON))
            .unwrap()
            .is_none()
    );
    assert_eq!(
        session.gb_faults_view().unwrap().found[0].kind,
        Kind::GbUninitialisedRam
    );
    session.restore_checkpoint(&mut checkpoint).unwrap();
    let view = session.gb_faults_view().unwrap();
    assert!(view.found.is_empty());
    assert!(!view.ram_armed);
    assert!(session.take_guest_diagnostics().is_empty());
}
