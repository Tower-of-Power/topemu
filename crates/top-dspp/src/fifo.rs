// SPDX-License-Identifier: MPL-2.0
//! Eight-word audio queues and the separate EI presentation latch.

use top_state::Pod;

use crate::Dspp;

/// Input channel slots, including the reserved retail channels.
pub const EI_CHANNELS: usize = 16;
/// Implemented RAM-to-DSPP channels in the retail data space.
pub(crate) const RETAIL_EI_CHANNELS: usize = 13;
/// Request lines of empty queues: every input channel has space for a burst.
pub(crate) const EMPTY_FIFO_REQUESTS: u32 = (1 << RETAIL_EI_CHANNELS) - 1;
/// DSPP-to-RAM channels.
pub const EO_CHANNELS: usize = 4;
/// Queue depth per DMA channel in samples.
pub const FIFO_DEPTH: u8 = 8;
/// Stereo output channels, in left/right order.
pub const DAC_CHANNELS: usize = 2;
const BURST_SAMPLES: u8 = 6;
#[allow(clippy::cast_lossless, reason = "const integer widening")]
const DEPTH: usize = FIFO_DEPTH as usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(crate) struct Fifo {
    #[id(1)]
    samples: [u16; DEPTH],
    #[id(2)]
    pub(crate) head: u8,
    #[id(3)]
    pub(crate) count: u8,
}

impl Fifo {
    const fn power_on() -> Self {
        Self {
            samples: [0; DEPTH],
            head: 0,
            count: 0,
        }
    }

    fn push(&mut self, value: u16) -> bool {
        if self.count == FIFO_DEPTH {
            return false;
        }
        let tail = (self.head + self.count) % FIFO_DEPTH;
        self.samples[usize::from(tail)] = value;
        self.count += 1;
        true
    }

    fn pop(&mut self) -> Option<u16> {
        let sample = self.peek(0)?;
        self.samples[usize::from(self.head)] = 0;
        self.head = (self.head + 1) % FIFO_DEPTH;
        self.count -= 1;
        Some(sample)
    }

    fn peek(&self, offset: u8) -> Option<u16> {
        (offset < self.count).then(|| self.samples[usize::from((self.head + offset) % FIFO_DEPTH)])
    }

