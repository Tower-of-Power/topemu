// SPDX-License-Identifier: MPL-2.0
//! Epoch, admission and rollback rules at the owner's access boundary.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_bus::{Apply, Event, Flow, Observer, ProbeEvent};
use top_state::StateError;
use top_time::{PceTimebase as Grid, Time};

use crate::{
    Inspect, Play, Rewind, RuleMatch, RunOutcome, StopSite, System, TableKind,
    pce::{
        Pce, PceAccessories, PceButtons, PceError, PceHostInput, PceProfile, PceSaveStore,
        PceSpace,
        board::{QUEUE, owner},
        prelude::*,
    },
};

use super::{END, Trace, seeded};

fn positional(sys: &System<Pce>) -> Vec<u8> {
    let mut out = vec![0; sys.pce_positional_len()];
    sys.pce_encode(&mut out, &mut sys.state_scratch()).unwrap();
    out
}

fn pad() -> PceHostInput {
    PceHostInput::Pad(PceButtons(PceButtons::UP))
}

/// A console past its reset, with one admitted input.
fn started() -> System<Pce> {
    let mut sys = seeded();
    let cut = Time::pce(64 * Grid::MASTER);
    assert_eq!(
        sys.run_pce(&mut Play, cut, &mut ()),
        RunOutcome::Reached(cut)
    );
    sys
}

#[test]
fn failed_admissions_leave_the_queue_and_history_alone() {
    let mut sys = started();
    let later = Time::pce(sys.cut().edge + Grid::LINE);
    for n in 2..=1 + u64::from(QUEUE) {
        sys.pce_input(Some(later), pad()).unwrap();
        assert_eq!(sys.history_stamp().admissions(), n);
    }
    assert_eq!(sys.debug_epoch(), 0);

    let before = sys.history_stamp();
    let state = positional(&sys);
    assert_eq!(sys.pce_input(Some(later), pad()), Err(PceError::QueueFull));
    assert_eq!(
        sys.pce_input(Some(Time::pce(0)), pad()),
        Err(PceError::Past)
    );
    assert_eq!(
        sys.pce_set_cd_tray(None, true, None),
        Err(PceError::CdUnavailable)
    );
    assert!(sys.history_stamp() == before);
    assert_eq!(positional(&sys), state);
}

#[test]
fn a_provisional_machine_refuses_admissions_and_edits() {
    let mut sys = started();
    let before = sys.history_stamp();
    let state = positional(&sys);
    let registers = sys.pce_cpu().registers;
    let byte = sys.pce_debug_bytes(PceSpace::Wram).unwrap()[0];
    let _ = sys.access(&owner::KEY).begin_pass();
    assert_eq!(
        sys.pce_input(None, pad()),
        Err(PceError::State(StateError::Provisional))
    );
    assert_eq!(
        sys.pce_set_registers(registers),
        Err(StateError::Provisional)
    );
    assert!(!sys.pce_poke_wram(0, !byte));
    assert!(!sys.pce_debug_write(PceSpace::Wram, 0, &[!byte]));
    sys.access(&owner::KEY).begin_pass().commit(before.cut());
    assert!(sys.history_stamp() == before);
    assert_eq!(positional(&sys), state);
}

#[test]
fn only_a_changing_edit_advances_the_epoch_once() {
    let mut sys = started();
    let ram = sys.pce_debug_bytes(PceSpace::Wram).unwrap()[..4].to_vec();
    assert!(!sys.pce_poke_wram(0, ram[0]));
    assert!(!sys.pce_poke_wram(0x2000, 1));
    assert!(sys.pce_debug_write(PceSpace::Wram, 0, &ram));
    assert!(!sys.pce_debug_write(PceSpace::Wram, 0x1fff, &[0, 0]));
    assert!(!sys.pce_debug_write(PceSpace::Card, 0, &[!0]));
    assert_eq!(sys.debug_epoch(), 0);

    assert!(sys.pce_poke_wram(0, !ram[0]));
    assert_eq!(sys.pce_debug_epoch(), 1);
    let changed: Vec<_> = ram.iter().map(|byte| byte ^ 0x55).collect();
    assert!(sys.pce_debug_write(PceSpace::Wram, 0, &changed));
    assert_eq!(sys.pce_debug_epoch(), 2);
    assert_eq!(sys.history_stamp().admissions(), 1);
}

#[test]
fn an_imported_save_is_not_a_debugger_edit() {
    let mut sys = System::new_pce_with_accessories(
        PceProfile::default(),
        &super::fixture(),
        PceAccessories {
            memory_base: true,
            ..PceAccessories::default()
        },
        NonZeroU64::MIN,
    )
    .unwrap();
    let store = PceSaveStore::MemoryBase;
    let image = vec![0x5a; store.byte_len()];
    let before = sys.history_stamp();
    sys.pce_import_save(store, &image).unwrap();
    assert_eq!(
        sys.pce_import_save(store, &image[1..]),
        Err(PceError::SaveImage)
    );
    assert_eq!(sys.pce_save_image(store).unwrap(), image);
    assert!(sys.history_stamp() == before);
}

