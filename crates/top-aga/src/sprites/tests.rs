// SPDX-License-Identifier: MPL-2.0
//! Tests of the sprite DMA: whole fields with a list in memory, on the
//! counters and the slot allocator.

extern crate std;

use std::vec::Vec;

use super::*;
use crate::counter::{Counter, PAL, Totals};
use crate::lisa::{SPAGEM, SPR32};
use crate::planes::{Control, PlaneDma};
use crate::slot::{Allocator, BPLEN, DMAEN, FetchMode, Owner, Pattern, Requests, SPREN};

const LIST: u32 = 0x1000;
const SPRITES: u16 = DMAEN | SPREN;

struct Bench {
    counter: Counter,
    totals: Totals,
    sprites: SpriteDma,
    memory: Vec<u16>,
    /// `DMACON` of a line.
    dmacon: fn(u16) -> u16,
    fmode: u16,
    /// `DDFSTRT` of a fetch with one plane in every line.
    fetch: Option<u16>,
}

/// `SPRxPOS` and `SPRxCTL` for a start and a stop.
fn words(start: u16, stop: u16) -> [u16; 2] {
    let high = ((start >> 6) & 4) | ((stop >> 7) & 2);
    [start << 8, (stop << 8) | high]
}

/// A list for the uses `(start, stop)`, the image words numbered from 1.
fn list(uses: &[(u16, u16)]) -> Vec<u16> {
    let mut number = 0;
    let mut memory = Vec::new();
    for &(start, stop) in uses {
        memory.extend(words(start, stop));
        for _ in 0..2 * stop.saturating_sub(start) {
            number += 1;
            memory.push(number);
        }
    }
    memory
}

impl Bench {
    /// Just before a PAL field, every sprite with the same list.
    fn new(memory: Vec<u16>) -> Self {
        let totals = Totals::fixed(PAL);
        Self {
            counter: Counter {
                clock: 0,
                line: totals.last_line,
                ..Counter::default()
            },
            totals,
            sprites: SpriteDma {
                pointer: [LIST; 8],
                ..SpriteDma::default()
            },
            memory,
            dmacon: |_| SPRITES,
            fmode: 0,
            fetch: None,
        }
    }

    /// Runs a field. Returns the line, the register and the data of each
    /// access for `sprite`.
    fn field(&mut self, sprite: u8) -> Vec<(u16, Reg, u16)> {
        let mut allocator = Allocator::default();
        let mut planes = PlaneDma::default();
        let mut seen = Vec::new();
        for _ in 0..227 * 312 {
            self.counter.step(self.totals, false);
            let number = self.counter.line;
            let line = Line {
                number,
                blank: self.counter.blank(self.totals),
            };
            let slot = Slot::decided(&self.counter, self.totals);
            let control = Control {
                pattern: Pattern::new(0, 0),
                planes: 1,
                start: self.fetch.unwrap_or_default(),
                stop: 0xD0,
                dma: true,
                window: self.fetch.is_some(),
                unlimited: false,
            };
            let requests = Requests {
                sprites: self.sprites.request(slot, line, self.fmode),
                fetch: planes.advance(slot, control).fetch,
                ..Requests::default()
            };
            let dmacon = (self.dmacon)(number) | BPLEN;
            if let Owner::Sprite(owner, second) = allocator.grant(slot, dmacon, requests) {
                let (address, reg) =
                    self.sprites
                        .fetch(owner, second, FetchMode::sprites(self.fmode));
                let index = usize::try_from((address - LIST) / 2).unwrap();
                // Two zero words end every list.
                let data = self.memory.get(index).copied().unwrap_or(0);
                if reg == Reg::sprite(owner, SpriteField::Position) {
                    self.sprites.write_position(owner, data, line);
                } else if reg == Reg::sprite(owner, SpriteField::Control) {
                    self.sprites.write_control(owner, data, line);
                }
                if owner == sprite {
                    seen.push((number, reg, data));
                }
            }
        }
        seen
    }
}

