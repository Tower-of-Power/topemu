// SPDX-License-Identifier: MPL-2.0
//! GBA configuration identity and deterministic inputs (ADR-0034).

pub use top_cart::gba::{FlashId, SaveHardware};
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

impl GbaInput {
    /// Fixed-width input record for standalone movies and the board queue.
    #[must_use]
    pub fn to_record(self) -> [u8; 41] {
        let mut bytes = [0; 41];
        match self {
            Self::Reset => {}
            Self::Keys(keys) => {
                bytes[0] = 1;
                bytes[1..3].copy_from_slice(&keys.bits().to_le_bytes());
            }
            Self::Cartridge(CartInput::Sensors(sample)) => {
                bytes[0] = 2;
                bytes[1] = sample.solar;
                bytes[2..4].copy_from_slice(&sample.gyro_z.get().to_le_bytes());
                bytes[4..6].copy_from_slice(&sample.tilt_x.get().to_le_bytes());
                bytes[6..8].copy_from_slice(&sample.tilt_y.get().to_le_bytes());
            }
            Self::Cartridge(CartInput::CardScan(card)) => {
                bytes[0] = 3;
                bytes[1..9].copy_from_slice(&card.len.to_le_bytes());
                bytes[9..].copy_from_slice(&card.sha256);
            }
            Self::ExternalSio(pins) => {
                bytes[0] = 4;
                bytes[1] = u8::from(pins.sc)
                    | u8::from(pins.sd) << 1
                    | u8::from(pins.si) << 2
                    | u8::from(pins.so) << 3;
            }
        }
        bytes
    }

    /// Check the tag, field ranges and unused lanes of an input record.
    #[must_use]
    pub fn from_record(bytes: [u8; 41]) -> Option<Self> {
        let half = |n: usize| u16::from_le_bytes([bytes[n], bytes[n + 1]]);
        let input = match bytes[0] {
            0 => Self::Reset,
            1 => Self::Keys(KeyMask::new(half(1))?),
            2 => Self::Cartridge(CartInput::Sensors(SensorSample {
                solar: bytes[1],
                gyro_z: U12::new(half(2))?,
                tilt_x: U12::new(half(4))?,
                tilt_y: U12::new(half(6))?,
            })),
            3 => Self::Cartridge(CartInput::CardScan(CardId {
                len: u64::from_le_bytes(bytes[1..9].try_into().ok()?),
                sha256: bytes[9..].try_into().ok()?,
            })),
            4 => Self::ExternalSio(SioPins {
                sc: bytes[1] & 1 != 0,
                sd: bytes[1] & 2 != 0,
                si: bytes[1] & 4 != 0,
                so: bytes[1] & 8 != 0,
            }),
            _ => return None,
        };
        (input.to_record() == bytes).then_some(input)
    }
}
