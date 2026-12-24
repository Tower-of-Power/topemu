// SPDX-License-Identifier: MPL-2.0
//! Processor-visible registers of the MCD212.
//!
//! # Register map
//!
//! Two blocks of 16 bytes: channel 2 at `0x4FFFE0`, channel 1 at `0x4FFFF0`.
//! Every register is write-only except the status byte. Official \[1] §9.
//!
//! | Offset | Name | Access | Bits |
//! |---|---|---|---|
//! | `+0` | `CSR1W` | write word | 15 `DI1`, 9 `DD1`, 8 `DD2`, 5 `TD`, 3 `DD`, 1 `ST`, 0 `BE` |
//! | `+0` | `CSR2W` | write word | 15 `DI2` |
//! | `+1` | `CSR1R` | read byte | 7 `DA`, 5 `PA` |
//! | `+1` | `CSR2R` | read byte | 2 `IT1`, 1 `IT2`, 0 `BE`; the read clears all three |
//! | `+2` | `DCR1` | write word | 15 `DE`, 14 `CF`, 13 `FD`, 12 `SM`, 11 `CM1`, 9 `IC1`, 8 `DC1`, 5–0 video start `A21`–`A16` |
//! | `+2` | `DCR2` | write word | 11 `CM2`, 9 `IC2`, 8 `DC2`, 5–0 video start `A21`–`A16` |
//! | `+4` | `VSR` | write word | video start `A15`–`A0` |
//! | `+8` | `DDR` | write word | 11 `MF1`, 10 `MF2`, 9 `FT1`, 8 `FT2`, 5–0 DCA pointer `A21`–`A16` |
//! | `+A` | `DCP` | write word | DCA pointer `A15`–`A2` |
//!
//! # Behaviour and quirks
//!
//! 1. **`DCR1` global bits.** `DE` enables the display, `CF` selects the
//!    crystal family (0 = 28 MHz, 1 = 30 or 30.2097 MHz), `FD` the field rate
//!    (0 = 50 Hz, 1 = 60 Hz), `SM` interlace. They exist in channel 1 only.
//! 2. **`CM`.** 0 = 8 bits per pixel at CLK/4, 1 = 4 bits per pixel at CLK/2.
//! 3. **File type.** `FT1`,`FT2`: `0x` bitmap, `10` run-length, `11` mosaic.
//!    **Mosaic factor.** `MF1`,`MF2` select 2, 4, 8 or 16.
//! 4. **Interrupt.** The interrupt output is asserted while
//!    `(IT1 and not DI1) or (IT2 and not DI2)` (\[1] §3.8 and the `CSRxW` bit
//!    text). The `CSR2R` bit text states the opposite sense for `DI`; this
//!    crate follows §3.8 and records the conflict in [U-4623].
//! 5. **Status.** `DA` is high during the active lines of the field, not per
//!    line. `PA` is 1 during the odd field. Both follow the counters in
//!    [`beam`](crate::beam); the exact edges are [U-4620].
//! 6. **`CSR1W` system bits.** `ST` selects the standard (360-pixel class)
//!    window. `TD` changes the DRAM bank decode. `DD` with `DD1`,`DD2` selects
//!    a shorter ROM acknowledge delay. `BE` enables the bus-error timer.
//!    The delay table is owned by `timing`.
//! 7. **Reset.** The control bits are cleared. Official \[1] §3.1.
//! 8. **Byte writes.** A byte write changes its own half of the register.
//!    Single source \[2]; the datasheet describes word writes only.
//!
//! # Known unknowns
//!
//! - [U-4620]: positions of the `DA` edges and of the interrupt.
//! - [U-4623]: interrupt-disable polarity.
//!
//! # References
//!
//! - \[1] Motorola, *MCD212 Video Decoder and System Controller*, MCD212/D
//!   rev 0, 1995, §3.1, §3.8, §9.
//! - \[2] MAME at commit `6d6de13e5f388ada44a7a1aa39e3ea1d6876563a`,
//!   `src/mame/philips/mcd212.cpp:848-918`. Behaviour read; no code taken.
//!
//! [U-4620]: ../../../docs/unknowns/U-4620-cdi-mcd212-fetch-positions.md
//! [U-4623]: ../../../docs/unknowns/U-4623-cdi-mcd212-interrupt-disable-polarity.md

use crate::program::DisplayParameters;
use top_state::pod_struct;

