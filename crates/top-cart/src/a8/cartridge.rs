// SPDX-License-Identifier: MPL-2.0
//! Cartridge connector routing and the tier 1 banking logic.

use top_time::{DomainId, Time};

use alloc::sync::Arc;
use core::fmt;

use super::oss::{Oss, Wiring};
use super::sparta::Sparta;
use super::{CartEdge, Claims, Driven, Scheme, Select, Slot};

mod mapper_state;

pub(super) use mapper_state::OFF;

pub(super) const WINDOW: usize = 0x2000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CartridgeError {
    Length { scheme: Scheme, bytes: usize },
    NoDownstreamSlot { scheme: Scheme },
}

impl fmt::Display for CartridgeError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Length { scheme, bytes } => {
                write!(
                    out,
                    "Atari XEGS cartridge type {} cannot hold {bytes} bytes",
                    scheme.cart_type()
                )
            }
            Self::NoDownstreamSlot { scheme } => {
                write!(
                    out,
                    "Atari XEGS cartridge type {} has no downstream slot",
                    scheme.cart_type()
                )
            }
        }
    }
}

impl core::error::Error for CartridgeError {}

/// ROM a cartridge aperture shows a debugger at one address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Window {
    /// Selected bank, in units of the geometry's bank size.
    pub bank: u8,
    /// Offset of the byte in the mounted, CPU-order image.
    pub offset: u32,
}

/// One mounted unit with ROM bytes in CPU order and independent bank latches.
#[derive(Clone, Debug)]
pub struct Cartridge {
    scheme: Scheme,
    rom: Arc<[u8]>,
    unpatched_rom: Option<Arc<[u8]>>,
    board: Board,
}

#[derive(Clone, Debug)]
enum Board {
    Fixed {
        lower: bool,
        upper: bool,
        pad: usize,
    },
    Xegs {
        lower: Option<usize>,
        enabled: bool,
        decode: XegsDecode,
    },
    Mega {
        bank: Option<usize>,
    },
    Upper {
        bank: Option<usize>,
        decode: UpperDecode,
    },
    OneShot {
        enabled: bool,
        lower: bool,
        mirror: bool,
    },
    Oss(Oss),
    Sparta(Sparta),
}

#[derive(Clone, Copy, Debug)]
enum XegsDecode {
    Data,
    Switchable,
    Alternate,
    Address,
}

#[derive(Clone, Copy, Debug)]
enum UpperDecode {
    Williams,
    Express,
    Diamond,
    Atrax,
    Blizzard32,
}

impl Cartridge {
    /// Mount the original envelope-stripped payload. An SDX slot starts empty.
    ///
    /// # Errors
    /// The payload must have the scheme's exact geometry.
    pub fn new(scheme: Scheme, rom: Arc<[u8]>) -> Result<Self, CartridgeError> {
        Self::with_downstream(scheme, rom, Slot::Empty)
    }

    /// Mount the ROM and take ownership of an optional downstream cartridge.
    ///
    /// # Errors
    /// Returns an error for a wrong payload length, or a mounted downstream
    /// unit on a board that has no pass-through connector.
    pub fn with_downstream(
        scheme: Scheme,
        rom: Arc<[u8]>,
        downstream: Slot,
    ) -> Result<Self, CartridgeError> {
        if rom.len() != scheme.geometry().bytes {
            return Err(CartridgeError::Length {
                scheme,
                bytes: rom.len(),
            });
        }
        let sdx = matches!(scheme, Scheme::SpartaDosX64 | Scheme::SpartaDosX128);
        if !sdx && !matches!(downstream, Slot::Empty) {
            return Err(CartridgeError::NoDownstreamSlot { scheme });
        }
        let board = Board::power_on(scheme, downstream);
        Ok(Self {
            scheme,
            rom: match scheme {
                Scheme::AtraxSdx64 | Scheme::AtraxSdx128 => rewire(
                    &rom,
                    &[6, 7, 12, 15, 14, 13, 8, 5, 4, 3, 0, 1, 2, 9, 11, 10],
                    [4, 0, 5, 1, 7, 6, 3, 2],
                ),
                Scheme::AtraxRaw => rewire(
                    &rom,
                    &[5, 6, 7, 12, 0, 1, 2, 3, 4, 8, 10, 11, 9, 13, 14, 15, 16],
                    [5, 6, 2, 4, 0, 1, 7, 3],
                ),
                _ => rom,
            },
            unpatched_rom: None,
            board,
        })
    }

