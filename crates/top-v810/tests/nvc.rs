// SPDX-License-Identifier: MPL-2.0
//! The NVC profile against its table in the header ("Profiles"), and its
//! separation from the PC-FX profile.

use top_v810::{
    Beat, Bus, BusResult, BusState, Core, Cpu, Event, Grant, InterruptLines, Memory, Nvc, NvcCpu,
    Op, PcFx, Phase, Profile, Snapshot, Space, Width, WordBus, decode, decode_as, instruction_len,
    psw,
};

const START: u32 = 0x1000;
const CLI: u16 = 0x16 << 10;
const SEI: u16 = 0x1e << 10;
const NOP: u16 = 0;

/// `FPP r1, r2` with a subcode.
const fn long(subcode: u16) -> [u16; 2] {
    [(0x3e << 10) | (2 << 5) | 1, subcode << 10]
}

#[derive(Clone)]
struct Code(Vec<u16>);

impl Bus for Code {
    fn word_bus(&self, _: Space, _: u32, _: bool) -> WordBus {
        WordBus::Split16
    }
}

impl Code {
    fn at(&self, address: u32) -> u16 {
        let index = address.wrapping_sub(START) / 2;
        self.0.get(index as usize).copied().unwrap_or(NOP)
    }
}

impl Memory for Code {
    fn serves(&self, _: u32, width: Width, write: bool) -> bool {
        width == Width::Half && !write
    }

    fn access(&mut self, address: u32, _: Width, _: Option<u32>) -> (u32, u8) {
        (self.at(address).into(), 0)
    }
}

/// A core at `START` with r1 and r2 set and the given PSW.
fn core<P: Profile>(status: u32, r1: u32, r2: u32) -> Core<P> {
    let mut cpu = Core::<P>::new();
    assert!(cpu.set_pc(START));
    assert!(cpu.set_system_register(5, status));
    assert!(cpu.set_register(1, r1) && cpu.set_register(2, r2));
    cpu
}

/// One phase, answering a request at once. Returns the event and the posted beat.
fn step<P: Profile>(cpu: &mut Core<P>, code: &Code) -> (Event, Option<Beat>) {
    let event = cpu.advance(code);
    let Event::Request(beat) = event else {
        return (event, None);
    };
    let grant = Grant {
        beat,
        token: beat.sequence,
    };
    cpu.grant(grant).unwrap();
    let result = if beat.write.is_some() {
        BusResult::Written
    } else {
        BusResult::Read(code.at(beat.address).into())
    };
    cpu.complete_bus(grant, result).unwrap();
    (event, Some(beat))
}

/// Run to the next retirement and count the clocks.
fn retire<P: Profile>(cpu: &mut Core<P>, code: &Code) -> (Op, u32) {
    let mut clocks = 0;
    for _ in 0..256 {
        match step(cpu, code).0 {
            Event::Clock => clocks += 1,
            Event::Retired(done) => return (done.op, clocks),
            _ => {}
        }
    }
    panic!("no retirement");
}

#[test]
fn the_profiles_differ_in_six_opcodes() {
    let mut extra = Vec::new();
    for first in 0..=u16::MAX {
        // The extension matters only for the FPP group.
        let subcodes = if first >> 10 == 0x3e { 64 } else { 1 };
        for subcode in 0..subcodes {
            let tail = subcode << 10;
            let (stock, own) = (decode(first, tail), decode_as::<Nvc>(first, tail));
            assert_eq!(stock, decode_as::<PcFx>(first, tail));
            assert_eq!(own.byte_len(), instruction_len(first));
            if stock.op != own.op {
                assert!(matches!(stock.op, Op::IllegalShort | Op::IllegalLong));
                let key = (own.op as u16, first >> 10, subcode);
                if !extra.contains(&key) {
                    extra.push(key);
                }
            }
        }
    }
    assert_eq!(
        extra,
        [
            (38, 0x16, 0),
            (46, 0x1e, 0),
            (148, 0x3e, 8),
            (149, 0x3e, 9),
            (150, 0x3e, 10),
            (152, 0x3e, 12),
        ]
    );
}

#[test]
fn results_and_clocks() {
    let flags = psw::Z | psw::S | psw::OV | psw::CY;
    // Subcode, r1, r2, result, clocks. The extension fetch adds two.
    for (subcode, r1, r2, result, clocks) in [
        (8, 0, 0x1122_3344, 0x1122_4433, 6),
        (9, 0, 0x1122_3344, 0x3344_1122, 1),
        (10, 0x8000_0003, 0, 0xc000_0001, 22),
        (12, 3, 0xffff_fffe, 0xffff_fffa, 9),
        // The operand is 17 bits: bit 16 is its sign, higher bits are ignored.
        (12, 0x0001_0000, 2, 0xfffe_0000, 9),
        (12, 0xfffe_ffff, 1, 0x0000_ffff, 9),
        (12, 0x0000_ffff, 0x0001_0001, 0xffff_ffff, 9),
    ] {
        for status in [0, flags] {
            let mut cpu = core::<Nvc>(status, r1, r2);
            let (_, spent) = retire(&mut cpu, &Code(long(subcode).to_vec()));
            assert_eq!(cpu.registers()[2], result, "{subcode} {r1:#x} {r2:#x}");
            assert_eq!((spent, cpu.system_register(5)), (clocks + 2, status));
        }
    }
    for (first, before, after) in [(CLI, psw::ID | flags, flags), (SEI, flags, psw::ID | flags)] {
        // The operand fields are ignored.
        let mut cpu = core::<Nvc>(before, 7, 8);
        assert_eq!(retire(&mut cpu, &Code(vec![first | 0x3ff])).1, 12);
        assert_eq!(cpu.system_register(5), after);
        assert_eq!((cpu.pc(), cpu.registers()[31]), (START + 2, 0));
    }
}

