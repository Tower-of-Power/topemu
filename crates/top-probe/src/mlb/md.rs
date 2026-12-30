// SPDX-License-Identifier: MPL-2.0
//! Mega Drive family physical domains for the [MLB grammar](super).
//!
//! These case-sensitive names are TopEmu extensions. Each counts bytes from
//! zero in one physical store, including the SSP1601's word-addressed memories.
//! No bus mirrors, cartridge headers, Word RAM views or active framebuffer
//! selectors participate. Shared stores keep their identity on combined boards.
//! Cartridge 32X uses its adapter keys directly. Both CD boards keep the
//! CD dictionary at 9–14. On 32X CD, adapter storage follows Word RAM.
//! Translate these IDs before validating a name to reject cross-board aliases.
//!
//! References (local contracts, high confidence):
//! - `top-bus/src/observe.rs:128-137,173-187,288-295`, `top-session/src/debug/md_dma.rs:45-49`
//! - `top-session/src/mdcd/debug/cdl.rs:48-59` (CD dictionary)
//! - `top-session/src/mars_debug/dma.rs:102-112` (DREQ FIFO and COMM)
//! - `top-core/src/x32cd/debugger.rs:36-46,65-95`, `top-mcd/src/bios.rs:10`,
//!   `top-core/src/mcd/pcm.rs:14,67`
//! - `top-host-api/src/debug/family/md.rs:267-278` (SVP storage order)

use super::{MlbLabel, parse, write};
use alloc::{collections::BTreeMap, format, string::String, vec::Vec};
use top_bus::observe::{StoreId, mars, mcd};

pub use top_bus::observe::svp::{DRAM, IRAM, IROM, RAM0, RAM1};

// Internal CD label keys follow the native SVP stores. The public CD
// dictionary overlaps cartridge 32X and is translated by mega_cd_key.
pub const BIOS: StoreId = StoreId(25);
pub const PRG: StoreId = StoreId(26);
pub const WORD: StoreId = StoreId(27);
pub const PCM: StoreId = StoreId(28);
pub const BRAM: StoreId = StoreId(29);
pub const BACKUP: StoreId = StoreId(30);

/// Translate an installed standalone Mega CD store to its canonical label key.
#[must_use]
pub fn mega_cd_key(store: StoreId) -> Option<StoreId> {
    Some(match store {
        mcd::BIOS => BIOS,
        mcd::PRG => PRG,
        mcd::BRAM => BRAM,
        mcd::PCM => PCM,
        mcd::BACKUP => BACKUP,
        mcd::WORD => WORD,
        IRAM | IROM | RAM0 | RAM1 | DRAM => store,
        _ if (2..=8).contains(&store.0) => store,
        _ => return None,
    })
}

/// Invert the combined board's adapter relocation. The label-only FIFO
/// and COMM follow the two SH-2 data arrays in the same order as on 32X.
#[must_use]
pub fn x32cd_key(store: StoreId) -> Option<StoreId> {
    if store.0 <= mcd::WORD.0 {
        return mega_cd_key(store);
    }
    let local = StoreId(store.0 - (mcd::WORD.0 + 1 - mars::SDRAM.0));
    (local.0 <= mars::COMM.0).then_some(local)
}

pub const DOMAINS: &[(StoreId, &str)] = &[
    (mars::PROGRAM, "MdPrgRom"),
    (mars::WORK, "MdWorkRam"),
    (mars::SOUND, "MdSoundRam"),
    (StoreId(5), "MdVram"),
    (StoreId(6), "MdCram"),
    (StoreId(7), "MdVsram"),
    (mars::SRAM, "MdSaveRam"),
    (mars::SDRAM, "MarsSdram"),
    (mars::PAGE[0], "MarsFramebuffer0"),
    (mars::PAGE[1], "MarsFramebuffer1"),
    (mars::PALETTE, "MarsPalette"),
    (mars::VECTOR, "MarsVectorRom"),
    (mars::BOOT[0], "MarsMasterBootRom"),
    (mars::BOOT[1], "MarsSlaveBootRom"),
    (mars::ARRAY[0], "MarsMasterDataArray"),
    (mars::ARRAY[1], "MarsSlaveDataArray"),
    (mars::FIFO, "MarsDreqFifo"),
    (mars::COMM, "MarsComm"),
    (BIOS, "McdBios"),
    (PRG, "McdPrgRam"),
    (WORD, "McdWordRam"),
    (PCM, "McdPcmRam"),
    (BRAM, "McdBackupRam"),
    (IRAM, "SvpIram"),
    (IROM, "SvpIrom"),
    (RAM0, "SvpRam0"),
    (RAM1, "SvpRam1"),
    (DRAM, "SvpDram"),
    (BACKUP, "McdBackupCart"),
];

/// Check both directions of the binding before looking at any label rows.
///
/// # Errors
/// Unknown memory type or a different physical store.
pub fn check(store: StoreId, space: &str) -> Result<(), String> {
    if DOMAINS.contains(&(store, space)) {
        Ok(())
    } else {
        Err(format!(
            "Invalid MD MLB domain {space} for store {}",
            store.0
        ))
    }
}

