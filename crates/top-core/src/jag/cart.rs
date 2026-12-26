// SPDX-License-Identifier: MPL-2.0
//! Cartridge ROM1 and Jerry GPIO0/1 adapter. See [the cartridge and Microwire
//! specification](../../../top-cart/src/microwire.rs) for headers and pins.
//!
//! Retail media map relative to ROM1. The default profile repeats exact 1,
//! 2 and 4 MiB images by size and otherwise leaves the tail undriven. The
//! physical decode of trimmed images is open (U-2808). Profile exceptions
//! are keyed by normalized SHA-1 and require cited evidence (U-2874).
//! The documented Atari 128-byte PCB profile is the fallback. The board
//! documentation also lists 2 KiB parts, without binding them to dump hashes.
//! [Atari Jaguar Developer Reference, EEPROM types](https://asterick.github.io/jag-docs/architecture/cartridges.html#eeprom-types-game-saves).
//! The board samples DO in the joystick word and schedules busy completion
//! on the shared device deadline. The cartridge adapter never decides boot
//! acceptance. A reported red startup screen has a retail firmware diagnostic
//! (U-2807 covers the revision-specific signatures for automatic detection).
//!
//! A [Skunkboard](../../../top-cart/src/skunkboard.rs) takes the place of the
//! ordinary cartridge. It answers the whole window, takes writes, has a state
//! chunk of its own and keeps its flash as the cartridge's save image.
//!
//! A [GameDrive](../../../top-cart/src/gamedrive.rs) shows an image of up to
//! 16 MiB through its pages, beside an ordinary EEPROM (U-3777), and answers
//! in GPIO2. It hands out TopEmu's own GDBIOS block.

use alloc::{string::String, vec::Vec};
use sha1::{Digest, Sha1};
use top_cart::{
    gamedrive::{GameDrive, MEMORY_LEN, gdbios},
    host_files::{HostFileError, HostFileImage, MAX_INPUT_LINES, normalize_input_line},
    microwire::{Continuation, Eeprom, Part, Timing},
    skunkboard::{FLASH_LEN, Skunkboard},
};
use top_state::MemId;
use top_time::JagTimebase;

use super::{
    Jag, SaveImage, SaveKind,
    bus::Beat,
    device::Device,
    firmware::{Console, Image},
    machine::JagBootError,
};
use crate::System;

pub(super) const CHUNK: ([u8; 4], [u8; 4]) = (*b"JCRT", [6, 0, 0, 0]);
pub(super) const VERSION: u16 = 1;
pub(super) const EEPROM: MemId = MemId {
    path: CHUNK.1,
    key: 16,
};
pub(super) const SKUNKBOARD: ([u8; 4], [u8; 4]) = (*b"JSKB", [6, 1, 0, 0]);
pub(super) const SKUNKBOARD_VERSION: u16 = 3;
pub(super) const GAMEDRIVE: ([u8; 4], [u8; 4]) = (*b"JGDV", [6, 2, 0, 0]);
pub(super) const GAMEDRIVE_VERSION: u16 = 2;
/// Firmware and ASIC versions: the oldest firmware that programs accept.
const GAMEDRIVE_VERSIONS: [u16; 2] = [0x0111, 0x0100];

const MIB: usize = 0x10_0000;
const MAX_LEN: usize = 0x5f_ff00;
const MARKER: [u8; 4] = [4; 4];

/// Explicit retail load semantics. Both formats map the normalized bytes at
/// ROM1 (normally `$800000`) and boot through the selected console firmware.
/// Raw explicitly selects a retail ROM even if a filename's extension would
/// select another class in automatic development-media classification.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CartridgeFormat {
    #[default]
    Raw,
    J64,
}

/// The circuit around the cartridge's memory.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CartridgeBoard {
    #[default]
    Standard,
    /// Revision 2 or 3, with flash.
    Skunkboard,
    GameDrive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CartridgeProfile {
    pub rom_bytes: usize,
    pub eeprom: Option<Part>,
}

const DEFAULT_EEPROM: Part = Part::C46;

const PROFILES: [([u8; 20], CartridgeProfile); 0] = [];

