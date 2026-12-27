// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::jag::device::Device;

const LIST: u32 = 0x1100;
const DATA: u32 = 0x1200;
const STOP: u32 = LIST + 16;
const SCALED_STOP: u32 = LIST + 32;
const REFLECT: u64 = 1 << 45;
const RMW: u64 = 1 << 46;
const TRANS: u64 = 1 << 47;
const RELEASE: u64 = 1 << 48;

fn bitmap(data: u32, link: u32, y: u16, height: u16) -> u64 {
    u64::from(data / 8) << 43
        | u64::from(link / 8) << 24
        | u64::from(height) << 14
        | u64::from(y) << 3
}

fn attributes(x: i16, depth: u8, pitch: u8, width: u16) -> u64 {
    u64::from(u16::from_ne_bytes(x.to_ne_bytes()) & 0x0fff)
        | u64::from(depth) << 12
        | u64::from(pitch) << 15
        | 3 << 18
        | u64::from(width) << 28
}

fn fixture() -> System<Jag> {
    fixture_with(crate::jag::ExecutionProfile::Exact)
}

fn fixture_with(profile: crate::jag::ExecutionProfile) -> System<Jag> {
    let mut fitted = firmware(Profile::default());
    fitted.console.bytes[0x100..0x102].copy_from_slice(&[0x60, 0xfe]);
    fitted.console = Image::new(&fitted.console.bytes);
    let mut sys = power_on_with_profile(fitted, None, profile);
    let machine = &mut sys.machine.sys;
    machine.bus.state.memcon1 = 1;
    machine.bus.state.memcon2 = 0x100c;
    let board = &mut machine.board;
    assert!(board.dram.write(0, &SP));
    assert!(board.dram.write(4, &PC));
    board.state.overlay_done = true;
    board
        .op
        .engine
        .write(0x20, u16::try_from(LIST).unwrap(), u16::MAX);
    for (offset, value) in [(0x28, 1), (0x2e, 255), (0x3c, 48), (0x48, 4), (0x4e, 0x7ff)] {
        board.tom.raster.write(offset, value, u16::MAX);
    }
    sys
}

fn phrase(sys: &mut System<Jag>, address: u32, value: u64) {
    assert!(
        sys.machine
            .sys
            .board
            .dram
            .write(address as usize, &value.to_be_bytes())
    );
}

fn words(sys: &System<Jag>, base: u16, first: u16, count: u16) -> Vec<u16> {
    let raster = &sys.machine.sys.board.tom.raster;
    (first..first + count)
        .map(|i| raster.read(base + 2 * i).unwrap())
        .collect()
}

fn read_phrase(sys: &System<Jag>, address: u32) -> u64 {
    let start = address as usize;
    u64::from_be_bytes(sys.jag_dram()[start..start + 8].try_into().unwrap())
}

fn seed_words(sys: &mut System<Jag>, first: u16, data: &[u16]) {
    let end = first + u16::try_from(data.len()).unwrap();
    for (word, &value) in (first..end).zip(data) {
        sys.machine
            .sys
            .board
            .tom
            .raster
            .write(0x800 + 2 * word, value, u16::MAX);
    }
}

fn scaled(sys: &mut System<Jag>, attrs: u64, height: u16, scale: u64) {
    phrase(sys, LIST, bitmap(DATA, SCALED_STOP, 0, height) | 1);
    phrase(sys, LIST + 8, attrs);
    phrase(sys, LIST + 16, scale);
    phrase(sys, SCALED_STOP, 4);
}

fn run_ticks(sys: &mut System<Jag>, ticks: u64) {
    let period = sys.jag_timebase().system_period().get();
    run(sys, &mut Play, ticks * period);
}

fn op_mmio(sys: &mut System<Jag>, word: u32, data: Option<u16>) -> Option<u64> {
    let at = sys.cut().edge;
    let [a, b] = data.unwrap_or_default().to_be_bytes();
    sys.machine.sys.board.op.mmio(
        Beat {
            addr: 0xf0_0000 + word,
            len: 2,
            byte_enable: u8::MAX,
            data: [a, b, 0, 0, 0, 0, 0, 0],
            ..Beat::default()
        },
        data.is_some(),
        at,
    )
}

#[test]
fn fixed_bitmap_pixel_goldens_and_row_writeback() {
    let pixels: [(u8, u64, u8, u16, u16, u8); 5] = [
        (0, 0xaaaa_aaaa_aaaa_aaaa, 0x20, 0x1234, 0x5678, 2),
        (1, 0x6666_6666_6666_6666, 0x20, 0x1234, 0x5678, 4),
        (2, 0x5656_5656_5656_5656, 0x24, 0x1234, 0x5678, 8),
        (3, 0x4546_4546_4546_4546, 0x00, 0x1234, 0x5678, 16),
        (4, 0x1234_5678_1234_5678, 0x00, 0x1234, 0x5678, 16),
    ];
    for (depth, data, index, left, right, skip) in pixels {
        let mut sys = fixture();
        // Clip the first destination after applying the depth-specific FIRSTPIX.
        let base = (u16::from(index) << 1) & !((1 << (1 << depth.min(3))) - 1);
        let (c0, c1) = match depth {
            0 => (1, 0),
            1 => (1, 2),
            2 => (5, 6),
            _ => (0x45, 0x46),
        };
        let raster = &mut sys.machine.sys.board.tom.raster;
        raster.write(0x400 + 2 * (base | c0), left, u16::MAX);
        raster.write(0x600 + 2 * (base | c1), right, u16::MAX);
        phrase(&mut sys, LIST, bitmap(DATA, STOP, 0, 2));
        phrase(
            &mut sys,
            LIST + 8,
            attributes(-1, depth, 2, 2) | u64::from(index) << 38 | u64::from(skip) << 49,
        );
        phrase(&mut sys, DATA, data);
        phrase(&mut sys, DATA + 8, !data);
        phrase(&mut sys, DATA + 16, data);
        phrase(&mut sys, STOP, 4);
        run_ticks(&mut sys, 220);
        let expected = if depth < 4 {
            [right, left, right, left]
        } else {
            [left, right, left, right]
        };
        assert_eq!(words(&sys, 0x800, 0, 4), expected, "depth {depth}");
        assert_eq!(
            &sys.jag_dram()[LIST as usize..LIST as usize + 8],
            &bitmap(DATA + 24, STOP, 0, 1).to_be_bytes()
        );
    }
}

