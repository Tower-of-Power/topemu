// SPDX-License-Identifier: MPL-2.0
//! Console board straps and their fixed chip configuration.
//!
//! [`Board`] holds the region, revision and TMSS straps plus the selectable
//! refresh profiles, [`vdp_config`] and [`io_config`] derive the VDP and I/O
//! controller settings from them, and [`OPEN_TMSS_ROM`] is the open boot
//! firmware for the 2 KiB overlay. The hardware notes, register map, known
//! unknowns and references for the board and TMSS are in the header of
//! `crates/top-core/src/md/board.rs`, beside the scheduled bus and latches.

use alloc::boxed::Box;
use top_audio::md::ticks_per_second;
use top_bus::LineId;
use top_state::{StateError, pod_struct, xxh64};
use top_time::M68000_TICKS;

/// Project-authored 68000 boot firmware, assembled for the 2 KiB TMSS overlay.
pub const OPEN_TMSS_ROM: &[u8; 2048] = include_bytes!(concat!(env!("OUT_DIR"), "/md-tmss.bin"));

/// The light-gun latch line from the I/O controller to the VDP.
pub const HL: LineId = 0;

/// A periodic refresh profile, in MD ticks.
///
/// The collision rule is the **lockstep crossing profile** that
/// `crates/top-core/src/md/board.rs` permits and tags `unknown`: a qualified beat pays
/// `wait` when its half-open `[grant, nominal end)` contains a period
/// boundary, and a boundary no beat contains is dropped. It is not the
/// measured rule. The measurement (Kabuto) is that the next bus access
/// after each period is slowed; whether an idle gap defers or drops the
/// charge is U-0005. Timing-sensitive test ROMs must not be gated on this
/// profile.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Refresh {
    pub period: u32,
    pub phase: u32,
    /// Added 68000 clocks on a qualified beat.
    pub wait: u8,
}

impl Default for Refresh {
    fn default() -> Self {
        Self {
            period: 1,
            phase: 0,
            wait: 0,
        }
    }
}

pod_struct!(Refresh { 1 => period: u32, 2 => phase: u32, 3 => wait: u8 });

impl Refresh {
    /// Extra ticks a beat of `length` ticks pays when it starts at `start`.
    #[must_use]
    #[inline]
    pub fn extra(self, start: u64, length: u64) -> u64 {
        // SPEC-QUESTION: 1. Gap-expiring half-open crossing is a lockstep
        // placeholder (crates/top-core/src/md/board.rs, U-0005), including phase zero.
        let period = u64::from(self.period);
        let phase = u64::from(self.phase);
        let origin = start % period;
        let offset = if origin <= phase {
            phase - origin
        } else {
            period - (origin - phase)
        };
        if offset < length {
            u64::from(self.wait) * u64::from(M68000_TICKS)
        } else {
            0
        }
    }

    fn valid(self, max_wait: u8) -> bool {
        self.phase < self.period && self.wait <= max_wait
    }
}

/// Straps and selectable baseline board policies from the MD bus spec.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent straps and board policies.
pub struct Board {
    pub overseas: bool,
    pub pal: bool,
    pub version: u8,
    pub tmss: bool,
    pub boot_tmss: bool,
    pub tas_work_ram_write: bool,
    pub external_refresh: Option<Refresh>,
    pub work_refresh: Option<Refresh>,
    /// Compare alternate same-edge arbitration for the lockstep gate.
    pub reverse_priority: bool,
}

pod_struct!(Board {
    1 => overseas: bool, 2 => pal: bool, 3 => version: u8, 4 => tmss: bool,
    5 => boot_tmss: bool, 6 => tas_work_ram_write: bool,
    7 => external_refresh: Option<Refresh>, 8 => work_refresh: Option<Refresh>,
    9 => reverse_priority: bool,
});

impl Board {
    /// Baseline cartridge boot with early-board straps. Refresh phase and
    /// collision rules are placeholders. Work RAM refresh is configurable.
    pub const EARLY_NTSC: Self = Self {
        overseas: true,
        pal: false,
        version: 0,
        tmss: false,
        boot_tmss: false,
        tas_work_ram_write: false,
        external_refresh: Some(Refresh {
            period: 2688,
            phase: 0,
            wait: 2,
        }),
        work_refresh: None,
        reverse_priority: false,
    };

    /// Configure cartridge boot and return the image for the selected board.
    /// Hosts pass a verified file, or an empty slice to use our open firmware.
    #[must_use]
    pub fn select_tmss(&mut self, enabled: bool, supplied: Box<[u8]>) -> Box<[u8]> {
        self.boot_tmss = enabled;
        if enabled {
            // Enabling firmware on the early-board preset selects the TMSS
            // version strap. Honor the straps on explicitly supplied TMSS boards.
            if !self.tmss && self.version == 0 {
                self.version = 1;
            }
            self.tmss = true;
            if supplied.is_empty() {
                return OPEN_TMSS_ROM.as_slice().into();
            }
        }
        supplied
    }

