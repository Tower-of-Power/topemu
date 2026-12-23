// SPDX-License-Identifier: MPL-2.0
//! Native 68000 session with M5 clear. Expected values come from the header
//! of `crates/top-vdp/src/mode4.rs`, section "Native 68000 session".
use top_bus::av::PixelCode;
use top_vdp::{
    Access, Config, Control, DmaPhase, Level4Ack, PalInterlace, PortRead, Ports, Raster, Region,
    VideoHacks,
};

const fn config(region: Region) -> Config {
    Config {
        region,
        pal_interlace: PalInterlace::Fixed313,
        level4_ack: Level4Ack::Horizontal,
    }
}

/// Mode 5 with DMA enabled, the display off and the given increment.
fn ports(increment: u16) -> Ports {
    let mut p = Ports::new(config(Region::Ntsc), 42);
    p.write_control(0x8114);
    p.write_control(0x8f00 | increment);
    p
}

fn command(p: &mut Ports, first: u16, second: u16) {
    assert_eq!(p.write_control(first), Control::FirstWord);
    p.write_control(second);
}

fn external(p: &mut Ports, slots: usize) {
    for _ in 0..slots {
        p.service_slot(Access::External);
    }
}

/// VRAM word at an even Mode 5 byte address.
fn vram(p: &Ports, address: usize) -> u16 {
    let ram = p.debug_view().vram;
    u16::from_be_bytes([ram[address ^ 1], ram[address]])
}

fn cram(p: &Ports, index: usize) -> u16 {
    let ram = p.debug_view().cram;
    u16::from_be_bytes([ram[index * 2], ram[index * 2 + 1]])
}

fn vsram(p: &Ports, index: usize) -> u16 {
    let ram = p.debug_view().vsram;
    u16::from_be_bytes([ram[index * 2], ram[index * 2 + 1]])
}

/// Logical Mode 4 address and the Mode 5 name of the same byte.
const ORDER: [(u16, u16); 7] = [
    (0x0000, 0x0000),
    (0x0002, 0x0004),
    (0x01fe, 0x03fc),
    (0x0200, 0x0002),
    (0x0400, 0x0400),
    (0x2a34, 0x286a),
    (0x3ffe, 0x3ffe),
];

/// Starts of the slots that serve the port over one line from H = 0. A fill
/// writes one byte in each of them.
fn served_slots(p: &mut Ports) -> Vec<u16> {
    let mut served = Vec::new();
    let mut h = 0;
    for _ in 0..342 {
        let before = p.fifo_view().dma_length;
        let dot = p.step_video(VideoHacks::STRICT, &mut (), |_| None).unwrap();
        assert_eq!(dot.hack, VideoHacks::STRICT);
        if p.fifo_view().dma_length != before {
            served.push(h);
        }
        h = if h == 0x127 { 0x1d2 } else { (h + 1) & 511 };
    }
    assert_eq!(h, 0);
    served
}

#[test]
fn strict_field_serves_the_external_slots_of_the_spec_table() {
    let active: Vec<u16> = (0..8)
        .map(|n| 5 + 32 * n) // slots 40, 56, ... 152
        .chain([0x103, 0x105, 0x107, 0x109]) // 167-170
        .chain([0x123, 0x125, 0x127, 0x1d3, 0x1d5]) // 12-16
        .chain([0x1ef, 0x1f1]) // 29-30
        .collect();
    let inactive: Vec<u16> = (0..=0x127)
        .chain(0x1d2..=0x1ff)
        .filter(|h| h % 2 == 1 && ![0x1f5, 0x035, 0x075, 0x0b5, 0x0f5].contains(h))
        .collect();
    assert_eq!((active.len(), inactive.len()), (19, 166));
    // V steps at 0x1EA, and slot 29 is the first one that follows it.
    let split = |before: &[u16], after: &[u16]| -> Vec<u16> {
        let head = before.iter().filter(|&&h| h < 0x1ef);
        head.chain(after.iter().filter(|&&h| h >= 0x1ef))
            .copied()
            .collect()
    };

    let mut p = ports(1);
    for word in [0x93ff, 0x94ff, 0x9780] {
        p.write_control(word);
    }
    command(&mut p, 0x4000, 0x0080);
    assert!(p.write_data(0));
    external(&mut p, 8);
    assert_eq!(p.dma_phase(), DmaPhase::Fill);
    p.write_control(0x8004);
    p.write_control(0x8150);
    for line in 0..262 {
        // Row 261 is V = 0x1FF, which has the active schedule.
        let expected = match line {
            0..=190 | 261 => active.clone(),
            191 => split(&active, &inactive),
            260 => split(&inactive, &active),
            _ => inactive.clone(),
        };
        assert_eq!(served_slots(&mut p), expected, "line {line}");
    }
    assert_eq!(p.raster().hv(), 0);
    // Turning the display off makes any line inactive.
    p.write_control(0x8110);
    assert_eq!(served_slots(&mut p), inactive);
}

