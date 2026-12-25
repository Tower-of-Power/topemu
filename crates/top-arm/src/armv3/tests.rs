// SPDX-License-Identifier: MPL-2.0
//! Synthetic ARM60 witnesses. Instruction words are assembled from the `ARMv3`
//! formats in the module header. The buses model both inline and split receipts.

extern crate alloc;

use self::alloc::{collections::BTreeMap, vec, vec::Vec};
use ::core::num::NonZeroU64;
use top_bus::{
    Access, AsyncIn, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, MasterId, ProbeEvent,
    Received, SampleAt, Stop, Timing,
};
use top_state::{Form, MachineIdentity, Pod, Put, Scratch, Slot, Synced};

use super::core::{C, F, I, N, V, Z};
use super::{
    Arm60, Arm60Config, Arm60Inputs, Arm60Mode, Arm60State, Arm60Width, Armv3Class, arm60_lanes,
    booth_multiply_cycles, class_of,
};
use crate::{Bus, Cycle, Dir, Kind, Lines, Size};

const PC: u32 = 0x100;
const DATA: u32 = 0x800;
const NOP: u32 = 0xE1A0_0000;
const BE: Arm60Config = Arm60Config::tdo_retail(4);

fn seeded(op: u32, config: Arm60Config) -> Arm60 {
    let mut cpu = Arm60::new(config);
    assert!(cpu.seed_pipeline(PC + 8, [op, NOP]));
    cpu.s.r[0] = DATA;
    cpu
}

#[derive(Clone, Default)]
struct Memory {
    bytes: BTreeMap<u32, u8>,
    trace: Vec<(Cycle, u32)>,
    fault: Option<(u32, Dir)>,
    bwacc: bool,
}
impl Memory {
    fn word(&mut self, addr: u32, word: u32) {
        for (index, byte) in word.to_be_bytes().into_iter().enumerate() {
            self.bytes.insert(addr + index as u32, byte);
        }
    }

    fn access(&mut self, cycle: Cycle, value: u32) -> (u32, bool) {
        self.trace.push((cycle, value));
        if cycle.kind == Kind::I {
            return (0, false);
        }
        let addr = cycle.address;
        if self.fault == Some((addr, cycle.dir))
            || (self.bwacc && !cycle.fetch && cycle.size == Size::Word && addr & 3 != 0)
        {
            return (0, true);
        }
        let mut read = |addr| *self.bytes.entry(addr).or_default();
        match (cycle.dir, cycle.size) {
            (Dir::Read, Size::Byte) => (u32::from(read(addr)), false),
            (Dir::Read, _) => (
                u32::from_be_bytes(::core::array::from_fn(|i| read((addr & !3) + i as u32))),
                false,
            ),
            (Dir::Write, Size::Byte) => {
                self.bytes.insert(addr, value as u8);
                (0, false)
            }
            (Dir::Write, _) => {
                self.word(addr & !3, value);
                (0, false)
            }
        }
    }

    fn kinds(&self) -> Vec<Kind> {
        self.trace.iter().map(|(cycle, _)| cycle.kind).collect()
    }
}
impl Bus for Memory {
    fn cycle(&mut self, cycle: Cycle, value: u32) -> u32 {
        self.access(cycle, value).0
    }
    fn cycle_checked(&mut self, cycle: Cycle, value: u32) -> (u32, bool) {
        self.access(cycle, value)
    }
}

#[test]
fn decode_and_cycle_shapes() {
    use Armv3Class as Class;
    use Kind::{I as Internal, N as Nonseq, S as Seq};
    let cases: &[(u32, Class, &[Kind])] = &[
        (NOP, Class::DpReg, &[Seq]),
        (0xE1A0_1110, Class::DpReg, &[Internal, Seq]),
        (0xE280_1007, Class::DpImm, &[Seq]),
        (0xE10F_1000, Class::Mrs, &[Seq]),
        (0xE128_F001, Class::MsrReg, &[Seq]),
        (0xE328_F001, Class::MsrImm, &[Seq]),
        (0xE002_0190, Class::Mul, &[Seq, Internal]),
        (0xE100_1092, Class::Swp, &[Seq, Nonseq, Nonseq, Internal]),
        (0xE1D0_10B0, Class::Undefined, &[Seq, Nonseq, Seq]),
        (0xE590_1000, Class::Single, &[Seq, Nonseq, Internal]),
        (0xE580_1000, Class::Single, &[Nonseq, Nonseq]),
        (0xE8B0_0006, Class::Block, &[Seq, Nonseq, Seq, Internal]),
        (0xE8A0_0006, Class::Block, &[Nonseq, Nonseq, Seq]),
        (0xEB00_0000, Class::Branch, &[Seq, Nonseq, Seq]),
        (0xEF00_0000, Class::Swi, &[Seq, Nonseq, Seq]),
        (0xF000_0000, Class::DpReg, &[Seq]),
        (0xE600_0010, Class::Undefined, &[Seq, Nonseq, Seq]),
        (0xEE00_0010, Class::Coprocessor, &[Seq, Nonseq, Seq]),
    ];
    for &(op, class, expected) in cases {
        let mut cpu = seeded(op, BE);
        let mut mem = Memory::default();
        assert_eq!(class_of(op), class, "{op:08x}");
        cpu.step_bus(&mut mem, Lines::default());
        assert_eq!(mem.kinds(), expected, "{op:08x}");
    }

    for op in [
        0xE12F_FF10,
        0xE190_10B0,
        0xE180_10B0,
        0xE190_10D0,
        0xE190_10F0,
        0xE082_0190,
        0xE0A2_0190,
        0xE0C2_0190,
        0xE0E2_0190,
        0xED90_0000,
        0xED80_0000,
        0xEE00_0000,
        0xEE00_0010,
        0xEE10_0010,
        0xE100_1000,
        0xE128_0001,
        0xE328_0001,
    ] {
        let mut cpu = seeded(
            op,
            Arm60Config {
                undef_handshake_i: true,
                ..BE
            },
        );
        let mut mem = Memory::default();
        cpu.step_bus(&mut mem, Lines::default());
        assert_eq!(cpu.mode(), Arm60Mode::Und32, "{op:08x}");
        assert_eq!(cpu.state().r[14], PC + 4);
        assert_eq!(mem.kinds(), [Seq, Internal, Nonseq, Seq]);
    }
}

