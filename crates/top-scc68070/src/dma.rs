// SPDX-License-Identifier: MPL-2.0
//! DMA controller of the SCC68070.
//!
//! # Register map
//!
//! DMA channel 1 is at `4000`, channel 2 at `4040`. Offsets inside a channel:
//!
//! | Offset | Register | Bits |
//! |---|---|---|
//! | `00` | `CSR` channel status | 7 operation complete, 5 normal device termination, 4 error, 3 channel active. Write 1 to clear 7, 5 and 4 |
//! | `01` | `CER` channel error | error code; cleared when the error bit is cleared |
//! | `04` | `DCR` device control | 7 request mode (0 burst, 1 cycle steal), 5–4 device type (`00` addressed by `DAC`, `11` addressed by the acknowledge line, others reserved), 3 device port size (0 byte, 1 word; channel 2). On channel 1 bit 3 reads 1 when either size bit of `OCR` is set |
//! | `05` | `OCR` operation control | 7 direction (0 memory to device), 5–4 operand size (`00` byte, `01` word, others reserved); bit 1 reads 1 |
//! | `06` | `SCR` sequence control | channel 2 only: 3–2 memory address count, 1–0 device address count (`00` fixed, `01` up, others reserved) |
//! | `07` | `CCR` channel control | 7 start, 4 abort (reads 0), 3 interrupt enable, 2–0 interrupt level |
//! | `0A`–`0B` | `MTC` transfer count | word |
//! | `0C`–`0F` | `MAC` memory address | long, 24 bits implemented |
//! | `14`–`17` | `DAC` device address | long, channel 2 only |
//! | `2D` | `CPR` channel priority | dummy: reads `00` on channel 1 and `01` on channel 2 |
//!
//! Official \[1] §8.5 and §14. Unused bits read as their default value
//! whatever was written.
//!
//! # Behaviour and quirks
//!
//! 1. **Reserved bytes.** Reserved locations inside a DMA block read as all
//!    ones.
//! 2. **Error codes.** `02` timing error, `09` memory bus error, `0A` device
//!    bus error, `11` software abort. Official \[1] Table 44.
//! 3. **Memory to memory.** Only channel 2 has a device address. With device
//!    type `00` it moves each operand with a read cycle and a write cycle;
//!    with type `11` one cycle moves it between memory and the acknowledged
//!    device.
//! 4. **Addresses are physical.** DMA cycles do not go through the MMU.
//!    Official \[1] §7.1.
//! 5. **Start.** Writing 1 to `CCR` bit 7 clears pending requests and sets
//!    the active flag; the start bit itself reads 0 again. A start while any
//!    `CSR` bit is set is a timing error. Official \[1] §8.4.1, Table 44.
//!    What a timing error does beyond the error flag and code is not stated
//!    ([U-4610]); here it sets those two and nothing else, so a running
//!    operation goes on.
//! 6. **One operand.** Each operand lowers `MTC` by one and steps the address
//!    counters by 1 (byte) or 2 (word) when they count. A word operand on a
//!    byte port takes two device cycles, and the device address steps by 2 at
//!    each of them, so the bytes stay on one half of the bus. Official \[1]
//!    §8.5.2, §8.5.5.
//! 7. **End.** The operation ends when `MTC` reaches zero, when the device
//!    asserts `DONE` during its acknowledge (also sets normal device
//!    termination), on a bus error, or by software abort. Every end sets
//!    operation complete and clears active; the last two set error and the
//!    code. Official \[1] §8.4.3, §8.4.4, §8.5.6.
//! 8. **Interrupt.** The channel requests its interrupt while operation
//!    complete is set, if enabled. Official \[1] §8.4.6.
//! 9. **Order.** Channel 1 comes before channel 2, then external masters,
//!    then the processor. Official \[1] §8.3.
//! 10. **Transfer count of zero.** Decrementing first gives 65536 operands.
//!     Inferred; not stated ([U-4610]).
//!
//! This module decides what the next operand is; the bus owner performs the
//! cycles, because only it knows the devices behind the acknowledge lines and
//! how long a cycle takes.
//!
//! # Known unknowns
//!
//! - [U-4610]: start errors, abort while idle, a transfer count of zero.
//!
//! # References
//!
//! - \[1] Philips Semiconductors, *SCC68070 Product specification*, April
//!   1993, §7.1, §8 (pages 45–56), §14.
//!
//! [U-4610]: ../../../docs/unknowns/U-4610-cdi-scc68070-dma-start-rules.md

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

/// `DCR` bits.
pub const DCR_CYCLE_STEAL: u8 = 0x80;
pub const DCR_DEVICE_TYPE: u8 = 0x30;
pub const DCR_WORD_PORT: u8 = 0x08;

/// `OCR` bits.
pub const OCR_TO_MEMORY: u8 = 0x80;
pub const OCR_SIZE: u8 = 0x30;
pub const OCR_WORD: u8 = 0x10;
/// Bit that reads 1.
pub const OCR_ONES: u8 = 0x02;

/// `SCR` fields and their only counting code.
pub const SCR_MEMORY: u8 = 0x0c;
pub const SCR_MEMORY_UP: u8 = 0x04;
pub const SCR_DEVICE: u8 = 0x03;
pub const SCR_DEVICE_UP: u8 = 0x01;

/// `CER` codes (quirk 2).
pub const CER_TIMING: u8 = 0x02;
pub const CER_MEMORY_BUS: u8 = 0x09;
pub const CER_DEVICE_BUS: u8 = 0x0a;
pub const CER_SOFTWARE_ABORT: u8 = 0x11;

