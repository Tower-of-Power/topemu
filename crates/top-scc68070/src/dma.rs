// SPDX-License-Identifier: MPL-2.0
//! DMA channels and MMU registers of the SCC68070.
//!
//! # Register map
//!
//! DMA channel 1 is at `4000`, channel 2 at `4040`. Offsets inside a channel:
//!
//! | Offset | Register | Bits |
//! |---|---|---|
//! | `00` | `CSR` channel status | 7 operation complete, 5 normal device termination, 4 error, 3 channel active. Write 1 to clear 7, 5 and 4 |
//! | `01` | `CER` channel error | error code; cleared when the error bit is cleared |
//! | `04` | `DCR` device control | |
//! | `05` | `OCR` operation control | |
//! | `06` | `SCR` sequence control | |
//! | `07` | `CCR` channel control | 7 start, 4 abort, 3 interrupt enable, 2–0 interrupt level |
//! | `0A`–`0B` | `MTC` transfer count | word |
//! | `0C`–`0F` | `MAC` memory address | long, 24 bits implemented |
//! | `14`–`17` | `DAC` device address | long, channel 2 only |
//! | `2D` | `CPR` channel priority | dummy: reads `00` on channel 1 and `01` on channel 2 |
//!
//! MMU: `8000` status (read-only), `8001` control (bit 7 enable, bit 6
//! selects 128 or 8 segments), then eight descriptors of 8 bytes from
//! `8040`: `+0` attributes (word), `+2` length (word), `+5` segment number
//! (byte), `+6` base (word).
//!
//! Official \[1] §14.
//!
//! # Behaviour and quirks
//!
//! 1. **Reserved bytes.** Reserved locations inside a DMA block read as all
//!    ones.
//! 2. **Error codes.** `02` timing error, `09` memory bus error, `0A` device
//!    bus error, `11` software abort. From a published register list \[2]
//!    (medium confidence).
//! 3. **Memory to memory.** Only channel 2 can do it; channel 1 has no
//!    device address register.
//! 4. **MMU cost.** With the MMU enabled every external bus cycle of the
//!    processor takes one more clock. A fault raised by the MMU sets `BM` in
//!    the special status word.
//! 5. **Not modelled yet.** The transfer engine, the request and acknowledge
//!    pins, and address translation are later tickets. The fields of `DCR`,
//!    `OCR`, `SCR` and of the segment attributes are transcribed with them.
//!
//! # References
//!
//! - \[1] Philips Semiconductors, *SCC68070 Product specification*, April
//!   1993, §14 and the DMA and MMU sections.
//! - \[2] Chipdir register list for the 68070 (archived copy cited in
//!   `docs/research/cdi/scc68070.md`).

use top_state::pod_struct;

/// Offsets inside a DMA channel block.
pub const CSR: u8 = 0x00;
pub const CER: u8 = 0x01;
pub const DCR: u8 = 0x04;
pub const OCR: u8 = 0x05;
pub const SCR: u8 = 0x06;
pub const CCR: u8 = 0x07;
pub const MTC: u8 = 0x0a;
pub const MAC: u8 = 0x0c;
pub const DAC: u8 = 0x14;
pub const CPR: u8 = 0x2d;

/// `CSR` bits.
pub const CSR_COMPLETE: u8 = 0x80;
pub const CSR_DEVICE_TERMINATION: u8 = 0x20;
pub const CSR_ERROR: u8 = 0x10;
pub const CSR_ACTIVE: u8 = 0x08;
pub const CSR_CLEARABLE: u8 = 0xb0;

/// `CCR` bits.
pub const CCR_START: u8 = 0x80;
pub const CCR_ABORT: u8 = 0x10;
pub const CCR_INTERRUPT_ENABLE: u8 = 0x08;
pub const CCR_LEVEL: u8 = 0x07;

