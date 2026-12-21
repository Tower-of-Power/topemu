// SPDX-License-Identifier: MPL-2.0
//! Bandai Sufami Turbo (`PT-923`) adapter runtime implementation.
//!
//! Hardware specification, memory map, numbered quirks, known unknowns
//! (`U-3053`), and references live in [`super::bsx_st`] (notes 9–12).

use alloc::{boxed::Box, vec};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use top_cart::snes::{
    Mapper, SUFAMI_BIOS_JP, SUFAMI_HEADER_SRAM_UNITS_OFFSET, SufamiBiosError, SufamiBiosInput,
    SufamiBiosSpec, SufamiSlotError, SufamiSlotId, SufamiSlotInput, ValidatedSufamiSlot,
    VerifiedSufamiBios, is_valid_sufami_sram_len, validate_sufami_slot,
    verify_sufami_bios_with_hasher,
};
use top_state::{MemBlock, MemClass, MemId, pod_struct};

use crate::snes::cart::{Cartridge, mirror};

/// Pre-allocated durable Slot A SRAM block ID (`MemId` key `24`).
pub const SUFAMI_SLOT_A_SRAM_MEM_ID: MemId = MemId {
    path: [0; 4],
    key: 24,
};

/// Pre-allocated durable Slot B SRAM block ID (`MemId` key `25`).
pub const SUFAMI_SLOT_B_SRAM_MEM_ID: MemId = MemId {
    path: [0; 4],
    key: 25,
};

/// Typed refusal returned when constructing a Sufami Turbo composition fails.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SufamiBootError {
    /// A Sufami Turbo mapper or bare `.st` mini-cartridge requires explicit composition.
    CompositionRequired,
    /// User-supplied adapter BIOS failed role, length, or digest verification.
    Bios(SufamiBiosError),
    /// Slot A or Slot B ROM, SRAM geometry, or durable save binding failed validation.
    Slot(SufamiSlotError),
}

/// Complete explicit Sufami Turbo adapter composition input (`bsx_st.rs` notes 9–12).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SufamiComposition<'a> {
    pub bios: SufamiBiosInput<'a>,
    pub slot_a: SufamiSlotInput<'a>,
    pub slot_b: SufamiSlotInput<'a>,
}

/// Resolved identity of one Sufami Turbo mini-cartridge socket (`bsx_st.rs` notes 10–12).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SufamiSlotIdentity {
    pub present: bool,
    pub rom_sha256: [u8; 32],
    pub rom_len: usize,
    pub sram_len: usize,
    pub save_key: Option<[u8; 32]>,
}

impl SufamiSlotIdentity {
    /// Identity record representing an explicitly empty socket.
    pub const EMPTY: Self = Self {
        present: false,
        rom_sha256: [0; 32],
        rom_len: 0,
        sram_len: 0,
        save_key: None,
    };
}

/// Resolved boot identity of a mounted Sufami Turbo composition (`bsx_st.rs` note 12).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SufamiBootIdentity {
    pub bios_role_id: &'static str,
    pub bios_sha256: [u8; 32],
    pub bios_stock: bool,
    pub slot_a: SufamiSlotIdentity,
    pub slot_b: SufamiSlotIdentity,
}

/// Admit and verify the canonical stock Japanese Sufami Turbo adapter BIOS
/// (`snes-sufami-turbo-jp`).
///
/// # Errors
/// Returns a typed [`SufamiBiosError`] when missing, bound to the wrong role,
/// wrong length, or failing SHA-1 / SHA-256 checks.
#[allow(clippy::result_large_err)]
pub fn admit_stock_bios(input: SufamiBiosInput<'_>) -> Result<VerifiedSufamiBios, SufamiBiosError> {
    admit_bios(&SUFAMI_BIOS_JP, true, input)
}

/// Admit and verify a Sufami Turbo adapter BIOS against an explicit specification
/// (e.g. a synthetic fixture BIOS or explicit non-stock image).
///
/// # Errors
/// See [`admit_stock_bios`].
#[allow(clippy::result_large_err)]
pub fn admit_bios(
    expected: &SufamiBiosSpec,
    stock: bool,
    input: SufamiBiosInput<'_>,
) -> Result<VerifiedSufamiBios, SufamiBiosError> {
    verify_sufami_bios_with_hasher(expected, stock, input, |bytes| {
        (Sha1::digest(bytes).into(), Sha256::digest(bytes).into())
    })
}

