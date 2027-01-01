// SPDX-License-Identifier: MPL-2.0
use super::*;

fn rgb(board: &Board, x: usize, y: usize) -> &[u8] {
    let i = (y * board.width() + x) * 3;
    &board.frame_rgb()[i..i + 3]
}

fn capture(p: &mut Program) {
    p.word(PPU + 0x82, 9);
    p.word(PPU + 0x82, 8);
}

fn child(p: &mut Program, i: u32, attr: u32, x: u32, y: u32, shape: u32) {
    let base = LIST + 256 + 16 * i;
    p.long(base, attr);
    p.long(base + 4, (x << 16) | y);
    p.long(base + 8, shape);
}

fn display(wide: bool) -> Program {
    let mut p = Program::new();
    if wide {
        p.word(PPU + 0x62, 118);
        p.word(PPU + 0x64, 613);
        p.word(PPU + 0x80, 5);
    }
    p.long(LIST, 0x0001_0010);
    p.long(LIST + 16, 0x8000_0000);
    p
}

#[test]
fn captured_object_uses_zoom_flip_and_live_pens_over_two_fields() {
    let mut p = display(false);
    child(&mut p, 0, 0x0002_1000, 15, 998, 0x0f1f_0005);
    p.byte(TILE + 256 + 15, 1);
    p.byte(TILE + 256 + 14, 2);
    p.word(COLOUR + 2, 31);
    p.word(COLOUR + 4, 31 << 5);
    p.word(PPU + 0x6e, 32);
    capture(&mut p);
    p.long(LIST + 256, 0);
    p.read(PPU + 12, 1, 0);
    let mut b = p.board(vec![]);
    let mut captured = false;
    for _ in 0..2000 {
        b.advance(CLOCK, |_, e| {
            captured |= matches!(
                e,
                Event::Strobe {
                    address: 0x040c_0082,
                    data: 8,
                    ..
                }
            );
        });
        if captured {
            break;
        }
    }
    assert!(captured);
    let mut b = replay(b, 10_000);
    assert_eq!(result(&b, 0), 1);
    silent(&mut b, 240_000);
    assert_eq!(b.width(), 384);
    for x in 0..4 {
        assert_eq!(rgb(&b, x, 0), [248, 0, 0]);
    }
    assert_eq!(rgb(&b, 4, 0), [0, 248, 0]);
    assert_eq!(rgb(&b, 8, 0), [0, 0, 0]);
    let first = xxh64(0, b.frame_rgb());
    silent(&mut b, 3_000_000);
    assert_eq!(xxh64(0, b.frame_rgb()), first);
}

#[test]
fn wide_crystal_phase_interval_and_partial_field_restore() {
    let mut p = display(true);
    p.word(COLOUR, 0x7c00);
    capture(&mut p);
    let mut b = p.board(vec![]);
    let events = trace(&mut b, 238_000);
    assert_eq!(b.width(), 496);
    assert_eq!(rgb(&b, 0, 0), [0, 0, 248]);
    assert_eq!(rgb(&b, 494, 0), [0, 0, 0]);
    let b = replay(b, 25_000);
    for y in 0..2 {
        assert_eq!(rgb(&b, 494, y), [0, 0, 248]);
        assert_eq!(rgb(&b, 495, y), [0, 0, 0]);
    }
    for line in 1..=21_u16 {
        let tick = u64::from(line) * 2730 * u64::from(GRID_HZ) / u64::from(CRYSTAL_HZ);
        assert!(events.contains(&(tick, Event::Raster(line))));
    }
}

