// SPDX-License-Identifier: MPL-2.0
//! Service of the DMA channels (crate note 8, `top_psx::dma`).

use top_psx::{
    Channel, Device, Direction, Plan, Region, Register, decode,
    dma::{
        CD_WORD_CLOCKS_FIRMWARE, CD_WORD_CLOCKS_USUAL, CHANNELS, Chop, MADR_MASK, list_ends,
        list_header, list_header_clocks, ordering_table_word, transfer_clocks,
    },
    memctl::FIRMWARE_VALUES,
};
use top_state::Pod;

use crate::board::{Board, PART};

/// An address outside the RAM window.
struct OutsideRam;

/// One uninterrupted channel 2 write. The registers stay put until the
/// last word arrives. Save the link as read, even while the FIFO is full.
#[derive(Clone, Copy, Default, Pod)]
pub(crate) struct GpuTransfer {
    #[id(1)]
    words: u32,
    #[id(2)]
    sent: u32,
    #[id(3)]
    link: u32,
}

impl GpuTransfer {
    pub(crate) fn valid(self, channel: &Channel) -> bool {
        if !channel.busy() || self.sent >= self.words.max(1) {
            return false;
        }
        let expected = match channel.plan(false) {
            Plan::LinkedList => return self.words <= 255 && self.link <= MADR_MASK,
            Plan::Blocks {
                words_per_block, ..
            } => words_per_block,
            Plan::Burst { words, chop } => chop.map_or(words, |c| words.min(c.dma_words)),
            _ => return false,
        };
        channel.direction() == Direction::FromRam && self.words == expected && self.link == 0
    }

    /// Word time including the RAM overhead at the start of each group.
    fn next_clocks(self) -> u32 {
        let elapsed = |words| transfer_clocks(Device::Gpu, words, 0);
        elapsed(self.sent + 1) - elapsed(self.sent)
    }
}

impl Board {
    /// Moves the words of one uninterrupted part of a transfer, if a channel
    /// can run, and stops the processor for its time. The registers and the
    /// interrupt change at once except on writes to the GPU (note 9).
    pub(crate) fn serve_transfer(&mut self) {
        self.retry_gpu_store();
        if self.window > 0 || self.stopped > 0 {
            return;
        }
        let started = self.busy_channels();
        if started == 0 {
            return;
        }
        let Some(device) = self.dma.winner(self.requests(started)) else {
            return;
        };
        let channel = self.dma.channel(device);
        let (from, step, direction) = (channel.madr() & !3, channel.step(), channel.direction());
        let gp0 = device == Device::Gpu && direction == Direction::FromRam;
        let result = match self.dma.begin(device) {
            Plan::Burst { words, chop } => {
                let part = chop.map_or(words, |chop| words.min(chop.dma_words));
                if gp0 {
                    self.start_gpu_write(part, 0, 0);
                    Ok(())
                } else {
                    self.move_words(device, direction, from, step, part)
                        .map(|()| self.finish_burst(device, part, chop, self.clocks(device, part)))
                }
            }
            Plan::Blocks {
                words_per_block, ..
            } if gp0 => {
                self.start_gpu_write(words_per_block, 0, 0);
                Ok(())
            }
            Plan::Blocks {
                words_per_block, ..
            } => self
                .move_words(device, direction, from, step, words_per_block)
                .map(|()| {
                    self.stop(self.clocks(device, words_per_block), 0);
                    self.finish_block(device);
                }),
            Plan::LinkedList => self.list_node(device, from),
            Plan::OrderingTable { words } => self.clear_table(from, words).map(|()| {
                self.stop(self.clocks(device, words), 0);
                self.complete(device);
            }),
            Plan::Hang => Ok(()),
        };
        if result.is_err() {
            self.dma.bus_error(device);
        }
        self.sync_interrupts();
    }

