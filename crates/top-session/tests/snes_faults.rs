// SPDX-License-Identifier: MPL-2.0
//! Synthetic programs for the batch 1 SNES guest diagnostics (#967).

use core::num::NonZeroU64;
use top_core::{
    System, Time,
    snes::{
        Board, BusBeat, Memory, Snes, SnesDebugExt, SnesExt, SnesStateExt, board::PowerOnPolicy,
        cart::Mapper, witness::BusSource,
    },
};
use top_host_api::{
    Probe, RegisterPoke,
    guest::{
        GuestAccess, GuestDetail, GuestDiagnostic, GuestDiagnosticKind as Kind, PromptContext,
        notice, prompt,
    },
    snes::{ARAM, SMP},
};
use top_session::SnesDebugSession;

fn boot(board: Board, program: &[u8]) -> SnesDebugSession {
    let mut image = vec![0; 0x8000];
    image[..program.len()].copy_from_slice(program);
    image[0x7ffc..0x7ffe].copy_from_slice(&0x8000u16.to_le_bytes());
    let system = System::<Snes>::snes_boot(
        board,
        Mapper::LoRom {
            lower_rom: false,
            full_sram: false,
        },
        image.into_boxed_slice(),
        0,
        PowerOnPolicy::Zeroed,
        NonZeroU64::MIN,
    )
    .unwrap();
    SnesDebugSession::new(system)
}

fn stores(program: &mut Vec<u8>, values: &[(u16, u8)]) {
    for &(address, value) in values {
        let [lo, hi] = address.to_le_bytes();
        program.extend([0xa9, value, 0x8d, lo, hi]); // LDA #value / STA address
    }
}

fn channel(program: &mut Vec<u8>, channel: u8, config: [u8; 7]) {
    let base = 0x4300 + u16::from(channel) * 0x10;
    for (register, value) in (base..).zip(config) {
        stores(program, &[(register, value)]);
    }
}

fn run(session: &mut SnesDebugSession, edge: u64) {
    assert_eq!(session.run_until(Time::snes_master(edge)).unwrap(), None);
}

fn take(session: &mut SnesDebugSession, kind: Kind) -> GuestDiagnostic {
    session
        .take_guest_diagnostics()
        .into_iter()
        .find(|diagnostic| diagnostic.kind == kind)
        .unwrap_or_else(|| panic!("missing {}", kind.id()))
}

const BLOCKED_VRAM: &[u8] = &[
    0xa9, 0x0f, 0x8d, 0x00, 0x21, // Release force blank
    0xa9, 0x80, 0x8d, 0x15, 0x21, // Increment VMADD on high lane
    0xa9, 0xc3, 0x8d, 0x19, 0x21, // Write high lane of word zero
    0xdb,
];

#[test]
fn active_vram_write_reports_blocked_lane_and_raster() {
    let mut session = boot(Board::default(), BLOCKED_VRAM);
    session.set_guest_diagnostics(true);
    run(&mut session, 1_000);

    let diagnostic = take(&mut session, Kind::SnesVramBlocked);
    let strobe = session.system().snes_last_ppu_write(0x2119).unwrap();
    assert_eq!(diagnostic.at, strobe.master);
    assert_eq!(diagnostic.address, 0x2119);
    assert!(matches!(
        diagnostic.detail,
        GuestDetail::SnesPpu {
            requested: 1,
            actual: None,
            v: 0,
            ..
        }
    ));
    assert_eq!(session.system().snes_memory(Memory::Vram)[1], 0);
    let card = notice(&diagnostic);
    assert!(card.body.contains("S-CPU wrote to $2119"));
    assert!(card.body.contains("VRAM byte $0001 was blocked"));
}

