// SPDX-License-Identifier: MPL-2.0
//! Coverage added by review R3g1. Every expectation below is read from
//! `crates/top-vdp/src/lib.rs` and `crates/top-vdp/src/slots.rs`; the
//! section is named on each test. Tests that pin
//! a `single-source` or `consensus` default say so.
use std::num::NonZeroU64;
use top_state::{Form, MachineIdentity, Scratch, Stateful, Synced, decode, encode, size_bound};
use top_vdp::{
    Access, Config, Control, DmaPhase, Level4Ack, Line, PalInterlace, PortRead, Ports, Raster,
    Region, Width,
};

const SLOTS: &str = include_str!("../src/slots.rs");
fn spec_text() -> &'static str {
    static SPEC: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SPEC.get_or_init(|| {
        SLOTS
            .lines()
            .map(|line| {
                line.strip_prefix("//! ")
                    .or_else(|| line.strip_prefix("//!"))
                    .unwrap_or(line)
            })
            .collect::<Vec<_>>()
            .join("\n")
    })
}

fn config(region: Region, pal_interlace: PalInterlace, level4_ack: Level4Ack) -> Config {
    Config {
        region,
        pal_interlace,
        level4_ack,
    }
}
fn ntsc() -> Config {
    config(Region::Ntsc, PalInterlace::Fixed313, Level4Ack::Horizontal)
}
fn raster(cfg: Config, regs: &[u16]) -> Raster {
    let mut r = Raster::new(cfg);
    for &w in regs {
        assert_eq!(r.write_control(w), Control::Register);
    }
    r
}
/// Mode 5, display on, increment 2.
fn ports() -> Ports {
    ports_with(&[0x8144, 0x8f02])
}
fn ports_with(regs: &[u16]) -> Ports {
    let mut p = Ports::new(ntsc(), 42);
    for &w in regs {
        assert_eq!(p.write_control(w), Control::Register);
    }
    p
}
fn command(p: &mut Ports, first: u16, second: u16) {
    assert_eq!(p.write_control(first), Control::FirstWord);
    assert!(matches!(p.write_control(second), Control::Command { .. }));
}
/// VRAM, CRAM, VSRAM in `blocks` order.
fn memories(p: &Ports) -> [Vec<u8>; 3] {
    let mut out: [Vec<u8>; 3] = Default::default();
    let mut i = 0;
    p.blocks(|b| {
        out[i] = b.bytes().to_vec();
        i += 1;
    });
    out
}
fn word(bytes: &[u8], index: usize) -> u16 {
    u16::from_be_bytes([bytes[2 * index], bytes[2 * index + 1]])
}
fn drain(p: &mut Ports) {
    for _ in 0..16 {
        p.service_slot(Access::External);
    }
    assert_ne!(p.read_status(0, false) & 0x200, 0, "FIFO did not drain");
}
fn line_pixels(width: Width) -> u16 {
    2 * width.slot_count()
}
fn v_step(width: Width) -> u16 {
    match width {
        Width::H32 => 0x10a,
        Width::H40 => 0x14a,
    }
}
/// Internal H after `pixel` steps from H = 0 (Horizontal counter: the H32
/// counter jumps `0x127` → `0x1D2`, the H40 counter `0x16C` → `0x1C9`).
fn internal_h(width: Width, pixel: u16) -> u16 {
    let (last, hole) = match width {
        Width::H32 => (0x127, 0x1d2 - 0x128),
        Width::H40 => (0x16c, 0x1c9 - 0x16d),
    };
    if pixel > last { pixel + hole } else { pixel }
}
/// An interlaced field: `odd` is status bit 4 at the moment of the jump;
/// `alternate` selects the Exodus PAL model.
#[derive(Clone, Copy)]
struct Field {
    alternate: bool,
    odd: bool,
}
/// Next internal V from the Vertical counter tables; `None` is progressive.
fn next_v(region: Region, v30: bool, field: Option<Field>, v: u16) -> u16 {
    let odd = field.is_some_and(|f| f.odd);
    let alt = field.is_some_and(|f| f.alternate);
    let (last, target) = match (region, v30) {
        (Region::Ntsc, false) => (0xea, if odd { 0x1e4 } else { 0x1e5 }),
        (Region::Ntsc, true) => (0x1ff, 0),
        (Region::Pal, false) if alt => (0x101, if odd { 0x1c9 } else { 0x1ca }),
        (Region::Pal, false) => (0x102, 0x1ca),
        (Region::Pal, true) if alt => (0x109, if odd { 0x1d1 } else { 0x1d2 }),
        (Region::Pal, true) => (0x10a, 0x1d2),
    };
    if v == last { target } else { (v + 1) & 511 }
}

// ---------------------------------------------------------------- Slot schedule

#[test]
fn active_line_counts_and_source_slots() {
    // Slot schedule: H40 18 external, 5 refresh, 40 `s`, 20 `S`; H32 16/4/32/16.
    // FIFO: the slot after a refresh is no DMA source; source reads are not
    // limited to `~`. So an active line has slots − 2 × refresh source slots.
    for (width, ext, refresh, s, big_s) in
        [(Width::H40, 18, 5, 40, 20), (Width::H32, 16, 4, 32, 16)]
    {
        let n = width.slot_count();
        let count = |a| {
            (0..n)
                .filter(|&i| width.access(i, Line::Active) == Some(a))
                .count()
        };
        assert_eq!(
            (
                count(Access::External),
                count(Access::Refresh),
                count(Access::SpritePattern),
                count(Access::SpriteAttributes)
            ),
            (ext, refresh, s, big_s)
        );
        let sources = (0..n)
            .filter(|&i| width.dma_source_slot(i, Line::Active) == Some(true))
            .count();
        assert_eq!(sources, usize::from(n) - 2 * refresh);
        assert_eq!(width.access(n, Line::Active), None);
        assert_eq!(width.dma_source_slot(n, Line::Inactive), None);
    }
}

#[test]
fn blanking_transition_rows_have_the_documented_slot_budget() {
    // Slot schedule, "Where the schedule switches" (claim 40, die analysis):
    // the column changes at slot 179 (H40) / 147 (H32), inside the sprite burst.
    // Counts are (external, refresh, sprite pattern).
    for (width, line, expected) in [
        (Width::H40, Line::LastActive, (48, 5, 10)),
        (Width::H32, Line::LastActive, (38, 4, 10)),
        (Width::H40, Line::FirstBlank, (204, 6, 0)),
        (Width::H32, Line::FirstBlank, (166, 5, 0)),
        (Width::H40, Line::BeforePrefetch, (174, 6, 30)),
        (Width::H32, Line::BeforePrefetch, (144, 5, 22)),
    ] {
        let count = |access| {
            (0..width.slot_count())
                .filter(|&slot| width.access(slot, line) == Some(access))
                .count()
        };
        let got = (
            count(Access::External),
            count(Access::Refresh),
            count(Access::SpritePattern),
        );
        assert_eq!(got, expected, "{width:?} {line:?}");
    }
}

