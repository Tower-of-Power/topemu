// SPDX-License-Identifier: MPL-2.0
//! Effect-time audio playback for the Neo Geo CD YM2610 (OPNB).
//!
//! Wraps [`top_opnb::Opnb`] (see `crates/top-opnb/src/lib.rs`) and
//! [`top_audio::NgcdMixer`] (see `crates/top-audio/src/ngcd.rs`) with the
//! board's 1 MiB PCM RAM, mirroring the timed composition in
//! `crates/top-core/src/ngcd/audio.rs` and the sound strobes in
//! `crates/top-core/src/ngcd/mod.rs`. Time zero is board power-on and
//! timestamps are NGCD ticks (`top_time::NgcdTimebase`). Device deadlines at
//! the exact tick of a port strobe are serviced before the strobe applies,
//! and reads of the log observe the same deadlines so that chunked renders
//! are bit-identical to a single-shot render. Only the YM2610 (FM, SSG,
//! ADPCM-A) stems and 1 MiB PCM RAM are modeled; the board mixer's CD-DA stem
//! remains silent (`[0; 2]`).

use core::{borrow::Borrow, ops::Range};

use alloc::{boxed::Box, vec};
use top_audio::NgcdMixer;
use top_opnb::Opnb;

use crate::EventLog;

/// Length of the Neo Geo CD PCM DRAM in bytes (1 MiB).
pub const PCM_RAM_LEN: usize = 1024 * 1024;

/// YM2610 producer periods in NGCD ticks, re-exported so consumers can
/// query exact NGCD timing without depending on `top-opnb` directly.
pub use top_opnb::{ADPCM_PERIOD, FM_PERIOD, SSG_PERIOD, Stem as NgcdChannel};

/// NGCD ticks per second (`top_time::NgcdTimebase::TICKS_PER_SECOND`).
pub const TICKS_PER_SECOND: u64 = top_time::NgcdTimebase::TICKS_PER_SECOND;

/// Ticks in one NGCD field (`top_time::NgcdTimebase::FIELD`).
pub const FIELD_TICKS: u64 = top_time::NgcdTimebase::FIELD;

/// YM2610 register bank mapped on the Z80 sound bus.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OpnbBank {
    /// Bank A, wired to Z80 ports `$04` (address) and `$05` (data).
    A,
    /// Bank B, wired to Z80 ports `$06` (address) and `$07` (data).
    B,
}

/// Timed write or reset event replayed by [`NgcdRig`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgcdWrite {
    /// Register address strobe (`$04` for bank A, `$06` for bank B).
    OpnbAddress { bank: OpnbBank, reg: u8 },
    /// Register data write (`$05` for bank A, `$07` for bank B).
    OpnbData { bank: OpnbBank, value: u8 },
    /// Write to the 1 MiB PCM DRAM; addresses at or past [`PCM_RAM_LEN`] are
    /// ignored.
    PcmByte { address: u32, value: u8 },
    /// Sound-only reset mirroring the live board's Z80 sound reset strobe.
    SoundReset,
}

/// Power-on YM2610 and NGCD mixer with 1 MiB PCM RAM.
///
/// The PCM image is copied into a fresh 1 MiB buffer: a shorter slice is
/// zero-padded and a longer slice is truncated to [`PCM_RAM_LEN`].
pub struct NgcdRig<L> {
    log: L,
    chip: Opnb,
    mixer: NgcdMixer,
    pcm: Box<[u8]>,
    cut: u64,
    solo: Option<NgcdChannel>,
}

impl<L: Borrow<EventLog<NgcdWrite>>> NgcdRig<L> {
    #[must_use]
    pub fn new(log: L, pcm: &[u8]) -> Self {
        let mut ram = vec![0u8; PCM_RAM_LEN].into_boxed_slice();
        let len = pcm.len().min(PCM_RAM_LEN);
        ram[..len].copy_from_slice(&pcm[..len]);
        Self {
            log,
            chip: Opnb::power_on(0),
            mixer: NgcdMixer::power_on(),
            pcm: ram,
            cut: 0,
            solo: None,
        }
    }