#[test]
fn rgb24_clips_pairs_atomically_at_each_line_boundary() {
    for (x, start, expected) in [
        (-1, 0, [0, 0x5566, 0x7788]),
        (717, 717, [0x1122, 0x3344, 0]),
        (718, 717, [0, 0x1122, 0x3344]),
        (719, 717, [0, 0, 0]),
    ] {
        let mut sys = fixture();
        phrase(&mut sys, LIST, bitmap(DATA, STOP, 0, 1));
        phrase(&mut sys, LIST + 8, attributes(x, 5, 1, 0));
        phrase(&mut sys, DATA, 0x1122_3344_5566_7788);
        phrase(&mut sys, STOP, 4);
        run_ticks(&mut sys, 220);
        assert_eq!(words(&sys, 0x800, start, 3), expected, "x={x}");
    }
}

#[test]
fn branches_use_captured_vc_live_hc_and_obf() {
    for (cc, y, vc, hc, obf, taken) in [
        (0_u8, 2_u16, 2, 0, false, true),
        (0, 3, 2, 0, false, false),
        (0, 0x7ff, 2, 0, false, true),
        (1, 3, 2, 0, false, true),
        (1, 2, 2, 0, false, false),
        (2, 1, 2, 0, false, true),
        (2, 2, 2, 0, false, false),
        (3, 0, 2, 0, true, true),
        (3, 0, 2, 0, false, false),
        (4, 0, 2, 0x400, false, true),
        (4, 0, 2, 0, false, false),
        (5, 0x7ff, 2, 0x400, true, false),
        (6, 0x7ff, 2, 0x400, true, false),
        (7, 0x7ff, 2, 0x400, true, false),
    ] {
        let mut sys = fixture();
        let board = &mut sys.machine.sys.board;
        board.tom.raster.write(4, hc, u16::MAX);
        board.tom.raster.write(6, vc, u16::MAX);
        board.tom.raster.write(0x38, hc, u16::MAX);
        board.tom.raster.write(0x3a, hc, u16::MAX);
        board.op.engine.write(0x26, u16::from(obf), u16::MAX);
        phrase(
            &mut sys,
            LIST,
            3 | (u64::from(y) << 3) | (u64::from(cc) << 14) | u64::from(STOP / 8) << 24,
        );
        phrase(&mut sys, LIST + 8, 0x14);
        phrase(&mut sys, STOP, 0x24);
        run_ticks(&mut sys, 220);
        assert_eq!(
            op_mmio(&mut sys, 0x10, None),
            Some(if taken { 0x24 } else { 0x14 })
        );
    }
}

#[test]
fn gpu_object_suspends_releases_and_can_expire() {
    const GPU_OBJECT: u64 = 0x1234_5678_90ab_cd02;
    let mut sys = fixture();
    let gpu = &mut sys.machine.sys.board.gpu;
    assert!(gpu.write_local(0xf0_2110, 0xf0_3000));
    assert!(gpu.write_local(0xf0_2114, 1));
    phrase(&mut sys, LIST, GPU_OBJECT);
    phrase(&mut sys, LIST + 8, 0x0c);
    run_ticks(&mut sys, 100);
    for (offset, word) in [
        (0x10, 0xcd02),
        (0x12, 0x90ab),
        (0x14, 0x5678),
        (0x16, 0x1234),
    ] {
        assert_eq!(op_mmio(&mut sys, offset, None), Some(word));
    }
    assert_eq!(sys.machine.sys.board.tom.status() & 4, 0);
    assert_ne!(
        sys.machine.sys.board.gpu.read_local(0xf0_2114).unwrap() & (1 << 9),
        0
    );
    super::assert_round_trips(&mut sys, |sys| {
        op_mmio(sys, 0x26, Some(0));
        run_ticks(sys, 160);
        assert_eq!(op_mmio(sys, 0x10, None), Some(0x0c));
    });
    let snapshot = position(&sys);
    let mut restored = fixture();
    restored
        .jag_decode(&snapshot, &mut restored.state_scratch())
        .unwrap();
    op_mmio(&mut restored, 0x26, Some(0));
    run_ticks(&mut restored, 160);
    assert_eq!(op_mmio(&mut restored, 0x10, None), Some(0x0c));
    assert_ne!(restored.machine.sys.board.tom.status() & 4, 0);

    // Revoke the suspended pass at a split HDB. Its new list starts at STOP.
    sys.machine.sys.board.tom.raster.write(0x3a, 110, u16::MAX);
    op_mmio(&mut sys, 0x20, Some(u16::try_from(STOP).unwrap()));
    phrase(&mut sys, STOP, 0x24);
    run_ticks(&mut sys, 160);
    op_mmio(&mut sys, 0x26, Some(0));
    run_ticks(&mut sys, 220);
    assert_eq!(op_mmio(&mut sys, 0x10, None), Some(0x24));
    assert_eq!(sys.machine.sys.board.tom.status() & 4, 0);
}

#[test]
fn list_end_mutations_and_undefined_bitmaps() {
    for (entry, target, expected) in [
        (3, 0, None),       // Null taken link.
        (3, LIST, None),    // Cyclic link, bounded by the raster.
        (5, 0, Some(0x24)), // Reserved type falls through.
        (4, 0, Some(4)),    // STOP cannot reach the following phrase.
        (0, 0, None),       // Inactive bitmap ignores its attributes.
    ] {
        let mut sys = fixture();
        phrase(&mut sys, LIST, entry | u64::from(target / 8) << 24);
        phrase(&mut sys, LIST + 8, 0x24);
        run_ticks(&mut sys, 260);
        assert_eq!(
            op_mmio(&mut sys, 0x10, None),
            Some(expected.unwrap_or_default())
        );
    }

    for (kind, address, attrs, reported) in [
        (0, LIST, 6 << 12, Some(6 << 12)),
        (1, LIST, 7 << 12, Some(7 << 12)),
        (0, LIST + 8, 0, None),
        (1, LIST + 16, 0, None),
    ] {
        let mut sys = fixture();
        let header = bitmap(DATA, SCALED_STOP, 0, 1) | kind;
        op_mmio(&mut sys, 0x20, Some(u16::try_from(address).unwrap()));
        phrase(&mut sys, address, header);
        phrase(&mut sys, address + 8, attrs);
        phrase(&mut sys, SCALED_STOP, 0x24);
        run_ticks(&mut sys, 150);
        let report = sys.jag_op_unsupported().unwrap();
        assert_eq!(report.address, address);
        assert_eq!(u64::from(report.object_type), kind);
        assert_eq!(report.attributes, reported);
        assert_eq!(words(&sys, 0x800, 0, 4), [0; 4]);
        assert_eq!(read_phrase(&sys, address), header);
        assert_eq!(op_mmio(&mut sys, 0x10, None), Some(0x24));
    }
}

