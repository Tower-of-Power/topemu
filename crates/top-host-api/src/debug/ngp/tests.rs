// SPDX-License-Identifier: MPL-2.0
//! Decode tests for the Pocket's hardware viewers (F-NGP-DBG3). Each test builds the raw
//! bytes or scalars a machine would hold and checks the decoded fields against the register
//! maps in the owning crates' headers.

use super::*;
use alloc::vec;

const LATCHED: NgpLatched = NgpLatched {
    window_origin: [0; 2],
    window_size: [0xff; 2],
    scroll: [0; 4],
    sprite_offset: [0; 2],
    plane2_front: false,
    background: 7,
    outside: 0,
};

const RASTER: NgpRaster = NgpRaster {
    line: 0,
    terminal: 198,
    control: 0,
    h_counter: 0,
    status: 0,
    hblank_pin: false,
    drawing: false,
    rendered: 0,
    latched: LATCHED,
};

fn aperture() -> Vec<u8> {
    vec![0; NGP_APERTURE_LEN]
}

fn put(aperture: &mut [u8], at: usize, bytes: &[u8]) {
    aperture[at..at + bytes.len()].copy_from_slice(bytes);
}

fn put_word(aperture: &mut [u8], at: usize, value: u16) {
    put(aperture, at, &value.to_le_bytes());
}

fn view(chip: NgpChip, aperture: &[u8]) -> NgpVideoView {
    NgpVideoView::decode(chip, aperture, RASTER).unwrap()
}

#[test]
fn a_short_aperture_is_refused() {
    assert!(NgpVideoView::decode(NgpChip::K2ge, &vec![0; 0x3fff], RASTER).is_none());
    assert!(NgpVideoView::decode(NgpChip::K2ge, &vec![0; 0x4001], RASTER).is_none());
}

#[test]
fn the_window_is_clipped_to_the_panel() {
    let rect = |origin, size| NgpWindow { origin, size }.rect();
    assert_eq!(
        rect([10, 20], [50, 40]),
        Some(NgpRect {
            left: 10,
            top: 20,
            right: 60,
            bottom: 60
        })
    );
    // An end past the panel is clipped to it.
    assert_eq!(
        rect([150, 100], [255, 255]),
        Some(NgpRect {
            left: 150,
            top: 100,
            right: 160,
            bottom: 152
        })
    );
    // A zero size, or an origin on or beyond the edge, leaves nothing.
    assert_eq!(rect([10, 10], [0, 40]), None);
    assert_eq!(rect([10, 10], [40, 0]), None);
    assert_eq!(rect([160, 0], [10, 10]), None);
    assert_eq!(rect([0, 200], [10, 10]), None);
}

#[test]
fn registers_decode_into_their_fields() {
    let mut a = aperture();
    put(&mut a, 0x02, &[8, 16]); // window origin
    put(&mut a, 0x04, &[100, 120]); // window size
    a[0x12] = 0x85; // NEG, outside index 5
    put(&mut a, 0x20, &[3, 4]); // sprite offset
    a[0x30] = 0x80; // plane 2 in front
    put(&mut a, 0x32, &[1, 2, 3, 4]); // scroll
    a[0x118] = 0x80 | 3; // background control 10, index 3
    a[0x400] = 0xff;
    a[0x402] = 0x80;
    a[0x7e2] = 0x80;
    let v = view(NgpChip::K2ge, &a);
    assert_eq!(v.window.origin, [8, 16]);
    assert_eq!(v.window.size, [100, 120]);
    assert_eq!(
        v.outside,
        NgpOutside {
            index: 5,
            negative: true
        }
    );
    assert_eq!(v.sprite_offset, [3, 4]);
    assert!(v.plane2_front);
    assert_eq!(v.planes[0].scroll, [1, 2]);
    assert_eq!(v.planes[1].scroll, [3, 4]);
    assert_eq!(
        v.background,
        NgpBackground {
            control: 2,
            index: 3,
            enabled: true
        }
    );
    assert_eq!(
        v.led,
        NgpLed {
            control: 0xff,
            cycle: 0x80
        }
    );
    assert!(v.compatibility);
    // K1GE has no mode switch.
    assert!(!view(NgpChip::K1ge, &a).compatibility);
}

#[test]
fn the_background_is_enabled_for_control_10_and_on_k2ge_for_00() {
    for (register, k1ge, k2ge) in [
        (0x00, false, true),
        (0x40, false, false),
        (0x80, true, true),
        (0xc0, false, false),
    ] {
        for (chip, mode, enabled) in [
            (NgpChip::K1ge, 0, k1ge),
            (NgpChip::K2ge, 0, k2ge),
            (NgpChip::K2ge, 0x80, k2ge),
        ] {
            let mut a = aperture();
            a[0x118] = register | 2;
            a[0x7e2] = mode;
            let background = view(chip, &a).background;
            assert_eq!(
                background.enabled, enabled,
                "{chip:?} {mode:#x} {register:#x}"
            );
            assert_eq!(background.index, 2);
        }
    }
}

