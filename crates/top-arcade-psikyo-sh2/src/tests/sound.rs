// SPDX-License-Identifier: MPL-2.0
//! The YMF278B on the board. A second chip that gets the traced accesses by
//! hand, and a plain mean over the levels it gives, say what has to come out.

use super::{COUNT, Program, THROUGH, compare_samples, difference, log, ticks};
use crate::{Board, Event};
use alloc::{boxed::Box, vec, vec::Vec};
use top_bus::Size;
use top_ymf278b::{WaveBus, Ymf278b};

pub(super) const PORTS: u32 = 0x0500_0000 + THROUGH;
/// Clocks between two overflows of timer A with the reload below.
const PERIOD: u64 = 32 * 4 * 684;

struct Rom(Box<[u8]>);

impl WaveBus for Rom {
    fn read(&mut self, address: u32) -> u8 {
        self.0.get(address as usize).copied().unwrap_or(0)
    }
}

/// Entry 1 is a loop of 64 samples of 8 bits from 000100 on, loud at once.
pub(super) fn rom() -> Box<[u8]> {
    let mut rom = vec![0; 0x140];
    rom[12..24].copy_from_slice(&[0, 1, 0, 0, 0, 0xff, 0xc0, 0, 0xf0, 0, 0xff, 0]);
    for (i, sample) in rom[0x100..].iter_mut().enumerate() {
        *sample = (i * 29).to_le_bytes()[0];
    }
    rom.into()
}

/// Write to a port of the chip, whose address is in R12.
fn out(p: &mut Program, port: u8, data: u8) {
    p.ops(&[0xe000 | u16::from(data), 0x80c0 | u16::from(port)]);
}

/// A slot, an FM channel and timer A at once, while the program reads the
/// status over and over.
pub(super) fn sounds() -> Program {
    let mut p = Program::new();
    p.bus();
    // Level 12: log it and clear the flags. The read waits for the write.
    p.long(70 * 4, 0x500);
    let start = p.pc;
    p.pc = 0x500;
    p.ops(&[0x2da0, 0x7d01, 0x2f06, 0x2f16]);
    p.load(1, PORTS);
    p.ops(&[0xe004, 0x2100, 0xe080, 0x8011, 0x6010]);
    p.ops(&[0x61f6, 0x60f6, 0x002b, 9]);
    p.pc = start;

    p.load(12, PORTS);
    out(&mut p, 2, 5);
    out(&mut p, 3, 3);
    for (register, data) in [
        (0x20, 0x02),
        (0x60, 0xf0),
        (0xa0, 0x80),
        (0xc0, 0x31),
        (0xb0, 0x32),
        (0x02, 0xe0),
        (0x04, 0x21),
    ] {
        out(&mut p, 0, register);
        out(&mut p, 1, data);
    }
    for (register, data) in [(0x38, 0x10), (0x50, 1), (0x08, 1), (0x68, 0x80)] {
        out(&mut p, 4, register);
        out(&mut p, 5, data);
        // Wait while the chip is busy.
        let poll = p.pc;
        p.ops(&[0x60c0, 0xc801]);
        p.back(poll, false);
    }
    p.interrupts();
    p.load(2, COUNT);
    p.load(3, 10_000);
    let poll = p.pc;
    p.ops(&[0x60c0, 0x2200, 0x4310]);
    p.back(poll, false);
    p.sleep();
    p
}

/// The output before a tick by its definition. `levels` holds the frames.
fn means(levels: &[i32], end: u64) -> Vec<(u64, [i16; 2])> {
    // In 1/320 ticks an output sample lasts 1,336,363 and a frame 768 clocks.
    let (sample, frame) = (1_336_363, 768 * 7 * 320);
    (1..(end * 320).div_ceil(sample))
        .map(|n| n * sample)
        .map(|edge| {
            let mut at = edge - sample;
            let mut sum = 0;
            while at < edge {
                let frames = at / frame;
                let next = edge.min((frames + 1) * frame);
                let last = usize::try_from(frames).unwrap().checked_sub(1);
                let level = last.map_or(0, |last| i64::from(levels[last]));
                assert_eq!(level, level.clamp(-32_768, 32_767));
                sum += level * i64::try_from(next - at).unwrap();
                at = next;
            }
            let mean = sum / i64::try_from(sample).unwrap();
            (edge / 320, [i16::try_from(mean).unwrap(); 2])
        })
        .collect()
}

