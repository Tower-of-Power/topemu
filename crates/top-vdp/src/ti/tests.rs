// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};
use core::num::{NonZeroU32, NonZeroU64};
use top_state::{Form, MachineIdentity, Scratch, Synced, decode, encode, size_bound};

use super::picture::{GRAPHICS_START, TEXT_START};
use super::*;
use crate::sms::VideoSignal;

const INPUT_TICKS: NonZeroU32 = NonZeroU32::new(15).unwrap();
const DOT: u64 = 30;
const LINE: u64 = DOT * 342;
const FIELD: u64 = LINE * 262;
const FRAME_EDGE: u64 = LINE * 192;
/// Ten T-states. With the display off a request is served within 263 ticks
/// (19 q and one gap of four dots), and 26 q (195 ticks) later no access can
/// disturb it any more.
const SAFE: u64 = 450;
/// First whole tick at which a TMS9918A status read sees F (21 q).
const FRAME_SEEN: u64 = 158;

fn chip() -> TiVdp {
    TiVdp::new(Config::new(TiPart::Tms9918a, INPUT_TICKS))
}

fn port(chip: &mut TiVdp, tick: u64, op: PortAccess) -> Option<u8> {
    chip.access(tick, op, |_| {}).unwrap()
}

fn command(chip: &mut TiVdp, tick: u64, low: u8, high: u8) {
    port(chip, tick, PortAccess::WriteControl(low));
    port(chip, tick, PortAccess::WriteControl(high));
}

fn register(chip: &mut TiVdp, tick: u64, reg: u8, value: u8) {
    command(chip, tick, value, 0xc0 | reg); // D7 selects a register even for code 11.
}

fn address(chip: &mut TiVdp, tick: u64, address: u16, write: bool) {
    let [low, high] = address.to_le_bytes();
    command(chip, tick, low, high | if write { 0x40 } else { 0 });
}

fn store(chip: &mut TiVdp, tick: &mut u64, addr: u16, bytes: &[u8]) {
    address(chip, *tick, addr, true);
    for &byte in bytes {
        port(chip, *tick, PortAccess::WriteData(byte));
        *tick += SAFE;
    }
    chip.advance_through(*tick, |_| {}).unwrap();
}

fn prepare(chip: &mut TiVdp) {
    // All writes run with display off. Use disjoint graphics, text and sprite
    // table locations. A terminator suppresses all default RAM sprites.
    for (r, value) in [0, 0x80, 6, 0x20, 1, 0x30, 2, 0xa2].into_iter().enumerate() {
        register(chip, 0, u8::try_from(r).unwrap(), value);
    }
    store(chip, &mut 0, 0x1800, &[0xd0]);
}

fn signal(chip: &mut TiVdp, line: u16, x: u16) -> VideoSignal {
    let tick = FIELD + u64::from(line) * LINE + u64::from(x) * DOT;
    let mut last = None;
    chip.advance_through(tick, |Event::Video(sample)| {
        if sample.tick == tick {
            assert_eq!((sample.line, sample.x), (line, x));
            last = Some(sample.signal);
        }
    })
    .unwrap();
    last.unwrap()
}

fn active(index: u8) -> VideoSignal {
    VideoSignal::ActiveTi(TiOutput::Composite, index)
}

fn border(index: u8) -> VideoSignal {
    VideoSignal::BorderTi(TiOutput::Composite, index)
}

#[test]
fn graphics_i_emits_indices_and_resolves_zero_to_backdrop() {
    let mut vdp = chip();
    prepare(&mut vdp);
    let mut tick = SAFE;
    // Use name table at $1C00 and leave the sprite terminator at $1800.
    register(&mut vdp, tick, 2, 7);
    store(&mut vdp, &mut tick, 0x1c00, &[9]);
    store(&mut vdp, &mut tick, 0x0848, &[0xa0]);
    store(&mut vdp, &mut tick, 0x0801, &[0xc0]);
    register(&mut vdp, tick, 1, 0xc0);
    assert_eq!(signal(&mut vdp, 0, GRAPHICS_START - 1), border(2));
    assert_eq!(signal(&mut vdp, 0, GRAPHICS_START), active(12));
    assert_eq!(signal(&mut vdp, 0, GRAPHICS_START + 1), active(2));
    assert_eq!(signal(&mut vdp, 0, GRAPHICS_START + 2), active(12));
    assert_eq!(signal(&mut vdp, 0, PICTURE_DOTS - 1), border(2));
}

#[test]
fn text_uses_six_bits_per_name_with_its_own_origin_and_no_sprites() {
    let mut vdp = chip();
    prepare(&mut vdp);
    let mut tick = SAFE;
    register(&mut vdp, tick, 2, 7);
    store(&mut vdp, &mut tick, 0x1c00, &[1, 2]);
    store(&mut vdp, &mut tick, 0x0828, &[0x80]); // Column zero of row one uses name 5.
    store(&mut vdp, &mut tick, 0x1c00 + 40, &[5]);
    store(&mut vdp, &mut tick, 0x0808, &[0x87]);
    store(&mut vdp, &mut tick, 0x0810, &[0x40]);
    store(&mut vdp, &mut tick, 0x1800, &[0xff, 6, 0, 6]);
    store(&mut vdp, &mut tick, 0x1000, &[0xff]);
    register(&mut vdp, tick, 1, 0xd0);
    assert_eq!(signal(&mut vdp, 0, TEXT_START - 1), border(2));
    for (offset, index) in [10, 2, 2, 2, 2, 10, 2, 10].into_iter().enumerate() {
        assert_eq!(
            signal(&mut vdp, 0, TEXT_START + u16::try_from(offset).unwrap()),
            active(index)
        );
    }
    assert_eq!(signal(&mut vdp, 0, TEXT_START + 240), border(2));
    assert_eq!(signal(&mut vdp, 8, TEXT_START), active(10));
}

