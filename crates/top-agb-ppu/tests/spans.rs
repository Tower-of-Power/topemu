// SPDX-License-Identifier: MPL-2.0
//! Settling many cycles at once equals settling each one.

use top_agb_ppu::{
    AgbPpu, AgbPpuState,
    ports::{AgbPixelSink, Mmio, PortOp, PpuSignals, VideoBeat, VideoSpace},
};
use top_bus::Size;
use top_state::{Pod, Put, Stateful};
use top_time::gba::MasterCycle;

#[derive(Default)]
struct Pixels(Vec<(u64, u16, u16, u16)>);

impl AgbPixelSink for Pixels {
    fn pixel(&mut self, at: MasterCycle, x: u16, y: u16, color: u16) {
        self.0.push((at.0, x, y, color));
    }
}

#[derive(Default)]
struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn scalars(ppu: &AgbPpu) -> Vec<u8> {
    let mut state = AgbPpuState::default();
    ppu.save_scalars(&mut state);
    let mut bytes = Bytes::default();
    state.put(&mut bytes);
    bytes.0
}

struct Random(u64);

impl Random {
    fn next(&mut self, bound: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) % bound
    }

    fn word(&mut self) -> u16 {
        u16::try_from(self.next(0x1_0000)).unwrap()
    }
}

fn both(ppus: &mut [AgbPpu; 2], mut act: impl FnMut(&mut AgbPpu)) {
    for ppu in ppus {
        act(ppu);
    }
}

fn seed_memory(ppus: &mut [AgbPpu; 2], random: &mut Random) {
    for (space, len) in [
        (VideoSpace::Palette, 0x400),
        (VideoSpace::Vram, 0x18000),
        (VideoSpace::Oam, 0x400),
    ] {
        for addr in (0..len).step_by(2) {
            let beat = VideoBeat {
                space,
                addr,
                size: Size::Word,
                lanes: 3,
            };
            let value = u32::from(random.word());
            both(ppus, |ppu| {
                ppu.apply_port(MasterCycle(0), beat, PortOp::Write(value));
            });
        }
    }
}

fn accumulate(all: &mut PpuSignals, edge: PpuSignals) {
    all.irq_bits |= edge.irq_bits;
    all.hblank |= edge.hblank;
    all.vblank |= edge.vblank;
    all.capture_line |= edge.capture_line;
    all.capture_control = edge.capture_control.or(all.capture_control);
}

fn compare(seed: u64) {
    let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut ppus = [AgbPpu::new(), AgbPpu::new()];
    seed_memory(&mut ppus, &mut random);
    let mode = u16::try_from(seed % 6).unwrap();
    let mut at = 0;
    let mut pixels = [Pixels::default(), Pixels::default()];
    // Reset starts in line 225. This covers the first drawn lines, and one
    // seed in four starts near the end of the picture.
    if seed % 4 == 3 {
        at = 2690 + 155 * 1232;
        for ppu in &mut ppus {
            for cycle in 1..=at {
                ppu.advance_edge(MasterCycle(cycle), &mut Pixels::default());
            }
        }
    }
    for turn in 0..160 {
        let offset = match random.next(3) {
            _ if turn == 0 => 0,
            0 => 0,
            _ => u16::try_from(random.next(0x2b)).unwrap() * 2,
        };
        let mut value = random.word();
        if offset == 0 {
            value = (value & 0xff78) | mode | 0x1100;
            if random.next(4) != 0 {
                value &= !0x80;
            }
        }
        let size = Size::Word;
        let value = u32::from(value);
        both(&mut ppus, |ppu| {
            ppu.mmio(
                MasterCycle(at),
                Mmio::Write {
                    offset,
                    size,
                    value,
                },
            );
        });
        let bound = if random.next(2) == 0 { 60 } else { 900 };
        let end = at + 1 + random.next(bound);
        let whole = ppus[0].advance_edge(MasterCycle(end), &mut pixels[0]);
        let mut single = PpuSignals::default();
        for cycle in at + 1..=end {
            let edge = ppus[1].advance_edge(MasterCycle(cycle), &mut pixels[1]);
            accumulate(&mut single, edge);
        }
        at = end;
        assert_eq!(whole, single, "seed {seed} turn {turn} at {at}");
        assert!(
            scalars(&ppus[0]) == scalars(&ppus[1]),
            "state: seed {seed} turn {turn} at {at}"
        );
        assert_eq!(pixels[0].0, pixels[1].0, "seed {seed} turn {turn} at {at}");
        for sink in &mut pixels {
            sink.0.clear();
        }
    }
}