#[test]
fn line_kind_tracks_v_through_the_frame() {
    // Slot schedule, "Which lines use which column": active rows and 0x1FF use
    // the active column, the first blank row is its own case (claim 40), the
    // rest and every row with the display disabled use the inactive column.
    for (region, v30, display) in [
        (Region::Ntsc, false, true),
        (Region::Ntsc, true, true),
        (Region::Pal, false, true),
        (Region::Pal, true, true),
        (Region::Ntsc, false, false),
    ] {
        let reg1 = 0x8104 | if v30 { 8 } else { 0 } | if display { 0x40 } else { 0 };
        let active = if v30 { 240 } else { 224 };
        let mut r = raster(
            config(region, PalInterlace::Fixed313, Level4Ack::Horizontal),
            &[reg1],
        );
        let mut v = 0u16;
        let frame = match (region, v30) {
            (Region::Ntsc, false) => 262,
            (Region::Ntsc, true) => 512,
            _ => 313,
        };
        for _ in 0..frame {
            for pixel in 1..=342 {
                r.tick_pixel();
                if pixel == 0x10a {
                    v = next_v(region, v30, None, v);
                }
                let expected = if !display {
                    Line::Inactive
                } else if v == active - 1 {
                    Line::LastActive
                } else if v == 510 {
                    Line::BeforePrefetch
                } else if v < active || v == 0x1ff {
                    Line::Active
                } else if v == active {
                    Line::FirstBlank
                } else {
                    Line::Inactive
                };
                assert_eq!(r.line(), expected, "{region:?} v30={v30} v={v:#x}");
            }
        }
        assert_eq!(v, 0);
    }
}

#[test]
fn h40_external_slot_display_x_column() {
    // Slot schedule, external-slot table: slot E at display X; X = 0 is the
    // first active pixel, internal H 0x01A (Horizontal sections).
    let table = spec_text()
        .split_once("| E | slot | display X (derived) | visibility |")
        .unwrap()
        .1;
    let mut rows = 0;
    for row in table.lines().skip(2).take_while(|l| l.starts_with("| ")) {
        let c: Vec<_> = row.trim_matches('|').split('|').map(str::trim).collect();
        let slot: u16 = c[1].parse().unwrap();
        let x: i32 = c[2].parse().unwrap();
        let pixel = u16::try_from(x + 0x1a - 2).unwrap();
        let mut r = raster(ntsc(), &[0x8144, 0x8c81]);
        for _ in 0..pixel {
            r.tick_pixel();
        }
        assert_eq!(r.h40_slot(), Some(slot), "E row slot {slot} X {x}");
        r.tick_pixel();
        assert_eq!(r.h40_slot(), None, "second pixel of slot {slot}");
        rows += 1;
    }
    assert_eq!(rows, 18);
    // This accessor is H40-specific.
    assert_eq!(raster(ntsc(), &[0x8144]).h40_slot(), None);
}

// ---------------------------------------------------------------- Clocks

#[test]
fn clock_select_line_lengths() {
    // Clocks, fast clock-select table: fast H40 is 3360 master clocks with no
    // stretch; fast H32 is unsettled (U-0118) and must not invent a length.
    let mut r = raster(ntsc(), &[0x8144, 0x8c01]);
    assert_eq!(r.width(), Width::H40);
    let mut total = 0u32;
    for _ in 0..420 {
        let clocks = r.pixel_master_clocks().unwrap();
        assert_eq!(clocks, 8);
        total += u32::from(clocks);
        r.tick_pixel();
    }
    assert_eq!((total, r.hv() & 0xff), (3360, 0));
    let r = raster(ntsc(), &[0x8144, 0x8c80]);
    assert_eq!((r.width(), r.pixel_master_clocks()), (Width::H32, None));
    // Normal H32: every pixel is 10 master clocks, no stretched sub-region.
    let mut r = raster(ntsc(), &[0x8144]);
    for _ in 0..342 {
        assert_eq!(r.pixel_master_clocks(), Some(10));
        r.tick_pixel();
    }
}

// ---------------------------------------------------------------- Horizontal

#[test]
fn hblank_status_over_a_whole_line() {
    // Horizontal counter events: H32 sets 0x125→0x126, clears 0x009→0x00A.
    // H40 sets at 0x166.5 and clears at 0x00B.5.
    for (width, mode) in [(Width::H32, 0), (Width::H40, 0x81)] {
        let mut r = raster(ntsc(), &[0x8144, 0x8c00 | mode]);
        for pixel in 0..line_pixels(width) {
            let h = internal_h(width, pixel);
            for half in [false, true] {
                let blank = match width {
                    Width::H32 => !(0x00a..=0x125).contains(&h),
                    Width::H40 => {
                        let twice = 2 * h + u16::from(half);
                        !(2 * 0xb + 1..2 * 0x166 + 1).contains(&twice)
                    }
                };
                assert_eq!(
                    r.read_raster_status(half) & 4 != 0,
                    blank,
                    "{width:?} h={h:#x} half={half}"
                );
            }
            r.tick_pixel();
        }
    }
}

#[test]
fn v_increment_hint_and_vint_positions_in_both_widths() {
    // Horizontal counter events: V increments and HINT is flagged on the same
    // transition, 0x109→0x10A (H32) or 0x149→0x14A (H40). VINT is flagged on
    // 0x000→0x001 of the first blank line.
    for (width, mode) in [(Width::H32, 0), (Width::H40, 0x81)] {
        let mut r = raster(ntsc(), &[0x8164, 0x8c00 | mode, 0x8010, 0x8a00]);
        let mut v = 0u16;
        let mut vints = 0;
        let mut hints = 0;
        for _ in 0..262 {
            for pixel in 1..=line_pixels(width) {
                r.tick_pixel();
                let h = internal_h(width, pixel % line_pixels(width));
                if h == v_step(width) {
                    v = next_v(Region::Ntsc, false, None, v);
                }
                assert_eq!(r.hv() >> 8, v & 0xff, "{width:?} h={h:#x}");
                match r.ipl() {
                    6 => {
                        assert_eq!((v, h), (224, 1));
                        vints += 1;
                        r.acknowledge(6);
                    }
                    4 => {
                        assert_eq!(h, v_step(width));
                        hints += 1;
                        r.acknowledge(4);
                    }
                    0 => (),
                    other => panic!("unexpected ipl {other}"),
                }
            }
        }
        // Lines 0..=223 plus line 0x1FF decrement; the first frame from power
        // on also fires on line 0 because the counter starts at 0.
        assert_eq!((vints, hints), (1, 225), "{width:?}");
    }
}

// ---------------------------------------------------------------- Vertical

/// Internal V of a pair of rasters stepped together in interlace modes 01 and
/// 11: mode 01 carries bit 8 in external bit 0, mode 11 carries bits 7–0.
fn interlaced_v(mode1: &Raster, mode2: &Raster) -> u16 {
    let e1 = mode1.hv() >> 8;
    let e2 = mode2.hv() >> 8;
    ((e1 & 1) << 8) | ((e2 & 1) << 7) | (e2 >> 1)
}

