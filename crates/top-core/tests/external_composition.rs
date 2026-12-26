// SPDX-License-Identifier: MPL-2.0
//! Exercises composition using only public kernel and foundation APIs.

use core::{cmp::Ordering, num::NonZeroU64};

use top_bus::{
    DeviceError,
    work::{Job, Serial, Shuffled, Workers},
};
use top_core::run::{
    Hit, JointReceipts, JointReport, MAX_MASTERS, MAX_SECOND_MASTERS, ObservationBank,
    ObservationSource, Pass, Receipt, ReceiptUpdate, Receipts, RunMark, StopPlan, StopWorkspace,
    flatten, run_stoppable, site_order, take_ties, take_ties_by,
};
use top_core::{
    Composition, Event, Exec, Execution, Flow, Inspect, MachineOwner, Observer, Play, ProbeEvent,
    Resource, ResourceTable, Rewind, RuleMatch, RunFault, RunOutcome, Silent, SourceId, StateError,
    StopRequest, StopSite, SubmitError, System, TableKind, Time, UNDECLARED_FAULT, WithWorkers,
};
use top_state::{
    Cursor, DeltaSink, Form, MachineIdentity, MemBlock, MemClass, MemId, PAGE, PageImportError,
    Pod, Stateful, Synced, ack,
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

mod declaration {
    use top_core as kernel;

    kernel::register_masters!(pub Master { Cpu, Video });

    pub const FAST: kernel::ResourceTable =
        kernel::ResourceTable::declared(&[0b11], [0b11; kernel::MAX_MASTERS], |seed| seed ^ 5);

    pub fn fast<const SLOT: u8>() -> &'static kernel::ResourceTable {
        assert!(usize::from(SLOT) < Master::COUNT);
        kernel::static_table!(FAST)
    }

    pub const EXACT: &kernel::ResourceTable =
        kernel::static_table!(kernel::ResourceTable::exact::<
            { Master::COUNT },
            { kernel::Resource::Global as usize + 1 },
        >(|seed| seed,));
}

impl Composition for Synthetic {
    type Machine = Machine;
    const REFERENCE_DOMAIN: top_time::DomainId = top_time::DomainId::Md;

    fn table(kind: TableKind) -> &'static ResourceTable {
        match kind {
            TableKind::Fast => declaration::fast::<0>(),
            TableKind::Audit => top_core::static_table!(declaration::FAST.with_audit()),
            TableKind::Exact => declaration::EXACT,
        }
    }

    fn state_refusal(machine: &Machine) -> Option<&'static str> {
        machine.state_blocked.then_some(STATE_REFUSAL)
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars
    }

    fn run<X: Exec>(machine: &mut Machine, run: &mut Execution<'_, X>, from: u64) {
        let target = run.target();
        if from < target {
            let ticks = (target - from).to_le_bytes()[0];
            machine.scalars.value = machine.scalars.value.wrapping_add(ticks);
            let master = declaration::Master::Cpu as u8;
            run.note_commit(master, from);
            run.probe_committed(
                &ProbeEvent::InsnEnd {
                    master,
                    at: target.saturating_add(1),
                },
                Some(from),
            );
            run.check_frontier(target);
        }
    }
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
    system_with_block(instance, 2)
}

