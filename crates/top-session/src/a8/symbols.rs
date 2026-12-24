// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS symbols are host-side debugger data in the session staging
//! area. The live mapper supplies the ROM byte. See `top_probe::a8` for
//! formats, bank policy and the built-in register and OS vocabulary.

use alloc::{format, string::String, vec::Vec};
use top_core::{
    CycleBacking,
    a8::debug::{BASIC, CARTRIDGE, GAME, OS, RAM},
    cartridge::a8::Scheme,
};
use top_probe::{
    a8::{os_variable, register_name},
    mos6502::{Mode, Row},
};

use super::{A8Session, A8Symbols};

/// How an address in the cartridge apertures can be used by the fitted
/// scheme. Even a fixed byte may disappear when the cartridge disables ROM.
#[derive(Clone, Copy, Eq, PartialEq)]
enum CartMapping {
    Outside,
    Fixed,
    Switched,
}

fn cart_mapping(scheme: Scheme, address: u16) -> CartMapping {
    use CartMapping::{Fixed, Outside, Switched};
    use Scheme::{
        Blizzard4, Blizzard16, Db32, Low8, Mega16, Mega32, Mega64, Mega128, Mega256, Mega512,
        Mega1024, Mega2048, Oss8, Oss034M, Oss043M, OssM091, Phoenix, Standard2, Standard4,
        Standard8, Standard16, SwitchableXegs32, SwitchableXegs64, SwitchableXegs128,
        SwitchableXegs256, SwitchableXegs512, SwitchableXegs1024, Xegs32, Xegs64, Xegs64Alternate,
        Xegs128, Xegs256, Xegs512, Xegs1024,
    };

    match address {
        0x8000..=0x9fff => match scheme {
            Low8 | Standard16 | Mega16 | Blizzard16 => Fixed,
            Db32 | Xegs32 | Xegs64 | Xegs64Alternate | Xegs128 | Xegs256 | Xegs512 | Xegs1024
            | SwitchableXegs32 | SwitchableXegs64 | SwitchableXegs128 | SwitchableXegs256
            | SwitchableXegs512 | SwitchableXegs1024 | Mega32 | Mega64 | Mega128 | Mega256
            | Mega512 | Mega1024 | Mega2048 => Switched,
            _ => Outside,
        },
        0xa000..=0xbfff => match scheme {
            Low8 => Outside,
            Standard2 | Standard4 | Standard8 | Standard16 | Mega16 | Phoenix | Blizzard4
            | Blizzard16 | Db32 | Xegs32 | Xegs64 | Xegs64Alternate | Xegs128 | Xegs256
            | Xegs512 | Xegs1024 | SwitchableXegs32 | SwitchableXegs64 | SwitchableXegs128
            | SwitchableXegs256 | SwitchableXegs512 | SwitchableXegs1024 => Fixed,
            Oss034M | Oss043M | OssM091 | Oss8 if address >= 0xb000 => Fixed,
            _ => Switched,
        },
        _ => Outside,
    }
}

impl A8Session {
    /// Replace the session's debugger symbols without touching the machine.
    pub fn set_symbols(&mut self, symbols: A8Symbols, diagnostics: Vec<String>) {
        self.staging.symbols = symbols;
        self.staging.symbol_diagnostics = diagnostics;
    }

    /// The imported names and their recorded locations.
    #[must_use]
    pub const fn symbols(&self) -> &A8Symbols {
        &self.staging.symbols
    }

    /// Diagnostics returned by discovery and import.
    #[must_use]
    pub fn symbol_diagnostics(&self) -> &[String] {
        &self.staging.symbol_diagnostics
    }

    fn cart_mapping(&self, address: u16) -> CartMapping {
        self.staging
            .identity
            .cartridge
            .map_or(CartMapping::Outside, |cart| {
                cart_mapping(cart.scheme, address)
            })
    }