#[test]
fn raster_flags_follow_the_control_byte_and_line() {
    let raster = |line, control| NgpRaster {
        line,
        control,
        ..RASTER
    };
    assert!(raster(0, 0x80).vint_enabled());
    assert!(!raster(0, 0x80).hint_enabled());
    assert!(raster(0, 0x40).hint_enabled());
    assert!(raster(151, 0).visible());
    assert!(!raster(151, 0).vblank());
    assert!(raster(152, 0).vblank());
    assert!(!raster(152, 0).visible());
}

#[test]
fn sprite_chains_resolve_in_order_with_the_global_offset() {
    let mut a = aperture();
    put(&mut a, 0x20, &[1, 2]); // global offset
    let depth = |d: u16| d << 11;
    let record = |index: usize, attr: u16, x: u8, y: u8| {
        let [lo, hi] = attr.to_le_bytes();
        (0x800 + 4 * index, [lo, hi, x, y])
    };
    for (at, bytes) in [
        record(0, 0x101 | depth(1), 10, 20),
        // Chained in X only: relative to sprite 0's resolved X.
        record(1, 0x400 | depth(2), 5, 100),
        // Chained in both, from sprite 1's chained position, wrapping modulo 256.
        record(2, 0x600 | depth(3), 250, 100),
        // Hidden (depth 0) with an absolute position. It still carries the chain.
        record(3, 0x1ff, 40, 50),
        record(4, 0x400 | depth(1), 1, 60),
    ] {
        put(&mut a, at, &bytes);
    }
    let sprites = view(NgpChip::K2ge, &a).sprites;
    assert_eq!(sprites.len(), NGP_SPRITES);
    assert_eq!(sprites[0].tile, 0x101);
    assert_eq!(sprites[0].depth, 1);
    assert_eq!(sprites[0].position, [11, 22]);
    assert_eq!(sprites[0].raw, [10, 20]);
    assert!(sprites[1].h_chain && !sprites[1].v_chain);
    assert_eq!(sprites[1].position, [16, 102]); // 10 + 5 + 1, 100 + 2
    assert!(sprites[2].h_chain && sprites[2].v_chain);
    assert_eq!(sprites[2].position, [10, 202]); // (15 + 250) % 256 + 1, 100 + 100 + 2
    assert_eq!(sprites[3].tile, 0x1ff);
    assert!(!sprites[3].shown());
    assert!(!sprites[3].on_screen());
    // The sprite after the hidden one chains from it: 40 + 1 + the global offset 1.
    assert_eq!(sprites[4].position, [42, 62]);
    assert!(sprites[0].on_screen());
    assert!(sprites[1].on_screen());
    // Y of 202 is below the panel and not a wrap into it.
    assert!(!sprites[2].on_screen());
    // Records that were never written have depth 0 and are not shown.
    assert!(!sprites[10].shown());
    assert!(!sprites[10].on_screen());
}

#[test]
fn sprite_flips_shade_select_and_palette_selector_are_read() {
    let mut a = aperture();
    // Tile 7, depth 1, shade select, vertical and horizontal flip.
    let attr: u16 = 7 | (1 << 11) | 0x2000 | 0x4000 | 0x8000;
    put(&mut a, 0x800 + 4, &attr.to_le_bytes());
    a[0xc00 + 1] = 0xf9; // only the low nibble selects a palette
    let k2 = view(NgpChip::K2ge, &a).sprites[1];
    assert!(k2.shade_select && k2.v_flip && k2.h_flip);
    assert_eq!(k2.palette, 9);
    assert_eq!(view(NgpChip::K1ge, &a).sprites[1].palette, 0);
}

#[test]
fn a_sprite_near_the_right_edge_wraps_onto_the_left() {
    let mut a = aperture();
    // X of 252 exposes the last four columns at the left of the panel.
    put(&mut a, 0x800, &(0x001_u16 | (1 << 11)).to_le_bytes());
    put(&mut a, 0x802, &[252, 0]);
    assert!(view(NgpChip::K2ge, &a).sprites[0].on_screen());
    // X of 200 is beyond the 160 columns and the 8 pixels do not wrap back.
    put(&mut a, 0x802, &[200, 0]);
    assert!(!view(NgpChip::K2ge, &a).sprites[0].on_screen());
    // 248 + 8 is exactly 256: no wrapped column.
    put(&mut a, 0x802, &[248, 0]);
    assert!(!view(NgpChip::K2ge, &a).sprites[0].on_screen());
    put(&mut a, 0x802, &[249, 0]);
    assert!(view(NgpChip::K2ge, &a).sprites[0].on_screen());
}

