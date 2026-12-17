// SPDX-License-Identifier: MPL-2.0
//! Object-clock sequencers. See the crate spec §§4–6 for age and phase conventions.

use super::view::{BallView, MissileView, ObjectView, PlayerView};
use top_state::Pod;

const IDLE: u8 = 255;

fn decode(c: u8, pattern: u8) -> bool {
    match c {
        156 => true,
        12 => matches!(pattern, 1 | 3),
        28 => matches!(pattern, 2 | 3 | 6),
        60 => matches!(pattern, 4 | 6),
        _ => false,
    }
}

/// Ticks before `c` reaches a count that starts a draw for this pattern.
fn decode_distance(c: u8, pattern: u8) -> u8 {
    let ahead = |count: u8| {
        if count >= c {
            count - c
        } else {
            count + (160 - c)
        }
    };
    let mut nearest = ahead(156);
    if matches!(pattern, 1 | 3) {
        nearest = nearest.min(ahead(12));
    }
    if matches!(pattern, 2 | 3 | 6) {
        nearest = nearest.min(ahead(28));
    }
    if matches!(pattern, 4 | 6) {
        nearest = nearest.min(ahead(60));
    }
    nearest
}

fn scale(pattern: u8) -> u8 {
    match pattern {
        5 => 2,
        7 => 4,
        _ => 1,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(super) struct Object {
    #[id(1)]
    pub c: u8,
    #[id(2)]
    age: u8,
    #[id(3)]
    pub moving: bool,
    #[id(4)]
    pub stop: u8,
}

impl Object {
    const COLD: Self = Self {
        c: 0,
        age: IDLE,
        moving: false,
        stop: 0,
    };

    fn advance(&mut self) {
        self.c = if self.c == 159 { 0 } else { self.c + 1 };
    }

    /// The debugger's copy. `to_decode` is the distance to the next count
    /// that starts a copy under the owner's pattern.
    fn view(self, to_decode: u8) -> ObjectView {
        ObjectView {
            counter: self.c,
            drawing: self.age != IDLE,
            moving: self.moving,
            motion: (self.stop ^ 8) & 15,
            to_decode,
        }
    }

    fn valid(self) -> bool {
        self.c < 160 && self.stop < 16
    }

    fn idle(self) -> bool {
        self.age == IDLE && !self.moving
    }

    /// Advance an idle counter by `n` ticks that decode nothing.
    fn skip(&mut self, n: u16) {
        let c = u16::from(self.c) + n;
        debug_assert!(c < 320, "a skip wraps the counter at most once");
        self.c = u8::try_from(if c >= 160 { c - 160 } else { c }).unwrap_or(0);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(super) struct Player {
    #[id(1)]
    pub obj: Object,
    #[id(2)]
    origin: u8,
    #[id(3)]
    pub pattern: u8,
    #[id(4)]
    scale: u8,
    #[id(5)]
    delay: Option<u8>,
    #[id(6)]
    bit: u8,
    #[id(7)]
    pub live: u8,
    #[id(8)]
    pub old: u8,
    #[id(9)]
    pub delayed: bool,
    #[id(10)]
    pub reflect: bool,
}

impl Player {
    pub const COLD: Self = Self {
        obj: Object::COLD,
        origin: 0,
        pattern: 0,
        scale: 1,
        delay: None,
        bit: 0,
        live: 0,
        old: 0,
        delayed: false,
        reflect: false,
    };

    pub fn valid(self) -> bool {
        self.obj.valid()
            && self.origin < 160
            && matches!(self.scale, 1 | 2 | 4)
            && self.bit < 8
            && self.pattern < 8
            && self.delay.is_none_or(|v| v <= 4)
            && (self.obj.age == IDLE || self.obj.age < 96)
    }

    fn start(&mut self, c: u8) {
        self.origin = c;
        self.obj.age = 0;
        self.bit = 0;
    }

    pub fn reset(&mut self, c: u8) {
        self.obj.c = c;
        if self.obj.age < 4 {
            self.obj.age = c - 157;
        }
    }

    pub fn resize(&mut self, pattern: u8, blank: bool) {
        let a = self.obj.age;
        let old = self.scale;
        let new = scale(pattern);
        let b = u8::from(blank);
        self.pattern = pattern;
        if a == IDLE {
            let prev = if self.obj.c == 0 { 159 } else { self.obj.c - 1 };
            if decode(prev, pattern) {
                self.start(prev);
            }
        } else if a < 2 && !decode(self.origin, pattern) {
            self.obj.age = IDLE;
        }
        // Keep the serializer bit, even when the new divider has a different phase.
        self.delay = match (old, new) {
            _ if a == IDLE || old == new || a < 3 + b => None,
            (1, _) => Some(u8::from(!blank || a < 5)),
            (_, 1) if a < 5 + b => {
                self.obj.age -= 1;
                None
            }
            (_, 1) => Some(1 - b),
            _ if a < 6 || (blank && (a - 6) % old == 0) => None,
            _ => Some(old - (a - 6) % old),
        };
        if self.delay.is_none() {
            self.scale = new;
        }
    }

    fn first(self) -> u8 {
        if self.scale == 1 { 5 } else { 6 }
    }

    /// No draw is live or moving.
    pub fn idle(self) -> bool {
        self.obj.idle()
    }

    /// Ticks that cannot start a draw.
    pub fn distance(self) -> u8 {
        decode_distance(self.obj.c, self.pattern)
    }

    /// The debugger's copy of the player.
    pub fn view(self) -> PlayerView {
        PlayerView {
            object: self.obj.view(self.distance()),
            pattern: self.pattern,
            scale: self.scale,
            bit: self.bit,
            graphics: self.live,
            delayed_graphics: self.old,
            delayed: self.delayed,
            reflect: self.reflect,
        }
    }

    pub fn skip(&mut self, n: u16) {
        self.obj.skip(n);
    }

    /// Tick `n` ordinary clocks and return the pre-tick pixels, bit k for
    /// clock k. Idle stretches that decode nothing are skipped whole.
    pub fn run(&mut self, n: u16) -> u64 {
        let mut mask = 0;
        let mut k = 0;
        while k < n {
            if self.obj.idle() {
                let ticks = u16::from(decode_distance(self.obj.c, self.pattern)).min(n - k);
                self.obj.skip(ticks);
                k += ticks;
                if k == n {
                    break;
                }
            }
            mask |= u64::from(self.pixel()) << k;
            self.tick();
            k += 1;
        }
        mask
    }

    pub fn pixel(self) -> bool {
        let age = self.obj.age;
        if age == IDLE || age < self.first() {
            return false;
        }
        let data = if self.delayed { self.old } else { self.live };
        let index = if self.reflect { self.bit } else { 7 - self.bit };
        data & (1 << index) != 0
    }

    pub fn tick(&mut self) {
        if decode(self.obj.c, self.pattern) {
            self.start(self.obj.c);
        } else if self.obj.age != IDLE {
            self.obj.age += 1;
            let a = self.obj.age;
            let first = self.first();
            // Each increment reaching the old scale’s start age or later counts, even between bit changes.
            if a >= first {
                if a > first && (a - first) & (self.scale - 1) == 0 {
                    self.bit += 1;
                    if self.bit == 8 {
                        self.obj.age = IDLE;
                        self.bit = 0;
                    }
                }
                if let Some(n) = self.delay {
                    if n == 0 || self.obj.age == IDLE {
                        self.scale = scale(self.pattern);
                        self.delay = None;
                    } else {
                        self.delay = Some(n - 1);
                    }
                }
            }
        }
        self.obj.advance();
    }

    pub fn track(self, missile: &mut Pulse) {
        if missile.lock && self.obj.age != IDLE && self.origin == 156 && self.bit == 4 {
            let offset = match self.scale {
                1 => 5,
                2 => 8,
                _ => 12,
            };
            missile.obj.c = if self.obj.c >= offset {
                self.obj.c - offset
            } else {
                self.obj.c + 160 - offset
            };
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent data, delay and lock latches"
)]
pub(super) struct Pulse {
    #[id(1)]
    pub obj: Object,
    #[id(2)]
    pub width: u8,
    #[id(3)]
    pub live: bool,
    #[id(4)]
    pub old: bool,
    #[id(5)]
    pub delayed: bool,
    #[id(6)]
    pub lock: bool,
    #[id(7)]
    phase: u8,
    #[id(8)]
    pub sampled: u8,
}

impl Pulse {
    pub const COLD: Self = Self {
        obj: Object::COLD,
        width: 1,
        live: false,
        old: false,
        delayed: false,
        lock: false,
        phase: 0,
        sampled: 0,
    };

    pub fn valid(self) -> bool {
        self.obj.valid()
            && matches!(self.width, 1 | 2 | 4 | 8)
            && (self.obj.age == IDLE || self.obj.age < 12)
            && self.phase < 4
            && self.sampled < 160
    }

    pub fn reset(&mut self, c: u8, blank: bool, ball: bool) {
        self.obj.c = c;
        let k = c - 157;
        let age = self.obj.age;
        self.obj.age = match (age, self.width) {
            _ if ball || age < 4 => k,
            (IDLE, _) => IDLE,
            (_, 8) => 4 + ((age - 4) & 4) + k,
            (_, 4) => 4 + k,
            _ if blank => IDLE,
            (4, 2) => 5,
            _ => age,
        };
    }

    pub fn resize(&mut self, width: u8) {
        self.width = width;
        if self.obj.age >= 4 + width {
            self.obj.age = IDLE;
        }
    }

    fn width(self) -> u8 {
        match (self.obj.moving, self.phase) {
            (true, 2) => 0,
            (true, 3) => self.width.max(2),
            _ => self.width,
        }
    }

    /// No draw is live or moving.
    pub fn idle(self) -> bool {
        self.obj.idle()
    }

    /// Ticks that cannot start a draw. `pattern` is the player's NUSIZ
    /// pattern, or 0 for the ball.
    pub fn distance(self, pattern: u8) -> u8 {
        decode_distance(self.obj.c, pattern)
    }

    /// The debugger's copy of a missile whose player has `pattern`.
    pub fn view_missile(self, pattern: u8) -> MissileView {
        MissileView {
            object: self.obj.view(self.distance(pattern)),
            width: self.width,
            enabled: self.live,
            locked: self.lock,
        }
    }

    /// The debugger's copy of the ball.
    pub fn view_ball(self) -> BallView {
        BallView {
            object: self.obj.view(self.distance(0)),
            width: self.width,
            enabled: self.live,
            delayed_enabled: self.old,
            delayed: self.delayed,
        }
    }

    pub fn skip(&mut self, n: u16) {
        self.obj.skip(n);
    }

    /// Tick `n` ordinary clocks from beam position `h` and return the
    /// pre-tick pixels, bit k for clock k.
    pub fn run(&mut self, pattern: u8, ball: bool, n: u16, h: u16) -> u64 {
        let mut mask = 0;
        let mut k = 0;
        while k < n {
            if self.obj.idle() {
                let ticks = u16::from(decode_distance(self.obj.c, pattern)).min(n - k);
                self.obj.skip(ticks);
                k += ticks;
                if k == n {
                    break;
                }
            }
            mask |= u64::from(self.pixel()) << k;
            self.tick(pattern, ball, true, h + k);
            k += 1;
        }
        mask
    }

    pub fn pixel(self) -> bool {
        let enabled = if self.delayed { self.old } else { self.live };
        enabled && !self.lock && self.obj.age >= 4 && self.obj.age < 4 + self.width()
    }

    pub fn tick(&mut self, pattern: u8, ball: bool, ordinary: bool, h: u16) {
        if !self.lock && decode(self.obj.c, pattern) {
            self.obj.age = 0;
            self.phase = 0;
            if ball && self.obj.moving {
                self.phase = self.obj.c.wrapping_sub(self.sampled) & 3;
                if self.phase == 3 && self.width <= 2 {
                    self.obj.age = 1;
                }
            }
        } else if self.obj.age != IDLE {
            self.obj.age += 1;
            if !ball && ordinary && self.obj.moving && self.obj.age == 3 {
                self.phase = ((h + 1) & 3) as u8;
                if self.phase == 3 && self.width <= 2 {
                    self.obj.age += 1;
                }
            }
            if self.obj.age >= 4 + self.width() {
                self.obj.age = IDLE;
            }
        }
        self.obj.advance();
    }
}

#[test]
fn a2600_player_origin_must_be_a_counter_phase() {
    let mut player = Player::COLD;
    player.origin = 159;
    assert!(player.valid());
    player.origin = 160;
    assert!(!player.valid());
}