#[test]
fn four_live_map_strips_effect_or_and_final_ss_nibble() {
    let mut p = display(false);
    p.long(LIST, 0x0006_0010);
    for n in 0..4 {
        let map = PPU + 0x20 + 16 * n;
        p.word(map + 6, if n == 3 { 0xc000 } else { 0x8000 });
        p.word(map + 8, 0x1000 + u16::try_from(n + 1).unwrap());
        child(&mut p, n, 0, 0, 1005, 4 | (n << 4));
        p.long(LIST + (n + 1) * 4096 + 256, (n + 1) << 17);
        p.byte(TILE + (n + 1) * 256 + 64 + n, u8::try_from(n + 1).unwrap());
        p.word(COLOUR + 2 * (n + 1), 1 << n);
    }
    // Move the fourth map's last labelled pen from x=3 to x=4 by
    // wrapping its row-scroll displacement through 1024.
    p.long(LIST + 0x1_0000 + 20 * 4, 1023 << 16);
    child(&mut p, 4, 0x000a_0600, 7, 998, 0x0f0f_0005);
    child(&mut p, 5, 0x000c_0401, 7, 998, 0x0f0f_0005);
    p.byte(TILE + 5 * 256 + 6, 1);
    p.byte(TILE + 6 * 256 + 6, 1);
    p.word(COLOUR + 2 * 0x1_a000, 0x7c00);
    p.word(COLOUR + 2 * 5, 0x03e0);
    // Scroll -101 and -24 put column 0 and row 0 at the first dot.
    for (register, value) in [(7, 0x9b), (8, 0xff), (16, 0xe8), (17, 0xff)] {
        p.byte(0x0505_0001 + 2 * register, value);
    }
    p.byte(0x0504_0001, 1);
    p.byte(0x0504_0000 + 2 * (0x4000 + 32 + 3) + 1, 0x50);
    capture(&mut p);
    let mut b = p.board(vec![]);
    silent(&mut b, 252_000);
    for (n, x) in [0, 1, 2, 4].into_iter().enumerate() {
        assert_eq!(rgb(&b, x, 0), [8 << n, 0, 0]);
    }
    assert_eq!(rgb(&b, 3, 0), [0, 0, 0]);
    assert_eq!(rgb(&b, 6, 0), [0, 0, 248]);
    assert_eq!(rgb(&b, 7, 0), [0, 248, 0]);
}

fn char_transfer() -> Board {
    let mut p = Program::new();
    // Two pairs followed by mode 2, mode 3 and raw data streams.
    let bytes = [
        5, 0x42, 5, 5, 0x80, 0x80, 0, 0, 0x80, 1, 1, 7, 8, 9, 10, 0, 11, 12, 13, 14, 15, 16, 17, 18,
    ];
    for (i, words) in [
        [4 << 21, 0, 0x20_0000],
        [2 << 21, 32, 0x20_0002],
        [3 << 21, 64, 0x20_0004],
        [0, 0x2_0000, 0x20_0008],
        [1 << 24, 0, 0],
    ]
    .into_iter()
    .enumerate()
    {
        for (j, v) in words.into_iter().enumerate() {
            p.long(TILE + 4 * u32::try_from(3 * i + j).unwrap(), v);
        }
    }
    p.word(PPU + 0x96, 0);
    p.word(PPU + 0x98, 64);
    p.read(PPU + 12, 1, 4);
    p.pause(100);
    p.word(PPU + 0x86, 1);
    p.read(TILE, 2, 0);
    p.long(0x0511_0000, 0);
    p.board(pair(&bytes))
}

#[test]
fn character_commands_expand_pairs_before_runs_and_restore_between_tokens() {
    let mut b = char_transfer();
    for _ in 0..2000 {
        silent(&mut b, CLOCK);
        if b.video.chars.get(256) == Some(5) {
            break;
        }
    }
    assert_eq!(&b.video.chars.bytes()[256..258], &[5, 0]);
    let b = replay(b, 10_000);
    assert_eq!(&b.video.chars.bytes()[256..264], &[5; 8]);
    assert_eq!(&b.video.chars.bytes()[512..520], &[5, 5, 5, 5, 7, 8, 9, 10]);
    assert_eq!(result(&b, 0), 0x0b0c_0d0e);
    assert_eq!(result(&b, 4), 2);
    assert_eq!(b.regs.level(), 0);
}

