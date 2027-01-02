// SPDX-License-Identifier: MPL-2.0
use std::{collections::BTreeMap, num::NonZeroU64};

use top_bus::observe::DecodeEvent;
use top_bus::{
    Access, AsyncIn, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, Received,
    SampleAt, Size, Stop, Timing,
};
use top_m68000::{Config, Inputs, M68000, Registers};
use top_time::{ClockDef, DomainId, Ratio};

fn cpu(ird: u16, irc: u16, sr: u16) -> M68000 {
    let regs = Registers {
        d: [0; 8],
        a: [0x3000, 0, 0, 0, 0, 0, 0],
        usp: 0x9000,
        ssp: 0x8000,
        sr,
        au: 0x1004,
        ird,
        irc,
    };
    cpu_with(regs)
}

fn cpu_with(regs: Registers) -> M68000 {
    let cfg = Config {
        master: 0,
        clock: ClockDef {
            domain: DomainId::Md,
            period: NonZeroU64::MIN,
            phase: 0,
            cost: Ratio::IDENTITY,
        },
    };
    M68000::from_registers(cfg, regs, 0)
}

type Pins = TestPins<false>;

struct TestPins<const OBSERVED: bool, const COUNTED: bool = false> {
    requests: Vec<CycleReq>,
    memory: u32,
    allow_rmw_write: bool,
    iack_status: CycleStatus,
    words: BTreeMap<u32, u32>,
    berr_seq: Option<u32>,
    until: u64,
    sample_at_end: bool,
    reset_free: u64,
    reset_exits: Vec<(u8, u64)>,
    accepted_levels: Vec<u8>,
    decode: Option<Vec<DecodeEvent>>,
}

impl<const OBSERVED: bool, const COUNTED: bool> TestPins<OBSERVED, COUNTED> {
    fn new() -> Self {
        Self {
            requests: vec![],
            memory: 1,
            allow_rmw_write: true,
            iack_status: CycleStatus::Ok,
            words: BTreeMap::new(),
            berr_seq: None,
            until: u64::MAX,
            sample_at_end: false,
            reset_free: 0,
            reset_exits: vec![],
            accepted_levels: vec![],
            decode: None,
        }
    }
}

impl<const OBSERVED: bool, const COUNTED: bool> Bus for TestPins<OBSERVED, COUNTED> {
    const OBSERVED: bool = OBSERVED;
    const COUNT_STEPS: bool = COUNTED;
    const DECODE_EVIDENCE: bool = OBSERVED;

    fn wants_decode_evidence(&self) -> bool {
        self.decode.is_some()
    }

    fn decode_evidence(&mut self, event: DecodeEvent) {
        self.decode.as_mut().expect("armed").push(event);
    }

    fn interrupt_accepted(&mut self, _at: u64, level: u8) {
        self.accepted_levels.push(level);
    }

    fn probe(&mut self, event: &top_bus::ProbeEvent) {
        if let top_bus::ProbeEvent::Before { at, .. } = event {
            self.until = *at;
        }
    }

    fn cycle(&mut self, req: &CycleReq) -> Access {
        self.requests.push(*req);
        let data = match req.kind {
            CycleKind::RmwRead => self.memory,
            CycleKind::RmwWrite => {
                if self.allow_rmw_write {
                    self.memory = req.data;
                }
                req.data
            }
            CycleKind::Iack => 28,
            CycleKind::Pin => req.data,
            _ if self.words.contains_key(&req.addr) => self.words[&req.addr],
            CycleKind::Read if req.addr == 0x26 => 0x2000,
            CycleKind::Read if matches!(req.addr, 0x62 | 0x72) => 0x4000,
            CycleKind::Fetch => 0x4e71,
            _ => 0,
        };
        let status = if self.berr_seq == Some(req.seq) {
            CycleStatus::BusError
        } else if req.kind == CycleKind::Iack {
            self.iack_status
        } else {
            CycleStatus::Ok
        };
        let (effect, end) = if req.kind == CycleKind::Pin {
            let end = req.request.edge + u64::from(req.extra_clocks);
            (end, end)
        } else {
            (req.request.edge + 3, req.request.edge + 4)
        };
        let sample = if self.sample_at_end {
            self.until = end;
            SampleAt::At(end)
        } else {
            SampleAt::None
        };
        Access::Done(Cycle {
            grant: req.request.edge,
            effect,
            end,
            data,
            status,
            sample,
        })
    }
    fn finish(&mut self, _master: u8, _seq: u32) -> Finish {
        panic!("all cycles completed inline")
    }
    fn abandon(&mut self, _master: u8, at: u64) -> u64 {
        at.max(self.reset_free)
    }

    fn exit_reset(&mut self, master: u8, at: u64) {
        self.reset_exits.push((master, at));
    }

    fn granted(&self, _master: u8, _seq: u32) -> bool {
        false
    }

    fn dismiss(&mut self, _master: u8, _at: u64) {}
    fn until(&self) -> u64 {
        self.until
    }
    fn charge(&mut self, clocks: u16) -> u32 {
        u32::from(clocks)
    }
}

fn run(cpu: &mut M68000, pins: &mut impl Bus, inputs: &Inputs, until: u64) -> Stop {
    cpu.run(pins, inputs, Limit { until, steps: 200 })
}

#[test]
fn play_polling_preserves_the_cut_state_and_respects_stamp_changes() {
    use top_state::Stateful;

    // TST.W (A0) / BEQ.B to TST, or MOVE.W D0,(A0) / BRA.B to MOVE.
    let read = (0x4a50, 0x67fc);
    let write = (0x3080, 0x60fc);
    for (program, variable_stamp) in [(read, false), (write, false), (read, true)] {
        let pins = || Pins {
            words: BTreeMap::from([(0x1000, program.0.into()), (0x1002, program.1.into())]),
            ..Pins::new()
        };
        let inputs = Inputs::default();
        let mut reference_pins = pins();
        let mut reference = cpu(program.0, program.1, 0x2700);
        assert_eq!(
            reference.run(
                &mut reference_pins,
                &inputs,
                Limit {
                    until: 600,
                    steps: u32::MAX,
                },
            ),
            Stop::Bound,
        );
        // The inline bus completes each transfer in four clocks. Ask to
        // stop one clock after the last known transfer started.
        let limit = Limit {
            until: reference_pins.requests.last().unwrap().request.edge + 1,
            steps: u32::MAX,
        };
        let mut exact = cpu(program.0, program.1, 0x2700);
        let mut polling = cpu(program.0, program.1, 0x2700);
        let mut exact_pins = pins();
        let mut polling_pins = pins();
        assert_eq!(exact.run(&mut exact_pins, &inputs, limit), Stop::Bound);
        let stop = polling.run_polling(&mut polling_pins, &inputs, limit, 0, |pins, _| {
            Some(if variable_stamp {
                pins.requests.len()
            } else {
                pins.requests
                    .iter()
                    .filter(|req| req.kind.is_write())
                    .count()
            })
        });
        assert_eq!(stop, Stop::Bound);
        let snapshot = |cpu: &M68000| {
            let mut scalars = M68000::scalar_seed(cpu.registers(), 0);
            cpu.save_scalars(&mut scalars);
            scalars
        };
        assert!(snapshot(&exact) == snapshot(&polling));
        if program == read && !variable_stamp {
            assert!(polling_pins.requests.len() < exact_pins.requests.len());
            assert_eq!(
                exact_pins.requests.last().unwrap().request.edge + 1,
                limit.until
            );
            assert!(exact.now() > limit.until);
        } else {
            assert_eq!(polling_pins.requests, exact_pins.requests);
        }
    }
}

