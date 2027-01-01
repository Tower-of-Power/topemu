// SPDX-License-Identifier: MPL-2.0
//! Motorola MC6801U4 and MC6803, and Hitachi HD6801V0P microcontrollers.
//!
//! # Used in
//!
//! Gakken Compact Vision TV Boy cartridges. The part is a property of the
//! cartridge, including its mask program. Board fit is single-source \[3].
//! This chip implements expanded multiplexed mode 6, the working strap
//! configuration in \[4]. The board supplies memory and electrical inputs.
//! The MC6803 is the sound CPU of Irem arcade boards \[6].
//!
//! # Overview
//!
//! An eight-bit execution unit, 16-bit address generator, parallel ports,
//! free-running timer and asynchronous serial interface share E, derived
//! by dividing the oscillator by four. A is the high half of D, B the low
//! half. X, SP and PC are 16 bits. Words in memory are big-endian. CCR
//! reads as 11HINZVC. I masks IRQ, H records the carry out of bit 3.
//! Hardware claims are official \[1] pp. 3-137–170 and \[2] pp. 867–892
//! unless qualified. One [`M6801::clock`] advances one oscillator period.
//! Inspect [`M6801::signals`] before advancing. Transfer external data
//! exactly once, at [`Phase::Sample`], only for [`Target::External`].
//!
//! # Register / port map
//!
//! Hexadecimal addresses, bit fields in descending order. See \[1] Fig. 16,
//! Tables 4–5 and pp. 3-152–159, \[2] Fig. 20 and pp. 876–881.
//!
//! ```text
//! 0000,01 W    P1, P2 direction (1 drives, 0 receives)
//! 0002,03 RW   P1, P2 data (P2 reads mode 110 above P24..20)
//! 0004,06,0F   external in mode 6 (P3 is the multiplexed bus)
//! 0005,07 W/R  P4 address enables / pins
//! 0008    RW   TCSR  ICF1 OCF1 TOF EICI1 EOCI1 ETOI IEDG1 OLVL1
//! 0009–0A R    counter (V0P write to 09 presets FFF8)
//! 000B–0C RW   compare 1
//! 000D–0E R    capture 1
//! 0010    W    RMCR  EBE(U4) --- CC1 CC0 SS1 SS0
//! 0011    RW   TRCSR RDRF ORFE TDRE RIE RE TIE TE WU
//! 0012,13 R/W  receive / transmit data
//! 0014    RW   standby status, RAM enable, six unused bits read high
//! 0015–16 R    alternate counter       [15–1F U4 only, reserved on V0P]
//! 0017    RW   TCR1  OE3..1 IEDG2..1 OLVL3..1
//! 0018    RW   TCR2  EICI2..1 EOCI3..1 ETOI 11
//! 0019    R    TSR   ICF2..1 OCF3..1 TOF 11
//! 001A–1D RW   compares 2 and 3
//! 001E–1F R    capture 2
//! 0040–7F RW   U4 RAM extension
//! 0080–FF RW   RAM on both parts
//! F000–FFFF R  4096-byte mask ROM
//! FFF0..FFFE   SCI, overflow, compare, capture, IRQ1, SWI, NMI, reset
//! other        external, including RAM when disabled
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Reset release with P22..20 = 110 selects mode 6. Start with inputs,
//!    RAM enabled, I set, timer zero, comparisons FFFF, OE1 set and TDRE
//!    set. A warm reset keeps RAM and standby status. The first two bus
//!    cycles here are the vector pair after reset qualification. P3 presents
//!    low address at falling AS, floats for turnaround, then transfers data
//!    during E high. P4 drives only the enabled upper address bits, pulled
//!    high elsewhere unless externally held low. \[1] Figs. 7, 16, 19,
//!    pp. 3-140–141, 3-152–153, \[2] pp. 867–871, 876, 895.
//! 2. There are 220 normal encodings. Inherent instructions read the next
//!    PC without consuming it. Relative branches add a signed displacement
//!    to the advanced PC, indexed operands add an unsigned byte to X.
//!    Direct addresses start in page zero. Extended and immediate words
//!    consume two bytes. Indexed calculation, branch completion and extra
//!    word arithmetic cycles read FFFF. Memory unary operations interpose
//!    that read before writeback. TST substitutes a second FFFF read.
//!    Calls read the target before stacking return PC, low byte first.
//!    Test codes 4E and 5E count addresses until reset. \[1] Tables 8–14,
//!    \[2] Tables 7–13.
//! 3. Byte addition sets HNZVC. Subtraction, including CPX at word width,
//!    sets NZVC with C meaning borrow. Loads, stores and logical results
//!    set NZ and clear V. INC and DEC preserve C. Shift V is N xor C.
//!    MUL sets only C from product bit 7. DAA adjusts each decimal digit
//!    using H and C. INX and DEX touch only Z. \[1] Tables 9–12, \[2]
//!    Tables 7–10.
//! 4. At instruction end, edge-latched NMI precedes level IRQ1, capture,
//!    compare, overflow and SCI. U4 defers NMI until LDS or TXS. CLI uses
//!    the old mask for this decision, TAP inhibits one decision. Interrupt
//!    entry reads PC twice, pushes PC, X, A, B and the old CCR downwards,
//!    reads the free stack location and vectors with I set. SWI supplies
//!    its own vector. WAI stacks once and repeats the free-location read
//!    until wakeup. RTI pulls the frame in reverse. \[1] Figs. 17–19,
//!    Table 14, \[2] pp. 867–868, 890–892.
//! 5. Compare at E low, except for one cycle after a high-byte write.
//!    Matches latch levels independently of flags. P21, P11 and P12 require
//!    both direction and output enable. Capture P20 and (U4) P10 on the
//!    second falling E after a selected edge, including U4 output changes.
//!    On V0P the edge detector can still see an external low with P20
//!    configured for high output. Follow the specific input-capture
//!    footnote in \[2] p. 877 over the general DDR rule on p. 878.
//!    Read status with a flag set before touching its data register to
//!    acknowledge it. Read capture high, write either compare byte, read
//!    09 for overflow. Alternate reads leave overflow alone. TCSR aliases
//!    the U4 primary controls and flags. \[1] pp. 3-153–157, \[2] pp. 877–878.
//! 6. SCI sends nine marks on enable, then start, eight bits LSB first
//!    and stop. Clock selections are U4 biphase (V0P unused), internal
//!    NRZ, internal NRZ with P22 clock out, external NRZ at eight input
//!    edges per bit. P23 receives and P24 transmits. U4 forces DDR bits
//!    even after release. Read status before consuming data or filling
//!    the transmitter. Wake on eleven marks (ten on V0P). \[1] Tables 6–7,
//!    Fig. 23 and pp. 3-157–160, \[2] pp. 878–881.
//! 7. Both manuals mark TRCSR bits 0–4 writable and describe automatic
//!    WU clearing (\[1] p. 3-158, \[2] pp. 878–879). They do not specify
//!    an ignored zero write. Follow \[5] for software clearing WU and for
//!    high readback of the six unused RAM control bits marked X in
//!    \[1] p. 3-153 and \[2] p. 881 (single-source, MAME).
//! 8. The MC6803 has no mask ROM, so F000–FFFF and the vectors are external.
//!    P22..20 = 010 selects mode 2: RAM at 0080–00FF, P3 the multiplexed bus
//!    and P4 always A15..8. Addresses 0004–0007 and 000F are external, and P2
//!    reads mode 010 above P24..20. One compare and one capture channel, a
//!    counter write presets FFF8, and NMI is accepted from reset.
//!    Single-source \[6]. Serial details follow the U4, without its second
//!    divider row. Mode 3, without internal RAM, is outside this model.
//!
//! # Known unknowns
//!
//! The dossier \[4] has no allocated ledger range yet. Q1 covers the mode
//! straps. Q3 covers V0P overflow and acknowledgement. Use FFFF and a
//! compare write per \[2] p. 878 over p. 877 and Table 14. V0P capture
//! latency follows U4 provisionally. Electrical setup margins, serial
//! sampling phase and simultaneous flag races remain unmeasured. Use zero
//! for indeterminate power-on data, FF for reserved/write-only reads and
//! stop execution on the 34 unassigned opcodes without inventing effects.
//!
//! # References
//!
//! 1. Motorola, [MC6801U4 / MC6803U4](https://datasheet.datasheetarchive.com/originals/scans/Scans-107/DSASCANS15-58659.pdf),
//!    Microprocessor Data, pp. 3-131–173.
//! 2. Hitachi, [HD6801V0 / HD6801V5 MCU](https://www.datasheetarchive.com/datasheet/HD6801V0P/Hitachi-Semiconductor?term=hd6801v0&version=1),
//!    DSA-249726, pp. 861–895.
//! 3. [MAME inventory](https://github.com/mamedev/mame/blob/801aa73f243cf457d6fb1b2c6e82e7b2387ebadd/hash/ctvboy.xml#L1-L90),
//!    `801aa73f243cf457d6fb1b2c6e82e7b2387ebadd`, `hash/ctvboy.xml:1–90`.
//! 4. `docs/research/tvboy/README.md:36–141,459–461` and
//!    `docs/research/tvboy/plan.md:149–151`.
//! 5. [MAME MCU registers](https://github.com/mamedev/mame/blob/801aa73f243cf457d6fb1b2c6e82e7b2387ebadd/src/devices/cpu/m6800/m6801.cpp#L2497-L2554),
//!    revision in \[3], `src/devices/cpu/m6800/m6801.cpp:2497–2513,2551–2554`.
//! 6. MAME `f34f02505e32c1993c6a782b6814232cbfc74e36`,
//!    `src/devices/cpu/m6800/m6801.cpp:12–20,255–278,2155–2158` and
//!    `src/mame/irem/irem.cpp:366–371,466–540`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod alu;
mod cpu;
mod mcu;
mod serial;
mod timer;

#[cfg(test)]
mod tests;

pub use alu::Registers;
pub use cpu::Execution;
pub use mcu::{Drive, Inputs, M6801, Phase, Rom, Signals, Snapshot, Target, Variant};
