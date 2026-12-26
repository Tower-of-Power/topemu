// SPDX-License-Identifier: MPL-2.0
//! The event-driven run loop leaves the state and output of single steps.

use alloc::{vec, vec::Vec};

use top_bus::{
    av::{FrameSink, PcmBatch, PixelCode, Span},
    guest::{
        GbaGuestFact, GbaMemoryWatch, GuestAccess, GuestDetail, GuestDiagnostic,
        GuestDiagnosticKind as Kind,
    },
};

use super::{cut, rom_cpu, setup};
use crate::gba::{Gba, GbaCut, GbaExt, GbaFieldExt, GbaStateExt, OWNER, Size, System};

#[derive(Default, PartialEq, Eq)]
struct Output {
    pixels: Vec<(u16, u64, u32)>,
    pcm: Vec<(u64, [i16; 2])>,
    pixels_before_pcm: Vec<usize>,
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
        self.pixels_before_pcm.push(self.pixels.len());
        self.pcm
            .extend((batch.first..).zip(batch.frames.iter().copied()));
    }
}

fn sound_loop() -> System<Gba> {
    // Branch in ROM. Drive both outputs with square 1, using the shortest
    // PWM period so several latches can fall in one CPU run.
    let mut system = rom_cpu(&[0xfffe, 0xeaff, 0, 0, 0, 0, 0, 0], false, false);
    setup(&mut system, |m| {
        m.seed_firmware_io(0x84, Size::Byte, 0x80);
        m.seed_firmware_io(0x80, Size::Word, 0x1177);
        m.seed_firmware_io(0x62, Size::Word, 0xf080);
        m.seed_firmware_io(0x64, Size::Word, 0x87f0);
        m.seed_firmware_io(0x88, Size::Word, 0xc240);
    });
    system
}

#[test]
fn one_cpu_stretch_crosses_sound_edges() {
    let (mut quiet, mut single) = (sound_loop(), sound_loop());
    let (mut fast, mut slow) = (Output::default(), Output::default());
    // Between two raster strobes, cross the first two area closes and
    // publications as well as the first PWM latch at clock 512.
    step_to(&mut quiet, cut(300), &mut fast);
    let limit = cut(900);
    let to = {
        let mut access = quiet.access(&OWNER);
        let mut pass = access.begin_pass();
        let machine = pass.machine_mut();
        machine.run_quiet(limit.edge(), &mut fast);
        // A ROM fetch spanning the limit can leave a PWM latch for the
        // board to step. Commit only the stretch that actually ran.
        let to = GbaCut::new(machine.next());
        assert!(to <= limit);
        pass.commit(to.into());
        to
    };
    step_to(&mut single, to, &mut slow);
    assert_eq!(fast.pcm.len(), 2);
    assert!(fast == slow);
    assert!(
        state(&mut quiet) == state(&mut single),
        "positional state differs after one CPU stretch to {to:?}"
    );

    let field = quiet.gba_field();
    quiet.run_gba_field_prefix(field, limit, &mut fast).unwrap();
    step_to(&mut single, limit, &mut slow);
    assert!(fast == slow);
    assert!(
        state(&mut quiet) == state(&mut single),
        "positional state differs after resuming to {limit:?}"
    );
}