/// The lines in which `field` has the image, with its two words.
fn image(field: &[(u16, Reg, u16)], sprite: u8) -> Vec<(u16, u16, u16)> {
    let of = |wanted| field.iter().filter(move |access| access.1 == wanted);
    of(Reg::sprite(sprite, SpriteField::DataA))
        .zip(of(Reg::sprite(sprite, SpriteField::DataB)))
        .map(|(a, b)| {
            assert_eq!(a.0, b.0);
            (a.0, a.2, b.2)
        })
        .collect()
}

/// The lines in which `field` has control words.
fn control_lines(field: &[(u16, Reg, u16)], sprite: u8) -> Vec<u16> {
    let control = Reg::sprite(sprite, SpriteField::Control);
    let of = field.iter().filter(|access| access.1 == control);
    of.map(|access| access.0).collect()
}

#[test]
fn one_sprite_runs_from_its_start_to_its_stop() {
    let mut bench = Bench::new(list(&[(100, 103)]));
    let field = bench.field(3);
    assert_eq!(image(&field, 3), [(100, 1, 2), (101, 3, 4), (102, 5, 6)]);
    assert_eq!(control_lines(&field, 3), [25, 103]);
    // Two control words, three lines, two words of the end.
    assert_eq!(bench.sprites.pointer, [LIST + 2 * 10; 8]);
}

#[test]
fn the_high_bits_of_the_lines_are_in_the_control_word() {
    let mut bench = Bench::new(list(&[(255, 258)]));
    let field = bench.field(0);
    assert_eq!(image(&field, 0), [(255, 1, 2), (256, 3, 4), (257, 5, 6)]);
    let sprites = SpriteDma {
        position: [0x1200; 8],
        control: [0x3460; 8],
        ..SpriteDma::default()
    };
    assert_eq!(sprites.lines(5), (0x212, 0x234));
}

#[test]
fn a_sprite_is_used_again_one_line_after_its_stop() {
    let mut bench = Bench::new(list(&[(50, 52), (53, 54), (200, 201)]));
    let field = bench.field(7);
    let expected = [(50, 1, 2), (51, 3, 4), (53, 5, 6), (200, 7, 8)];
    assert_eq!(image(&field, 7), expected);
    assert_eq!(control_lines(&field, 7), [25, 52, 54, 201]);
}

#[test]
fn a_start_in_the_line_of_its_fetch_begins_one_line_late() {
    let mut bench = Bench::new(list(&[(50, 52), (52, 55)]));
    let field = bench.field(0);
    let expected = [(50, 1, 2), (51, 3, 4), (53, 5, 6), (54, 7, 8)];
    assert_eq!(image(&field, 0), expected);
}

#[test]
fn a_stop_before_the_start_brings_the_next_control_words() {
    let mut bench = Bench::new(list(&[(100, 60), (70, 71)]));
    let field = bench.field(0);
    assert_eq!(control_lines(&field, 0), [25, 60, 71]);
    assert_eq!(image(&field, 0), [(70, 1, 2)]);
    // Equal lines are a stop as well.
    let mut bench = Bench::new(list(&[(60, 60)]));
    assert_eq!(control_lines(&bench.field(0), 0), [25, 60]);
}

#[test]
fn vertical_blank_stops_a_sprite_and_starts_its_list() {
    // The stop is below the last line, so the image runs to the end.
    let mut bench = Bench::new(list(&[(309, 400)]));
    let field = bench.field(0);
    let lines: Vec<u16> = image(&field, 0).iter().map(|line| line.0).collect();
    assert_eq!(lines, [309, 310]);
    // The pointer is not reset: the next field takes image words as control.
    let field = bench.field(0);
    assert_eq!(field[0], (25, Reg::SPR0POS, 5));
    // A start inside vertical blank is never seen.
    let mut bench = Bench::new(words(25, 30).to_vec());
    assert!(image(&bench.field(0), 0).is_empty());
}