#[test]
fn tile_maps_decode_tile_palette_select_and_flips() {
    let mut a = aperture();
    let entry: u16 = 0x1ab | (5 << 9) | 0x2000 | 0x4000 | 0x8000;
    put(&mut a, 0x1000, &entry.to_le_bytes());
    put(&mut a, 0x1800 + 2 * 33, &0x0042_u16.to_le_bytes());
    let k2 = view(NgpChip::K2ge, &a);
    assert_eq!(k2.planes[0].map.len(), NGP_MAP_ENTRIES);
    assert_eq!(
        k2.planes[0].map[0],
        NgpMapEntry {
            tile: 0x1ab,
            palette: 5,
            shade_select: true,
            v_flip: true,
            h_flip: true
        }
    );
    assert_eq!(k2.planes[1].map[33].tile, 0x42);
    assert!(!k2.planes[1].map[33].h_flip);
    // The palette field does not exist on K1GE.
    assert_eq!(view(NgpChip::K1ge, &a).planes[0].map[0].palette, 0);
}

#[test]
fn tiles_decode_from_pattern_ram_with_the_leftmost_pixel_in_the_high_bits() {
    let mut a = aperture();
    // Row 0 of tile 3: pixel codes 3, 2, 1, 0, 0, 1, 2, 3.
    put(&mut a, 0x2000 + 16 * 3, &0xe41b_u16.to_le_bytes());
    // Row 7: all pixels code 1.
    put(&mut a, 0x2000 + 16 * 3 + 14, &0x5555_u16.to_le_bytes());
    let v = view(NgpChip::K2ge, &a);
    assert_eq!(v.patterns.len(), 16 * NGP_TILES);
    let tile = v.tile(3).unwrap();
    assert_eq!(tile.0[..8], [3, 2, 1, 0, 0, 1, 2, 3]);
    assert_eq!(tile.0[56..], [1; 8]);
    assert_eq!(tile.0[8..16], [0; 8]);
    assert!(v.tile(NGP_TILES - 1).is_some());
    assert!(v.tile(NGP_TILES).is_none());
}

#[test]
fn shade_luts_hold_three_codes_per_select_and_layer() {
    let mut a = aperture();
    a[0x100 + 1] = 0xfb; // sprite, select 0, code 1: only three bits count
    a[0x100 + 3] = 5; // sprite, select 0, code 3
    a[0x100 + 4 + 1] = 6; // sprite, select 1, code 1
    a[0x108 + 4 + 2] = 4; // plane 1, select 1, code 2
    a[0x110 + 3] = 2; // plane 2, select 0, code 3
    a[0x100] = 7; // the reserved code-0 slot is not part of the view
    let shades = view(NgpChip::K1ge, &a).shades;
    assert_eq!(shades.shade(NgpLayer::Sprite, false, 1), Some(3));
    assert_eq!(shades.shade(NgpLayer::Sprite, false, 3), Some(5));
    assert_eq!(shades.shade(NgpLayer::Sprite, true, 1), Some(6));
    assert_eq!(shades.shade(NgpLayer::Plane1, true, 2), Some(4));
    assert_eq!(shades.shade(NgpLayer::Plane2, false, 3), Some(2));
    assert_eq!(shades.shade(NgpLayer::Plane2, false, 2), Some(0));
    assert_eq!(shades.shade(NgpLayer::Sprite, false, 0), None);
    assert_eq!(shades.shade(NgpLayer::Sprite, false, 4), None);
}

#[test]
fn k2ge_palette_ram_decodes_native_compatible_and_fixed_banks() {
    let mut a = aperture();
    // Native sprite palette 2, pixel code 1. The top nibble of a word is not stored.
    put_word(&mut a, 0x200 + 2 * (4 * 2 + 1), 0xf123);
    // Native plane 2 palette 15, code 3 sits at the very end of its bank.
    put_word(&mut a, 0x300 + 2 * (4 * 15 + 3), 0x0abc);
    // Compatible plane 2, bank 1, shade 3.
    put_word(&mut a, 0x200 + 0x1c0 + 2 * (8 + 3), 0x0456);
    put_word(&mut a, 0x200 + 0x1e0 + 2 * 2, 0x0111); // background index 2
    put_word(&mut a, 0x200 + 0x1f0 + 2 * 7, 0x0fff); // window index 7
    let k2 = view(NgpChip::K2ge, &a).palettes;
    assert_eq!(k2.native[0][2][1], 0x0123);
    assert_eq!(k2.native[2][15][3], 0x0abc);
    assert_eq!(k2.compatible[2][1][3], 0x0456);
    assert_eq!(k2.background[2], 0x0111);
    assert_eq!(k2.window[7], 0x0fff);
    // K1GE has no palette RAM.
    let k1 = view(NgpChip::K1ge, &a).palettes;
    assert_eq!(k1.native[0][2][1], 0);
    assert_eq!(k1.window[7], 0);
}

