// SPDX-License-Identifier: MPL-2.0
//! Sonic & Knuckles lock-on cartridge as a unit of its own, with the
//! cartridge on top as a second unit (ADR-0041 §2.2.1).
//!
//! # Used in
//!
//! Mega Drive / Genesis. The unit sits in the console slot and has a
//! cartridge edge of its own. The board has two ROM chips: the 2 MiB base
//! and the 256 KiB patch. Their hashes are rows of the board table
//! (`docs/specs/md/board-profiles.csv`, data file).
//!
//! # Register / port map
//!
//!```text
//! CPU window | `$A130F1` D0 | Answered by
//! `$000000–$1FFFFF` | any | Base chip
//! `$200000–$2FFFFF` | any | Cartridge on top, address unchanged
//! `$300000–$3FFFFF` | 0 | Cartridge on top, address unchanged
//! `$300000–$3FFFFF` | 1 | Patch chip, repeated four times
//! `$A13000–$A130FF` writes | — | Both units, so each keeps its own latch
//!```
//!
//! Sources: \[1\], \[2\], \[3\]. The lock-on row of the board table in
//! `crate::mapper` has the full description.
//!
//! # Behaviour and quirks
//!
//! 1. The cartridge on top sees its own addresses. A 2 MiB cartridge does not
//!    decode A21, so the window shows its ROM from the start. A larger one
//!    shows its upper half. Its save device, gate and write protection are its
//!    own.
//! 2. The common dump of this cartridge is the base chip alone. The unit then
//!    has no patch chip and nothing answers in the patch window: [U-0761].
//!    The game by itself never reads that chip. Whether the chip is fitted is
//!    part of the board identity.
//! 3. The upper cartridge must be a linear board without J-Cart pads, flash
//!    storage or an attached device. Other boards are refused.
//!
//! # Known unknowns
//!
//! [U-0761], what an absent patch chip leaves on the bus. [U-0164], what an
//! empty edge leaves on the bus.
//!
//! # References
//!
//! 1. Sega mapper and lock-on implementation | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/md_cart.c:1223–1329, 2287–2314 | `single-source`
//! 2. Header-derived lane ranges and save evidence, lock-on metadata | ref: jgenesis@c00da91:backend/genesis-components/src/cartridge/external.rs:12–112; ref: jgenesis@c00da91:backend/genesis-components/src/cartridge.rs:72–124 | `single-source`
//! 3. Lock-on decode and patch overlay | [Plutiedev, Sonic & Knuckles Lock-on](https://plutiedev.com/lockon); [sanni cartridge reader, MD support](https://github.com/sanni/cartreader/blob/master/Cart_Reader/MD.ino), lock-on path | `single-source` for full physical forwarding; independent agreement on patch window
//!
//! [U-0164]: ../../../docs/unknowns/U-0164-md-lockon-residue-jcart-lanes.md
//! [U-0761]: ../../../docs/unknowns/U-0761-lock-on-absent-patch-chip.md

use super::{Board, CartError, Cartridge, Image, Mapper, XBAND_GAME_PATH};

/// Capacity of the base chip.
const BASE: usize = 0x20_0000;
/// Capacity of the patch chip.
const PATCH: usize = 0x4_0000;
/// Selects the patch chip in the upper half of the top cartridge's window.
const PATCH_SELECT: u8 = 1;

/// One ROM chip of the board, as the board table names it.
#[cfg(feature = "board-exceptions")]
pub(super) struct Chip {
    pub(super) sha1: [u8; 20],
    pub(super) bytes: usize,
}

#[cfg(feature = "board-exceptions")]
impl Chip {
    fn is(&self, bytes: &[u8]) -> bool {
        use sha1::{Digest, Sha1};
        bytes.len() == self.bytes && <[u8; 20]>::from(Sha1::digest(bytes)) == self.sha1
    }
}

/// The two chips of the board.
#[cfg(feature = "board-exceptions")]
pub(super) struct Chips {
    pub(super) base: Chip,
    pub(super) patch: Chip,
}

/// Where an address in the cartridge aperture leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Window {
    Base,
    Top,
    Patch,
}

const fn window(control: u8, addr: u32) -> Window {
    match addr {
        0..0x20_0000 => Window::Base,
        0x30_0000..0x40_0000 if control & PATCH_SELECT != 0 => Window::Patch,
        _ => Window::Top,
    }
}

/// Whether the cartridge on top answers at `addr`.
pub(super) const fn shows_top(control: u8, addr: u32) -> bool {
    addr >= 0x20_0000 && addr < super::APERTURE && matches!(window(control, addr), Window::Top)
}

