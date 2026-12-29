// SPDX-License-Identifier: MPL-2.0
//! Cartridge-visible flash cart transports. The composition supplies peers.

use top_state::{MemBlock, pod_struct};

use crate::{Beat, Board, Mapper};

const FIFO_LEN: u16 = 2048;
pub(crate) const BUFFER: usize = 2 * FIFO_LEN as usize;
pub(crate) const TRANSPORT_LEN: usize = BUFFER + 2048;

#[derive(Clone, Copy)]
struct Fifo {
    head: u16,
    len: u16,
}

pod_struct!(Fifo { 1 => head: u16 => 0..2048, 2 => len: u16 => 0..2049 });

impl Fifo {
    const fn empty() -> Self {
        Self { head: 0, len: 0 }
    }

    fn peek(self, mem: &MemBlock, base: usize) -> Option<u8> {
        if self.len == 0 {
            None
        } else {
            mem.get(base + usize::from(self.head))
        }
    }

    fn push(&mut self, mem: &mut MemBlock, base: usize, byte: u8) -> bool {
        if self.len == FIFO_LEN {
            return false;
        }
        let index = (self.head + self.len) % FIFO_LEN;
        self.len += 1;
        mem.set(base + usize::from(index), byte)
    }

    fn pop(&mut self, mem: &mut MemBlock, base: usize) -> Option<u8> {
        let result = self.peek(mem, base)?;
        let _ = mem.set(base + usize::from(self.head), 0);
        self.head = (self.head + 1) % FIFO_LEN;
        self.len -= 1;
        Some(result)
    }
}

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent transport status bits.
pub(crate) struct Transport {
    rx: Fifo,
    tx: Fifo,
    busy: u8,
    toggle: bool,
    pub game_mode: bool,
    pub indirect: u32,
    mailbox: u16,
    pub menu_strobe: bool,
    argument: u32,
    multiplier: u32,
    divisor: u32,
    pub spi_tx: Option<u16>,
    pub spi_rx: u16,
    pub spi_flags: u8,
    pub sdhc: bool,
    pub md_plus: bool,
    pub command: Option<u16>,
    pending_command: Option<u16>,
    pub response: u16,
}

pod_struct!(Transport { 1 => rx: Fifo, 2 => tx: Fifo, 3 => busy: u8,
    4 => toggle: bool, 5 => game_mode: bool, 6 => indirect: u32, 7 => mailbox: u16,
    8 => menu_strobe: bool, 9 => argument: u32, 10 => multiplier: u32, 11 => divisor: u32,
    12 => spi_tx: Option<u16>, 13 => spi_rx: u16, 14 => spi_flags: u8, 15 => sdhc: bool,
    16 => md_plus: bool, 17 => command: Option<u16>, 18 => pending_command: Option<u16>,
    19 => response: u16 });

pub(crate) enum OverlayWrite {
    Control,
    Command,
    Buffer(usize),
}

impl Transport {
    pub(crate) const fn reset() -> Self {
        Self {
            rx: Fifo::empty(),
            tx: Fifo::empty(),
            busy: 0,
            toggle: false,
            game_mode: true,
            indirect: 0,
            mailbox: 0,
            menu_strobe: false,
            argument: 0,
            multiplier: 0,
            divisor: 0,
            spi_tx: None,
            spi_rx: 0xffff,
            spi_flags: 0,
            sdhc: false,
            md_plus: false,
            command: None,
            pending_command: None,
            response: 0,
        }
    }

    pub(crate) fn valid(self) -> bool {
        [self.rx, self.tx]
            .iter()
            .all(|fifo| fifo.head < FIFO_LEN && fifo.len <= FIFO_LEN)
            && self.busy & !6 == 0
            && self.spi_flags <= 7
            && (self.pending_command.is_none() || self.command.is_some())
    }

    pub(crate) fn clear_busy(&mut self, mask: u8) {
        self.busy &= !mask;
    }

    pub(crate) fn push_rx(&mut self, mem: &mut MemBlock, byte: u8) -> bool {
        self.rx.push(mem, 0, byte)
    }

