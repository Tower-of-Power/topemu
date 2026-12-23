// SPDX-License-Identifier: MPL-2.0
//! # CDIC, the CD-i disc interface chip (IMS66490)
//!
//! ## Used in
//!
//! Philips CD-i players with the first board generations (Mono-I among
//! them), between the drive and the processor. Not wired into a machine
//! yet: this crate is outside the workspace until the family is integrated.
//!
//! ## Overview
//!
//! The chip decodes sectors from the drive, selects them by file and
//! channel, delivers data sectors to the processor through two buffers, and
//! decodes ADPCM audio sectors itself through two more. No datasheet or
//! technical summary is public. Everything here comes from one write-up
//! \[1], which was made by studying the players' disc drivers and states
//! that its register descriptions are still to be written. Confidence:
//! **single source, low**.
//!
//! This crate holds the address map and the stored bytes only. No command,
//! no status bit and no interrupt is modelled, because none is documented
//! ([U-4640], [U-4641], [U-4642]).
//!
//! ## Register map
//!
//! Offsets from the chip base. The chip is 16 bits wide and has no lowest
//! address line: every address is even. Write-up \[1].
//!
//! | Offset | Name | Contents |
//! |---|---|---|
//! | `0x0000–0x09FF` | data buffer 0 | 2560 bytes |
//! | `0x0A00–0x13FF` | data buffer 1 | 2560 bytes |
//! | `0x1400–0x27FF` | — | not described |
//! | `0x2800–0x31FF` | ADPCM buffer 0 | 2560 bytes |
//! | `0x3200–0x3BFF` | ADPCM buffer 1 | 2560 bytes |
//! | `0x3C00` | CMD | command |
//! | `0x3C02` | TIME | disc time, accessed as a long word |
//! | `0x3C06` | FILE | file select |
//! | `0x3C08` | CHAN | channel mask, accessed as a long word |
//! | `0x3C0C` | ACHAN | audio channel mask |
//! | `0x3C80` | DSEL | data select |
//! | `0x3FF4` | ABUF | audio buffer |
//! | `0x3FF6` | XBUF | extra buffer |
//! | `0x3FF8` | DMACTL | DMA control |
//! | `0x3FFA` | AUDCTL | audio control |
//! | `0x3FFC` | IVEC | interrupt vector |
//! | `0x3FFE` | DBUF | data buffer |
//!
//! ## Behaviour and quirks
//!
//! 1. **Access width.** Writes are word or long-word aligned; byte reads
//!    are possible. The drivers use word access except for TIME and CHAN.
//!    Write-up \[1].
//! 2. **Register area is partly memory.** A low-level test is reported to
//!    find chip memory from `0x0000` to `0x3C7F`, so the registers below
//!    `0x3C80` are memory cells that the chip's internal program reads.
//!    Write-up \[1]. This crate stores every word of the whole range and
//!    returns it on read; what the range `0x1400–0x27FF` does is not
//!    described.
//! 3. **Unknown bits.** The write-up asks that bits of unknown function be
//!    kept as written. Storing whole words does that.
//! 4. **Buffer switch.** During Mode 2 reads the chip moves from the data
//!    buffers to the ADPCM buffers when the sector's channel is selected
//!    for direct audio decoding. Write-up \[1]. Not modelled.
//! 5. **Processor stall.** The chip can delay its bus acknowledge to hold
//!    the processor briefly; when and for how long is not known
//!    ([U-4642]). Not modelled.
//!
//! ## Known unknowns
//!
//! - [U-4640]: register bits and command codes.
//! - [U-4641]: interrupt causes, level and vector use.
//! - [U-4642]: DMA handshake and processor stall.
//!
//! ## References
//!
//! - \[1] cdifan, *cdichips*, `ims66490cdic.md`.
//!   <https://github.com/cdifan/cdichips/blob/HEAD/ims66490cdic.md>
//!
//! [U-4640]: ../../../docs/unknowns/U-4640-cdi-cdic-register-bits.md
//! [U-4641]: ../../../docs/unknowns/U-4641-cdi-cdic-interrupt.md
//! [U-4642]: ../../../docs/unknowns/U-4642-cdi-cdic-dma-and-stall.md