#[test]
fn v_steps_after_the_picture_and_vint_starts_the_next_line() {
    for (region, last, first, rows) in [
        (Region::Ntsc, 0x0da, 0x1d5, 262),
        (Region::Pal, 0x0f2, 0x1ba, 313),
    ] {
        let mut r = Raster::new(config(region));
        for word in [0x8014, 0x8160, 0x8a00] {
            assert_eq!(r.write_control(word), Control::Register);
        }
        let (mut v, mut hints, mut vints) = (0u16, 0, 0);
        for _ in 0..rows {
            for h in (1..=0x127u16).chain(0x1d2..=0x1ff).chain([0]) {
                r.tick_pixel();
                if h == 0x1ea {
                    v = if v == last { first } else { (v + 1) & 511 };
                }
                assert_eq!(r.hv(), (v & 0xff) << 8 | h >> 1);
                match r.ipl() {
                    0 => continue,
                    4 => {
                        assert_eq!(h, 0x1ea);
                        hints += 1;
                    }
                    6 => {
                        assert_eq!((v, h), (192, 1));
                        vints += 1;
                    }
                    level => panic!("level {level}"),
                }
                r.read_raster_status(false);
                assert_eq!(r.ipl(), 0);
            }
        }
        // Rows 0-191 and 0x1FF decrement.
        assert_eq!((v, hints, vints), (0, 193, 1));
    }
}

#[test]
fn field_cut_follows_row_191_at_every_field_length() {
    for (region, lines) in [(Region::Ntsc, 262u64), (Region::Pal, 313)] {
        let mut r = Raster::new(config(region));
        r.write_control(0x8004);
        r.write_control(0x8140);
        let mut to_cut = || {
            let predicted = r.next_cut_ticks().unwrap();
            let mut ticks = 0;
            loop {
                ticks += u64::from(r.pixel_master_clocks().unwrap()) * 3;
                r.tick_pixel();
                if r.at_field_edge() {
                    break;
                }
            }
            assert_eq!(r.hv(), 191 << 8 | 0x102 >> 1);
            assert_eq!(predicted, ticks);
            ticks
        };
        to_cut();
        assert_eq!(to_cut(), 3420 * 3 * lines);
        assert_eq!(to_cut(), 3420 * 3 * lines);
    }
}

#[test]
fn acknowledge_and_status_read_swap_roles_with_m5() {
    let mut r = Raster::new(config(Region::Ntsc));
    for word in [0x8104, 0x8b08, 0x8014, 0x8a00, 0x8160] {
        r.write_control(word);
    }
    r.hl_falling();
    while r.ipl() != 6 {
        r.tick_pixel();
    }
    for level in [6, 4, 2] {
        r.acknowledge(level);
        assert_eq!(r.ipl(), 6);
    }
    // The read returns the flag, then clears all three requests.
    assert_ne!(r.read_raster_status(false) & 0x80, 0);
    assert_eq!(r.ipl(), 0);
    assert_eq!(r.read_raster_status(false) & 0x80, 0);

    while r.ipl() != 6 {
        r.tick_pixel();
    }
    r.write_control(0x8164);
    assert_ne!(r.read_raster_status(false) & 0x80, 0);
    assert_eq!(r.ipl(), 6);
    r.acknowledge(6);
    assert_eq!(r.read_raster_status(false) & 0x80, 0);
}

#[test]
fn one_word_is_a_command_while_m5_is_clear() {
    for mode in [0x8000, 0x8004] {
        let mut p = ports(1);
        // VSRAM write at 0x1FABC.
        command(&mut p, 0x7abc, 0x0017);
        assert_eq!((p.address(), p.fifo_view().code), (0x1_fabc, 5));
        p.write_control(mode);
        p.write_control(0x8110);
        assert_eq!((p.address(), p.fifo_view().code), (0x3abc, 1));

        assert_eq!(
            p.write_control(0x7fff),
            Control::Command {
                address: 0x3fff,
                code: 1
            }
        );
        assert!(!p.inspect_ports().second_word);
        // R15 is 1, so a step adds 2, in 14 bits.
        assert!(p.write_data(0));
        assert_eq!(p.address(), 1);

        // A second half is a command of its own and cannot set CD5.
        p.write_control(0x4000);
        assert!(!p.control_starts_dma(0x0080));
        assert_eq!(
            p.write_control(0x0080),
            Control::Command {
                address: 0x80,
                code: 0
            }
        );
        assert_eq!(p.dma_phase(), DmaPhase::Idle);

        p.write_control(0x8114);
        assert_eq!(p.write_control(0x4000), Control::FirstWord);
    }
    let mut p = ports(0);
    p.write_control(0x8110);
    p.write_control(0x4000);
    assert!(p.write_data(0));
    assert_eq!(p.address(), 1);
}

