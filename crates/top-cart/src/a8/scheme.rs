// SPDX-License-Identifier: MPL-2.0

/// Physical slot required by a cartridge's edge wiring.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlotConstraint {
    Primary,
    Right800,
}

/// Payload layout before mounting or rewiring.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Geometry {
    pub bytes: usize,
    pub bank_bytes: usize,
    pub banks: usize,
    pub slot: SlotConstraint,
}

macro_rules! schemes {
    ($($name:ident = $id:literal, $kib:literal, $bank_kib:literal, $slot:ident;)+) => {
        /// Supported cartridge wiring, indexed by CART type ID.
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        #[repr(u8)]
        pub enum Scheme {
            $($name = $id,)+
        }

        impl Scheme {
            pub const ALL: &'static [Self] = &[$(Self::$name,)+];

            #[must_use]
            pub const fn from_cart_type(type_id: u32) -> Option<Self> {
                match type_id {
                    $($id => Some(Self::$name),)+
                    _ => None,
                }
            }

            #[must_use]
            pub const fn cart_type(self) -> u32 {
                self as u32
            }

            #[must_use]
            pub const fn geometry(self) -> Geometry {
                match self {
                    $(Self::$name => Geometry {
                        bytes: $kib * 1024,
                        bank_bytes: $bank_kib * 1024,
                        banks: $kib / $bank_kib,
                        slot: SlotConstraint::$slot,
                    },)+
                }
            }
        }
    };
}

schemes! {
    Standard8 = 1, 8, 8, Primary;
    Standard16 = 2, 16, 16, Primary;
    Oss034M = 3, 16, 4, Primary;
    Db32 = 5, 32, 8, Primary;
    Williams64 = 8, 64, 8, Primary;
    Express = 9, 64, 8, Primary;
    Diamond = 10, 64, 8, Primary;
    SpartaDosX64 = 11, 64, 8, Primary;
    Xegs32 = 12, 32, 8, Primary;
    Xegs64 = 13, 64, 8, Primary;
    Xegs128 = 14, 128, 8, Primary;
    OssM091 = 15, 16, 4, Primary;
    AtraxDecoded = 17, 128, 8, Primary;
    Right8 = 21, 8, 8, Right800;
    Williams32 = 22, 32, 8, Primary;
    Xegs256 = 23, 256, 8, Primary;
    Xegs512 = 24, 512, 8, Primary;
    Xegs1024 = 25, 1024, 8, Primary;
    Mega16 = 26, 16, 16, Primary;
    Mega32 = 27, 32, 16, Primary;
    Mega64 = 28, 64, 16, Primary;
    Mega128 = 29, 128, 16, Primary;
    Mega256 = 30, 256, 16, Primary;
    Mega512 = 31, 512, 16, Primary;
    Mega1024 = 32, 1024, 16, Primary;
    SwitchableXegs32 = 33, 32, 8, Primary;
    SwitchableXegs64 = 34, 64, 8, Primary;
    SwitchableXegs128 = 35, 128, 8, Primary;
    SwitchableXegs256 = 36, 256, 8, Primary;
    SwitchableXegs512 = 37, 512, 8, Primary;
    SwitchableXegs1024 = 38, 1024, 8, Primary;
    Phoenix = 39, 8, 8, Primary;
    Blizzard16 = 40, 16, 16, Primary;
    MaxFlash128 = 41, 128, 8, Primary;
    MaxFlash1024Last = 42, 1024, 8, Primary;
    SpartaDosX128 = 43, 128, 8, Primary;
    Oss8 = 44, 8, 4, Primary;
    Oss043M = 45, 16, 4, Primary;
    Blizzard4 = 46, 4, 4, Primary;
    AtraxSdx64 = 48, 64, 8, Primary;
    AtraxSdx128 = 49, 128, 8, Primary;
    Low8 = 53, 8, 8, Primary;
    Sic128 = 54, 128, 16, Primary;
    Sic256 = 55, 256, 16, Primary;
    Sic512 = 56, 512, 16, Primary;
    Standard2 = 57, 2, 2, Primary;
    Standard4 = 58, 4, 4, Primary;
    Right4 = 59, 4, 4, Right800;
    Blizzard32 = 60, 32, 8, Primary;
    FlashMega4096 = 63, 4096, 16, Primary;
    Mega2048 = 64, 2048, 16, Primary;
    Xegs64Alternate = 67, 64, 8, Primary;
    AtraxRaw = 68, 128, 8, Primary;
    MaxFlash1024First = 75, 1024, 8, Primary;
    Williams16 = 76, 16, 8, Primary;
    Ast32 = 47, 32, 8, Primary;
    TurboSoft64 = 50, 64, 8, Primary;
    TurboSoft128 = 51, 128, 8, Primary;
    UltraCart = 52, 32, 8, Primary;
    MegaMax = 61, 2048, 16, Primary;
    TheCart128 = 62, 131_072, 8, Primary;
    TheCart32 = 65, 32768, 8, Primary;
    TheCart64 = 66, 65536, 8, Primary;
    Corina1024 = 84, 1032, 16, Primary;
    Corina512 = 85, 520, 16, Primary;
    RamCart64 = 94, 64, 16, Primary;
    RamCart128 = 95, 128, 16, Primary;
    RamCart256 = 96, 256, 16, Primary;
    RamCart1024 = 97, 1024, 16, Primary;
    RamCart2048 = 98, 2048, 16, Primary;
    RamCart4096 = 99, 4096, 16, Primary;
    RamCart8192 = 100, 8192, 16, Primary;
    RamCart16384 = 101, 16384, 16, Primary;
    RamCart32768 = 102, 32768, 16, Primary;
}
