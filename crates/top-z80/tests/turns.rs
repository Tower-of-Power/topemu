// SPDX-License-Identifier: MPL-2.0
//! Passing whole turns of a loop leaves the state that running them leaves.
use std::num::NonZeroU32;
use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, SampleAt,
};
use top_state::Stateful;
use top_time::DomainId;
use top_z80::{Registers, Silicon, Z80, Z80Config, Z80Inputs, Z80State};

const CONFIG: Z80Config = Z80Config {
    master: 1,
    domain: DomainId::Arcade,
    period: NonZeroU32::MIN,
    silicon: Silicon::Nmos,
    private_ram_halt: false,
};

/// Memory that only the test writes, and a port that always reads the same.
struct Memory {
    bytes: [u8; 256],
    until: u64,
}

impl Bus for Memory {
    fn cycle(&mut self, req: &CycleReq) -> Access {
        let clocks = match req.kind {
            CycleKind::Fetch | CycleKind::IoRead => 4,
            CycleKind::Read => 3,
            _ => unreachable!("the loops only read"),
        };
        let end = req.request.edge + clocks + u64::from(req.extra_clocks);
        let data = match req.kind {
            CycleKind::IoRead => 2,
            _ => self.bytes[usize::from(req.addr.to_le_bytes()[0])],
        };
        Access::Done(Cycle {
            grant: req.request.edge,
            sample: SampleAt::At(end - 1),
            effect: if req.kind == CycleKind::Fetch {
                end - 2
            } else {
                end - 1
            },
            end,
            data: u32::from(data),
            status: CycleStatus::Ok,
        })
    }

    fn finish(&mut self, _: u8, _: u32) -> Finish {
        unreachable!()
    }

    fn abandon(&mut self, _: u8, at: u64) -> u64 {
        at
    }

    fn dismiss(&mut self, _: u8, _: u64) {}

    fn granted(&self, _: u8, _: u32) -> bool {
        false
    }

    fn until(&self) -> u64 {
        self.until
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal)
    }
}

fn program(code: &[u8]) -> (Z80, Memory) {
    let mut bytes = [0; 256];
    bytes[..code.len()].copy_from_slice(code);
    let regs = Registers {
        r: 0xfe,
        ix: 0x80,
        ..Registers::power_on()
    };
    (Z80::new(CONFIG, regs, 0), Memory { bytes, until: 0 })
}

fn run(cpu: &mut Z80, memory: &mut Memory, until: u64) -> Z80State {
    memory.until = until;
    let limit = Limit {
        until,
        steps: u32::MAX,
    };
    let _ = cpu.run(memory, &Z80Inputs::default(), limit);
    *cpu.state()
}

#[test]
fn whole_turns_pass_from_every_clock_of_a_loop() {
    const TURN: u64 = 13 + 4 + 11 + 8 + 19 + 12;
    let code = [
        0x3a, 0x40, 0x00, // LD A,(0040)
        0xb7, // OR A
        0xdb, 0x80, // IN A,(80)
        0xcb, 0x47, // BIT 0,A
        0xdd, 0x7e, 0x05, // LD A,(IX+5)
        0x18, 0xf3, // JR to the start
    ];
    for start in 300..300 + TURN {
        let (mut cpu, mut memory) = program(&code);
        let before = run(&mut cpu, &mut memory, start);
        let after = run(&mut cpu, &mut memory, start + TURN);
        let turn = cpu.turn_since(&before).expect("a turn");
        assert_eq!(turn.clocks(), TURN);
        for count in [1, 2, 3, 127, 128, 129, 1000] {
            let mut fast = Z80::new(CONFIG, Registers::power_on(), 0);
            fast.load_scalars(&after);
            fast.pass(turn, count);
            let slow = run(&mut cpu, &mut memory, start + TURN * (1 + count));
            assert_eq!(*fast.state(), slow, "{count} turns from clock {start}");
            cpu.load_scalars(&after);
        }
    }
}

#[test]
fn a_loop_that_counts_has_no_turn() {
    // DEC BC, then JR back.
    let (mut cpu, mut memory) = program(&[0x0b, 0x18, 0xfd]);
    let mut before = run(&mut cpu, &mut memory, 100);
    for turn in 1..20 {
        let after = run(&mut cpu, &mut memory, 100 + 18 * turn);
        assert_eq!(after.regs.pc, before.regs.pc);
        assert_eq!(cpu.turn_since(&before), None);
        assert_eq!(cpu.turn_since(&after), None, "no time has passed");
        before = after;
    }
}
