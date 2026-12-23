// SPDX-License-Identifier: MPL-2.0
//! Synthetic 6502 programs exercising the NES guest-fault observation path.

use core::num::NonZeroU64;
use top_core::nes::prelude::*;
use top_core::{
    RunOutcome, System,
    nes::{NesConfig, NesConsoleProfile, NesHostEvent},
};
use top_host_api::{
    DebugError, StateContext, Time,
    guest::{
        self, GuestAccess, GuestCpu, GuestDetail, GuestDiagnostic, GuestDiagnosticKind as Kind,
    },
};
use top_session::{NesBreak, NesMemory, NesSession, NesStep, nes::NesAccess};

const ENTRY: u16 = 0xe000;
const PRG_LEN: usize = 0x8000;
const CHR_LEN: usize = 0x2000;
const HEADER: usize = 16;

#[derive(Default)]
struct Program(Vec<u8>);

impl Program {
    fn bytes(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }

    fn pc(&self) -> u16 {
        ENTRY + u16::try_from(self.0.len()).unwrap()
    }

    fn read(&mut self, address: u16) {
        let [lo, hi] = address.to_le_bytes();
        self.bytes(&[0xad, lo, hi]);
    }

    fn write(&mut self, address: u16, value: u8) {
        let [lo, hi] = address.to_le_bytes();
        self.bytes(&[0xa9, value, 0x8d, lo, hi]);
    }

    fn status_loop(&mut self, branch: u8) {
        self.bytes(&[0x2c, 0x02, 0x20, branch, 0xfb]);
    }

    fn wait_until_warm(&mut self) {
        // The gate releases on pre-render after the first VBlank.
        self.status_loop(0x10);
        self.status_loop(0x10);
    }

    fn image(&self, mapper: u8, submapper: u8, battery: bool, opaque: bool) -> Vec<u8> {
        let mut image = vec![0; HEADER + PRG_LEN + CHR_LEN];
        image[..4].copy_from_slice(b"NES\x1a");
        image[4] = 2;
        image[5] = 1;
        image[6] = ((mapper & 0x0f) << 4) | (u8::from(battery) << 1);
        image[7] = (mapper & 0xf0) | 8;
        image[8] = submapper << 4;
        image[10] = if battery { 0x70 } else { 0 };
        let start = HEADER + PRG_LEN - 0x2000;
        let end = start + self.0.len();
        image[start..end].copy_from_slice(&self.0);
        let halt = self.pc().to_le_bytes();
        image[end..end + 3].copy_from_slice(&[0x4c, halt[0], halt[1]]);
        let vectors = HEADER + PRG_LEN - 6;
        image[vectors..vectors + 2].copy_from_slice(&halt);
        image[vectors + 2..vectors + 4].copy_from_slice(&ENTRY.to_le_bytes());
        image[vectors + 4..vectors + 6].copy_from_slice(&halt);
        if opaque {
            image[HEADER + PRG_LEN..][..8].fill(0xff);
        }
        image
    }
}

fn boot(image: &[u8], profile: NesConsoleProfile) -> NesSession {
    let system =
        System::nes_power_on_ines(NesConfig::new(profile), image, NonZeroU64::MIN).unwrap();
    NesSession::from_system(system)
}

fn ntsc(program: &Program) -> NesSession {
    boot(
        &program.image(0, 0, false, false),
        NesConsoleProfile::Nes001,
    )
}

fn pair(image: &[u8], profile: NesConsoleProfile, frames: usize) -> NesSession {
    let mut baseline = boot(image, profile);
    let mut watched = boot(image, profile);
    assert!(!baseline.nes_faults_enabled());
    watched.set_nes_faults(true).unwrap();
    for _ in 0..frames {
        baseline.run_frame().unwrap();
        watched.run_frame().unwrap();
        assert_eq!(baseline.cut(), watched.cut());
        assert_eq!(
            baseline.state_hash().unwrap(),
            watched.state_hash().unwrap()
        );
        assert_eq!(
            baseline.retained_output().pcm(),
            watched.retained_output().pcm()
        );
    }
    assert!(baseline.take_guest_diagnostics().is_empty());
    watched
}

fn find(session: &NesSession, kind: Kind) -> Option<GuestDiagnostic> {
    session
        .nes_faults_view()
        .unwrap()
        .found
        .into_iter()
        .find(|d| d.kind == kind)
}

