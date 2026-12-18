// SPDX-License-Identifier: MPL-2.0
//! Atari 2600 cartridge IDs from the R-CART specification.

use core::fmt;

macro_rules! schemes {
    ($($variant:ident => $id:literal),+ $(,)?) => {
        /// Hardware scheme. Discriminants are persistent A2600 configuration
        /// IDs. Append new variants to keep existing values stable.
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
        #[repr(u8)]
        pub enum Scheme { $($variant),+ }

        impl Scheme {
            /// Every scheme, in declaration order.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            #[must_use]
            pub const fn id(self) -> &'static str {
                match self { $(Self::$variant => $id),+ }
            }

            #[must_use]
            pub fn from_id(id: &str) -> Option<Self> {
                $(if id.eq_ignore_ascii_case($id) { return Some(Self::$variant); })+
                None
            }
        }
    };
}

schemes! {
    Rom2K => "2K", Rom4K => "4K",
    Rom4KSc => "4KSC", F8 => "F8", F8Sc => "F8SC", F6 => "F6",
    F6Sc => "F6SC", F4 => "F4", F4Sc => "F4SC", Fe => "FE", E0 => "E0",
    E7 => "E7", ThreeF => "3F", Fa => "FA", Ua => "UA", UaSw => "UASW",
    Cv => "CV", S0840 => "0840",
    ThreeE => "3E", ThreeEx => "3EX", ThreeEPlus => "3E+",
    Ef => "EF", EfSc => "EFSC", Df => "DF", DfSc => "DFSC",
    Bf => "BF", BfSc => "BFSC", F0 => "F0", Fa2 => "FA2", Cm => "CM",
    Fc => "FC", Mdm => "MDM", Wd => "WD", WdSw => "WDSW", Sb => "SB",
    X07 => "X07", S4A50 => "4A50", Dpc => "DPC", Ar => "AR",
    TwoInOne => "2IN1", FourInOne => "4IN1", EightInOne => "8IN1",
    SixteenInOne => "16IN1", ThirtyTwoInOne => "32IN1", SixtyFourInOne => "64IN1",
    OneTwentyEightInOne => "128IN1",
    DpcPlus => "DPC+", Cdf => "CDF", CdfJ => "CDFJ", CdfJPlus => "CDFJ+", Elf => "ELF",
    S03E0 => "03E0", S0FA0 => "0FA0", Gl => "GL", Jane => "JANE",
    Devc => "DEVC", Bus => "BUS", Cty => "CTY", Eff => "EFF", TvBoy => "TVBOY",
    Wf8 => "WF8", Mvc => "MVC", Ace => "ACE", ThreePo => "3PO",
    Fv => "FV", Jvp => "JVP", Dc => "DC",
}

impl Scheme {
    #[must_use]
    pub const fn implemented(self) -> bool {
        matches!(
            self,
            Self::Rom2K
                | Self::Rom4K
                | Self::Rom4KSc
                | Self::F8
                | Self::F8Sc
                | Self::F6
                | Self::F6Sc
                | Self::F4
                | Self::F4Sc
                | Self::Fe
                | Self::E0
                | Self::E7
                | Self::ThreeF
                | Self::Fa
                | Self::Ua
                | Self::UaSw
                | Self::Cv
                | Self::S0840
                | Self::ThreeE
                | Self::ThreeEx
                | Self::ThreeEPlus
                | Self::Ef
                | Self::EfSc
                | Self::Df
                | Self::DfSc
                | Self::Bf
                | Self::BfSc
                | Self::F0
                | Self::Fc
                | Self::Mdm
                | Self::Sb
                | Self::X07
                | Self::Fa2
                | Self::Cm
                | Self::Wd
                | Self::WdSw
                | Self::S4A50
                | Self::Ar
                | Self::TwoInOne
                | Self::FourInOne
                | Self::EightInOne
                | Self::SixteenInOne
                | Self::ThirtyTwoInOne
                | Self::SixtyFourInOne
                | Self::OneTwentyEightInOne
                | Self::DpcPlus
                | Self::Cdf
                | Self::CdfJ
                | Self::CdfJPlus
        )
    }

    /// Number of games in a multicart wrapper, or `None` for a single board.
    #[must_use]
    pub const fn multicart_games(self) -> Option<u8> {
        match self {
            Self::TwoInOne => Some(2),
            Self::FourInOne => Some(4),
            Self::EightInOne => Some(8),
            Self::SixteenInOne => Some(16),
            Self::ThirtyTwoInOne => Some(32),
            Self::SixtyFourInOne => Some(64),
            Self::OneTwentyEightInOne => Some(128),
            _ => None,
        }
    }

    /// Board that runs each equal slice of a multicart image, chosen by the
    /// slice size, or `None` when the slice size is not a supported board.
    #[must_use]
    pub const fn multicart_slice_board(slice: usize) -> Option<Self> {
        match slice {
            2048 => Some(Self::Rom2K),
            4096 => Some(Self::Rom4K),
            8192 => Some(Self::F8),
            16_384 => Some(Self::F6),
            32_768 => Some(Self::F4),
            _ => None,
        }
    }