/// Implemented bits of the address counters.
pub const ADDRESS_MASK: u32 = 0x00ff_ffff;

/// Where the device side of an operand is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Device {
    /// Behind the channel's acknowledge line: one bus cycle per operand.
    Acknowledged,
    /// At an address: a read cycle and a write cycle per operand. On a byte
    /// port a word operand takes two device cycles; the second one is at
    /// `address + 2` when the address counts and at `address` when it does
    /// not (quirk 6).
    Addressed {
        address: u32,
        counts: bool,
        word_port: bool,
    },
}

/// The next transfer of an active channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Operand {
    /// True from device to memory.
    pub to_memory: bool,
    /// True for a word, false for a byte.
    pub word: bool,
    pub memory_address: u32,
    pub device: Device,
}

/// Which side of a transfer met a bus error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BusSide {
    Memory,
    Device,
}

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
            0x04 if channel != 0 => self.device_control & 0xb8,
            0x04 => {
                let sized = self.operation_control & OCR_SIZE != 0;
                (self.device_control & 0xb0) | if sized { DCR_WORD_PORT } else { 0 }
            }
            0x05 => (self.operation_control & (OCR_TO_MEMORY | OCR_SIZE)) | OCR_ONES,
            // Channel 1 always counts its memory address up; that its fixed
            // field reads as the counting code is inferred.
            0x06 if channel == 0 => SCR_MEMORY_UP,
            0x06 => self.sequence_control & (SCR_MEMORY | SCR_DEVICE),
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
            0x07 => self.write_channel_control(value),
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

    /// Quirks 5 and 7: an abort also drops a start in the same write.
    const fn write_channel_control(&mut self, value: u8) {
        self.channel_control = value & (CCR_INTERRUPT_ENABLE | CCR_LEVEL);
        if value & CCR_ABORT != 0 {
            if self.active() {
                self.fail(CER_SOFTWARE_ABORT);
            }
        } else if value & CCR_START != 0 {
            if self.status == 0 {
                self.status = CSR_ACTIVE;
            } else {
                self.status |= CSR_ERROR;
                self.error = CER_TIMING;
            }
        }
    }

    const fn fail(&mut self, code: u8) {
        self.status = (self.status & !CSR_ACTIVE) | CSR_COMPLETE | CSR_ERROR;
        self.error = code;
    }

    /// True from the start until the operation ends.
    #[must_use]
    pub const fn active(&self) -> bool {
        self.status & CSR_ACTIVE != 0
    }

    /// True when the device asks for each operand separately; false when one
    /// request may move several operands over consecutive cycles.
    #[must_use]
    pub const fn cycle_steal(&self) -> bool {
        self.device_control & DCR_CYCLE_STEAL != 0
    }

    /// The transfer the channel does at its next request, `None` while it is
    /// idle. `channel` is 0 or 1.
    #[must_use]
    pub const fn operand(&self, channel: u8) -> Option<Operand> {
        if !self.active() {
            return None;
        }
        Some(Operand {
            to_memory: self.operation_control & OCR_TO_MEMORY != 0,
            word: self.word(),
            memory_address: self.memory_address,
            device: if self.addressed(channel) {
                Device::Addressed {
                    address: self.device_address,
                    counts: self.sequence_control & SCR_DEVICE == SCR_DEVICE_UP,
                    word_port: self.device_control & DCR_WORD_PORT != 0,
                }
            } else {
                Device::Acknowledged
            },
        })
    }

    const fn word(&self) -> bool {
        self.operation_control & OCR_SIZE == OCR_WORD
    }

    const fn addressed(&self, channel: u8) -> bool {
        channel != 0 && self.device_control & DCR_DEVICE_TYPE == 0
    }

    /// The operand moved. `device_done` is the `DONE` line driven by the
    /// device during its acknowledge. Returns true when the transfer count
    /// ran out, which is when the chip drives `DONE` itself.
    pub const fn complete(&mut self, channel: u8, device_done: bool) -> bool {
        if !self.active() {
            return false;
        }
        let step = if self.word() { 2 } else { 1 };
        if channel == 0 || self.sequence_control & SCR_MEMORY == SCR_MEMORY_UP {
            self.memory_address = (self.memory_address + step) & ADDRESS_MASK;
        }
        if self.addressed(channel) && self.sequence_control & SCR_DEVICE == SCR_DEVICE_UP {
            let split = self.word() && self.device_control & DCR_WORD_PORT == 0;
            let step = if split { 2 * step } else { step };
            self.device_address = (self.device_address + step) & ADDRESS_MASK;
        }
        self.transfer_count = self.transfer_count.wrapping_sub(1);
        let exhausted = self.transfer_count == 0;
        if exhausted || device_done {
            self.status = (self.status & !CSR_ACTIVE) | CSR_COMPLETE;
        }
        if device_done {
            self.status |= CSR_DEVICE_TERMINATION;
        }
        exhausted
    }

    /// A cycle of the operand ended in a bus error without a rerun.
    pub const fn bus_error(&mut self, side: BusSide) {
        if self.active() {
            self.fail(match side {
                BusSide::Memory => CER_MEMORY_BUS,
                BusSide::Device => CER_DEVICE_BUS,
            });
        }
    }

    /// The condition of the channel's interrupt (quirk 8). The level is 0
    /// while the interrupt is disabled.
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.status & CSR_COMPLETE != 0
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
