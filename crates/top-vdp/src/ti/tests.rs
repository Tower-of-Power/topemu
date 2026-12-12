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
const FAST: u64 = 323;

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
        *tick += FAST;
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
    chip.advance_through(tick, |event| {
        if let Event::Video(sample) = event
            && sample.tick == tick
        {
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
    let mut tick = FAST;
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
    let mut tick = FAST;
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
    let mut tick = FAST;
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
    let mut tick = FAST;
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
    let mut tick = FAST;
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
    register(&mut vdp, FAST, 1, 0xd8);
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
    vdp.advance_until(tick + FAST, |_| {}).unwrap();
    assert_eq!(vdp.state.buffer, 0x22);
    assert_eq!(
        port(&mut vdp, tick + FAST, PortAccess::ReadData),
        Some(0x11)
    );
    assert_eq!(
        port(&mut vdp, tick + 2 * FAST, PortAccess::ReadData),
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
    command(&mut vdp, FAST, 0x23, 0x41);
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
        tick += FAST;
        assert_eq!(port(&mut vdp, tick, PortAccess::ReadData), Some(value));
        tick += FAST;
    }
    store(&mut vdp, &mut tick, 0x2080, &[0x7e]);
    register(&mut vdp, tick, 1, 0);
    address(&mut vdp, tick, 0x2040, false);
    assert_eq!(
        port(&mut vdp, tick + FAST, PortAccess::ReadData),
        Some(0x7e)
    );
}

#[test]
fn transparent_and_offscreen_sprites_collide_but_the_fifth_cannot() {
    for collide in [false, true] {
        let mut vdp = chip();
        prepare(&mut vdp);
        let mut tick = FAST;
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
    let mut tick = FAST;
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
    let mut tick = FAST;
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
    assert_eq!(
        port(&mut vdp, FRAME_EDGE, PortAccess::ReadStatus),
        Some(FRAME)
    );
    assert!(!vdp.irq_asserted());
    assert_eq!(port(&mut vdp, FRAME_EDGE, PortAccess::ReadStatus), Some(31));
}

#[test]
fn hack_0016_applies_mode_budgets_and_exposes_a_strict_stop() {
    for (r0, r1, deadline) in [
        (0, 0x80, FAST),
        (0, 0xc0, 1289),
        (2, 0xc0, 1289),
        (0, 0xd0, 500),
        (0, 0xc8, 564),
    ] {
        let mut vdp = chip();
        register(&mut vdp, 0, 0, r0);
        register(&mut vdp, 0, 1, r1);
        let mut effects = Vec::new();
        vdp.access(0, PortAccess::WriteData(7), |event| effects.push(event))
            .unwrap();
        assert!(effects.contains(&Event::HackActivated {
            tick: 0,
            id: HackId::TiVdpAccessPhase
        }));
        assert_eq!(vdp.state.transfer.unwrap().deadline, deadline);
        vdp.advance_until(deadline, |_| {}).unwrap();
        assert_eq!(vdp.state.buffer, 0);
        vdp.advance_through(deadline, |_| {}).unwrap();
        assert_eq!(vdp.state.buffer, 7);
    }

    let mut config = Config::new(TiPart::Tms9918a, INPUT_TICKS);
    config.hacks = config.hacks.with(HackId::TiVdpAccessPhase, false);
    let mut strict = TiVdp::new(config);
    let disabled = |tick| {
        Err(Error::DisabledHack {
            tick,
            id: HackId::TiVdpAccessPhase,
        })
    };
    assert_eq!(
        strict.access(0, PortAccess::WriteData(7), |_| {}),
        disabled(0)
    );
    assert_eq!((strict.state.address, strict.state.transfer), (0, None));
    strict.advance_until(FRAME_EDGE, |_| {}).unwrap();
    assert_eq!(
        strict.access(FRAME_EDGE, PortAccess::ReadStatus, |_| {}),
        disabled(FRAME_EDGE)
    );
    assert_eq!(strict.next_event(), FRAME_EDGE);
    assert_eq!(strict.peek_status(), 0);
    assert_eq!(strict.fired_hacks(), VideoHacks::STRICT);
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
    address(vdp, FRAME_EDGE - FAST, 0x0123, true);
    port(vdp, FRAME_EDGE - FAST, PortAccess::WriteData(0x7e));
}

fn read_tie(vdp: &mut TiVdp) -> [Option<u8>; 3] {
    [
        port(vdp, FRAME_EDGE, PortAccess::ReadStatus),
        port(vdp, FRAME_EDGE, PortAccess::ReadStatus),
        port(vdp, FRAME_EDGE, PortAccess::ReadData),
    ]
}

#[test]
fn hack_0016_transfer_and_frame_tie_replay_after_positional_and_file_restore() {
    let mut straight = chip();
    prepare_tie(&mut straight);
    let expected = read_tie(&mut straight);
    assert_eq!(expected, [Some(FRAME), Some(31), Some(0x7e)]);
    assert!(!straight.irq_asserted());
    assert!(straight.fired_hacks().used(HackId::TiVdpAccessPhase));

    for cut in [FRAME_EDGE - 1, FRAME_EDGE] {
        let mut split = machine();
        prepare_tie(&mut split.sys);
        split.sys.advance_until(cut, |_| {}).unwrap();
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
        let mut bytes = vec![0; file::size_bound(&split, &identity, &mut scratch).unwrap()];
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
        vdp.advance_until(u64::from(lines) * LINE, |event| {
            if let Event::Video(dot) = event {
                sample = Some(dot);
            }
        })
        .unwrap();
        assert_eq!(vdp.next_dot(), (u64::from(lines) * LINE, 0, 0));
        assert_eq!(sample.unwrap().signal, VideoSignal::BorderTi(output, 1));
    }
}

#[test]
fn pending_transfer_uses_dram_organization_at_service_provisional_u0525() {
    let mut vdp = chip();
    address(&mut vdp, 0, 0x1001, true);
    port(&mut vdp, 0, PortAccess::WriteData(0x5c));
    register(&mut vdp, 1, 1, 0x80);
    vdp.advance_through(FAST, |_| {}).unwrap();
    assert_eq!(vdp.vram.bytes()[0x1001], 0x5c);
    assert_eq!(vdp.vram.bytes()[0x0041], 0);
}

#[test]
fn frame_pending_suppresses_fifth_sprite_latch_until_status_read() {
    let mut vdp = chip();
    prepare(&mut vdp);
    let mut tick = FAST;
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
    let mut tick = FAST;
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
            transfer: Some(Transfer {
                deadline: DOT,
                address: 0,
                write: None,
            }),
            ..cold
        },
        Scalars {
            cursor: DOT,
            next_dot: 2 * DOT,
            timing: Timing::Fired,
            transfer: Some(Transfer {
                deadline: 1,
                address: 0,
                write: None,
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
            port(&mut vdp, origin + FRAME_EDGE, PortAccess::ReadStatus),
            Some(FRAME | 31)
        );
        assert!(!vdp.irq_asserted());
        vdp.advance_until(origin + field, |_| {}).unwrap();
        assert_eq!(vdp.next_dot(), (origin + field, 0, 0));
    }
}
