// SPDX-License-Identifier: MPL-2.0
use top_vdp::{Access, Config, Level4Ack, Line, PalInterlace, Raster, Region, Width};

const SLOTS: &str = include_str!("../src/slots.rs");
const LIB: &str = include_str!("../src/lib.rs");
fn spec_text() -> &'static str {
    static SPEC: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SPEC.get_or_init(|| {
        let strip = |raw: &str| {
            raw.lines()
                .map(|line| {
                    line.strip_prefix("//! ")
                        .or_else(|| line.strip_prefix("//!"))
                        .unwrap_or(line)
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        format!("{}\n{}", strip(SLOTS), strip(LIB))
    })
}
fn section(heading: &str) -> &str {
    spec_text()
        .split_once(heading)
        .unwrap()
        .1
        .split("\n### ")
        .next()
        .unwrap()
}
fn cells(row: &str) -> Vec<&str> {
    row.trim_matches('|').split('|').map(str::trim).collect()
}
fn symbol(s: &str) -> Access {
    match s {
        "`H`" => Access::HScroll,
        "`s`" => Access::SpritePattern,
        "`S`" => Access::SpriteAttributes,
        "`A`" => Access::NameA,
        "`B`" => Access::NameB,
        "`a`" => Access::PatternA,
        "`b`" => Access::PatternB,
        "`r`" => Access::Refresh,
        "`~`" => Access::External,
        _ => panic!("unknown spec symbol {s}"),
    }
}
#[test]
fn all_active_and_inactive_slots_match_the_spec() {
    for (width, heading, expected_sources) in [
        (Width::H32, "### H32 active line,", 161),
        (Width::H40, "### H40 active line,", 198),
    ] {
        let mut count = 0;
        for row in section(heading)
            .lines()
            .filter(|l| l.starts_with("| ") && l.as_bytes()[2].is_ascii_digit())
        {
            let c = cells(row);
            assert_eq!(c[0].parse::<u16>().unwrap(), count);
            assert_eq!(width.access(count, Line::Active), Some(symbol(c[1])));
            assert_eq!(width.access(count, Line::Inactive), Some(symbol(c[2])));
            let switch = if width == Width::H32 { 147 } else { 179 };
            assert_eq!(width.access(count, Line::FirstBlank), Some(symbol(c[2])));
            assert_eq!(
                width.access(count, Line::LastActive),
                Some(symbol(c[if count < switch { 1 } else { 2 }]))
            );
            assert_eq!(
                width.access(count, Line::BeforePrefetch),
                Some(symbol(c[if count < switch { 2 } else { 1 }]))
            );
            count += 1;
        }
        assert_eq!(count, width.slot_count());
        // Inactive slot 6 is consensus, pending hardware confirmation.
        assert_eq!(
            (0..count)
                .filter(|&i| width.dma_source_slot(i, Line::Inactive) == Some(true))
                .count(),
            expected_sources
        );
    }
}

fn config(region: Region) -> Config {
    Config {
        region,
        pal_interlace: PalInterlace::Fixed313,
        level4_ack: Level4Ack::Horizontal,
    }
}
#[test]
fn every_external_h_dwell_and_master_clock_total() {
    for (mode, heading, pixels) in [
        (0, "### H32 external H counter,", 342),
        (0x81, "### H40 external H counter,", 420),
    ] {
        let mut r = Raster::new(config(Region::Ntsc));
        r.write_control(0x8104);
        r.write_control(0x8c00 | mode);
        let (mut pos, mut clocks) = (0, 0u32);
        for row in section(heading)
            .lines()
            .filter(|l| l.starts_with("| ") && l.as_bytes()[2].is_ascii_digit())
        {
            let c = cells(row);
            assert_eq!(c[0].parse::<u16>().unwrap(), pos);
            let h =
                u16::from_str_radix(c[2].trim_matches('`').trim_start_matches("0x"), 16).unwrap();
            for _ in 0..c[3].parse::<u16>().unwrap() {
                assert_eq!(r.hv() & 255, h);
                if mode == 0x81 && pos == 21 {
                    assert_eq!(r.h40_slot(), Some(22));
                }
                pos += 1;
                clocks += u32::from(r.pixel_master_clocks().unwrap());
                r.tick_pixel();
            }
        }
        assert_eq!((pos, clocks), (pixels, 3420));
        assert_eq!(r.hv() & 255, 0);
    }
}
#[test]
fn progressive_v_sequences_and_interrupt_pins() {
    for (region, m2, jump, target, period) in [
        (Region::Ntsc, 0, 0xea, 0x1e5, 262),
        (Region::Ntsc, 8, 511, 0, 512),
        (Region::Pal, 0, 0x102, 0x1ca, 313),
        (Region::Pal, 8, 0x10a, 0x1d2, 313),
    ] {
        let mut r = Raster::new(config(region));
        r.write_control(0x8164 | m2);
        r.write_control(0x8010);
        let mut v = 0;
        let mut vint = 0;
        for _ in 0..period {
            for h in 1..=342 {
                r.tick_pixel();
                if h == 0x10a {
                    v = if v == jump { target } else { (v + 1) & 511 };
                }
                assert_eq!(r.hv() >> 8, v & 255);
                if r.ipl() == 6 {
                    assert_eq!((h, v), (1, if m2 == 0 { 224 } else { 240 }));
                    vint += 1;
                    r.acknowledge(6);
                }
                if r.ipl() == 4 {
                    assert_eq!(h, 0x10a);
                    r.acknowledge(4);
                }
            }
        }
        assert_eq!((v, vint), (0, 1));
    }
}

#[test]
fn field_lengths_and_interlace_packing() {
    for region in [Region::Ntsc, Region::Pal] {
        for model in [PalInterlace::Alternate312And313, PalInterlace::Fixed313] {
            for mode in [2, 6] {
                let mut r = Raster::new(Config {
                    pal_interlace: model,
                    ..config(region)
                });
                r.write_control(0x8164);
                r.write_control(0x8c00 | mode);
                let mut edges = Vec::new();
                for line in 0..1100 {
                    if r.ipl() == 6 {
                        edges.push(line);
                        r.acknowledge(6);
                    }
                    for _ in 0..342 {
                        r.tick_pixel();
                    }
                    if line == 128 {
                        let expected = if mode == 2 { 128 } else { 3 };
                        assert_eq!(r.hv() >> 8, expected);
                    }
                }
                let lengths: Vec<_> = edges.windows(2).map(|w| w[1] - w[0]).collect();
                let expected = match (region, model) {
                    (Region::Ntsc, _) => [263, 262],
                    (Region::Pal, PalInterlace::Fixed313) => [313, 313],
                    (Region::Pal, PalInterlace::Alternate312And313) => [313, 312],
                };
                assert_eq!(lengths[..2], expected);
            }
        }
    }
}

#[test]
fn hint_reload_and_external_mask() {
    let mut r = Raster::new(config(Region::Ntsc));
    r.write_control(0x8164);
    r.write_control(0x8a01);
    r.write_control(0x8010);
    r.hl_falling();
    r.write_control(0x8b08);
    assert_eq!(r.ipl(), 0);
    r.hl_falling();
    assert_eq!(r.ipl(), 2);
    for _ in 0..0x10a {
        r.tick_pixel();
    }
    assert_eq!(r.ipl(), 4);
    r.acknowledge(4);
    assert_eq!(r.ipl(), 2);
    r.acknowledge(2);
    for _ in 0..342 {
        r.tick_pixel();
    }
    assert_eq!(r.ipl(), 0);
    for _ in 0..342 {
        r.tick_pixel();
    }
    assert_eq!(r.ipl(), 4);
}

#[test]
fn h40_half_pixel_blank_edges() {
    let mut r = Raster::new(config(Region::Ntsc));
    r.write_control(0x8144);
    r.write_control(0x8c81);
    for pixel in 0..420 {
        if pixel == 11 || pixel == 0x166 {
            let rising = pixel == 0x166;
            assert_eq!(r.read_raster_status(false) & 4 != 0, !rising);
            assert_eq!(r.read_raster_status(true) & 4 != 0, rising);
        }
        r.tick_pixel();
    }
}