#[test]
fn fractional_horizontal_phase_crosses_pitch_firstpix_and_clipping() {
    // Both shrink cases begin with an offscreen sample. Changing HSCALE
    // by one changes which source pixels remain after crossing the phrase.
    for (hscale, x, firstpix, expected) in [
        (
            0x0c,
            -1,
            0,
            [0x1002, 0x1005, 0x1008, 0x100a, 0, 0, 0, 0, 0, 0],
        ),
        (
            0x0d,
            -1,
            0,
            [0x1002, 0x1004, 0x1007, 0x1009, 0, 0, 0, 0, 0, 0],
        ),
        (
            0x30,
            -2,
            0x1f,
            [
                0x1002, 0x1003, 0x1003, 0x1004, 0x1005, 0x1005, 0x1006, 0x1007, 0x1007, 0x1008,
            ],
        ),
    ] {
        let mut sys = fixture();
        let attrs = attributes(x, 4, 2, 3) | firstpix << 49;
        scaled(&mut sys, attrs, 1, 0x20_2000 | hscale);
        phrase(&mut sys, DATA, 0x1000_1001_1002_1003);
        phrase(&mut sys, DATA + 8, u64::MAX);
        phrase(&mut sys, DATA + 16, 0x1004_1005_1006_1007);
        phrase(&mut sys, DATA + 32, 0x1008_1009_100a_100b);
        run_ticks(&mut sys, 220);
        assert_eq!(words(&sys, 0x800, 0, 10), expected, "HSCALE {hscale:#04x}");
        assert_eq!(sys.jag_op_unsupported(), None);
    }
}

#[test]
fn minimum_hscale_skips_whole_phrases_with_reflect() {
    let mut sys = fixture();
    // The sample at X=720 is clipped, but source motion continues from
    // pixel 0 to pixel 32, which lands in phrase eight.
    scaled(&mut sys, attributes(720, 4, 1, 10) | REFLECT, 1, 0x2001);
    phrase(&mut sys, DATA, 0x1000_1001_1002_1003);
    phrase(&mut sys, DATA + 64, 0x1020_1021_1022_1023);
    run_ticks(&mut sys, 220);
    assert_eq!(words(&sys, 0x800, 717, 3), [0, 0, 0x1020]);
    assert_eq!(
        read_phrase(&sys, LIST),
        bitmap(DATA + 24, SCALED_STOP, 0, 0) | 1
    );
}

#[test]
fn scaled_indexed_firstpix_transparency_and_palette_base() {
    for (depth, source, index, zero) in [
        (0, 0b10, 0x20, 0x40),
        (1, 0b0100, 0x21, 0x40),
        (2, 0x10, 0x27, 0x40),
        (3, 0x0100, 0x7f, 0x00),
    ] {
        let mut sys = fixture();
        seed_words(&mut sys, 0, &[0x1111, 0x2222, 0x3333, 0x4444, 0x5555]);
        let raster = &mut sys.machine.sys.board.tom.raster;
        raster.write(0x400 + 2 * zero, 0xabcd, u16::MAX);
        raster.write(0x400 + 2 * (zero + 1), 0x1234, u16::MAX);
        let attrs = attributes(3, depth, 1, 1) | index << 38 | 0x3f << 49 | TRANS | REFLECT;
        scaled(&mut sys, attrs, 1, 0x2040);
        phrase(&mut sys, DATA, source);
        run_ticks(&mut sys, 200);
        assert_eq!(
            words(&sys, 0x800, 0, 5),
            [0x1111, 0x2222, 0x1234, 0x1234, 0x5555]
        );
        assert_eq!(sys.jag_op_unsupported(), None);
    }
}

#[test]
fn cry_rmw_composites_after_lookup_and_clamps_each_field() {
    let mut sys = fixture();
    phrase(&mut sys, LIST, bitmap(DATA, STOP, 0, 1));
    phrase(&mut sys, LIST + 8, attributes(0, 4, 1, 1) | RMW | TRANS);
    phrase(&mut sys, DATA, 0x787f_8780_fffe_0000);
    phrase(&mut sys, STOP, bitmap(DATA + 8, SCALED_STOP, 0, 1));
    phrase(&mut sys, STOP + 8, attributes(4, 3, 1, 1) | RMW | TRANS);
    phrase(&mut sys, DATA + 8, 0x0100_0000_0000_0000);
    phrase(&mut sys, SCALED_STOP, 4);
    seed_words(
        &mut sys,
        0,
        &[0xc7f0, 0x72a0, 0x6920, 0xabcd, 0x8820, 0xf0f0],
    );
    let raster = &mut sys.machine.sys.board.tom.raster;
    raster.write(0x400, 0x117f, u16::MAX);
    raster.write(0x402, 0x97ff, u16::MAX);
    run_ticks(&mut sys, 220);
    assert_eq!(
        words(&sys, 0x800, 0, 6),
        [0xf0ff, 0x0920, 0x581e, 0xabcd, 0x1f1f, 0xf0f0]
    );
    assert_eq!(sys.jag_op_unsupported(), None);
}

