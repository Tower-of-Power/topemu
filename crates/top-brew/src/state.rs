// SPDX-License-Identifier: MPL-2.0
//! Savestate scalars of the runtime (plan D14: no host pointers; everything else the runtime
//! knows lives in guest memory).
//!
//! The table sizes here are ours, not the console's: nothing sourced says how many timers
//! the real runtime allows. They are part of the personality version.

use top_state::Pod;

/// Version of the re-implemented runtime's observable behaviour. A savestate carries it; a
/// change in any model (timer order, call costs, substituted assets) raises it. Version 0
/// has no behaviour.
pub const PERSONALITY_VERSION: u16 = 0;

/// Timer slots of this runtime model.
pub const TIMER_SLOTS: usize = 32;

/// The two millisecond clocks an application reads (crate header, quirk 6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Clock {
    /// Milliseconds since the session started.
    #[id(1)]
    pub uptime_ms: u64,
    /// Time of day in milliseconds at session start; a session input, never the host clock.
    #[id(2)]
    pub time_base_ms: u64,
}

/// One pending timer or resume callback.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Timer {
    #[id(1)]
    pub active: bool,
    /// Uptime at which the callback becomes due.
    #[id(2)]
    pub due_ms: u64,
    /// Guest address of the callback function.
    #[id(3)]
    pub callback: u32,
    /// Guest value passed to the callback.
    #[id(4)]
    pub context: u32,
    /// Arming order, to keep callbacks due in the same millisecond in a fixed order.
    #[id(5)]
    pub sequence: u32,
}

impl Timer {
    /// An unused slot.
    pub const IDLE: Self = Self {
        active: false,
        due_ms: 0,
        callback: 0,
        context: 0,
        sequence: 0,
    };
}

/// The runtime's scalar state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Runtime {
    #[id(1)]
    pub personality: u16,
    #[id(2)]
    pub clock: Clock,
    #[id(3)]
    pub timers: [Timer; TIMER_SLOTS],
    /// Next value of [`Timer::sequence`].
    #[id(4)]
    pub next_sequence: u32,
    /// Whether the applet is suspended (between the suspend and resume events).
    #[id(5)]
    pub suspended: bool,
}

impl Runtime {
    /// State at session start, before the module is loaded.
    #[must_use]
    pub const fn initial(time_base_ms: u64) -> Self {
        Self {
            personality: PERSONALITY_VERSION,
            clock: Clock {
                uptime_ms: 0,
                time_base_ms,
            },
            timers: [Timer::IDLE; TIMER_SLOTS],
            next_sequence: 0,
            suspended: false,
        }
    }
}
