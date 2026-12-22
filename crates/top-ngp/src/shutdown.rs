// SPDX-License-Identifier: MPL-2.0
//! The BIOS off path (ADR-0019 "Power and confirmed persistence", SYS §9,
//! U-1332). The board recognizes a guest shutdown without helping the guest:
//! the BIOS writes `$50` to `$B6` and then halts in STOP mode from BIOS space,
//! with no `$05` wake write in between. The tracker only reports that
//! sequence. The session decides when to stop, which cut to confirm and when
//! the pair of images is committed.
//!
//! The initial battery-insertion wait looks the same on the bus, so the
//! sequence counts only when the machine was in powered-on operation (a BIOS
//! `$05` write since the last reset) or when a Power press was accepted while
//! it was. Both the marker and the halt are recorded as `tick + 1`, so that
//! zero means "not seen".
use top_state::{MemBlock, Pod, StateError, Stateful};

/// First address of the system ROM.
const BIOS: u32 = 0xff_0000;

/// A completed BIOS shutdown, as the trace reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shutdown {
    /// Tick of the `$50` write to `$B6`.
    pub marker: u64,
    /// Tick at which the STOP-mode HALT was entered.
    pub halted: u64,
    /// Program counter of the HALT, inside the system ROM.
    pub pc: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct OffState {
    /// A BIOS `$05` wake write was seen since the last reset or shutdown.
    #[id(1)]
    on: bool,
    /// Tick + 1 of the first Power press accepted while on.
    #[id(2)]
    request: u64,
    /// Tick + 1 of the first BIOS `$50` write to `$B6`.
    #[id(3)]
    marker: u64,
    /// The marker came from powered-on operation or followed a request.
    #[id(4)]
    qualified: bool,
    /// Tick + 1 of the STOP-mode HALT that completed the sequence.
    #[id(5)]
    halt: u64,
    #[id(6)]
    pc: u32,
}

impl OffState {
    const NEW: Self = Self {
        on: false,
        request: 0,
        marker: 0,
        qualified: false,
        halt: 0,
        pc: 0,
    };
    /// A write to `$B6`. Only the BIOS marks the off path (`bios`: the
    /// instruction that wrote lies in the system ROM).
    fn b6(&mut self, value: u8, at: u64, bios: bool) {
        if !bios {
            return;
        }
        match value {
            // Wake: powered-on operation starts again and any fence lifts.
            0x05 => {
                *self = Self {
                    on: true,
                    ..Self::NEW
                };
            }
            0x50 if self.marker == 0 => {
                self.marker = at + 1;
                self.qualified = self.on || self.request != 0;
            }
            _ => {}
        }
    }
    /// A Power press reached the pin.
    fn press(&mut self, at: u64) {
        if self.on && self.request == 0 {
            self.request = at + 1;
        }
    }
    /// After each transition: the CPU's standby state at `pc`.
    fn observe(&mut self, stopped: bool, pc: u32, at: u64) {
        if stopped && self.halt == 0 && self.marker != 0 && self.qualified && pc >= BIOS {
            self.halt = at + 1;
            self.pc = pc;
            self.on = false;
        }
    }
    fn report(&self) -> Option<Shutdown> {
        if self.halt == 0 {
            return None;
        }
        Some(Shutdown {
            marker: self.marker - 1,
            halted: self.halt - 1,
            pc: self.pc,
        })
    }
    /// Every recorded tick is before the exclusive cut.
    #[must_use]
    pub fn valid_at(&self, cut: u64) -> bool {
        [self.request, self.marker, self.halt]
            .iter()
            .all(|&t| t <= cut)
    }
    fn check(&self) -> Result<(), StateError> {
        let halted = self.halt != 0;
        if (self.marker == 0 && (self.qualified || halted))
            || (halted && (!self.qualified || self.halt < self.marker || self.on || self.pc < BIOS))
            || (!halted && self.pc != 0)
            || self.pc > 0xff_ffff
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// The tracker as the board holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Off {
    state: OffState,
}

impl Default for Off {
    fn default() -> Self {
        Self::new()
    }
}

impl Off {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: OffState::NEW,
        }
    }
    #[must_use]
    pub const fn state(&self) -> OffState {
        self.state
    }
    pub fn b6(&mut self, value: u8, at: u64, bios: bool) {
        self.state.b6(value, at, bios);
    }
    pub fn press(&mut self, at: u64) {
        self.state.press(at);
    }
    pub fn observe(&mut self, stopped: bool, pc: u32, at: u64) {
        self.state.observe(stopped, pc, at);
    }
    #[must_use]
    pub fn report(&self) -> Option<Shutdown> {
        self.state.report()
    }
    #[must_use]
    pub const fn on(&self) -> bool {
        self.state.on
    }
    /// Tick of a qualified marker that no wake write or shutdown has
    /// replaced yet. A halted sequence is no longer pending.
    #[must_use]
    pub const fn marker(&self) -> Option<u64> {
        let s = &self.state;
        if s.marker != 0 && s.qualified && s.halt == 0 {
            Some(s.marker - 1)
        } else {
            None
        }
    }
}

