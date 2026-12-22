// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 controller levels and their movie event encoding (ADR-0036 §6).

use crate::{HostEvent, HostEventKind, Time};

/// Key bit positions in keypad row order. Start, Pause and Reset occupy
/// the fourth column of the first three rows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Key {
    One = 0,
    Two = 1,
    Three = 2,
    Start = 3,
    Four = 4,
    Five = 5,
    Six = 6,
    Pause = 7,
    Seven = 8,
    Eight = 9,
    Nine = 10,
    Reset = 11,
    Star = 12,
    Zero = 13,
    Hash = 14,
}

impl Key {
    #[must_use]
    pub const fn mask(self) -> u16 {
        1 << (self as u8)
    }
}

/// Complete guest levels for one CX52 controller. Relative CX53 motion
/// uses the existing [`crate::HostEventKind::Trackball`] event.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ControllerInput {
    /// Zero-based physical jack, in the range 0–3.
    pub port: u8,
    /// Absolute X and Y, lower toward left and up.
    pub axes: [u8; 2],
    /// One level per [`Key`], with bit 15 reserved.
    pub keys: u16,
    pub lower_fire: bool,
    pub upper_fire: bool,
}

/// The guest position for one axis of a digital joystick, as the Masterplay
/// profile takes it: an end, or the centre when neither or both are held.
#[must_use]
pub const fn digital_axis(low: bool, high: bool) -> u8 {
    match (low, high) {
        (true, false) => 0,
        (false, true) => 255,
        _ => 128,
    }
}

/// The two-controller holder used with dual-stick titles. It is two CX52s
/// side by side with no electronics of its own, so two host sticks become the
/// levels of jacks 1 and 2, in that order. Each keeps its own keys and fire
/// buttons; the given `port` numbers are replaced.
#[must_use]
pub const fn dual_holder(
    mut first: ControllerInput,
    mut second: ControllerInput,
) -> [ControllerInput; 2] {
    first.port = 0;
    second.port = 1;
    [first, second]
}

/// The guest device on one jack. The codes are those of the board's
/// `Device` and are part of the movie format.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Profile {
    Disconnected = 0,
    #[default]
    Cx52 = 1,
    Trackball = 2,
    Wico = 3,
    Masterplay = 4,
}

impl Profile {
    const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Disconnected),
            1 => Some(Self::Cx52),
            2 => Some(Self::Trackball),
            3 => Some(Self::Wico),
            4 => Some(Self::Masterplay),
            _ => None,
        }
    }
}

/// The movie record of the devices on the four jacks. They are fixed at cold
/// entry, so the record leads the movie's events.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MovieProfiles(pub [Profile; 4]);

impl MovieProfiles {
    /// The size of a [`MovieInput`] record: a zero tick, tag 2, the codes of
    /// jacks 1 to 4 and two zero bytes.
    #[must_use]
    pub const fn encode(self) -> [u8; 15] {
        let [a, b, c, d] = self.0;
        [
            0, 0, 0, 0, 0, 0, 0, 0, 2, a as u8, b as u8, c as u8, d as u8, 0, 0,
        ]
    }

    /// Rejects other tags, unassigned codes and reserved bytes.
    #[must_use]
    pub const fn decode(bytes: [u8; 15]) -> Option<Self> {
        let [0, 0, 0, 0, 0, 0, 0, 0, 2, a, b, c, d, 0, 0] = bytes else {
            return None;
        };
        let (Some(a), Some(b), Some(c), Some(d)) = (
            Profile::from_code(a),
            Profile::from_code(b),
            Profile::from_code(c),
            Profile::from_code(d),
        ) else {
            return None;
        };
        Some(Self([a, b, c, d]))
    }
}

/// Timestamped accepted CX52 event. The timestamp is in local NTSC ticks,
/// and therefore the domain is implicit in this family-specific format.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MovieInput {
    pub tick: u64,
    pub input: ControllerInput,
}

impl MovieInput {
    /// Fixed record: little-endian tick, tag 1, jack, X, Y, little-endian
    /// keypad bits, then fire levels (bit 0 lower and bit 1 upper).
    #[must_use]
    pub const fn encode(self) -> [u8; 15] {
        let [t0, t1, t2, t3, t4, t5, t6, t7] = self.tick.to_le_bytes();
        let [x, y] = self.input.axes;
        let [keys_lo, keys_hi] = self.input.keys.to_le_bytes();
        let fire = self.input.lower_fire as u8 | ((self.input.upper_fire as u8) << 1);
        [
            t0,
            t1,
            t2,
            t3,
            t4,
            t5,
            t6,
            t7,
            1,
            self.input.port,
            x,
            y,
            keys_lo,
            keys_hi,
            fire,
        ]
    }