#[test]
fn graphics_ii_selects_the_three_pages_and_per_row_colours() {
    let mut vdp = chip();
    prepare(&mut vdp);
    let mut tick = SAFE;
    register(&mut vdp, tick, 2, 7);
    register(&mut vdp, tick, 3, 0xff);
    register(&mut vdp, tick, 4, 3);
    for page in 0..3 {
        let pattern = page * 0x800 + 8;
        store(&mut vdp, &mut tick, 0x1c00 + page * 256, &[1]);
        store(&mut vdp, &mut tick, pattern, &[0x80, 0x40]);
        store(
            &mut vdp,
            &mut tick,
            0x2000 + pattern,
            &[0x35 + u8::try_from(page).unwrap() * 0x20, 0xca],
        );
    }
    register(&mut vdp, tick, 0, 2);
    register(&mut vdp, tick, 1, 0xc0);
    for (line, index) in [(0, 3), (64, 5), (128, 7)] {
        assert_eq!(signal(&mut vdp, line, GRAPHICS_START), active(index));
        assert_eq!(signal(&mut vdp, line, GRAPHICS_START + 1), active(5));
        assert_eq!(signal(&mut vdp, line + 1, GRAPHICS_START), active(10));
        assert_eq!(signal(&mut vdp, line + 1, GRAPHICS_START + 1), active(12));
    }
}

#[test]
fn graphics_ii_partial_masks_follow_the_single_source_99xx_model() {
    let mut vdp = chip();
    prepare(&mut vdp);
    let mut tick = SAFE;
    register(&mut vdp, tick, 2, 7);
    register(&mut vdp, tick, 3, 0x80);
    register(&mut vdp, tick, 4, 1);
    // Name 8 puts a bit on A6. R3 removes this bit from both the
    // pattern and colour offsets. R4 passes A11 for the pattern only.
    store(&mut vdp, &mut tick, 0x1c00 + 256, &[8]);
    store(&mut vdp, &mut tick, 0x0800, &[0x80]);
    store(&mut vdp, &mut tick, 0x2000, &[0x67]);
    register(&mut vdp, tick, 0, 2);
    register(&mut vdp, tick, 1, 0xc0);
    assert_eq!(signal(&mut vdp, 64, GRAPHICS_START), active(6));
}

#[test]
fn multicolour_uses_four_dot_blocks_and_the_absolute_line_row_index() {
    let mut vdp = chip();
    prepare(&mut vdp);
    let mut tick = SAFE;
    register(&mut vdp, tick, 2, 7);
    store(&mut vdp, &mut tick, 0x1c00, &[1]);
    store(&mut vdp, &mut tick, 0x1c00 + 32, &[1]);
    store(&mut vdp, &mut tick, 0x0808, &[0x34, 0x56, 0x78]);
    register(&mut vdp, tick, 1, 0xc8);
    for (line, left, right) in [(0, 3, 4), (3, 3, 4), (4, 5, 6), (8, 7, 8)] {
        for offset in 0..8 {
            assert_eq!(
                signal(&mut vdp, line, GRAPHICS_START + offset),
                active(if offset < 4 { left } else { right })
            );
        }
    }
}

#[test]
fn mixed_mode_and_display_off_show_resolved_backdrop() {
    let mut vdp = chip();
    prepare(&mut vdp);
    register(&mut vdp, SAFE, 1, 0xd8);
    assert_eq!(signal(&mut vdp, 0, GRAPHICS_START), border(2));
    register(&mut vdp, FIELD + LINE, 7, 0);
    register(&mut vdp, FIELD + LINE, 1, 0);
    assert_eq!(signal(&mut vdp, 1, GRAPHICS_START), border(1));
}

#[test]
fn write_echo_and_prefetch_share_the_buffer_and_wrap() {
    let mut vdp = chip();
    let mut tick = 0;
    store(&mut vdp, &mut tick, 0x3fff, &[0x11, 0x22]);

    address(&mut vdp, tick, 0x3fff, false);
    // Setup at dot 30, ready 143 ticks later, so the slot is dot 37.
    vdp.advance_until(37 * DOT, |_| {}).unwrap();
    assert_eq!(vdp.state.buffer, 0x22);
    vdp.advance_through(37 * DOT, |_| {}).unwrap();
    assert_eq!(vdp.state.buffer, 0x11);
    assert_eq!(
        port(&mut vdp, tick + SAFE, PortAccess::ReadData),
        Some(0x11)
    );
    assert_eq!(
        port(&mut vdp, tick + 2 * SAFE, PortAccess::ReadData),
        Some(0x22)
    );
    assert_eq!(vdp.state.address, 2);
}