/// With a margin of one clock the cycle that ends at the bound is a real one,
/// wherever the bound falls in the loop.
#[test]
fn play_polling_with_a_margin_runs_the_last_cycle() {
    use top_state::Stateful;

    // TST.W (A0) / BEQ.B to TST
    let (test, branch) = (0x4a50, 0x67fc);
    let pins = || Pins {
        words: BTreeMap::from([(0x1000, test.into()), (0x1002, branch.into())]),
        ..Pins::new()
    };
    let inputs = Inputs::default();
    for until in 600..640 {
        let limit = Limit {
            until,
            steps: u32::MAX,
        };
        let (mut exact, mut polling) = (cpu(test, branch, 0x2700), cpu(test, branch, 0x2700));
        let (mut exact_pins, mut polling_pins) = (pins(), pins());
        assert_eq!(exact.run(&mut exact_pins, &inputs, limit), Stop::Bound);
        let stop = polling.run_polling(&mut polling_pins, &inputs, limit, 1, |_, _| Some(()));
        assert_eq!(stop, Stop::Bound);
        let snapshot = |cpu: &M68000| {
            let mut scalars = M68000::scalar_seed(cpu.registers(), 0);
            cpu.save_scalars(&mut scalars);
            scalars
        };
        assert!(snapshot(&exact) == snapshot(&polling), "until {until}");
        assert!(polling_pins.requests.len() * 2 < exact_pins.requests.len());
        assert_eq!(
            polling_pins.requests.last(),
            exact_pins.requests.last(),
            "until {until}"
        );
    }
}

#[test]
fn tas_uses_locked_read_and_write_with_two_clocks_between() {
    for allow_rmw_write in [true, false] {
        let mut cpu = cpu(0x4ad0, 0x4e71, 0x201f);
        let mut pins = Pins {
            allow_rmw_write,
            ..Pins::new()
        };
        run(&mut cpu, &mut pins, &Inputs::default(), 14);
        let requests: Vec<_> = pins
            .requests
            .iter()
            .map(|r| (r.kind, r.request.edge))
            .collect();
        assert_eq!(
            requests,
            [
                (CycleKind::RmwRead, 0),
                (CycleKind::RmwWrite, 6),
                (CycleKind::Fetch, 10),
            ]
        );
        assert_eq!(pins.requests[1].data, 0x81);
        assert_eq!(pins.memory, if allow_rmw_write { 0x81 } else { 1 });
        assert_eq!(cpu.registers().sr, 0x2010);
    }
}

fn ipl(level: u8, edge_id: u64) -> Inputs {
    Inputs {
        ipl: Received {
            level,
            since: 0,
            edge_id,
        },
        ..Inputs::default()
    }
}

#[test]
fn stop_skip_matches_the_sampling_grid_and_spurious_iack_wakes_it() {
    let mut skipped = cpu(0x4e72, 0x2300, 0x2000);
    let mut stepped = cpu(0x4e72, 0x2300, 0x2000);
    let mut pins = Pins {
        iack_status: CycleStatus::BusError,
        ..Pins::new()
    };
    for cpu in [&mut skipped, &mut stepped] {
        assert_eq!(run(cpu, &mut pins, &ipl(2, 0), 5), Stop::Dormant);
        assert_eq!(cpu.now(), 4);
    }
    for edge in 5..=30 {
        stepped.skip_to(edge);
        assert_eq!(
            run(&mut stepped, &mut pins, &ipl(2, 0), edge + 1),
            Stop::Dormant
        );
    }
    skipped.skip_to(30);
    assert_eq!(skipped.now(), stepped.now());
    assert_eq!(skipped.registers(), stepped.registers());
    assert!(pins.requests.is_empty());

    run(&mut skipped, &mut pins, &ipl(4, 0), 74);
    let rows: Vec<_> = pins.requests.iter().map(|r| (r.kind, r.addr)).collect();
    assert_eq!(
        rows,
        [
            (CycleKind::Write, 0x7ffe),
            (CycleKind::Iack, 0xff_fff8),
            (CycleKind::Write, 0x7ffa),
            (CycleKind::Write, 0x7ffc),
            (CycleKind::Read, 0x60),
            (CycleKind::Read, 0x62),
            (CycleKind::Fetch, 0x4000),
            (CycleKind::Fetch, 0x4002),
        ]
    );
    assert_eq!(pins.requests[0].data, 0x1004);
    assert_eq!(
        (pins.requests[1].fc, pins.requests[1].size),
        (7, Size::Word)
    );
    assert_eq!(skipped.registers().sr, 0x2400);
}

#[test]
fn trace_precedes_interrupt_and_interrupt_stacks_trace_handler_pc() {
    let mut cpu = cpu(0x4e71, 0x4e71, 0xa000);
    let mut pins = Pins::new();
    run(&mut cpu, &mut pins, &ipl(4, 0), 82);
    let requests = &pins.requests;
    assert_eq!(requests[1].data, 0x1002);
    assert_eq!(requests[4].addr, 0x24);
    assert_eq!(requests[6].addr, 0x2000);
    assert_eq!(requests[8].data, 0x2000);
    assert_eq!(requests[9].kind, CycleKind::Iack);
    assert_eq!(requests[12].addr, 0x70);
    assert_eq!(cpu.registers().au, 0x4004);
}

#[test]
fn accepting_level_seven_raises_mask_without_retriggering_the_held_level() {
    let mut cpu = cpu(0x4e71, 0x4e71, 0x2000);
    let mut pins = Pins::new();
    run(&mut cpu, &mut pins, &ipl(7, 1), 54);
    assert_eq!(
        pins.requests
            .iter()
            .filter(|r| r.kind == CycleKind::Iack)
            .count(),
        1
    );
    assert_eq!(cpu.registers().sr, 0x2700);
    assert!(cpu.registers().au > 0x4004);
}

