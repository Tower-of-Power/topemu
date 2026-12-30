// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::{CycleScript, InputChange, RESET_LINE, Z80Registers};
use top_bus::{Bus, CycleKind, InputKind, RecordPhase};
use top_m68000::M68000;
use top_z80::{Z80, Z80Config};

/// Two independent masters on `TestBus`. Both publish and receive receipts
/// through the Bus interface. The arbitrator runs after both masters have
/// had the chance to abandon, so visiting a master first cannot award it a
/// bus that is still held by a transaction due to be revoked on this edge.
struct Pair<A, B> {
    left: A,
    right: B,
    bus: TestBus,
    cut: u64,
    stop: [Stop; 2],
    settled: [u64; 2],
}

impl<A, B> Pair<A, B>
where
    A: VectorMaster,
    B: VectorMaster,
    A::Config: Clone,
    B::Config: Clone,
{
    fn new(left: A, right: B, mut bus: TestBus, staged: bool) -> Self {
        bus.stop_at_end = false;
        bus.stage_requests = staged;
        Self {
            left,
            right,
            bus,
            cut: 0,
            stop: [Stop::Bound; 2],
            settled: [0; 2],
        }
    }

    fn to(&mut self, cut: u64, steps: u32, order: [u8; 2]) {
        assert!(self.cut <= cut);
        while self.cut < cut {
            let edge = self.cut;
            let bound = edge + 1;
            let pin_change = self.bus.next_input() == Some(edge);
            self.bus.advance_inputs(edge);
            for master in [0, 1] {
                self.bus.ready_through(master, edge);
            }
            self.bus.apply_before(edge);
            for master in order {
                match master {
                    0 => Self::visit(
                        &mut self.left,
                        &mut self.bus,
                        master,
                        &mut self.stop[0],
                        &mut self.settled[0],
                        bound,
                        steps,
                        pin_change,
                    ),
                    1 => Self::visit(
                        &mut self.right,
                        &mut self.bus,
                        master,
                        &mut self.stop[1],
                        &mut self.settled[1],
                        bound,
                        steps,
                        pin_change,
                    ),
                    _ => unreachable!(),
                }
            }
            // Tie policy of this fixture: master 0 before master 1.
            for master in [0, 1] {
                self.bus.arbitrate(master, edge);
            }
            self.bus.apply_before(bound);
            assert!(self.bus.log.fault.is_none(), "{:?}", self.bus.log.fault);
            self.cut = bound;
        }
    }

    #[allow(clippy::too_many_arguments)] // Core, composition and transient scheduler state.
    fn visit<M: VectorMaster>(
        core: &mut M,
        bus: &mut TestBus,
        master: u8,
        stop: &mut Stop,
        settled: &mut u64,
        bound: u64,
        steps: u32,
        pin_change: bool,
    ) where
        M::Config: Clone,
    {
        let edge = bound - 1;
        let now = core.now();
        let offered = reset_offer(bus, master, now, *settled) == Some(edge)
            && (*stop != Stop::Bound || bus.record_phase(master) != RecordPhase::Idle);
        let revocable_pin = bus.revocable_pin(master, edge);
        let exit = reset_exit(bus, master, now, *settled, *stop) == Some(edge);
        let ready = match *stop {
            Stop::Bound => now <= edge && bus.align(master, edge) == edge,
            Stop::Blocked => bus.receipt_due(master, edge),
            Stop::Dormant => exit || (pin_change && now <= edge),
        };
        if !offered && !ready && !revocable_pin {
            return;
        }
        if offered {
            bus.log.offers.push((master, edge));
        }
        if *stop == Stop::Dormant {
            core.skip_to(edge);
        }
        bus.schedule(master, edge, bound);
        let inputs = core.vector_inputs(&bus.inputs(edge));
        let decided = bus.reset_decided(master);
        let held = bus.inputs(edge).reset.level != 0;
        for _ in 0..128 {
            *stop = core.run(
                bus,
                &inputs,
                Limit {
                    until: bound,
                    steps,
                },
            );
            if settles(*stop, core.now(), bound) {
                *settled = bound;
                if held && bus.reset_decided(master) != decided {
                    *stop = Stop::Dormant;
                }
                return;
            }
        }
        panic!("master {master} did not settle edge {edge}");
    }

    /// Round-trip both chips and the composition's serialized scalars and
    /// RAM, keeping the observation stream and resetting offer bookkeeping
    /// to the cut. The same scalar codec backs the production Rig snapshot.
    fn restore(&mut self, mut fresh: Self, left: A::Scalars, right: B::Scalars) {
        fn restore_chip<S: Stateful<Scalars: top_state::Pod>>(
            source: &S,
            target: &mut S,
            mut seed: S::Scalars,
        ) {
            struct Bytes(Vec<u8>);
            impl Put for Bytes {
                fn put(&mut self, bytes: &[u8]) {
                    self.0.extend_from_slice(bytes);
                }
            }
            source.save_scalars(&mut seed);
            let mut bytes = Bytes(Vec::new());
            seed.put(&mut bytes);
            let mut read = bytes.0.as_slice();
            seed.get(&mut read).unwrap();
            S::validate(&seed, target.config()).unwrap();
            target.load_scalars(&seed);
            let mut blocks = Vec::new();
            source.blocks(|block| {
                blocks.push(
                    (0..block.len())
                        .map(|index| block.get(index).unwrap())
                        .collect::<Vec<_>>(),
                );
            });
            let mut blocks = blocks.into_iter();
            target.blocks_mut(|block| {
                for (index, value) in blocks.next().unwrap().into_iter().enumerate() {
                    assert!(block.set(index, value));
                }
            });
        }

        restore_chip(&self.left, &mut fresh.left, left);
        restore_chip(&self.right, &mut fresh.right, right);
        restore_chip(&self.bus, &mut fresh.bus, self.bus.state);
        fresh.bus.log = std::mem::take(&mut self.bus.log);
        fresh.cut = self.cut;
        // Keep the fixture's ordinary scheduler status. The cut alone
        // initializes settlement and the serialized bus supplies capture history.
        fresh.stop = self.stop;
        fresh.settled = [self.cut; 2];
        *self = fresh;
    }
}

fn z80(master: u8, pc: u16, now: u64) -> Z80 {
    z80_clocked(master, pc, now, std::num::NonZeroU32::MIN)
}

fn z80_clocked(master: u8, pc: u16, now: u64, period: std::num::NonZeroU32) -> Z80 {
    Z80::new(
        Z80Config {
            master,
            domain: top_time::DomainId::Md,
            period,
            silicon: top_z80::Silicon::Nmos,
            private_ram_halt: false,
        },
        top_z80::Registers {
            pc,
            a: 0x42,
            bc: 0x2000,
            i: 0x5a,
            r: 0x83,
            iff1: true,
            iff2: true,
            im: 2,
            ..top_z80::Registers::power_on()
        },
        now,
    )
}

