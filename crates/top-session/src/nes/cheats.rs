// SPDX-License-Identifier: MPL-2.0
//! Session-side NES cheats (Game Genie, PAR, raw RAM), per-ROM games-index
//! hash validation, and ADR-0005 outside-write integrity gating.

use alloc::vec::Vec;
use core::fmt;
use top_cheats::{AdmitError, DecodeError, IndexEntry, Patch, Patches, Support, System};
use top_core::nes::prelude::*;

use super::NesSession;

/// Typed refusal returned by NES cheat validation or installation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NesCheatError {
    Decode(DecodeError),
    Admit(AdmitError),
    MissingRomHash,
    RefusedByClaim,
    NoPrgRam,
    UnsupportedTarget { address: u32, reason: &'static str },
}

impl fmt::Display for NesCheatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Decode(err) => err.fmt(f),
            Self::Admit(err) => err.fmt(f),
            Self::MissingRomHash => f.write_str("No ROM SHA-1 hash is bound to this NES session."),
            Self::RefusedByClaim => {
                f.write_str("Cheats are refused while an integrity claim is active.")
            }
            Self::NoPrgRam => f.write_str("This cartridge has no PRG-RAM mapped at $6000-$7FFF."),
            Self::UnsupportedTarget { address, reason } => {
                write!(
                    f,
                    "Address ${address:04X} is not a supported cheat target: {reason}."
                )
            }
        }
    }
}

impl core::error::Error for NesCheatError {}

impl NesSession {
    /// Bind the running cartridge's canonical PRG+CHR SHA-1 for games-index
    /// cheat validation (sessions created via [`Self::boot`] bind this
    /// automatically).
    pub fn bind_rom_sha1(&mut self, sha1: [u8; 20]) {
        self.rom_sha1 = Some(sha1);
    }

    /// Builder-style helper binding the canonical PRG+CHR SHA-1 on a session
    /// created via [`Self::from_system`].
    #[must_use]
    pub const fn with_rom_sha1(mut self, sha1: [u8; 20]) -> Self {
        self.rom_sha1 = Some(sha1);
        self
    }

    /// Canonical PRG+CHR SHA-1 bound to this session for games-index cheat
    /// validation, if known.
    #[must_use]
    pub const fn rom_sha1(&self) -> Option<[u8; 20]> {
        self.rom_sha1
    }

    /// Active session-side cheat patches.
    #[must_use]
    pub const fn cheats(&self) -> &Patches {
        &self.cheats
    }

    /// Validate a decoded NES cheat against the mounted board's actual memory
    /// map (including whether PRG-RAM is present and its exact aperture).
    ///
    /// # Errors
    /// Returns [`NesCheatError`] when the target is outside NES ROM/WRAM or
    /// targets absent or out-of-aperture cartridge PRG-RAM.
    pub fn validate_cheat(&self, patch: Patch) -> Result<(), NesCheatError> {
        match patch {
            Patch::RomByte { .. } => {
                top_cheats::validate(System::Nes, patch).map_err(NesCheatError::Decode)
            }
            Patch::RamByte { address, .. } => {
                top_cheats::validate(System::Nes, patch).map_err(NesCheatError::Decode)?;
                if top_cheats::nes_is_candidate_prg_ram(address) {
                    if self.system.nes_has_banked_prg_ram() {
                        return Err(NesCheatError::UnsupportedTarget {
                            address,
                            reason: "board has banked or switchable PRG-RAM at $6000-$7FFF",
                        });
                    }
                    let Some((start, end, _)) = self.system.nes_prg_ram_range() else {
                        return Err(NesCheatError::NoPrgRam);
                    };
                    if !(u32::from(start)..=u32::from(end)).contains(&address) {
                        return Err(NesCheatError::UnsupportedTarget {
                            address,
                            reason: "address is outside the mounted board's PRG-RAM aperture",
                        });
                    }
                }
                Ok(())
            }
            Patch::RamWord { address, .. } => {
                top_cheats::validate(System::Nes, patch).map_err(NesCheatError::Decode)?;
                if top_cheats::nes_is_candidate_prg_ram(address) {
                    if self.system.nes_has_banked_prg_ram() {
                        return Err(NesCheatError::UnsupportedTarget {
                            address,
                            reason: "board has banked or switchable PRG-RAM at $6000-$7FFF",
                        });
                    }
                    let Some((start, end, len)) = self.system.nes_prg_ram_range() else {
                        return Err(NesCheatError::NoPrgRam);
                    };
                    let start32 = u32::from(start);
                    let end32 = u32::from(end);
                    let in_window = (start32..end32).contains(&address)
                        && len >= 2
                        && usize::try_from(address - start32)
                            .is_ok_and(|rel| (rel % len) + 1 < len);
                    if !in_window {
                        return Err(NesCheatError::UnsupportedTarget {
                            address,
                            reason: "word write crosses or falls outside PRG-RAM",
                        });
                    }
                }
                Ok(())
            }
            Patch::RomWord { address, .. } => Err(NesCheatError::UnsupportedTarget {
                address,
                reason: "NES Game Genie uses byte-wide patches",
            }),
        }
    }

