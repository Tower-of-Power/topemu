// SPDX-License-Identifier: MPL-2.0
//! Random programs, strobe by strobe and in whole transfers.

use super::*;

const SIZE: usize = 0x1_0000;

/// Memory that repeats every 64 KiB. One page in eight takes its strobes one
/// by one, and a transfer across the end of the block does too.
#[derive(Clone)]
struct Flat {
    bytes: Vec<u8>,
    source: u8,
    refused: u64,
    /// Whole transfers that the memory took.
    reads: u64,
    writes: u64,
}

fn place(address: u32, bytes: u8) -> Option<core::ops::Range<usize>> {
    let at = address as usize % SIZE;
    let end = at + usize::from(bytes);
    let open = |a: usize| a & 0x3800 == 0x1800;
    (end <= SIZE && !open(at) && !open(end - 1)).then_some(at..end)
}

impl Bus for Flat {
    fn cycle(&mut self, request: Cycle) -> Reply {
        let mut data = request.data.to_le_bytes();
        match request.kind {
            Kind::Acknowledge => data[0] = self.source,
            Kind::IoRead => data.fill(0x5a),
            Kind::IoWrite => {}
            kind => {
                for (lane, byte) in data.iter_mut().enumerate() {
                    let at = (request.address as usize + lane) % SIZE;
                    if request.enables & (1 << lane) == 0 {
                        continue;
                    }
                    if kind == Kind::Write {
                        self.bytes[at] = *byte;
                    } else {
                        *byte = self.bytes[at];
                    }
                }
            }
        }
        Reply::Ready(u32::from_le_bytes(data))
    }
}

impl Direct for Flat {
    fn read(&mut self, address: u32, bytes: u8) -> Option<u64> {
        let Some(range) = place(address, bytes) else {
            self.refused += 1;
            return None;
        };
        self.reads += 1;
        let mut data = [0; 8];
        data[..range.len()].copy_from_slice(&self.bytes[range]);
        Some(u64::from_le_bytes(data))
    }

    fn write(&mut self, address: u32, bytes: u8, data: u64) -> bool {
        let Some(range) = place(address, bytes) else {
            self.refused += 1;
            return false;
        };
        self.writes += 1;
        let count = range.len();
        self.bytes[range].copy_from_slice(&data.to_le_bytes()[..count]);
        true
    }
}

fn noise(seed: &mut u32) -> u32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    *seed
}

/// Memory full of opcodes of every family, each with random fields after it.
fn start(variant: Variant, seed: &mut u32) -> (V60, Flat) {
    const FAMILIES: [(u8, u8); 12] = [
        (0x80, 0x3e),
        (0x80, 0x3e),
        (0x08, 0x25),
        (0x40, 0x0b),
        (0x58, 7),
        (0x60, 0x1f),
        (0x86, 0x30),
        (0xc6, 1),
        (0xd0, 0x0f),
        (0xe0, 0x1f),
        (0xca, 7),
        (0x29, 0x16),
    ];
    let mut bytes = Vec::with_capacity(SIZE);
    while bytes.len() < SIZE {
        let [pick, op, format, more] = noise(seed).to_le_bytes();
        let (base, spread) = FAMILIES[usize::from(pick) % FAMILIES.len()];
        bytes.push(base | (op & spread));
        bytes.push(format);
        // Mostly register forms, so that the stream stays in step for a while.
        bytes.push(0x60 | more);
    }
    bytes.truncate(SIZE);
    let mut cpu = V60::new(variant);
    cpu.state.regs.pc = noise(seed);
    for reg in &mut cpu.state.regs.r {
        *reg = noise(seed) >> (noise(seed) & 31);
    }
    let flat = Flat {
        bytes,
        source: noise(seed) as u8,
        refused: 0,
        reads: 0,
        writes: 0,
    };
    (cpu, flat)
}

#[test]
fn whole_transfers_leave_the_state_of_single_strobes() {
    let mut seed = 0x5279_0060;
    let (mut retired, mut refused, mut stopped) = (0_u32, 0, 0);
    let (mut reads, mut writes) = (0, 0);
    for round in 0..600 {
        let variant = [SMALL, Variant::Upd70616, LARGE][round % 3];
        let (mut cpu, mut memory) = start(variant, &mut seed);
        let mut model = V60::new(variant);
        model.load_scalars(&cpu.snapshot());
        let mut reference = memory.clone();
        for _ in 0..40 {
            let [pins, short, long, _] = noise(&mut seed).to_le_bytes();
            for side in [&mut cpu, &mut model] {
                side.set_int(pins.trailing_zeros() >= 2);
                side.set_nmi(pins >> 4 == 0);
            }
            let budget = 1 + u64::from(if pins & 4 == 0 { short & 7 } else { long });
            let mut left = budget;
            while left > 0 {
                let passed = cpu.run(&mut memory, left);
                assert!(passed <= left);
                left -= passed;
                if left > 0 {
                    cpu.step(&mut memory);
                    left -= 1;
                }
            }
            for _ in 0..budget {
                retired += u32::from(model.step(&mut reference) == Step::Retired);
            }
            assert_eq!(cpu.snapshot(), model.snapshot(), "round {round}");
            if let Some(turn) = cpu.period(&mut memory, 256) {
                for _ in 0..turn {
                    model.step(&mut reference);
                }
                assert_eq!(cpu.snapshot(), model.snapshot(), "round {round}");
            }
            if cpu.state.halted || cpu.state.flight.phase == Phase::Stopped {
                // Go on from somewhere else with the same registers.
                let pc = noise(&mut seed);
                stopped += 1;
                for side in [&mut cpu, &mut model] {
                    side.state.halted = false;
                    side.state.flight = Flight::IDLE;
                    side.state.regs.pc = pc;
                }
            }
        }
        assert!(memory.bytes == reference.bytes, "round {round}");
        refused += memory.refused;
        reads += memory.reads;
        writes += memory.writes;
    }
    // Each path has to take part, or the comparison proves nothing.
    assert!(
        retired > 20_000 && refused > 2_000 && stopped < 20_000,
        "{retired} {refused} {stopped}"
    );
    assert!(reads > 5_000 && writes > 100, "{reads} {writes}");
}

