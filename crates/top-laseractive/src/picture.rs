// SPDX-License-Identifier: MPL-2.0
//! Identity of one stored disc picture, as the player hands it to a PAC.
use crate::{LdSide, transport::Picture};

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
    pub fn key(self, sides: &[LdSide]) -> PictureKey {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_media::{ACTIVE, LEAD_IN, LEAD_OUT, sides};

    #[test]
    fn key_splits_the_stored_index_at_the_region_boundaries() {
        let sides = sides();
        let end = LEAD_IN + ACTIVE;
        for (index, region, local) in [
            (0, LdRegion::LeadIn, 0),
            (LEAD_IN - 1, LdRegion::LeadIn, LEAD_IN - 1),
            (LEAD_IN, LdRegion::Active, 0),
            (end - 1, LdRegion::Active, ACTIVE - 1),
            (end, LdRegion::LeadOut, 0),
            (end + LEAD_OUT - 1, LdRegion::LeadOut, LEAD_OUT - 1),
        ] {
            let picture = Picture {
                side: 0,
                index,
                field: None,
            };
            assert_eq!(
                picture.key(&sides),
                PictureKey {
                    side: sides[0].identity,
                    region,
                    index: local
                }
            );
        }
    }
}