impl Stateful for Off {
    type Scalars = OffState;
    type Config = ();
    const CHUNK: [u8; 4] = *b"NSDN";
    const VERSION: u16 = 1;
    fn config(&self) -> &() {
        &()
    }
    fn save_scalars(&self, out: &mut OffState) {
        *out = self.state;
    }
    fn load_scalars(&mut self, src: &OffState) {
        self.state = *src;
    }
    fn validate(s: &OffState, (): &()) -> Result<(), StateError> {
        s.check()
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_battery_wait_is_not_a_shutdown() {
        let mut off = OffState::NEW;
        off.b6(0x50, 10, true);
        off.observe(true, 0xff_1234, 20);
        assert_eq!(off.report(), None);
        // A press while off is not a request either.
        off.press(30);
        assert_eq!(off.request, 0);
    }

    #[test]
    fn marker_then_stop_halt_from_powered_on_operation_is_one_shutdown() {
        let mut off = OffState::NEW;
        off.b6(0x05, 5, true);
        assert!(off.on);
        off.b6(0x50, 10, true);
        off.b6(0x50, 11, true);
        off.observe(false, 0xff_1234, 15);
        assert_eq!(off.report(), None);
        off.observe(true, 0xff_1234, 20);
        assert_eq!(
            off.report(),
            Some(Shutdown {
                marker: 10,
                halted: 20,
                pc: 0xff_1234
            })
        );
        assert!(!off.on);
        // Later observations never move it.
        off.observe(true, 0xff_5555, 99);
        assert_eq!(
            off.report().map(|s| (s.halted, s.pc)),
            Some((20, 0xff_1234))
        );
        assert_eq!(off.check(), Ok(()));
        // A wake write starts powered-on operation again.
        off.b6(0x05, 200, true);
        assert_eq!((off.report(), off.on), (None, true));
    }

    #[test]
    fn only_the_bios_and_only_bios_space_count() {
        let mut off = OffState::NEW;
        off.b6(0x05, 1, false);
        assert!(!off.on);
        off.b6(0x05, 1, true);
        off.b6(0x50, 2, false);
        assert_eq!(off.marker, 0);
        off.b6(0x50, 2, true);
        off.observe(true, 0x20_0000, 3);
        assert_eq!(off.report(), None);
        off.observe(true, 0xff_0000, 4);
        assert!(off.report().is_some());
    }

    #[test]
    fn a_wake_write_between_marker_and_halt_cancels_the_sequence() {
        let mut off = OffState::NEW;
        off.b6(0x05, 1, true);
        off.b6(0x50, 2, true);
        off.b6(0x05, 3, true);
        off.observe(true, 0xff_1000, 4);
        assert_eq!(off.report(), None);
    }

    #[test]
    fn a_press_while_on_is_recorded_once() {
        let mut off = OffState::NEW;
        off.b6(0x05, 1, true);
        off.press(2);
        assert_eq!(off.request, 3);
        off.press(9);
        assert_eq!(off.request, 3);
        off.b6(0x50, 10, true);
        assert!(off.qualified);
    }

    #[test]
    fn validation_rejects_inconsistent_sequences() {
        let valid = OffState {
            on: false,
            request: 0,
            marker: 11,
            qualified: true,
            halt: 21,
            pc: 0xff_1000,
        };
        assert_eq!(valid.check(), Ok(()));
        for bad in [
            OffState { marker: 0, ..valid },
            OffState {
                qualified: false,
                ..valid
            },
            OffState { halt: 5, ..valid },
            OffState { on: true, ..valid },
            OffState {
                pc: 0x1000,
                ..valid
            },
            OffState { halt: 0, ..valid },
        ] {
            assert_eq!(bad.check(), Err(StateError::InvalidScalar));
        }
        assert!(valid.valid_at(21));
        assert!(!valid.valid_at(20));
    }
}
