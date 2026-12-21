// SPDX-License-Identifier: MPL-2.0
//! GBA configuration identity and deterministic inputs (ADR-0034).

use top_time::GbaCut;

use super::ports::SioPins;

pub type Sha256 = [u8; 32];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GbaConsole {
    Agb001,
    Ags001,
    Ags101,
    Oxy001,
    GameBoyPlayer,
    /// Nintendo DS in GBA compatibility mode.
    Ds,
    /// Nintendo DS Lite in GBA compatibility mode.
    DsLite,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BiosImage {
    Stock(Sha256),
    Open(Sha256),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GbaBoot {
    StockIntro(Sha256),
    OpenIntro(Sha256),
    DirectCart { vectors: BiosImage, preset_rev: u16 },
    DirectMultiboot { vectors: BiosImage, preset_rev: u16 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlashId {
    pub manufacturer: u8,
    pub device: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveHardware {
    None,
    Sram32K,
    Flash64K(FlashId),
    Flash128K(FlashId),
    Eeprom512B,
    Eeprom8K,
    EepromUnresolved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MediaId {
    pub len: u64,
    pub sha256: Sha256,
}

/// Identity of a validated canonical swipe raster.
pub type CardId = MediaId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GbaContent {
    NoPak,
    Cartridge(MediaId),
    Multiboot(MediaId),
}

/// Immutable compatibility identity. Configuration resolves and validates
/// the media, wiring and enabled devices before supplying this record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GbaIdentity {
    pub console: GbaConsole,
    pub boot: GbaBoot,
    pub content: GbaContent,
    /// Canonical digest of resolved board wiring, including mapper and sensors.
    pub wiring_sha256: Sha256,
    pub save_hardware: SaveHardware,
    /// Canonical digest of the active hacks and developer devices.
    pub extensions_sha256: Sha256,
    pub clock_rev: u16,
    pub tie_rev: u16,
    pub frame_cut_rev: u8,
    pub audio_rev: u16,
    pub behavior_epoch: u32,
    pub schema_sha256: Sha256,
}

/// Active-high ten-switch mask, in KEYINPUT bit order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyMask(u16);

impl KeyMask {
    #[must_use]
    pub const fn new(bits: u16) -> Option<Self> {
        if bits <= 0x03ff {
            Some(Self(bits))
        } else {
            None
        }
    }

    #[must_use]
    pub const fn bits(self) -> u16 {
        self.0
    }
}

/// Checked 12-bit sensor code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct U12(u16);

impl U12 {
    #[must_use]
    pub const fn new(code: u16) -> Option<Self> {
        if code <= 0x0fff {
            Some(Self(code))
        } else {
            None
        }
    }

    #[must_use]
    pub const fn get(self) -> u16 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SensorSample {
    pub solar: u8,
    pub gyro_z: U12,
    pub tilt_x: U12,
    pub tilt_y: U12,
}

impl Default for SensorSample {
    fn default() -> Self {
        Self {
            solar: 0,
            gyro_z: U12(0x6c0),
            tilt_x: U12(0x392),
            tilt_y: U12(0x3a0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CartInput {
    Sensors(SensorSample),
    CardScan(CardId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GbaInput {
    Keys(KeyMask),
    Cartridge(CartInput),
    ExternalSio(SioPins),
    Reset,
}

/// Zero-based seat index. Standalone input uses seat zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct SeatId(pub u8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GbaInputEvent {
    pub at: GbaCut,
    pub seat: SeatId,
    pub seq: u64,
    pub input: GbaInput,
}
