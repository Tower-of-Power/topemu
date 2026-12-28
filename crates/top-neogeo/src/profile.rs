// SPDX-License-Identifier: MPL-2.0
//! Board profile and firmware images of one cartridge console (ADR-0021).
//!
//! The AES and the MVS are two profiles of one composition. Each has its own
//! clock grid and its own firmware role set. A profile never reads another
//! board's grid: every tick count that a chip takes comes from [`Board::grid`].

use crate::variant::TvStandard;
use alloc::boxed::Box;
use top_lspc::BoardGrid;
use top_opnb::YmClock;
use top_state::pod_enum;
use top_time::{DomainId, NeoGeoTimebase};

/// Bytes of the 68000 BIOS window that the board maps (S-NG-SYS quirk 17).
pub const BIOS_WINDOW_BYTES: usize = 0x2_0000;
/// Bytes of the L0 zoom ROM.
pub const ZOOM_BYTES: usize = 0x1_0000;

/// The two board profiles. The discriminants are the family-local board IDs of
/// ADR-0021: 0 AES and 1 MVS.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Board {
    /// The home console (documented 24,167,829 Hz crystal, no cabinet).
    Aes = 0,
    /// The arcade board (24 MHz master clock, cabinet inputs).
    #[default]
    Mvs = 1,
}

pod_enum!(Board: u8 { Aes = 0, Mvs = 1 });

impl Board {
    /// The time grid of this board.
    #[must_use]
    pub const fn grid(self) -> NeoGeoTimebase {
        match self {
            Self::Aes => NeoGeoTimebase::AES,
            Self::Mvs => NeoGeoTimebase::MVS,
        }
    }

    /// The domain tag of this board's times.
    #[must_use]
    pub const fn domain(self) -> DomainId {
        self.grid().domain()
    }

    /// The board input of the LSPC: this grid's ticks per master clock.
    #[must_use]
    pub const fn lspc_grid(self) -> BoardGrid {
        BoardGrid::new(self.domain(), self.grid().master())
    }

    /// The board input of the LSPC for an explicit broadcast timing standard.
    /// PAL is defined on the AES (`LSPC2-A2`, `top-lspc` §9.7); MVS keeps NTSC.
    #[must_use]
    pub const fn lspc_grid_for(self, tv: TvStandard) -> BoardGrid {
        if matches!((self, tv), (Self::Aes, TvStandard::Pal)) {
            BoardGrid::new_pal(self.domain(), self.grid().master())
        } else {
            self.lspc_grid()
        }
    }

    /// Ticks per field for `tv` on this board's master-clock grid.
    #[must_use]
    pub const fn field_ticks_for(self, tv: TvStandard) -> u64 {
        self.lspc_grid_for(tv).field()
    }

    /// Exact reduced rational field rate `(numerator, denominator)` in fields/s.
    /// On the documented 24,167,829 Hz AES crystal with 312 PAL lines:
    /// `24_167_829 / (4 * 384 * 312) = 8_055_943 / 159_744` (≈ 50.430332 Hz).
    #[must_use]
    pub const fn field_rate_for(self, tv: TvStandard) -> (u32, u32) {
        if matches!((self, tv), (Self::Aes, TvStandard::Pal)) {
            (8_055_943, 159_744)
        } else {
            self.grid().field_rate()
        }
    }

    /// The board input of the YM2610: this grid's ticks per YM clock.
    #[must_use]
    pub const fn ym_clock(self) -> YmClock {
        YmClock::new(self.domain(), self.grid().ym())
    }

    /// The board of a domain tag.
    #[must_use]
    pub const fn of(domain: DomainId) -> Option<Self> {
        match domain {
            DomainId::NgAes => Some(Self::Aes),
            DomainId::NgMvs => Some(Self::Mvs),
            _ => None,
        }
    }

    /// Whether the board carries the SM1 and SFIX pair (S-NG-SYS quirk 12).
    #[must_use]
    pub const fn has_system_pair(self) -> bool {
        matches!(self, Self::Mvs)
    }

    /// Bit 7 of status B: 0 on the AES, 1 on the MVS (quirk 9).
    #[must_use]
    pub const fn type_bit(self) -> u8 {
        match self {
            Self::Aes => 0,
            Self::Mvs => 0x80,
        }
    }
}

/// Why a firmware set cannot run a board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirmwareError {
    /// The BIOS is shorter than its 128 KiB window or not a power of two.
    Bios,
    /// The zoom ROM is not 64 KiB.
    Zoom,
    /// An MVS needs SM1 and SFIX.
    MissingSystemPair,
    /// An AES never carries SM1 or SFIX (quirk 12).
    UnexpectedSystemPair,
    /// SM1 or SFIX has an unsupported size.
    SystemPairSize,
}

/// The board firmware: the guest-order images of the roles of one row
/// (S-NG-SYS "Firmware roles"). Validated by [`Firmware::new`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Firmware {
    bios: Box<[u8]>,
    sm1: Option<Box<[u8]>>,
    sfix: Option<Box<[u8]>>,
    l0: Box<[u8]>,
}

