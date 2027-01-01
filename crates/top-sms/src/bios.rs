// SPDX-License-Identifier: MPL-2.0
//! BIOS catalogue, hashes and user-BIOS boot/paging (SMS system §3). Citations refer to the numbered references in `crates/top-core/src/sms/mod.rs`. The hash bytes recognise revisions only; recognition is informational.
//!
//! #### 3.1 Physical configurations
//!
//! Image sizes and revision behaviour below come from \[10], its named revision sections and feature table (single-source). MAME lists selectable images for multiple systems including the Brazilian variants. An image size describes the catalogued file. Physical mask-ROM capacity and shipment in a particular board revision need separate identification. `ref: mame@14a711c:src/mame/sega/sms.cpp:1015-1165` (single-source for catalogue associations).
//!
//! | Family / revision | Image size | Selection and validation |
//! |---|---|---|
//! | Mark III | None | Cartridge/card hardware selection. The Japanese SMS instead has an 8 KiB v2.1 BIOS that probes for variation of data lines 2–5 in the first 256 bytes of each slot. |
//! | M404 and v1.0 prototypes | 8 KiB | M404 uses an older identifier at $7FE0 and a vector check. v1.0 uses the Sega header, region and checksum. |
//! | Export v1.3 (Snail Maze) | 8 KiB | Probes Card, Cart, Expansion. See below. |
//! | v2.0 | 8 KiB | Checks for variation in the first 513 bytes. Skips header, region and checksum. |
//! | v2.4 Hang On/Safari Hunt, v3.4 Hang On, v4.4 Missile Defense 3-D | 128 KiB | Validate signature, export region and checksum. All three mishandle the size-$2 checksum range. Built-in game if no slot qualifies. |
//! | Export Alex Kidd / Sonic | 128 / 256 KiB | Both validate signature, region and checksum, including size $2. The catalogue places Alex Kidd in late VA3 PAL model 1, most Master System II and the Brazilian revised model 1 sold as Master System II. It places Sonic in Master System II. `MacDonald` identifies an actual SMS2 running Alex Kidd and an SMS running Snail Maze, without specifying PCB revisions. \[1] §4, lines 263–265 (hw-measured for those hand-offs) |
//! | Korean Gam*Boy II Alex Kidd | 128 KiB | Accepts a slot with any non-$FF byte among its first 16. |
//! | GG | None or 1 KiB | The catalogue identifies BIOS-less VA0, early VA1 with the disabling jumper, and later BIOS-equipped units including Majesco. TMSS probes $02 for GG mode, checks the signature, skips region and checksum, and blanks the display on failure. |
//! | MD with PBC | PLA bootstrap | At cartridge entry the reported values are HL $E001, SP $DFFF and R $04. Stack activity also affects $DFFF and $E000 (the $C000 mirror). The reports differ on the byte left at $C000. \[11], [U-0442] (single-source for entry values) |
//!
//! **Export v1.3 only.** The slot probe executes from RAM and expects the cartridge mapper already to expose the header. Search $7FF0, $3FF0, $1FF0. A missing signature advances to the next slot. A wrong region or checksum after a signature produces the software-error screen. For sizes A/B/C/D the checksum covers offsets zero through $1FEF/$3FEF/$7FEF/$BFEF respectively. For E/F/0/1/2 it covers zero through $7FEF and $8000 through the final byte of the declared 64/128/256/512/1024 KiB range. Compare the low 16 bits of the byte sum. The cartridge hand-off saves the memory-control value at $C000. The rest of the CPU and VDP hand-off state needs its own revision-specific evidence. \[10], “US/European BIOS v1.3” (single-source), \[1] §6 lines 437–456 (single-source for shadow).
//!
//! ##### BIOS hash catalogue
//!
//! Sizes and SHA-256 values were computed from the single uncompressed member of each No-Intro `[BIOS]` archive in the owner's *Sega - Master System - Mark III* and *Sega - Game Gear* sets on 2026-12-07. The final two rows come from the Game Gear set. Both sets list the same `TecToy` menu digest. The USA prototype title omits its version; its member CRC32 ($72BEC693) identifies v1.0 in the [SMS Power! system ROM index](https://www.smspower.org/Games/SegaMasterSystemRom-SMS).
//!
//! | §3.1 revision | No-Intro title | Bytes | SHA-256 |
//! |---|---|---:|---|
//! | Korean Gam*Boy II Alex Kidd | `[BIOS] Alex Kidd in Miracle World (Korea) (En) (Unl)` | 131072 | `57abf3c00c82a8e042ebeb2bfe412adac9ba005e9009845236390de3ee645248` |
//! | Export Alex Kidd | `[BIOS] Alex Kidd in Miracle World (USA, Europe, Brazil) (En)` | 131072 | `0c08e17b0ecc3967e1094f12841fdc97fdcbbf986e3bf9a06b35b69e7d95e4cd` |
//! | Unnamed in §3.1 | `[BIOS] Alex Kidd in Miracle World (World) (Sega Ages)` | 131072 | `aaf39841be10f9cd6908a95a7451c3a0c8ac77125eb412b7a41cad260c888ab5` |
//! | v2.4 Hang On/Safari Hunt | `[BIOS] Hang On & Safari Hunt (USA, Europe, Brazil) (En) (v2.4)` | 131072 | `e9eb04ec80ded8658f765c4eca75cdbe23cbc7d8fed73f9c3db7a868dbf649ff` |
//! | v3.4 Hang On | `[BIOS] Hang On (USA, Europe) (v3.4)` | 131072 | `1a73bc6e1a9973b98432774a1480b3ac1259027a97590d5e67d52745159abbbc` |
//! | v4.4 Missile Defense 3-D | `[BIOS] Missile Defense 3-D (USA, Europe) (v4.4)` | 131072 | `13c0639cc037167f53e6151dbdea013758c3d09a76b064a894bf15c39c0a3897` |
//! | v2.0 | `[BIOS] Sega Master System (Europe) (v2.0)` | 8192 | `1eb16fc06ceaf05651d7cfd69d1713e6ddccc4349a511f6fd17e037d71f9d85b` |
//! | Japanese SMS v2.1 | `[BIOS] Sega Master System (Japan) (v2.1)` | 8192 | `67846e26764bd862f19179294347f7353a4166b62ac4198a5ec32933b7da486e` |
//! | M404 prototype | `[BIOS] Sega Master System (USA) (M404) (Proto)` | 8192 | `2a4371fadb9da65037ccd622adb77fc4c6e9a993ed2034e0e08bc320b4e9b41f` |
//! | v1.0 prototype | `[BIOS] Sega Master System (USA) (Proto)` | 8192 | `cb01de3464797a77b52e82f5f9b05398540df8c1151d31128d49584028589062` |
//! | Unnamed in §3.1 | `[BIOS] Sega Master System (USA) (Store Display Unit)` | 16384 | `6f4e6de10f1d07bda695c629c67457bb0248eeb8ffa0c61a2742b8529274de30` |
//! | Export v1.3 (Snail Maze) | `[BIOS] Sega Master System (USA, Europe) (v1.3)` | 8192 | `477617917a12a30f9f43844909dc2de6e6a617430f5c9a36306c86414a670d50` |
//! | Export Sonic | `[BIOS] Sonic The Hedgehog (Europe)` | 262144 | `c51ec80b7a609c5ee3d203ceee2b602ae4dfb4479caf15dc1d030c40c0364e93` |
//! | Unnamed in §3.1 | `[BIOS] TecToy Master System Evolution Menu (Brazil)` | 98304 | `53d247949e2d781d8bb2b219abc5904962a1b68c14fb323ea7cce01a540b5259` |
//! | GG (TMSS) | `[BIOS] Sega Game Gear (USA)` | 1024 | `8c8a21335038285cfa03dc076100c1f0bfadf3e4ff70796f11f3dfaaab60eee2` |
//! | Unnamed in §3.1 | `[BIOS] TecToy Master System Evolution Menu (Brazil) (Unl)` | 98304 | `53d247949e2d781d8bb2b219abc5904962a1b68c14fb323ea7cce01a540b5259` |
//! #### 3.3 User BIOS boot and paging
//!
//! **Cold-start project choice (PROFILES1).** Before the first BIOS fetch at PC $0000, set AF and SP to $FFFF and initialize the remaining CPU state as in §3.2 step 3. Zero all 8 KiB of WRAM, including the $C000 shadow. Set $3E to $E0 on BIOS-equipped SMS profiles and $A0 on GG. Clear VDP R0–R9, VRAM and CRAM. Start at line 0, dot 0 with RA and the running count both $00 on SMS or both $01 on GG. The first status read has the revision's idle low bits ($1F on SMS, $10 on GG) and clear interrupt and sprite flags. Which cold values repeat on each physical board remains open ([U-0441], [U-0447], `VDP cold-state ledger` (`docs/unknowns/U-0403-sms-vdp-cold-power.md`), unknown).
//!
//! **Paging project choice (PROFILES1).** A BIOS of at most 16 KiB uses the CPU address as its offset. It only responds within its actual length. Larger SMS images use three independent 16 KiB page latches, initially 0/1/2. The first KiB always uses the CPU address. For the rest of each slot, reduce its selected page modulo the number of pages, counting a partial final page, and keep the low 14 address bits. An offset beyond the image leaves the BIOS undriven. Writes to $FFFD/$FFFE/$FFFF select BIOS pages for slots 0/1/2 only while the BIOS is enabled. Disabling it retains the selections. The cartridge sees the same strobes independently when enabled. Which BIOS boards implement these latches, their reset values and their page-bit wiring remains [U-0441] (unknown).
//!
//!
//! [U-0403]: archived source
//! [U-0441]: archived source
//! [U-0442]: archived source
//! [U-0447]: archived source
use alloc::{boxed::Box, string::String};
use core::fmt::Write;
use sha2::{Digest, Sha256};
use top_state::StateError;