#[test]
fn data_and_status_abort_the_pair_and_register_command_has_address_side_effects() {
    let mut vdp = chip();
    // Single-source address low-byte updates.
    address(&mut vdp, 0, 0x1211, true);
    port(&mut vdp, 0, PortAccess::WriteControl(0xab));
    assert_eq!(vdp.state.address, 0x12ab);
    assert_eq!(port(&mut vdp, 0, PortAccess::ReadStatus), Some(0));
    assert_eq!(port(&mut vdp, 0, PortAccess::ReadStatus), Some(31));
    command(&mut vdp, 0, 0x80, 0xf9);
    assert_eq!(vdp.state.registers[1], 0x80);
    assert_eq!(vdp.state.address, 0x3980);
    port(&mut vdp, 0, PortAccess::WriteControl(0x55));
    port(&mut vdp, 0, PortAccess::WriteData(0xff));
    command(&mut vdp, SAFE, 0x23, 0x41);
    assert_eq!(vdp.state.address, 0x0123);
}

#[test]
fn dram_permutation_maps_row_and_column_bits_for_both_transfer_directions() {
    let mut vdp = chip();
    let mut tick = 0;
    // 4 KiB mode logical VA12 becomes the 16 KiB column VA6, while
    // VA6 becomes row bit VA7 and VA13 remains unchanged.
    let mappings = [
        (0x1001, 0x0041, 2),
        (0x0042, 0x0082, 3),
        (0x2040, 0x2080, 4),
    ];
    for (logical, _, value) in mappings {
        store(&mut vdp, &mut tick, logical, &[value]);
    }
    register(&mut vdp, tick, 1, 0x80);
    for (_, physical, value) in mappings {
        address(&mut vdp, tick, physical, false);
        tick += SAFE;
        assert_eq!(port(&mut vdp, tick, PortAccess::ReadData), Some(value));
        tick += SAFE;
    }
    store(&mut vdp, &mut tick, 0x2080, &[0x7e]);
    register(&mut vdp, tick, 1, 0);
    address(&mut vdp, tick, 0x2040, false);
    assert_eq!(
        port(&mut vdp, tick + SAFE, PortAccess::ReadData),
        Some(0x7e)
    );
}

#[test]
fn transparent_and_offscreen_sprites_collide_but_the_fifth_cannot() {
    for collide in [false, true] {
        let mut vdp = chip();
        prepare(&mut vdp);
        let mut tick = SAFE;
        store(
            &mut vdp,
            &mut tick,
            0x1800,
            &[
                0xff,
                0,
                0,
                0x80, // Transparent and entirely left of the picture.
                0xff,
                if collide { 0 } else { 12 },
                0,
                0x86,
                0xff,
                4,
                0,
                7,
                0xff,
                8,
                0,
                8,
                0xff,
                4,
                0,
                9, // Overlaps sprite 2 but cannot collide or render.
                0xd0,
                0,
                0,
                0,
            ],
        );
        store(&mut vdp, &mut tick, 0x1000, &[0x80]);
        register(&mut vdp, tick, 1, 0xc0);
        // F from setup field would otherwise inhibit overflow.
        port(&mut vdp, FIELD, PortAccess::ReadStatus);
        assert_eq!(signal(&mut vdp, 0, GRAPHICS_START + 4), active(7));
        let at = FIELD + u64::from(GRAPHICS_START + 5) * DOT;
        assert_eq!(
            port(&mut vdp, at, PortAccess::ReadStatus),
            Some(if collide { 0x64 } else { 0x44 })
        );
        assert_eq!(port(&mut vdp, at, PortAccess::ReadStatus), Some(4));
        assert!(!vdp.irq_asserted());
    }
}

#[test]
fn collision_latches_at_the_overlapping_dot_and_can_reassert_after_a_read() {
    let mut vdp = chip();
    prepare(&mut vdp);
    let mut tick = SAFE;
    store(
        &mut vdp,
        &mut tick,
        0x1800,
        &[0xff, 20, 0, 0, 0xff, 20, 0, 6, 0xd0],
    );
    store(&mut vdp, &mut tick, 0x1000, &[0xc0]);
    register(&mut vdp, tick, 1, 0xc0);
    port(&mut vdp, FIELD, PortAccess::ReadStatus);
    let first = FIELD + u64::from(GRAPHICS_START + 20) * DOT;
    let read = |vd: &mut TiVdp, at| port(vd, at, PortAccess::ReadStatus);
    assert_eq!(read(&mut vdp, first - 1), Some(2));
    assert_eq!(read(&mut vdp, first), Some(COLLISION | 2));
    assert_eq!(read(&mut vdp, first), Some(2));
    assert_eq!(read(&mut vdp, first + DOT), Some(COLLISION | 2));
}

#[test]
fn sprite_priority_magnification_early_clock_and_16px_pattern_order() {
    let mut vdp = chip();
    prepare(&mut vdp);
    let mut tick = SAFE;
    store(
        &mut vdp,
        &mut tick,
        0x1800,
        &[0xff, 40, 3, 0x80, 0xff, 40, 3, 0x86, 0xff, 8, 3, 7, 0xd0],
    );
    // Index 3 aliases base 0 when large. Top right and bottom left use
    // distinct pattern rows. Early clock places the first two at x=8.
    store(&mut vdp, &mut tick, 0x1000, &[0x80]);
    store(&mut vdp, &mut tick, 0x1008, &[0x40]);
    store(&mut vdp, &mut tick, 0x1010, &[0x80]);
    register(&mut vdp, tick, 1, 0xc3);
    for (line, x, index) in [
        (0, 7, 2),
        (0, 8, 6),
        (0, 9, 6),
        (0, 10, 2),
        (0, 24, 6),
        (1, 8, 6),
        (15, 8, 2),
        (16, 8, 2),
        (16, 10, 6),
        (17, 11, 6),
    ] {
        assert_eq!(signal(&mut vdp, line, GRAPHICS_START + x), active(index));
    }
}

