// SPDX-License-Identifier: MPL-2.0
//! `ColecoVision` cartridge boards: the original four-select board, the
//! bank-switched `MegaCart` and the Activision board with a serial EEPROM.
//!
//! # Used in
//!
//! The cartridge slot of every `ColecoVision` model. The console decodes four
//! active-low selects, one per 8 KiB of `$8000–FFFF`, and passes the full
//! address bus to the cartridge. \[1]
//!
//! # Overview
//!
//! | Board | ROM | Extra hardware |
//! |---|---|---|
//! | Standard | 8, 16, 24 or 32 KiB, one chip select per 8 KiB | none |
//! | `MegaCart` | 128 KiB to 1 MiB in 16 KiB banks | bank latch |
//! | Activision | 64 KiB in 16 KiB banks | bank latch, I²C EEPROM |
//!
//! Images are raw: the first byte of the file is the byte at `$8000` for a
//! standard board and the first byte of bank 0 for a banked one. Nothing in
//! an image names its board, so the loader chooses the board from the size
//! and a catalogue entry (plan decision D6).
//!
//! # Register / port map
//!
//! ```text
//! Board      | Address       | Access | Effect
//! Standard   | $8000-$FFFF   | read   | ROM, offset = address - $8000
//! MegaCart   | $8000-$BFFF   | read   | last 16 KiB bank of the ROM
//! MegaCart   | $C000-$FFFF   | read   | selected 16 KiB bank
//! MegaCart   | $FFC0-$FFFF   | any    | select bank (address AND (banks - 1))
//! Activision | $8000-$BFFF   | read   | bank 0
//! Activision | $C000-$FFFF   | read   | selected bank
//! Activision | $FF80         | read   | EEPROM data line (U-4006)
//! Activision | $FF90/A0/B0   | write  | select bank 1 / 2 / 3
//! Activision | $FFC0 / $FFD0 | write  | EEPROM clock low / high
//! Activision | $FFE0 / $FFF0 | write  | EEPROM data low / released
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Standard board.** Each 8 KiB select enables at most one ROM. An image
//!    shorter than 32 KiB leaves the upper selects without a chip, and a read
//!    there is not driven by the cartridge. \[1] (`official` for the four
//!    selects; `consensus` of three emulators for the undriven read, U-4003.)
//! 2. **`MegaCart` layout.** `$8000–BFFF` always shows the last bank, so the
//!    start-up code and the header sit at the end of the image. `$C000–FFFF`
//!    shows the selected bank, which is bank 0 after power-on. \[2]\[3]
//!    (`consensus` for the layout, `single-source` for the power-on bank.)
//! 3. **`MegaCart` select.** An access to the top of the address space
//!    selects the bank given by the low address bits. The documented hot
//!    range shrinks with the ROM (`$FFF8` for 128 KiB, `$FFF0` for 256 KiB,
//!    `$FFE0` for 512 KiB), while the last 64 bytes of every bank are
//!    reserved whatever the size. This module decodes all of `$FFC0–FFFF`
//!    and masks the bank number with the bank count, which gives the
//!    documented result for every documented address. \[2]\[3] Four emulators
//!    decode the same 64 addresses for every size and return the new bank
//!    (`consensus`). A write selects too: the cartridge slot carries no
//!    write signal, and the reference emulator does the same
//!    (`single-source`, U-4004).
//! 4. **Activision layout.** `$8000–BFFF` always shows bank 0, the opposite
//!    of the `MegaCart`. Writes to `$FF90`, `$FFA0` and `$FFB0` put banks 1,
//!    2 and 3 at `$C000–FFFF`. \[4] (`single-source`.)
//! 5. **Activision EEPROM.** Four write addresses set the clock and data
//!    lines of a 24C-series serial EEPROM. A read of `$FF80` returns the
//!    data line \[4] (`single-source`). We put the wired-AND on D0 and
//!    preserve D7–D1 of ROM (project choice, U-4006). The part fitted per
//!    title and whether `$FF80` also selects bank 0 are open.
//! 6. **Reset.** The cartridge connector carries no reset line to these
//!    latches in the documents read, so a console reset leaves the selected
//!    bank alone and software selects its bank again at start-up. \[3]
//!    (`single-source`.)
//!
//! 7. **Board selection.** Nothing in an image names its board, so a
//!    catalogue row decides. Without one, up to 32 KiB is a standard board;
//!    64 KiB with a header at the start is the Activision board, without an
//!    EEPROM; 128 KiB and more with a header in the last bank is a
//!    `MegaCart`. Anything else is refused. (Project rule, plan D6.) The
//!    header test keeps images of the boards of U-4012 off the `MegaCart`.
//!
//! 8. **Programming.** The part uses the shared two-wire engine. Select
//!    pins are low and a page takes the data sheet maximum of 5 ms, rounded
//!    up to a board tick. Only completed writes survive a power cycle.
//!    Erased bytes start at `$FF`. These are project choices (U-4006).
//!    See \[5] for the chip protocols (`official`).
//!
//! # Known unknowns
//!
//! - U-4003 — reads of a standard cartridge above the end of its ROM.
//! - U-4004 — `MegaCart` write triggers.
//! - U-4006 — Activision board: `$FF80`, the EEPROM read bit and the parts.
//!
//! # References
//!
//! 1. Coleco Industries, *`ColecoVision` Technical Manual*, "Memory" (the
//!    cartridge holds up to 32K × 8 in 8K blocks selected by the console
//!    decoder).
//! 2. Alex Herbert, [RC2014 `MegaCart`-compatible board notes](https://github.com/ezod/rc2014-cv-megacart-ram)
//!    (ports, fixed bank, hot range of a 512 KiB board, power-on bank).
//! 3. `AtariAge` forum, `MegaCart` FAQ thread (topic 216354) and related
//!    developer posts (hot ranges of 128 KiB and 256 KiB boards, reserved
//!    last 64 bytes, selecting the bank again at start-up).
//! 4. `AtariAge` forum, "Activision PCB bank switching and EEPROM" (topic
//!    327053) and topic 276616 (four-page set, 24C08 on one title).
//! 5. Microchip DS20006141A, DS20006051 and DS20001203, cited in
//!    `crates/top-cart/src/eeprom.rs:134-138`.