/// Compute a [`SufamiBiosSpec`] from synthetic BIOS bytes for unit and
/// integration fixtures without retail firmware.
#[must_use]
pub fn digest_bios(role_id: &'static str, bytes: &[u8]) -> SufamiBiosSpec {
    SufamiBiosSpec {
        role_id,
        bytes: bytes.len(),
        sha1: Sha1::digest(bytes).into(),
        sha256: Sha256::digest(bytes).into(),
    }
}

/// Derive a cartridge-and-layout-qualified durable save key independent of Slot A
/// versus Slot B (`bsx_st.rs` note 11). Supply distinct `instance` values when
/// mounting two simultaneous copies of the same ROM.
#[must_use]
pub fn save_key(rom_bytes: &[u8], sram_bytes: usize, instance: u64) -> [u8; 32] {
    let rom_sha256: [u8; 32] = Sha256::digest(rom_bytes).into();
    Sha256::new()
        .chain_update(b"TopEmu Sufami Turbo save")
        .chain_update(rom_sha256)
        .chain_update(u64::try_from(sram_bytes).unwrap_or_default().to_le_bytes())
        .chain_update(instance.to_le_bytes())
        .finalize()
        .into()
}

/// Build a deterministic 32 KiB synthetic Sufami Turbo BIOS containing `program`
/// at `$00:8000`, `marker` at `$00:FFE0`, and `reset_vector` at `$00:FFFC`.
///
/// # Panics
/// Never panics by construction: all slice indices lie within the allocated 32 KiB buffer.
#[must_use]
pub fn synthetic_bios(program: &[u8], reset_vector: u16, marker: u8) -> Box<[u8]> {
    let mut rom = vec![0xEAu8; 0x8000];
    let copy_len = program.len().min(0x7FA0);
    rom[..copy_len].copy_from_slice(&program[..copy_len]);
    rom[0x7FE0] = marker;
    rom[0x7FFC..0x7FFE].copy_from_slice(&reset_vector.to_le_bytes());
    rom.into_boxed_slice()
}

/// Build a deterministic Sufami Turbo mini-cartridge fixture of `banks` 32 KiB pages
/// (`1..=32`) with header `$37 = sram_units`, bank-0 marker at `$0040`, per-bank
/// markers at `bank * 0x8000 + 0x7FE0`, and `program` at `$0100` (CPU `$20:8100`
/// in Slot A or `$40:8100` in Slot B).
///
/// # Panics
/// Panics if `banks` is not in `1..=32`.
#[must_use]
pub fn synthetic_mini_cart(program: &[u8], sram_units: u8, marker: u8, banks: usize) -> Box<[u8]> {
    assert!((1..=32).contains(&banks));
    let mut rom = vec![0xEAu8; banks * 0x8000];
    rom[SUFAMI_HEADER_SRAM_UNITS_OFFSET] = sram_units;
    rom[0x0040] = marker;
    let copy_len = program.len().min(0x7E00);
    rom[0x0100..0x0100 + copy_len].copy_from_slice(&program[..copy_len]);
    for bank in 0..banks {
        let bank_byte = u8::try_from(bank).unwrap_or(0);
        rom[bank * 0x8000 + 0x7FE0] = marker.wrapping_add(bank_byte);
    }
    rom.into_boxed_slice()
}

/// Canonical POD scalar state for a Sufami Turbo composition (`Scalars` tag `35`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SufamiTurboScalars {
    pub slot_a_present: bool,
    pub slot_b_present: bool,
    pub slot_a_sram_len: u32,
    pub slot_b_sram_len: u32,
}

pod_struct!(SufamiTurboScalars {
    1 => slot_a_present: bool,
    2 => slot_b_present: bool,
    3 => slot_a_sram_len: u32,
    4 => slot_b_sram_len: u32,
});