fn assert_report(session: &NesSession, kind: Kind, address: u16, access: GuestAccess) {
    let diagnostic = find(session, kind).unwrap_or_else(|| panic!("missing {}", kind.id()));
    assert_eq!(diagnostic.address, u32::from(address));
    assert_eq!(diagnostic.access, access);
    assert!(kind.is_nes());
    let notice = guest::notice(&diagnostic);
    let prompt = guest::prompt(
        &diagnostic,
        &guest::PromptContext {
            rom_sha1: Some("0123456789abcdef0123456789abcdef01234567"),
            symbol: &|cpu, _| (cpu == GuestCpu::Rp2a03).then(|| String::from("fixture")),
        },
    );
    assert!(!notice.title.is_empty());
    assert!(notice.body.contains(&format!("${address:04X}")));
    assert!(prompt.contains(notice.title));
    assert!(prompt.contains(&notice.body));
    assert!(prompt.contains(kind.id()));
    assert!(prompt.contains("ROM SHA-1: 0123456789abcdef0123456789abcdef01234567"));
    assert!(prompt.contains("(fixture)"));
}

#[test]
fn mirrored_ppuaddr_and_ppudata_warn_only_on_rendering_lines() {
    for address in [0x3ffe, 0x2007] {
        for mask in [0, 0x08, 0x10] {
            let mut program = Program::default();
            program.wait_until_warm();
            program.write(0x2001, mask);
            let loop_at = program.pc().to_le_bytes();
            program.write(address, 0x20);
            program.bytes(&[0x4c, loop_at[0], loop_at[1]]);
            let session = pair(
                &program.image(0, 0, false, false),
                NesConsoleProfile::Nes001,
                3,
            );
            let kind = Kind::NesPpuWriteWhileRendering;
            if mask == 0 {
                assert!(find(&session, kind).is_none());
            } else {
                assert_report(&session, kind, address, GuestAccess::Write);
            }
        }
    }
}

#[test]
fn sprite_memory_writes_warn_only_on_rendering_lines() {
    let kind = Kind::NesOamWriteWhileRendering;
    for address in [0x2003, 0x3ffc, 0x4014] {
        for mask in [0, 0x10] {
            let mut program = Program::default();
            program.wait_until_warm();
            program.write(0x2001, mask);
            let loop_at = program.pc().to_le_bytes();
            program.write(address, 0x02);
            program.bytes(&[0x4c, loop_at[0], loop_at[1]]);
            let session = pair(
                &program.image(0, 0, false, false),
                NesConsoleProfile::Nes001,
                3,
            );
            if mask == 0 {
                assert!(find(&session, kind).is_none());
            } else {
                assert_report(&session, kind, address, GuestAccess::Write);
            }
        }
    }
}

#[test]
fn rendering_turned_off_in_sprite_evaluation_warns() {
    let kind = Kind::NesRenderingOffInEvaluation;
    // The loop moves by 45 dots each time, so it reaches the evaluation dots.
    let mut program = Program::default();
    program.wait_until_warm();
    let loop_at = program.pc().to_le_bytes();
    program.write(0x2001, 0x18);
    program.write(0x2001, 0);
    program.bytes(&[0x4c, loop_at[0], loop_at[1]]);
    let session = pair(
        &program.image(0, 0, false, false),
        NesConsoleProfile::Nes001,
        3,
    );
    assert_report(&session, kind, 0x2001, GuestAccess::Write);
    let GuestDetail::Nes { line, dot, .. } = find(&session, kind).unwrap().detail else {
        panic!("NES detail");
    };
    assert!(line < 240 && (65..=256).contains(&dot));

    let mut program = Program::default();
    program.wait_until_warm();
    program.write(0x2001, 0x18);
    program.status_loop(0x10);
    program.write(0x2001, 0);
    let session = pair(
        &program.image(0, 0, false, false),
        NesConsoleProfile::Nes001,
        4,
    );
    assert!(find(&session, kind).is_none());
}