#[test]
fn identification_registers() {
    let (stock, own) = (Cpu::new(), NvcCpu::new());
    assert_eq!(
        (stock.system_register(6), own.system_register(6)),
        (0x8100, 0x5346)
    );
    assert_eq!((stock.system_register(30), own.system_register(30)), (6, 4));
    assert_eq!(
        (stock.system_register(7), own.system_register(7)),
        (0xe0, 0xe0)
    );
    assert_eq!(stock.snapshot(), own.snapshot());
}

#[test]
fn registers_29_and_31_belong_to_the_console() {
    // LDSR r1, 29; LDSR r2, 31; STSR 29, r3; STSR 31, r4
    let code = Code(vec![
        (0x1c << 10) | (1 << 5) | 0x1d,
        (0x1c << 10) | (2 << 5) | 0x1f,
        (0x1d << 10) | (3 << 5) | 0x1d,
        (0x1d << 10) | (4 << 5) | 0x1f,
    ]);
    for (written, absolute) in [
        (0xffff_fffe, 2),
        (5, 5),
        (0x8000_0001, 0x7fff_ffff),
        (0x8000_0000, 0x8000_0000),
    ] {
        let mut own = core::<Nvc>(0, 0x89ab_cdef, written);
        let mut stock = core::<PcFx>(0, 0x89ab_cdef, written);
        for _ in 0..4 {
            retire(&mut own, &code);
            retire(&mut stock, &code);
        }
        assert_eq!(own.registers()[3..5], [0x89ab_cdef, absolute]);
        assert_eq!(stock.registers()[3..5], [0, 0]);

        // The snapshot does not hold them, and the machine puts them back.
        // A restore into a used core does not keep the old words.
        let mut copy = core::<Nvc>(0, 0, 0);
        assert!(copy.set_system_register(29, 7));
        assert!(copy.set_system_register(31, u32::MAX));
        assert_eq!(copy.system_register(31), 1);
        copy.restore(own.snapshot(), own.bus_state()).unwrap();
        assert_eq!(copy.own_registers(), NvcCpu::new().own_registers());
        copy.restore_own_registers(own.own_registers());
        assert_eq!(copy, own);

        own.request_reset();
        while !matches!(step(&mut own, &code).0, Event::Exception(_)) {}
        assert_eq!((own.system_register(29), own.system_register(31)), (0, 0));
    }
    assert!(NvcCpu::new().set_system_register(29, 1));
    assert!(!Cpu::new().set_system_register(29, 1));
}

#[test]
fn a_masked_interrupt_waits_for_cli() {
    let code = Code(vec![CLI, NOP]);
    let mut cpu = core::<Nvc>(psw::ID, 0, 0);
    cpu.set_interrupts(InterruptLines {
        irq: Some(4),
        nmi: false,
    });
    assert_eq!(retire(&mut cpu, &code), (Op::Cli, 12));
    let Event::Exception(taken) = cpu.advance(&code) else {
        panic!("the interrupt follows CLI");
    };
    assert_eq!((taken.code, taken.return_pc), (0xfe40, START + 2));

    let mut cpu = core::<Nvc>(0, 0, 0);
    let code = Code(vec![SEI, NOP]);
    // The request arrives while SEI runs, and SEI masks it.
    while step(&mut cpu, &code).0 != Event::Clock {}
    cpu.set_interrupts(InterruptLines {
        irq: Some(4),
        nmi: false,
    });
    assert_eq!(retire(&mut cpu, &code).0, Op::Sei);
    assert_eq!(cpu.advance(&code), Event::Instruction(START + 2));
}

/// Every state on the way through one instruction, with its board receipt.
fn cuts<P: Profile>(cpu: &mut Core<P>, code: &Code) -> Vec<(Snapshot, Option<BusState>)> {
    let mut cuts = Vec::new();
    loop {
        cuts.push((cpu.snapshot(), cpu.bus_state()));
        if matches!(step(cpu, code).0, Event::Retired(_) | Event::Exception(_)) {
            return cuts;
        }
    }
}