#[test]
fn failed_decoding_keeps_the_history_and_a_load_advances_it() {
    let mut sys = started();
    let before = sys.history_stamp();
    let state = positional(&sys);
    let mut tools = sys.pce_file_tools().unwrap();
    let mut scratch = sys.state_scratch();
    let mut file = vec![0; tools.bound];
    let len = sys.pce_save_file(&mut file, &mut tools).unwrap();

    assert!(sys.pce_load_file(&file[..len - 1], &mut tools).is_err());
    assert!(sys.pce_decode(&state[1..], &mut scratch).is_err());
    assert!(sys.history_stamp() == before);
    assert_eq!(positional(&sys), state);

    sys.pce_load_file(&file[..len], &mut tools).unwrap();
    assert_eq!(sys.debug_epoch(), 1);
    sys.pce_decode(&state, &mut scratch).unwrap();
    assert_eq!(sys.debug_epoch(), 2);
    assert_eq!(sys.history_stamp().admissions(), 1);
    assert_eq!(positional(&sys), state);
}

#[test]
fn an_unwaived_rule_stops_each_run_at_the_same_cut() {
    let mut sys = seeded();
    let mut inspect = Inspect::trace(
        Trace {
            watch: Some((0x1f_e404, false)),
            ..Trace::default()
        },
        TableKind::Exact,
    );
    inspect.stopping = true;
    let (mut anchor, mut endpoint) = (sys.slot(), sys.slot());
    let first = sys.run_pce_stoppable(&mut inspect, END, &mut anchor, &mut endpoint, &mut ());
    assert!(matches!(first, RunOutcome::Stopped { .. }), "{first:?}");
    let stamp = sys.history_stamp();
    let state = positional(&sys);
    let facts = inspect.obs.facts.len();
    let again = sys.run_pce_stoppable(&mut inspect, END, &mut anchor, &mut endpoint, &mut ());
    assert_eq!(again, first);
    assert!(sys.history_stamp() == stamp);
    assert_eq!(positional(&sys), state);
    assert_eq!(inspect.obs.facts.len(), facts);
}

const HANDLER: u32 = 0xe020;

/// Stops when the CPU enters the interrupt handler at `HANDLER`.
struct Handlers;

impl Observer for Handlers {
    const ENABLED: bool = true;
    type Reason = Vec<RuleMatch<()>>;

    fn event(&mut self, _: u8, _: &Event) {}

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        if matches!(event, ProbeEvent::HandlerEntry { pc: HANDLER, .. }) {
            Flow::Stop(vec![RuleMatch {
                rule_id: 1,
                reason: (),
            }])
        } else {
            Flow::Continue
        }
    }
}

impl Rewind for Handlers {
    type Mark = ();

    fn mark(&mut self) {}

    fn rewind(&mut self, (): &()) {}
}

#[test]
fn a_handler_entry_keeps_an_acceptance_from_before_the_pass() {
    let code = [
        0xa9, 0xff, 0x53, 0x04, // MPR2 = I/O.
        0x9c, 0x00, 0x4c, // Shortest timer period.
        0xa9, 0x01, 0x8d, 0x01, 0x4c, // Start the timer.
        0x58, // CLI
        0x80, 0xfe, // BRA to itself.
    ];
    let mut rom = [0; 8192];
    rom[..code.len()].copy_from_slice(&code);
    rom[0x20..0x22].copy_from_slice(&[0x80, 0xfe]);
    rom[0x1ffa..0x1ffc].copy_from_slice(&0xe020u16.to_le_bytes());
    rom[0x1ffe..].copy_from_slice(&0xe000u16.to_le_bytes());
    let boot = || System::new_pce_core1(PceProfile::default(), &rom, NonZeroU64::MIN).unwrap();
    let end = Time::pce(40_000 * Grid::MASTER);
    let stop = |sys: &mut System<Pce>| {
        let mut inspect = Inspect::trace(Handlers, TableKind::Exact);
        inspect.stopping = true;
        let (mut anchor, mut endpoint) = (sys.slot(), sys.slot());
        sys.run_pce_stoppable(&mut inspect, end, &mut anchor, &mut endpoint, &mut ())
    };

    // Cut a run between the acceptance and the handler's first fetch.
    let mut split = boot();
    let mut cut = 1;
    while split.machine().board.accepted_irq.is_none() {
        assert!(cut < end.edge, "the timer interrupts within the interval");
        let _ = split.run_pce(&mut Play, Time::pce(cut), &mut ());
        cut += Grid::MASTER;
    }
    let accepted_at = split.machine().board.accepted_irq.map(Time::pce);

    let outcome = stop(&mut split);
    let RunOutcome::Stopped { stops, .. } = &outcome else {
        panic!("expected the timer handler: {outcome:?}")
    };
    assert_eq!(
        stops[0].site,
        StopSite::HandlerEntry {
            master: 0,
            pc: HANDLER,
            accepted_at,
        }
    );
    assert_eq!(stop(&mut boot()), outcome);
}