#[test]
fn interlace_jumps_and_field_lengths_line_by_line() {
    // Vertical counter, interlace rows: NTSC odd field inserts 0x1E4; PAL has
    // two models (single-source each, U-0115), selected by configuration.
    for (region, v30) in [
        (Region::Ntsc, false),
        (Region::Pal, false),
        (Region::Pal, true),
    ] {
        for model in [PalInterlace::Fixed313, PalInterlace::Alternate312And313] {
            let cfg = config(region, model, Level4Ack::Horizontal);
            let reg1 = 0x8144 | if v30 { 8 } else { 0 };
            let mut m1 = raster(cfg, &[reg1, 0x8c02]);
            let mut m2 = raster(cfg, &[reg1, 0x8c06]);
            let mut v = 0u16;
            let mut lengths = Vec::new();
            let mut length = 0;
            for _ in 0..4 * 313 {
                for pixel in 1..=342 {
                    m1.tick_pixel();
                    m2.tick_pixel();
                    if pixel == 0x10a {
                        let odd = m1.read_raster_status(false) & 16 != 0;
                        assert_eq!(odd, m2.read_raster_status(false) & 16 != 0);
                        let alternate = model == PalInterlace::Alternate312And313;
                        v = next_v(region, v30, Some(Field { alternate, odd }), v);
                        length += 1;
                        if v == 0 {
                            lengths.push((odd, length));
                            length = 0;
                        }
                    }
                    assert_eq!(interlaced_v(&m1, &m2), v, "{region:?} {model:?}");
                }
            }
            for &(odd, n) in &lengths[1..] {
                let expected = match (region, model, odd) {
                    (Region::Ntsc, _, true) => 263,
                    (Region::Ntsc, _, false) => 262,
                    (Region::Pal, PalInterlace::Fixed313, _)
                    | (Region::Pal, PalInterlace::Alternate312And313, true) => 313,
                    (Region::Pal, PalInterlace::Alternate312And313, false) => 312,
                };
                assert_eq!(n, expected, "{region:?} v30={v30} {model:?} odd={odd}");
            }
            // Fields alternate.
            assert!(lengths.windows(2).all(|w| w[0].0 != w[1].0));
        }
    }
}

#[test]
fn external_v_packing_for_every_line() {
    // Vertical counter, external V table. NTSC V30 runs 0..=0x1FF with no jump,
    // so every 9-bit value is visited.
    for lsm in 0..4u16 {
        let mut r = raster(ntsc(), &[0x814c, 0x8c00 | (lsm << 1)]);
        for v in 0..512u16 {
            let expected = match lsm {
                1 => (v & 0xfe) | (v >> 8),
                3 => {
                    let s = v << 1;
                    (s & 0xfe) | ((s >> 8) & 1)
                }
                // 00 progressive; 10 is unknown and treated as progressive (U-0108).
                _ => v & 0xff,
            };
            assert_eq!(r.hv() >> 8, expected, "lsm={lsm} v={v:#x}");
            for _ in 0..342 {
                r.tick_pixel();
            }
        }
    }
}

#[test]
fn odd_flag_toggles_on_first_blank_line_only_in_interlace() {
    // Vertical counter: the odd flag toggles at H 0x001→0x002 on line 0xE0
    // (V28) or 0xF0 (V30); status bit 4 is meaningful only in interlace.
    for (reg1, first_blank) in [(0x8144u16, 0xe0u16), (0x814c, 0xf0)] {
        for lsm in [0u16, 1, 3] {
            let mut r = raster(ntsc(), &[reg1, 0x8c00 | (lsm << 1)]);
            let mut toggles = Vec::new();
            let mut odd = false;
            let mut v = 0u16;
            for _ in 0..1600 {
                for pixel in 1..=342u16 {
                    r.tick_pixel();
                    if pixel == 0x10a {
                        v = (r.hv() >> 8) & 0xff;
                    }
                    let now = r.read_raster_status(false) & 16 != 0;
                    if now != odd {
                        toggles.push((v, pixel % 342));
                        odd = now;
                    }
                }
            }
            if lsm == 0 {
                assert!(toggles.is_empty());
            } else {
                let packed = if lsm == 3 {
                    let s = first_blank << 1;
                    (s & 0xfe) | (s >> 8)
                } else {
                    first_blank
                };
                assert!(toggles.len() >= 3);
                assert!(toggles.iter().all(|&t| t == (packed, 2)), "{toggles:?}");
            }
        }
    }
}

#[test]
fn vblank_flag_edges_and_display_force() {
    // Vertical counter, V blank flag: set on (active−1)→active, cleared on
    // 0x1FE→0x1FF. Status: bit 3 is also forced while the display is off.
    for (region, v30) in [
        (Region::Ntsc, false),
        (Region::Ntsc, true),
        (Region::Pal, false),
        (Region::Pal, true),
    ] {
        let reg1 = 0x8144 | if v30 { 8 } else { 0 };
        let active = if v30 { 240 } else { 224 };
        let cfg = config(region, PalInterlace::Fixed313, Level4Ack::Horizontal);
        let mut p = Ports::new(cfg, 1);
        p.write_control(reg1);
        let mut v = 0u16;
        let frame = if region == Region::Pal {
            313
        } else if v30 {
            512
        } else {
            262
        };
        for _ in 0..frame {
            for pixel in 1..=342 {
                p.tick_pixel();
                if pixel == 0x10a {
                    v = next_v(region, v30, None, v);
                }
                let status = p.read_status(0, false);
                assert_eq!(status & 1, u16::from(region == Region::Pal));
                let vblank = v >= active && v != 0x1ff;
                assert_eq!(status & 8 != 0, vblank, "{region:?} v30={v30} v={v:#x}");
            }
        }
        // Display disabled on an active line forces bit 3 at once (U-0001
        // leaves mid-line timing open; the adopted model is immediate).
        assert_eq!(p.read_status(0, false) & 8, 0);
        p.write_control(reg1 & !0x40);
        assert_ne!(p.read_status(0, false) & 8, 0);
        p.write_control(reg1);
        assert_eq!(p.read_status(0, false) & 8, 0);
    }
}

// ---------------------------------------------------------------- Interrupts

fn run_to_vint(r: &mut Raster) {
    for _ in 0..262 * 342 {
        r.tick_pixel();
        if r.read_raster_status(false) & 0x80 != 0 {
            return;
        }
    }
    panic!("no vertical interrupt");
}

#[test]
fn vint_pending_is_independent_of_its_enable() {
    // Interrupts: pending is set when V blank sets; status bit 7 becomes 1 at
    // the same transition; the level is "pending and enabled".
    let mut r = raster(ntsc(), &[0x8144]);
    run_to_vint(&mut r);
    assert_eq!((r.hv() >> 8, r.hv() & 0xff), (224, 0));
    assert_eq!(r.ipl(), 0);
    r.write_control(0x8164);
    assert_eq!(r.ipl(), 6);
    r.acknowledge(6);
    assert_eq!((r.ipl(), r.read_raster_status(false) & 0x80), (0, 0));
}

#[test]
fn hint_counter_sweep() {
    // Interrupts, horizontal: decrement on each active line and on 0x1FF; on
    // decrement from 0 set pending and reload from $0A. Every other line reloads
    // without decrementing (consensus effect, U-0119 boundary adopted).
    for (reg1, active) in [(0x8154u16, 224u16), (0x815c, 240)] {
        let decrementing = active + 1; // 0x1FF, then 0..active
        for reload in [0u16, 1, 2, 3, 7, 100, active - 1, active, 255] {
            let mut r = raster(ntsc(), &[reg1, 0x8010, 0x8a00 | reload]);
            let mut v = 0u16;
            let v30 = active == 240;
            let frame = if v30 { 512 } else { 262 };
            let mut fired = Vec::new();
            for f in 0..2 {
                for _ in 0..frame {
                    for pixel in 1..=342 {
                        r.tick_pixel();
                        if pixel == 0x10a {
                            let left = v;
                            v = next_v(Region::Ntsc, v30, None, v);
                            if r.ipl() == 4 {
                                r.acknowledge(4);
                                if f == 1 {
                                    fired.push(left);
                                }
                            }
                        }
                        assert_eq!(r.ipl(), 0);
                    }
                }
            }
            // Order of decrementing lines in a frame: 0x1FF first, then 0..active.
            let order = |line: u16| if line == 0x1ff { 0 } else { line + 1 };
            let expected: Vec<u16> = (0..decrementing)
                .filter(|j| j % (reload + 1) == reload)
                .map(|j| if j == 0 { 0x1ff } else { j - 1 })
                .collect();
            let mut got = fired.clone();
            got.sort_by_key(|&l| order(l));
            assert_eq!(got, expected, "active={active} $0A={reload}");
        }
    }
}