use super::board::SmsBoard;

// BIOS hash catalogue (system §3.1; see the module header). Recognition is informational.
const REVISIONS: [(&str, &str); 15] = [
    (
        "57abf3c00c82a8e042ebeb2bfe412adac9ba005e9009845236390de3ee645248",
        "Alex Kidd (Korea)",
    ),
    (
        "0c08e17b0ecc3967e1094f12841fdc97fdcbbf986e3bf9a06b35b69e7d95e4cd",
        "Alex Kidd (export)",
    ),
    (
        "aaf39841be10f9cd6908a95a7451c3a0c8ac77125eb412b7a41cad260c888ab5",
        "Alex Kidd (Sega Ages)",
    ),
    (
        "e9eb04ec80ded8658f765c4eca75cdbe23cbc7d8fed73f9c3db7a868dbf649ff",
        "Hang On & Safari Hunt v2.4",
    ),
    (
        "1a73bc6e1a9973b98432774a1480b3ac1259027a97590d5e67d52745159abbbc",
        "Hang On v3.4",
    ),
    (
        "13c0639cc037167f53e6151dbdea013758c3d09a76b064a894bf15c39c0a3897",
        "Missile Defense 3-D v4.4",
    ),
    (
        "1eb16fc06ceaf05651d7cfd69d1713e6ddccc4349a511f6fd17e037d71f9d85b",
        "Master System v2.0 (Europe)",
    ),
    (
        "67846e26764bd862f19179294347f7353a4166b62ac4198a5ec32933b7da486e",
        "Master System v2.1 (Japan)",
    ),
    (
        "2a4371fadb9da65037ccd622adb77fc4c6e9a993ed2034e0e08bc320b4e9b41f",
        "Master System M404 prototype",
    ),
    (
        "cb01de3464797a77b52e82f5f9b05398540df8c1151d31128d49584028589062",
        "Master System v1.0 prototype",
    ),
    (
        "6f4e6de10f1d07bda695c629c67457bb0248eeb8ffa0c61a2742b8529274de30",
        "Master System Store Display Unit",
    ),
    (
        "477617917a12a30f9f43844909dc2de6e6a617430f5c9a36306c86414a670d50",
        "Master System v1.3 (Snail Maze)",
    ),
    (
        "c51ec80b7a609c5ee3d203ceee2b602ae4dfb4479caf15dc1d030c40c0364e93",
        "Sonic the Hedgehog (Europe)",
    ),
    (
        "53d247949e2d781d8bb2b219abc5904962a1b68c14fb323ea7cce01a540b5259",
        "TecToy Master System Evolution Menu",
    ),
    (
        "8c8a21335038285cfa03dc076100c1f0bfadf3e4ff70796f11f3dfaaab60eee2",
        "Game Gear TMSS (USA)",
    ),
];