    fn finish_burst(&mut self, device: Device, part: u32, chop: Option<Chop>, clocks: u32) {
        match chop {
            Some(chop) if self.dma.finish_window(device, part) > 0 => {
                self.open |= 1 << device.index();
                self.stop(clocks, chop.cpu_clocks);
            }
            _ => {
                self.stop(clocks, 0);
                self.complete(device);
            }
        }
    }

    fn finish_block(&mut self, device: Device) {
        if self.dma.finish_block(device) == 0 {
            self.complete(device);
        } else {
            self.part_done(device);
        }
    }

    fn start_gpu_write(&mut self, words: u32, link: u32, header: u32) {
        let transfer = GpuTransfer {
            words,
            sent: 0,
            link,
        };
        self.gpu_transfer = Some(transfer);
        let first = if words > 0 { transfer.next_clocks() } else { 0 };
        self.stop(header + first, 0);
    }

    /// End of a word's bus time, or of a wait for FIFO space. In either
    /// case the processor is still stopped, so no other channel can run.
    pub(crate) fn transfer_gpu_word(&mut self) {
        let Some(mut transfer) = self.gpu_transfer.take() else {
            return;
        };
        let device = Device::Gpu;
        let channel = self.dma.channel(device);
        let plan = channel.plan(false);
        if transfer.sent < transfer.words {
            let base = channel.madr() & !3;
            let address = if plan == Plan::LinkedList {
                base + (transfer.sent + 1) * 4
            } else {
                let offset = transfer.sent * 4;
                if channel.step() > 0 {
                    base.wrapping_add(offset)
                } else {
                    base.wrapping_sub(offset)
                }
            };
            let Ok(word) = self.read_word(address) else {
                self.dma.bus_error(device);
                self.sync_interrupts();
                return;
            };
            if let Some(wait) = self.write_gpu(word) {
                self.gpu_transfer = Some(transfer);
                self.stop(wait.min(PART), 0);
                return;
            }
            transfer.sent += 1;
            if transfer.sent < transfer.words {
                self.gpu_transfer = Some(transfer);
                self.stop(transfer.next_clocks(), 0);
                self.sync_interrupts();
                return;
            }
        }
        match plan {
            Plan::LinkedList => self.finish_node(device, transfer.link),
            Plan::Blocks { .. } => self.finish_block(device),
            Plan::Burst { chop, .. } => self.finish_burst(device, transfer.words, chop, 0),
            _ => unreachable!("only a running DMA write can own the FIFO"),
        }
        self.sync_interrupts();
    }

    /// The request lines of the channels in `started`, one bit each. No other
    /// channel can run. A burst that has begun goes on without a request.
    pub(crate) fn requests(&self, started: u8) -> [bool; CHANNELS] {
        Device::ALL.map(|device| {
            let bit = 1 << device.index();
            if started & bit == 0 {
                return false;
            }
            let request = match device {
                Device::MdecIn => self.mdec.input_request(),
                Device::MdecOut => self.mdec.output_request(),
                Device::Gpu => self.gpu.dma_request(),
                Device::Spu => self.spu.dma_request(),
                Device::Cdrom => self.cdc.transferring(),
                // Nothing in the parallel port yet.
                Device::Expansion | Device::OrderingTable => false,
            };
            request || self.open & bit != 0
        })
    }

    fn complete(&mut self, device: Device) {
        self.open &= !(1 << device.index());
        self.dma.complete(device);
    }

    /// The interrupt after a block or a list node, if it is selected.
    fn part_done(&mut self, device: Device) {
        if self.dma.block_interrupts(device) {
            self.dma.raise(device);
        }
    }

    /// Clocks of a transfer.
    fn clocks(&self, device: Device, words: u32) -> u32 {
        let delay = Register::CdromDelay;
        let cd_word = if self.memory.register(delay) == FIRMWARE_VALUES[delay as usize] {
            CD_WORD_CLOCKS_FIRMWARE
        } else {
            CD_WORD_CLOCKS_USUAL
        };
        transfer_clocks(device, words, cd_word)
    }

