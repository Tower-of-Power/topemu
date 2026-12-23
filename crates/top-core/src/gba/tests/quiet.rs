// SPDX-License-Identifier: MPL-2.0
//! The event-driven run loop leaves the state and output of single steps.

use alloc::{vec, vec::Vec};

use top_bus::av::{FrameSink, PcmBatch, PixelCode, Span};

use super::{cut, rom_cpu, setup};
use crate::gba::{Gba, GbaCut, GbaExt, GbaFieldExt, GbaStateExt, OWNER, System};

#[derive(Default, PartialEq, Eq)]
struct Output {
    pixels: Vec<(u16, u64, u32)>,
    pcm: Vec<(u64, [i16; 2])>,
}

impl FrameSink for Output {
    fn wants_pixels(&self) -> bool {
        true
    }

    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.pixels
            .extend(codes.iter().map(|code| (span.raster, span.start, code.0)));
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.pcm
            .extend((batch.first..).zip(batch.frames.iter().copied()));
    }
}

/// Deterministic program source, independent of the host.
pub(in crate::gba) struct Random(pub(in crate::gba) u32);

impl Random {
    pub(in crate::gba) fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    fn pick(&mut self, from: &[u32]) -> u32 {
        from[self.next() as usize % from.len()]
    }
}

/// `MOV` and three `ORR`s that load `value` into `rd`.
fn load(words: &mut Vec<u32>, rd: u32, value: u32) {
    words.push(0xe3a0_0000 | rd << 12 | value & 0xff);
    for (byte, rotate) in [(1, 12), (2, 8), (3, 4)] {
        let imm = value >> (8 * byte) & 0xff;
        words.push(0xe380_0000 | rd << 16 | rd << 12 | rotate << 8 | imm);
    }
}

/// DISPCNT, DISPSTAT, BG and OBJ setup, sound, DMA0-3, timers, SIO,
/// IE, IF, WAITCNT and IME.
const IO: &[u32] = &[
    0x00, 0x04, 0x08, 0x0c, 0x10, 0x28, 0x4c, 0x50, 0x60, 0x62, 0x68, 0x72, 0x80, 0x82, 0x84, 0x88,
    0xa0, 0xa4, 0xb8, 0xc4, 0xd0, 0xdc, 0xdc, 0x100, 0x104, 0x108, 0x10c, 0x120, 0x128, 0x132,
    0x134, 0x200, 0x202, 0x204, 0x208,
];

/// Mostly the serial port, its interrupt and a timer.
pub(in crate::gba) const SERIAL_IO: &[u32] = &[
    0x100, 0x120, 0x120, 0x128, 0x128, 0x128, 0x12a, 0x134, 0x200, 0x204, 0x208,
];

/// An endless ARM loop of memory traffic and device writes.
pub(in crate::gba) fn program(seed: u32, io: &[u32]) -> Vec<u16> {
    const RAM: &[u32] = &[
        0x0200_0100,
        0x0300_0100,
        0x0500_0040,
        0x0600_0200,
        0x0601_0100,
        0x0700_0020,
        0x0800_0040,
        0x0a00_0040,
        0x0e00_0004,
        0x0400_0004,
        0x0400_0100,
        0x0400_0200,
    ];
    let mut random = Random(seed);
    let mut words = Vec::new();
    for channel in 0..4 {
        for (register, targets) in [(0xb0, RAM), (0xb4, &RAM[..6])] {
            load(&mut words, 1, random.pick(targets));
            load(&mut words, 0, 0x0400_0000 + register + 12 * channel);
            words.push(0xe580_1000);
        }
    }
    let top = words.len();
    while words.len() < top + 220 {
        match random.next() % 8 {
            0..=2 => {
                let offset = random.pick(io);
                let mut value = random.next();
                if matches!(offset, 0xb8 | 0xc4 | 0xd0 | 0xdc) {
                    // Short transfers, mostly enabled.
                    value = value & 0xfbff_000f | 0x8000_0001;
                }
                load(&mut words, 0, 0x0400_0000 + offset);
                load(&mut words, 1, value);
                // STR, STRH or STRB.
                words.push(match random.next() % 4 {
                    0 => 0xe5c0_1000,
                    1 => 0xe1c0_10b0,
                    _ => 0xe580_1000,
                });
            }
            3 | 4 => {
                load(&mut words, 2, random.pick(RAM));
                words.push(random.pick(&[
                    0xe592_3000,
                    0xe1d2_30b0,
                    0xe5d2_3000,
                    0xe582_3000,
                    0xe1c2_30b0,
                    0xe892_0078,
                    0xe882_0078,
                    0xe102_3093,
                ]));
            }
            5 => words.push(0xe003_0493),
            6 => words.push(0xe083_4495),
            _ => words.push(0xe1a0_4335),
        }
    }
    let back = u32::try_from(top).unwrap();
    let here = u32::try_from(words.len()).unwrap();
    words.push(0xea00_0000 | back.wrapping_sub(here + 2) & 0x00ff_ffff);
    words
        .iter()
        .flat_map(|word| [(word & 0xffff) as u16, (word >> 16) as u16])
        .collect()
}

fn state(system: &mut System<Gba>) -> Vec<u8> {
    let mut scratch = system.gba_state_scratch();
    let mut saved = vec![0; system.gba_positional_size()];
    system
        .save_gba_positional(&mut saved, &mut scratch)
        .unwrap();
    saved
}

/// Every edge through the full same-edge order.
fn step_to(system: &mut System<Gba>, to: GbaCut, out: &mut Output) {
    let mut access = system.access(&OWNER);
    let mut pass = access.begin_pass();
    let machine = pass.machine_mut();
    loop {
        let edge = machine.next();
        if edge >= to.edge() {
            break;
        }
        machine.step(edge, out, None);
    }
    pass.commit(to.into());
}

#[test]
fn quiet_stretches_match_single_steps() {
    for seed in 1..=6_u32 {
        let program = program(seed.wrapping_mul(0x9e37_79b9), IO);
        let mounted = || {
            let mut system = rom_cpu(&program, false, seed & 1 != 0);
            // The IRQ vector returns at once: SUBS PC, LR, #4.
            setup(&mut system, |m| {
                m.bios[0x18..0x1c].copy_from_slice(&0xe25e_f004_u32.to_le_bytes());
            });
            system
        };
        let (mut quiet, mut single) = (mounted(), mounted());
        let mut random = Random(seed);
        let (mut fast, mut slow) = (Output::default(), Output::default());
        let mut cycle = 0;
        while cycle < 24_000 {
            cycle += 1 + u64::from(random.next() % 3000);
            let to = GbaCut::new(cut(cycle).edge() + u64::from(random.next() % 3));
            while quiet.gba_cut() < to {
                let field = quiet.gba_field();
                quiet.run_gba_field_prefix(field, to, &mut fast).unwrap();
            }
            step_to(&mut single, to, &mut slow);
            assert!(state(&mut quiet) == state(&mut single), "{seed}: {cycle}");
        }
        assert!(fast == slow, "{seed}");
    }
}
