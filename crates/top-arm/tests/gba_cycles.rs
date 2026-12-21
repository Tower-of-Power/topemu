// SPDX-License-Identifier: MPL-2.0
//! Independent cycle traces from GBA-1 through GBA-7. The synthetic bus
//! imposes waits and DMA occupancy without requiring a board or BIOS.

use std::collections::BTreeMap;

use top_arm::State;
use top_arm::gba::{GbaConfig, GbaCpu, GbaInputs, GbaState};
use top_bus::arm::{ArmCycleKind, ArmEndian, ArmInternalWork, extract_read};
use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, MasterId,
    ProbeEvent, Received, SampleAt, Size, Stop, Timing,
};
use top_state::{Pod, Put, Stateful};
use top_time::DomainId;

const CPU: MasterId = 1;
const DMA: MasterId = 2;
const CONFIG: GbaConfig = GbaConfig {
    master: CPU,
    domain: DomainId::Gb,
};
const FETCH: CycleKind = CycleKind::Fetch;
const READ: CycleKind = CycleKind::Read;
const WRITE: CycleKind = CycleKind::Write;
const N: ArmCycleKind = ArmCycleKind::NonSequential;
const S: ArmCycleKind = ArmCycleKind::Sequential;

#[derive(Clone, Debug)]
struct Rig<const OBSERVED: bool> {
    mem: BTreeMap<u32, u32>,
    transfers: Vec<(CycleReq, ArmCycleKind, u64)>,
    internal: Vec<(MasterId, u64, ArmInternalWork)>,
    probes: Vec<ProbeEvent>,
    retired: Vec<u64>,
    bound: u64,
    next_edge: u64,
    pending: Option<(CycleReq, Timing)>,
    posted: Option<CycleReq>,
    postings_left: u8,
    polls_left: u8,
    split: bool,
    lock: bool,
    dma_window: Option<(u64, u64)>,
    dma_written: bool,
}

impl<const O: bool> Default for Rig<O> {
    fn default() -> Self {
        Self {
            mem: BTreeMap::new(),
            transfers: Vec::new(),
            internal: Vec::new(),
            probes: Vec::new(),
            retired: Vec::new(),
            bound: u64::MAX,
            next_edge: 0,
            pending: None,
            posted: None,
            postings_left: 0,
            polls_left: 0,
            split: false,
            lock: false,
            dma_window: None,
            dma_written: false,
        }
    }
}

impl<const O: bool> Rig<O> {
    fn synthetic_dma(&mut self, edge: u64) -> u64 {
        if let Some((start, end)) = self.dma_window {
            if (start..end).contains(&edge) && !self.lock {
                if !self.dma_written {
                    let req = CycleReq {
                        master: DMA,
                        addr: 0x200,
                        size: Size::Long,
                        data: 0xd00d,
                        kind: WRITE,
                        ..CycleReq::default()
                    };
                    self.dma_written = true;
                    self.mem.insert(req.addr, req.data);
                    self.transfers.push((req, N, edge));
                }
                return end;
            }
        }
        edge
    }

    fn complete(&mut self, req: CycleReq, grant: u64, effect: u64) -> Cycle {
        let nominal = req.arm_meta().unwrap().cycle;
        let effective = if grant > req.request.edge { N } else { nominal };
        self.transfers.push((req, effective, grant));
        let aligned = req.addr & !3;
        let word = self.mem.get(&aligned).copied().unwrap_or_default();
        let data = if req.kind.is_write() {
            let lanes = req.lanes(ArmEndian::Little);
            let bus = top_bus::arm::bus_write_word(req.size, req.data);
            self.mem
                .insert(aligned, top_bus::arm::merge_lanes(word, bus, lanes));
            req.data
        } else {
            extract_read(word, req.size, req.addr, ArmEndian::Little)
        };
        match req.kind {
            CycleKind::RmwRead => {
                assert!(!self.lock);
                self.lock = true;
            }
            CycleKind::RmwWrite => {
                assert!(self.lock);
                self.lock = false;
            }
            _ => {}
        }
        self.next_edge = effect + 1;
        Cycle {
            grant,
            effect,
            end: self.next_edge,
            data,
            sample: SampleAt::None,
            status: CycleStatus::Ok,
        }
    }

