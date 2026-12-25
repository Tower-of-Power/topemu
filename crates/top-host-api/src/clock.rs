// SPDX-License-Identifier: MPL-2.0
//! Where the calendar of a session starts, and the stamp beside a saved clock
//! (ADR-0069 §3 and §5).
//!
//! # Rules
//!
//! 1. The frontend reads the host once per start, as a [`HostInstant`]. All
//!    clocks of the start use that instant.
//! 2. [`resolve`] is the only reader of a stamp. A machine takes a
//!    [`CivilTime`] and, for each saved clock, a number of seconds. It sees no
//!    stamp, no UTC value and no source.
//! 3. A start that comes from a record (playback, a netplay peer, a rebuilt
//!    bench) does not call [`resolve`]. It uses the [`ClockStart`] it was given.
//! 4. A unit that comes in while the machine runs calls [`resolve`] with its
//!    own row and takes the seconds from the answer.
//! 5. A session that started with [`ClockSource::Fixed`] saves nothing of its
//!    clocks, so it needs no stamp.

use alloc::{string::String, vec::Vec};
use core::num::NonZeroU64;

use crate::{DevicePath, Time};
pub use top_time::civil::{Civil, CivilTime};

/// One reading of the host, taken by the frontend.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HostInstant {
    /// Seconds since 1970-01-01 00:00:00 UTC.
    pub utc: u64,
    /// What the player's zone adds to UTC now, in seconds. 0 if unknown.
    pub offset_seconds: i32,
}

impl HostInstant {
    /// What the player's wall shows, held inside the range of [`CivilTime`].
    #[must_use]
    pub fn civil(self) -> CivilTime {
        let seconds = self.utc.saturating_add_signed(self.offset_seconds.into());
        CivilTime::new(seconds).unwrap_or(CivilTime::MAX)
    }
}

/// A change of a clock while the machine runs, as the player asked for it
/// (ADR-0069 A5). It is the payload of
/// [`HostEventKind::Clock`](crate::HostEventKind::Clock).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClockAct {
    /// Set the date. The other registers stay. A counter without a date
    /// refuses it.
    Set(CivilTime),
    /// Go on as if this many seconds had passed with the power off.
    Advance(u64),
}

/// Where the date of a start came from. The numbers are the movie's.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum ClockSource {
    /// The player's wall.
    Host = 1,
    /// A setting: the same date at each start.
    Fixed = 2,
    /// The player typed this date for this one start.
    Entered = 3,
}

/// What the player or a program asks for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClockChoice {
    Host(HostInstant),
    Fixed(CivilTime),
    Entered(CivilTime),
}

/// The start record of a session. It is an input and enters no identity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClockStart {
    pub source: ClockSource,
    /// Tick 0 is the beginning of this second.
    pub now: CivilTime,
    /// One row for each clock that had saved data: the role of its medium
    /// (ADR-0070 M1) and the seconds it was away. Sorted by role, no role
    /// twice.
    pub away: Vec<(String, u64)>,
}

impl ClockStart {
    /// The seconds away of one clock. `None` if it had no saved data.
    #[must_use]
    pub fn away(&self, role: &str) -> Option<u64> {
        let row = self
            .away
            .binary_search_by(|(name, _)| name.as_str().cmp(role));
        row.ok().map(|row| self.away[row].1)
    }
}

/// One clock of a system, as its runtime family file declares it. The desktop
/// draws the option for the start and the commands from it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClockDecl {
    /// The console, for a clock in the console or its cartridge. A device's own
    /// path otherwise.
    pub path: DevicePath,
    /// The key of the medium that the clock's data belongs to (ADR-0070).
    pub role: &'static str,
    pub kind: ClockKind,
}

/// What a clock counts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClockKind {
    /// A date. `fixed` is where [`ClockChoice::Fixed`] starts it.
    Date { fixed: CivilTime },
    /// Seconds without a date, so nobody can set it to one.
    Counter,
}

/// Something to tell the player about one clock.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClockNotice {
    /// The saved clock is from later than the host's time. It keeps its value.
    HostWentBack,
    /// The save does not say when it was written. The clock keeps its value.
    NoStamp,
}

/// Two saved clocks have this role.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoleTwice(pub String);

