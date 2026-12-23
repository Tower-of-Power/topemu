// SPDX-License-Identifier: MPL-2.0
//! PlayStation timers: three 16-bit counters.
//!
//! # Used in
//!
//! - Every console model, inside the CPU package.
//!
//! # Overview
//!
//! Each timer counts up from a selectable clock, compares against a target
//! and can raise an interrupt at the target, at `0xffff`, or both. Timers 0
//! and 1 can also be gated or reset by horizontal and vertical blanking
//! \[1] (`doc (psx-spx)`).
//!
//! | Timer | Clock sources | Blanking signal | Interrupt |
//! |---:|---|---|---:|
//! | 0 | system clock, dot clock | horizontal | 4 |
//! | 1 | system clock, horizontal blanking | vertical | 5 |
//! | 2 | system clock, system clock ÷ 8 | none | 6 |
//!
//! # Register / port map
//!
//! Offsets from `0x1f80_1100`; timer `n` uses `0x10 × n`.
//!
//! | Offset | Register |
//! |---|---|
//! | `0x10n + 0` | counter, 16 bits |
//! | `0x10n + 4` | mode |
//! | `0x10n + 8` | target, 16 bits |
//!
//! Mode:
//!
//! | Bits | Field |
//! |---|---|
//! | 0 | sync enable |
//! | 2..1 | sync mode (quirk 2) |
//! | 3 | counter returns to zero after the target (otherwise after `0xffff`) |
//! | 4 | interrupt at the target |
//! | 5 | interrupt at `0xffff` |
//! | 6 | 0 = one interrupt, 1 = repeat |
//! | 7 | 0 = pulse bit 10, 1 = toggle bit 10 |
//! | 9..8 | clock source (quirk 1) |
//! | 10 | interrupt request, 0 = requested; read only |
//! | 11 | target reached; cleared by reading; read only |
//! | 12 | `0xffff` reached; cleared by reading; read only |
//!
//! # Behaviour and quirks
//!
//! 1. Clock source field: timer 0 uses the dot clock for values 1 and 3;
//!    timer 1 uses horizontal blanking for 1 and 3; timer 2 uses the system
//!    clock ÷ 8 for 2 and 3. Every other value is the system clock \[1].
//! 2. Sync modes of timers 0 and 1, against their blanking signal: 0 pause
//!    during blanking; 1 reset to zero at blanking; 2 reset at blanking and
//!    pause outside it; 3 pause until blanking occurs once, then run
//!    freely. Timer 2: modes 0 and 3 stop the counter, modes 1 and 2 run
//!    freely \[1].
//! 3. Writing the mode register clears the counter, sets bit 10 and allows
//!    a one-shot interrupt to fire again \[1].
//! 4. In one-shot mode the counter keeps running; only further interrupts
//!    are suppressed until the next mode write. With both conditions
//!    enabled, whichever comes first uses up the one shot \[1].
//! 5. In toggle mode bit 10 flips at every interrupt condition, and the
//!    interrupt request rises when it flips to zero. In pulse mode bit 10
//!    drops for a few clocks at each condition \[1]. [`Timer`] reports the
//!    pulse as one interrupt edge and leaves the bit set (U-4586).
//! 6. Several edges are not settled (U-4586): for how long the counter
//!    shows the target value before it returns to zero, whether a mode
//!    write clears bits 11 and 12, the length of the pulse, and whether
//!    sync mode 3 changes the mode register when it releases the counter.
//!    The choices made here are named at the code that makes them.
//!
//! # Known unknowns
//!
//! - U-4586: timer edge cases.
//!
//! # References
//!
//! 1. `psx-spx`, "Timers", <https://psx-spx.consoledev.net/timers/>.
//!    Community specification.

use top_state::pod_struct;

