// SPDX-License-Identifier: MPL-2.0
//! Atari 2600 chip state for the debugger: the TIA's objects and collisions,
//! its two audio channels, and the RIOT (ADR-0020, M-A26 DBG-2).
//!
//! A snapshot copies the registers and counters as the chips hold them at the
//! current cut. Taking one reads nothing through the bus and clears no flag.
//! Registers keep the encoding the program wrote, so a value here can be
//! compared with the byte the program stored.

/// An object's position counter and the motion it still owes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct A2600Object {
    /// The position counter, 0..=159.
    pub counter: u8,
    /// A copy is being drawn, or its start was decoded and has not finished.
    pub drawing: bool,
    /// HMOVE motion for this object has not finished.
    pub moving: bool,
    /// The HM register's high nibble, bits 7:4 of the last write.
    pub motion: u8,
    /// Counter ticks until the counter reaches a count that starts a copy
    /// under the current NUSIZ. Zero means the next tick starts one.
    pub to_decode: u8,
}

impl A2600Object {
    /// The motion an HMOVE applies, in colour clocks. Positive moves the
    /// object left, negative right: the nibble read as a four-bit two's
    /// complement number, as the register's documentation lists it.
    #[must_use]
    pub fn motion_left(self) -> i8 {
        let nibble = i8::try_from(self.motion & 15).unwrap_or(0);
        if nibble >= 8 { nibble - 16 } else { nibble }
    }
}

/// A player: graphics, copies and size, and the serializer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct A2600Player {
    pub object: A2600Object,
    /// NUSIZ bits 2:0, selecting the copies and the size.
    pub pattern: u8,
    /// The size in effect, 1, 2 or 4 colour clocks per graphics bit.
    pub scale: u8,
    /// The serializer's next graphics bit, 0..=7, while a copy draws.
    pub bit: u8,
    /// `GRPx` as the player draws it when `VDELPx` is clear.
    pub graphics: u8,
    /// The delayed copy of the graphics, the one `VDELPx` selects.
    pub delayed_graphics: u8,
    /// `VDELPx`.
    pub delayed: bool,
    /// `REFPx`.
    pub reflect: bool,
}

impl A2600Player {
    /// The graphics the player draws now, after the VDEL choice.
    #[must_use]
    pub const fn drawn_graphics(self) -> u8 {
        if self.delayed {
            self.delayed_graphics
        } else {
            self.graphics
        }
    }

    /// How many copies NUSIZ draws and how far apart, as the register's
    /// documentation lists the patterns.
    #[must_use]
    pub const fn pattern_name(self) -> &'static str {
        match self.pattern & 7 {
            0 => "One copy",
            1 => "Two copies, close",
            2 => "Two copies, medium",
            3 => "Three copies, close",
            4 => "Two copies, wide",
            5 => "One copy, double size",
            6 => "Three copies, medium",
            _ => "One copy, quad size",
        }
    }
}

/// A missile.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct A2600Missile {
    pub object: A2600Object,
    /// The width in colour clocks, 1, 2, 4 or 8.
    pub width: u8,
    /// `ENAMx`.
    pub enabled: bool,
    /// `RESMPx`: the missile follows its player and does not draw.
    pub locked: bool,
}

/// The ball.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct A2600Ball {
    pub object: A2600Object,
    /// The width in colour clocks, 1, 2, 4 or 8.
    pub width: u8,
    /// ENABL.
    pub enabled: bool,
    /// The delayed copy of ENABL, the one VDELBL selects.
    pub delayed_enabled: bool,
    /// VDELBL.
    pub delayed: bool,
}

impl A2600Ball {
    /// Whether the ball draws now, after the VDEL choice.
    #[must_use]
    pub const fn drawn_enabled(self) -> bool {
        if self.delayed {
            self.delayed_enabled
        } else {
            self.enabled
        }
    }
}

/// A register write still in flight between the bus and its object.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct A2600Write {
    /// The write address, 0..=0x3f.
    pub register: u8,
    pub data: u8,
    /// Colour clocks until it takes effect, counted from one.
    pub clocks: u8,
}

/// One of the six sources the collision latches compare.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum A2600Source {
    Player0,
    Player1,
    Missile0,
    Missile1,
    Ball,
    Playfield,
}

impl A2600Source {
    pub const ALL: [Self; 6] = [
        Self::Player0,
        Self::Player1,
        Self::Missile0,
        Self::Missile1,
        Self::Ball,
        Self::Playfield,
    ];

    /// The short name the register documentation uses.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Player0 => "P0",
            Self::Player1 => "P1",
            Self::Missile0 => "M0",
            Self::Missile1 => "M1",
            Self::Ball => "BL",
            Self::Playfield => "PF",
        }
    }
}

/// The fifteen collision latches, as the eight registers CXM0P to CXPPMM
/// return them.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct A2600Collisions {
    /// Reads of $00 to $07, bits 7:6 only.
    pub registers: [u8; 8],
}

