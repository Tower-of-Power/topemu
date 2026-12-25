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
//!    A movie carries it in the boot record of its console, as
//!    [`ClockStart::to_boot`] writes it (ADR-0069 M1).
//! 5. A session that started with [`ClockSource::Fixed`] saves nothing of its
//!    clocks, so it needs no stamp.

use alloc::{string::String, vec::Vec};
use core::num::NonZeroU64;

use crate::{DevicePath, Time};
pub use top_time::civil::{Civil, CivilTime, ClockAct};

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

    /// The pairs of the boot record of a movie: [`BOOT_START`], then one
    /// [`BOOT_AWAY`] for each row of `away`, in its order, which
    /// [`Self::from_boot`] checks. A family adds them to its own.
    ///
    /// | Key | Value, big-endian |
    /// | --- | --- |
    /// | `clock.start` | source: `u8`, civil seconds: `u64` |
    /// | `clock.away.<role>` | seconds: `u64` |
    #[must_use]
    pub fn to_boot(&self) -> Vec<(String, Vec<u8>)> {
        let mut start = Vec::from([self.source as u8]);
        start.extend(self.now.seconds().to_be_bytes());
        let mut boot = Vec::from([(BOOT_START.into(), start)]);
        boot.extend(self.away.iter().map(|(role, seconds)| {
            let key = [BOOT_AWAY, role].concat();
            (key, seconds.to_be_bytes().into())
        }));
        boot
    }

    /// Reads the pairs of [`Self::to_boot`] out of a boot record and passes
    /// over the family's own. `None` if the console has no clock.
    ///
    /// # Errors
    /// Returns the first key that this record cannot hold there: an unknown or
    /// repeated one, one out of order, or one with a malformed value.
    pub fn from_boot(boot: &[(String, Vec<u8>)]) -> Result<Option<Self>, BadClockKey> {
        let mut start: Option<Self> = None;
        for (key, value) in boot.iter().filter(|(key, _)| key.starts_with(BOOT_CLOCK)) {
            let bad = || BadClockKey(key.clone());
            match &mut start {
                None if key == BOOT_START => {
                    let (source, now) = value.split_first().ok_or_else(bad)?;
                    let source = match source {
                        1 => ClockSource::Host,
                        2 => ClockSource::Fixed,
                        3 => ClockSource::Entered,
                        _ => return Err(bad()),
                    };
                    let now = <[u8; 8]>::try_from(now).ok().map(u64::from_be_bytes);
                    start = Some(Self {
                        source,
                        now: now.and_then(CivilTime::new).ok_or_else(bad)?,
                        away: Vec::new(),
                    });
                }
                Some(start) => {
                    let role = key.strip_prefix(BOOT_AWAY).ok_or_else(bad)?;
                    let seconds = <[u8; 8]>::try_from(value.as_slice()).map_err(|_| bad())?;
                    let sorted = start.away.last().is_none_or(|(last, _)| **last < *role);
                    if role.is_empty() || !sorted {
                        return Err(bad());
                    }
                    start.away.push((role.into(), u64::from_be_bytes(seconds)));
                }
                None => return Err(bad()),
            }
        }
        Ok(start)
    }
}

/// Every key of a boot record that belongs to the clock starts with this.
const BOOT_CLOCK: &str = "clock.";
/// The key of the source and the date of the start.
pub const BOOT_START: &str = "clock.start";
/// The key of the seconds that one clock was away, before its role.
pub const BOOT_AWAY: &str = "clock.away.";

/// The clock part of a boot record cannot hold this key where it stands.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BadClockKey(pub String);

/// Whether a boot key or an option says how a clock starts: `clock.*`, the
/// option row `<slug>.rtc`, its parts `<slug>.rtc_*` and the older
/// `neogeo_rtc`.
///
/// The digests of a seat leave these out (ADR-0069 M2). A state holds the
/// running clock, so it loads whatever the date of the start was. A movie still
/// compares them one by one.
#[must_use]
pub fn is_start_key(key: &str) -> bool {
    let option = key.rsplit_once('.').map(|(_, name)| name);
    key.starts_with(BOOT_CLOCK)
        || option.is_some_and(|name| name == "rtc" || name.starts_with("rtc_"))
        || key == "neogeo_rtc"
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

/// How one clock started. A session keeps it to tell the player.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClockOrigin {
    pub source: ClockSource,
    /// The seconds the clock was away. `None` if no save had it.
    pub away: Option<u64>,
    pub notice: Option<ClockNotice>,
}

impl ClockOrigin {
    /// The part of an answer of [`resolve`] for the clock of `role`.
    #[must_use]
    pub fn of(start: &ClockStart, notices: &[(String, ClockNotice)], role: &str) -> Self {
        Self {
            source: start.source,
            away: start.away(role),
            notice: notices
                .iter()
                .find(|(of, _)| of == role)
                .map(|(_, notice)| *notice),
        }
    }
}

/// One clock of a running machine, for the player.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClockReading {
    /// The path that a [`HostEventKind::Clock`](crate::HostEventKind::Clock)
    /// for this clock names.
    pub path: DevicePath,
    /// `None` if the start of the session named no clock.
    pub origin: Option<ClockOrigin>,
    pub value: ClockValue,
}

/// What a running clock shows. It also says what the player can do: only a
/// [`Self::Date`] can be set to one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClockValue {
    /// `None` if the registers hold no possible date, as in a clock that no
    /// game has set.
    Date(Option<CivilTime>),
    /// Seconds without a date.
    Counter(u64),
}