#[test]
fn colours_expand_each_nibble_by_seventeen() {
    assert_eq!(ngp_rgb(0x0123), [51, 34, 17]);
    assert_eq!(ngp_rgb(0x0fff), [255; 3]);
    assert_eq!(ngp_rgb(0xf000), [0; 3]);
    assert_eq!(ngp_grey(0), 255);
    assert_eq!(ngp_grey(7), 0);
    assert!(ngp_grey(3) > ngp_grey(4));
}

fn irq(pending: &[usize], levels: &[(usize, u8)]) -> NgpIrq {
    let mut irq = NgpIrq {
        pending: pending.iter().fold(0, |bits, i| bits | 1 << i),
        levels: [0; 24],
        iimc: 0,
        dma_vectors: [0; 4],
        pins: 0,
    };
    irq.levels[22] = 7;
    irq.levels[23] = 7;
    for &(i, level) in levels {
        irq.levels[i] = level;
    }
    irq
}

#[test]
fn the_controller_offers_the_highest_level_then_the_lowest_vector() {
    // INT4 (index 2) at 5 beats T0 (index 6) at 3.
    let next = irq(&[6, 2], &[(6, 3), (2, 5)]).next();
    assert_eq!(
        next,
        Some(NgpIrqNext {
            index: 2,
            via_dma: false
        })
    );
    // T0 (vector 40) and T1 (vector 44) at the same level: the lower vector wins.
    let next = irq(&[7, 6], &[(6, 4), (7, 4)]).next();
    assert_eq!(next.map(|n| n.index), Some(6));
    // Levels 0 and 7 mask an ordinary source.
    assert_eq!(irq(&[6], &[(6, 7)]).next(), None);
    assert_eq!(irq(&[6], &[(6, 0)]).next(), None);
    assert_eq!(irq(&[], &[]).next(), None);
}

#[test]
fn nmi_and_the_watchdog_come_first_and_int0_needs_its_enable() {
    let all = &[(2, 6), (6, 6)];
    assert_eq!(irq(&[22, 2], all).next().map(|n| n.index), Some(22));
    assert_eq!(irq(&[23, 22], all).next().map(|n| n.index), Some(22));
    assert_eq!(irq(&[23, 2], all).next().map(|n| n.index), Some(23));
    // INT0 pending at a good level is not offered until IIMC bit 2 enables it.
    let mut int0 = irq(&[0], &[(0, 4)]);
    assert_eq!(int0.next(), None);
    int0.iimc = 4;
    assert_eq!(int0.next().map(|n| n.index), Some(0));
    assert!(int0.int0_enabled());
    assert!(!int0.int0_level());
    assert!(!int0.nmi_both_edges());
    int0.iimc = 7;
    assert!(int0.int0_level() && int0.nmi_both_edges());
}

#[test]
fn an_armed_dma_channel_takes_its_source_ahead_of_ordinary_levels() {
    // Channel 1 is armed on T0 (vector 40 / 4 = 10 hex).
    let mut state = irq(&[6, 2], &[(6, 1), (2, 6)]);
    state.dma_vectors[1] = 0x10;
    assert_eq!(
        state.next(),
        Some(NgpIrqNext {
            index: 6,
            via_dma: true
        })
    );
    let rows = state.rows();
    assert_eq!(rows.len(), 24);
    assert_eq!(rows[6].dma_channel, Some(1));
    assert_eq!(rows[6].info.name, "INTT0");
    assert!(rows[6].pending);
    assert_eq!(rows[2].dma_channel, None);
    // The lowest armed channel is the one a row names.
    state.dma_vectors[0] = 0x10;
    assert_eq!(state.rows()[6].dma_channel, Some(0));
}

#[test]
fn the_source_table_matches_the_vector_map() {
    assert_eq!(NGP_IRQ_SOURCES[0].name, "INT0");
    assert_eq!(NGP_IRQ_SOURCES[0].vector, 0x28);
    assert_eq!(NGP_IRQ_SOURCES[1].name, "INTAD");
    assert_eq!(NGP_IRQ_SOURCES[1].vector, 0x70);
    assert_eq!(NGP_IRQ_SOURCES[22].name, "NMI");
    assert_eq!(NGP_IRQ_SOURCES[22].vector, 0x20);
    assert_eq!(NGP_IRQ_SOURCES[23].name, "INTWD");
    // The 18 sources that can start a transfer are the first 18 and the four completions
    // are not among them.
    assert_eq!(NGP_IRQ_SOURCES.iter().filter(|s| s.dma).count(), 18);
    assert!(NGP_IRQ_SOURCES[..18].iter().all(|s| s.dma));
    // Vectors are distinct.
    for (i, a) in NGP_IRQ_SOURCES.iter().enumerate() {
        for b in &NGP_IRQ_SOURCES[i + 1..] {
            assert_ne!(a.vector, b.vector, "{} and {}", a.name, b.name);
        }
    }
}

