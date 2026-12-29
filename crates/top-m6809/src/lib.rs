// SPDX-License-Identifier: MPL-2.0
//! Motorola MC6809 and MC6809E 8-bit microprocessors.
//!
//! # Used in
//!
//! Midway / Williams ADPCM arcade sound board (Midway Y-Unit *Mortal Kombat*
//! rev 1.0–4.0 and Midway T-Unit *Mortal Kombat* rev 5.0), where an `MC6809E`
//! runs at `2.000 MHz` (`8.000 MHz / 4`) driving a Yamaha `YM2151` OPM
//! (`FIRQ`), an OKI `MSM6295` ADPCM synthesizer, an `AD7524` 8-bit DAC, and
//! a host command latch (`IRQ`) \[3]. No board clock, memory map, or
//! peripheral logic is built into this crate.
//!
//! # Overview
//!
//! Big-endian 8-bit microprocessor with a 16-bit address bus, 8-bit data bus,
//! two 8-bit accumulators (`A`, `B`) paired as a 16-bit accumulator (`D`),
//! two 16-bit index registers (`X`, `Y`), two 16-bit stack pointers (`U`,
//! `S`), an 8-bit direct-page register (`DP`), a 16-bit program counter
//! (`PC`), and an 8-bit condition-code register (`CC`). The `MC6809E` variant
//! takes external quadrature clocks (`E` and `Q`) rather than an internal
//! oscillator; instruction semantics, bus cycle counts, registers, and
//! interrupt handling are identical between `MC6809` and `MC6809E` \[1]\[2].
//!
//! Each call to [`M6809::step`] executes one instruction, interrupt entry,
//! reset vector fetch, or single-cycle wait/halt tick and returns the exact
//! number of `E`-clock bus cycles consumed. Every bus read, bus write, and
//! internal cycle invokes the corresponding [`M6809Bus`] method once, so the
//! total callback count matches the returned cycle count \[1]\[2].
//!
//! All architectural claims below are `official` \[1]\[2] unless qualified.
//!
//! # Register / port map
//!
//! ```text
//! Register   Width   Description
//! A, B        8-bit  Accumulators; paired big-endian as D = (A << 8) | B
//! X, Y       16-bit  Index registers
//! U          16-bit  User stack pointer (pre-decrement push, post-increment pull)
//! S          16-bit  Hardware stack pointer (interrupts, JSR/BSR, PSHS/PULS)
//! DP          8-bit  Direct page base (direct EA = (DP << 8) | imm8); cleared on RESET
//! PC         16-bit  Program counter; loaded from $FFFE:$FFFF on RESET
//! CC          8-bit  E F H I N Z V C (bits 7..0)
//!                      7 E  Entire state stacked (1 = full 12-byte frame, 0 = fast FIRQ)
//!                      6 F  FIRQ mask (1 = masked; set on RESET, NMI, SWI, FIRQ)
//!                      5 H  Half-carry (bit 3 -> 4 on 8-bit ADD/ADC)
//!                      4 I  IRQ mask (1 = masked; set on RESET, NMI, SWI, FIRQ, IRQ)
//!                      3 N  Negative (sign bit of result)
//!                      2 Z  Zero (result == 0)
//!                      1 V  Signed two's-complement overflow
//!                      0 C  Carry / unsigned borrow
//!
//! Vector     Addr    Source
//! SWI3       $FFF2   Software interrupt 3 (0x11 0x3F); leaves F and I unchanged
//! SWI2       $FFF4   Software interrupt 2 (0x10 0x3F); leaves F and I unchanged
//! FIRQ       $FFF6   Fast IRQ (active-low level, masked by F); clears E, stacks PC + CC only
//! IRQ        $FFF8   Maskable IRQ (active-low level, masked by I); sets E, stacks full state
//! SWI        $FFFA   Software interrupt (0x3F); sets E, F, I, stacks full state
//! NMI        $FFFC   Non-maskable IRQ (falling edge, armed after first load of S); sets E, F, I
//! RESET      $FFFE   Hardware reset; clears DP, sets F and I, disarms NMI
//!
//! Bus status BA  BS  State
//!            0   0   Normal running
//!            0   1   Interrupt or reset acknowledge
//!            1   0   SYNC acknowledge (waiting for interrupt edge/level)
//!            1   1   HALT / bus grant
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Reset and NMI arming.** Hardware reset clears `DP = 0`, sets
//!    `CC.F = 1` and `CC.I = 1`, clears `SYNC`/`CWAI` waits, disarms `/NMI`,
//!    and loads `PC` from `$FFFE:$FFFF` \[1]\[2]. `/NMI` is negative-edge
//!    triggered and remains inhibited after reset until software explicitly
//!    loads `S` (`LDS`, `LEAS`, `TFR -> S`, `EXG <-> S`, `PULU S`) \[1]\[2].
//!    Falling edges while disarmed are not latched.
//! 2. **Stack layout and push/pull order.** Both `S` and `U` grow downward
//!    and point to the most recently pushed byte. Pushing writes 16-bit
//!    registers low byte first, high byte second so memory holds big-endian
//!    words. `PSHS`/`PSHU` push in order `PC, U/S, Y, X, DP, B, A, CC` (bit 7
//!    down to bit 0 of the postbyte); `PULS`/`PULU` pull in the reverse order
//!    (`CC` through `PC`) \[2]. Each takes `5 + N` cycles for `N` bytes
//!    transferred.
//! 3. **FIRQ fast frame and `RTI`.** `FIRQ` clears `CC.E = 0` and pushes only
//!    `PC` (2 bytes) and `CC` (1 byte), then sets `CC.F = 1` and `CC.I = 1`
//!    (10 cycles total). `IRQ`, `NMI`, `SWI`, `SWI2`, `SWI3`, and `CWAI` set
//!    `CC.E = 1` and push all 12 bytes (`PC, U, Y, X, DP, B, A, CC`) (19
//!    cycles for `NMI`/`IRQ`/`SWI`, 20 for `SWI2`/`SWI3`). `RTI` pulls `CC`
//!    first, then restores either the remaining 11 bytes (`E = 1`, 15 cycles)
//!    or only `PC` (`E = 0`, 6 cycles) \[1]\[2].
//! 4. **`CWAI` and `SYNC` wakeup.** `CWAI #imm` immediately ANDs `CC` with
//!    `imm`, sets `E = 1`, pushes the full 12-byte register frame onto `S`,
//!    and waits until an unmasked interrupt (`NMI`, unmasked `FIRQ`, or
//!    unmasked `IRQ`) arrives; on wakeup it masks flags and fetches the vector
//!    without pushing a second time (so even `FIRQ` waking `CWAI` leaves a
//!    full `E = 1` frame on the stack) \[2]. `SYNC` halts execution (`BA=1,
//!    BS=0`) until **any** interrupt input (`NMI`, `FIRQ`, or `IRQ`) becomes
//!    active, even when masked: if the waking interrupt is masked, execution
//!    resumes at the next instruction without vectoring; if unmasked, the
//!    interrupt is serviced normally \[1]\[2].
//! 5. **Indexed addressing modes and cycle penalties.** Postbytes with bit 7
//!    clear encode a 5-bit signed offset (`-16..=+15`, +1 cycle, never
//!    indirect). Postbytes with bit 7 set select `,R` (+0), `A,R`/`B,R` (+1,
//!    signed), `D,R` (+4), `,R+`/`,-R` (+2), `,R++`/`--R` (+3), `n8,R` (+1),
//!    `n16,R` (+4), `n8,PC` (+1), `n16,PC` (+5), and extended indirect
//!    `[n16]` (`pb & 0x1F == 0x1F`, +5). Setting indirect bit 4 adds +3 cycles
//!    (pointer dereference) to the register-based modes \[1] Table 1, \[2].
//!    PC-relative offsets are added to `PC` **after** fetching the offset
//!    bytes.
//! 6. **Flag subtleties.**
//!    - `LEAX` and `LEAY` update `Z` (`reg == 0`) and leave all other flags
//!      unchanged; `LEAS` and `LEAU` do not affect any flags \[2].
//!    - `ABX` adds unsigned `B` to `X` without modifying any flags \[2].
//!    - `MUL` multiplies unsigned `A * B` into `D`, sets `Z = (D == 0)` and
//!      `C = (B & 0x80 != 0)` (bit 7 of low byte `B`), and leaves `N`, `V`,
//!      `H` unchanged \[2].
//!    - `SEX` sign-extends `B` into `A`, updates `N` and `Z` from `D`, and
//!      leaves `V`, `C`, `H` unchanged \[2].
//!    - `LSR`, `ROR`, and `ASR` do **not** affect `V` on the MC6809 (unlike
//!      the MC6800/MC6801); only `ASL`/`LSL` and `ROL` update
//!      `V = old_bit7 ^ old_bit6` \[2].
//!    - `COM` always sets `C = 1` and clears `V = 0`; `CLR` clears `N`, `V`,
//!      `C` and sets `Z = 1`, and memory `CLR` performs a dummy read of the
//!      target address before writing `0` \[2].
//!    - `DAA` adjusts `A` using `H`, `C`, and nibble bounds; it sets `C` if
//!      the BCD addition produces a carry out of bit 7 and never clears an
//!      already-set `C` (`V` and `H` are officially undefined and left
//!      unchanged here) \[2].
//!    - `ADDD`, `SUBD`, and 16-bit compares (`CMPD/X/Y/U/S`) do not affect
//!      `H` \[2].
//! 7. **Mixed-size `TFR` / `EXG` and undefined codes (consensus \[4]\[5]).**
//!    Officially `TFR` and `EXG` require matching register widths \[2]. On
//!    real MC6809 silicon, transfers pass through the 16-bit internal bus:
//!    reading an 8-bit register (`A`, `B`, `CC`, `DP`) onto the 16-bit bus
//!    pulls the high byte to `0xFF` (`0xFF00 | val8`), reading an unassigned
//!    register code (`6, 7, 12..15`) yields `0xFFFF`, writing to an 8-bit
//!    register takes the low byte (`val16 as u8`), and writing to an
//!    unassigned register code is a no-op \[4]\[5].
//! 8. **Page prefixes (`0x10`, `0x11`) and unassigned opcodes (consensus
//!    \[2]\[4]).** Valid page-2 (`0x10`) and page-3 (`0x11`) opcodes add 1
//!    cycle for the prefix fetch (`L*` conditional long branches take 5 cycles
//!    not taken, 6 cycles taken). Unassigned page-2/3 opcodes fall through to
//!    their page-0 behaviour (+1 prefix cycle), with `0x10 0x20` acting as an
//!    unconditional 6-cycle `LBRA`. Repeated `0x10`/`0x11` prefix bytes keep
//!    the first page selected (bounded to prevent non-termination on hostile
//!    streams). Unassigned base-page opcodes execute deterministically as
//!    2-cycle `NOP`s without panicking.
//!
//! # Known unknowns
//!
//! - Exact analog timing of `SYNC` minimum 3-cycle interrupt pulse
//!   qualification and sub-cycle `E`/`Q` bus phasing are abstracted to whole
//!   `E`-clock cycles (sufficient for the Williams ADPCM sound board \[3]).
//! - Undocumented base-page opcodes (`0x01`, `0x02`, `0x14`, `0x15`, `0x3E`,
//!   etc.) and undefined `H`/`V` flag bits on `SUB`/`SBC`/`CMP`/`NEG`/`DAA`
//!   follow clean deterministic defaults; no Williams/Midway sound ROM relies
//!   on them.
//! - Board-level Williams ADPCM unknowns live in `U-6470..U-6472` \[3].
//!
//! # References
//!
//! 1. Motorola, *MC6809 / MC6809E 8-Bit Microprocessing Unit Data Sheet*
//!    (ADI-814 / ADI-815, 1981), pin descriptions, Table 1 (indexed cycles),
//!    and instruction timing tables.
//! 2. Motorola, *MC6809–MC6809E Microprocessor Programming Manual*
//!    (M6809PM/AD, 1981), §§1–6 and Appendix A/F (instruction set, flags,
//!    stack frames, `CWAI`/`SYNC`, opcode maps).
//! 3. `docs/research/midway-mk/README.md:196–234` and
//!    `docs/research/midway-mk/plan.md:38–88` (Williams ADPCM sound board,
//!    chunk `M689`).
//! 4. Darren Atkinson, *Motorola 6809 and Hitachi 6309 Programming Reference*
//!    (silicon-tested `TFR`/`EXG` mixed-size and undefined register codes).
//! 5. Ciaran Anscomb, *`XRoar`* MC6809 hardware test notes (`6809.org.uk`) and
//!    MAME `src/devices/cpu/m6809/m6809.cpp` (commit
//!    `7713cf7196a5f412c206117ce2c0d01320e5379f`), consensus on `TFR`/`EXG`
//!    `$FF` high-byte pull-up and `DAA` carry retention.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod alu;
mod cpu;
mod indexed;

#[cfg(test)]
mod tests;

pub use alu::{CC_C, CC_E, CC_F, CC_H, CC_I, CC_N, CC_V, CC_Z};
pub use cpu::{
    BusStatus, M6809, M6809Bus, M6809Config, M6809State, Registers, VEC_FIRQ, VEC_IRQ, VEC_NMI,
    VEC_RESET, VEC_SWI, VEC_SWI2, VEC_SWI3, Variant, WaitState,
};