#[test]
fn scaled_rgb24_keeps_pairs_spare_byte_and_reflected_stride() {
    let mut sys = fixture();
    seed_words(
        &mut sys,
        713,
        &[0, 0, 0xabcd, 0x1234, 0xffff, 0xffff, 0xbeef],
    );
    let attrs = attributes(719, 5, 1, 2) | REFLECT | TRANS | RMW;
    scaled(&mut sys, attrs, 1, 0x2040);
    phrase(&mut sys, DATA, 0x1122_3344_0000_9900);
    phrase(&mut sys, DATA + 8, 0x0000_0000_7788_99aa);
    run_ticks(&mut sys, 200);
    assert_eq!(
        words(&sys, 0x800, 713, 7),
        [0x7788, 0x99aa, 0xabcd, 0x1234, 0, 0x9900, 0xbeef]
    );
    assert_eq!(sys.jag_op_unsupported(), None);

    let mut skipped = fixture();
    let attrs = attributes(0, 5, 1, 1) | 0x3f << 49;
    scaled(&mut skipped, attrs, 1, 0x2001);
    phrase(&mut skipped, DATA, 0x1122_3344_5566_7788);
    run_ticks(&mut skipped, 200);
    assert_eq!(words(&skipped, 0x800, 0, 4), [0x5566, 0x7788, 0, 0]);
}

#[test]
fn scaled_vertical_edges_mutate_only_data_height_and_remainder() {
    const RESERVED: u64 = 0xabc0_1234_5600_0000;
    let cases = [
        (32_u8, 64, 32_u8, 2, 0, 2, 0_u8),
        (32, 64, 31, 2, 24, 1, 63),
        (32, 15, 0, 2, 72, 0, 13),
        (32, 1, 31, 1, 24, 0, 0),
        (0, 0, 0, 2, 24, 1, 0),
        (0, 255_u8, 0, 2, 24, 1, 223),
    ];
    for (hs, vs, rem, height, advance, new_height, new_rem) in cases {
        let mut sys = fixture();
        // IWIDTH zero still supplies one phrase when HSCALE is nonzero.
        let attrs = attributes(0, 4, 1, 0);
        let steps = RESERVED | u64::from(vs) << 8 | u64::from(hs);
        scaled(&mut sys, attrs, height, steps | u64::from(rem) << 16);
        phrase(&mut sys, DATA, 0x1001_1002_1003_1004);
        phrase(&mut sys, LIST + 24, u64::MAX);
        run_ticks(&mut sys, 200);
        let expected = if hs == 0 {
            [0; 5]
        } else {
            [0x1001, 0x1002, 0x1003, 0x1004, 0]
        };
        assert_eq!(words(&sys, 0x800, 0, 5), expected);
        assert_eq!(
            read_phrase(&sys, LIST),
            bitmap(DATA + advance, SCALED_STOP, 0, new_height) | 1
        );
        assert_eq!(read_phrase(&sys, LIST + 8), attrs);
        assert_eq!(
            read_phrase(&sys, LIST + 16),
            steps | u64::from(new_rem) << 16
        );
        assert_eq!(read_phrase(&sys, LIST + 24), u64::MAX);
        assert_eq!(sys.jag_op_unsupported(), None);
    }
}

#[test]
fn vertical_remainder_survives_multiple_display_starts() {
    let mut sys = fixture();
    sys.machine
        .sys
        .board
        .tom
        .raster
        .write(0x3a, 0x400, u16::MAX);
    scaled(&mut sys, attributes(0, 4, 1, 1), 2, 0x40_4040);
    phrase(&mut sys, DATA, 0x1001_1002_1003_1004);
    phrase(&mut sys, DATA + 24, 0x2001_2002_2003_2004);
    for (tick, bank, expected, data, height, scale) in [
        (200, 0x800, [0x1001, 0x1001], DATA, 2, 0x20_4040),
        (440, 0x1000, [0x1001, 0x1001], DATA, 2, 0x4040),
        (700, 0x800, [0x1001, 0x1001], DATA + 24, 1, 0x20_4040),
        (950, 0x1000, [0x2001, 0x2001], DATA + 24, 1, 0x4040),
    ] {
        run_ticks(&mut sys, tick);
        assert_eq!(words(&sys, bank, 0, 2), expected);
        assert_eq!(
            read_phrase(&sys, LIST),
            bitmap(data, SCALED_STOP, 0, height) | 1
        );
        assert_eq!(read_phrase(&sys, LIST + 16), scale);
    }
}

fn timed_bitmap() -> System<Jag> {
    let mut sys = fixture();
    phrase(&mut sys, LIST, bitmap(DATA, STOP, 0, 1));
    phrase(&mut sys, LIST + 8, attributes(0, 0, 1, 2));
    phrase(&mut sys, DATA, u64::MAX);
    phrase(&mut sys, DATA + 8, u64::MAX);
    phrase(&mut sys, STOP, 4);
    sys.machine
        .sys
        .board
        .tom
        .raster
        .write(0x402, 0x1234, u16::MAX);
    sys
}

fn timed_scaled(release: bool) -> System<Jag> {
    let mut sys = fixture();
    let attrs = attributes(0, 4, 1, 2) | RMW | if release { RELEASE } else { 0 };
    scaled(&mut sys, attrs, 3, 0x10ff);
    phrase(&mut sys, DATA, 0x0101_0202_0303_0404);
    phrase(&mut sys, DATA + 8, 0x0505_0606_0707_0808);
    sys
}