extern crate alloc;

use alloc::sync::Arc;
use core::fmt;

pub use top_cart::Eeprom24cState as EepromState;
use top_cart::{Eeprom24c, Part};
use top_state::{MemBlock, MemClass, MemId, pod_enum, pod_struct};

/// First address of the cartridge window.
pub const WINDOW_BASE: u16 = 0x8000;
/// Bytes behind one of the four console selects.
pub const SELECT_LEN: usize = 0x2000;
/// Largest ROM of a standard board: four selects.
pub const STANDARD_MAX_LEN: usize = 4 * SELECT_LEN;
/// One bank of a banked board.
pub const BANK_LEN: usize = 0x4000;
/// First address of the switchable window of a banked board.
pub const BANK_WINDOW_BASE: u16 = 0xc000;
/// First `MegaCart` address that selects a bank.
pub const MEGACART_HOT_BASE: u16 = 0xffc0;
/// Largest `MegaCart` ROM: 64 banks.
pub const MEGACART_MAX_BANKS: usize = 64;
/// Smallest `MegaCart` ROM: 8 banks.
pub const MEGACART_MIN_BANKS: usize = 8;
/// Banks of the Activision board.
pub const ACTIVISION_BANKS: usize = 4;

/// Two leading bytes that make the firmware show its title screen first.
pub const HEADER_TITLE_SCREEN: [u8; 2] = [0xaa, 0x55];
/// Two leading bytes that make the firmware jump straight to the game.
pub const HEADER_DIRECT_START: [u8; 2] = [0x55, 0xaa];

/// Which board an image is mounted on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum BoardKind {
    Standard = 0,
    MegaCart = 1,
    Activision = 2,
}

pod_enum!(BoardKind: u8 { Standard = 0, MegaCart = 1, Activision = 2 });

/// Why an image cannot be mounted on the requested board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CartridgeError {
    /// The image has no bytes.
    Empty,
    /// A standard board holds at most 32 KiB.
    TooLargeForStandard { len: usize },
    /// The save does not match the part fitted to the board.
    SaveSize { actual: usize, expected: usize },
    /// A banked image is not a whole number of 16 KiB banks.
    PartialBank { len: usize },
    /// The bank count is not one the board can address.
    UnsupportedBankCount { board: BoardKind, banks: usize },
    /// No catalogue row, and neither the size nor the header position fits
    /// one of the boards.
    UnknownBoard { len: usize },
}

impl fmt::Display for CartridgeError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => out.write_str("the cartridge image is empty"),
            Self::TooLargeForStandard { len } => {
                write!(out, "{len} bytes do not fit a standard 32 KiB cartridge")
            }
            Self::SaveSize { actual, expected } => {
                write!(out, "EEPROM image has {actual} bytes, expected {expected}")
            }
            Self::PartialBank { len } => {
                write!(out, "{len} bytes are not a whole number of 16 KiB banks")
            }
            Self::UnsupportedBankCount { board, banks } => {
                write!(out, "a {board:?} board cannot address {banks} banks")
            }
            Self::UnknownBoard { len } => {
                write!(out, "no known cartridge board fits this {len} byte image")
            }
        }
    }
}

