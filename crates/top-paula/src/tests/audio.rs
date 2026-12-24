// SPDX-License-Identifier: MPL-2.0
//! The audio channels, with a small model of Alice for the DMA side.

extern crate std;

use std::vec::Vec;

use super::super::*;
use crate::audio::AudioPhase;

/// Colour clocks of a line.
const LINE: u32 = 227;
/// Colour clocks from the request to the word, from the manual.
const FETCH: u32 = 14;

/// Paula with the audio DMA of Alice for one channel.
struct Bench {
    paula: PaulaState,
    channel: usize,
    block: Vec<u16>,
    /// Index of the next word; the first request reads an old pointer.
    pointer: Option<usize>,
    /// Interrupts of the channel, with the word that was playing.
    interrupts: Vec<u16>,
    /// Words in the order in which they started to play.
    heard: Vec<u16>,
    words: u32,
    restarts: u32,
}

impl Bench {
    fn new(channel: usize, block: &[u16], period: u16) -> Self {
        let mut paula = PaulaState::reset();
        let registers = &mut paula.audio[channel];
        registers.length = u16::try_from(block.len()).unwrap();
        registers.period = period;
        registers.write_volume(64);
        Self {
            paula,
            channel,
            block: block.to_vec(),
            pointer: None,
            interrupts: Vec::new(),
            heard: Vec::new(),
            words: 0,
            restarts: 0,
        }
    }

    /// Runs `clocks`, clears each interrupt at once and keeps a record.
    fn run(&mut self, mut clocks: u32) {
        let bit = INT_AUD0 << self.channel;
        while clocks != 0 {
            let before = self.paula.audio[self.channel].phase();
            clocks -= self.paula.run(clocks);
            let channel = self.paula.audio[self.channel];
            if before == AudioPhase::LowByte && channel.phase() == AudioPhase::HighByte {
                self.heard.push(channel.playing);
            }
            if self.paula.intreq & bit != 0 {
                self.interrupts.push(channel.playing);
                self.paula.write_intreq(bit);
            }
        }
    }

    fn lines(&mut self, lines: u32) {
        for _ in 0..lines {
            let requests = self.paula.take_audio_requests();
            self.run(FETCH);
            if requests.words != 0 {
                assert_eq!(requests.words, 1 << self.channel);
                let word = self.pointer.map_or(0xDEAD, |index| self.block[index]);
                self.words += 1;
                self.pointer = self.pointer.map(|index| index + 1);
                if requests.restarts != 0 {
                    self.restarts += 1;
                    self.pointer = Some(0);
                }
                let first = self.paula.audio[self.channel].phase() == AudioPhase::FirstWord;
                self.paula.write_audio_data(self.channel, word);
                if first {
                    self.heard.push(word);
                }
            }
            self.run(LINE - FETCH);
        }
    }
}

#[test]
fn a_looped_block_plays_in_order() {
    for channel in 0..4 {
        for length in 1..=4 {
            let block = &[0x1122, 0x3344, 0x5566, 0x7788][..length];
            let mut bench = Bench::new(channel, block, 200);
            bench.paula.set_dma(1 << channel);
            bench.lines(100);
            assert!(bench.heard.len() > 12);
            for (index, word) in bench.heard.iter().enumerate() {
                assert_eq!(*word, block[index % length], "word {index} of {length}");
            }
            // One interrupt at the start, then one when the last word of the
            // block starts to play.
            let last = block[length - 1];
            assert!(bench.interrupts[1..].iter().all(|&word| word == last));
            let blocks = bench.heard.iter().filter(|&&word| word == last).count();
            // The first word of all is not counted, so a block of one word
            // has only the interrupt of the start for it.
            let expected = if length == 1 { blocks } else { 1 + blocks };
            assert_eq!(bench.interrupts.len(), expected, "length {length}");
            // One word more is on the way, and the first was thrown away.
            let heard = u32::try_from(bench.heard.len()).unwrap();
            assert!((heard + 1..=heard + 2).contains(&bench.words));
            let length = u32::try_from(length).unwrap();
            assert_eq!(bench.restarts, 1 + (bench.words - 1) / length);
        }
    }
}