fn op_transfers(trace: &Trace) -> Vec<(u32, u64, u64, CycleKind)> {
    trace
        .0
        .iter()
        .filter_map(|&(master, event)| {
            if let Event::Cycle {
                addr,
                grant,
                effect,
                kind,
                ..
            } = event
            {
                (master == OP).then_some((addr, grant, effect, kind))
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn scaled_slot_order_release_deadline_and_exact_play_restore() {
    let mut dense = timed_scaled(false);
    let period = dense.jag_timebase().system_period().get();
    let end = 240 * period;
    let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut dense, &mut exact, end);
    let transfers = op_transfers(&exact.obs);
    assert_eq!(
        transfers.iter().map(|t| (t.0, t.3)).collect::<Vec<_>>(),
        [
            (LIST, CycleKind::Read),
            (LIST + 8, CycleKind::Read),
            (LIST + 16, CycleKind::Read),
            (DATA, CycleKind::Read),
            (DATA + 8, CycleKind::Read),
            (LIST, CycleKind::Write),
            (LIST + 16, CycleKind::Write),
            (SCALED_STOP, CycleKind::Read),
        ]
    );
    assert_eq!(
        words(&dense, 0x800, 0, 10),
        [
            0x0101, 0x0101, 0x0101, 0x0101, 0x0101, 0x0101, 0x0101, 0x0101, 0x0202, 0x0202
        ]
    );
    assert_eq!(
        read_phrase(&dense, LIST),
        bitmap(DATA + 48, SCALED_STOP, 0, 1) | 1
    );
    assert_eq!(read_phrase(&dense, LIST + 16), 0x10ff);
    // At 255/32 scale the eight source words yield 64 destination samples.
    // Scaled RMW needs two system ticks per sample.
    assert!(transfers[5].1 >= transfers[3].2 + 128 * period);

    let mut play = timed_scaled(false);
    run(&mut play, &mut Play, end);
    assert_eq!(position(&play), position(&dense));
    for cut in [
        transfers[2].1 + 1,
        transfers[3].2 + period + 1,
        transfers[5].2 + 1,
        transfers[6].2 + 1,
    ] {
        let mut sliced = timed_scaled(false);
        run(&mut sliced, &mut Play, cut);
        super::assert_round_trips(&mut sliced, |sys| run(sys, &mut Play, end));
        run(&mut sliced, &mut Play, end);
        assert_eq!(position(&sliced), position(&dense));
    }

    // At HDB, the earlier header write survives and the tied remainder
    // write is revoked. Use a differing initial remainder to see the loss.
    let mut cut_pass = timed_scaled(false);
    phrase(&mut cut_pass, LIST + 16, 0x01_13ff);
    let hdb = transfers[6].2 / period;
    cut_pass
        .machine
        .sys
        .board
        .tom
        .raster
        .write(0x3a, u16::try_from(hdb).unwrap(), u16::MAX);
    run_ticks(&mut cut_pass, hdb + 1);
    assert_eq!(
        read_phrase(&cut_pass, LIST),
        bitmap(DATA + 48, SCALED_STOP, 0, 1) | 1
    );
    assert_eq!(read_phrase(&cut_pass, LIST + 16), 0x01_13ff);

    let cpu_grants_in_gap = |trace: &Trace, transfers: &[(u32, u64, u64, CycleKind)]| {
        trace.0.iter().any(|&(master, event)| {
            matches!(event, Event::Cycle { grant, .. }
                if master == CPU && grant > transfers[4].2 && grant < transfers[5].1)
        })
    };
    assert!(!cpu_grants_in_gap(&exact.obs, &transfers));
    let mut released = timed_scaled(true);
    let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut released, &mut exact, end);
    assert!(cpu_grants_in_gap(&exact.obs, &op_transfers(&exact.obs)));
    assert_eq!(words(&released, 0x800, 0, 64), words(&dense, 0x800, 0, 64));
}

#[test]
fn inactive_scaled_and_horizontal_zero_differ_in_bus_writeback() {
    for (y, expected) in [
        (0, vec![LIST, LIST + 8, LIST + 16, LIST + 16, SCALED_STOP]),
        (1, vec![LIST, SCALED_STOP]),
    ] {
        let mut sys = fixture();
        scaled(&mut sys, attributes(0, 4, 1, 1), 2, 0x20_4000);
        let header = bitmap(DATA, SCALED_STOP, y, 2) | 1;
        phrase(&mut sys, LIST, header);
        let period = sys.jag_timebase().system_period().get();
        let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
        run(&mut sys, &mut exact, 200 * period);
        assert_eq!(
            op_transfers(&exact.obs)
                .iter()
                .map(|t| t.0)
                .collect::<Vec<_>>(),
            expected
        );
        assert_eq!(read_phrase(&sys, LIST), header);
        assert_eq!(
            read_phrase(&sys, LIST + 16),
            if y == 0 { 0x4000 } else { 0x20_4000 }
        );
        assert_eq!(words(&sys, 0x800, 0, 4), [0; 4]);
    }
}

#[test]
fn op_fetch_ahead_writeback_and_exact_play_restore() {
    let mut dense = timed_bitmap();
    let period = dense.jag_timebase().system_period().get();
    let end = 200 * period;
    let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut dense, &mut exact, end);
    let transfers = op_transfers(&exact.obs);
    assert_eq!(
        transfers.iter().map(|t| t.0).collect::<Vec<_>>(),
        [LIST, LIST + 8, DATA, DATA + 8, LIST, STOP]
    );
    assert!(transfers[3].2 < transfers[2].2 + 32 * period);
    assert_eq!(transfers[4].3, CycleKind::Write);
    assert_eq!(words(&dense, 0x800, 0, 128), [0x1234; 128]);
    for cut in [
        transfers[0].1 + 1,
        transfers[3].2 + 1,
        transfers[4].2,
        transfers[4].2 + 1,
    ] {
        let mut sliced = timed_bitmap();
        run(&mut sliced, &mut Play, cut);
        super::assert_round_trips(&mut sliced, |sys| run(sys, &mut Play, end));
        run(&mut sliced, &mut Play, end);
        assert_eq!(position(&sliced), position(&dense));
    }
}

#[test]
fn hdb_revokes_tied_plot_and_writeback() {
    let mut sys = timed_bitmap();
    let period = sys.jag_timebase().system_period().get();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut sys, &mut trace, 200 * period);
    let effect = |expected_addr, expected_kind| {
        trace
            .obs
            .0
            .iter()
            .find_map(|&(master, event)| match event {
                Event::Cycle {
                    addr, kind, effect, ..
                } if master == OP && addr == expected_addr && kind == expected_kind => Some(effect),
                _ => None,
            })
            .unwrap()
            / period
    };
    let first_plot = effect(DATA, CycleKind::Read) + 1;
    let writeback = effect(LIST, CycleKind::Write);
    for (hdb, pixels) in [
        (first_plot, 0),
        (first_plot + 1, 2),
        (writeback - 1, 128),
        (writeback, 128),
    ] {
        let mut sys = timed_bitmap();
        sys.machine
            .sys
            .board
            .tom
            .raster
            .write(0x3a, u16::try_from(hdb).unwrap(), u16::MAX);
        run_ticks(&mut sys, hdb);
        super::assert_round_trips(&mut sys, |sys| run_ticks(sys, hdb + 1));
        run_ticks(&mut sys, hdb + 1);
        let words = words(&sys, 0x800, 0, 128);
        assert!(words[..pixels].iter().all(|&word| word == 0x1234));
        assert!(words[pixels..].iter().all(|&word| word == 0));
        assert_eq!(
            &sys.jag_dram()[LIST as usize..LIST as usize + 8],
            &bitmap(DATA, STOP, 0, 1).to_be_bytes()
        );
    }
}

