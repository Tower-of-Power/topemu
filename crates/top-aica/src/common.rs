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
//! interrupt when the 8-bit count overflows. Official \[5]. The three
//! prescalers are taken from one counter that a register write does not
//! touch: inferred, U-5255. [`CommonRegs::clock_sample`] runs them.
//!
//! ## Access
//!
//! Both processors see these registers at the same offsets, but not with the
//! same rights. `2C00` belongs to the main processor, `2D00` and `2D04` belong
//! to the ARM. The ARM cannot change the bit that takes the sound memory from
//! it. Only the ARM enable and pending registers, their counterparts of the
//! main processor, the gate, direction and execute bits of the DMA, and `2C00`
//! can be read back. Official \[5]. Other write-only fields read zero, which is
//! provisional (U-5253).
//!
//! ### ARM byte stores
//!
//! 1. The low and high byte of a register can be programmed separately.
//!    A store to `2801` changes the output mode while retaining the volume
//!    at `2800`, even when the bus returns zero on a read. The driver on
//!    GD-ROM CHD SHA-1 `991ba4a4b7eebdca178833e6daf380a23c67e28b` sets
//!    volume 15 with a byte store, then writes zero to the high byte before
//!    playing stereo PCM. This agrees with the byte accesses in \[A] and
//!    storage in \[B] (`inferred`, medium confidence).
//! 2. For the other common registers we likewise retain the stored fields
//!    of the untouched byte. Status bits and commands such as DMA execute
//!    and interrupt clear are never copied into a new write. This follows
//!    the register roles in \[5] §8.4.5 (`inferred`, U-5253).
//!
//! References in addition to the crate header:
//!
//! - \[A] `KallistiOS` at `bc311e9a9c470a6c61df24e86e1465867d629c6d`,
//!   `kernel/arch/dreamcast/sound/arm/aica.c:31–45,152–160`.
//! - \[B] Flycast at `6c97987589022eb883dcdc02c02ed69f1c44d247`,
//!   `core/hw/aica/aica_mem.cpp:84–96,122–127`.
//!
//! ## ARM interrupt
//!
//! A source that is pending and enabled asserts the ARM's interrupt input, and
//! `2D00` gives its level. Writing 1 to bit 0 of `2D04` ends the interrupt.
//! Official \[5]. Between the two the level stays latched here, and a source
//! of level 0 interrupts nothing: both inferred, U-5253.

use top_state::pod_struct;

use crate::arm_bus::Side;
use crate::dma::DmaRequest;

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
/// Bit 1 of the levels.
const ARM_LEVEL_1: u32 = ARM_LEVEL + 4;
/// Bit 2 of the levels.
const ARM_LEVEL_2: u32 = ARM_LEVEL + 8;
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

/// Bit 9 of `2800` (`MEM8MB`): programmed 8 MiB wave RAM mode.
pub const MASTER_MEM8MB: u16 = 1 << 9;
/// Bit of `2880` that takes the sound memory from the ARM.
const INHIBIT_ARM: u16 = 1 << 2;
/// Bit of `2880` that takes the sound memory from the main processor.
const INHIBIT_MAIN: u16 = 1 << 3;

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
    /// DMA registers `2880` to `288C`, without the execute bit.
    pub dma: [u16; 4],
    /// A DMA was started and has not ended.
    pub dma_busy: bool,
    /// Monitor select (`280C`).
    pub monitor: u16,
    /// Video encoder mode, 0 to 3.
    pub video_mode: u8,
    /// The main processor cannot read the sound memory.
    pub main_write_only: bool,
    /// Level of the interrupt the ARM is asked to handle, 0 for none.
    pub arm_request: u8,
    /// Output samples so far, which the timer prescalers divide.
    pub samples: u32,
}

/// What a register write asks of the owner.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Effect {
    /// Nothing.
    None,
    /// Start the DMA that the registers describe; report its end with
    /// [`CommonRegs::dma_done`].
    StartDma,
    /// Stop the ARM and hold it in reset.
    HoldArm,
    /// Release the ARM: it starts at address 0.
    ReleaseArm,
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
    10 => dma: [u16; 4],
    11 => dma_busy: bool,
    12 => monitor: u16,
    13 => video_mode: u8,
    14 => main_write_only: bool,
    15 => arm_request: u8,
    16 => samples: u32,
});

