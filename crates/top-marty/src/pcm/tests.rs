// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;
use top_state::Put;

use super::*;

const CONTROL: u16 = 0x04f7;
const SILENCE: u16 = 0x04f8;

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn collect(pcm: &mut Pcm, now: u64) -> Vec<(u64, [i16; 2])> {
    let mut samples = Vec::new();
    pcm.advance(now, |time, sample| samples.push((time, sample)));
    samples
}

/// Channel 0 plays a ramp of eight samples in a loop at page `12h`, one byte a
/// sample.
fn playing() -> Pcm {
    let mut pcm = Pcm::new();
    pcm.write(CONTROL, 0x01);
    for n in 0..8 {
        pcm.write_wave(0x200 + n, 0x81 + 8 * n as u8);
    }
    pcm.write(CONTROL, 0x40);
    for (port, value) in (0x04f0..).zip([0xff, 0x1f, 0x00, 0x08, 0x00, 0x12, 0x12]) {
        pcm.write(port, value);
    }
    pcm.write(SILENCE, 0xfe);
    pcm.write(CONTROL, 0xc0);
    pcm
}

#[test]
fn a_sample_lasts_384_clocks() {
    let mut pcm = Pcm::new();
    assert!(collect(&mut pcm, PCM_SAMPLE - 1).is_empty());
    assert_eq!(collect(&mut pcm, PCM_SAMPLE), [(PCM_SAMPLE, [0, 0])]);
    let times: Vec<u64> = collect(&mut pcm, 5 * PCM_SAMPLE)
        .iter()
        .map(|sample| sample.0)
        .collect();
    assert_eq!(times, [2, 3, 4, 5].map(|n| n * PCM_SAMPLE));
}

#[test]
fn the_ports_play_wave_memory() {
    let mut pcm = playing();
    let samples = collect(&mut pcm, 16 * PCM_SAMPLE);
    // Magnitude 1 + 8n at envelope 255, pan 15 on the left and 1 on the right.
    for (n, (_, sample)) in (0..).zip(&samples) {
        let magnitude = 1 + 8 * (n % 8);
        let expected = [15, 1].map(|pan| {
            let product = magnitude * 255 * pan;
            (product >> 5) as i16 & !0x3f
        });
        assert_eq!(*sample, expected, "{n}");
    }
}

#[test]
fn a_cut_of_the_time_changes_nothing() {
    let mut whole = playing();
    let mut cut = playing();
    let mut samples = Vec::new();
    let mut now = 0;
    for _ in 0..200 {
        now += 1_234_567;
        samples.extend(collect(&mut cut, now));
    }
    assert!(samples.len() > 100);
    assert_eq!(collect(&mut whole, now), samples);
    assert_eq!(whole.state(), cut.state());
}

#[test]
fn the_window_shows_a_bank_while_the_chip_is_stopped() {
    let mut pcm = Pcm::new();
    assert!(pcm.wave().bytes().iter().all(|&byte| byte == 0xff));
    for bank in 0..16 {
        pcm.write(CONTROL, bank);
        pcm.write_wave(0x123, bank);
        // The window repeats after 4 KiB.
        assert_eq!(pcm.read_wave(0x1123), bank);
    }
    for bank in 0..16 {
        assert_eq!(pcm.wave().bytes()[usize::from(bank) << 12 | 0x123], bank);
    }
    pcm.write(CONTROL, 0x83);
    assert_eq!(pcm.read_wave(0x123), 0xff);
    pcm.write_wave(0x123, 0x55);
    assert_eq!(pcm.read_wave(0x123), 0xff);
    pcm.write(CONTROL, 0x03);
    assert_eq!(pcm.read_wave(0x123), 0x55);
}

#[test]
fn other_ports_do_nothing() {
    let mut pcm = playing();
    let before = *pcm.state();
    for port in [0x04e9, 0x04ec, 0x04ef, 0x04f9, 0x04ff, 0x05f0] {
        pcm.write(port, 0x55);
    }
    for port in 0x04f0..=0x04f8 {
        assert_eq!(pcm.read(port), 0xff);
    }
    assert_eq!(*pcm.state(), before);
}