impl Firmware {
    /// Build a firmware set for `board`.
    ///
    /// # Errors
    /// [`FirmwareError`] when a role is missing, present on the wrong board or
    /// has the wrong size.
    pub fn new(
        board: Board,
        bios: Box<[u8]>,
        sm1: Option<Box<[u8]>>,
        sfix: Option<Box<[u8]>>,
        l0: Box<[u8]>,
    ) -> Result<Self, FirmwareError> {
        if bios.len() < BIOS_WINDOW_BYTES || !bios.len().is_power_of_two() {
            return Err(FirmwareError::Bios);
        }
        if l0.len() != ZOOM_BYTES {
            return Err(FirmwareError::Zoom);
        }
        match (board.has_system_pair(), &sm1, &sfix) {
            (true, Some(m), Some(f)) => {
                if !m.len().is_power_of_two() || !f.len().is_power_of_two() {
                    return Err(FirmwareError::SystemPairSize);
                }
            }
            (true, _, _) => return Err(FirmwareError::MissingSystemPair),
            (false, None, None) => {}
            (false, _, _) => return Err(FirmwareError::UnexpectedSystemPair),
        }
        Ok(Self {
            bios,
            sm1,
            sfix,
            l0,
        })
    }

    /// One byte of the BIOS window at `$C00000`, mirrored every 128 KiB.
    #[must_use]
    pub fn bios_byte(&self, address: u32) -> u8 {
        self.bios[Self::bios_offset(address)]
    }

    /// Mirroring depends on the window even when the supplied image is larger.
    #[must_use]
    pub const fn bios_offset(address: u32) -> usize {
        (address as usize) & (BIOS_WINDOW_BYTES - 1)
    }

    #[must_use]
    pub fn bios(&self) -> &[u8] {
        &self.bios
    }

    #[must_use]
    pub fn sm1(&self) -> Option<&[u8]> {
        self.sm1.as_deref()
    }

    #[must_use]
    pub fn sfix(&self) -> Option<&[u8]> {
        self.sfix.as_deref()
    }

    #[must_use]
    pub fn l0(&self) -> &[u8] {
        &self.l0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn image(len: usize) -> Box<[u8]> {
        vec![0; len].into_boxed_slice()
    }

    #[test]
    fn each_board_has_its_own_grid_domain_and_clock() {
        assert_eq!(Board::Aes.domain(), DomainId::NgAes);
        assert_eq!(Board::Mvs.domain(), DomainId::NgMvs);
        assert_eq!(Board::Mvs.lspc_grid().master(), 64);
        assert_eq!(Board::Aes.lspc_grid().master(), 16_000);
        assert_eq!(Board::Mvs.ym_clock().ticks(), 192);
        assert_eq!(Board::Aes.ym_clock().ticks(), 48_000);
        assert_eq!(Board::of(DomainId::NgAes), Some(Board::Aes));
        assert_eq!(Board::of(DomainId::Ngcd), None);
        assert_eq!((Board::Aes as u8, Board::Mvs as u8), (0, 1));
    }

    #[test]
    fn firmware_roles_follow_the_board() {
        let bios = || image(BIOS_WINDOW_BYTES);
        assert!(
            Firmware::new(
                Board::Mvs,
                bios(),
                Some(image(0x2_0000)),
                Some(image(0x2_0000)),
                image(ZOOM_BYTES)
            )
            .is_ok()
        );
        assert_eq!(
            Firmware::new(Board::Mvs, bios(), None, None, image(ZOOM_BYTES)),
            Err(FirmwareError::MissingSystemPair)
        );
        assert!(Firmware::new(Board::Aes, bios(), None, None, image(ZOOM_BYTES)).is_ok());
        assert_eq!(
            Firmware::new(
                Board::Aes,
                bios(),
                Some(image(0x2_0000)),
                None,
                image(ZOOM_BYTES)
            ),
            Err(FirmwareError::UnexpectedSystemPair)
        );
        assert_eq!(
            Firmware::new(Board::Aes, image(0x1000), None, None, image(ZOOM_BYTES)),
            Err(FirmwareError::Bios)
        );
        assert_eq!(
            Firmware::new(Board::Aes, bios(), None, None, image(5)),
            Err(FirmwareError::Zoom)
        );
    }

    #[test]
    fn a_larger_bios_mirrors_its_first_window() {
        let mut big = vec![0u8; 4 * BIOS_WINDOW_BYTES];
        big[5] = 7;
        big[BIOS_WINDOW_BYTES + 5] = 9;
        let firmware = Firmware::new(
            Board::Aes,
            big.into_boxed_slice(),
            None,
            None,
            image(ZOOM_BYTES),
        )
        .unwrap();
        assert_eq!(firmware.bios_byte(0xc0_0005), 7);
        assert_eq!(firmware.bios_byte(0xc2_0005), 7);
    }
}
