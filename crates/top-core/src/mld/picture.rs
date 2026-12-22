// SPDX-License-Identifier: MPL-2.0
//! Identity of one stored disc picture, as the player hands it to a PAC.
use super::{LdSide, transport::Picture};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum LdRegion {
    LeadIn = 0,
    Active = 1,
    LeadOut = 2,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PictureKey {
    pub side: [u8; 32],
    pub region: LdRegion,
    pub index: u32,
}

impl Picture {
    pub(super) fn key(self, sides: &[LdSide]) -> PictureKey {
        let side = &sides[self.side as usize];
        let first = side.regions.lead_in;
        let end = first + side.regions.active;
        let (region, offset) = if self.index < first {
            (LdRegion::LeadIn, 0)
        } else if self.index < end {
            (LdRegion::Active, first)
        } else {
            (LdRegion::LeadOut, end)
        };
        PictureKey {
            side: side.identity,
            region,
            index: self.index - offset,
        }
    }
}