#[test]
fn vram_order_changes_with_m5() {
    for (logical, physical) in ORDER {
        // Load in Mode 5, read in Mode 4.
        let mut p = ports(2);
        command(&mut p, 0x4000 | physical, 0);
        assert!(p.write_data(0x1234));
        external(&mut p, 5);
        p.write_control(0x8110);
        p.write_control(logical);
        external(&mut p, 2);
        assert_eq!(p.read_data(), PortRead::Word(0x1234), "{logical:#x}");
        assert_eq!(p.mode4_fetch(logical).0, 0x1234);

        // Load with M5 clear, look at it in Mode 5. M4 does not matter.
        for (mode, data) in [(0x8000, 0x5678), (0x8004, 0x9abc)] {
            p.write_control(mode);
            p.write_control(0x4000 | logical);
            assert!(p.write_data(data));
            let preview = p.head_commit().unwrap();
            assert_eq!(preview.offset, u32::from(physical ^ 1), "{logical:#x}");
            external(&mut p, 5);
            assert_eq!(vram(&p, usize::from(physical)), data, "{logical:#x}");
        }
    }
}

#[test]
fn colour_ram_keeps_one_view_across_both_packings() {
    let mut p = ports(0);
    p.write_control(0x8110);
    // Address bits 0-4 index the entry. Bits 0-2, 3-5 and 9-11 are stored.
    for (index, data, view) in [
        (0, 0x0007, 0x000e),
        (5, 0x0035, 0x00ca),
        (18, 0x0038, 0x00e0),
        (31, 0x0e00, 0x0e00),
        (7, 0xf1c0, 0x0000),
    ] {
        p.write_control(0xc020 | index);
        assert!(p.write_data(data));
        external(&mut p, 4);
        assert_eq!(cram(&p, usize::from(index)), view);
        p.write_control(0x8114);
        command(&mut p, index * 2, 0x0020);
        external(&mut p, 1);
        let PortRead::Word(word) = p.read_data() else {
            panic!("no colour read");
        };
        assert_eq!(word & 0x0eee, view);

        // A Mode 5 write keeps its own packing, and the read-ahead that
        // crosses the switch indexes and reads the entry the Mode 4 way.
        command(&mut p, 0xc000 | (index * 2), 0);
        assert!(p.write_data(0x0a46));
        external(&mut p, 4);
        command(&mut p, index, 0x0020);
        p.write_control(0x8110);
        external(&mut p, 1);
        assert_eq!(cram(&p, usize::from(index)), 0x0a46);
        let PortRead::Word(word) = p.read_data() else {
            panic!("no colour read");
        };
        assert_eq!(word & 0x0eee, 0x0a46);
    }
}

#[test]
fn queued_entries_commit_with_the_rules_of_the_new_mode() {
    let mut p = ports(2);
    command(&mut p, 0x4200, 0);
    assert!(p.write_data(0x1234));
    command(&mut p, 0xc003, 0);
    assert!(p.write_data(0x0035));
    command(&mut p, 0x4002, 0x0010);
    assert!(p.write_data(0x0155));
    let old = vram(&p, 0x200);
    p.write_control(0x8110);
    external(&mut p, 8);
    assert_eq!(p.fifo_view().count, 0);
    assert_eq!((vram(&p, 2), vram(&p, 0x200)), (0x1234, old));
    assert_eq!(cram(&p, 3), 0x00ca);
    assert_eq!(vsram(&p, 1), 0x0155);
}

#[test]
fn running_dma_continues_with_the_rules_of_the_new_mode() {
    // Bus DMA: two words to logical 0x200 and 0x202.
    let mut p = ports(1);
    for word in [0x9302, 0x9400, 0x9500, 0x9600, 0x9700] {
        p.write_control(word);
    }
    command(&mut p, 0x4200, 0x0080);
    p.write_control(0x8110);
    assert!(p.bus_request());
    let mut beats = 0;
    for _ in 0..20 {
        p.service_bus_slot(Access::External, |_| {
            beats += 1;
            Some(beats * 0x1111)
        });
    }
    assert_eq!((beats, p.dma_phase()), (2, DmaPhase::Idle));
    assert_eq!((vram(&p, 2), vram(&p, 6)), (0x1111, 0x2222));

    // Copy: logical byte 2 to logical byte 0x200.
    let mut p = ports(1);
    p.debug_set_vram_byte(4 ^ 1, 0xab);
    p.debug_set_vram_byte(2 ^ 1, 0);
    for word in [0x9301, 0x9400, 0x9502, 0x9600, 0x97c0] {
        p.write_control(word);
    }
    command(&mut p, 0x0200, 0x00c0);
    assert_eq!(p.dma_phase(), DmaPhase::CopyRead);
    p.write_control(0x8110);
    external(&mut p, 2);
    assert_eq!(p.dma_phase(), DmaPhase::Idle);
    assert_eq!(p.debug_view().vram[2 ^ 1], 0xab);
}