    pub(crate) fn pop_tx(&mut self, mem: &mut MemBlock) -> Option<u8> {
        self.tx.pop(mem, usize::from(FIFO_LEN))
    }

    pub(crate) fn ack_command(&mut self, response: u16) {
        if self.command.is_some() {
            self.response = response;
            self.command = self.pending_command.take();
        }
    }

    pub(crate) fn read_port(
        self,
        addr: u32,
        board: Board,
        edge: u64,
        mem: &MemBlock,
    ) -> Option<(u16, u16)> {
        let word = match board.mapper {
            Mapper::EverDrivePro => match addr {
                0xa1_30d0 => (u16::from(self.rx.peek(mem, 0).unwrap_or(0xff)), 0xff),
                0xa1_30d2 => (
                    (u16::from(self.rx.len == 0) << 15)
                        | (u16::from(self.tx.len == 0) << 14)
                        | (self.rx.len & 0x7ff),
                    0xffff,
                ),
                0xa1_30d4 => (
                    0x55a0
                        | (u16::from(self.toggle) << 3)
                        | u16::from(self.busy)
                        | u16::from(!self.game_mode),
                    0xffff,
                ),
                0xa1_30d6 => {
                    let ms = edge / u64::from(board.ticks_per_ms.max(1));
                    (
                        u16::from_le_bytes([ms.to_le_bytes()[0], ms.to_le_bytes()[1]]),
                        0xffff,
                    )
                }
                0xa1_30de => (self.mailbox, 0xffff),
                _ => return None,
            },
            Mapper::EverDriveX | Mapper::EverDriveV2 => match addr {
                0xa1_30d0 if board.x_math => ((self.argument >> 16) as u16, 0xffff),
                0xa1_30d2 if board.x_math => ((self.argument & 0xffff) as u16, 0xffff),
                0xa1_30e0 if self.spi_flags & 2 != 0 => (self.spi_rx, 0xffff),
                0xa1_30e0 => (self.spi_rx & 0xff, 0xff),
                0xa1_30e2 => (u16::from(self.rx.peek(mem, 0).unwrap_or(0xff)), 0xff),
                0xa1_30e4 => (
                    (u16::from(self.sdhc) << 14)
                        | (u16::from(self.rx.len != 0) << 2)
                        | (u16::from(self.tx.len != FIFO_LEN) << 1)
                        | u16::from(self.spi_tx.is_none()),
                    0x4007,
                ),
                _ => return None,
            },
            _ => return None,
        };
        Some(word)
    }

    pub(crate) fn read_effect(&mut self, beat: Beat, board: Board, mem: &mut MemBlock) {
        match (board.mapper, beat.addr) {
            (Mapper::EverDrivePro, 0xa1_30d0) => {
                let _ = self.rx.pop(mem, 0);
            }
            (Mapper::EverDriveX | Mapper::EverDriveV2, 0xa1_30e2) if beat.low() => {
                let _ = self.rx.pop(mem, 0);
            }
            (Mapper::EverDrivePro, 0xa1_30d4) => self.toggle = !self.toggle,
            (Mapper::EverDrivePro, 0xa1_30d8) => self.inc_address(),
            (Mapper::EverDriveX | Mapper::EverDriveV2, 0xa1_30e0)
                if self.spi_flags & 6 == 6 && self.spi_tx.is_none() =>
            {
                self.spi_tx = Some(0xffff);
            }
            _ => {}
        }
    }

    pub(crate) fn inc_address(&mut self) {
        self.indirect =
            (self.indirect & 0x8000_0000) | (self.indirect.wrapping_add(1) & 0x7fff_ffff);
    }

