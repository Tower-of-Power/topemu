// SPDX-License-Identifier: MPL-2.0
//! Sharp SM8521: the on-chip peripherals of the Tiger Game.com
//! microcomputer.
//!
//! # Used in
//!
//! Tiger Game.com and Game.com Pocket Pro. The processor core of the
//! same chip is `top-sm85`.
//!
//! # Overview
//!
//! The chip holds, beside the core: clock control with two oscillators,
//! an interrupt controller, an MMU for the external bus, an LCD
//! controller with a DMA unit, a sound generator with two wave channels,
//! a noise channel and a DAC register, timers, a UART and parallel ports
//! \[2]\[3]. **Its datasheet was not obtained**, so this crate holds only
//! the two blocks that Sharp's data book documents for the sibling
//! SM8502..SM8506 parts \[1] and that belong to the system control every
//! part of the series shares: clock control and the interrupt scheme.
//! Both are `official (family)`. The other blocks wait for the datasheet
//! or for the reference read (plan tickets R-DS, R-REF, MCU3..MCU9).
//!
//! Clock. The main oscillator runs from 1.5 to 12 MHz and the sub
//! oscillator at 32,768 Hz \[1] p. 86. The crystal on this board is not
//! documented (U-4420). The system clock is main/2, /4, /8, /16, /32 or
//! sub/2. The peripheral prescaler is fed by main/2.
//!
//! # Register / port map
//!
//! ```text
//! Family addresses [1]; the SM8521 map is U-4426
//! 0010h  IE0   interrupt enable 0      reset 00h
//! 0011h  IE1   interrupt enable 1      reset 00h
//! 0012h  IF0   interrupt request 0     reset 00h
//! 0013h  IF1   interrupt request 1     reset 03h
//! 001Ah  clock register                reset 00h
//!
//! Clock register
//! 7      speed change enable
//! 6      main oscillator stop
//! 5..3   system clock: 000 main/32  001 main/16  010 main/8
//!                      011 main/4   100 main/2   111 sub/2
//! 2      reserved, write 0
//! 1..0   warm-up after STOP: 2^18, 2^17, 2^16, 2^15 main periods
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Reset clock.** The system clock is main/32 after reset, and the
//!    chip waits 2^18 main-oscillator periods in HALT before the first
//!    instruction \[1] pp. 83, 90.
//! 2. **Memory access.** One access to internal or external memory takes
//!    two system-clock cycles \[1] p. 83.
//! 3. **Interrupt scheme.** Sixteen two-byte vectors from `1000h`; 14
//!    maskable levels, gated by the master enable in PS1, by one enable
//!    bit per source and by the level mask in PS0; two non-maskable
//!    sources, the watchdog and the illegal-instruction trap \[1].
//!
//! # Known unknowns
//!
//! - U-4420: the main crystal and the divider the firmware selects.
//! - U-4425: interrupt sources, order and the mask table.
//! - U-4426: register-file layout of this part.
//!
//! # References
//!
//! 1. Sharp, *1996 Microcomputer Data Book*, chapter
//!    "SM8502/SM8503/SM8504/SM8505/SM8506".
//! 2. Sharp, *SM8521 8-Bit Single-Chip Microcomputer* datasheet. Not
//!    obtained; seen as a search snippet only.
//! 3. Project research note, `docs/research/gamecom/README.md`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

pub mod clock;
pub mod interrupt;

/// Family register-file address of interrupt enable register 0 \[1].
pub const IE0: u16 = 0x0010;
/// Family register-file address of interrupt enable register 1 \[1].
pub const IE1: u16 = 0x0011;
/// Family register-file address of interrupt request register 0 \[1].
pub const IF0: u16 = 0x0012;
/// Family register-file address of interrupt request register 1 \[1].
pub const IF1: u16 = 0x0013;
/// Family register-file address of the clock register \[1].
pub const CLOCK: u16 = 0x001a;