fn pair(mode: u8) -> NgpTimerPair {
    NgpTimerPair {
        mode,
        count: [0; 2],
        compare: [0; 2],
        buffer: 0,
        suspended: false,
        output: false,
    }
}

#[test]
fn timer_pairs_decode_their_mode_period_and_clock_fields() {
    assert_eq!(pair(0x00).operating_mode(), NgpTimerMode::EightBit);
    assert_eq!(pair(0x40).operating_mode(), NgpTimerMode::SixteenBit);
    assert_eq!(pair(0x80).operating_mode(), NgpTimerMode::Ppg);
    assert_eq!(pair(0xc0).operating_mode(), NgpTimerMode::Pwm);
    assert_eq!(pair(0xd0).pwm_period(), Some(63));
    assert_eq!(pair(0xe0).pwm_period(), Some(127));
    assert_eq!(pair(0xf0).pwm_period(), Some(255));
    // A zero period field is not a valid PWM, and the other modes have no period.
    assert_eq!(pair(0xc0).pwm_period(), None);
    assert_eq!(pair(0x30).pwm_period(), None);
    // Mode `0b11_01_10_01`: lower timer clock field 1, upper timer clock field 2.
    let p = pair(0b1101_1001);
    assert_eq!(p.clock_field(false), 1);
    assert_eq!(p.clock_field(true), 2);
}

#[test]
fn timer_enables_and_wide_timer_fields_follow_trun_and_the_mode_byte() {
    let wide = |mode| NgpTimerWide {
        mode,
        control: 0,
        count: 0,
        compare: [0; 2],
        buffer: 0,
        capture: [0; 2],
        output: false,
        ff5: false,
    };
    let timers = NgpTimers {
        run: 0b1010_0101,
        phase: 0,
        pairs: [pair(0); 2],
        wide: [wide(0); 2],
        flip_flops: 0,
        buffers: 0,
        t45_control: 0,
        inputs: 0,
        z80_irq: false,
    };
    assert!(timers.prescaler_running());
    assert_eq!(
        (0..7).map(|n| timers.enabled(n)).collect::<Vec<_>>(),
        [true, false, true, false, false, true, false]
    );
    // Bit 2 clears on match, bits 4:3 are the capture mode, bits 1:0 the clock.
    let w = wide(0b0001_1110);
    assert!(w.clears_on_match());
    assert_eq!(w.capture_mode(), 3);
    assert_eq!(w.clock_field(), 2);
    assert!(!wide(0).clears_on_match());
}

#[test]
fn micro_dma_modes_decode_width_step_and_trigger() {
    let channel = |mode, selector| NgpDmaChannel {
        channel: 0,
        source: 0,
        destination: 0,
        count: 0,
        mode,
        selector,
    };
    let cases = [
        (0x00, Some(1), Some(NgpDmaStep::DestinationIncrement)),
        (0x05, Some(2), Some(NgpDmaStep::DestinationDecrement)),
        (0x0a, Some(4), Some(NgpDmaStep::SourceIncrement)),
        (0x0d, Some(2), Some(NgpDmaStep::SourceDecrement)),
        (0x12, Some(4), Some(NgpDmaStep::BothFixed)),
        // The count-only mode moves no bytes.
        (0x14, None, Some(NgpDmaStep::CountOnly)),
        // Width code 3 and everything above `$12` except `$14` are reserved.
        (0x03, None, None),
        (0x13, None, None),
        (0x15, None, None),
    ];
    for (mode, width, step) in cases {
        let c = channel(mode, 0);
        assert_eq!(c.width(), width, "mode {mode:#x}");
        assert_eq!(c.step(), step, "mode {mode:#x}");
    }
    assert!(!channel(0, 0).armed());
    assert!(channel(0, 0x0a).armed());
    assert_eq!(channel(0, 0x0a).trigger().map(|t| t.name), Some("INT0"));
    assert_eq!(channel(0, 0x1c).trigger().map(|t| t.name), Some("INTAD"));
    assert_eq!(channel(0, 0x18).trigger().map(|t| t.name), Some("INTRX0"));
    // Zero is disarmed, and a completion vector cannot start a transfer.
    assert_eq!(channel(0, 0).trigger(), None);
    assert_eq!(channel(0, 0x1d).trigger(), None);
}