fn m68k(master: u8, opcode: u16, now: u64) -> M68000 {
    use top_m68000::{Config, Registers};
    use top_time::{ClockDef, DomainId};

    M68000::from_registers(
        Config {
            master,
            clock: ClockDef {
                domain: DomainId::Md,
                period: core::num::NonZeroU64::MIN,
                phase: 0,
                cost: Ratio::IDENTITY,
            },
        },
        Registers {
            au: 0x1004,
            ird: opcode,
            irc: 0x4e71,
            sr: 0x2700,
            ssp: 0x8000,
            a: [0x3000, 0, 0, 0, 0, 0, 0],
            d: [0; 8],
            usp: 0,
        },
        now,
    )
}

fn vector(corpus: Corpus, inputs: Vec<InputChange>, cycles: Vec<CycleScript>) -> Vector {
    let regs = Registers::Z80(Z80Registers::default());
    let mut ram = (0..16)
        .map(|addr| (addr, 0))
        .collect::<std::collections::BTreeMap<_, _>>();
    ram.extend((0x102..0x130).map(|addr| (addr, 0)));
    ram.extend([(0x100, 2), (0x101, 0x76), (0x2000, 0), (0x3000, 1)]);
    for addr in (0x1004..0x1050).step_by(2) {
        ram.extend([(addr, 0x4e), (addr + 1, 0x71)]);
    }
    Vector {
        name: "two-master reset".into(),
        file: "synthetic".into(),
        corpus,
        initial: regs.clone(),
        expected: regs,
        ram,
        final_ram: std::collections::BTreeMap::new(),
        clocks: 240,
        trace: Trace::Z80 {
            rows: Vec::new(),
            ports: Vec::new(),
        },
        inputs,
        cycles,
    }
}

fn reset(master: u8, capture: u64, level: u8) -> InputChange {
    InputChange {
        at: capture - 1,
        line: RESET_LINE + if master == 0 { 0 } else { 8 },
        level,
    }
}

fn make_z80_pair(case: &Vector, plan: SplitPlan, staged: bool) -> Pair<Z80, M68000> {
    let mut bus = TestBus::new(case, plan);
    bus.second_master(Corpus::M68000);
    bus.script_second_master(Vec::new());
    Pair::new(
        z80(0, 0x100, if staged { 97 } else { 100 }),
        m68k(1, 0x4e71, if staged { 96 } else { 220 }),
        bus,
        staged,
    )
}