#[test]
fn active_cgram_pair_lands_at_backdrop_and_notice_names_both_bytes() {
    let mut program = Vec::new();
    stores(&mut program, &[(0x2100, 0x0f)]);
    program.extend([0xea; 104]); // Cross into the visible part of V=1.
    stores(
        &mut program,
        &[(0x2121, 0x38), (0x2122, 0xab), (0x2122, 0x4c)],
    );
    program.push(0xdb);
    let mut session = boot(Board::default(), &program);
    session.set_guest_diagnostics(true);
    run(&mut session, 2_500);

    let diagnostic = take(&mut session, Kind::SnesCgramRedirect);
    let cgram = session.system().snes_memory(Memory::Cgram);
    assert_eq!(&cgram[..2], &[0xab, 0x4c]);
    assert_eq!(&cgram[0x70..0x72], &[0, 0]);
    assert!(matches!(
        diagnostic.detail,
        GuestDetail::SnesPpu {
            requested: 0x70,
            actual: Some(0),
            v: 1,
            h_clock: 88..=1095,
            ..
        }
    ));
    let card = notice(&diagnostic);
    assert!(card.body.contains("landed at CGRAM bytes $000–$001"));
    assert!(!card.body.contains("dropped"));
    let copied = prompt(
        &diagnostic,
        &PromptContext {
            rom_sha1: None,
            symbol: &|_, _| None,
        },
    );
    assert!(copied.contains(&card.body));
}

#[test]
fn active_oam_write_lands_in_the_evaluation_entry_high_byte() {
    let mut program = Vec::new();
    stores(&mut program, &[(0x2100, 0x0f)]);
    program.extend([0xea; 104]);
    stores(&mut program, &[(0x2102, 0x20), (0x2104, 0xa5)]);
    program.push(0xdb);
    let mut session = boot(Board::default(), &program);
    session.set_guest_diagnostics(true);
    run(&mut session, 2_500);

    let diagnostic = take(&mut session, Kind::SnesOamRedirect);
    let strobe = session.system().snes_last_ppu_write(0x2104).unwrap();
    assert!((1..=255).contains(&strobe.dot));
    let expected = 0x200 + u32::from(strobe.dot / 8);
    let oam = session.system().snes_memory(Memory::Oam);
    assert_eq!(oam[usize::try_from(expected).unwrap()], 0xa5);
    assert_eq!(oam[0x40], 0);
    assert!(
        matches!(diagnostic.detail, GuestDetail::SnesPpu { requested: 0x40, actual: Some(byte), .. } if byte == expected)
    );
    let card = notice(&diagnostic);
    assert!(
        card.body
            .contains(&format!("landed at OAM high-table byte ${expected:03X}"))
    );
    assert!(!card.body.contains("dropped"));
}

#[test]
fn wram_dma_conflict_reports_the_effect_in_each_direction() {
    for reverse in [false, true] {
        let mut program = Vec::new();
        stores(
            &mut program,
            &[
                (0x2181, 0x00),
                (0x2182, 0x11),
                (0x2183, 0),
                (0x1000, 0x42),
                (0x1100, 0x37),
            ],
        );
        channel(
            &mut program,
            0,
            [u8::from(reverse) << 7, 0x80, 0x00, 0x10, 0x7e, 1, 0],
        );
        stores(&mut program, &[(0x420b, 1)]);
        program.push(0xdb);
        let mut session = boot(Board::default(), &program);
        session.set_guest_diagnostics(true);
        run(&mut session, 2_000);

        let diagnostic = take(&mut session, Kind::SnesWramDmaConflict);
        assert!(
            matches!(diagnostic.detail, GuestDetail::SnesDma { reverse: direction, .. } if direction == reverse)
        );
        assert_eq!(diagnostic.address, 0x7e_1000);
        assert_eq!(session.system().snes_peek(0x2180), Some(0x37)); // WMADD still points there.
        assert_eq!(
            session.system().snes_peek(0x7e_1000),
            Some(if reverse { 0xff } else { 0x42 })
        );
        let card = notice(&diagnostic);
        assert!(card.body.contains(if reverse {
            "was written to WRAM"
        } else {
            "write to WMDATA ($2180) was suppressed"
        }));
    }
}

fn collision_program(count: u8) -> Vec<u8> {
    let mut program = Vec::new();
    channel(&mut program, 0, [0, 0x26, 0, 0x10, 0x7e, 0, 0]);
    channel(&mut program, 1, [0, 0x26, 0, 0x11, 0x7e, count, 0]);
    stores(&mut program, &[(0x420c, 1), (0x420b, 2)]);
    program.push(0xdb);
    program
}

