// SPDX-License-Identifier: MPL-2.0
//! Service of the DMA channels (crate note 8, `top_psx::dma`).

use top_psx::{
    Device, Direction, Plan, Region, Register, decode,
    dma::{
        CD_WORD_CLOCKS_FIRMWARE, CD_WORD_CLOCKS_USUAL, CHANNELS, list_ends, list_header,
        list_header_clocks, ordering_table_word, transfer_clocks,
    },
    memctl::FIRMWARE_VALUES,
};

use crate::board::Board;

/// An address outside the RAM window.
struct OutsideRam;

impl Board {
    /// Moves the words of one uninterrupted part of a transfer, if a channel
    /// can run, and stops the processor for its time. The registers and the
    /// interrupt change at once: nothing can see them before the processor
    /// goes on.
    pub(crate) fn serve_transfer(&mut self) {
        if self.window > 0 {
            return;
        }
        let Some(device) = self.dma.winner(self.requests()) else {
            return;
        };
        let channel = self.dma.channel(device);
        let (from, step, direction) = (channel.madr() & !3, channel.step(), channel.direction());
        let result = match self.dma.begin(device) {
            Plan::Burst { words, chop } => {
                let part = chop.map_or(words, |chop| words.min(chop.dma_words));
                self.move_words(device, direction, from, step, part)
                    .map(|()| {
                        let clocks = self.clocks(device, part);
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
                    })
            }
            Plan::Blocks {
                words_per_block, ..
            } => self
                .move_words(device, direction, from, step, words_per_block)
                .map(|()| {
                    self.stop(self.clocks(device, words_per_block), 0);
                    if self.dma.finish_block(device) == 0 {
                        self.complete(device);
                    } else {
                        self.part_done(device);
                    }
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

    /// The request lines. A burst that has begun goes on without one.
    fn requests(&self) -> [bool; CHANNELS] {
        Device::ALL.map(|device| {
            let request = match device {
                Device::MdecIn => self.mdec.input_request(),
                Device::MdecOut => self.mdec.output_request(),
                Device::Gpu => self.gpu.dma_request(),
                Device::Spu => self.spu.dma_request(),
                Device::Cdrom => self.cdc.transferring(),
                // Nothing in the parallel port yet.
                Device::Expansion | Device::OrderingTable => false,
            };
            request || self.open & 1 << device.index() != 0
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
            Device::Gpu => {
                self.gpu.write_port0(word);
                self.run_gpu();
            }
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
                self.run_gpu();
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
        self.move_words(device, Direction::FromRam, header.wrapping_add(4), 4, words)?;
        self.stop(list_header_clocks(words) + self.clocks(device, words), 0);
        self.dma.set_address(device, next);
        if list_ends(next) {
            self.complete(device);
        } else {
            self.part_done(device);
        }
        Ok(())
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