#[test]
fn palette_dma_crosses_banks_exchanges_odd_words_and_adjusts_components() {
    let mut p = Program::new();
    p.long(PPU + 0xa0, 0x20_0001);
    p.long(PPU + 0xa4, 0xffff);
    p.long(PPU + 0xa8, 0x5000_007f);
    p.word(PPU + 0xac, 2);
    p.word(PPU + 0xae, 2);
    p.read(COLOUR + 0x1_fffc, 1, 0);
    p.read(COLOUR + 0x2_0002, 1, 4);
    let mut b = p.board(pair(&[0x80, 20, 0, 0, 0, 0, 0x03, 0xff]));
    let events = trace(&mut b, 5000);
    assert_eq!(result(&b, 0) & 65535, 0xfc0a);
    assert_eq!(result(&b, 4) & 65535, 0x7fef);
    assert_eq!(b.regs.level(), 10);
    assert!(
        events
            .iter()
            .any(|(_, e)| *e == Event::DmaComplete(Transfer::Palette))
    );
}

#[test]
fn malformed_character_list_stops_before_touching_the_destination() {
    let mut p = Program::new();
    p.long(TILE, 7 << 21);
    p.long(TILE + 4, 32);
    p.long(TILE + 8, 0x20_0000);
    p.word(PPU + 0x98, 64);
    p.read(TILE + 256, 2, 0);
    let mut b = p.board(vec![]);
    let events = trace(&mut b, 5000);
    assert!(
        events
            .iter()
            .any(|(_, e)| *e == Event::UnsupportedCharacterCommand(7))
    );
    assert_eq!(result(&b, 0), 0);
}

#[test]
fn video_clients_share_grants_and_keep_independent_busy_bits() {
    let mut p = Program::new();
    p.long(TILE, 31); // 256 output bytes
    p.long(TILE + 4, 32);
    p.long(TILE + 8, 0x20_0000);
    p.long(TILE + 12, 1 << 24);
    p.long(PPU + 0xa0, 0x20_0000);
    p.word(PPU + 0xac, 32);
    p.word(PPU + 0x98, 64);
    p.word(PPU + 0xae, 2);
    p.read(PPU + 12, 1, 0);
    let mut b = p.board(pair(&[0x01, 0x02, 0x03, 0x04]));
    let mut order = Vec::new();
    b.advance(20_000, |_, e| {
        if let Event::DmaComplete(kind) = e {
            order.push(kind);
        }
    });
    assert_eq!(result(&b, 0), 6);
    assert_eq!(order, [Transfer::Palette, Transfer::Character]);
    assert_eq!(&b.video.chars.bytes()[256..260], &[1, 2, 3, 4]);
    assert_eq!(&b.video.palette.bytes()[..4], &[1, 2, 3, 4]);
}

#[test]
fn sleep_wakes_on_vblank_then_services_still_pending_level_ten() {
    let mut p = display(false);
    p.vector(69, 0x1000);
    p.vector(70, 0x1200);
    p.op(0xe100);
    p.op(0x412e); // LDC R1,VBR
    p.literal(1, 0xb0);
    p.op(0x410e); // LDC R1,SR
    p.word(PPU + 0xac, 1);
    p.word(PPU + 0xae, 2);
    p.op(0x001b);
    p.op(0xe100);
    p.op(0x410e); // Allow the lower level after returning from IRQ12.
    p.op(0x001b);
    p.op(9);
    p.flush();
    for (base, level, ack, offset) in [(0x1000, 10, 0x0511_0000, 4), (0x1200, 12, 0x0510_0000, 0)] {
        p.pc = base;
        p.long(RAM + offset, level);
        p.long(ack, 0);
        p.op(0x002b); // RTE
        p.op(9);
        p.flush();
    }
    let mut b = p.board(vec![]);
    let mut irqs = Vec::new();
    let mut vblank = None;
    b.advance(2_800_000, |at, e| match e {
        Event::Irq(level) => irqs.push(level),
        Event::VBlank => vblank = Some(at),
        _ => (),
    });
    assert_eq!(
        vblank,
        Some(245 * 2730 * u64::from(GRID_HZ) / u64::from(CRYSTAL_HZ))
    );
    assert_eq!(irqs, [10, 12, 10, 0]);
    assert_eq!([result(&b, 0), result(&b, 4)], [12, 10]);
    assert!(b.cpu().last_interrupt() > vblank);
}