#[test]
fn the_length_register_is_read_at_the_end_of_a_block() {
    let mut bench = Bench::new(0, &[0x1111, 0x2222, 0x3333, 0x4444], 200);
    bench.paula.set_dma(1);
    bench.lines(4);
    bench.paula.audio[0].length = 2;
    bench.lines(40);
    let expected = [
        0x1111, 0x2222, 0x3333, 0x4444, 0x1111, 0x2222, 0x1111, 0x2222,
    ];
    assert_eq!(bench.heard[..8], expected);
}

#[test]
fn a_short_period_repeats_words_and_loses_none() {
    // Two periods of 40 clocks are shorter than a line, which brings one word.
    let block: Vec<u16> = (1..=40).collect();
    let mut bench = Bench::new(0, &block, 40);
    bench.paula.set_dma(1);
    bench.lines(30);
    assert!(bench.heard.len() > 60);
    bench.heard.dedup();
    let words = bench.heard.len();
    assert!(words > 25);
    assert_eq!(bench.heard, block[..words]);
}

#[test]
fn dma_off_plays_on_until_the_interrupt_stays_set() {
    let mut bench = Bench::new(2, &[0x1111, 0x2222], 200);
    bench.paula.set_dma(1 << 2);
    bench.lines(10);
    bench.paula.set_dma(0);
    let before = bench.interrupts.len();
    bench.run(400 * 5);
    // Now each word raises one, and the channel repeats the data register.
    assert_eq!(bench.interrupts.len(), before + 5);
    let mut paula = bench.paula;
    let mut left = 2000;
    while left != 0 {
        left -= paula.run(left);
    }
    assert_eq!(paula.audio[2].phase(), AudioPhase::Idle);
    assert_eq!(paula.intreq, INT_AUD0 << 2);
}

#[test]
fn dma_off_before_the_first_word_is_idle_at_once() {
    let mut paula = PaulaState::reset();
    paula.audio[1].length = 5;
    paula.set_dma(1 << 1);
    assert_eq!(paula.audio[1].phase(), AudioPhase::FirstRequest);
    paula.set_dma(0);
    assert_eq!(paula.audio[1].phase(), AudioPhase::Idle);
    paula.set_dma(1 << 1);
    paula.write_audio_data(1, 0);
    assert_eq!(paula.audio[1].phase(), AudioPhase::FirstWord);
    paula.set_dma(0);
    assert_eq!(paula.audio[1].phase(), AudioPhase::Idle);
    assert_eq!(paula.output(), [0, 0]);
}

#[test]
fn the_processor_can_play_words() {
    let mut paula = PaulaState::reset();
    paula.audio[0].period = 100;
    paula.audio[0].write_volume(64);
    paula.write_audio_data(0, 0x7F80);
    assert_eq!(paula.output(), [0x7F * 64, 0]);
    assert_eq!(paula.intreq, 0);
    // The request shows one clock later.
    assert_eq!(paula.run(1000), 1);
    assert_eq!(paula.intreq, INT_AUD0);
    paula.write_intreq(INT_AUD0);
    // The next word waits for the end of both bytes, and a new period for
    // the next reload.
    paula.write_audio_data(0, 0x0102);
    paula.audio[0].period = 30;
    assert_eq!(paula.run(1000), 99);
    assert_eq!(paula.output(), [-128 * 64, 0]);
    paula.audio[0].write_volume(1);
    assert_eq!(paula.run(1000), 30);
    assert_eq!(paula.output(), [1, 0]);
    // This one is not cleared, so the channel stops after two bytes.
    assert_eq!((paula.run(1000), paula.run(1000)), (1, 29));
    assert_eq!(paula.output(), [2, 0]);
    assert_eq!(paula.run(1000), 30);
    assert_eq!(paula.audio[0].phase(), AudioPhase::Idle);
    assert_eq!(paula.clocks_to_event(), u32::MAX);
    assert_eq!(paula.output(), [2, 0]);
    // While the request is set a write does not start it.
    paula.write_audio_data(0, 0x5555);
    assert_eq!(paula.audio[0].phase(), AudioPhase::Idle);
}