#[test]
fn y_and_height_bound_writeback_to_one_row_per_pass() {
    let mut sys = fixture();
    sys.machine
        .sys
        .board
        .tom
        .raster
        .write(0x3a, 0x400, u16::MAX);
    let header = bitmap(DATA, STOP, 1, 1);
    phrase(&mut sys, LIST, header);
    phrase(&mut sys, LIST + 8, attributes(0, 4, 0, 2));
    phrase(&mut sys, DATA, 0x1122_3344_5566_7788);
    phrase(&mut sys, DATA + 8, u64::MAX);
    phrase(&mut sys, STOP, 4);
    run_ticks(&mut sys, 240);
    assert_eq!(words(&sys, 0x800, 0, 8), [0; 8]);
    assert_eq!(
        &sys.jag_dram()[LIST as usize..LIST as usize + 8],
        &header.to_be_bytes()
    );
    run_ticks(&mut sys, 420);
    assert_eq!(
        words(&sys, 0x1000, 0, 8),
        [
            0x1122, 0x3344, 0x5566, 0x7788, 0x1122, 0x3344, 0x5566, 0x7788
        ]
    );
    run_ticks(&mut sys, 720);
    assert_eq!(words(&sys, 0x800, 0, 8), [0; 8]);
    assert_eq!(
        &sys.jag_dram()[LIST as usize..LIST as usize + 8],
        &bitmap(DATA + 24, STOP, 1, 0).to_be_bytes()
    );
}

#[derive(Default)]
struct OpEvents(Vec<DebugEvent>);

impl crate::jag::debug::Debugger for OpEvents {
    fn check(&mut self, _: u64, _: &[DebugEvent]) -> Option<u64> {
        None
    }

    fn retain(&mut self, _: u64, events: &[DebugEvent]) {
        self.0.extend_from_slice(events);
    }
}

#[test]
fn op_observation_reports_the_list_and_keeps_the_play_state() {
    let mut observed = timed_bitmap();
    let mut reference = timed_bitmap();
    let end = 720 * observed.jag_timebase().system_period().get();
    let mut capture = OpEvents::default();
    let mut recovery = observed.slot();
    let cut = observed
        .jag_run_debug_until_av(
            Time::jag(end),
            &mut recovery,
            &mut capture,
            &mut (),
            &mut (),
        )
        .unwrap();
    run(&mut reference, &mut Play, end);
    assert_eq!(cut.edge, end);
    assert_eq!(position(&observed), position(&reference));

    let pass: Vec<_> = capture
        .0
        .iter()
        .skip_while(|event| !matches!(event, DebugEvent::OpPass { .. }))
        .take_while(|event| !matches!(event, DebugEvent::OpPassEnd { .. }))
        .collect();
    assert!(matches!(pass[0], DebugEvent::OpPass { olp: LIST, .. }));
    assert!(pass.iter().any(|event| matches!(
        event,
        DebugEvent::OpPhrase {
            address: LIST,
            next: None,
            ..
        }
    )));
    // The writeback finishes the bitmap and continues at the stop object.
    assert!(pass.iter().any(|event| matches!(
        event,
        DebugEvent::OpPhrase {
            next: Some(STOP),
            ..
        }
    )));
    assert_eq!(
        pass.iter()
            .filter(|event| matches!(event, DebugEvent::OpWrite { .. }))
            .count(),
        128
    );
    assert!(
        capture
            .0
            .contains(&DebugEvent::OpPassEnd { cut_off: false })
    );
}

fn inline_bitmap_fixture(second_hdb: u16) -> System<Jag> {
    let mut sys = fixture();
    let raster = &mut sys.machine.sys.board.tom.raster;
    raster.write(0x38, 16, u16::MAX);
    raster.write(0x3a, second_hdb, u16::MAX);
    phrase(&mut sys, LIST, bitmap(DATA, STOP, 0, 1));
    phrase(&mut sys, LIST + 8, attributes(0, 4, 1, 1));
    phrase(&mut sys, DATA, 0x1122_3344_5566_7788);
    phrase(&mut sys, STOP, 4 | 8); // STOP with the host IRQ enabled.
    sys
}

#[test]
fn object_stages_count_posts_receipts_and_pixel_steps_without_waits() {
    let mut sys = inline_bitmap_fixture(100);
    let end = 96 * sys.jag_timebase().system_period().get();
    let cells = core::array::from_fn(|_| core::cell::Cell::default());
    run(&mut sys, &mut ProfiledPlay(Stages(&cells)), end);
    assert_eq!(words(&sys, 0x800, 0, 4), [0x1122, 0x3344, 0x5566, 0x7788]);
    // One post and receipt for each of header, attributes, data, writeback
    // and stop, plus two ticks drawing two 16-bit pixels apiece.
    assert_eq!(cells[Stage::JagObjects as usize].get(), (5, 12));
}