/// Each latch: the two sources, the register, and the bit in it.
const LATCHES: [(A2600Source, A2600Source, usize, u8); 15] = {
    use A2600Source::{Ball, Missile0, Missile1, Player0, Player1, Playfield};
    [
        (Missile0, Player1, 0, 0x80),
        (Missile0, Player0, 0, 0x40),
        (Missile1, Player0, 1, 0x80),
        (Missile1, Player1, 1, 0x40),
        (Player0, Playfield, 2, 0x80),
        (Player0, Ball, 2, 0x40),
        (Player1, Playfield, 3, 0x80),
        (Player1, Ball, 3, 0x40),
        (Missile0, Playfield, 4, 0x80),
        (Missile0, Ball, 4, 0x40),
        (Missile1, Playfield, 5, 0x80),
        (Missile1, Ball, 5, 0x40),
        (Ball, Playfield, 6, 0x80),
        (Player0, Player1, 7, 0x80),
        (Missile0, Missile1, 7, 0x40),
    ]
};

impl A2600Collisions {
    /// Whether the latch for the pair `a` and `b` is set. The order of the two
    /// does not matter. A source never collides with itself.
    #[must_use]
    pub fn hit(self, a: A2600Source, b: A2600Source) -> bool {
        LATCHES.iter().any(|&(x, y, register, bit)| {
            ((x == a && y == b) || (x == b && y == a)) && self.registers[register] & bit != 0
        })
    }

    /// How many of the fifteen latches are set.
    #[must_use]
    pub fn count(self) -> usize {
        LATCHES
            .iter()
            .filter(|&&(_, _, register, bit)| self.registers[register] & bit != 0)
            .count()
    }
}

/// The TIA's video, collision and motion state.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct A2600Tia {
    pub players: [A2600Player; 2],
    pub missiles: [A2600Missile; 2],
    pub ball: A2600Ball,
    /// NUSIZ0 and NUSIZ1 as written.
    pub nusiz: [u8; 2],
    /// COLUP0, COLUP1, COLUPF and COLUBK as written.
    pub colours: [u8; 4],
    /// CTRLPF as written.
    pub control: u8,
    /// PF0, PF1 and PF2 as written.
    pub playfield: [u8; 3],
    pub collisions: A2600Collisions,
    /// The number of motion compares an HMOVE in progress has made, 0..=16.
    pub hmove_step: u8,
    /// An HMOVE has been accepted since this line began.
    pub hmove_on_line: bool,
    /// Writes still in flight, oldest first.
    pub queued: [Option<A2600Write>; 2],
}

/// How an audio channel's waveform sounds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum A2600Waveform {
    /// The output holds one level and makes no tone.
    Constant,
    /// A regular division of the divider's rate. `shifts` is the number of
    /// output shifts in one cycle.
    Tone { shifts: u16 },
    /// A pseudo-random sequence that repeats every `shifts` output shifts,
    /// so it sounds as noise coloured by that period.
    Noise { shifts: u16 },
}

/// One audio channel's registers and shift sections.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct A2600Channel {
    /// `AUDCx`, the waveform.
    pub control: u8,
    /// `AUDFx`, the divider's terminal count.
    pub frequency: u8,
    /// `AUDVx`.
    pub volume: u8,
    /// The divider's count, 0..=31.
    pub divider: u8,
    /// The four-stage section. Bit 0 is the output.
    pub shift4: u8,
    /// The five-stage section.
    pub shift5: u8,
    /// The divider matched at its last phase, so the next output phase shifts.
    pub armed: bool,
    /// The output is high, so the channel presents its volume.
    pub output: bool,
}

impl A2600Channel {
    /// The waveform AUDC selects and the length of its repeat, derived from
    /// the gate and feedback of each setting. A nominal value, not a
    /// measurement of the sound.
    #[must_use]
    pub const fn waveform(self) -> A2600Waveform {
        match self.control & 15 {
            0 | 11 => A2600Waveform::Constant,
            4 | 5 => A2600Waveform::Tone { shifts: 2 },
            12 | 13 => A2600Waveform::Tone { shifts: 6 },
            6 | 10 => A2600Waveform::Tone { shifts: 31 },
            14 => A2600Waveform::Tone { shifts: 93 },
            1 => A2600Waveform::Noise { shifts: 15 },
            7 | 9 => A2600Waveform::Noise { shifts: 31 },
            15 => A2600Waveform::Noise { shifts: 93 },
            2 | 3 => A2600Waveform::Noise { shifts: 465 },
            _ => A2600Waveform::Noise { shifts: 511 },
        }
    }

    /// The pitch of the waveform's repeat in millihertz, given the rate of
    /// output shifts at AUDF zero ([`A2600Sound::shift_millihertz`]). A
    /// constant output has none.
    #[must_use]
    pub fn pitch_millihertz(self, shift_millihertz: u64) -> Option<u64> {
        let shifts = match self.waveform() {
            A2600Waveform::Constant => return None,
            A2600Waveform::Tone { shifts } | A2600Waveform::Noise { shifts } => shifts,
        };
        Some(shift_millihertz / ((u64::from(self.frequency) + 1) * u64::from(shifts)))
    }
}

