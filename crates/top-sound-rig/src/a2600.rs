// SPDX-License-Identifier: MPL-2.0
//! Effect-time audio playback for the Atari 2600 TIA.
//!
//! The rig wraps the two audio channels of [`top_tia::audio::Audio`] and the
//! 48 kHz projection [`top_audio::a2600::TiaMixer`]. It repeats the colour
//! clock composition of the board (`crates/top-core/src/a2600/audio.rs`) with
//! no beam, CPU or cartridge, so a log of AUDC, AUDF and AUDV strobes
//! reproduces the board's canonical stream. Time zero is the power-on of the
//! audio phase (colour clock zero), and a tick is one local reference tick of
//! the console clock (45 per colour clock, ADR-0020).
//!
//! # Write timing
//!
//! A strobe at tick `t` takes effect on the first colour clock that starts at
//! or after `t`, the way the board dates a CPU write at the start of the clock
//! after its last cycle. A clock applies one strobe. If two strobes round to
//! the same clock, the later one in `(tick, seq)` order waits for the next
//! clock. A compiled schedule never does this, because the driver writes one
//! register per scanline.
//!
//! # Windows
//!
//! A window of the log is half-open on the *effective* clock of each strobe,
//! the rounded clock above, so any partition of a run into consecutive windows
//! applies each strobe exactly once and emits the same indexed frames.

use alloc::vec::Vec;
use core::{borrow::Borrow, ops::Range};

use top_audio::a2600::TiaMixer;
pub use top_tia::audio::{DIVIDER_CLOCKS, MEAN_CYCLE, mean_cycle};
use top_tia::{PERIOD as COLOUR_TICKS, audio::Audio};

use crate::EventLog;

/// Local ticks per second of the NTSC console (ADR-0020).
pub const NTSC_TICKS_PER_SECOND: u64 = 161_079_525;
/// Local ticks per second of the PAL console (ADR-0020).
pub const PAL_TICKS_PER_SECOND: u64 = 159_610_272;
/// Ticks in one scanline: 228 colour clocks.
pub const LINE_TICKS: u64 = top_tia::LINE_TICKS as u64;
/// Scanlines between power-on and the first field of the export driver: its
/// boot code ends at the first WSYNC, which releases at the start of line 2.
/// The driver's strobes do not run in these lines, so the rig only has to
/// advance the audio block through them to match the console's shift state.
pub const BOOT_LINES: u64 = 2;
/// Ticks in one colour clock.
pub const CLOCK_TICKS: u64 = COLOUR_TICKS as u64;

/// Local ticks per second of the selected console.
#[must_use]
pub const fn ticks_per_second(pal: bool) -> u64 {
    if pal {
        PAL_TICKS_PER_SECOND
    } else {
        NTSC_TICKS_PER_SECOND
    }
}

/// One of the six audio write registers, in address order from AUDC0 at `$15`.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum TiaRegister {
    Audc0,
    Audc1,
    Audf0,
    Audf1,
    Audv0,
    Audv1,
}

impl TiaRegister {
    pub const ALL: [Self; 6] = [
        Self::Audc0,
        Self::Audc1,
        Self::Audf0,
        Self::Audf1,
        Self::Audv0,
        Self::Audv1,
    ];

    /// Offset from AUDC0 (`$15`), which the export driver stores.
    #[must_use]
    pub const fn index(self) -> u8 {
        self as u8
    }

    #[must_use]
    pub const fn from_index(index: u8) -> Option<Self> {
        match index {
            0 => Some(Self::Audc0),
            1 => Some(Self::Audc1),
            2 => Some(Self::Audf0),
            3 => Some(Self::Audf1),
            4 => Some(Self::Audv0),
            5 => Some(Self::Audv1),
            _ => None,
        }
    }

    /// TIA write address (`$15..=$1A`).
    #[must_use]
    pub const fn address(self) -> u8 {
        0x15 + self as u8
    }

    /// The audio channel this register belongs to.
    #[must_use]
    pub const fn channel(self) -> TiaChannel {
        if self.index() & 1 == 0 {
            TiaChannel::Tia0
        } else {
            TiaChannel::Tia1
        }
    }

    const fn is_volume(self) -> bool {
        matches!(self, Self::Audv0 | Self::Audv1)
    }
}

/// One of the two TIA audio channels.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum TiaChannel {
    Tia0,
    Tia1,
}

impl TiaChannel {
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }
}

/// A timed write to an audio register. The chip keeps the low bits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TiaWrite {
    pub register: TiaRegister,
    pub value: u8,
}

/// Power-on TIA audio and the canonical 48 kHz projection.
pub struct TiaRig<L> {
    log: L,
    hz: u64,
    chip: Audio,
    mixer: TiaMixer,
    /// Tick up to which the rig has advanced.
    cut: u64,
    /// Next colour clock that has not run.
    next_clock: u64,
    solo: Option<TiaChannel>,
}

