// SPDX-License-Identifier: MPL-2.0
//! # The DMA channels, one step at a time
//!
//! ## Overview
//!
//! The registers and the order of the transfers are in `top-holly`. Here the
//! data moves. The owner calls a step when its time has come; how long a step
//! takes is not known (U-5226, U-5244, U-5271).
//!
//! | Transfer | Step |
//! |---|---|
//! | Drive, sound chip, expansion devices, graphics core | [`Board::bus_unit`] |
//! | Channel 2 of the processor into the tile accelerator | [`Board::channel_2_unit`] |
//! | Sorted display lists | [`Board::sort_step`] |
//! | Maple | [`Board::maple_step`], [`Board::maple_done`] |
//!
//! ## Behaviour and quirks
//!
//! 1. The drive gives any number of bytes, the channel moves 32 at a time.
//!    When the drive is done in the middle of a unit, or the length ends
//!    there, zeros fill the rest. Official \[1] §2.6.3 and §4.1.1.2. The bus
//!    has 16 bits, so an odd length takes one byte more from the drive, and
//!    memory does not get it (inferred). A length past the data of the drive
//!    leaves the channel waiting for more.
//! 2. The drive channel moves nothing when it is set from memory to the
//!    device: the drive takes no data by DMA (choice).
//! 3. No expansion device is connected. Its channels raise their time-out
//!    interrupt (official \[1] §8.5.2). They go on to their end, and memory
//!    receives all ones (choice, U-5244).
//!
//! References are those of the crate header.

use top_gdrom::Wait;
use top_holly::bus_dma::{Channel, Move};
use top_holly::maple::Step;
use top_holly::sb::error;
use top_holly::ta::FIFO_POLYGON;
use top_holly::ta_dma::SortStep;

use super::access::{BURST, expansion_physical, words};
use super::{Board, DriveUnit, Memories};
use crate::expansion::G2Expansion;
use crate::map::decode;

impl Board {
    /// Moves the next 32 bytes of `channel`. False when it does nothing now:
    /// it is idle, or it waits for its device.
    pub fn bus_unit(&mut self, channel: Channel, memory: &mut Memories<'_>) -> bool {
        let Some(Move {
            device,
            memory: address,
            to_memory,
        }) = self.bus_dma.next(channel)
        else {
            return false;
        };
        let missing = match channel {
            Channel::External1 => Some(1),
            Channel::External2 => Some(2),
            Channel::Debug => Some(3),
            Channel::Drive | Channel::Sound | Channel::Graphics => None,
        };
        if let Some(number) = missing {
            self.irq.raise_error(error::G2_DMA_TIME_OUT_FIRST + number);
            if to_memory {
                self.write_burst(address, &[0xFF; BURST], memory);
            }
        } else if channel == Channel::Drive {
            let Some(data) = self.drive_burst(to_memory) else {
                return false;
            };
            self.write_burst(address, &data, memory);
        } else {
            let (from, to) = if to_memory {
                (device, address)
            } else {
                (address, device)
            };
            let data = self.read_burst(from, memory);
            self.write_burst(to, &data, memory);
        }
        self.with_irq(|board, irq| board.bus_dma.moved(channel, irq));
        true
    }

    /// Moves the next 32 bytes of `channel`, delegating external G2 channels
    /// to `expansion`. Falls back to the baseline time-out and `FF` fill when
    /// `expansion` declines the transfer.
    pub fn bus_unit_with_expansion<E: G2Expansion>(
        &mut self,
        channel: Channel,
        memory: &mut Memories<'_>,
        expansion: &mut E,
    ) -> bool {
        let missing = match channel {
            Channel::External1 => Some(1),
            Channel::External2 => Some(2),
            Channel::Debug => Some(3),
            Channel::Drive | Channel::Sound | Channel::Graphics => None,
        };
        let Some(number) = missing else {
            return self.bus_unit(channel, memory);
        };
        let Some(Move {
            device,
            memory: address,
            to_memory,
        }) = self.bus_dma.next(channel)
        else {
            return false;
        };
        let target = expansion_physical(decode(device));
        let handled = match (target, to_memory) {
            (Some(canonical), true) => {
                let mut data = [0u8; BURST];
                if expansion.dma_read(canonical, &mut data) {
                    self.write_burst(address, &data, memory);
                    true
                } else {
                    false
                }
            }
            (Some(canonical), false) if expansion.accepts_dma_write(canonical, BURST) => {
                let data = self.read_burst(address, memory);
                expansion.dma_write(canonical, &data)
            }
            _ => false,
        };
        if handled {
            self.sync_expansion_lines(expansion);
        } else {
            self.irq.raise_error(error::G2_DMA_TIME_OUT_FIRST + number);
            if to_memory {
                self.write_burst(address, &[0xFF; BURST], memory);
            }
        }
        self.with_irq(|board, irq| board.bus_dma.moved(channel, irq));
        true
    }