fn profile(sha1: [u8; 20], rom_bytes: usize) -> CartridgeProfile {
    PROFILES
        .iter()
        .find_map(|(hash, profile)| (*hash == sha1).then_some(*profile))
        .unwrap_or(CartridgeProfile {
            rom_bytes,
            eeprom: Some(DEFAULT_EEPROM),
        })
}

/// Resolved retail cartridge. The container declaration is excluded from
/// media identity because both formats expose the same guest bytes.
#[derive(Clone)]
pub struct Cartridge {
    pub(super) image: Image,
    sha1: [u8; 20],
    profile: CartridgeProfile,
    board: CartridgeBoard,
    host: bool,
    host_files: Option<HostFileImage>,
    host_input: Vec<Vec<u8>>,
}

impl Cartridge {
    /// A Skunkboard of revision 2 or 3 with `flash` at the start of its flash
    /// and the rest blank. That is the board's 8 KiB firmware, or a dump of a
    /// board. Programs written later are save data and no part of this image.
    ///
    /// # Errors
    /// The image is empty or larger than the flash.
    pub fn skunkboard(flash: &[u8]) -> Result<Self, JagBootError> {
        if flash.is_empty() || flash.len() > FLASH_LEN {
            return Err(JagBootError::CartridgeLength(flash.len()));
        }
        Ok(Self {
            image: Image::new(flash),
            sha1: Sha1::digest(flash).into(),
            // No ordinary cartridge is this large, so the length also keeps
            // the machine identities apart.
            profile: CartridgeProfile {
                rom_bytes: FLASH_LEN,
                eeprom: None,
            },
            board: CartridgeBoard::Skunkboard,
            host: false,
            host_files: None,
            host_input: Vec::new(),
        })
    }

    /// Connect a computer that shows a Skunkboard program's text. The program
    /// can tell, so this is another machine. Other boards ignore it.
    #[must_use]
    pub fn with_host_console(mut self) -> Self {
        self.host = self.board == CartridgeBoard::Skunkboard;
        self
    }

    /// Attach a deterministic virtual host file store to a Skunkboard or
    /// GameDrive cartridge. On Skunkboard this also enables the host console.
    /// Ordinary cartridges ignore it.
    #[must_use]
    pub fn with_host_files(mut self, files: HostFileImage) -> Self {
        match self.board {
            CartridgeBoard::Skunkboard => {
                self.host = true;
                self.host_files = Some(files);
            }
            CartridgeBoard::GameDrive => {
                self.host_files = Some(files);
            }
            CartridgeBoard::Standard => {}
        }
        self
    }

    /// Preload Skunkboard typed-input lines for deterministic replay. Implies
    /// an attached host console and virtual store on Skunkboard; other boards
    /// ignore the lines after validation.
    ///
    /// # Errors
    /// Rejects more than [`MAX_INPUT_LINES`] lines or lines containing NUL,
    /// CR, LF, or exceeding the Skunkboard line limit.
    pub fn with_host_input<S: AsRef<[u8]>>(mut self, lines: &[S]) -> Result<Self, HostFileError> {
        if lines.len() > MAX_INPUT_LINES {
            return Err(HostFileError::TooManyInputLines);
        }
        let mut normalized = Vec::with_capacity(lines.len());
        for line in lines {
            normalized
                .push(normalize_input_line(line.as_ref()).ok_or(HostFileError::InvalidInputLine)?);
        }
        if self.board == CartridgeBoard::Skunkboard {
            self.host = true;
            if self.host_files.is_none() {
                self.host_files = Some(HostFileImage::empty());
            }
            self.host_input = normalized;
        }
        Ok(self)
    }

    #[must_use]
    pub const fn has_host_console(&self) -> bool {
        self.host
    }

    #[must_use]
    pub const fn has_host_files(&self) -> bool {
        self.host_files.is_some()
    }

    pub(super) fn host_files(&self) -> Option<&HostFileImage> {
        self.host_files.as_ref()
    }

    pub(super) fn host_input(&self) -> &[Vec<u8>] {
        &self.host_input
    }