    /// The place of a word in main RAM.
    fn ram_place(&self, address: u32) -> Result<usize, OutsideRam> {
        match decode(address) {
            Region::Ram(offset) if address < self.memory.ram_banks().end() => {
                Ok((offset & !3) as usize)
            }
            _ => Err(OutsideRam),
        }
    }

    fn read_word(&self, address: u32) -> Result<u32, OutsideRam> {
        let at = self.ram_place(address)?;
        let mut word = [0; 4];
        word.copy_from_slice(&self.ram.bytes()[at..at + 4]);
        Ok(u32::from_le_bytes(word))
    }

    fn write_word(&mut self, address: u32, word: u32) -> Result<(), OutsideRam> {
        let at = self.ram_place(address)?;
        assert!(self.ram.write(at, &word.to_le_bytes()));
        Ok(())
    }

    fn move_words(
        &mut self,
        device: Device,
        direction: Direction,
        from: u32,
        step: i32,
        words: u32,
    ) -> Result<(), OutsideRam> {
        let mut address = from;
        for _ in 0..words {
            match direction {
                Direction::FromRam => {
                    let word = self.read_word(address)?;
                    self.give(device, word);
                }
                Direction::ToRam => {
                    let (word, place) = self.take(device);
                    self.write_word(address.wrapping_add_signed(place * 4), word)?;
                }
            }
            address = address.wrapping_add_signed(step);
        }
        Ok(())
    }

    /// Hands a word to a device. One that cannot take it loses it.
    fn give(&mut self, device: Device, word: u32) {
        match device {
            Device::MdecIn => self.mdec.write_data(word),
            Device::Gpu => unreachable!("GP0 writes are paced by the bus"),
            Device::Spu => self.spu.dma_write(word, &mut self.sound_memory),
            Device::MdecOut | Device::Cdrom | Device::Expansion | Device::OrderingTable => {}
        }
    }

    /// Takes a word from a device, with its distance in words from the
    /// running address (`top_mdec`, note 11).
    fn take(&mut self, device: Device) -> (u32, i32) {
        match device {
            Device::MdecOut => self.mdec.dma_read(),
            Device::Gpu => {
                let word = self.gpu.read_port0(&self.video_memory);
                self.gpu.advance(0, &mut self.video_memory);
                (word, 0)
            }
            Device::Spu => (self.spu.dma_read(&self.sound_memory), 0),
            Device::Cdrom => {
                let bytes = [0; 4].map(|_: u8| self.cdc.read_data(&self.sectors));
                (u32::from_le_bytes(bytes), 0)
            }
            Device::MdecIn | Device::Expansion | Device::OrderingTable => (0, 0),
        }
    }

    /// One node of a linked list.
    fn list_node(&mut self, device: Device, header: u32) -> Result<(), OutsideRam> {
        let (next, words) = list_header(self.read_word(header)?);
        if device == Device::Gpu {
            self.start_gpu_write(words, next, list_header_clocks(words));
            return Ok(());
        }
        self.move_words(device, Direction::FromRam, header.wrapping_add(4), 4, words)?;
        self.stop(list_header_clocks(words) + self.clocks(device, words), 0);
        self.finish_node(device, next);
        Ok(())
    }

    fn finish_node(&mut self, device: Device, next: u32) {
        self.dma.set_address(device, next);
        if list_ends(next) {
            self.complete(device);
        } else {
            self.part_done(device);
        }
    }

    /// Channel 6: the chain of an empty ordering table.
    fn clear_table(&mut self, from: u32, words: u32) -> Result<(), OutsideRam> {
        let mut address = from;
        for left in (0..words).rev() {
            self.write_word(address, ordering_table_word(address, left == 0))?;
            address = address.wrapping_sub(4);
        }
        Ok(())
    }
}