    /// Advances an attached G2 expansion device by `clocks` bus clocks and
    /// propagates its external interrupt lines onto `SB_ISTEXT`.
    pub fn step_with_expansion<E: G2Expansion>(&mut self, clocks: u32, expansion: &mut E) {
        expansion.step(clocks);
        self.sync_expansion_lines(expansion);
    }

    /// The next unit of the drive, once it is complete (quirks 1 and 2).
    fn drive_burst(&mut self, to_memory: bool) -> Option<[u8; BURST]> {
        if !to_memory {
            return None;
        }
        let length = self.bus_dma.unit_length(Channel::Drive) as usize;
        let DriveUnit { mut bytes, fill } = self.drive_unit;
        let mut fill = fill as usize;
        if let Some(rest) = bytes.get_mut(fill..length.next_multiple_of(2)) {
            fill += self.with_drive(|drive| drive.dma_read(rest));
        }
        let ended = matches!(self.drive.wait(), None | Some(Wait::Status));
        if fill >= length || (fill != 0 && ended && self.drive.dma_ready() == 0) {
            bytes[length..].fill(0);
            self.drive_unit = DriveUnit::default();
            return Some(bytes);
        }
        self.drive_unit = DriveUnit {
            bytes,
            fill: u32::try_from(fill).unwrap_or(0),
        };
        None
    }

    /// Where the next unit of the processor's channel 2 goes. `None` when
    /// Holly takes none.
    #[must_use]
    pub const fn channel_2(&self) -> Option<u32> {
        self.ta_dma.channel_2()
    }

    /// Takes the unit that the processor's channel 2 has read. Nothing
    /// happens without [`Board::channel_2`].
    pub fn channel_2_unit(&mut self, data: &[u8; BURST], memory: &mut Memories<'_>) {
        let Some(address) = self.ta_dma.channel_2() else {
            return;
        };
        self.write_burst(address, data, memory);
        self.with_irq(|board, irq| board.ta_dma.channel_2_unit(irq));
    }

    /// Reads one link or moves one unit of a sorted display list. False when
    /// no such transfer runs.
    pub fn sort_step(&mut self, memory: &mut Memories<'_>) -> bool {
        match self.ta_dma.sort() {
            None => return false,
            Some(SortStep::Link { address, wide }) => {
                let link = if wide {
                    self.read32(address, memory)
                } else {
                    self.read16(address, memory).into()
                };
                self.with_irq(|board, irq| board.ta_dma.sort_link(link, irq));
            }
            Some(SortStep::Unit { address }) => {
                let data = self.read_burst(address, memory);
                self.write_burst(FIFO_POLYGON, &data, memory);
                self.with_irq(|board, irq| board.ta_dma.sort_unit(&words(&data), irq));
            }
        }
        true
    }

    /// Goes on in the Maple table until a port has something to do. The owner
    /// does that and then calls [`Board::maple_done`]. `None` when no transfer
    /// runs any more.
    pub fn maple_step(&mut self, memory: &mut Memories<'_>) -> Option<Step> {
        loop {
            match self.maple.step()? {
                Step::Word { address } => {
                    let word = self.read32(address, memory);
                    self.with_irq(|board, irq| board.maple.word(word, irq));
                }
                step => return Some(step),
            }
        }
    }

    /// The port has done what [`Board::maple_step`] returned.
    pub fn maple_done(&mut self) {
        self.with_irq(|board, irq| board.maple.done(irq));
    }

    /// The delay between vertical blanking and a Maple transfer is over.
    pub fn maple_delay_over(&mut self) {
        self.with_irq(|board, irq| board.maple.delay_over(irq));
    }
}