    /// Replace physical ROM byte patches by offset in the mounted (CPU-order)
    /// image. An invalid offset leaves the image and the mapper latch intact.
    pub fn replace_rom_patches(&mut self, writes: &[(usize, u8)]) -> bool {
        if writes.iter().any(|&(offset, _)| offset >= self.rom.len()) {
            return false;
        }
        let base = self
            .unpatched_rom
            .take()
            .unwrap_or_else(|| self.rom.clone());
        if writes.is_empty() {
            self.rom = base;
        } else {
            let mut rom = base.to_vec();
            for &(offset, value) in writes {
                rom[offset] = value;
            }
            self.rom = rom.into();
            self.unpatched_rom = Some(base);
        }
        true
    }

    /// The ROM as the board addresses it, with any ROM patches applied.
    #[must_use]
    pub fn rom(&self) -> &[u8] {
        &self.rom
    }

    #[must_use]
    pub const fn scheme(&self) -> Scheme {
        self.scheme
    }

    #[must_use]
    pub fn claims(&self) -> Claims {
        self.board.claims()
    }

    /// Advance the downstream cartridge at this emulated edge.
    pub fn advance(&mut self, time: Time) {
        if time.domain == DomainId::Md
            && let Board::Sparta(sdx) = &mut self.board
        {
            sdx.advance(time);
        }
    }

    /// Reset the physical cartridge's latches. Motherboard Reset does not
    /// call this method.
    pub fn reset(&mut self) {
        match &mut self.board {
            Board::Sparta(sdx) => sdx.reset(),
            _ => self.board = Board::power_on(self.scheme, Slot::Empty),
        }
    }

    /// Returns the physical downstream connector of a pass-through cart.
    #[must_use]
    pub fn downstream(&self) -> Option<&Slot> {
        match &self.board {
            Board::Sparta(sdx) => sdx.downstream(),
            _ => None,
        }
    }

    pub fn downstream_mut(&mut self) -> Option<&mut Slot> {
        match &mut self.board {
            Board::Sparta(sdx) => sdx.downstream_mut(),
            _ => None,
        }
    }

    /// Sample the decoded target and apply one read strobe. Sample claims
    /// again after this call before selecting the next transaction.
    pub fn read(&mut self, edge: CartEdge) -> Driven {
        if edge.time.domain != DomainId::Md {
            return Driven::OPEN;
        }
        let Some((select, offset)) = Select::decode(edge.address) else {
            return Driven::OPEN;
        };
        self.advance(edge.time);
        if let Board::Sparta(sdx) = &mut self.board {
            return sdx.read(&self.rom, edge, select, usize::from(offset));
        }
        let data = self.peek_selected(select, offset);
        if select == Select::Control {
            self.control(offset, None);
        }
        data
    }

    /// Apply one write strobe to the selected window or control register.
    pub fn write(&mut self, edge: CartEdge, value: u8) {
        if edge.time.domain != DomainId::Md {
            return;
        }
        let Some((select, offset)) = Select::decode(edge.address) else {
            return;
        };
        self.advance(edge.time);
        if let Board::Sparta(sdx) = &mut self.board {
            sdx.write(edge, select, offset, value);
        } else if select == Select::Control {
            self.control(offset, Some(value));
        }
    }

    fn control(&mut self, offset: u16, value: Option<u8>) {
        self.board
            .control(offset, value, self.scheme.geometry().banks);
    }

