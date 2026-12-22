// SPDX-License-Identifier: MPL-2.0
//! Tier 2 banked cartridge routing. See the parent module's register map.

use top_state::{Pod, StateError};

use super::state::{self, StateBytes};
use super::{
    Claims, Driven, Scheme, Select,
    cartridge::WINDOW,
    ram::{Corina, RamCart, pair_offset},
    the_cart::TheCart,
};

#[derive(Clone, Debug)]
pub(super) enum Tier2 {
    MegaMax(u8),
    TurboSoft(Option<u8>),
    UltraCart(u8),
    Ast { upper: bool, page: u8 },
    Corina(Corina),
    RamCart(RamCart),
    TheCart(alloc::boxed::Box<TheCart>),
}

impl Tier2 {
    pub(super) fn new(scheme: Scheme) -> Self {
        use Scheme::{
            Ast32, Corina512, Corina1024, MegaMax, TheCart32, TheCart64, TheCart128, TurboSoft64,
            TurboSoft128, UltraCart,
        };
        match scheme {
            MegaMax => Self::MegaMax(0),
            TurboSoft64 | TurboSoft128 => Self::TurboSoft(Some(0)),
            UltraCart => Self::UltraCart(0),
            Ast32 => Self::Ast {
                upper: true,
                page: 0,
            },
            Corina512 | Corina1024 => Self::Corina(Corina::default()),
            TheCart32 | TheCart64 | TheCart128 => Self::TheCart(alloc::boxed::Box::default()),
            _ => Self::RamCart(RamCart::default()),
        }
    }

    pub(super) fn claims(&self) -> Claims {
        match self {
            Self::MegaMax(latch) => Claims::new(latch & 0x80 == 0, latch & 0x80 == 0),
            Self::TurboSoft(bank) => Claims::new(false, bank.is_some()),
            Self::UltraCart(bank) => Claims::new(false, *bank < 4),
            Self::Ast { upper, .. } => Claims::new(false, *upper),
            Self::Corina(cart) => cart.claims(),
            Self::RamCart(cart) => cart.claims(),
            Self::TheCart(cart) => cart.claims(),
        }
    }

    pub(super) fn control_value(&self, scheme: Scheme, rom: &[u8], offset: u16) -> Driven {
        match self {
            Self::MegaMax(_) | Self::TurboSoft(_) | Self::UltraCart(_) => Driven::byte(0xff),
            Self::Ast { page, .. } => {
                Driven::byte(rom[usize::from(*page) * 256 + usize::from(offset)])
            }
            Self::Corina(_) => Driven::OPEN,
            Self::RamCart(cart) => cart.control_value(scheme, offset),
            Self::TheCart(cart) => cart.control_value(offset),
        }
    }

    pub(super) fn control(&mut self, scheme: Scheme, offset: u16, value: Option<u8>, now: u64) {
        let address = offset.to_le_bytes()[0];
        match self {
            Self::MegaMax(latch) => *latch = address,
            Self::TurboSoft(bank) => {
                let mask = if scheme == Scheme::TurboSoft64 { 7 } else { 15 };
                *bank = (address & 0x10 == 0).then_some(address & mask);
            }
            Self::UltraCart(bank) => *bank = (*bank + 1) % 5,
            Self::Ast { upper, page } if value.is_some() => {
                *upper = false;
                *page = (*page + 1) & 127;
            }
            Self::Corina(cart) if offset == 0 => {
                if let Some(value) = value {
                    cart.latch = value;
                }
            }
            Self::RamCart(cart) => {
                if let Some(value) = value {
                    cart.control(scheme, offset, value);
                }
            }
            Self::TheCart(cart) => cart.control(offset, value, now),
            _ => {}
        }
    }

    fn mapped(&self, select: Select) -> bool {
        let claims = self.claims();
        match select {
            Select::Lower => claims.rd4,
            Select::Upper => claims.rd5,
            Select::Control => false,
        }
    }