#[test]
fn rev1_halts_only_when_the_last_mdma_byte_hits_the_hdma_request() {
    let mut timing = boot(Board::NtscShvc111, &collision_program(1));
    let mut first = None;
    assert_eq!(
        timing
            .run_until_observed(Time::snes_master(1_200), &mut |beat| {
                if beat.source == BusSource::Mdma(1) && beat.write {
                    first = Some(beat.at.edge);
                }
            })
            .unwrap(),
        None
    );
    let first = first.unwrap();
    assert!((570..=1104).contains(&first));
    assert_eq!((1104 - first) % 8, 0);
    let count = u8::try_from((1104 - first) / 8 + 1).unwrap();
    let program = collision_program(count);
    for board in [Board::NtscShvc111, Board::Ntsc3Chip213] {
        let mut session = boot(board, &program);
        session.set_guest_diagnostics(true);
        run(&mut session, 1_400);
        let found = session.take_guest_diagnostics();
        let rev1 = board == Board::NtscShvc111;
        assert_eq!(session.system().snes_dma_halted(), rev1);
        assert_eq!(
            found
                .iter()
                .any(|d| d.kind == Kind::SnesDmaRevision && d.at == 1104),
            rev1
        );
    }
}

#[test]
fn scpu_a_inidisp_hdma_suppresses_the_next_mdma() {
    let mut program = Vec::new();
    stores(&mut program, &[(0x1000, 1), (0x1001, 0x0f)]);
    channel(&mut program, 0, [0, 0, 0, 0x10, 0x7e, 0, 0]);
    channel(&mut program, 1, [0, 0x26, 0, 0x11, 0x7e, 1, 0]);
    stores(&mut program, &[(0x420c, 1)]);
    program.extend([
        0xad, 0x12, 0x42, 0x10, 0xfb, // Wait for VBlank
        0xad, 0x12, 0x42, 0x30, 0xfb, // Wait for active field
    ]);
    program.extend([0xea; 128]); // HDMA has time to write INIDISP on line zero.
    stores(&mut program, &[(0x420b, 2)]);
    program.push(0xdb);
    for board in [Board::NtscShvc211, Board::Ntsc3Chip213] {
        let mut session = boot(board, &program);
        session.set_guest_diagnostics(true);
        run(&mut session, 362_000);
        let found = session.take_guest_diagnostics();
        let failed = board == Board::NtscShvc211;
        assert_eq!(
            session
                .system()
                .snes_last_ppu_write(0x2100)
                .unwrap()
                .source(),
            BusSource::Hdma(0)
        );
        assert_eq!(
            session.dma_channel(1).unwrap().registers[5],
            u8::from(failed)
        );
        assert_eq!(
            found
                .iter()
                .any(|d| d.kind == Kind::SnesDmaRevision && d.address == 0x420b),
            failed
        );
    }
}

#[test]
fn arithmetic_registers_used_before_the_result_is_ready_are_reported() {
    let multiply = [(0x4202u16, 0x17u8), (0x4203, 3)];
    let divide = [(0x4204u16, 0x34u8), (0x4205, 0x12), (0x4206, 3)];
    // Three cycles of LDA absolute complete before its data read.
    for (setup, port, cycles) in [
        (&multiply[..], 0x16u8, 8u8),
        (&divide[..], 0x14, 16),
        (&divide[..], 0x16, 16),
    ] {
        let mut program = Vec::new();
        stores(&mut program, setup);
        let mut patient = program.clone();
        program.extend([0xad, port, 0x42, 0xdb]);
        let mut session = boot(Board::default(), &program);
        session.set_guest_diagnostics(true);
        run(&mut session, 2_000);
        let early = take(&mut session, Kind::SnesMathBusy);
        assert_eq!(early.address, 0x4200 | u32::from(port));
        assert_eq!(early.access, GuestAccess::Read);
        assert_eq!(
            early.detail,
            GuestDetail::SnesMath {
                dividing: cycles == 16,
                remaining: cycles - 3
            }
        );
        assert!(notice(&early).body.contains("partial result"));

        patient.extend(core::iter::repeat_n(0xea, usize::from(cycles / 2)));
        patient.extend([0xad, port, 0x42, 0xdb]);
        let mut session = boot(Board::default(), &patient);
        session.set_guest_diagnostics(true);
        run(&mut session, 2_000);
        assert!(
            session
                .take_guest_diagnostics()
                .iter()
                .all(|d| d.kind != Kind::SnesMathBusy)
        );
    }
}

