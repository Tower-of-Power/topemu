// SPDX-License-Identifier: MPL-2.0
//! Cartridge connector routing and the tier 1 banking logic.

use alloc::{boxed::Box, sync::Arc, vec::Vec};
use top_state::{Pod, StateError};
use top_time::{DomainId, Time};

use super::state::{self, CartStateHeader, StateBytes};
use core::fmt;

use super::flash::Flash;
use super::oss::{Oss, Wiring};
use super::sparta::Sparta;
use super::tier2::Tier2;
use super::{CartEdge, Claims, Driven, Scheme, Select, Slot};
use super::{FlashDelta, FlashDeltaError, RamCartOptions};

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
                    "Atari 8-bit type {} cannot hold {bytes} bytes",
                    scheme.cart_type()
                )
            }
            Self::NoDownstreamSlot { scheme } => {
                write!(
                    out,
                    "Atari 8-bit type {} has no downstream slot",
                    scheme.cart_type()
                )
            }
        }
    }
}

impl core::error::Error for CartridgeError {}

/// One mounted unit with ROM bytes in CPU order and independent bank latches.
#[derive(Clone, Debug)]
pub struct Cartridge {
    scheme: Scheme,
    rom: Arc<[u8]>,
    board: Board,
    flash: Option<Box<Flash>>,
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
        flash: bool,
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
    Sic {
        latch: u8,
    },
    Oss(Oss),
    Sparta(Sparta),
    Tier2(Box<Tier2>),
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
    MaxFlash128,
    MaxFlash1024,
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
            board,
            flash: Flash::new(scheme).map(Box::new),
        })
    }

    #[must_use]
    pub const fn scheme(&self) -> Scheme {
        self.scheme
    }

    #[must_use]
    pub fn claims(&self) -> Claims {
        self.board.claims()
    }

    /// Advance due flash and EEPROM effects to this emulated edge. Assembly
    /// should call this at cuts even when no CPU access reaches the cart.
    pub fn advance(&mut self, time: Time) {
        if time.domain != DomainId::Md {
            return;
        }
        if let Some(flash) = &mut self.flash {
            flash.advance(time.edge);
        }
        match &mut self.board {
            Board::Sparta(sdx) => sdx.advance(time),
            Board::Tier2(board) => {
                if let Tier2::TheCart(cart) = board.as_mut() {
                    cart.advance(time.edge);
                }
            }
            _ => {}
        }
    }

    /// Reset the physical cartridge's latches. Motherboard Reset does not
    /// call this method. Writable media survives the cartridge reset.
    pub fn reset(&mut self) {
        if let Some(flash) = &mut self.flash {
            flash.reset();
        }
        match &mut self.board {
            Board::Sparta(sdx) => sdx.reset(),
            Board::Tier2(board) => board.reset(self.scheme),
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

    /// Configure physical RAM-Cart switches and jumpers. Returns false for
    /// boards without those switches.
    pub fn set_ram_cart_options(&mut self, options: RamCartOptions) -> bool {
        if let Board::Tier2(board) = &mut self.board
            && let Tier2::RamCart(cart) = board.as_mut()
        {
            cart.options = options;
            return true;
        }
        false
    }

    #[must_use]
    pub fn flash_delta(&self) -> Option<&FlashDelta> {
        self.flash.as_ref().map(|flash| &flash.delta)
    }

    /// Bind the working delta to the resolved payload's SHA-256 digest.
    #[must_use]
    pub fn encode_flash_delta(&self, digest: &[u8; 32]) -> Option<Vec<u8>> {
        self.flash
            .as_ref()
            .map(|flash| flash.encode_delta(digest, self.scheme))
    }

    /// Install a working delta for the given original payload digest.
    ///
    /// # Errors
    /// Rejects incompatible identity, geometry, version or corrupt data.
    pub fn load_flash_delta(
        &mut self,
        input: &[u8],
        digest: &[u8; 32],
    ) -> Result<(), FlashDeltaError> {
        self.flash
            .as_mut()
            .ok_or(FlashDeltaError::NoFlash)?
            .load_delta(input, digest, self.scheme)
    }

    pub const TIER2_CHUNK: [u8; 4] = *b"A8C2";
    pub const TIER2_VERSION: u16 = 1;

    /// File descriptor for the versioned tier 2 record header.
    #[must_use]
    pub fn tier2_layout() -> u64 {
        top_state::file::layout::<CartStateHeader>()
    }

    /// Save this unit's tier 2 latches, working writable media and pending
    /// operations. Tier 1 ROM-only units use their existing state path.
    #[must_use]
    pub fn encode_tier2_state(&self, digest: &[u8; 32]) -> Option<Vec<u8>> {
        let mut body = StateBytes::default();
        match &self.board {
            Board::Tier2(board) => board.save(&mut body),
            Board::Sic { latch } => latch.put(&mut body),
            Board::Upper { bank, .. } if self.flash.is_some() => {
                bank.map(|bank| bank.to_le_bytes()[0]).put(&mut body);
            }
            _ => return None,
        }
        if let Some(flash) = &self.flash {
            flash.save(&mut body, digest, self.scheme);
        }
        let header = CartStateHeader {
            scheme: self.scheme as u8,
            digest: *digest,
            body_hash: top_state::xxh64(0, &body.0),
        };
        let mut out = StateBytes(Self::TIER2_CHUNK.to_vec());
        Self::TIER2_VERSION.put(&mut out);
        header.put_file(&mut out);
        out.0.extend(body.0);
        Some(out.0)
    }

    /// Restore a record against the mount identity and emulated cut. An
    /// operation due exactly at the exclusive cut remains pending.
    ///
    /// # Errors
    /// Rejects missing or incompatible tier 2 state, an invalid continuation,
    /// or corrupt data. Failure leaves the running unit untouched.
    pub fn load_tier2_state(
        &mut self,
        mut input: &[u8],
        digest: &[u8; 32],
        cut: Time,
    ) -> Result<(), StateError> {
        state::envelope(&mut input, Self::TIER2_CHUNK, Self::TIER2_VERSION)?;
        let mut header = CartStateHeader::default();
        header.get_file(&mut input)?;
        if header.scheme != self.scheme as u8
            || header.digest != *digest
            || cut.domain != DomainId::Md
        {
            return Err(StateError::Identity);
        }
        if top_state::xxh64(0, input) != header.body_hash {
            return Err(StateError::InvalidScalar);
        }
        let mut cart = self.clone();
        match &mut cart.board {
            Board::Tier2(board) => board.load(&mut input, self.scheme, cut.edge)?,
            Board::Sic { latch } => *latch = state::get(&mut input)?,
            Board::Upper { bank, .. } if cart.flash.is_some() => {
                let saved: Option<u8> = state::get(&mut input)?;
                if saved.is_some_and(|bank| usize::from(bank) >= self.scheme.geometry().banks) {
                    return Err(StateError::InvalidScalar);
                }
                *bank = saved.map(usize::from);
            }
            _ => return Err(StateError::Layout),
        }
        if let Some(flash) = &mut cart.flash {
            flash.load(&mut input, digest, self.scheme, cut.edge)?;
        }
        if !input.is_empty() {
            return Err(StateError::Layout);
        }
        *self = cart;
        Ok(())
    }

    fn flash_address(&self, select: Select, offset: u16) -> Option<(usize, bool)> {
        let claims = self.board.claims();
        let mapped = match select {
            Select::Lower => claims.rd4,
            Select::Upper => claims.rd5,
            Select::Control => false,
        };
        if !mapped {
            return None;
        }
        let offset = usize::from(offset);
        match &self.board {
            Board::Upper {
                bank: Some(bank),
                decode: UpperDecode::MaxFlash128 | UpperDecode::MaxFlash1024,
            } => Some((bank * WINDOW + offset, true)),
            Board::Sic { latch } => {
                let bank = usize::from(latch & 31) % self.scheme.geometry().banks;
                Some((
                    bank * 2 * WINDOW + super::ram::pair_offset(select, offset),
                    latch & 0x80 != 0,
                ))
            }
            Board::Tier2(board) => board.flash_address(&self.rom, select, offset),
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
        if let Some((address, _)) = self.flash_address(select, offset)
            && let Some(flash) = &mut self.flash
        {
            return Driven::byte(flash.read(&self.rom, address));
        }
        let data = self.peek_selected(select, offset);
        if select == Select::Control {
            self.control(offset, None, edge.time.edge);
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
            self.control(offset, Some(value), edge.time.edge);
        } else if let Some((address, writable)) = self.flash_address(select, offset) {
            if writable && let Some(flash) = &mut self.flash {
                flash.write(&self.rom, address, value, edge.time.edge);
            }
        } else if let Board::Tier2(board) = &mut self.board {
            board.write(self.scheme, &self.rom, select, usize::from(offset), value);
        }
    }

    fn control(&mut self, offset: u16, value: Option<u8>, now: u64) {
        if let Board::Tier2(board) = &mut self.board {
            board.control(self.scheme, offset, value, now);
        } else {
            self.board
                .control(offset, value, self.scheme.geometry().banks);
        }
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

    fn peek_selected(&self, select: Select, offset: u16) -> Driven {
        if let Some((address, _)) = self.flash_address(select, offset)
            && let Some(flash) = &self.flash
        {
            return Driven::byte(flash.peek(&self.rom, address));
        }
        if let Board::Tier2(board) = &self.board {
            return if select == Select::Control {
                board.control_value(self.scheme, &self.rom, offset)
            } else {
                board.peek(self.scheme, &self.rom, select, usize::from(offset))
            };
        }
        let banks = self.scheme.geometry().banks;
        if select == Select::Control {
            return self.board.control_value(offset);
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
            Board::Sic { latch } => {
                self.rom[(usize::from(latch & 31) % banks) * 2 * WINDOW + pair_offset]
            }
            Board::Oss(oss) => oss.read(&self.rom, offset),
            _ => return Driven::OPEN,
        };
        Driven::byte(byte)
    }
}

impl Board {
    fn power_on(scheme: Scheme, downstream: Slot) -> Self {
        use Scheme::{
            Ast32, AtraxDecoded, AtraxRaw, AtraxSdx64, AtraxSdx128, Blizzard4, Blizzard16,
            Blizzard32, Corina512, Corina1024, Db32, Diamond, Express, FlashMega4096, Low8,
            MaxFlash128, MaxFlash1024First, MaxFlash1024Last, Mega16, Mega32, Mega64, Mega128,
            Mega256, Mega512, Mega1024, Mega2048, MegaMax, Oss8, Oss034M, Oss043M, OssM091,
            Phoenix, RamCart64, RamCart128, RamCart256, RamCart1024, RamCart2048, RamCart4096,
            RamCart8192, RamCart16384, RamCart32768, Right4, Right8, Sic128, Sic256, Sic512,
            SpartaDosX64, SpartaDosX128, Standard2, Standard4, Standard8, Standard16,
            SwitchableXegs32, SwitchableXegs64, SwitchableXegs128, SwitchableXegs256,
            SwitchableXegs512, SwitchableXegs1024, TheCart32, TheCart64, TheCart128, TurboSoft64,
            TurboSoft128, UltraCart, Williams16, Williams32, Williams64, Xegs32, Xegs64,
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
            Right4 => fixed(true, false, 0x1000),
            Right8 | Low8 => fixed(true, false, 0),
            Xegs32 | Xegs64 | Xegs128 | Xegs256 | Xegs512 | Xegs1024 => xegs(XegsDecode::Data),
            SwitchableXegs32 | SwitchableXegs64 | SwitchableXegs128 | SwitchableXegs256
            | SwitchableXegs512 | SwitchableXegs1024 => xegs(XegsDecode::Switchable),
            Xegs64Alternate => xegs(XegsDecode::Alternate),
            Db32 => xegs(XegsDecode::Address),
            Mega16 | Mega32 | Mega64 | Mega128 | Mega256 | Mega512 | Mega1024 | Mega2048 => {
                Self::Mega {
                    bank: Some(0),
                    flash: false,
                }
            }
            FlashMega4096 => Self::Mega {
                bank: Some(254),
                flash: true,
            },
            Williams16 | Williams32 | Williams64 => upper(UpperDecode::Williams, 0),
            Express => upper(UpperDecode::Express, 0),
            Diamond => upper(UpperDecode::Diamond, 0),
            AtraxDecoded | AtraxRaw => upper(UpperDecode::Atrax, 0),
            Blizzard32 => upper(UpperDecode::Blizzard32, 0),
            MaxFlash128 => upper(UpperDecode::MaxFlash128, 0),
            MaxFlash1024First => upper(UpperDecode::MaxFlash1024, 0),
            MaxFlash1024Last => upper(UpperDecode::MaxFlash1024, 127),
            Phoenix | Blizzard4 | Blizzard16 => Self::OneShot {
                enabled: true,
                lower: scheme == Blizzard16,
                mirror: scheme == Blizzard4,
            },
            Sic128 | Sic256 | Sic512 => Self::Sic { latch: 0 },
            Oss034M => Self::Oss(Oss::new(Wiring::Oss034M)),
            Oss043M => Self::Oss(Oss::new(Wiring::Oss043M)),
            OssM091 => Self::Oss(Oss::new(Wiring::M091)),
            Oss8 => Self::Oss(Oss::new(Wiring::Oss8)),
            SpartaDosX64 | SpartaDosX128 => {
                Self::Sparta(Sparta::new(scheme == SpartaDosX128, Some(downstream)))
            }
            AtraxSdx64 | AtraxSdx128 => Self::Sparta(Sparta::new(scheme == AtraxSdx128, None)),
            Ast32 | Corina512 | Corina1024 | MegaMax | RamCart64 | RamCart128 | RamCart256
            | RamCart1024 | RamCart2048 | RamCart4096 | RamCart8192 | RamCart16384
            | RamCart32768 | TheCart32 | TheCart64 | TheCart128 | TurboSoft64 | TurboSoft128
            | UltraCart => Self::Tier2(Box::new(Tier2::new(scheme))),
        }
    }

    fn claims(&self) -> Claims {
        match *self {
            Self::Fixed { lower, upper, .. } => Claims::new(lower, upper),
            Self::Xegs { enabled, .. } => Claims::new(enabled, enabled),
            Self::Mega { bank, .. } => Claims::new(bank.is_some(), bank.is_some()),
            Self::Upper { bank, .. } => Claims::new(false, bank.is_some()),
            Self::OneShot { enabled, lower, .. } => Claims::new(enabled && lower, enabled),
            Self::Sic { latch } => Claims::new(latch & 0x20 != 0, latch & 0x40 == 0),
            Self::Oss(oss) => Claims::new(false, oss.enabled()),
            Self::Sparta(ref sdx) => sdx.claims(),
            Self::Tier2(ref board) => board.claims(),
        }
    }

    fn control_value(&self, offset: u16) -> Driven {
        let value = match *self {
            Self::Mega { bank, flash: true } => bank.map_or(0xff, |i| i.to_le_bytes()[0]),
            Self::Upper {
                decode: UpperDecode::Williams | UpperDecode::MaxFlash1024,
                ..
            } => 0xff,
            Self::Upper {
                decode: UpperDecode::MaxFlash128,
                ..
            } if offset < 0x20 => 0xff,
            Self::Sic { latch } if offset < 0x20 => latch,
            _ => return Driven::OPEN,
        };
        Driven::byte(value)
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
            Self::Mega { bank, flash } => {
                if let Some(value) = value {
                    *bank = if *flash {
                        (value != 0xff).then_some(usize::from(value))
                    } else {
                        (value & 0x80 == 0).then_some(usize::from(value) % banks)
                    };
                }
            }
            Self::Upper { bank, decode } => decode.select(bank, address, value, banks),
            Self::OneShot { enabled, .. } => *enabled = false,
            Self::Sic { latch } if offset < 0x20 => {
                if let Some(value) = value {
                    *latch = value;
                }
            }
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
            Self::MaxFlash128 if address < 0x20 => (address < 0x10).then_some(address),
            Self::MaxFlash1024 => (address < 0x80).then_some(address),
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