    /// Solo one YM2610 stem, or restore the full mix with `None`. The
    /// selection only filters the mixed output; the chip clocks every
    /// channel identically either way.
    ///
    /// Set the selection before rendering for stem export. Changing it
    /// mid-stream advances the mixer to the current cut and clears its held
    /// DAC and SSG levels so non-solo audio does not linger until the next
    /// producer edge; the mixer's SSG DC estimator history still reflects
    /// what was previously rendered.
    pub fn solo(&mut self, channel: Option<NgcdChannel>) {
        if self.solo != channel {
            self.mixer.advance(self.cut);
            self.mixer.set_dac([0; 2]);
            self.mixer.set_ssg([0; 3]);
            self.solo = channel;
        }
    }

    /// Render to the exclusive NGCD cut.
    ///
    /// # Panics
    /// Panics if the cut runs backwards.
    pub fn render_until(&mut self, end: u64, emit: impl FnMut(u64, [i16; 2])) {
        self.replay_window(self.cut..end, emit);
    }

    /// Replay a half-open source interval, retaining chip and grid phases.
    ///
    /// # Panics
    /// Panics for a backwards window or a destination tick overflow.
    pub fn replay_window(&mut self, source: Range<u64>, emit: impl FnMut(u64, [i16; 2])) {
        assert!(source.start <= source.end);
        self.advance(source.end - source.start, Some(source.start), emit);
    }

    /// Advance without reading more writes from the log.
    ///
    /// # Panics
    /// Panics on destination tick overflow.
    pub fn render_tail(&mut self, ticks: u64, emit: impl FnMut(u64, [i16; 2])) {
        self.advance(ticks, None, emit);
    }

    fn advance(&mut self, duration: u64, source: Option<u64>, mut emit: impl FnMut(u64, [i16; 2])) {
        let start = self.cut;
        let end = start.checked_add(duration).expect("rig tick overflow");
        if duration == 0 {
            return;
        }
        let source_start = source.unwrap_or(0);
        let events = source.map_or(&[][..], |at| self.log.borrow().window(at..at + duration));
        let solo = self.solo;
        let (chip, mixer, pcm) = (&mut self.chip, &mut self.mixer, &mut self.pcm);
        for event in events {
            let at = start + (event.tick - source_start);
            advance_inclusive(chip, mixer, pcm, at, solo, &mut emit);
            match event.write {
                NgcdWrite::OpnbAddress { bank, reg } => {
                    chip.write(
                        match bank {
                            OpnbBank::A => 4,
                            OpnbBank::B => 6,
                        },
                        reg,
                    );
                }
                NgcdWrite::OpnbData { bank, value } => {
                    chip.write(
                        match bank {
                            OpnbBank::A => 5,
                            OpnbBank::B => 7,
                        },
                        value,
                    );
                }
                NgcdWrite::PcmByte { address, value } => {
                    if let Some(byte) = pcm.get_mut(address as usize) {
                        *byte = value;
                    }
                }
                NgcdWrite::SoundReset => {
                    mixer.advance(at);
                    mixer.set_dac([0; 2]);
                    mixer.set_ssg([0; 3]);
                    chip.reset_sound();
                }
            }
        }
        advance_exclusive(chip, mixer, pcm, end, solo, &mut emit);
        self.cut = end;
    }
}

fn step(
    chip: &mut Opnb,
    mixer: &mut NgcdMixer,
    pcm: &[u8],
    at: u64,
    solo: Option<NgcdChannel>,
    emit: &mut impl FnMut(u64, [i16; 2]),
) {
    mixer.advance(at);
    let stems = chip.service_solo(at, pcm, solo);
    if let Some(dac) = stems.dac {
        mixer.set_dac(dac);
    }
    if let Some(ssg) = stems.ssg {
        mixer.set_ssg(ssg);
    }
    if at == mixer.next() {
        let frame = mixer.sample();
        emit(at, frame);
    }
}

