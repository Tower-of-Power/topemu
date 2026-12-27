// SPDX-License-Identifier: MPL-2.0
//! Synthetic programs and symbol maps for the X8 debugger interface.

use super::*;
use top_host_api::{FamilyCommand, PsxCommand, WorkspaceCommand};

const ENTRY: u32 = 0x8001_0000;
const MAP: &str = "80010000 T start\n00210010 t loop\na0010800 B buffer\n";

fn put(image: &mut [u8], at: usize, value: u32) {
    image[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

/// One sector of code in the format documented by psx-spx (single-source).
fn program() -> Vec<u8> {
    let mut image = vec![0; 0x1000];
    image[..8].copy_from_slice(b"PS-X EXE");
    put(&mut image, 0x10, ENTRY);
    put(&mut image, 0x14, 0x8001_8800);
    put(&mut image, 0x18, 0xa021_0000);
    put(&mut image, 0x1c, 0x800);
    put(&mut image, 0x28, 0x8001_07fc);
    put(&mut image, 0x2c, 12);
    put(&mut image, 0x30, 0x801f_f000);
    put(&mut image, 0x34, 0xff0);
    put(&mut image, 0x800, 0x240a_002a); // ADDIU t2, zero, 42
    put(&mut image, 0x804, 0x1000_0002); // B loop
    put(&mut image, 0x80c, 0x240a_0000); // skipped
    put(&mut image, 0x810, 0x0800_4000); // J start
    image
}

fn initialized() -> PsxSession {
    let mut session = loop_session();
    do_step(
        &mut session,
        StepUnit::RunTo {
            master: CPU,
            pc: CALL,
        },
    );
    session
}

#[test]
fn homebrew_load_is_one_paused_edit_and_runs_to_a_named_breakpoint() {
    let mut session = initialized();
    session.edit_memory(RAM, 0x1_07fc, &[0xaf; 13]).unwrap();
    session
        .set_trace_logging(Some(TraceConfig {
            capacity: 8,
            cpus: R3000_TRACE,
            capture_registers: false,
        }))
        .unwrap();
    session.step(StepUnit::Instruction { master: CPU }).unwrap();
    stop(&mut session);
    assert_eq!(session.psx_cpu().unwrap().delay_slot, PsxDelaySlot::Taken);
    let trace = session.trace_log().unwrap();
    assert_eq!(trace.total_recorded, 1);
    session.step(StepUnit::Out { master: CPU }).unwrap();
    let cut = session.cut();
    let epoch = session.system().debug_epoch();
    let load = WorkspaceCommand::Family(FamilyCommand::Psx(PsxCommand::LoadExecutable {
        image: program(),
        symbols: MAP.into(),
    }));
    assert!(load.requires_pause());
    load.apply(&mut session).unwrap();
    assert_eq!(session.cut(), cut);
    assert_eq!(session.system().debug_epoch(), epoch + 1);
    assert!(session.partial.is_some());
    assert!(session.debugger.step().is_none());
    let fresh = session.trace_log().unwrap();
    assert!(fresh.entries.is_empty());
    assert!(fresh.epoch > trace.epoch);
    assert_eq!(fresh.config, trace.config);
    session.load_psx_executable(&program(), MAP).unwrap();
    assert_eq!(session.system().debug_epoch(), epoch + 1);
    assert_eq!(session.trace_log().unwrap(), fresh);
    let cpu = session.psx_cpu().unwrap();
    assert_eq!(cpu.pc, ENTRY);
    assert_eq!(cpu.delay_slot, PsxDelaySlot::None);
    assert_eq!(cpu.gpr[28], 0x8001_8800);
    assert_eq!(&cpu.gpr[29..=30], &[0x801f_fff0; 2]);
    let ram = session.machine().board().ram();
    assert_eq!(ram[0x1_07fc..0x1_0808], [0; 12]);
    assert_eq!(ram[0x1_0808], 0xaf);

    let start = Some(("start".into(), 0));
    assert_eq!(session.location(CPU).unwrap().label, start);
    let lines = session.listing(CPU, ENTRY, 5).unwrap();
    assert_eq!(lines[0].label, start);
    assert_eq!(lines[0].target, None);
    assert_eq!(lines[1].target, Some(("loop".into(), 0)));
    assert_eq!(lines[4].target, start);
    let id = session.break_at_label("loop").unwrap();
    let reason = stop(&mut session);
    assert_eq!(reason.stops[0].rule_id, id);
    let location = reason.stops[0].location.as_ref().unwrap();
    assert_eq!(location.pc, ENTRY + 16);
    assert_eq!(location.label, Some(("loop".into(), 0)));
    assert_eq!(t2(&session), 42);
    let log = session.trace_log().unwrap();
    assert_eq!(log.total_recorded, 3);
    let row = &log.entries[1];
    assert_eq!(
        session.symbol_at(row.source, row.pc, row.bank),
        Some(("start".into(), 4))
    );
}

#[test]
fn homebrew_reload_retires_a_load_and_discards_stale_cached_instructions() {
    let mut code = INIT_RAM.to_vec();
    code.extend([
        0x3c08_fffe, // LUI t0, 0xfffe
        0x3409_0900, // ORI t1, zero, 0x900
        0xad09_0130, // SW t1, 0x130(t0) enables the instruction cache
        0x1000_ffff,
        0,
    ]);
    let mut session = boot(encode_firmware(&code, &[]));
    do_step(
        &mut session,
        StepUnit::RunTo {
            master: CPU,
            pc: BASE + 32,
        },
    );
    let mut first = program();
    put(&mut first, 0x800, 0x8c0a_0000); // LW t2, 0(zero)
    session.edit_memory(RAM, 0, &123u32.to_le_bytes()).unwrap();
    session.load_psx_executable(&first, MAP).unwrap();
    do_step(&mut session, StepUnit::Instruction { master: CPU });
    assert_eq!(
        session.machine().cpu().cached_word(ENTRY),
        Some(0x8c0a_0000)
    );
    assert!(session.psx_cpu().unwrap().load_delay.is_some());

    let mut next = program();
    put(&mut next, 0x30, 0); // Preserve SP and FP, ignoring the offset.
    put(&mut next, 0x28, u32::MAX);
    put(&mut next, 0x2c, 0);
    session.load_psx_executable(&next, "").unwrap();
    let cpu = session.psx_cpu().unwrap();
    assert_eq!(cpu.load_delay, None);
    assert_eq!(cpu.gpr[10], 123);
    assert_eq!(&cpu.gpr[29..=30], &[0x801f_fff0; 2]);
    assert_eq!(session.location(CPU).unwrap().label, None);
    assert_eq!(session.machine().cpu().cached_word(ENTRY), None);
    let saved = session.save_bytes(StateContext::File).unwrap();
    do_step(&mut session, StepUnit::Instruction { master: CPU });
    assert_eq!(t2(&session), 42);
    session.load_bytes(StateContext::File, &saved).unwrap();
    assert_eq!(pc(&session), ENTRY);
    do_step(&mut session, StepUnit::Instruction { master: CPU });
    assert_eq!(t2(&session), 42);
}

#[test]
fn homebrew_symbol_maps_are_bounded_host_metadata_and_fold_ram_aliases() {
    let mut session = initialized();
    let before = session.state_hash().unwrap();
    let epoch = session.system().debug_epoch();
    let names = "# comment\r\n0x80010000 entry\nA0210000 alias\n00010000 entry\n\
                 80010004 local\n80010008 local\n80010009 data\n";
    let import =
        WorkspaceCommand::Family(FamilyCommand::Psx(PsxCommand::LoadSymbols(names.into())));
    assert!(!import.requires_pause());
    import.apply(&mut session).unwrap();
    assert_eq!(session.state_hash().unwrap(), before);
    assert_eq!(session.system().debug_epoch(), epoch);
    let saved = session.save_bytes(StateContext::File).unwrap();
    session.load_psx_symbols("80010008 replaced").unwrap();
    session.load_bytes(StateContext::File, &saved).unwrap();
    assert_eq!(session.evaluate_address(BUS, "replaced"), Ok(0x8001_0008));
    session.load_psx_symbols(names).unwrap();
    assert!(session.supports_labels(CPU));
    assert!(!session.supports_labels(SourceId(1)));
    assert_eq!(session.evaluate_address(BUS, "entry"), Ok(u64::from(ENTRY)));
    assert_eq!(session.evaluate_address(BUS, "alias"), Ok(0xa021_0000));
    let label = Some(("entry".into(), 2));
    assert_eq!(session.space_symbol(RAM, 0x1_0002), label);
    assert_eq!(session.space_symbol(BUS, 0xa061_0002), label);
    assert_eq!(session.space_symbol(RAM, 0x21_0002), None);
    assert_eq!(session.space_symbol(FIRMWARE, 0x1_0002), None);
    assert_eq!(session.symbol_at(SourceId(1), ENTRY, None), None);
    assert_eq!(session.symbol_at(CPU, ENTRY + 0x1_0009, None), None);
    for bad in ["local", "missing", "data"] {
        assert_eq!(session.break_at_label(bad), Err(DebugError::InvalidTarget));
    }
    assert!(session.rules().is_empty());
    for bad in [
        "80010000 ok\nnot-hex next",
        "bfc00000 firmware",
        "80010000 T main extra",
        "80010000 label\0",
        &"80010000 a\n".repeat(65_537),
        &alloc::format!("80010000 {}", "x".repeat(257)),
    ] {
        assert_eq!(
            session.load_psx_symbols(bad),
            Err(DebugError::InvalidTarget)
        );
    }
    assert_eq!(session.symbol_at(CPU, ENTRY + 2, None), label);
    let id = session.break_at_label("alias").unwrap();
    session.load_psx_symbols("").unwrap();
    assert!(session.rule_status(id).is_some());
    assert_eq!(session.symbol_at(CPU, ENTRY, None), None);
}

#[test]
fn homebrew_rejects_bad_headers_ranges_and_symbols_before_any_change() {
    let mut session = initialized();
    session.load_psx_symbols("80010000 old").unwrap();
    session.step(StepUnit::Line).unwrap();
    let before = session.state_hash().unwrap();
    let stamp = session.system().history_stamp();
    let invalid = Err(DebugError::InvalidTarget);
    let image = program();
    assert_eq!(session.load_psx_executable(&image, "bad"), invalid);
    for len in [0, 0x7ff, 0x800, 0xfff] {
        assert_eq!(session.load_psx_executable(&image[..len], MAP), invalid);
    }
    for (at, value) in [
        (0, 0),
        (0x10, ENTRY + 1),
        (0x10, ENTRY + 0x800),
        (0x10, 0xc001_0000),
        (0x18, 0x1f80_1000),
        (0x18, 0x801f_fffc),
        (0x1c, 0),
        (0x1c, u32::MAX),
        (0x28, 0xa061_0000),
        (0x28, ENTRY + 4),
        (0x28, 0x1fc0_0000),
        (0x28, 0x001f_fffc),
        (0x2c, 7),
        (0x2c, 0xffff_fffc),
        (0x30, 0xffff_fff0),
        (0x34, 1),
    ] {
        let mut bad = image.clone();
        put(&mut bad, at, value);
        assert_eq!(session.load_psx_executable(&bad, MAP), invalid);
    }
    assert!(session.system().history_stamp() == stamp);
    assert_eq!(session.state_hash().unwrap(), before);
    assert!(session.armed());
    assert_eq!(session.symbol_at(CPU, ENTRY, None), Some(("old".into(), 0)));

    // At reset only the first MiB answers. The mirror is outside it.
    let mut cold = loop_session();
    assert_eq!(cold.load_psx_executable(&image, MAP), invalid);
}
