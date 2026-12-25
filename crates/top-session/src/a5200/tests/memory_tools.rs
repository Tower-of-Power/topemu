// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::a5200::{
    debug::{BUS, SALLY},
    memory::{BIOS, DRAM, GTIA_WRITES, ROM},
};
use top_host_api::{
    CdlConfig, CdlFlags, LastWriter, MemorySearchEndian, MemorySearchFormat, MemorySearchInitial,
    MemorySearchRefinement, MemorySearchRequest, MemorySearchSignedness, MemorySearchWidth,
    MutationOrigin, RegisterPoke, Rule, RuleOptions, RuleSelector, RuleTrigger, TraceConfig,
    WriterOrigin,
};

fn load_byte(probe: &dyn Probe, space: AddressSpace, at: u64) -> u8 {
    let mut byte = [0];
    probe.peek(space, at, &mut byte).unwrap();
    byte[0]
}

#[test]
fn memory_and_gdb_packets_admit_one_atomic_write() {
    let mut session = fixture();
    let cut = session.cut();
    let epoch = session.machine().a5200_debug_epoch();
    let hash = session.state_hash().unwrap();
    assert_eq!(
        session.write_bytes(BUS, 0x3fff, &[0x56, 0x78], cut),
        Err(DebugError::Refused)
    );
    assert_eq!(
        session.write_bytes(BUS, 0x10000, &[1], cut),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.write_bytes(DRAM, 0x100, &[1], Time::md(cut.edge + 1)),
        Err(DebugError::InvalidTarget)
    );
    for space in [ROM, BIOS, GTIA_WRITES] {
        assert_eq!(
            session.edit_memory(space, 0, &[1]),
            Err(DebugError::Refused)
        );
    }
    assert_eq!(session.state_hash().unwrap(), hash);
    assert_eq!(session.machine().a5200_debug_epoch(), epoch);
    assert_eq!(session.integrity_gate.outside_writes, 0);

    let initial = load_byte(&session, DRAM, 0x100);
    session
        .write_bytes(BUS, 0x100, &[initial ^ 0xff], cut)
        .unwrap();
    assert_eq!(session.machine().a5200_debug_epoch(), epoch + 1);
    assert_eq!(session.integrity_gate.outside_writes, 1);
    session
        .write_bytes(DRAM, 0x100, &[initial ^ 0xff], cut)
        .unwrap();
    assert_eq!(session.integrity_gate.outside_writes, 1);
    assert_eq!(
        session.mutation_transcript().unwrap().entries[0].origin,
        MutationOrigin::GdbWrite
    );
    session.undo_mutation().unwrap();
    assert_eq!(load_byte(&session, DRAM, 0x100), initial);
    session.redo_mutation().unwrap();
    assert_eq!(load_byte(&session, BUS, 0x100), initial ^ 0xff);
    session.advance_to(Time::md(cut.edge + 1)).unwrap();
    assert_eq!(session.undo_mutation(), Err(DebugError::Unavailable));
    assert_eq!(
        session.write_bytes(DRAM, 0x100, &[0], cut),
        Err(DebugError::Refused)
    );
}

#[test]
fn claims_refuse_writes_without_leaving_the_claim() {
    // Exercise dispatch independently of testboot's firmware admission refusal.
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        let mut session = fixture();
        session.integrity_gate.enter(claim);
        let at = session.cut();
        let hash = session.state_hash().unwrap();
        assert_eq!(
            session.write(DRAM, 3, 1, 0xff, at),
            Err(DebugError::Refused)
        );
        assert_eq!(session.add_freeze(DRAM, 3, 1), Err(DebugError::Refused));
        assert_eq!(session.set_profiler(true), Err(DebugError::Refused));
        let config = session.default_trace_config();
        assert_eq!(
            session.set_trace_logging(config),
            if claim == IntegrityClaim::Verify {
                Ok(())
            } else {
                Err(DebugError::Refused)
            }
        );
        assert!(session.probe().is_none());
        assert_eq!(session.active_integrity_claim(), Some(claim));
        assert_eq!(session.state_hash().unwrap(), hash);
        assert_eq!(session.integrity_gate.outside_writes, 0);
    }
}