#[test]
fn the_warm_up_rule_uses_the_ppu_write_gate() {
    for (address, gated) in [
        (0x2000, true),
        (0x2001, true),
        (0x2005, true),
        (0x3ffe, true),
        (0x2003, false),
        (0x2004, false),
        (0x2007, false),
    ] {
        let mut program = Program::default();
        program.write(address, 0x80);
        let session = pair(
            &program.image(0, 0, false, false),
            NesConsoleProfile::Nes001,
            1,
        );
        let kind = Kind::NesPpuWriteDuringWarmUp;
        if gated {
            assert_report(&session, kind, address, GuestAccess::Write);
        } else {
            assert!(find(&session, kind).is_none());
        }
        assert!(find(&session, Kind::NesNmiEnabledInVblank).is_none());
    }
}

#[test]
fn uninitialised_wram_uses_physical_mirrors_and_consumed_reads() {
    let kind = Kind::NesUninitialisedRam;
    for written in [false, true] {
        let mut program = Program::default();
        if written {
            program.write(0x0807, 0x42);
        }
        // Unused indexed dummy read of $0007, resolved read from $0107.
        program.write(0x0107, 0x11);
        program.bytes(&[0xa2, 8, 0xbd, 0xff, 0x00]);
        program.read(0x1807);
        let session = pair(
            &program.image(0, 0, false, false),
            NesConsoleProfile::Nes001,
            1,
        );
        if written {
            assert!(find(&session, kind).is_none());
        } else {
            assert_report(&session, kind, 0x1807, GuestAccess::Read);
        }
    }
}

#[test]
fn oam_dma_consumes_the_mirrored_ram_source() {
    let mut program = Program::default();
    program.write(0x4014, 0x08);
    let session = pair(
        &program.image(0, 0, false, false),
        NesConsoleProfile::Nes001,
        1,
    );
    let diagnostic = find(&session, Kind::NesUninitialisedRam).unwrap();
    assert_eq!(diagnostic.address, 0x0800);
    assert_eq!(diagnostic.access, GuestAccess::Read);
    assert!(matches!(
        diagnostic.detail,
        GuestDetail::Nes { pc: None, .. }
    ));
}

#[test]
fn controller_consensus_requires_a_fresh_poll_of_the_same_port() {
    let kind = Kind::NesDmcControllerRead;
    for (profile, dmc, strobe_again, expected) in [
        (NesConsoleProfile::Nes001, true, true, false),
        (NesConsoleProfile::Nes001, true, false, true),
        (NesConsoleProfile::Nes001, false, false, false),
        (NesConsoleProfile::PalNes, true, false, false),
        (NesConsoleProfile::Dendy, true, false, false),
    ] {
        let mut program = Program::default();
        if dmc {
            program.write(0x4010, 0x4f);
            program.write(0x4013, 0x1f);
            program.write(0x4015, 0x10);
        }
        let poll = program.pc();
        program.write(0x4016, 1);
        program.write(0x4016, 0);
        program.read(0x4016);
        if strobe_again {
            program.bytes(&[0x29, 1, 0x85, 0]); // AND #1; STA $00
            program.write(0x4016, 1);
            program.write(0x4016, 0);
            program.read(0x4016);
            program.bytes(&[0x29, 1, 0xc5, 0]); // AND #1; CMP $00
            let retry = poll.wrapping_sub(program.pc() + 2).to_le_bytes()[0];
            program.bytes(&[0xd0, retry]);
        }
        let session = pair(&program.image(0, 0, false, false), profile, 1);
        if expected {
            assert_report(&session, kind, 0x4016, GuestAccess::Read);
        } else {
            assert!(find(&session, kind).is_none());
        }
    }
}

#[test]
fn consecutive_serial_bits_and_the_other_port_do_not_form_consensus() {
    let mut program = Program::default();
    program.write(0x4013, 0x1f);
    program.write(0x4015, 0x10);
    program.write(0x4016, 1);
    program.write(0x4016, 0);
    program.read(0x4017);
    program.read(0x4017);
    program.write(0x4016, 1);
    program.write(0x4016, 0);
    program.read(0x4016);
    let session = pair(
        &program.image(0, 0, false, false),
        NesConsoleProfile::Nes001,
        1,
    );
    assert_report(
        &session,
        Kind::NesDmcControllerRead,
        0x4017,
        GuestAccess::Read,
    );
}