/// Flat memory of zeroes with a program at 100 hex.
fn waiting(program: &[u8]) -> (V60, Flat) {
    let mut cpu = V60::new(SMALL);
    cpu.state.regs.pc = 0x100;
    cpu.state.regs.r[1] = 100;
    let mut bytes: Vec<u8> = core::iter::repeat_n(0, SIZE).collect();
    bytes[0x100..0x100 + program.len()].copy_from_slice(program);
    let flat = Flat {
        bytes,
        source: 0,
        refused: 0,
    };
    (cpu, flat)
}

/// Strobes until the model is back in its present state.
fn turn_of_the_model(cpu: &V60, memory: &Flat, most: u64) -> Option<u64> {
    let mut model = V60::new(SMALL);
    model.load_scalars(&cpu.snapshot());
    let mut memory = memory.clone();
    (1..=most).find(|_| {
        model.step(&mut memory);
        model.snapshot() == cpu.snapshot()
    })
}

/// Test a byte and branch back while it is zero.
const FLAG: [u8; 8] = [0xf0, 0xf3, 0, 2, 0, 0, 0x64, 0xfa];

#[test]
fn a_period_is_one_turn_of_the_model() {
    let (mut cpu, mut memory) = waiting(&FLAG);
    let turn = turn_of_the_model(&cpu, &memory, 256);
    assert!(turn.is_some());
    assert_eq!(cpu.period(&mut memory, 256), turn);
    assert_eq!(cpu.period(&mut memory, turn.unwrap()), turn);
    assert_eq!(cpu.period(&mut memory, turn.unwrap() - 1), None);
    // An interrupt or an edge of NMI ends the wait, a masked one does not.
    cpu.set_int(true);
    assert_eq!(cpu.period(&mut memory, 256), turn);
    cpu.state.regs.psw |= IE;
    assert_eq!(cpu.period(&mut memory, 256), None);
    cpu.set_int(false);
    assert_eq!(cpu.period(&mut memory, 256), turn);
    cpu.set_nmi(true);
    assert_eq!(cpu.period(&mut memory, 256), None);

    // Within an instruction there is no turn to take.
    let (mut cpu, mut memory) = waiting(&FLAG);
    cpu.step(&mut memory);
    assert_eq!(cpu.period(&mut memory, 256), None);
    // The flag is set, so the program goes on to a halt.
    let (mut cpu, mut memory) = waiting(&FLAG);
    memory.bytes[0x200] = 1;
    assert_eq!(cpu.period(&mut memory, 256), None);
    // The board refuses the address of this flag.
    let (mut cpu, mut memory) = waiting(&[0xf0, 0xf3, 0, 0x18, 0, 0, 0x64, 0xfa]);
    assert!(turn_of_the_model(&cpu, &memory, 256).is_some());
    assert_eq!(cpu.period(&mut memory, 256), None);
    // A loop that counts a register, and one that writes the same byte.
    for program in [
        &[0xc6, 0xa1, 0, 0][..],
        &[0x09, 0x80, 0xf4, 0, 0xf3, 0, 2, 0, 0, 0x6a, 0xf7],
    ] {
        let (mut cpu, mut memory) = waiting(program);
        assert_eq!(cpu.period(&mut memory, 256), None);
    }
    // A halt repeats at every strobe until an interrupt comes.
    let (mut cpu, mut memory) = waiting(&[0]);
    assert_eq!(cpu.period(&mut memory, 256), None);
    cpu.step(&mut memory);
    assert!(cpu.looping());
    assert_eq!(cpu.period(&mut memory, 256), Some(1));
    cpu.state.regs.psw |= IE;
    cpu.set_int(true);
    assert_eq!(cpu.period(&mut memory, 256), None);
}

#[test]
fn a_run_stops_where_a_loop_begins_again() {
    let (mut cpu, mut memory) = waiting(&FLAG);
    let turn = turn_of_the_model(&cpu, &memory, 256).unwrap();
    assert!(!cpu.looping());
    let passed = cpu.run(&mut memory, 10_000);
    assert!(cpu.looping() && passed % turn == 0 && passed < 20 * turn);
    assert_eq!(cpu.registers().pc, 0x100);
    // After a proof one more turn is enough to ask again.
    assert_eq!(cpu.period(&mut memory, 256), Some(turn));
    assert!(!cpu.looping());
    assert_eq!(cpu.run(&mut memory, 10_000), turn);
    assert!(cpu.looping());

    // A loop that works is asked less and less often.
    let (mut cpu, mut memory) = waiting(&[0xc6, 0xa1, 0, 0]);
    cpu.state.regs.r[1] = u32::MAX;
    let mut last = 0;
    for _ in 0..4 {
        let passed = cpu.run(&mut memory, 10_000);
        assert!(cpu.looping() && passed > last);
        last = passed;
        assert_eq!(cpu.period(&mut memory, 256), None);
    }
}