    /// A GameDrive with this image loaded, without a memory card. A copier
    /// header is removed as for an ordinary cartridge.
    ///
    /// # Errors
    /// The image is empty or larger than the board's memory.
    pub fn gamedrive(bytes: &[u8]) -> Result<Self, JagBootError> {
        let bytes = Self::normalized_bytes(bytes);
        if bytes.is_empty() || bytes.len() > MEMORY_LEN {
            return Err(JagBootError::CartridgeLength(bytes.len()));
        }
        let sha1 = Sha1::digest(bytes).into();
        Ok(Self {
            image: Image::new(bytes),
            sha1,
            // As for the Skunkboard, the length keeps the identities apart.
            profile: profile(sha1, MEMORY_LEN),
            board: CartridgeBoard::GameDrive,
            host: false,
            host_files: None,
            host_input: Vec::new(),
        })
    }

    #[must_use]
    pub const fn board(&self) -> CartridgeBoard {
        self.board
    }

    /// Bytes exposed on ROM1 after removing a recognized copier header.
    #[must_use]
    pub fn normalized_bytes(bytes: &[u8]) -> &[u8] {
        if bytes.len() % MIB != 0 && bytes.get(0x600..0x604) == Some(&MARKER) {
            let payload = &bytes[512..];
            if payload.len() % MIB == 0
                || (payload.len() < MIB && bytes.get(0x400..0x404) != Some(&MARKER))
            {
                return payload;
            }
        }
        bytes
    }

    /// Resolve a declared retail image, removing a recognized copier header.
    ///
    /// # Errors
    /// The normalized image is empty or larger than the unbanked window.
    pub fn parse(bytes: &[u8], format: CartridgeFormat) -> Result<Self, JagBootError> {
        let bytes = match format {
            CartridgeFormat::Raw | CartridgeFormat::J64 => Self::normalized_bytes(bytes),
        };
        if bytes.is_empty() || bytes.len() > MAX_LEN {
            return Err(JagBootError::CartridgeLength(bytes.len()));
        }
        let sha1: [u8; 20] = Sha1::digest(bytes).into();
        Ok(Self {
            image: Image::new(bytes),
            sha1,
            profile: profile(sha1, bytes.len()),
            board: CartridgeBoard::Standard,
            host: false,
            host_files: None,
            host_input: Vec::new(),
        })
    }

    /// Fit an upload `offset` bytes into the window, with `$FF` below it. The
    /// profile table is keyed by the uploaded bytes, because the filler is not
    /// part of any dump. The caller has checked the range.
    pub(super) fn fitted(offset: usize, upload: &[u8]) -> Self {
        let mut bytes = alloc::vec![0xff; offset];
        bytes.extend_from_slice(upload);
        let sha1 = Sha1::digest(&bytes).into();
        Self {
            profile: profile(Sha1::digest(upload).into(), bytes.len()),
            image: Image::new(&bytes),
            sha1,
            board: CartridgeBoard::Standard,
            host: false,
            host_files: None,
            host_input: Vec::new(),
        }
    }

    /// The ROM1 payload after copier header normalization.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.image.bytes
    }

    #[must_use]
    pub const fn sha1(&self) -> [u8; 20] {
        self.sha1
    }

    #[must_use]
    pub const fn profile(&self) -> CartridgeProfile {
        self.profile
    }

    #[must_use]
    pub fn entry(&self) -> Option<u32> {
        let bytes = self.image.bytes.get(0x404..0x408)?;
        Some(u32::from_be_bytes(bytes.try_into().ok()?))
    }
}