/// Store a byte at a logical Mode 4 address.
fn poke(p: &mut Ports, a: usize, value: u8) {
    let mode5 = (a & 0x3c01) | ((a & 0x1fe) << 1) | ((a >> 8) & 2);
    p.debug_set_vram_byte(mode5 ^ 1, value);
}

/// Load entry n with the packed colour n + 1. M5 must be clear.
fn load_colours(p: &mut Ports) {
    for index in 0..32 {
        p.write_control(0xc000 | index);
        assert!(p.write_data(index + 1));
        external(p, 4);
    }
}

/// DAC code of a palette entry from `load_colours`.
fn colour(index: u32) -> u32 {
    let packed = index + 1;
    let [red, green, blue] = [0, 2, 4].map(|shift| (packed >> shift) & 3);
    PixelCode::MD_MODE4 | red << 1 | green << 5 | blue << 9
}

/// H, raster line and DAC code of every dot of one line from H = 0.
fn line_dots(p: &mut Ports) -> Vec<(u16, u16, u32)> {
    (0..=0x127u16)
        .chain(0x1d2..=0x1ff)
        .map(|h| {
            assert_eq!(p.debug_view().raster[0], h);
            let dot = p.step_video(VideoHacks::STRICT, &mut (), |_| None).unwrap();
            (h, dot.line, dot.code.0)
        })
        .collect()
}

#[test]
fn picture_starts_at_h_012_and_the_line_changes_at_h_1e1() {
    let mut p = ports(0);
    for address in 0..0x4000 {
        poke(&mut p, address, 0);
    }
    p.write_control(0x8004);
    p.write_control(0x8110);
    load_colours(&mut p);
    p.write_control(0x8705); // backdrop: entry 21
    p.write_control(0x8150);
    for row in 0..3 {
        for (h, line, code) in line_dots(&mut p) {
            assert_eq!(line, row + u16::from(h >= 0x1e1), "H={h:#x}");
            let beam = match h {
                0x012..=0x111 => colour(0),
                // Borders of 14 dots on each side, then blanking.
                0x004..=0x011 | 0x112..=0x11f => colour(21),
                _ => 1 << 18,
            };
            assert_eq!(code, beam, "row {row} H={h:#x}");
        }
    }
}

#[test]
fn every_fine_scroll_shows_each_tile_with_its_own_attributes() {
    // The four tiles in flight are refilled while the picture is drawn. A
    // refill that came too early would change the end of the tile on screen.
    let shade = |tile: u32, column: u32| (tile + column) % 15 + 1;
    for fine in 0..8u16 {
        let mut p = ports(0);
        p.write_control(0x8004);
        p.write_control(0x8110);
        load_colours(&mut p);
        // Names at $3800, sprites at $3F00 with an end marker.
        for word in [0x820e, 0x857e, 0x8800 | fine] {
            p.write_control(word);
        }
        poke(&mut p, 0x3f00, 0xd0);
        for cell in 0..32u32 {
            let tile = cell + 1;
            let name = tile | u32::from(cell % 3 == 0) << 9 | (cell & 1) << 11;
            for (i, byte) in name.to_le_bytes()[..2].iter().enumerate() {
                poke(&mut p, 0x3800 + cell as usize * 2 + i, *byte);
            }
            for plane in 0..4 {
                let bits = (0..8).fold(0u8, |bits, column| {
                    bits << 1 | u8::from((shade(tile, column) >> plane) & 1 != 0)
                });
                for row in 0..8 {
                    poke(&mut p, tile as usize * 32 + row * 4 + plane, bits);
                }
            }
        }
        p.write_control(0x8150);
        // The scroll latch at the end of row 0 serves row 1.
        line_dots(&mut p);
        for row in 1..4 {
            for (h, _, code) in line_dots(&mut p) {
                let first = 0x012 + fine;
                if !(first..=0x111).contains(&h) {
                    continue;
                }
                let x = u32::from(h - first);
                let (cell, column) = (x / 8, x % 8);
                let column = if cell % 3 == 0 { 7 - column } else { column };
                let index = shade(cell + 1, column) + 16 * (cell & 1);
                assert_eq!(code, colour(index), "fine {fine} row {row} H={h:#x}");
            }
        }
    }
}
