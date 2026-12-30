// SPDX-License-Identifier: MPL-2.0
//! Texas Instruments TMS34010 Graphics System Processor (`TMS34010`).
//!
//! # Used in
//!
//! Midway Y-Unit (*Mortal Kombat* rev 1.0–4.0, 48 MHz `INCLK`), Midway T-Unit
//! (*Mortal Kombat* rev 5.0, *Mortal Kombat II*, 50 MHz `INCLK`), and Midway
//! Wolf Unit (*Mortal Kombat 3*, *Ultimate Mortal Kombat 3*, 50 MHz `INCLK`)
//! \[2]. No board memory, VRAM banking, DMA blitter, or cabinet peripheral is
//! built into this crate.
//!
//! # Overview
//!
//! The TMS34010 is a 32-bit bit-addressable Graphics System Processor (GSP)
//! with a 16-bit little-endian multiplexed local memory bus. External `INCLK`
//! is divided internally by 8 to produce the local machine state clock
//! (`LOCALCLK`, 6.0 MHz at 48 MHz or 6.25 MHz at 50 MHz). Memory spans
//! $2^{32}$ bits (512 MiB) addressed to single-bit granularity; adjacent
//! 16-bit words sit `0x10` bit-addresses apart. Hardware claims below are
//! official \[1] unless qualified.
//!
//! # Register / port map
//!
//! General-purpose registers, status register, and the 28 memory-mapped 16-bit
//! on-chip I/O registers at `0xC000_0000..=0xC000_01FF` (`0x10` bit-address
//! stride) \[1] §§3, 6:
//!
//! ```text
//! A0..A14       15 × 32-bit general-purpose File A registers
//! B0..B14       15 × 32-bit File B registers (implied graphics operands:
//!               B0 SADDR, B1 SPTCH, B2 DADDR, B3 DPTCH, B4 OFFSET,
//!               B5 WSTART, B6 WEND, B7 DYDX, B8 COLOR0, B9 COLOR1,
//!               B10 COUNT, B11 INC1, B12 INC2, B13 PATTRN, B14 TEMP)
//! SP (A15/B15)  32-bit shared stack pointer (grows downward by 0x20/push)
//! PC            32-bit bit address (bits 3:0 always 0)
//! ST            31 N  30 C  29 Z  28 V  25 PB  21 IE
//!               11 FE1  10:6 FS1  5 FE0  4:0 FS0   (reset = 0x0000_0010)
//!
//! C000_0000  0  HESYNC   R/W  Horizontal end sync
//! C000_0010  1  HEBLNK   R/W  Horizontal end blank
//! C000_0020  2  HSBLNK   R/W  Horizontal start blank
//! C000_0030  3  HTOTAL   R/W  Horizontal total (HTOTAL + 1 VCLKs)
//! C000_0040  4  VESYNC   R/W  Vertical end sync
//! C000_0050  5  VEBLNK   R/W  Vertical end blank
//! C000_0060  6  VSBLNK   R/W  Vertical start blank
//! C000_0070  7  VTOTAL   R/W  Vertical total (VTOTAL + 1 scanlines)
//! C000_0080  8  DPYCTL   R/W  15 ENV, 14 NIL, 13 DXV, 12 SRE, 11 SRT,
//!                             10 ORG (0=upper-left, 1=lower-left),
//!                             9:2 DUDATE, 0 HSD
//! C000_0090  9  DPYSTRT  R/W  Display start address loaded into DPYADR
//! C000_00A0 10  DPYINT   R/W  Display interrupt scanline compare
//! C000_00B0 11  CONTROL  R/W  15 CD, 14:10 PPOP, 9 PBV, 8 PBH,
//!                             7:6 W, 5 T, 4 RR, 3:2 RM
//! C000_00C0 12  HSTDATA  R/W  Host interface 16-bit data port
//! C000_00D0 13  HSTADRL  R/W  Host address low 16 bits (bits 3:0 = 0)
//! C000_00E0 14  HSTADRH  R/W  Host address high 16 bits
//! C000_00F0 15  HSTCTLL  R/W  7 INTOUT, 6:4 MSGOUT (CPU); 3 INTIN, 2:0 MSGIN (Host)
//! C000_0100 16  HSTCTLH  R/W  15 HLT, 14 CF, 13 LBL, 12 INCR, 11 INCW, 9 NMIM, 8 NMI
//! C000_0110 17  INTENB   R/W  11 WVE, 10 DIE, 9 HIE, 2 X2E, 1 X1E
//! C000_0120 18  INTPEND  R/W  11 WVP, 10 DIP (clear by writing 0);
//!                             9 HIP, 2 X2P, 1 X1P (level / read-only)
//! C000_0130 19  CONVSP   R/W  Source XY pitch shift: pitch = 1 << (~CONVSP & 0x1F)
//! C000_0140 20  CONVDP   R/W  Dest XY pitch shift:   pitch = 1 << (~CONVDP & 0x1F)
//! C000_0150 21  PSIZE    R/W  Pixel width in bits (1, 2, 4, 8, or 16)
//! C000_0160 22  PMASK    R/W  Plane write-inhibit mask (1 = protected)
//! C000_0170..A0 23..26   —    Reserved (read 0, writes ignored)
//! C000_01B0 27  DPYTAP   R/W  Display VRAM shift-register tap point
//! C000_01C0 28  HCOUNT   R/W  Horizontal video clock counter
//! C000_01D0 29  VCOUNT   R/W  Vertical scanline counter
//! C000_01E0 30  DPYADR   R/W  Display VRAM refresh address
//! C000_01F0 31  REFCNT   R/W  DRAM refresh address counter (bits 15:2)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **256-byte instruction cache** \[1] §4, \[2] §2.4: Organized as 4
//!    segments × 8 subsegments × 4 words (128 × 16-bit words = 256 bytes) with
//!    4-way LRU replacement. Hits retire in 1 machine state; misses fill a
//!    full 4-word subsegment from external memory. Setting `CONTROL.CD`
//!    (bit 15) disables and flushes the cache; writing `1` to `HSTCTLH.CF`
//!    (bit 14) flushes all present bits. Accurate miss penalties prevent
//!    *Ultimate Mortal Kombat 3*'s 17-entry palette ring from overflowing
//!    between `DPYINT` interrupts without any per-title cycle hack
//!    (single-source \[3], `U-6450`).
//! 2. **Pixel-only Shift-Register Transfers (`SRT`)** \[1] §9.10.2, \[2] §2.4:
//!    When `DPYCTL.SRT` (bit 11) is set, only **pixel** accesses (`PIXT`,
//!    `DRAV`, `LINE`, `FILL`, `PIXBLT`) invoke [`Tms34010Bus::to_shiftreg`] /
//!    [`Tms34010Bus::from_shiftreg`]. Ordinary instruction fetches and
//!    non-pixel data accesses (`MOVE`, `MOVB`, stack, vectors, host port)
//!    remain normal local memory cycles.
//! 3. **Immediate and shift operand encodings** \[1] §12:
//!    - `CMPI` (`IW`/`IL`) and `SUBI` (`IW`/`IL`) store the 1's complement of
//!      the immediate value in the instruction stream.
//!    - `ANDI` and `ANDNI` share opcode `0x0B80` (`Rd &= !IL`); assemblers
//!      emit the 1's complement of the mask for `ANDI`.
//!    - `BTST K, Rd` stores the 1's complement of the bit index (`!K & 31`).
//!    - `SRA K`/`SRL K` and `SRA Rs`/`SRL Rs` use the 2's complement of the
//!      5-bit shift count (`(32 - k) & 31`).
//!    - `ADDK`/`SUBK`/`MOVK` encode `K = 0` as `32`; `MOVK` leaves flags
//!      unchanged.
//!    - `SUB`/`SUBB`/`SUBI`/`SUBK`/`CMP`/`CMPI`/`NEG`/`NEGB` set `ST.C = 1`
//!      on borrow (`LO` = `C == 1`, `HS` = `C == 0`).
//!    - `MMTM` maps bit 15 to `R0` and bit 0 to `R15`/`SP` (pushing `R0..R15`
//!      with pre-decrement), whereas `MMFM` maps bit 0 to `R0` and bit 15 to
//!      `R15`/`SP` (popping `R15..R0` with post-increment).
//! 4. **Multiply and divide register pairing** \[1] §12: `MPYS`/`MPYU` take
//!    their `Rs` multiplier width from `FS1`. Even `Rd` writes a 64-bit
//!    product (`Rd` = high, `Rd+1` = low) or divides a 64-bit dividend
//!    (`Rd:Rd+1` → `Rd` = quotient, `Rd+1` = remainder); odd `Rd` performs
//!    32-bit multiply/divide into `Rd` alone.
//! 5. **Pixel processing (`PPOP`), `PMASK`, transparency, and window modes**
//!    \[1] §§7, 11 (p. 170), \[2] §2.4: Supports all 16 Boolean ROPs
//!    (`0x00..=0x0F`, including `0x0B = ~S & D`) and 6 arithmetic pixel ops
//!    (`0x10..=0x15`: `ADD`, `ADDS`, `SUB`, `SUBS`, `MAX`, `MIN`). Transparency
//!    (`CONTROL.T`) tests the **processed** active planes (after colour
//!    expansion for `PIXBLT B`, `PPOP`, and `PMASK`) for zero. Window modes:
//!    `0` = disabled, `1` = pick/hit-detect (inhibit all writes, set `WVP` on
//!    inside hit), `2` = abort `PIXBLT`/`FILL` and set `WVP` if any corner is
//!    outside, `3` = clip silently per pixel.
//! 6. **Interrupts and `ST.PB` resume** \[1] Table 8-1: Priority order is
//!    `RESET > NMI > HI > DI > WV > INT1 > INT2` (internal interrupts outrank
//!    external). Vectors occupy `0xFFFF_FC00..=0xFFFF_FFE0` (`RESET` `FFE0`,
//!    `INT1` `FFC0`, `INT2` `FFA0`, `NMI` `FEE0`, `HI` `FEC0`, `DI` `FEA0`,
//!    `WV` `FE80`, `ILLOP` `FC20`, `TRAP n` `FFE0 - 0x20*n`). Interrupts and
//!    traps load `ST = 0x0000_0010` after saving the interrupted `PC` and `ST`.
//!    This clears N/C/Z/V, IE and PB and selects zero extension for both
//!    fields (16-bit field 0, 32-bit field 1). `RETI` restores `ST` then `PC`.
//!    `TRAP 0` skips both pushes and jumps to the reset vector. See \[1]
//!    §8.5 step 3 (p. 8-6), §8.6 (p. 8-9) and `TRAP` (pp. 12-253–12-254).
//!    `INTPEND.DIP` and `INTPEND.WVP` clear on writing `0`. Interruptible
//!    `PIXBLT`/`FILL`/`LINE` yield per pixel with `ST.PB = 1` and preserve suspended
//!    continuations across nested ISR graphics operations until `RETI`.
//! 7. **Savestate identity (`T340` v1)**: Serializes all registers, 28 I/O
//!    registers, 256-byte cache tags/LRU/words, IRQ/host state, refresh
//!    accumulator, cycle count, active graphics and a length-prefixed stack
//!    of optional continuations, one per saved interrupt frame.
//!
//! # Known unknowns
//!
//! - `U-6450` — exact local memory wait-state counts across Midway Y/T/Wolf
//!   DRAM, VRAM, and ROM regions relative to 256-byte instruction-cache fills.
//! - `U-6451` — exact interrupt-resume granularity (`ST.PB`) and `PMASK`
//!   interaction with arithmetic `PPOP` modes (`ADDS`/`SUBS`/`MAX`/`MIN`).
//! - `U-6452` — exact cycle-level phase of `HCOUNT`, `DPYINT` pending edge,
//!   and `REFCNT` DRAM refresh ticks.
//!
//! # References
//!
//! 1. Texas Instruments, *TMS34010 User's Guide* (SPVU001A, August 1988),
//!    §§2–12 and Appendix A (`official`).
//! 2. `docs/research/midway-mk/README.md` §§1–2 and
//!    `docs/research/midway-mk/plan.md` Waves 1, 3–4.
//! 3. MAME at `7713cf7196a5f412c206117ce2c0d01320e5379f`,
//!    `src/devices/cpu/tms34010/tms34010.cpp:34–40,121–215,570–595,1320–1760`,
//!    `src/devices/cpu/tms34010/tms34010.h:58–125`, and
//!    `src/mame/williams/midwunit_m.cpp:173–195` (`single-source (MAME)`).

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "TMS34010 instructions reinterpret fixed-width 16/32-bit bitfields and signed displacements"
)]

