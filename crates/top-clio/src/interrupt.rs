// SPDX-License-Identifier: MPL-2.0
//! CLIO interrupt edge latches and live source aggregation (CLIO §1).

use crate::Clio;

const SCNDPINT: u32 = 1 << 31;
const EXINT: u32 = 1 << 2;
const INT0_EDGES: u32 = !(SCNDPINT | EXINT);
const INT1_EDGES: u32 = 0x00fb;
const PRIV: u32 = 1 << 20;
const DMANFW: u32 = 1 << 21;

pub(crate) const DMA_MODE_MASK: u32 = 0x3fff_0000;
pub(crate) const BADBITS_DMA_MASK: u32 = 0x0ff0_0000;

impl Clio {
    /// Returns both latched edges and current signal levels, including `SCNDPINT`.
    #[must_use]
    pub fn int0_pending_effective(&self) -> u32 {
        (self.state.int0_edge & INT0_EDGES)
            | (u32::from(self.state.exint_level) << 2)
            | (u32::from(self.secondary_pending()) << 31)
    }

    /// Returns the primary enable word with the hardwired summary enable set.
    #[must_use]
    pub const fn int0_enable_effective(&self) -> u32 {
        self.state.int0_enable | SCNDPINT
    }

    /// Returns secondary edges plus the live `PDINT` and `BADBITS` sources.
    #[must_use]
    pub fn int1_pending_effective(&self) -> u32 {
        let flags = self.state.badbits;
        (self.state.int1_edge & INT1_EDGES)
            | (u32::from(self.state.pdint_level) << 2)
            | (u32::from(flags & (PRIV | DMANFW) != 0) << 8)
            | (u32::from(flags & 0x0000_7fff != 0) << 9)
            | (u32::from(flags & 0x000f_0000 != 0) << 10)
    }

    /// Returns the logical FIQ assertion. The board settles the pin at its
    /// legal clock phase.
    #[must_use]
    pub fn fiq_asserted(&self) -> bool {
        self.int0_pending_effective() & self.int0_enable_effective() != 0
    }

    /// Latches primary edge sources selected by the mask.
    pub fn raise_int0(&mut self, mask: u32) {
        self.state.int0_edge |= mask & INT0_EDGES;
    }

    pub(crate) fn clear_int0(&mut self, mask: u32) {
        self.state.int0_edge &= !(mask & INT0_EDGES);
    }

    pub(crate) fn write_int0_enable(&mut self, mask: u32, set: bool) {
        if set {
            self.state.int0_enable |= mask & !SCNDPINT;
        } else {
            self.state.int0_enable &= !(mask & !SCNDPINT);
        }
    }

    /// Latches secondary edge sources selected by the mask.
    pub fn raise_int1(&mut self, mask: u32) {
        self.state.int1_edge |= mask & INT1_EDGES;
    }

    pub(crate) fn clear_int1(&mut self, mask: u32) {
        self.state.int1_edge &= !(mask & INT1_EDGES);
    }

    /// Updates the physical XBUS interrupt level.
    pub fn set_exint(&mut self, asserted: bool) {
        self.state.exint_level = asserted;
    }

    /// Updates the physical peripheral interrupt level.
    pub fn set_pdint(&mut self, asserted: bool) {
        self.state.pdint_level = asserted;
    }

    /// Latches a MADAM privilege violation.
    pub fn latch_badbits_priv(&mut self) {
        self.state.badbits |= PRIV;
    }

    /// Disables the offending DMA channel and captures the first `DMANFW`
    /// channel and direction until acknowledged. The channel number is 5 bits.
    pub fn latch_badbits_nfw(&mut self, channel: u8, clio_to_dma: bool) {
        let channel = u32::from(channel & 0x1f);
        self.state.dma_req_en &= !(1 << channel);
        if self.state.badbits & DMANFW == 0 {
            self.state.badbits |= DMANFW | (channel << 22) | (u32::from(clio_to_dma) << 27);
        }
    }

    fn secondary_pending(&self) -> bool {
        self.int1_pending_effective() & self.state.int1_enable != 0
    }
}