    /// Inspect the current mapping or register readback without a strobe.
    #[must_use]
    pub fn peek(&self, address: u16) -> Driven {
        let Some((select, offset)) = Select::decode(address) else {
            return Driven::OPEN;
        };
        if let Board::Sparta(sdx) = &self.board {
            return sdx.peek(&self.rom, address, select, usize::from(offset));
        }
        self.peek_selected(select, offset)
    }

    /// The bank and ROM offset mapped at an aperture address, without a
    /// strobe. `None` where the board drives no byte of its own ROM, where two
    /// ROMs drive at once, and for a downstream cartridge, which has its own
    /// image.
    #[must_use]
    pub fn window(&self, address: u16) -> Option<Window> {
        let (select, offset) = Select::decode(address)?;
        let claims = self.board.claims();
        let lower = match select {
            Select::Lower if claims.rd4 => true,
            Select::Upper if claims.rd5 => false,
            _ => return None,
        };
        let offset = usize::from(offset);
        let pair_offset = if lower { offset } else { WINDOW + offset };
        let (bank, offset) = match &self.board {
            Board::Fixed {
                lower: true,
                upper: true,
                ..
            }
            | Board::OneShot { lower: true, .. } => (0, pair_offset),
            Board::Fixed { pad, .. } => (0, offset.checked_sub(*pad)?),
            Board::Xegs { lower: bank, .. } => {
                let bank = if lower {
                    (*bank)?
                } else {
                    self.scheme.geometry().banks - 1
                };
                (bank, bank * WINDOW + offset)
            }
            Board::Mega { bank } => {
                let bank = (*bank)?;
                (bank, bank * 2 * WINDOW + pair_offset)
            }
            Board::Upper { bank, .. } => {
                let bank = (*bank)?;
                (bank, bank * WINDOW + offset)
            }
            Board::OneShot { mirror: true, .. } => (0, offset & 0x0fff),
            Board::OneShot { .. } => (0, offset),
            Board::Oss(oss) => oss.window(offset)?,
            Board::Sparta(sdx) => {
                let bank = sdx.local_bank()?;
                (bank, bank * WINDOW + offset)
            }
        };
        Some(Window {
            bank: u8::try_from(bank).ok()?,
            offset: u32::try_from(offset).ok()?,
        })
    }

    fn peek_selected(&self, select: Select, offset: u16) -> Driven {
        let banks = self.scheme.geometry().banks;
        if select == Select::Control {
            return self.board.control_value();
        }
        let claims = self.board.claims();
        let lower = select == Select::Lower;
        if !(if lower { claims.rd4 } else { claims.rd5 }) {
            return Driven::OPEN;
        }
        let offset = usize::from(offset);
        let pair_offset = if lower { offset } else { WINDOW + offset };
        let byte = match &self.board {
            Board::Fixed {
                lower: true,
                upper: true,
                ..
            }
            | Board::OneShot { lower: true, .. } => self.rom[pair_offset],
            Board::Fixed { pad, .. } => offset.checked_sub(*pad).map_or(0xff, |i| self.rom[i]),
            Board::Xegs { lower: bank, .. } => {
                if lower {
                    let Some(bank) = bank else {
                        return Driven::OPEN;
                    };
                    self.rom[bank * WINDOW + offset]
                } else {
                    self.rom[(banks - 1) * WINDOW + offset]
                }
            }
            Board::Mega {
                bank: Some(bank), ..
            } => self.rom[bank * 2 * WINDOW + pair_offset],
            Board::Upper {
                bank: Some(bank), ..
            } => self.rom[bank * WINDOW + offset],
            Board::OneShot { mirror: true, .. } => self.rom[offset & 0x0fff],
            Board::OneShot { .. } => self.rom[offset],
            Board::Oss(oss) => oss.read(&self.rom, offset),
            _ => return Driven::OPEN,
        };
        Driven::byte(byte)
    }
}