#[test]
fn hint_pending_survives_its_mask() {
    let mut r = raster(ntsc(), &[0x8144, 0x8a00]);
    for _ in 0..0x10a {
        r.tick_pixel();
    }
    assert_eq!(r.ipl(), 0);
    r.write_control(0x8010);
    assert_eq!(r.ipl(), 4);
}

#[test]
fn ipl_priority_and_level4_acknowledge_quirk() {
    // Interrupts: levels 6 > 4 > 2; level-4 acknowledge with both V and H
    // pending is U-0103, selectable.
    for quirk in [Level4Ack::Horizontal, Level4Ack::VerticalIfBoth] {
        let mut r = raster(
            config(Region::Ntsc, PalInterlace::Fixed313, quirk),
            &[0x8164, 0x8010, 0x8a00, 0x8b08],
        );
        r.hl_falling();
        assert_eq!(r.ipl(), 2);
        // Line 223's HINT and line 224's VINT both pend.
        run_to_vint(&mut r);
        assert_eq!(r.ipl(), 6);
        r.acknowledge(4);
        match quirk {
            Level4Ack::Horizontal => {
                assert_eq!(r.ipl(), 6);
                r.acknowledge(6);
                assert_eq!(r.ipl(), 2);
            }
            Level4Ack::VerticalIfBoth => {
                assert_eq!(r.ipl(), 4);
                assert_eq!(r.read_raster_status(false) & 0x80, 0);
                r.acknowledge(4);
                assert_eq!(r.ipl(), 2);
            }
        }
        r.acknowledge(2);
        assert_eq!(r.ipl(), 0);
        // With only the vertical interrupt pending, a level-4 acknowledge
        // clears nothing: the quirk needs both pending.
        let mut r = raster(
            config(Region::Ntsc, PalInterlace::Fixed313, quirk),
            &[0x8144, 0x8aff],
        );
        for _ in 0..342 {
            r.tick_pixel();
        }
        r.acknowledge(4); // line 0's HINT from the power-on count of 0
        run_to_vint(&mut r);
        r.acknowledge(4);
        assert_ne!(r.read_raster_status(false) & 0x80, 0, "{quirk:?}");
    }
}

#[test]
fn external_interrupt_and_hv_latch_rules() {
    // Register $00 bit 1: a rising edge copies HV; HL recaptures only while
    // armed; clearing the bit returns the live counter. Interrupts: HL sets
    // pending only while IE2 is enabled.
    let mut r = raster(ntsc(), &[0x8144]);
    for _ in 0..40 {
        r.tick_pixel();
    }
    r.hl_falling();
    assert_eq!(r.ipl(), 0);
    assert_eq!(r.hv(), 20);
    r.write_control(0x8002);
    for _ in 0..40 {
        r.tick_pixel();
    }
    assert_eq!(r.hv(), 20);
    // No new rising edge: no new copy.
    r.write_control(0x8002);
    assert_eq!(r.hv(), 20);
    r.hl_falling();
    assert_eq!(r.hv(), 40);
    r.write_control(0x8000);
    for _ in 0..2 {
        r.tick_pixel();
    }
    assert_eq!(r.hv(), 41);
    r.hl_falling();
    r.write_control(0x8002);
    assert_eq!(r.hv(), 41);
}

// ---------------------------------------------------------------- Command port

#[test]
fn register_number_ignores_bit13_and_numbers_above_23() {
    // Registers: bit 13 ignored; $18–$1F writes are ignored.
    let mut p = ports_with(&[0x8144]);
    assert_eq!(p.write_control(0xaf04), Control::Register);
    for reg in 24..32u16 {
        assert_eq!(
            p.write_control(0x8000 | (reg << 8) | 0x81),
            Control::Ignored
        );
    }
    assert_eq!(p.raster().width(), Width::H32);
    command(&mut p, 0x4000, 0);
    p.write_data(0x1111);
    p.write_data(0x2222);
    drain(&mut p);
    let [vram, ..] = memories(&p);
    assert_eq!(word(&vram, 2), 0x2222);
}

#[test]
fn legacy_mode_cutoff_and_register_retention() {
    // Registers: outside Mode 5, numbers above $0A are ignored; values set in
    // Mode 5 are retained.
    let mut r = raster(ntsc(), &[0x8104, 0x8c81]);
    assert_eq!(r.write_control(0x8100), Control::Register);
    assert_eq!(r.write_control(0x8c00), Control::Ignored);
    assert_eq!(r.write_control(0x8b08), Control::Ignored);
    assert_eq!(r.write_control(0x8a05), Control::Register);
    assert_eq!(r.width(), Width::H40);
    assert_eq!(r.write_control(0x8104), Control::Register);
    assert_eq!(r.width(), Width::H40);
    r.hl_falling();
    assert_eq!(r.ipl(), 0, "IE2 write was ignored outside Mode 5");
}

#[test]
fn first_word_keeps_high_address_and_code_bits() {
    // Command port: the first word stores CD1–CD0 and A13–A0; A16–A14 and
    // CD5–CD2 keep their values. A status read clears the latch.
    let mut p = ports();
    command(&mut p, 0x4000, 0x0001); // VRAM write, A14 set
    assert_eq!(p.write_control(0x4010), Control::FirstWord);
    p.read_status(0, false);
    p.write_data(0xbeef);
    command(&mut p, 0x4000, 0x0010); // VSRAM write
    assert_eq!(p.write_control(0x4006), Control::FirstWord);
    p.read_status(0, false);
    p.write_data(0x0155);
    drain(&mut p);
    let [vram, _, scroll] = memories(&p);
    assert_eq!([vram[0x4011], vram[0x4010]], [0xbe, 0xef]);
    assert_eq!(word(&scroll, 3), 0x0155);
}

#[test]
fn data_port_accesses_clear_the_command_latch() {
    let mut p = ports();
    assert_eq!(p.write_control(0x4000), Control::FirstWord);
    p.write_data(0);
    assert_eq!(p.write_control(0x8f02), Control::Register);
    command(&mut p, 0, 0);
    assert_eq!(p.write_control(0x0000), Control::FirstWord);
    let _ = p.read_data();
    assert_eq!(p.write_control(0x8f02), Control::Register);
}

#[test]
fn address_increment_wraps_at_17_bits() {
    // Register $0F: the increment is added modulo 2^17. In the 64 KiB map the
    // DRAM ignores A16; in the 128 KiB map A16 is decoded (Model 1 remap).
    let mut p = ports_with(&[0x8144, 0x8f04]);
    command(&mut p, 0x7ffe, 0x0007);
    p.write_data(0x1234);
    p.write_data(0x5678);
    drain(&mut p);
    let [vram, ..] = memories(&p);
    assert_eq!([vram[0xffff], vram[0xfffe]], [0x12, 0x34]);
    assert_eq!([vram[0x0003], vram[0x0002]], [0x56, 0x78]);
    // 128 KiB mode, Kabuto's Model 1 remap from the 128 KiB mode section.
    let remap =
        |a: usize| (((a & 2) >> 1) ^ 1) | ((a & 0x400) >> 9) | (a & 0x3fc) | ((a & 0x1f800) >> 1);
    let mut p = ports_with(&[0x81c4, 0x8f04]);
    command(&mut p, 0x7ffe, 0x0003); // 0xfffe, A16 clear
    p.write_data(0x00a1);
    p.write_data(0x00b2); // 0x10002 after the 17-bit carry
    drain(&mut p);
    let [vram, ..] = memories(&p);
    assert_eq!(vram[remap(0xfffe)], 0xa1);
    assert_eq!(vram[remap(0x1_0002)], 0xb2);
    assert_ne!(remap(0x1_0002), remap(0x0002));
}