#[test]
fn booth_boundaries_flags_and_register_overlap() {
    for clocks in 1..=16 {
        let lo = if clocks == 1 {
            0
        } else {
            1 << (2 * clocks - 3)
        };
        let hi = if clocks == 16 {
            u32::MAX
        } else {
            (1 << (2 * clocks - 1)) - 1
        };
        for multiplier in [lo, hi] {
            assert_eq!(booth_multiply_cycles(multiplier), clocks);
            for accumulate in [false, true] {
                for overlap in [false, true] {
                    let rd = if overlap { 2 } else { 4 };
                    let op = 0xE010_3192 | (u32::from(accumulate) << 21) | (rd << 16);
                    let mut cpu = seeded(op, BE);
                    cpu.s.r[1] = multiplier;
                    cpu.s.r[2] = 3;
                    cpu.s.r[3] = 0x8000_0000;
                    cpu.s.cpsr |= C | V;
                    let mut mem = Memory::default();
                    cpu.step_bus(&mut mem, Lines::default());
                    let product = if overlap {
                        0
                    } else {
                        multiplier.wrapping_mul(3)
                    };
                    let expected = product.wrapping_add(u32::from(accumulate) * 0x8000_0000);
                    assert_eq!(cpu.s.r[rd as usize], expected);
                    assert_eq!(
                        cpu.s.cpsr & (N | Z | C | V),
                        (expected & N) | (u32::from(expected == 0) * Z) | C | V
                    );
                    assert_eq!(mem.trace.len(), 1 + clocks as usize);
                    assert!(
                        mem.trace[1..]
                            .iter()
                            .all(|(cycle, _)| cycle.kind == Kind::I)
                    );
                }
            }
        }
    }
}

#[test]
fn big_endian_lane_rotation_and_bwacc() {
    let slow = 0x0310_0000;
    for offset in 0..4 {
        let mut cpu = seeded(0xE5D0_1000, BE);
        cpu.s.r[0] = slow + offset;
        let mut mem = Memory::default();
        mem.word(slow, 0x0000_00AB);
        cpu.step_bus(&mut mem, Lines::default());
        assert_eq!(
            arm60_lanes(Arm60Width::Byte, slow + offset, BE.pins),
            8 >> offset
        );
        assert_eq!(cpu.s.r[1], if offset == 3 { 0xAB } else { 0 });
    }
    for op in [0xE590_1000, 0xE100_1092] {
        for bwacc in [false, true] {
            let mut cpu = seeded(op, BE);
            cpu.s.r[0] = DATA + 1;
            cpu.s.r[1] = 99;
            let mut mem = Memory {
                bwacc,
                ..Memory::default()
            };
            mem.word(DATA, 0x1122_3344);
            cpu.step_bus(&mut mem, Lines::default());
            assert_eq!(mem.trace[1].0.address, DATA + 1);
            assert_eq!(cpu.s.r[1], if bwacc { 99 } else { 0x4411_2233 });
            if bwacc {
                assert_eq!(cpu.mode(), Arm60Mode::Abt32);
            } else if class_of(op) == Armv3Class::Swp {
                assert!(mem.trace[1].0.lock && mem.trace[2].0.lock);
            }
        }
    }
}

#[test]
fn data_abort_writeback_restart_and_swap_lock() {
    for late_abort in [false, true] {
        let mut config = BE;
        config.pins.late_abort = late_abort;
        for (op, dir) in [(0xE490_1004, Dir::Read), (0xE480_1004, Dir::Write)] {
            let mut cpu = seeded(op, config);
            cpu.s.r[1] = 99;
            let mut mem = Memory {
                fault: Some((DATA, dir)),
                ..Memory::default()
            };
            cpu.step_bus(&mut mem, Lines::default());
            assert_eq!(cpu.s.r[0], DATA + u32::from(late_abort) * 4);
            assert_eq!(cpu.s.r[1], 99);
            assert_eq!(cpu.mode(), Arm60Mode::Abt32);
            assert_eq!(cpu.s.r[14], PC + 8);
        }
        for (op, dir) in [(0xE8B0_8007, Dir::Read), (0xE8A0_8007, Dir::Write)] {
            let mut cpu = seeded(op, config);
            cpu.s.r[1] = 99;
            cpu.s.r[2] = 101;
            let mut mem = Memory {
                fault: Some((DATA + 4, dir)),
                ..Memory::default()
            };
            mem.word(DATA, 12);
            mem.word(DATA + 8, 24);
            cpu.step_bus(&mut mem, Lines::default());
            assert_eq!(cpu.s.r[0], DATA + 16);
            assert_eq!(cpu.s.r[1..3], [99, 101]);
            assert_eq!(cpu.s.r[15], 0x18);
            let beats = &mem.trace[1..5];
            assert_eq!(
                beats.iter().map(|(c, _)| c.address).collect::<Vec<_>>(),
                [DATA, DATA + 4, DATA + 8, DATA + 12]
            );
            if dir == Dir::Write {
                assert_eq!(beats[0].1, DATA);
                assert_eq!(beats[3].1, PC + 12);
            }
        }
        for dir in [Dir::Read, Dir::Write] {
            let mut cpu = seeded(0xE100_1092, config);
            cpu.s.r[1] = 99;
            let mut mem = Memory {
                fault: Some((DATA, dir)),
                ..Memory::default()
            };
            cpu.step_bus(&mut mem, Lines::default());
            assert_eq!(cpu.s.r[1], 99);
            assert_eq!(
                mem.trace.iter().filter(|(cycle, _)| cycle.lock).count(),
                if dir == Dir::Read { 1 } else { 2 }
            );
        }
    }
}