#[test]
fn mismatched_controller_acquisitions_need_a_matching_retry() {
    for retry in [false, true] {
        let mut program = Program::default();
        program.write(0x4013, 0x1f);
        program.write(0x4015, 0x10);
        program.write(0x4016, 1);
        program.write(0x4016, 0);
        program.read(0x4016);
        program.bytes(&[0xea; 64]);
        for _ in 0..=u8::from(retry) {
            program.write(0x4016, 1);
            program.write(0x4016, 0);
            program.read(0x4016);
        }
        let mut session = ntsc(&program);
        session.set_nes_faults(true).unwrap();
        let m2 = NesConsoleProfile::Nes001.timebase().cpu_ticks();
        session
            .push_port_event(
                Some(Time::nes(80 * m2)),
                NesHostEvent::Pad {
                    port: 0,
                    buttons: 1,
                },
            )
            .unwrap();
        session.run_frame().unwrap();
        assert_eq!(find(&session, Kind::NesDmcControllerRead).is_some(), !retry);
    }
}

#[test]
fn unstable_opcodes_must_be_fetched_for_execution() {
    let kind = Kind::NesUnstableOpcode;
    let opcodes: [(u8, &[u8]); 7] = [
        (0x8b, &[0]),
        (0xab, &[0; 1]),
        (0x93, &[1; 1]),
        (0x9b, &[0, 0x60]),
        (0x9c, &[0, 0x60]),
        (0x9e, &[0, 0x60]),
        (0x9f, &[0, 0x60]),
    ];
    for (opcode, operands) in opcodes {
        let mut program = Program::default();
        program.bytes(&[opcode]);
        program.bytes(operands);
        let session = pair(
            &program.image(0, 0, false, false),
            NesConsoleProfile::Nes001,
            1,
        );
        assert_report(&session, kind, ENTRY, GuestAccess::Fetch);
    }
    // $8B is an immediate operand; the executed undocumented LAX is stable.
    let mut program = Program::default();
    program.bytes(&[0xa9, 0x8b, 0xaf, 0, 0xe1]);
    let session = pair(
        &program.image(0, 0, false, false),
        NesConsoleProfile::Nes001,
        1,
    );
    assert!(find(&session, kind).is_none());
}

#[test]
fn nmi_enable_uses_a_rising_edge_and_the_current_vblank_flag() {
    for pending in [false, true] {
        let mut program = Program::default();
        program.wait_until_warm();
        if pending {
            // 24 iterations of a 256-count DEX loop, about 30,840 CPU
            // cycles. This lands inside the next VBlank, with no status reads.
            program.bytes(&[0xa0, 24, 0xa2, 0, 0xca, 0xd0, 0xfd, 0x88, 0xd0, 0xf8]);
        }
        program.write(0x2000, 0x80);
        let session = pair(
            &program.image(0, 0, false, false),
            NesConsoleProfile::Nes001,
            4,
        );
        let kind = Kind::NesNmiEnabledInVblank;
        if pending {
            assert_report(&session, kind, 0x2000, GuestAccess::Write);
        } else {
            assert!(find(&session, kind).is_none());
        }
    }
}

#[test]
fn mmc3_pattern_table_rule_checks_armed_irq_and_sprite_size() {
    for (ctrl, enable, expected) in [
        (0x10, true, true),
        (0x10, false, false),
        (0x08, true, false),
        (0x30, true, false),
    ] {
        let mut program = Program::default();
        program.write(0x4017, 0x40); // Inhibit the APU frame IRQ.
        program.wait_until_warm();
        program.write(0x2000, ctrl);
        program.write(0x2001, 0x1e);
        program.write(0xc000, 2);
        program.write(0xc001, 0);
        program.write(if enable { 0xe001 } else { 0xe000 }, 0);
        let session = pair(
            &program.image(4, 0, false, true),
            NesConsoleProfile::Nes001,
            4,
        );
        let kind = Kind::NesMmc3InvertedPatternTables;
        if expected {
            assert_report(&session, kind, 0xe001, GuestAccess::Write);
        } else {
            assert!(find(&session, kind).is_none());
        }
        if ctrl == 0x08 {
            assert_ne!(session.system().nes_debug_view().state().signals & 1, 0);
        }
    }
}

