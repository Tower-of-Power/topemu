// SPDX-License-Identifier: MPL-2.0
//! Times of the drive mechanism (quirk 71). This is the only place with the
//! constants of a seek and a spin-up, so that a measured set can replace them:
//! all are `single-source (Geartowns)`, fitted to one console, and U-4708.
//!
//! The disc turns under the pickup at a constant linear speed. The radius of a
//! frame gives the time of a turn and the tracks that a seek crosses. After a
//! seek the drive waits until the frame comes round.

use super::{FIRST_FRAME, FRAMES};
use crate::clock::MICROSECOND;
use crate::enhance::CdSpeed;

/// Speed of the disc surface, 1.218 m/s, in nanometres per microsecond.
const SPEED: u64 = 1218;
/// Radius of the first sector and distance of two tracks, in nanometres.
const FIRST_RADIUS: u64 = 25_000_000;
const PITCH: u64 = 1600;
/// The ratio pi, right to seven digits.
const PI: (u64, u64) = (355, 113);

/// A seek over less than two tracks takes a fixed time. Any other takes a base
/// and a part that grows with the square root of the tracks. In microseconds.
const NEAR_TRACKS: u64 = 2;
const NEAR_SEEK: u64 = 25_000;
const SEEK_BASE: u64 = 38_000;
const SEEK_ROOT: u64 = 7050;
/// Shortest time from a command to its first sector, and from the end of the
/// seek to it, before the wait for the frame.
const ACCESS_TIME: u64 = 96_000 * MICROSECOND;
const SETTLE_TIME: u64 = 53_000 * MICROSECOND;

/// Time in which a disc that stands gets ready, for a read or a seek, for a
/// play and for the table of contents.
pub(super) const SPIN_UP_TIME: u64 = 1_900_000 * MICROSECOND;
pub(super) const PLAY_SPIN_UP_TIME: u64 = 2_200_000 * MICROSECOND;
pub(super) const ENTRY_SPIN_UP_TIME: u64 = 2_890_000 * MICROSECOND;

/// The longest time that [`first_sector`] adds.
pub(super) const LONGEST_ACCESS: u64 = PLAY_SPIN_UP_TIME + turn(FRAMES);
const _: () = assert!(seek(0, FRAMES) + SETTLE_TIME < PLAY_SPIN_UP_TIME);

/// Radius of a frame in nanometres. Each frame covers the same area.
const fn radius(frame: u32) -> u64 {
    const AREA: u64 = SPEED * 1_000_000 * PITCH / 75 * PI.1 / PI.0;
    let sector = frame.saturating_sub(FIRST_FRAME) as u64;
    (FIRST_RADIUS * FIRST_RADIUS + AREA * sector).isqrt()
}

/// Time of one turn of the disc at a frame.
pub(super) const fn turn(frame: u32) -> u64 {
    radius(frame) * 2 * PI.0 * MICROSECOND / (PI.1 * SPEED)
}

/// Time of one turn of the disc scaled by `speed`.
pub(super) const fn turn_for(frame: u32, speed: CdSpeed) -> u64 {
    speed.scale(turn(frame))
}

/// Time to move the pickup.
pub(super) const fn seek(from: u32, to: u32) -> u64 {
    let distance = radius(from).abs_diff(radius(to));
    let micros = if distance < NEAR_TRACKS * PITCH {
        NEAR_SEEK
    } else {
        SEEK_BASE + (SEEK_ROOT * SEEK_ROOT * distance / PITCH).isqrt()
    };
    micros * MICROSECOND
}

/// Time to move the pickup scaled by `speed`.
pub(super) const fn seek_for(from: u32, to: u32, speed: CdSpeed) -> u64 {
    speed.scale(seek(from, to))
}

/// The first time from `earliest` on when the pickup has read `frame`, on a
/// disc where it had read another frame at a known time.
#[cfg(test)]
pub(super) fn pass(known: (u32, u64), frame: u32, earliest: u64) -> u64 {
    pass_for(known, frame, earliest, CdSpeed::X1)
}

/// The first time from `earliest` on when the pickup has read `frame`, on a
/// disc where it had read another frame at a known time, at `speed`.
pub(super) fn pass_for((known, at): (u32, u64), frame: u32, earliest: u64, speed: CdSpeed) -> u64 {
    let frames = i128::from(frame) - i128::from(known);
    let time = i128::from(at) + frames * i128::from(speed.sector_time());
    let wait = (time - i128::from(earliest)).rem_euclid(i128::from(turn_for(frame, speed)));
    earliest.saturating_add(wait.unsigned_abs() as u64)
}

/// When the pickup, which is at the frame `from` at the time `now`, has read
/// `frame`. It moves while a disc that stands gets ready.
pub(super) fn first_sector_for(
    known: (u32, u64),
    from: u32,
    frame: u32,
    now: u64,
    spin_up: u64,
    speed: CdSpeed,
) -> u64 {
    let access =
        (seek_for(from, frame, speed) + speed.scale(SETTLE_TIME)).max(speed.scale(ACCESS_TIME));
    pass_for(known, frame, now.saturating_add(access.max(spin_up)), speed)
}
