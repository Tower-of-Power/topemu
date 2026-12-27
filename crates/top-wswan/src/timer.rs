// SPDX-License-Identifier: MPL-2.0
//! Horizontal and vertical blank timers. See crate header quirk 4
//! (\[6]\[17]).

use top_state::Pod;

/// Port `0xA2`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Control(pub u8);

impl Control {
    /// Bit 0: horizontal timer write-back enabled.
    #[must_use]
    pub const fn hblank_enable(self) -> bool {
        self.0 & 0x01 != 0
    }
    /// Bit 1: horizontal timer reloads when it expires.
    #[must_use]
    pub const fn hblank_repeat(self) -> bool {
        self.0 & 0x02 != 0
    }
    /// Bit 2: vertical timer write-back enabled.
    #[must_use]
    pub const fn vblank_enable(self) -> bool {
        self.0 & 0x04 != 0
    }
    /// Bit 3: vertical timer reloads when it expires.
    #[must_use]
    pub const fn vblank_repeat(self) -> bool {
        self.0 & 0x08 != 0
    }
}

/// One 16-bit down counter. The horizontal timer ticks once per line (every
/// 256 processor clocks), the vertical one at the start of line 144.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Timer {
    /// Ports `0xA4` / `0xA6`.
    #[id(1)]
    reload: u16,
    /// Ports `0xA8` / `0xAA`.
    #[id(2)]
    counter: u16,
    /// A stopped counter standing at one already raised its interrupt.
    #[id(3)]
    stalled: bool,
}

impl Default for Timer {
    fn default() -> Self {
        Self::POWER_ON
    }
}

impl Timer {
    /// Reload and counter at zero.
    pub const POWER_ON: Self = Self {
        reload: 0,
        counter: 0,
        stalled: false,
    };

    /// Writes one byte of the reload value. The whole reload value is copied
    /// to the counter at once \[6]. `single-source (WSdev)`.
    pub fn write_reload(&mut self, high: bool, value: u8) {
        self.reload = if high {
            (self.reload & 0x00FF) | (u16::from(value) << 8)
        } else {
            (self.reload & 0xFF00) | u16::from(value)
        };
        self.counter = self.reload;
        self.stalled = false;
    }

    /// Reload value as read back.
    #[must_use]
    pub const fn reload(&self) -> u16 {
        self.reload
    }

    /// Counter as read through ports `0xA8` / `0xAA`.
    #[must_use]
    pub const fn counter(&self) -> u16 {
        self.counter
    }

    /// Whether a disabled counter standing at one has already raised its
    /// single interrupt.
    #[must_use]
    pub const fn stalled(&self) -> bool {
        self.stalled
    }

    /// One tick. Returns `true` when the interrupt is raised.
    ///
    /// - A counter at zero does nothing: after power-on the timer acts as if
    ///   the counter were zero \[6].
    /// - The comparison is on the decremented value: stepping from one to
    ///   zero raises the interrupt \[6].
    /// - `enabled` gates only the write-back. A stopped counter standing at
    ///   one still raises the interrupt, and the test documentation says it
    ///   does so once \[17]. The `stalled` latch gives that single request;
    ///   whether hardware repeats it is part of U-4362. `inferred`.
    /// - With `repeat` the counter takes the reload value, so it never reads
    ///   zero \[6].
    pub fn tick(&mut self, enabled: bool, repeat: bool) -> bool {
        if self.counter == 0 {
            return false;
        }
        let next = self.counter - 1;
        let expired = next == 0;
        if enabled {
            self.counter = if expired && repeat { self.reload } else { next };
            self.stalled = false;
            expired
        } else if expired && !self.stalled {
            self.stalled = true;
            true
        } else {
            false
        }
    }

    /// One tick in the test mode of port `0xA3`. The page says the counter
    /// splits into two 8-bit down counters and that the exact behaviour is
    /// unknown, so nothing is modelled: `None` tells the caller that the
    /// result is not defined (U-4362).
    #[must_use]
    pub const fn tick_test_mode() -> Option<bool> {
        None
    }
}