#[test]
fn every_invalid_read_code_locks_for_good() {
    // Command port, invalid read: CD4 set on a read code, or any code that is
    // not one of the four read rows, does not complete.
    for (first, second) in [
        (0x0000, 0x40), // 1 0000
        (0x0000, 0x50), // 1 0100
        (0x0000, 0x60), // 1 1000
        (0x0000, 0x70), // 1 1100
        (0x4000, 0x00), // VRAM write code
        (0xc000, 0x00), // CRAM write code
        (0x4000, 0x10), // VSRAM write code
        (0xc000, 0x10), // 0 0111
    ] {
        let mut p = ports();
        command(&mut p, first, second);
        assert_eq!(p.read_data(), PortRead::Locked, "{first:#x} {second:#x}");
        drain(&mut p);
        command(&mut p, 0, 0);
        p.service_slot(Access::External);
        p.service_slot(Access::External);
        assert_eq!(p.read_data(), PortRead::Locked);
    }
}

#[test]
fn read_prefetch_slot_costs() {
    // Command port: the prefetch uses a free slot, and a 64 KiB VRAM read takes
    // two byte fetches. CRAM, VSRAM, the 8-bit read and 128 KiB reads take one.
    for (regs, first, second, slots) in [
        (&[0x8144u16][..], 0x0000u16, 0x00u16, 2),
        (&[0x8144][..], 0x0000, 0x20, 1),
        (&[0x8144][..], 0x0000, 0x10, 1),
        (&[0x8144][..], 0x0000, 0x30, 1),
        (&[0x81c4][..], 0x0000, 0x00, 1),
    ] {
        let mut p = ports_with(regs);
        command(&mut p, first, second);
        for access in [
            Access::HScroll,
            Access::SpritePattern,
            Access::SpriteAttributes,
            Access::NameA,
            Access::PatternA,
            Access::NameB,
            Access::PatternB,
            Access::Refresh,
        ] {
            p.service_slot(access);
        }
        for _ in 0..slots {
            assert_eq!(p.read_data(), PortRead::Wait);
            p.service_slot(Access::External);
        }
        assert!(matches!(p.read_data(), PortRead::Word(_)));
    }
}

#[test]
fn absent_vsram_reads_fifo_residue_and_writes_do_not_wrap() {
    // DMA destinations: VSRAM past the populated words does not wrap into
    // VRAM. Command port: unused read bits come from FIFO residue
    // (single-source); absent words are U-0012.
    let mut p = ports();
    let before = memories(&p);
    command(&mut p, 0x4000 | 0x50, 0x10); // word 40
    p.write_data(0x0123);
    drain(&mut p);
    assert_eq!(memories(&p), before);
    command(&mut p, 0x0050, 0x10);
    p.service_slot(Access::External);
    assert_eq!(p.read_data(), PortRead::Word(0x0123));
}

// ---------------------------------------------------------------- FIFO

#[test]
fn fifo_entry_keeps_its_push_address_and_code() {
    // FIFO: each entry holds the address and code at push; the increment is
    // applied at push, not at the RAM write.
    let mut p = ports();
    command(&mut p, 0x4100, 0);
    p.write_data(0xaaaa);
    p.write_data(0xbbbb);
    command(&mut p, 0xc000, 0);
    p.write_data(0x0ccc);
    drain(&mut p);
    let [vram, cram, _] = memories(&p);
    assert_eq!((word(&vram, 0x80), word(&vram, 0x81)), (0xaaaa, 0xbbbb));
    assert_eq!(word(&cram, 0), 0x0ccc);
}

#[test]
fn only_external_slots_pop_and_destination_slot_costs() {
    // Slot schedule: FIFO pops only on `~`. FIFO: 64 KiB VRAM costs two slots
    // per word; CRAM, VSRAM and 128 KiB VRAM cost one.
    for (regs, first, second, per_word) in [
        (&[0x8144u16, 0x8f02][..], 0x4000u16, 0x00u16, 2),
        (&[0x8144, 0x8f02][..], 0xc000, 0x00, 1),
        (&[0x8144, 0x8f02][..], 0x4000, 0x10, 1),
        (&[0x81c4, 0x8f02][..], 0x4000, 0x00, 1),
    ] {
        let mut p = ports_with(regs);
        command(&mut p, first, second);
        for i in 0..4 {
            assert!(p.write_data(i));
        }
        for _ in 0..10 {
            for access in [
                Access::HScroll,
                Access::SpritePattern,
                Access::SpriteAttributes,
                Access::NameA,
                Access::PatternA,
                Access::NameB,
                Access::PatternB,
                Access::Refresh,
            ] {
                p.service_slot(access);
            }
        }
        assert_eq!(p.read_status(0, false) & 0x300, 0x100);
        let mut slots = 0;
        while p.read_status(0, false) & 0x200 == 0 {
            p.service_slot(Access::External);
            slots += 1;
        }
        assert_eq!(slots, 4 * per_word, "{first:#x} {second:#x} {regs:?}");
    }
}

// ---------------------------------------------------------------- DMA

fn dma_regs(p: &mut Ports, length: u16, source: u32, kind: u8) {
    let [l0, l1] = length.to_le_bytes();
    let [s0, s1, s2, _] = (source >> 1).to_le_bytes();
    for (reg, value) in [
        (0x13, l0),
        (0x14, l1),
        (0x15, s0),
        (0x16, s1),
        (0x17, (s2 & 0x7f) | (kind << 6)),
    ] {
        p.write_control(0x8000 | (reg << 8) | u16::from(value));
    }
}

#[test]
fn cd5_requires_dma_enable() {
    // Register $01 bit 4: CD5 is ignored while M1 is clear.
    let mut p = ports();
    dma_regs(&mut p, 4, 0x2000, 0);
    command(&mut p, 0xc000, 0x80);
    assert_eq!(p.dma_phase(), DmaPhase::Idle);
    assert!(!p.bus_request());
    assert_eq!(p.read_status(0, false) & 2, 0);
}

#[test]
fn bus_dma_to_cram_and_vsram_one_word_per_beat() {
    // 68k → VDP: source × 2, address + increment per beat, CRAM and VSRAM
    // destinations; the bus is held until the count reaches 0.
    for (first, second, mask, ram) in [
        (0xc002u16, 0x80u16, 0x0eeeu16, 1usize),
        (0x4002, 0x90, 0x03ff, 2),
    ] {
        let mut p = ports_with(&[0x8154, 0x8f02]);
        dma_regs(&mut p, 3, 0x20_0010, 0);
        command(&mut p, first, second);
        assert!(p.bus_request());
        let mut seen = Vec::new();
        for _ in 0..12 {
            p.service_bus_slot(Access::External, |a| {
                seen.push(a);
                Some(0xffff - u16::try_from(seen.len()).unwrap())
            });
        }
        assert!(!p.bus_request());
        assert_eq!(seen, [0x20_0010, 0x20_0012, 0x20_0014]);
        let mems = memories(&p);
        for i in 0..3 {
            assert_eq!(
                word(&mems[ram], 1 + i),
                (0xfffe - u16::try_from(i).unwrap()) & mask
            );
        }
        assert_eq!(p.read_status(0, false) & 0x202, 0x200);
    }
}

