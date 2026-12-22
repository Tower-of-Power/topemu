// SPDX-License-Identifier: MPL-2.0
//! Exercises the ownership boundary using only public kernel and state APIs.

use core::num::NonZeroU64;

use top_core::{
    Composition, Exec, Execution, Inspect, MachineOwner, ProbeEvent, Resource, ResourceTable,
    Silent, StateError, StopRequest, StopSite, SubmitError, System, TableKind, Time,
};
use top_state::{
    Form, MachineIdentity, MemBlock, MemClass, MemId, PageImportError, Pod, Stateful, Synced,
};

mod owner {
    pub struct Key(());
    pub(super) const KEY: Key = Key(());
}

use owner::KEY;

#[derive(Clone, Copy, Pod)]
struct Scalars {
    #[id(1)]
    value: u8,
    #[id(2)]
    events: u8,
}

const BLOCK: MemId = MemId {
    path: [0; 4],
    key: 1,
};
const FINGERPRINT: [u8; 16] = [13; 16];
const STATE_REFUSAL: &str = "state blocked by fixture";

struct Machine {
    scalars: Scalars,
    bytes: MemBlock,
    auxiliary: bool,
    state_blocked: bool,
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

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.bytes);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.bytes);
    }
}

struct Synthetic;

static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| seed);

impl Composition for Synthetic {
    type Machine = Machine;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn state_refusal(machine: &Machine) -> Option<&'static str> {
        machine.state_blocked.then_some(STATE_REFUSAL)
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars
    }

    fn run<X: Exec>(_: &mut Machine, _: &mut Execution<'_, X>, _: u64) {}
}

impl MachineOwner for Synthetic {
    type Key = owner::Key;
}

fn time(edge: u64) -> Time {
    Time {
        edge,
        ..Time::default()
    }
}

fn system(instance: u64) -> System<Synthetic> {
    let machine = Machine {
        scalars: Scalars {
            value: 0,
            events: 0,
        },
        bytes: MemBlock::new(BLOCK, MemClass::Volatile, 2),
        auxiliary: false,
        state_blocked: false,
    };
    let identity = MachineIdentity {
        fingerprint: FINGERPRINT,
        behaviour_epoch: 7,
        tables: Synthetic::table(TableKind::Exact).fingerprint(),
        continuations: &[],
        host_event_capacity: 1,
    };
    let synced = Synced::new(machine, NonZeroU64::new(instance).unwrap(), &identity).unwrap();
    System::from_synced(synced)
}

#[test]
fn construct_and_borrow_the_machine() {
    let system = system(4);
    assert_eq!(system.machine().scalars.value, 0);
    assert_eq!(system.state().identity_fingerprint(), FINGERPRINT);
    assert_eq!(system.cut(), time(0));
    assert_eq!(system.behaviour_epoch(), 7);
    assert_eq!(system.debug_epoch(), 0);
    assert_eq!(system.ensure_state_supported(), Ok(()));

    let stamp = system.history_stamp();
    assert_eq!(stamp.instance(), 4);
    assert_eq!(stamp.epoch(), 0);
    assert_eq!(stamp.admissions(), 0);
    assert_eq!(stamp.cut(), time(0));
    assert_eq!(system.into_machine(&KEY).unwrap().scalars.value, 0);
}

#[test]
fn edits_admissions_and_auxiliary_access_record_distinct_changes() {
    let mut system = system(4);
    let initial = system.history_stamp();
    assert_eq!(
        system.access(&KEY).edit::<_, StateError>(|machine| {
            machine.scalars.value = 9;
            Ok((machine.scalars.value, true))
        }),
        Ok(9)
    );
    let edited = system.history_stamp();
    assert_eq!(edited.epoch(), initial.epoch() + 1);
    assert_eq!(edited.admissions(), initial.admissions());

    assert_eq!(
        system
            .access(&KEY)
            .edit::<_, StateError>(|_| Ok(((), false))),
        Ok(())
    );
    assert_eq!(
        system
            .access(&KEY)
            .edit::<(), _>(|_| Err(StateError::InvalidScalar)),
        Err(StateError::InvalidScalar)
    );
    assert!(system.history_stamp() == edited);

    assert_eq!(
        system
            .access(&KEY)
            .admit::<(), _>(|_| Err(StateError::Layout)),
        Err(StateError::Layout)
    );
    assert!(system.history_stamp() == edited);
    assert_eq!(
        system.access(&KEY).admit::<_, StateError>(|machine| {
            machine.scalars.events += 1;
            Ok(())
        }),
        Ok(())
    );
    let admitted = system.history_stamp();
    assert_eq!(admitted.admissions(), initial.admissions() + 1);
    assert_eq!(admitted.epoch(), edited.epoch());
    assert_eq!(system.machine().scalars.events, 1);

    system
        .access(&KEY)
        .with_auxiliary(|machine| machine.auxiliary = true);
    assert!(system.machine().auxiliary);
    assert!(system.history_stamp() == admitted);
}

