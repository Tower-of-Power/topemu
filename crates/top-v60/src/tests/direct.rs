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