#[test]
fn bus_dma_pipeline_uses_wrapped_source_and_stops_at_full_fifo_or_release() {
    for (mode, first, second, fast) in [
        (0x8154, 0xc000, 0x80, true),
        (0x8154, 0x4000, 0x90, true),
        (0x81d4, 0x4000, 0x80, true),
        (0x8154, 0x4000, 0x80, false),
    ] {
        let mut p = ports_with(&[mode, 0x8f02]);
        dma_regs(&mut p, 5, 0x21_fffe, 0);
        command(&mut p, first, second);
        for _ in 0..6 {
            p.service_bus_slot(Access::NameA, |_| Some(0));
            match p.dma_length() {
                4 => assert_eq!(p.next_fast_dma_source(), fast.then_some(0x20_0000)),
                1 => assert_eq!(p.next_fast_dma_source(), None),
                _ => {}
            }
        }
        assert_eq!(p.dma_length(), 1);
        for _ in 0..2 {
            p.service_bus_slot(Access::External, |_| Some(0));
        }
        assert!(!p.bus_request());
        assert_eq!(p.next_fast_dma_source(), None);
    }
}

#[test]
fn bus_dma_source_registers_continue_after_a_transfer() {
    // 68k → VDP: only SA16–SA1 advance. Fill: the source registers still
    // advance once per beat.
    let mut p = ports_with(&[0x8154, 0x8f02]);
    dma_regs(&mut p, 2, 0x10_0000, 0);
    command(&mut p, 0xc000, 0x80);
    let mut seen = Vec::new();
    for _ in 0..8 {
        p.service_bus_slot(Access::External, |a| {
            seen.push(a);
            Some(0)
        });
    }
    // Fill of 3 bytes, then a one-word transfer without rewriting $15/$16.
    for w in [0x9303, 0x9400, 0x9780] {
        p.write_control(w);
    }
    command(&mut p, 0x4000, 0x80);
    p.write_data(0);
    for _ in 0..12 {
        p.service_slot(Access::External);
    }
    assert_eq!(p.dma_phase(), DmaPhase::Idle);
    for w in [0x9301, 0x9400, 0x9708] {
        p.write_control(w);
    }
    command(&mut p, 0xc000, 0x80);
    for _ in 0..8 {
        p.service_bus_slot(Access::External, |a| {
            seen.push(a);
            Some(0)
        });
    }
    assert_eq!(seen, [0x10_0000, 0x10_0002, 0x10_000a]);
}

/// Words a 68k→VDP DMA accepts per line in steady state.
fn bus_dma_rate(width: Width, line: Line, regs: &[u16], first: u16) -> u32 {
    let mut p = ports_with(regs);
    dma_regs(&mut p, 0, 0, 0);
    command(&mut p, first, 0x80);
    let mut per_line = Vec::new();
    for _ in 0..6 {
        let mut words = 0;
        for slot in 0..width.slot_count() {
            p.service_bus_slot(width.access(slot, line).unwrap(), |_| {
                words += 1;
                Some(0)
            });
        }
        per_line.push(words);
    }
    assert!(
        per_line[2..].windows(2).all(|w| w[0] == w[1]),
        "{per_line:?}"
    );
    per_line[5]
}

#[test]
fn bus_dma_throughput_per_line() {
    // 68k → VDP rate paragraph: inactive fast destination 198 (H40) / 161
    // (H32) under the six/five-refresh default (consensus); 64 KiB VRAM is
    // destination-bound at 204/2 = 102 and 166/2 = 83; active lines carry
    // 18/16 fast words and 9/8 64 KiB VRAM words.
    let cram = &[0x8154u16, 0x8f02][..];
    let vram = &[0x8154u16, 0x8f02][..];
    for (width, mode) in [(Width::H40, 0x8c81u16), (Width::H32, 0x8c00)] {
        let mut c = cram.to_vec();
        c.push(mode);
        let mut v = vram.to_vec();
        v.push(mode);
        let (fast_blank, slow_blank, fast_active, slow_active) = match width {
            Width::H40 => (198, 102, 18, 9),
            Width::H32 => (161, 83, 16, 8),
        };
        assert_eq!(bus_dma_rate(width, Line::Inactive, &c, 0xc000), fast_blank);
        assert_eq!(bus_dma_rate(width, Line::Inactive, &v, 0x4000), slow_blank);
        assert_eq!(bus_dma_rate(width, Line::Active, &c, 0xc000), fast_active);
        assert_eq!(bus_dma_rate(width, Line::Active, &v, 0x4000), slow_active);
    }
}

#[test]
fn fill_and_copy_rates_and_bus_use() {
    // Fill: one byte per external slot after the data-port word; no bus hold.
    // Copy: two slots per byte; no bus, no FIFO.
    for (width, mode) in [(Width::H40, 0x8c81u16), (Width::H32, 0x8c00)] {
        for line in [Line::Active, Line::Inactive] {
            let external = (0..width.slot_count())
                .filter(|&s| width.access(s, line) == Some(Access::External))
                .count();
            for copy in [false, true] {
                let mut p = ports_with(&[0x8154, 0x8f01, mode]);
                dma_regs(&mut p, 0, 0, if copy { 3 } else { 2 });
                command(&mut p, 0x4000, if copy { 0xc0 } else { 0x80 });
                if !copy {
                    p.write_data(0x5500);
                }
                let mut per_line = Vec::new();
                for _ in 0..4 {
                    let start = p.address() as usize;
                    for slot in 0..width.slot_count() {
                        p.service_bus_slot(width.access(slot, line).unwrap(), |_| {
                            panic!("fill/copy used the 68000 bus")
                        });
                        assert!(!p.bus_request());
                    }
                    per_line.push(p.address() as usize - start);
                }
                let expected = if copy { external / 2 } else { external };
                assert_eq!(per_line[3], expected, "{width:?} {line:?} copy={copy}");
            }
        }
    }
}

#[test]
fn fill_retargets_after_fifo_drain_with_m1_clear_or_cd5_clear() {
    // Single-source fill contract (reference 685). Exercise both ways of selecting
    // CRAM mid-fill, including XBAND's M1-clear sequence.
    for clear_m1 in [true, false] {
        let mut p = ports_with(&[0x8154, 0x8f01]);
        dma_regs(&mut p, 5, 0, 2);
        command(&mut p, 0x7ffe, 0x80);
        assert!(p.write_data(0xd35a));
        for _ in 0..5 {
            p.service_slot(Access::External);
        }
        assert_eq!((p.address(), p.dma_length()), (0x4000, 4));
        if clear_m1 {
            p.write_control(0x8144);
        }
        p.write_control(0x8f02);
        // Register-shaped first half restores latched A16..A14 even
        // after address increment crossed the 16 KiB boundary.
        assert_eq!(p.address(), 0xf02);
        p.service_slot(Access::External);
        assert_eq!(p.debug_view().vram[0xf03], 0xd3);
        command(&mut p, 0xc020, 0);
        assert_eq!(p.read_status(0, false) & 2 != 0, clear_m1);
        p.service_slot(Access::External);
        assert_eq!(p.debug_view().vram[0x21], 0xd3);
        assert_eq!((p.address(), p.dma_length()), (0x22, 2));
        assert!(p.data_ready(true));
        assert!(p.write_data(0x06ae));
        assert_eq!(
            p.dma_phase(),
            if clear_m1 {
                DmaPhase::AwaitFillWord
            } else {
                DmaPhase::Fill
            }
        );
        for _ in 0..3 {
            p.service_slot(Access::External);
            assert_eq!(p.dma_length(), 2);
        }
        assert_eq!(word(p.debug_view().cram, 0x11), 0x06ae);
        assert_eq!(p.dma_phase(), DmaPhase::Fill);
        for address in [0x24, 0x26] {
            p.service_slot(Access::External);
            assert_eq!(word(p.debug_view().cram, address / 2), 0);
        }
        assert_eq!((p.dma_phase(), p.address()), (DmaPhase::Idle, 0x28));
        assert_eq!(p.read_status(0, false) & 2, 0);
    }
}

