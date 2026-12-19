// SPDX-License-Identifier: MPL-2.0
//! Effect-time audio playback for the Neo Geo AES / MVS cartridge YM2610 (OPNB).
//!
//! Wraps [`top_opnb::CartOpnb`] (FM, SSG, ADPCM-A and ADPCM-B) and
//! [`top_audio::NeoGeoMixer`] with the two logical cartridge ADPCM buses
//! (V-A and optional separate V-B, sharing V-A when V-B is absent, per
//! `top-cart::neogeo::pcm_buses` quirk 2). Time zero is board power-on and
//! timestamps are Neo Geo board ticks ([`top_time::NeoGeoTimebase::MVS`] or
//! [`top_time::NeoGeoTimebase::AES`]). Device deadlines at the exact tick of
//! a port strobe are serviced before the strobe applies, so chunked renders
//! are bit-identical to single-shot renders.

use alloc::boxed::Box;
use core::{borrow::Borrow, ops::Range};

use top_audio::NeoGeoMixer;
use top_opnb::{CartOpnb, PcmBus, YmClock};
use top_time::NeoGeoTimebase;

use crate::EventLog;
pub use crate::ngcd::OpnbBank;
pub use top_opnb::Stem as NeoGeoChannel;

/// Cartridge board clock profile (ADR-0021 "Two clock grids").
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Board {
    /// MVS 24,000,000 Hz master clock (YM2610 = 8,000,000 Hz).
    Mvs,
    /// AES documented 24,167,829 Hz master clock (YM2610 = 8,055,943 Hz).
    Aes,
}

impl Board {
    #[must_use]
    pub const fn grid(self) -> NeoGeoTimebase {
        match self {
            Self::Mvs => NeoGeoTimebase::MVS,
            Self::Aes => NeoGeoTimebase::AES,
        }
    }

    #[must_use]
    pub const fn ym_clock(self) -> YmClock {
        let grid = self.grid();
        YmClock::new(grid.domain(), grid.ym())
    }

    #[must_use]
    pub const fn ticks_per_second(self) -> u64 {
        self.grid().ticks_per_second()
    }

    #[must_use]
    pub const fn field_ticks(self) -> u64 {
        self.grid().field()
    }

    #[must_use]
    pub const fn z80_tick(self) -> u64 {
        6 * self.grid().master()
    }

    /// YM2610 input clock in Hz (`master / 3`).
    #[must_use]
    pub const fn ym_hz(self) -> u32 {
        match self {
            Self::Mvs => 8_000_000,
            Self::Aes => 8_055_943,
        }
    }
}

/// Timed write or reset event replayed by [`NeoGeoRig`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NeoGeoWrite {
    /// Register address strobe (`$04` for bank A, `$06` for bank B).
    OpnbAddress { bank: OpnbBank, reg: u8 },
    /// Register data write (`$05` for bank A, `$07` for bank B).
    OpnbData { bank: OpnbBank, value: u8 },
    /// Sound-only reset clearing all YM2610 engines including ADPCM-B.
    SoundReset,
}

/// Read-only view of the two logical 24-bit cartridge ADPCM buses.
struct CartPcm<'a> {
    va: &'a [u8],
    vb: Option<&'a [u8]>,
}

impl PcmBus for CartPcm<'_> {
    fn read_a(&self, address: u32) -> u8 {
        self.va
            .get((address & 0xff_ffff) as usize)
            .copied()
            .unwrap_or(0)
    }

    fn read_b(&self, address: u32) -> u8 {
        self.vb
            .unwrap_or(self.va)
            .get((address & 0xff_ffff) as usize)
            .copied()
            .unwrap_or(0)
    }
}

/// Power-on cartridge YM2610 (`CartOpnb`) and [`NeoGeoMixer`] with V-A and
/// optional separate V-B sample ROMs.
pub struct NeoGeoRig<L> {
    log: L,
    board: Board,
    chip: CartOpnb,
    mixer: NeoGeoMixer,
    va: Box<[u8]>,
    vb: Option<Box<[u8]>>,
    cut: u64,
    solo: Option<NeoGeoChannel>,
}

impl<L: Borrow<EventLog<NeoGeoWrite>>> NeoGeoRig<L> {
    #[must_use]
    pub fn new(log: L, board: Board, va: &[u8], vb: Option<&[u8]>) -> Self {
        let grid = board.grid();
        Self {
            log,
            board,
            chip: CartOpnb::power_on_with(board.ym_clock(), 0),
            mixer: NeoGeoMixer::power_on(grid.output_pair()),
            va: va.into(),
            vb: vb.map(Into::into),
            cut: 0,
            solo: None,
        }
    }

    /// Solo one YM2610 stem (including [`NeoGeoChannel::AdpcmB`]), or restore
    /// the full mix with `None`.
    pub fn solo(&mut self, channel: Option<NeoGeoChannel>) {
        if self.solo != channel {
            self.mixer.advance(self.cut);
            self.mixer.set_dac([0; 2]);
            self.mixer.set_ssg([0; 3]);
            self.solo = channel;
        }
    }