/// First address of the register file.
pub const REGISTER_BASE: u32 = 0x004f_ffe0;
/// Last address of the register file.
pub const REGISTER_LAST: u32 = 0x004f_ffff;

/// Register offsets inside a channel block.
pub const CSR: u32 = 0x0;
pub const DCR: u32 = 0x2;
pub const VSR: u32 = 0x4;
pub const DDR: u32 = 0x8;
pub const DCP: u32 = 0xa;

/// `CSR1W` bits.
pub const CSR1W_DI1: u16 = 0x8000;
pub const CSR1W_DD1: u16 = 0x0200;
pub const CSR1W_DD2: u16 = 0x0100;
pub const CSR1W_TD: u16 = 0x0020;
pub const CSR1W_DD: u16 = 0x0008;
pub const CSR1W_ST: u16 = 0x0002;
pub const CSR1W_BE: u16 = 0x0001;
/// `CSR2W` bit.
pub const CSR2W_DI2: u16 = 0x8000;
/// Bits of `CSR1W` and `CSR2W` that are stored.
pub const CSR1W_MASK: u16 = 0x832b;
pub const CSR2W_MASK: u16 = 0x8000;

/// `CSR1R` bits.
pub const CSR1R_DA: u8 = 0x80;
pub const CSR1R_PA: u8 = 0x20;
/// `CSR2R` bits.
pub const CSR2R_IT1: u8 = 0x04;
pub const CSR2R_IT2: u8 = 0x02;
pub const CSR2R_BE: u8 = 0x01;

/// `DCR` bits. The first four exist in channel 1 only.
pub const DCR_DE: u16 = 0x8000;
pub const DCR_CF: u16 = 0x4000;
pub const DCR_FD: u16 = 0x2000;
pub const DCR_SM: u16 = 0x1000;
pub const DCR_CM: u16 = 0x0800;
pub const DCR_IC: u16 = 0x0200;
pub const DCR_DC: u16 = 0x0100;
/// High pointer bits held in `DCR` and `DDR`.
pub const POINTER_HIGH: u16 = 0x003f;
pub const DCR1_MASK: u16 = 0xfb3f;
pub const DCR2_MASK: u16 = 0x0b3f;

/// `DDR` bits.
pub const DDR_MF: u16 = 0x0c00;
pub const DDR_FT: u16 = 0x0300;
pub const DDR_MASK: u16 = 0x0f3f;
/// `DCP` holds `A15`–`A2`.
pub const DCP_MASK: u16 = 0xfffc;

/// One of the two display channels. Channel 1 feeds plane A from the DRAM
/// bank at `0x000000`, channel 2 feeds plane B from the bank at `0x200000`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Channel {
    One,
    Two,
}

impl Channel {
    /// Index into per-channel arrays, channel 1 first.
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::One => 0,
            Self::Two => 1,
        }
    }

    /// First address of the channel's register block.
    #[must_use]
    pub const fn register_base(self) -> u32 {
        match self {
            Self::One => 0x004f_fff0,
            Self::Two => 0x004f_ffe0,
        }
    }

    /// First address of the channel's DRAM bank.
    #[must_use]
    pub const fn dram_base(self) -> u32 {
        match self {
            Self::One => 0x0000_0000,
            Self::Two => 0x0020_0000,
        }
    }

    /// ICA start for a field. `even_field` matters only with interlace on.
    #[must_use]
    pub const fn ica_start(self, even_field: bool) -> u32 {
        self.dram_base() + if even_field { 0x404 } else { 0x400 }
    }

    /// The channel that owns a register address, if any.
    #[must_use]
    pub const fn of_address(address: u32) -> Option<Self> {
        match address & 0x00ff_fff0 {
            0x004f_fff0 => Some(Self::One),
            0x004f_ffe0 => Some(Self::Two),
            _ => None,
        }
    }
}

/// The write-only registers of one channel, as last written.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChannelRegisters {
    pub csrw: u16,
    pub dcr: u16,
    pub vsr: u16,
    pub ddr: u16,
    pub dcp: u16,
}

pod_struct!(ChannelRegisters {
    1 => csrw: u16,
    2 => dcr: u16,
    3 => vsr: u16,
    4 => ddr: u16,
    5 => dcp: u16,
});

impl Default for ChannelRegisters {
    fn default() -> Self {
        Self::CLEARED
    }
}

impl ChannelRegisters {
    /// Every register bit clear, the state the reset pin leaves.
    pub const CLEARED: Self = Self {
        csrw: 0,
        dcr: 0,
        vsr: 0,
        ddr: 0,
        dcp: 0,
    };