impl Scheme {
    /// Canonical CPU origin for a physical ROM bank, independent of the latch.
    ///
    /// The fixed window wins for banks that also have a switched alias.
    /// The mirrored 4 KiB one-shot image uses its upper alias.
    #[must_use]
    pub fn rom_bank_origin(self, bank: usize) -> Option<u16> {
        let geometry = self.geometry();
        if bank >= geometry.banks {
            return None;
        }
        let origin = match Board::power_on(self, Slot::Empty) {
            Board::Fixed { lower: true, .. }
            | Board::OneShot { lower: true, .. }
            | Board::Mega { .. } => 0x8000,
            Board::Fixed { pad, .. } => 0xa000 + u16::try_from(pad).ok()?,
            Board::Xegs { .. } if bank + 1 < geometry.banks => 0x8000,
            Board::Oss(oss) if bank == oss.fixed_page() => 0xb000,
            Board::OneShot { mirror: true, .. } => 0xb000,
            Board::Xegs { .. }
            | Board::Upper { .. }
            | Board::OneShot { .. }
            | Board::Oss(_)
            | Board::Sparta(_) => 0xa000,
        };
        Some(origin)
    }
}

impl Board {
    fn power_on(scheme: Scheme, downstream: Slot) -> Self {
        use Scheme::{
            AtraxDecoded, AtraxRaw, AtraxSdx64, AtraxSdx128, Blizzard4, Blizzard16, Blizzard32,
            Db32, Diamond, Express, Low8, Mega16, Mega32, Mega64, Mega128, Mega256, Mega512,
            Mega1024, Mega2048, Oss8, Oss034M, Oss043M, OssM091, Phoenix, SpartaDosX64,
            SpartaDosX128, Standard2, Standard4, Standard8, Standard16, SwitchableXegs32,
            SwitchableXegs64, SwitchableXegs128, SwitchableXegs256, SwitchableXegs512,
            SwitchableXegs1024, Williams16, Williams32, Williams64, Xegs32, Xegs64,
            Xegs64Alternate, Xegs128, Xegs256, Xegs512, Xegs1024,
        };
        let fixed = |lower, upper, pad| Self::Fixed { lower, upper, pad };
        let xegs = |decode| Self::Xegs {
            lower: Some(0),
            enabled: true,
            decode,
        };
        let upper = |decode, bank| Self::Upper {
            bank: Some(bank),
            decode,
        };
        match scheme {
            Standard2 => fixed(false, true, 0x1800),
            Standard4 => fixed(false, true, 0x1000),
            Standard8 => fixed(false, true, 0),
            Standard16 => fixed(true, true, 0),
            Low8 => fixed(true, false, 0),
            Xegs32 | Xegs64 | Xegs128 | Xegs256 | Xegs512 | Xegs1024 => xegs(XegsDecode::Data),
            SwitchableXegs32 | SwitchableXegs64 | SwitchableXegs128 | SwitchableXegs256
            | SwitchableXegs512 | SwitchableXegs1024 => xegs(XegsDecode::Switchable),
            Xegs64Alternate => xegs(XegsDecode::Alternate),
            Db32 => xegs(XegsDecode::Address),
            Mega16 | Mega32 | Mega64 | Mega128 | Mega256 | Mega512 | Mega1024 | Mega2048 => {
                Self::Mega { bank: Some(0) }
            }
            Williams16 | Williams32 | Williams64 => upper(UpperDecode::Williams, 0),
            Express => upper(UpperDecode::Express, 0),
            Diamond => upper(UpperDecode::Diamond, 0),
            AtraxDecoded | AtraxRaw => upper(UpperDecode::Atrax, 0),
            Blizzard32 => upper(UpperDecode::Blizzard32, 0),
            Phoenix | Blizzard4 | Blizzard16 => Self::OneShot {
                enabled: true,
                lower: scheme == Blizzard16,
                mirror: scheme == Blizzard4,
            },
            Oss034M => Self::Oss(Oss::new(Wiring::Oss034M)),
            Oss043M => Self::Oss(Oss::new(Wiring::Oss043M)),
            OssM091 => Self::Oss(Oss::new(Wiring::M091)),
            Oss8 => Self::Oss(Oss::new(Wiring::Oss8)),
            SpartaDosX64 | SpartaDosX128 => {
                Self::Sparta(Sparta::new(scheme == SpartaDosX128, Some(downstream)))
            }
            AtraxSdx64 | AtraxSdx128 => Self::Sparta(Sparta::new(scheme == AtraxSdx128, None)),
        }
    }