    /// Render to the exclusive board-tick cut.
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
        let clock = self.board.ym_clock();
        let solo = self.solo;
        let pcm = CartPcm {
            va: &self.va,
            vb: self.vb.as_deref(),
        };
        let (chip, mixer) = (&mut self.chip, &mut self.mixer);
        for event in events {
            let at = start + (event.tick - source_start);
            advance_inclusive(chip, mixer, clock, &pcm, at, solo, &mut emit);
            match event.write {
                NeoGeoWrite::OpnbAddress { bank, reg } => {
                    chip.write(
                        match bank {
                            OpnbBank::A => 4,
                            OpnbBank::B => 6,
                        },
                        reg,
                    );
                }
                NeoGeoWrite::OpnbData { bank, value } => {
                    chip.write(
                        match bank {
                            OpnbBank::A => 5,
                            OpnbBank::B => 7,
                        },
                        value,
                    );
                }
                NeoGeoWrite::SoundReset => {
                    mixer.advance(at);
                    mixer.set_dac([0; 2]);
                    mixer.set_ssg([0; 3]);
                    chip.reset_sound();
                }
            }
        }
        advance_exclusive(chip, mixer, clock, &pcm, end, solo, &mut emit);
        self.cut = end;
    }
}

fn step(
    chip: &mut CartOpnb,
    mixer: &mut NeoGeoMixer,
    clock: YmClock,
    pcm: &CartPcm<'_>,
    at: u64,
    solo: Option<NeoGeoChannel>,
    emit: &mut impl FnMut(u64, [i16; 2]),
) {
    mixer.advance(at);
    let stems = chip.service_solo_with(clock, at, pcm, solo);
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

fn advance_inclusive(
    chip: &mut CartOpnb,
    mixer: &mut NeoGeoMixer,
    clock: YmClock,
    pcm: &CartPcm<'_>,
    target: u64,
    solo: Option<NeoGeoChannel>,
    emit: &mut impl FnMut(u64, [i16; 2]),
) {
    loop {
        let at = chip.next().min(mixer.next());
        if at > target {
            return;
        }
        step(chip, mixer, clock, pcm, at, solo, emit);
    }
}

fn advance_exclusive(
    chip: &mut CartOpnb,
    mixer: &mut NeoGeoMixer,
    clock: YmClock,
    pcm: &CartPcm<'_>,
    end: u64,
    solo: Option<NeoGeoChannel>,
    emit: &mut impl FnMut(u64, [i16; 2]),
) {
    loop {
        let at = chip.next().min(mixer.next());
        if at >= end {
            return;
        }
        step(chip, mixer, clock, pcm, at, solo, emit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TimedWrite;
    use alloc::vec::Vec;

    fn push_reg(
        events: &mut Vec<TimedWrite<NeoGeoWrite>>,
        tick: &mut u64,
        seq: &mut u64,
        bank: OpnbBank,
        reg: u8,
        value: u8,
        step: u64,
    ) {
        events.push(TimedWrite {
            tick: *tick,
            seq: *seq,
            write: NeoGeoWrite::OpnbAddress { bank, reg },
        });
        *seq += 1;
        *tick += step;
        events.push(TimedWrite {
            tick: *tick,
            seq: *seq,
            write: NeoGeoWrite::OpnbData { bank, value },
        });
        *seq += 1;
        *tick += step;
    }

    #[test]
    fn adpcm_b_plays_from_vb_and_chunked_equals_single_shot() {
        for board in [Board::Mvs, Board::Aes] {
            let mut events = Vec::new();
            let mut tick = board.z80_tick() * 10;
            let mut seq = 0;
            let stride = board.z80_tick() * 76;
            for (reg, val) in [
                (0x1c, 0x00),
                (0x12, 0x00),
                (0x13, 0x00),
                (0x14, 0x00),
                (0x15, 0x00),
                (0x19, 0x00),
                (0x1a, 0x20),
                (0x1b, 0xff),
                (0x11, 0xc0),
                (0x10, 0x80),
            ] {
                push_reg(
                    &mut events,
                    &mut tick,
                    &mut seq,
                    OpnbBank::A,
                    reg,
                    val,
                    stride,
                );
            }
            let log = EventLog::new(events).unwrap();
            let va = [0u8; 256];
            let vb = [0x3b_u8; 256];
            let end = board.field_ticks();

            let mut full = Vec::new();
            let mut rig = NeoGeoRig::new(&log, board, &va, Some(&vb));
            rig.render_until(end, |at, frame| full.push((at, frame)));
            assert!(full.iter().any(|&(_, f)| f != [0, 0]));

            let mut chunked = Vec::new();
            let mut rig = NeoGeoRig::new(&log, board, &va, Some(&vb));
            rig.render_until(end / 3, |at, frame| chunked.push((at, frame)));
            rig.render_until(2 * end / 3, |at, frame| chunked.push((at, frame)));
            rig.render_until(end, |at, frame| chunked.push((at, frame)));
            assert_eq!(full, chunked);

            let mut solo_b = Vec::new();
            let mut rig = NeoGeoRig::new(&log, board, &va, Some(&vb));
            rig.solo(Some(NeoGeoChannel::AdpcmB));
            rig.render_until(end, |at, frame| solo_b.push((at, frame)));
            assert_eq!(full, solo_b);

            let mut solo_fm = Vec::new();
            let mut rig = NeoGeoRig::new(&log, board, &va, Some(&vb));
            rig.solo(Some(NeoGeoChannel::Fm(0)));
            rig.render_until(end, |at, frame| solo_fm.push((at, frame)));
            assert!(solo_fm.iter().all(|&(_, f)| f == [0, 0]));
        }
    }
}
