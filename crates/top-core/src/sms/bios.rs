// SPDX-License-Identifier: MPL-2.0
use alloc::{boxed::Box, string::String};
use core::fmt::Write;
use sha2::{Digest, Sha256};
use top_state::StateError;

use super::SmsBoard;

// SMS system spec §3.1, BIOS hash catalogue. Recognition is informational.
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

    /// The catalogued revision for these exact bytes, independent of the selected board.
    #[must_use]
    pub fn revision(&self) -> Option<&'static str> {
        revision(&self.sha256)
    }

    /// The revision name or a diagnostic identifying an unknown dump.
    #[must_use]
    pub fn notice(&self) -> String {
        if let Some(name) = self.revision() {
            return String::from(name);
        }
        let mut text = String::from("Unrecognized BIOS (SHA-256 ");
        for byte in self.sha256 {
            let _ = write!(text, "{byte:02x}");
        }
        text.push(')');
        text
    }

    pub(super) fn read(&self, address: u16, pages: [u8; 3]) -> Option<u8> {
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