/// Mode bit 0: sync enable.
pub const MODE_SYNC_ENABLE: u16 = 1;
/// Mode bit 3: return to zero after the target.
pub const MODE_RESET_AT_TARGET: u16 = 1 << 3;
/// Mode bit 4: interrupt at the target.
pub const MODE_IRQ_TARGET: u16 = 1 << 4;
/// Mode bit 5: interrupt at `0xffff`.
pub const MODE_IRQ_OVERFLOW: u16 = 1 << 5;
/// Mode bit 6: repeat the interrupt.
pub const MODE_IRQ_REPEAT: u16 = 1 << 6;
/// Mode bit 7: toggle bit 10 instead of pulsing it.
pub const MODE_IRQ_TOGGLE: u16 = 1 << 7;
/// Mode bit 10: set when no interrupt is requested.
pub const MODE_NO_REQUEST: u16 = 1 << 10;
/// Mode bit 11: target reached.
pub const MODE_REACHED_TARGET: u16 = 1 << 11;
/// Mode bit 12: `0xffff` reached.
pub const MODE_REACHED_OVERFLOW: u16 = 1 << 12;
/// The mode bits software can write.
pub const MODE_WRITE_MASK: u16 = 0x03ff;

/// One of the three timers; the discriminant is its number.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Which {
    Timer0 = 0,
    Timer1 = 1,
    Timer2 = 2,
}

impl Which {
    /// The three timers in number order.
    pub const ALL: [Self; 3] = [Self::Timer0, Self::Timer1, Self::Timer2];
}

/// What a timer counts (quirk 1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClockSource {
    System,
    Dot,
    HBlank,
    SystemDiv8,
}

/// The clock source a mode value selects for a timer (quirk 1).
#[must_use]
pub const fn clock_source(which: Which, mode: u16) -> ClockSource {
    let field = (mode >> 8) & 3;
    match which {
        Which::Timer0 if field & 1 != 0 => ClockSource::Dot,
        Which::Timer1 if field & 1 != 0 => ClockSource::HBlank,
        Which::Timer2 if field & 2 != 0 => ClockSource::SystemDiv8,
        _ => ClockSource::System,
    }
}

/// How blanking affects a timer (quirk 2).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Gate {
    FreeRun,
    PauseInBlank,
    ResetAtBlank,
    ResetAtBlankPauseOutside,
    PauseUntilBlank,
    Stopped,
}

/// The gating a mode value selects for a timer (quirk 2).
#[must_use]
pub const fn gate(which: Which, mode: u16) -> Gate {
    if mode & MODE_SYNC_ENABLE == 0 {
        return Gate::FreeRun;
    }
    let field = (mode >> 1) & 3;
    match which {
        Which::Timer2 => {
            if field == 0 || field == 3 {
                Gate::Stopped
            } else {
                Gate::FreeRun
            }
        }
        Which::Timer0 | Which::Timer1 => match field {
            0 => Gate::PauseInBlank,
            1 => Gate::ResetAtBlank,
            2 => Gate::ResetAtBlankPauseOutside,
            _ => Gate::PauseUntilBlank,
        },
    }
}

/// What happened while a timer advanced.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Hits {
    /// Times the counter reached the target.
    pub target: u32,
    /// Times the counter reached `0xffff`.
    pub overflow: u32,
    /// Rising edges of the timer's interrupt request.
    pub irq_edges: u32,
}

/// One timer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Timer {
    counter: u16,
    mode: u16,
    target: u16,
    /// A one-shot interrupt has been used up (quirk 4).
    fired: bool,
    /// The gate holds the counter (quirk 2).
    paused: bool,
}

pod_struct!(Timer {
    1 => counter: u16,
    2 => mode: u16 => 0..0x2000,
    3 => target: u16,
    4 => fired: bool,
    5 => paused: bool,
});

impl Default for Timer {
    fn default() -> Self {
        Self::new()
    }
}