#[test]
fn the_comparison_runs_while_the_dma_is_off() {
    // On again in the middle of the image: it starts there with its first
    // words.
    let mut bench = Bench::new(list(&[(100, 104)]));
    bench.dmacon = |line| {
        if (90..102).contains(&line) {
            0
        } else {
            SPRITES
        }
    };
    let field = bench.field(0);
    assert_eq!(image(&field, 0), [(102, 1, 2), (103, 3, 4)]);
    // Off in the stop line: no new control words, and no more image.
    let mut bench = Bench::new(list(&[(100, 102), (110, 112)]));
    bench.dmacon = |line| if line == 102 { 0 } else { SPRITES };
    let field = bench.field(0);
    assert_eq!(control_lines(&field, 0), [25]);
    assert_eq!(image(&field, 0).len(), 2);
}

#[test]
fn a_wide_fetch_takes_the_slots_of_the_last_sprites() {
    let memory = || list(&[(100, 103)]);
    // `DDFSTRT` = `$30` is before the slots of sprite 7 (`$31` and `$33`).
    let mut bench = Bench::new(memory());
    bench.fetch = Some(0x30);
    assert!(bench.field(7).is_empty());
    assert_eq!(bench.sprites.pointer[7], LIST);
    assert_eq!(bench.sprites.pointer[6], LIST + 2 * 10);
    // `$32` is between them: only the first word of each line arrives. The
    // control word stays 0, so the image starts and never stops, and takes
    // the word after the position first.
    let mut bench = Bench::new(memory());
    bench.fetch = Some(0x32);
    let expected = [
        (25, Reg::SPR7POS, 100 << 8),
        (100, Reg::SPR7DATA, 103 << 8),
        (101, Reg::SPR7DATA, 1),
    ];
    assert_eq!(bench.field(7)[..3], expected);
    // The earliest fetch, from slot `$18`, leaves only sprite 0 its slots.
    let mut bench = Bench::new(memory());
    bench.fetch = Some(0x18);
    assert_eq!(image(&bench.field(0), 0).len(), 3);
    assert_eq!(bench.sprites.pointer[0], LIST + 2 * 10);
    assert_eq!(bench.sprites.pointer[1..], [LIST; 7]);
}

#[test]
fn scan_doubling_fetches_every_second_line_of_the_image() {
    // Four lines on the screen, two in memory.
    let mut memory = words(101, 105).to_vec();
    memory[0] |= SH10;
    memory.extend([1, 2, 3, 4]);
    let mut bench = Bench::new(memory.clone());
    bench.fmode = SSCAN2;
    let field = bench.field(0);
    assert_eq!(image(&field, 0), [(101, 1, 2), (103, 3, 4)]);
    assert_eq!(control_lines(&field, 0), [25, 105]);
    // Both bits are needed.
    let mut bench = Bench::new(memory);
    assert_eq!(image(&bench.field(0), 0).len(), 4);
    let mut bench = Bench::new(list(&[(101, 105)]));
    bench.fmode = SSCAN2;
    assert_eq!(image(&bench.field(0), 0).len(), 4);
}

#[test]
fn a_control_write_moves_the_stop_and_can_start_the_image() {
    let line = |number| Line {
        number,
        blank: Blank::Outside,
    };
    let mut sprites = SpriteDma::default();
    let [position, control] = words(80, 90);
    sprites.write_position(2, position, line(80));
    sprites.write_control(2, control, line(80));
    assert_eq!(sprites.active, 1 << 2);
    // The old stop still counts in the line of the write.
    let [_, later] = words(80, 95);
    sprites.write_control(2, later, line(90));
    assert_eq!(sprites.active, 0);
    // In vertical blank a write compares nothing.
    let inside = Line {
        number: 5,
        blank: Blank::Inside,
    };
    let [position, _] = words(5, 9);
    sprites.write_position(2, position, inside);
    assert_eq!(sprites.active, 0);
}

