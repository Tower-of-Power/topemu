// SPDX-License-Identifier: MPL-2.0
//! Integration tests for Game Boy / Game Boy Color memory and mapper tools (`#832`,
//! M-GB DBG-5): banked memory viewer, search/freeze, SM83 mutation contract,
//! last writer, per-bank CDL, instruction trace, per-function/per-bank profiler,
//! and capability-gated `CartInspect` mapper panel.

use core::num::NonZeroU64;

use top_core::cartridge::gb::encode_mbc3_rtc;
use top_core::gb::{GbConfig, GbDebugExt, GbExt, GbMemoryRegion};
use top_host_api::{
    CdlConfig, CdlFlags, CoreSession, DebugError, ExecutionPhase, FrameOutputs, GB_CAMERA_PIXELS,
    GB_SM83_MASK, GbMapperRtcDebug, GbMapperSensorDebug, HostEvent, HostEventKind, LastWriter,
    MemorySearchComparison, MemorySearchEndian, MemorySearchFormat, MemorySearchInitial,
    MemorySearchRefinement, MemorySearchRequest, MemorySearchSignedness, MemorySearchWidth, Probe,
    ProfileAddress, RegisterPoke, RunControl, RunOutcome, Time, TraceConfig, TraceCpuMask,
    VideoOut, WorkspaceCommand, WriterOrigin,
    clock::{CivilTime, ClockChoice},
};
use top_session::{
    FrameDigests, GbSession,
    gb::{GB_BUS, GB_HRAM, GB_IE, GB_IO, GB_OAM, GB_ROM, GB_SM83, GB_SRAM, GB_VRAM, GB_WRAM},
};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

struct Sink;

impl top_host_api::AudioSink for Sink {
    fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
}