#[test]
fn pending_frame_gates_irq_and_read_status_consumes_it() {
    let mut vdp = chip();
    vdp.advance_until(FRAME_EDGE, |_| {}).unwrap();
    assert_eq!(vdp.peek_status(), 0);
    vdp.advance_through(FRAME_EDGE, |_| {}).unwrap();
    assert_eq!(vdp.advance_until(FRAME_EDGE, |_| {}), Err(Error::Past));
    assert_eq!(vdp.peek_status(), FRAME);
    assert!(!vdp.irq_asserted());
    register(&mut vdp, FRAME_EDGE, 1, 0x20);
    assert!(vdp.irq_asserted());
    register(&mut vdp, FRAME_EDGE, 1, 0);
    assert!(!vdp.irq_asserted());
    register(&mut vdp, FRAME_EDGE, 1, 0x20);
    assert!(vdp.irq_asserted());
    let read = FRAME_EDGE + FRAME_SEEN;
    assert_eq!(port(&mut vdp, read, PortAccess::ReadStatus), Some(FRAME));
    assert!(!vdp.irq_asserted());
    assert_eq!(port(&mut vdp, read, PortAccess::ReadStatus), Some(31));
}

fn machine() -> Synced<TiVdp> {
    Synced::new(
        chip(),
        NonZeroU64::MIN,
        &MachineIdentity {
            fingerprint: [0; 16],
            behaviour_epoch: 1,
            tables: 0,
            continuations: &[],
            host_event_capacity: 0,
        },
    )
    .unwrap()
}

fn prepare_tie(vdp: &mut TiVdp) {
    register(vdp, 0, 1, 0xa0);
    // Ready 75 ticks later, exactly at the slot of dot 1 on line 192.
    address(vdp, FRAME_EDGE - 45, 0x0123, true);
    port(vdp, FRAME_EDGE - 45, PortAccess::WriteData(0x7e));
}

fn read_tie(vdp: &mut TiVdp) -> [Option<u8>; 4] {
    [
        port(vdp, FRAME_EDGE + 45, PortAccess::ReadStatus),
        port(vdp, FRAME_EDGE + 45, PortAccess::ReadData),
        port(vdp, FRAME_EDGE + FRAME_SEEN, PortAccess::ReadStatus),
        port(vdp, FRAME_EDGE + FRAME_SEEN, PortAccess::ReadStatus),
    ]
}

#[test]
fn pending_request_and_frame_edge_replay_after_positional_and_file_restore() {
    let mut straight = chip();
    prepare_tie(&mut straight);
    let expected = read_tie(&mut straight);
    assert_eq!(expected, [Some(0), Some(0x7e), Some(FRAME | 31), Some(31)]);
    assert_eq!(straight.vram.bytes()[0x0123], 0x7e);
    assert!(!straight.irq_asserted());

    // Before the edge, F pending with the write waiting, and both served.
    for (cut, waiting, edge) in [
        (FRAME_EDGE - 1, true, None),
        (FRAME_EDGE, true, None),
        (FRAME_EDGE + 1, true, Some(FRAME_EDGE)),
        (FRAME_EDGE + DOT, true, Some(FRAME_EDGE)),
        (FRAME_EDGE + DOT + 1, false, Some(FRAME_EDGE)),
    ] {
        let mut split = machine();
        prepare_tie(&mut split.sys);
        split.sys.advance_until(cut, |_| {}).unwrap();
        assert_eq!(split.sys.state.transfer.is_some(), waiting);
        assert_eq!(split.sys.state.last_service.is_some(), !waiting);
        assert_eq!(split.sys.state.frame_edge, edge);
        split.set_cut(top_time::Time::md(cut));
        let seed = split.sys.scalars();
        let mut wire = vec![0; size_bound(&split)];
        encode(&split, Form::Positional, &mut wire, &mut Scratch::new(seed)).unwrap();
        let mut restored = machine();
        let mut scratch = Scratch::new(restored.sys.scalars());
        decode(&mut restored, Form::Positional, &wire, &mut scratch).unwrap();
        assert_eq!(read_tie(&mut restored.sys), expected);
        assert_eq!(restored.sys.scalars(), straight.scalars());
        assert_eq!(restored.sys.vram.bytes(), straight.vram.bytes());

        let identity = file::Identity {
            major: 1,
            release: 0,
            power: file::PowerOn::default(),
            fields: &[],
            manifest: &[],
        };
        let mut scratch = Scratch::new(seed);
        let mut bytes = vec![
            0;
            file::buffer_requirements(&split, &identity, &mut scratch)
                .unwrap()
                .0
        ];
        let length = file::encode(&split, &identity, &mut bytes, &mut scratch).unwrap();
        assert!(bytes[..length].windows(4).any(|tag| tag == b"TIVD"));
        let mut restored = machine();
        file::decode(
            &mut restored,
            &identity,
            &bytes[..length],
            &mut Scratch::new(seed),
            &mut file::Directory::new(4),
            file::MediaPolicy::Require,
        )
        .unwrap();
        assert_eq!(read_tie(&mut restored.sys), expected);
        assert_eq!(restored.sys.scalars(), straight.scalars());
        assert_eq!(restored.sys.vram.bytes(), straight.vram.bytes());
    }
}