impl SufamiTurboScalars {
    /// Construct Sufami Turbo scalar state from resolved slot presence and SRAM sizes.
    #[must_use]
    #[allow(clippy::similar_names)]
    pub const fn new(
        slot_a_present: bool,
        slot_b_present: bool,
        slot_a_sram_len: u32,
        slot_b_sram_len: u32,
    ) -> Self {
        Self {
            slot_a_present,
            slot_b_present,
            slot_a_sram_len,
            slot_b_sram_len,
        }
    }

    /// Whether both Slot A and Slot B are populated (link-mode configuration).
    #[must_use]
    pub const fn link_mode(&self) -> bool {
        self.slot_a_present && self.slot_b_present
    }

    /// Validate POD scalars against `mapper`.
    #[must_use]
    pub fn valid(&self, mapper: Mapper) -> bool {
        let Mapper::SufamiTurbo { slot_a, slot_b } = mapper else {
            return false;
        };
        let Ok(a_sram) = usize::try_from(self.slot_a_sram_len) else {
            return false;
        };
        let Ok(b_sram) = usize::try_from(self.slot_b_sram_len) else {
            return false;
        };
        self.slot_a_present == slot_a
            && self.slot_b_present == slot_b
            && (self.slot_a_present || a_sram == 0)
            && (self.slot_b_present || b_sram == 0)
            && is_valid_sufami_sram_len(a_sram)
            && is_valid_sufami_sram_len(b_sram)
    }
}

/// Decoded Sufami Turbo cartridge target outside console WRAM and I/O (`bsx_st.rs` notes 9–10).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::snes) enum SufamiTarget {
    BiosRom(usize),
    SlotARom(usize),
    SlotBRom(usize),
    SlotASram(usize),
    SlotBSram(usize),
}

/// Side-effect-free Sufami Turbo window decode implementing the baseline map
/// (`bsx_st.rs` register table and notes 9–10, `U-3053`).
///
/// Only `$8000–$FFFF` of the documented banks decode:
/// - `$00–$1F / $80–$9F`: Adapter BIOS ROM
/// - `$20–$3F / $A0–$BF`: Slot A ROM (open bus when empty)
/// - `$40–$5F / $C0–$DF`: Slot B ROM (open bus when empty)
/// - `$60–$63 / $E0–$E3`: Slot A SRAM (open bus when empty or battery-less)
/// - `$70–$73 / $F0–$F3`: Slot B SRAM (open bus when empty or battery-less)
#[must_use]
#[allow(clippy::similar_names)]
pub(in crate::snes) fn decode_target(
    address: u32,
    bios_rom_len: usize,
    slot_a_rom_len: usize,
    slot_a_sram_len: usize,
    slot_b_rom_len: usize,
    slot_b_sram_len: usize,
) -> Option<SufamiTarget> {
    let [lo, hi, bank, _] = address.to_le_bytes();
    if matches!(bank, 0x7E | 0x7F) {
        return None;
    }
    let offset = u16::from_le_bytes([lo, hi]);
    if offset < 0x8000 {
        return None;
    }
    let gb = bank & 0x7F;
    let page_off = usize::from(offset & 0x7FFF);
    match gb {
        0x00..=0x1F => {
            if bios_rom_len == 0 {
                return None;
            }
            let raw = usize::from(gb) * 0x8000 + page_off;
            Some(SufamiTarget::BiosRom(mirror(raw, bios_rom_len)))
        }
        0x20..=0x3F => {
            if slot_a_rom_len == 0 {
                return None;
            }
            let raw = usize::from(gb - 0x20) * 0x8000 + page_off;
            Some(SufamiTarget::SlotARom(mirror(raw, slot_a_rom_len)))
        }
        0x40..=0x5F => {
            if slot_b_rom_len == 0 {
                return None;
            }
            let raw = usize::from(gb - 0x40) * 0x8000 + page_off;
            Some(SufamiTarget::SlotBRom(mirror(raw, slot_b_rom_len)))
        }
        0x60..=0x63 => {
            if slot_a_sram_len == 0 {
                return None;
            }
            let raw = usize::from(gb - 0x60) * 0x8000 + page_off;
            Some(SufamiTarget::SlotASram(raw & (slot_a_sram_len - 1)))
        }
        0x70..=0x73 => {
            if slot_b_sram_len == 0 {
                return None;
            }
            let raw = usize::from(gb - 0x70) * 0x8000 + page_off;
            Some(SufamiTarget::SlotBSram(raw & (slot_b_sram_len - 1)))
        }
        _ => None,
    }
}