    const fn valid(&self) -> bool {
        self.head < FIFO_DEPTH && self.count <= FIFO_DEPTH
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(crate) struct InputFifo {
    #[id(1)]
    pub(crate) queue: Fifo,
    #[id(2)]
    pub(crate) presented: u16,
    #[id(3)]
    pub(crate) promotion: Option<u16>,
    #[id(4)]
    pub(crate) underflow: bool,
    #[id(5)]
    pub(crate) end_of_dma: bool,
}

impl InputFifo {
    pub(crate) const fn power_on() -> Self {
        Self {
            queue: Fifo::power_on(),
            presented: 0,
            promotion: None,
            underflow: false,
            end_of_dma: false,
        }
    }

    fn push(&mut self, value: u16) -> bool {
        let empty = self.queue.count == 0;
        if !self.queue.push(value) {
            return false;
        }
        if empty {
            self.presented = value;
        }
        true
    }

    /// Whether the queue has space for a burst.
    const fn requests_dma(&self) -> bool {
        self.queue.count <= FIFO_DEPTH - BURST_SAMPLES
    }

    pub(crate) fn pop(&mut self) -> u16 {
        if self.queue.pop().is_some() {
            self.promotion = self.queue.peek(0);
        } else {
            self.underflow = true;
        }
        self.presented
    }

    pub(crate) fn status(&self) -> u16 {
        u16::from(self.queue.count)
            | (u16::from(self.underflow) << 4)
            | (u16::from(self.end_of_dma) << 5)
    }

    pub(crate) const fn valid(&self) -> bool {
        self.queue.valid() && (self.promotion.is_none() || self.queue.count != 0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(crate) struct OutputFifo {
    #[id(1)]
    pub(crate) queue: Fifo,
    #[id(2)]
    pub(crate) overflow: bool,
    #[id(3)]
    pub(crate) flush: bool,
}

impl OutputFifo {
    pub(crate) const fn power_on() -> Self {
        Self {
            queue: Fifo::power_on(),
            overflow: false,
            flush: false,
        }
    }

    /// Whether the queue holds a burst, or a flush drains what it holds.
    const fn requests_dma(&self) -> bool {
        self.queue.count >= BURST_SAMPLES || (self.flush && self.queue.count != 0)
    }

    pub(crate) fn push(&mut self, value: u16) {
        self.overflow |= !self.queue.push(value);
    }

    pub(crate) fn status(&self) -> u16 {
        u16::from(self.queue.count) | (u16::from(self.overflow) << 4) | (u16::from(self.flush) << 5)
    }

    pub(crate) const fn valid(&self) -> bool {
        self.queue.valid()
    }
}

impl Dspp {
    /// Offers a DMA sample to an EI channel. A full or invalid queue rejects it.
    pub fn push_ei(&mut self, channel: usize, value: u16) -> bool {
        let taken = self
            .state
            .ei_fifo
            .get_mut(channel)
            .is_some_and(|fifo| fifo.push(value));
        self.update_ei_request(channel);
        taken
    }

    /// Takes the oldest queued EO sample for DMA.
    pub fn pop_eo(&mut self, channel: usize) -> Option<u16> {
        let sample = self.state.eo_fifo.get_mut(channel)?.queue.pop();
        self.update_eo_request(channel);
        sample
    }

    /// Resets the EI queue, head latch, and sticky status for one channel.
    pub fn reset_ei(&mut self, channel: usize) {
        if let Some(fifo) = self.state.ei_fifo.get_mut(channel) {
            *fifo = InputFifo::power_on();
            self.fifo_errors &= !(1 << channel);
            self.update_ei_request(channel);
        }
    }

    /// Resets the EO queue and clears sticky overflow and flush.
    pub fn reset_eo(&mut self, channel: usize) {
        if let Some(fifo) = self.state.eo_fifo.get_mut(channel) {
            *fifo = OutputFifo::power_on();
            self.fifo_errors &= !(1 << (16 + channel));
            self.update_eo_request(channel);
        }
    }

    /// Supplies the DMA end-of-data status bit for an EI channel.
    pub fn set_ei_end_of_dma(&mut self, channel: usize, ended: bool) {
        if let Some(fifo) = self.state.ei_fifo.get_mut(channel) {
            fifo.end_of_dma = ended;
        }
    }

    /// Clears an EO flush request when DMA reports no further work.
    pub fn clear_eo_flush(&mut self, channel: usize) {
        if let Some(fifo) = self.state.eo_fifo.get_mut(channel) {
            fifo.flush = false;
            self.update_eo_request(channel);
        }
    }

    /// Reads count and sticky flags for an EI channel without popping.
    #[must_use]
    pub fn peek_ei_status(&self, channel: usize) -> Option<u16> {
        self.state
            .ei_fifo
            .as_slice()
            .get(channel)
            .map(InputFifo::status)
    }

    /// Reads count and sticky flags for an EO channel without popping.
    #[must_use]
    pub fn peek_eo_status(&self, channel: usize) -> Option<u16> {
        self.state
            .eo_fifo
            .as_slice()
            .get(channel)
            .map(OutputFifo::status)
    }

    /// Reads the sample currently presented to the DSPP, even on an empty EI queue.
    #[must_use]
    pub fn peek_ei_head(&self, channel: usize) -> Option<u16> {
        self.state
            .ei_fifo
            .as_slice()
            .get(channel)
            .map(|fifo| fifo.presented)
    }

    /// Reads a queued EI sample by age, before presentation through the EI latch.
    #[must_use]
    pub fn peek_ei_sample(&self, channel: usize, offset: u8) -> Option<u16> {
        self.state
            .ei_fifo
            .as_slice()
            .get(channel)?
            .queue
            .peek(offset)
    }

    /// Reads a queued EO sample by age without popping it.
    #[must_use]
    pub fn peek_eo_sample(&self, channel: usize, offset: u8) -> Option<u16> {
        self.state
            .eo_fifo
            .as_slice()
            .get(channel)?
            .queue
            .peek(offset)
    }

    /// Snapshots the retail EI and EO FIFO status bytes. Ticks that report no
    /// [`crate::TickEvents::fifo_activity`] leave them as they were.
    #[must_use]
    pub fn host_fifo_status(&self) -> ([u8; 13], [u8; 4]) {
        let input =
            core::array::from_fn(|channel| self.state.ei_fifo[channel].status().to_le_bytes()[0]);
        let output =
            core::array::from_fn(|channel| self.state.eo_fifo[channel].status().to_le_bytes()[0]);
        (input, output)
    }

    /// Sticky EI underflow and EO overflow bits in CLIO `BADBITS` positions.
    #[must_use]
    pub const fn fifo_errors(&self) -> u32 {
        self.fifo_errors
    }

    /// Audio DMA requests before CLIO enable gating, in CRC bit order.
    /// Uses space/data for a six-sample burst as the provisional U-1055
    /// watermark. A flush also requests a drain of a nonempty EO queue.
    #[must_use]
    pub fn fifo_dma_requests(&self) -> u32 {
        self.enabled_fifo_dma_requests(0x000f_1fff)
    }

    /// Audio DMA requests for the enabled channels, in CRC bit order.
    #[must_use]
    pub fn enabled_fifo_dma_requests(&self, enables: u32) -> u32 {
        debug_assert_eq!(self.fifo_requests, self.state.fifo_request_mask());
        self.fifo_requests & enables
    }

    /// Refreshes the request line of an EI channel after its queue changed.
    #[inline]
    pub(crate) fn update_ei_request(&mut self, channel: usize) {
        if let Some(fifo) = self.state.ei_fifo[..RETAIL_EI_CHANNELS].get(channel) {
            let line = 1 << channel;
            self.fifo_requests =
                self.fifo_requests & !line | if fifo.requests_dma() { line } else { 0 };
        }
    }

    /// Refreshes the request line of an EO channel after its queue or its
    /// flush flag changed.
    #[inline]
    pub(crate) fn update_eo_request(&mut self, channel: usize) {
        if let Some(fifo) = self.state.eo_fifo.as_slice().get(channel) {
            let line = 1 << (16 + channel);
            self.fifo_requests =
                self.fifo_requests & !line | if fifo.requests_dma() { line } else { 0 };
        }
    }
}

impl crate::DsppState {
    /// Audio DMA request lines of the implemented channels, in CRC bit order.
    pub(crate) fn fifo_request_mask(&self) -> u32 {
        let mut ready = 0;
        for (channel, fifo) in self.ei_fifo[..RETAIL_EI_CHANNELS].iter().enumerate() {
            ready |= u32::from(fifo.requests_dma()) << channel;
        }
        for (channel, fifo) in self.eo_fifo.iter().enumerate() {
            ready |= u32::from(fifo.requests_dma()) << (16 + channel);
        }
        ready
    }

    pub(crate) fn fifo_error_mask(&self) -> u32 {
        let mut errors = 0;
        for (channel, fifo) in self.ei_fifo[..RETAIL_EI_CHANNELS].iter().enumerate() {
            errors |= u32::from(fifo.underflow) << channel;
        }
        for (channel, fifo) in self.eo_fifo.iter().enumerate() {
            errors |= u32::from(fifo.overflow) << (16 + channel);
        }
        errors
    }
}