/// `CER` codes (quirk 2).
pub const CER_TIMING: u8 = 0x02;
pub const CER_MEMORY_BUS: u8 = 0x09;
pub const CER_DEVICE_BUS: u8 = 0x0a;
pub const CER_SOFTWARE_ABORT: u8 = 0x11;

/// Implemented bits of the address counters.
pub const ADDRESS_MASK: u32 = 0x00ff_ffff;

/// Registers of one DMA channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DmaChannel {
    status: u8,
    error: u8,
    device_control: u8,
    operation_control: u8,
    sequence_control: u8,
    channel_control: u8,
    transfer_count: u16,
    memory_address: u32,
    device_address: u32,
}

pod_struct!(DmaChannel {
    1 => status: u8,
    2 => error: u8,
    3 => device_control: u8,
    4 => operation_control: u8,
    5 => sequence_control: u8,
    6 => channel_control: u8,
    7 => transfer_count: u16,
    8 => memory_address: u32,
    9 => device_address: u32,
});

impl Default for DmaChannel {
    fn default() -> Self {
        Self::RESET
    }
}

impl DmaChannel {
    /// An idle channel with its interrupt off.
    pub const RESET: Self = Self {
        status: 0,
        error: 0,
        device_control: 0,
        operation_control: 0,
        sequence_control: 0,
        channel_control: 0,
        transfer_count: 0,
        memory_address: 0,
        device_address: 0,
    };

    /// Reads the byte at `offset` (0–63) of channel `channel` (0 or 1).
    #[must_use]
    pub const fn read(&self, channel: u8, offset: u8) -> u8 {
        match offset {
            0x00 => self.status,
            0x01 => self.error,
            0x04 => self.device_control,
            0x05 => self.operation_control,
            0x06 => self.sequence_control,
            0x07 => self.channel_control,
            0x0a..=0x0b => self.transfer_count.to_be_bytes()[(offset - 0x0a) as usize],
            0x0c..=0x0f => self.memory_address.to_be_bytes()[(offset - 0x0c) as usize],
            0x14..=0x17 if channel != 0 => {
                self.device_address.to_be_bytes()[(offset - 0x14) as usize]
            }
            0x2d => channel & 1,
            // Quirk 1.
            _ => 0xff,
        }
    }

    /// Writes the byte at `offset` (0–63) of channel `channel` (0 or 1).
    pub const fn write(&mut self, channel: u8, offset: u8, value: u8) {
        match offset {
            0x00 => {
                let cleared = value & CSR_CLEARABLE;
                self.status &= !cleared;
                if cleared & CSR_ERROR != 0 {
                    self.error = 0;
                }
            }
            0x04 => self.device_control = value,
            0x05 => self.operation_control = value,
            0x06 => self.sequence_control = value,
            0x07 => self.channel_control = value,
            0x0a..=0x0b => {
                let mut bytes = self.transfer_count.to_be_bytes();
                bytes[(offset - 0x0a) as usize] = value;
                self.transfer_count = u16::from_be_bytes(bytes);
            }
            0x0c..=0x0f => {
                let mut bytes = self.memory_address.to_be_bytes();
                bytes[(offset - 0x0c) as usize] = value;
                self.memory_address = u32::from_be_bytes(bytes) & ADDRESS_MASK;
            }
            0x14..=0x17 if channel != 0 => {
                let mut bytes = self.device_address.to_be_bytes();
                bytes[(offset - 0x14) as usize] = value;
                self.device_address = u32::from_be_bytes(bytes) & ADDRESS_MASK;
            }
            // The error register is read-only, the priority register is a
            // dummy, and the rest is reserved.
            _ => {}
        }
    }

    /// Interrupt level of the channel, 0 when its interrupt is disabled.
    #[must_use]
    pub const fn interrupt_level(&self) -> u8 {
        if self.channel_control & CCR_INTERRUPT_ENABLE != 0 {
            self.channel_control & CCR_LEVEL
        } else {
            0
        }
    }