    fn plain_allowed(&self, address: u16, backing: Option<CycleBacking>) -> bool {
        let mapping = self.cart_mapping(address);
        match backing {
            Some(backing) if backing.space == CARTRIDGE => mapping == CartMapping::Fixed,
            _ => mapping == CartMapping::Outside,
        }
    }

    fn imported_name(&self, address: u16, backing: Option<CycleBacking>) -> Option<&str> {
        let image = backing
            .filter(|backing| backing.space == CARTRIDGE)
            .map(|backing| backing.offset);
        self.symbols()
            .resolve(address, image, self.plain_allowed(address, backing))
    }

    /// The byte that another bank shows at an address, for a trace row that ran
    /// before the last switch.
    fn in_bank(&self, address: u16, live: CycleBacking, bank: u16) -> Option<CycleBacking> {
        if live.bank == bank {
            return Some(live);
        }
        let geometry = self.staging.identity.cartridge?.scheme.geometry();
        if self.cart_mapping(address) != CartMapping::Switched
            || usize::from(bank) >= geometry.banks
        {
            return None;
        }
        let bytes = u32::try_from(geometry.bank_bytes).ok()?;
        Some(CycleBacking {
            bank,
            offset: live.offset % bytes + u32::from(bank) * bytes,
            ..live
        })
    }

    pub(super) fn debugger_name(&self, address: u16, bank: Option<u16>) -> Option<(String, u32)> {
        let mut backing = self.system.machine().backing(address);
        if let Some(bank) = bank {
            let live = backing.filter(|backing| backing.space == CARTRIDGE)?;
            backing = Some(self.in_bank(address, live, bank)?);
        }
        self.imported_name(address, backing)
            .map(|name| (name.into(), 0))
    }

    pub(super) fn symbol_breakpoint(&self, name: &str) -> Option<(u16, Option<String>)> {
        let mut places = self.symbols().places(name);
        let place = places.next()?;
        if places.next().is_some() {
            return None;
        }
        let address = place.address;
        if let Some(image) = place.image {
            return Some((address, Some(format!("rom_offset == {image}"))));
        }
        let backing = self.system.machine().backing(address)?;
        if self.symbols().plain_bank(address) != Some(place.bank)
            || !self.plain_allowed(address, Some(backing))
        {
            return None;
        }
        let storage = match backing.space {
            CARTRIDGE => "in_cart",
            RAM => "in_ram",
            OS => "in_os",
            BASIC => "in_basic",
            GAME => "in_game",
            _ => return None,
        };
        Some((address, Some(storage.into())))
    }

    /// Annotate a data operand in the live listing without obscuring its
    /// address or using the live bank to reinterpret a historical trace.
    pub(super) fn listing_text(&self, row: &Row<'_>) -> String {
        let mut text = row.marked_text();
        let address = match row.mode {
            Mode::Implied | Mode::Accumulator | Mode::Immediate | Mode::Relative => return text,
            Mode::ZeroPage
            | Mode::ZeroPageX
            | Mode::ZeroPageY
            | Mode::IndexedIndirect
            | Mode::IndirectIndexed => u16::from(row.bytes[1]),
            Mode::Absolute | Mode::AbsoluteX | Mode::AbsoluteY | Mode::Indirect => {
                u16::from_le_bytes([row.bytes[1], row.bytes[2]])
            }
        };
        if row.target.is_some() {
            return text;
        }
        let backing = self.system.machine().backing(address);
        let name = self.imported_name(address, backing).or_else(|| {
            if backing.is_some_and(|backing| backing.space == RAM) {
                os_variable(address)
            } else {
                let write = matches!(
                    row.mnemonic,
                    "STA" | "STX" | "STY" | "SAX" | "SHA" | "SHX" | "SHY" | "TAS"
                );
                register_name(address, write)
            }
        });
        if let Some(name) = name {
            text.push_str(" ; ");
            text.push_str(name);
        }
        text
    }
}