#[test]
fn block_uses_user_bank_and_preserves_address_low_bits() {
    let mut cpu = seeded(0xE8E0_6001, BE);
    cpu.s.r[0] = DATA + 1;
    cpu.s.bank[0] = [0x13, 0x14];
    let mut mem = Memory::default();
    cpu.step_bus(&mut mem, Lines::default());
    assert_eq!(mem.trace[1].0.address, DATA + 1);
    assert_eq!(mem.trace[2].1, 0x13);
    assert_eq!(mem.trace[3].1, 0x14);

    let mut cpu = seeded(0xE8A1_0003, BE);
    cpu.s.r[1] = DATA + 2;
    cpu.step_bus(&mut mem, Lines::default());
    assert_eq!(mem.trace.last().unwrap().1, DATA + 10);

    let mut cpu = seeded(0xE8B0_0000, BE);
    mem.word(DATA, 0x200);
    cpu.step_bus(&mut mem, Lines::default());
    assert_eq!(cpu.s.r[0], DATA + 64);
    assert_eq!(cpu.s.r[15], 0x208);
}

#[test]
fn prefetch_abort_is_a_pipeline_tag() {
    for branch in [false, true] {
        let mut cpu = seeded(NOP, BE);
        cpu.s.pipe[1] = if branch { 0xEA00_003D } else { NOP };
        let mut mem = Memory {
            fault: Some((PC + 8, Dir::Read)),
            ..Memory::default()
        };
        cpu.step_bus(&mut mem, Lines::default());
        assert_eq!(cpu.s.pipe_abort, [false, true]);
        cpu.step_bus(&mut mem, Lines::default());
        cpu.step_bus(&mut mem, Lines::default());
        assert_eq!(
            cpu.mode(),
            if branch {
                Arm60Mode::Svc32
            } else {
                Arm60Mode::Abt32
            }
        );
        if !branch {
            assert_eq!(cpu.s.r[14], PC + 12);
        }
    }
}

#[test]
fn data_abort_precedes_fiq_which_precedes_irq() {
    let mut cpu = seeded(0xE590_1000, BE);
    cpu.s.cpsr &= !(F | I);
    let mut mem = Memory {
        fault: Some((DATA, Dir::Read)),
        ..Memory::default()
    };
    cpu.step_bus(&mut mem, Lines::default());
    assert_eq!(cpu.s.r[14], PC + 8);
    assert_eq!(cpu.s.cpsr & (I | F), I);
    cpu.step_bus(
        &mut mem,
        Lines {
            irq: true,
            fiq: true,
        },
    );
    assert_eq!(cpu.mode(), Arm60Mode::Fiq32);
    assert_eq!(cpu.s.r[14], 0x14);
    assert_eq!(cpu.reg_in(Arm60Mode::Abt32, 14), Some(PC + 8));

    let mut cpu = seeded(NOP, BE);
    cpu.s.cpsr &= !I;
    cpu.step_bus(
        &mut mem,
        Lines {
            irq: true,
            fiq: true,
        },
    );
    assert_eq!(cpu.mode(), Arm60Mode::Irq32);
    assert_eq!(cpu.s.r[14], PC + 4);
}

#[test]
fn psr_write_masks_banks_and_26bit_returns() {
    for bits in 0..32 {
        assert_eq!(
            Arm60Mode::from_bits(bits).is_some(),
            [0, 1, 2, 3, 0x10, 0x11, 0x12, 0x13, 0x17, 0x1B].contains(&bits)
        );
    }
    let mut mem = Memory::default();
    let mut cpu = seeded(0xE129_F001, BE);
    cpu.s.r[1] = N | 0xFF;
    cpu.s.r[13] = 99;
    cpu.step_bus(&mut mem, Lines::default());
    assert_eq!(cpu.mode(), Arm60Mode::Svc32);
    assert_eq!(cpu.s.r[13], 99);
    assert_eq!(cpu.s.cpsr, N | I | F | 0x13);

    for mode in [
        Arm60Mode::Usr26,
        Arm60Mode::Fiq26,
        Arm60Mode::Irq26,
        Arm60Mode::Svc26,
    ] {
        let mut cpu = seeded(0xE1A0_100F, BE);
        cpu.set_cpsr(mode as u32 | N | I | F);
        cpu.step_bus(&mut mem, Lines::default());
        assert_eq!(cpu.s.r[1], 0x8C00_0108 | (mode as u32));
        assert!(cpu.seed_pipeline(PC + 8, [0xE28F_1004, NOP]));
        cpu.step_bus(&mut mem, Lines::default());
        assert_eq!(cpu.s.r[1], PC + 12);
    }

    let mut cpu = seeded(0xE1B0_F00E, BE);
    cpu.set_cpsr(Arm60Mode::Svc26 as u32);
    cpu.s.r[14] = 0xA800_0201;
    cpu.step_bus(&mut mem, Lines::default());
    assert_eq!(cpu.mode(), Arm60Mode::Fiq26);
    assert_eq!(cpu.s.cpsr, N | C | I | 1);
    assert_eq!(cpu.s.r[15], 0x208);

    for (mode, expected) in [
        (Arm60Mode::Svc26, N | F | 2),
        (Arm60Mode::Svc32, Z | 0x12),
        (Arm60Mode::Usr32, C | 0x10),
    ] {
        let mut cpu = seeded(0xE130_F001, BE);
        cpu.set_cpsr(mode as u32 | C);
        cpu.s.r[0] = 0;
        cpu.s.r[1] = N | (1 << 26) | 2;
        cpu.s.spsr[1] = Z | 0x12;
        cpu.step_bus(&mut mem, Lines::default());
        assert_eq!(cpu.s.cpsr, expected);
        assert_eq!(cpu.s.r[15], PC + 12);
    }
}