impl core::error::Error for CartridgeError {}

/// The direction of a bus access that reaches the cartridge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    Read,
    Write(u8),
}

/// What the header at the start of the cartridge window asks of the firmware.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Header {
    /// `$AA $55`: title screen and delay, then the game.
    TitleScreen,
    /// `$55 $AA`: the firmware jumps to the game at once.
    DirectStart,
    /// Neither pattern: the firmware shows its "insert cartridge" screen.
    Absent,
}

impl Header {
    /// Classify the two bytes the firmware reads at `$8000` and `$8001`.
    #[must_use]
    pub const fn classify(first: u8, second: u8) -> Self {
        match [first, second] {
            HEADER_TITLE_SCREEN => Self::TitleScreen,
            HEADER_DIRECT_START => Self::DirectStart,
            _ => Self::Absent,
        }
    }
}

/// Original board: ROM behind the four console selects, no latch.
#[derive(Clone, Debug)]
pub struct Standard {
    rom: Arc<[u8]>,
}

impl Standard {
    /// Mount an image of at most 32 KiB.
    ///
    /// # Errors
    ///
    /// Refuses an empty image and one longer than four selects.
    pub fn new(rom: Arc<[u8]>) -> Result<Self, CartridgeError> {
        match rom.len() {
            0 => Err(CartridgeError::Empty),
            len if len > STANDARD_MAX_LEN => Err(CartridgeError::TooLargeForStandard { len }),
            _ => Ok(Self { rom }),
        }
    }

    /// Byte driven for a read in the cartridge window, if a ROM is selected.
    /// An address past the end of the image is not driven (note 1, U-4003).
    #[must_use]
    pub fn read(&self, address: u16) -> Option<u8> {
        let offset = usize::from(address.checked_sub(WINDOW_BASE)?);
        self.rom.get(offset).copied()
    }
}

/// Latch of the `MegaCart`: the bank shown at `$C000–FFFF`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MegaCartState {
    bank: u8,
}

impl Default for MegaCartState {
    fn default() -> Self {
        Self::POWER_ON
    }
}

pod_struct!(MegaCartState {
    1 => bank: u8 => 0..64,
});

impl MegaCartState {
    /// Bank 0 in the switchable window (note 2).
    pub const POWER_ON: Self = Self { bank: 0 };

    /// Bank shown in the switchable window.
    #[must_use]
    pub const fn bank(self) -> u8 {
        self.bank
    }
}

/// Bank-switched board with the last bank fixed at `$8000–BFFF`.
#[derive(Clone, Debug)]
pub struct MegaCart {
    rom: Arc<[u8]>,
    banks: u8,
    state: MegaCartState,
}

impl MegaCart {
    /// Mount an image of 8, 16, 32 or 64 banks, with bank 0 selected.
    ///
    /// # Errors
    ///
    /// Refuses an empty image, a partial bank and any other bank count.
    pub fn new(rom: Arc<[u8]>) -> Result<Self, CartridgeError> {
        let banks = bank_count(&rom)?;
        let supported =
            banks.is_power_of_two() && (MEGACART_MIN_BANKS..=MEGACART_MAX_BANKS).contains(&banks);
        match u8::try_from(banks) {
            Ok(count) if supported => Ok(Self {
                rom,
                banks: count,
                state: MegaCartState::POWER_ON,
            }),
            _ => Err(CartridgeError::UnsupportedBankCount {
                board: BoardKind::MegaCart,
                banks,
            }),
        }
    }

    /// Number of 16 KiB banks in the image: 8, 16, 32 or 64.
    #[must_use]
    pub const fn banks(&self) -> u8 {
        self.banks
    }

    #[must_use]
    pub const fn state(&self) -> MegaCartState {
        self.state
    }

    /// Restore a saved latch.
    ///
    /// # Errors
    ///
    /// Refuses a bank the image does not have.
    pub fn set_state(&mut self, state: MegaCartState) -> Result<(), top_state::StateError> {
        if state.bank >= self.banks {
            return Err(top_state::StateError::InvalidScalar);
        }
        self.state = state;
        Ok(())
    }

    /// Do one bus access in the cartridge window. The latch changes before
    /// the read is answered, so a read of a hot address returns the byte of
    /// the newly selected bank (note 3).
    pub fn access(&mut self, address: u16, access: Access) -> Option<u8> {
        if address >= MEGACART_HOT_BASE {
            let [low, _] = address.to_le_bytes();
            self.state.bank = low & (self.banks - 1);
        }
        match access {
            Access::Read => self.peek(address),
            Access::Write(_) => None,
        }
    }