#[test]
fn a_period_of_zero_is_the_longest() {
    let mut paula = PaulaState::reset();
    paula.write_audio_data(3, 0x0102);
    assert_eq!(paula.run(u32::MAX), 1);
    assert_eq!(paula.run(u32::MAX), 0xFFFF);
    assert_eq!(paula.audio[3].phase(), AudioPhase::LowByte);
    assert_eq!(paula.run(u32::MAX), 0x1_0000);
}

/// Plays `words` on channel 1 with the attach bits `attach`, and returns the
/// volume and period of channel 2 after each period of channel 1.
fn modulate(attach: u16, words: [u16; 4]) -> Vec<(u8, u16)> {
    let mut paula = PaulaState::reset();
    paula.write_adkcon(SET_CLR | attach << 1);
    paula.audio[1].period = 1000;
    paula.audio[1].length = 4;
    paula.audio[1].write_volume(64);
    paula.audio[2].write_volume(9);
    paula.audio[2].period = 99;
    let mut words = words.into_iter();
    paula.set_dma(1 << 1);
    paula.write_audio_data(1, 0xDEAD);
    let _ = paula.take_audio_requests();
    let mut seen = Vec::new();
    paula.write_audio_data(1, words.next().unwrap());
    for _ in 0..4 {
        seen.push((paula.audio[2].volume, paula.audio[2].period));
        if paula.take_audio_requests().words != 0 {
            paula.write_audio_data(1, words.next().unwrap_or(0));
        }
        let mut left = 1000;
        while left != 0 {
            left -= paula.run(left);
        }
        assert_eq!(paula.output(), [0, 0], "a modulator is silent");
    }
    seen
}

#[test]
fn attached_channels_modulate_the_next() {
    let words = [0x0005, 0x0106, 0x0007, 0x0108];
    // One word for two periods, at the start of the word.
    assert_eq!(
        modulate(ADK_ATTACH_VOLUME, words),
        [(5, 99), (5, 99), (6, 99), (6, 99)]
    );
    // One word for two periods, between its bytes.
    assert_eq!(
        modulate(ADK_ATTACH_PERIOD, words),
        [(9, 99), (9, 5), (9, 5), (9, 0x106)]
    );
    // A word for each period, volume first.
    assert_eq!(
        modulate(ADK_ATTACH_VOLUME | ADK_ATTACH_PERIOD, words),
        [(5, 99), (5, 0x106), (7, 0x106), (7, 0x108)]
    );
}

#[test]
fn channel_three_modulates_nothing() {
    let mut paula = PaulaState::reset();
    paula.write_adkcon(SET_CLR | 0x88);
    paula.audio[3].write_volume(64);
    paula.write_audio_data(3, 0x4040);
    paula.audio[3].output = 0x40;
    assert_eq!(paula.output(), [0, 0]);
    paula.write_adkcon(0x88);
    assert_eq!(paula.output(), [0x1000, 0]);
}

#[test]
fn the_level_follows_the_volume_in_equal_steps() {
    for channel in 0..4 {
        let side = usize::from(matches!(channel, 1 | 2));
        for volume in 0..=0x7F {
            let mut paula = PaulaState::reset();
            paula.audio[channel].write_volume(volume);
            paula.write_audio_data(channel, 0x8000);
            let mut expected = [0, 0];
            expected[side] = -128 * i16::try_from(volume.min(64)).unwrap();
            assert_eq!(paula.output(), expected);
        }
    }
    // Two channels at full level fit.
    let mut paula = PaulaState::reset();
    for channel in 0..4 {
        paula.audio[channel].write_volume(64);
        paula.write_audio_data(channel, 0x8000);
    }
    assert_eq!(paula.output(), [-16384, -16384]);
}