/// Copyable snapshot of Sufami Turbo mapping geometry for side-effect-free
/// debugger address classification (`SnesAddressMap`).
#[allow(clippy::struct_field_names)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::snes) struct SufamiAddressMap {
    pub(in crate::snes) bios_rom_len: usize,
    pub(in crate::snes) slot_a_rom_len: usize,
    pub(in crate::snes) slot_a_sram_len: usize,
    pub(in crate::snes) slot_b_rom_len: usize,
    pub(in crate::snes) slot_b_sram_len: usize,
}

/// Populated mini-cartridge ROM and optional durable SRAM storage for one socket.
pub(in crate::snes) struct SufamiSlotStorage {
    pub(in crate::snes) rom: Box<[u8]>,
    pub(in crate::snes) sram: Option<MemBlock>,
}

/// Mounted Sufami Turbo adapter slot storage and immutable boot identity.
pub(in crate::snes) struct SufamiTurboCartridge {
    pub(in crate::snes) slot_a: Option<SufamiSlotStorage>,
    pub(in crate::snes) slot_b: Option<SufamiSlotStorage>,
    pub(in crate::snes) identity: SufamiBootIdentity,
}

impl SufamiTurboCartridge {
    /// Validate and construct a Sufami Turbo composition before mutating machine state.
    #[allow(clippy::result_large_err)]
    pub(in crate::snes) fn build(
        bios: &VerifiedSufamiBios,
        composition: SufamiComposition<'_>,
    ) -> Result<(Self, SufamiTurboScalars, Mapper), SufamiBootError> {
        let valid_a = validate_sufami_slot(SufamiSlotId::SlotA, composition.slot_a)
            .map_err(SufamiBootError::Slot)?;
        let valid_b = validate_sufami_slot(SufamiSlotId::SlotB, composition.slot_b)
            .map_err(SufamiBootError::Slot)?;
        if let (Some(key_a), Some(key_b)) = (
            valid_a.and_then(|s| s.save_key),
            valid_b.and_then(|s| s.save_key),
        ) && key_a == key_b
        {
            return Err(SufamiBootError::Slot(SufamiSlotError::DuplicateSaveKey));
        }

        let (slot_a, id_a) = build_slot_storage(valid_a, SUFAMI_SLOT_A_SRAM_MEM_ID);
        let (slot_b, id_b) = build_slot_storage(valid_b, SUFAMI_SLOT_B_SRAM_MEM_ID);

        let identity = SufamiBootIdentity {
            bios_role_id: bios.role_id,
            bios_sha256: bios.sha256,
            bios_stock: bios.stock,
            slot_a: id_a,
            slot_b: id_b,
        };
        let scalars = SufamiTurboScalars::new(
            id_a.present,
            id_b.present,
            u32::try_from(id_a.sram_len).unwrap_or(0),
            u32::try_from(id_b.sram_len).unwrap_or(0),
        );
        let mapper = Mapper::SufamiTurbo {
            slot_a: id_a.present,
            slot_b: id_b.present,
        };
        Ok((
            Self {
                slot_a,
                slot_b,
                identity,
            },
            scalars,
            mapper,
        ))
    }

    #[must_use]
    pub(in crate::snes) fn slot_rom(&self, slot: SufamiSlotId) -> Option<&[u8]> {
        match slot {
            SufamiSlotId::SlotA => self.slot_a.as_ref().map(|s| s.rom.as_ref()),
            SufamiSlotId::SlotB => self.slot_b.as_ref().map(|s| s.rom.as_ref()),
        }
    }

    #[must_use]
    pub(in crate::snes) fn slot_sram(&self, slot: SufamiSlotId) -> Option<&[u8]> {
        match slot {
            SufamiSlotId::SlotA => self
                .slot_a
                .as_ref()
                .and_then(|s| s.sram.as_ref())
                .map(MemBlock::bytes),
            SufamiSlotId::SlotB => self
                .slot_b
                .as_ref()
                .and_then(|s| s.sram.as_ref())
                .map(MemBlock::bytes),
        }
    }