fn revision(sha256: &[u8; 32]) -> Option<&'static str> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    REVISIONS.iter().find_map(|(digest, name)| {
        sha256
            .iter()
            .zip(digest.as_bytes().chunks_exact(2))
            .all(|(&byte, pair)| pair == [HEX[usize::from(byte >> 4)], HEX[usize::from(byte & 15)]])
            .then_some(*name)
    })
}

/// Immutable, user-provided firmware. Its bytes are only read by the Z80 bus.
#[derive(Clone)]
pub struct SmsBios {
    board: SmsBoard,
    sha256: [u8; 32],
    bytes: Box<[u8]>,
}

impl SmsBios {
    /// # Errors
    /// Rejects a missing slot, an empty image or an image beyond the slot capacity.
    pub fn new(board: SmsBoard, bytes: Box<[u8]>) -> Result<Self, StateError> {
        let max = board.bios_capacity();
        if board.bios_filename().is_none() || bytes.is_empty() || bytes.len() > max {
            return Err(StateError::Layout);
        }
        Ok(Self {
            board,
            sha256: Sha256::digest(&bytes).into(),
            bytes,
        })
    }

    #[must_use]
    pub const fn board(&self) -> SmsBoard {
        self.board
    }

    #[must_use]
    pub const fn sha256(&self) -> [u8; 32] {
        self.sha256
    }