    fn trace(&self) -> Vec<(CycleKind, u32, ArmCycleKind, ArmCycleKind)> {
        self.transfers
            .iter()
            .map(|(req, resolved, _)| {
                (req.kind, req.addr, req.arm_meta().unwrap().cycle, *resolved)
            })
            .collect()
    }
}

impl<const O: bool> Bus for Rig<O> {
    const OBSERVED: bool = O;

    fn cycle(&mut self, req: &CycleReq) -> Access {
        assert!(self.pending.is_none());
        if let Some(prev) = self.posted {
            assert_eq!(prev, *req);
        }
        let grant = self.synthetic_dma(req.request.edge);
        if self.postings_left > 0 || grant >= self.bound {
            self.postings_left = self.postings_left.saturating_sub(1);
            self.posted = Some(*req);
            return Access::Posted;
        }
        self.posted = None;
        if self.split {
            let timing = Timing {
                grant,
                sample: SampleAt::None,
                effect: Some(grant + 2),
                end: Some(grant + 3),
            };
            self.pending = Some((*req, timing));
            Access::Granted(timing)
        } else {
            Access::Done(self.complete(*req, grant, grant))
        }
    }

    fn finish(&mut self, master: MasterId, seq: u32) -> Finish {
        let (req, timing) = self.pending.unwrap();
        assert_eq!((req.master, req.seq), (master, seq));
        let effect = timing.effect.unwrap();
        if self.polls_left > 0 || effect >= self.bound {
            self.polls_left = self.polls_left.saturating_sub(1);
            return Finish::Pending;
        }
        self.pending = None;
        Finish::Done(self.complete(req, timing.grant, effect))
    }

    fn abandon(&mut self, _: MasterId, at: u64) -> u64 {
        at
    }
    fn dismiss(&mut self, _: MasterId, _: u64) {}
    fn granted(&self, _: MasterId, _: u32) -> bool {
        self.pending.is_some()
    }
    fn until(&self) -> u64 {
        self.bound
    }
    fn charge(&mut self, nominal: u16) -> u32 {
        self.synthetic_dma(self.next_edge);
        self.next_edge += u64::from(nominal);
        u32::from(nominal)
    }
    fn arm_internal(&mut self, master: MasterId, edge: u64, work: ArmInternalWork) {
        self.internal.push((master, edge, work));
    }
    fn instruction_retired(&mut self, at: u64) {
        self.retired.push(at);
    }
    fn probe(&mut self, event: &ProbeEvent) {
        self.probes.push(*event);
    }
}

fn run<const O: bool>(
    cpu: &mut GbaCpu,
    bus: &mut Rig<O>,
    until: u64,
    steps: u32,
    irq: Received,
) -> Stop {
    bus.bound = until;
    cpu.run(bus, &GbaInputs { irq }, Limit { until, steps })
}

fn initial(thumb: bool) -> State {
    let mut regs = State::reset();
    regs.cpsr = if thumb { 0x7f } else { 0x5f };
    regs.slot = 0;
    regs
}

#[test]
fn fetch_history_and_t_form() {
    let mut regs = initial(false);
    regs.r[1] = 0x100;
    let mut cpu = GbaCpu::boot(CONFIG, 0, 0, regs);
    let mut bus = Rig::<true> {
        mem: [(0, 0xe3a0_0001), (4, 0xe481_0004), (8, 0xe1a0_2000)].into(),
        ..Rig::default()
    };
    assert_eq!(
        run(&mut cpu, &mut bus, 6, 32, Received::default()),
        Stop::Bound
    );
    assert_eq!(
        bus.trace(),
        [
            (FETCH, 0, N, N),
            (FETCH, 4, S, S),
            (FETCH, 8, S, S),
            (FETCH, 12, S, S),
            (WRITE, 0x100, N, N),
            (FETCH, 16, N, N),
        ]
    );
    assert_eq!(
        (bus.mem[&0x100], cpu.snapshot().architecture.r[1]),
        (1, 0x104)
    );

    let mut regs = State::reset();
    regs.r[1] = 0x100;
    regs.pipe[0] = 0xe4b1_0004; // LDRT r0,[r1],#4
    regs.r[15] = 8;
    let mut cpu = GbaCpu::from_prefetched(CONFIG, 0, regs, true);
    let mut bus = Rig::<true> {
        mem: [(0x100, 0x6162_6364)].into(),
        ..Rig::default()
    };
    run(&mut cpu, &mut bus, 3, 32, Received::default());
    assert!(bus.transfers[0].0.arm_meta().unwrap().privileged);
    assert!(!bus.transfers[1].0.arm_meta().unwrap().privileged);
    assert_eq!(cpu.snapshot().architecture.r[0], 0x6162_6364);
}