#[test]
fn sound_edges_match_single_steps_at_exclusive_cuts() {
    let mounted = || {
        let mut system = sound_loop();
        setup(&mut system, |m| {
            // Timer 0 pops FIFO A on the first PWM latch.
            m.seed_firmware_io(0x82, Size::Word, 0x0304);
            m.seed_firmware_io(0xa0, Size::Long, 0x4080_20f0);
            m.seed_firmware_io(0x100, Size::Long, 0x0080_fe02);
        });
        system
    };
    let (mut quiet, mut single) = (mounted(), mounted());
    let (mut fast, mut slow) = (Output::default(), Output::default());
    // Close, off-grid publication and timer/PWM tie. Run across LCD output
    // and through sample 375, which coincides with both its close and PWM.
    let mut cuts = Vec::new();
    for edge in [cut(349).edge(), 131_072, cut(512).edge(), cut(576).edge()] {
        cuts.extend([edge - 1, edge, edge + 1]);
    }
    cuts.extend([cut(5000).edge(), cut(131_072).edge() + 1]);
    for edge in cuts {
        let to = GbaCut::new(edge);
        while quiet.gba_cut() < to {
            let field = quiet.gba_field();
            quiet.run_gba_field_prefix(field, to, &mut fast).unwrap();
        }
        step_to(&mut single, to, &mut slow);
        assert!(fast == slow, "output at {edge}");
        assert!(state(&mut quiet) == state(&mut single), "state at {edge}");
    }
    assert_eq!(fast.pcm.len(), 375);
    assert!(fast.pcm.iter().any(|(_, frame)| *frame != [0; 2]));
    assert!(!fast.pixels.is_empty());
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

#[test]
fn plain_image_excludes_device_reads_and_overlays() {
    use super::{GbaCartConfig, SaveHardware, mounted};
    use crate::gba::cart::{GpioReadback, GpioWiring};
    use top_cheats::{Kind, gba::decode_raw};

    let rom = [0x46c0; 128];
    let gpio = GbaCartConfig {
        gpio: Some(GpioWiring {
            rtc: true,
            solar: false,
            gyro: false,
            rumble: false,
            readback: GpioReadback::Device,
        }),
        ..GbaCartConfig::default()
    };
    for (save, config) in [
        (SaveHardware::None, gpio),
        (SaveHardware::EepromUnresolved, GbaCartConfig::default()),
    ] {
        let mut system = mounted(&rom, save, config).unwrap();
        setup(&mut system, |m| assert!(!m.devices.cart.plain_image()));
    }

    let mut system = rom_cpu(&rom, true, true);
    setup(&mut system, |m| {
        let slot = &mut m.devices.cart;
        assert!(slot.plain_image());
        let patch = decode_raw(Kind::Rom, "08000004:4321").unwrap();
        let pak = slot.0.as_mut().unwrap();
        assert!(pak.install_overlay([patch].into_iter()));
        assert!(!slot.plain_image());
    });
}

#[test]
fn prefetch_bursts_match_single_steps() {
    // Load and store in EWRAM, multiply, read a ROM literal and branch back.
    // The internal cycles let the stream run, the literal stops it.
    let arm = [
        0x2402, 0xe3a0, 0x3000, 0xe592, 0x4004, 0xe592, 0x0090, 0xe003, 0x3000, 0xe582, 0x1008,
        0xe59f, 0xfff9, 0xeaff, 0, 0, 0, 0, 0x4321, 0x8765,
    ];
    let thumb = [
        0x2202, 0x0612, 0x6813, 0x4343, 0x6013, 0x4c02, 0xe7fa, 0, 0, 0, 0x4321, 0x8765,
    ];
    for (code, thumb) in [(arm.as_slice(), false), (thumb.as_slice(), true)] {
        for wait in [0, 0x4000, 0x400c, 0x4010, 0x4317] {
            let mounted = || {
                let mut system = rom_cpu(code, thumb, true);
                setup(&mut system, |m| {
                    m.board.waitcnt = wait;
                    assert!(m.devices.cart.plain_image());
                });
                system
            };
            let (mut quiet, mut single) = (mounted(), mounted());
            let (mut fast, mut slow) = (Output::default(), Output::default());
            let mut cycle = 0;
            for span in (1..=35).chain([127, 512, 2048, 1024]) {
                cycle += span;
                let to = cut(cycle);
                while quiet.gba_cut() < to {
                    let field = quiet.gba_field();
                    quiet.run_gba_field_prefix(field, to, &mut fast).unwrap();
                }
                step_to(&mut single, to, &mut slow);
                assert!(
                    state(&mut quiet) == state(&mut single),
                    "thumb={thumb} wait={wait:#x} cycle={cycle}"
                );
                assert!(fast == slow);
            }
        }
    }
}

/// Keeps the first diagnostic of each kind, as a session does.
struct Collector {
    output: Output,
    batched: bool,
    written: Vec<u8>,
    found: Vec<GuestDiagnostic>,
    ram_facts: u32,
}

impl Collector {
    fn new(batched: bool) -> Self {
        Self {
            output: Output::default(),
            batched,
            written: vec![0; 0x48000 / 8],
            found: Vec::new(),
            ram_facts: 0,
        }
    }

    fn has(&self, kind: Kind) -> bool {
        self.found.iter().any(|found| found.kind == kind)
    }

    fn report(&mut self, diagnostic: GuestDiagnostic) {
        if !self.has(diagnostic.kind) {
            self.found.push(diagnostic);
        }
    }
}

impl FrameSink for Collector {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.output.span(span, codes);
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.output.pcm(batch);
    }

    fn wants_gba_guest_facts(&self) -> bool {
        true
    }

    fn gba_memory_watch(&mut self) -> Option<GbaMemoryWatch<'_>> {
        self.batched.then(|| GbaMemoryWatch {
            misaligned_word: !self.has(Kind::GbaMisalignedWord),
            protected_bios: !self.has(Kind::GbaProtectedBiosRead),
            written: Some(&mut self.written),
        })
    }

    fn gba_guest_fact(&mut self, fact: GbaGuestFact) {
        match fact {
            GbaGuestFact::Diagnostic(diagnostic) => self.report(diagnostic),
            GbaGuestFact::Wram { offset, diagnostic } => {
                self.ram_facts += 1;
                let GuestDetail::Gba { width, dma, .. } = diagnostic.detail else {
                    unreachable!()
                };
                for byte in offset..offset + usize::from(width) {
                    let mask = 1 << (byte & 7);
                    if diagnostic.access == GuestAccess::Write {
                        self.written[byte / 8] |= mask;
                    } else if diagnostic.access == GuestAccess::Read
                        && dma.is_none()
                        && self.written[byte / 8] & mask == 0
                    {
                        self.report(diagnostic);
                    }
                }
            }
            GbaGuestFact::TimerPoll { .. } => {}
        }
    }
}