    /// The flash path is handled by the connector so real and debugger reads
    /// share exactly the same physical address translation.
    pub(super) fn flash_address(
        &self,
        rom: &[u8],
        select: Select,
        offset: usize,
    ) -> Option<(usize, bool)> {
        let Self::TheCart(cart) = self else {
            return None;
        };
        let map = cart.mapping(select, offset)?;
        (!map.ram).then_some((map.index % rom.len(), map.writable))
    }

    pub(super) fn peek(&self, scheme: Scheme, rom: &[u8], select: Select, offset: usize) -> Driven {
        if !self.mapped(select) {
            return Driven::OPEN;
        }
        let byte = match self {
            Self::MegaMax(latch) => {
                rom[usize::from(latch & 0x7f) * 2 * WINDOW + pair_offset(select, offset)]
            }
            Self::TurboSoft(Some(bank)) | Self::UltraCart(bank) => {
                rom[usize::from(*bank) * WINDOW + offset]
            }
            Self::Ast { .. } => rom[offset & 0xff],
            Self::Corina(cart) => cart.read(rom, select, offset),
            Self::RamCart(cart) => cart.read(scheme, rom, select, offset),
            Self::TheCart(cart) => match cart.mapping(select, offset) {
                Some(map) if map.ram => cart.read_ram(map.index),
                _ => return Driven::OPEN,
            },
            Self::TurboSoft(None) => return Driven::OPEN,
        };
        Driven::byte(byte)
    }

    pub(super) fn write(
        &mut self,
        scheme: Scheme,
        rom: &[u8],
        select: Select,
        offset: usize,
        value: u8,
    ) {
        if !self.mapped(select) {
            return;
        }
        match self {
            Self::Corina(cart) => cart.write(rom, select, offset, value),
            Self::RamCart(cart) => cart.write(scheme, rom, select, offset, value),
            Self::TheCart(cart) => {
                if let Some(map) = cart.mapping(select, offset)
                    && map.ram
                    && map.writable
                {
                    cart.write_ram(map.index, value);
                }
            }
            _ => {}
        }
    }

    pub(super) fn save(&self, out: &mut StateBytes) {
        match self {
            Self::MegaMax(latch) | Self::UltraCart(latch) => latch.put(out),
            Self::TurboSoft(bank) => bank.put(out),
            Self::Ast { upper, page } => {
                upper.put(out);
                page.put(out);
            }
            Self::Corina(cart) => cart.save(out),
            Self::RamCart(cart) => cart.save(out),
            Self::TheCart(cart) => cart.save(out),
        }
    }

    pub(super) fn load(
        &mut self,
        input: &mut &[u8],
        scheme: Scheme,
        cut: u64,
    ) -> Result<(), StateError> {
        match self {
            Self::MegaMax(latch) => *latch = state::get(input)?,
            Self::UltraCart(bank) => {
                *bank = state::get(input)?;
                if *bank > 4 {
                    return Err(StateError::InvalidScalar);
                }
            }
            Self::TurboSoft(bank) => {
                *bank = state::get(input)?;
                if bank.is_some_and(|index| usize::from(index) >= scheme.geometry().banks) {
                    return Err(StateError::InvalidScalar);
                }
            }
            Self::Ast { upper, page } => {
                *upper = state::get(input)?;
                *page = state::get(input)?;
                if *page > 127 || (*upper && *page != 0) {
                    return Err(StateError::InvalidScalar);
                }
            }
            Self::Corina(cart) => cart.load(input, scheme)?,
            Self::RamCart(cart) => cart.load(input, scheme)?,
            Self::TheCart(cart) => cart.load(input, cut)?,
        }
        Ok(())
    }

    pub(super) fn reset(&mut self, scheme: Scheme) {
        match self {
            Self::Corina(cart) => cart.latch = 0,
            Self::RamCart(cart) => cart.reset(),
            Self::TheCart(cart) => cart.reset(),
            _ => *self = Self::new(scheme),
        }
    }
}