impl System<Jag> {
    /// Explain an observed red screen following the logo in a retail
    /// cartridge boot. The caller supplies the observation because that
    /// symptom alone cannot identify a firmware branch or damaged byte.
    #[must_use]
    pub fn jag_red_boot_screen_diagnostic(&self) -> Option<&'static str> {
        let machine = &self.machine.sys;
        (machine.board.cart.cartridge.is_some()
            && matches!(machine.params.console, Console::SeriesK | Console::ModelM))
        .then_some("The Jaguar boot ROM may have rejected the cartridge startup block. A recognized ROM or J64 file can still fail the console's cartridge check.")
    }

    /// Export a deterministically sorted snapshot of the development
    /// cartridge's virtual host file store, if one is attached.
    #[must_use]
    pub fn jag_host_files(&self) -> Option<Vec<(String, Vec<u8>)>> {
        let cart = &self.machine.sys.board.cart;
        cart.skunkboard
            .as_ref()
            .and_then(Skunkboard::export_files)
            .or_else(|| cart.gamedrive.as_ref().and_then(GameDrive::export_files))
    }

    /// Monotonic counter incremented on every guest mutation of the virtual
    /// host file store, or `None` when no store is attached.
    #[must_use]
    pub fn jag_host_files_generation(&self) -> Option<u64> {
        let cart = &self.machine.sys.board.cart;
        cart.skunkboard
            .as_ref()
            .filter(|board| board.state().host_files_attached())
            .map(|board| board.state().file_generation())
            .or_else(|| {
                cart.gamedrive
                    .as_ref()
                    .filter(|board| board.state().host_files_attached())
                    .map(|board| board.state().file_generation())
            })
    }

    /// Remaining capacity of a fitted Skunkboard input queue.
    #[must_use]
    pub fn jag_skunkboard_input_space(&self) -> Option<usize> {
        self.machine
            .sys
            .board
            .cart
            .skunkboard
            .as_ref()?
            .input_space()
    }

    /// Queue a typed input line for an attached Skunkboard host console.
    ///
    /// # Errors
    /// Returns [`HostFileError::NotAttached`] when no Skunkboard with an
    /// attached host store is present, or validates line bounds and capacity.
    pub fn jag_skunkboard_queue_input(&mut self, line: &[u8]) -> Result<(), HostFileError> {
        let Some(board) = self.machine.sys.board.cart.skunkboard.as_mut() else {
            return Err(HostFileError::NotAttached);
        };
        board.queue_input_line(line)
    }

    /// Whether a development cartridge host console or virtual file store is
    /// attached to this machine.
    #[must_use]
    pub const fn jag_uses_dev_host(&self) -> bool {
        self.machine.sys.params.uses_dev_host()
    }
}

pub(super) struct Cart {
    cartridge: Option<Cartridge>,
    pub eeprom: Option<Eeprom>,
    pub skunkboard: Option<Skunkboard>,
    pub gamedrive: Option<GameDrive>,
}

impl Cart {
    pub fn new(cartridge: Option<Cartridge>, grid: JagTimebase, has_memory_track: bool) -> Self {
        let eeprom = cartridge
            .as_ref()
            .filter(|_| !has_memory_track)
            .and_then(|cart| cart.profile.eeprom)
            .map(|part| {
                Eeprom::new(
                    part,
                    Timing::from_ticks_per_second(grid.ticks_per_second()),
                    EEPROM,
                )
            });
        let block = |path, key| MemId { path, key };
        let fitted = |board| cartridge.as_ref().filter(|cart| cart.board == board);
        let skunkboard = fitted(CartridgeBoard::Skunkboard).and_then(|cart| {
            let mut board = Skunkboard::new(
                &cart.image.bytes,
                grid.ticks_per_second(),
                block(SKUNKBOARD.1, 16),
                block(SKUNKBOARD.1, 17),
            )?;
            if let Some(files) = cart.host_files() {
                board.attach_host_files(block(SKUNKBOARD.1, 18), files);
                for line in cart.host_input() {
                    let queued = board.queue_input_line(line);
                    debug_assert!(queued.is_ok());
                }
            } else if cart.host {
                board.attach_host();
            }
            Some(board)
        });
        let gamedrive = fitted(CartridgeBoard::GameDrive).and_then(|cart| {
            let mut board = GameDrive::new(
                &cart.image.bytes,
                &gdbios::block(),
                GAMEDRIVE_VERSIONS,
                grid.ticks_per_second(),
                block(GAMEDRIVE.1, 16),
            )?;
            if let Some(files) = cart.host_files() {
                board.attach_host_files(block(GAMEDRIVE.1, 17), files);
            }
            Some(board)
        });
        Self {
            cartridge,
            eeprom,
            skunkboard,
            gamedrive,
        }
    }

    /// Hand over the text a program sent to the connected computer.
    pub fn publish_text(&mut self, sink: &mut impl top_bus::av::FrameSink) {
        let sent = [
            self.skunkboard.as_mut().map(Skunkboard::take_text),
            self.gamedrive.as_mut().map(GameDrive::take_text),
        ];
        for (at, byte) in sent.into_iter().flatten().flatten() {
            sink.debug_log(at, None, &[byte]);
        }
    }