#[test]
fn the_adc_and_serial_registers_decode() {
    let adc = NgpAdc {
        mode: 0b0011_1010,
        channel: 1,
        remaining: 12,
        end: false,
        results: [0; 4],
    };
    assert!(adc.busy() && adc.repeat() && adc.scan() && adc.slow());
    assert_eq!(adc.last_channel(), 2);
    let idle = NgpAdc {
        mode: 0,
        remaining: 0,
        ..adc
    };
    assert!(!idle.busy() && !idle.repeat() && !idle.scan() && !idle.slow());

    let serial = |mode| NgpSerial {
        control: 0,
        mode,
        baud: 0x35,
        queued: false,
        remaining: 0,
        stop: None,
    };
    assert_eq!(serial(0b0000_0000).format(), NgpSerialFormat::Synchronous);
    assert_eq!(serial(0b0000_0100).format(), NgpSerialFormat::Uart7);
    assert_eq!(serial(0b0010_1000).format(), NgpSerialFormat::Uart8);
    assert_eq!(serial(0b0000_1100).format(), NgpSerialFormat::Uart9);
    assert!(serial(0x20).receive_enabled());
    assert!(!serial(0x00).receive_enabled());
    assert_eq!(serial(0).divisor_field(), 5);
    let sending = NgpSerial {
        remaining: 40,
        ..serial(0)
    };
    assert!(sending.sending() && !serial(0).sending());
}

fn mcu(gear: u8, wdmod: u8) -> NgpMcuView {
    let zero_wide = NgpTimerWide {
        mode: 0,
        control: 0,
        count: 0,
        compare: [0; 2],
        buffer: 0,
        capture: [0; 2],
        output: false,
        ff5: false,
    };
    NgpMcuView {
        irq: irq(&[], &[]),
        timers: NgpTimers {
            run: 0,
            phase: 0,
            pairs: [pair(0); 2],
            wide: [zero_wide; 2],
            flip_flops: 0,
            buffers: 0,
            t45_control: 0,
            inputs: 0,
            z80_irq: false,
        },
        dma: [NgpDmaChannel {
            channel: 0,
            source: 0,
            destination: 0,
            count: 0,
            mode: 0,
            selector: 0,
        }; 4],
        adc: NgpAdc {
            mode: 0,
            channel: 0,
            remaining: 0,
            end: false,
            results: [0; 4],
        },
        serial: [NgpSerial {
            control: 0,
            mode: 0,
            baud: 0,
            queued: false,
            remaining: 0,
            stop: None,
        }; 2],
        gear,
        wdmod,
        watchdog_running: true,
        watchdog_elapsed: 0,
        watchdog_period: 65_536,
        open_drain: 0,
        gated: false,
        rtc: NgpRtcView {
            control: 1,
            calendar: [0; 7],
            alarm: [0; 4],
            alarm_selected: 0,
            alarm_line: false,
        },
    }
}

#[test]
fn the_clock_gear_and_standby_mode_decode() {
    for (gear, divisor) in [(0, Some(1)), (1, Some(2)), (3, Some(8)), (4, Some(16))] {
        assert_eq!(mcu(gear, 0).gear_divisor(), divisor, "gear {gear}");
    }
    // Gear values above 4 are reserved. Only the low three bits are the register.
    assert_eq!(mcu(5, 0).gear_divisor(), None);
    assert_eq!(mcu(0xfc, 0).gear_divisor(), Some(16));
    assert_eq!(mcu(0, 0x80).halt_mode(), NgpHaltMode::Run);
    assert_eq!(mcu(0, 0x84).halt_mode(), NgpHaltMode::Stop);
    assert_eq!(mcu(0, 0x88).halt_mode(), NgpHaltMode::Idle);
    assert_eq!(mcu(0, 0x8c).halt_mode(), NgpHaltMode::Unspecified);
    assert!(mcu(0, 0x80).watchdog_enabled());
    assert!(!mcu(0, 0x00).watchdog_enabled());
}

#[test]
fn the_calendar_decodes_bcd_and_rejects_malformed_fields() {
    let rtc = NgpRtcView {
        control: 0b11,
        calendar: [0x26, 0x12, 0x31, 0x23, 0x59, 0x58, 0x36],
        alarm: [0xff, 0x07, 0x30, 0xff],
        alarm_selected: 0b0110,
        alarm_line: false,
    };
    assert!(rtc.running() && rtc.alarm_armed());
    assert_eq!(
        rtc.fields(),
        Some(NgpCalendar {
            year: 26,
            month: 12,
            day: 31,
            hour: 23,
            minute: 59,
            second: 58,
            weekday: 6,
            leap_phase: 3,
        })
    );
    let stopped = NgpRtcView { control: 0, ..rtc };
    assert!(!stopped.running() && !stopped.alarm_armed());
    // A guest can write any byte, and `$1a` is not a BCD number.
    let bad = NgpRtcView {
        calendar: [0x26, 0x1a, 1, 0, 0, 0, 0],
        ..rtc
    };
    assert_eq!(bad.fields(), None);
    assert_eq!(ngp_bcd(0x99), Some(99));
    assert_eq!(ngp_bcd(0x9a), None);
    assert_eq!(ngp_bcd(0xa0), None);
}

