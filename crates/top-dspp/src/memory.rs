// SPDX-License-Identifier: MPL-2.0
//! DSPP data-space and normalized host-window accesses (crate register map).

use crate::Dspp;
use crate::alu::signed_sample;
use crate::state::{ADDRESS_MASK, Destination};

const N_MASK: u16 = 0x1ff;
const I_MASK: u16 = 0xff;

impl Dspp {
    /// Writes N-memory through its 10-bit word window. The upper half mirrors
    /// the physical 512 words (U-1056). Out-of-window writes are ignored.
    ///
    /// # Panics
    /// Never panics; `address & N_MASK` is always within `N_WORDS`.
    pub fn write_n(&mut self, address: u16, value: u16) {
        if address <= ADDRESS_MASK {
            self.state.n[usize::from(address & N_MASK)] = value;
        }
    }

    /// Reads a word in the mirrored N-memory window without fetching it.
    #[must_use]
    pub fn peek_n(&self, address: u16) -> Option<u16> {
        (address <= ADDRESS_MASK).then(|| self.fetch_n(address))
    }

    pub(crate) fn fetch_n(&self, address: u16) -> u16 {
        self.state.n[usize::from(address & N_MASK)]
    }

    /// Reads a zero-based I-memory word in either of its two 256-word mirrors.
    ///
    /// # Panics
    /// Never panics; `offset & I_MASK` is always within `I_WORDS`.
    #[must_use]
    pub fn peek_i(&self, offset: u16) -> Option<u16> {
        (offset <= N_MASK).then(|| self.state.i[usize::from(offset & I_MASK)])
    }

    /// Writes the normalized host EI window (`0x000..=0x07F`). Writes to a
    /// retail FIFO head override the presented word without enqueueing.
    ///
    /// # Panics
    /// Never panics; each matched arm index is within `EI_WORDS` or `EI_CHANNELS`.
    pub fn write_ei(&mut self, offset: u16, value: u16) {
        match offset {
            0..=0x6f => self.state.ei[usize::from(offset)] = value,
            0x70..=0x7c => self.state.ei_fifo[usize::from(offset - 0x70)].presented = value,
            _ => {}
        }
    }

    /// Peeks a DSPP-readable 10-bit data address. FIFO-pop addresses return
    /// the same presented word as the corresponding head address.
    ///
    /// # Panics
    /// Never panics; every masked index is within its backing array bounds.
    #[must_use]
    pub fn peek_data(&self, address: u16) -> u16 {
        match address {
            0..=0x6f | 0x80..=0xcf => self.state.ei[usize::from(address & 0x7f)],
            0x70..=0x7c | 0xf0..=0xfc => self.state.ei_fifo[usize::from(address & 15)].presented,
            0xd0..=0xdc => self.state.ei_fifo[usize::from(address & 15)].status(),
            0xe0..=0xe3 => self.state.eo_fifo[usize::from(address & 3)].status(),
            0xea => self.state.noise,
            0xeb => self.peek_audio_status(),
            0xec => u16::from(self.state.sema_flags),
            0xed => self.state.sema_data,
            0xee => self.state.pipeline.pc,
            0xef => self.peek_counter(),
            0x100..=0x2ff => self.state.i[usize::from(address & I_MASK)],
            _ => 0,
        }
    }

    /// Peeks EO latches and control readback in the normalized DSP address space.
    ///
    /// # Panics
    /// Never panics; every masked index and active DAC depth is within bounds.
    #[must_use]
    pub fn peek_eo(&self, address: u16) -> u16 {
        match address {
            0x300..=0x30f => self.state.quick[usize::from(address & 15)],
            0x3eb => self.peek_audio_status(),
            0x3ee => self.state.interrupt_word,
            0x3ef => self.state.reload,
            0x3fe..=0x3ff => {
                let dac = &self.state.dac[usize::from(address & 1)];
                let sample = if dac.count == 0 {
                    dac.held
                } else {
                    dac.queued[usize::from(dac.count - 1)]
                };
                u16::from_le_bytes(sample.to_le_bytes())
            }
            _ => 0,
        }
    }

    /// Peeks the semaphore data and its host-positioned status nibble.
    #[must_use]
    pub fn peek_semaphore(&self) -> u32 {
        (u32::from(self.state.sema_flags) << 16) | u32::from(self.state.sema_data)
    }

    /// Posts a host semaphore word and sets the ARM-written status.
    pub fn write_semaphore(&mut self, value: u16) {
        self.state.sema_data = value;
        self.state.sema_flags = 8;
    }

    /// Sets the ARM semaphore acknowledgment bit.
    pub fn acknowledge_semaphore(&mut self) {
        self.state.sema_flags |= 2;
    }

    #[inline]
    pub(crate) fn fetch_i(&self, address: u16) -> u16 {
        self.state.i[usize::from(address & I_MASK)]
    }

    #[inline]
    pub(crate) fn store_i(&mut self, address: u16, value: u16) {
        self.state.i[usize::from(address & I_MASK)] = value;
    }

    pub(crate) fn read_data(&mut self, address: u16) -> u16 {
        if (0xf0..=0xfc).contains(&address) {
            let channel = address & 15;
            let fifo = &mut self.state.ei_fifo[usize::from(channel)];
            let drained = fifo.end_of_dma && fifo.queue.count == 1;
            let sample = fifo.pop();
            self.fifo_activity = true;
            self.stop = true;
            self.fifo_errors |= u32::from(fifo.underflow) << channel;
            self.promotions |= u16::from(fifo.promotion.is_some()) << channel;
            self.ei_drained |= u16::from(drained) << channel;
            self.update_ei_request(usize::from(channel));
            return sample;
        }
        self.peek_data(address)
    }

    #[inline(never)]
    pub(crate) fn write_data(&mut self, destination: Destination, value: u16) {
        let address = destination.address;
        match address {
            0x100..=0x2ff => self.store_i(address, value),
            0x300..=0x30f => self.state.quick[usize::from(address & 15)] = value,
            // The restart source sets how far a run may go.
            0x3eb => {
                self.set_audlock(value & 0x8000 != 0);
                self.stop = true;
            }
            0x3ec => self.state.sema_flags |= 1,
            0x3ed => {
                self.state.sema_data = value;
                self.state.sema_flags = 4;
            }
            0x3ee => {
                self.state.interrupt_word = value;
                self.interrupt = Some(value);
                self.stop = true;
            }
            0x3ef if !destination.indirect => {
                self.set_reload(value);
                self.stop = true;
            }
            0x3f0..=0x3f3 => {
                let channel = address & 3;
                let fifo = &mut self.state.eo_fifo[usize::from(channel)];
                fifo.push(value);
                self.fifo_activity = true;
                self.stop = true;
                self.fifo_errors |= u32::from(fifo.overflow) << (16 + channel);
                self.update_eo_request(usize::from(channel));
            }
            0x3fd => {
                self.fifo_activity = true;
                self.stop = true;
                for (channel, fifo) in self.state.eo_fifo.iter_mut().enumerate() {
                    fifo.flush |= value & (1 << channel) != 0;
                }
                self.fifo_requests = self.state.fifo_request_mask();
            }
            0x3fe..=0x3ff => {
                let dac = &mut self.state.dac[usize::from(address & 1)];
                if dac.count < 2 {
                    dac.queued[usize::from(dac.count)] = signed_sample(value);
                    dac.count += 1;
                }
            }
            _ => {}
        }
    }
}