#[test]
fn thumb_odd_signed_halfword_reads_the_odd_byte() {
    let mut regs = initial(true);
    regs.r[1] = 0x100;
    regs.r[2] = 1;
    let mut cpu = GbaCpu::boot(CONFIG, 0, 0, regs);
    let mut bus = Rig::<true> {
        mem: [(0, 0x5e88), (0x100, 0x0000_8034)].into(),
        ..Rig::default()
    };
    run(&mut cpu, &mut bus, 5, 32, Received::default());
    let req = bus.transfers[3].0;
    assert_eq!((req.kind, req.addr, req.size), (READ, 0x101, Size::Byte));
    assert_eq!(cpu.snapshot().architecture.r[0], 0xffff_ff80);
    assert_eq!(bus.internal.len(), 1);
}

#[test]
fn multiply_timing_and_carry_use_the_original_operands() {
    for (rd, rm, clocks, carry) in [(1, 0x8000_0000, 1, false), (0x8000_0000, 1, 4, true)] {
        let mut regs = initial(true);
        regs.cpsr |= 1 << 28;
        regs.r[0] = rd;
        regs.r[1] = rm;
        let mut cpu = GbaCpu::boot(CONFIG, 0, 0, regs);
        let mut bus = Rig::<true> {
            mem: [(0, 0x4348)].into(),
            ..Rig::default()
        };
        run(&mut cpu, &mut bus, 3 + clocks, 32, Received::default());
        let state = cpu.snapshot().architecture;
        assert_eq!(state.r[0], 0x8000_0000);
        assert_eq!(state.cpsr >> 28, 0b1001 | (u32::from(carry) << 1));
        assert_eq!(bus.internal.len() as u64, clocks);
    }
    let mut regs = initial(false);
    regs.r[1] = 1;
    regs.r[2] = 0x8000_0000;
    regs.cpsr |= 1 << 28;
    let mut cpu = GbaCpu::boot(CONFIG, 0, 0, regs);
    let mut bus = Rig::<true> {
        mem: [(0, 0xe010_0291)].into(),
        ..Rig::default()
    };
    run(&mut cpu, &mut bus, 7, 32, Received::default());
    assert_eq!(cpu.snapshot().architecture.cpsr >> 28, 0b1011);
    assert_eq!(bus.internal.len(), 4);
}

#[derive(Default)]
struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn restore(cpu: &GbaCpu) -> GbaCpu {
    let mut bytes = Bytes::default();
    let mut scalars = cpu.save_state();
    scalars.put(&mut bytes);
    scalars.get(&mut bytes.0.as_slice()).unwrap();
    let mut out = GbaCpu::new(CONFIG, 0);
    out.restore_state(&scalars).unwrap();
    assert_eq!(*cpu, out);
    out
}

fn digest(cpu: &GbaCpu) -> u64 {
    top_state::scalar_hash([0; 4], GbaCpu::CHUNK, &cpu.save_state())
}

