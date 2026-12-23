// SPDX-License-Identifier: MPL-2.0
//! Mega CD internal backup RAM (BRAM) — battery-backed store behind the gate array.
//! No host formatting is performed: the BIOS memory manager formats the store.
//!
//! # Used in
//!
//! Mega Drive / Genesis with a Mega CD (Sega CD) attachment, in both Mode 1
//! (cartridge boot) and Mode 2 (disc boot) compositions. The optional backup
//! RAM cartridge is a separate store owned by the gate-array decode in
//! `crates/top-mcd/src/gate.rs`.
//!
//! # Overview
//!
//! One 8 KiB store is decoded on the Sub CPU low lane at `$FE0000-$FEFFFF`.
//! It is a property of the CD unit, not of the boot mode or the disc: a Mode 1
//! session uses the same store, keyed by CD BIOS region. Savestates carry the
//! bytes; machine identity binds the persistence key, not the contents.
//!
//! # Register / port map
//!
//! ```text
//! Window      Sub A19-A16 = $E (canonical $FE0000-$FEFFFF, repeated)
//!             Main has no aperture
//! Store       8192 bytes; index = (address mod $4000) div 2
//!             Low lane only: odd-byte and word writes store D7-D0
//!             Even-byte writes change nothing
//! Reads       Low lane: stored byte. High lane: $FF non-strict, stop strict
//! ```
//!
//! # Behaviour and quirks
//!
//! ## 1. Decode and data path
//!
//! ```text
//! | Item | Contract | Evidence |
//! | Window | Sub A19–A16 = `$E` (canonical `$FE0000–$FEFFFF`, repeated with A20–A23 per GA §1). Main has no aperture. | GA §1, H p.15 `official` |
//! | Store | 8,192 bytes. Index = `(address mod $4000) div 2`. The 64 KiB window holds four aliases of the 16 KiB CPU span. | GA §8, K `hw-measured` |
//! | Low-lane write | A byte write to an odd address, or a word write, stores D7–D0 at the index. A longword is two word cycles. | GA §8; G `scd.c:415–431` `consensus` with J |
//! | High-lane write | A byte write to an even address changes nothing. | GA §8, K `hw-measured` |
//! | Low-lane read | The stored byte. | GA §8 |
//! | High-lane read | `$FF` in the non-strict profiles (G `scd.c:399–413`, `single-source`). Strict mode stops with U-0223 on a read that samples the high lane (even-byte read or word read). Writes never stop. | CB §5.1 |
//! | Bus timing | One ordinary Sub bus cycle with no added wait, independent of Word RAM ownership, refresh and the PCM spacing rules. | G maps it as a plain handler (`scd.c:1753–1760`), B as a plain odd-byte buffer with mask `$3FFF` (`segacd.c:1634`), `consensus`. No timing in H. |
//! | Other masters | No CDC DMA destination and no stamp-ASIC path reaches BRAM. | H pp.26–27 destination table `official` (CD) |
//! ```
//!
//! The store is not reset by any reset: power-on loads the persisted image,
//! and SRES, RES0, the forced gate reset and the front-panel reset leave it
//! unchanged (GA §3 "Reset preserves a supplied persistent image";
//! CB §4). G and A never clear BRAM in their reset paths
//! (G `scd.c:1789–1900`; A `mcd.cpp:207–227`), `consensus`.
//!
//! ## 2. State and identity
//!
//! - The 8,192 bytes are a `MemBlock` of class persistent in the C island,
//!   in both Mode 1 and Mode 2 compositions. A Mode 1 (MSU-MD) session uses
//!   the same store: it is a property of the CD unit, not of the boot mode.
//! - Savestates carry the bytes like any other RAM. The machine identity
//!   binds the **persistence key** (§3), not the contents.
//! - Every Sub write that changes a byte is a confirmed-persistence effect
//!   in the C island's effect journal (composition plan, "Backup RAM" row).
//!   A write of the value already stored produces no effect. Reads produce
//!   none. This keeps the existing cartridge save rule: only confirmed
//!   writes reach the host, never speculative ones (ADR-0003, journal).
//!
//! ## 3. Persistence (project design)
//!
//! Decided in the disc-boot contract (`crates/top-core/src/mcd/mod.rs`);
//! restated here with the session and file details.
//!
//! ```text
//! | Item | Contract |
//! | Key | One store per CD BIOS **region** (Japan, USA, Europe). Every disc and every Mode 1 cartridge booted with that region shares it. The key is in the machine identity. A later per-game option keys by content fingerprint instead and changes the identity. |
//! | File format | Exactly 8,192 bytes, byte *i* = store index *i*. No header, no checksum, no byte swap. This is the same byte layout G writes (`libretro/libretro.c:1200–1232`; B allocates the same 8 KiB, `segacd.c:1659`), so a user can copy a file between the two. |
//! | Absent file | Power on with all bytes `$00` (G `scd.c:1786`). The physical blank content is U-0551. Do not create the file until the first confirmed game write, an explicit import, or restoration of a nonzero image. Restoring an all-zero image alone does not create it, regardless of its saved write-generation counter. |
//! | Wrong length | Refuse the load with a message naming the path, actual length and 8,192. Never truncate or pad. |
//! | Formatting | The host never writes a directory into the store. G's frontend does (`libretro/libretro.c:1136–1149`). We do not, because the format is software (GA §8). The BIOS's own memory manager formats it. |
//! | Write-back | Use the session's existing save offer/acknowledge path (`SaveWrite`, `acknowledge_save`). Same atomic file replace, directory fsync and failure reporting as cartridge saves. |
//! | Two stores in Mode 1 | A Mode 1 cartridge with its own battery RAM keeps its `.srm` file. BRAM is a second, independent store with its own offers. Session APIs that today assume one save per session gain a store id (`cartridge`, `cd-bram`). |
//! | Import/export | "Import BRAM" replaces and confirms the whole store at the import cut, including while paused. It refuses a wrong length and is refused through `admit_debug` while integrity mode is on, with a clear message. An admitted import counts as an outside write. |
//! ```
//!
//! The battery file follows the selected timeline. Before a state load, undo load,
//! or other timeline restoration publishes a differing image to an existing
//! regional file, the save worker copies that file's current bytes to
//! `<Saves>/backups/mega-cd-<r>.<timestamp>.brm`. Keep the last ten backups per
//! region. Compare against the actual disk file after earlier pending writes
//! complete; absent or identical files need no backup. Failure to preserve the
//! old file refuses its replacement and reports the regional BRAM path. Both
//! headless and desktop use the configured shared `<Saves>` directory, and derive
//! the regional filename from the mounted BIOS identity.
//!
//! File names are given in `crates/top-content/src/firmware.rs`.
//!
//!
//! ## 4. Tests
//!
//! ```text
//! | # | Test | Discriminator |
//! | B1 | Authored Sub program writes index *i* through each alias with distinct values, reads back through every alias. | An alias decoded as a separate store, or a modulus other than `$4000`, fails. |
//! | B2 | Even-byte write, word write, longword write and odd-byte write into the same index. | A high-lane write that changes the store fails. A word write that keeps the old low byte fails. |
//! | B3 | Non-strict high-lane byte and word reads return `$FF` in the high byte. Strict: the same reads stop with U-0223 before any effect, and replay from the cut. | |
//! | B4 | Persistence round trip: write, confirm, export, power on a fresh machine with the image, read back. Absent file gives zeros and creates no file before the first write. Wrong length is refused. | Speculative publication (a write in an unconfirmed field reaching the host) fails, as in the cartridge save tests. |
//! | B5 | Seed the complete store in both boot modes. Authored Main/Sub CPU bus writes exercise SRES, RES0 and forced gate reset, with real Sub BRAM reads afterward. Submit the real front-panel reset pulse and verify Main restarted through its vectors. The complete store survives all four paths. | |
//! | B6 | Mode 1 session with a battery-RAM cartridge: both stores persist independently. | Offers merged into one file fail. |
//! | B7 | Exact-cut gate: Play vs Global Exact with a cut between a BRAM write's grant and effect, and across save/load. | |
//! ```
//!
//!
//! # Known unknowns
//!
//! - U-0223 — high-lane read value (and backup-cartridge mirrors/protection).
//! - U-0551 — blank-store (never-written / battery-dead) initial content; the adopted power-on fill of an absent file is all `$00`.
//!
//! # References
//!
//! 1. **H** — Sega *Mega-CD Hardware Manual* v1.0, printed pages (gate-array evidence key, `crates/top-mcd/src/gate.rs` References).
//! 2. **K** — mcd-verificator, `hw-measured` for the cases it asserts (gate-array References).
//! 3. Genesis Plus GX at `2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0`, `core/cd_hw/scd.c`, `libretro/libretro.c` (`single-source` where noted).
//! 4. `BlastEm` at `1935a96634f89ff43ee43bcdbeb1d7257c70afdb`, `segacd.c`.
//! 5. ares at `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`, `ares/md/mcd/`.
//! 6. Gate-array and disc-boot contracts now in `crates/top-mcd/src/gate.rs` and `crates/top-core/src/mcd/mod.rs` (their citations and confidence apply).
use crate::gate::Unknown;
use top_bus::CycleReq;
use top_state::{MemBlock, MemClass, MemId};