    /// The size of the image in bytes.
    #[must_use]
    pub const fn size(&self) -> u64 {
        self.bytes.len() as u64
    }

    /// The catalogued revision for these exact bytes, independent of the selected board.
    #[must_use]
    pub fn revision(&self) -> Option<&'static str> {
        revision(&self.sha256)
    }

    /// [`Self::revision`] for the SHA-256 of an image.
    #[must_use]
    pub fn revision_of(sha256: &[u8; 32]) -> Option<&'static str> {
        revision(sha256)
    }

    /// The revision name or a diagnostic identifying an unknown dump.
    #[must_use]
    pub fn notice(&self) -> String {
        Self::notice_of(&self.sha256)
    }

    /// [`Self::notice`] for the SHA-256 of an image.
    #[must_use]
    pub fn notice_of(sha256: &[u8; 32]) -> String {
        if let Some(name) = revision(sha256) {
            return String::from(name);
        }
        let mut text = String::from("Unrecognized BIOS (SHA-256 ");
        for byte in sha256 {
            let _ = write!(text, "{byte:02x}");
        }
        text.push(')');
        text
    }

    #[must_use]
    pub fn read(&self, address: u16, pages: [u8; 3]) -> Option<u8> {
        let address = usize::from(address);
        let offset = if address < 0x400 || self.bytes.len() <= 0x4000 {
            address
        } else {
            // U-0441: use independent Sega page latches for large firmware.
            let page_count = self.bytes.len().div_ceil(0x4000);
            let page = usize::from(*pages.get(address / 0x4000)?) % page_count;
            page * 0x4000 + (address & 0x3fff)
        };
        self.bytes.get(offset).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bios_revision_is_independent_of_the_console_profile() {
        let hash = core::array::from_fn(|i| {
            u8::from_str_radix(&REVISIONS[11].0[i * 2..i * 2 + 2], 16).unwrap()
        });
        let [ntsc, pal] = [SmsBoard::Sms1ExportNtsc, SmsBoard::Sms1ExportPal]
            .map(|board| SmsBios::new(board, alloc::vec![0; 8192].into_boxed_slice()).unwrap());
        assert_ne!(ntsc.board(), pal.board());
        assert_eq!(ntsc.sha256(), pal.sha256());
        // Inject a catalogue digest so the recognition test needs no firmware bytes.
        for bios in [ntsc, pal] {
            let catalogued = SmsBios {
                sha256: hash,
                ..bios
            };
            assert_eq!(
                catalogued.revision(),
                Some("Master System v1.3 (Snail Maze)")
            );
        }
    }

    #[test]
    fn bios_catalogue_matches_exact_bytes_of_a_digest() {
        let hash = core::array::from_fn(|i| {
            u8::from_str_radix(&REVISIONS[11].0[i * 2..i * 2 + 2], 16).unwrap()
        });
        assert_eq!(revision(&hash), Some("Master System v1.3 (Snail Maze)"));
        let mut different = hash;
        different[31] ^= 1;
        assert_eq!(revision(&different), None);
    }
}
