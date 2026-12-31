// SPDX-License-Identifier: MPL-2.0
//! The host queue, and switches that share one input of it.
//!
//! `Coins`, `StartSelect` and some other inputs carry the level of several
//! switches. Two hosts of the same input, such as a pad and a coin button, must
//! not undo each other, also not in the changes that already wait. So a change
//! here speaks for some of the switches and keeps the others.
//!
//! All of it follows from the applied levels and the queue. Both are in a
//! savestate, so a loaded machine answers as the saved one did.

use super::{HOST_CAPACITY, HostChange, InputSource};
use crate::SubmitError;

pub(super) type Queue = [Option<HostChange>; HOST_CAPACITY];

/// Put `change` after the changes of the same time, and return its place.
pub(super) fn insert(queue: &mut Queue, change: HostChange) -> Result<usize, SubmitError> {
    if queue[HOST_CAPACITY - 1].is_some() {
        return Err(SubmitError::Full);
    }
    let index = queue.partition_point(|entry| entry.is_some_and(|prior| prior.at <= change.at));
    queue[index..].rotate_right(1);
    queue[index] = Some(change);
    Ok(index)
}

/// The level of `source` once the changes up to `at` are applied. `applied` is
/// its level now.
pub(super) fn level(queue: &Queue, source: InputSource, applied: u8, at: u64) -> u8 {
    queue
        .iter()
        .flatten()
        .take_while(|change| change.at <= at)
        .filter(|change| change.source == source)
        .fold(applied, |_, change| change.data)
}

/// From `change.at` on, the switches in `mask` stand as `change.data` says.
///
/// A switch that is closed and has its opening in the queue is under a
/// [`press`]: it stays closed until then and follows `change.data` after it.
///
/// Precondition: a host gives its samples of one input in time order. The queue
/// holds levels and not who set them, so a sample that comes after a later one
/// takes that one for the end of a press, or writes over it. The order of the
/// calls still decides the result, so a replay of the same calls agrees.
///
/// The queue may hold a part of the change when this fails.
pub(super) fn hold(
    queue: &mut Queue,
    applied: u8,
    change: HostChange,
    mask: u8,
) -> Result<(), SubmitError> {
    let HostChange { at, source, .. } = change;
    let closed = change.data & mask;
    let before = level(queue, source, applied, at);
    let opens_later = queue
        .iter()
        .flatten()
        .filter(|later| later.at > at && later.source == source)
        .fold(0, |opens, later| opens | !later.data);
    let mut pressed = mask & before & opens_later;
    let data = (before & !mask) | closed | pressed;
    let mut index = insert(queue, HostChange { data, ..change })? + 1;
    while let Some(mut later) = queue.get(index).copied().flatten() {
        if later.source == source {
            let opens = pressed & !later.data;
            pressed &= later.data;
            let free = mask & !pressed;
            later.data = (later.data & !free) | (closed & free & !opens);
            queue[index] = Some(later);
            // The press ends here. A switch that the host holds closes again at
            // the same time, so the end stays in the queue for the next change.
            let follows = queue[index + 1..]
                .iter()
                .flatten()
                .any(|next| next.at == later.at && next.source == source);
            if opens & closed != 0 && !follows {
                insert(queue, later)?;
            }
        }
        index += 1;
    }
    Ok(())
}

/// Whether one of `switches` is closed at `at` or was until then. A press at
/// that time would leave no gap to see.
pub(super) fn is_closed(queue: &Queue, applied: u8, change: HostChange) -> bool {
    [change.at.saturating_sub(1), change.at]
        .into_iter()
        .any(|at| level(queue, change.source, applied, at) & change.data != 0)
}