extern crate alloc;

mod alu;
mod bus;
mod cache;
mod cpu;
mod gfx;
mod regs;
mod state;
#[cfg(test)]
mod tests;

pub use bus::{AccessKind, Tms34010Bus};
pub use cache::CacheState;
pub use cpu::{StepOutcome, Tms34010};
pub use gfx::{apply_ppop, conv_pitch_shift, psize_params, xy_to_linear};
pub use regs::{
    CONTROL_CD, CONTROL_PBH, CONTROL_PBV, CONTROL_PPOP_MASK, CONTROL_PPOP_SHIFT, CONTROL_RM_MASK,
    CONTROL_RR, CONTROL_T, CONTROL_W_MASK, CONTROL_W_SHIFT, DPYCTL_DUDATE_MASK, DPYCTL_DXV,
    DPYCTL_ENV, DPYCTL_HSD, DPYCTL_NIL, DPYCTL_ORG, DPYCTL_SRE, DPYCTL_SRT, HSTCTLH_CF,
    HSTCTLH_HLT, HSTCTLH_INCR, HSTCTLH_INCW, HSTCTLH_LBL, HSTCTLH_MASK, HSTCTLH_NMI, HSTCTLH_NMIM,
    HSTCTLL_CPU_MASK, HSTCTLL_HOST_MASK, HSTCTLL_INTIN, HSTCTLL_INTOUT, HSTCTLL_MSGIN_MASK,
    HSTCTLL_MSGOUT_MASK, HostReg, INT_DI, INT_HI, INT_MASK, INT_WV, INT_X1, INT_X2,
    INTPEND_SW_CLEARABLE, IO_BASE, IO_MASK, Interrupt, IoReg, ST_C, ST_FE0, ST_FE1, ST_FS0_MASK,
    ST_FS1_MASK, ST_IE, ST_MASK, ST_N, ST_PB, ST_RESET, ST_V, ST_Z, b_reg, vector,
};
pub use state::{Config, CoreState, GfxContinuation, GfxOpKind, Registers, State};