    /// Byte a read would return, without touching the latch.
    #[must_use]
    pub fn peek(&self, address: u16) -> Option<u8> {
        let offset = usize::from(address.checked_sub(WINDOW_BASE)?);
        let bank = if address < BANK_WINDOW_BASE {
            usize::from(self.banks) - 1
        } else {
            usize::from(self.state.bank)
        };
        self.rom.get(bank * BANK_LEN + offset % BANK_LEN).copied()
    }
}

/// Levels of the two EEPROM lines as the board drives them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EepromLines {
    /// Clock line, driven by the board.
    pub scl: bool,
    /// Data line as the board leaves it: `false` pulls it low, `true`
    /// releases it for the EEPROM to drive.
    pub sda: bool,
}

/// Latches of the Activision board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ActivisionState {
    bank: u8,
    scl: bool,
    sda: bool,
}

pod_struct!(ActivisionState {
    1 => bank: u8 => 0..4,
    2 => scl: bool,
    3 => sda: bool,
});

impl Default for ActivisionState {
    fn default() -> Self {
        Self::POWER_ON
    }
}

impl ActivisionState {
    /// Bank 0 and both lines released, the idle state of an I²C bus.
    pub const POWER_ON: Self = Self {
        bank: 0,
        scl: true,
        sda: true,
    };

    /// Bank shown in the switchable window.
    #[must_use]
    pub const fn bank(self) -> u8 {
        self.bank
    }

    /// Line levels for the EEPROM engine.
    #[must_use]
    pub const fn lines(self) -> EepromLines {
        EepromLines {
            scl: self.scl,
            sda: self.sda,
        }
    }
}

/// Serial EEPROM parts reported on Activision boards (note 5, U-4006).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum EepromPart {
    /// 256 bytes.
    C24c02 = 0,
    /// 1 KiB, the part reported for one catalogued title.
    C24c08 = 1,
    /// 2 KiB.
    C24c16 = 2,
    /// 32 KiB.
    C24c256 = 3,
}

pod_enum!(EepromPart: u8 { C24c02 = 0, C24c08 = 1, C24c16 = 2, C24c256 = 3 });

impl EepromPart {
    const fn chip(self) -> Part {
        match self {
            Self::C24c02 => Part::At24c02,
            Self::C24c08 => Part::At24c08,
            Self::C24c16 => Part::At24c16,
            Self::C24c256 => Part::C24c256,
        }
    }

    /// Bytes of storage.
    #[must_use]
    pub const fn capacity(self) -> usize {
        self.chip().capacity() as usize
    }

    fn device(self) -> Eeprom24c {
        let ticks = u32::try_from(PROGRAM_TICKS).expect("5 ms fits in a 32-bit tick count");
        Eeprom24c::new(self.chip(), 0, ticks).expect("grounded address pins and nonzero duration")
    }

    /// A saved transaction must agree with the board's output latches.
    #[must_use]
    pub fn valid(self, state: &EepromState, lines: EepromLines) -> bool {
        state.pins() == (lines.scl, lines.sda) && self.device().restore(*state).is_ok()
    }
}

/// One 5 ms page write in board ticks (note 8).
pub const PROGRAM_TICKS: u64 = crate::timing::TICKS_PER_SECOND.div_ceil(200);

/// The chip that the Activision board drives through its two latches.
pub struct Eeprom {
    pub device: Eeprom24c,
    pub memory: MemBlock,
}

impl Eeprom {
    #[must_use]
    pub fn new(part: EepromPart, id: MemId) -> Self {
        let mut memory = MemBlock::new(id, MemClass::Durable, part.capacity());
        let filled = memory.fill(0, part.capacity(), 0xff);
        debug_assert!(filled);
        Self {
            device: part.device(),
            memory,
        }
    }

    /// A write to a latch, at the bus effect edge.
    pub fn drive(&mut self, at: u64, lines: EepromLines) {
        self.device
            .drive(lines.scl, lines.sda, at, &mut self.memory);
    }

    /// Finish programming even when the processor no longer touches the bus.
    pub fn advance(&mut self, through: u64) {
        self.device.advance(through, &mut self.memory);
    }
}

/// Board with bank 0 fixed at `$8000–BFFF` and an optional serial EEPROM.
#[derive(Clone, Debug)]
pub struct Activision {
    rom: Arc<[u8]>,
    eeprom: Option<EepromPart>,
    state: ActivisionState,
}