#[test]
fn spans_match_single_cycles() {
    for seed in 0..16 {
        compare(seed);
    }
}

fn write(ppu: &mut AgbPpu, at: u64, offset: u16, value: u16) {
    ppu.mmio(
        MasterCycle(at),
        Mmio::Write {
            offset,
            size: Size::Word,
            value: u32::from(value),
        },
    );
}

/// Both sides of every cut, including partial tiles, palette pairs, the
/// last map fetch, HBlank and line transition. VRAM is read-only throughout.
fn split_line(display: u16, control: u16, scroll: u16, mosaic: u16) {
    const START: u64 = 2690 + 3 * 1232;
    const END: u64 = START + 1232;
    let mut ppus = [AgbPpu::new(), AgbPpu::new()];
    seed_memory(&mut ppus, &mut Random(0x83a1_5229));
    let [mut fast, mut model] = ppus;
    write(&mut model, 0, 0, display);
    write(&mut model, 0, 2, 1); // Green swap
    for bg in 0..4 {
        write(&mut model, 0, 8 + 2 * bg, control);
        write(&mut model, 0, 0x10 + 4 * bg, scroll + bg);
    }
    write(&mut model, 0, 0x4c, mosaic);
    if display & 7 == 2 {
        write(&mut model, 0, 0x20, 0xff10); // BG2 walks left through zero.
        write(&mut model, 0, 0x24, 0x0123);
        write(&mut model, 0, 0x30, 0x0375);
        write(&mut model, 0, 0x34, 0xff8a);
    }
    // Leave nonzero coverage from the previous line for the zero bounds.
    write(&mut model, 0, 0x40, 240);
    write(&mut model, 0, 0x44, 160);
    let mut discard = Pixels::default();
    for cycle in 1..=START {
        model.advance_edge(MasterCycle(cycle), &mut discard);
        if cycle == START - 1 {
            write(&mut model, cycle, 0x40, 0);
        }
    }
    let mut initial = AgbPpuState::default();
    model.save_scalars(&mut initial);
    let mut whole = Pixels::default();
    let mut all = PpuSignals::default();
    for cycle in START + 1..=END {
        accumulate(&mut all, model.advance_edge(MasterCycle(cycle), &mut whole));
    }
    let final_state = scalars(&model);
    assert_eq!(whole.0.len(), 240);
    model.load_scalars(&initial);

    let mut expected = Pixels::default();
    let mut signals = PpuSignals::default();
    for cut in START + 1..=END {
        let edge = model.advance_edge(MasterCycle(cut), &mut expected);
        accumulate(&mut signals, edge);
        fast.load_scalars(&initial);
        let mut actual = Pixels::default();
        let mut observed = fast.advance_edge(MasterCycle(cut), &mut actual);
        assert_eq!(observed, signals, "{display:#x} at {cut}");
        assert_eq!(actual.0, expected.0, "{display:#x} at {cut}");
        assert!(scalars(&fast) == scalars(&model), "{display:#x} at {cut}");
        let rest = fast.advance_edge(MasterCycle(END), &mut actual);
        accumulate(&mut observed, rest);
        assert_eq!(observed, all, "{display:#x} after {cut}");
        assert_eq!(actual.0, whole.0, "{display:#x} after {cut}");
        assert!(scalars(&fast) == final_state, "{display:#x} after {cut}");
    }
}

#[test]
fn text_spans_match_every_split() {
    // Each BG slot, both depths, fine scroll, mode 1, out-of-bank latch
    // reads, mosaic, and all four text layers sharing the bus.
    for (display, control, scroll, mosaic) in [
        (0x0100, 0x0800, 0, 0),
        (0x0201, 0x0880, 6, 0),
        (0x0400, 0x08cc, 1, 0x33),
        (0x0800, 0x0840, 2, 0x11),
        (0x0f00, 0x08c0, 4, 0x32),
    ] {
        split_line(display, control, scroll, mosaic);
    }
}

#[test]
fn affine_spans_match_every_split() {
    // Both layers, clipping and wrap, then BG3 alone with the last tile bank.
    for (display, control) in [(0x0c02, 0x4880), (0x0c02, 0xea80), (0x0802, 0x3f8c)] {
        split_line(display, control, 0, 0);
    }
}

#[test]
fn bitmap_spans_match_every_split() {
    for mode in 3..=5 {
        split_line(0x0410 | mode, 0x40, 0, 0x12);
    }
}