#[test]
fn all_parts_keep_the_nominal_raster_and_tag_native_indices() {
    for (part, lines, output) in [
        (TiPart::Tms9918a, 262_u16, TiOutput::Composite),
        (TiPart::Tms9928a, 262, TiOutput::Component),
        (TiPart::Tms9929a, 313, TiOutput::Component),
    ] {
        let mut vdp = TiVdp::new(Config::new(part, INPUT_TICKS));
        let mut sample = None;
        vdp.advance_until(u64::from(lines) * LINE, |Event::Video(dot)| {
            sample = Some(dot);
        })
        .unwrap();
        assert_eq!(vdp.next_dot(), (u64::from(lines) * LINE, 0, 0));
        assert_eq!(sample.unwrap().signal, VideoSignal::BorderTi(output, 1));
    }
}

#[test]
fn waiting_request_uses_the_dram_organization_of_its_slot() {
    let mut vdp = chip();
    address(&mut vdp, 0, 0x1001, true);
    port(&mut vdp, 0, PortAccess::WriteData(0x5c));
    register(&mut vdp, 1, 1, 0x80);
    vdp.advance_through(SAFE, |_| {}).unwrap();
    assert_eq!(vdp.vram.bytes()[0x1001], 0x5c);
    assert_eq!(vdp.vram.bytes()[0x0041], 0);
}

#[test]
fn frame_pending_suppresses_fifth_sprite_latch_until_status_read() {
    let mut vdp = chip();
    prepare(&mut vdp);
    let mut tick = SAFE;
    let entries = [0xff, 0, 0, 1].repeat(5);
    store(&mut vdp, &mut tick, 0x1800, &entries);
    register(&mut vdp, tick, 1, 0x80);
    vdp.advance_through(FIELD, |_| {}).unwrap();
    register(&mut vdp, FIELD, 1, 0xc0);
    let scan = FIELD + u64::from(GRAPHICS_START) * DOT;
    // The scan stops at index 4, but F suppresses the overflow bit.
    assert_eq!(
        port(&mut vdp, scan, PortAccess::ReadStatus),
        Some(FRAME | 4)
    );
    assert_eq!(
        port(&mut vdp, scan + LINE, PortAccess::ReadStatus),
        Some(OVERFLOW | 4)
    );
}

#[test]
fn collision_latches_right_of_the_captured_border() {
    let mut vdp = chip();
    prepare(&mut vdp);
    let mut tick = SAFE;
    store(
        &mut vdp,
        &mut tick,
        0x1800,
        &[0xff, 255, 0, 0, 0xff, 255, 0, 2, 0xd0],
    );
    // The rightmost bit of the top-right tile, doubled to x=285..286.
    store(&mut vdp, &mut tick, 0x1010, &[1]);
    register(&mut vdp, tick, 1, 0xc3);
    port(&mut vdp, FIELD, PortAccess::ReadStatus);
    let collision = FIELD + u64::from(GRAPHICS_START + 285) * DOT;
    const { assert!(GRAPHICS_START + 285 > PICTURE_DOTS) };
    assert_eq!(
        port(&mut vdp, collision - 1, PortAccess::ReadStatus),
        Some(2)
    );
    assert_eq!(
        port(&mut vdp, collision, PortAccess::ReadStatus),
        Some(COLLISION | 2)
    );
}

#[test]
fn invalid_ti_state_rejects_mismatched_configuration_or_impossible_phase() {
    let vdp = chip();
    let config = vdp.config();
    let cold = vdp.scalars();
    assert_eq!(TiVdp::validate(&cold, config), Ok(()));
    assert_eq!(
        TiVdp::validate(&cold, &Config::new(TiPart::Tms9929a, INPUT_TICKS)),
        Err(StateError::IncompatibleOption("TI VDP configuration"))
    );
    for state in [
        Scalars {
            last_sprite: 32,
            ..cold
        },
        Scalars {
            consumed_cursor: true,
            ..cold
        },
        Scalars {
            next_dot: 1,
            ..cold
        },
        Scalars {
            next_dot: 2 * DOT,
            ..cold
        },
        Scalars {
            // One tick more than the longest request delay.
            transfer: Some(Transfer {
                ready: 144,
                ..Transfer::default()
            }),
            ..cold
        },
        Scalars {
            transfer: Some(Transfer {
                address: 0x4000,
                ..Transfer::default()
            }),
            ..cold
        },
        Scalars {
            // Dot 259 of the line passed without serving it.
            cursor: LINE,
            next_dot: LINE,
            transfer: Some(Transfer::default()),
            ..cold
        },
        Scalars {
            // Dot 0 is not processed yet.
            last_service: Some(Service::default()),
            ..cold
        },
        Scalars {
            status: FRAME,
            ..cold
        },
        Scalars {
            cursor: FIELD,
            next_dot: FIELD,
            frame_edge: Some(FRAME_EDGE),
            ..cold
        },
        Scalars {
            cursor: FIELD,
            next_dot: FIELD,
            status: FRAME,
            frame_edge: Some(FRAME_EDGE + DOT),
            ..cold
        },
        Scalars {
            cursor: DOT,
            next_dot: DOT,
            last_service: Some(Service {
                tick: 1,
                ..Service::default()
            }),
            ..cold
        },
    ] {
        assert_eq!(
            TiVdp::validate(&state, config),
            Err(StateError::InvalidScalar)
        );
    }
}