pub const CD_BRAM_LEN: usize = 8192;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CdBramError {
    pub actual: usize,
}

pub fn power() -> MemBlock {
    MemBlock::new(
        MemId {
            path: *b"scd ",
            key: 5,
        },
        MemClass::Durable,
        CD_BRAM_LEN,
    )
}

pub fn access(
    ram: &mut MemBlock,
    generation: &mut u64,
    req: &CycleReq,
    strict: bool,
) -> Result<u16, Unknown> {
    let (high, low) = req.strobes();
    if strict && high && !req.kind.is_write() {
        return Err(Unknown::BackupRam);
    }
    let index = (req.addr as usize & 0x3fff) / 2;
    let old = ram.bytes()[index];
    if req.kind.is_write() && low && old != req.data.to_le_bytes()[0] {
        assert!(ram.set(index, req.data.to_le_bytes()[0]));
        *generation = generation.wrapping_add(1);
    }
    Ok(0xff00 | u16::from(old))
}

/// Replace the whole store. The generation counts changed imports only.
pub fn import(ram: &mut MemBlock, generation: &mut u64, bytes: &[u8]) -> Result<(), CdBramError> {
    if bytes.len() != CD_BRAM_LEN {
        return Err(CdBramError {
            actual: bytes.len(),
        });
    }
    if ram.bytes() != bytes {
        *generation = generation.wrapping_add(1);
    }
    assert!(ram.write(0, bytes));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{CD_BRAM_LEN, CdBramError, access, import, power};
    use crate::gate::Unknown;
    use top_bus::{CycleKind, CycleReq, Size};
    use top_state::MemBlock;

    fn cycle(addr: u32, size: Size, write: Option<u16>) -> CycleReq {
        CycleReq {
            kind: if write.is_some() {
                CycleKind::Write
            } else {
                CycleKind::Read
            },
            addr,
            size,
            data: u32::from(write.unwrap_or(0)),
            ..CycleReq::default()
        }
    }

    fn read(ram: &mut MemBlock, addr: u32) -> u16 {
        let mut generation = 0;
        let value = access(ram, &mut generation, &cycle(addr, Size::Byte, None), true);
        assert_eq!(generation, 0);
        value.unwrap()
    }

    #[test]
    fn odd_lane_store_aliases_every_16k_and_counts_changed_writes() {
        let (mut ram, mut generation) = (power(), 0);
        assert_eq!(ram.bytes(), [0; CD_BRAM_LEN]);
        for (addr, size, data, expected) in [
            (0xfe_0003, Size::Byte, 0x5a, 1),
            (0xfe_0003, Size::Byte, 0x5a, 1), // The same byte again is no change.
            (0xfe_0002, Size::Byte, 0x77, 1), // The even lane is not connected.
            (0xfe_4005, Size::Byte, 0x3c, 2), // Next 16 KiB image.
            (0xfe_0006, Size::Word, 0x12a5, 3),
        ] {
            let req = cycle(addr, size, Some(data));
            access(&mut ram, &mut generation, &req, true).unwrap();
            assert_eq!(generation, expected, "{addr:06x}");
        }
        assert_eq!(ram.bytes()[..4], [0, 0x5a, 0x3c, 0xa5]);
        assert_eq!(read(&mut ram, 0xfe_4003), 0xff5a);
        assert_eq!(read(&mut ram, 0xfe_0005), 0xff3c);
    }

    #[test]
    fn strict_mode_refuses_the_unmeasured_high_lane() {
        let (mut ram, mut generation) = (power(), 0);
        let req = cycle(0xfe_0000, Size::Word, None);
        assert_eq!(
            access(&mut ram, &mut generation, &req, true),
            Err(Unknown::BackupRam)
        );
        assert_eq!(access(&mut ram, &mut generation, &req, false), Ok(0xff00));
    }

    #[test]
    fn import_checks_the_length_and_counts_changed_images() {
        let (mut ram, mut generation) = (power(), u64::MAX);
        assert_eq!(
            import(&mut ram, &mut generation, &[1; CD_BRAM_LEN - 1]),
            Err(CdBramError {
                actual: CD_BRAM_LEN - 1
            })
        );
        import(&mut ram, &mut generation, &[0; CD_BRAM_LEN]).unwrap();
        assert_eq!((ram.bytes()[0], generation), (0, u64::MAX));
        import(&mut ram, &mut generation, &[1; CD_BRAM_LEN]).unwrap();
        assert_eq!((ram.bytes()[0], generation), (1, 0));
    }
}
