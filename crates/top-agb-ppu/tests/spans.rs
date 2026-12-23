// SPDX-License-Identifier: MPL-2.0
//! Settling many cycles at once equals settling each one.

use top_agb_ppu::{
    AgbPpu, AgbPpuState,
    ports::{AgbPixelSink, Mmio, PortOp, VideoBeat, VideoSpace},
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

fn compare(seed: u64) {
    let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut ppus = [AgbPpu::new(), AgbPpu::new()];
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
            both(&mut ppus, |ppu| {
                ppu.apply_port(MasterCycle(0), beat, PortOp::Write(value));
            });
        }
    }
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
        let mut single = top_agb_ppu::ports::PpuSignals::default();
        for cycle in at + 1..=end {
            let edge = ppus[1].advance_edge(MasterCycle(cycle), &mut pixels[1]);
            single.irq_bits |= edge.irq_bits;
            single.hblank |= edge.hblank;
            single.vblank |= edge.vblank;
            single.capture_line |= edge.capture_line;
            single.capture_control = edge.capture_control.or(single.capture_control);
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