    /// Validate tier-1 geometry before constructing the cartridge.
    ///
    /// # Errors
    /// Returns an unsupported scheme or a mismatched image shape.
    pub fn validate(self, image: &[u8]) -> Result<(), MapperError> {
        let mirror = |half| image.len() == 2 * half && image[..half] == image[half..];
        let len = image.len();
        let valid = match self {
            Self::Rom2K => (1..=2048).contains(&len) || mirror(2048),
            Self::Rom4K => len == 4096 || mirror(4096),
            Self::Rom4KSc => len == 4096,
            Self::F8
            | Self::F8Sc
            | Self::Fe
            | Self::E0
            | Self::Ua
            | Self::UaSw
            | Self::S0840
            | Self::Wd => len == 8192,
            Self::F6 | Self::F6Sc | Self::Cm => len == 16_384,
            Self::F4 | Self::F4Sc | Self::Cdf | Self::CdfJ => len == 32_768,
            Self::E7 => matches!(len, 8192 | 12_288 | 16_384),
            Self::ThreeF | Self::ThreeE | Self::ThreeEx => {
                (8192..=524_288).contains(&len) && len % 2048 == 0
            }
            Self::Fa => len == 12_288,
            // Two program banks and the display ROM; up to 256 trailing bytes
            // of the dump belong to no board.
            Self::Dpc => (10_240..=10_496).contains(&len),
            // Whole 8,448-byte loads in tape order. A bare 6 KiB payload has
            // no header to synthesize and waits for U-1447.
            Self::Ar => len != 0 && len % 8448 == 0,
            Self::Cv => (1..=2048).contains(&len) || len == 4096,
            // A short image sits at the end of the 32 KiB flash.
            Self::DpcPlus => matches!(len, 29_696 | 32_768),
            Self::CdfJPlus => (32_768..=524_288).contains(&len) && len % 4096 == 0,
            Self::ThreeEPlus => (8192..=65_536).contains(&len) && len % 1024 == 0,
            Self::Ef | Self::EfSc | Self::F0 | Self::X07 => len == 65_536,
            Self::Df | Self::DfSc => len == 131_072,
            Self::Bf | Self::BfSc => len == 262_144,
            Self::Fc => matches!(len, 4096 | 8192 | 16_384 | 32_768),
            Self::Mdm => (8192..=1_048_576).contains(&len) && len % 4096 == 0,
            Self::Sb => matches!(len, 131_072 | 262_144),
            Self::WdSw => len == 8195,
            Self::S4A50 => matches!(len, 32_768 | 65_536 | 131_072),
            // 24 and 28 KiB hold six and seven banks. The 29 and 32 KiB
            // containers put seven banks after a 1 KiB loader prefix; the
            // 32 KiB one is zero from 29 KiB on.
            Self::Fa2 => {
                matches!(len, 24_576 | 28_672 | 29_696)
                    || (len == 32_768 && image[29_696..].iter().all(|&byte| byte == 0))
            }
            // A relocatable Arm object. The loader of the cartridge checks the rest and names
            // the failure; this is the cheap shape test that detection already uses.
            Self::Elf => {
                len >= 52
                    && image.starts_with(b"\x7fELF\x01\x01\x01")
                    && image.get(16..20) == Some(b"\x01\x00\x28\x00")
            }
            Self::TwoInOne
            | Self::FourInOne
            | Self::EightInOne
            | Self::SixteenInOne
            | Self::ThirtyTwoInOne
            | Self::SixtyFourInOne
            | Self::OneTwentyEightInOne => self.multicart_geometry(len),
            _ => return Err(MapperError::UnsupportedScheme(self)),
        };
        if !valid {
            return Err(MapperError::InvalidImage { scheme: self, len });
        }
        Ok(())
    }
}

impl Scheme {
    fn multicart_geometry(self, len: usize) -> bool {
        let games = usize::from(self.multicart_games().unwrap_or(1));
        // Ordinary total sizes in KiB for each wrapper (cartridge spec §9).
        let (low, high) = match games {
            2 | 4 => (games * 2, 64),
            8 => (16, 64),
            16 => (32, 128),
            32 => (64, 128),
            64 => (128, 256),
            _ => (256, 512),
        };
        len % games == 0
            && (low * 1024..=high * 1024).contains(&len)
            && Self::multicart_slice_board(len / games).is_some()
    }
}

impl fmt::Display for Scheme {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MapperError {
    UnsupportedScheme(Scheme),
    InvalidImage {
        scheme: Scheme,
        len: usize,
    },
    /// The board runs a firmware image that was not supplied, such as the
    /// Supercharger BIOS.
    MissingFirmware(Scheme),
}

impl fmt::Display for MapperError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedScheme(scheme) => write!(f, "unsupported Atari 2600 scheme {scheme}"),
            Self::InvalidImage { scheme, len } => {
                write!(f, "invalid {len}-byte image for Atari 2600 scheme {scheme}")
            }
            Self::MissingFirmware(scheme) => {
                write!(f, "Atari 2600 scheme {scheme} needs its firmware image")
            }
        }
    }
}

impl core::error::Error for MapperError {}