/// Offset in the unit's image, or `None` where neither of its chips answers.
pub(super) const fn rom_index(patch: bool, control: u8, addr: u32) -> Option<u32> {
    match window(control, addr) {
        Window::Base => Some(addr),
        Window::Patch if patch => Some(0x20_0000 | (addr & 0x3_ffff)),
        Window::Patch | Window::Top => None,
    }
}

/// ROM chips of a lock-on unit.
///
/// The image holds the base chip followed by the patch chip when it is fitted,
/// so one file and two files with the same chips are the same unit.
pub struct LockOnMedia {
    image: Image,
    patch: bool,
}

impl LockOnMedia {
    /// Mount the base chip alone, one file with both chips in order, or one
    /// file for each chip.
    ///
    /// This checks sizes only. As with an explicit board, the caller states
    /// that the bytes belong to this unit.
    ///
    /// # Errors
    /// Refuses any other combination of sizes.
    pub fn new(base: Image, patch: Option<Image>) -> Result<Self, CartError> {
        let mut rom = base.into_bytes();
        if let Some(patch) = patch {
            if rom.len() != BASE || patch.bytes().len() != PATCH {
                return Err(CartError::Board);
            }
            rom.extend_from_slice(patch.bytes());
        }
        let patch = rom.len() == BASE + PATCH;
        if !patch && rom.len() != BASE {
            return Err(CartError::Board);
        }
        Ok(Self {
            image: Image::from_raw(rom.into_boxed_slice()),
            patch,
        })
    }

    /// Separate a combined dump into this unit and the cartridge on top.
    ///
    /// The base chip opens a combined dump. The patch chip closes it, unless
    /// the dump leaves that chip out. The bytes between them are the upper
    /// cartridge, to be identified as if it were loaded by itself. Both chips
    /// are known by hash, never by size. `None` means that the image is not a
    /// combined dump.
    #[cfg(feature = "board-exceptions")]
    #[must_use]
    pub fn split(image: &Image) -> Option<(Self, Image)> {
        Self::split_with(&crate::profiles::LOCK_ON, image)
    }

    #[cfg(feature = "board-exceptions")]
    fn split_with(chips: &Chips, image: &Image) -> Option<(Self, Image)> {
        let (base, rest) = image.bytes().split_at_checked(chips.base.bytes)?;
        if rest.is_empty() || !chips.base.is(base) {
            return None;
        }
        let (top, patch) = rest
            .len()
            .checked_sub(chips.patch.bytes)
            .map(|end| rest.split_at(end))
            .filter(|(_, last)| chips.patch.is(last))
            .unwrap_or((rest, &[]));
        if top.is_empty() {
            return None;
        }
        let unit = Self {
            image: Image::from_raw([base, patch].concat().into_boxed_slice()),
            patch: !patch.is_empty(),
        };
        Some((unit, Image::from_raw(top.into())))
    }

    /// The board that these chips populate.
    #[must_use]
    pub const fn board(&self, ticks_per_ms: u32) -> Board {
        Board {
            mapper: Mapper::LockOnUnit { patch: self.patch },
            ..Board::linear(ticks_per_ms)
        }
    }

    /// The chips in board order.
    #[must_use]
    pub fn into_image(self) -> Image {
        self.image
    }
}

impl Board {
    /// SHA-1 of a ROM chip that this board has a place for and that the loaded
    /// media leave out.
    #[must_use]
    pub const fn missing_chip(self) -> Option<[u8; 20]> {
        match self.mapper {
            #[cfg(feature = "board-exceptions")]
            Mapper::LockOnUnit { patch: false } => Some(crate::profiles::LOCK_ON.patch.sha1),
            _ => None,
        }
    }

    /// Whether this board can be fitted on top of the lock-on unit.
    #[must_use]
    pub fn supports_lock_on(self, image: &Image) -> bool {
        // The same plain boards that the XBAND edge accepts.
        self.supports_xband_game(image)
    }
}