/// Isolate the Object Processor from CPU traffic. Retain the board's
/// sample, effect, pixel, receipt and grant order for the timed reference.
fn isolated_op_edges(sys: &mut System<Jag>, inline: bool, edges: core::ops::Range<u64>) -> u8 {
    let m = &mut sys.machine.sys;
    let period = m.bus.period;
    let end = Time::jag(edges.end * period);
    let mut play = Play;
    let mut run = Execution::new_reference(&mut play, end, Jag::table(TableKind::Fast));
    let mut irqs = 0;
    for clock in edges {
        let at = clock * period;
        let board = &mut m.board;
        let mut signals = Signals::default();
        board.tom.raster.tick(at, period, &mut ());
        board
            .op
            .sample_video(at, &board.tom.raster, &mut m.bus, &mut ());
        if inline {
            crate::jag::play::video::handoff(board, &mut m.bus, at, &mut signals, &mut run);
        }
        m.bus.effect(at, board, &mut run);
        board.op.engine.tick_pixels(&mut board.tom.raster, at);
        let _ = board.op.finish_bus::<crate::exec::Silent, _>(
            &mut m.bus,
            &board.tom.raster,
            &mut signals,
            &mut (),
        );
        board.op.post(at, &mut m.bus, ());
        if let Some(owner) = m.bus.winner(at, false, [false; 2], board.op.held_rank()) {
            m.bus.grant(at, owner, board);
        }
        irqs |= signals.tom;
    }
    irqs
}

#[test]
fn inline_op_matches_timed_pixels_writeback_and_stop_irq() {
    let mut timed = inline_bitmap_fixture(100);
    let mut inline = inline_bitmap_fixture(100);
    for (sys, burst) in [(&mut timed, false), (&mut inline, true)] {
        assert_eq!(isolated_op_edges(sys, burst, 0..64), 1 << 2);
        assert!(sys.machine.sys.board.op.idle());
        assert_eq!(read_phrase(sys, LIST), bitmap(DATA + 24, STOP, 0, 0));
        assert_eq!(words(sys, 0x800, 0, 4), [0x1122, 0x3344, 0x5566, 0x7788]);
    }
    assert_eq!(
        timed.machine.sys.board.tom.raster,
        inline.machine.sys.board.tom.raster
    );
}

#[test]
fn inline_op_overrun_uses_timed_expiry_at_the_next_hdb() {
    let mut timed = inline_bitmap_fixture(22);
    let mut inline = inline_bitmap_fixture(22);
    #[cfg(feature = "jag-play-stats")]
    inline.jag_start_play_fallback_stats();
    for (sys, burst) in [(&mut timed, false), (&mut inline, true)] {
        // The nine-clock cold read cannot finish before HDB at clock 22.
        assert_eq!(isolated_op_edges(sys, burst, 0..24), 0);
        assert_eq!(
            sys.machine.sys.bus.effect_deadline(),
            Some(25 * sys.machine.sys.bus.period)
        );
        assert_eq!(read_phrase(sys, LIST), bitmap(DATA, STOP, 0, 1));
        assert_eq!(words(sys, 0x800, 0, 4), [0; 4]);
        // The second pass gets a fresh token when the expired beat retires.
        assert_eq!(isolated_op_edges(sys, burst, 24..64), 1 << 2);
        assert_eq!(read_phrase(sys, LIST), bitmap(DATA + 24, STOP, 0, 0));
        assert_eq!(words(sys, 0x1000, 0, 4), [0x1122, 0x3344, 0x5566, 0x7788]);
    }
    assert_eq!(
        timed.machine.sys.board.tom.raster,
        inline.machine.sys.board.tom.raster
    );
    #[cfg(feature = "jag-play-stats")]
    assert_eq!(
        inline.jag_play_fallback_stats().unwrap().object_processor,
        super::super::OpFallbackStats {
            bus_unavailable: 1,
            hdb_budget: 1,
            ..Default::default()
        }
    );
}

mod draw_list {
    use super::*;
    use crate::{Tapped, jag::ExecutionProfile};
    use top_bus::av::draw::{DrawRecord, Scan};

    #[derive(Default)]
    struct List {
        records: Vec<DrawRecord>,
        scans: Vec<(Scan, Vec<u8>)>,
    }

    impl Observer for List {
        type Reason = core::convert::Infallible;
        const ENABLED: bool = true;
        const BUS_STREAMS: bool = false;
        const DRAW_LIST: bool = true;

        fn draw(&mut self, record: DrawRecord) {
            self.records.push(record);
        }

        fn scan(&mut self, scan: Scan, codes: &[u8]) {
            self.scans.push((scan, codes.to_vec()));
        }