    pub(crate) fn write_port(&mut self, beat: Beat, board: Board, mem: &mut MemBlock) {
        let value = beat.low_byte();
        match board.mapper {
            Mapper::EverDrivePro => match beat.addr {
                0xa1_30d0 if beat.low() => {
                    let _ = self.tx.push(mem, usize::from(FIFO_LEN), value);
                }
                0xa1_30d4 if beat.low() => self.busy = value & 6,
                0xa1_30da if beat.low() => {
                    self.indirect = (self.indirect >> 8) | (u32::from(value) << 24);
                }
                0xa1_30dc if beat.low() => self.menu_strobe = true,
                0xa1_30de => self.mailbox = (self.mailbox & !beat.mask) | (beat.data & beat.mask),
                _ => {}
            },
            Mapper::EverDriveX | Mapper::EverDriveV2 => match beat.addr {
                0xa1_30e0 if beat.low() && self.spi_tx.is_none() => {
                    self.spi_tx = Some(if self.spi_flags & 2 != 0 {
                        beat.data
                    } else {
                        u16::from(value)
                    });
                }
                0xa1_30e2 if beat.low() => {
                    let _ = self.tx.push(mem, usize::from(FIFO_LEN), value);
                }
                0xa1_30e6 if beat.low() => self.spi_flags = value & 7,
                _ if board.x_math && beat.word() => self.math(beat.addr, beat.data),
                _ => {}
            },
            _ => {}
        }
    }

    fn math(&mut self, addr: u32, value: u16) {
        let data = u32::from(value);
        match addr {
            0xa1_30d0 => self.argument = (self.argument & 0xffff) | (data << 16),
            0xa1_30d2 => self.argument = (self.argument & 0xffff_0000) | data,
            0xa1_30d4 => self.multiplier = (self.multiplier & 0xffff) | (data << 16),
            0xa1_30d6 => {
                self.multiplier = (self.multiplier & 0xffff_0000) | data;
                self.argument = self.argument.wrapping_mul(self.multiplier);
            }
            0xa1_30d8 => self.divisor = (self.divisor & 0xffff) | (data << 16),
            0xa1_30da => {
                self.divisor = (self.divisor & 0xffff_0000) | data;
                if let Some(result) = self.argument.checked_div(self.divisor) {
                    self.argument = result;
                }
            }
            _ => {}
        }
    }

    pub(crate) fn read_overlay(
        self,
        board: Board,
        addr: u32,
        mem: &MemBlock,
    ) -> Option<(u16, u16)> {
        if !board.md_plus || !self.md_plus {
            return None;
        }
        let mega = matches!(board.mapper, Mapper::MegaSdSsf2 | Mapper::MegaSdWritable);
        let value = match addr {
            0x3_f7f6 => {
                if mega {
                    0x4241
                } else {
                    0x5241
                }
            }
            0x3_f7f8 => 0x5445,
            0x3_f7fa if mega => 0xcd54,
            0x3_f7fc => self.response,
            0x3_f7fe => {
                if self.command.is_some() && !mega {
                    0xffff
                } else {
                    0
                }
            }
            0x3_f800..=0x3_ffff => {
                let offset = BUFFER + (addr - 0x3_f800) as usize;
                u16::from_be_bytes([mem.get(offset)?, mem.get(offset + 1)?])
            }
            _ => return None,
        };
        Some((value, 0xffff))
    }

    pub(crate) fn overlay_write(&self, board: Board, beat: Beat) -> Option<OverlayWrite> {
        if !board.md_plus {
            return None;
        }
        match beat.addr {
            0x3_f7fa if beat.word() => Some(OverlayWrite::Control),
            0x3_f7fe if self.md_plus && beat.word() => Some(OverlayWrite::Command),
            0x3_f800..=0x3_ffff if self.md_plus => Some(OverlayWrite::Buffer(
                BUFFER + (beat.addr - 0x3_f800) as usize,
            )),
            _ => None,
        }
    }

    pub(crate) fn write_overlay(&mut self, board: Board, beat: Beat, mem: &mut MemBlock) -> bool {
        match self.overlay_write(board, beat) {
            Some(OverlayWrite::Control) => self.md_plus = beat.data == 0xcd54,
            Some(OverlayWrite::Command) => {
                if self.command.is_none() {
                    self.command = Some(beat.data);
                } else {
                    self.pending_command = Some(beat.data);
                }
            }
            Some(OverlayWrite::Buffer(offset)) => {
                let _ = mem.set_lane(offset / 2, beat.data, beat.high(), beat.low());
            }
            None => return false,
        }
        true
    }
}