    /// Validate and install NES cheats, recording an outside write in the
    /// integrity gate whenever a non-empty set (ROM-only included) is
    /// installed.
    ///
    /// # Errors
    /// Refuses active integrity claims or any patch targeting unsupported
    /// memory before modifying session state.
    pub fn set_cheats_checked(&mut self, patches: Patches) -> Result<Support, NesCheatError> {
        if self.gate.check().is_err() {
            return Err(NesCheatError::RefusedByClaim);
        }
        for &(address, value, compare) in patches.rom_bytes() {
            self.validate_cheat(Patch::RomByte {
                address,
                value,
                compare,
            })?;
        }
        for &patch in patches.ram_writes() {
            self.validate_cheat(patch)?;
        }
        if !patches.is_empty() {
            self.gate.record_outside_write();
        }
        if !patches.is_empty() || !self.cheats.is_empty() {
            self.movie = None;
        }
        let support = self.system.set_cheats(&patches);
        self.cheats = patches;
        self.invalidate_prediction();
        Ok(support)
    }

    /// Infallible runtime cheat setter (filters unsupported targets against
    /// this mounted board; returns [`Support::NONE`] while an integrity claim
    /// is active).
    pub fn set_cheats(&mut self, patches: Patches) -> Support {
        if self.gate.check().is_err() {
            return Support::NONE;
        }
        let all_valid = patches
            .rom_bytes()
            .iter()
            .all(|&(address, value, compare)| {
                self.validate_cheat(Patch::RomByte {
                    address,
                    value,
                    compare,
                })
                .is_ok()
            })
            && patches
                .ram_writes()
                .iter()
                .all(|&patch| self.validate_cheat(patch).is_ok());
        let filtered = if all_valid {
            patches
        } else {
            let mut accepted = Vec::new();
            for &(address, value, compare) in patches.rom_bytes() {
                let patch = Patch::RomByte {
                    address,
                    value,
                    compare,
                };
                if self.validate_cheat(patch).is_ok() {
                    accepted.push(patch);
                }
            }
            for &patch in patches.ram_writes() {
                if self.validate_cheat(patch).is_ok() {
                    accepted.push(patch);
                }
            }
            Patches::from_patches(accepted)
        };
        if !filtered.is_empty() {
            self.gate.record_outside_write();
        }
        if !filtered.is_empty() || !self.cheats.is_empty() {
            self.movie = None;
        }
        let support = self.system.set_cheats(&filtered);
        self.cheats = filtered;
        self.invalidate_prediction();
        support
    }

    /// Validate a games-index cheat entry against this session's bound ROM
    /// SHA-1 and mounted board, then install it atomically.
    ///
    /// # Errors
    /// Refuses active claims, missing or mismatched ROM hashes, invalid codes,
    /// and board-unsupported PRG-RAM targets.
    pub fn set_index_cheats(&mut self, entry: &IndexEntry<'_>) -> Result<Support, NesCheatError> {
        if self.gate.check().is_err() {
            return Err(NesCheatError::RefusedByClaim);
        }
        let rom_sha1 = self.rom_sha1.ok_or(NesCheatError::MissingRomHash)?;
        let patches = top_cheats::admit_index_entry(System::Nes, &rom_sha1, entry)
            .map_err(NesCheatError::Admit)?;
        self.set_cheats_checked(Patches::from_patches(patches))
    }

    /// Validate a games-index cheat entry against an explicit `rom_sha1` (and
    /// against this session's bound hash when present), then install it
    /// atomically.
    ///
    /// # Errors
    /// Refuses active claims, mismatched or placeholder ROM hashes, invalid
    /// codes, and board-unsupported PRG-RAM targets.
    pub fn admit_index_cheats(
        &mut self,
        rom_sha1: &[u8; 20],
        entry: &IndexEntry<'_>,
    ) -> Result<Support, NesCheatError> {
        if self.gate.check().is_err() {
            return Err(NesCheatError::RefusedByClaim);
        }
        if self.rom_sha1.is_some_and(|bound| &bound != rom_sha1) {
            return Err(NesCheatError::Admit(AdmitError::HashMismatch));
        }
        let patches = top_cheats::admit_index_entry(System::Nes, rom_sha1, entry)
            .map_err(NesCheatError::Admit)?;
        self.set_cheats_checked(Patches::from_patches(patches))
    }

    /// Apply one field of enabled RAM cheat writes at the current cut.
    /// Returns `true` when at least one RAM page changed.
    pub fn apply_cheat_ram_field(&mut self) -> bool {
        self.apply_cheats_at_cut()
    }

    pub(super) fn apply_cheats_at_cut(&mut self) -> bool {
        if self.gate.check().is_err() || self.cheats.ram_is_empty() {
            return false;
        }
        if self.system.apply_cheat_ram(&self.cheats) {
            self.invalidate_nes_faults(false);
            self.gate.record_outside_write();
            true
        } else {
            false
        }
    }

    pub(super) fn apply_cheats_speculative(&mut self) {
        if self.gate.check().is_ok() && !self.cheats.ram_is_empty() {
            let _ = self.system.apply_cheat_ram(&self.cheats);
        }
    }
}