const FULL: u32 = 1 << 24;

fn sound(psg_selected: bool) -> NgpSoundView {
    let voice = |voice, left, right| NgpVoiceState {
        voice,
        period: 0,
        countdown: 0,
        gate: true,
        attenuation: [0, 0],
        level_q24: [left, right],
    };
    NgpSoundView {
        selection: 0,
        voices: [
            voice(NgpVoice::Tone0, FULL, 0),
            voice(NgpVoice::Tone1, FULL / 2, FULL),
            voice(NgpVoice::Tone2, 0, FULL),
            voice(NgpVoice::Noise, FULL, FULL),
        ],
        noise_control: 0b101,
        lfsr: 0x4000,
        dac: [255, 0],
        dac_q24: [FULL, 0],
        psg_selected,
    }
}

#[test]
fn the_psg_mix_divides_the_voice_sum_by_four() {
    let all = NgpMixControl::default();
    // Left: 1 + 1/2 + 0 + 1 = 2.5 of full scale, over four voices.
    let mixed = sound(true).mixed_q24(all);
    assert_eq!(mixed, [FULL / 4 * 5 / 2, FULL / 4 * 3]);
    assert!(sound(true).noise_white());
    assert_eq!(sound(true).noise_rate(), 1);
}

#[test]
fn muting_and_solo_change_the_preview_only() {
    let s = sound(true);
    let muted = NgpMixControl::default().with_muted(NgpMixSource::Voice(NgpVoice::Tone0), true);
    assert!(!muted.audible(NgpMixSource::Voice(NgpVoice::Tone0)));
    assert!(muted.audible(NgpMixSource::Voice(NgpVoice::Tone1)));
    assert_eq!(s.mixed_q24(muted), [(FULL / 2 + FULL) / 4, FULL / 4 * 3]);
    // Solo wins over mute: only the soloed voices are heard.
    let solo = muted.with_solo(NgpMixSource::Voice(NgpVoice::Noise), true);
    assert!(solo.audible(NgpMixSource::Voice(NgpVoice::Noise)));
    assert!(!solo.audible(NgpMixSource::Voice(NgpVoice::Tone1)));
    assert_eq!(s.mixed_q24(solo), [FULL / 4, FULL / 4]);
    // Soloing the muted voice brings it back.
    let both = solo.with_solo(NgpMixSource::Voice(NgpVoice::Tone0), true);
    assert!(both.audible(NgpMixSource::Voice(NgpVoice::Tone0)));
    // Clearing every solo returns to the mute list.
    let cleared = solo.with_solo(NgpMixSource::Voice(NgpVoice::Noise), false);
    assert!(!cleared.audible(NgpMixSource::Voice(NgpVoice::Tone0)));
    assert!(cleared.audible(NgpMixSource::Voice(NgpVoice::Noise)));
    // The view itself is untouched by a control.
    assert_eq!(s, sound(true));
}

#[test]
fn the_dac_path_is_one_source_for_both_sides() {
    let s = sound(false);
    assert_eq!(s.mixed_q24(NgpMixControl::default()), [FULL, 0]);
    let muted = NgpMixControl::default().with_muted(NgpMixSource::Dac, true);
    assert_eq!(s.mixed_q24(muted), [0, 0]);
    // The PSG voices do not matter while the DACs are routed, even when soloed.
    let solo = NgpMixControl::default().with_solo(NgpMixSource::Voice(NgpVoice::Noise), true);
    assert_eq!(s.mixed_q24(solo), [0, 0]);
    let solo_dac = NgpMixControl::default().with_solo(NgpMixSource::Dac, true);
    assert_eq!(s.mixed_q24(solo_dac), [FULL, 0]);
}

#[test]
fn flash_chips_count_their_dirty_and_protected_blocks() {
    let block = |index, protected, dirty| NgpFlashBlock {
        index,
        start: u32::from(index) * 0x1_0000,
        len: 0x1_0000,
        protected,
        dirty,
    };
    let chip = NgpFlashChip {
        select: 0,
        base: 0x20_0000,
        megabits: 4,
        manufacturer: 0x98,
        device: 0xab,
        writable: true,
        phase: NgpFlashPhase::Array,
        autoselect: false,
        acknowledge: false,
        busy: NgpFlashBusy::Idle,
        deadline: None,
        blocks: vec![
            block(0, false, true),
            block(1, true, false),
            block(2, true, true),
        ],
    };
    assert_eq!(chip.dirty_blocks(), 2);
    assert_eq!(chip.protected_blocks(), 2);
}

