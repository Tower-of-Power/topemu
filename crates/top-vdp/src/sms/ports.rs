// SPDX-License-Identifier: MPL-2.0
use top_state::{pod_enum, pod_struct};

use super::{COLLISION, FRAME, FrameIrq, OVERFLOW, Revision, VRAM_MASK, Vdp};

#[derive(Clone, Copy, Default)]
#[repr(u8)]
enum Destination {
    #[default]
    ReadVram,
    WriteVram,
    WriteCram,
}

pod_enum!(Destination: u8 { ReadVram = 0, WriteVram = 1, WriteCram = 2 });

#[derive(Clone, Copy, Default)]
pub(super) struct Transfer {
    destination: Destination,
    address: u16,
    data: u8,
}

pod_struct!(Transfer {
    1 => destination: Destination, 2 => address: u16 => 0..0x4000, 3 => data: u8,
});

impl Transfer {
    pub(super) const fn valid(self) -> bool {
        self.address <= VRAM_MASK
            && (!matches!(self.destination, Destination::ReadVram) || self.data == 0)
    }
}

impl Vdp {
    /// A $BF write. Call after processing any coincident raster dot.
    pub fn write_control(&mut self, value: u8) {
        let mode4_bits = self.mode4_bits();
        let s = &mut self.state;
        let low = s.address.to_le_bytes()[0];
        if s.second_command_byte {
            s.address = u16::from_le_bytes([low, value & 0x3f]);
            s.code = value >> 6;
            s.second_command_byte = false;
            match s.code {
                0 => self.issue(Destination::ReadVram, 0),
                2 => {
                    let index = usize::from(value & 0x0f);
                    if let Some(register) = s.registers.get_mut(index) {
                        if index == 0 && *register & 4 != 0 && low & 4 == 0 {
                            s.legacy.previous_mode4_bits = mode4_bits;
                        }
                        *register = low;
                    }
                }
                _ => {}
            }
        } else {
            s.address = (s.address & 0x3f00) | u16::from(value);
            s.second_command_byte = true;
        }
    }

    /// A $BE read returns the old buffer and requests a VRAM refill.
    pub fn read_data(&mut self) -> u8 {
        let data = self.state.read_buffer;
        self.state.second_command_byte = false;
        self.issue(Destination::ReadVram, 0);
        data
    }

    /// A $BE write echoes all eight bits before the memory transfer commits.
    pub fn write_data(&mut self, value: u8) {
        self.state.second_command_byte = false;
        self.state.read_buffer = value;
        let destination = if self.state.code == 3 {
            Destination::WriteCram
        } else {
            Destination::WriteVram
        };
        self.issue(destination, value);
    }

    /// The status byte without interrupt acknowledgment or phase reset.
    #[must_use]
    pub const fn peek_status(&self) -> u8 {
        let frame = if matches!(self.state.frame_irq, FrameIrq::Visible) {
            FRAME
        } else {
            0
        };
        self.state.sprite_status | frame
    }

    /// A $BF read acknowledges both sources and ends any partial command.
    pub fn read_status(&mut self) -> u8 {
        let status = self.peek_status();
        self.state.sprite_status = self.config.revision.idle_status();
        self.state.frame_irq = FrameIrq::Clear;
        self.state.line_pending = false;
        self.state.second_command_byte = false;
        status
    }

    /// Latch the sprite overflow bit and first excluded sprite index.
    pub fn flag_overflow(&mut self, index: u8) {
        if self.state.sprite_status & OVERFLOW == 0 {
            self.state.sprite_status =
                (self.state.sprite_status & COLLISION) | OVERFLOW | (index & 0x1f);
        }
    }

    /// Latch the collision bit.
    pub fn flag_collision(&mut self) {
        self.state.sprite_status |= COLLISION;
    }

    #[must_use]
    pub const fn second_command_byte(&self) -> bool {
        self.state.second_command_byte
    }

    fn issue(&mut self, destination: Destination, data: u8) {
        let s = &mut self.state;
        // U-0400 keeps a single request. All addresses and write data belong
        // to the issue strobe, even if a different command precedes service.
        s.transfer = Some(Transfer {
            destination,
            address: s.address,
            data,
        });
        s.address = (s.address + 1) & VRAM_MASK;
    }

    pub(super) fn service_transfer(&mut self) -> bool {
        let Some(transfer) = self.state.transfer.take() else {
            return false;
        };
        let address = usize::from(transfer.address);
        match transfer.destination {
            Destination::ReadVram => self.state.read_buffer = self.vram.bytes()[address],
            Destination::WriteVram => {
                let _ = self.vram.set(address, transfer.data);
            }
            Destination::WriteCram if self.config.revision != Revision::GameGear3155377 => {
                let _ = self.cram.set(address & 0x1f, transfer.data & 0x3f);
            }
            // GG VDP spec, colour and handheld display. The even-byte
            // latch is independent of the address and of the CPU echo.
            Destination::WriteCram if address & 1 == 0 => {
                self.state.colour_latch = transfer.data;
            }
            Destination::WriteCram => {
                let pair = [self.state.colour_latch, transfer.data & 0x0f];
                let _ = self.cram.write(address & 0x3e, &pair);
            }
        }
        true
    }
}
