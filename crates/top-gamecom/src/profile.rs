// SPDX-License-Identifier: MPL-2.0
//! Console models, the screen and the firmware images (crate header,
//! quirks 1, 5 and 6).

use top_state::Pod;

use crate::map::{EXTERNAL_ROM_LEN, INTERNAL_ROM_LEN};

/// Picture width in pixels \[8].
pub const SCREEN_WIDTH: u16 = 200;
/// Picture height in pixels \[8].
pub const SCREEN_HEIGHT: u16 = 160;
/// Grey levels of the panel \[8].
pub const SHADES: u8 = 4;
/// Bytes of one frame at two bits per pixel. The depth is `inferred`
/// from the four levels; the layout in memory is U-4431.
pub const FRAME_LEN: usize = 8000;

/// A console model.
///
/// Nothing found says the electronics differ beyond the slot count
/// (U-4460). The light of the lit Pocket Pro is a presentation matter.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
#[repr(u8)]
pub enum Model {
    /// The 1997 console with two cartridge slots.
    Original = 0,
    /// The 1999 Pocket Pro with one cartridge slot.
    PocketPro = 1,
}

impl Model {
    /// The number of cartridge slots.
    #[must_use]
    pub const fn slots(self) -> u8 {
        match self {
            Self::Original => 2,
            Self::PocketPro => 1,
        }
    }
}

/// A firmware image the console needs. The user supplies it; it is
/// matched by digest and never shipped.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Firmware {
    /// What the image is.
    pub role: FirmwareRole,
    /// Its length in bytes.
    pub len: usize,
    /// Its SHA-1 digest in lowercase hexadecimal, from one public listing
    /// \[6]. Not checked against a dump by this project. Whether the
    /// Pocket Pro carries other images is U-4465.
    pub sha1: &'static str,
}

impl Firmware {
    /// The entry of [`FIRMWARE`] an image is, from its length and its
    /// SHA-1 in lowercase hexadecimal. `None` is an unknown dump: a caller
    /// says so and does not accept it as either image.
    #[must_use]
    pub fn identify(len: usize, sha1: &str) -> Option<Self> {
        FIRMWARE
            .into_iter()
            .find(|image| image.len == len && image.sha1 == sha1)
    }
}

/// Where a firmware image sits.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum FirmwareRole {
    /// The mask ROM inside the microcomputer, at `1000h..1FFFh`.
    Internal,
    /// The system ROM on the board, reached through the banked windows.
    External,
}

/// Both images are required: there is no free replacement (plan D9).
pub const FIRMWARE: [Firmware; 2] = [
    Firmware {
        role: FirmwareRole::Internal,
        len: INTERNAL_ROM_LEN,
        sha1: "03368237e8fed4a8724f3b4a1596cf4b17c96d33",
    },
    Firmware {
        role: FirmwareRole::External,
        len: EXTERNAL_ROM_LEN,
        sha1: "97f782e72d738f4d7b861363266bf46b438d9b50",
    },
];