#[test]
fn sprite_zero_miss_requires_repeated_visible_hit_polling() {
    for (branch, opaque, expected) in [
        (0x50, false, true),
        (0x50, true, false),
        (0x10, false, false),
    ] {
        let mut program = Program::default();
        program.wait_until_warm();
        program.write(0x2001, 0x1e);
        program.status_loop(branch);
        let session = pair(
            &program.image(0, 0, false, opaque),
            NesConsoleProfile::Nes001,
            3,
        );
        let kind = Kind::NesSpriteZeroMiss;
        if expected {
            assert_report(&session, kind, 0x2002, GuestAccess::Read);
        } else {
            assert!(find(&session, kind).is_none());
        }
        if opaque {
            assert_ne!(session.system().nes_debug_view().state().signals & 4, 0);
        }
    }
}

fn battery_setup(program: &mut Program, mapper: u8, enabled: bool) {
    match mapper {
        1 => {
            // MMC1 PRG register bit 4 is serially written last.
            for bit in [0, 0, 0, 0, u8::from(!enabled)] {
                program.write(0xe000, bit);
            }
        }
        4 => program.write(0xa001, if enabled { 0x80 } else { 0xc0 }),
        23 => program.write(0x9002, u8::from(enabled)),
        69 => {
            program.write(0x8000, 8);
            program.write(0xa000, if enabled { 0xc0 } else { 0x80 });
        }
        _ => unreachable!("fixture must choose a gated board"),
    }
}

#[test]
fn battery_ram_rule_uses_each_mappers_write_gate() {
    for (mapper, submapper, label) in [
        (1, 0, "MMC1"),
        (4, 0, "MMC3/MMC6"),
        (23, 1, "VRC2/4"),
        (69, 0, "FME-7"),
    ] {
        for (battery, enabled) in [(true, false), (true, true), (false, false)] {
            let mut program = Program::default();
            battery_setup(&mut program, mapper, enabled);
            program.write(0x6000, 0x42);
            let image = program.image(mapper, submapper, battery, false);
            let session = pair(&image, NesConsoleProfile::Nes001, 1);
            let kind = Kind::NesBatteryRamWriteBlocked;
            if battery && !enabled {
                assert_report(&session, kind, 0x6000, GuestAccess::Write);
                assert!(matches!(
                    find(&session, kind).unwrap().detail,
                    GuestDetail::Nes { mapper: Some(name), .. } if name == label
                ));
            } else {
                assert!(find(&session, kind).is_none());
            }
            if battery {
                assert_eq!(
                    session.system().nes_battery_ram().unwrap()[0],
                    if enabled { 0x42 } else { 0 }
                );
            }
        }
    }
}

#[test]
fn late_start_and_restore_at_tick_zero_do_not_arm_ram() {
    let mut program = Program::default();
    program.bytes(&[0xea; 32]);
    program.read(7);
    let kind = Kind::NesUninitialisedRam;

    let mut in_reset = ntsc(&program);
    assert!(!in_reset.advance_to(Time::nes(50)).unwrap());
    in_reset.set_nes_faults(true).unwrap();
    assert!(in_reset.nes_faults_view().unwrap().ram_armed);
    in_reset.run_frame().unwrap();
    assert!(find(&in_reset, kind).is_some());

    let mut late = ntsc(&program);
    assert!(!late.advance_to(Time::nes(350)).unwrap());
    late.set_nes_faults(true).unwrap();
    assert!(!late.nes_faults_view().unwrap().ram_armed);
    late.run_frame().unwrap();
    assert!(find(&late, kind).is_none());

    for context in [StateContext::SameBinary, StateContext::File] {
        let mut restored = ntsc(&program);
        let state = restored.save_bytes(context).unwrap();
        restored.set_nes_faults(true).unwrap();
        assert!(restored.nes_faults_view().unwrap().ram_armed);
        restored.run_frame().unwrap();
        assert!(find(&restored, kind).is_some());
        restored.load_bytes(context, &state).unwrap();
        assert!(!restored.nes_faults_view().unwrap().ram_armed);
        assert!(restored.take_guest_diagnostics().is_empty());
        restored.set_nes_faults(false).unwrap();
        assert_eq!(restored.nes_faults_view(), Err(DebugError::Unavailable));
        restored.set_nes_faults(true).unwrap();
        assert!(!restored.nes_faults_view().unwrap().ram_armed);
        restored.run_frame().unwrap();
        assert!(find(&restored, kind).is_none());
    }
}