#[test]
fn paused_fill_accepts_the_waiting_write_as_soon_as_one_entry_retires() {
    // Single-source fill contract. The fifth write need not wait for DMA,
    // or even for the other three queued writes to reach CRAM.
    let mut p = ports_with(&[0x8154, 0x8f02]);
    dma_regs(&mut p, 3, 0, 2);
    command(&mut p, 0xc000, 0x80);
    assert!(p.write_data(0x0e00));
    for _ in 0..4 {
        p.service_slot(Access::External);
    }
    assert_eq!(p.dma_length(), 2);
    for data in [0x0202, 0x0404, 0x0606, 0x0808] {
        assert!(p.write_data(data));
    }
    assert!(!p.data_ready(true));
    assert!(!p.write_data(0x0aaa));
    for _ in 0..3 {
        p.service_slot(Access::External);
    }
    assert!(p.data_ready(true));
    assert!(p.write_data(0x0aaa));
    for _ in 0..4 {
        p.service_slot(Access::External);
    }
    assert_eq!(p.dma_length(), 2);
    assert_eq!(p.dma_phase(), DmaPhase::Fill);
    // The fifth queued write reused the first queued write's ring slot.
    // The slot after it still contains the second queued write.
    for index in [7, 8] {
        p.service_slot(Access::External);
        assert_eq!(word(p.debug_view().cram, index), 0x0404);
    }
    assert_eq!(p.dma_phase(), DmaPhase::Idle);
}

#[test]
fn word_fills_use_both_lanes_of_the_next_push_slot_from_the_first_beat() {
    // Single-source (BlastEm), U-0101. Each generated word uses the same
    // retained slot even with A0 set or a stationary destination.
    for (first, second, mask) in [(0xc001, 0x80, 0x0eee), (0x4001, 0x90, 0x03ff)] {
        for inc in [0, 3] {
            for seeded in [true, false] {
                let mut p = ports_with(&[0x8154, 0x8f00 | inc]);
                if seeded {
                    command(&mut p, 0x4100, 0);
                    for data in [0x4444, 0x12a6, 0x6666, 0x8888] {
                        assert!(p.write_data(data));
                    }
                    drain(&mut p);
                }
                dma_regs(&mut p, 2, 0, 2);
                command(&mut p, first, second);
                assert!(p.write_data(0x0c5a));
                for _ in 0..3 {
                    p.service_slot(Access::External);
                }
                let read = |p: &Ports, a: u32| {
                    let v = p.debug_view();
                    word(
                        if first == 0xc001 { v.cram } else { v.vsram },
                        a as usize / 2,
                    )
                };
                assert_eq!(read(&p, 1), 0x0c5a & mask);
                assert_eq!(p.dma_length(), 2);
                for remaining in [1, 0] {
                    let address = p.address();
                    p.service_slot(Access::External);
                    assert_eq!(read(&p, address), if seeded { 0x12a6 & mask } else { 0 });
                    assert_eq!(p.address(), address + u32::from(inc));
                    assert_eq!(p.dma_length(), remaining);
                }
                assert_eq!(p.inspect_ports().registers[21], 2);
                assert_eq!(p.inspect_ports().code & 32, 0);
            }
        }
    }
}

#[test]
fn unpopulated_vsram_fill_beats_advance_through_the_index_wrap() {
    let mut p = ports_with(&[0x8154, 0x8f02]);
    dma_regs(&mut p, 2, 0, 2);
    command(&mut p, 0x407c, 0x90);
    let initial = p.debug_view().vsram.to_vec();
    assert!(p.write_data(0xffff));
    for _ in 0..4 {
        p.service_slot(Access::External);
    }
    assert_eq!(p.debug_view().vsram, initial);
    assert_eq!((p.address(), p.dma_length()), (128, 1));
    p.service_slot(Access::External);
    assert_eq!(word(p.debug_view().vsram, 0), 0);
    assert_eq!(&p.debug_view().vsram[2..], &initial[2..]);
    assert_eq!(p.inspect_ports().registers[21], 2);
    assert_eq!(p.dma_phase(), DmaPhase::Idle);
}

#[test]
fn vdp_file_schema_is_registered() {
    let digest = top_state::file::layout::<top_vdp::PortScalars>();
    top_state::file::assert_locked_layout(*b"VDP ", Ports::VERSION, digest);
}

#[test]
fn bus_dma_wide_vram_writes_only_remapped_low_lane() {
    let mut p = ports_with(&[0x81d4, 0x8f04]);
    dma_regs(&mut p, 2, 0x120, 0);
    command(&mut p, 0x4400, 0x84);
    let mut expected = memories(&p)[0].clone();
    expected[0x8003] = 0x56;
    expected[0x8007] = 0x58;
    for _ in 0..12 {
        p.service_bus_slot(Access::External, |addr| {
            Some(0xf056 + u16::try_from(addr - 0x120).unwrap())
        });
    }
    assert_eq!(p.dma_phase(), DmaPhase::Idle);
    assert_eq!(p.dma_length(), 0);
    assert_eq!(memories(&p)[0], expected);
}

#[test]
fn copy_lanes_with_increment() {
    // Copy: read (source) XOR 1, write (destination) XOR 1; source +1,
    // destination + increment; length counts bytes.
    let mut p = ports_with(&[0x8144, 0x8f02]);
    command(&mut p, 0x5000, 0);
    p.write_data(0x0102);
    p.write_data(0x0304);
    drain(&mut p);
    p.write_control(0x8154);
    for w in [0x9304, 0x9400, 0x9500, 0x9610, 0x97c0] {
        p.write_control(w);
    }
    command(&mut p, 0x2000, 0xc0);
    for _ in 0..8 {
        assert_ne!(p.dma_phase(), DmaPhase::Idle);
        p.service_slot(Access::External);
    }
    assert_eq!(p.dma_phase(), DmaPhase::Idle);
    let [vram, ..] = memories(&p);
    // Bytes at 0x1001, 0x1000, 0x1003, 0x1002 (01 02 03 04 in CPU order).
    assert_eq!(
        [vram[0x2001], vram[0x2003], vram[0x2005], vram[0x2007]],
        [0x01, 0x02, 0x03, 0x04]
    );
}

#[test]
fn undefined_dma_targets_are_surfaced_not_stubbed() {
    // U-0111 (read-code DMA) and the
    // deferred 128 KiB internal DMA stop in an observable state.
    for (regs, kind, first, second) in [
        (&[0x8154u16][..], 2u8, 0x0000u16, 0x80u16), // read-code fill
        (&[0x81d4][..], 2, 0x4000, 0x80),            // 128 KiB VRAM fill
        (&[0x8154][..], 0, 0x0000, 0x80),            // read-code 68k DMA
    ] {
        let mut p = ports_with(regs);
        dma_regs(&mut p, 4, 0, kind);
        command(&mut p, first, second);
        p.write_data(0x1234);
        for _ in 0..16 {
            p.service_slot(Access::External);
        }
        assert_eq!(p.dma_phase(), DmaPhase::Unsupported, "{regs:?} {kind}");
        assert!(!p.bus_request());
        assert_ne!(p.read_status(0, false) & 2, 0);
        assert_eq!(p.read_data(), PortRead::UnsupportedDma);
    }
}