#[test]
fn reset_instruction_drives_124_clocks_inside_132_clock_instruction() {
    let mut cpu = cpu(0x4e70, 0x4e71, 0x201f);
    let mut pins = Pins::new();
    let inputs = Inputs::default();
    run(&mut cpu, &mut pins, &inputs, 2);
    assert!(pins.requests.is_empty());
    run(&mut cpu, &mut pins, &inputs, 3);
    run(&mut cpu, &mut pins, &inputs, 126);
    run(&mut cpu, &mut pins, &inputs, 127);
    run(&mut cpu, &mut pins, &inputs, 132);
    let requests: Vec<_> = pins
        .requests
        .iter()
        .map(|req| (req.kind, req.request.edge, req.addr, req.data))
        .collect();
    assert_eq!(
        requests,
        [
            (CycleKind::Pin, 2, top_m68000::RESET_PIN, 1),
            (CycleKind::Pin, 126, top_m68000::RESET_PIN, 0),
            (CycleKind::Fetch, 128, 0x1004, 0),
        ]
    );
    for req in &pins.requests[..2] {
        assert_eq!(
            (req.size, req.fc, req.refresh, req.extra_clocks),
            (Size::Byte, 0, None, 2)
        );
        assert_eq!(req.strobes(), (false, false));
    }
    assert_eq!(cpu.registers().sr, 0x201f);
}

#[test]
fn a_pin_reporting_bus_error_still_ends_the_pulse() {
    // A Pin has no decode, so its status is not a bus error. A core that
    // halted on the release Pin would keep its pulse mask and never reset.
    let mut cpu = cpu(0x4e70, 0x4e71, 0x201f);
    let mut pins = Pins {
        berr_seq: Some(1),
        ..Pins::new()
    };
    run(&mut cpu, &mut pins, &Inputs::default(), 132);
    assert_eq!(
        pins.requests
            .iter()
            .map(|req| (req.kind, req.seq))
            .collect::<Vec<_>>(),
        [
            (CycleKind::Pin, 0),
            (CycleKind::Pin, 1),
            (CycleKind::Fetch, 2)
        ]
    );
    let held = Inputs {
        reset: AsyncIn {
            level: 1,
            since: 132,
            edge_id: 1,
            released: None,
        },
        ..Inputs::default()
    };
    assert_eq!(run(&mut cpu, &mut pins, &held, 140), Stop::Dormant);
    pins.requests.clear();
    run(&mut cpu, &mut pins, &Inputs::default(), 200);
    assert_eq!(pins.requests.first().map(|req| req.addr), Some(0));
}

struct OpenWait {
    granted_seq: Option<u32>,
    requests: Vec<CycleReq>,
    bound: u64,
    release: bool,
    posted: bool,
    sample_consumed: bool,
}

impl Bus for OpenWait {
    fn cycle(&mut self, req: &CycleReq) -> Access {
        self.requests.push(*req);
        if self.posted {
            return Access::Posted;
        }
        self.granted_seq = Some(req.seq);
        Access::Granted(Timing {
            grant: 0,
            sample: if self.sample_consumed {
                SampleAt::None
            } else {
                SampleAt::At(1)
            },
            effect: self.release.then_some(5),
            end: self.release.then_some(6),
        })
    }
    fn finish(&mut self, _master: u8, _seq: u32) -> Finish {
        if self.release && 5 >= self.bound {
            return Finish::Pending;
        }
        self.sample_consumed = true;
        if !self.release {
            return Finish::Pending;
        }
        self.granted_seq = None;
        Finish::Done(Cycle {
            grant: 0,
            sample: SampleAt::None,
            effect: 5,
            end: 6,
            data: 0x4e71,
            status: CycleStatus::Ok,
        })
    }
    fn abandon(&mut self, _master: u8, at: u64) -> u64 {
        if self.granted_seq.take().is_some() && self.release {
            at.max(6)
        } else {
            at
        }
    }

    fn granted(&self, _master: u8, seq: u32) -> bool {
        self.granted_seq == Some(seq)
    }

    fn dismiss(&mut self, _master: u8, _at: u64) {}
    fn until(&self) -> u64 {
        self.bound
    }
    fn charge(&mut self, clocks: u16) -> u32 {
        u32::from(clocks)
    }
}

#[test]
fn debugger_fetch_replacement_matches_the_original_grant_and_saved_cpu() {
    use top_state::Stateful;

    let start = |opcode| {
        let mut regs = cpu(opcode, 0x4e71, 0x2000).registers();
        regs.d[0] = 0xfffd;
        let mut chip = cpu_with(regs);
        let mut bus = OpenWait {
            granted_seq: None,
            requests: vec![],
            bound: 1,
            release: false,
            posted: false,
            sample_consumed: false,
        };
        assert_eq!(
            run(&mut chip, &mut bus, &Inputs::default(), 10),
            Stop::Bound
        );
        assert_eq!(bus.requests.len(), 1);
        (chip, bus.requests[0])
    };
    let snapshot = |chip: &M68000| {
        let mut state = M68000::scalar_seed(chip.registers(), 0);
        chip.save_scalars(&mut state);
        state
    };
    let opcodes = [0x4e71_u16, 0x76fa, 0xc0c0, 0xc1c0];
    for old in opcodes {
        for new in opcodes {
            let (mut edited, request) = start(old);
            let (reference, expected) = start(new);
            assert_eq!(request, expected);
            let edit = edited
                .debug_prefetch_edit(
                    |at| new.to_be_bytes().get((at - 0x1000) as usize).copied(),
                    |_| panic!("do not reread latched bytes"),
                )
                .unwrap()
                .unwrap();
            edited.debug_apply_prefetch_edit(&edit);
            assert!(
                snapshot(&edited) == snapshot(&reference),
                "{old:x} -> {new:x}"
            );
        }
    }
}

#[test]
fn debugger_rejects_latched_words_after_the_first_bus_cycle() {
    use top_m68000::DebugPokeError;

    for (opcode, irc) in [
        (0x33fc, 0x1234), // MOVE.W #$1234,($ff2000).L consumed the immediate.
        (0x2080, 0x7601), // MOVE.L D0,(A0) already holds the following MOVEQ.
    ] {
        let mut chip = cpu(opcode, irc, 0x2000);
        let mut pins = Pins::new();
        pins.words.insert(0x1004, 0xff);
        pins.words.insert(0x1006, 0x2000);
        run(&mut chip, &mut pins, &Inputs::default(), 5);
        assert!(pins.requests.len() >= 2);
        assert_eq!(chip.debug_instruction_pc(), Some(0x1000));
        // The immediate MOVE also consumed the high address word in
        // its first sequential refill.
        let last = if opcode == 0x33fc { 0x1005 } else { 0x1003 };
        for at in 0x1002..=last {
            assert!(matches!(
                chip.debug_prefetch_edit(|addr| (addr == at).then_some(0xab), |_| unreachable!()),
                Err(DebugPokeError::Unavailable)
            ));
        }
        assert!(
            chip.debug_prefetch_edit(|addr| (addr == 0x3000).then_some(1), |_| unreachable!())
                .unwrap()
                .is_none()
        );
    }
}