#[test]
fn sally_register_edits_validate_the_whole_batch() {
    let mut session = fixture();
    let poke = |name, value| RegisterPoke {
        master: SALLY,
        name,
        value,
    };
    assert_eq!(
        session.poke_register(poke("PC", 0xb000)),
        Err(DebugError::Unavailable)
    );
    session
        .set_rule(Rule {
            source: SALLY,
            selector: RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(0xb003),
                options: RuleOptions {
                    once: true,
                    ..RuleOptions::default()
                },
            },
        })
        .unwrap();
    super::debugger::stop(&mut session);
    let epoch = session.machine().a5200_debug_epoch();
    assert_eq!(
        session.poke_registers(&[poke("PC", 0xb006), poke("A", 0x100)]),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(session.machine().a5200_debug_epoch(), epoch);
    session
        .poke_registers(&[poke("PC", 0xb006), poke("P", 0xff)])
        .unwrap();
    assert_eq!(session.machine().a5200_registers().pc, 0xb006);
    assert_eq!(session.machine().a5200_registers().p, 0xcf);
    assert_eq!(session.machine().a5200_debug_epoch(), epoch + 1);
    session.undo_mutation().unwrap();
    assert_eq!(session.machine().a5200_registers().pc, 0xb003);
    session.redo_mutation().unwrap();
    assert_eq!(session.machine().a5200_registers().pc, 0xb006);
}