impl Activision {
    /// Address whose read returns the EEPROM data line.
    pub const EEPROM_READ: u16 = 0xff80;
    /// Write address that selects bank 1.
    pub const SELECT_BANK_1: u16 = 0xff90;
    /// Write address that selects bank 2.
    pub const SELECT_BANK_2: u16 = 0xffa0;
    /// Write address that selects bank 3.
    pub const SELECT_BANK_3: u16 = 0xffb0;
    /// Write address that pulls the EEPROM clock low.
    pub const SCL_LOW: u16 = 0xffc0;
    /// Write address that releases the EEPROM clock.
    pub const SCL_HIGH: u16 = 0xffd0;
    /// Write address that pulls the EEPROM data line low.
    pub const SDA_LOW: u16 = 0xffe0;
    /// Write address that releases the EEPROM data line.
    pub const SDA_HIGH: u16 = 0xfff0;

    /// Mount a 64 KiB image, with bank 0 selected and the lines released.
    ///
    /// # Errors
    ///
    /// Refuses an empty image, a partial bank and any other bank count.
    pub fn new(rom: Arc<[u8]>, eeprom: Option<EepromPart>) -> Result<Self, CartridgeError> {
        let banks = bank_count(&rom)?;
        if banks != ACTIVISION_BANKS {
            return Err(CartridgeError::UnsupportedBankCount {
                board: BoardKind::Activision,
                banks,
            });
        }
        Ok(Self {
            rom,
            eeprom,
            state: ActivisionState::POWER_ON,
        })
    }

    /// EEPROM fitted on this board, if any.
    #[must_use]
    pub const fn eeprom(&self) -> Option<EepromPart> {
        self.eeprom
    }

    #[must_use]
    pub const fn state(&self) -> ActivisionState {
        self.state
    }

    /// Restore saved latches. Every encodable value is valid.
    pub const fn set_state(&mut self, state: ActivisionState) {
        self.state = state;
    }

    /// Do one bus access in the cartridge window. `sda_in` is the level the
    /// EEPROM engine drives on the data line (`true` when it releases it).
    ///
    /// A read of [`Self::EEPROM_READ`] returns the ROM byte with bit 0
    /// replaced by the wired-AND of both drivers of the data line. The bit
    /// position and the other seven bits are not documented (U-4006).
    pub fn access(&mut self, address: u16, access: Access, sda_in: bool) -> Option<u8> {
        match access {
            Access::Read => self.read(address, sda_in),
            Access::Write(_) => {
                match address {
                    Self::SELECT_BANK_1 => self.state.bank = 1,
                    Self::SELECT_BANK_2 => self.state.bank = 2,
                    Self::SELECT_BANK_3 => self.state.bank = 3,
                    Self::SCL_LOW => self.state.scl = false,
                    Self::SCL_HIGH => self.state.scl = true,
                    Self::SDA_LOW => self.state.sda = false,
                    Self::SDA_HIGH => self.state.sda = true,
                    _ => {}
                }
                None
            }
        }
    }

    /// Byte on the bus, including the EEPROM line on D0 at `$FF80`.
    #[must_use]
    pub fn read(&self, address: u16, sda_in: bool) -> Option<u8> {
        let rom = self.peek(address)?;
        if address == Self::EEPROM_READ && self.eeprom.is_some() {
            let level = self.state.sda && sda_in;
            Some((rom & 0xfe) | u8::from(level))
        } else {
            Some(rom)
        }
    }

    /// Byte of ROM at an address, without the EEPROM line.
    #[must_use]
    pub fn peek(&self, address: u16) -> Option<u8> {
        let offset = usize::from(address.checked_sub(WINDOW_BASE)?);
        let bank = if address < BANK_WINDOW_BASE {
            0
        } else {
            usize::from(self.state.bank)
        };
        self.rom.get(bank * BANK_LEN + offset % BANK_LEN).copied()
    }
}

/// Whole banks in a banked image.
fn bank_count(rom: &[u8]) -> Result<usize, CartridgeError> {
    match rom.len() {
        0 => Err(CartridgeError::Empty),
        len if len % BANK_LEN != 0 => Err(CartridgeError::PartialBank { len }),
        len => Ok(len / BANK_LEN),
    }
}

/// Board of an image as a catalogue row names it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BoardChoice {
    pub kind: BoardKind,
    /// EEPROM fitted on the board. Only the Activision board has a place for
    /// one; the other boards ignore it.
    pub eeprom: Option<EepromPart>,
}

/// The unit in the cartridge slot.
#[derive(Clone, Debug, Default)]
pub enum Cartridge {
    /// Nothing inserted: the firmware finds no header.
    #[default]
    Empty,
    Standard(Standard),
    MegaCart(MegaCart),
    Activision(Activision),
}

