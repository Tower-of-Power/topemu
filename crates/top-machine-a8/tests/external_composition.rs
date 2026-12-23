// SPDX-License-Identifier: MPL-2.0
//! Exercises the public kernel boundary with a synthetic counter.

use core::num::NonZeroU64;

use top_a8::profile::VideoStandard;
use top_core::{
    Composition, Exec, Execution, MAX_MASTERS, Play, Resource, ResourceTable, RunOutcome, System,
    TableKind, register_masters, static_table,
};
use top_state::{MachineIdentity, MemBlock, Pod, StateError, StateHash, Stateful, Synced};
use top_time::{DomainId, Time};

const INITIAL_TOTAL: u64 = 7;

#[derive(Clone, Copy, Pod)]
struct Scalars {
    #[id(1)]
    total: u64,
}

struct Machine {
    scalars: Scalars,
}

impl Stateful for Machine {
    type Scalars = Scalars;
    type Config = ();

    const CHUNK: [u8; 4] = *b"TEST";
    const VERSION: u16 = 1;

    fn config(&self) -> &() {
        &()
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.scalars;
    }

    fn load_scalars(&mut self, src: &Scalars) {
        self.scalars = *src;
    }

    fn validate(_: &Scalars, &(): &()) -> Result<(), StateError> {
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}

register_masters!(Master { Counter });

const COUNTER_MASK: u8 = 1 << Master::Counter as u8;
const FAST: ResourceTable =
    ResourceTable::declared(&[COUNTER_MASK], [COUNTER_MASK; MAX_MASTERS], |seed| seed);

struct SyntheticA8;

impl Composition for SyntheticA8 {
    type Machine = Machine;

    // ADR-0039 uses the Md tag with the A8 profile's local tick rate.
    const REFERENCE_DOMAIN: DomainId = DomainId::Md;

    fn table(kind: TableKind) -> &'static ResourceTable {
        match kind {
            TableKind::Fast => static_table!(FAST),
            TableKind::Audit => static_table!(FAST.with_audit()),
            TableKind::Exact => static_table!(ResourceTable::exact::<
                { Master::COUNT },
                { Resource::Global as usize + 1 },
            >(|seed| seed)),
        }
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars
    }

    fn run<X: Exec>(machine: &mut Machine, run: &mut Execution<'_, X>, from: u64) {
        let target = run.target();
        for edge in from..target {
            machine.scalars.total = machine.scalars.total.wrapping_add(edge + 1);
            run.note_commit(Master::Counter as u8, edge);
            run.note_executed(edge);
        }
        run.check_frontier(target);
    }
}

impl SyntheticA8 {
    const fn time(edge: u64) -> Time {
        Time {
            domain: Self::REFERENCE_DOMAIN,
            edge,
        }
    }

    fn power_on(instance: NonZeroU64) -> System<Self> {
        let machine = Machine {
            scalars: Scalars {
                total: INITIAL_TOTAL,
            },
        };
        let identity = MachineIdentity {
            fingerprint: *b"A8 fixture state",
            behaviour_epoch: 1,
            tables: Self::table(TableKind::Exact).fingerprint(),
            continuations: &[],
            host_event_capacity: 0,
        };
        let mut synced = Synced::new(machine, instance, &identity).unwrap();
        synced.set_cut(Self::time(0));
        System::from_synced(synced)
    }
}

trait SyntheticA8Ext {
    fn reference_clock(&self) -> (DomainId, u64);
    fn counter_total(&self) -> u64;
}

impl SyntheticA8Ext for System<SyntheticA8> {
    fn reference_clock(&self) -> (DomainId, u64) {
        (
            SyntheticA8::reference_domain(self.machine()),
            VideoStandard::Ntsc.ticks_per_second(),
        )
    }

    fn counter_total(&self) -> u64 {
        self.machine().scalars.total
    }
}

fn state_hash(system: &mut System<SyntheticA8>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

#[test]
fn declares_resources_and_runs_on_the_local_clock() {
    for kind in [TableKind::Fast, TableKind::Audit, TableKind::Exact] {
        let table = SyntheticA8::table(kind);
        assert!(core::ptr::eq(table, SyntheticA8::table(kind)));
        assert!(table.closed(Master::COUNT));
        assert_eq!(table.touchers(Resource::Main), COUNTER_MASK);
        assert_eq!(table.influencers(Master::Counter as u8), COUNTER_MASK);
    }

    let mut system = SyntheticA8::power_on(NonZeroU64::MIN);
    let mut recovery = system.slot();
    assert_eq!(system.reference_clock(), (DomainId::Md, 161_079_525));
    assert_eq!(system.cut(), SyntheticA8::time(0));
    assert_eq!(
        system.run_until(
            &mut Play,
            Time {
                domain: DomainId::Cd,
                edge: 4,
            },
            &mut recovery,
        ),
        RunOutcome::InvalidTarget
    );
    assert_eq!(system.cut(), SyntheticA8::time(0));
    assert_eq!(system.counter_total(), INITIAL_TOTAL);

    let end = SyntheticA8::time(4);
    assert_eq!(
        system.run_until(&mut Play, end, &mut recovery),
        RunOutcome::Reached(end)
    );
    assert_eq!(system.cut(), end);
    assert_eq!(system.counter_total(), INITIAL_TOTAL + 10);
}

#[test]
fn split_and_restored_runs_match_a_continuous_run() {
    let mut continuous = SyntheticA8::power_on(NonZeroU64::new(2).unwrap());
    let mut split = SyntheticA8::power_on(NonZeroU64::new(3).unwrap());
    let mut continuous_recovery = continuous.slot();
    let mut split_recovery = split.slot();
    let middle = SyntheticA8::time(3);
    let end = SyntheticA8::time(8);

    assert_eq!(
        continuous.run_until(&mut Play, end, &mut continuous_recovery),
        RunOutcome::Reached(end)
    );
    let expected_hash = state_hash(&mut continuous);
    assert_eq!(continuous.counter_total(), INITIAL_TOTAL + 36);

    assert_eq!(
        split.run_until(&mut Play, middle, &mut split_recovery),
        RunOutcome::Reached(middle)
    );
    let mut checkpoint = split.slot();
    split.save(&mut checkpoint).unwrap();
    let checkpoint_hash = state_hash(&mut split);
    assert_eq!(split.counter_total(), INITIAL_TOTAL + 6);

    assert_eq!(
        split.run_until(&mut Play, end, &mut split_recovery),
        RunOutcome::Reached(end)
    );
    assert_eq!(state_hash(&mut split), expected_hash);

    split.load(&mut checkpoint).unwrap();
    assert_eq!(split.cut(), middle);
    assert_eq!(split.counter_total(), INITIAL_TOTAL + 6);
    assert_eq!(state_hash(&mut split), checkpoint_hash);
    assert_eq!(
        split.run_until(&mut Play, end, &mut split_recovery),
        RunOutcome::Reached(end)
    );
    assert_eq!(state_hash(&mut split), expected_hash);
}
