// SPDX-License-Identifier: MPL-2.0
//! Odyssey² and Videopac cartridge identification (ADR-0048, plan D8).
//!
//! [`lookup`] resolves the reviewed catalogue and the family's existing
//! inventory together. The latter holds exceptions to the length rule.
//! Its hashes and boards come from MAME's software list `hash/videopac.xml`
//! (CC0-1.0), version 0.289, SHA-256
//! `a7a31e127a30699e251fe28b8c4982dfaf01fe0d4f4a1004161f6308d247effc`, read
//! 2026-12-24. The boards are described in `top-odyssey2` (U-4194).
//!
//! The list also names two factory test cartridges with wiring of their own.
//! They are not here: what that wiring does is not known to this project.
//!
//! One cartridge also carries a 16 KiB serial speech ROM for The Voice
//! (issue #4195, U-4196). That table records digests and lengths only, from
//! MAME's `hash/videopac.xml` (CC0-1.0) at commit
//! `43299ee947b34307404b8c726a19cefd1357d1ad`, SHA-256
//! `a5803c3e323b8f47122c468f28bdf672cf088025104ec1345ba8bc88a38e9108`.

use std::sync::LazyLock;

use top_core::odyssey2::{Board, CARTRIDGE_SPEECH_LEN};

use crate::facts::{Catalogue, ODYSSEY2_REVIEWED, Odyssey2Facts, Table};

pub(crate) const SOURCE: &str = "MAME @ 43299ee947b34307404b8c726a19cefd1357d1ad hash/videopac.xml";

static CATALOGUE: LazyLock<Catalogue> = LazyLock::new(|| Catalogue {
    reviewed: Table::load(ODYSSEY2_REVIEWED.as_bytes()).expect("reviewed Odyssey² catalogue"),
    ..Catalogue::default()
});

/// ADR-0066 role of a cartridge's own serial speech ROM for The Voice.
pub const SPEECH_ROLE: &str = "speech";

/// A serial speech ROM that a cartridge carries for The Voice.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpeechRom {
    /// Lowercase hexadecimal SHA-1 of the speech ROM dump.
    pub sha1: &'static str,
    /// Expected length in bytes.
    pub len: usize,
}

/// The hardware behind a console program.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cartridge {
    /// Cartridge without an additional processor.
    Board(Board),
    /// The program works only with a second processor in the cartridge.
    Module(Module),
}

/// Cartridges with a Z80 of their own (U-4197 for the chess module).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Module {
    /// C7010 chess module.
    Chess,
    /// C7420 home computer module.
    HomeComputer,
}

const CARTRIDGES: [(&str, Cartridge); 6] = [
    (
        "0831c3212a9e0a588a242dcd2b136e350aaceac9",
        Cartridge::Board(Board::DataReadable),
    ),
    (
        "42ad0c57bd16b7f24c242f60b5c0e9988d8dfba8",
        Cartridge::Board(Board::DecodesA10),
    ),
    (
        "60dfc1eea93c25f30d25e549f32f837e22735224",
        Cartridge::Module(Module::HomeComputer),
    ),
    (
        "7162359313f66fe759bdd8a34755a5f62f3cadfb",
        Cartridge::Module(Module::Chess),
    ),
    (
        "7445f4df9017c4d2ea94542d0db335dc18c9d7ed",
        Cartridge::Board(Board::DataReadable),
    ),
    (
        "e9a8996c4fb87120d8620ab8876b90ddb48335db",
        Cartridge::Board(Board::DataReadable),
    ),
];

/// Look up the console program once for both board and attachment checks.
#[must_use]
pub fn lookup(dump: &[u8]) -> Odyssey2Facts<'static> {
    CATALOGUE.odyssey2(dump)
}

/// Known board or module. With no evidence the host falls back to length.
#[must_use]
pub fn identify(dump: &[u8]) -> Option<Cartridge> {
    lookup(dump).board.map(|fact| fact.value)
}

pub(crate) fn find(sha1: &str) -> Option<Cartridge> {
    CARTRIDGES
        .into_iter()
        .find(|&(known, _)| known == sha1)
        .map(|(_, cartridge)| cartridge)
}

/// Cartridges that carry their own serial speech ROM, keyed by the SHA-1 of
/// their program ROM (digests and lengths only, from `hash/videopac.xml` at
/// commit `43299ee947b34307404b8c726a19cefd1357d1ad`).
const SPEECH_ROMS: [(&str, SpeechRom); 1] = [(
    "dfed128d213d4192313f85fe2b8716579c2fc995",
    SpeechRom {
        sha1: "37f33d79ffd1739d7c2f226b010a1eac28d74ca0",
        len: CARTRIDGE_SPEECH_LEN,
    },
)];

/// Look up whether a program ROM carries its own serial speech ROM.
#[must_use]
pub fn speech_rom(dump: &[u8]) -> Option<SpeechRom> {
    lookup(dump).speech_rom.map(|fact| fact.value)
}

pub(crate) fn find_speech(sha1: &str) -> Option<SpeechRom> {
    SPEECH_ROMS
        .into_iter()
        .find(|&(known, _)| known == sha1)
        .map(|(_, speech)| speech)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_holds_sorted_digests_and_only_exceptions() {
        assert!(CARTRIDGES.is_sorted_by(|(a, _), (b, _)| a < b));
        for (sha1, cartridge) in CARTRIDGES {
            assert_eq!(sha1.len(), 40);
            assert!(sha1.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')));
            assert_eq!(find(sha1), Some(cartridge));
        }
        // Lengths on the list: 4 KiB for the first board, 12 KiB for the other.
        for (board, len) in [(Board::DataReadable, 0x1000), (Board::DecodesA10, 0x3000)] {
            assert!(board.accepts(len));
            assert_ne!(Board::from_len(len), Some(board));
        }
    }

    #[test]
    fn a_dump_is_known_by_all_its_bytes() {
        assert_eq!(identify(&[0; 0x1000]), None);
        assert_eq!(find("e9a8996c4fb87120d8620ab8876b90ddb48335d"), None);
    }

    #[test]
    fn the_speech_rom_table_holds_sorted_digests_and_sizes() {
        let is_sha1 =
            |s: &str| s.len() == 40 && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'));
        assert!(SPEECH_ROMS.is_sorted_by(|(a, _), (b, _)| a < b));
        for (program, speech) in SPEECH_ROMS {
            assert!(is_sha1(program));
            assert!(is_sha1(speech.sha1));
            assert!(speech.len > 0 && speech.len <= top_core::odyssey2::CARTRIDGE_SPEECH_MAX_LEN);
            assert_eq!(find_speech(program), Some(speech));
        }
        assert_eq!(speech_rom(&[0; 0x1000]), None);
        assert_eq!(find_speech("dfed128d213d4192313f85fe2b8716579c2fc99"), None);
    }
}