#[test]
fn a_state_inside_a_foreign_instruction_is_refused() {
    for code in [
        vec![CLI],
        vec![SEI],
        long(8).to_vec(),
        long(9).to_vec(),
        long(10).to_vec(),
        long(12).to_vec(),
    ] {
        let code = Code(code);
        let mut own = core::<Nvc>(0, 0x0001_2345, 0x89ab_cdef);
        let own_cuts = cuts(&mut own, &code);
        let mut stock = core::<PcFx>(0, 0x0001_2345, 0x89ab_cdef);
        let stock_cuts = cuts(&mut stock, &code);

        let mut inside = 0;
        for (snapshot, receipt) in own_cuts {
            let mut same = NvcCpu::new();
            same.restore(snapshot, receipt).unwrap();
            retire(&mut same, &code);
            assert_eq!(same.snapshot(), own.snapshot());

            let decoded = decoded_form(&snapshot, receipt).is_some();
            inside += u32::from(decoded);
            let mut other = Cpu::new();
            let before = other.clone();
            assert_eq!(other.restore(snapshot, receipt).is_err(), decoded);
            assert_eq!(other == before, decoded);
        }
        assert!(inside > 0);
        for (snapshot, receipt) in stock_cuts {
            let mut check = Cpu::new();
            check.restore(snapshot, receipt).unwrap();
            let decoded = check.continuation().form.is_some();
            assert_eq!(NvcCpu::new().restore(snapshot, receipt).is_err(), decoded);
        }
    }
}

/// The decoded form a state holds, if it is past the fetch.
fn decoded_form(snapshot: &Snapshot, receipt: Option<BusState>) -> Option<u16> {
    let mut cpu = NvcCpu::new();
    cpu.restore(*snapshot, receipt).unwrap();
    cpu.continuation().form
}

#[test]
fn leap_leaves_the_interrupt_flag_to_the_ordinary_path() {
    let [first, tail] = long(12);
    let mut code = Code(vec![first, tail, CLI, first, tail, SEI, first, tail]);
    let mut slow = core::<Nvc>(psw::ID, 3, 5);
    let mut fast = slow.clone();
    let mut clocks = [0, 0];
    for _ in 0..5 {
        clocks[0] += retire(&mut slow, &code).1;
    }
    let mut retired = 0;
    while retired < 5 {
        let run = fast.leap(&mut code, 1_000 - clocks[1]);
        clocks[1] += run.clocks;
        retired += run.retired;
        if retired < 5 {
            assert_eq!(fast.continuation().phase, Phase::Prepare);
            clocks[1] += retire(&mut fast, &code).1;
            retired += 1;
        }
        if retired == 4 {
            // Finish on the ordinary path, or the last leap would run on.
            clocks[1] += retire(&mut fast, &code).1;
            retired += 1;
        }
    }
    assert_eq!(clocks[0], clocks[1]);
    assert_eq!(slow.registers(), fast.registers());
    assert_eq!(slow.registers()[2], 5 * 27);
    assert_eq!(
        (slow.pc(), slow.system_register(5)),
        (fast.pc(), fast.system_register(5))
    );
}

#[test]
fn leap_runs_every_long_form_like_the_ordinary_path() {
    for subcode in [8, 9, 10, 12] {
        let [first, tail] = long(subcode);
        // CLI ends the leap.
        let mut code = Code(vec![first, tail, CLI]);
        let mut slow = core::<Nvc>(psw::ID, 0x0001_2345, 0x89ab_cdef);
        let mut fast = slow.clone();
        let clocks = retire(&mut slow, &code).1 + retire(&mut slow, &code).1;
        let run = fast.leap(&mut code, 1_000);
        assert_eq!(run.retired, 1);
        assert_eq!(run.clocks + retire(&mut fast, &code).1, clocks);
        assert_eq!(slow.registers(), fast.registers());
        assert_eq!(slow.pc(), fast.pc());
    }
}

#[test]
fn a_byte_store_shows_its_whole_register() {
    // ST.B r2, 0[r1]
    let code = Code(vec![(0x34 << 10) | (2 << 5) | 1, 0]);
    let mut cpu = core::<Nvc>(0, 0x2000, 0x1234_5678);
    let beat = loop {
        assert_eq!(cpu.store_register(), None);
        match cpu.advance(&code) {
            Event::Request(beat) if beat.write.is_some() => break beat,
            Event::Request(beat) => {
                let grant = Grant { beat, token: 0 };
                cpu.grant(grant).unwrap();
                let data = BusResult::Read(code.at(beat.address).into());
                cpu.complete_bus(grant, data).unwrap();
            }
            _ => {}
        }
        if cpu.continuation().phase == Phase::Data {
            assert_eq!(cpu.store_register(), Some(0x1234_5678));
            let Event::Request(beat) = cpu.advance(&code) else {
                panic!("the store follows its clock");
            };
            break beat;
        }
    };
    assert_eq!((beat.write, beat.width), (Some(0x78), Width::Byte));
    assert_eq!(cpu.store_register(), Some(0x1234_5678));
}