#[test]
fn replace_state_advances_debug_epoch_only_after_a_successful_decode() {
    let mut system = system(4);
    let mut scratch = system.state_scratch();
    let mut bytes = vec![0; top_state::size_bound(system.state())];
    top_state::encode(system.state(), Form::Positional, &mut bytes, &mut scratch).unwrap();

    system
        .access(&KEY)
        .edit::<_, StateError>(|machine| {
            machine.scalars.value = 9;
            Ok(((), true))
        })
        .unwrap();
    let edited = system.history_stamp();

    let mut restore = |system: &mut System<Synthetic>, input: &[u8]| {
        system.access(&KEY).replace_state(|state| {
            top_state::decode_checked(
                state,
                Form::Positional,
                input,
                &mut scratch,
                Machine::validate_cut,
            )
        })
    };
    assert_eq!(restore(&mut system, &[]), Err(StateError::Truncated));
    assert_eq!(system.machine().scalars.value, 9);
    assert!(system.history_stamp() == edited);

    system
        .access(&KEY)
        .with_auxiliary(|machine| machine.state_blocked = true);
    assert_eq!(
        system.ensure_state_supported(),
        Err(StateError::IncompatibleOption(STATE_REFUSAL))
    );
    assert_eq!(
        restore(&mut system, &bytes),
        Err(StateError::IncompatibleOption(STATE_REFUSAL))
    );
    assert_eq!(system.machine().scalars.value, 9);
    assert!(system.history_stamp() == edited);
    system
        .access(&KEY)
        .with_auxiliary(|machine| machine.state_blocked = false);

    restore(&mut system, &bytes).unwrap();
    assert_eq!(system.machine().scalars.value, 0);
    assert_eq!(system.debug_epoch(), edited.epoch() + 1);
    assert_eq!(system.history_stamp().admissions(), edited.admissions());
}

#[test]
fn page_import_uses_tracked_writes_and_typed_errors() {
    let mut system = system(4);
    let (mut scratch, mut cache) = system.hash_tools();
    let initial_hash = system.state_hash(&mut scratch, &mut cache).unwrap();
    let mut access = system.access(&KEY);
    assert_eq!(
        access.import_page(BLOCK, 1, &[1, 2]),
        Err(PageImportError::InvalidPage)
    );
    assert_eq!(
        access.import_page(BLOCK, 0, &[1]),
        Err(PageImportError::InvalidLength)
    );
    assert_eq!(
        access.import_page(MemId { key: 2, ..BLOCK }, 0, &[1, 2]),
        Err(PageImportError::MissingBlock)
    );
    assert_eq!(access.import_page(BLOCK, 0, &[0, 0]), Ok(false));
    assert_eq!(system.debug_epoch(), 0);

    let mut access = system.access(&KEY);
    assert_eq!(access.import_page(BLOCK, 0, &[1, 2]), Ok(true));
    assert_eq!(access.import_page(BLOCK, 0, &[1, 2]), Ok(false));
    assert_eq!(system.machine().bytes.bytes(), &[1, 2]);
    assert_eq!(system.debug_epoch(), 1);
    assert_ne!(
        system.state_hash(&mut scratch, &mut cache).unwrap(),
        initial_hash
    );
}