/// Mostly clean RAM traffic, with a few accesses that raise a fact.
fn suspicious(random: &mut Random) -> Vec<u16> {
    let mut words = Vec::new();
    for _ in 0..160 {
        let bank = random.pick(&[0x0200_0000, 0x0300_0000]);
        let address = bank | random.next() & 0x1c;
        match random.next() % 40 {
            // LDR from unaligned RAM and ROM, and from the BIOS.
            0 => load(&mut words, 2, address | (1 + random.next() % 3)),
            1 => load(&mut words, 2, 0x0800_0042),
            2 => load(&mut words, 2, 0x20),
            _ => load(&mut words, 2, address),
        }
        // STR, STRH, STRB, STM, SWP, LDR, LDRH, LDRB and LDM.
        words.push(random.pick(&[
            0xe582_3000,
            0xe582_3000,
            0xe1c2_30b0,
            0xe5c2_3000,
            0xe882_0018,
            0xe102_3093,
            0xe592_3000,
            0xe1d2_30b0,
            0xe5d2_3000,
            0xe892_0018,
        ]));
    }
    words
        .iter()
        .flat_map(|word| [(word & 0xffff) as u16, (word >> 16) as u16])
        .collect()
}

#[test]
fn batched_accesses_report_the_same_guest_facts() {
    let mut kinds = Vec::new();
    for seed in 1..=24_u32 {
        let mut random = Random(seed.wrapping_mul(0x9e37_79b9));
        let mut code = suspicious(&mut random);
        code.extend(program(random.next(), IO));
        let run = |batched| {
            let mut system = rom_cpu(&code, false, seed & 1 != 0);
            setup(&mut system, |m| {
                m.bios[0x18..0x1c].copy_from_slice(&0xe25e_f004_u32.to_le_bytes());
            });
            let mut out = Collector::new(batched);
            while system.gba_cut() < cut(24_000) {
                let field = system.gba_field();
                system
                    .run_gba_field_prefix(field, cut(24_000), &mut out)
                    .unwrap();
            }
            (state(&mut system), out)
        };
        let ((batched, fast), (stepped, slow)) = (run(true), run(false));
        assert!(batched == stepped, "{seed}");
        assert!(fast.output == slow.output, "{seed}");
        assert_eq!(fast.found, slow.found, "{seed}");
        assert!(fast.written == slow.written, "{seed}");
        assert!(fast.ram_facts < slow.ram_facts, "{seed}");
        kinds.extend(fast.found.iter().map(|found| found.kind));
    }
    for kind in [
        Kind::GbaMisalignedWord,
        Kind::GbaUninitialisedRam,
        Kind::GbaProtectedBiosRead,
    ] {
        assert!(kinds.contains(&kind), "{kind:?}");
    }
}