#[test]
fn a_freeze_arms_the_probe_and_a_search_does_not() {
    use top_host_api::{
        MemorySearchEndian, MemorySearchFormat, MemorySearchInitial, MemorySearchRequest,
        MemorySearchSignedness, MemorySearchWidth, Probe as _,
    };

    let mut session = fixture();
    assert!(!session.armed());
    let request = MemorySearchRequest {
        space: DRAM,
        address: 0x80,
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

    let id = session.add_freeze(DRAM, 0x80, 1).unwrap();
    assert!(session.armed());
    field(&mut session);
    assert!(session.armed());
    session.remove_freeze(id).unwrap();
    assert!(!session.armed());
}

#[test]
fn search_freeze_and_guest_shadow_follow_retained_cuts() {
    let mut session = fixture();
    let request = MemorySearchRequest {
        space: DRAM,
        address: 0x80,
        len: 1,
        format: MemorySearchFormat {
            width: MemorySearchWidth::Byte,
            endian: MemorySearchEndian::Little,
            signedness: MemorySearchSignedness::Unsigned,
        },
        initial: MemorySearchInitial::Unknown,
    };
    let original = session.memory_search_start(request).unwrap();
    session.set_last_writer_tracking(true).unwrap();
    field(&mut session);
    assert_eq!(
        session.freeze_memory_search_result(&original.revision, 0x80),
        Err(DebugError::Unavailable)
    );
    let current = session
        .memory_search_refine(MemorySearchRefinement::Changed)
        .unwrap();
    assert_eq!(current.total, 1);
    session
        .freeze_memory_search_result(&current.revision, 0x80)
        .unwrap();
    let frozen = session.freezes()[0].bytes[0];

    let mut checkpoint = session.checkpoint().unwrap();
    assert_eq!(load_byte(&session, GTIA_WRITES, 0x1a), 0x28);
    assert_eq!(
        session.last_writer_storage(BUS, 0xc07a),
        Some((GTIA_WRITES, 0x1a))
    );
    let guest = session.last_writer(DRAM, 0x80).unwrap();
    assert!(matches!(guest, LastWriter::Covered { write, .. }
        if matches!(write.origin, WriterOrigin::Instruction { pc: 0xb006 })));
    session.edit_memory(DRAM, 0x80, &[frozen ^ 0xff]).unwrap();
    assert_eq!(session.last_writer(DRAM, 0x80).unwrap(), guest);
    let journal = session.machine().a5200_debug_epoch();
    let cut = session.cut();
    session.advance_to(Time::md(cut.edge + 1)).unwrap();
    assert_eq!(load_byte(&session, DRAM, 0x80), frozen);
    assert_eq!(session.machine().a5200_debug_epoch(), journal + 1);
    session.restore_checkpoint(&mut checkpoint).unwrap();
    assert!(session.freezes().is_empty());
    assert!(matches!(
        session.last_writer(DRAM, 0x80),
        Ok(LastWriter::UnknownBeforeCoverage { .. })
    ));
}

fn banked_fixture() -> A5200Session {
    let scheme = Scheme::SuperCart64;
    let mut cart = vec![0xea; scheme.payload_len()];
    // The selecting LDA at $4000 sees bank 1 at $BFE0. Execution then continues in bank 1.
    cart[..3].copy_from_slice(&[0xad, 0xe0, 0xbf]);
    cart[0x8003..0x8009].copy_from_slice(&[0x20, 0x10, 0x40, 0x4c, 6, 0x40]);
    cart[0x8010..0x8012].copy_from_slice(&[0xe8, 0x60]);
    cart[0xffe0] = 0x5a;
    cartridge_fixture(&cart, scheme, 0x4000)
}

fn cartridge_fixture(cart: &[u8], scheme: Scheme, reset: u16) -> A5200Session {
    let mut bios = [0xea; 2048];
    bios[0x7fc..0x7fe].copy_from_slice(&reset.to_le_bytes());
    A5200Session::boot(
        &resolve(cart, Some(scheme)).unwrap(),
        Config::default(),
        FirmwareRole::Testboot,
        Some(&bios),
        A5200Seed::Default,
        NonZeroU64::MIN,
    )
    .unwrap()
}

#[test]
fn bounty_bob_selecting_read_is_logged_in_the_previous_bank() {
    let scheme = Scheme::BountyBob;
    let mut cart = vec![0xea; scheme.payload_len()];
    cart[0x0ff7] = 0x5a;
    cart[0x1ff7] = 0xa5;
    // LDA $4FF7 and loop in the fixed area.
    cart[0x9000..0x9006].copy_from_slice(&[0xad, 0xf7, 0x4f, 0x4c, 3, 0xb0]);
    let mut session = cartridge_fixture(&cart, scheme, 0xb000);
    session
        .set_cdl_logging(Some(CdlConfig {
            cpus: session.trace_cpus(),
        }))
        .unwrap();
    field(&mut session);
    assert_eq!(session.machine().a5200_registers().a, 0x5a);
    assert_eq!(session.machine().a5200_window(0x4000).unwrap().bank, 1);
    assert_eq!(
        session.cdl_read(ROM, 0x0ff7, 1).unwrap(),
        [CdlFlags::DATA_READ]
    );
    assert_eq!(session.cdl_read(ROM, 0x1ff7, 1).unwrap(), [CdlFlags::NONE]);
}

fn enable_collectors(session: &mut A5200Session) {
    let cpus = session.trace_cpus();
    session
        .set_trace_logging(Some(TraceConfig {
            capture_registers: true,
            ..TraceConfig::for_cpus(cpus)
        }))
        .unwrap();
    session.set_cdl_logging(Some(CdlConfig { cpus })).unwrap();
    session.set_profiler(true).unwrap();
}

#[test]
fn banked_collectors_follow_real_reads_and_keep_only_the_retained_prefix() {
    let mut observed = banked_fixture();
    let mut play = banked_fixture();
    let mut straight = banked_fixture();
    enable_collectors(&mut observed);
    enable_collectors(&mut straight);
    observed
        .set_rule(Rule {
            source: SALLY,
            selector: RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(0x4010),
                options: RuleOptions {
                    once: true,
                    ..RuleOptions::default()
                },
            },
        })
        .unwrap();
    super::debugger::stop(&mut observed);
    let log = observed.trace_log().unwrap();
    assert!(
        log.entries
            .iter()
            .any(|entry| entry.pc == 0x4000 && entry.bank == Some(0))
    );
    assert!(
        log.entries
            .iter()
            .any(|entry| entry.pc == 0x4003 && entry.bank == Some(1))
    );
    assert!(!log.entries.iter().any(|entry| entry.pc == 0x4010));
    assert_eq!(observed.cdl_read(ROM, 0x8010, 1).unwrap(), [CdlFlags::NONE]);

    let (observed_hash, observed_digests, pcm, _) = field(&mut observed);
    let (play_hash, play_digests, play_pcm, _) = field(&mut play);
    field(&mut straight);
    assert_eq!(
        (observed_hash, observed_digests, pcm.0),
        (play_hash, play_digests, play_pcm.0)
    );
    assert_eq!(
        observed.save_bytes(StateContext::SameBinary).unwrap(),
        play.save_bytes(StateContext::SameBinary).unwrap()
    );
    assert_eq!(observed.trace_log().unwrap(), straight.trace_log().unwrap());
    assert_eq!(
        observed.profiler_view().unwrap(),
        straight.profiler_view().unwrap()
    );
    assert_eq!(
        observed.cdl_summary().unwrap(),
        straight.cdl_summary().unwrap()
    );
    assert_eq!(
        observed.cdl_read(ROM, 0, 3).unwrap(),
        [CdlFlags::CODE, CdlFlags::OPERAND, CdlFlags::OPERAND]
    );
    assert_eq!(observed.cdl_read(ROM, 0x7fe0, 1).unwrap(), [CdlFlags::NONE]);
    assert_eq!(
        observed.cdl_read(ROM, 0xffe0, 1).unwrap(),
        [CdlFlags::DATA_READ]
    );
    let view = observed.profiler_view().unwrap();
    assert!(
        view.cpu(SALLY)
            .unwrap()
            .functions
            .iter()
            .any(|row| row.entry.pc == 0x4010 && row.entry.bank == Some(1) && row.entries == 1)
    );
    observed.set_trace_logging(None).unwrap();
    observed.set_cdl_logging(None).unwrap();
    observed.set_profiler(false).unwrap();
    let stopped = observed
        .staging
        .inspect
        .as_ref()
        .is_some_and(|inspect| inspect.obs.enabled());
    assert!(!stopped);
}