#[test]
fn pal_9929a_wraps_after_313_lines_and_asserts_at_line_192_each_field() {
    let mut vdp = TiVdp::new(Config::new(TiPart::Tms9929a, INPUT_TICKS));
    let field = 313 * LINE;
    register(&mut vdp, 0, 1, 0x20);
    for origin in [0, field] {
        assert_eq!(
            port(&mut vdp, origin + FRAME_EDGE - 1, PortAccess::ReadStatus),
            Some(if origin == 0 { 0 } else { 31 })
        );
        assert_eq!(
            port(&mut vdp, origin + FRAME_EDGE + 180, PortAccess::ReadStatus),
            Some(FRAME | 31)
        );
        assert!(!vdp.irq_asserted());
        vdp.advance_until(origin + field, |_| {}).unwrap();
        assert_eq!(vdp.next_dot(), (origin + field, 0, 0));
    }
}

/// Display on from tick zero with 16 KiB organization, $10 + n in byte n and
/// the address at zero.
fn active_chip(r0: u8, r1: u8) -> TiVdp {
    let mut vdp = chip();
    register(&mut vdp, 0, 0, r0);
    register(&mut vdp, 0, 1, 0xc0 | r1);
    for n in 0..64 {
        let _ = vdp.vram.write(usize::from(n), &[0x10 + n]);
    }
    address(&mut vdp, 0, 0, true);
    vdp
}

fn advance(vdp: &mut TiVdp, tick: u64) {
    vdp.advance_through(tick, |_| {}).unwrap();
}

#[test]
fn slot_grids_have_the_specified_counts_and_longest_gaps() {
    for (r0, r1, count, longest) in [
        (0, 0xc0, 19, 32),
        (2, 0xc0, 19, 32),
        // 8 dots between fetches, 30 across the blanked sprite cycles.
        (0, 0xc8, 51, 30),
        (0, 0xd0, 91, 6),
        (0, 0x80, 107, 4),
        // Mixed modes: Text first, then Multicolour.
        (2, 0xd8, 91, 6),
        (2, 0xc8, 51, 30),
    ] {
        let mut vdp = chip();
        register(&mut vdp, 0, 0, r0);
        register(&mut vdp, 0, 1, r1);
        let slots: Vec<_> = (0..DOTS_PER_LINE)
            .filter(|&dot| vdp.is_cpu_slot(10, dot))
            .collect();
        let wrap = slots[0] + DOTS_PER_LINE - slots[slots.len() - 1];
        let gap = slots
            .windows(2)
            .map(|pair| pair[1] - pair[0])
            .chain([wrap])
            .max();
        assert_eq!((slots.len(), gap), (count, Some(longest)), "{r0:x} {r1:x}");
    }
}

#[test]
fn grid_changes_at_dot_299_and_on_the_last_field_line() {
    for part in [TiPart::Tms9918a, TiPart::Tms9929a] {
        let mut vdp = TiVdp::new(Config::new(part, INPUT_TICKS));
        register(&mut vdp, 0, 1, 0xc0);
        let last = part.lines_per_field() - 1;
        // Dots 263 and 301 are Refresh slots but not Graphics slots.
        for (line, dot, refresh) in [
            (190, 301, false),
            (191, 263, false),
            (191, 301, true),
            (192, 263, true),
            (last - 1, 263, true),
            (last - 1, 301, false),
            (last, 263, false),
            (last, 301, false),
            (0, 263, false),
        ] {
            assert_eq!(vdp.is_cpu_slot(line, dot), refresh, "{part:?} {line} {dot}");
        }
    }
}

#[test]
fn requests_need_10_q_for_a_write_and_19_q_for_a_read() {
    // Graphics slots at dots 37 and 69, ticks 1110 and 2070. 10 q are 75
    // ticks and 19 q are 142.5 ticks.
    for (op, tick, slot) in [
        (PortAccess::WriteData(7), 1035, 1110),
        (PortAccess::WriteData(7), 1036, 2070),
        (PortAccess::ReadData, 967, 1110),
        (PortAccess::ReadData, 968, 2070),
    ] {
        let mut vdp = active_chip(0, 0);
        port(&mut vdp, tick, op);
        vdp.advance_until(slot, |_| {}).unwrap();
        assert!(vdp.state.transfer.is_some(), "{op:?} {tick}");
        advance(&mut vdp, slot);
        assert_eq!(vdp.state.transfer, None, "{op:?} {tick}");
        assert_eq!(vdp.state.last_service.unwrap().tick, slot);
    }
}

#[test]
fn graphics_ii_writes_27_t_states_apart_all_land_at_every_phase() {
    // The longest wait is 136 q, so the next access comes 26 q or more later.
    for phase in 0..81 {
        let mut vdp = active_chip(2, 0);
        for n in 0..30 {
            let tick = phase * 15 + u64::from(n) * 27 * 45;
            port(&mut vdp, tick, PortAccess::WriteData(0x80 + n));
        }
        advance(&mut vdp, 5 * LINE);
        let expected: Vec<u8> = (0x80..0x80 + 30).collect();
        assert_eq!(vdp.vram()[..30], expected, "{phase}");
        assert_eq!(vdp.vram()[30], 0x10 + 30);
    }
}

#[test]
fn graphics_ii_writes_26_t_states_apart_can_overlap() {
    let mut vdp = active_chip(2, 0);
    // At dot 3 the slot of dot 5 is too close. Dot 37 (tick 1110) serves the
    // write 136 q later, and the next one follows it by 20 q.
    port(&mut vdp, 90, PortAccess::WriteData(1));
    port(&mut vdp, 90 + 26 * 45, PortAccess::WriteData(2));
    advance(&mut vdp, LINE);
    assert_eq!(vdp.vram()[..3], [2, 2, 0x12]);
}