#[test]
fn grant_anchored_sample_stays_taken_when_the_open_wait_is_resolved() {
    let mut cpu = cpu(0x4e71, 0x4e71, 0x2000);
    let mut bus = OpenWait {
        granted_seq: None,
        requests: vec![],
        bound: 1,
        release: false,
        posted: false,
        sample_consumed: false,
    };
    let inputs = Inputs::default();
    assert_eq!(run(&mut cpu, &mut bus, &inputs, 10), Stop::Bound);
    assert_eq!(cpu.now(), 1);
    assert_eq!(bus.requests.len(), 1);

    bus.bound = 6;
    assert_eq!(run(&mut cpu, &mut bus, &inputs, 10), Stop::Blocked);
    assert_eq!(bus.requests.len(), 1);

    bus.release = true;
    assert_eq!(run(&mut cpu, &mut bus, &inputs, 10), Stop::Bound);
    assert_eq!(cpu.now(), 6);
    assert_eq!(bus.requests.len(), 2);
    assert!(bus.requests.iter().all(|req| *req == bus.requests[0]));
}

#[test]
fn external_reset_replaces_a_revoked_cycle_and_preserves_ccr() {
    for posted in [false, true] {
        let mut cpu = cpu(0x4e71, 0x4e71, 0x201f);
        let mut bus = OpenWait {
            granted_seq: None,
            requests: vec![],
            bound: 3,
            release: false,
            posted,
            sample_consumed: false,
        };
        assert_eq!(
            run(&mut cpu, &mut bus, &Inputs::default(), 3),
            Stop::Blocked
        );
        let asserted = Inputs {
            reset: AsyncIn {
                level: 1,
                edge_id: 1,
                ..AsyncIn::default()
            },
            ..Inputs::default()
        };
        assert_eq!(run(&mut cpu, &mut bus, &asserted, 3), Stop::Dormant);
        let requests = bus.requests.len();
        assert_eq!(run(&mut cpu, &mut bus, &asserted, 3), Stop::Dormant);
        assert_eq!(bus.requests.len(), requests);

        cpu.skip_to(10);
        let mut pins = Pins::new();
        run(&mut cpu, &mut pins, &Inputs::default(), 50);
        assert_eq!(cpu.registers().sr, 0x271f);
        let addresses: Vec<_> = pins.requests.iter().map(|r| (r.addr, r.fc)).collect();
        assert_eq!(addresses, [(0, 6), (2, 6), (4, 6), (6, 6), (0, 6), (2, 6)]);
    }
}

#[test]
fn reset_exit_notifies_the_bus_at_the_later_edge() {
    let asserted = Inputs {
        reset: AsyncIn {
            level: 1,
            edge_id: 1,
            ..AsyncIn::default()
        },
        ..Inputs::default()
    };
    for (release, exit) in [(3, 5), (5, 5), (7, 7)] {
        let mut core = cpu(0x4e71, 0x4e71, 0x2700);
        let mut bus = Pins {
            reset_free: 5,
            ..Pins::new()
        };
        let one = |until| Limit { until, steps: 1 };
        core.run(&mut bus, &asserted, one(0));
        assert!(!core.held_in_reset());
        core.run(&mut bus, &asserted, one(1));
        assert!(core.held_in_reset());
        assert_eq!(core.now(), 5);
        let released = Inputs {
            reset: AsyncIn {
                level: 0,
                released: Some(release),
                ..asserted.reset
            },
            ..asserted
        };
        core.run(&mut bus, &released, one(exit));
        assert!(core.held_in_reset());
        assert!(bus.reset_exits.is_empty());
        core.run(&mut bus, &released, one(exit + 1));
        assert!(!core.held_in_reset());
        assert_eq!(core.now(), exit);
        assert_eq!(bus.reset_exits, [(0, exit)]);
        assert!(bus.requests.is_empty());
    }
}

#[test]
fn status_writes_execute_the_replacement_opcode_from_the_first_refill() {
    for (opcode, immediate) in [
        (0x44c0, false), // MOVE D0,CCR
        (0x46c0, false), // MOVE D0,SR
        (0x023c, true),  // ANDI to CCR
        (0x027c, true),  // ANDI to SR
        (0x003c, true),  // ORI to CCR
        (0x007c, true),  // ORI to SR
        (0x0a3c, true),  // EORI to CCR
        (0x0a7c, true),  // EORI to SR
    ] {
        let (old, replacement) = (0x7201, 0x7202_u16);
        let initial_irc = if immediate { 0 } else { old };
        let target = if immediate { 0x1004 } else { 0x1002 };
        let mut cpu = cpu(opcode, initial_irc, 0x2700);
        let mut pins = Pins::new();
        if immediate {
            pins.words.insert(target, u32::from(old));
            run(&mut cpu, &mut pins, &Inputs::default(), 4);
            assert_eq!(pins.requests[0].addr, target);
        }
        pins.words.insert(target, u32::from(replacement));
        let done = if immediate { 24 } else { 16 };
        run(&mut cpu, &mut pins, &Inputs::default(), done);
        assert_eq!(cpu.registers().d[1], 2, "opcode {opcode:#06x}");
    }
}

fn frame_writes(pins: &Pins) -> Vec<(u32, u32)> {
    pins.requests
        .iter()
        .filter(|req| req.kind == CycleKind::Write && (0x7fe0..0x8000).contains(&req.addr))
        .map(|req| (req.addr, req.data))
        .collect()
}

#[test]
fn move_word_predecrement_fault_stacks_advanced_ird_and_exception_selection() {
    for (sr, next, in_bit) in [
        (0xa700, 0x4e71, 8),
        (0x2700, 0x4afc, 8),
        (0x2700, 0x4e71, 0),
    ] {
        let mut regs = cpu(0x3100, next, sr).registers(); // MOVE.W D0,-(A0)
        regs.a[0] = 0x3001;
        regs.d[0] = 0x8001;
        let mut cpu = cpu_with(regs);
        let mut pins = Pins::new();
        pins.words.insert(0xe, 0x2000);
        run(&mut cpu, &mut pins, &Inputs::default(), 62);
        assert_eq!(cpu.registers().a[0], 0x2fff);
        assert_eq!(
            frame_writes(&pins),
            [
                (0x7ffe, 0x1004),
                (0x7ffa, u32::from(sr | 8)),
                (0x7ffc, 0),
                (0x7ff8, u32::from(next)),
                (0x7ff6, 0x2fff),
                (0x7ff2, u32::from(next & 0xffe0 | 5 | in_bit)),
                (0x7ff4, 0),
            ]
        );
    }
}