#[test]
fn sound_interrupts_and_samples_match_a_chip_driven_by_hand() {
    const END: u64 = 600_000;
    let (board, trace, samples) = compare_samples(sounds, END, 1000, |_| {});

    let mut chip = Ymf278b::new();
    let mut rom = Rom(rom());
    let mut levels = Vec::new();
    let mut started = None;
    let mut reads = 0;
    for &(tick, event) in &trace {
        let Event::Strobe {
            kind,
            address: address @ 0x0500_0000..=0x0500_0007,
            size,
            data,
            ..
        } = event
        else {
            continue;
        };
        assert_eq!(size, Size::Byte);
        let port = address.to_le_bytes()[0];
        let data = data.to_le_bytes()[0];
        chip.run_until(tick / 7, &mut rom, |frame| levels.push(frame.mono()));
        if kind.is_write() {
            chip.write(port, data, &mut rom);
            if (port, data) == (1, 0x21) {
                started = Some(tick / 7);
            }
        } else {
            reads += 1;
            assert_eq!(chip.read(port, &mut rom), data, "tick {tick}");
        }
    }
    chip.run_until(END - 1, &mut rom, |frame| levels.push(frame.mono()));
    assert!(reads > 2000, "{reads}");

    // Each overflow reaches the pins on its own clock.
    let rises: Vec<u64> = trace
        .iter()
        .filter(|&&(_, event)| event == Event::Level(12))
        .map(|&(tick, _)| tick)
        .collect();
    let started = started.unwrap();
    let overflows = (1..)
        .map(|n| started + n * PERIOD)
        .take_while(|&at| at < END)
        .map(ticks);
    assert_eq!(rises, overflows.collect::<Vec<_>>());
    let log = log(&board);
    let count = |level| -> usize { log.iter().map(|&entry| usize::from(entry == level)).sum() };
    assert_eq!((count(12), count(4)), (rises.len(), 1), "{log:?}");

    assert_eq!(difference(&samples, &means(&levels, ticks(END))), None);
    let loud = samples.iter().filter(|(_, [left, _])| left.abs() > 500);
    assert!(loud.count() > 500);
}

#[test]
fn the_speaker_limits_the_sum_of_all_outputs() {
    // The same loop in eight slots, each at its full level.
    let program = || {
        let mut p = Program::new();
        p.bus();
        p.load(12, PORTS);
        out(&mut p, 2, 5);
        out(&mut p, 3, 3);
        for slot in 0..8 {
            for (register, data) in [(0x38, 0x10), (0x50, 1), (0x08, 1), (0x68, 0x80)] {
                out(&mut p, 4, register + slot);
                out(&mut p, 5, data);
            }
        }
        p.sleep();
        p
    };
    let mut board = program().board();
    board.run_to(ticks(200_000));
    let levels = board.samples().iter().map(|&(_, [left, _])| left);
    assert_eq!(levels.clone().max(), Some(i16::MAX));
    assert_eq!(levels.min(), Some(i16::MIN));
}

#[test]
fn a_sample_that_ends_at_the_cut_waits_for_the_next_one() {
    let mut p = Program::new();
    p.sleep();
    let mut board = p.board();
    // Sample 1600 ends exactly at tick 6,681,815, sample 1 inside tick 4,176.
    board.run_to(4176);
    assert!(board.samples().is_empty());
    board.run_to(4177);
    assert_eq!(board.samples(), [(4176, [0; 2])]);
    board.run_to(4177);
    assert!(board.samples().is_empty());
    board.run_to(6_681_815);
    assert_eq!(board.samples().len(), 1598);
    board.run_to(6_681_816);
    assert_eq!(board.samples(), [(6_681_815, [0; 2])]);
}

/// Register 020 of the FM part.
pub(super) fn mark(p: &mut Program) {
    p.store(PORTS, Size::Byte, 0x20);
    p.store(PORTS + 1, Size::Byte, 0x5a);
}

pub(super) fn marked(board: &Board) -> bool {
    board.sound_chip().fm_register(0x20) == Some(0x5a)
}