        fn event(&mut self, _: u8, _: &Event) {}
        fn apply(&mut self, _: u16, _: &Apply) {}
        fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
            Flow::Continue
        }
    }

    impl Rewind for List {
        type Mark = (usize, usize);
        fn mark(&mut self) -> Self::Mark {
            (self.records.len(), self.scans.len())
        }
        fn rewind(&mut self, &(records, scans): &Self::Mark) {
            self.records.truncate(records);
            self.scans.truncate(scans);
        }
    }

    fn scene(profile: ExecutionProfile) -> System<Jag> {
        let mut sys = fixture_with(profile);
        sys.machine.sys.board.tom.raster.write(0x28, 0x87, u16::MAX);
        scaled(&mut sys, attributes(0, 4, 1, 1), 2, 0x1010);
        phrase(&mut sys, DATA, 0xf800_003f_003f_f800);
        phrase(&mut sys, DATA + 24, 0x003f_f800_f800_003f);
        sys
    }

    #[test]
    fn object_list_preserves_both_schedules_state_video_and_pcm() {
        for profile in [ExecutionProfile::Exact, ExecutionProfile::Play] {
            let mut plain = scene(profile);
            let mut tapped = scene(profile);
            let mut exec = Tapped {
                obs: List::default(),
                hooks: (),
            };
            for clock in [64, 512, 1024, 2048] {
                let edge = clock * plain.jag_timebase().system_period().get();
                assert_eq!(
                    capture(&mut plain, &mut Play, edge),
                    capture(&mut tapped, &mut exec, edge)
                );
                assert_eq!(position(&plain), position(&tapped));
            }
            let (mut scratch, mut cache) = plain.hash_tools();
            let hash = plain.state_hash(&mut scratch, &mut cache).unwrap();
            let (mut scratch, mut cache) = tapped.hash_tools();
            assert_eq!(hash, tapped.state_hash(&mut scratch, &mut cache).unwrap());
            let mut spans = Vec::new();
            let mut stores = Vec::new();
            for record in &exec.obs.records {
                match record {
                    DrawRecord::Bitmap(span) => spans.push((span.row, span.codes[..4].to_vec())),
                    DrawRecord::Dot(dot) => stores.push((dot.x, dot.code)),
                    _ => {}
                }
            }
            assert_eq!(
                spans,
                [
                    (0, vec![0xf800, 0x003f, 0x003f, 0xf800]),
                    (1, vec![0x003f, 0xf800, 0xf800, 0x003f]),
                ]
            );
            assert_eq!(stores, [(0, 0xf800), (1, 0x003f)]);
            let (scan, codes) = &exec.obs.scans[1];
            assert_eq!((scan.address, scan.line), (0xf0_0800, 1));
            assert_eq!(&codes[..4], &[0xf8, 0, 0, 0x3f]);
        }
    }

    #[test]
    fn wrapped_display_drops_the_hidden_pass_and_marks_the_next_field() {
        for profile in [ExecutionProfile::Exact, ExecutionProfile::Play] {
            let mut sys = scene(profile);
            let raster = &mut sys.machine.sys.board.tom.raster;
            // A 1512-clock field. The next 64-clock cut includes HDB of
            // the next field. Only V=0 and V=4 are visible in this one.
            for (reg, value) in [(0x2e, 251), (0x3e, 5), (0x46, 4), (0x48, 2)] {
                raster.write(reg, value, u16::MAX);
            }
            let mut exec = Tapped {
                obs: List::default(),
                hooks: (),
            };
            let edge = 1536 * sys.jag_timebase().system_period().get();
            let _ = capture(&mut sys, &mut exec, edge);
            let scans = exec.obs.scans.iter().map(|(s, _)| (s.line, s.dots));
            assert!(scans.eq([(0, 720), (0, 0), (2, 720), (0, 720)]));
            let mut fields = exec.obs.records.split(|r| *r == DrawRecord::FieldEnd);
            for targets in [2, 1] {
                let field = fields.next().unwrap();
                assert_eq!(
                    field
                        .iter()
                        .filter(|r| matches!(r, DrawRecord::Target(_)))
                        .count(),
                    targets
                );
            }
            assert!(fields.next().is_none());
        }
    }

    #[test]
    fn wide_stores_invalidate_every_video_word_across_window_boundaries() {
        let mut sys = fixture();
        let raster = &mut sys.machine.sys.board.tom.raster;
        raster.tick(0, 1, &mut ());
        let invalidated = |addr, width| {
            let mut list = List::default();
            crate::jag::draw::external(&mut list, raster, addr, width);
            list.records
                .into_iter()
                .map(|record| {
                    let DrawRecord::Clear(range) = record else {
                        panic!("expected invalidation")
                    };
                    (range.surface, range.x)
                })
                .collect::<Vec<_>>()
        };
        let a = 0xf0_0800;
        let b = 0xf0_1000;
        for start in [0xf0_0002, 0xf0_0026] {
            assert_eq!(invalidated(start, 4), [(a, [0, 720]), (b, [0, 720])]);
        }
        assert_eq!(invalidated(0xf0_03fe, 4), [(a, [0, 720])]);
        assert_eq!(invalidated(0xf0_07fe, 4), [(a, [0, 720]), (a, [0, 1])]);
        for (start, bank) in [(0xf0_0ffe, b), (0xf0_17fe, a), (0xf0_87fe, a)] {
            assert_eq!(invalidated(start, 4).last(), Some(&(bank, [0, 1])));
        }
        assert_eq!(
            invalidated(0xf0_0ffe, 8),
            [(b, [0, 1]), (b, [1, 2]), (b, [2, 3])]
        );
        assert_eq!(invalidated(0xf0_0801, 2), [(a, [0, 1]), (a, [1, 2])]);
    }

    #[test]
    fn malformed_active_header_invalidates_the_pass_in_both_schedules() {
        for profile in [ExecutionProfile::Exact, ExecutionProfile::Play] {
            for (height, malformed) in [(0, false), (1, true)] {
                let mut sys = scene(profile);
                // This misaligned bitmap precedes an otherwise eligible sprite.
                // A zero-height bitmap follows LINK without an alignment check.
                let first = LIST - 8;
                phrase(&mut sys, first, bitmap(DATA, LIST, 0, height));
                sys.machine.sys.board.op.engine.write(
                    0x20,
                    u16::try_from(first).unwrap(),
                    u16::MAX,
                );
                let mut exec = Tapped {
                    obs: List::default(),
                    hooks: (),
                };
                let edge = 256 * sys.jag_timebase().system_period().get();
                let _ = capture(&mut sys, &mut exec, edge);
                let records = &exec.obs.records;
                assert!(records.iter().any(|r| matches!(r, DrawRecord::Bitmap(_))));
                assert_eq!(
                    records
                        .iter()
                        .any(|r| matches!(r, DrawRecord::Clear(clear) if clear.x == [0, 720])),
                    malformed
                );
            }
        }
    }

    #[test]
    fn object_list_keeps_indexed_transparency_firstpix_and_remaining_height() {
        let mut sys = fixture();
        let raster = &mut sys.machine.sys.board.tom.raster;
        raster.write(0x28, 0x87, u16::MAX);
        raster.write(0x402, 0x1234, u16::MAX);
        raster.write(0x404, 0x5678, u16::MAX);
        let attrs = attributes(3, 3, 1, 1) | REFLECT | TRANS | (16 << 49);
        scaled(&mut sys, attrs, 1, 0x0810);
        phrase(&mut sys, DATA, 0xffff_0100_0201_0002);
        let edge = 1024 * sys.jag_timebase().system_period().get();
        let mut exec = Tapped {
            obs: List::default(),
            hooks: (),
        };
        let _ = capture(&mut sys, &mut exec, edge);
        let spans: Vec<_> = exec
            .obs
            .records
            .iter()
            .filter_map(|record| {
                if let DrawRecord::Bitmap(span) = record {
                    Some(span)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(spans.len(), 1);
        assert!(spans[0].reflect);
        assert_eq!(spans[0].advance, 4);
        assert_eq!(spans[0].opaque, 0b10_1101);
        assert_eq!(
            &spans[0].codes[..6],
            &[0x1234, 0, 0x5678, 0x1234, 0, 0x5678]
        );
    }
}