#[test]
fn split_and_resume_at_each_block_and_refill_phase() {
    let mut regs = initial(false);
    regs.r[0] = 0x100;
    regs.r[1..4].copy_from_slice(&[0x11, 0x22, 0x33]);
    let init = GbaCpu::boot(CONFIG, 0, 0, regs);
    let rig = Rig::<true> {
        mem: [(0, 0xe8a0_000e), (4, 0xeaff_fffe)].into(),
        split: true,
        postings_left: 3,
        polls_left: 3,
        dma_window: Some((12, 14)),
        ..Rig::default()
    };
    let mut fast = init.clone();
    let mut baseline = rig.clone();
    while run(&mut fast, &mut baseline, 24, 100, Received::default()) == Stop::Blocked {}
    let mut cut = init;
    let mut sliced = rig;
    for _ in 0..48 {
        let result = run(&mut cut, &mut sliced, 24, 1, Received::default());
        cut = restore(&cut);
        sliced = sliced.clone();
        if result == Stop::Bound && cut.now() >= 24 {
            break;
        }
    }
    assert_eq!(digest(&cut), digest(&fast));
    assert_eq!(sliced.transfers, baseline.transfers);
    assert_eq!(sliced.probes, baseline.probes);
    assert_eq!(sliced.retired, baseline.retired);
    let writes: Vec<_> = sliced
        .transfers
        .iter()
        .filter(|(req, _, _)| req.kind == WRITE)
        .map(|(req, effective, _)| (req.master, req.addr, req.data, *effective))
        .collect();
    assert_eq!(
        writes,
        [
            (CPU, 0x100, 0x11, N),
            (DMA, 0x200, 0xd00d, N),
            (CPU, 0x104, 0x22, N),
            (CPU, 0x108, 0x33, S),
        ]
    );
    assert_eq!(cut.snapshot().architecture.r[0], 0x10c);
}

#[test]
fn swp_lock_excludes_dma_until_the_internal_clock() {
    let mut regs = initial(false);
    regs.r[1] = 0x101;
    regs.r[2] = 0xdead_beef;
    let mut cpu = GbaCpu::boot(CONFIG, 0, 0, regs);
    let mut bus = Rig::<true> {
        mem: [(0, 0xe101_0092), (0x100, 0x1122_3344)].into(),
        dma_window: Some((4, 8)),
        ..Rig::default()
    };
    run(&mut cpu, &mut bus, 4, 32, Received::default());
    assert!(bus.lock);
    cpu = restore(&cpu);
    run(&mut cpu, &mut bus, 6, 32, Received::default());
    assert!(!bus.lock);
    assert_eq!(cpu.snapshot().architecture.r[0], 0x4411_2233);
    assert_eq!(bus.mem[&0x100], 0xdead_beef);
    assert_eq!(bus.internal[0].1, 5);
    assert_eq!(bus.transfers[3].0.kind, CycleKind::RmwRead);
    assert_eq!(bus.transfers[4].0.kind, CycleKind::RmwWrite);
    assert_eq!(bus.transfers[5].0.master, DMA);
}

#[test]
fn irq_inherits_load_fetch_class_and_returns_to_both_states() {
    for thumb in [false, true] {
        let mut regs = initial(thumb);
        regs.r[1] = 0x100;
        regs.r[15] = if thumb { 0x44 } else { 0x48 };
        regs.pipe[0] = if thumb { 0x6808 } else { 0xe591_0000 };
        let mut cpu = GbaCpu::from_prefetched(CONFIG, 0, regs, true);
        let mut bus = Rig::<true> {
            mem: [(0x18, 0xe25e_f004), (0x100, 41)].into(),
            split: true,
            dma_window: Some((3, 5)),
            ..Rig::default()
        };
        let line = Received {
            level: 1,
            since: 4,
            edge_id: 1,
        };
        assert_eq!(run(&mut cpu, &mut bus, 8, 32, line), Stop::Bound);
        assert_eq!(cpu.snapshot().architecture.r[0], 0);
        cpu = restore(&cpu);
        run(&mut cpu, &mut bus, 18, 32, line);
        let lr = if thumb { 0x46 } else { 0x48 };
        let entered = cpu.snapshot().architecture;
        assert_eq!((entered.r[14], entered.cpsr & 0x3f), (lr, 0x12));
        assert_eq!(entered.spsr[3], regs.cpsr);
        assert_eq!(entered.r[0], 41);
        let discarded = bus.transfers[3].0;
        assert_eq!(discarded.arm_meta().unwrap().cycle, N);
        assert_eq!(discarded.size, if thumb { Size::Word } else { Size::Long });
        assert_eq!(bus.transfers[4].0.addr, 0x18);
        let line = Received {
            level: 0,
            since: 18,
            edge_id: 1,
        };
        run(&mut cpu, &mut bus, 27, 32, line);
        let state = cpu.snapshot();
        assert_eq!(state.architecture.cpsr, regs.cpsr);
        assert_eq!(state.execute_address, if thumb { 0x42 } else { 0x44 });
    }
}