#[test]
fn an_operation_started_over_a_running_one_is_reported() {
    let mut program = Vec::new();
    // LDA immediate and STA absolute put the second start six cycles after the first.
    stores(&mut program, &[(0x4202, 0x17), (0x4203, 3), (0x4203, 5)]);
    program.push(0xdb);
    let mut session = boot(Board::default(), &program);
    session.set_guest_diagnostics(true);
    run(&mut session, 2_000);
    let found = take(&mut session, Kind::SnesMathBusy);
    assert_eq!((found.address, found.access), (0x4203, GuestAccess::Write));
    assert_eq!(found.cause.unwrap().value, 5);
    assert!(notice(&found).body.contains("did not start"));
}

#[test]
fn dma_addresses_the_a_bus_cannot_reach_are_reported() {
    for (reverse, a) in [(false, 0x2100u16), (true, 0x4300)] {
        let [lo, hi] = a.to_le_bytes();
        let port = if reverse { 0x3e } else { 0x26 };
        let mut program = Vec::new();
        channel(
            &mut program,
            0,
            [u8::from(reverse) << 7, port, lo, hi, 0, 1, 0],
        );
        stores(&mut program, &[(0x420b, 1)]);
        program.push(0xdb);
        let mut session = boot(Board::default(), &program);
        session.set_guest_diagnostics(true);
        run(&mut session, 2_000);
        let found = take(&mut session, Kind::SnesDmaForbidden);
        assert_eq!(found.address, u32::from(a));
        assert_eq!(
            found.access,
            if reverse {
                GuestAccess::Write
            } else {
                GuestAccess::Read
            }
        );
        assert!(notice(&found).body.contains("MDMA channel 0"));
    }
}

#[test]
fn manual_read_during_auto_joypad_polling_is_reported() {
    let mut program = Vec::new();
    stores(&mut program, &[(0x4200, 1)]);
    program.extend([
        0xad, 0x12, 0x42, 0x29, 1, 0xf0, 0xf9, // Repeat while HVBJOY.0 is clear
        0xad, 0x17, 0x40, 0xdb, // Manual port 2 read, then STP
    ]);
    let mut session = boot(Board::default(), &program);
    session.set_guest_diagnostics(true);
    run(&mut session, 312_000);
    let diagnostic = take(&mut session, Kind::SnesManualJoyRead);
    assert_eq!(diagnostic.address, 0x4017);
    assert!(notice(&diagnostic).body.contains("HVBJOY.0"));
}

#[test]
fn uninitialised_memory_and_register_reads_are_reported_from_cold_boot() {
    for (logical, offset, storage) in [
        (0x1200u16, 0x1200, "WRAM"),
        (0x2180, 0x2180, "WMADD"),
        (0x4216, 0x4216, "arithmetic result register"),
    ] {
        let [lo, hi] = logical.to_le_bytes();
        let mut session = boot(Board::default(), &[0xad, lo, hi, 0xdb]);
        session.set_guest_diagnostics(true);
        run(&mut session, 1_000);
        let diagnostic = take(&mut session, Kind::SnesUninitialised);
        assert_eq!(diagnostic.address, offset);
        assert!(
            matches!(diagnostic.detail, GuestDetail::SnesStorage { memory, .. } if memory == storage)
        );
    }
}

#[test]
fn uninitialised_ppu_ports_follow_the_physical_bytes_and_vram_buffer() {
    for (port, name) in [
        (0x2138u16, "OAM"),
        (0x2139, "VRAM read buffer"),
        (0x213b, "CGRAM"),
    ] {
        let mut program = Vec::new();
        // Keep force blank on. VMADDL loading zero refills the buffer from
        // physical VRAM, even though its value looks like the reset buffer.
        stores(&mut program, &[(0x2116, 0), (0x2121, 0), (0x2102, 0)]);
        let [lo, hi] = port.to_le_bytes();
        program.extend([0xad, lo, hi, 0xdb]);
        let mut session = boot(Board::default(), &program);
        session.set_guest_diagnostics(true);
        run(&mut session, 1_000);
        let diagnostic = take(&mut session, Kind::SnesUninitialised);
        assert!(
            matches!(diagnostic.detail, GuestDetail::SnesStorage { memory, .. } if memory == name)
        );
        assert_eq!(diagnostic.address, 0);
    }
}

