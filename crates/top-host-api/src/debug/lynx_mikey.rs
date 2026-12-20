// SPDX-License-Identifier: MPL-2.0
//! Atari Lynx Mikey snapshots and optional histories at an exclusive debugger cut.

use alloc::vec::Vec;

use crate::Time;

/// A node in Mikey's fixed timer chains.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LynxTimerNode {
    Timer(u8),
    Audio(u8),
}

use LynxTimerNode::{Audio, Timer};

pub const LYNX_EVEN_TIMER_CHAIN: [LynxTimerNode; 3] = [Timer(0), Timer(2), Timer(4)];
/// The closing edge returns from the last node to the first.
pub const LYNX_ODD_TIMER_RING: [LynxTimerNode; 8] = [
    Timer(1),
    Timer(3),
    Timer(5),
    Timer(7),
    Audio(0),
    Audio(1),
    Audio(2),
    Audio(3),
];

/// Clock selection from CTLA. A linked timer without a predecessor can still
/// receive a software CTLB strobe.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LynxTimerClock {
    Prescaler { period_ticks: u16 },
    Linked { source: Option<LynxTimerNode> },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent timer latches.
pub struct LynxTimerRow {
    pub clock: LynxTimerClock,
    pub bkup: u8,
    pub cnt: u8,
    pub ctla: u8,
    pub ctlb: u8,
    pub queued_links: u32,
    pub borrow_in: bool,
    pub borrow_out: bool,
    pub done: bool,
    pub last_clock: bool,
    /// Timer 4 has no timer IRQ. Interrupt bit 4 belongs to the UART.
    pub irq_enabled: bool,
    pub irq_pending: bool,
}

/// Timer clocks accepted at one master tick, with bit n representing Timer n.
/// If hardware and software clocks occur on the same tick, hardware comes first.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LynxTimerTick {
    pub tick: u64,
    pub prescaler_phase: u16,
    pub clocked: u8,
    pub borrowed: u8,
    pub software: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LynxMikeyInterrupts {
    pub intrst: u8,
    pub intset: u8,
    /// Timer enable latch stored in MIKY.
    pub timer_mask: u8,
    /// Timer mask plus the UART enable in bit 4.
    pub effective_mask: u8,
    pub irq_asserted: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent UART latches.
pub struct LynxMikeyUart {
    /// CPU-visible SERCTL status.
    pub serctl: u8,
    pub control: u8,
    /// CPU-visible SERDAT sampled without consuming an RX byte.
    pub serdat: u8,
    pub turbo: bool,
    pub divider: u8,
    pub tx_busy: bool,
    pub tx_hold: Option<u8>,
    pub tx_ready_delay: u8,
    pub staged_tx_high: bool,
    pub rx_next: u8,
    pub rx_len: u8,
    pub rx_head_flags: u8,
    pub rx_head_echo_hold: u16,
    pub rx_hold_data: u8,
    pub rx_hold_flags: u8,
    pub overrun: bool,
    pub parity_error: bool,
    pub framing_error: bool,
    pub irq_level: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LynxMikeyPin {
    ExternalPower,
    CartAddressData,
    NoExp,
    Rest,
    Audin,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LynxMikeyPinState {
    pub pin: LynxMikeyPin,
    pub output: bool,
    pub high: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LynxMikeyGpio {
    pub iodir: u8,
    /// Raw IODAT output latch.
    pub iodat: u8,
    /// Resolved CPU-visible IODAT pin levels.
    pub resolved_iodat: u8,
    /// Pin bit order, starting with EXTPW at bit 0.
    pub pins: [LynxMikeyPinState; 5],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LynxMikeyLcd {
    pub dispctl: u8,
    pub pbkup: u8,
    pub dispadr: u16,
    pub latched_dispadr: u16,
    pub dma_address: u16,
    pub line: u8,
    pub pixel: u8,
    pub burst_group: u8,
    pub line_ticks_elapsed: u32,
    pub visible: bool,
    pub visible_lines: u8,
    pub rest: bool,
    pub blanked: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LynxMikeyColor {
    /// Packed 12-bit `$GBR`.
    pub gbr: u16,
    pub rgb888: [u8; 3],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LynxPaletteChange {
    pub tick: u64,
    pub line: u8,
    /// Next scanout pixel at the CPU write effect. A pixel already emitted on
    /// the same tick used the previous color.
    pub pixel: u8,
    pub index: u8,
    pub old_gbr: u16,
    pub new_gbr: u16,
}

/// Bounded observation from the current timeline in chronological order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LynxMikeyHistory {
    pub timer_ticks: Vec<LynxTimerTick>,
    pub palette_changes: Vec<LynxPaletteChange>,
    pub dropped_timer_ticks: u64,
    pub dropped_palette_changes: u64,
}

/// All Mikey panels sampled together. Timer rows are indexed by timer number.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LynxMikeyView {
    pub cut: Time,
    pub timers: [LynxTimerRow; 8],
    pub prescaler_phase: u16,
    pub interrupts: LynxMikeyInterrupts,
    pub uart: LynxMikeyUart,
    pub gpio: LynxMikeyGpio,
    pub lcd: LynxMikeyLcd,
    pub palette: [LynxMikeyColor; 16],
    /// Present while the Mikey collector is enabled.
    pub history: Option<LynxMikeyHistory>,
}