#[test]
fn legacy_address_exception_and_program_strap() {
    let mut config = BE;
    config.pins.data32 = false;
    config.pins.prog32 = false;
    let mut cpu = seeded(0xE590_1000, config);
    cpu.s.r[0] = 0x0400_0000;
    cpu.s.spsr[1] = C | 0x10;
    let mut mem = Memory::default();
    cpu.step_bus(&mut mem, Lines::default());
    assert_eq!(cpu.mode(), Arm60Mode::Svc26);
    assert_eq!(cpu.s.r[14], 0x0C00_010B);
    assert_eq!(cpu.s.spsr[1], C | 0x10);
    assert!(mem.trace.iter().all(|(cycle, _)| cycle.fetch));
    assert_eq!(mem.trace[1].0.address, 0x14);

    let mut cpu = seeded(0xEF00_0000, BE);
    cpu.set_cpsr(Arm60Mode::Usr26 as u32 | N);
    cpu.step_bus(&mut mem, Lines::default());
    assert_eq!(cpu.mode(), Arm60Mode::Svc32);
    assert_eq!(cpu.s.r[14], PC + 4);
    assert_eq!(cpu.s.spsr[1], N);

    let mut cpu = seeded(NOP, config);
    cpu.set_cpsr(Arm60Mode::Svc32 as u32);
    assert!(cpu.jump_to(0x0400_0000));
    mem.trace.clear();
    cpu.step_bus(&mut mem, Lines::default());
    assert_eq!(mem.trace[0].0.address, 0x14);
    assert_eq!(cpu.s.r[15], 0x1C);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Delivery {
    Inline,
    Posted,
    Open,
    Timed,
}

#[derive(Clone)]
struct Port<const OBSERVED: bool> {
    mem: Memory,
    delivery: Delivery,
    requests: Vec<CycleReq>,
    events: Vec<ProbeEvent>,
    retired: Vec<u64>,
    interrupts: Vec<(u64, u8)>,
    resets: Vec<(u64, u64)>,
    exits: Vec<u64>,
    dismissed: Vec<u64>,
    pending: Option<CycleReq>,
    internal: usize,
    horizon: u64,
    poll_ready: bool,
}
impl<const OBSERVED: bool> Port<OBSERVED> {
    fn new(delivery: Delivery) -> Self {
        Self {
            mem: Memory::default(),
            delivery,
            requests: Vec::new(),
            events: Vec::new(),
            retired: Vec::new(),
            interrupts: Vec::new(),
            resets: Vec::new(),
            exits: Vec::new(),
            dismissed: Vec::new(),
            pending: None,
            internal: 0,
            horizon: u64::MAX,
            poll_ready: false,
        }
    }

    fn complete(&mut self, req: CycleReq) -> top_bus::Cycle {
        let start = req.request.edge;
        let (sample, effect, end) = match self.delivery {
            Delivery::Inline => (SampleAt::None, start, start + 1),
            Delivery::Open => (SampleAt::Open, start + 3, start + 5),
            _ => (SampleAt::At(start + 2), start + 3, start + 5),
        };
        let (data, error) = self.mem.access(
            Cycle {
                kind: if req.fc & 1 == 0 { Kind::N } else { Kind::S },
                address: req.addr,
                size: if req.size == top_bus::Size::Byte {
                    Size::Byte
                } else {
                    Size::Word
                },
                dir: if matches!(req.kind, CycleKind::Write | CycleKind::RmwWrite) {
                    Dir::Write
                } else {
                    Dir::Read
                },
                fetch: req.kind == CycleKind::Fetch,
                lock: matches!(req.kind, CycleKind::RmwRead | CycleKind::RmwWrite),
            },
            req.data,
        );
        top_bus::Cycle {
            grant: start,
            sample,
            effect,
            end,
            data,
            status: if error {
                CycleStatus::BusError
            } else {
                CycleStatus::Ok
            },
        }
    }
}

impl<const OBSERVED: bool> top_bus::Bus for Port<OBSERVED> {
    const OBSERVED: bool = OBSERVED;

    fn cycle(&mut self, req: &CycleReq) -> Access {
        self.requests.push(*req);
        let edge = req.request.edge;
        match self.delivery {
            Delivery::Inline => Access::Done(self.complete(*req)),
            Delivery::Posted if self.pending.is_none() => {
                self.pending = Some(*req);
                Access::Posted
            }
            _ => {
                if let Some(posted) = self.pending {
                    assert_eq!(posted, *req);
                }
                self.pending = Some(*req);
                let open = self.delivery == Delivery::Open;
                Access::Granted(Timing {
                    grant: edge,
                    sample: if open {
                        SampleAt::Open
                    } else {
                        SampleAt::At(edge + 2)
                    },
                    effect: (!open).then_some(edge + 3),
                    end: (!open).then_some(edge + 5),
                })
            }
        }
    }

    fn finish(&mut self, _: MasterId, seq: u32) -> Finish {
        let req = self.pending.expect("grant");
        assert_eq!(seq, req.seq);
        if !self.poll_ready || req.request.edge + 3 >= self.horizon {
            return Finish::Pending;
        }
        self.pending = None;
        Finish::Done(self.complete(req))
    }

    fn charge(&mut self, clocks: u16) -> u32 {
        assert_eq!(clocks, 1);
        self.internal += 1;
        1
    }
    fn until(&self) -> u64 {
        self.horizon
    }
    fn granted(&self, _: MasterId, _: u32) -> bool {
        self.pending.is_some()
    }
    fn abandon(&mut self, _: MasterId, at: u64) -> u64 {
        // A wait that has not effected can lose its grant on reset.
        self.pending = None;
        at
    }
    fn dismiss(&mut self, _: MasterId, at: u64) {
        self.dismissed.push(at);
    }
    fn exit_reset(&mut self, _: MasterId, at: u64) {
        self.exits.push(at);
    }
    fn probe(&mut self, event: &ProbeEvent) {
        self.events.push(*event);
    }
    fn instruction_retired(&mut self, at: u64) {
        self.retired.push(at);
    }
    fn interrupt_accepted(&mut self, at: u64, level: u8) {
        self.interrupts.push((at, level));
    }
    fn probe_reset(&mut self, _: MasterId, decision: u64, free: u64) {
        self.resets.push((decision, free));
    }
}

struct Bytes(Vec<u8>);
impl Put for Bytes {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

fn round_trip(state: &Arm60State) -> Arm60State {
    let identity = MachineIdentity {
        fingerprint: [0; 16],
        behaviour_epoch: 1,
        tables: 0,
        continuations: &[],
        host_event_capacity: 0,
    };
    let seed = Arm60::power_on(BE);
    let mut machine =
        Synced::new(Arm60::from_state(BE, *state), NonZeroU64::MIN, &identity).unwrap();
    machine.set_cut(top_time::Time::tdo(machine.sys.now()));
    let mut slot = Slot::new(&machine, seed);
    top_state::save(&mut machine, &mut slot).unwrap();
    machine.sys = Arm60::new(BE);
    top_state::load(&mut machine, &mut slot).unwrap();
    assert_eq!(machine.sys.state(), state);

    let mut wire = vec![0; top_state::size_bound(&machine)];
    let mut scratch = Scratch::new(seed);
    top_state::encode(&machine, Form::Positional, &mut wire, &mut scratch).unwrap();
    machine.sys = Arm60::new(BE);
    top_state::decode(&mut machine, Form::Positional, &wire, &mut scratch).unwrap();
    assert_eq!(machine.sys.state(), state);

    let mut wire = Bytes(Vec::new());
    state.put_file(&mut wire);
    let mut restored = seed;
    let mut src = wire.0.as_slice();
    restored.get_file(&mut src).unwrap();
    assert!(src.is_empty());
    assert_eq!(state, &restored);
    restored
}

#[test]
fn every_phase_cut_restores_multiply_block_and_swap() {
    for op in [0xE002_0190, 0xE8B0_0006, 0xE100_2091] {
        let mut start = seeded(op, BE);
        start.s.r[1] = u32::MAX;
        for delivery in [Delivery::Inline, Delivery::Posted, Delivery::Open] {
            let input = Arm60Inputs::default();
            let seed = *start.state();
            let mut plain = Arm60::from_state(BE, seed);
            let mut straight = Port::<true>::new(delivery);
            straight.poll_ready = true;
            let bound = 30;
            straight.horizon = bound;
            loop {
                let prior = *plain.state();
                if plain.run(
                    &mut straight,
                    &input,
                    Limit {
                        until: bound,
                        steps: 100,
                    },
                ) == Stop::Bound
                    || *plain.state() == prior
                {
                    break;
                }
            }

            let mut split = Arm60::from_state(BE, seed);
            let mut port = Port::<true>::new(delivery);
            port.horizon = bound;
            let mut saw_block = false;
            for _ in 0..200 {
                let prior = *split.state();
                let stop = split.run(
                    &mut port,
                    &input,
                    Limit {
                        until: bound,
                        steps: 1,
                    },
                );
                split = Arm60::from_state(BE, round_trip(split.state()));
                if stop == Stop::Blocked {
                    saw_block = true;
                    if port.poll_ready && *split.state() == prior {
                        break;
                    }
                    port.poll_ready = true;
                } else if *split.state() == prior {
                    break;
                }
            }
            assert_eq!(saw_block, delivery != Delivery::Inline);
            assert_eq!(plain.state(), split.state(), "{op:08x}");
            assert_eq!(plain.now(), split.now());
            assert_eq!(straight.requests, port.requests);
            assert_eq!(straight.events, port.events);
            assert_eq!(straight.mem.bytes, port.mem.bytes);
        }
    }
}

#[test]
fn exact_play_and_observation_lockstep() {
    let mut seed = seeded(0xE3A0_1003, BE);
    seed.s.r[0] = DATA + 1;
    let mut exact = Port::<true>::new(Delivery::Inline);
    for (index, word) in [
        0xE3A0_1003,
        0xE002_0191,
        0xE023_2191,
        0xE880_000E,
        0xE890_0070,
        0xE100_7091,
        0xE590_8000,
        0xEB00_0000,
        0xE12F_FF10,
        0xEF00_0000,
    ]
    .into_iter()
    .enumerate()
    {
        exact.mem.word(PC + 4 * index as u32, word);
    }
    exact.mem.word(4, 0xEAFF_FFFE);
    exact.mem.word(8, 0xEA00_0044);
    assert!(seed.seed_pipeline(PC + 8, [0xE3A0_1003, 0xE002_0191]));
    let init = *seed.state();
    let mut play = Arm60::from_state(BE, init);
    let mut quiet = Arm60::from_state(BE, init);
    let mut playing = exact.clone();
    let mut silent = Port::<false>::new(Delivery::Inline);
    silent.mem = exact.mem.clone();
    let inputs = Arm60Inputs::default();

    for edge in [1, 2, 4, 8, 13, 16, 23, 32, 45, 59, 85] {
        let limit = Limit {
            until: edge,
            steps: 100,
        };
        assert_eq!(
            seed.run(&mut exact, &inputs, limit),
            play.run_play(&mut playing, &inputs, limit)
        );
        quiet.run(&mut silent, &inputs, limit);
        assert_eq!(seed.state(), play.state());
        assert_eq!(seed.state(), quiet.state());
    }
    let mut exact_bytes = Bytes(Vec::new());
    let mut play_bytes = Bytes(Vec::new());
    seed.state().put(&mut exact_bytes);
    play.state().put(&mut play_bytes);
    assert_eq!(
        top_state::xxh64(0, &exact_bytes.0),
        top_state::xxh64(0, &play_bytes.0)
    );
    assert_eq!(exact.requests, playing.requests);
    assert_eq!(exact.requests, silent.requests);
    assert_eq!(exact.events, playing.events);
    assert!(silent.events.is_empty());
    assert_eq!(exact.retired, silent.retired);
    assert!(
        exact
            .events
            .iter()
            .any(|e| matches!(e, ProbeEvent::Insn { .. }))
    );
    assert!(
        exact
            .events
            .iter()
            .any(|e| matches!(e, ProbeEvent::InsnEnd { .. }))
    );
    assert!(
        exact
            .events
            .iter()
            .any(|e| matches!(e, ProbeEvent::HandlerEntry { pc: 8, .. }))
    );
    assert!(
        exact
            .events
            .iter()
            .any(|e| matches!(e, ProbeEvent::Before { .. }))
    );
    assert!(
        exact
            .events
            .iter()
            .any(|e| matches!(e, ProbeEvent::After { .. }))
    );
}

#[test]
fn sample_boundary_ties_and_swap_keeps_both_halves_locked() {
    for edge in [1, 2, 3] {
        for fiq in [false, true] {
            let mut cpu = seeded(NOP, BE);
            cpu.s.cpsr &= !(F | I);
            let mut port = Port::<true>::new(Delivery::Timed);
            port.poll_ready = true;
            let line = Received {
                level: 1,
                since: edge,
                edge_id: 1,
            };
            let mut inputs = Arm60Inputs::default();
            if fiq {
                inputs.fiq = line;
            } else {
                inputs.irq = line;
            }
            assert_eq!(
                cpu.run(
                    &mut port,
                    &inputs,
                    Limit {
                        until: 6,
                        steps: 20
                    }
                ),
                Stop::Bound
            );
            let accepted = [(5, if fiq { 2 } else { 1 })];
            let expect = if edge <= 2 { &accepted[..] } else { &[] };
            assert_eq!(port.interrupts, expect);
        }
    }

    let mut cpu = seeded(0xE100_2091, BE);
    cpu.s.cpsr &= !F;
    let mut port = Port::<true>::new(Delivery::Timed);
    port.poll_ready = true;
    let inputs = Arm60Inputs {
        fiq: Received {
            level: 1,
            since: 7,
            edge_id: 1,
        },
        ..Arm60Inputs::default()
    };
    cpu.run(
        &mut port,
        &inputs,
        Limit {
            until: 17,
            steps: 20,
        },
    );
    assert_eq!(port.requests[1].kind, CycleKind::RmwRead);
    assert_eq!(port.requests[2].kind, CycleKind::RmwWrite);
    assert_eq!(port.interrupts, [(16, 2)]);
}

#[test]
fn soft_reset_ties_abandon_hold_release_and_dismiss() {
    let cold = Arm60::new(BE);
    assert_eq!(cold.s.cpsr, I | F | 0x13);
    assert_eq!(cold.s.r[14], 0);
    for at in [2, 3, 4] {
        let mut cpu = seeded(0xE280_1007, BE);
        cpu.set_cpsr(Arm60Mode::Usr32 as u32 | C);
        let mut port = Port::<true>::new(Delivery::Timed);
        port.poll_ready = true;
        let limit = Limit {
            until: 20,
            steps: 100,
        };
        let mut inputs = Arm60Inputs {
            reset: AsyncIn {
                level: 1,
                edge_id: 1,
                since: at,
                released: None,
            },
            ..Arm60Inputs::default()
        };
        assert_eq!(cpu.run(&mut port, &inputs, limit), Stop::Dormant);
        assert_eq!(port.resets, [(at, at)]);
        assert_eq!(port.mem.trace.len(), usize::from(at == 4));
        inputs.reset.released = Some(6);
        inputs.reset.level = 0;
        port.delivery = Delivery::Inline;
        let limit = Limit {
            until: 9,
            steps: 100,
        };
        assert_eq!(cpu.run(&mut port, &inputs, limit), Stop::Bound);
        assert_eq!(port.exits, [6]);
        assert_eq!(cpu.s.cpsr, I | F | C | 0x13);
        assert_eq!(cpu.s.spsr[1], C | 0x10);
        assert_eq!(cpu.s.r[14], PC + if at == 4 { 12 } else { 8 });
        assert!(
            port.events
                .iter()
                .any(|e| matches!(e, ProbeEvent::HandlerEntry { pc: 0, .. }))
        );
    }

    let mut cpu = seeded(NOP, BE);
    let mut port = Port::<true>::new(Delivery::Inline);
    let inputs = Arm60Inputs {
        reset: AsyncIn {
            level: 0,
            edge_id: 1,
            since: 0,
            released: Some(0),
        },
        ..Arm60Inputs::default()
    };
    cpu.run(&mut port, &inputs, Limit { until: 1, steps: 5 });
    assert_eq!(port.dismissed, [0]);
    assert!(port.resets.is_empty());
}

#[test]
fn data_abort_and_sampled_fiq_at_the_same_effect() {
    let mut cpu = seeded(0xE590_1000, BE);
    cpu.s.cpsr &= !F;
    let mut port = Port::<true>::new(Delivery::Open);
    port.poll_ready = true;
    port.mem.fault = Some((DATA, Dir::Read));
    let inputs = Arm60Inputs {
        fiq: Received {
            level: 1,
            since: 8,
            edge_id: 1,
        },
        ..Arm60Inputs::default()
    };
    cpu.run(
        &mut port,
        &inputs,
        Limit {
            until: 35,
            steps: 80,
        },
    );
    let handlers: Vec<_> = port
        .events
        .iter()
        .filter_map(|event| match *event {
            ProbeEvent::HandlerEntry { pc, .. } => Some(pc),
            _ => None,
        })
        .collect();
    assert_eq!(handlers, [0x10, 0x1C]);
    assert_eq!(cpu.reg_in(Arm60Mode::Fiq32, 14), Some(0x14));
}

#[test]
fn play_resumes_posted_timed_and_open_transfers_at_single_phase_cuts() {
    for delivery in [Delivery::Posted, Delivery::Timed, Delivery::Open] {
        let start = seeded(0xE100_2091, BE);
        let mut exact = Arm60::from_state(BE, *start.state());
        let mut play = Arm60::from_state(BE, *start.state());
        let mut left = Port::<true>::new(delivery);
        let mut right = left.clone();
        let inputs = Arm60Inputs::default();
        for edge in 1..=30 {
            left.horizon = edge;
            right.horizon = edge;
            left.poll_ready = edge % 2 == 0;
            right.poll_ready = left.poll_ready;
            let limit = Limit {
                until: edge,
                steps: 1,
            };
            assert_eq!(
                exact.run(&mut left, &inputs, limit),
                play.run_play(&mut right, &inputs, limit)
            );
            assert_eq!(exact.state(), play.state());
            assert_eq!(left.pending, right.pending);
        }
        assert_eq!(left.requests, right.requests);
        assert_eq!(left.events, right.events);
        assert_eq!(left.mem.trace, right.mem.trace);
    }
}

#[test]
fn reset_breaks_an_open_wait_before_its_result() {
    let mut cpu = seeded(NOP, BE);
    let mut port = Port::<true>::new(Delivery::Open);
    let mut inputs = Arm60Inputs::default();
    let limit = Limit {
        until: 30,
        steps: 8,
    };
    assert_eq!(cpu.run(&mut port, &inputs, limit), Stop::Blocked);
    assert!(port.pending.is_some());
    inputs.reset = AsyncIn {
        edge_id: 1,
        level: 1,
        since: 2,
        released: None,
    };
    assert_eq!(cpu.run(&mut port, &inputs, limit), Stop::Dormant);
    assert_eq!(port.resets, [(2, 2)]);
    assert!(port.mem.trace.is_empty());
    assert!(port.pending.is_none());
}

#[test]
fn pc_write_refills_and_26_bit_links_wrap() {
    let mut cpu = seeded(0xE1A0_F001, BE);
    cpu.s.r[1] = 0x300 | 3;
    let mut mem = Memory::default();
    cpu.step_bus(&mut mem, Lines::default());
    assert_eq!(cpu.s.r[15], 0x308);
    assert_eq!(mem.kinds(), [Kind::S, Kind::N, Kind::S]);

    let mut cpu = seeded(0xEB00_0000, BE);
    cpu.set_cpsr(N | F | Arm60Mode::Svc26 as u32);
    assert!(cpu.seed_pipeline(4, [0xEB00_0000, NOP]));
    cpu.step_bus(&mut mem, Lines::default());
    assert_eq!(cpu.s.r[14], 0x8400_0003);
    assert_eq!(cpu.s.r[15], 12);
}

#[test]
fn user_psr_access_and_load_multiple_restore() {
    let mut cpu = seeded(0xE14F_1000, BE);
    cpu.set_cpsr(Arm60Mode::Usr32 as u32 | C);
    cpu.s.spsr[1] = N | I | 0x13;
    let mut mem = Memory::default();
    cpu.step_bus(&mut mem, Lines::default());
    assert_eq!(cpu.s.r[1], C | 0x10);

    assert!(cpu.seed_pipeline(PC + 8, [0xE169_F001, NOP]));
    cpu.s.r[1] = N | I | F | 0x11;
    cpu.step_bus(&mut mem, Lines::default());
    assert_eq!(cpu.s.cpsr, C | 0x10);
    assert_eq!(cpu.s.spsr[1], N | I | 0x13);

    assert!(cpu.seed_pipeline(PC + 8, [0xE129_F001, NOP]));
    cpu.step_bus(&mut mem, Lines::default());
    assert_eq!(cpu.s.cpsr, N | 0x10);

    let mut cpu = seeded(0xE8D0_8000, BE);
    cpu.s.spsr[1] = C | 0x10;
    mem.word(DATA, 0x200);
    cpu.step_bus(&mut mem, Lines::default());
    assert_eq!(cpu.s.cpsr, C | 0x10);
    assert_eq!(cpu.s.r[15], 0x208);
}

/// Word RAM with the timing shape of the 3DO board: the interrupt sample and
/// the effect of a cycle share an edge before its end.
struct Board {
    ram: Vec<u32>,
    /// Completes a cycle at its request if it takes effect before the bound.
    inline: bool,
    until: u64,
    in_flight: Option<CycleReq>,
    completed: u32,
    retired: Vec<u64>,
}

impl Board {
    fn result(&mut self, req: &CycleReq) -> top_bus::Cycle {
        let grant = req.request.edge + u64::from(req.seq % 3);
        let effect = grant + 1 + u64::from(req.addr >> 2 & 3);
        let slot = (req.addr >> 2) as usize % self.ram.len();
        let word = self.ram[slot];
        let fault = req.addr >> 28 == 5;
        let write = matches!(req.kind, CycleKind::Write | CycleKind::RmwWrite);
        top_bus::Cycle {
            grant,
            effect,
            end: effect + 1,
            sample: SampleAt::At(effect),
            data: if write || fault { 0 } else { word },
            status: if fault {
                CycleStatus::BusError
            } else {
                CycleStatus::Ok
            },
        }
    }

    fn apply(&mut self, req: &CycleReq) {
        let slot = (req.addr >> 2) as usize % self.ram.len();
        if matches!(req.kind, CycleKind::Write | CycleKind::RmwWrite) && req.addr >> 28 != 5 {
            self.ram[slot] = req.data;
        }
        self.completed += 1;
    }
}

impl top_bus::Bus for Board {
    fn cycle(&mut self, req: &CycleReq) -> Access {
        let done = self.result(req);
        if self.inline && done.effect < self.until {
            self.apply(req);
            return Access::Done(done);
        }
        self.in_flight = Some(*req);
        Access::Granted(Timing {
            grant: done.grant,
            sample: done.sample,
            effect: Some(done.effect),
            end: Some(done.end),
        })
    }

    fn finish(&mut self, _: MasterId, _: u32) -> Finish {
        let req = self.in_flight.unwrap();
        let done = self.result(&req);
        if done.effect >= self.until {
            return Finish::Pending;
        }
        self.apply(&req);
        self.in_flight = None;
        Finish::Done(done)
    }

    fn abandon(&mut self, _: MasterId, at: u64) -> u64 {
        self.in_flight = None;
        at
    }

    fn dismiss(&mut self, _: MasterId, _: u64) {}

    fn granted(&self, _: MasterId, _: u32) -> bool {
        self.in_flight.is_some()
    }

    fn until(&self) -> u64 {
        self.until
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal)
    }

    fn instruction_retired(&mut self, at: u64) {
        self.retired.push(at);
    }
}

#[test]
fn inline_cycles_match_the_phases_at_every_cut() {
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 24) as u32
    };
    // Transfers, long shifts, multiplies, swaps, branches and mode changes.
    let shapes = [
        0xE590_0000,
        0xE580_0000,
        0xE8B0_0000,
        0xE8A0_0000,
        0xE1A0_0110,
        0xE000_0090,
        0xE100_0090,
        0xE128_F000,
        0xEA00_0000,
        0xE1B0_F000,
    ];
    let mut retired = 0;
    let mut faults = 0;
    let mut interrupts = 0;
    for round in 0..200 {
        let ram: Vec<u32> = (0..1024)
            .map(|_| match next() % 4 {
                0 => next(),
                1 => 0xE000_0000 | next() & 0x03FF_FFFF,
                _ => shapes[next() as usize % shapes.len()] | next() & 0x000F_F00F,
            })
            .collect();
        let mut start = seeded(ram[0], BE);
        for register in 0..15 {
            start.s.r[register] = next() >> (next() % 24);
        }
        start.s.cpsr &= !(I | F);
        let mut phases = Arm60::from_state(BE, *start.state());
        let mut inline = Arm60::from_state(BE, *start.state());
        let mut boards = [false, true].map(|inline| Board {
            ram: ram.clone(),
            inline,
            until: 0,
            in_flight: None,
            completed: 0,
            retired: Vec::new(),
        });
        let mut inputs = Arm60Inputs::default();
        let mut edge = 0;
        for cut in 0..120 {
            match next() % 8 {
                0 => {
                    inputs.irq = Received {
                        level: (next() & 1) as u8,
                        since: edge + u64::from(next() % 40),
                        edge_id: cut,
                    };
                }
                1 => {
                    inputs.fiq = Received {
                        level: (next() & 1) as u8,
                        since: edge + u64::from(next() % 40),
                        edge_id: cut,
                    };
                }
                2 if round % 8 == 0 => {
                    inputs.reset = AsyncIn {
                        level: 0,
                        edge_id: cut,
                        since: edge,
                        released: Some(edge + u64::from(next() % 8)),
                    };
                }
                _ => {}
            }
            edge += 1 + u64::from(next() % 60);
            let limit = Limit {
                until: edge,
                steps: u32::MAX,
            };
            let [left, right] = &mut boards;
            left.until = edge;
            right.until = edge;
            let stops = [
                phases.run(left, &inputs, limit),
                inline.run_play(right, &inputs, limit),
            ];
            assert_eq!(stops[0], stops[1], "round {round}, cut {cut}");
            assert_eq!(phases.state(), inline.state(), "round {round}, cut {cut}");
            assert_eq!(left.in_flight, right.in_flight);
            assert_eq!(left.completed, right.completed);
            assert_eq!(left.retired, right.retired);
            faults += u32::from(phases.mode() == Arm60Mode::Abt32);
            interrupts += u32::from(matches!(phases.mode(), Arm60Mode::Irq32 | Arm60Mode::Fiq32));
        }
        assert!(boards[0].ram == boards[1].ram, "round {round}");
        retired += boards[0].retired.len();
    }
    assert!(retired > 20_000, "{retired}");
    assert!(faults > 100, "{faults}");
    assert!(interrupts > 100, "{interrupts}");
}