    /// Check the straps against the installed boot firmware.
    ///
    /// # Errors
    /// Refuses a strap, firmware image or refresh profile no board can have.
    pub fn validate(self, tmss_rom: &[u8]) -> Result<(), StateError> {
        if self.version > 15
            || (self.boot_tmss && tmss_rom.is_empty())
            || !(tmss_rom.is_empty() || (self.tmss && tmss_rom.len() == 2048))
            || self.external_refresh.is_some_and(|r| !r.valid(2))
            || self.work_refresh.is_some_and(|r| !r.valid(3))
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Identity of the straps and firmware image.
    #[must_use]
    pub fn fingerprint(self, firmware: &[u8]) -> u64 {
        let digest = top_state::scalar_hash([0; 4], *b"BRD ", &self);
        xxh64(digest, firmware)
    }

    /// The Hardware Version register at $A10001.
    #[must_use]
    pub const fn version(self) -> u8 {
        0x20 | ((self.overseas as u8) << 7) | ((self.pal as u8) << 6) | self.version
    }
}

/// VDP revision straps of `board`.
#[must_use]
pub const fn vdp_config(board: Board) -> top_vdp::Config {
    top_vdp::Config {
        region: if board.pal {
            top_vdp::Region::Pal
        } else {
            top_vdp::Region::Ntsc
        },
        pal_interlace: top_vdp::PalInterlace::Fixed313,
        level4_ack: top_vdp::Level4Ack::Horizontal,
    }
}

/// I/O controller identity and protocol timing of `board`.
///
/// # Panics
/// The pad timeout always fits its field.
#[must_use]
pub fn io_config(board: Board, disk_present: bool) -> top_io::Config {
    // Baseline FC1004 protocol constants, crates/top-io/src/lib.rs and U-0013/U-0014/U-0171.
    top_io::Config {
        identity: top_io::Identity {
            overseas: board.overseas,
            pal: board.pal,
            revision: board.version,
            disk_present,
        },
        hl: HL,
        port_lines: [None; 3],
        pullup: [[0; 7]; 3],
        pad: top_io::PadTiming {
            // PADPC's first-rise deadline (crates/top-io/src/lib.rs) also expires during continuous polling.
            origin: top_io::TimeoutOrigin::FirstRise,
            timeout: u32::try_from(ticks_per_second(board.pal) * 18 / 10_000)
                .expect("1.8 ms in MD ticks"),
            mux: 30,
            released_th: 630,
            count_released_th: true,
        },
        gun: top_io::GunTiming {
            transport: 0,
            width: 37,
            short_reset: 350,
            long_reset: 1600,
            menacer_lead: 7,
        },
        // U-0013: the measured poll counts give ordering but no absolute ticks.
        mouse_ack: top_io::MOUSE_ACK_BLASTEM,
        tap_start: 336,
        tap_ack: 336,
        tap_end: 120,
        nibble_ready: 44,
        keyboard_ack: 60,
        ps2_half: 6_000,
        uart_phase: 0,
        effect_ticks: 0,
    }
}

/// The MD reference ticks per millisecond a cartridge board is built with
/// (`top_cart::Board::ticks_per_ms`), for a host that builds an explicit
/// board for `MdOptions::cartridge_board`.
#[must_use]
pub fn cartridge_ticks_per_ms(pal: bool) -> u32 {
    u32::try_from(ticks_per_second(pal) / 1000).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_register_reports_the_straps() {
        assert_eq!(Board::EARLY_NTSC.version(), 0xa0);
        let board = Board {
            overseas: false,
            pal: true,
            version: 1,
            ..Board::EARLY_NTSC
        };
        assert_eq!(board.version(), 0x61);
    }

    #[test]
    fn refresh_charges_only_a_beat_that_contains_a_boundary() {
        let refresh = Refresh {
            period: 100,
            phase: 10,
            wait: 2,
        };
        assert_eq!(refresh.extra(10, 1), 2 * u64::from(M68000_TICKS));
        assert_eq!(refresh.extra(11, 99), 0);
        assert_eq!(refresh.extra(11, 100), 2 * u64::from(M68000_TICKS));
    }

    #[test]
    fn enabling_tmss_selects_the_open_firmware_and_strap() {
        let mut board = Board::EARLY_NTSC;
        let image = board.select_tmss(true, Box::default());
        assert_eq!(image[..], OPEN_TMSS_ROM[..]);
        assert_eq!((board.tmss, board.version), (true, 1));
        assert!(board.validate(&image).is_ok());
        assert!(board.validate(&[]).is_err());
    }
}