    /// True while a status flag that can interrupt is set. Which flags
    /// request the interrupt is inferred from their names (quirk 5).
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.status & (CSR_COMPLETE | CSR_DEVICE_TERMINATION | CSR_ERROR) != 0
    }

    #[must_use]
    pub const fn transfer_count(&self) -> u16 {
        self.transfer_count
    }

    #[must_use]
    pub const fn memory_address(&self) -> u32 {
        self.memory_address
    }

    #[must_use]
    pub const fn device_address(&self) -> u32 {
        self.device_address
    }
}

/// `MCR` bits.
pub const MCR_ENABLE: u8 = 0x80;
pub const MCR_SEGMENTS_128: u8 = 0x40;

/// One MMU segment descriptor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Segment {
    pub attributes: u16,
    pub length: u16,
    pub number: u8,
    pub base: u16,
}

pod_struct!(Segment {
    1 => attributes: u16,
    2 => length: u16,
    3 => number: u8,
    4 => base: u16,
});

impl Default for Segment {
    fn default() -> Self {
        Self::CLEARED
    }
}

impl Segment {
    /// A descriptor with every field zero.
    pub const CLEARED: Self = Self {
        attributes: 0,
        length: 0,
        number: 0,
        base: 0,
    };
}

/// MMU registers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mmu {
    status: u8,
    control: u8,
    segments: [Segment; 8],
}

pod_struct!(Mmu {
    1 => status: u8,
    2 => control: u8,
    3 => segments: [Segment; 8],
});

impl Default for Mmu {
    fn default() -> Self {
        Self::RESET
    }
}

impl Mmu {
    /// Translation off, descriptors zero.
    pub const RESET: Self = Self {
        status: 0,
        control: 0,
        segments: [Segment::CLEARED; 8],
    };

    /// True when translation is on (and bus cycles take one more clock).
    #[must_use]
    pub const fn enabled(&self) -> bool {
        self.control & MCR_ENABLE != 0
    }

    #[must_use]
    pub const fn status(&self) -> u8 {
        self.status
    }

    #[must_use]
    pub const fn control(&self) -> u8 {
        self.control
    }

    pub const fn write_control(&mut self, value: u8) {
        self.control = value;
    }

    /// Descriptor `index` (0–7).
    #[must_use]
    pub const fn segment(&self, index: u8) -> &Segment {
        &self.segments[(index & 7) as usize]
    }

    /// Reads byte `offset` (0–7) of descriptor `index`. Byte 4 is not
    /// assigned and reads as written zero.
    #[must_use]
    pub const fn read_descriptor(&self, index: u8, offset: u8) -> u8 {
        let segment = self.segment(index);
        match offset & 7 {
            0 => segment.attributes.to_be_bytes()[0],
            1 => segment.attributes.to_be_bytes()[1],
            2 => segment.length.to_be_bytes()[0],
            3 => segment.length.to_be_bytes()[1],
            5 => segment.number,
            6 => segment.base.to_be_bytes()[0],
            7 => segment.base.to_be_bytes()[1],
            _ => 0,
        }
    }

    /// Writes byte `offset` (0–7) of descriptor `index`.
    pub const fn write_descriptor(&mut self, index: u8, offset: u8, value: u8) {
        let segment = &mut self.segments[(index & 7) as usize];
        match offset & 7 {
            0 => segment.attributes = (segment.attributes & 0x00ff) | ((value as u16) << 8),
            1 => segment.attributes = (segment.attributes & 0xff00) | value as u16,
            2 => segment.length = (segment.length & 0x00ff) | ((value as u16) << 8),
            3 => segment.length = (segment.length & 0xff00) | value as u16,
            5 => segment.number = value,
            6 => segment.base = (segment.base & 0x00ff) | ((value as u16) << 8),
            7 => segment.base = (segment.base & 0xff00) | value as u16,
            _ => {}
        }
    }

    /// Reset: translation off.
    pub const fn reset(&mut self) {
        self.control &= !MCR_ENABLE;
    }
}
