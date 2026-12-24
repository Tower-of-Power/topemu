// SPDX-License-Identifier: MPL-2.0
//! `top-arm-v6` — the `ARMv5TE` and `ARMv6` additions over the `ARMv4T` core of `top-arm`.
//!
//! # Overview
//!
//! The Zeebo's application processor is an ARM11 core (`ARMv6`, Thumb, DSP extensions, no
//! VFP; `docs/research/zeebo/README.md` §2.1 and §6). `top-arm` implements `ARMv4T`. This
//! crate holds what the two later generations add, in a form that needs no CPU state:
//!
//! - [`psr`]: the status-register fields that did not exist in `ARMv4T`.
//! - [`decode`]: one row per added instruction (mask, value, first architecture level).
//! - [`disasm`]: the text of the added instructions, for debuggers.
//! - [`sat`]: saturating arithmetic and the sticky Q flag.
//! - [`simd`]: the parallel add and subtract family and the GE flags.
//! - [`bits`]: byte reversal, extension, packing, selection, absolute differences.
//! - [`mul`]: the 16 × 16, 32 × 16 and dual 16-bit multiplies.
//!
//! It is a staging crate. Plan decision D3 puts these levels inside `top-arm` behind an
//! architecture-level parameter (ticket A-01, KERNEL-GAP 4); until the guardian schedules
//! that, nothing here is wired to a CPU.
//!
//! # Numbered quirks
//!
//! 1. Q is sticky: an instruction can set it and only a write to the status register clears
//!    it. Functions here return "saturated" and the caller ORs it in.
//! 2. Only the plain signed and unsigned parallel forms write GE. The saturating and halving
//!    forms leave GE alone ([`simd::parallel`] returns `None` for them).
//! 3. A 16-bit lane writes its GE bit twice (bits 1:0 or bits 3:2), so `SEL` moves whole
//!    halfwords after a 16-bit operation.
//! 4. `QDADD` and `QDSUB` saturate twice (the doubling, then the sum); either sets Q.
//! 5. An extend instruction with `Rn` = 15 is the form without accumulate, not a read of PC.
//! 6. `PKHTB` and `SSAT`/`USAT` with an arithmetic shift amount of 0 mean a shift by 32.
//! 7. GE of an unsigned subtraction means "no borrow". DDI 0100I agrees on its `USUB16` and
//!    `USUB8` pages but prints the opposite on its `UADDSUBX` and `USUBADDX` pages
//!    (A4.1.120, A4.1.142). DDI 0406C (A8.8.246, `UASX`) sets GE when the difference is not
//!    negative, so the two pages are taken as misprints.
//! 8. The core in this machine has no VFP: every coprocessor 10 and 11 instruction takes the
//!    undefined trap (research note §2.1).
//!
//! # Known unknowns
//!
//! - U-5401: core revision. The `ARMv6K` rows are marked [`decode::Level::V6K`] and stay
//!   undefined unless the profile enables them.
//! - U-5400: whether an applet runs privileged. `CPS`, `SETEND`, `SRS` and `RFE` are listed
//!   for decode but have no semantics here.
//! - U-5403: no public vector set was found for these additions. Every function was read
//!   against the pseudo-code of its page in DDI 0100I, chapter A4 (the only departure is
//!   quirk 7), and the unit tests take their values from there. How the encodings were
//!   checked is in [`decode`]. Nothing was compared with a real core.
//!
//! # References
//!
//! - ARM Ltd, *ARM Architecture Reference Manual* (DDI 0100I): part A chapter A2
//!   (programmer's model: Q, GE, E, A, J), chapter A3 (instruction-set encoding), chapter A4
//!   (instruction descriptions and pseudo-code), chapter A7 (Thumb instructions).
//! - ARM Ltd, *ARM Architecture Reference Manual, ARMv7-A and ARMv7-R edition* (DDI 0406C):
//!   chapter A8, for quirk 7 and the `ARMv6K` encodings.
//! - ARM Ltd, *ARM1136JF-S and ARM1136J-S Technical Reference Manual* (DDI 0211):
//!   programmer's model.
//! - `docs/research/zeebo/README.md` §6; `docs/research/zeebo/plan.md` D3, D4, phase A.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_lossless,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    reason = "register arithmetic masks and reinterprets 32-bit words on purpose; \
              operand names follow the instruction formats"
)]

pub mod bits;
pub mod decode;
pub mod disasm;
pub mod mul;
pub mod psr;
pub mod sat;
pub mod simd;

#[cfg(test)]
mod tests;
