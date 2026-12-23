// SPDX-License-Identifier: MPL-2.0
//! MADAM channel 8 services the bidirectional player-port word register.
//!
//! `0x0570/574/578/57C` hold receive address, count, send address and refresh
//! address. Count is bytes minus four. The refresh slot is independently
//! readable and writable. It is not a PBUS reload descriptor.
//!
//! 1. `MCTL[15]` admits one word per free PBUS slot. A grant reserves two
//!    B-ticks; addresses and count advance only at its effect.
//! 2. The final beat clears the gate and reports completion to CLIO INT1 bit
//!    0. Serial shifting of the last word can continue after that edge.
//! 3. Receive and send use aligned physical RAM addresses. The guest can
//!    rewrite the aligned descriptors for subsequent effects. A negative
//!    count or a cleared gate cancels a held grant.
//!
//! References: MADAM notes 12–13 (`lib.rs:532–597`), PBUS §2
//! (`top-machine-tdo/src/pbus.rs:380–487`), ADR-0026 tie order. Exact silicon
//! arbitration and serial timing remain under U-1038 and U-1070.

use crate::{
    Madam, mctl,
    state::{
        COLD_PBUS_LEN, DMA_PBUS_DST_INDEX, DMA_PBUS_LEN_INDEX, DMA_PBUS_SRC_INDEX, MadamState,
    },
};

const SIGN: u32 = 1 << 31;

/// A committed channel 8 transfer between RAM and the PBUS link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PbusBeat {
    /// Physical receive address.
    pub destination: u32,
    /// Physical send address.
    pub source: u32,
    /// Whether this beat exhausts the descriptor.
    pub complete: bool,
}

impl MadamState {
    #[must_use]
    pub(crate) const fn valid_pbus(&self) -> bool {
        let stack = &self.dma_stack;
        let aligned =
            (stack[DMA_PBUS_DST_INDEX] | stack[DMA_PBUS_SRC_INDEX] | stack[DMA_PBUS_LEN_INDEX])
                .trailing_zeros()
                >= 2;
        aligned
            && match self.pbus_effect {
                Some(effect) => self.pbus_requested() && effect != u64::MAX,
                None => true,
            }
    }

    /// Whether channel 8 is enabled and has a nonnegative remaining count.
    #[must_use]
    pub const fn pbus_requested(&self) -> bool {
        self.mctl & mctl::PBUS_DMA != 0 && self.dma_stack[DMA_PBUS_LEN_INDEX] & SIGN == 0
    }

    /// Effect edge of the held channel 8 grant.
    #[must_use]
    pub const fn pbus_effect(&self) -> Option<u64> {
        self.pbus_effect
    }
}

impl Madam {
    pub(crate) fn write_pbus_word(&mut self, offset: u32, value: u32) {
        let index = ((offset - 0x0400) / 4) as usize;
        self.state.dma_stack[index] = if offset == 0x057C { value } else { value & !3 };
        if offset == 0x0574 && value & SIGN != 0 {
            self.state.pbus_effect = None;
        }
    }

    /// Acquires a free channel 8 slot with the specified effect edge.
    /// Returns whether a grant was accepted.
    #[must_use]
    pub fn grant_pbus(&mut self, effect: u64) -> bool {
        if self.state.pbus_requested()
            && self.state.active_dma_effect().is_none()
            && effect != u64::MAX
        {
            self.state.pbus_effect = Some(effect);
            true
        } else {
            false
        }
    }

    /// Commits the held channel 8 grant at its effect edge.
    #[must_use]
    pub fn commit_pbus(&mut self, at: u64) -> Option<PbusBeat> {
        if self.state.pbus_effect != Some(at) {
            return None;
        }
        self.state.pbus_effect = None;
        let stack = &mut self.state.dma_stack;
        let destination = stack[DMA_PBUS_DST_INDEX];
        let source = stack[DMA_PBUS_SRC_INDEX];
        let remaining = stack[DMA_PBUS_LEN_INDEX];
        let complete = remaining == 0;
        stack[DMA_PBUS_DST_INDEX] = destination.wrapping_add(4);
        stack[DMA_PBUS_SRC_INDEX] = source.wrapping_add(4);
        stack[DMA_PBUS_LEN_INDEX] = if complete {
            COLD_PBUS_LEN
        } else {
            remaining - 4
        };
        if complete {
            self.state.mctl &= !mctl::PBUS_DMA;
        }
        Some(PbusBeat {
            destination,
            source,
            complete,
        })
    }
}
