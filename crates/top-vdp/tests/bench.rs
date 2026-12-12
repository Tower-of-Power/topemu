// SPDX-License-Identifier: MPL-2.0
use std::{hint::black_box, time::Instant};
use top_vdp::{Config, Level4Ack, Line, PalInterlace, Ports, Region, Width};
#[test]
#[ignore = "host throughput measurement; run in release mode with --ignored --nocapture"]
fn stable_scanline_cost() {
    const LINES: u32 = 100_000;
    for (width, mode) in [(Width::H32, 0), (Width::H40, 0x81)] {
        for line in [Line::Active, Line::Inactive] {
            let mut ports = Ports::new(
                Config {
                    region: Region::Ntsc,
                    pal_interlace: PalInterlace::Fixed313,
                    level4_ack: Level4Ack::Horizontal,
                },
                42,
            );
            ports.write_control(0x8144);
            ports.write_control(0x8c00 | mode);
            let start = Instant::now();
            for _ in 0..LINES {
                for slot in 0..width.slot_count() {
                    ports.service_slot(width.access(slot, line).unwrap());
                    ports.tick_pixel();
                    ports.tick_pixel();
                }
                black_box(&ports);
            }
            println!(
                "{width:?} {line:?}: {} ns/scanline",
                start.elapsed().as_nanos() / u128::from(LINES)
            );
        }
    }
}