fn system_with_block(instance: u64, len: usize) -> System<Synthetic> {
    let machine = Machine {
        scalars: Scalars {
            value: 0,
            events: 0,
        },
        bytes: MemBlock::new(BLOCK, MemClass::Volatile, len),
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
fn a_finished_pass_changes_only_the_admission_count() {
    let mut system = system(4);
    let update = announce(&mut system, time(4), |run| {
        run.announce_boundary(0, 9, None);
    });
    assert!(system.access(&KEY).accept_receipts(&update));
    let before = system.history_stamp();
    let (mut scratch, mut cache) = system.hash_tools();
    let hash = system.state_hash(&mut scratch, &mut cache).unwrap();

    assert_eq!(system.access(&KEY).record_finished_pass(), Ok(()));
    let after = system.history_stamp();
    assert_eq!(after.admissions(), before.admissions() + 1);
    assert_eq!(after.epoch(), before.epoch());
    assert_eq!(system.cut(), time(4));
    assert_eq!(system.state_hash(&mut scratch, &mut cache).unwrap(), hash);
    assert!(system.receipts().instruction_end_announced(0));

    // Dropping the guard leaves the machine provisional.
    let _ = system.access(&KEY).begin_pass();
    assert!(system.access(&KEY).record_finished_pass().is_err());
    assert!(system.history_stamp() == after);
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
fn page_patch_uses_tracked_writes_and_keeps_history() {
    let mut system = system(4);
    system
        .access(&KEY)
        .edit::<_, StateError>(|_| Ok(((), true)))
        .unwrap();
    system
        .access(&KEY)
        .admit::<_, StateError>(|_| Ok(()))
        .unwrap();
    let history = system.history_stamp();
    let (mut scratch, mut cache) = system.hash_tools();
    let initial_hash = system.state_hash(&mut scratch, &mut cache).unwrap();

    let mut access = system.access(&KEY);
    assert_eq!(
        access.patch_page(BLOCK, 1, &[1, 2]),
        Err(PageImportError::InvalidPage)
    );
    assert_eq!(
        access.patch_page(BLOCK, 0, &[1]),
        Err(PageImportError::InvalidLength)
    );
    assert_eq!(
        access.patch_page(MemId { key: 2, ..BLOCK }, 0, &[1, 2]),
        Err(PageImportError::MissingBlock)
    );
    assert_eq!(access.patch_page(BLOCK, 0, &[0, 0]), Ok(false));
    assert_eq!(access.patch_page(BLOCK, 0, &[1, 2]), Ok(true));
    assert_eq!(access.patch_page(BLOCK, 0, &[1, 2]), Ok(false));
    assert_eq!(system.machine().bytes.bytes(), &[1, 2]);
    assert!(system.history_stamp() == history);
    // The primed cache rehashes a page only when its stamp has moved.
    assert_ne!(
        system.state_hash(&mut scratch, &mut cache).unwrap(),
        initial_hash
    );
}

/// What one delta offered.
#[derive(Default)]
struct Offered {
    scalars: Vec<u8>,
    pages: Vec<(MemId, usize, Vec<u8>)>,
}

impl DeltaSink<Machine> for Offered {
    fn scalars(&mut self, values: &Scalars) {
        self.scalars.push(values.value);
    }

    fn page(&mut self, id: MemId, _: MemClass, page: usize, bytes: &[u8]) {
        self.pages.push((id, page, bytes.to_vec()));
    }
}

#[test]
fn a_delta_offers_only_the_pages_changed_since_the_acknowledged_one() {
    let mut system = system_with_block(4, 3 * PAGE);
    let update = announce(&mut system, time(4), |run| {
        run.announce_boundary(0, 9, None);
    });
    assert!(system.access(&KEY).accept_receipts(&update));
    system
        .access(&KEY)
        .admit::<_, StateError>(|_| Ok(()))
        .unwrap();
    let mut scratch = system.state_scratch();
    let mut cursor = Cursor::default();

    let before = system.history_stamp();
    let mut all = Offered::default();
    let pending = system
        .access(&KEY)
        .delta(&cursor, &mut all, &mut scratch)
        .unwrap();
    assert_eq!(all.scalars, [0]);
    let pages: Vec<_> = all.pages.iter().map(|page| page.1).collect();
    assert_eq!(pages, [0, 1, 2]);
    // The debug epoch, the admission count, the cut and the receipts stay.
    assert!(system.history_stamp() == before);
    assert_eq!(system.cut(), time(4));
    assert!(system.receipts().instruction_end_announced(0));
    ack(&mut cursor, pending);

    let changed = vec![7; PAGE];
    assert_eq!(
        system.access(&KEY).import_page(BLOCK, 1, &changed),
        Ok(true)
    );
    // A delta that was not acknowledged is offered again.
    for _ in 0..2 {
        let before = system.history_stamp();
        let mut next = Offered::default();
        let _ = system
            .access(&KEY)
            .delta(&cursor, &mut next, &mut scratch)
            .unwrap();
        assert_eq!(next.pages, [(BLOCK, 1, changed.clone())]);
        assert!(system.history_stamp() == before);
    }
}

#[test]
fn a_provisional_machine_offers_no_delta() {
    let mut system = system(4);
    let mut scratch = system.state_scratch();
    let before = system.history_stamp();
    // Dropping the guard leaves the machine provisional.
    let _ = system.access(&KEY).begin_pass();
    let mut offered = Offered::default();
    assert_eq!(
        system
            .access(&KEY)
            .delta(&Cursor::default(), &mut offered, &mut scratch)
            .err(),
        Some(StateError::Provisional)
    );
    assert!(offered.scalars.is_empty() && offered.pages.is_empty());
    assert!(system.history_stamp() == before);
}

#[test]
fn driven_levels_change_canonical_state_and_keep_history() {
    let mut system = system(4);
    system.access(&KEY).begin_pass().commit(time(17));
    let history = system.history_stamp();
    let previous = system
        .access(&KEY)
        .drive(|machine| core::mem::replace(&mut machine.scalars.value, 9));
    assert_eq!(previous, 0);
    assert_eq!(system.machine().scalars.value, 9);
    assert_eq!(system.cut(), time(17));
    assert!(system.history_stamp() == history);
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
            access.patch_page(BLOCK, 0, &[0, 0]),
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
        source: SourceId::Master(0),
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

#[test]
fn declare_and_validate_resource_tables() {
    use declaration::Master;

    const BAD_TOUCHER: ResourceTable = ResourceTable::declared(&[0b100], [0; MAX_MASTERS], |x| x);
    const BAD_INFLUENCER: ResourceTable =
        ResourceTable::declared(&[1], [0b100; MAX_MASTERS], |x| x);
    const OPEN: ResourceTable = ResourceTable::declared(&[0b11], [0; MAX_MASTERS], |x| x);

    assert_eq!(Master::COUNT, 2);
    assert_eq!([Master::Cpu as u8, Master::Video as u8], [0, 1]);
    let fast = Synthetic::table(TableKind::Fast);
    assert!(core::ptr::eq(fast, declaration::fast::<1>()));
    assert!(fast.closed(Master::COUNT));
    assert_eq!(fast.touchers(Resource::Main), 0b11);
    assert_eq!(fast.influencers(Master::Video as u8), 0b11);
    assert_eq!(fast.describe_policy(2), 7);
    assert!(!fast.is_audit());
    assert!(Synthetic::table(TableKind::Audit).is_audit());
    assert!(Synthetic::table(TableKind::Exact).is_global());

    assert!(!BAD_TOUCHER.closed(Master::COUNT));
    assert!(!BAD_INFLUENCER.closed(Master::COUNT));
    assert!(!OPEN.closed(Master::COUNT));
    assert!(
        !declaration::FAST
            .with_global_schedule()
            .closed(Master::COUNT)
    );
    assert_eq!(
        fast.fingerprint(),
        declaration::FAST.with_serial_stream(true).fingerprint()
    );
}

#[derive(Default)]
struct Journal {
    probes: Vec<(ProbeEvent, bool)>,
    /// Deliveries, including those a rewind removes from the journal.
    deliveries: usize,
}

impl Observer for Journal {
    type Reason = Vec<RuleMatch<()>>;
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, _: &Event) {}

    fn apply(&mut self, _: u16, _: &top_core::Apply) {}

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        self.probes.push((*event, resumed));
        self.deliveries += 1;
        if resumed {
            Flow::Continue
        } else {
            Flow::Stop(matches())
        }
    }
}

impl Rewind for Journal {
    type Mark = usize;

    fn mark(&mut self) -> usize {
        self.probes.len()
    }

    fn rewind(&mut self, to: &usize) {
        self.probes.truncate(*to);
    }
}

fn matches() -> Vec<RuleMatch<()>> {
    vec![
        RuleMatch {
            rule_id: 1,
            reason: (),
        },
        RuleMatch {
            rule_id: 2,
            reason: (),
        },
    ]
}

#[test]
fn match_retained_receipts_at_the_equal_cut_without_publishing() {
    let mut system = system(4);
    let mut inspect = Inspect::trace(Journal::default(), TableKind::Fast);
    let table = Synthetic::table(TableKind::Fast);
    let mut receipts = Receipts::new();
    let mut run = Execution::new_reference(&mut inspect, time(4), table).with_rule_matches(
        0,
        Pass::Retain,
        &receipts,
    );
    let mark = RunMark::take(run.policy_mut());
    let mut access = system.access(&KEY);
    let mut pass = access.begin_pass();
    Synthetic::run(pass.machine_mut(), &mut run, 0);
    run.count(|counts| counts.masters[0].steps += 1);
    let report = run.finish();
    assert!(report.frontier_at_target);
    pass.commit(time(4));
    assert!(receipts.accept(&report.receipts, time(4)));

    assert_eq!(receipts.announcements().next().unwrap().at(), time(5));
    assert!(receipts.match_through(&mut inspect, time(4)).is_empty());
    let mut hits = receipts.match_through(&mut inspect, time(5));
    assert_eq!(hits.len(), 1);
    assert_eq!(
        inspect.obs.probes,
        [(receipts.announcements().next().unwrap().event(), false)]
    );
    let mut ties = Vec::new();
    take_ties(&mut hits, 4, &mut ties);
    assert!(ties.is_empty());
    take_ties_by(&mut hits, &mut ties, |cut| cut.edge.cmp(&5));
    assert!(hits.is_empty());
    assert_eq!(site_order(ties[0].site), 1);
    assert_eq!(flatten(ties, |_| None).len(), 2);

    assert_eq!(inspect.counters.masters[0].steps, 1);
    mark.restore(&mut inspect);
    assert!(inspect.obs.probes.is_empty());
    assert_eq!(inspect.counters.masters[0].steps, 0);
}

#[test]
fn filter_resumed_hits_and_reduce_the_armed_cut() {
    let mut inspect = Inspect::trace(Journal::default(), TableKind::Fast);
    let site = StopSite::Observed { kind: 1 };
    let source = SourceId::Device(0);
    let at = time(7);
    inspect.resume.replace(&[StopRequest {
        site,
        source,
        at,
        occurrence: 0,
        rule_id: 1,
        reason: (),
        pending: true,
        activity: None,
    }]);

    let table = Synthetic::table(TableKind::Fast);
    let mut run = Execution::new_reference(&mut inspect, time(10), table).with_rule_matches(
        2,
        Pass::Armed,
        &Receipts::new(),
    );
    assert_eq!(run.pass(), Pass::Armed);
    assert!(core::ptr::eq(run.table(), table));
    run.limit_stop(9);
    run.limit_stop(10);
    assert_eq!(run.stop_at(), 9);
    run.with_window(8, |run| assert_eq!(run.target(), 8));
    assert_eq!(run.target(), 10);
    let at_cut = |cut, reason| Hit {
        site,
        source,
        at,
        cut: time(cut),
        occurrence: 0,
        reason,
        pending: true,
    };
    run.insert_hit(at_cut(6, matches()));
    run.insert_hit(at_cut(
        7,
        vec![RuleMatch {
            rule_id: 1,
            reason: (),
        }],
    ));
    assert_eq!(run.stop_at(), 9);
    run.insert_hit(at_cut(7, matches()));
    assert_eq!(run.target(), 7);
    let report = run.finish();
    assert_eq!(report.stop_at, 7);
    assert_eq!(report.through, Some(7));
    assert_eq!(report.hits.len(), 1);
    assert_eq!(
        report.hits[0].reason,
        [RuleMatch {
            rule_id: 2,
            reason: ()
        }]
    );
}

#[derive(Default)]
struct StagedOutput {
    passes: Vec<Time>,
    published: Option<Time>,
}

impl StopPlan<Synthetic, Journal, ()> for StagedOutput {
    type OutputMark = usize;

    fn mark_output(&mut self) -> usize {
        self.passes.len()
    }

    fn rewind_output(&mut self, mark: &usize) {
        self.passes.truncate(*mark);
    }

    fn execute(
        &mut self,
        machine: &mut Machine,
        run: &mut Execution<'_, Inspect<Journal>>,
        from: Time,
        target: Time,
    ) -> Result<(), (Time, RunFault)> {
        Synthetic::run(machine, run, from.edge);
        if run.pass() != Pass::Ties {
            self.passes.push(target);
            run.count(|counts| counts.masters[0].steps += 1);
        }
        let kind = match run.pass() {
            Pass::Armed => 1,
            Pass::Ties => 2,
            _ => return Ok(()),
        };
        run.note_executed(target.edge - 1);
        run.insert_hit(Hit {
            site: StopSite::Observed { kind },
            source: SourceId::Device(0),
            at: time(4),
            cut: time(4),
            occurrence: 0,
            reason: matches(),
            pending: true,
        });
        Ok(())
    }

    fn equality_target(&self, _: &Machine, cut: Time) -> Option<Time> {
        Some(time(cut.edge + 1))
    }

    fn publish(&mut self, _: &mut Machine, cut: Time) {
        assert!(self.published.replace(cut).is_none());
    }
}

#[test]
fn standard_driver_replays_the_prefix_and_recovers_ties() {
    let mut stopped = system(8);
    let mut straight = system(8);
    let mut inspect = Inspect::trace(Journal::default(), TableKind::Fast);
    inspect.stopping = true;
    let mut receipts = Receipts::new();
    let mut output = StagedOutput::default();
    let workspace = StopWorkspace {
        recovery: &mut stopped.slot(),
        equality: &mut stopped.slot(),
        receipts: Some(&mut receipts),
    };
    let RunOutcome::Stopped { cut, stops } = run_stoppable(
        &mut stopped,
        &KEY,
        &mut inspect,
        time(10),
        workspace,
        &mut output,
    ) else {
        panic!("armed run should stop");
    };
    assert_eq!(cut, time(4));
    assert_eq!(stopped.cut(), cut);
    assert_eq!(stops.len(), 2);
    for (stop, rule) in stops.iter().zip(matches()) {
        assert_eq!(stop.site, StopSite::Observed { kind: 2 });
        assert_eq!(stop.at, cut);
        assert!(stop.pending);
        assert_eq!(stop.rule_id, rule.rule_id);
    }

    assert_eq!(output.passes, [cut]);
    assert_eq!(output.published, Some(cut));
    assert_eq!(inspect.counters.masters[0].steps, 1);
    let receipt = receipts.announcements().next().unwrap();
    assert_eq!(receipt.at(), time(5));
    assert_eq!(inspect.obs.probes, [(receipt.event(), false)]);
    assert_eq!(
        straight.run_until(&mut Play, cut, &mut straight.slot()),
        RunOutcome::Reached(cut)
    );
    let mut scratch = stopped.state_scratch();
    let mut stopped_bytes = vec![0; top_state::size_bound(stopped.state())];
    let mut straight_bytes = stopped_bytes.clone();
    top_state::encode(
        stopped.state(),
        Form::Positional,
        &mut stopped_bytes,
        &mut scratch,
    )
    .unwrap();
    top_state::encode(
        straight.state(),
        Form::Positional,
        &mut straight_bytes,
        &mut scratch,
    )
    .unwrap();
    assert_eq!(stopped_bytes, straight_bytes);
}

/// Reports a later fault first. Its shorter replay then finds an earlier one.
struct Faulty;

impl Composition for Faulty {
    type Machine = Machine;
    const REFERENCE_DOMAIN: top_time::DomainId = top_time::DomainId::Md;

    fn table(kind: TableKind) -> &'static ResourceTable {
        Synthetic::table(kind)
    }

    fn device_can_stop(_: &Machine) -> bool {
        true
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars
    }

    fn run<X: Exec>(machine: &mut Machine, run: &mut Execution<'_, X>, from: u64) {
        let ticks = (run.target() - from).to_le_bytes()[0];
        machine.scalars.value += ticks;
        if run.target() > 7 {
            run.stop_device(7, SourceId::Device(1), DeviceError::Slot);
        } else if run.target() > 4 {
            run.stop_device(4, SourceId::Device(2), DeviceError::UnknownClock);
        }
    }
}

#[test]
fn earlier_fault_replay_keeps_the_reporting_source() {
    let machine = system(4).into_machine(&KEY).unwrap();
    let identity = MachineIdentity {
        fingerprint: FINGERPRINT,
        behaviour_epoch: 7,
        tables: Faulty::table(TableKind::Exact).fingerprint(),
        continuations: &[],
        host_event_capacity: 1,
    };
    let synced = Synced::new(machine, NonZeroU64::new(4).unwrap(), &identity).unwrap();
    let mut system = System::<Faulty>::from_synced(synced);
    let mut slot = system.slot();
    assert_eq!(
        system.run_until(&mut Play, time(10), &mut slot),
        RunOutcome::DeviceStopped {
            cut: time(4),
            errors: vec![(SourceId::Device(2), DeviceError::UnknownClock)],
            stops: Vec::new(),
        }
    );
    assert_eq!(system.cut(), time(4));
    assert_eq!(system.machine().scalars.value, 4);
}

/// Run a pass that only announces, publish its cut and return its receipts.
fn announce<C>(
    system: &mut System<C>,
    cut: Time,
    commit: impl FnOnce(&mut Execution<'_, Inspect<Journal>>),
) -> ReceiptUpdate
where
    C: Composition<Machine = Machine> + MachineOwner<Key = owner::Key>,
{
    let mut inspect = Inspect::trace(Journal::default(), TableKind::Fast);
    let from = system.cut().edge;
    let receipts = system.receipts();
    let mut access = system.access(&KEY);
    let pass = access.begin_pass();
    let mut run = Execution::new_reference(&mut inspect, time(cut.edge), C::table(TableKind::Fast))
        .with_observer_matches(from, Pass::Armed, &receipts);
    commit(&mut run);
    let report = run.finish();
    assert!(report.hits.is_empty());
    pass.commit(cut);
    report.receipts
}

#[test]
fn accepted_receipts_carry_announcements_and_interrupts_between_passes() {
    let mut system = system(4);
    assert_eq!(system.receipts().announcements().count(), 0);

    let update = announce(&mut system, time(4), |run| {
        run.set_interrupt_acceptance(0, Some(3));
        run.announce_boundary(0, 4, None);
        run.announce_boundary(0, 5, Some(0x40));
        run.announce_boundary(1, 6, None);
    });
    assert!(system.access(&KEY).accept_receipts(&update));
    let receipts = system.receipts();
    // The instruction end at the cut has been consumed.
    assert!(!receipts.instruction_end_announced(0));
    assert!(receipts.instruction_end_announced(1));
    assert!(!receipts.instruction_end_announced(u8::MAX));
    let entry = receipts.announcements().next().unwrap();
    assert_eq!(
        entry.event(),
        ProbeEvent::HandlerEntry {
            master: 0,
            pc: 0x40,
            at: 5,
        }
    );
    assert_eq!((entry.at(), entry.accepted_at()), (time(5), Some(time(3))));

    // The next pass starts with the acceptance instant of the first one.
    let update = announce(&mut system, time(6), |run| {
        run.announce_boundary(0, 9, Some(0x44));
    });
    assert!(system.access(&KEY).accept_receipts(&update));
    let receipts = system.receipts();
    assert_eq!(receipts.announcements().count(), 1);
    let entry = receipts.announcements().next().unwrap();
    assert_eq!((entry.at(), entry.accepted_at()), (time(9), Some(time(3))));

    system
        .access(&KEY)
        .edit::<_, StateError>(|machine| {
            machine.scalars.value = 1;
            Ok(((), true))
        })
        .unwrap();
    assert_eq!(system.receipts().announcements().count(), 0);

    // Accepting after the edit does not bring the older receipts back.
    let update = announce(&mut system, time(7), |run| {
        run.announce_boundary(1, 8, Some(0x48));
    });
    assert!(system.access(&KEY).accept_receipts(&update));
    let receipts = system.receipts();
    assert_eq!(receipts.announcements().count(), 1);
    let entry = receipts.announcements().next().unwrap();
    assert_eq!((entry.at(), entry.accepted_at()), (time(8), None));
}

#[test]
fn a_finished_pass_reports_the_interrupt_acceptance_of_each_master() {
    let mut system = system(4);
    let update = announce(&mut system, time(4), |run| {
        run.set_interrupt_acceptance(0, Some(2));
        run.set_interrupt_acceptance(1, Some(1));
        run.set_interrupt_acceptance(1, Some(3));
    });
    assert_eq!(update.interrupt_acceptance(0), Some(time(2)));
    assert_eq!(update.interrupt_acceptance(1), Some(time(3)));
    assert_eq!(update.interrupt_acceptance(2), None);
    assert_eq!(update.interrupt_acceptance(u8::MAX), None);
    assert!(system.access(&KEY).accept_receipts(&update));

    // A later pass keeps the instant it started from until it changes it.
    let update = announce(&mut system, time(5), |run| {
        run.set_interrupt_acceptance(1, None);
    });
    assert_eq!(update.interrupt_acceptance(0), Some(time(2)));
    assert_eq!(update.interrupt_acceptance(1), None);
}

#[test]
fn forgetting_announcements_keeps_the_accepted_ones() {
    let mut system = system(4);
    let update = announce(&mut system, time(4), |run| {
        run.set_interrupt_acceptance(0, Some(2));
        run.announce_boundary(0, 9, None);
    });
    assert!(system.access(&KEY).accept_receipts(&update));

    let update = announce(&mut system, time(5), |run| {
        run.announce_boundary(0, 7, None);
        run.announce_boundary(0, 8, Some(0x40));
        run.announce_boundary(1, 6, None);
        run.forget_announcements(0);
        // The acceptance instant is gone with the announcements.
        run.announce_boundary(0, 10, Some(0x44));
    });
    assert!(system.access(&KEY).accept_receipts(&update));
    let kept: Vec<_> = system
        .receipts()
        .announcements()
        .map(|receipt| (receipt.at(), receipt.accepted_at()))
        .collect();
    assert_eq!(kept, [(time(9), None), (time(10), None), (time(6), None)]);
}

#[test]
fn receipts_are_refused_away_from_their_published_cut() {
    let mut system = system(4);
    let update = announce(&mut system, time(4), |run| {
        run.announce_boundary(0, 9, None);
    });
    // Dropping the guard leaves the machine provisional.
    let _ = system.access(&KEY).begin_pass();
    assert!(!system.access(&KEY).accept_receipts(&update));

    system.access(&KEY).begin_pass().commit(Time::pcfx(4));
    assert!(!system.access(&KEY).accept_receipts(&update));
    assert_eq!(system.receipts().announcements().count(), 0);

    system.access(&KEY).begin_pass().commit(time(4));
    assert!(system.access(&KEY).accept_receipts(&update));
    assert!(system.receipts().instruction_end_announced(0));
}

#[test]
fn observer_matching_delivers_a_resumed_probe_once() {
    let event = ProbeEvent::Insn {
        master: 0,
        pc: 0x10,
        at: 2,
    };
    for (exact, deliveries) in [(false, 1), (true, 2)] {
        let mut inspect = Inspect::trace(Journal::default(), TableKind::Fast);
        inspect.resume.replace(&[StopRequest {
            site: StopSite::Probe(event),
            source: SourceId::Master(0),
            at: time(2),
            occurrence: 0,
            rule_id: 1,
            reason: (),
            pending: true,
            activity: None,
        }]);
        let run =
            Execution::new_reference(&mut inspect, time(4), Synthetic::table(TableKind::Fast));
        let receipts = Receipts::new();
        let mut run = if exact {
            run.with_rule_matches(2, Pass::Armed, &receipts)
        } else {
            run.with_observer_matches(2, Pass::Armed, &receipts)
        };
        run.probe(&event);
        // Exact matching still finds the rule that the stop did not waive.
        assert_eq!(run.finish().hits.len(), usize::from(exact));
        assert_eq!(inspect.obs.probes, [(event, true)]);
        assert_eq!(inspect.obs.deliveries, deliveries);
    }
}

/// Cannot run past edge 6, and past edge 4 once a pass is short enough.
struct Failing;

impl Composition for Failing {
    type Machine = Machine;
    const REFERENCE_DOMAIN: top_time::DomainId = top_time::DomainId::Md;

    fn table(kind: TableKind) -> &'static ResourceTable {
        Synthetic::table(kind)
    }

    fn run_interval<X: Exec>(
        machine: &mut Machine,
        run: &mut Execution<'_, X>,
        from: u64,
        target: Time,
    ) -> Result<(), (Time, RunFault)> {
        for limit in [6, 4] {
            if target.edge > limit {
                return Err((time(limit), RunFault::UnknownHardware("fixture")));
            }
        }
        Self::run(machine, run, from);
        Ok(())
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars
    }

    fn run<X: Exec>(machine: &mut Machine, run: &mut Execution<'_, X>, from: u64) {
        machine.scalars.value += (run.target() - from).to_le_bytes()[0];
        run.announce_boundary(0, run.target() + 1, None);
    }
}

impl MachineOwner for Failing {
    type Key = owner::Key;
}

fn failing_system() -> System<Failing> {
    let machine = system(4).into_machine(&KEY).unwrap();
    let identity = MachineIdentity {
        fingerprint: FINGERPRINT,
        behaviour_epoch: 7,
        tables: Failing::table(TableKind::Exact).fingerprint(),
        continuations: &[],
        host_event_capacity: 1,
    };
    let synced = Synced::new(machine, NonZeroU64::new(4).unwrap(), &identity).unwrap();
    System::from_synced(synced)
}

#[test]
fn a_custom_loop_retains_the_prefix_before_a_fault() {
    let mut system = failing_system();
    let mut recovery = system.slot();
    system.save(&mut recovery).unwrap();
    let mut inspect = Inspect::trace(Journal::default(), TableKind::Fast);
    let table = Failing::table(TableKind::Fast);
    let entry = RunMark::take(&mut inspect);

    let mut access = system.access(&KEY);
    let mut pass = access.begin_pass();
    let mut run = Execution::new_reference(&mut inspect, time(10), table);
    assert_eq!(run.device_stop(), None);
    let fault = Failing::run_interval(pass.machine_mut(), &mut run, 0, time(10)).unwrap_err();
    assert_eq!(fault.0, time(6));

    let retained = access
        .retain_fault_prefix(&mut inspect, table, &mut recovery, &entry, time(0), fault)
        .unwrap();
    assert_eq!(retained, (time(4), RunFault::UnknownHardware("fixture")));
    assert_eq!(system.cut(), time(4));
    assert_eq!(system.machine().scalars.value, 4);
    assert!(system.receipts().instruction_end_announced(0));
}

#[test]
fn a_fault_prefix_after_an_edit_replaces_the_older_receipts() {
    let mut system = failing_system();
    let update = announce(&mut system, time(0), |run| {
        run.announce_boundary(1, 9, None);
    });
    assert!(system.access(&KEY).accept_receipts(&update));
    assert!(system.receipts().instruction_end_announced(1));
    system
        .access(&KEY)
        .edit::<_, StateError>(|machine| {
            machine.scalars.value = 1;
            Ok(((), true))
        })
        .unwrap();

    let mut recovery = system.slot();
    system.save(&mut recovery).unwrap();
    let mut inspect = Inspect::trace(Journal::default(), TableKind::Fast);
    let entry = RunMark::take(&mut inspect);
    let retained = system
        .access(&KEY)
        .retain_fault_prefix(
            &mut inspect,
            Failing::table(TableKind::Fast),
            &mut recovery,
            &entry,
            time(0),
            (time(6), RunFault::UnknownHardware("fixture")),
        )
        .unwrap();
    assert_eq!(retained.0, time(4));
    // The replayed prefix announced master 0. Master 1 was announced before the edit.
    let receipts = system.receipts();
    assert!(receipts.instruction_end_announced(0));
    assert!(!receipts.instruction_end_announced(1));
}

/// Two crystals. Two ticks of the reference domain last as long as five of the
/// second one.
struct Twin;

/// The timebase ends at this edge of either domain.
const HORIZON: u64 = 1_000;

impl Composition for Twin {
    type Machine = Machine;
    const REFERENCE_DOMAIN: top_time::DomainId = top_time::DomainId::Md;
    const SECOND_DOMAIN: Option<top_time::DomainId> = Some(top_time::DomainId::Cd);

    fn joint_order(_: &Machine, a: Time, b: Time) -> Option<Ordering> {
        let scaled = |at: Time| match at.domain {
            _ if at.edge > HORIZON => None,
            top_time::DomainId::Md => Some(at.edge * 5),
            top_time::DomainId::Cd => Some(at.edge * 2),
            _ => None,
        };
        Some(scaled(a)?.cmp(&scaled(b)?))
    }

    fn table(kind: TableKind) -> &'static ResourceTable {
        Synthetic::table(kind)
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars
    }

    fn run<X: Exec>(_: &mut Machine, _: &mut Execution<'_, X>, _: u64) {}
}

impl MachineOwner for Twin {
    type Key = owner::Key;
}

/// Local slot and observer ID of the only master on the second crystal.
const SECOND_SLOT: u8 = 0;
const SECOND_MASTER: u8 = 7;

fn second(edge: u64) -> Time {
    Time {
        domain: top_time::DomainId::Cd,
        edge,
    }
}

fn twin_system() -> System<Twin> {
    two_crystals()
}

fn two_crystals<C: Composition<Machine = Machine>>() -> System<C> {
    let machine = system(4).into_machine(&KEY).unwrap();
    let identity = MachineIdentity {
        fingerprint: FINGERPRINT,
        behaviour_epoch: 7,
        tables: C::table(TableKind::Exact).fingerprint(),
        continuations: &[],
        host_event_capacity: 1,
    };
    let synced = Synced::new(machine, NonZeroU64::new(4).unwrap(), &identity).unwrap();
    System::from_synced(synced)
}

/// Finish a pass that starts from `receipts`, without changing the machine.
fn joint_pass<C: Composition>(
    machine: &C::Machine,
    receipts: &JointReceipts,
    commit: impl FnOnce(&mut Execution<'_, Inspect<Journal>>),
) -> JointReport<Vec<RuleMatch<()>>> {
    let mut inspect = Inspect::trace(Journal::default(), TableKind::Fast);
    let mut run = Execution::new_reference(&mut inspect, time(4), C::table(TableKind::Fast))
        .with_joint_matches::<C, _>(0, Pass::Retain, receipts);
    commit(&mut run);
    run.finish_joint::<C>(machine)
}

/// Run a pass from the published cut to `cut` and publish it.
fn joint_step<C: Composition<Machine = Machine> + MachineOwner<Key = owner::Key>>(
    system: &mut System<C>,
    cut: Time,
    commit: impl FnOnce(&mut Execution<'_, Inspect<Journal>>),
) {
    let mut receipts = system.joint_receipts();
    let report = joint_pass::<C>(system.machine(), &receipts, commit);
    assert!(receipts.accept::<C>(system.machine(), &report.pass.receipts, &report.second, cut));
    let mut access = system.access(&KEY);
    access.begin_pass().commit(cut);
    assert!(access.accept_joint_receipts(&receipts));
}

fn instants(receipts: &JointReceipts) -> Vec<Time> {
    receipts.announcements().map(Receipt::at).collect()
}

#[test]
fn a_second_domain_boundary_is_matched_once_at_its_own_instant() {
    let mut system = twin_system();
    assert_eq!(system.joint_receipts().announcements().count(), 0);

    // The cut is between the reference edges 1 and 2.
    joint_step(&mut system, second(3), |run| {
        run.announce_boundary(0, 4, None);
        assert!(run.set_second_interrupt_acceptance(SECOND_SLOT, Some(6)));
        assert!(run.announce_second_boundary(SECOND_SLOT, SECOND_MASTER, 8, None));
        assert!(run.announce_second_boundary(SECOND_SLOT, SECOND_MASTER, 9, Some(0x40)));
    });
    let receipts = system.joint_receipts();
    assert!(receipts.reference().instruction_end_announced(0));
    assert!(receipts.second_instruction_end_announced(SECOND_SLOT));
    assert!(!receipts.second_instruction_end_announced(SECOND_SLOT + 1));
    assert!(!receipts.second_instruction_end_announced(u8::MAX));
    // The reference domain comes first, although its boundary is the last one.
    assert_eq!(instants(&receipts), [time(4), second(8), second(9)]);

    let earliest = receipts
        .announcements()
        .min_by(|a, b| Twin::joint_order(system.machine(), a.at(), b.at()).unwrap())
        .unwrap();
    let hit = earliest.hit(matches());
    assert_eq!((hit.at, hit.cut), (second(8), second(8)));
    assert_eq!(hit.source, SourceId::Master(SECOND_MASTER));
    assert_eq!(
        hit.site,
        StopSite::Probe(ProbeEvent::InsnEnd {
            master: SECOND_MASTER,
            at: 8,
        })
    );
    assert!(!hit.pending);
    assert!(earliest.handler_fact().is_none());

    // A stop there consumes the instruction end and keeps the rest.
    joint_step(&mut system, hit.cut, |_| {});
    let receipts = system.joint_receipts();
    assert!(!receipts.second_instruction_end_announced(SECOND_SLOT));
    assert_eq!(instants(&receipts), [time(4), second(9)]);
    let entry = receipts.announcements().last().unwrap();
    assert_eq!(entry.accepted_at(), Some(second(6)));
    assert!(entry.hit(matches()).pending);

    joint_step(&mut system, time(4), |_| {});
    assert_eq!(system.joint_receipts().announcements().count(), 0);
}

#[test]
fn interrupt_acceptance_of_the_second_domain_reaches_a_later_pass() {
    let mut system = twin_system();
    joint_step(&mut system, second(3), |run| {
        assert!(run.set_second_interrupt_acceptance(SECOND_SLOT, Some(2)));
    });
    joint_step(&mut system, second(5), |run| {
        assert!(run.announce_second_boundary(SECOND_SLOT, SECOND_MASTER, 6, Some(0x40)));
        assert!(run.set_second_interrupt_acceptance(SECOND_SLOT, None));
    });
    let receipts = system.joint_receipts();
    let entry = receipts.announcements().next().unwrap();
    assert_eq!(entry.accepted_at(), Some(second(2)));

    joint_step(&mut system, second(6), |run| {
        assert!(run.announce_second_boundary(SECOND_SLOT, SECOND_MASTER, 7, Some(0x40)));
    });
    let receipts = system.joint_receipts();
    let entry = receipts.announcements().next().unwrap();
    assert_eq!((entry.at(), entry.accepted_at()), (second(7), None));
}

#[test]
fn a_joint_cut_compares_both_domains_exactly() {
    // Each cut with the announcements that stay. Reference edge 3 is at 7.5 and
    // edge 4 at 10 on the second grid. The handler entries are at 4 and 8.
    for (cut, kept) in [
        (second(7), vec![time(3), time(4), second(8), second(8)]),
        // At the cut the handler entry stays and the instruction end goes.
        (second(8), vec![time(4), second(8)]),
        (second(9), vec![time(4)]),
        (time(3), vec![time(4), second(8), second(8)]),
        (time(4), vec![time(4)]),
        (second(11), vec![]),
    ] {
        let mut system = twin_system();
        joint_step(&mut system, cut, |run| {
            run.announce_boundary(0, 3, None);
            run.announce_boundary(0, 4, Some(0x40));
            assert!(run.announce_second_boundary(SECOND_SLOT, SECOND_MASTER, 8, None));
            assert!(run.announce_second_boundary(SECOND_SLOT, SECOND_MASTER, 8, Some(0x40)));
        });
        assert_eq!(instants(&system.joint_receipts()), kept, "{cut:?}");
    }
}

// Bus slot 1 shares its number with the reference video master. Its history
// is slot 0, and its combined ID does not fit in either local mask.
const LIVE_MASTER: u8 = 42;
const SOURCES: &[ObservationSource] = &[
    ObservationSource {
        master: 0,
        rank: 0,
        history: None,
    },
    ObservationSource {
        master: LIVE_MASTER,
        rank: 3,
        history: Some(SECOND_SLOT),
    },
];

fn after_second(at: Time) -> Time {
    assert_eq!(at.domain, second(0).domain);
    time(at.edge * 2 / 5 + 1)
}

#[test]
fn live_second_probes_use_the_unit_mapping_and_joint_entry_cut() {
    let mut system = twin_system();
    // Entry is strictly between reference edges 3 and 4.
    joint_step(&mut system, second(9), |_| {});
    let mut inspect = Inspect::trace(Journal::default(), TableKind::Fast);
    let mut run = Execution::new_reference(&mut inspect, time(20), Twin::table(TableKind::Fast))
        .with_joint_matches::<Twin, _>(4, Pass::Armed, &system.joint_receipts());
    let event = |master, at| ProbeEvent::Insn {
        master,
        pc: 0x40,
        at,
    };
    assert!(run.second_bank().is_none());
    run.probe_second(event(1, 10), None, after_second);
    assert!(run.policy().obs.probes.is_empty());
    let bank = ObservationBank::new(declaration::EXACT, SOURCES);
    let (bank, ()) = run.with_second_bank::<Twin, _>(bank, |run| {
        assert!(run.second_bank().unwrap().table().is_global());
        run.count_second(SECOND_SLOT, |c| c.steps += 1);
        run.probe(&event(1, 3));
        run.probe(&event(1, 4));
        for edge in [8, 9, 9, HORIZON + 1] {
            run.probe_second(event(1, edge), None, after_second);
        }
        run.note_second_commit(SECOND_SLOT, 10);
        run.probe_second(event(1, 10), None, after_second);
        // A shared slot and an absent slot have no second history.
        run.probe_second(event(0, 10), None, after_second);
        run.probe_second(event(u8::MAX, 10), None, after_second);
    });
    assert!(run.second_bank().is_none());
    assert_eq!(bank.counters(0).unwrap().steps, 1);
    assert_eq!(run.target(), 20);
    let report = run.finish_joint::<Twin>(system.machine());
    let hits = report.pass.hits;
    assert_eq!(hits.len(), 4);
    assert_eq!(hits[0].at, time(4));
    assert_eq!(hits[1].site, StopSite::Probe(event(LIVE_MASTER, 9)));
    assert_eq!(hits[1].source, SourceId::Master(LIVE_MASTER));
    assert_eq!((hits[1].occurrence, hits[2].occurrence), (0, 1));
    assert!(hits[1].pending && hits[2].pending);
    assert_eq!((hits[3].at, hits[3].cut), (second(10), time(5)));
    assert!(!hits[3].pending);
    assert_eq!(inspect.obs.probes.len(), 7);

    inspect.future_hits().extend(hits.into_iter().skip(3));
    let mut ties = Vec::new();
    take_ties_by(inspect.future_hits(), &mut ties, |at| {
        Twin::joint_order(system.machine(), at, time(5)).unwrap()
    });
    assert_eq!(ties.len(), 1);
    assert!(inspect.future_hits().is_empty());

    // A new pass reuses the allocation, never the counter, commit or ordinal.
    let mut run = Execution::new_reference(&mut inspect, time(20), Twin::table(TableKind::Fast))
        .with_joint_matches::<Twin, _>(4, Pass::Scan, &system.joint_receipts());
    let (bank, ()) = run.with_second_bank::<Twin, _>(bank, |run| {
        run.probe_second(event(1, 10), None, after_second);
    });
    let report = run.finish_joint::<Twin>(system.machine());
    let hit = &report.pass.hits[0];
    assert_eq!(
        (hit.cut, hit.occurrence, hit.pending),
        (second(10), 0, true)
    );
    assert_eq!(bank.counters(0).unwrap().steps, 0);
}

#[test]
fn bankless_run_forgets_pending_acceptance_but_keeps_announced_time() {
    let mut system = twin_system();
    joint_step(&mut system, time(1), |run| {
        assert!(run.set_second_interrupt_acceptance(SECOND_SLOT, Some(1)));
        assert!(run.announce_second_boundary(SECOND_SLOT, SECOND_MASTER, 7, Some(0x10)));
        assert!(run.set_second_interrupt_acceptance(SECOND_SLOT, Some(2)));
    });
    let mut slot = system.slot();
    assert_eq!(
        system.run_until(&mut Play, time(2), &mut slot),
        RunOutcome::Reached(time(2))
    );
    let receipts = system.joint_receipts();
    assert_eq!(
        receipts.announcements().next().unwrap().accepted_at(),
        Some(second(1))
    );
    joint_step(&mut system, time(3), |run| {
        assert!(run.announce_second_boundary(SECOND_SLOT, SECOND_MASTER, 9, Some(0x20)));
    });
    assert_eq!(
        system
            .joint_receipts()
            .announcements()
            .next()
            .unwrap()
            .accepted_at(),
        None
    );
}

/// [`Twin`] with the device faults of [`Faulty`], the earlier one at edge 4.
struct FaultyTwin;

impl Composition for FaultyTwin {
    type Machine = Machine;
    const REFERENCE_DOMAIN: top_time::DomainId = Twin::REFERENCE_DOMAIN;
    const SECOND_DOMAIN: Option<top_time::DomainId> = Twin::SECOND_DOMAIN;

    fn joint_order(machine: &Machine, a: Time, b: Time) -> Option<Ordering> {
        Twin::joint_order(machine, a, b)
    }

    fn table(kind: TableKind) -> &'static ResourceTable {
        Synthetic::table(kind)
    }

    fn device_can_stop(_: &Machine) -> bool {
        true
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars
    }

    fn run<X: Exec>(machine: &mut Machine, run: &mut Execution<'_, X>, from: u64) {
        Faulty::run(machine, run, from);
        if X::STEPPED {
            let bank = ObservationBank::new(declaration::EXACT, SOURCES);
            run.with_second_bank::<Self, _>(bank, |run| {
                run.probe_second(
                    ProbeEvent::HandlerEntry {
                        master: 1,
                        at: 12,
                        pc: 0x40,
                    },
                    Some(8),
                    after_second,
                );
            });
        }
    }
}

impl MachineOwner for FaultyTwin {
    type Key = owner::Key;
}

/// Announce an instruction end and a handler entry in each domain: at edge 4
/// of the reference domain, and at `edge` of the second one.
fn announce_both_domains(run: &mut Execution<'_, Inspect<Journal>>, edge: u64) {
    run.announce_boundary(0, 4, None);
    run.announce_boundary(0, 4, Some(0x20));
    assert!(run.announce_second_boundary(SECOND_SLOT, SECOND_MASTER, edge, None));
    assert!(run.announce_second_boundary(SECOND_SLOT, SECOND_MASTER, edge, Some(0x40)));
}

#[test]
fn a_plain_run_filters_both_domains_like_a_stoppable_one() {
    // Edge 4 of the reference domain is edge 10 of the second one.
    for edge in [9, 10, 11] {
        for cut in [3, 4, 5].map(time) {
            let mut plain = twin_system();
            joint_step(&mut plain, time(1), |run| announce_both_domains(run, edge));
            assert_eq!(plain.joint_receipts().announcements().count(), 4);
            let mut slot = plain.slot();
            assert_eq!(
                plain.run_until(&mut Play, cut, &mut slot),
                RunOutcome::Reached(cut)
            );

            let mut stoppable = twin_system();
            joint_step(&mut stoppable, time(1), |run| {
                announce_both_domains(run, edge);
            });
            joint_step(&mut stoppable, cut, |_| {});
            assert_eq!(
                instants(&plain.joint_receipts()),
                instants(&stoppable.joint_receipts()),
                "second edge {edge}, cut {cut:?}"
            );
        }
    }
}

#[test]
fn each_recovery_pass_seeds_the_second_bank_from_accepted_receipts() {
    let mut system = two_crystals::<FaultyTwin>();
    joint_step(&mut system, time(1), |run| {
        assert!(run.set_second_interrupt_acceptance(SECOND_SLOT, Some(2)));
    });
    let mut slot = system.slot();
    let mut inspect = Inspect::trace(Journal::default(), TableKind::Exact);
    let outcome = system.run_until(&mut inspect, time(10), &mut slot);
    assert!(matches!(outcome, RunOutcome::DeviceStopped { cut, .. } if cut == time(4)));
    assert_eq!(inspect.obs.deliveries, 3);
    assert_eq!(inspect.obs.probes.len(), 1);
    let receipts = system.joint_receipts();
    let entry = receipts.announcements().next().unwrap();
    assert_eq!(
        (entry.at(), entry.accepted_at()),
        (second(12), Some(second(2)))
    );
    assert_eq!(
        entry.event(),
        ProbeEvent::HandlerEntry {
            master: LIVE_MASTER,
            at: 12,
            pc: 0x40
        }
    );
}

#[test]
fn a_faulted_plain_run_filters_both_domains_at_its_cut() {
    for (edge, kept) in [
        (9, vec![time(4)]),
        (10, vec![time(4), second(10)]),
        (11, vec![time(4), second(11), second(11)]),
    ] {
        let mut system = two_crystals::<FaultyTwin>();
        joint_step(&mut system, time(1), |run| announce_both_domains(run, edge));
        let mut slot = system.slot();
        let outcome = system.run_until(&mut Play, time(10), &mut slot);
        assert!(matches!(outcome, RunOutcome::DeviceStopped { cut, .. } if cut == time(4)));
        assert_eq!(instants(&system.joint_receipts()), kept, "{edge}");
    }
}

#[test]
fn a_refused_joint_update_changes_nothing() {
    let mut system = twin_system();
    joint_step(&mut system, time(1), |run| {
        run.announce_boundary(0, 9, None);
        assert!(run.announce_second_boundary(SECOND_SLOT, SECOND_MASTER, 9, None));
    });
    let mut receipts = system.joint_receipts();
    let before = instants(&receipts);
    let machine = system.machine();

    let report = joint_pass::<Twin>(system.machine(), &receipts, |run| {
        run.announce_boundary(0, 12, None);
        assert!(run.announce_second_boundary(SECOND_SLOT, SECOND_MASTER, 12, None));
    });
    let update = &report.pass.receipts;
    for cut in [Time::pcfx(2), time(HORIZON + 1), second(HORIZON + 1)] {
        assert!(!receipts.accept::<Twin>(machine, update, &report.second, cut));
        assert_eq!(instants(&receipts), before, "{cut:?}");
    }

    // An announcement outside the timebase refuses the whole update.
    for (reference, other) in [(HORIZON + 1, 12), (12, HORIZON + 1)] {
        let far = joint_pass::<Twin>(system.machine(), &receipts, |run| {
            run.announce_boundary(0, reference, None);
            assert!(run.announce_second_boundary(SECOND_SLOT, SECOND_MASTER, other, None));
        });
        assert!(!receipts.accept::<Twin>(machine, &far.pass.receipts, &far.second, time(2)));
        assert_eq!(instants(&receipts), before);
    }

    // A pass without the second domain has no update for it.
    let single = joint_pass::<Synthetic>(system.machine(), &receipts, |run| {
        assert!(!run.announce_second_boundary(SECOND_SLOT, SECOND_MASTER, 12, None));
        assert!(!run.set_second_interrupt_acceptance(SECOND_SLOT, Some(12)));
    });
    assert!(!receipts.accept::<Twin>(machine, &single.pass.receipts, &single.second, time(2)));
    assert!(!receipts.accept::<Synthetic>(machine, update, &report.second, time(2)));
    assert_eq!(instants(&receipts), before);

    assert!(receipts.accept::<Twin>(machine, update, &report.second, time(2)));
    assert_eq!(instants(&receipts), [time(12), second(12)]);
}

#[test]
fn joint_receipts_are_published_only_at_their_cut_and_epoch() {
    let mut system = twin_system();
    let mut receipts = system.joint_receipts();
    let report = joint_pass::<Twin>(system.machine(), &receipts, |run| {
        assert!(run.announce_second_boundary(SECOND_SLOT, SECOND_MASTER, 30, None));
    });
    assert!(receipts.accept::<Twin>(
        system.machine(),
        &report.pass.receipts,
        &report.second,
        time(4)
    ));

    // Dropping the guard leaves the machine provisional.
    let _ = system.access(&KEY).begin_pass();
    assert!(!system.access(&KEY).accept_joint_receipts(&receipts));
    for cut in [second(9), second(11), Time::pcfx(4)] {
        system.access(&KEY).begin_pass().commit(cut);
        assert!(!system.access(&KEY).accept_joint_receipts(&receipts));
    }
    assert_eq!(system.joint_receipts().announcements().count(), 0);

    // The same instant on the other grid is the same cut.
    system.access(&KEY).begin_pass().commit(second(10));
    assert!(system.access(&KEY).accept_joint_receipts(&receipts));
    assert_eq!(instants(&system.joint_receipts()), [second(30)]);
    // The door of a single domain would leave the second history behind.
    assert!(!system.access(&KEY).accept_receipts(&report.pass.receipts));

    system
        .access(&KEY)
        .edit::<_, StateError>(|machine| {
            machine.scalars.value = 1;
            Ok(((), true))
        })
        .unwrap();
    assert_eq!(system.joint_receipts().announcements().count(), 0);
    assert!(!system.access(&KEY).accept_joint_receipts(&receipts));
    assert_eq!(system.joint_receipts().announcements().count(), 0);
}

#[test]
fn a_single_domain_composition_has_no_joint_receipts_to_publish() {
    let mut system = system(4);
    let update = announce(&mut system, time(4), |run| {
        run.announce_boundary(0, 9, None);
    });
    assert!(system.access(&KEY).accept_receipts(&update));
    let receipts = system.joint_receipts();
    assert_eq!(instants(&receipts), [time(9)]);
    assert!(!system.access(&KEY).accept_joint_receipts(&receipts));
}

#[test]
fn a_slot_outside_the_second_history_is_refused() {
    let system = twin_system();
    let outside = u8::try_from(MAX_SECOND_MASTERS).unwrap();
    let mut receipts = system.joint_receipts();
    let report = joint_pass::<Twin>(system.machine(), &receipts, |run| {
        for slot in [outside, u8::MAX] {
            assert!(!run.announce_second_boundary(slot, SECOND_MASTER, 9, None));
            assert!(!run.set_second_interrupt_acceptance(slot, Some(9)));
        }
        assert!(run.announce_second_boundary(outside - 1, SECOND_MASTER, 9, None));
    });
    assert!(receipts.accept::<Twin>(
        system.machine(),
        &report.pass.receipts,
        &report.second,
        time(1)
    ));
    assert_eq!(instants(&receipts), [second(9)]);
}

/// Changes the machine and then fails, in every run.
struct Unreadable<const DECLARED: bool>;

impl<const DECLARED: bool> Composition for Unreadable<DECLARED> {
    type Machine = Machine;
    const REFERENCE_DOMAIN: top_time::DomainId = top_time::DomainId::Md;

    fn table(kind: TableKind) -> &'static ResourceTable {
        Synthetic::table(kind)
    }

    fn device_can_stop(_: &Machine) -> bool {
        DECLARED
    }

    fn run_interval<X: Exec>(
        machine: &mut Machine,
        _: &mut Execution<'_, X>,
        from: u64,
        _: Time,
    ) -> Result<(), (Time, RunFault)> {
        machine.scalars.value += 1;
        Err((time(from), RunFault::UnknownHardware("fixture")))
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars
    }

    fn run<X: Exec>(_: &mut Machine, _: &mut Execution<'_, X>, _: u64) {}
}

fn unreadable_system<const DECLARED: bool>() -> System<Unreadable<DECLARED>> {
    let machine = system(4).into_machine(&KEY).unwrap();
    let identity = MachineIdentity {
        fingerprint: FINGERPRINT,
        behaviour_epoch: 7,
        tables: Synthetic::table(TableKind::Exact).fingerprint(),
        continuations: &[],
        host_event_capacity: 1,
    };
    let synced = Synced::new(machine, NonZeroU64::new(4).unwrap(), &identity).unwrap();
    System::from_synced(synced)
}

#[test]
fn an_undeclared_fault_leaves_the_machine_inside_the_run() {
    let mut system = unreadable_system::<false>();
    let mut slot = system.slot();
    let mut start = system.slot();
    system.save(&mut start).unwrap();
    let undeclared = StateError::IncompatibleOption(UNDECLARED_FAULT);
    assert_eq!(
        system.run_until(&mut Play, time(10), &mut slot),
        RunOutcome::StateError(undeclared)
    );
    assert_eq!(system.cut(), time(0));
    assert_eq!(system.save(&mut slot), Err(StateError::Provisional));
    assert_eq!(
        system.run_until(&mut Play, time(10), &mut slot),
        RunOutcome::StateError(StateError::Provisional)
    );
    // The refused run did not execute.
    assert_eq!(system.machine().scalars.value, 1);

    system.load(&mut start).unwrap();
    assert_eq!(system.machine().scalars.value, 0);
    system.save(&mut slot).unwrap();
    assert_eq!(
        system.run_until(&mut Play, time(10), &mut slot),
        RunOutcome::StateError(undeclared)
    );
}

#[test]
fn a_declared_fault_stops_where_the_run_began() {
    let mut system = unreadable_system::<true>();
    let mut slot = system.slot();
    assert_eq!(
        system.run_until(&mut Play, time(10), &mut slot),
        RunOutcome::UnknownHardware {
            cut: time(0),
            evidence: "fixture",
        }
    );
    assert_eq!(system.cut(), time(0));
    assert_eq!(system.machine().scalars.value, 0);
    system.save(&mut slot).unwrap();
}

/// Declares `device_can_stop == false` yet calls `Execution::stop_device`.
struct UndeclaredDeviceStop;

impl Composition for UndeclaredDeviceStop {
    type Machine = Machine;
    const REFERENCE_DOMAIN: top_time::DomainId = top_time::DomainId::Md;

    fn table(kind: TableKind) -> &'static ResourceTable {
        Synthetic::table(kind)
    }

    fn device_can_stop(_: &Machine) -> bool {
        false
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars
    }

    fn run<X: Exec>(machine: &mut Machine, run: &mut Execution<'_, X>, _: u64) {
        machine.scalars.value += 1;
        run.stop_device(5, SourceId::Device(1), DeviceError::Slot);
    }
}

#[test]
fn an_undeclared_device_stop_keeps_the_stop_at_its_cut() {
    let machine = system(4).into_machine(&KEY).unwrap();
    let identity = MachineIdentity {
        fingerprint: FINGERPRINT,
        behaviour_epoch: 7,
        tables: UndeclaredDeviceStop::table(TableKind::Exact).fingerprint(),
        continuations: &[],
        host_event_capacity: 1,
    };
    let synced = Synced::new(machine, NonZeroU64::new(4).unwrap(), &identity).unwrap();
    let mut system = System::<UndeclaredDeviceStop>::from_synced(synced);
    let mut slot = system.slot();
    assert_eq!(
        system.run_until(&mut Play, time(10), &mut slot),
        RunOutcome::DeviceStopped {
            cut: time(5),
            errors: vec![(SourceId::Device(1), DeviceError::Slot)],
            stops: Vec::new(),
        }
    );
    assert_eq!(system.cut(), time(5));
    assert_eq!(system.machine().scalars.value, 1);
    system.save(&mut slot).unwrap();
}

/// A board that draws in jobs: each job fills one band of the block from the
/// edge it draws at.
struct Banded;

impl Composition for Banded {
    type Machine = Machine;
    const REFERENCE_DOMAIN: top_time::DomainId = Synthetic::REFERENCE_DOMAIN;

    fn table(kind: TableKind) -> &'static ResourceTable {
        Synthetic::table(kind)
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars
    }

    fn run<X: Exec>(machine: &mut Machine, run: &mut Execution<'_, X>, from: u64) {
        let target = run.target();
        if from >= target {
            return;
        }
        let workers = run.policy().workers();
        let shade = target.to_le_bytes()[0];
        let mut picture = [0; 64];
        let band = picture.len().div_ceil(workers.width());
        let mut jobs: Vec<_> = picture
            .chunks_mut(band)
            .enumerate()
            .map(|(number, out)| {
                move || {
                    for (x, pixel) in out.iter_mut().enumerate() {
                        let at = u8::try_from(number * band + x).unwrap();
                        *pixel = at.wrapping_mul(7) ^ shade;
                    }
                }
            })
            .collect();
        let mut batch: Vec<&mut Job<'_>> = jobs.iter_mut().map(|job| job as _).collect();
        workers.run(&mut batch);
        assert!(machine.bytes.write(0, &picture));
        run.note_commit(declaration::Master::Cpu as u8, from);
        run.check_frontier(target);
    }
}