/// Bytes of the chip's address range and words stored for it.
pub const SIZE: usize = 0x4000;
pub const WORDS: usize = SIZE / 2;

/// Bytes of one data or ADPCM buffer.
pub const BUFFER_BYTES: usize = 0x0a00;

/// Buffer offsets.
pub const DATA_BUFFER_0: u16 = 0x0000;
pub const DATA_BUFFER_1: u16 = 0x0a00;
pub const ADPCM_BUFFER_0: u16 = 0x2800;
pub const ADPCM_BUFFER_1: u16 = 0x3200;

/// First offset of the register area.
pub const REGISTER_AREA: u16 = 0x3c00;

/// A named register.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Register {
    Command,
    /// Upper and lower word of the disc time. The processor is big-endian,
    /// so the upper word of a long-word access is at the lower address.
    TimeHigh,
    TimeLow,
    File,
    /// Upper and lower word of the channel mask.
    ChannelHigh,
    ChannelLow,
    AudioChannel,
    DataSelect,
    AudioBuffer,
    ExtraBuffer,
    DmaControl,
    AudioControl,
    InterruptVector,
    DataBuffer,
}

/// What an offset inside the chip addresses.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Region {
    /// Data buffer 0 or 1.
    DataBuffer(u8),
    /// ADPCM buffer 0 or 1.
    AdpcmBuffer(u8),
    Register(Register),
    /// Inside the chip's range with no description in the write-up.
    Undescribed,
}

/// Decodes an offset from the chip base. The lowest bit is ignored and the
/// offset wraps at the chip's range.
#[must_use]
pub const fn decode(offset: u16) -> Region {
    let offset = offset & 0x3ffe;
    match offset {
        0x0000..=0x09ff => Region::DataBuffer(0),
        0x0a00..=0x13ff => Region::DataBuffer(1),
        0x2800..=0x31ff => Region::AdpcmBuffer(0),
        0x3200..=0x3bff => Region::AdpcmBuffer(1),
        0x3c00 => Region::Register(Register::Command),
        0x3c02 => Region::Register(Register::TimeHigh),
        0x3c04 => Region::Register(Register::TimeLow),
        0x3c06 => Region::Register(Register::File),
        0x3c08 => Region::Register(Register::ChannelHigh),
        0x3c0a => Region::Register(Register::ChannelLow),
        0x3c0c => Region::Register(Register::AudioChannel),
        0x3c80 => Region::Register(Register::DataSelect),
        0x3ff4 => Region::Register(Register::AudioBuffer),
        0x3ff6 => Region::Register(Register::ExtraBuffer),
        0x3ff8 => Region::Register(Register::DmaControl),
        0x3ffa => Region::Register(Register::AudioControl),
        0x3ffc => Region::Register(Register::InterruptVector),
        0x3ffe => Region::Register(Register::DataBuffer),
        _ => Region::Undescribed,
    }
}

/// The chip as a store of words (quirks 2 and 3). Nothing here acts on a
/// write.
#[derive(Clone, Debug)]
pub struct Cdic {
    words: Box<[u16]>,
}

impl Default for Cdic {
    fn default() -> Self {
        Self::new()
    }
}

impl Cdic {
    /// All words zero. The state after power-on is not documented.
    #[must_use]
    pub fn new() -> Self {
        Self {
            words: vec![0; WORDS].into_boxed_slice(),
        }
    }

    /// Reads the word at an offset from the chip base.
    #[must_use]
    pub fn read_word(&self, offset: u16) -> u16 {
        self.words[usize::from(offset & 0x3ffe) >> 1]
    }

    /// Stores a word at an offset from the chip base.
    pub fn write_word(&mut self, offset: u16, value: u16) {
        self.words[usize::from(offset & 0x3ffe) >> 1] = value;
    }
}