impl Cartridge {
    /// Mount an image on the board a catalogue row names or, without a row,
    /// on the board its size and header position point to (note 7).
    ///
    /// # Errors
    ///
    /// Refuses an image that does not fit the named board, and one without a
    /// row that fits no board.
    pub fn from_image(
        rom: Arc<[u8]>,
        catalogue: Option<BoardChoice>,
    ) -> Result<Self, CartridgeError> {
        let choice = match catalogue {
            Some(choice) => choice,
            None => guess_board(&rom)?,
        };
        Ok(match choice.kind {
            BoardKind::Standard => Self::Standard(Standard::new(rom)?),
            BoardKind::MegaCart => Self::MegaCart(MegaCart::new(rom)?),
            BoardKind::Activision => Self::Activision(Activision::new(rom, choice.eeprom)?),
        })
    }

    /// Board in the slot, if any.
    #[must_use]
    pub const fn kind(&self) -> Option<BoardKind> {
        match self {
            Self::Empty => None,
            Self::Standard(_) => Some(BoardKind::Standard),
            Self::MegaCart(_) => Some(BoardKind::MegaCart),
            Self::Activision(_) => Some(BoardKind::Activision),
        }
    }

    /// Serial memory selected by the board profile, if fitted.
    #[must_use]
    pub const fn eeprom(&self) -> Option<EepromPart> {
        match self {
            Self::Activision(board) => board.eeprom(),
            _ => None,
        }
    }

    /// ROM image on the inserted board, for the launch identity.
    #[must_use]
    pub fn rom(&self) -> Option<&[u8]> {
        match self {
            Self::Empty => None,
            Self::Standard(board) => Some(&board.rom),
            Self::MegaCart(board) => Some(&board.rom),
            Self::Activision(board) => Some(&board.rom),
        }
    }

    /// Do one bus access in `$8000–FFFF`. A `None` read is not driven by the
    /// cartridge. `sda_in` is ignored by boards without an EEPROM.
    pub fn access(&mut self, address: u16, access: Access, sda_in: bool) -> Option<u8> {
        match self {
            Self::Empty => None,
            Self::Standard(board) => match access {
                Access::Read => board.read(address),
                Access::Write(_) => None,
            },
            Self::MegaCart(board) => board.access(address, access),
            Self::Activision(board) => board.access(address, access, sda_in),
        }
    }

    /// Byte a read would return, without side effects, for the debugger.
    #[must_use]
    pub fn peek(&self, address: u16) -> Option<u8> {
        match self {
            Self::Empty => None,
            Self::Standard(board) => board.read(address),
            Self::MegaCart(board) => board.peek(address),
            Self::Activision(board) => board.peek(address),
        }
    }

    /// Header the firmware will find at `$8000`.
    #[must_use]
    pub fn header(&self) -> Header {
        match (self.peek(WINDOW_BASE), self.peek(WINDOW_BASE + 1)) {
            (Some(first), Some(second)) => Header::classify(first, second),
            _ => Header::Absent,
        }
    }
}