#[test]
fn profiler_attributes_vbi_handler_in_its_cartridge_bank() {
    let mut session = super::debugger::program(
        &[
            0xa9, 0x40, 0x8d, 0x0e, 0xd4, 0x4c, 5, 0xb0, 0xea, 0xe8, 0x40,
        ],
        0xb009,
    );
    session.set_profiler(true).unwrap();
    field(&mut session);
    field(&mut session);
    let rows = session.a5200_interrupt_profile().unwrap();
    assert!(
        rows.iter()
            .any(|row| row.source == top_host_api::A5200Interrupt::Vbi
                && row.entry.pc == 0xb009
                && row.entry.bank == Some(0)
                && row.entries > 0
                && row.inclusive.executions >= 2)
    );
}

#[test]
fn cdl_export_requires_retained_coverage_and_debug_admission() {
    let mut session = fixture();
    assert_eq!(session.cdl_export_source(), Err(DebugError::Unavailable));
    assert_eq!(
        session.a5200_cdl_export_mads(),
        Err(DebugError::Unavailable)
    );

    session
        .set_cdl_logging(Some(CdlConfig {
            cpus: session.trace_cpus(),
        }))
        .unwrap();
    let ca65 = session.cdl_export_source().unwrap();
    assert!(ca65.contains("; ld65 | MEMORY {"));
    assert!(ca65.contains("; unexplored"));
    assert!(
        session
            .a5200_cdl_export_mads()
            .unwrap()
            .contains("opt h-f-")
    );

    session.integrity_gate.enter(IntegrityClaim::Hardcore);
    assert_eq!(session.cdl_export_source(), Err(DebugError::Refused));
    assert_eq!(session.a5200_cdl_export_mads(), Err(DebugError::Refused));
}

#[test]
fn explicit_bank_zero_label_does_not_stop_in_bank_one() {
    let mut session = banked_fixture();
    assert_eq!(
        session.break_at_label("02:4010"),
        Err(DebugError::InvalidTarget)
    );
    // The program visits $4010 only after switching to bank one.
    let numeric = session.break_at_label("01:4010").unwrap();
    let mut names = top_probe::a5200::A5200Symbols::default();
    names
        .add_label_table("sample.lab", "Label table:\n00\t4010\tHANDLER\n")
        .unwrap();
    session.set_symbols(names);
    // Replacing symbols clears previously resolved label and bank rules.
    assert!(session.rules().iter().all(|(id, _)| *id != numeric));
    let zero = session.break_at_label("00:HANDLER").unwrap();
    let one = session.break_at_label("01:4010").unwrap();
    let hit = super::debugger::stop(&mut session);
    assert_eq!(hit.stops[0].rule_id, one);
    assert!(hit.stops.iter().all(|stop| stop.rule_id != zero));
}