#[test]
fn odd_user_stack_fault_preserves_the_committed_bsr_or_link_state() {
    for (opcode, saved_pc, usp, a0) in [
        (0x6102, 0x1002, 0x8ffd, 0x3000), // BSR.B
        (0x4e50, 0x1006, 0x9001, 0x8ffd), // LINK A0
        (0x4e57, 0x1006, 0x8ffd, 0x3000), // LINK A7, aliasing USP
    ] {
        let mut regs = cpu(opcode, 0x4e71, 0).registers();
        regs.usp = 0x9001;
        let mut cpu = cpu_with(regs);
        let mut pins = Pins::new();
        pins.words.insert(0xe, 0x2000);
        let done = if opcode == 0x6102 { 60 } else { 62 };
        run(&mut cpu, &mut pins, &Inputs::default(), done);
        assert_eq!(cpu.registers().usp, usp);
        assert_eq!(cpu.registers().a[0], a0);
        assert_eq!(frame_writes(&pins)[0], (0x7ffe, saved_pc));
        assert_eq!(frame_writes(&pins)[4], (0x7ff6, 0x8ffd));
    }
}

#[test]
fn later_bus_error_during_movem_load_preserves_the_successful_halfword() {
    let mut regs = cpu(0x4cd8, 3, 0x2700).registers(); // MOVEM.L (A0)+,D0-D1
    regs.d[0] = 0x1234_5678;
    regs.d[1] = 0xabcd_ef01;
    let mut cpu = cpu_with(regs);
    let mut pins = Pins::new();
    pins.words.extend([(0xa, 0x2000), (0x3000, 0x4321)]);
    pins.berr_seq = Some(2);
    run(&mut cpu, &mut pins, &Inputs::default(), 66);
    let final_regs = cpu.registers();
    assert_eq!(final_regs.d[0], 0x4321_5678);
    assert_eq!(final_regs.d[1], 0xabcd_ef01);
    assert_eq!(final_regs.a[0], 0x3000);
    assert_eq!(frame_writes(&pins)[0], (0x7ffe, 0x1006));
    assert_eq!(frame_writes(&pins)[4], (0x7ff6, 0x3002));
    assert_eq!(frame_writes(&pins)[5], (0x7ff2, 0x4cd5));
}

fn rows(pins: &Pins) -> Vec<(CycleKind, u32, u32)> {
    pins.requests
        .iter()
        .map(|r| (r.kind, r.addr, if r.kind.is_write() { r.data } else { 0 }))
        .collect()
}

/// crates/top-m68000/src/engine.rs §6.2.2: a Group 2 exception keeps the pending trace, so the
/// trace is taken before the handler's first instruction and stacks the
/// handler address. Illegal and privilege clear it, so no trace follows.
#[test]
fn group_two_keeps_a_pending_trace_and_group_one_clears_it() {
    use CycleKind::{Fetch, Read, Write};
    let mut trap = cpu(0x4e40, 0x4e71, 0xa000); // TRAP #0 with T set
    let mut pins = Pins::new();
    pins.words.insert(0x82, 0x5000);
    run(&mut trap, &mut pins, &Inputs::default(), 68);
    assert_eq!(
        rows(&pins),
        [
            (Write, 0x7ffe, 0x1002),
            (Write, 0x7ffa, 0xa000),
            (Write, 0x7ffc, 0),
            (Read, 0x80, 0),
            (Read, 0x82, 0),
            (Fetch, 0x5000, 0),
            (Fetch, 0x5002, 0),
            // Trace, before the handler's first instruction.
            (Write, 0x7ff8, 0x5000),
            (Write, 0x7ff4, 0x2000),
            (Write, 0x7ff6, 0),
            (Read, 0x24, 0),
            (Read, 0x26, 0),
            (Fetch, 0x2000, 0),
            (Fetch, 0x2002, 0),
        ]
    );
    assert_eq!(trap.registers().ssp, 0x7ff4);

    for (opcode, sr, vector) in [(0x4afc, 0xa000, 0x10), (0x4e72, 0x8000, 0x20)] {
        // ILLEGAL in supervisor mode, STOP in user mode: both Group 1.
        let mut core = cpu(opcode, 0x2700, sr);
        let mut pins = Pins::new();
        run(&mut core, &mut pins, &Inputs::default(), 40);
        let writes = rows(&pins).iter().filter(|r| r.0 == Write).count();
        assert_eq!(writes, 3, "opcode {opcode:#06x}: no trace frame follows");
        assert_eq!(rows(&pins)[3], (Read, vector, 0));
        assert_eq!(rows(&pins).last().map(|r| r.0), Some(Fetch));
    }
}

/// crates/top-m68000/src/execute/control.rs §5.3.9 item 3: a trace pending when STOP executes is taken at
/// once with the new SR and P+4; STOP that only sets T stops untraced.
#[test]
fn stop_with_trace_pending_traces_with_the_new_sr_instead_of_stopping() {
    let mut traced = cpu(0x4e72, 0x2300, 0xa000); // STOP #$2300 with T set
    let mut pins = Pins::new();
    run(&mut traced, &mut pins, &Inputs::default(), 40);
    assert_eq!(
        rows(&pins)[..4],
        [
            (CycleKind::Write, 0x7ffe, 0x1004),
            (CycleKind::Write, 0x7ffa, 0x2300),
            (CycleKind::Write, 0x7ffc, 0),
            (CycleKind::Read, 0x24, 0),
        ]
    );

    let mut core = cpu(0x4e72, 0xa300, 0x2000); // STOP #$A300 with T clear
    let mut pins = Pins::new();
    assert_eq!(
        run(&mut core, &mut pins, &Inputs::default(), 40),
        Stop::Dormant
    );
    assert!(pins.requests.is_empty());
    assert_eq!(core.registers().sr, 0xa300);
}