impl<L: Borrow<EventLog<TiaWrite>>> TiaRig<L> {
    /// A rig at power-on. Time zero is the first audio clock.
    #[must_use]
    pub const fn new(log: L, pal: bool) -> Self {
        Self {
            log,
            hz: ticks_per_second(pal),
            chip: Audio::COLD,
            mixer: TiaMixer::SILENT,
            cut: 0,
            next_clock: 0,
            solo: None,
        }
    }

    /// A rig whose time zero follows `lines` scanlines of silent boot, as the
    /// export driver does (see [`BOOT_LINES`]). The audio block runs through
    /// the lines, and the 48 kHz grid and strobe times start afterwards.
    #[must_use]
    pub fn with_boot(log: L, pal: bool, lines: u64) -> Self {
        let mut rig = Self::new(log, pal);
        rig.chip
            .run(lines * u64::from(top_tia::LINE_CLOCKS), None, |_, _| {});
        rig
    }

    /// Select one channel, or restore both with `None`. A soloed rig drops the
    /// volume of the other channel, so the nonlinear sum sees one stem.
    /// Set the selection before rendering.
    pub const fn solo(&mut self, channel: Option<TiaChannel>) {
        self.solo = channel;
    }

    /// Render to the exclusive cut.
    ///
    /// # Panics
    /// Panics if the cut runs backwards.
    pub fn render_until(&mut self, end: u64, emit: impl FnMut(u64, [i16; 2])) {
        self.replay_window(self.cut..end, emit);
    }