/// Defined bits of the interrupt enable, pending and reset registers.
const SOURCES: u16 = 0x07F9;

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
            dma: [0; 4],
            dma_busy: false,
            monitor: 0,
            video_mode: 0,
            main_write_only: false,
            arm_request: 0,
            samples: 0,
        }
    }

    /// Reads the register at `offset` for `side`. `None` for the monitor
    /// registers, whose values belong to the slots, and for offsets that are
    /// not common registers.
    #[must_use]
    pub const fn read(&self, side: Side, offset: u32) -> Option<u16> {
        Some(match offset {
            // Nothing is connected to MIDI: both buffers are empty.
            MIDI_IN => 0x0900,
            DMA_REGISTER => self.dma[2] & 0x8000,
            DMA_LENGTH => (self.dma[3] & 0x8000) | self.dma_busy as u16,
            ARM_ENABLE => self.arm_enable,
            ARM_PENDING => self.arm_pending,
            MAIN_ENABLE => self.main_enable,
            MAIN_PENDING => self.main_pending,
            ARM_RESET => match side {
                Side::Main => ((self.video_mode as u16) << 8) | self.arm_reset as u16,
                Side::Arm => 0,
            },
            ARM_REQUEST => match side {
                Side::Main => 0,
                Side::Arm => self.arm_request as u16,
            },
            MASTER | RING_BUFFER | MONITOR_SELECT | DMA_MEMORY_HIGH | DMA_MEMORY_LOW | TIMER_A
            | TIMER_B | TIMER_C | ARM_RESET_PENDING | ARM_LEVEL | ARM_LEVEL_1 | ARM_LEVEL_2
            | MAIN_RESET_PENDING | ARM_CLEAR => 0,
            _ => return None,
        })
    }

    /// Persistent bits for merging an ARM byte store. In particular, the
    /// saved DMA length excludes the execute bit and the busy indication.
    pub(crate) const fn arm_latch(&self, offset: u32) -> u16 {
        match offset {
            MASTER => self.master,
            RING_BUFFER => self.ring_buffer,
            MONITOR_SELECT => self.monitor,
            DMA_MEMORY_HIGH => self.dma[0],
            DMA_MEMORY_LOW => self.dma[1],
            DMA_REGISTER => self.dma[2],
            DMA_LENGTH => self.dma[3],
            TIMER_A => self.timers[0],
            TIMER_B => self.timers[1],
            TIMER_C => self.timers[2],
            ARM_ENABLE => self.arm_enable,
            ARM_LEVEL => self.arm_level[0],
            ARM_LEVEL_1 => self.arm_level[1],
            ARM_LEVEL_2 => self.arm_level[2],
            MAIN_ENABLE => self.main_enable,
            ARM_CLEAR => (self.main_write_only as u16) << 8,
            _ => 0,
        }
    }

    /// Writes the register at `offset` for `side`. Read-only registers and
    /// other offsets ignore the write.
    pub const fn write(&mut self, side: Side, offset: u32, value: u16) -> Effect {
        let software = value & Interrupt::Software.mask();
        match (offset, side) {
            (MASTER, _) => self.master = value & 0x830F,
            (RING_BUFFER, _) => self.ring_buffer = value & 0x6FFF,
            (MONITOR_SELECT, _) => self.monitor = value & 0x7F00,
            (DMA_MEMORY_HIGH, Side::Main) => self.dma[0] = value & 0xFE0F,
            (DMA_MEMORY_HIGH, Side::Arm) => {
                self.dma[0] = (value & 0xFE0B) | (self.dma[0] & INHIBIT_ARM);
            }
            (DMA_MEMORY_LOW, _) => self.dma[1] = value & 0xFFFC,
            (DMA_REGISTER, _) => self.dma[2] = value & 0xFFFC,
            (DMA_LENGTH, _) => {
                self.dma[3] = value & 0xFFFC;
                if value & 1 != 0 && !self.dma_busy {
                    self.dma_busy = true;
                    return Effect::StartDma;
                }
            }
            (TIMER_A, _) => self.timers[0] = value & 0x07FF,
            (TIMER_B, _) => self.timers[1] = value & 0x07FF,
            (TIMER_C, _) => self.timers[2] = value & 0x07FF,
            (ARM_ENABLE, _) => self.arm_enable = value & SOURCES,
            (ARM_PENDING, _) => self.arm_pending |= software,
            (ARM_RESET_PENDING, _) => self.arm_pending &= !value,
            (ARM_LEVEL, _) => self.arm_level[0] = value & 0xFF,
            (ARM_LEVEL_1, _) => self.arm_level[1] = value & 0xFF,
            (ARM_LEVEL_2, _) => self.arm_level[2] = value & 0xFF,
            (MAIN_ENABLE, _) => self.main_enable = value & SOURCES,
            (MAIN_PENDING, _) => self.main_pending |= software,
            (MAIN_RESET_PENDING, _) => self.main_pending &= !value,
            (ARM_RESET, Side::Main) => {
                self.video_mode = ((value >> 8) & 3).to_le_bytes()[0];
                let hold = value & 1 != 0;
                let changed = hold != self.arm_reset;
                self.arm_reset = hold;
                if changed {
                    return if hold {
                        Effect::HoldArm
                    } else {
                        Effect::ReleaseArm
                    };
                }
            }
            (ARM_CLEAR, Side::Arm) => {
                self.main_write_only = value & 0x100 != 0;
                if value & 1 != 0 {
                    self.arm_request = 0;
                }
            }
            _ => {}
        }
        self.request();
        Effect::None
    }

    /// One output sample has passed: runs the timers.
    pub fn clock_sample(&mut self) {
        self.samples = self.samples.wrapping_add(1);
        let sources = [Interrupt::TimerA, Interrupt::TimerB, Interrupt::TimerC];
        for (timer, source) in sources.into_iter().enumerate() {
            let [count, prescale] = self.timers[timer].to_le_bytes();
            if self.samples.trailing_zeros() < u32::from(prescale) {
                continue;
            }
            let (count, over) = count.overflowing_add(1);
            self.timers[timer] = u16::from_le_bytes([count, prescale]);
            if over {
                self.raise(source);
            }
        }
        self.raise(Interrupt::Sample);
    }

    /// The DMA has ended.
    pub const fn dma_done(&mut self) {
        self.dma_busy = false;
        self.raise(Interrupt::DmaEnd);
    }

    /// Decodes the current internal DMA descriptor (`2880..=288C`).
    #[must_use]
    pub const fn dma_request(&self) -> DmaRequest {
        DmaRequest::from_common(self)
    }

    /// Whether software has set the 8 MiB memory mode control bit (`2800` bit 9).
    /// This tracks the programmed register bit separately from the physical
    /// board population ([`crate::WaveRamGeometry`]).
    #[must_use]
    pub const fn memory_mode_8mib(&self) -> bool {
        self.master & MASTER_MEM8MB != 0
    }

    /// Whether `side` can read the sound memory now.
    #[must_use]
    pub const fn memory_readable(&self, side: Side) -> bool {
        self.memory_writable(side) && !(matches!(side, Side::Main) && self.main_write_only)
    }

    /// Whether `side` can write the sound memory now.
    #[must_use]
    pub const fn memory_writable(&self, side: Side) -> bool {
        let inhibit = match side {
            Side::Arm => INHIBIT_ARM,
            Side::Main => INHIBIT_MAIN,
        };
        self.dma[0] & inhibit == 0
    }

    /// Whether the interrupt input of the ARM is asserted.
    #[must_use]
    pub const fn arm_interrupt(&self) -> bool {
        self.arm_request != 0
    }

    /// Latches a new request when none is being handled.
    const fn request(&mut self) {
        if self.arm_request == 0 {
            self.arm_request = self.arm_request_level();
        }
    }

    /// Marks a source pending for both processors.
    pub const fn raise(&mut self, source: Interrupt) {
        self.arm_pending |= source.mask();
        self.main_pending |= source.mask();
        self.request();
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