#[test]
fn overwritten_waiting_write_leaves_one_gap_and_keeps_later_bytes_in_place() {
    let mut vdp = active_chip(2, 0);
    // The first request waits from dot 6 to dot 37.
    port(&mut vdp, 180, PortAccess::WriteData(1));
    port(&mut vdp, 180 + 12 * 45, PortAccess::WriteData(2));
    advance(&mut vdp, 1110);
    assert_eq!(vdp.vram()[..2], [2, 0x11]);
    assert_eq!((vdp.state.address, vdp.state.transfer), (2, None));
    port(&mut vdp, 1935, PortAccess::WriteData(3));
    port(&mut vdp, 1935 + 27 * 45, PortAccess::WriteData(4));
    advance(&mut vdp, LINE);
    assert_eq!(vdp.vram()[..5], [2, 0x11, 3, 4, 0x14]);
}

#[test]
fn write_soon_after_a_served_write_changes_the_previous_address() {
    // The first write is served at dot 5, tick 150. 18 q are 135 ticks and
    // 26 q are 195 ticks.
    for (after, expected) in [
        (0, [2, 0x11, 3]),
        (134, [2, 0x11, 3]),
        (135, [2, 2, 3]),
        (194, [2, 2, 3]),
        (195, [1, 2, 3]),
    ] {
        let mut vdp = active_chip(0, 0);
        port(&mut vdp, 0, PortAccess::WriteData(1));
        port(&mut vdp, 150 + after, PortAccess::WriteData(2));
        assert_eq!(vdp.state.transfer.is_none(), after < 135, "{after}");
        assert_eq!(vdp.state.address, 2);
        advance(&mut vdp, LINE);
        port(&mut vdp, LINE, PortAccess::WriteData(3));
        advance(&mut vdp, 2 * LINE);
        assert_eq!(vdp.vram()[..3], expected, "{after}");
    }
}

#[test]
fn control_write_ends_the_write_overlap() {
    let mut vdp = active_chip(0, 0);
    port(&mut vdp, 0, PortAccess::WriteData(1));
    address(&mut vdp, 160, 8, true);
    port(&mut vdp, 160, PortAccess::WriteData(2));
    advance(&mut vdp, LINE);
    assert_eq!((vdp.vram()[0], vdp.vram()[8]), (1, 2));
}

#[test]
fn read_near_the_service_of_the_previous_read() {
    // The second read waits for the slot at tick 1110. 2 q are 15 ticks and
    // 9 q are 67.5 ticks.
    for (tick, value, next, address) in [
        (700, 0x10, 0x11, 3),  // Lost.
        (1095, 0x10, 0x11, 3), // Lost, exactly 2 q before the slot.
        (1096, 0x10, 0x12, 4), // One address further.
        (1110, 0x10, 0x12, 4), // Just served, old buffer.
        (1177, 0x10, 0x12, 4),
        (1178, 0x11, 0x12, 4), // Normal.
    ] {
        let mut vdp = active_chip(0, 0);
        self::address(&mut vdp, 0, 0, false);
        assert_eq!(port(&mut vdp, 600, PortAccess::ReadData), Some(0x10));
        assert_eq!(
            port(&mut vdp, tick, PortAccess::ReadData),
            Some(value),
            "{tick}"
        );
        // A normal request at tick 1178 is served at tick 2070.
        assert_eq!(
            port(&mut vdp, 2400, PortAccess::ReadData),
            Some(next),
            "{tick}"
        );
        assert_eq!(vdp.state.address, address, "{tick}");
    }
}

#[test]
fn data_write_loads_the_buffer_at_once() {
    let mut vdp = active_chip(0, 0);
    port(&mut vdp, 180, PortAccess::WriteData(0xaa));
    assert_eq!(vdp.vram()[0], 0x10);
    assert_eq!(port(&mut vdp, 180, PortAccess::ReadData), Some(0xaa));
}

#[test]
fn request_of_the_other_kind_replaces_the_waiting_one_provisional_u0525() {
    // The first request waits from tick 180 to tick 1110.
    let mut vdp = active_chip(0, 0);
    port(&mut vdp, 180, PortAccess::WriteData(0xaa));
    assert_eq!(port(&mut vdp, 675, PortAccess::ReadData), Some(0xaa));
    advance(&mut vdp, 1110);
    assert_eq!((vdp.state.buffer, vdp.vram()[0]), (0x10, 0x10));
    assert_eq!((vdp.state.address, vdp.state.transfer), (1, None));

    let mut vdp = active_chip(0, 0);
    port(&mut vdp, 180, PortAccess::ReadData);
    port(&mut vdp, 675, PortAccess::WriteData(0xbb));
    advance(&mut vdp, 1110);
    assert_eq!((vdp.state.buffer, vdp.vram()[0]), (0xbb, 0xbb));
    assert_eq!((vdp.state.address, vdp.state.transfer), (1, None));

    // At tick 1080 a new read request could not use the slot at 1110.
    let mut vdp = active_chip(0, 0);
    port(&mut vdp, 180, PortAccess::WriteData(0xcc));
    address(&mut vdp, 1080, 3, false);
    advance(&mut vdp, 1110);
    assert_eq!((vdp.state.buffer, vdp.vram()[0]), (0x13, 0x10));
    assert_eq!((vdp.state.address, vdp.state.transfer), (4, None));
}

