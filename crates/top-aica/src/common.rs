// SPDX-License-Identifier: MPL-2.0
//! Common registers: volume, timers, interrupts, DMA, processor reset.
//!
//! Offsets from the start of the register block. Official \[5] of the
//! crate header.
//!
//! | Offset | Bits | Field |
//! |---|---|---|
//! | `2800` | 15, 9, 8, 7..4, 3..0 | Mono, 8 MiB memory, 18-bit DAC, version, master volume |
//! | `2804` | 14..13, 11..0 | Ring buffer length, ring buffer pointer |
//! | `2808` | 12..8, 7..0 | MIDI flags, MIDI input byte |
//! | `280C` | 14, 13..8, 7..0 | Monitor select (amplitude or filter), monitored slot, MIDI output byte |
//! | `2810` | 15, 14..13, 12..0 | Monitored slot: loop end reached, envelope phase, envelope level |
//! | `2814` | 15..0 | Monitored slot: play position |
//! | `2880` | 15..9, 3..0 | DMA memory address high, memory write inhibit |
//! | `2884` | 15..2 | DMA memory address low |
//! | `2888` | 15, 14..2 | DMA gate (clear instead of copy), DMA register address |
//! | `288C` | 15, 14..2, 0 | DMA direction, DMA length, DMA execute |
//! | `2890` | 10..8, 7..0 | Timer A prescale, timer A count |
//! | `2894` | 10..8, 7..0 | Timer B prescale, timer B count |
//! | `2898` | 10..8, 7..0 | Timer C prescale, timer C count |
//! | `289C`, `28A0`, `28A4` | 10..0 | ARM interrupt enable, pending, reset |
//! | `28A8`, `28AC`, `28B0` | 7..0 | ARM interrupt level bits 0, 1, 2 per source |
//! | `28B4`, `28B8`, `28BC` | 10..0 | Main processor interrupt enable, pending, reset |
//! | `2C00` | 9..8, 0 | Video encoder mode, ARM reset (1 holds the processor in reset) |
//! | `2D00` | 2..0 | ARM interrupt request level |
//! | `2D04` | 8, 0 | Main processor may only write sound memory, end of ARM interrupt |
//!
//! A timer counts up once per `2^prescale` samples and raises its
//! interrupt when the 8-bit count overflows. Official \[5].

use top_state::pod_struct;

/// Master volume and output format.
pub const MASTER: u32 = 0x2800;
/// Ring buffer length and pointer.
pub const RING_BUFFER: u32 = 0x2804;
/// MIDI input.
pub const MIDI_IN: u32 = 0x2808;
/// Monitor select and MIDI output.
pub const MONITOR_SELECT: u32 = 0x280C;
/// Monitored envelope.
pub const MONITOR_ENVELOPE: u32 = 0x2810;
/// Monitored play position.
pub const MONITOR_POSITION: u32 = 0x2814;
/// DMA memory address high.
pub const DMA_MEMORY_HIGH: u32 = 0x2880;
/// DMA memory address low.
pub const DMA_MEMORY_LOW: u32 = 0x2884;
/// DMA register address.
pub const DMA_REGISTER: u32 = 0x2888;
/// DMA length and execute.
pub const DMA_LENGTH: u32 = 0x288C;
/// Timer A.
pub const TIMER_A: u32 = 0x2890;
/// Timer B.
pub const TIMER_B: u32 = 0x2894;
/// Timer C.
pub const TIMER_C: u32 = 0x2898;
/// ARM interrupt enable.
pub const ARM_ENABLE: u32 = 0x289C;
/// ARM interrupt pending.
pub const ARM_PENDING: u32 = 0x28A0;
/// ARM interrupt reset.
pub const ARM_RESET_PENDING: u32 = 0x28A4;
/// ARM interrupt level registers (three, four bytes apart).
pub const ARM_LEVEL: u32 = 0x28A8;
/// Main processor interrupt enable.
pub const MAIN_ENABLE: u32 = 0x28B4;
/// Main processor interrupt pending.
pub const MAIN_PENDING: u32 = 0x28B8;
/// Main processor interrupt reset.
pub const MAIN_RESET_PENDING: u32 = 0x28BC;
/// ARM reset.
pub const ARM_RESET: u32 = 0x2C00;
/// ARM interrupt request level.
pub const ARM_REQUEST: u32 = 0x2D00;
/// ARM interrupt clear.
pub const ARM_CLEAR: u32 = 0x2D04;

/// Interrupt sources, by bit number in the enable, pending and reset
/// registers. Official \[5].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Interrupt {
    /// External input.
    External = 0,
    /// MIDI input.
    MidiIn = 3,
    /// DMA end.
    DmaEnd = 4,
    /// Written by a processor to signal the other one.
    Software = 5,
    /// Timer A.
    TimerA = 6,
    /// Timer B.
    TimerB = 7,
    /// Timer C.
    TimerC = 8,
    /// MIDI output.
    MidiOut = 9,
    /// One sample interval.
    Sample = 10,
}

impl Interrupt {
    /// The source's bit in the enable, pending and reset registers.
    #[must_use]
    pub const fn mask(self) -> u16 {
        1 << (self as u8)
    }
}

/// The common registers that hold state between writes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommonRegs {
    /// Master register (`2800`).
    pub master: u16,
    /// Ring buffer register (`2804`).
    pub ring_buffer: u16,
    /// Timer registers A, B, C: prescale and count.
    pub timers: [u16; 3],
    /// ARM interrupt enable.
    pub arm_enable: u16,
    /// ARM interrupt pending.
    pub arm_pending: u16,
    /// ARM interrupt level registers.
    pub arm_level: [u16; 3],
    /// Main processor interrupt enable.
    pub main_enable: u16,
    /// Main processor interrupt pending.
    pub main_pending: u16,
    /// ARM held in reset.
    pub arm_reset: bool,
}

pod_struct!(CommonRegs {
    1 => master: u16,
    2 => ring_buffer: u16,
    3 => timers: [u16; 3],
    4 => arm_enable: u16,
    5 => arm_pending: u16,
    6 => arm_level: [u16; 3],
    7 => main_enable: u16,
    8 => main_pending: u16,
    9 => arm_reset: bool,
});

impl CommonRegs {
    /// Power-on state: everything clear and the ARM held in reset.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            master: 0,
            ring_buffer: 0,
            timers: [0; 3],
            arm_enable: 0,
            arm_pending: 0,
            arm_level: [0; 3],
            main_enable: 0,
            main_pending: 0,
            arm_reset: true,
        }
    }

    /// Marks a source pending for both processors.
    pub const fn raise(&mut self, source: Interrupt) {
        self.arm_pending |= source.mask();
        self.main_pending |= source.mask();
    }

    /// Whether the main processor's interrupt output is asserted.
    #[must_use]
    pub const fn main_interrupt(&self) -> bool {
        self.main_pending & self.main_enable != 0
    }

    /// The three-bit level of the highest ARM interrupt that is pending and
    /// enabled, or 0 when none is. Sources 7 and above share level bit 7.
    #[must_use]
    pub const fn arm_request_level(&self) -> u8 {
        let active = self.arm_pending & self.arm_enable;
        let mut best = 0;
        let mut source = 0;
        while source < 11 {
            if active & (1 << source) != 0 {
                let bit = if source < 7 { source } else { 7 };
                let level = ((self.arm_level[0] >> bit) & 1)
                    | (((self.arm_level[1] >> bit) & 1) << 1)
                    | (((self.arm_level[2] >> bit) & 1) << 2);
                if level > best {
                    best = level;
                }
            }
            source += 1;
        }
        best.to_le_bytes()[0]
    }
}
