// SPDX-License-Identifier: MPL-2.0
//! Experimental instruction-stepped SH7604 (ADR-0004 §6).
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
pub mod cache;
mod calendar;
pub mod decode;
pub mod dma;
pub mod isa;
mod master;
pub use master::*;
#[cfg(test)]
mod peripheral_tests;
pub mod peripherals;
pub mod pipeline;
mod revision;

/// Revisions of saved SH-2 behaviour, instruction, transfer and DMA continuations.
pub const CONTINUATION_REVISIONS: [u16; 4] = [
    revision::BEHAVIOUR_REV,
    revision::INSTRUCTION_REV,
    revision::TRANSFER_REV,
    revision::DMA_REV,
];
pub mod serial;
pub mod ubc;