#[test]
fn status_read_near_the_frame_edge_can_miss_or_lose_the_flag() {
    // One quarter dot is one tick here, so the limits are exact.
    let input = NonZeroU32::new(2).unwrap();
    let edge = 4 * 342 * 192;
    for (part, kept, seen) in [
        (TiPart::Tms9918a, 15, 21),
        (TiPart::Tms9928a, 13, 24),
        (TiPart::Tms9929a, 13, 24),
    ] {
        for (after, value, left) in [
            (0, 0, FRAME | 31),
            (kept, 0, FRAME | 31),
            (kept + 1, 0, 31),
            (seen - 1, 0, 31),
            (seen, FRAME, 31),
        ] {
            let mut vdp = TiVdp::new(Config::new(part, input));
            advance(&mut vdp, edge);
            // The other flags are read and acknowledged in every case.
            vdp.state.status |= COLLISION | OVERFLOW | 3;
            assert_eq!(
                port(&mut vdp, edge + after, PortAccess::ReadStatus),
                Some(value | COLLISION | OVERFLOW | 3),
                "{part:?} {after}"
            );
            assert_eq!(vdp.peek_status(), left, "{part:?} {after}");
            assert_eq!(
                port(&mut vdp, edge + 100, PortAccess::ReadStatus),
                Some(left)
            );
            assert_eq!(vdp.peek_status(), 31);
        }
    }
}

#[test]
fn flag_pending_from_an_earlier_frame_reads_as_set_at_the_edge() {
    let mut vdp = chip();
    let edge = FIELD + FRAME_EDGE;
    assert_eq!(port(&mut vdp, edge, PortAccess::ReadStatus), Some(FRAME));
    assert_eq!(port(&mut vdp, edge, PortAccess::ReadStatus), Some(31));
}

// Provisional select conversion (U-5829). Each width ends at the supplied
// tick. An eight-quarter-dot stretch changes eligibility by exactly two dots.
#[test]
fn short_and_stretched_selects_preserve_raster_and_slot_deadlines() {
    for (width, write, read) in [(8, 150, 218), (16, 90, 158), (18, 75, 143)] {
        for (access, delay) in [
            (PortAccess::WriteData(42), write),
            (PortAccess::ReadData, read),
        ] {
            let mut vdp = chip();
            vdp.config.port.select_to_sample = width;
            port(&mut vdp, 600, access);
            assert_eq!(vdp.next_event(), 630);
            assert_eq!(vdp.state.transfer.unwrap().ready, 600 + delay);
            TiVdp::validate(&vdp.scalars(), vdp.config()).unwrap();
            advance(&mut vdp, 600 + delay + 120);
            assert!(vdp.state.transfer.is_none());
        }
    }
}

fn quarter_dot_chip(sample: u8, tail: u8) -> TiVdp {
    TiVdp::new(Config {
        port: PortTiming {
            select_to_sample: sample,
            sample_to_release: tail,
        },
        ..Config::new(TiPart::Tms9918a, NonZeroU32::new(2).unwrap())
    })
}

#[test]
fn delaying_release_after_the_same_status_sample_preserves_the_frame_flag_result() {
    // One tick per quarter dot. Select starts 3 q before F for the
    // last retained read and 3 q after F for the first visible read.
    let edge = 4 * 342 * 192;
    for (sample, kept, seen) in [(8, 5, 11), (18, 15, 21)] {
        for tail in [0, 4] {
            for (age, returned, retained) in [
                (kept, 0, FRAME),
                (kept + 1, 0, 0),
                (seen - 1, 0, 0),
                (seen, FRAME, 0),
            ] {
                let mut vdp = quarter_dot_chip(sample, tail);
                let tick = edge + age + u64::from(tail);
                let status = port(&mut vdp, tick, PortAccess::ReadStatus).unwrap();
                assert_eq!(
                    (status & FRAME, vdp.peek_status() & FRAME),
                    (returned, retained)
                );
            }
        }
    }
}

#[test]
fn read_overlap_tracks_select_across_upcoming_and_completed_slots() {
    // One tick per quarter dot. The second fetch occupies Graphics dot 69.
    // Change the release edge without moving the select or sample.
    let slot = 69 * 4;
    for (sample, offset, value, address_after) in [
        (18, 19, 0x10, 3),
        (18, 20, 0x10, 2),
        (10, 18, 0x10, 3),
        (10, 20, 0x10, 2),
        (8, 8, 0x11, 3),
        (8, 9, 0x10, 3), // Service after sampling cannot change the byte.
    ] {
        for tail in [0, 4] {
            let mut vdp = quarter_dot_chip(sample, tail);
            register(&mut vdp, 0, 1, 0xc0);
            let _ = vdp.vram.write(0, &[0x10, 0x11, 0x12]);
            address(&mut vdp, 0, 0, false);
            assert_eq!(port(&mut vdp, 208, PortAccess::ReadData), Some(0x10));
            let tick = slot - offset + u64::from(sample + tail);
            assert_eq!(port(&mut vdp, tick, PortAccess::ReadData), Some(value));
            assert_eq!(vdp.state.address, address_after);
            advance(&mut vdp, 480);
            assert_eq!(
                vdp.state.buffer,
                if address_after == 3 { 0x12 } else { 0x11 }
            );
        }
    }
}
