// SPDX-License-Identifier: MPL-2.0
//! Byte-wide port transfers for the SMS/GG VDPs: command pair, prefetch, read-buffer echo and the GG colour latch. Citations refer to the numbered references in `crates/top-vdp/src/sms/mod.rs`.
//!
//! ### Z80 ports and byte transfers
//!
//! | Port | Read | Write | Evidence |
//! |---|---|---|---|
//! | $BE | Return data buffer, then fetch next VRAM byte | Send data to VRAM or CRAM | \[1] pp. 12–14, \[2] pp. 16–20 (`official` for port assignments), \[6] §3 (`single-source` for buffering) |
//! | $BF | Sample status and acknowledge VDP interrupts | First or second command byte | \[1] pp. 12–14, \[2] pp. 16–17 (`official`) |
//! | $7E / $7F | Live V / latched H respectively | PSG data on either port | \[6] §§2, 11 (`single-source`), \[2] pp. 33–35 (`official` for GG) |
//!
//! The system spec in owns address decoding, mirrors, PSG routing and the external TH pin levels. This spec starts at the decoded $BE/$BF accesses, $7E/$7F reads and TH input to the VDP latch. A counter read leaves the command pair alone. \[6] §§2–3, \[18] mirror and latch cases (`single-source`).
//!
//! A command is little-endian. The first write replaces address bits 7–0 immediately, retaining the old high address and access code. The second replaces address bits 13–8 with its low six bits and selects the operation with bits 7–6. After either a complete command, a status read, or **any** data access, the next control write starts a new pair. Aborting a pair leaves the first byte's address change in effect. There is one 14-bit address shared by VRAM reads, VRAM writes and CRAM writes. After $3FFF comes $0000. CRAM aliases this address through its own smaller decoder. \[2] pp. 17–20 (`official` for phase reset), \[6] §3, \[37], \[38] (`consensus` for side effects).
//!
//! | Second byte D7–6 | On command completion | Destination of subsequent data write |
//! |---|---|---|
//! | 00 | Fetch VRAM at the new address into the buffer and advance one byte | VRAM, already at the next address |
//! | 01 | Set address for writing, leave buffer intact | VRAM |
//! | 10 | First byte is register data. Low nibble of second byte selects R0–RF. D5–4 do not participate in register selection, but still enter the address | VRAM |
//! | 11 | Set colour address, leave buffer intact | CRAM |
//!
//! Table evidence: \[1] pp. 12–13 (`official` for the four operations), \[6] §3, \[37], \[38] (`consensus` for prefetch, register select and subsequent data destination). Every data read returns the **old** buffer, initiates a VRAM read at the current address and increments once, whatever the code. A correctly spaced read command therefore needs no dummy read. A data write advances once. On SMS it loads the **full CPU byte** into the read buffer, even when CRAM discards its high bits. A subsequent read can echo that byte. There is no port operation for reading a palette entry. \[6] §§3, 5, \[37], \[38] (`consensus` for SMS). On native GG the echo after an odd colour commit is disputed. The demo uses a separate colour latch and echoes the last CPU data byte. [U-0409].
//!
//! [U-0409]: archived source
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