/// Close the switch `change.data` at `change.at` and open it at `release`. Any
/// other switch keeps its level at each time. The switch must be open.
/// The queue may hold a part of the change when this fails.
pub(super) fn press(
    queue: &mut Queue,
    applied: u8,
    change: HostChange,
    release: u64,
) -> Result<(), SubmitError> {
    let HostChange {
        at,
        source,
        data: switch,
    } = change;
    let held_after = level(queue, source, applied, release) & switch;
    let data = level(queue, source, applied, at) | switch;
    let index = insert(queue, HostChange { data, ..change })?;
    for later in queue[index + 1..].iter_mut().flatten() {
        if later.source == source && later.at <= release {
            later.data |= switch;
        }
    }
    let data = level(queue, source, applied, release) & !switch;
    let end = HostChange {
        at: release,
        source,
        data,
    };
    insert(queue, end)?;
    if held_after != 0 {
        let data = data | switch;
        insert(queue, HostChange { data, ..end })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const COINS: InputSource = InputSource::Coins;

    const fn change(at: u64, data: u8) -> HostChange {
        HostChange {
            at,
            source: COINS,
            data,
        }
    }

    /// The level at each time from 0, with everything that waits.
    fn levels(queue: &Queue, until: u64) -> alloc::vec::Vec<u8> {
        (0..until).map(|at| level(queue, COINS, 0, at)).collect()
    }

    #[test]
    fn presses_that_overlap_each_last_their_full_time() {
        // The same cut, one tick apart, and one that ends as the other starts.
        for (second, expected) in [
            (1, [0, 3, 3, 0, 0, 0, 0]),
            (2, [0, 1, 3, 2, 0, 0, 0]),
            (3, [0, 1, 1, 2, 2, 0, 0]),
        ] {
            let mut queue = [None; HOST_CAPACITY];
            press(&mut queue, 0, change(1, 1), 3).unwrap();
            assert!(!is_closed(&queue, 0, change(second, 2)));
            press(&mut queue, 0, change(second, 2), second + 2).unwrap();
            assert_eq!(levels(&queue, 7), expected, "{second}");
        }
    }

    #[test]
    fn a_switch_counts_as_closed_until_it_was_open_for_a_time() {
        let mut queue = [None; HOST_CAPACITY];
        press(&mut queue, 0, change(1, 1), 3).unwrap();
        let closed: alloc::vec::Vec<_> = (0..6)
            .map(|at| is_closed(&queue, 0, change(at, 1)))
            .collect();
        assert_eq!(closed, [false, true, true, true, false, false]);
        // The machine stands at 3 and did not apply the release yet.
        let end = queue[1].unwrap();
        let mut queue = [None; HOST_CAPACITY];
        insert(&mut queue, end).unwrap();
        assert!(is_closed(&queue, 1, change(3, 1)));
        assert!(!is_closed(&queue, 1, change(4, 1)));
    }

    #[test]
    fn a_hold_and_a_press_of_the_same_switch_keep_both() {
        let mut queue = [None; HOST_CAPACITY];
        press(&mut queue, 0, change(1, 2), 4).unwrap();
        // The host closes it under the press, twice, and one more switch.
        hold(&mut queue, 0, change(2, 3), 3).unwrap();
        hold(&mut queue, 0, change(2, 3), 3).unwrap();
        assert_eq!(levels(&queue, 6), [0, 2, 3, 3, 3, 3]);
        assert_eq!(queue.iter().flatten().count(), 5);
        // It lets go of both. The press still has its time.
        hold(&mut queue, 0, change(3, 0), 3).unwrap();
        assert_eq!(levels(&queue, 6), [0, 2, 3, 2, 0, 0]);
        // Another host is not in the mask and keeps its switch.
        hold(&mut queue, 0, change(3, 8), 8).unwrap();
        hold(&mut queue, 0, change(5, 0), 3).unwrap();
        assert_eq!(levels(&queue, 6), [0, 2, 3, 10, 8, 8]);
    }

    #[test]
    fn a_press_keeps_what_the_host_already_planned() {
        let mut queue = [None; HOST_CAPACITY];
        hold(&mut queue, 0, change(2, 1), 1).unwrap();
        press(&mut queue, 0, change(1, 1), 3).unwrap();
        assert_eq!(levels(&queue, 5), [0, 1, 1, 1, 1]);
        hold(&mut queue, 0, change(2, 0), 1).unwrap();
        assert_eq!(levels(&queue, 5), [0, 1, 1, 0, 0]);
    }
}