    fn claims(&self) -> Claims {
        match *self {
            Self::Fixed { lower, upper, .. } => Claims::new(lower, upper),
            Self::Xegs { enabled, .. } => Claims::new(enabled, enabled),
            Self::Mega { bank, .. } => Claims::new(bank.is_some(), bank.is_some()),
            Self::Upper { bank, .. } => Claims::new(false, bank.is_some()),
            Self::OneShot { enabled, lower, .. } => Claims::new(enabled && lower, enabled),
            Self::Oss(oss) => Claims::new(false, oss.enabled()),
            Self::Sparta(ref sdx) => sdx.claims(),
        }
    }

    fn control_value(&self) -> Driven {
        match *self {
            Self::Upper {
                decode: UpperDecode::Williams,
                ..
            } => Driven::byte(0xff),
            _ => Driven::OPEN,
        }
    }

    fn control(&mut self, offset: u16, value: Option<u8>, banks: usize) {
        let address = usize::from(offset);
        match self {
            Self::Xegs {
                lower,
                enabled,
                decode,
            } => {
                if let Some(value) = value.map(usize::from) {
                    let bank = match decode {
                        XegsDecode::Data => Some(value % banks),
                        XegsDecode::Switchable => {
                            *enabled = value & 0x80 == 0;
                            Some(value % banks)
                        }
                        XegsDecode::Alternate => (value & 8 != 0).then_some(value & 7),
                        XegsDecode::Address => Some(address & 3),
                    };
                    *lower = bank;
                }
            }
            Self::Mega { bank } => {
                if let Some(value) = value {
                    *bank = (value & 0x80 == 0).then_some(usize::from(value) % banks);
                }
            }
            Self::Upper { bank, decode } => decode.select(bank, address, value, banks),
            Self::OneShot { enabled, .. } => *enabled = false,
            Self::Oss(oss) => oss.select(offset),
            _ => {}
        }
    }
}

impl UpperDecode {
    fn select(self, bank: &mut Option<usize>, address: usize, value: Option<u8>, banks: usize) {
        let write = value.is_some();
        *bank = match self {
            Self::Williams => (address & 8 == 0).then_some(address % banks),
            Self::Express if write && (0x70..0x80).contains(&address) => reverse_bank(address),
            Self::Diamond if write && (0xd0..0xe0).contains(&address) => reverse_bank(address),
            Self::Atrax => value.map_or(*bank, |value| {
                (value & 0x80 == 0).then_some(usize::from(value & 15))
            }),
            Self::Blizzard32 if write => bank.and_then(|i| (i < 3).then_some(i + 1)),
            Self::Blizzard32 => None,
            _ => *bank,
        };
    }
}

fn reverse_bank(address: usize) -> Option<usize> {
    (address & 8 == 0).then_some(7 - (address & 7))
}

fn rewire(rom: &[u8], address_pins: &[usize], data_pins: [u8; 8]) -> Arc<[u8]> {
    let mask = (1 << address_pins.len()) - 1;
    (0..rom.len())
        .map(|logical| {
            let mut physical = logical & !mask;
            for (bit, pin) in address_pins.iter().enumerate() {
                physical |= ((logical >> bit) & 1) << pin;
            }
            let mut value = 0;
            for (bit, pin) in data_pins.iter().enumerate() {
                value |= ((rom[physical] >> pin) & 1) << bit;
            }
            value
        })
        .collect()
}