#[test]
fn debugger_edits_disarm_ram_without_stopping_the_other_rules() {
    let mut program = Program::default();
    program.bytes(&[0xea, 0xea, 0x8b, 0xff]);
    program.read(7);
    let mut session = ntsc(&program);
    session.set_nes_faults(true).unwrap();
    session.nes_step(NesStep::Instruction).unwrap();
    assert!(session.nes_faults_view().unwrap().ram_armed);
    session.nes_edit(&[(NesMemory::Wram, 3, 0x42)]).unwrap();
    assert!(!session.nes_faults_view().unwrap().ram_armed);
    session.run_frame().unwrap();
    assert!(find(&session, Kind::NesUninitialisedRam).is_none());
    assert!(find(&session, Kind::NesUnstableOpcode).is_some());
}

#[test]
fn warm_reset_preserves_ram_provenance_and_the_written_bitmap() {
    for address in [7, 8] {
        let mut program = Program::default();
        // X survives warm reset. Only the cold entry writes the mirrored byte.
        program.bytes(&[
            0xe0, 1, 0xf0, 10, 0xa2, 1, 0xa9, 0x42, 0x8d, 7, 8, 0x4c, 0x0b, 0xe0,
        ]);
        program.read(address);
        let mut session = ntsc(&program);
        session.set_nes_faults(true).unwrap();
        session.advance_to(Time::nes(1500)).unwrap();
        assert!(session.nes_faults_view().unwrap().ram_armed);
        session.push_port_event(None, NesHostEvent::Reset).unwrap();
        session.run_frame().unwrap();
        assert!(session.nes_faults_view().unwrap().ram_armed);
        assert_eq!(
            find(&session, Kind::NesUninitialisedRam).is_some(),
            address == 8
        );
    }
}

#[test]
fn watchpoint_tie_pass_cannot_publish_a_fault_from_the_exclusive_cut() {
    let mut program = Program::default();
    program.read(7);
    let mut session = ntsc(&program);
    session.set_nes_faults(true).unwrap();
    let id = session
        .nes_breakpoint(
            NesBreak::Memory {
                space: NesMemory::CpuBus,
                range: usize::from(ENTRY)..=usize::from(ENTRY),
                access: NesAccess::Execute,
            },
            None,
        )
        .unwrap();
    let mut baseline = ntsc(&program);
    baseline
        .nes_breakpoint(
            NesBreak::Memory {
                space: NesMemory::CpuBus,
                range: usize::from(ENTRY)..=usize::from(ENTRY),
                access: NesAccess::Execute,
            },
            None,
        )
        .unwrap();

    let until = Time::nes(2000);
    let hit = session.nes_debug_continue(until).unwrap();
    assert!(matches!(hit.outcome, RunOutcome::Stopped { .. }));
    baseline.nes_debug_continue(until).unwrap();
    assert_eq!(
        session.state_hash().unwrap(),
        baseline.state_hash().unwrap()
    );
    assert!(session.take_guest_diagnostics().is_empty());

    session.nes_clear_breakpoint(id).unwrap();
    session.nes_debug_continue(until).unwrap();
    assert_report(&session, Kind::NesUninitialisedRam, 7, GuestAccess::Read);
    assert_eq!(session.take_guest_diagnostics().len(), 1);
    assert!(session.take_guest_diagnostics().is_empty());
    session.clear_nes_faults().unwrap();
    assert!(session.nes_faults_view().unwrap().found.is_empty());
    assert!(session.nes_faults_view().unwrap().ram_armed);
}

#[test]
fn run_ahead_does_not_report_faults_from_a_predicted_field() {
    let mut program = Program::default();
    program.status_loop(0x10);
    program.bytes(&[0x8b, 0xff]);
    let mut session = ntsc(&program);
    session.set_run_ahead(1).unwrap();
    session.set_nes_faults(true).unwrap();
    session.run_frame().unwrap();
    assert!(session.take_guest_diagnostics().is_empty());
    session.run_frame().unwrap();
    assert!(find(&session, Kind::NesUnstableOpcode).is_some());
    assert!(session.nes_faults_view().unwrap().ram_armed);
}