    /// Whether the window is plain ROM: a read has no effect and its bytes
    /// never change.
    pub const fn is_rom(&self) -> bool {
        self.skunkboard.is_none() && self.gamedrive.is_none()
    }

    /// One bus beat. The Skunkboard takes it as 16-bit accesses: a byte read
    /// reads its whole word, and only whole words are written (U-3765).
    /// A 32-bit cartridge setting, which its firmware never selects, also gets
    /// successive words.
    pub fn access(&mut self, beat: Beat, base: u32, write: bool, at: u64) -> u64 {
        let Some(board) = &mut self.skunkboard else {
            if !write {
                return self.read(beat, base);
            }
            if let Some(board) = &mut self.gamedrive {
                let start = beat.addr.wrapping_sub(base);
                for (lane, offset) in (0..beat.len).zip(start..) {
                    if beat.byte_enable & (0x80 >> lane) != 0 {
                        board.write(offset, beat.data[usize::from(lane)]);
                    }
                }
            }
            return 0;
        };
        let start = beat.addr.wrapping_sub(base);
        let end = start + u32::from(beat.len);
        let mut value = 0;
        for word in (start & !1..end).step_by(2) {
            if write {
                if word < start || word + 2 > end {
                    continue;
                }
                let lane = (word - start) as usize;
                if (beat.byte_enable << lane) & 0xc0 == 0xc0 {
                    let data = [beat.data[lane], beat.data[lane + 1]];
                    board.write(word, u16::from_be_bytes(data), at);
                }
            } else {
                for (byte, lane) in board.read(word, at).to_be_bytes().into_iter().zip(word..) {
                    if (start..end).contains(&lane) {
                        value = (value << 8) | u64::from(byte);
                    }
                }
            }
        }
        value
    }

    pub fn continuation(&self) -> Continuation {
        self.eeprom
            .as_ref()
            .map_or_else(Continuation::default, Eeprom::continuation)
    }

    pub fn data_out(&self) -> bool {
        self.eeprom.as_ref().is_none_or(Eeprom::data_out)
    }

    /// What a read returns, without its effects.
    pub fn read(&self, beat: Beat, base: u32) -> u64 {
        if let Some(board) = &self.skunkboard {
            let start = beat.addr.wrapping_sub(base);
            return (start..start + u32::from(beat.len)).fold(0, |value, at| {
                let word = board.peek(at & !1).to_be_bytes();
                (value << 8) | u64::from(word[(at & 1) as usize])
            });
        }
        if let Some(board) = &self.gamedrive {
            let start = beat.addr.wrapping_sub(base);
            return (start..start + u32::from(beat.len))
                .fold(0, |value, at| (value << 8) | u64::from(board.read(at)));
        }
        let Some(cart) = &self.cartridge else {
            return super::board::read_image(None, beat, base);
        };
        let size = cart.profile.rom_bytes;
        if !matches!(size, MIB | 0x20_0000 | 0x40_0000) {
            return super::board::read_image(Some(&cart.image), beat, base);
        }
        let offset = beat.addr.wrapping_sub(base) as usize;
        (0..usize::from(beat.len)).fold(0, |value, i| {
            let index = (offset + i) & (size - 1);
            (value << 8) | u64::from(cart.image.bytes.get(index).copied().unwrap_or(0xff))
        })
    }
}

impl Device for Cart {
    fn reset(&mut self) {
        if let Some(eeprom) = &mut self.eeprom {
            eeprom.select();
        }
        // The Skunkboard's logic does not see the console's reset. What the
        // GameDrive does is not known, and it keeps its state too (U-3772).
    }