#[test]
fn echo_warning_requires_a_real_dsp_write_into_fetched_code() {
    for disabled in [false, true] {
        let mut session = boot(Board::default(), &[0xdb]);
        let program = [
            0x8f,
            0x6d,
            0xf2,
            0x8f,
            0x02,
            0xf3, // ESA=$02
            0x8f,
            0x7d,
            0xf2,
            0x8f,
            0x00,
            0xf3, // EDL=0, four-byte buffer
            0x8f,
            0x6c,
            0xf2,
            0x8f,
            u8::from(disabled) << 5,
            0xf3, // FLG.5
            0xff, // STOP
        ];
        session.edit_memory(ARAM, 0x0200, &program).unwrap();
        session
            .poke_register(RegisterPoke {
                master: SMP,
                name: "PC",
                value: 0x0200,
            })
            .unwrap();
        session.set_guest_diagnostics(true);
        assert_eq!(session.run_until(Time::snes_apu(12_000)).unwrap(), None);

        let found = session.take_guest_diagnostics();
        let echo = found.iter().find(|d| d.kind == Kind::SnesEchoCodeOverlap);
        assert_eq!(echo.is_none(), disabled);
        assert_eq!(
            session.system().snes_spc_peek(0x0200),
            if disabled { 0x8f } else { 0 }
        );
        if let Some(echo) = echo {
            assert!((0x0200..=0x0203).contains(&echo.address));
            assert!(notice(echo).title.starts_with("Possible"));
        }
    }
}

#[test]
fn restore_rewind_and_warm_reset_each_release_the_latch() {
    let mut program = BLOCKED_VRAM[..BLOCKED_VRAM.len() - 1].to_vec();
    program.extend([0x8d, 0x19, 0x21, 0xdb]); // A second blocked write in the same execution.
    let mut session = boot(Board::default(), &program);
    session.set_guest_diagnostics(true);
    let mut slot = session.system().slot();
    session.save_snes_slot(&mut slot).unwrap();
    let mut scratch = session.system().state_scratch();
    let mut state = vec![0; session.system().snes_positional_len()];
    session
        .system()
        .save_snes_positional(&mut state, &mut scratch)
        .unwrap();

    run(&mut session, 1_000);
    let found = session.take_guest_diagnostics();
    assert_eq!(found.len(), 1);
    let first = found[0];
    assert_eq!(first.kind, Kind::SnesVramBlocked);
    run(&mut session, 1_050);
    assert!(session.take_guest_diagnostics().is_empty());
    session.restore_snes_slot(&mut slot).unwrap();
    run(&mut session, 1_000);
    assert_eq!(take(&mut session, Kind::SnesVramBlocked), first);
    session.load_snes_positional(&state, &mut scratch).unwrap();
    run(&mut session, 1_000);
    assert_eq!(take(&mut session, Kind::SnesVramBlocked), first);
    assert!(session.snes_reset_at(Time::snes_master(1_200)));
    run(&mut session, 2_200);
    assert!(take(&mut session, Kind::SnesVramBlocked).at > 1_200);
}

#[test]
fn disabled_detectors_leave_the_physical_trace_and_state_identical() {
    let capture = |enabled| {
        let mut session = boot(Board::default(), BLOCKED_VRAM);
        session.set_guest_diagnostics(enabled);
        assert_eq!(session.is_observing(), enabled);
        let mut beats: Vec<BusBeat> = Vec::new();
        assert_eq!(
            session
                .run_until_observed(Time::snes_master(1_000), &mut |beat| beats.push(beat))
                .unwrap(),
            None
        );
        let mut scratch = session.system().state_scratch();
        let mut state = vec![0; session.system().snes_positional_len()];
        session
            .system()
            .save_snes_positional(&mut state, &mut scratch)
            .unwrap();
        (beats, state, session.take_guest_diagnostics())
    };
    let (silent_trace, silent_state, silent_notices) = capture(false);
    let (armed_trace, armed_state, armed_notices) = capture(true);
    assert!(silent_notices.is_empty());
    assert!(
        armed_notices
            .iter()
            .any(|d| d.kind == Kind::SnesVramBlocked)
    );
    assert_eq!(silent_trace, armed_trace);
    assert_eq!(silent_state, armed_state);
}