/// Ticks until a counter next equals its target, at least one. `reset`
/// is mode bit 3.
const fn ticks_to_target(counter: u16, target: u16, reset: bool) -> u32 {
    if reset && counter == target {
        // The next tick returns to zero, then the counter climbs again.
        1 + target as u32
    } else {
        match target.wrapping_sub(counter) {
            0 => 0x1_0000,
            distance => distance as u32,
        }
    }
}

impl Timer {
    /// A timer with zero counter and target, free running, no request.
    /// The power-on state is not documented; this is the state after a
    /// mode write of zero.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            counter: 0,
            mode: MODE_NO_REQUEST,
            target: 0,
            fired: false,
            paused: false,
        }
    }

    /// The counter.
    #[must_use]
    pub const fn counter(&self) -> u16 {
        self.counter
    }

    /// The target.
    #[must_use]
    pub const fn target(&self) -> u16 {
        self.target
    }

    /// The mode register without the read side effect.
    #[must_use]
    pub const fn mode(&self) -> u16 {
        self.mode
    }

    /// Whether the gate holds the counter.
    #[must_use]
    pub const fn paused(&self) -> bool {
        self.paused
    }

    /// Reads the mode register and clears the two "reached" bits.
    pub fn read_mode(&mut self) -> u16 {
        let value = self.mode;
        self.mode &= !(MODE_REACHED_TARGET | MODE_REACHED_OVERFLOW);
        value
    }

    /// Writes the counter.
    pub fn write_counter(&mut self, value: u16) {
        self.counter = value;
    }

    /// Writes the target.
    pub fn write_target(&mut self, value: u16) {
        self.target = value;
    }

    /// Writes the mode register (quirk 3). `in_blank` is the current level
    /// of the timer's blanking signal. The two "reached" bits are kept: a
    /// choice, see quirk 6.
    pub fn write_mode(&mut self, which: Which, value: u16, in_blank: bool) {
        let reached = self.mode & (MODE_REACHED_TARGET | MODE_REACHED_OVERFLOW);
        self.mode = (value & MODE_WRITE_MASK) | MODE_NO_REQUEST | reached;
        self.counter = 0;
        self.fired = false;
        self.paused = match gate(which, self.mode) {
            Gate::FreeRun | Gate::ResetAtBlank => false,
            Gate::PauseInBlank => in_blank,
            Gate::ResetAtBlankPauseOutside => !in_blank,
            Gate::PauseUntilBlank | Gate::Stopped => true,
        };
    }

    /// Reports an edge of the timer's blanking signal (quirk 2). Timer 2
    /// has none and ignores the call.
    pub fn blank(&mut self, which: Which, entering: bool) {
        match gate(which, self.mode) {
            Gate::FreeRun | Gate::Stopped => {}
            Gate::PauseInBlank => self.paused = entering,
            Gate::ResetAtBlank => {
                if entering {
                    self.counter = 0;
                }
            }
            Gate::ResetAtBlankPauseOutside => {
                if entering {
                    self.counter = 0;
                }
                self.paused = !entering;
            }
            Gate::PauseUntilBlank => {
                // The counter is released and stays released until the next
                // mode write. The mode register is left unchanged: a
                // choice, see quirk 6.
                if entering {
                    self.paused = false;
                }
            }
        }
    }

    /// Records one interrupt condition (quirks 4 and 5).
    fn event(&mut self, target: bool, overflow: bool, hits: &mut Hits) {
        let mut wanted = false;
        if target {
            self.mode |= MODE_REACHED_TARGET;
            hits.target += 1;
            wanted |= self.mode & MODE_IRQ_TARGET != 0;
        }
        if overflow {
            self.mode |= MODE_REACHED_OVERFLOW;
            hits.overflow += 1;
            wanted |= self.mode & MODE_IRQ_OVERFLOW != 0;
        }
        if !wanted || (self.fired && self.mode & MODE_IRQ_REPEAT == 0) {
            return;
        }
        self.fired = true;
        if self.mode & MODE_IRQ_TOGGLE == 0 {
            hits.irq_edges += 1;
        } else {
            self.mode ^= MODE_NO_REQUEST;
            if self.mode & MODE_NO_REQUEST == 0 {
                hits.irq_edges += 1;
            }
        }
    }

    /// Advances the counter by `ticks` ticks of its clock source. Does
    /// nothing while the gate holds the counter.
    ///
    /// The counter shows the target for one tick and is zero on the next
    /// when bit 3 is set: a choice, see quirk 6. With a target of zero and
    /// bit 3 set the counter stays at zero and reaches its target on every
    /// tick.
    pub fn step(&mut self, ticks: u32) -> Hits {
        let mut hits = Hits::default();
        if self.paused {
            return hits;
        }
        let reset = self.mode & MODE_RESET_AT_TARGET != 0;
        let mut left = ticks;
        while left > 0 {
            let to_target = ticks_to_target(self.counter, self.target, reset);
            let chunk = to_target.min(left);
            // Ticks that add one, after an optional first tick that
            // returns the counter to zero.
            let mut plain = chunk;
            let mut start = self.counter;
            if reset && start == self.target {
                start = 0;
                plain -= 1;
            }
            let to_overflow = match 0xffff_u16.wrapping_sub(start) {
                0 => 0x1_0000,
                distance => u32::from(distance),
            };
            let overflow = to_overflow <= plain;
            self.counter = start.wrapping_add(plain as u16);
            let target = chunk == to_target;
            // A target of 0xffff makes both conditions fall on one tick.
            let both = target && self.target == 0xffff;
            if overflow && !both {
                self.event(false, true, &mut hits);
            }
            if target {
                self.event(true, both, &mut hits);
            }
            left -= chunk;
        }
        hits
    }
}

