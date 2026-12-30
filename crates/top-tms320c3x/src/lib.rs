// SPDX-License-Identifier: MPL-2.0
//! Texas Instruments `TMS320C3x` floating-point DSP, TMS320C32.
//!
//! # Used in
//!
//! Midway Zeus and Zeus II, including the A-21113 board family. Board
//! selection is single-source \[2]. The chip has no cabinet-specific map.
//!
//! # Overview
//!
//! CLKIN/2 supplies H1. The board clocks the CPU and two DMA channels,
//! supplies external ready and pin levels, and observes individual strobe
//! beats. The instruction path has fetch, decode, operand and execute stages.
//! State includes the word under each stage and unfinished transfers. The
//! following silicon behaviour is official \[1] unless qualified.
//!
//! # Register / port map
//!
//! All addresses are hexadecimal word addresses, register numbers decimal.
//! ```text
//!  0..7   R0..R7 extended   8..15 AR0..AR7       16 DP (page)
//! 17..20  IR0 IR1 BK SP     21..24 ST IE IF IOF  25..27 RS RE RC
//! ST low to high C V Z N UF LV LUF OVM RM - CF CE CC GIE edge PRGW
//! 000000..7fffff STRB0 (MCBL overlays loader ROM on first 4K)
//! 808000/10 DMA0/1   +0 control +4 source +6 destination +8 length
//! 808020/30 timer0/1 +0 control +4 count +8 period
//! 808040 serial      +0 control +2/3 pins +4/5/6 timer +8 TX +c RX
//! 808060/64/68 IOSTRB/STRB0/STRB1 control
//! 810000..82ffff IOSTRB     87fe00..87ffff RAM0 and RAM1 (256 each)
//! 880000..8fffff STRB0      900000..ffffff STRB1
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. In a word or extended register the top byte is a signed exponent.
//!    -128 encodes zero. Below it a sign and 23 or 31 fraction bits
//!    represent a two's-complement significand with the complement of the
//!    sign implicit before the point. Integer writes leave the exponent.
//!    MPYF discards both guard bytes first. RND adds half a single ULP,
//!    ties toward positive infinity. FIX floors. NORM repeats the sign
//!    instead of complementing it before normalization. \[1] ch. 5, §13.6.
//! 2. DP supplies bits 23..16. Both address units use old ARs, with the
//!    first encoded address winning conflicting updates. Stack grows up.
//!    Parallel results see old operands. Opcode fields follow the operation
//!    sheets where the branch summary disagrees. \[1] ch. 6, §13.4–6, App. A.
//! 3. Relative targets use P+1 or P+3. Delay inhibits interrupt acceptance
//!    for three instructions even on a failed condition. Repeat end is
//!    inclusive. RPTS holds its word. Interrupt entry pushes PC and reads
//!    a vector based on IF bits 31..16. An interrupt handler can nest
//!    a block repeat by saving ST, RS, RE and RC and restoring them in
//!    reverse order before RETI. \[1] §§3.1, 7.1–3, especially §7.1.7, ch. 8.
//! 4. Only external instruction reads fill the two 32-word segments.
//!    Freeze allows hits without replacement. A write takes at least two
//!    cycles. SWW selects external, internal, either or both ready signals.
//!    Boot ROM is a board-supplied immutable input, including reset vector,
//!    so the CPU executes the loader and samples the actual interrupt pins.
//!    \[1] §§4.1–3, 10.3–4, 11.2, tables 10-3 and 11-7.
//! 5. H1/2 or external TCLK increments each released timer. A rising status
//!    requests service. DMA read and write may synchronize independently,
//!    with terminal interrupt after the write. Rotation follows §§12.3.5–6
//!    over the conflicting summary table (provisional). \[1] ch. 12.
//!
//! 6. Interlocked peripheral and external reads hold XF0 low and wait
//!    for low XF1. Interlocked stores release XF0. SIGI only handshakes.
//!    The C31/VC33 pin table uses 400000 and FFF000 where the C32 uses
//!    810000 and 900000. \[1] §7.4 and tables 11-1 and 11-7.
//!
//! # Known unknowns
//!
//! - U-6340 Board reset strap, vector units and overlay.
//! - U-6341 DMA rotation and starting with zero count.
//! - U-6342 External timer source and phase.
//! - U-6343 Board waits and bus turnaround.
//! - U-6344 Silicon revision and register extensions.
//! - U-6345 Interrupt entry takes priority over an older ST or IF write
//!   at issue. This differs from the staggered GIE writes in \[1] table 7-10.
//! - U-6346 A DMA address reload during an access is visible immediately
//!   and replaces the automatic step at completion (provisional).
//!
//! The model advances at H1 boundaries. Subcycle pin timing, pipeline
//! refetch conflicts, interrupting a pending interlock, serial framing
//! variants and simultaneous timer writes still need conformance tests.
//! Unspecified power-on data is initialized to zero by convention.
//!
//! # References
//!
//! 1. Texas Instruments, *`TMS320C3x` User's Guide*, SPRU031F, March 2004,
//!    <https://www.ti.com/lit/pdf/spru031f>.
//! 2. `docs/research/midway-zeus/README.md:35–49,55–295,807` and
//!    `docs/research/midway-zeus/plan.md:52–85`.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
// Register slices and two's-complement reinterpretations are intentional.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::enum_glob_use
)]
mod alu;
mod bus;
mod cpu;
pub mod decode;
pub mod float;
mod issue;
mod peripherals;
pub mod regs;
pub use bus::{Access, Beat, BootSource, Pins, Requester, Strobe, Tms320c3xBus};
pub use cpu::{Boundary, Config, Pipeline, Scalars, Tms320c3x};
pub use peripherals::Dma;
pub use regs::Registers;