    /// Stores a word written at `offset` (0, 2, 4, 8 or 10) of `channel`.
    /// Returns false for an offset with no register.
    pub const fn write_word(&mut self, channel: Channel, offset: u32, value: u16) -> bool {
        self.write(channel, offset, value, 0xffff)
    }

    /// The same for the byte lanes set in `lanes` (quirk 8).
    pub const fn write(&mut self, channel: Channel, offset: u32, value: u16, lanes: u16) -> bool {
        let one = matches!(channel, Channel::One);
        let (register, mask) = match offset {
            CSR => (&mut self.csrw, if one { CSR1W_MASK } else { CSR2W_MASK }),
            DCR => (&mut self.dcr, if one { DCR1_MASK } else { DCR2_MASK }),
            VSR => (&mut self.vsr, 0xffff),
            DDR => (&mut self.ddr, DDR_MASK),
            DCP => (&mut self.dcp, DCP_MASK),
            _ => return false,
        };
        *register = ((*register & !lanes) | (value & lanes)) & mask;
        true
    }

    /// The 22-bit video start pointer written by the processor.
    #[must_use]
    pub fn video_start(&self) -> u32 {
        (u32::from(self.dcr & POINTER_HIGH) << 16) | u32::from(self.vsr)
    }

    /// The 22-bit DCA pointer written by the processor.
    #[must_use]
    pub fn dca_pointer(&self) -> u32 {
        (u32::from(self.ddr & POINTER_HIGH) << 16) | u32::from(self.dcp)
    }

    /// Loads the video start pointer from a control instruction.
    pub const fn set_video_start(&mut self, address: u32) {
        self.dcr = (self.dcr & !POINTER_HIGH) | ((address >> 16) as u16 & POINTER_HIGH);
        self.vsr = (address & 0xffff) as u16;
    }

    /// Loads the DCA pointer from a control instruction.
    pub const fn set_dca_pointer(&mut self, address: u32) {
        self.ddr = (self.ddr & !POINTER_HIGH) | ((address >> 16) as u16 & POINTER_HIGH);
        self.dcp = (address & 0xffff) as u16 & DCP_MASK;
    }

    /// Loads `CM`, the mosaic factor and the file type from a control
    /// instruction.
    pub fn set_display_parameters(&mut self, parameters: DisplayParameters) {
        self.dcr = if parameters.cm {
            self.dcr | DCR_CM
        } else {
            self.dcr & !DCR_CM
        };
        self.ddr = (self.ddr & !(DDR_MF | DDR_FT))
            | (u16::from(parameters.mosaic & 3) << 10)
            | (u16::from(parameters.file_type & 3) << 8);
    }

    /// `IC`: the ICA of this channel runs (with `DE` of channel 1).
    #[must_use]
    pub const fn ica_enabled(&self) -> bool {
        self.dcr & DCR_IC != 0
    }

    /// `DC`: the DCA of this channel runs (with `IC` and `DE`).
    #[must_use]
    pub const fn dca_enabled(&self) -> bool {
        self.dcr & (DCR_IC | DCR_DC) == DCR_IC | DCR_DC
    }

    /// `CM`: 4 bits per pixel at CLK/2.
    #[must_use]
    pub const fn four_bit(&self) -> bool {
        self.dcr & DCR_CM != 0
    }

    /// `FT1`,`FT2` as a 2-bit code.
    #[must_use]
    pub const fn file_type(&self) -> u8 {
        ((self.ddr & DDR_FT) >> 8) as u8
    }

    /// `MF1`,`MF2` as a 2-bit code.
    #[must_use]
    pub const fn mosaic_code(&self) -> u8 {
        ((self.ddr & DDR_MF) >> 10) as u8
    }
}

/// How a line's coded bytes are laid out. From `FT1`,`FT2`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileType {
    Bitmap,
    RunLength,
    Mosaic,
}

impl FileType {
    /// Decodes the 2-bit code; both `00` and `01` are bitmap.
    #[must_use]
    pub const fn from_code(code: u8) -> Self {
        match code & 3 {
            2 => Self::RunLength,
            3 => Self::Mosaic,
            _ => Self::Bitmap,
        }
    }
}

/// Pixel repeat factor of the mosaic file type, from `MF1`,`MF2`.
#[must_use]
pub const fn mosaic_factor(code: u8) -> u8 {
    2 << (code & 3)
}