/// crates/top-m68000/src/group0.rs §6.2.4: an odd SSP faults the Group 1/2 frame, the address
/// error frame faults again, and the CPU halts until an external reset.
#[test]
fn odd_supervisor_stack_double_faults_to_halt_and_reset_leaves_it() {
    let mut regs = cpu(0x4e40, 0x4e71, 0x2000).registers(); // TRAP #0
    regs.ssp = 0x8001;
    let mut cpu = cpu_with(regs);
    let mut pins = Pins::new();
    assert_eq!(
        run(&mut cpu, &mut pins, &Inputs::default(), 400),
        Stop::Dormant
    );
    assert!(pins.requests.is_empty(), "both faults precede any transfer");
    let halted = cpu.now();
    assert_eq!(
        run(&mut cpu, &mut pins, &Inputs::default(), 400),
        Stop::Dormant
    );
    cpu.skip_to(300);
    assert!(cpu.now() > halted);

    let asserted = Inputs {
        reset: AsyncIn {
            level: 1,
            edge_id: 1,
            ..AsyncIn::default()
        },
        ..Inputs::default()
    };
    assert_eq!(run(&mut cpu, &mut pins, &asserted, 400), Stop::Dormant);
    cpu.skip_to(310);
    run(&mut cpu, &mut pins, &Inputs::default(), 400);
    let reads: Vec<_> = pins.requests.iter().take(4).map(|r| r.addr).collect();
    assert_eq!(reads, [0, 2, 4, 6]);
}

/// ADR-0004 §3.4: with the mask at 7, each new rising edge into level 7 is
/// one NMI, and a level held after acknowledge is not.
#[test]
fn each_new_level_seven_edge_under_mask_seven_is_one_interrupt() {
    let mut cpu = cpu(0x4e71, 0x4e71, 0x2700);
    let mut pins = Pins::new();
    run(&mut cpu, &mut pins, &ipl(7, 0), 20);
    assert!(pins.requests.iter().all(|r| r.kind == CycleKind::Fetch));
    let iacks = |pins: &Pins| {
        pins.requests
            .iter()
            .filter(|r| r.kind == CycleKind::Iack)
            .count()
    };
    run(&mut cpu, &mut pins, &ipl(7, 1), 120);
    assert_eq!(iacks(&pins), 1);
    run(&mut cpu, &mut pins, &ipl(7, 2), 220);
    assert_eq!(iacks(&pins), 2);
    run(&mut cpu, &mut pins, &ipl(7, 2), 320);
    assert_eq!(iacks(&pins), 2);
}

/// The pins of `Pins`, except that one cycle is granted and reports BERR
/// only at `finish`.
struct LateBerr {
    pins: Pins,
    seq: u32,
    granted: Option<Cycle>,
    bound: u64,
    early_refusals: u8,
}

impl Bus for LateBerr {
    fn cycle(&mut self, req: &CycleReq) -> Access {
        if let Some(cycle) = self.granted {
            return Access::Granted(Timing {
                grant: cycle.grant,
                sample: SampleAt::None,
                effect: Some(cycle.effect),
                end: Some(cycle.end),
            });
        }
        let access = self.pins.cycle(req);
        if req.seq != self.seq {
            return access;
        }
        let Access::Done(cycle) = access else {
            unreachable!("Pins completes inline")
        };
        self.granted = Some(Cycle {
            status: CycleStatus::BusError,
            ..cycle
        });
        self.cycle(req)
    }
    fn finish(&mut self, _master: u8, _seq: u32) -> Finish {
        let cycle = self.granted.expect("finish after a grant");
        if cycle.effect >= self.bound {
            self.early_refusals += 1;
            return Finish::Pending;
        }
        self.granted = None;
        Finish::Done(cycle)
    }
    fn abandon(&mut self, _master: u8, at: u64) -> u64 {
        self.granted.take().map_or(at, |cycle| at.max(cycle.end))
    }

    fn granted(&self, _master: u8, seq: u32) -> bool {
        self.seq == seq && self.granted.is_some()
    }

    fn dismiss(&mut self, _master: u8, _at: u64) {}
    fn until(&self) -> u64 {
        self.bound
    }
    fn charge(&mut self, clocks: u16) -> u32 {
        u32::from(clocks)
    }
}

/// crates/top-m68000/src/group0.rs §6.2.4, external bus error, the specified first-read probe:
/// P=$1000, SR=$2700, A0=$2000, `MOVE.W (A0),D0`.
#[test]
fn bus_error_reported_at_finish_stacks_the_specified_first_read_state() {
    let mut regs = cpu(0x3010, 0x4e71, 0x2700).registers();
    regs.a[0] = 0x2000;
    regs.d[0] = 0x1234_5678;
    let mut core = cpu_with(regs);
    let mut bus = LateBerr {
        pins: Pins::new(),
        seq: 0,
        granted: None,
        bound: 1,
        early_refusals: 0,
    };
    bus.pins.words.insert(0xa, 0x2000);
    assert_eq!(run(&mut core, &mut bus, &Inputs::default(), 1), Stop::Bound);
    let fault = bus
        .granted
        .expect("an early result preserves the bus error");
    let refusals = bus.early_refusals;
    bus.bound = fault.effect;
    assert_eq!(
        run(&mut core, &mut bus, &Inputs::default(), fault.effect),
        Stop::Bound
    );
    assert_eq!(bus.early_refusals, refusals + 1);
    assert_eq!(bus.granted, Some(fault));

    let pending = Inputs {
        reset: AsyncIn {
            level: 1,
            since: fault.effect - 1,
            edge_id: 1,
            released: None,
        },
        ..Inputs::default()
    };
    assert_eq!(
        run(&mut core, &mut bus, &pending, fault.effect),
        Stop::Bound
    );
    assert_eq!(
        bus.early_refusals,
        refusals + 1,
        "the capture gates the result call"
    );
    assert_eq!(bus.granted, Some(fault));

    bus.bound = 62;
    run(&mut core, &mut bus, &Inputs::default(), 62);
    assert_eq!(
        frame_writes(&bus.pins),
        [
            (0x7ffe, 0x1002),
            (0x7ffa, 0x2700),
            (0x7ffc, 0),
            (0x7ff8, 0x3010),
            (0x7ff6, 0x2000),
            (0x7ff2, 0x3015),
            (0x7ff4, 0),
        ]
    );
    assert_eq!(bus.pins.requests[8].addr, 0x8, "vector 2");
    assert_eq!(core.registers().d[0], 0x1234_5678);
    assert_eq!(core.registers().a[0], 0x2000);
}

