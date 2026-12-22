// SPDX-License-Identifier: MPL-2.0
//! llvm-mos ELF input for the 5200 (item 11 of the header of [`super`]). The
//! ELF and DWARF reading is the shared one; this is where its addresses lie.

use super::{A5200Symbols, ErrorKind, ImportError, MAX_BYTES, Place, RawRow, error, in_cart};
use crate::a2600::llvm_mos::{self, Placement};
use alloc::{format, string::String, vec::Vec};

/// Bytes of one `SuperCart` bank.
const BANK_BYTES: u32 = 0x8000;
/// The cartridge tail, which only the last bank of the image holds.
const TAIL: u32 = 0xbfc0;

struct Map {
    image_len: u32,
}

impl Map {
    fn place(&self, vma: u64) -> Option<Place> {
        let vma = u32::try_from(vma).ok()?;
        let [low, high, bank, kind] = vma.to_le_bytes();
        let address = u16::from_le_bytes([low, high]);
        if !in_cart(u32::from(address)) {
            // RAM and hardware symbols have only their bus address.
            return (kind == 0 && bank == 0).then(|| Place::new(address, None));
        }
        let window = u32::from(address) - 0x4000;
        let banks = (self.image_len / BANK_BYTES).max(1);
        let image = match kind {
            1 => Some(u32::from(bank) * BANK_BYTES + window),
            0 if u32::from(address) >= TAIL => Some((banks - 1) * BANK_BYTES + window),
            0 if banks == 1 => Some(window),
            0 => None,
            _ => return None,
        };
        if image.is_some_and(|offset| offset >= self.image_len) {
            return None;
        }
        Some(Place::new(address, image))
    }
}

impl Placement for Map {
    type Place = Place;

    fn symbol(&self, vma: u64, _: bool) -> Option<Place> {
        self.place(vma)
    }

    fn code(&self, vma: u64) -> Option<Place> {
        self.place(vma)
            .filter(|place| in_cart(u32::from(place.address)))
    }
}

impl A5200Symbols {
    /// Import a linked llvm-mos ELF file: its symbol table and DWARF line table.
    /// `image_len` is the length of the cartridge payload.
    ///
    /// # Errors
    /// Files that are no llvm-mos ELF, malformed ELF data and debugger size
    /// limits. A line table that cannot be read is a warning.
    pub fn add_llvm_mos(
        &mut self,
        file: &str,
        bytes: &[u8],
        image_len: u32,
    ) -> Result<Vec<String>, ImportError> {
        if bytes.len() > MAX_BYTES {
            return Err(error(file, ErrorKind::TooLarge));
        }
        if !crate::a2600::is_llvm_mos_elf(bytes) {
            return Err(error(file, ErrorKind::UnknownFormat));
        }
        let parsed = llvm_mos::read(bytes, |_| Map { image_len })
            .map_err(|message| error(file, ErrorKind::Parser(message)))?;
        let rows = parsed
            .rows
            .into_iter()
            .map(|row| RawRow {
                file: row.file,
                line: row.line,
                place: row.place,
                len: row.len,
            })
            .collect();
        let mut warnings: Vec<String> = parsed
            .warnings
            .into_iter()
            .map(|warning| format!("{file}: {warning}"))
            .collect();
        warnings.extend(self.commit(file, parsed.symbols, rows, 0)?);
        Ok(warnings)
    }
}
