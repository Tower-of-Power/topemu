// SPDX-License-Identifier: MPL-2.0
//! Texas Instruments TMS9995 (TMS9995NL) 16-bit microcomputer.
//!
//! # Used in
//!
//! Tomy Pyūta Jr. TP 2001, also the Pyūta and Tutor computers. The Jr.
//! photograph identifies the NL part (single-source \[2]). No board clock,
//! memory, interrupt routing or peripheral is built into this crate.
//!
//! # Overview
//!
//! A workspace processor with a 16-bit internal path, eight external data
//! lines, a separate serial communications register unit (CRU), RAM and a
//! decrementer. Four oscillator periods produce one CLKOUT. Each call to
//! [`Tms9995::clock`] advances one CLKOUT and exposes one set of pins.
//! The CPU includes the in-flight transfer and all execution state. Clone
//! it together with the board at any clock boundary to resume there.
//! Hardware claims are official \[1] unless qualified.
//!
//! # Register / port map
//!
//! Hexadecimal byte addresses except for the CRU software addresses
//! (twice the bit index). Masks use numeric significance, TI calls the
//! most significant bit bit 0. \[1] pp. 1–8, 12–13, 15, 21, 25–26.
//!
//! ```text
//! PC        next instruction or extension word, even
//! WP        even base of 16 memory words R0..R15 at WP + 2*n
//! ST        8000 LGT  4000 AGT  2000 EQ  1000 C  0800 OV  0400 OP
//!           0200 X    0020 overflow enable   000F interrupt mask
//! F000–F0FB RAM bytes 0..251                   read/write
//! FFFA–FFFB decrementer live count             read / write reload + live
//! FFFC–FFFF RAM bytes 252..255, NMI WP and PC  read/write
//! other     external memory, including F0FC–FFF9
//! CRU 1EE0  FLAG0 event mode                   read/write
//!     1EE2  FLAG1 enable                       read/write
//! 1EE4..E8  pending INT1, decrementer, INT4    read only
//! 1EEA..FE  FLAG5..15                          read/write
//!     1FDA  macro instruction detection (MID)  read/write
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Word transfers ignore address bit 0 and visit the even byte first.
//!    A register byte uses the high lane. Internal accesses produce one
//!    indication without external data or READY. HOLD cannot split a word
//!    or bit. READY high on RESET release adds one wait per external memory
//!    byte. This follows TI over the opposite polarity reported by \[2].
//!    A held strobe extends the same operation. \[1] pp. 8–14, 16, 28–30.
//! 2. Fetch the following opcode with IAQ before writing a data result.
//!    Writes over that word do not invalidate it. X reads an instruction
//!    without IAQ, with extensions from the calling PC. Branches acquire
//!    the target. Resolve source before destination. Address modes add
//!    0/1/1/3/3 internal clocks for register/indirect/direct/indexed/auto,
//!    plus one per external word. Auto increments by the operand size.
//!    \[1] pp. 32–34, 39–46, 48, 52.
//! 3. C and CB order source against destination, CI register against
//!    literal. Byte compares take parity from the source. Arithmetic uses
//!    carry out (no borrow for subtraction). ABS compares its input. SLA
//!    remembers any sign transition. Zero shift count selects R0's low
//!    nibble, zero there means sixteen. Signed product flags cover all
//!    32 bits. DIVS truncates toward zero, remainder signed like dividend.
//!    Failed division preserves the pair. R15's partner follows it in
//!    memory. \[1] tables 7–9 and pp. 39–46.
//! 4. CRU starts at R12 >> 1 plus a signed displacement for single bits.
//!    Fields advance from the least significant bit, wrapping at 32768.
//!    Counts 1–8 select a byte, 9–15 a word, zero a full word. STCR
//!    zero-fills. Internal bits ignore READY and CRUIN. External control
//!    instructions drive a three-bit code. IDLE waits for an unmasked
//!    request. \[1] pp. 20–26, 43–44, 47.
//! 5. When enabled with a nonzero reload, count every fourth CLKOUT or
//!    every falling INT4/EC edge. Event mode removes level 4. At zero,
//!    latch level 3 and reload. For a byte load duplicate the written
//!    byte (single-source \[3], unspecified other lane in \[1] p. 13).
//! 6. In priority order, vector and new mask are RESET 0000/0, MID
//!    0008/1, NMI FFFC/0, INT1 0004/0, overflow 0008/1, decrementer
//!    000C/2 and INT4 0010/3. Only the last four need mask >= level.
//!    INT1 and INT4 latch pulses, NMI must be active at a boundary and
//!    must release to rearm. MID opcodes trap independently of the CRU
//!    flag. Inhibit interrupts for one handler instruction except RESET
//!    and NMI following MID. BLWP and XOP inhibit maskable requests only.
//!    Save WP, PC, ST in new R13–15 before clearing ST bits 7–11 on
//!    interrupt or XOP. XOP also saves the operand address in R11 and
//!    sets X. RTWP restores ST, PC, WP. RESET clears ST, requests, mode,
//!    enable and MID, preserving RAM. \[1] pp. 15–20, 38, 41–42, 46–47.
//! 7. Charge the closing fetch to the current instruction. A takes 4
//!    clocks on chip, 5 with external code or 8 fully external. Each
//!    external byte adds its own waits. External instructions and CRU
//!    use two clocks plus waits per strobe. Interrupt entry takes 14
//!    clocks plus external costs. MPY takes 23 on chip, 28 fully external
//!    after revision B or 29 through B. DIV/DIVS use the documented
//!    successful upper bounds 28/33 on chip. \[1] pp. 47–53, tables 8–11.
//!
//! # Known unknowns
//!
//! See \[2] §9. U-5820 covers the
//! reset strap, internal strobes and clock phase. Placement of internal
//! work between transfers, the timer divider phase and the extra revision
//! B MPY clocks are model conventions. TI gives no address for that extra
//! access or partial-quotient timing formula. U-5825 covers the fitted mask,
//! byte loads and interrupt coincidences. Default to later MPY timing
//! with overflow trapping off per TI's erratum. U-5826 includes cold RAM
//! contents, modelled as zero. Chunk `T995` v1 includes RAM and the
//! complete CLKOUT continuation. The board retains external data and READY.
//!
//! # References
//!
//! 1. Texas Instruments, *TMS9995 16-Bit Microcomputer Data Manual*,
//!    printed pp. 1–26, 28–53, 55 (`WHTech` scan),
//!    <https://ftp.whtech.com/datasheets%20and%20manuals/Datasheets%20-%20TI/TMS9995.pdf>.
//! 2. `docs/research/pyuta-jr/README.md:22–29,48–152,439–452,461,484`
//!    and `docs/research/pyuta-jr/plan.md`, M1.
//! 3. MAME at `43299ee947b34307404b8c726a19cefd1357d1ad`,
//!    `src/devices/cpu/tms9900/tms9995.cpp:1361–1377,1678–1684,1940–1965`,
//!    as surveyed in \[2] (M7).
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod alu;
mod bus;
mod cpu;
mod decode;
mod peripherals;

pub use alu::{AGT, CARRY, EQ, LGT, MASK, OV, OV_ENABLE, PARITY, X};
pub use bus::{Access, Control, Cycle, External, Lines, Phase, Reply, Width};
pub use cpu::{Boundary, Config, Registers, Scalars, Tms9995};
pub use decode::{Op, decode};
pub use peripherals::Interrupt;