/// ADR-0004 §3.4 failing scenario (a), second half: a level 7 that stays
/// asserted is taken again when the handler lowers the mask.
#[test]
fn a_held_level_seven_is_taken_again_when_the_mask_is_lowered() {
    let iacks = |pins: &Pins| {
        pins.requests
            .iter()
            .filter(|r| r.kind == CycleKind::Iack)
            .count()
    };
    let mut core = cpu(0x4e71, 0x4e71, 0x2700);
    let mut pins = Pins::new();
    // Handler: MOVE #$2000,SR, then NOPs.
    pins.words.extend([(0x4000, 0x46fc), (0x4002, 0x2000)]);
    run(&mut core, &mut pins, &ipl(7, 1), 120);
    assert_eq!(iacks(&pins), 2, "one edge, re-entered once by the mask");
    assert_eq!(
        pins.requests
            .iter()
            .filter(|r| r.kind == CycleKind::Write && r.addr == 0x7ff8)
            .map(|r| r.data)
            .next(),
        Some(0x4004),
        "the second frame stacks the PC after MOVE to SR"
    );

    // The same edge with a handler that keeps the mask: one entry only.
    let mut core = cpu(0x4e71, 0x4e71, 0x2700);
    let mut pins = Pins::new();
    run(&mut core, &mut pins, &ipl(7, 1), 120);
    assert_eq!(iacks(&pins), 1);
}

/// crates/top-m68000/src/engine.rs §6.3 class C: `[IPL]` is the prefetch before the multiply's
/// trailing idles, so a level raised during them waits one instruction.
#[test]
fn an_interrupt_raised_during_multiply_idles_waits_for_the_next_instruction() {
    let mut core = cpu(0xc0c1, 0x4e71, 0x2000); // MULU D1,D0 with D1 = 0
    let mut pins = Pins::new();
    run(&mut core, &mut pins, &ipl(0, 0), 10);
    assert_eq!(pins.requests.len(), 1);
    run(&mut core, &mut pins, &ipl(4, 0), 120);
    let pushed = pins.requests.iter().find(|r| r.kind == CycleKind::Write);
    assert_eq!(pushed.map(|r| (r.addr, r.data)), Some((0x7ffe, 0x1004)));
}

#[test]
fn acceptance_reports_the_level_polled_before_multiply_idles() {
    for later in [0, 6] {
        let mut core = cpu(0xc0c1, 0x4e71, 0x2000);
        let mut pins = Pins::new();
        run(&mut core, &mut pins, &ipl(4, 1), 10);
        assert!(pins.accepted_levels.is_empty());
        run(&mut core, &mut pins, &ipl(later, 2), 120);
        assert_eq!(pins.accepted_levels.first(), Some(&4));
    }
}

/// ADR-0007 §13 test 4: the result is discarded and occupancy stands.
#[test]
fn reset_between_grant_and_effect_discards_the_result() {
    let mut core = cpu(0x4e71, 0x4e71, 0x2000);
    let mut bus = OpenWait {
        granted_seq: None,
        requests: vec![],
        bound: 3,
        release: true,
        posted: false,
        sample_consumed: false,
    };
    assert_eq!(run(&mut core, &mut bus, &Inputs::default(), 3), Stop::Bound);
    assert_eq!(core.now(), 5, "stopped before the effect");
    let asserted = Inputs {
        reset: AsyncIn {
            level: 1,
            edge_id: 1,
            ..AsyncIn::default()
        },
        ..Inputs::default()
    };
    bus.bound = 100;
    assert_eq!(run(&mut core, &mut bus, &asserted, 100), Stop::Dormant);
    assert_eq!(bus.requests.len(), 1, "no cycle after the retired one");
    assert_eq!(core.now(), 6);
    let mut pins = Pins::new();
    core.skip_to(20);
    run(&mut core, &mut pins, &Inputs::default(), 100);
    let reads: Vec<_> = pins.requests.iter().take(4).map(|r| r.addr).collect();
    assert_eq!(reads, [0, 2, 4, 6]);
}

#[test]
fn zero_budget_and_one_step_keep_poll_and_start_separate() {
    let mut core = cpu(0x4e71, 0x4e71, 0x2000);
    let mut bus = Pins::new();
    let initial = core.registers();
    let inputs = Inputs::default();
    let limit = |steps| Limit { until: 4, steps };

    assert_eq!(core.run(&mut bus, &inputs, limit(0)), Stop::Bound);
    assert_eq!(core.registers(), initial);
    assert!(bus.requests.is_empty());
    // Boundary bookkeeping and the pre-cycle poll precede a start on the
    // same edge. The inline result commits in the start's unit.
    for _ in 0..2 {
        assert_eq!(core.run(&mut bus, &inputs, limit(1)), Stop::Bound);
        assert_eq!(core.now(), 0);
        assert!(bus.requests.is_empty());
    }
    assert_eq!(core.run(&mut bus, &inputs, limit(1)), Stop::Bound);
    assert_eq!(core.now(), 4);
    assert_eq!(bus.requests.len(), 1);
    assert_eq!(core.registers().au, initial.au + 2);
}

#[test]
fn folded_starts_preserve_each_step_budget() {
    use top_state::{Stateful, scalar_hash};

    // TAS spans a locked read, idle and write. The following NOPs fetch
    // across more boundaries. Compare the full continuation even at cuts
    // where neither run has issued a bus request yet.
    for budget in 0..32 {
        let (mut play, mut exact) = (cpu(0x4ad0, 0x4e71, 0x201f), cpu(0x4ad0, 0x4e71, 0x201f));
        let (mut got, mut want) = (Pins::new(), Pins::new());
        let inputs = Inputs::default();
        for _ in 0..budget {
            exact.run(
                &mut want,
                &inputs,
                Limit {
                    until: 100,
                    steps: 1,
                },
            );
        }
        play.run(
            &mut got,
            &inputs,
            Limit {
                until: 100,
                steps: budget,
            },
        );
        let hash = |cpu: &M68000| {
            let mut s = M68000::scalar_seed(cpu.registers(), 0);
            cpu.save_scalars(&mut s);
            scalar_hash(*b"MAIN", M68000::CHUNK, &s)
        };
        assert_eq!(hash(&play), hash(&exact), "budget {budget}");
        assert_eq!(got.requests, want.requests, "budget {budget}");
        #[cfg(feature = "fold-coverage")]
        {
            assert_eq!(exact.folded_starts(), 0);
            if budget >= 3 {
                assert!(play.folded_starts() > 0);
            }
        }
    }
}

