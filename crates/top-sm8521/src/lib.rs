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
//! a noise channel and a D/A register, timers, a watchdog, a UART and
//! parallel ports. The specification is Sharp's data sheet (`official`
//! \[2]). Where it is silent the reference emulator is followed
//! (`single-source (MAME)` \[4]), read for this crate and restated here.
//! The noise channel is a set of registers without sound (U-4441), and
//! nothing requests the port interrupt (U-4428).
//!
//! Clock. The main oscillator runs from 1.5 to 10 MHz by the ratings and
//! is drawn at 11.0592 MHz \[2] pp. 6, 18. The sub oscillator runs at
//! 32,768 Hz. The system clock is main/2, /4, /8, /16, /32 or sub/2. The
//! peripherals count the oscillators, not the system clock.
//!
//! # Register / port map
//!
//! Names are those of the data sheet \[2] pp. 21, 22, except IF0 and IF1,
//! which it calls IR0 and IR1.
//!
//! ```text
//! 0010h  IE0   interrupt enable 0      reset 00h
//! 0011h  IE1   interrupt enable 1      reset 00h
//! 0012h  IF0   interrupt request 0     reset 00h
//! 0013h  IF1   interrupt request 1     reset 00h
//! 0014h..0017h  P0..P3   port data     reset 00h (latch)
//! 0019h  SYS, 001Ch SPH, 001Dh SPL, 001Eh PS0, 001Fh PS1: the core
//! 001Ah  CKC   clock control           reset 00h
//! 0020h..0023h  P0C..P3C port control, two bits for a pair of pins:
//!              00 input  01 input, pull-up  10 output  11 open drain
//! 0024h..0028h  MMU0..MMU4
//! 002Bh  URTT  send data (write)       reset FFh
//! 002Ch  URTR  received data (read)    reset 00h
//! 002Dh  URTS  5 receiving, 4 overrun, 3 framing, 2 parity,
//!              1 sender empty, 0 byte received     reset 02h
//! 002Eh  URTC  4 send on, 3 receive on, 2 no parity, 1 odd, 0 two stops
//! 0030h  LCC   7 on, 6 page, 5..4 grey scale, 3..1 clock, 0 normal black
//! 0031h  LCH   5 line of 200 or 160 dots, 4..0 horizontal timing
//! 0032h  LCV   7 blank (read), 5..4 lines (100 160 200), 3..0 blank lines
//! 0034h  DMC   7 start, 4 source rows up, 3 source pixels left,
//!              2..1 mode, 0 overwrite
//! 0035h..003Dh  DMX1 DMY1 DMDX DMDY DMX2 DMY2 DMPL DMBR DMVP
//! 0040h  SGC   7 on, 3 D/A, 2 noise, 1..0 waves
//! 0042h, 0044h  SG0L SG1L   4..0 level
//! 0046h..0049h  SG0TH SG0TL SG1TH SG1TL   time constant, 12 bits
//! 004Ah, 004Ch, 004Dh  SG2L SG2TH SG2TL   noise level and constant
//! 004Eh  SGDA  D/A, 8 bits
//! 0050h  TM0C, 0052h TM1C   7 run, 2..0 prescaler
//! 0051h  TM0D, 0053h TM1D   write the limit, read the count
//! 0054h  CLKT  7 run, 6 minutes, 5..0 seconds (read)
//! 005Eh  WDT   watchdog count (read)
//! 005Fh  WDTC  7 run, 6 interrupt, 3 clear, 2..0 clock   reset 38h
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
//! illegal    101Eh   not maskable, shared with the NMI pin
//!
//! Clock register
//! 7      speed change enable
//! 6      main oscillator stop
//! 5..3   system clock: 000 main/32  001 main/16  010 main/8
//!                      011 main/4   100 main/2   111 sub/2
//! 2      reserved, write 0
//! 1..0   warm-up after STOP: 2^18, 2^17, 2^16, 2^15 main periods
//!
//! Timer count, in main periods: 2, or 512 x 2^n for prescaler n = 1..7
//! Watchdog count: 8192 x 2^n main periods for codes 0..3,
//!                 32 x 2^n sub periods for codes 4..7
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Reset.** The system clock is main/32 after reset, and the chip
//!    waits 2^18 main-oscillator periods in HALT before the first
//!    instruction, at `1020h` \[2] p. 23.
//! 2. **Memory access.** One access to internal or external memory takes
//!    two system-clock cycles \[2] p. 15.
//! 3. **Interrupt scheme.** Two-byte vectors from `1000h`; eight maskable
//!    sources, gated by the master enable in PS1, by one enable bit per
//!    source and by the level mask in PS0; two vectors that cannot be
//!    masked \[2] pp. 23 to 26.
//! 4. **Priority.** A lower vector has a higher priority. The PS0 codes 2
//!    to 7 let the first 7, 6, 5, 4, 3 and 2 sources through \[2] p. 24.
//!    (Note: \[2] p. 11 and \[5] p. 16 repeat `111` twice in the IM table;
//!    \[2] p. 24 gives the clean SM8521 8-level table.) An enabled request
//!    ends HALT and STOP, accepted or not \[2] p. 25.
//! 5. **Timers.** A timer counts main-oscillator periods through a
//!    prescaler, at a rate that the system-clock divider does not change
//!    \[2] p. 31. It starts again from zero when the count reaches the
//!    limit; the timer output toggles on each match \[2] p. 31. A write to
//!    either register clears the count \[4]. Note: \[2] p. 22 lists `TM0C`
//!    initial value as `****0000b` while p. 31 says `0****000b`.
//! 6. **Clock timer.** A counter of 60 seconds from the sub oscillator,
//!    with an interrupt each second or each time it wraps \[2] p. 31.
//!    Stopping it clears the count and the upper eight bits of its 15-bit
//!    prescaler (leaving the low seven bits running). It never reads host
//!    time. The reference counts minutes in minute mode \[4]; the data
//!    sheet's diagram is followed.
//! 7. **Frame layout.** The controller scans the panel by columns: 200
//!    lines of 40 bytes, each byte four pixels from top to bottom, high
//!    bits first. Two pages start at `A000h` and `C000h` \[2] p. 34, \[4].
//!    \[2] p. 34 warns software not to write VRAM directly while the
//!    display is on outside vertical blank.
//! 8. **Grey scale.** The panel has five levels (`White`, `Gray3`, `Gray2`,
//!    `Gray1`, `Black`). \[2] p. 2 describes four gradations as
//!    "interframe elimination" (U-4432). \[2] p. 37 names pixel 0 `Black`
//!    and 3 `White`, whereas the reference \[4] makes 0 lightest and 3
//!    darkest; this crate follows \[4] (issue #4346). LCC bits 5..4 choose
//!    the two middle levels, and bit 0 turns the scale over \[2] p. 37.
//! 9. **MMU.** Each of four 8 KiB windows from `2000h` shows one of 256
//!    pages of the external bus. The first write to MMU0 replaces the
//!    internal ROM at `1000h..1FFFh` with external memory \[2] pp. 45, 46.
//!    \[2] p. 46 notes that the next byte after writing MMU0 is prefetched
//!    from internal ROM, so only a one-byte instruction may follow. The
//!    first write arms `boot_prefetch`: the next opcode fetch in
//!    `1000h..1FFFh` reads internal ROM and clears the flag, while operand
//!    and data reads see external memory immediately. An opcode fetch
//!    outside `1000h..1FFFh`, or taking an interrupt before the next
//!    fetch, clears the flag so it never outlives one instruction
//!    (`inferred` for the interrupt discard, issue #4345).
//! 10. **DMA.** It copies a rectangle of pixels, from video RAM, ROM or
//!     extended RAM to video RAM, or from video RAM to extended RAM.
//!     Each pixel value goes through a palette. Value zero is
//!     transparent unless the overwrite bit is set \[2] pp. 35 to 40.
//!     Note: \[2] p. 40 bullet text reverses `DMPL` bit order (`Bits 7..6`
//!     for color 0), contradicting its own bit diagram (`COL3..COL0`),
//!     Fig. 18, and worked example (`**01****b` maps color 2 via bits
//!     5..4); this crate follows the diagram and example. Lines are 64
//!     bytes in ROM and extended RAM, and 40 or 50 in video RAM. Offsets
//!     wrap inside the 8 KiB page or RAM and the 16 KiB ROM page \[4].
//! 11. **DMA start.** A copy runs once its start bit is set and the core
//!     is in HALT \[2] p. 37. Here it runs all at once and takes no time,
//!     as in the reference (U-4433).
//! 12. **Register file.** A register without a model here, and a
//!     reserved address, reads the last value written \[4].
//! 13. **Clock change.** A write to CKC changes nothing by itself. With
//!     bit 7 set, STOP makes the selection count and the core goes on;
//!     with bit 7 clear, STOP stops the chip \[2] pp. 19, 27. The sub
//!     oscillator is 337.5 main periods, kept as a fraction, so a change
//!     loses no time.
//! 14. **Waves.** A channel plays 32 signed four-bit samples, the low half
//!     of each byte first. One sample lasts the time constant less one, in
//!     main-oscillator periods (\[2] p. 42 writes `Period = fCK(n-1)`)
//!     \[2] pp. 42, 43. \[2] p. 44 requires `MOVW` writes and forbids
//!     constants of 0 and 1. The reference is four times as slow \[4]
//!     (U-4440). See [`sound`] for the phase on a write.
//! 15. **Mixer.** A sample counts 16 steps of the 8-bit D/A converter
//!     times its level over 32, around half the range \[2] pp. 41, 43.
//!     \[2] p. 43 states waveform registers can be read or written only
//!     while their channel is off; this crate blocks writes when enabled
//!     but still allows reads.
//! 16. **D/A register.** It is heard while the output and the D/A bit are
//!     on and the three channels off \[2] p. 41. A sound register counts
//!     from the end of the instruction that writes it (`inferred`).
//! 17. **Watchdog.** An 8-bit counter whose overflow resets the chip or
//!     takes the vector `101Ch` \[2] p. 32. (Errata on \[2] p. 32: the
//!     header calls `WDTC` "read only", contradicting p. 22 Fig. 9-3 R/W
//!     and its own bit descriptions; the `PRS2` diagram labels its input
//!     `fc2` instead of `fc10`, cf. \[2] p. 19 Fig. 8.)
//! 18. **Ports.** A data register reads the pins of its inputs and the
//!     latch of its outputs \[2] p. 29. P37 can also carry the output of
//!     timer 1, which is not modelled (U-4429).
//! 19. **LCD timing.** A line takes its 40 or 50 bytes, times the
//!     controller clock (main/2 to /16), times LCH bits 4..0 plus one. A
//!     picture is the lines and the blank lines of LCV bits 3..0 (\[2]
//!     p. 38 prose says "Bits 4 to 0" by typo; its bit diagram and
//!     `0000B` note give four bits). With no blank lines there is no LCD
//!     interrupt \[2] pp. 37, 38 (U-4430).
//! 20. **UART.** Eight data bits, low bit first, at one bit for each 32
//!     matches of timer 0 (\[2] p. 47 Fig. 25 draws `Timer 0 output / 16`
//!     while the text says `/ 32`; timer output toggles on each match
//!     \[2] p. 31, so 16 full periods equal 32 matches, corroborated by
//!     \[5] p. 70 `TOUT2/16` at 11.0592 MHz). One interrupt marks the end
//!     of a frame in either direction. The receiver holds one byte while
//!     the next comes in \[2] pp. 47 to 50. (Note: \[2] p. 47..48 refers
//!     to `P70/RXD` and `P71/TxD` by copy-paste from \[5]; the SM8521 has
//!     dedicated `RxDB`/`TxDB` pins 50 and 51, \[2] pp. 3, 5.)
//! 21. **STOP.** The main oscillator stops, with everything it drives.
//!     The sub oscillator goes on; RAM, registers and I/O ports remain.
//!     The warm-up follows the wake \[2] pp. 27, 28 Table 4 (only
//!     external and sub-clock/operable-timer interrupts can wake STOP;
//!     p. 28 mentions `PINT0` by copy-paste from \[5]).
//!
//! # Known unknowns
//!
//! - U-4420: the crystal on the board and the divider the firmware selects.
//! - U-4425: what the references leave open on interrupt entry.
//! - U-4426: what write-only and reserved registers read.
//! - U-4428: what requests the port interrupt.
//! - U-4429: when P37 carries the output of timer 1.
//! - U-4430: the refresh rate of a console.
//! - U-4433: how long a DMA copy takes and whether the core stops.
//! - U-4440, U-4441, U-4442: wave rate, noise channel, output filter.
//!
//! # References
//!
//! 1. Sharp, *1996 Microcomputer Data Book*, chapter
//!    "SM8502/SM8503/SM8504/SM8505/SM8506".
//! 2. Sharp, *SM8521 8-Bit Single-Chip Microcomputer (Controller For Hand-
//!    Held Equipment)* data sheet, 56 pages, 1997,
//!    <https://jp.sharp/ic/datasheet/micon/pdf/sm8521.pdf>. SHA-1
//!    `ddc2db232633a036daf5c2937f2ec6a848435a94`.
//! 3. Project research note, `docs/research/gamecom/README.md`.
//! 4. MAME, `src/mame/tiger/gamecom.cpp`, `gamecom_m.cpp`,
//!    `gamecom_v.cpp`, `gamecom.h` and
//!    `src/devices/cpu/sm8500/sm8500.cpp` at commit
//!    `43299ee947b34307404b8c726a19cefd1357d1ad`,
//!    <https://github.com/mamedev/mame>. Behaviour read; no code taken.
//! 5. Sharp, *SM8504/SM8506 8-Bit Single-Chip Microcomputers* data sheet,
//!    76 pp., <https://jp.sharp/ic/datasheet/micon/pdf/sm8500.pdf>, SHA-1
//!    `1b5948e0e4a1fcc40839332567b98bd7c2f0ab18`. Used to cross-check
//!    shared core, UART divider and crystal notes.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

pub mod clock;
pub mod dma;
pub mod file;
pub mod interrupt;
pub mod lcd;
pub mod mmu;
pub mod port;
pub mod sound;
pub mod timer;
pub mod uart;
pub mod watchdog;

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