#[test]
fn reset_at_t2_of_an_open_or_closed_m1_uses_the_arbiters_grant() {
    use top_state::Stateful;

    for (plan, steps) in super::tests::PLANS.into_iter().zip([u32::MAX, 1, 2]) {
        for open in [false, true] {
            for held in [false, true] {
                let inputs = if held {
                    vec![reset(0, 101, 1)]
                } else {
                    vec![reset(0, 101, 1), reset(0, 102, 0)]
                };
                let mut case = vector(
                    Corpus::Z80,
                    inputs,
                    vec![
                        CycleScript {
                            open,
                            wait: 4,
                            ..CycleScript::default()
                        },
                        CycleScript {
                            seq: 1,
                            ..CycleScript::default()
                        },
                        CycleScript {
                            seq: 2,
                            ..CycleScript::default()
                        },
                    ],
                );
                // Only the first 68000 transfer contends with the Z80.
                case.ram.insert(0x101, 0x76);
                for staged in [false, true] {
                    let make = || {
                        let mut pair = make_z80_pair(&case, plan, staged);
                        for addr in (0x1006..0x1050).step_by(2) {
                            pair.bus.route_address(addr, 2);
                        }
                        pair
                    };
                    let mut pair = make();
                    pair.to(102, steps, [1, 0]);
                    let left = *pair.left.state();
                    let mut right = M68000::scalar_seed(pair.right.registers(), pair.right.now());
                    pair.right.save_scalars(&mut right);
                    pair.restore(make(), left, right);
                    pair.to(if held { 112 } else { 116 }, steps, [0, 1]);
                    assert_eq!(pair.bus.reset_decided(0), 1);
                    let decisions: Vec<_> = pair
                        .bus
                        .log
                        .decisions
                        .iter()
                        .copied()
                        .filter(|&(master, _, _)| master == 0)
                        .collect();
                    let d = if open { 102 } else { 106 };
                    assert_eq!(
                        decisions,
                        vec![(0, d, held)],
                        "open={open}, staged={staged}, held={held}, effects={:?}, offers={:?}",
                        pair.bus.log.effects,
                        pair.bus.log.offers
                    );
                    assert_eq!(pair.bus.peek(0x2000), Some(if held { 0 } else { 0x42 }));
                    if !held {
                        let regs = pair.left.state().regs;
                        assert_eq!(
                            (regs.pc, regs.i, regs.iff1, regs.iff2, regs.im),
                            (0, 0x5a, true, true, 2)
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn another_master_is_granted_with_a_pin_record_in_flight() {
    let case = vector(Corpus::M68000, Vec::new(), vec![CycleScript::default()]);
    let mut bus = TestBus::new(&case, SplitPlan::Straight);
    bus.second_master(Corpus::Z80);
    let mut pair = Pair::new(m68k(0, 0x4e70, 0), z80(1, 0x100, 127), bus, true);
    pair.to(127, 1, [0, 1]);
    assert!(pair.bus.reset_pin());
    assert!(pair.bus.granted(0, 1));
    pair.to(133, 1, [1, 0]);
    assert_eq!(
        pair.bus
            .log
            .pins
            .iter()
            .map(|p| p.effect)
            .collect::<Vec<_>>(),
        [4, 128]
    );
    assert!(
        pair.bus
            .log
            .effects
            .iter()
            .any(|entry| entry.req.master == 1 && entry.grant == 127)
    );
}

fn decisions(bus: &TestBus, master: u8) -> Vec<(u64, bool)> {
    bus.log
        .decisions
        .iter()
        .filter_map(|&(who, at, accept)| (who == master).then_some((at, accept)))
        .collect()
}

fn offers(bus: &TestBus, master: u8) -> Vec<u64> {
    bus.log
        .offers
        .iter()
        .filter_map(|&(who, at)| (who == master).then_some(at))
        .collect()
}

fn seed_68k(core: &M68000) -> top_m68000::Scalars {
    let mut seed = M68000::scalar_seed(core.registers(), core.now());
    core.save_scalars(&mut seed);
    seed
}

fn pair_hash<A, B>(pair: &Pair<A, B>, mut left: A::Scalars, mut right: B::Scalars) -> [u64; 4]
where
    A: VectorMaster,
    B: VectorMaster,
    A::Config: Clone,
    B::Config: Clone,
{
    pair.left.save_scalars(&mut left);
    pair.right.save_scalars(&mut right);
    let mut ram = Vec::new();
    pair.bus
        .blocks(|block| ram.extend((0..block.len()).map(|i| block.get(i).unwrap())));
    [
        scalar_hash([0; 4], A::CHUNK, &left),
        scalar_hash([1; 4], B::CHUNK, &right),
        scalar_hash([2; 4], TestBus::CHUNK, &pair.bus.state),
        top_state::xxh64(0, &ram),
    ]
}

#[test]
#[allow(clippy::too_many_lines)] // Compare the same three complete reassertion schedules.
fn reset_release_waits_for_bridged_occupancy_and_reassertion_wins() {
    for extra in [
        vec![],
        vec![reset(0, 39, 1), reset(0, 44, 0)],
        vec![reset(0, 38, 1), reset(0, 39, 0)],
    ] {
        let mut inputs = vec![reset(0, 35, 1), reset(0, 37, 0)];
        inputs.extend(extra.iter().copied());
        let case = vector(
            Corpus::M68000,
            inputs,
            vec![
                CycleScript {
                    wait: 6,
                    effect_after: Some(8),
                    sample_from_grant: Some(5),
                    pending: 1,
                    ..CycleScript::default()
                },
                CycleScript {
                    seq: 1,
                    ..CycleScript::default()
                },
            ],
        );
        let make = || {
            let mut bus = TestBus::new(&case, SplitPlan::Straight);
            bus.second_master(Corpus::Z80);
            bus.route_address(0x1004, 3);
            bus.route_address(0x100, 2);
            Pair::new(m68k(0, 0x4e71, 30), z80(1, 0x100, 34), bus, true)
        };
        let (mut uninterrupted, mut restored) = (make(), make());
        uninterrupted.to(38, u32::MAX, [0, 1]);
        restored.to(38, 1, [1, 0]);
        assert_eq!(restored.left.now(), 40);
        assert_eq!(decisions(&restored.bus, 0), [(35, true)]);
        assert_eq!(restored.bus.record_phase(1), RecordPhase::Posted);
        let (left, right) = (seed_68k(&restored.left), *restored.right.state());
        restored.restore(make(), left, right);

        for cut in 39..=68 {
            uninterrupted.to(cut, u32::MAX, [0, 1]);
            restored.to(cut, 1, [1, 0]);
            assert!(restored.left.now() >= 40);
            assert_eq!(
                pair_hash(&uninterrupted, left, right),
                pair_hash(&restored, left, right),
                "diverged at cut {cut}"
            );
        }
        let bus = &restored.bus;
        assert_eq!(bus.log.effects, uninterrupted.bus.log.effects);
        let abandoned: Vec<_> = bus
            .log
            .effects
            .iter()
            .filter(|row| row.req.master == 0 && row.req.seq == 0)
            .collect();
        assert_eq!(abandoned.len(), 1);
        assert_eq!(
            (abandoned[0].grant, abandoned[0].effect, abandoned[0].end),
            (30, 38, 40)
        );
        assert!(!bus.granted(0, 0));
        assert_eq!(
            bus.log
                .effects
                .iter()
                .find(|row| row.req.master == 1)
                .unwrap()
                .grant,
            40
        );
        let exit = if extra.first().is_some_and(|change| change.at == 38) {
            44
        } else {
            40
        };
        assert!(bus.log.probes.iter().any(|probe| matches!(probe,
            ProbeEvent::Accept { master: 0, kind: InputKind::Wake, at } if *at == exit)));
        assert!(
            bus.log
                .effects
                .iter()
                .find(|row| row.req.master == 0 && row.req.seq != 0)
                .unwrap()
                .grant
                >= exit
        );
        if extra.is_empty() {
            assert_eq!(decisions(bus, 0), [(35, true)]);
        } else {
            assert_eq!(decisions(bus, 0), [(35, true), (40, true)]);
            assert_eq!(
                offers(bus, 0)
                    .iter()
                    .filter(|&&edge| edge >= 37)
                    .copied()
                    .collect::<Vec<_>>(),
                [40]
            );
        }
    }
}

#[test]
fn reset_before_m1_grant_never_retries_the_posted_request() {
    let inputs = vec![reset(0, 101, 1), reset(0, 102, 0)];
    let case = vector(Corpus::Z80, inputs, vec![CycleScript::default()]);
    let mut pair = make_z80_pair(&case, SplitPlan::Straight, true);
    pair.bus.script_second_master(vec![CycleScript {
        wait: 7,
        ..CycleScript::default()
    }]);
    pair.to(101, 1, [0, 1]);
    assert_eq!(pair.bus.record_phase(0), RecordPhase::Posted);
    pair.bus.clear_call_log();
    pair.to(102, 1, [0, 1]);
    assert_eq!(pair.bus.query_count(0), 1);
    assert_eq!(pair.bus.cycle_count(0), 0);
    assert_eq!(pair.bus.record_phase(0), RecordPhase::Idle);
    assert_eq!(decisions(&pair.bus, 0), [(101, true)]);
    assert!(
        pair.bus
            .log
            .effects
            .iter()
            .all(|effect| effect.req.master == 1)
    );
}

#[test]
fn an_unheard_grant_and_a_readied_open_wait_set_the_68000_decision_edge() {
    for open in [false, true] {
        let case = vector(
            Corpus::M68000,
            vec![reset(0, if open { 37 } else { 35 }, 1)],
            vec![CycleScript {
                wait: 6,
                effect_after: Some(8),
                open,
                ready_after: open.then_some(6),
                ..CycleScript::default()
            }],
        );
        let make = || {
            let mut bus = TestBus::new(&case, SplitPlan::Straight);
            bus.second_master(Corpus::Z80);
            bus.route_address(0x100, 2);
            Pair::new(m68k(0, 0x4e71, 30), z80(1, 0x100, 32), bus, true)
        };
        let (mut hidden, mut heard, mut waiting) = (make(), make(), make());
        for pair in [&mut hidden, &mut heard] {
            pair.to(if open { 37 } else { 31 }, 1, [1, 0]);
            assert!(pair.bus.granted(0, 0));
        }
        if open {
            waiting.to(31, 1, [0, 1]);
            waiting.bus.schedule(0, 30, 31);
            assert_eq!(
                waiting.left.run(
                    &mut waiting.bus,
                    &top_m68000::Inputs::default(),
                    Limit {
                        until: 31,
                        steps: 1
                    }
                ),
                Stop::Bound
            );
            assert_eq!(waiting.left.now(), 30);
            waiting.to(39, 1, [0, 1]);
            assert_eq!(decisions(&waiting.bus, 0), [(38, true)]);
        }
        heard.bus.schedule(0, heard.cut - 1, heard.cut);
        assert_eq!(
            heard.left.run(
                &mut heard.bus,
                &top_m68000::Inputs::default(),
                Limit {
                    until: heard.cut,
                    steps: 1,
                }
            ),
            Stop::Bound
        );
        assert_eq!(heard.left.now(), 38);
        hidden.to(39, 1, [0, 1]);
        heard.to(39, u32::MAX, [1, 0]);
        let seeds = (seed_68k(&heard.left), *heard.right.state());
        assert_eq!(decisions(&hidden.bus, 0), [(38, true)]);
        assert_eq!(decisions(&heard.bus, 0), [(38, true)]);
        assert_eq!(
            pair_hash(&hidden, seeds.0, seeds.1),
            pair_hash(&heard, seeds.0, seeds.1)
        );
        assert!(
            hidden
                .bus
                .log
                .effects
                .iter()
                .any(|effect| effect.req.master == 1 && effect.grant == 32)
        );
    }
}

#[test]
fn a_dormant_master_accepts_reset_and_exits_on_release() {
    let mut case = vector(
        Corpus::Z80,
        vec![
            InputChange {
                at: 1,
                line: crate::z80::BUSREQ_LINE,
                level: 1,
            },
            reset(0, 35, 1),
            InputChange {
                at: 36,
                line: crate::z80::BUSREQ_LINE,
                level: 0,
            },
            reset(0, 37, 0),
        ],
        vec![CycleScript::default()],
    );
    case.ram.insert(0x100, 0);
    let mut pair = make_z80_pair(&case, SplitPlan::Straight, false);
    pair.left = z80(0, 0x100, 0);
    pair.to(35, 1, [0, 1]);
    assert_eq!(pair.stop[0], Stop::Dormant);
    pair.to(36, 1, [0, 1]);
    assert_eq!(decisions(&pair.bus, 0), [(35, true)]);
    assert_eq!(pair.left.now(), 35);
    pair.left.skip_to(34);
    pair.left.skip_to(35);
    assert_eq!(pair.left.now(), 35);
    pair.to(38, 1, [0, 1]);
    assert!(pair.bus.log.probes.iter().any(|event| matches!(
        event,
        ProbeEvent::Accept {
            master: 0,
            kind: InputKind::Wake,
            at: 37
        }
    )));
}

#[test]
fn both_masters_abandon_before_same_edge_arbitration_in_either_visit_order() {
    let case = vector(
        Corpus::Z80,
        vec![
            reset(0, 4, 1),
            reset(1, 4, 1),
            reset(0, 6, 0),
            reset(1, 6, 0),
        ],
        vec![
            CycleScript {
                wait: 8,
                open: true,
                ..CycleScript::default()
            },
            CycleScript {
                seq: 1,
                ..CycleScript::default()
            },
        ],
    );
    let make = || {
        let mut bus = TestBus::new(&case, SplitPlan::Straight);
        bus.second_master(Corpus::Z80);
        Pair::new(z80(0, 0x100, 0), z80(1, 0x100, 1), bus, true)
    };
    let (mut left_first, mut right_first) = (make(), make());
    for (pair, order) in [(&mut left_first, [0, 1]), (&mut right_first, [1, 0])] {
        pair.to(5, 1, order);
        assert_eq!(decisions(&pair.bus, 0), [(4, true)]);
        assert_eq!(decisions(&pair.bus, 1), [(4, true)]);
        assert_eq!(pair.bus.record_phase(0), RecordPhase::Idle);
        assert_eq!(pair.bus.record_phase(1), RecordPhase::Idle);
        pair.to(12, 1, order);
        assert_eq!(pair.bus.log.effects[0].req.master, 0);
        assert_eq!(pair.bus.log.effects[0].grant, 6);
    }
    assert_eq!(left_first.bus.log.effects, right_first.bus.log.effects);
    let left = *left_first.left.state();
    let right = *left_first.right.state();
    assert_eq!(
        pair_hash(&left_first, left, right),
        pair_hash(&right_first, left, right)
    );
}

#[test]
fn a_posted_contender_gets_the_tas_bus_at_abandon_also_after_restore() {
    let case = vector(
        Corpus::M68000,
        vec![reset(0, 6, 1)],
        vec![
            CycleScript::default(),
            CycleScript {
                seq: 1,
                ..CycleScript::default()
            },
            CycleScript {
                seq: 2,
                ..CycleScript::default()
            },
        ],
    );
    let make = || {
        let mut bus = TestBus::new(&case, SplitPlan::Straight);
        bus.second_master(Corpus::Z80);
        Pair::new(m68k(0, 0x4ad0, 0), z80(1, 0x100, 5), bus, true)
    };
    let mut pair = make();
    pair.to(6, 1, [0, 1]);
    assert_eq!(pair.bus.record_phase(1), RecordPhase::Posted);
    assert!(
        pair.bus
            .log
            .effects
            .iter()
            .any(|effect| effect.req.kind == CycleKind::RmwRead)
    );
    assert_eq!(pair.bus.peek(0x3000), Some(1));
    let (left, right) = (seed_68k(&pair.left), *pair.right.state());
    pair.restore(make(), left, right);
    pair.to(14, 1, [1, 0]);
    assert_eq!(decisions(&pair.bus, 0), [(6, true)]);
    assert_eq!(
        pair.bus
            .log
            .effects
            .iter()
            .find(|effect| effect.req.master == 1)
            .unwrap()
            .grant,
        6
    );
    assert_eq!(pair.bus.peek(0x3000), Some(1));
    let free = pair.left.now();
    pair.left.skip_to(free.saturating_sub(1));
    pair.left.skip_to(free);
    assert_eq!(pair.left.now(), free);
}

#[test]
fn asynchronous_reset_only_captures_on_its_own_clock_edges() {
    let period = std::num::NonZeroU32::new(4).unwrap();
    for inputs in [
        vec![
            InputChange {
                at: 1,
                line: RESET_LINE,
                level: 1,
            },
            InputChange {
                at: 2,
                line: RESET_LINE,
                level: 0,
            },
        ],
        vec![
            InputChange {
                at: 2,
                line: RESET_LINE,
                level: 1,
            },
            InputChange {
                at: 2,
                line: RESET_LINE,
                level: 0,
            },
        ],
    ] {
        let case = vector(Corpus::Z80, inputs, vec![CycleScript::default()]);
        let mut bus = TestBus::new(&case, SplitPlan::Straight);
        bus.second_master(Corpus::M68000);
        bus.set_period(0, period);
        let mut pair = Pair::new(
            z80_clocked(0, 0x100, 0, period),
            m68k(1, 0x4e71, 220),
            bus,
            false,
        );
        pair.to(16, 1, [0, 1]);
        assert_eq!(pair.bus.inputs(16).reset, top_bus::AsyncIn::default());
        assert!(offers(&pair.bus, 0).is_empty());
        assert!(decisions(&pair.bus, 0).is_empty());
    }
}

#[test]
fn the_pin_mask_defers_acceptance_or_dismissal_until_the_release_commit() {
    for (capture, release) in [
        (3, None),
        (4, Some(90)),
        (64, Some(90)),
        (64, None),
        (127, None),
    ] {
        let mut inputs = vec![reset(0, capture, 1)];
        if let Some(release) = release {
            inputs.push(reset(0, release, 0));
        }
        let case = vector(
            Corpus::M68000,
            inputs,
            vec![
                CycleScript::default(),
                CycleScript {
                    seq: 2,
                    ..CycleScript::default()
                },
            ],
        );
        let make = || {
            let mut bus = TestBus::new(&case, SplitPlan::Straight);
            bus.second_master(Corpus::Z80);
            bus.route_address(0x100, 2);
            bus.script_second_master(vec![CycleScript {
                wait: 4,
                ..CycleScript::default()
            }]);
            Pair::new(m68k(0, 0x4e70, 0), z80(1, 0x100, 127), bus, true)
        };
        let mut pair = make();
        pair.to(128, 1, [1, 0]);
        if capture == 3 {
            assert_eq!(decisions(&pair.bus, 0), [(3, true)]);
            assert!(pair.bus.log.pins.is_empty());
            continue;
        }
        assert!(pair.bus.reset_pin());
        assert!(decisions(&pair.bus, 0).is_empty());
        let (left, right) = (seed_68k(&pair.left), *pair.right.state());
        pair.restore(make(), left, right);
        pair.to(134, 1, [0, 1]);
        assert_eq!(decisions(&pair.bus, 0), [(128, release.is_none())]);
        assert_eq!(pair.bus.reset_decided(0), 1);
        // §13 test 5 (r5.2): nothing is offered after the decision.
        assert!(offers(&pair.bus, 0).iter().all(|&edge| edge <= 128));
        assert_eq!(
            pair.bus
                .log
                .pins
                .iter()
                .map(|row| row.effect)
                .collect::<Vec<_>>(),
            [4, 128]
        );
        assert!(!pair.bus.reset_pin());
        let other = pair
            .bus
            .log
            .effects
            .iter()
            .find(|row| row.req.master == 1)
            .unwrap();
        assert_eq!((other.grant, other.end), (127, 135));
        if release.is_some() {
            assert!(
                pair.bus
                    .log
                    .effects
                    .iter()
                    .any(|row| row.req.master == 0 && row.grant == 128)
            );
        }
    }
}

#[test]
fn held_t2_resets_inside_a_wide_offer_or_at_the_next_offer() {
    let case = vector(
        Corpus::Z80,
        vec![reset(0, 101, 1)],
        vec![CycleScript {
            wait: 4,
            open: true,
            ..CycleScript::default()
        }],
    );
    let make = || make_z80_pair(&case, SplitPlan::Straight, false);
    let mut narrow = make();
    narrow.to(103, 1, [0, 1]);
    assert_eq!(offers(&narrow.bus, 0), [101, 102]);
    assert_eq!(decisions(&narrow.bus, 0), [(102, true)]);

    let mut wide = make();
    wide.to(101, u32::MAX, [0, 1]);
    wide.bus.advance_inputs(101);
    assert_eq!(reset_offer(&wide.bus, 0, wide.left.now(), 101), Some(101));
    wide.bus.schedule(0, 101, 104);
    let inputs = wide.left.vector_inputs(&wide.bus.inputs(101));
    let stop = wide.left.run(
        &mut wide.bus,
        &inputs,
        Limit {
            until: 104,
            steps: u32::MAX,
        },
    );
    assert_eq!(stop, Stop::Dormant);
    assert_eq!(decisions(&wide.bus, 0), [(102, true)]);
    assert_eq!(wide.left.state().regs, narrow.left.state().regs);
}

#[test]
fn offers_and_decision_restore_on_and_between_z80_clock_edges() {
    let period = std::num::NonZeroU32::new(2).unwrap();
    for held in [false, true] {
        let mut inputs = vec![reset(0, 202, 1)];
        if !held {
            inputs.push(reset(0, 204, 0));
        }
        let case = vector(
            Corpus::Z80,
            inputs,
            vec![CycleScript {
                wait: 4,
                open: true,
                ..CycleScript::default()
            }],
        );
        for (plan, steps) in super::tests::PLANS.into_iter().zip([u32::MAX, 1, 2]) {
            let make = || {
                let mut bus = TestBus::new(&case, plan);
                bus.second_master(Corpus::M68000);
                bus.set_period(0, period);
                Pair::new(
                    z80_clocked(0, 0x100, 200, period),
                    m68k(1, 0x4e71, 220),
                    bus,
                    false,
                )
            };
            let mut exact = make();
            exact.to(205, steps, [0, 1]);
            assert_eq!(offers(&exact.bus, 0), [202, 204]);
            assert_eq!(decisions(&exact.bus, 0), [(204, held)]);
            for cut in [201, 203, 204] {
                let mut restored = make();
                restored.to(cut, steps, [1, 0]);
                let (left, right) = (*restored.left.state(), seed_68k(&restored.right));
                restored.restore(make(), left, right);
                restored.to(205, steps, [1, 0]);
                assert_eq!(offers(&restored.bus, 0), offers(&exact.bus, 0));
                assert_eq!(decisions(&restored.bus, 0), decisions(&exact.bus, 0));
                assert_eq!(
                    pair_hash(&restored, left, right),
                    pair_hash(&exact, left, right)
                );
            }
        }
    }
}

#[test]
fn a_dismissal_prevents_a_later_open_wait_offering_the_same_capture() {
    for (plan, steps) in super::tests::PLANS.into_iter().zip([u32::MAX, 1, 2]) {
        let case = vector(
            Corpus::Z80,
            vec![reset(0, 101, 1), reset(0, 102, 0)],
            vec![
                CycleScript {
                    open: true,
                    wait: 4,
                    ..CycleScript::default()
                },
                CycleScript {
                    seq: 1,
                    ..CycleScript::default()
                },
                CycleScript {
                    seq: 2,
                    ..CycleScript::default()
                },
                CycleScript {
                    seq: 3,
                    open: true,
                    wait: 6,
                    ..CycleScript::default()
                },
            ],
        );
        let make = || {
            let mut bus = TestBus::new(&case, plan);
            bus.second_master(Corpus::M68000);
            bus.script_second_master(vec![CycleScript {
                wait: 82,
                ..CycleScript::default()
            }]);
            bus.route_address(0x101, 2);
            for addr in (0x1006..0x1050).step_by(2) {
                bus.route_address(addr, 2);
            }
            Pair::new(z80(0, 0x100, 100), m68k(1, 0x4e71, 114), bus, true)
        };
        for restore in [false, true] {
            let mut pair = make();
            pair.to(200, steps, [0, 1]);
            assert!(pair.bus.arbitrate(0, 200));
            assert_eq!(decisions(&pair.bus, 0), [(102, false)]);
            assert_eq!(pair.bus.reset_decided(0), 1);
            if restore {
                let (left, right) = (*pair.left.state(), seed_68k(&pair.right));
                pair.restore(make(), left, right);
            }
            pair.bus.schedule(0, 200, 201);
            let inputs = pair.left.vector_inputs(&pair.bus.inputs(200));
            assert_eq!(
                pair.left.run(
                    &mut pair.bus,
                    &inputs,
                    Limit {
                        until: 201,
                        steps: 1
                    }
                ),
                Stop::Bound
            );
            assert_eq!(pair.left.now(), 200);
            assert_eq!(reset_offer(&pair.bus, 0, 200, 200), None);
            pair.to(213, steps, [1, 0]);
            assert_eq!(decisions(&pair.bus, 0), [(102, false)]);
            assert!(!offers(&pair.bus, 0).iter().any(|&edge| edge > 102));
        }
    }
}

#[test]
fn hidden_and_already_delivered_m1_receipts_have_the_same_state_after_capture() {
    for open in [false, true] {
        for held in [false, true] {
            let mut inputs = vec![reset(0, 101, 1)];
            if !held {
                inputs.push(reset(0, 102, 0));
            }
            let case = vector(
                Corpus::Z80,
                inputs,
                vec![
                    CycleScript {
                        open,
                        wait: 4,
                        ..CycleScript::default()
                    },
                    CycleScript {
                        seq: 1,
                        ..CycleScript::default()
                    },
                    CycleScript {
                        seq: 2,
                        ..CycleScript::default()
                    },
                ],
            );
            let make = || {
                let mut pair = make_z80_pair(&case, SplitPlan::Straight, true);
                for addr in (0x1006..0x1050).step_by(2) {
                    pair.bus.route_address(addr, 2);
                }
                pair
            };
            let (mut hidden, mut delivered) = (make(), make());
            hidden.to(101, 1, [0, 1]);
            delivered.to(101, u32::MAX, [1, 0]);
            assert!(delivered.bus.granted(0, 0));
            delivered.bus.schedule(0, 100, 101);
            assert_eq!(
                delivered.left.run(
                    &mut delivered.bus,
                    &top_z80::Z80Inputs::default(),
                    Limit {
                        until: 101,
                        steps: 1
                    }
                ),
                Stop::Bound
            );
            let left = *delivered.left.state();
            let right = seed_68k(&delivered.right);
            for cut in 102..=116 {
                hidden.to(cut, 1, [0, 1]);
                delivered.to(cut, u32::MAX, [1, 0]);
                assert_eq!(
                    pair_hash(&hidden, left, right),
                    pair_hash(&delivered, left, right),
                    "cut={cut}, open={open}, held={held}"
                );
                if cut == 102 {
                    hidden.restore(make(), left, right);
                    delivered.restore(make(), left, right);
                }
            }
            assert_eq!(hidden.bus.log.effects, delivered.bus.log.effects);
            assert_eq!(decisions(&hidden.bus, 0), decisions(&delivered.bus, 0));
        }
    }
}

#[test]
fn one_step_budget_separates_the_grant_receipt_decision_and_open_refusal() {
    let case = vector(
        Corpus::Z80,
        vec![reset(0, 101, 1), reset(0, 102, 0)],
        vec![CycleScript {
            wait: 4,
            open: true,
            ..CycleScript::default()
        }],
    );
    let mut pair = make_z80_pair(&case, SplitPlan::Straight, true);
    pair.to(101, 1, [0, 1]);
    assert!(pair.bus.granted(0, 0));
    assert_eq!(pair.left.now(), 97);
    let mut run = |at, steps| {
        pair.bus.advance_inputs(at);
        pair.bus.schedule(0, at, at + 1);
        let inputs = pair.left.vector_inputs(&pair.bus.inputs(at));
        let stop = pair.left.run(
            &mut pair.bus,
            &inputs,
            Limit {
                until: at + 1,
                steps,
            },
        );
        (stop, pair.left.now(), decisions(&pair.bus, 0))
    };
    assert_eq!(run(101, 1), (Stop::Bound, 100, vec![]));
    assert_eq!(run(101, 1), (Stop::Blocked, 100, vec![]));
    assert_eq!(run(102, 1), (Stop::Bound, 100, vec![(102, false)]));
    assert_eq!(run(102, 1), (Stop::Blocked, 100, vec![(102, false)]));
}

#[test]
fn a_second_t2_pulse_also_discards_the_following_fetch() {
    let mut case = vector(
        Corpus::Z80,
        vec![
            reset(0, 1, 1),
            reset(0, 2, 0),
            reset(0, 5, 1),
            reset(0, 6, 0),
        ],
        vec![
            CycleScript::default(),
            CycleScript {
                seq: 1,
                ..CycleScript::default()
            },
            CycleScript {
                seq: 2,
                ..CycleScript::default()
            },
        ],
    );
    case.ram.extend([(0x100, 0), (0x101, 0x76), (0, 0x76)]);
    let mut pair = make_z80_pair(&case, SplitPlan::Straight, false);
    pair.left = z80(0, 0x100, 0);
    pair.to(12, 1, [0, 1]);
    assert_eq!(decisions(&pair.bus, 0), [(2, false), (6, false)]);
    assert_eq!(
        pair.bus
            .log
            .effects
            .iter()
            .map(|row| row.req.addr)
            .collect::<Vec<_>>(),
        [0x100, 0x101, 0]
    );
    let regs = pair.left.state().regs;
    assert_eq!((regs.pc, regs.i, regs.r, regs.im), (0, 0x5a, 0x84, 2));
    assert!(!pair.left.halted());
}

#[test]
fn a_canceled_wait_cannot_ready_the_next_retry_token() {
    let case = vector(
        Corpus::Z80,
        vec![reset(0, 103, 1), reset(0, 104, 0)],
        vec![
            CycleScript {
                open: true,
                wait: 8,
                ..CycleScript::default()
            },
            CycleScript {
                seq: 1,
                open: true,
                wait: 12,
                ..CycleScript::default()
            },
        ],
    );
    let mut pair = make_z80_pair(&case, SplitPlan::Straight, false);
    pair.to(110, 1, [0, 1]);
    assert_eq!(decisions(&pair.bus, 0), [(103, true)]);
    assert!(!pair.bus.granted(0, 0));
    assert!(pair.bus.granted(0, 1));
    assert_eq!(pair.bus.ready_edge(0), Some(117));
    assert!(pair.bus.log.effects.is_empty());
    pair.to(119, 1, [0, 1]);
    assert_eq!(pair.bus.log.effects.len(), 1);
    assert_eq!(
        (
            pair.bus.log.effects[0].req.seq,
            pair.bus.log.effects[0].effect
        ),
        (1, 118)
    );
}

#[derive(Clone, Copy, Debug)]
enum WaitState {
    Posted,
    Open,
    Pending,
    Effected,
}

fn verify_bounded_pulses<M, F>(corpus: Corpus, build_core: F)
where
    M: VectorMaster,
    M::Config: Clone,
    F: Fn() -> M,
{
    for state in [
        WaitState::Posted,
        WaitState::Open,
        WaitState::Pending,
        WaitState::Effected,
    ] {
        for offset in 1..=8 {
            for width in [1, 2] {
                let capture = 100 + offset;
                let release = capture + width;
                let script = match state {
                    WaitState::Posted => CycleScript {
                        posted: 64,
                        ..CycleScript::default()
                    },
                    WaitState::Open => CycleScript {
                        open: true,
                        wait: 10,
                        ..CycleScript::default()
                    },
                    WaitState::Pending => CycleScript {
                        pending: 40,
                        wait: 4,
                        ..CycleScript::default()
                    },
                    WaitState::Effected => CycleScript {
                        ..CycleScript::default()
                    },
                };
                let case = vector(
                    corpus,
                    vec![reset(0, capture, 1), reset(0, release, 0)],
                    vec![script],
                );
                let mut bus = TestBus::new(&case, SplitPlan::Straight);
                bus.second_master(Corpus::M68000);
                let mut pair = Pair::new(build_core(), m68k(1, 0x4e71, 220), bus, true);
                pair.to(101, 1, [0, 1]);
                match state {
                    WaitState::Posted => assert_eq!(pair.bus.record_phase(0), RecordPhase::Posted),
                    WaitState::Open => assert!(pair.bus.ready_edge(0).is_some()),
                    WaitState::Pending => {
                        assert_eq!(pair.bus.record_phase(0), RecordPhase::Granted);
                    }
                    WaitState::Effected => {
                        // The effect was applied independently while its
                        // result still belongs to the unobserved grant.
                        let earliest_effect = if corpus == Corpus::Z80 { 102 } else { 104 };
                        if capture > earliest_effect {
                            pair.bus.apply_before(earliest_effect + 1);
                            assert_eq!(pair.bus.record_phase(0), RecordPhase::Effected);
                            pair.cut = capture;
                            pair.settled[0] = capture;
                        }
                    }
                }
                pair.to(116, 1, [1, 0]);
                let decisions = decisions(&pair.bus, 0);
                assert_eq!(
                    decisions.len(),
                    1,
                    "{state:?} {corpus:?} cap={capture} width={width}"
                );
                let (decision, accepted) = decisions[0];
                assert!(decision >= capture);
                // ADR-0007 §5 rule 1: no later than the first edge at or after
                // both the release and the core's `now` once it holds its
                // receipt, which is the scheduled effect of a hidden grant.
                let receipt_now = match (state, corpus) {
                    (WaitState::Pending, Corpus::Z80) => 106,
                    (WaitState::Pending, _) => 108,
                    (WaitState::Effected, Corpus::M68000) => 104,
                    _ => 0,
                };
                assert!(
                    decision <= release.max(receipt_now),
                    "{state:?} {corpus:?} cap={capture} width={width} decided at {decision}"
                );
                // crates/top-z80/src/state.rs §1.2: only a granted M1 seeing a one-clock pulse at
                // T2 (101) dismisses; two clocks across T2 and T3 reset.
                let special = corpus == Corpus::Z80
                    && !matches!(state, WaitState::Posted)
                    && capture == 101
                    && width == 1;
                assert_eq!(
                    accepted, !special,
                    "{state:?} {corpus:?} cap={capture} width={width}"
                );
                let log = offers(&pair.bus, 0);
                assert!(log.windows(2).all(|edges| edges[0] < edges[1]));
                assert!(log.iter().all(|&edge| edge <= decision));
                if !accepted {
                    assert_eq!(
                        decision,
                        release.max(
                            100 + if matches!(state, WaitState::Pending) {
                                6
                            } else {
                                2
                            }
                        )
                    );
                    assert_eq!(corpus, Corpus::Z80);
                }
            }
        }
    }
}

#[test]
fn bounded_reset_deferral_across_posted_open_and_closed_records() {
    verify_bounded_pulses(Corpus::Z80, || z80(0, 0x100, 100));
    verify_bounded_pulses(Corpus::M68000, || m68k(0, 0x4e71, 100));
}

#[test]
fn abandonment_drives_asserted_output_to_reset_level_one_clock_after_free() {
    let case = vector(
        Corpus::M68000,
        vec![reset(0, 5, 1)],
        vec![CycleScript::default()],
    );
    let mut bus = TestBus::new(&case, SplitPlan::Straight);
    let pin = CycleReq {
        addr: top_m68000::RESET_PIN,
        kind: CycleKind::Pin,
        data: 1,
        extra_clocks: 2,
        ..CycleReq::default()
    };
    assert!(matches!(bus.cycle(&pin), top_bus::Access::Done(_)));
    bus.advance_inputs(5);
    assert_eq!(bus.abandon(0, 5), 5);
    bus.apply_before(6);
    assert!(bus.reset_pin());
    bus.apply_before(7);
    assert!(!bus.reset_pin());
    assert_eq!(bus.log.pins[1].effect, 6);
    assert_eq!(bus.log.pins[1].data, 0);
}

#[test]
fn a_waiting_68000_accepts_both_pulse_widths_while_stopped_or_halted() {
    for halted in [false, true] {
        for capture in 35..=38 {
            for width in [1, 2] {
                let mut case = vector(
                    Corpus::M68000,
                    vec![reset(0, capture, 1), reset(0, capture + width, 0)],
                    vec![CycleScript::default()],
                );
                // The illegal instruction and its odd supervisor stack
                // cause a double bus fault before the RESET capture.
                let opcode = if halted { 0x4afc } else { 0x4e72 };
                let template = m68k(0, opcode, 0);
                let mut registers = template.registers();
                registers.irc = 0x2700;
                if halted {
                    registers.ssp |= 1;
                }
                // STOP's prefetch has a legal word at AU.
                case.ram.extend([(0x1004, 0x4e), (0x1005, 0x71)]);
                let mut bus = TestBus::new(&case, SplitPlan::Straight);
                bus.second_master(Corpus::Z80);
                let mut pair = Pair::new(
                    M68000::from_registers(*template.config(), registers, 0),
                    z80(1, 0x100, 220),
                    bus,
                    false,
                );
                pair.to(capture, 1, [0, 1]);
                assert_eq!(pair.stop[0], Stop::Dormant, "halted={halted}");
                let event = if halted {
                    InputKind::Halted
                } else {
                    InputKind::Dormant
                };
                assert!(pair.bus.log.probes.iter().any(|probe|
                    matches!(probe, ProbeEvent::Accept { master: 0, kind, .. } if *kind == event)));
                pair.to(capture + width + 1, 1, [1, 0]);
                assert_eq!(decisions(&pair.bus, 0), [(capture, true)]);
                assert!(pair.bus.log.probes.iter().any(|probe| matches!(probe,
                    ProbeEvent::Accept { master: 0, kind: InputKind::Wake, at } if *at == capture + width)));
            }
        }
    }
}

#[test]
fn a_z80_reset_release_behind_committed_occupancy_exits_at_free() {
    let case = vector(
        Corpus::Z80,
        vec![reset(0, 103, 1), reset(0, 104, 0)],
        vec![
            CycleScript {
                wait: 4,
                ..CycleScript::default()
            },
            CycleScript {
                seq: 1,
                ..CycleScript::default()
            },
        ],
    );
    let mut pair = make_z80_pair(&case, SplitPlan::Straight, false);
    pair.to(108, 1, [0, 1]);
    assert_eq!(decisions(&pair.bus, 0), [(106, true)]);
    assert_eq!(pair.left.now(), 108);
    assert!(pair.bus.log.probes.contains(&ProbeEvent::Accept {
        master: 0,
        kind: InputKind::Reset,
        at: 106,
    }));
    pair.to(109, 1, [0, 1]);
    assert!(pair.bus.log.probes.iter().any(|event| matches!(
        event,
        ProbeEvent::Accept {
            master: 0,
            kind: InputKind::Wake,
            at: 108
        }
    )));
}

#[test]
fn an_abandonment_and_an_unrelated_bus_grant_share_the_same_edge() {
    let case = vector(
        Corpus::Z80,
        vec![reset(0, 4, 1)],
        vec![CycleScript {
            open: true,
            wait: 8,
            ..CycleScript::default()
        }],
    );
    for order in [[0, 1], [1, 0]] {
        let mut bus = TestBus::new(&case, SplitPlan::Straight);
        bus.second_master(Corpus::M68000);
        bus.route_address(0x1004, 2);
        let mut pair = Pair::new(z80(0, 0x100, 0), m68k(1, 0x4e71, 4), bus, true);
        pair.to(9, 1, order);
        assert_eq!(decisions(&pair.bus, 0), [(4, true)]);
        assert_eq!(pair.bus.log.effects.len(), 1);
        let effect = pair.bus.log.effects[0];
        assert_eq!((effect.req.master, effect.grant, effect.end), (1, 4, 8));
    }
}

#[test]
fn halt_and_busack_both_offer_one_and_two_clock_resets() {
    for busack in [false, true] {
        for capture in 35..=38 {
            for width in [1, 2] {
                let mut inputs = Vec::new();
                if busack {
                    inputs.push(InputChange {
                        at: 1,
                        line: crate::z80::BUSREQ_LINE,
                        level: 1,
                    });
                }
                inputs.extend([reset(0, capture, 1), reset(0, capture + width, 0)]);
                let mut case = vector(Corpus::Z80, inputs, vec![CycleScript::default()]);
                case.ram.insert(0x100, if busack { 0 } else { 0x76 });
                let mut bus = TestBus::new(&case, SplitPlan::Straight);
                bus.second_master(Corpus::M68000);
                let template = z80(0, 0x100, 0);
                let core = Z80::new(
                    Z80Config {
                        private_ram_halt: true,
                        ..*template.config()
                    },
                    template.state().regs,
                    0,
                );
                let mut pair = Pair::new(core, m68k(1, 0x4e71, 220), bus, false);
                pair.to(capture, 1, [0, 1]);
                assert_eq!(
                    pair.stop[0],
                    Stop::Dormant,
                    "busack={busack}, cap={capture}"
                );
                assert_eq!(pair.left.halted(), !busack);
                pair.to(capture + width + 5, 1, [1, 0]);
                let decisions = decisions(&pair.bus, 0);
                assert_eq!(decisions.len(), 1);
                let (decision, accepted) = decisions[0];
                assert!(decision >= capture);
                assert!(
                    offers(&pair.bus, 0)
                        .iter()
                        .all(|&offered| offered <= decision)
                );
                if busack {
                    assert!(accepted);
                    assert_eq!(decision, capture);
                } else {
                    // Private-RAM HALT: dummy M1s every four clocks from the
                    // HaltSample at 7, so T2 falls on 37 (crates/top-z80/src/state.rs §1.2).
                    let special = capture == 37 && width == 1;
                    assert_eq!(accepted, !special, "cap={capture} width={width}");
                    assert_eq!(decision, if capture == 37 { 38 } else { capture });
                    if special {
                        assert!(!pair.left.halted());
                        // The opcode after HALT is fetched once the dummy M1
                        // that saw the pulse has ended (crates/top-z80/src/state.rs §1.2).
                        let fetches: Vec<_> = pair
                            .bus
                            .log
                            .effects
                            .iter()
                            .filter(|row| row.req.master == 0)
                            .map(|row| (row.req.addr, row.grant))
                            .collect();
                        assert_eq!(fetches, [(0x100, 0), (0x101, 40)]);
                    }
                }
            }
        }
    }
}

#[test]
fn a_z80_open_wait_readied_while_stopped_takes_its_receipt_before_deciding() {
    // ADR-0007 §5 (r5), ADR-0004 §2.3: in an open wait the core reissues
    // `cycle` before reading a capture, so the decision edge does not depend
    // on whether a scheduler ran it between the readying and the capture.
    for held in [false, true] {
        let mut inputs = vec![reset(0, 105, 1)];
        if !held {
            inputs.push(reset(0, 106, 0));
        }
        let case = vector(
            Corpus::Z80,
            inputs,
            vec![
                CycleScript {
                    open: true,
                    wait: 6,
                    ready_after: Some(4),
                    ..CycleScript::default()
                },
                CycleScript {
                    seq: 1,
                    ..CycleScript::default()
                },
            ],
        );
        let make = || make_z80_pair(&case, SplitPlan::Straight, false);
        let (mut hidden, mut told) = (make(), make());
        hidden.to(104, 1, [0, 1]);
        told.to(104, 1, [0, 1]);
        assert_eq!(told.stop[0], Stop::Blocked);
        assert_eq!(told.left.now(), 100);
        // Ready the target at 104 and let only `told` hear of it.
        told.bus.advance_inputs(104);
        told.bus.ready_through(0, 104);
        told.bus.apply_before(104);
        told.bus.schedule(0, 104, 105);
        let inputs = told.left.vector_inputs(&told.bus.inputs(104));
        told.left.run(
            &mut told.bus,
            &inputs,
            Limit {
                until: 105,
                steps: 1,
            },
        );
        let receipt_now = told.left.now();
        assert!(
            receipt_now > 105,
            "the readied receipt moves the core past the capture"
        );
        hidden.to(116, 1, [0, 1]);
        told.to(116, 1, [0, 1]);
        assert_eq!(
            decisions(&hidden.bus, 0),
            [(receipt_now, true)],
            "held={held}"
        );
        assert_eq!(decisions(&told.bus, 0), decisions(&hidden.bus, 0));
        assert_eq!(hidden.bus.log.effects, told.bus.log.effects);
        let (left, right) = (*told.left.state(), seed_68k(&told.right));
        assert_eq!(
            pair_hash(&hidden, left, right),
            pair_hash(&told, left, right)
        );
    }
}

#[test]
fn a_68000_reset_reports_the_decision_before_occupancy_is_free() {
    let case = vector(
        Corpus::M68000,
        vec![reset(0, 31, 1)],
        vec![CycleScript {
            effect_after: Some(2),
            wait: 4,
            ..CycleScript::default()
        }],
    );
    let mut bus = TestBus::new(&case, SplitPlan::Straight);
    bus.second_master(Corpus::Z80);
    let mut pair = Pair::new(m68k(0, 0x4e71, 30), z80(1, 0x100, 220), bus, true);
    pair.to(34, 1, [0, 1]);
    assert_eq!(decisions(&pair.bus, 0), [(32, true)]);
    assert_eq!(pair.left.now(), 38);
    assert!(pair.bus.log.probes.contains(&ProbeEvent::Accept {
        master: 0,
        kind: InputKind::Reset,
        at: 32,
    }));
}