#[test]
fn inline_success_and_first_edge_match_counted_execution() {
    use top_state::{Stateful, scalar_hash};

    let hash = |cpu: &M68000| {
        let mut s = M68000::scalar_seed(cpu.registers(), 0);
        cpu.save_scalars(&mut s);
        scalar_hash(*b"MAIN", M68000::CHUNK, &s)
    };
    for opcode in [
        0x4e71, // NOP
        0x1030, // MOVE.B (d8,A0,D0.W),D0
        0x20bc, // MOVE.L #imm,(A0)
        0x5279, // ADDQ.W #1,abs.l
        0x4ad0, // TAS (A0)
        0x4cd0, // MOVEM.L (A0),registers
        0x6702, // BEQ.S
        0x4e70, // RESET
    ] {
        for sr in [0x2000, 0x2004] {
            for berr_seq in [None, Some(0), Some(1)] {
                let setup = |pins: &mut BTreeMap<u32, u32>| {
                    pins.insert(0x1004, 0x4e71);
                    pins.insert(0x1006, 0x4e71);
                };
                let (mut play, mut reference) = (cpu(opcode, 0x0001, sr), cpu(opcode, 0x0001, sr));
                let mut got = Pins {
                    berr_seq,
                    ..Pins::new()
                };
                let mut want = TestPins::<false, true> {
                    berr_seq,
                    ..TestPins::new()
                };
                setup(&mut got.words);
                setup(&mut want.words);
                for edge in [1, 4, 5, 9, 17, 41, 98, 129, 160] {
                    let inputs = Inputs::default();
                    assert_eq!(
                        run(&mut play, &mut got, &inputs, edge),
                        run(&mut reference, &mut want, &inputs, edge)
                    );
                    assert_eq!(
                        got.requests, want.requests,
                        "{opcode:04x} {sr:04x} {berr_seq:?} at {edge}"
                    );
                    assert_eq!(
                        hash(&play),
                        hash(&reference),
                        "{opcode:04x} {sr:04x} {berr_seq:?} at {edge}"
                    );
                }
                #[cfg(feature = "fold-coverage")]
                {
                    assert_eq!(reference.completion_coverage().plain_done, 0);
                    assert_eq!(reference.completion_coverage().first_edges, 0);
                    assert!(play.completion_coverage().requests > 0);
                    if berr_seq.is_none() {
                        assert!(play.completion_coverage().plain_done > 0);
                        assert!(play.completion_coverage().first_edges > 0);
                    }
                }
            }
        }
    }
}

#[test]
fn completed_fetch_leaves_the_sample_at_the_new_bound_pending() {
    use top_state::{Stateful, scalar_hash};

    let (mut play, mut exact) = (cpu(0x4e71, 0x4e71, 0x2700), cpu(0x4e71, 0x4e71, 0x2700));
    let pins = || Pins {
        sample_at_end: true,
        ..Pins::new()
    };
    let (mut got, mut want) = (pins(), pins());
    let limit = Limit {
        until: 100,
        steps: 100,
    };
    let mut inputs = Inputs::default();
    for cut in [0, 4, 8] {
        // First call tightens the live bound to the returned sample edge.
        // On re-entry, the sample sees the new IPL. Restore its saved state
        // into a fresh CPU so a hidden continuation cannot carry the receipt.
        got.until = u64::MAX;
        want.until = u64::MAX;
        inputs.ipl.level ^= 1;
        assert_eq!(play.run(&mut got, &inputs, limit), Stop::Bound);
        for _ in 0..limit.steps {
            exact.run(&mut want, &inputs, Limit { steps: 1, ..limit });
        }
        let save = |cpu: &M68000| {
            let mut s = M68000::scalar_seed(cpu.registers(), 0);
            cpu.save_scalars(&mut s);
            s
        };
        assert_eq!(got.requests, want.requests);
        assert_eq!(play.now(), cut + 4);
        assert_eq!(play.registers().au, got.requests.last().unwrap().addr);
        let state = save(&play);
        assert_eq!(
            scalar_hash(*b"MAIN", M68000::CHUNK, &state),
            scalar_hash(*b"MAIN", M68000::CHUNK, &save(&exact))
        );
        play = cpu(0x4e71, 0x4e71, 0x2000);
        play.load_scalars(&state);
    }
}

#[test]
fn held_capture_preempts_the_fetch_after_the_reset_pulse() {
    let mut cpu = cpu(0x4e70, 0x4e71, 0x2700);
    let mut pins = Pins::new();
    run(&mut cpu, &mut pins, &Inputs::default(), 3);
    let held = Inputs {
        reset: AsyncIn {
            level: 1,
            since: 3,
            edge_id: 1,
            released: None,
        },
        ..Inputs::default()
    };
    #[cfg(feature = "fold-coverage")]
    let before = cpu.folded_starts();
    assert_eq!(run(&mut cpu, &mut pins, &held, 140), Stop::Dormant);
    assert_eq!(cpu.now(), 128);
    assert_eq!(
        pins.requests
            .iter()
            .map(|req| (req.kind, req.data))
            .collect::<Vec<_>>(),
        [(CycleKind::Pin, 1), (CycleKind::Pin, 0)]
    );
    #[cfg(feature = "fold-coverage")]
    assert_eq!(
        cpu.folded_starts(),
        before,
        "pending capture uses the phase machine"
    );
}

#[test]
fn before_probe_can_stop_a_prepared_fetch() {
    let mut cpu = cpu(0x4e71, 0x4e71, 0x2700);
    let mut pins = TestPins::<true>::new();
    let inputs = Inputs::default();
    assert_eq!(run(&mut cpu, &mut pins, &inputs, 4), Stop::Bound);
    assert!(pins.requests.is_empty());
    assert_eq!(cpu.now(), 0);
    pins.until = u64::MAX;
    assert_eq!(run(&mut cpu, &mut pins, &inputs, 4), Stop::Bound);
    assert_eq!(pins.requests.len(), 1);
    assert_eq!(cpu.registers().au, 0x1006);
}

#[test]
fn decode_tracks_redirect_and_shift_across_before_stops() {
    // BRA.S +4 discards the queued NOP. The target replaces IRC, then
    // moves to IR on the next fetch. Each Before stops once before issue.
    let mut cpu = cpu(0x6004, 0x4e71, 0x2700);
    let mut pins = TestPins::<true>::new();
    pins.words.insert(0x1006, 0x7001);
    pins.decode = Some(vec![]);
    for _ in 0..3 {
        pins.until = u64::MAX;
        run(&mut cpu, &mut pins, &Inputs::default(), 40);
    }
    let events = pins.decode.unwrap();
    assert_eq!(
        pins.requests.iter().map(|req| req.addr).collect::<Vec<_>>(),
        [0x1006, 0x1008]
    );
    assert_eq!(
        events[0],
        DecodeEvent::M68kWord {
            address: 0x1000,
            word: 0x6004
        }
    );
    assert!(events.contains(&DecodeEvent::M68kWord {
        address: 0x1002,
        word: 0x4e71
    }));
    assert!(events.contains(&DecodeEvent::M68kWord {
        address: 0x1006,
        word: 0x7001
    }));
}
