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
//! \[2]\[3]. **Its datasheet was not obtained.** Clock control and the
//! interrupt scheme come from Sharp's data book for the sibling
//! SM8502..SM8506 parts (`official (family)` \[1]). The register map and
//! the other blocks come from the reference emulator
//! (`single-source (MAME)` \[4]), read for this crate and restated here.
//! The noise channel, the UART, the port directions and the watchdog are
//! registers without behaviour (plan tickets MCU4, MCU7, MCU8, MCU9).
//!
//! Clock. The main oscillator runs from 1.5 to 12 MHz and the sub
//! oscillator at 32,768 Hz \[1] p. 86. The crystal on this board is not
//! documented (U-4420). The system clock is main/2, /4, /8, /16, /32 or
//! sub/2. The peripheral prescaler is fed by main/2.
//!
//! # Register / port map
//!
//! ```text
//! 0010h  IE0   interrupt enable 0      reset 00h
//! 0011h  IE1   interrupt enable 1      reset 00h
//! 0012h  IF0   interrupt request 0     reset 00h
//! 0013h  IF1   interrupt request 1     reset 00h [4], 03h [1]
//! 0014h..0017h  P0..P3   port data     reset FFh FFh FFh 00h
//! 0019h  SYS, 001Ch SPH, 001Dh SPL, 001Eh PS0, 001Fh PS1: the core
//! 001Ah  CKC   clock control           reset 00h
//! 0020h..0023h  P0C..P3C port control
//! 0024h..0028h  MMU0..MMU4
//! 002Bh..002Eh  URTT URTR URTS URTC    UART, reset FFh 00h 42h 00h
//! 0030h  LCDC  7 on, 6 page, 5..4 grey scale
//! 0031h  LCH   5 line of 200 or 160 dots, 4..0 horizontal timing
//! 0032h  LCV   7 blank (read), 6..5 lines, 4..0 blank width
//! 0034h  DMC   7 start, 4 source rows up, 3 source pixels left,
//!              2..1 mode, 0 overwrite
//! 0035h..003Dh  DMX1 DMY1 DMDX DMDY DMX2 DMY2 DMPL DMBR DMVP
//! 0040h  SGC   7 on, 3 DAC, 2 noise, 1..0 waves
//! 0042h, 0044h  SG0L SG1L   4..0 level
//! 0046h..0049h  SG0TH SG0TL SG1TH SG1TL   period
//! 004Ah, 004Ch, 004Dh  SG2L SG2TH SG2TL   noise level and period
//! 004Eh  SGDA  DAC, 8 bits
//! 0050h  TM0C, 0052h TM1C   7 run, 2..0 prescaler
//! 0051h  TM0D, 0053h TM1D   write the limit, read the count
//! 0054h  CLKT  7 run, 6 minutes, 5..0 count
//! 005Eh  WDT, 005Fh WDTC    watchdog, WDTC reset 38h
//! 0060h..006Fh, 0070h..007Fh  the two sound waves
//!
//! Interrupt  Vector  Enable and request bit
//! DMA        1000h   register 0 bit 7
//! timer 0    1002h   register 0 bit 6
//! external   1006h   register 0 bit 4
//! UART       1008h   register 0 bit 3
//! LCD        100Eh   register 0 bit 0
//! timer 1    1012h   register 1 bit 6
//! clock      1016h   register 1 bit 4
//! port       101Ah   register 1 bit 2
//! watchdog   101Ch   not maskable
//! illegal    101Eh   not maskable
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
//! 4. **Priority.** A lower vector has a higher priority, and the PS0
//!    mask lets the first 14, 12, 10, 8, 6, 4 or 2 vectors through. The
//!    codes for 4 and 2 are damaged in \[1] and agree with \[4]. Any
//!    request ends HALT in the reference, accepted or not (U-4427).
//! 5. **Timers.** A timer counts every 1, 512, 1024 .. 32,768 system
//!    clocks, and starts again from zero when the count reaches the
//!    limit. A write to either register clears the count \[4].
//! 6. **Clock timer.** It counts seconds or minutes from the sub
//!    oscillator in six bits and requests an interrupt on each count
//!    \[4]. It never reads host time.
//! 7. **Frame layout.** The controller scans the panel by columns: 200
//!    lines of 40 bytes, each byte four pixels from top to bottom, high
//!    bits first. Two pages start at `A000h` and `C000h` \[4].
//! 8. **Grey scale.** The panel has five levels. Pixel value 0 is the
//!    lightest and 3 the darkest; LCDC bits 5..4 choose the two between
//!    \[4].
//! 9. **MMU.** Each of four 8 KiB windows from `2000h` shows one of 256
//!    pages of the external bus \[4].
//! 10. **DMA.** It copies a rectangle of pixels, from video RAM, ROM or
//!     extended RAM to video RAM, or from video RAM to extended RAM.
//!     Each pixel value goes through a palette. Value zero is
//!     transparent unless the overwrite bit is set. Lines are 64 bytes
//!     in ROM and extended RAM, and 40 or 50 in video RAM. Offsets wrap
//!     inside the 8 KiB page or RAM and the 16 KiB ROM page \[4].
//! 11. **DMA start.** The reference runs a copy only while the core is
//!     in HALT, all at once, and charges no time for it (U-4433).
//! 12. **Register file.** A register without a model here, and a
//!     reserved address, reads the last value written \[4]. DMBR keeps
//!     seven bits \[4].
//! 13. **Time base.** One tick is one main-oscillator period. The sub
//!     oscillator is 337.5 ticks at the assumed crystal (U-4420), kept as
//!     a fraction, so a divider change loses no time. A new divider
//!     applies to the whole instruction that writes it (`inferred`).
//! 14. **Waves.** A channel plays 32 four-bit samples, the low half of
//!     each byte first. One sample lasts four main-oscillator periods for
//!     each count of the period register \[4] (U-4440).
//! 15. **Wave registers.** The period and the enable bits are read when a
//!     pass of 32 samples starts, so a pass always ends, and the level at
//!     each sample. A stopped channel holds its last output \[4]. It
//!     starts at once when it is enabled (`inferred`).
//! 16. **DAC.** A write passes only while the DAC is on and the waves and
//!     the noise are off \[4]. It appears at the end of the instruction
//!     that makes it (`inferred`).
//!
//! # Known unknowns
//!
//! - U-4420: the main crystal and the divider the firmware selects.
//! - U-4425: what the reference leaves open on interrupt entry.
//! - U-4426: register-file details of this part.
//! - U-4427: what ends HALT and STOP.
//! - U-4430: LCD timing.
//! - U-4431: the video RAM line length and the picture orientation.
//! - U-4433: how long a DMA copy takes and whether the core stops.
//! - U-4440, U-4441, U-4442: wave rate, noise channel, output levels.
//!
//! # References
//!
//! 1. Sharp, *1996 Microcomputer Data Book*, chapter
//!    "SM8502/SM8503/SM8504/SM8505/SM8506".
//! 2. Sharp, *SM8521 8-Bit Single-Chip Microcomputer* datasheet. Not
//!    obtained; seen as a search snippet only.
//! 3. Project research note, `docs/research/gamecom/README.md`.
//! 4. MAME, `src/mame/tiger/gamecom.cpp`, `gamecom_m.cpp`,
//!    `gamecom_v.cpp`, `gamecom.h` and
//!    `src/devices/cpu/sm8500/sm8500.cpp` at commit
//!    `43299ee947b34307404b8c726a19cefd1357d1ad`,
//!    <https://github.com/mamedev/mame>. Behaviour read; no code taken.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

pub mod clock;
pub mod dma;
pub mod file;
pub mod interrupt;
pub mod lcd;
pub mod mmu;
pub mod sound;
pub mod timer;

#[cfg(test)]
mod tests;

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
