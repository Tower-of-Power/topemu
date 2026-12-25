// SPDX-License-Identifier: MPL-2.0
//! The host's reading of the time, as the start of a session's clocks takes
//! it (ADR-0069).
use std::io;

use top_content::Family;
use top_host_api::clock::{Civil, CivilTime, ClockChoice, HostInstant};
use top_platform_sdl::LocalClock;
use top_runtime::{config::Config, family};

/// The host's time now. A launch reads it once, for all of its clocks.
///
/// # Errors
/// Returns the platform error if the local clock cannot be read.
pub(crate) fn host_now() -> io::Result<HostInstant> {
    Ok(instant(&top_platform_sdl::local_clock()?))
}

/// The date where the option under `name` keeps the clock of a family, for the
/// game `key`. `None` for the host's time.
pub(crate) fn fixed(config: &Config, key: &str, name: &str, family: Family) -> Option<CivilTime> {
    let game = config.game_options.get(key).and_then(|game| game.get(name));
    let chosen = game.or_else(|| config.options.get(name))?;
    (chosen == "fixed")
        .then(|| family::fixed_clock(family))
        .flatten()
}

/// Where a clock starts. The host is read only if there is no fixed date.
///
/// # Errors
/// As [`host_now`].
pub(crate) fn start(fixed: Option<CivilTime>) -> io::Result<ClockChoice> {
    fixed.map_or_else(
        || host_now().map(ClockChoice::Host),
        |date| Ok(ClockChoice::Fixed(date)),
    )
}

/// As [`start`], for several consoles that take the same time of the host.
pub(crate) fn start_at(fixed: Option<CivilTime>, now: HostInstant) -> ClockChoice {
    fixed.map_or(ClockChoice::Host(now), ClockChoice::Fixed)
}

fn instant(clock: &LocalClock) -> HostInstant {
    let wall = u16::try_from(clock.year).ok().and_then(|year| {
        CivilTime::from_civil(&Civil {
            year,
            month: clock.month,
            day: clock.day,
            weekday: clock.weekday,
            hour: clock.hour,
            minute: clock.minute,
            second: clock.second,
        })
    });
    let offset = wall.and_then(|wall| {
        let ahead = i128::from(wall.seconds()) - i128::from(clock.unix_seconds);
        i32::try_from(ahead).ok()
    });
    HostInstant {
        utc: clock.unix_seconds,
        offset_seconds: offset.unwrap_or(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fixed_clock_is_the_choice_of_the_game_and_then_of_all_games() {
        let mut config = Config::default();
        let read = |config: &Config| fixed(config, "game", "gb.rtc", Family::GameBoy);
        assert_eq!(read(&config), None);
        config.options.insert("gb.rtc".into(), "fixed".into());
        assert_eq!(read(&config), Some(CivilTime::Y2000));
        let game = config.game_options.entry("game".into()).or_default();
        game.insert("gb.rtc".into(), "host".into());
        assert_eq!(read(&config), None);
    }

    #[test]
    fn the_wall_ahead_of_utc_is_the_offset_of_the_zone() {
        // 2024-03-01 12:34:56 on the wall, after a leap day.
        let wall = 1_709_296_496_u64;
        for offset_seconds in [-8 * 3600, 0, 5 * 3600 + 1800] {
            let clock = LocalClock {
                unix_seconds: wall.wrapping_add_signed(-i64::from(offset_seconds)),
                year: 2024,
                month: 3,
                day: 1,
                hour: 12,
                minute: 34,
                second: 56,
                weekday: 5,
            };
            let now = instant(&clock);
            assert_eq!(now.offset_seconds, offset_seconds);
            assert_eq!(now.civil().seconds(), wall);
        }
    }
}