    fn save_image(&self, kind: SaveKind) -> Option<SaveImage<'_>> {
        if let Some(board) = self
            .skunkboard
            .as_ref()
            .filter(|_| kind == SaveKind::Cartridge)
        {
            return Some(SaveImage {
                generation: board.state().generation,
                bytes: board.flash.bytes(),
            });
        }
        let eeprom = self
            .eeprom
            .as_ref()
            .filter(|_| kind == SaveKind::Cartridge)?;
        Some(SaveImage {
            generation: eeprom.continuation().generation,
            bytes: eeprom.memory.bytes(),
        })
    }

    fn seed_save(&mut self, kind: SaveKind, bytes: &[u8]) -> bool {
        let memory = match (&mut self.eeprom, &mut self.skunkboard) {
            (_, Some(board)) => &mut board.flash,
            (Some(eeprom), None) => &mut eeprom.memory,
            (None, None) => return false,
        };
        kind == SaveKind::Cartridge && bytes.len() == memory.len() && memory.write(0, bytes)
    }

    fn mmio(&mut self, beat: Beat, write: bool, at: u64) -> Option<u64> {
        let (data, mask) = beat.word();
        if let Some(board) = &mut self.gamedrive
            && (0xf1_6000..0xf1_7000).contains(&beat.addr)
        {
            let address = beat.addr & !1;
            if !write {
                let word = board.read_register(address, at)?;
                return Some(beat.select_word(word));
            }
            // Every register uses its low byte (U-3773).
            if mask & 1 != 0 {
                board.write_register(address, data, at);
            }
            return None;
        }
        let eeprom = self.eeprom.as_mut()?;
        if mask & 1 != 0 {
            match beat.addr & 0x00ff_fffe {
                0xf1_4800 => eeprom.clock(write && data & 1 != 0, at),
                0xf1_5000 => eeprom.select(),
                _ => {}
            }
        }
        None
    }

    fn deadline(&self) -> Option<u64> {
        [
            self.eeprom.as_ref().and_then(Eeprom::deadline),
            self.skunkboard.as_ref().and_then(Skunkboard::deadline),
            self.gamedrive.as_ref().and_then(GameDrive::deadline),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    fn host_cut(&mut self, at: u64) {
        if let Some(eeprom) = &mut self.eeprom {
            eeprom.advance(at);
        }
        if let Some(board) = &mut self.skunkboard {
            board.advance(at);
        }
        if let Some(board) = &mut self.gamedrive {
            board.advance(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    #[test]
    fn normalized_container_identity_and_admission() {
        let mut wrapped = vec![0; MIB + 512];
        wrapped[0x600..0x604].copy_from_slice(&MARKER);
        wrapped[0x604..0x608].copy_from_slice(&0x80_2000_u32.to_be_bytes());
        let raw = Cartridge::parse(&wrapped[512..], CartridgeFormat::Raw).unwrap();
        let j64 = Cartridge::parse(&wrapped, CartridgeFormat::J64).unwrap();
        assert_eq!(raw.sha1(), j64.sha1());
        assert_eq!(raw.image.medium.hash, j64.image.medium.hash);
        assert_eq!(j64.entry(), Some(0x80_2000));
        assert_eq!(
            j64.profile(),
            CartridgeProfile {
                rom_bytes: MIB,
                eeprom: Some(Part::C46)
            }
        );

        wrapped.resize(0x900, 0);
        wrapped[0x400..0x404].copy_from_slice(&MARKER);
        assert_eq!(Cartridge::normalized_bytes(&wrapped).len(), 0x900); // ambiguous, retain both markers
        wrapped[0x400] = 0;
        assert_eq!(Cartridge::normalized_bytes(&wrapped).len(), 0x700);

        assert!(Cartridge::parse(&[], CartridgeFormat::J64).is_err());
        let oversize = vec![0xff; MAX_LEN + 1];
        assert!(Cartridge::parse(&oversize[..MAX_LEN], CartridgeFormat::J64).is_ok());
        assert!(Cartridge::parse(&oversize, CartridgeFormat::Raw).is_err());

        assert!(Cartridge::skunkboard(&[]).is_err());
        assert!(Cartridge::skunkboard(&vec![0; FLASH_LEN + 1]).is_err());
        let board = Cartridge::skunkboard(&[0; 0x2000]).unwrap();
        assert_eq!(board.board(), CartridgeBoard::Skunkboard);
        assert_eq!(raw.board(), CartridgeBoard::Standard);

        assert!(Cartridge::gamedrive(&[]).is_err());
        assert!(Cartridge::gamedrive(&vec![0; MEMORY_LEN + 1]).is_err());
        let drive = Cartridge::gamedrive(&oversize).unwrap();
        assert_eq!(drive.board(), CartridgeBoard::GameDrive);
        assert_eq!(drive.profile().eeprom, Some(Part::C46));
        assert_eq!(board.profile().eeprom, None);
    }
}
