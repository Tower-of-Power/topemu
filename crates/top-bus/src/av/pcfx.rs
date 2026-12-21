// SPDX-License-Identifier: MPL-2.0
//! Native samples from the PC-FX video mixer (ADR-0037 §6).

use super::{PixelCode, SourceId};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PcfxSample {
    Yuv([u8; 3]),
    Blank,
}

impl PcfxSample {
    #[must_use]
    pub const fn encode(self) -> PixelCode {
        let payload = match self {
            Self::Yuv([y, u, v]) => u32::from_be_bytes([0, y, u, v]),
            Self::Blank => 1 << 31,
        };
        PixelCode(SourceId::PcfxMixer.pixel_tag() | payload)
    }

    #[must_use]
    pub const fn decode(code: PixelCode) -> Option<Self> {
        if code.source_tag() != SourceId::PcfxMixer as u8 {
            return None;
        }
        let [_, y, u, v] = code.0.to_be_bytes();
        if code.is_blank(SourceId::PcfxMixer) {
            if y | u | v == 0 {
                Some(Self::Blank)
            } else {
                None
            }
        } else {
            Some(Self::Yuv([y, u, v]))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_words_keep_yuv_and_blanking_distinct() {
        let driven = PcfxSample::Yuv([4, 5, 6]).encode();
        let blank = PcfxSample::Blank.encode();
        assert_eq!(driven, PixelCode(0x1404_0506));
        assert_eq!(blank, PixelCode(0x9400_0000));
        assert_eq!(PcfxSample::decode(driven), Some(PcfxSample::Yuv([4, 5, 6])));
        assert_eq!(PcfxSample::decode(blank), Some(PcfxSample::Blank));
        assert_eq!(PcfxSample::decode(PixelCode(blank.0 | 1)), None);
        assert_eq!(driven.rgb_components(SourceId::PcfxMixer), None);
        assert!(!driven.is_blank(SourceId::PcfxMixer));
    }
}