/// Makes the start record. `kept` has one row for each clock with saved data:
/// the role of its medium and its stamp, if the save has one.
///
/// # Errors
/// Returns the role that `kept` holds twice.
pub fn resolve(
    choice: ClockChoice,
    kept: &[(&str, Option<u64>)],
) -> Result<(ClockStart, Vec<(String, ClockNotice)>), RoleTwice> {
    let mut kept = kept.to_vec();
    kept.sort_unstable();
    if let Some(pair) = kept.windows(2).find(|pair| pair[0].0 == pair[1].0) {
        return Err(RoleTwice(pair[0].0.into()));
    }
    let (source, now, host) = match choice {
        ClockChoice::Host(host) => (ClockSource::Host, host.civil(), Some(host.utc)),
        ClockChoice::Fixed(date) => (ClockSource::Fixed, date, None),
        ClockChoice::Entered(date) => (ClockSource::Entered, date, None),
    };
    let mut notices = Vec::new();
    let mut away = Vec::with_capacity(kept.len());
    for (role, stamp) in kept {
        let (seconds, notice) = match (host, stamp) {
            // The date is replaced, so the time away says nothing.
            (None, _) => (0, None),
            (Some(_), None) => (0, Some(ClockNotice::NoStamp)),
            (Some(utc), Some(stamp)) => match utc.checked_sub(stamp) {
                Some(seconds) => (seconds, None),
                None => (0, Some(ClockNotice::HostWentBack)),
            },
        };
        away.push((role.into(), seconds));
        notices.extend(notice.map(|notice| (role.into(), notice)));
    }
    Ok((ClockStart { source, now, away }, notices))
}

/// A host time and a cut at which the clock of the guest and that of the host
/// are taken to run side by side. It gives the stamp of a save.
///
/// A session keeps one for each clock that it saves.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClockBase {
    utc: u64,
    cut: Time,
    date_writes: u64,
}

impl ClockBase {
    /// Sets the base: at the start, when a unit comes in, when a state of
    /// another session is loaded, and after the player set the clock.
    ///
    /// `date_writes` is the chip's count of guest writes that load its time or
    /// date counters.
    #[must_use]
    pub const fn new(utc: u64, cut: Time, date_writes: u64) -> Self {
        Self {
            utc,
            cut,
            date_writes,
        }
    }

    /// Sets the base again if the guest wrote the date, or if the machine went
    /// back to before the base. Call it at a cut after each run and after each
    /// load of a state of this session. A state of another session takes
    /// [`Self::new`] instead. Returns whether the base moved.
    pub fn follow(&mut self, utc: u64, cut: Time, date_writes: u64) -> bool {
        let moved = date_writes != self.date_writes
            || cut.domain != self.cut.domain
            || cut.edge < self.cut.edge;
        if moved {
            *self = Self::new(utc, cut, date_writes);
        }
        moved
    }