#[test]
fn msr_masks_are_sampled_at_the_preceding_start() {
    for enable in [false, true] {
        let mut regs = initial(false);
        if enable {
            regs.cpsr |= 0x80;
        }
        regs.r[15] = 8;
        regs.pipe[0] = if enable { 0xe321_f01f } else { 0xe321_f09f };
        regs.pipe[1] = 0xe3a0_002a;
        let mut cpu = GbaCpu::from_prefetched(CONFIG, 0, regs, true);
        let mut bus = Rig::<true>::default();
        let irq = Received {
            level: 1,
            since: 1,
            edge_id: 1,
        };
        run(&mut cpu, &mut bus, 5, 32, irq);
        let state = cpu.snapshot().architecture;
        assert_eq!(state.r[0], if enable { 42 } else { 0 });
        assert_eq!(state.cpsr & 0x1f, 0x12);
        assert_eq!(state.r[14], if enable { 12 } else { 8 });
    }
}

#[test]
fn observation_is_passive_and_reports_cpu_logical_addresses() {
    let mut regs = initial(false);
    regs.r[15] = 8;
    regs.pipe[0] = 0xe591_0000;
    regs.r[1] = 0x103;
    let mut cpu = GbaCpu::from_prefetched(CONFIG, 0, regs, true);
    let mut plain = cpu.clone();
    let mut quiet = Rig::<false> {
        mem: [(0x100, 0x1122_3344)].into(),
        split: true,
        ..Rig::default()
    };
    let mut observed = Rig::<true> {
        mem: quiet.mem.clone(),
        split: true,
        ..Rig::default()
    };
    for _ in 0..7 {
        let before: GbaState = cpu.save_state();
        let _ = cpu.snapshot();
        assert_eq!(before, cpu.save_state());
        run(&mut cpu, &mut observed, 7, 1, Received::default());
        run(&mut plain, &mut quiet, 7, 1, Received::default());
        assert_eq!(digest(&cpu), digest(&plain));
    }
    assert_eq!(cpu.snapshot().architecture.r[0], 0x2233_4411);
    assert!(observed.probes.iter().any(|e| matches!(
        e,
        ProbeEvent::After {
            master: CPU,
            addr: 0x103,
            kind: READ,
            pc: Some(0),
            data: 0x1122_3344,
            ..
        }
    )));
    assert!(quiet.probes.is_empty());
}

#[test]
fn arm_shift_reads_pc_as_rs_early_and_as_rm_late() {
    let mut regs = initial(false);
    regs.r[15] = 8;
    regs.pipe[0] = 0xe1a0_0f1f; // MOV r0,pc,LSL pc
    let mut cpu = GbaCpu::from_prefetched(CONFIG, 0, regs, true);
    let mut bus = Rig::<true>::default();
    run(&mut cpu, &mut bus, 1, 32, Received::default());
    assert_eq!(cpu.snapshot().architecture.r[0], 0);
    cpu = restore(&cpu);
    run(&mut cpu, &mut bus, 2, 32, Received::default());
    assert_eq!(cpu.snapshot().architecture.r[0], 0xc00);
    assert_eq!(bus.internal[0].2.next_addr(), 12);
}

#[test]
fn empty_thumb_pop_keeps_raw_pc_and_writes_sp_after_refill() {
    let mut regs = initial(true);
    regs.r[13] = 0x200;
    regs.r[15] = 4;
    regs.pipe[0] = 0xbc00;
    let mut cpu = GbaCpu::from_prefetched(CONFIG, 0, regs, true);
    let mut bus = Rig::<true> {
        mem: [(0x200, 0x105)].into(),
        ..Rig::default()
    };
    run(&mut cpu, &mut bus, 3, 32, Received::default());
    assert_eq!(cpu.snapshot().architecture.r[13], 0x200);
    cpu = restore(&cpu);
    run(&mut cpu, &mut bus, 4, 32, Received::default());
    let state = cpu.snapshot().architecture;
    assert_eq!((state.r[13], state.r[15]), (0x240, 0x109));
    assert!(bus.internal.is_empty());
    assert_eq!(
        bus.trace(),
        [
            (FETCH, 4, S, S),
            (READ, 0x200, N, N),
            (FETCH, 0x104, N, N),
            (FETCH, 0x106, S, S)
        ]
    );
}