#[test]
fn a_pointer_write_in_the_slot_before_the_fetch_is_lost() {
    let line = Line {
        number: 25,
        blank: Blank::Last,
    };
    // Sprite 0 has slot `$15`.
    for (slot, address) in [(0x13, 0x2_0000), (0x14, 0x1_0000)] {
        let mut sprites = SpriteDma {
            pointer: [0x1_0000; 8],
            ..SpriteDma::default()
        };
        for clock in 0x10..0x16 {
            sprites.request(Slot::short(clock), line, 0);
            if clock == slot {
                sprites.write_pointer_high(0, 2);
            }
        }
        assert_eq!(
            sprites.fetch(0, false, FetchMode::Normal),
            (address, Reg::SPR0POS)
        );
        assert_eq!(sprites.pointer[0], address + 2);
    }
}

/// A wide sprite list where each slot occupies `width` 16-bit words: control
/// words sit in the first word of each slot and padding words follow.
fn wide_list(uses: &[(u16, u16)], width: usize) -> Vec<u16> {
    let mut number = 0_u16;
    let mut memory = Vec::new();
    for &(start, stop) in uses {
        let [pos, ctl] = words(start, stop);
        memory.push(pos);
        memory.extend(core::iter::repeat_n(0xDEAD, width - 1));
        memory.push(ctl);
        memory.extend(core::iter::repeat_n(0xBEEF, width - 1));
        for _ in 0..2 * stop.saturating_sub(start) {
            number += 1;
            memory.push(number);
            memory.extend(core::iter::repeat_n(0xA500 | number, width - 1));
        }
    }
    memory
}

#[test]
fn wide_sprites_step_pointers_by_width_and_keep_unaligned_bits() {
    // 32-pixel sprites (SPR32 and SPAGEM): 8-byte control headers and 4-byte image slots.
    for fmode in [SPR32, SPAGEM] {
        let mut bench = Bench::new(wide_list(&[(100, 102)], 2));
        bench.fmode = fmode;
        let field = bench.field(1);
        assert_eq!(image(&field, 1), [(100, 1, 2), (101, 3, 4)]);
        assert_eq!(control_lines(&field, 1), [25, 102]);
        // Header (8) + 2 image lines (16) + terminator (8) = 32 bytes.
        assert_eq!(bench.sprites.pointer, [LIST + 32; 8]);
    }

    // 64-pixel sprites (SPR32 | SPAGEM): 16-byte headers, 8-byte image slots, reused list.
    let mut bench = Bench::new(wide_list(&[(100, 102), (104, 105)], 4));
    bench.fmode = SPR32 | SPAGEM;
    let field = bench.field(4);
    assert_eq!(image(&field, 4), [(100, 1, 2), (101, 3, 4), (104, 5, 6)]);
    assert_eq!(control_lines(&field, 4), [25, 102, 105]);
    // 3 headers (48) + 3 image lines (48) = 96 bytes.
    assert_eq!(bench.sprites.pointer, [LIST + 96; 8]);

    // Scan doubling with 64-pixel sprites still fetches full-width headers and every second line.
    let mut memory = wide_list(&[(101, 105)], 4);
    memory[0] |= SH10;
    memory.truncate(8 + 2 * 8);
    let mut bench = Bench::new(memory);
    bench.fmode = SSCAN2 | SPR32 | SPAGEM;
    let field = bench.field(0);
    assert_eq!(image(&field, 0), [(101, 1, 2), (103, 3, 4)]);
    assert_eq!(control_lines(&field, 0), [25, 105]);
    assert_eq!(bench.sprites.pointer[0], LIST + 64);

    // Unaligned wide pointers keep their low bits and wrap cleanly at 2 MiB.
    let mut sprites = SpriteDma {
        pointer: [0x1F_FFFA; 8],
        ..SpriteDma::default()
    };
    sprites.turn = IMAGE;
    assert_eq!(
        sprites.fetch(2, false, FetchMode::Wide64),
        (0x1F_FFFA, Reg::SPR2DATA)
    );
    assert_eq!(sprites.pointer[2], 0x00_0002);
    assert_eq!(
        sprites.fetch(2, true, FetchMode::Wide32),
        (0x00_0002, Reg::SPR2DATB)
    );
    assert_eq!(sprites.pointer[2], 0x00_0006);
}