/// Physical annotations have no implied CPU, mapping or occurrence. Keep
/// them separate from symbols used for logical instruction listings.
#[derive(Default)]
pub struct Labels(BTreeMap<StoreId, Vec<MlbLabel>>);

impl Labels {
    /// Replace one store atomically. Other known domains in a mixed file
    /// count as skipped. An unknown domain may be a typo, so fail closed.
    ///
    /// # Errors
    /// Bad domain, range, syntax or quota, or no rows for this store.
    pub fn load(
        &mut self,
        store: StoreId,
        space: &str,
        len: u64,
        text: &str,
    ) -> Result<(usize, usize), String> {
        check(store, space)?;
        let mut rows = parse(text).map_err(|e| format!("{e}"))?;
        let total = rows.len();
        for row in &rows {
            if !DOMAINS.iter().any(|&(_, name)| name == row.space) {
                return Err(format!("Unknown MD MLB domain {}", row.space));
            }
            if row.space == space && u64::from(row.last) >= len {
                return Err(format!("{space} range exceeds the physical store"));
            }
        }
        rows.retain(|row| row.space == space);
        if rows.is_empty() {
            return Err(format!("No {space} labels"));
        }
        let loaded = rows.len();
        rows.sort_unstable();
        rows.dedup();
        let other = self
            .0
            .iter()
            .filter(|(id, _)| **id != store)
            .flat_map(|(_, rows)| rows);
        if other.clone().count() + rows.len() > super::MAX_LABELS
            || write(other.chain(&rows))?.len() > super::MAX_BYTES
        {
            return Err("MD MLB label budget exceeded".into());
        }
        self.0.insert(store, rows);
        Ok((loaded, total - loaded))
    }

    /// # Errors
    /// Wrong domain or a label outside the installed storage.
    pub fn export(&self, store: StoreId, space: &str, len: u64) -> Result<(String, usize), String> {
        check(store, space)?;
        let rows = self.0.get(&store).map_or(&[][..], Vec::as_slice);
        if rows.iter().any(|row| u64::from(row.last) >= len) {
            return Err(format!("{space} range exceeds the physical store"));
        }
        Ok((write(rows)?, rows.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::collections::BTreeSet;

    #[test]
    fn md_mlb_all_stores_are_distinct_and_byte_addressed() {
        let mut labels = Labels::default();
        let mut stores = BTreeSet::new();
        let mut spaces = BTreeSet::new();
        for &(store, space) in DOMAINS {
            assert!(stores.insert(store));
            assert!(spaces.insert(space));
            let text = format!("{space}:0001-0003:Odd:note\\nline\n{space}:0003::last\n");
            assert_eq!(labels.load(store, space, 4, &text), Ok((2, 0)));
            assert_eq!(labels.export(store, space, 4), Ok((text, 2)));
            assert!(labels.export(store, space, 3).is_err());
        }
        assert_eq!(stores.len(), 29);
        for (physical, key) in [
            (mcd::BIOS, BIOS),
            (mcd::PRG, PRG),
            (mcd::BRAM, BRAM),
            (mcd::PCM, PCM),
            (mcd::BACKUP, BACKUP),
            (mcd::WORD, WORD),
        ] {
            assert_eq!(mega_cd_key(physical), Some(key));
            assert_eq!(x32cd_key(physical), Some(key));
            assert_eq!(mega_cd_key(key), None);
        }
        for id in 15..=25 {
            assert_eq!(x32cd_key(StoreId(id)), Some(StoreId(id - 6)));
        }
        assert_eq!(x32cd_key(StoreId(26)), None);
        for (store, space) in [
            (mars::FIFO, "McdBios"),
            (mars::COMM, "McdPrgRam"),
            (WORD, "McdPrgRam"),
            (mars::SDRAM, "McdWordRam"),
            (mars::PAGE[0], "MarsFramebuffer"),
            (RAM0, "SvpRam1"),
            (IROM, "IRAM"),
            (mars::PROGRAM, "MdMemory"),
            (StoreId(0), "MdPrgRom"),
        ] {
            assert!(check(store, space).is_err());
        }
    }

    #[test]
    fn md_mlb_mixed_rows_are_transactional_and_bounds_include_the_last_byte() {
        let mut labels = Labels::default();
        let text = "McdWordRam:3FFFF:Word\nMarsFramebuffer1:0000:Other\n";
        assert_eq!(labels.load(WORD, "McdWordRam", 0x40000, text), Ok((1, 1)));
        for bad in [
            "McdWordRam:0-40000:Long",
            "McdWordRam:0:Good\nBad:0:Bad",
            "McdWordRam:0:Good\nMcdWordRam:?:Error",
            "SvpRam0:0:Wrong",
        ] {
            assert!(labels.load(WORD, "McdWordRam", 0x40000, bad).is_err());
        }
        assert_eq!(
            labels.export(WORD, "McdWordRam", 0x40000).unwrap().0,
            "McdWordRam:3FFFF:Word\n"
        );
    }
}