/// Counts the batches that reach the executor.
struct Counted<W> {
    inner: W,
    batches: core::sync::atomic::AtomicUsize,
}

impl<W: Workers> Counted<W> {
    fn new(inner: W) -> Self {
        Self {
            inner,
            batches: core::sync::atomic::AtomicUsize::new(0),
        }
    }

    fn batches(&self) -> usize {
        self.batches.load(core::sync::atomic::Ordering::Relaxed)
    }
}

impl<W: Workers> Workers for Counted<W> {
    fn width(&self) -> usize {
        self.inner.width()
    }

    fn run(&self, jobs: &mut [&mut Job<'_>]) {
        self.batches
            .fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        self.inner.run(jobs);
    }
}

fn banded_picture<X: Exec<Obs = Silent>>(exec: &mut X) -> Vec<u8> {
    let machine = Machine {
        scalars: Scalars {
            value: 0,
            events: 0,
        },
        bytes: MemBlock::new(BLOCK, MemClass::Volatile, 64),
        auxiliary: false,
        state_blocked: false,
    };
    let identity = MachineIdentity {
        fingerprint: FINGERPRINT,
        behaviour_epoch: 7,
        tables: Banded::table(TableKind::Exact).fingerprint(),
        continuations: &[],
        host_event_capacity: 1,
    };
    let synced = Synced::new(machine, NonZeroU64::new(1).unwrap(), &identity).unwrap();
    let mut system = System::<Banded>::from_synced(synced);
    assert_eq!(
        system.run_until(exec, time(9), &mut system.slot()),
        RunOutcome::Reached(time(9))
    );
    system.machine().bytes.bytes().to_vec()
}

#[test]
fn the_caller_of_a_run_chooses_who_draws_and_no_byte_follows_it() {
    let expected = banded_picture(&mut Play);
    assert!(expected.iter().any(|&pixel| pixel != 0));
    for width in [1, 2, 16] {
        let workers = Counted::new(Shuffled { seed: 5, width });
        let mut exec = WithWorkers {
            exec: Play,
            workers: &workers,
        };
        assert_eq!(banded_picture(&mut exec), expected, "width {width}");
        assert!(workers.batches() > 0, "the machine must use the executor");
    }
}

#[test]
fn an_exact_run_draws_in_place() {
    let expected = banded_picture(&mut Play);
    let workers = Counted::new(Serial);
    let mut exec = WithWorkers {
        exec: Inspect::trace(Silent, TableKind::Exact),
        workers: &workers,
    };
    assert_eq!(banded_picture(&mut exec), expected);
    assert_eq!(workers.batches(), 0);
}