impl ClockValue {
    /// The date in the registers of a clock. `time` is the hour, the minute and
    /// the second.
    #[must_use]
    pub fn date(year: u16, month: u8, day: u8, time: [u8; 3]) -> Self {
        let [hour, minute, second] = time;
        Self::Date(CivilTime::from_civil(&Civil {
            year,
            month,
            day,
            weekday: 0,
            hour,
            minute,
            second,
        }))
    }
}

/// The year to show for a chip that keeps two digits and was sold before 2000:
/// 1990 to 2089. The chip itself knows no century.
#[must_use]
pub const fn full_year(two_digits: u8) -> u16 {
    let century = if two_digits < 90 { 2000 } else { 1900 };
    century + two_digits as u16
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
    use alloc::{borrow::ToOwned, vec};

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
    fn a_boot_record_gives_back_the_start() {
        let mut start = ClockStart {
            source: ClockSource::Host,
            now: CivilTime::new(0x0102_0304).unwrap(),
            away: vec![
                ("cartridge".into(), 90),
                ("memory-unit@0.1".into(), u64::MAX),
            ],
        };
        let clock = start.to_boot();
        assert_eq!(
            clock,
            [
                ("clock.start".into(), vec![1, 0, 0, 0, 0, 1, 2, 3, 4]),
                ("clock.away.cartridge".into(), vec![0, 0, 0, 0, 0, 0, 0, 90]),
                ("clock.away.memory-unit@0.1".into(), vec![0xff; 8]),
            ]
        );
        let mut boot = vec![("seed".into(), vec![7])];
        assert_eq!(ClockStart::from_boot(&boot), Ok(None));
        boot.extend(clock);
        boot.push(("straps".into(), vec![]));
        assert_eq!(ClockStart::from_boot(&boot), Ok(Some(start.clone())));
        for (source, number) in [(ClockSource::Fixed, 2), (ClockSource::Entered, 3)] {
            for now in [CivilTime::MIN, CivilTime::Y2000, CivilTime::MAX] {
                (start.source, start.now) = (source, now);
                let boot = start.to_boot();
                let bytes = [&[number][..], &now.seconds().to_be_bytes()].concat();
                assert_eq!(boot[0].1, bytes);
                assert_eq!(ClockStart::from_boot(&boot), Ok(Some(start.clone())));
            }
        }
    }

    #[test]
    fn a_damaged_boot_record_names_its_key() {
        let start = |bytes: &[u8]| ("clock.start".to_owned(), bytes.to_vec());
        let away = |role: &str, length| ([BOOT_AWAY, role].concat(), vec![0; length]);
        let good = [1, 0, 0, 0, 0, 0, 0, 0, 0];
        for boot in [
            vec![start(&[])],
            vec![start(&good[..8])],
            vec![start(&[0; 9])],
            vec![start(&[4, 0, 0, 0, 0, 0, 0, 0, 0])],
            vec![start(&[0xff; 9])],
            vec![start(&[1, 0xff, 0, 0, 0, 0, 0, 0, 0])],
            vec![start(&[&good[..], &[0]].concat())],
            vec![away("cartridge", 8)],
            vec![("clock.other".into(), vec![])],
            vec![start(&good), ("clock.".into(), vec![])],
            vec![start(&good), away("cartridge", 9)],
            vec![start(&good), start(&good)],
            vec![start(&good), away("cartridge", 7)],
            vec![start(&good), away("", 8)],
            vec![start(&good), away("a", 8), away("a", 8)],
            vec![start(&good), away("b", 8), away("a", 8)],
            vec![start(&good), ("clock.other".into(), vec![])],
        ] {
            let last = boot.last().unwrap().0.clone();
            assert_eq!(ClockStart::from_boot(&boot), Err(BadClockKey(last)));
        }
    }

    #[test]
    fn only_the_rows_of_a_start_are_start_keys() {
        for key in [
            "clock.start",
            "clock.away.console",
            "gba.rtc",
            "ngp.rtc",
            "ngp.rtc_seed",
            "neogeo_rtc",
        ] {
            assert!(is_start_key(key), "{key}");
        }
        // Whether a cartridge has a clock, and rates, make another machine.
        for key in [
            "gba.clock",
            "jag_clock_scale",
            "tdo_arm_clock",
            "seed",
            "rtc",
        ] {
            assert!(!is_start_key(key), "{key}");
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

    #[test]
    fn an_origin_is_the_answer_for_one_role() {
        let kept = [("a", Some(NOW - 5)), ("b", Some(NOW + 5)), ("c", None)];
        let (start, notices) = resolve(HOST, &kept).unwrap();
        let of = |role| {
            let origin = ClockOrigin::of(&start, &notices, role);
            assert_eq!(origin.source, ClockSource::Host);
            (origin.away, origin.notice)
        };
        assert_eq!(of("a"), (Some(5), None));
        assert_eq!(of("b"), (Some(0), Some(ClockNotice::HostWentBack)));
        assert_eq!(of("c"), (Some(0), Some(ClockNotice::NoStamp)));
        assert_eq!(of("d"), (None, None));
    }

    #[test]
    fn registers_without_a_possible_date_show_none() {
        assert_eq!(
            ClockValue::date(2000, 1, 1, [0; 3]),
            ClockValue::Date(Some(CivilTime::Y2000))
        );
        for (month, day, time) in [(0, 0, [0; 3]), (2, 30, [0; 3]), (1, 1, [24, 0, 0])] {
            assert_eq!(
                ClockValue::date(2000, month, day, time),
                ClockValue::Date(None)
            );
        }
        assert_eq!([0, 89, 90, 99].map(full_year), [2000, 2089, 1990, 1999]);
    }
}