    /// Replay a half-open source interval at the current cut, retaining the
    /// chip and grid phases.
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
        let first = start.div_ceil(CLOCK_TICKS);
        let last = end.div_ceil(CLOCK_TICKS);
        let source_start = source.unwrap_or(0);
        let strobes = source.map_or(&[][..], |at| {
            // Strobes whose destination clock lies in `first..last`. A tick d
            // rounds to clock ceil(d / 45), which is at least `first` exactly
            // when d > (first - 1) * 45.
            let lo = (first * CLOCK_TICKS).saturating_sub(CLOCK_TICKS - 1);
            let hi = (last * CLOCK_TICKS).saturating_sub(CLOCK_TICKS - 1);
            let source_of = |destination: u64| {
                let value = i128::from(destination) - i128::from(start) + i128::from(at);
                u64::try_from(value.max(0)).unwrap_or(u64::MAX)
            };
            self.log.borrow().window(source_of(lo)..source_of(hi))
        });
        let ordered: Vec<(u64, TiaWrite)> = strobes
            .iter()
            .map(|event| {
                let value = i128::from(start) + i128::from(event.tick) - i128::from(source_start);
                let destination = u64::try_from(value.max(0)).unwrap_or(u64::MAX);
                (destination.div_ceil(CLOCK_TICKS), event.write)
            })
            .collect();
        for (clock, write) in ordered {
            let clock = clock.max(self.next_clock);
            self.run(self.next_clock, clock - self.next_clock, None, &mut emit);
            let value = self.filter(write);
            self.run(clock, 1, Some((write.register.address(), value)), &mut emit);
        }
        let stop = last.max(self.next_clock);
        self.run(self.next_clock, stop - self.next_clock, None, &mut emit);
        // A strobe delayed past the cut can leave the mixer ahead of it.
        let to = end.max(self.mixer.at());
        self.mixer.advance(to, self.hz, false, &mut emit);
        self.cut = end;
    }

    fn filter(&self, write: TiaWrite) -> u8 {
        match self.solo {
            Some(channel) if write.register.is_volume() && write.register.channel() != channel => 0,
            _ => write.value,
        }
    }

    /// Run `count` clocks from `first`, applying `write` on the first.
    fn run(
        &mut self,
        first: u64,
        count: u64,
        write: Option<(u8, u8)>,
        emit: &mut impl FnMut(u64, [i16; 2]),
    ) {
        if count == 0 {
            return;
        }
        let Self {
            chip, mixer, hz, ..
        } = self;
        chip.run(count, write, |offset, closure| {
            mixer.advance((first + offset) * CLOCK_TICKS, *hz, true, &mut *emit);
            mixer.set_level(closure.level);
        });
        self.next_clock = first + count;
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;
    use crate::TimedWrite;

    fn log(strobes: &[(u64, TiaRegister, u8)]) -> EventLog<TiaWrite> {
        EventLog::new(
            strobes
                .iter()
                .enumerate()
                .map(|(seq, &(tick, register, value))| TimedWrite {
                    tick,
                    seq: seq as u64,
                    write: TiaWrite { register, value },
                })
                .collect(),
        )
        .unwrap()
    }

    fn song() -> EventLog<TiaWrite> {
        let line = LINE_TICKS;
        log(&[
            (line * 3 + 12 * 45, TiaRegister::Audc0, 4),
            (line * 4 + 12 * 45, TiaRegister::Audf0, 3),
            (line * 5 + 12 * 45, TiaRegister::Audv0, 15),
            (line * 6 + 12 * 45, TiaRegister::Audc1, 12),
            (line * 7 + 12 * 45, TiaRegister::Audf1, 9),
            (line * 8 + 12 * 45, TiaRegister::Audv1, 12),
            (line * 300 + 12 * 45, TiaRegister::Audv0, 0),
        ])
    }

    fn render(log: &EventLog<TiaWrite>, cuts: &[u64]) -> Vec<(u64, [i16; 2])> {
        let mut rig = TiaRig::new(log, false);
        let mut frames = Vec::new();
        let mut last = 0;
        for &cut in cuts {
            rig.replay_window(last..cut, |i, f| frames.push((i, f)));
            last = cut;
        }
        frames
    }

    #[test]
    fn registers_follow_the_driver_order() {
        for (index, register) in TiaRegister::ALL.into_iter().enumerate() {
            assert_eq!(usize::from(register.index()), index);
            assert_eq!(register.address(), 0x15 + register.index());
            assert_eq!(TiaRegister::from_index(register.index()), Some(register));
        }
        assert_eq!(TiaRegister::from_index(6), None);
        assert_eq!(TiaRegister::Audf1.channel(), TiaChannel::Tia1);
        assert_eq!(TiaRegister::Audv0.channel(), TiaChannel::Tia0);
    }

    #[test]
    fn silence_without_writes() {
        let empty = EventLog::<TiaWrite>::default();
        let frames = render(&empty, &[4 * LINE_TICKS * 100]);
        assert!(frames.len() > 100);
        assert!(frames.iter().all(|&(_, frame)| frame == [0, 0]));
    }

    #[test]
    fn a_sounding_channel_is_audible_and_any_split_matches() {
        let log = song();
        let end = 400 * LINE_TICKS;
        let whole = render(&log, &[end]);
        assert!(whole.iter().any(|&(_, frame)| frame != [0, 0]));
        assert_eq!(
            whole.iter().enumerate().find(|(i, f)| f.0 != *i as u64),
            None
        );
        for cuts in [
            vec![1, end],
            vec![LINE_TICKS * 3 + 12 * 45, end],
            vec![LINE_TICKS * 3 + 12 * 45 + 1, LINE_TICKS * 5 + 540, end],
            vec![44, 45, 46, 3355, 3356, 100_000, 100_001, end],
        ] {
            assert_eq!(render(&log, &cuts), whole, "{cuts:?}");
        }
    }

    #[test]
    fn soloing_a_channel_silences_the_other() {
        let log = song();
        let end = 400 * LINE_TICKS;
        let mix = render(&log, &[end]);
        let mut frames = [Vec::new(), Vec::new()];
        for (index, channel) in [TiaChannel::Tia0, TiaChannel::Tia1].into_iter().enumerate() {
            let mut rig = TiaRig::new(&log, false);
            rig.solo(Some(channel));
            rig.replay_window(0..end, |i, f| frames[index].push((i, f)));
        }
        assert_ne!(frames[0], mix);
        assert_ne!(frames[1], mix);
        assert_ne!(frames[0], frames[1]);
        // The first channel stops at the last write, so the second stands alone
        // afterwards and the mix equals its stem.
        let tail = mix.len() - 100;
        assert_eq!(frames[1][tail..], mix[tail..]);
    }

    #[test]
    fn strobes_between_clocks_round_up_and_collisions_slip_one_clock() {
        // Ticks 225 and 226 round to clocks 5 and 6. In the second log ticks
        // 226 and 270 both round to clock 6, so the later strobe takes clock 7.
        let spread = log(&[(225, TiaRegister::Audv0, 15), (226, TiaRegister::Audc0, 4)]);
        let collide = log(&[(226, TiaRegister::Audv0, 15), (270, TiaRegister::Audc0, 4)]);
        let end = 60 * LINE_TICKS;
        for log in [&spread, &collide] {
            assert_eq!(render(log, &[end]), render(log, &[7, 226, 270, end]));
        }
    }

    #[test]
    fn replaying_a_loop_window_keeps_the_clock_phase() {
        let log = song();
        let line = LINE_TICKS;
        let mut rig = TiaRig::new(&log, false);
        let mut frames = Vec::new();
        rig.replay_window(0..10 * line, |i, f| frames.push((i, f)));
        rig.replay_window(3 * line..10 * line, |i, f| frames.push((i, f)));
        assert!(frames.windows(2).all(|pair| pair[1].0 == pair[0].0 + 1));
        rig.render_tail(2 * line, |i, f| frames.push((i, f)));
        assert!(frames.windows(2).all(|pair| pair[1].0 == pair[0].0 + 1));
    }
}
