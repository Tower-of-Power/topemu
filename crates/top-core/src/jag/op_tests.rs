// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::jag::device::Device;

const LIST: u32 = 0x1100;
const DATA: u32 = 0x1200;
const STOP: u32 = LIST + 16;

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
    let mut fitted = firmware(Profile::default());
    fitted.console.bytes[0x100..0x102].copy_from_slice(&[0x60, 0xfe]);
    fitted.console = Image::new(&fitted.console.bytes);
    let mut sys = System::jag_power_on(fitted, None, 0, NonZeroU64::MIN).unwrap();
    let machine = &mut sys.machine.sys;
    machine.bus.state.memcon1 = 1;
    machine.bus.state.memcon2 = 0x100c;
    let board = &mut machine.board;
    assert!(board.dram.write(0, &SP));
    assert!(board.dram.write(4, &PC));
    board.state.overlay_done = true;
    board.state.unlocked = true;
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
fn list_end_mutations_and_deferred_formats() {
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

    for (kind, flags) in [
        (1, 0),
        (0, 1 << 45),
        (0, 1 << 46),
        (0, 1 << 47),
        (0, 6 << 12),
    ] {
        let mut sys = fixture();
        let header = bitmap(DATA, STOP, 0, 1) | kind;
        phrase(&mut sys, LIST, header);
        phrase(&mut sys, LIST + 8, flags);
        phrase(&mut sys, STOP, 0x24);
        run_ticks(&mut sys, 150);
        let report = sys.jag_op_unsupported().unwrap();
        assert_eq!(report.address, LIST);
        assert_eq!(u64::from(report.object_type), kind);
        assert_eq!(report.attributes, (kind == 0).then_some(flags));
        assert_eq!(words(&sys, 0x800, 0, 4), [0; 4]);
        assert_eq!(
            &sys.jag_dram()[LIST as usize..LIST as usize + 8],
            &header.to_be_bytes()
        );
        assert_eq!(op_mmio(&mut sys, 0x10, None), Some(0x24));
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

#[test]
fn op_fetch_ahead_writeback_and_exact_play_restore() {
    let mut dense = timed_bitmap();
    let period = dense.jag_timebase().system_period().get();
    let end = 200 * period;
    let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut dense, &mut exact, end);
    let transfers: Vec<_> = exact
        .obs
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
        .collect();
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
        let mut restored = timed_bitmap();
        let mut tools = sliced.jag_file_tools().unwrap();
        let mut file = vec![0; tools.bound];
        let len = sliced.jag_save_file(&mut file, &mut tools).unwrap();
        let mut tools = restored.jag_file_tools().unwrap();
        restored.jag_load_file(&file[..len], &mut tools).unwrap();
        run(&mut restored, &mut Play, end);
        assert_eq!(position(&restored), position(&dense));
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