#[test]
fn bank_three_registers_read_their_lanes() {
    let bank = [0x1234_5678, 0x00ab_cdef, 0x1111_2222, 0xdead_beef];
    for (register, value, name, bytes) in [
        (NgpBankReg::A, 0x78, "RA3", 1),
        (NgpBankReg::W, 0x56, "RW3", 1),
        (NgpBankReg::Wa, 0x5678, "RWA3", 2),
        (NgpBankReg::C, 0xef, "RC3", 1),
        (NgpBankReg::B, 0xcd, "RB3", 1),
        (NgpBankReg::Qc, 0xab, "QC3", 1),
        (NgpBankReg::Bc, 0xcdef, "RBC3", 2),
        (NgpBankReg::D, 0x22, "RD3", 1),
        (NgpBankReg::Xde, 0x1111_2222, "XDE3", 4),
        (NgpBankReg::Xhl, 0xdead_beef, "XHL3", 4),
    ] {
        assert_eq!(register.read(bank), value, "{name}");
        assert_eq!(register.name(), name);
        assert_eq!(register.bytes(), bytes, "{name}");
    }
}

#[test]
fn the_call_table_is_indexed_by_call_number() {
    for (index, signature) in NGP_BIOS_CALLS.iter().enumerate() {
        assert_eq!(usize::from(signature.id), index);
        if let Some(name) = signature.name {
            assert!(name.starts_with("VECT_"), "{name}");
        }
        assert_eq!(ngp_bios_signature(signature.id), *signature);
    }
    assert_eq!(ngp_bios_signature(0x00).name, Some("VECT_SHUTDOWN"));
    assert_eq!(ngp_bios_signature(0x0e).name, Some("VECT_GEMODESET"));
    assert_eq!(ngp_bios_signature(0x1a).name, Some("VECT_COMGETBUFDATA"));
    // The four slots the spec leaves unnamed have no assumed ABI.
    for id in [0x03, 0x0a, 0x0c, 0x0f] {
        let signature = ngp_bios_signature(id);
        assert_eq!(signature.name, None, "{id:#x}");
        assert!(signature.inputs.is_empty() && signature.outputs.is_empty());
    }
    // A number past the table is a slot nothing is known about.
    let beyond = ngp_bios_signature(0x40);
    assert_eq!((beyond.id, beyond.name), (0x40, None));
    assert!(beyond.inputs.is_empty() && beyond.outputs.is_empty());
}

#[test]
fn call_arguments_and_results_decode_against_the_documented_registers() {
    let write = ngp_bios_signature(0x06);
    assert_eq!(write.name, Some("VECT_FLASHWRITE"));
    let bank = [0x0000_0001, 0x0000_0010, 0x0000_4000, 0x0000_6000];
    let inputs = ngp_bios_values(write.inputs, bank);
    let names: Vec<_> = inputs.iter().map(|v| (v.name, v.value)).collect();
    assert_eq!(
        names,
        [
            ("chip", 1),
            ("units", 0x10),
            ("source", 0x6000),
            ("destination", 0x4000)
        ]
    );
    let outputs = ngp_bios_values(write.outputs, [0xaa, 0, 0, 0]);
    assert_eq!(outputs.len(), 1);
    assert_eq!((outputs[0].name, outputs[0].value), ("status", 0xaa));
    assert_eq!(outputs[0].register, NgpBankReg::A);

    // The alarm calls take the day in the third byte of `XBC3`.
    let alarm = ngp_bios_values(ngp_bios_signature(0x09).inputs, [0, 0x0012_0830, 0, 0]);
    let alarm: Vec<_> = alarm.iter().map(|v| (v.name, v.value)).collect();
    assert_eq!(alarm, [("day", 0x12), ("hour", 0x08), ("minute", 0x30)]);

    // The receive status is a 16-bit result.
    let status = ngp_bios_values(ngp_bios_signature(0x18).outputs, [0x0001_0203, 0, 0, 0]);
    assert_eq!(status[0].value, 0x0203);
    assert_eq!(status[0].register.bytes(), 2);

    // A call with no documented fields decodes to nothing.
    assert!(ngp_bios_values(ngp_bios_signature(0x00).inputs, bank).is_empty());
    assert!(ngp_bios_values(ngp_bios_signature(0x00).outputs, bank).is_empty());
}