#[test]
fn a_reset_keeps_wave_memory() {
    let mut pcm = playing();
    let now = 3 * PCM_SAMPLE + 5 * SOUND + 7;
    collect(&mut pcm, now);
    pcm.reset(now);
    assert_eq!(*pcm.chip(), Rf5c68::RESET);
    assert_eq!(pcm.wave().bytes()[0x1200], 0x81);
    let start = 3 * PCM_SAMPLE + 5 * SOUND;
    assert_eq!(
        collect(&mut pcm, start + PCM_SAMPLE),
        [(start + PCM_SAMPLE, [0, 0])]
    );
}

#[test]
fn a_restored_chip_goes_on_the_same() {
    let mut pcm = playing();
    let now = 3 * PCM_SAMPLE + 7;
    collect(&mut pcm, now);
    let mut copy = Pcm::new();
    copy.restore(pcm.state(), now).unwrap();
    assert!(copy.wave_mut().write(0, pcm.wave().bytes()));
    let end = 20 * PCM_SAMPLE;
    assert_eq!(collect(&mut copy, end), collect(&mut pcm, end));
    assert_eq!(copy.state(), pcm.state());
}

#[test]
fn a_restored_chip_keeps_its_interrupts() {
    let mut pcm = playing();
    pcm.write(MASK, 0x21);
    // The channel ends on a marker in the last byte of block 1.
    pcm.write(0x04f4, 0xff);
    pcm.write(0x04f5, 0x1f);
    let now = 12 * PCM_SAMPLE;
    collect(&mut pcm, now);
    assert!(pcm.interrupt());
    let mut copy = Pcm::new();
    copy.restore(pcm.state(), now).unwrap();
    assert_eq!((copy.read(MASK), copy.read(FLAGS)), (0x21, 0x01));
    assert!(!copy.interrupt());
}

#[test]
fn an_impossible_state_is_refused() {
    let mut pcm = playing();
    let now = 3 * PCM_SAMPLE;
    collect(&mut pcm, now);
    let good = *pcm.state();
    let mut refuse = |state: &PcmState, now: u64| {
        assert_eq!(pcm.restore(state, now), Err(StateError::InvalidScalar));
        assert_eq!(*pcm.state(), good);
    };
    refuse(&good, now - 1);
    refuse(&good, now + PCM_SAMPLE);
    for sample_end in [good.sample_end + 1, PCM_SAMPLE - SOUND, u64::MAX] {
        refuse(&PcmState { sample_end, ..good }, now);
    }
    refuse(
        &PcmState {
            sample_end: PCM_SAMPLE - SOUND,
            ..good
        },
        0,
    );
    // Every state of the chip that its crate refuses is refused here.
    let mut bytes = Bytes(Vec::new());
    good.put(&mut bytes);
    let Bytes(mut bytes) = bytes;
    let bank = 8 * 11 + 1;
    assert_eq!(bytes[bank], 1);
    bytes[bank] = 16;
    let mut bad = good;
    bad.get(&mut bytes.as_slice()).unwrap();
    refuse(&bad, now);
    assert!(pcm.restore(&good, now + PCM_SAMPLE - 1).is_ok());
}

#[test]
fn the_next_event_is_the_end_of_a_sample() {
    let mut pcm = playing();
    assert_eq!(pcm.next_event(), None);
    pcm.write(MASK, 0x01);
    assert_eq!(pcm.next_event(), Some(PCM_SAMPLE));
    pcm.write(CONTROL, 0x40);
    assert_eq!(pcm.next_event(), None);
    pcm.write(CONTROL, 0xc0);
    pcm.write(0x04f4, 0xff);
    pcm.write(0x04f5, 0x1f);
    while !pcm.interrupt() {
        let next = pcm.next_event().unwrap();
        collect(&mut pcm, next);
    }
    assert_eq!(pcm.next_event(), None);
    assert_eq!(pcm.read(FLAGS), 0x01);
    assert!(pcm.next_event().is_some());
}