impl Cartridge {
    /// Mount the lock-on unit with a separately resolved cartridge on top.
    /// An empty edge needs no constructor of its own: use [`Self::new`].
    ///
    /// # Errors
    /// Refuses incompatible boards or invalid cartridge images.
    pub fn new_lock_on(
        image: Image,
        board: Board,
        top: Image,
        mut top_board: Board,
        path: [u8; 4],
    ) -> Result<Self, CartError> {
        if !matches!(board.mapper, Mapper::LockOnUnit { .. }) || !top_board.supports_lock_on(&top) {
            return Err(CartError::Board);
        }
        // The upper cartridge is read above its own size, so its undecoded
        // address lines matter here.
        let lines = u32::try_from(top.bytes().len().next_power_of_two() - 1)
            .map_err(|_| CartError::Board)?;
        top_board.rom_mask &= lines;
        let top = Self::new(top, top_board, XBAND_GAME_PATH)?;
        let mut unit = Self::new(image, board, path)?;
        unit.plug(top)?;
        Ok(unit)
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    fn raw(bytes: &[u8]) -> Image {
        Image::from_raw(bytes.into())
    }

    #[test]
    fn the_patch_window_has_its_own_index_and_never_falls_through() {
        for control in 0..4 {
            assert_eq!(rom_index(false, control, 0x1f_ffff), Some(0x1f_ffff));
            assert!(!shows_top(control, 0x1f_ffff));
            assert!(shows_top(control, 0x20_0000));
            assert!(shows_top(control, 0x2f_ffff));
            let patch = control & 1 != 0;
            assert_eq!(shows_top(control, 0x30_0000), !patch);
            assert_eq!(
                rom_index(true, control, 0x3c_0005),
                patch.then_some(0x20_0005)
            );
            assert_eq!(rom_index(false, control, 0x3c_0005), None);
            assert!(!shows_top(control, super::super::APERTURE));
        }
    }

    #[test]
    fn separate_and_joined_chips_are_the_same_media() {
        let (base, patch) = (vec![1; BASE], vec![2; PATCH]);
        let joined = LockOnMedia::new(raw(&[&base[..], &patch].concat()), None).unwrap();
        let separate = LockOnMedia::new(raw(&base), Some(raw(&patch))).unwrap();
        assert_eq!(joined.board(1000), separate.board(1000));
        assert_eq!(joined.into_image().bytes(), separate.into_image().bytes());

        let alone = LockOnMedia::new(raw(&base), None).unwrap();
        assert_eq!(
            alone.board(1000).mapper,
            Mapper::LockOnUnit { patch: false }
        );
        for (base, patch) in [
            (&base[1..], None),
            (&base[1..], Some(&patch[..])),
            (&base[..], Some(&patch[1..])),
        ] {
            assert_eq!(
                LockOnMedia::new(raw(base), patch.map(raw)).err(),
                Some(CartError::Board)
            );
        }
    }

    #[cfg(feature = "board-exceptions")]
    #[test]
    fn a_combined_dump_is_known_by_hash_and_not_by_size() {
        use sha1::{Digest, Sha1};

        // Small chips with their own hashes; no dump is needed.
        let (base, top, patch) = ([1_u8; 64], [2_u8; 48], [3_u8; 16]);
        let chip = |bytes: &[u8]| Chip {
            sha1: Sha1::digest(bytes).into(),
            bytes: bytes.len(),
        };
        let chips = Chips {
            base: chip(&base),
            patch: chip(&patch),
        };
        let split = |parts: &[&[u8]]| {
            LockOnMedia::split_with(&chips, &raw(&parts.concat()))
                .map(|(unit, top)| (unit.patch, unit.image.into_bytes(), top.into_bytes()))
        };
        assert_eq!(
            split(&[&base, &top, &patch]),
            Some((true, [&base[..], &patch].concat(), top.to_vec()))
        );
        assert_eq!(
            split(&[&base, &top]),
            Some((false, base.to_vec(), top.to_vec()))
        );
        // The same sizes without the patch chip leave every byte to the top.
        assert_eq!(
            split(&[&base, &top, &[4; 16]]),
            Some((false, base.to_vec(), [&top[..], &[4; 16]].concat()))
        );
        // Shorter than the patch chip.
        assert_eq!(
            split(&[&base, &[5; 8]]),
            Some((false, base.to_vec(), vec![5; 8]))
        );
        let refused: [&[&[u8]]; 4] = [
            &[&base],
            &[&base, &patch],
            &[&[9; 64], &top, &patch],
            &[&top],
        ];
        for parts in refused {
            assert_eq!(split(parts), None);
        }
    }

    #[cfg(feature = "board-exceptions")]
    #[test]
    fn the_board_table_names_both_chips() {
        let chips = &crate::profiles::LOCK_ON;
        assert_eq!((chips.base.bytes, chips.patch.bytes), (BASE, PATCH));
        let board = |patch| Board {
            mapper: Mapper::LockOnUnit { patch },
            ..Board::linear(1000)
        };
        assert_eq!(board(false).missing_chip(), Some(chips.patch.sha1));
        assert_eq!(board(true).missing_chip(), None);
        assert_eq!(Board::linear(1000).missing_chip(), None);
    }
}