    /// Rejects unassigned tags, jacks and reserved bits.
    #[must_use]
    pub const fn decode(bytes: [u8; 15]) -> Option<Self> {
        let [
            t0,
            t1,
            t2,
            t3,
            t4,
            t5,
            t6,
            t7,
            tag,
            port,
            x,
            y,
            keys_lo,
            keys_hi,
            fire,
        ] = bytes;
        if tag != 1 || port > 3 || keys_hi & 0x80 != 0 || fire & !3 != 0 {
            return None;
        }
        Some(Self {
            tick: u64::from_le_bytes([t0, t1, t2, t3, t4, t5, t6, t7]),
            input: ControllerInput {
                port,
                axes: [x, y],
                keys: u16::from_le_bytes([keys_lo, keys_hi]),
                lower_fire: fire & 1 != 0,
                upper_fire: fire & 2 != 0,
            },
        })
    }

    #[must_use]
    pub const fn host_event(self) -> HostEvent {
        HostEvent {
            at: Some(Time::md(self.tick)),
            kind: HostEventKind::Atari5200(self.input),
        }
    }
}

/// Timestamped CX53 motion. Tag 2 appends to the CX52 record format.
/// A zero delta releases the held report. Fire and keypad levels use tag 1.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MovieTrackball {
    pub tick: u64,
    pub port: u8,
    pub delta: [i16; 2],
}

impl MovieTrackball {
    #[must_use]
    pub const fn encode(self) -> [u8; 15] {
        let [t0, t1, t2, t3, t4, t5, t6, t7] = self.tick.to_le_bytes();
        let [x0, x1] = self.delta[0].to_le_bytes();
        let [y0, y1] = self.delta[1].to_le_bytes();
        [
            t0, t1, t2, t3, t4, t5, t6, t7, 2, self.port, x0, x1, y0, y1, 0,
        ]
    }

    #[must_use]
    pub const fn decode(bytes: [u8; 15]) -> Option<Self> {
        let [
            t0,
            t1,
            t2,
            t3,
            t4,
            t5,
            t6,
            t7,
            tag,
            port,
            x0,
            x1,
            y0,
            y1,
            flags,
        ] = bytes;
        if tag != 2 || port > 3 || flags != 0 {
            return None;
        }
        Some(Self {
            tick: u64::from_le_bytes([t0, t1, t2, t3, t4, t5, t6, t7]),
            port,
            delta: [i16::from_le_bytes([x0, x1]), i16::from_le_bytes([y0, y1])],
        })
    }

    /// Build a host report with fire released. Native movie replay takes
    /// fire levels from the paired [`MovieInput`] record.
    #[must_use]
    pub const fn host_event(self) -> HostEvent {
        HostEvent {
            at: Some(Time::md(self.tick)),
            kind: HostEventKind::Trackball {
                port: self.port as u32,
                input: crate::TrackballInput {
                    delta: self.delta,
                    buttons: 0,
                },
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movie_records_the_jack_profiles() {
        let profiles = MovieProfiles([
            Profile::Masterplay,
            Profile::Wico,
            Profile::Trackball,
            Profile::Disconnected,
        ]);
        let bytes = [0, 0, 0, 0, 0, 0, 0, 0, 2, 4, 3, 2, 0, 0, 0];
        assert_eq!(profiles.encode(), bytes);
        assert_eq!(MovieProfiles::decode(bytes), Some(profiles));
        assert_eq!(MovieInput::decode(bytes), None);
        for (index, invalid) in [(0, 1), (8, 1), (9, 5), (13, 1)] {
            let mut malformed = bytes;
            malformed[index] = invalid;
            assert_eq!(MovieProfiles::decode(malformed), None);
        }
    }

    #[test]
    fn two_host_sticks_become_jacks_one_and_two() {
        let pad = |x, lower_fire| ControllerInput {
            port: 3,
            axes: [x, digital_axis(false, false)],
            keys: 0,
            lower_fire,
            upper_fire: false,
        };
        let [first, second] = dual_holder(pad(digital_axis(true, false), true), pad(200, false));
        assert_eq!(
            (first.port, first.axes, first.lower_fire),
            (0, [0, 128], true)
        );
        assert_eq!(
            (second.port, second.axes, second.lower_fire),
            (1, [200, 128], false)
        );
        assert_eq!(digital_axis(false, true), 255);
        assert_eq!(digital_axis(true, true), 128);
    }

    #[test]
    fn cx52_movie_record_preserves_all_levels() {
        let event = MovieInput {
            tick: 0x0102_0304_0506_0708,
            input: ControllerInput {
                port: 3,
                axes: [0, 255],
                keys: Key::Start.mask() | Key::Hash.mask(),
                lower_fire: false,
                upper_fire: true,
            },
        };
        let bytes = [8, 7, 6, 5, 4, 3, 2, 1, 1, 3, 0, 255, 8, 64, 2];
        assert_eq!(event.encode(), bytes);
        assert_eq!(MovieInput::decode(bytes), Some(event));
        assert_eq!(event.host_event().at, Some(Time::md(event.tick)));
        for (index, invalid) in [(8, 0), (9, 4), (13, 128), (14, 4)] {
            let mut malformed = bytes;
            malformed[index] = invalid;
            assert_eq!(MovieInput::decode(malformed), None);
        }
    }
}
