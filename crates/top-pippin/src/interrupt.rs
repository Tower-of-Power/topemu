// SPDX-License-Identifier: MPL-2.0
//! Interrupt controller of the I/O controller (crate header,
//! "Interrupts").
//!
//! ```text
//! 0x20  events that are not masked (read)
//! 0x24  mask; bit 31 selects the mode
//! 0x28  clear (write)
//! 0x2C  levels (read)
//! ```
//!
//! 1. **Native mode** (mask bit 31 clear): an event is latched when a
//!    source rises.
//! 2. **Emulation mode** (mask bit 31 set): an event is latched on both
//!    edges. Clear bit 31 clears all events.
//! 3. **DMA sources.** A channel raises its source at the end of a command
//!    and never lowers it. Writing its clear bit lowers the level, so that
//!    the next command makes a new edge. In emulation mode that fall is
//!    itself an edge and latches the event again; the second clear removes
//!    it.
//! 4. **A source that falls before it is acknowledged** leaves its event
//!    latched; only software clears it. The levels register follows the
//!    line, for sources that software handles by level (U-5026).
//!
//! The registers are little-endian. The values here are those of the
//! register; the bus adapter reverses the bytes.

use top_state::Pod;

use crate::map::Interrupt;

/// Offset of the events register in the I/O controller block.
pub const EVENTS: u32 = 0x20;
/// Offset of the mask register.
pub const MASK: u32 = 0x24;
/// Offset of the clear register.
pub const CLEAR: u32 = 0x28;
/// Offset of the levels register.
pub const LEVELS: u32 = 0x2C;

/// Mask bit that selects emulation mode, and clear bit that clears all
/// events in it.
const MODE: u32 = 1 << 31;
/// Sources of the eleven DMA channels.
const DMA: u32 = 0x7FF;

/// The events after a source changed to `active`. The one place that says
/// what the hardware keeps (U-5026).
const fn events_after_edge(events: u32, source: u32, active: bool, emulation: bool) -> u32 {
    if active || emulation {
        events | source
    } else {
        events
    }
}

/// Latches of the interrupt controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct InterruptController {
    #[id(1)]
    events: u32,
    #[id(2)]
    mask: u32,
    #[id(3)]
    levels: u32,
}

impl InterruptController {
    /// The controller after a reset: all masked, nothing pending.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            events: 0,
            mask: 0,
            levels: 0,
        }
    }

    const fn emulation_mode(&self) -> bool {
        self.mask & MODE != 0
    }

    /// Drive the level of one source. Only a change has an effect.
    pub const fn drive(&mut self, source: Interrupt, active: bool) {
        let bit = source.mask();
        if active == (self.levels & bit != 0) {
            return;
        }
        self.levels ^= bit;
        self.events = events_after_edge(self.events, bit, active, self.emulation_mode());
    }

    /// Level of the external interrupt input of the processor.
    #[must_use]
    pub const fn output(&self) -> bool {
        self.events & self.mask != 0
    }

    /// Event latches before the mask, for the debugger.
    #[must_use]
    pub const fn latched(&self) -> u32 {
        self.events
    }

    /// Read the register at `offset`; `None` when it has none to read.
    #[must_use]
    pub const fn read(&self, offset: u32) -> Option<u32> {
        match offset {
            EVENTS => Some(self.events & self.mask),
            MASK => Some(self.mask),
            LEVELS => Some(self.levels),
            _ => None,
        }
    }

    /// Write the register at `offset`. Returns `false` when it has none to
    /// write.
    pub const fn write(&mut self, offset: u32, value: u32) -> bool {
        match offset {
            MASK => self.mask = value,
            CLEAR => self.clear(value),
            _ => return false,
        }
        true
    }

    const fn clear(&mut self, value: u32) {
        if self.emulation_mode() && value & MODE != 0 {
            self.events = 0;
            return;
        }
        self.events &= !value;
        let fallen = self.levels & value & DMA;
        self.levels &= !fallen;
        if self.emulation_mode() {
            self.events |= fallen;
        }
    }
}

impl Default for InterruptController {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIA: u32 = Interrupt::Via.mask();
    const AUDIO: u32 = Interrupt::DmaAudioOut.mask();

    fn unmasked(mode: u32) -> InterruptController {
        let mut controller = InterruptController::new();
        assert!(controller.write(MASK, VIA | AUDIO | mode));
        controller
    }

    #[test]
    fn a_masked_event_is_kept_and_not_shown() {
        let mut controller = InterruptController::new();
        controller.drive(Interrupt::Via, true);
        assert!(!controller.output());
        assert_eq!(controller.read(EVENTS), Some(0));
        assert_eq!(controller.read(LEVELS), Some(VIA));
        assert!(controller.write(MASK, VIA));
        assert!(controller.output());
        assert_eq!(controller.read(EVENTS), Some(VIA));
    }

    #[test]
    fn native_mode_latches_a_rise_once() {
        let mut controller = unmasked(0);
        controller.drive(Interrupt::Via, true);
        assert!(controller.write(CLEAR, VIA));
        // The source is still active: no new edge.
        controller.drive(Interrupt::Via, true);
        assert!(!controller.output());
        assert_eq!(controller.read(LEVELS), Some(VIA));
        controller.drive(Interrupt::Via, false);
        assert!(!controller.output());
        controller.drive(Interrupt::Via, true);
        assert!(controller.output());
        // A pulse is not lost: the event stays, the level does not.
        controller.drive(Interrupt::Via, false);
        assert!(controller.output(), "U-5026");
        assert_eq!(controller.read(LEVELS), Some(0));
        assert!(controller.write(CLEAR, VIA));
        assert!(!controller.output());
    }

    #[test]
    fn emulation_mode_latches_both_edges() {
        let mut controller = unmasked(MODE);
        controller.drive(Interrupt::Via, true);
        assert!(controller.write(CLEAR, VIA));
        assert!(!controller.output());
        controller.drive(Interrupt::Via, false);
        assert!(controller.output());
        assert!(controller.write(CLEAR, MODE));
        assert!(!controller.output());
    }

    #[test]
    fn acknowledging_a_channel_lowers_its_level() {
        let mut controller = unmasked(0);
        for _ in 0..2 {
            controller.drive(Interrupt::DmaAudioOut, true);
            assert!(controller.output());
            assert!(controller.write(CLEAR, AUDIO));
            assert!(!controller.output());
            assert_eq!(controller.read(LEVELS), Some(0));
        }
        // In emulation mode the fall is an event of its own.
        let mut controller = unmasked(MODE);
        controller.drive(Interrupt::DmaAudioOut, true);
        assert!(controller.write(CLEAR, AUDIO));
        assert!(controller.output());
        assert_eq!(controller.read(LEVELS), Some(0));
        assert!(controller.write(CLEAR, AUDIO));
        assert!(!controller.output());
    }

    #[test]
    fn registers_answer_only_in_their_direction() {
        let mut controller = InterruptController::new();
        assert_eq!(controller.read(CLEAR), None);
        assert_eq!(controller.read(0x30), None);
        assert!(!controller.write(EVENTS, 1));
        assert!(!controller.write(LEVELS, 1));
    }
}