/// The three timers.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Timers {
    timers: [Timer; 3],
}

pod_struct!(Timers {
    1 => timers: [Timer; 3],
});

impl Timers {
    /// Three timers in their initial state.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            timers: [Timer::new(); 3],
        }
    }

    /// One timer.
    #[must_use]
    pub const fn timer(&self, which: Which) -> &Timer {
        &self.timers[which as usize]
    }

    /// One timer, for stepping and blanking edges.
    pub fn timer_mut(&mut self, which: Which) -> &mut Timer {
        &mut self.timers[which as usize]
    }

    /// The clock source of a timer.
    #[must_use]
    pub const fn clock_source(&self, which: Which) -> ClockSource {
        clock_source(which, self.timers[which as usize].mode)
    }

    /// Reads the word at a byte offset from `0x1f80_1100`. Reading a mode
    /// register clears its "reached" bits. `None` means the offset holds no
    /// register.
    pub fn read(&mut self, offset: u32) -> Option<u32> {
        let index = usize::try_from(offset >> 4).ok()?;
        let timer = self.timers.get_mut(index)?;
        match offset & 0xc {
            0x0 => Some(u32::from(timer.counter)),
            0x4 => Some(u32::from(timer.read_mode())),
            0x8 => Some(u32::from(timer.target)),
            _ => None,
        }
    }

    /// Writes the word at a byte offset from `0x1f80_1100`; the upper 16
    /// bits are dropped. `hblank` and `vblank` are the current blanking
    /// levels. Returns `false` when the offset holds no register.
    pub fn write(&mut self, offset: u32, value: u32, hblank: bool, vblank: bool) -> bool {
        let Ok(index) = usize::try_from(offset >> 4) else {
            return false;
        };
        let (Some(which), Some(timer)) = (Which::ALL.get(index), self.timers.get_mut(index)) else {
            return false;
        };
        let value = value as u16;
        match offset & 0xc {
            0x0 => timer.write_counter(value),
            0x4 => {
                let in_blank = match which {
                    Which::Timer0 => hblank,
                    Which::Timer1 => vblank,
                    Which::Timer2 => false,
                };
                timer.write_mode(*which, value, in_blank);
            }
            0x8 => timer.write_target(value),
            _ => return false,
        }
        true
    }
}