/// Both audio channels and the averaging stage after them.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct A2600Sound {
    pub channels: [A2600Channel; 2],
    /// The next colour clock's phase in the 228-clock audio period.
    pub phase: u8,
    /// Each channel's truncated average amplitude at the last closure.
    pub stems: [u8; 2],
    /// Output shifts per second, times 1000, at AUDF zero: two per 228
    /// colour clocks of the console's standard.
    pub shift_millihertz: u64,
}

/// The console switches, as the pins carry them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one flag per physical switch"
)]
pub struct A2600Switches {
    /// Game Reset is held.
    pub reset: bool,
    /// Game Select is held.
    pub select: bool,
    /// The TV Type switch is at colour. Black and white when clear.
    pub colour: bool,
    /// The left difficulty switch is at A.
    pub left_a: bool,
    /// The right difficulty switch is at A.
    pub right_a: bool,
}

/// The RIOT: its timer, flags and ports, and the pins around them.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct A2600Riot {
    /// What INTIM reads.
    pub timer: u8,
    /// Cycles per count while the prescaler runs: 1, 8, 64 or 1024.
    pub interval: u16,
    /// Cycles until the prescaler's next count.
    pub remaining: u16,
    /// INSTAT bit 7: the timer has wrapped and counts every cycle.
    pub timer_flag: bool,
    /// INSTAT bit 6: PA7 made the selected edge.
    pub edge_flag: bool,
    /// The edge PA7 detects: rising when set, falling when clear.
    pub rising_edge: bool,
    /// The SWCHA output latch.
    pub swcha_latch: u8,
    /// SWACNT: a set bit makes the pin an output.
    pub swacnt: u8,
    /// SWCHA as a read returns it.
    pub swcha: u8,
    /// The SWCHB output latch.
    pub swchb_latch: u8,
    /// SWBCNT: a set bit makes the pin an output.
    pub swbcnt: u8,
    /// SWCHB as a read returns it.
    pub swchb: u8,
    /// The levels the controllers present on port A.
    pub controller_pins: u8,
    /// The console switch levels on port B.
    pub switch_pins: u8,
}

impl A2600Riot {
    /// The console switches the port B pins carry: reset and select read low
    /// when held, the TV type high for colour, the difficulties high for A.
    #[must_use]
    pub const fn switches(&self) -> A2600Switches {
        let pins = self.switch_pins;
        A2600Switches {
            reset: pins & 0x01 == 0,
            select: pins & 0x02 == 0,
            colour: pins & 0x08 != 0,
            left_a: pins & 0x40 != 0,
            right_a: pins & 0x80 != 0,
        }
    }
}

/// The chips of an Atari 2600 at the current cut.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct A2600Debug {
    pub tia: A2600Tia,
    pub sound: A2600Sound,
    pub riot: A2600Riot,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn motion_reads_the_nibble_as_two_complement() {
        let at = |motion| A2600Object {
            motion,
            ..A2600Object::default()
        };
        assert_eq!(at(0).motion_left(), 0);
        assert_eq!(at(7).motion_left(), 7);
        assert_eq!(at(8).motion_left(), -8);
        assert_eq!(at(15).motion_left(), -1);
    }

    #[test]
    fn every_latch_has_its_own_register_bit() {
        for (index, &(a, b, register, bit)) in LATCHES.iter().enumerate() {
            assert_ne!(a, b);
            for &(c, d, other, other_bit) in &LATCHES[index + 1..] {
                assert!(
                    (register, bit) != (other, other_bit),
                    "{a:?}-{b:?} shares a bit with {c:?}-{d:?}"
                );
                assert!(!((a == c && b == d) || (a == d && b == c)));
            }
        }
    }

    #[test]
    fn a_pair_is_found_in_either_order() {
        let mut collisions = A2600Collisions::default();
        collisions.registers[7] = 0x40;
        assert!(collisions.hit(A2600Source::Missile1, A2600Source::Missile0));
        assert!(!collisions.hit(A2600Source::Player0, A2600Source::Player1));
        assert_eq!(collisions.count(), 1);
        collisions.registers[6] = 0x80;
        assert!(collisions.hit(A2600Source::Playfield, A2600Source::Ball));
        assert_eq!(collisions.count(), 2);
    }

    #[test]
    fn a_tone_divides_the_shift_rate_by_its_count_and_period() {
        let channel = A2600Channel {
            control: 4,
            frequency: 15,
            ..A2600Channel::default()
        };
        assert_eq!(channel.pitch_millihertz(32_000_000), Some(1_000_000));
        let silent = A2600Channel {
            control: 0,
            ..channel
        };
        assert_eq!(silent.pitch_millihertz(32_000_000), None);
    }

    #[test]
    fn the_switch_pins_read_low_for_a_held_button() {
        let riot = A2600Riot {
            switch_pins: 0b1100_1000 | 0b10,
            ..A2600Riot::default()
        };
        let switches = riot.switches();
        assert!(switches.reset && !switches.select);
        assert!(switches.colour && switches.left_a && switches.right_a);
    }
}