impl top_host_api::EffectSink for Sink {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

fn finalize_header(rom: &mut [u8], cgb_flag: u8, cart_type: u8, rom_code: u8, ram_size_code: u8) {
    rom[0x0143] = cgb_flag;
    rom[0x0147] = cart_type;
    rom[0x0148] = rom_code;
    rom[0x0149] = ram_size_code;
    rom[0x014d] = rom[0x0134..0x014d]
        .iter()
        .fold(0u8, |sum, &byte| sum.wrapping_sub(byte).wrapping_sub(1));
}

fn make_rom(
    banks: usize,
    cgb_flag: u8,
    cart_type: u8,
    rom_code: u8,
    ram_size_code: u8,
    code_at_0150: &[u8],
) -> Vec<u8> {
    let mut rom = vec![0u8; banks * 0x4000];
    rom[0x0100..0x0103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150
    rom[0x0150..0x0150 + code_at_0150.len()].copy_from_slice(code_at_0150);
    finalize_header(&mut rom, cgb_flag, cart_type, rom_code, ram_size_code);
    rom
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
fn banked_memory_viewer_reads_every_region_and_bank_without_side_effects() {
    let mut rom = make_rom(4, 0x80, 0x03, 0x01, 0x03, &[0x18, 0xfe]);
    for bank in 0..4u16 {
        let base = usize::from(bank) * 0x4000;
        let marker = u8::try_from(0xa0 + bank).unwrap();
        rom[base + 0x0200] = marker;
        rom[base + 0x0201] = marker ^ 0x0f;
    }
    finalize_header(&mut rom, 0x80, 0x03, 0x01, 0x03);

    let mut session =
        GbSession::boot(GbConfig::cgb_handover(), rom.into_boxed_slice(), INSTANCE).unwrap();
    session.attach_debugger().unwrap();
    session.set_mutation_allowed(true).unwrap();

    assert_eq!(session.bank_count(GB_ROM), Some(4));
    assert_eq!(session.bank_count(GB_VRAM), Some(2));
    assert_eq!(session.bank_count(GB_SRAM), Some(4));
    assert_eq!(session.bank_count(GB_WRAM), Some(8));
    assert_eq!(session.bank_count(GB_OAM), None);
    assert_eq!(session.bank_count(GB_HRAM), None);
    assert_eq!(session.bank_count(GB_IO), None);

    // Seed distinct bytes in non-active banks of VRAM, SRAM, WRAM, OAM, HRAM, IE.
    session.edit_memory(GB_VRAM, 0x0000, &[0x10]).unwrap();
    session.edit_memory(GB_VRAM, 0x2000, &[0x11]).unwrap();
    session.edit_memory(GB_SRAM, 0x0000, &[0x20]).unwrap();
    session.edit_memory(GB_SRAM, 0x6000, &[0x23]).unwrap();
    session.edit_memory(GB_WRAM, 0x0000, &[0x30]).unwrap();
    session.edit_memory(GB_WRAM, 0x5000, &[0x35]).unwrap();
    session.edit_memory(GB_OAM, 0x00, &[0x44]).unwrap();
    session.edit_memory(GB_HRAM, 0x00, &[0x55]).unwrap();
    session.edit_memory(GB_IE, 0x00, &[0x03]).unwrap();

    let hash_before = session.state_hash().unwrap();

    for bank in 0..4u16 {
        let mut buf = [0u8; 2];
        let region = if bank == 0 {
            GbMemoryRegion::Rom0
        } else {
            GbMemoryRegion::RomX
        };
        let addr = if bank == 0 { 0x0200 } else { 0x4200 };
        session.peek_banked(region, bank, addr, &mut buf).unwrap();
        let marker = u8::try_from(0xa0 + bank).unwrap();
        assert_eq!(buf, [marker, marker ^ 0x0f]);
    }

    let mut byte = [0u8; 1];
    session
        .peek_banked(GbMemoryRegion::Vram, 0, 0x8000, &mut byte)
        .unwrap();
    assert_eq!(byte, [0x10]);
    session
        .peek_banked(GbMemoryRegion::Vram, 1, 0x8000, &mut byte)
        .unwrap();
    assert_eq!(byte, [0x11]);
    session
        .peek_banked(GbMemoryRegion::Sram, 0, 0xa000, &mut byte)
        .unwrap();
    assert_eq!(byte, [0x20]);
    session
        .peek_banked(GbMemoryRegion::Sram, 3, 0xa000, &mut byte)
        .unwrap();
    assert_eq!(byte, [0x23]);
    session
        .peek_banked(GbMemoryRegion::Wram0, 0, 0xc000, &mut byte)
        .unwrap();
    assert_eq!(byte, [0x30]);
    session
        .peek_banked(GbMemoryRegion::WramX, 5, 0xd000, &mut byte)
        .unwrap();
    assert_eq!(byte, [0x35]);
    session.peek(GB_OAM, 0, &mut byte).unwrap();
    assert_eq!(byte, [0x44]);
    session.peek(GB_HRAM, 0, &mut byte).unwrap();
    assert_eq!(byte, [0x55]);
    session.peek(GB_IE, 0, &mut byte).unwrap();
    assert_eq!(byte, [0x03]);
    session.peek(GB_IO, 0x40, &mut byte).unwrap();
    assert_eq!(byte[0], session.system().gb_peek(0xff40));

    // Side-effect-free banked reads leave state hash untouched.
    assert_eq!(session.state_hash().unwrap(), hash_before);
}

#[test]
fn a_freeze_arms_the_probe_and_a_search_does_not() {
    use top_host_api::{
        MemorySearchEndian, MemorySearchFormat, MemorySearchInitial, MemorySearchRequest,
        MemorySearchSignedness, MemorySearchWidth, Probe as _,
    };

    let rom = make_rom(2, 0x00, 0x00, 0x00, 0x00, &[0x18, 0xfe]);
    let mut session =
        GbSession::boot(GbConfig::dmg_handover(), rom.into_boxed_slice(), INSTANCE).unwrap();
    session.attach_debugger().unwrap();
    session.set_mutation_allowed(true).unwrap();
    session.set_freeze_allowed(true).unwrap();
    assert!(!session.armed());
    let request = MemorySearchRequest {
        space: GB_WRAM,
        address: 0x10,
        len: 32,
        format: MemorySearchFormat {
            width: MemorySearchWidth::Byte,
            endian: MemorySearchEndian::Little,
            signedness: MemorySearchSignedness::Unsigned,
        },
        initial: MemorySearchInitial::Unknown,
    };
    session.memory_search_start(request).unwrap();
    assert!(session.memory_search_page(0, 1).is_ok());
    assert!(!session.armed());

    let id = session.add_freeze(GB_WRAM, 0x10, 1).unwrap();
    assert!(session.armed());
    assert_eq!(run_debug_frame(&mut session), RunOutcome::FrameDone);
    assert!(session.armed());
    session.remove_freeze(id).unwrap();
    assert!(!session.armed());
}

#[test]
fn memory_search_refinement_and_gated_freeze_work_end_to_end() {
    let code: &[u8] = &[
        0x21, 0x10, 0xc0, // $0150: LD HL, $C010
        0x34, // $0153: INC (HL)
        0x18, 0xfd, // $0154: JR $0153
    ];
    let rom = make_rom(2, 0x00, 0x00, 0x00, 0x00, code);
    let mut session =
        GbSession::boot(GbConfig::dmg_handover(), rom.into_boxed_slice(), INSTANCE).unwrap();
    session.attach_debugger().unwrap();
    session.set_mutation_allowed(true).unwrap();

    // Non-writable spaces are rejected by search.
    let fmt = MemorySearchFormat {
        width: MemorySearchWidth::Byte,
        endian: MemorySearchEndian::Little,
        signedness: MemorySearchSignedness::Unsigned,
    };
    assert_eq!(
        session.memory_search_start(MemorySearchRequest {
            space: GB_ROM,
            address: 0,
            len: 16,
            format: fmt,
            initial: MemorySearchInitial::Unknown,
        }),
        Err(DebugError::InvalidTarget)
    );

    // Seed $C010 to $05 and $C011 to $05; only $C010 increments while running.
    session.edit_memory(GB_WRAM, 0x10, &[0x05, 0x05]).unwrap();
    let first = session
        .memory_search_start(MemorySearchRequest {
            space: GB_WRAM,
            address: 0x10,
            len: 8,
            format: fmt,
            initial: MemorySearchInitial::Exact(5),
        })
        .unwrap();
    assert_eq!(first.total, 2);

    assert!(
        session
            .debug_run_until(Time::gb(session.cut().edge + 640))
            .unwrap()
            .is_none()
    );
    let refined = session
        .memory_search_refine(MemorySearchRefinement::Increased)
        .unwrap();
    assert_eq!(refined.total, 1);
    let page = session.memory_search_page(0, 8).unwrap();
    assert_eq!(page.rows.len(), 1);
    assert_eq!(page.rows[0].address, 0x10);
    let live_val = page.rows[0].value;
    assert!(live_val > 5);

    // Refine with an exact comparison through WorkspaceCommand.
    WorkspaceCommand::Refine(MemorySearchRefinement::Value(
        MemorySearchComparison::Equal,
        live_val,
    ))
    .apply(&mut session)
    .unwrap();
    let latest = session.memory_search_page(0, 8).unwrap();
    assert_eq!(latest.rows.len(), 1);

    // Freeze gate is closed by default.
    assert_eq!(
        session.freeze_memory_search_result(&latest.summary.revision, 0x10),
        Err(DebugError::Refused)
    );
    session.set_freeze_allowed(true).unwrap();

    // Stale revision is rejected.
    assert_eq!(
        session.freeze_memory_search_result(&first.revision, 0x10),
        Err(DebugError::Unavailable)
    );

    // Registering a freeze does not bump the debug epoch.
    let epoch_before = session.system().gb_debug_epoch();
    let freeze_id = session
        .freeze_memory_search_result(&latest.summary.revision, 0x10)
        .unwrap();
    assert_eq!(session.system().gb_debug_epoch(), epoch_before);
    assert_eq!(session.freezes().len(), 1);

    // Clear search and verify unavailability afterward.
    WorkspaceCommand::ClearSearch.apply(&mut session).unwrap();
    assert_eq!(
        session.memory_search_page(0, 1),
        Err(DebugError::Unavailable)
    );
    session.remove_freeze(freeze_id).unwrap();
    assert!(session.freezes().is_empty());
}

#[test]
fn sm83_mutation_contract_atomicity_noop_masking_and_timestamps() {
    let rom = make_rom(2, 0x00, 0x00, 0x00, 0x00, &[0x18, 0xfe]);
    let mut session =
        GbSession::boot(GbConfig::dmg_handover(), rom.into_boxed_slice(), INSTANCE).unwrap();
    session.attach_debugger().unwrap();
    session.set_mutation_allowed(true).unwrap();

    let epoch0 = session.system().gb_debug_epoch();
    let writes0 = session.debug_outside_writes();

    // No-op write changes nothing.
    let cur = session.system().gb_wram()[4];
    session.edit_memory(GB_WRAM, 4, &[cur]).unwrap();
    assert_eq!(session.system().gb_debug_epoch(), epoch0);
    assert_eq!(session.debug_outside_writes(), writes0);

    // Multi-register batch masks F low nibble and bumps epoch once.
    session
        .poke_registers(&[
            RegisterPoke {
                master: GB_SM83,
                name: "A",
                value: 0xab,
            },
            RegisterPoke {
                master: GB_SM83,
                name: "F",
                value: 0xff,
            },
            RegisterPoke {
                master: GB_SM83,
                name: "IME",
                value: 1,
            },
        ])
        .unwrap();
    assert_eq!(session.system().gb_registers().a, 0xab);
    assert_eq!(session.system().gb_registers().f, 0xf0);
    assert!(session.system().gb_ime());
    assert_eq!(session.system().gb_debug_epoch(), epoch0 + 1);
    assert_eq!(session.debug_outside_writes(), writes0 + 1);

    // Undo restores all registers atomically.
    WorkspaceCommand::Undo.apply(&mut session).unwrap();
    assert_ne!(session.system().gb_registers().a, 0xab);
    assert!(!session.system().gb_ime());

    // Timestamped `write_bytes` enforces exact current cut.
    let cut = session.cut();
    assert_eq!(
        session.write_bytes(GB_WRAM, 0, &[0x77], Time::gb(cut.edge + 1)),
        Err(DebugError::InvalidTarget)
    );
    session.write_bytes(GB_WRAM, 0, &[0x77, 0x88], cut).unwrap();
    assert_eq!(&session.system().gb_wram()[..2], &[0x77, 0x88]);
}

#[test]
fn last_writer_tracks_banked_sm83_writes_and_debug_mutations() {
    let code: &[u8] = &[
        0x3e, 0x03, // $0150: LD A, $03
        0xe0, 0x70, // $0152: LDH ($FF70), A (SVBK = 3)
        0x3e, 0x5c, // $0154: LD A, $5C
        0xea, 0x20, 0xd0, // $0156: LD ($D020), A -> WRAM bank 3 offset $3020
        0x3e, 0xa7, // $0159: LD A, $A7
        0xe0, 0x85, // $015B: LDH ($FF85), A -> HRAM offset $05
        0x3e, 0x05, // $015D: LD A, $05
        0xe0, 0xff, // $015F: LDH ($FFFF), A -> IE offset $00
        0x18, 0xfe, // $0161: JR $0161
    ];
    let rom = make_rom(2, 0x80, 0x00, 0x00, 0x00, code);
    let mut session =
        GbSession::boot(GbConfig::cgb_handover(), rom.into_boxed_slice(), INSTANCE).unwrap();
    session.attach_debugger().unwrap();
    session.set_mutation_allowed(true).unwrap();

    assert_eq!(session.last_writer_tracking(), Some(false));
    assert_eq!(
        session.last_writer(GB_WRAM, 0),
        Err(DebugError::Unavailable)
    );

    session.set_last_writer_tracking(true).unwrap();
    assert_eq!(session.last_writer_tracking(), Some(true));
    assert!(matches!(
        session.last_writer(GB_WRAM, 0x3020),
        Ok(LastWriter::UnknownBeforeCoverage { .. })
    ));

    assert!(
        session
            .debug_run_until(Time::gb(session.cut().edge + 4_000))
            .unwrap()
            .is_none()
    );

    // Logical $D020 resolves to physical WRAM bank 3 ($3020) when SVBK == 3.
    assert_eq!(
        session.last_writer_storage(GB_BUS, 0xd020),
        Some((GB_WRAM, 0x3020))
    );
    let LastWriter::Covered { write: wram_w, .. } = session.last_writer(GB_WRAM, 0x3020).unwrap()
    else {
        panic!("expected covered WRAM bank 3 write");
    };
    assert_eq!(wram_w.source, GB_SM83);
    assert_eq!(wram_w.value, 0x5c);
    assert_eq!(wram_w.origin, WriterOrigin::Instruction { pc: 0x0156 });

    let LastWriter::Covered { write: hram_w, .. } = session.last_writer(GB_HRAM, 0x05).unwrap()
    else {
        panic!("expected covered HRAM write");
    };
    assert_eq!(hram_w.value, 0xa7);
    assert_eq!(hram_w.origin, WriterOrigin::Instruction { pc: 0x015b });

    let LastWriter::Covered { write: ie_w, .. } = session.last_writer(GB_IE, 0).unwrap() else {
        panic!("expected covered IE write");
    };
    assert_eq!(ie_w.value, 0x05);
    assert_eq!(ie_w.origin, WriterOrigin::Instruction { pc: 0x015f });

    // Admitted debugger edit records WriterOrigin::DebugMutation.
    session.edit_memory(GB_WRAM, 0x3020, &[0x99]).unwrap();
    let LastWriter::Covered { write: dbg_w, .. } = session.last_writer(GB_WRAM, 0x3020).unwrap()
    else {
        panic!("expected covered debug mutation write");
    };
    assert_eq!(dbg_w.value, 0x99);
    assert_eq!(dbg_w.origin, WriterOrigin::DebugMutation);
}

fn build_banked_cdl_trace_rom() -> Vec<u8> {
    let mut rom = vec![0u8; 4 * 0x4000];
    rom[0x0100..0x0103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150
    let bank0: &[u8] = &[
        0xcd, 0x00, 0x40, // $0150: CALL $4000 (ROM bank 1)
        0x3e, 0x02, // $0153: LD A, $02
        0xea, 0x00, 0x20, // $0155: LD ($2000), A -> MBC1 switch ROMX to bank 2
        0xcd, 0x00, 0x40, // $0158: CALL $4000 (ROM bank 2)
        // Copy `NOP; RET` ($00, $C9) into WRAM $C100, execute it, then overwrite $C100.
        0xaf, // $015B: XOR A
        0xea, 0x00, 0xc1, // $015C: LD ($C100), A
        0x3e, 0xc9, // $015F: LD A, $C9
        0xea, 0x01, 0xc1, // $0161: LD ($C101), A
        0xcd, 0x00, 0xc1, // $0164: CALL $C100
        0x3e, 0x3c, // $0167: LD A, $3C
        0xea, 0x00, 0xc1, // $0169: LD ($C100), A -> modifies executed WRAM code!
        0x18, 0xfe, // $016C: JR $016C
    ];
    rom[0x0150..0x0150 + bank0.len()].copy_from_slice(bank0);
    rom[0x4000..0x4006].copy_from_slice(&[
        0xfa, 0x10, 0x40, // $4000: LD A, ($4010)
        0xcb, 0x7f, // $4003: BIT 7, A
        0xc9, // $4005: RET
    ]);
    rom[0x4010] = 0x80;
    rom[0x8000..0x8004].copy_from_slice(&[
        0x3e, 0x42, // $4000: LD A, $42
        0x00, // $4002: NOP
        0xc9, // $4003: RET
    ]);
    finalize_header(&mut rom, 0x00, 0x01, 0x01, 0x00);
    rom
}

#[test]
fn cdl_and_trace_track_banks_and_self_modifying_code() {
    let rom = build_banked_cdl_trace_rom();
    let mut session =
        GbSession::boot(GbConfig::dmg_handover(), rom.into_boxed_slice(), INSTANCE).unwrap();
    session.attach_debugger().unwrap();

    assert_eq!(session.trace_cpus(), GB_SM83_MASK);
    assert_eq!(session.trace_cpu_choices(), vec![(GB_SM83_MASK, "SM83")]);
    assert_eq!(
        session.set_trace_logging(Some(TraceConfig::for_cpus(TraceCpuMask::M68K))),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.set_cdl_logging(Some(CdlConfig {
            cpus: TraceCpuMask::M68K,
        })),
        Err(DebugError::InvalidTarget)
    );

    WorkspaceCommand::Trace(Some(TraceConfig {
        capacity: 512,
        cpus: GB_SM83_MASK,
        capture_registers: true,
    }))
    .apply(&mut session)
    .unwrap();
    WorkspaceCommand::Cdl(Some(CdlConfig { cpus: GB_SM83_MASK }))
        .apply(&mut session)
        .unwrap();

    assert!(
        session
            .debug_run_until(Time::gb(session.cut().edge + 4_000))
            .unwrap()
            .is_none()
    );

    // Per-bank CDL verification across ROM banks 1, 2, 3 and self-modifying WRAM.
    let bank1_code = session.cdl_read_bank(GB_ROM, 1, 0, 6).unwrap();
    assert!(bank1_code[0].contains(CdlFlags::CODE));
    assert!(bank1_code[1].contains(CdlFlags::OPERAND));
    assert!(bank1_code[2].contains(CdlFlags::OPERAND));
    assert!(bank1_code[3].contains(CdlFlags::CODE));
    assert!(bank1_code[4].contains(CdlFlags::OPERAND));
    assert!(bank1_code[5].contains(CdlFlags::CODE));
    assert!(session.cdl_read_bank(GB_ROM, 1, 0x10, 1).unwrap()[0].contains(CdlFlags::DATA_READ));

    let bank2_code = session.cdl_read_bank(GB_ROM, 2, 0, 4).unwrap();
    assert!(bank2_code[0].contains(CdlFlags::CODE));
    assert!(bank2_code[1].contains(CdlFlags::OPERAND));
    assert!(bank2_code[2].contains(CdlFlags::CODE));
    assert!(bank2_code[3].contains(CdlFlags::CODE));

    let bank3_summary = session.cdl_bank_summary(GB_ROM, 3).unwrap();
    assert_eq!(bank3_summary.code_bytes, 0);
    assert_eq!(bank3_summary.data_write_bytes, 0);
    assert_eq!(bank3_summary.unclassified_bytes, 0x4000);

    let wram_cdl = session.cdl_read(GB_WRAM, 0x100, 2).unwrap();
    assert!(wram_cdl[0].contains(CdlFlags::CODE | CdlFlags::DATA_WRITE | CdlFlags::MODIFIED_CODE));
    assert!(session.cdl_summary().unwrap().ram_code_writes >= 1);

    // Trace verification across bank switches with disassembly.
    let trace = session.trace_log().unwrap();
    assert!(trace.total_recorded > 10);
    let b1_bit = trace
        .entries
        .iter()
        .find(|e| e.pc == 0x4003 && e.bank == Some(1))
        .expect("bank 1 BIT 7, A trace entry");
    assert_eq!(b1_bit.instruction_bytes(), &[0xcb, 0x7f]);
    assert_eq!(
        session.disassemble_trace(b1_bit).as_deref(),
        Some("BIT 7, A")
    );
    assert!(b1_bit.registers.is_some());

    let b2_ld = trace
        .entries
        .iter()
        .find(|e| e.pc == 0x4000 && e.bank == Some(2))
        .expect("bank 2 LD A, $42 trace entry");
    assert_eq!(b2_ld.instruction_bytes(), &[0x3e, 0x42]);
    assert_eq!(
        session.disassemble_trace(b2_ld).as_deref(),
        Some("LD A, $42")
    );

    WorkspaceCommand::ClearTrace.apply(&mut session).unwrap();
    assert!(session.trace_log().unwrap().entries.is_empty());
    WorkspaceCommand::ClearCdl.apply(&mut session).unwrap();
    assert_eq!(session.cdl_summary().unwrap().ram_code_writes, 0);
}

#[test]
fn profiler_tracks_functions_and_banks_distinctly() {
    let rom = build_banked_cdl_trace_rom();
    let mut session =
        GbSession::boot(GbConfig::dmg_handover(), rom.into_boxed_slice(), INSTANCE).unwrap();
    session.attach_debugger().unwrap();

    WorkspaceCommand::Profiler(true)
        .apply(&mut session)
        .unwrap();
    assert!(
        session
            .debug_run_until(Time::gb(session.cut().edge + 4_000))
            .unwrap()
            .is_none()
    );

    let profile = session.profiler_view().unwrap();
    let sm83 = profile.cpu(GB_SM83).expect("SM83 profile table");
    assert!(sm83.total.executions > 10);
    assert!(sm83.total.ticks > 0);

    let fn_b1 = sm83
        .functions
        .iter()
        .find(|f| {
            f.entry
                == ProfileAddress {
                    context: None,
                    pc: 0x4000,
                    bank: Some(1),
                }
        })
        .expect("bank 1 function profile");
    let fn_b2 = sm83
        .functions
        .iter()
        .find(|f| {
            f.entry
                == ProfileAddress {
                    context: None,
                    pc: 0x4000,
                    bank: Some(2),
                }
        })
        .expect("bank 2 function profile");
    assert_eq!(fn_b1.entries, 1);
    assert_eq!(fn_b1.self_cost.executions, 3);
    assert!(fn_b1.self_cost.ticks > 0);
    assert_eq!(fn_b2.entries, 1);
    assert_eq!(fn_b2.self_cost.executions, 3);
    assert!(fn_b2.self_cost.ticks > 0);

    let bank_totals = session.profiler_bank_totals().unwrap();
    assert!(
        bank_totals
            .iter()
            .any(|&(bank, cost)| bank == Some(0) && cost.ticks > 0)
    );
    assert!(
        bank_totals
            .iter()
            .any(|&(bank, cost)| bank == Some(1) && cost.ticks > 0)
    );
    assert!(
        bank_totals
            .iter()
            .any(|&(bank, cost)| bank == Some(2) && cost.ticks > 0)
    );

    WorkspaceCommand::ClearProfile.apply(&mut session).unwrap();
    assert_eq!(
        session
            .profiler_view()
            .unwrap()
            .cpu(GB_SM83)
            .unwrap()
            .total
            .executions,
        0
    );
}

#[test]
fn all_tools_enabled_produce_bit_identical_digests_and_zero_cost_when_off() {
    let code: &[u8] = &[
        0x3e, 0x00, // $0150: LD A, $00
        0x3c, // $0152: INC A
        0xea, 0x00, 0xc0, // $0153: LD ($C000), A
        0x18, 0xfa, // $0156: JR $0152
    ];
    let rom = make_rom(2, 0x00, 0x00, 0x00, 0x00, code);

    let mut plain = GbSession::boot(
        GbConfig::dmg_handover(),
        rom.clone().into_boxed_slice(),
        INSTANCE,
    )
    .unwrap();
    let mut expected = Vec::new();
    for _ in 0..2 {
        run_play_frame(&mut plain);
        expected.push(evidence(&mut plain));
    }

    let mut observed =
        GbSession::boot(GbConfig::dmg_handover(), rom.into_boxed_slice(), INSTANCE).unwrap();
    observed.attach_debugger().unwrap();
    assert!(!observed.armed());

    observed.set_last_writer_tracking(true).unwrap();
    observed
        .set_trace_logging(Some(TraceConfig::for_cpus(GB_SM83_MASK)))
        .unwrap();
    observed
        .set_cdl_logging(Some(CdlConfig { cpus: GB_SM83_MASK }))
        .unwrap();
    observed.set_profiler(true).unwrap();
    assert!(observed.armed());

    for want in &expected {
        assert_eq!(run_debug_frame(&mut observed), RunOutcome::FrameDone);
        assert_eq!(evidence(&mut observed), *want);
    }

    // Disabling every tool returns to the zero-cost Play path.
    observed.set_last_writer_tracking(false).unwrap();
    observed.set_trace_logging(None).unwrap();
    observed.set_cdl_logging(None).unwrap();
    observed.set_profiler(false).unwrap();
    assert!(!observed.armed());
}

#[test]
fn mapper_panel_gates_rom_only_and_mbc3_rtc_capabilities() {
    // 1. ROM-only ($00): no RTC, EEPROM, sensor, MBC6, or rumble.
    let rom_only = make_rom(2, 0x00, 0x00, 0x00, 0x00, &[0x18, 0xfe]);
    let mut s_rom = GbSession::boot(
        GbConfig::dmg_handover(),
        rom_only.into_boxed_slice(),
        INSTANCE,
    )
    .unwrap();
    assert!(!s_rom.gb_mapper_supported());
    assert_eq!(s_rom.gb_mapper_view(), Err(DebugError::Refused));
    s_rom.attach_debugger().unwrap();
    assert!(s_rom.gb_mapper_supported());
    let v_rom = s_rom.gb_mapper_view().unwrap();
    assert_eq!(v_rom.mapper_name, "ROM ONLY");
    assert_eq!(v_rom.active_rom_banks, [0, 1]);
    assert!(!v_rom.ram_enabled);
    assert!(v_rom.rtc.is_none());
    assert!(v_rom.eeprom.is_none());
    assert!(v_rom.sensor.is_none());
    assert!(v_rom.mbc6.is_none());
    assert!(v_rom.rumble_active.is_none());

    // 2. MBC3+RTC+RAM ($10): live vs latched RTC shown; no EEPROM/sensor/rumble/MBC6.
    let mbc3_code: &[u8] = &[
        0x3e, 0x0a, 0xea, 0x00, 0x00, // RAMG = $0A (enable RAM/RTC)
        0x3e, 0x00, 0xea, 0x00, 0x60, // LATCH = $00
        0x3e, 0x01, 0xea, 0x00, 0x60, // LATCH = $01 (latch live -> latched)
        0x18, 0xfe,
    ];
    let rom_mbc3 = make_rom(4, 0x00, 0x10, 0x01, 0x02, mbc3_code);
    let mut s_mbc3 = GbSession::boot(
        GbConfig::dmg_handover(),
        rom_mbc3.into_boxed_slice(),
        INSTANCE,
    )
    .unwrap();
    let mut save = vec![0; 8192];
    save.extend(encode_mbc3_rtc([12, 34, 5, 7, 0], [0; 5], 1_700_000_000));
    s_mbc3
        .import_save(&save, ClockChoice::Fixed(CivilTime::Y2000))
        .unwrap();
    s_mbc3.attach_debugger().unwrap();
    let before = s_mbc3.gb_mapper_view().unwrap();
    assert!(matches!(
        before.rtc,
        Some(GbMapperRtcDebug::Mbc3 {
            live: [12, 34, 5, 7, 0],
            latched: [0, 0, 0, 0, 0],
            ..
        })
    ));
    assert!(before.eeprom.is_none());
    assert!(before.sensor.is_none());
    assert!(before.mbc6.is_none());
    assert!(before.rumble_active.is_none());

    assert!(
        s_mbc3
            .debug_run_until(Time::gb(s_mbc3.cut().edge + 4_000))
            .unwrap()
            .is_none()
    );
    let after = s_mbc3.gb_mapper_view().unwrap();
    assert!(after.ram_enabled);
    assert!(matches!(
        after.rtc,
        Some(GbMapperRtcDebug::Mbc3 {
            live: [12, 34, 5, 7, 0],
            latched: [12, 34, 5, 7, 0],
            ..
        })
    ));
}

#[test]
fn mapper_panel_gates_rumble_and_mbc6_capabilities() {
    let rumble_code: &[u8] = &[0x3e, 0x08, 0xea, 0x00, 0x40, 0x18, 0xfe];
    let rom_rumble = make_rom(4, 0x00, 0x1c, 0x01, 0x00, rumble_code);
    let mut s_rumble = GbSession::boot(
        GbConfig::dmg_handover(),
        rom_rumble.into_boxed_slice(),
        INSTANCE,
    )
    .unwrap();
    s_rumble.attach_debugger().unwrap();
    assert!(
        s_rumble
            .debug_run_until(Time::gb(s_rumble.cut().edge + 2_000))
            .unwrap()
            .is_none()
    );
    let v_rumble = s_rumble.gb_mapper_view().unwrap();
    assert_eq!(v_rumble.rumble_active, Some(true));
    assert!(v_rumble.rtc.is_none());
    assert!(v_rumble.eeprom.is_none());
    assert!(v_rumble.sensor.is_none());

    let rom_mbc6 = make_rom(4, 0x00, 0x20, 0x01, 0x03, &[0x18, 0xfe]);
    let mut s_mbc6 = GbSession::boot(
        GbConfig::dmg_handover(),
        rom_mbc6.into_boxed_slice(),
        INSTANCE,
    )
    .unwrap();
    s_mbc6.attach_debugger().unwrap();
    let v_mbc6 = s_mbc6.gb_mapper_view().unwrap();
    assert!(v_mbc6.mbc6.is_some());
    assert!(v_mbc6.rtc.is_none());
    assert!(v_mbc6.eeprom.is_none());
    assert!(v_mbc6.sensor.is_none());
    assert!(v_mbc6.rumble_active.is_none());
}

#[test]
fn mapper_panel_gates_mbc7_eeprom_and_accelerometer_capabilities() {
    let mbc7_code: &[u8] = &[
        0x3e, 0x0a, 0xea, 0x00, 0x00, // RAM_EN1 = $0A
        0x3e, 0x40, 0xea, 0x00, 0x40, // RAM_EN2 = $40
        0x3e, 0x55, 0xea, 0x00, 0xa0, // ACCEL_CLR = $55
        0x3e, 0xaa, 0xea, 0x10, 0xa0, // ACCEL_LAT = $AA
        0x18, 0xfe,
    ];
    let rom_mbc7 = make_rom(4, 0x80, 0x22, 0x01, 0x00, mbc7_code);
    let mut s_mbc7 = GbSession::boot(
        GbConfig::cgb_handover(),
        rom_mbc7.into_boxed_slice(),
        INSTANCE,
    )
    .unwrap();
    s_mbc7
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::GbTilt {
                seat: 0,
                x: -8192,
                y: 8192,
            },
        })
        .unwrap();
    s_mbc7.attach_debugger().unwrap();
    assert!(!s_mbc7.editable_spaces().contains(&GB_SRAM));
    assert_eq!(s_mbc7.bank_count(GB_SRAM), None);
    assert!(
        s_mbc7
            .debug_run_until(Time::gb(s_mbc7.cut().edge + 4_000))
            .unwrap()
            .is_none()
    );
    let v_mbc7 = s_mbc7.gb_mapper_view().unwrap();
    assert!(v_mbc7.rtc.is_none());
    assert!(v_mbc7.mbc6.is_none());
    assert!(v_mbc7.rumble_active.is_none());
    let eeprom = v_mbc7.eeprom.as_ref().expect("MBC7 EEPROM capability");
    assert_eq!(eeprom.capacity_bytes, 256);
    assert!(eeprom.enabled);
    assert!(eeprom.pins_raw.is_some());
    assert_eq!(
        v_mbc7.sensor,
        Some(GbMapperSensorDebug::Accelerometer {
            tilt_x: -8192,
            tilt_y: 8192,
            latched_x: Some(0x8160),
            latched_y: Some(0x8240),
        })
    );
}

#[test]
fn mapper_panel_gates_camera_huc3_and_tama5_capabilities() {
    // 1. Pocket Camera ($FC): camera sensor capability shown; no RTC/EEPROM.
    let cam_code: &[u8] = &[
        0x3e, 0x10, 0xea, 0x00, 0x40, // Map CAM regs
        0x3e, 0x08, 0xea, 0x02, 0xa0, // EXP_HI = $08
        0x3e, 0x01, 0xea, 0x00, 0xa0, // Start capture
        0x18, 0xfe,
    ];
    let rom_cam = make_rom(2, 0x00, 0xfc, 0x00, 0x04, cam_code);
    let mut s_cam = GbSession::boot(
        GbConfig::dmg_handover(),
        rom_cam.into_boxed_slice(),
        INSTANCE,
    )
    .unwrap();
    s_cam
        .push_camera_frame(Box::new([0x80; GB_CAMERA_PIXELS]))
        .unwrap();
    s_cam.attach_debugger().unwrap();
    assert!(
        s_cam
            .debug_run_until(Time::gb(s_cam.cut().edge + 4_000))
            .unwrap()
            .is_none()
    );
    let v_cam = s_cam.gb_mapper_view().unwrap();
    assert!(v_cam.rtc.is_none());
    assert!(v_cam.eeprom.is_none());
    assert!(matches!(
        v_cam.sensor,
        Some(GbMapperSensorDebug::Camera {
            regs_mapped: true,
            capturing: true,
            has_host_frame: true,
            exposure: 0x0800,
            ..
        })
    ));

    // 2. HuC3 ($FE) and Bandai TAMA5 ($FD).
    let rom_huc3 = make_rom(4, 0x00, 0xfe, 0x01, 0x02, &[0x18, 0xfe]);
    let mut s_huc3 = GbSession::boot(
        GbConfig::dmg_handover(),
        rom_huc3.into_boxed_slice(),
        INSTANCE,
    )
    .unwrap();
    s_huc3.attach_debugger().unwrap();
    let v_huc3 = s_huc3.gb_mapper_view().unwrap();
    assert!(matches!(v_huc3.rtc, Some(GbMapperRtcDebug::Huc3 { .. })));
    assert!(matches!(
        v_huc3.sensor,
        Some(GbMapperSensorDebug::Infrared {
            speaker_capable: true,
            ..
        })
    ));
    assert!(v_huc3.eeprom.is_none());

    let rom_tama5 = make_rom(4, 0x00, 0xfd, 0x01, 0x00, &[0x18, 0xfe]);
    let mut s_tama5 = GbSession::boot(
        GbConfig::dmg_handover(),
        rom_tama5.into_boxed_slice(),
        INSTANCE,
    )
    .unwrap();
    s_tama5.attach_debugger().unwrap();
    let v_tama5 = s_tama5.gb_mapper_view().unwrap();
    assert!(matches!(v_tama5.rtc, Some(GbMapperRtcDebug::Tama5 { .. })));
    assert!(v_tama5.eeprom.is_none());
    assert!(v_tama5.sensor.is_none());
}