    pub(in crate::snes) fn slot_sram_block_mut(
        &mut self,
        slot: SufamiSlotId,
    ) -> Option<&mut MemBlock> {
        match slot {
            SufamiSlotId::SlotA => self.slot_a.as_mut().and_then(|s| s.sram.as_mut()),
            SufamiSlotId::SlotB => self.slot_b.as_mut().and_then(|s| s.sram.as_mut()),
        }
    }

    #[must_use]
    pub(in crate::snes) fn address_map(&self, bios_rom_len: usize) -> SufamiAddressMap {
        SufamiAddressMap {
            bios_rom_len,
            slot_a_rom_len: self.identity.slot_a.rom_len,
            slot_a_sram_len: self.identity.slot_a.sram_len,
            slot_b_rom_len: self.identity.slot_b.rom_len,
            slot_b_sram_len: self.identity.slot_b.sram_len,
        }
    }

    /// Side-effect-free peek (and guest read) of Sufami Turbo cartridge windows.
    #[must_use]
    pub(in crate::snes) fn peek_cart(&self, cart: &Cartridge, address: u32) -> Option<u8> {
        match decode_target(
            address,
            cart.rom.len(),
            self.identity.slot_a.rom_len,
            self.identity.slot_a.sram_len,
            self.identity.slot_b.rom_len,
            self.identity.slot_b.sram_len,
        )? {
            SufamiTarget::BiosRom(off) => cart.read_rom(address, off),
            SufamiTarget::SlotARom(off) => self.slot_a.as_ref()?.rom.get(off).copied(),
            SufamiTarget::SlotBRom(off) => self.slot_b.as_ref()?.rom.get(off).copied(),
            SufamiTarget::SlotASram(off) => self.slot_a.as_ref()?.sram.as_ref()?.get(off),
            SufamiTarget::SlotBSram(off) => self.slot_b.as_ref()?.sram.as_ref()?.get(off),
        }
    }

    /// Guest write to Sufami Turbo cartridge windows (only fitted Slot A/B SRAM accepts writes).
    pub(in crate::snes) fn write_cart(&mut self, bios_rom_len: usize, address: u32, data: u8) {
        let Some(target) = decode_target(
            address,
            bios_rom_len,
            self.identity.slot_a.rom_len,
            self.identity.slot_a.sram_len,
            self.identity.slot_b.rom_len,
            self.identity.slot_b.sram_len,
        ) else {
            return;
        };
        match target {
            SufamiTarget::SlotASram(off) => {
                if let Some(sram) = self.slot_a.as_mut().and_then(|s| s.sram.as_mut()) {
                    let wrote = sram.set(off, data);
                    debug_assert!(wrote);
                }
            }
            SufamiTarget::SlotBSram(off) => {
                if let Some(sram) = self.slot_b.as_mut().and_then(|s| s.sram.as_mut()) {
                    let wrote = sram.set(off, data);
                    debug_assert!(wrote);
                }
            }
            SufamiTarget::BiosRom(_) | SufamiTarget::SlotARom(_) | SufamiTarget::SlotBRom(_) => {}
        }
    }
}

fn build_slot_storage(
    validated: Option<ValidatedSufamiSlot<'_>>,
    mem_id: MemId,
) -> (Option<SufamiSlotStorage>, SufamiSlotIdentity) {
    let Some(slot) = validated else {
        return (None, SufamiSlotIdentity::EMPTY);
    };
    let rom_sha256: [u8; 32] = Sha256::digest(slot.rom).into();
    let rom = slot.rom.to_vec().into_boxed_slice();
    let sram = (slot.sram_bytes != 0).then(|| {
        let mut block = MemBlock::new(mem_id, MemClass::Durable, slot.sram_bytes);
        if let Some(initial) = slot.initial_sram {
            let wrote = block.write(0, initial);
            debug_assert!(wrote);
        }
        block
    });
    let identity = SufamiSlotIdentity {
        present: true,
        rom_sha256,
        rom_len: rom.len(),
        sram_len: slot.sram_bytes,
        save_key: slot.save_key,
    };
    (Some(SufamiSlotStorage { rom, sram }), identity)
}