#[test]
fn source_high_flag_rules() {
    // Register $17: bit 7 clear sets the flag; only a running DMA clears it;
    // a later VRAM address command while it is set is the hazard (U-0104).
    let mut p = ports();
    p.write_control(0x9780);
    command(&mut p, 0x4000, 0); // fill type: no flag
    p.write_control(0x9700);
    command(&mut p, 0xc000, 0); // CRAM: not a VRAM address command
    assert_eq!(p.write_control(0x4000), Control::FirstWord);
    assert_eq!(p.write_control(0x0000), Control::DmaSourceHazard);
    // A 68k DMA that runs clears it.
    let mut p = ports_with(&[0x8154, 0x8f02, 0x9301, 0x9400, 0x9700]);
    assert_eq!(p.write_control(0x4000), Control::FirstWord);
    assert!(matches!(p.write_control(0x80), Control::Command { .. }));
    for _ in 0..8 {
        p.service_bus_slot(Access::External, |_| Some(0));
    }
    command(&mut p, 0x4000, 0);
}

#[test]
fn source_high_hazard_covers_each_vram_access_code() {
    // The VRAM codes 0 (read), 1 (write) and 12 (8-bit read) are VRAM address
    // commands. CRAM and VSRAM codes 3, 4, 5 and 8 are not (U-0104).
    for (first, second, hazard) in [
        (0x0000, 0x0000, true),
        (0x4000, 0x0000, true),
        (0x0000, 0x0030, true),
        (0xc000, 0x0000, false),
        (0x0000, 0x0010, false),
        (0x4000, 0x0010, false),
        (0x0000, 0x0020, false),
    ] {
        let mut p = ports();
        p.write_control(0x9700);
        assert_eq!(p.write_control(first), Control::FirstWord);
        let event = p.write_control(second);
        assert_eq!(
            event == Control::DmaSourceHazard,
            hazard,
            "{first:04x} {second:04x}"
        );
    }
}

// ---------------------------------------------------------------- Reset, state

#[test]
fn power_on_state() {
    // Reset and power-on: display disabled, DMA idle, latch clear, FIFO empty;
    // RAM is a seeded fixture, not zero.
    let mut p = Ports::new(ntsc(), 7);
    assert_eq!(p.read_status(0, false) & 0x3ff, 0x200 | 8 | 4);
    assert_eq!(p.dma_phase(), DmaPhase::Idle);
    assert_eq!(p.write_control(0x8104), Control::Register);
    let a = memories(&Ports::new(ntsc(), 7));
    assert_eq!(memories(&p), a);
    assert_ne!(memories(&Ports::new(ntsc(), 8)), a);
    assert!(a.iter().all(|m| m.iter().any(|&b| b != 0)));
    assert_eq!(a.map(|m| m.len()), [65_536, 128, 80]);
}

fn identity() -> MachineIdentity<'static> {
    MachineIdentity {
        fingerprint: [3; 16],
        behaviour_epoch: 1,
        tables: 0,
        continuations: &[],
        host_event_capacity: 0,
    }
}

/// One step of a deterministic workload that keeps DMA, reads and the raster busy.
fn step(p: &mut Ports, i: u32) {
    let width = p.raster().width();
    let slot = u16::try_from(i % u32::from(width.slot_count())).unwrap();
    let line = p.raster().line();
    let access = width.access(slot, line).unwrap_or(Access::External);
    p.service_bus_slot(access, |a| {
        (i % 3 != 0).then_some(u16::try_from((a >> 1) & 0xffff).unwrap())
    });
    p.tick_pixel();
    p.tick_pixel();
    if i % 97 == 0 {
        p.hl_falling();
    }
    if i % 131 == 0 {
        p.acknowledge(4);
        p.acknowledge(6);
    }
}

#[test]
fn restore_mid_dma_and_prefetch_replays_exactly() {
    // State: a positional save taken in every DMA phase and mid byte-fetch
    // replays identically.
    type Setup = fn(&mut Ports);
    let setups: [(&str, Setup, DmaPhase); 5] = [
        (
            "bus",
            |p| {
                dma_regs(p, 300, 0x1000, 0);
                command(p, 0x4000, 0x80);
            },
            DmaPhase::Bus,
        ),
        (
            "fill",
            |p| {
                dma_regs(p, 300, 0, 2);
                command(p, 0x4000, 0x80);
                p.write_data(0x7700);
            },
            DmaPhase::Fill,
        ),
        (
            "copy",
            |p| {
                dma_regs(p, 300, 0x2000, 3);
                command(p, 0x4000, 0xc0);
            },
            DmaPhase::CopyWrite,
        ),
        (
            "await fill word",
            |p| {
                dma_regs(p, 3, 0, 2);
                command(p, 0x4000, 0x80);
            },
            DmaPhase::AwaitFillWord,
        ),
        (
            "vram byte fetch",
            |p| {
                command(p, 0x0000, 0);
            },
            DmaPhase::Idle,
        ),
    ];
    for (name, setup, phase) in setups {
        let mut p = ports_with(&[0x8154, 0x8f02, 0x8c86, 0x8a03, 0x8b08, 0x8030]);
        setup(&mut p);
        let mut i = 0;
        while p.dma_phase() != phase || (name == "copy" && i < 5) {
            step(&mut p, i);
            i += 1;
            assert!(i < 10_000, "{name} never reached {phase:?}");
        }
        if name == "vram byte fetch" {
            p.service_slot(Access::External);
        }
        let mut m = Synced::new(p, NonZeroU64::MIN, &identity()).unwrap();
        let mut wire = vec![0; size_bound(&m)];
        let mut scratch = Scratch::new(m.sys.scalars());
        encode(&m, Form::Positional, &mut wire, &mut scratch).unwrap();
        let run = |m: &mut Synced<Ports>| {
            let mut words = Vec::new();
            for j in 0..20_000 {
                step(&mut m.sys, j);
                if j % 50 == 0 {
                    words.push(m.sys.read_data());
                    words.push(PortRead::Word(m.sys.read_status(0, false)));
                    words.push(PortRead::Word(m.sys.raster().hv()));
                }
            }
            (m.sys.scalars(), memories(&m.sys), words)
        };
        let first = run(&mut m);
        decode(&mut m, Form::Positional, &wire, &mut scratch).unwrap();
        assert_eq!(run(&mut m), first, "{name}");
    }
}

#[test]
fn copy_uses_cd4_and_ignores_every_issuable_low_code() {
    for low in (0..16u16).filter(|c| c & 3 != 2) {
        let mut p = ports_with(&[0x8154, 0x8f02]);
        command(&mut p, 0x4000, 0);
        p.write_data(0x1234);
        drain(&mut p);
        dma_regs(&mut p, 1, 0, 3);
        let first = ((low & 3) << 14) | 0x100;
        let second = 0x80 | ((low & 0xc) << 2);
        let before = memories(&p);
        p.write_control(first);
        assert_eq!(p.write_control(second), Control::CopyWithoutCd4);
        assert_eq!(
            p.read_status(0, false) & 2,
            0,
            "a copy that never starts must not stay busy"
        );
        for _ in 0..4 {
            p.service_slot(Access::External);
        }
        assert_eq!(memories(&p), before);
        command(&mut p, first, second | 0x40);
        p.service_slot(Access::External);
        p.service_slot(Access::External);
        assert_eq!(p.dma_phase(), DmaPhase::Idle);
        let mut expected = before;
        expected[0][0x101] = 0x12;
        assert_eq!(memories(&p), expected);
    }
}
