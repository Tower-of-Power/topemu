// SPDX-License-Identifier: MPL-2.0
//! Address spellings for a verified, byte-addressed Neo Geo CPU window.
//! Only the board can supply the selector and the clipped physical span.

use top_host_api::evidence::LocationScope;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SymbolStore {
    P,
    M1,
    Bios,
    Sm1,
    WorkRam,
    CartRam,
    PvcRam,
    ProgramRam,
    SoundRam,
}

impl SymbolStore {
    /// Resolve a hexadecimal selector and logical PC or a store and byte
    /// offset. The occurrence comes from the window, never from the text.
    #[must_use]
    pub fn address(self, scope: LocationScope, bank: Option<u64>, text: &str) -> Option<u64> {
        if scope.unit().get() != 1 {
            return None;
        }
        let (prefix, value) = text.split_once(':')?;
        let value = hex(value)?;
        let tag = match self {
            Self::P => "P",
            Self::M1 => "M1",
            Self::Bios => "BIOS",
            Self::Sm1 => "SM1",
            Self::WorkRam => "WORK",
            Self::CartRam => "CART",
            Self::PvcRam => "PVC",
            Self::ProgramRam => "PRG",
            Self::SoundRam => "Z80RAM",
        };
        let logical = if prefix.eq_ignore_ascii_case(tag) {
            let delta = value.checked_sub(scope.physical_start())?;
            scope.logical().start.checked_add(delta)?
        } else {
            let banked = match self {
                Self::P => (0x20_0000..0x30_0000).contains(&value),
                Self::M1 => (0x8000..0xf800).contains(&value),
                _ => false,
            };
            if !banked || hex(prefix)? != bank? {
                return None;
            }
            value
        };
        scope
            .at(logical)
            .map(top_host_api::evidence::QualifiedLocation::logical)
    }
}

fn hex(field: &str) -> Option<u64> {
    let digits = field
        .strip_prefix('$')
        .or_else(|| field.strip_prefix("0x"))
        .unwrap_or(field);
    if !digits.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(digits, 16).ok()
}