#[test]
fn provisional_pass_requires_commit_or_recovery() {
    let mut system = system(4);
    {
        let mut access = system.access(&KEY);
        let mut pass = access.begin_pass();
        pass.machine_mut().scalars.value = 7;
        pass.commit(time(17));
    }
    assert_eq!(system.cut(), time(17));
    assert_eq!(system.access(&KEY).canonical(), Ok(()));
    assert_eq!(system.debug_epoch(), 0);

    let mut recovery = system.slot();
    let mut empty_slot = system.slot();
    system.save(&mut recovery).unwrap();
    let (mut scratch, mut cache) = system.hash_tools();
    let saved_hash = system.state_hash(&mut scratch, &mut cache).unwrap();
    let saved_history = system.history_stamp();

    {
        let mut access = system.access(&KEY);
        let mut pass = access.begin_pass();
        pass.machine_mut().scalars.value = 42;
        assert!(pass.machine_mut().bytes.write(0, &[1, 2]));
    }
    assert_eq!(system.cut(), time(17));
    assert_eq!(
        system.state_hash(&mut scratch, &mut cache),
        Err(StateError::Provisional)
    );
    assert_eq!(system.save(&mut empty_slot), Err(StateError::Provisional));
    {
        let mut access = system.access(&KEY);
        assert_eq!(access.canonical(), Err(StateError::Provisional));
        assert_eq!(
            access.import_page(BLOCK, 0, &[0, 0]),
            Err(PageImportError::Provisional)
        );
        assert_eq!(
            access.edit_with(
                |_| false,
                |_| -> Result<((), bool), bool> { unreachable!() }
            ),
            Err(false)
        );
        assert_eq!(
            access.admit_with(
                |_| SubmitError::Invalid,
                |_| -> Result<(), SubmitError> { unreachable!() }
            ),
            Err(SubmitError::Invalid)
        );
        assert_eq!(
            access.restore_recovery(&mut empty_slot),
            Err(StateError::Envelope)
        );
        assert_eq!(access.canonical(), Err(StateError::Provisional));

        access.restore_recovery(&mut recovery).unwrap();
        assert_eq!(access.canonical(), Ok(()));
    }
    assert_eq!(system.machine().scalars.value, 7);
    assert_eq!(system.machine().bytes.bytes(), &[0, 0]);
    assert!(system.history_stamp() == saved_history);
    assert_eq!(system.state_hash(&mut scratch, &mut cache), Ok(saved_hash));
}

#[test]
fn inspection_resumes_only_at_the_accepted_history() {
    let mut system = system(4);
    let initial = system.history_stamp();
    let mut inspect = Inspect::trace(Silent, TableKind::Exact);
    let pending = ProbeEvent::Insn {
        master: 0,
        pc: 0,
        at: 0,
    };
    let stop = StopRequest {
        site: StopSite::Probe(pending),
        source: Synthetic::device_stop_source(),
        at: initial.cut(),
        occurrence: 0,
        rule_id: 0,
        reason: (),
        pending: true,
        activity: None,
    };
    let same_instant = |left, right| left == right;

    inspect.resume.replace(core::slice::from_ref(&stop));
    inspect.accept_history(initial, false);
    inspect.prepare_history(initial, same_instant);
    assert!(inspect.resumed(&pending));
    inspect.accept_history(initial, true);
    assert!(!inspect.resumed(&pending));

    system
        .access(&KEY)
        .admit::<_, StateError>(|machine| {
            machine.scalars.events += 1;
            Ok(())
        })
        .unwrap();
    let admitted = system.history_stamp();
    inspect.resume.replace(core::slice::from_ref(&stop));
    inspect.prepare_history(admitted, same_instant);
    assert!(!inspect.resumed(&pending));

    system
        .access(&KEY)
        .edit::<_, StateError>(|machine| {
            machine.scalars.value = 1;
            Ok(((), true))
        })
        .unwrap();
    let edited = system.history_stamp();
    system.access(&KEY).begin_pass().commit(time(1));
    let advanced = system.history_stamp();

    for (prior, current) in [
        (initial, self::system(5).history_stamp()),
        (admitted, edited),
        (edited, advanced),
    ] {
        inspect.accept_history(prior, false);
        inspect.resume.replace(core::slice::from_ref(&stop));
        inspect.prepare_history(current, same_instant);
        assert!(!inspect.resumed(&pending));
    }
}