/// The size rule of [`Cartridge::from_image`]. A banked image must also have
/// a header in the bank its board fixes at `$8000`: that is what tells these
/// boards from others of the same size.
fn guess_board(rom: &[u8]) -> Result<BoardChoice, CartridgeError> {
    let len = rom.len();
    if len == 0 {
        return Err(CartridgeError::Empty);
    }
    let header_at = |offset: usize| match rom.get(offset..offset + 2) {
        Some(&[first, second]) => Header::classify(first, second) != Header::Absent,
        _ => false,
    };
    let kind = if len <= STANDARD_MAX_LEN {
        BoardKind::Standard
    } else if len == ACTIVISION_BANKS * BANK_LEN && header_at(0) {
        BoardKind::Activision
    } else if len >= MEGACART_MIN_BANKS * BANK_LEN
        && len % BANK_LEN == 0
        && header_at(len - BANK_LEN)
    {
        BoardKind::MegaCart
    } else {
        return Err(CartridgeError::UnknownBoard { len });
    };
    Ok(BoardChoice { kind, eeprom: None })
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::{sync::Arc, vec::Vec};

    use super::*;

    /// An image whose every byte is the number of its 16 KiB bank.
    fn banked(banks: usize) -> Arc<[u8]> {
        let mut bytes = Vec::with_capacity(banks * BANK_LEN);
        for bank in 0..banks {
            bytes.extend(core::iter::repeat_n(u8::try_from(bank).unwrap(), BANK_LEN));
        }
        Arc::from(bytes)
    }

    #[test]
    fn standard_reads_its_rom_and_leaves_the_rest_undriven() {
        let mut bytes = Vec::from([0u8; SELECT_LEN]);
        bytes[0] = 0xaa;
        bytes[1] = 0x55;
        bytes[SELECT_LEN - 1] = 0x42;
        let board = Standard::new(Arc::from(bytes)).unwrap();
        assert_eq!(board.read(0x8000), Some(0xaa));
        assert_eq!(board.read(0x9fff), Some(0x42));
        assert_eq!(board.read(0xa000), None);
        assert_eq!(board.read(0x7fff), None);
        let cartridge = Cartridge::Standard(board);
        assert_eq!(cartridge.header(), Header::TitleScreen);
    }

    #[test]
    fn standard_refuses_empty_and_oversized_images() {
        assert_eq!(
            Standard::new(Arc::from(Vec::new())).unwrap_err(),
            CartridgeError::Empty
        );
        let len = STANDARD_MAX_LEN + 1;
        assert_eq!(
            Standard::new(Arc::from(
                core::iter::repeat_n(0u8, len).collect::<Vec<_>>()
            ))
            .unwrap_err(),
            CartridgeError::TooLargeForStandard { len }
        );
    }

    #[test]
    fn header_patterns() {
        assert_eq!(Header::classify(0xaa, 0x55), Header::TitleScreen);
        assert_eq!(Header::classify(0x55, 0xaa), Header::DirectStart);
        assert_eq!(Header::classify(0xff, 0xff), Header::Absent);
        assert_eq!(Cartridge::Empty.header(), Header::Absent);
    }

    #[test]
    fn megacart_fixes_the_last_bank_and_selects_by_low_address_bits() {
        let mut board = MegaCart::new(banked(16)).unwrap();
        assert_eq!(board.banks(), 16);
        assert_eq!(board.peek(0x8000), Some(15));
        assert_eq!(board.peek(0xbfff), Some(15));
        assert_eq!(board.peek(0xc000), Some(0));
        // The select happens before the read is answered.
        assert_eq!(board.access(0xffc5, Access::Read), Some(5));
        assert_eq!(board.state().bank(), 5);
        // The bank number is masked with the bank count.
        assert_eq!(board.access(0xfff3, Access::Read), Some(3));
        // A write to a hot address selects too and drives nothing.
        assert_eq!(board.access(0xffc9, Access::Write(0)), None);
        assert_eq!(board.peek(0xc000), Some(9));
        // The fixed window never moves.
        assert_eq!(board.peek(0x8000), Some(15));
        // An address below the hot range selects nothing.
        assert_eq!(board.access(0xffbf, Access::Read), Some(9));
        assert_eq!(board.state().bank(), 9);
    }

    #[test]
    fn megacart_refuses_other_bank_counts_and_foreign_state() {
        for banks in [1, 4, 12, 128] {
            assert_eq!(
                MegaCart::new(banked(banks)).unwrap_err(),
                CartridgeError::UnsupportedBankCount {
                    board: BoardKind::MegaCart,
                    banks
                }
            );
        }
        let mut board = MegaCart::new(banked(8)).unwrap();
        assert!(board.set_state(MegaCartState { bank: 7 }).is_ok());
        assert!(board.set_state(MegaCartState { bank: 8 }).is_err());
    }

    #[test]
    fn megacart_selects_every_bank_at_every_size() {
        for banks in [8usize, 16, 32, 64] {
            let mut cartridge = Cartridge::MegaCart(MegaCart::new(banked(banks)).unwrap());
            for address in MEGACART_HOT_BASE..=0xffff {
                let bank = u8::try_from(usize::from(address) % banks).unwrap();
                let read = cartridge.access(address, Access::Read, true);
                assert_eq!(read, Some(bank));
                assert_eq!(cartridge.peek(BANK_WINDOW_BASE), Some(bank));
                assert_eq!(
                    cartridge.peek(WINDOW_BASE),
                    Some(u8::try_from(banks - 1).unwrap())
                );
            }
        }
    }

    /// A blank image with a title-screen header at one offset.
    fn with_header(len: usize, offset: usize) -> Arc<[u8]> {
        let mut bytes = core::iter::repeat_n(0u8, len).collect::<Vec<_>>();
        bytes[offset..offset + 2].copy_from_slice(&HEADER_TITLE_SCREEN);
        Arc::from(bytes)
    }

    fn guessed(rom: Arc<[u8]>) -> Result<Option<BoardKind>, CartridgeError> {
        Cartridge::from_image(rom, None).map(|cartridge| cartridge.kind())
    }

    #[test]
    fn size_and_header_choose_the_board() {
        // A standard image needs no header: the firmware decides what to do.
        for len in [1, 0x2000, 0x3000, 0x6000, 0x8000] {
            let rom = Arc::from(core::iter::repeat_n(0u8, len).collect::<Vec<_>>());
            assert_eq!(guessed(rom), Ok(Some(BoardKind::Standard)));
        }
        assert_eq!(
            guessed(with_header(0x1_0000, 0)),
            Ok(Some(BoardKind::Activision))
        );
        for len in [0x2_0000, 0x4_0000, 0x8_0000, 0x10_0000] {
            let rom = with_header(len, len - BANK_LEN);
            assert_eq!(guessed(rom), Ok(Some(BoardKind::MegaCart)));
        }
    }

    #[test]
    fn unknown_images_are_refused() {
        assert_eq!(guessed(Arc::from(Vec::new())), Err(CartridgeError::Empty));
        // Between two sizes, header in the wrong bank, no header at all.
        for (len, offset) in [
            (0x8001, 0),
            (0xc000, 0),
            (0x1_0000, 0xc000),
            (0x2_0000, 0),
            (0x2_0001, 0x1_c000),
        ] {
            assert_eq!(
                guessed(with_header(len, offset)),
                Err(CartridgeError::UnknownBoard { len })
            );
        }
        // The size rule allows these; the board does not.
        let len = 12 * BANK_LEN;
        assert_eq!(
            guessed(with_header(len, len - BANK_LEN)),
            Err(CartridgeError::UnsupportedBankCount {
                board: BoardKind::MegaCart,
                banks: 12
            })
        );
    }

    #[test]
    fn a_catalogue_row_overrides_the_size_rule() {
        let choice = |kind, eeprom| Some(BoardChoice { kind, eeprom });
        // No header anywhere: only the row can name the board.
        let part = Some(EepromPart::C24c08);
        let mounted = Cartridge::from_image(banked(4), choice(BoardKind::Activision, part));
        let Ok(Cartridge::Activision(board)) = mounted else {
            panic!("the row names the Activision board");
        };
        assert_eq!(board.eeprom(), part);
        let mounted = Cartridge::from_image(banked(8), choice(BoardKind::MegaCart, None));
        assert_eq!(mounted.unwrap().kind(), Some(BoardKind::MegaCart));
        // A row never forces an image onto a board that cannot hold it.
        assert_eq!(
            Cartridge::from_image(banked(4), choice(BoardKind::Standard, None)).unwrap_err(),
            CartridgeError::TooLargeForStandard { len: 0x1_0000 }
        );
    }

    #[test]
    fn activision_fixes_bank_zero_and_selects_on_writes_only() {
        let mut board = Activision::new(banked(4), None).unwrap();
        assert_eq!(board.peek(0x8000), Some(0));
        assert_eq!(board.peek(0xc000), Some(0));
        assert_eq!(
            board.access(Activision::SELECT_BANK_2, Access::Read, true),
            Some(0)
        );
        assert_eq!(board.state().bank(), 0);
        assert_eq!(
            board.access(Activision::SELECT_BANK_2, Access::Write(0), true),
            None
        );
        assert_eq!(board.peek(0xc000), Some(2));
        assert_eq!(board.peek(0x8000), Some(0));
        let _ = board.access(Activision::SELECT_BANK_3, Access::Write(0), true);
        assert_eq!(board.state().bank(), 3);
        let _ = board.access(Activision::SELECT_BANK_1, Access::Write(0), true);
        assert_eq!(board.state().bank(), 1);
    }

    #[test]
    fn activision_eeprom_lines_and_read_bit() {
        let mut board = Activision::new(banked(4), Some(EepromPart::C24c08)).unwrap();
        assert_eq!(
            board.state().lines(),
            EepromLines {
                scl: true,
                sda: true
            }
        );
        let _ = board.access(Activision::SCL_LOW, Access::Write(0), true);
        let _ = board.access(Activision::SDA_LOW, Access::Write(0), true);
        assert_eq!(
            board.state().lines(),
            EepromLines {
                scl: false,
                sda: false
            }
        );
        // The board pulls the line low: the read bit is 0 whatever the part does.
        let _ = board.access(Activision::SELECT_BANK_3, Access::Write(0), true);
        assert_eq!(
            board.access(Activision::EEPROM_READ, Access::Read, true),
            Some(2)
        );
        let _ = board.access(Activision::SDA_HIGH, Access::Write(0), true);
        let _ = board.access(Activision::SCL_HIGH, Access::Write(0), true);
        assert_eq!(
            board.access(Activision::EEPROM_READ, Access::Read, true),
            Some(3)
        );
        // The part pulls the released line low.
        assert_eq!(
            board.access(Activision::EEPROM_READ, Access::Read, false),
            Some(2)
        );
        // Without a part the address is plain ROM.
        let mut plain = Activision::new(banked(4), None).unwrap();
        let _ = plain.access(Activision::SELECT_BANK_3, Access::Write(0), true);
        assert_eq!(
            plain.access(Activision::EEPROM_READ, Access::Read, false),
            Some(3)
        );
    }
}
