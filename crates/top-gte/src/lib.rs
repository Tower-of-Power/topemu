// SPDX-License-Identifier: MPL-2.0
//! Sony Geometry Transformation Engine (GTE), coprocessor 2 of the
//! CXD8530 and CXD8606 CPU packages.
//!
//! # Used in
//!
//! - The first Sony `PlayStation`, every console model. The engine sits in
//!   the CPU package and has no pins of its own.
//!
//! # Overview
//!
//! A fixed-point vector and matrix unit for 3-D geometry and lighting. It
//! has no memory access and no interrupt. The CPU reaches it through the
//! coprocessor-2 instructions: moves to and from its 32 data registers and
//! 32 control registers, and a command instruction whose 25-bit immediate
//! selects one of 22 operations. A command runs for a fixed number of CPU
//! clocks (§11); the CPU waits if it touches the engine earlier. Every
//! command clears FLAG and then records overflow and saturation events in
//! it, so software can test a whole command with one read \[1].
//!
//! This crate has no clock and no bus. The board decodes the coprocessor
//! instructions, calls [`Gte::read_data`], [`Gte::write_data`],
//! [`Gte::read_control`], [`Gte::write_control`] and [`Gte::command`], and
//! charges [`Executed::cycles`] to the CPU.
//!
//! Evidence labels: `doc (psx-spx)` is the community hardware
//! specification \[1], a reverse-engineering write-up backed by hardware
//! tests. Everything below carries that label unless a line says `open`.
//! No emulator source was consulted.
//!
//! # Register / port map
//!
//! Data registers (`MFC2`, `MTC2`, `LWC2`, `SWC2`). "s16" reads
//! sign-extended to 32 bits, "u16" reads zero-extended.
//!
//! | No. | Name | Width | Read and write form |
//! |---:|---|---|---|
//! | 0, 2, 4 | VXY0, VXY1, VXY2 | 2 × s16 | X in bits 15..0, Y in bits 31..16 |
//! | 1, 3, 5 | VZ0, VZ1, VZ2 | s16 | Z |
//! | 6 | RGBC | 4 × u8 | red, green, blue, code; red in bits 7..0 |
//! | 7 | OTZ | u16 | average Z for the ordering table |
//! | 8 | IR0 | s16 | interpolation factor |
//! | 9–11 | IR1, IR2, IR3 | s16 | intermediate vector |
//! | 12–14 | SXY0, SXY1, SXY2 | 2 × s16 | screen X, Y FIFO; plain registers on write |
//! | 15 | SXYP | 2 × s16 | reads SXY2; a write pushes the FIFO (§7) |
//! | 16–19 | SZ0–SZ3 | u16 | screen Z FIFO |
//! | 20–22 | RGB0, RGB1, RGB2 | 4 × u8 | colour FIFO |
//! | 23 | RES1 | 32 | storage only, no function |
//! | 24 | MAC0 | s32 | scalar accumulator |
//! | 25–27 | MAC1, MAC2, MAC3 | s32 | vector accumulator |
//! | 28 | IRGB | 15 | write converts to IR1–IR3; read converts back (§8) |
//! | 29 | ORGB | 15 | read as IRGB; writes ignored |
//! | 30 | LZCS | s32 | source of the leading-bit count |
//! | 31 | LZCR | 6 | count for LZCS, read-only (§9) |
//!
//! Control registers (`CFC2`, `CTC2`), numbered 0 to 31 here and 32 to 63
//! in the documentation.
//!
//! | No. | Name | Width | Contents |
//! |---:|---|---|---|
//! | 0–4 | RT | 9 × s16 | rotation matrix, two elements per word in row order, the ninth alone |
//! | 5–7 | TRX, TRY, TRZ | s32 | translation vector |
//! | 8–12 | LLM | 9 × s16 | light source matrix |
//! | 13–15 | RBK, GBK, BBK | s32 | background colour |
//! | 16–20 | LCM | 9 × s16 | light colour matrix |
//! | 21–23 | RFC, GFC, BFC | s32 | far colour |
//! | 24, 25 | OFX, OFY | s32 | screen offset, 16 fraction bits |
//! | 26 | H | u16 | projection plane distance; reads sign-extended (§9) |
//! | 27 | DQA | s16 | depth-cue coefficient |
//! | 28 | DQB | s32 | depth-cue offset |
//! | 29, 30 | ZSF3, ZSF4 | s16 | average Z scale factors |
//! | 31 | FLAG | 20 | bits 30..12 writable, bit 31 derived, bits 11..0 zero |
//!
//! The ninth element of each matrix reads sign-extended. FLAG bits are
//! named in [`flag`].
//!
//! # Behaviour and quirks
//!
//! 1. **Command word.** Bits 5..0 select the command. Bit 19 (`sf`) shifts
//!    the vector accumulators right by 12 before they are stored. Bit 10
//!    (`lm`) makes the lower saturation bound of IR1–IR3 zero instead of
//!    `-0x8000`. Bits 18..17, 16..15 and 14..13 select the matrix, the
//!    vector and the translation of MVMVA and are ignored by the other
//!    commands. Bits 24..20 are ignored \[1].
//! 2. **Accumulator overflow.** MAC1–MAC3 are computed with 44 bits: a sum
//!    beyond 43 magnitude bits sets the positive or negative overflow flag
//!    of its axis and wraps. The stored register holds the low 32 bits of
//!    the sum after the `sf` shift. MAC0 results are tested against the
//!    32-bit signed range \[1]. This model tests after every addition of a
//!    matrix row and carries the wrapped value on; where a later step has no
//!    register between it and the sum, it uses the 44-bit value (`open`,
//!    U-4512).
//! 3. **IR saturation.** IR1–IR3 take the stored accumulator saturated to
//!    `-0x8000..=0x7fff`, or `0..=0x7fff` with `lm`, and set their flag when
//!    the value moved. IR0 saturates to `0..=0x1000` \[1].
//! 4. **RTPS and RTPT.** For a vector V:
//!    `MAC = (TR * 0x1000 + RT * V) >> (sf * 12)`, IR from MAC, then the
//!    screen Z FIFO is pushed with the unshifted third sum divided by
//!    `0x1000` and saturated to `0..=0xffff`. The projection factor is the
//!    division of §5. `SX2 = (factor * IR1 + OFX) >> 16` and the same for Y,
//!    each saturated to `-0x400..=0x3ff` and pushed on the screen FIFO, with
//!    the sum also stored in MAC0. Last,
//!    `MAC0 = factor * DQA + DQB` and `IR0 = MAC0 >> 12`. The IR3 flag is a
//!    special case: it is set only when the third sum shifted right by 12
//!    leaves the signed 16-bit range, even with `sf` clear, although IR3
//!    itself saturates from MAC3 \[1]. How that rule combines with `lm`, and
//!    whether RTPT runs the depth-cue step for each vector or for the last
//!    only, is `open` (U-4511); this model flags against the signed range
//!    and runs the step once.
//! 5. **Division.** The factor `((H * 0x20000 / SZ3) + 1) / 2` is not an
//!    exact division. If `H >= SZ3 * 2` the result is `0x1ffff` and the
//!    divide overflow flag is set. Otherwise both operands are shifted left
//!    by the leading-zero count of SZ3, a 257-entry table gives a first
//!    reciprocal, two Newton-Raphson steps refine it, and the product is
//!    rounded and limited to `0x1ffff`. The table follows a closed rule,
//!    which [`RECIPROCAL`] uses \[1].
//! 6. **Scalar commands.** NCLIP stores
//!    `SX0*SY1 + SX1*SY2 + SX2*SY0 - SX0*SY2 - SX1*SY0 - SX2*SY1` in MAC0.
//!    AVSZ3 and AVSZ4 store `ZSF * (sum of the last three or all four SZ)`
//!    in MAC0 and that value shifted right by 12, saturated to
//!    `0..=0xffff`, in OTZ. SQR squares IR1–IR3. OP stores the cross
//!    product of IR with the diagonal of RT \[1].
//! 7. **Colour pipeline.** The colour commands are built from five steps:
//!    the light matrix times a normal (`LLM * V`); the background colour
//!    plus the colour matrix times IR (`BK * 0x1000 + LCM * IR`); the
//!    modulation `(R, G, B) * IR << 4`; the depth cue
//!    `MAC + (FC - MAC) * IR0`, whose difference `(FC << 12) - MAC` is
//!    shifted by `sf` and saturated to the signed range whatever `lm`
//!    says; and the colour FIFO push of §8. NCS uses the first two; NCCS
//!    adds the modulation; NCDS adds the depth cue; CC and CDP start from
//!    IR instead of a normal; DCPL is modulation and depth cue; DPCS takes
//!    `RGBC << 16` as base, DPCT the oldest FIFO entry three times, INTPL
//!    `IR << 12`. GPF stores `IR * IR0`; GPL adds the accumulators shifted
//!    back left by the `sf` amount. NCT, NCCT and NCDT run the single
//!    command for V0, V1 and V2 \[1].
//! 8. **Colour FIFO and IRGB.** A push moves RGB1 to RGB0 and RGB2 to RGB1
//!    and stores MAC1–MAC3 divided by 16 and saturated to `0..=0xff` (one
//!    flag per channel) with the code byte of RGBC. A write to IRGB loads
//!    IR1–IR3 with its three 5-bit fields times `0x80`. A read of IRGB or
//!    ORGB returns IR1–IR3 divided by `0x80` and saturated to `0..=0x1f`,
//!    without touching FLAG \[1].
//! 9. **Other register forms.** A write to SXYP moves SXY1 to SXY0 and
//!    SXY2 to SXY1 and stores the value in SXY2. LZCR is the number of
//!    leading bits of LZCS equal to its sign, 1 to 32. H is unsigned in
//!    every calculation, yet reads back sign-extended. A write to FLAG
//!    keeps bits 30..12; bit 31 is always the OR of bits 30..23 and
//!    18..13 \[1].
//! 10. **MVMVA selectors.** Matrix 3 is not a register: the engine uses
//!     `(-R << 4, R << 4, IR0)`, RT13 three times and RT22 three times as
//!     its rows, R being the red byte of RGBC. Translation 2 (the far
//!     colour) is faulty: the far colour and the first product of each row
//!     are added and set flags, including the IR flags as if `lm` were
//!     clear, and the result is then only the sum of the second and third
//!     products \[1].
//! 11. **Duration**, in CPU clocks \[1]:
//!
//!     | Command | Clocks | Command | Clocks | Command | Clocks |
//!     |---|---:|---|---:|---|---:|
//!     | RTPS | 15 | NCDT | 44 | DPCT | 17 |
//!     | NCLIP | 8 | NCCS | 17 | AVSZ3 | 5 |
//!     | OP | 6 | CC | 11 | AVSZ4 | 6 |
//!     | DPCS | 8 | NCS | 14 | RTPT | 23 |
//!     | INTPL | 8 | NCT | 30 | GPF | 5 |
//!     | MVMVA | 8 | SQR | 5 | GPL | 5 |
//!     | NCDS | 19 | DCPL | 8 | NCCT | 39 |
//!     | CDP | 13 | | | | |
//!
//! # Known unknowns
//!
//! - U-4510: results of the 42 unassigned opcodes, and of a command or a
//!   register access issued while a command is still running. This model
//!   leaves every register untouched for an unassigned opcode and has no
//!   notion of a running command; the board owns the wait.
//! - U-4511: RTPS and RTPT flag details: the IR3 flag when `lm` is set, and
//!   whether the depth-cue step runs per vector.
//! - U-4512: where exactly the 44-bit test and the wrap apply inside a
//!   command, and which later steps see the wrapped value.
//! - Power-on register contents are not documented. This model starts with
//!   zeros; no unknown is filed because the firmware writes every register
//!   it uses.
//!
//! # References
//!
//! 1. `psx-spx`, the community hardware specification, "Geometry
//!    Transformation Engine (GTE)":
//!    <https://psx-spx.consoledev.net/geometrytransformationenginegte/>.
//!    Sections used: register summary, command summary and cycle counts,
//!    coordinate, general-purpose and colour calculation commands,
//!    division inaccuracy, FLAG register.
//!
//! The research note with the wider context is
//! `docs/research/psx/README.md`, §1.2.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "register and accumulator arithmetic uses explicit fixed-width bit patterns"
)]

/// Revision of the behaviour this crate implements. A snapshot taken with
/// another revision is refused.
pub const BEHAVIOUR_REV: u16 = 1;

mod command;
mod division;
mod execute;
pub mod flag;
mod gte;
mod registers;
mod state;

pub use command::{Command, Executed, Matrix, Op, Translation, Vector};
pub use division::{RECIPROCAL, divide};
pub use gte::Gte;
pub use state::Snapshot;