    /// The host time to write beside the clock data of `cut`, in UTC seconds:
    /// the time of the base plus the emulated seconds since, and never later
    /// than `utc`, the host's time now.
    ///
    /// So a session that was paused is made up for at the next start, and one
    /// that ran fast leaves no stamp in the future.
    #[must_use]
    pub fn stamp(&self, utc: u64, cut: Time, ticks_per_second: NonZeroU64) -> u64 {
        debug_assert_eq!(cut.domain, self.cut.domain);
        let ran = cut.edge.saturating_sub(self.cut.edge) / ticks_per_second;
        utc.min(self.utc.saturating_add(ran))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    const NOW: u64 = 1_709_296_496;
    const HOST: ClockChoice = ClockChoice::Host(HostInstant {
        utc: NOW,
        offset_seconds: 0,
    });
    const RATE: NonZeroU64 = NonZeroU64::new(1000).unwrap();

    const fn at(seconds: u64) -> Time {
        Time {
            domain: crate::DomainId::Gba,
            edge: seconds * RATE.get(),
        }
    }

    #[test]
    fn a_new_clock_starts_at_the_players_wall() {
        for (offset_seconds, hour) in [(0, 12), (9 * 3600, 21), (-8 * 3600, 4)] {
            let host = HostInstant {
                utc: NOW,
                offset_seconds,
            };
            let (start, notices) = resolve(ClockChoice::Host(host), &[]).unwrap();
            assert_eq!(start.source, ClockSource::Host);
            assert_eq!(start.now.civil().hour, hour);
            assert_eq!(start.away, []);
            assert_eq!(notices, []);
        }
    }

    #[test]
    fn the_wall_stays_inside_the_range() {
        let wall = |utc, offset_seconds| {
            HostInstant {
                utc,
                offset_seconds,
            }
            .civil()
        };
        assert_eq!(wall(10, -3600), CivilTime::MIN);
        assert_eq!(wall(u64::MAX, 3600), CivilTime::MAX);
        assert_eq!(wall(CivilTime::MAX.seconds(), 1), CivilTime::MAX);
    }

    #[test]
    fn a_kept_clock_was_away_by_utc_in_every_zone() {
        for offset_seconds in [0, 9 * 3600, -8 * 3600] {
            let host = HostInstant {
                utc: NOW,
                offset_seconds,
            };
            let kept = [("cartridge", Some(NOW - 90))];
            let (start, notices) = resolve(ClockChoice::Host(host), &kept).unwrap();
            assert_eq!(start.away("cartridge"), Some(90));
            assert_eq!(notices, []);
        }
    }

    #[test]
    fn a_later_or_missing_stamp_gives_no_time_away_and_a_notice() {
        let kept = [("same", Some(NOW)), ("late", Some(NOW + 1)), ("bare", None)];
        let (start, notices) = resolve(HOST, &kept).unwrap();
        assert_eq!(
            start.away,
            [("bare".into(), 0), ("late".into(), 0), ("same".into(), 0)]
        );
        assert_eq!(
            notices,
            [
                ("bare".into(), ClockNotice::NoStamp),
                ("late".into(), ClockNotice::HostWentBack),
            ]
        );
    }

    #[test]
    fn a_chosen_date_sets_the_time_away_aside() {
        let date = CivilTime::Y2000;
        let kept = [("b", Some(NOW + 5)), ("a", None), ("c", Some(1))];
        for (choice, source) in [
            (ClockChoice::Fixed(date), ClockSource::Fixed),
            (ClockChoice::Entered(date), ClockSource::Entered),
        ] {
            let (start, notices) = resolve(choice, &kept).unwrap();
            let expected = ClockStart {
                source,
                now: date,
                away: vec![("a".into(), 0), ("b".into(), 0), ("c".into(), 0)],
            };
            assert_eq!(start, expected);
            assert_eq!(notices, []);
        }
    }

    #[test]
    fn rows_are_sorted_by_role_and_a_role_twice_is_refused() {
        let kept = [
            ("memory-unit@1", Some(NOW - 3)),
            ("console", Some(NOW - 1)),
            ("memory-unit@0.1", Some(NOW - 2)),
        ];
        let (start, _) = resolve(HOST, &kept).unwrap();
        assert_eq!(
            start.away,
            [
                ("console".into(), 1),
                ("memory-unit@0.1".into(), 2),
                ("memory-unit@1".into(), 3),
            ]
        );
        assert_eq!(start.away("memory-unit@1"), Some(3));
        assert_eq!(start.away("memory-unit@2"), None);

        let twice = [("a", Some(1)), ("b", None), ("a", None)];
        for choice in [HOST, ClockChoice::Fixed(CivilTime::Y2000)] {
            assert_eq!(resolve(choice, &twice), Err(RoleTwice("a".into())));
        }
    }

    #[test]
    fn a_pause_is_made_up_for_at_the_next_start() {
        let base = ClockBase::new(NOW, at(0), 0);
        // Ten minutes of play and two hours of pause.
        let closed = NOW + 600 + 7200;
        let stamp = base.stamp(closed, at(600), RATE);
        assert_eq!(stamp, NOW + 600);
        let host = HostInstant {
            utc: closed + 50,
            offset_seconds: 0,
        };
        let (start, _) = resolve(ClockChoice::Host(host), &[("rtc", Some(stamp))]).unwrap();
        // The guest's clock moved 600 s while the host's moved 7850 s.
        assert_eq!(start.away("rtc"), Some(7250));
    }

    #[test]
    fn fast_forward_leaves_no_stamp_in_the_future() {
        let base = ClockBase::new(NOW, at(0), 0);
        assert_eq!(base.stamp(NOW + 60, at(600), RATE), NOW + 60);
        // The host's clock was turned back during the session.
        assert_eq!(base.stamp(NOW - 60, at(600), RATE), NOW - 60);
    }

    #[test]
    fn only_whole_seconds_since_the_base_count() {
        let start = Time { edge: 1, ..at(0) };
        let base = ClockBase::new(NOW, start, 0);
        assert_eq!(base.stamp(NOW + 99, at(1), RATE), NOW);
        let second = Time {
            edge: 1001,
            ..start
        };
        assert_eq!(base.stamp(NOW + 99, second, RATE), NOW + 1);
    }

    #[test]
    fn a_rewind_gives_back_the_seconds_it_took() {
        let mut base = ClockBase::new(NOW, at(0), 0);
        assert!(!base.follow(NOW + 600, at(600), 0));
        // Back by 100 s at once, then 10 s of play.
        assert!(!base.follow(NOW + 600, at(500), 0));
        assert!(!base.follow(NOW + 610, at(510), 0));
        assert_eq!(base.stamp(NOW + 610, at(510), RATE), NOW + 510);
    }

    #[test]
    fn a_guest_write_of_the_date_ends_the_making_up() {
        let mut base = ClockBase::new(NOW, at(0), 7);
        // Two hours of pause, then the player sets the right time in the game.
        assert!(base.follow(NOW + 7210, at(10), 8));
        assert_eq!(base.stamp(NOW + 7215, at(15), RATE), NOW + 7215);
        assert!(!base.follow(NOW + 7220, at(20), 8));
        // A rewind to before that write, seen by the counter.
        assert!(base.follow(NOW + 7230, at(5), 7));
        // One seen by the cut alone.
        let mut base = ClockBase::new(NOW, at(10), 8);
        assert!(base.follow(NOW + 9, at(6), 8));
        assert_eq!(base, ClockBase::new(NOW + 9, at(6), 8));
        // A cut of another clock domain cannot be compared.
        let other = Time {
            domain: crate::DomainId::SnesMaster,
            ..at(20)
        };
        assert!(base.follow(NOW + 30, other, 8));
    }
}