/// Service every deadline at or before `target`, so a strobe at `target`
/// observes device deadlines at its own tick first.
fn advance_inclusive(
    chip: &mut Opnb,
    mixer: &mut NgcdMixer,
    pcm: &[u8],
    target: u64,
    solo: Option<NgcdChannel>,
    emit: &mut impl FnMut(u64, [i16; 2]),
) {
    loop {
        let at = chip.next().min(mixer.next());
        if at > target {
            return;
        }
        step(chip, mixer, pcm, at, solo, emit);
    }
}

/// Service every deadline strictly before the exclusive cut `end`.
fn advance_exclusive(
    chip: &mut Opnb,
    mixer: &mut NgcdMixer,
    pcm: &[u8],
    end: u64,
    solo: Option<NgcdChannel>,
    emit: &mut impl FnMut(u64, [i16; 2]),
) {
    loop {
        let at = chip.next().min(mixer.next());
        if at >= end {
            return;
        }
        step(chip, mixer, pcm, at, solo, emit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TimedWrite;
    use alloc::vec::Vec;

    type Frames = Vec<(u64, [i16; 2])>;

    fn push_reg(
        events: &mut Vec<TimedWrite<NgcdWrite>>,
        tick: &mut u64,
        seq: &mut u64,
        bank: OpnbBank,
        reg: u8,
        value: u8,
    ) {
        events.push(TimedWrite {
            tick: *tick,
            seq: *seq,
            write: NgcdWrite::OpnbAddress { bank, reg },
        });
        *seq += 1;
        *tick += 997;
        events.push(TimedWrite {
            tick: *tick,
            seq: *seq,
            write: NgcdWrite::OpnbData { bank, value },
        });
        *seq += 1;
        *tick += 997;
    }

    /// Program FM channel suffix 1 in `bank`, key every operator, and return
    /// through `key` (the A:$28 value that keys that channel).
    fn program_fm(
        events: &mut Vec<TimedWrite<NgcdWrite>>,
        tick: &mut u64,
        seq: &mut u64,
        bank: OpnbBank,
        pitch_high: u8,
        pan: u8,
    ) {
        push_reg(events, tick, seq, bank, 0xa5, pitch_high);
        push_reg(events, tick, seq, bank, 0xa1, 0);
        push_reg(events, tick, seq, bank, 0xb1, 7);
        push_reg(events, tick, seq, bank, 0xb5, pan);
        for offset in [0, 4, 8, 12] {
            push_reg(events, tick, seq, bank, 0x31 + offset, 1);
            push_reg(events, tick, seq, bank, 0x51 + offset, 31);
            push_reg(events, tick, seq, bank, 0x81 + offset, 0x0f);
        }
        let key = match bank {
            OpnbBank::A => 0xf1,
            OpnbBank::B => 0xf5,
        };
        push_reg(events, tick, seq, OpnbBank::A, 0x28, key);
    }

    fn program_ssg(events: &mut Vec<TimedWrite<NgcdWrite>>, tick: &mut u64, seq: &mut u64) {
        push_reg(events, tick, seq, OpnbBank::A, 0x00, 0x22);
        push_reg(events, tick, seq, OpnbBank::A, 0x06, 0x08);
        push_reg(events, tick, seq, OpnbBank::A, 0x07, 0x36);
        push_reg(events, tick, seq, OpnbBank::A, 0x08, 0x10);
        push_reg(events, tick, seq, OpnbBank::A, 0x0b, 0x10);
        push_reg(events, tick, seq, OpnbBank::A, 0x0d, 0x0a);
    }

    fn program_adpcm_a(events: &mut Vec<TimedWrite<NgcdWrite>>, tick: &mut u64, seq: &mut u64) {
        push_reg(events, tick, seq, OpnbBank::B, 0x01, 0x3f);
        push_reg(events, tick, seq, OpnbBank::B, 0x08, 0xdf);
        push_reg(events, tick, seq, OpnbBank::B, 0x10, 0);
        push_reg(events, tick, seq, OpnbBank::B, 0x18, 0);
        push_reg(events, tick, seq, OpnbBank::B, 0x20, 0);
        push_reg(events, tick, seq, OpnbBank::B, 0x28, 0);
        push_reg(events, tick, seq, OpnbBank::B, 0x00, 0x01);
    }

    fn pcm_pattern() -> Vec<u8> {
        (0..256u32)
            .map(|i| {
                u8::try_from(i)
                    .unwrap()
                    .wrapping_mul(0x35)
                    .wrapping_add(0x11)
            })
            .collect()
    }

    fn render_cuts(log: &EventLog<NgcdWrite>, pcm: &[u8], cuts: &[u64], end: u64) -> Frames {
        let mut rig = NgcdRig::new(log, pcm);
        let mut frames = Frames::new();
        for &cut in cuts {
            rig.render_until(cut, |at, frame| frames.push((at, frame)));
        }
        rig.render_until(end, |at, frame| frames.push((at, frame)));
        frames
    }

    fn sounding_events() -> Vec<TimedWrite<NgcdWrite>> {
        let mut events = Vec::new();
        let (mut tick, mut seq) = (0u64, 0u64);
        program_fm(&mut events, &mut tick, &mut seq, OpnbBank::A, 0x24, 0x80);
        program_fm(&mut events, &mut tick, &mut seq, OpnbBank::B, 0x28, 0x40);
        program_ssg(&mut events, &mut tick, &mut seq);
        program_adpcm_a(&mut events, &mut tick, &mut seq);
        events
    }

    #[test]
    fn render_until_is_invariant_across_arbitrary_cuts() {
        let log = EventLog::new(sounding_events()).unwrap();
        let pcm = pcm_pattern();
        let pair = top_time::NgcdTimebase::OUTPUT_PAIR;
        let end = 10 * pair;
        let single = render_cuts(&log, &pcm, &[], end);
        assert_eq!(single.len() as u64, end.div_ceil(pair));
        assert!(single.iter().any(|&(_, frame)| frame != [0; 2]));
        let split = render_cuts(
            &log,
            &pcm,
            &[0, 1, pair - 1, pair, pair + 1, 3 * pair + 17, 7 * pair - 3],
            end,
        );
        assert_eq!(split, single);
    }

    #[test]
    fn replay_window_loops_without_losing_phase() {
        let events = sounding_events();
        let pair = top_time::NgcdTimebase::OUTPUT_PAIR;
        let window = 6 * pair;
        let first_log = EventLog::new(events.clone()).unwrap();
        let pcm = pcm_pattern();
        let mut looped = NgcdRig::new(&first_log, &pcm);
        let mut loop_frames = Frames::new();
        looped.replay_window(0..window, |at, frame| loop_frames.push((at, frame)));
        looped.replay_window(0..window, |at, frame| loop_frames.push((at, frame)));

        let mut doubled = events.clone();
        let base_seq = doubled.iter().last().map_or(0, |e| e.seq + 1);
        for (index, event) in events.iter().enumerate() {
            doubled.push(TimedWrite {
                tick: event.tick + window,
                seq: base_seq + u64::try_from(index).unwrap(),
                write: event.write,
            });
        }
        let doubled_log = EventLog::new(doubled).unwrap();
        let single = render_cuts(&doubled_log, &pcm, &[], 2 * window);
        assert_eq!(loop_frames, single);
        assert_eq!(loop_frames.len() as u64, (2 * window).div_ceil(pair));
    }

    #[test]
    fn ignored_adpcm_b_writes_produce_silence() {
        let mut events = Vec::new();
        let (mut tick, mut seq) = (0u64, 0u64);
        for reg in 0x10..=0x1b {
            push_reg(&mut events, &mut tick, &mut seq, OpnbBank::A, reg, 0xff);
        }
        let log = EventLog::new(events).unwrap();
        let pair = top_time::NgcdTimebase::OUTPUT_PAIR;
        let frames = render_cuts(&log, &pcm_pattern(), &[], 6 * pair);
        assert_eq!(frames.len() as u64, 6);
        assert!(frames.iter().all(|&(_, frame)| frame == [0; 2]));
    }

    #[test]
    fn render_tail_decays_to_silence_after_key_off() {
        let mut events = Vec::new();
        let (mut tick, mut seq) = (0u64, 0u64);
        program_fm(&mut events, &mut tick, &mut seq, OpnbBank::A, 0x24, 0xc0);
        let pair = top_time::NgcdTimebase::OUTPUT_PAIR;
        let key_off = 2 * pair + 1;
        events.push(TimedWrite {
            tick: key_off,
            seq,
            write: NgcdWrite::OpnbAddress {
                bank: OpnbBank::A,
                reg: 0x28,
            },
        });
        events.push(TimedWrite {
            tick: key_off + 1,
            seq: seq + 1,
            write: NgcdWrite::OpnbData {
                bank: OpnbBank::A,
                value: 0x01,
            },
        });
        let log = EventLog::new(events).unwrap();
        let mut rig = NgcdRig::new(&log, &[]);
        let mut head = Frames::new();
        rig.render_until(key_off + 2, |at, frame| head.push((at, frame)));
        assert!(head.iter().any(|&(_, frame)| frame != [0; 2]));

        let mut tail = Frames::new();
        rig.render_tail(600 * pair, |at, frame| tail.push((at, frame)));
        assert!(tail[..100].iter().any(|&(_, frame)| frame != [0; 2]));
        assert!(
            tail[tail.len() - 10..]
                .iter()
                .all(|&(_, frame)| frame == [0; 2])
        );
    }

    fn ssg_mute_at(deadline: u64, mute_tick: u64) -> EventLog<NgcdWrite> {
        let mut events = Vec::new();
        let (mut tick, mut seq) = (0u64, 0u64);
        push_reg(&mut events, &mut tick, &mut seq, OpnbBank::A, 0x00, 0x01);
        push_reg(&mut events, &mut tick, &mut seq, OpnbBank::A, 0x07, 0x3e);
        push_reg(&mut events, &mut tick, &mut seq, OpnbBank::A, 0x08, 0x0f);
        assert!(tick < deadline - 2);
        events.push(TimedWrite {
            tick: deadline - 2,
            seq,
            write: NgcdWrite::OpnbAddress {
                bank: OpnbBank::A,
                reg: 0x08,
            },
        });
        seq += 1;
        events.push(TimedWrite {
            tick: mute_tick,
            seq,
            write: NgcdWrite::OpnbData {
                bank: OpnbBank::A,
                value: 0x00,
            },
        });
        EventLog::new(events).unwrap()
    }

    #[test]
    fn strobe_on_chip_deadline_services_deadline_first() {
        let deadline = 2 * top_opnb::FM_PERIOD;
        assert_eq!(deadline % top_opnb::SSG_PERIOD, 0);
        let end = deadline + 4 * top_time::NgcdTimebase::OUTPUT_PAIR;
        let log_before = ssg_mute_at(deadline, deadline - 1);
        let log_at = ssg_mute_at(deadline, deadline);
        let log_after = ssg_mute_at(deadline, deadline + 1);

        let before = render_cuts(&log_before, &[], &[], end);
        let at = render_cuts(&log_at, &[], &[], end);
        let after = render_cuts(&log_after, &[], &[], end);

        assert_eq!(at, after);
        assert_ne!(before, at);
        assert_eq!(render_cuts(&log_at, &[], &[deadline], end), at);
    }

    #[test]
    fn solo_isolates_fm_ssg_and_adpcm_stems_and_silences_the_rest() {
        fn render(
            log: &EventLog<NgcdWrite>,
            pcm: &[u8],
            end: u64,
            solo: Option<NgcdChannel>,
        ) -> Frames {
            let mut rig = NgcdRig::new(log, pcm);
            rig.solo(solo);
            let mut frames = Frames::new();
            rig.render_until(end, |at, frame| frames.push((at, frame)));
            frames
        }

        let log = EventLog::new(sounding_events()).unwrap();
        let pcm = pcm_pattern();
        let pair = top_time::NgcdTimebase::OUTPUT_PAIR;
        // Long enough for the programmed SSG tone/noise gates to open.
        let end = log.as_slice().last().map_or(0, |event| event.tick) + 80 * pair;

        let full = render(&log, &pcm, end, None);
        assert!(full.iter().any(|&(_, frame)| frame != [0; 2]));
        // Restoring `None` after a solo selection restores the full mix.
        assert_eq!(
            {
                let mut rig = NgcdRig::new(&log, &pcm);
                rig.solo(Some(NgcdChannel::Fm(1)));
                rig.solo(None);
                let mut frames = Frames::new();
                rig.render_until(end, |at, frame| frames.push((at, frame)));
                frames
            },
            full
        );
        assert_eq!(render(&log, &pcm, end, None), full);

        // The combined log sounds FM channels 0 and 2, SSG lane 0 and
        // ADPCM-A voice 0; each of those solos is audible on its own...
        for solo in [
            NgcdChannel::Fm(0),
            NgcdChannel::Fm(2),
            NgcdChannel::Ssg(0),
            NgcdChannel::AdpcmA(0),
        ] {
            let frames = render(&log, &pcm, end, Some(solo));
            assert!(
                frames.iter().any(|&(_, frame)| frame != [0; 2]),
                "{solo:?} silent: {frames:?}"
            );
            assert_ne!(frames, full, "{solo:?} matches full mix");
        }
        // ...while every stem the log does not sound (and out-of-range
        // indices) stays silent even though the other stems are playing.
        for solo in [
            NgcdChannel::Fm(1),
            NgcdChannel::Fm(3),
            NgcdChannel::Fm(9),
            NgcdChannel::Ssg(1),
            NgcdChannel::Ssg(2),
            NgcdChannel::Ssg(9),
            NgcdChannel::AdpcmA(1),
            NgcdChannel::AdpcmA(5),
            NgcdChannel::AdpcmA(9),
        ] {
            let frames = render(&log, &pcm, end, Some(solo));
            assert!(
                frames.iter().all(|&(_, frame)| frame == [0; 2]),
                "{solo:?} leaked audio"
            );
        }
    }

    #[test]
    fn solo_mid_stream_clears_held_stems() {
        let mut events = Vec::new();
        let (mut tick, mut seq) = (0u64, 0u64);
        program_fm(&mut events, &mut tick, &mut seq, OpnbBank::A, 0x24, 0xc0);
        let program_end = tick;
        let log = EventLog::new(events).unwrap();
        let pair = top_time::NgcdTimebase::OUTPUT_PAIR;
        let cut = (program_end.div_ceil(pair) + 20) * pair + 1;

        let mut rig = NgcdRig::new(&log, &[]);
        let mut pre = Frames::new();
        rig.render_until(cut, |at, frame| pre.push((at, frame)));
        assert!(pre.iter().any(|&(_, frame)| frame != [0; 2]));

        rig.solo(Some(NgcdChannel::Fm(1)));
        let mut post = Frames::new();
        rig.render_until(cut + 5 * pair, |at, frame| post.push((at, frame)));
        assert!(!post.is_empty());
        assert!(post.iter().all(|&(_, frame)| frame == [0; 2]));
    }
}
