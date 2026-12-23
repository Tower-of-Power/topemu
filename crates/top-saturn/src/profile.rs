// SPDX-License-Identifier: MPL-2.0
//! Console profiles: what distinguishes one Saturn from another.
//!
//! A console is identified to software by its SMPC area code and its video
//! standard; the boot ROM image goes with the region group. Board revisions
//! merge chips without changing the programming model, so they are not part
//! of the profile until a difference is documented. Official for the area
//! codes (SMPC manual); community level for the model list
//! (`docs/research/saturn/README.md` §12).

use top_smpc::Area;

use crate::timing::Standard;

/// Boot ROM families, by the consoles that carry them. No image hash is
/// recorded here: the BIOS manifest rows are plan ticket R-02.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirmwareGroup {
    /// Consoles sold in Japan and the Asian NTSC areas.
    Japan,
    /// Consoles sold in North and South America, Europe and the PAL areas.
    Overseas,
}

/// One console.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Profile {
    pub area: Area,
}

impl Profile {
    #[must_use]
    pub const fn standard(self) -> Standard {
        if self.area.is_pal() {
            Standard::Pal
        } else {
            Standard::Ntsc
        }
    }

    /// The boot ROM family this console carries. Reading of the model list;
    /// the assignment of the Korean and Asian areas is confirmed in R-02.
    #[must_use]
    pub const fn firmware(self) -> FirmwareGroup {
        match self.area {
            Area::Japan | Area::AsiaNtsc | Area::Korea => FirmwareGroup::Japan,
            Area::NorthAmerica
            | Area::CentralSouthAmericaNtsc
            | Area::AsiaPal
            | Area::EuropePal
            | Area::CentralSouthAmericaPal => FirmwareGroup::Overseas,
        }
    }

    /// The letter that a disc's system area must list for this console to
    /// accept it. Reading of the disc format sheet, confirmed in R-01.
    #[must_use]
    pub const fn area_symbol(self) -> u8 {
        match self.area {
            Area::Japan => b'J',
            Area::AsiaNtsc => b'T',
            Area::NorthAmerica => b'U',
            Area::CentralSouthAmericaNtsc => b'B',
            Area::Korea => b'K',
            Area::AsiaPal => b'A',
            Area::EuropePal => b'E',
            Area::CentralSouthAmericaPal => b'L',
        }
    }
}
