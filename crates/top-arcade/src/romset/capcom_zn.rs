// SPDX-License-Identifier: MPL-2.0
//! Capcom ZN-1 sets: the motherboard, and the ROMs that each game board
//! carries.
//!
//! # Overview
//! A game is a Sony motherboard with a Capcom game board on it. The
//! motherboard has the vendor BIOS and a security chip. The game board has the
//! program of the country, the game data, the ROMs of the sound section and a
//! second security chip. How the processor sees the board is in \[2].
//!
//! # Region map
//! Lengths in bytes. Every load is in the byte order of the device that reads
//! it. Single-source \[1].
//!
//! ```text
//! MainCpu          080000  vendor BIOS, motherboard
//! MOTHERBOARD_KEY       8  CAT702 of the licensee, motherboard
//! COUNTRY          080000  program of the country, socket 2H
//! DATA             varies  game data, sockets 3H 4H 5H 2K 3K 4K in order
//! AudioCpu         040000  Z80 program, sockets 2E and 3E
//! Samples          400000  QSound samples, socket 3B, words swapped
//! GAME_KEY              8  CAT702 of the game, game board
//! DEVICE           006000  DSP16A program of the QSound device
//! ```
//!
//! # Behaviour and quirks
//! 1. A data socket takes a 4 MiB or a 2 MiB ROM. With 2 MiB ROMs, two
//!    sockets share the 4 MiB of one page. The length of [`DATA`] is the end
//!    of the last ROM, and the board decides what follows it.
//! 2. The second revision of Battle Arena Toshinden 2 has the same data in
//!    fewer ROMs, so it cannot replace the ROMs of its parent one by one. It
//!    has a complete recipe and shares only the archive.
//! 3. Gallop Racer has no ROM in the three sound sockets, which was checked on
//!    a board \[1]. Their regions read FF, and [`GameBoardSet::sound`] tells
//!    the driver.
//! 4. All listed games take the Japanese BIOS. The comparison also has an
//!    English one with debug functions. It stays outside the recipe until a
//!    BIOS can be selected.
//!
//! # Known unknowns
//! The program of the input microcontroller (NEC 78081, 8 KiB) was never read
//! out \[1], so that the recipe does not ask for it.
//!
//! # References
//! - \[1] MAME 7713cf7196a5f412c206117ce2c0d01320e5379f,
//!   `src/mame/sony/zn.cpp:3375–3823` (names, lengths, places, CRC-32 and
//!   SHA-1) and `:5984–6001` (titles, motherboards and panels).
//! - \[2] `docs/research/psx-arcade/README.md` §5, "Capcom ZN-1 and ZN-2".
//! - `observed`: archives of all these sets hold each ROM with the length,
//!   CRC-32 and SHA-1 listed here.

use super::{LoadOp, RegionId, RomEntry, RomFlags, RomRegion, RomSetDef, cps2::QSOUND, sha1};

mod diagnostic;
#[cfg(test)]
mod tests;

pub use diagnostic::{DIAGNOSTIC, members as diagnostic_members};

/// The eight bytes of the security chip on the motherboard.
pub const MOTHERBOARD_KEY: RegionId = RegionId::Other(2);
/// The eight bytes of the security chip on the game board.
pub const GAME_KEY: RegionId = RegionId::Other(3);
/// Program of the country.
pub const COUNTRY: RegionId = RegionId::Other(4);
/// Game data, from the first byte of the first socket.
pub const DATA: RegionId = RegionId::Other(5);

const MIB: usize = 1 << 20;
const PROGRAM: usize = 0x8_0000;
const KEY: usize = 8;
const SOUND_PROGRAM: usize = 0x2_0000;

/// The Sony motherboard under the game board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Motherboard {
    /// 1 MiB of video memory.
    Coh1000c,
    /// 2 MiB of video memory.
    Coh1002c,
}

/// Controls that the cabinet connects.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Panel {
    /// Two players with six buttons each.
    SixButtons,
    /// Two players with four buttons each.
    FourButtons,
    /// One player with the buttons of the motherboard only.
    OnePlayer,
}

/// One game: its board, and what stands around it.
#[derive(Debug)]
pub struct GameBoardSet {
    pub title: &'static str,
    pub motherboard: Motherboard,
    pub panel: Panel,
    /// The sockets of the sound section have ROMs.
    pub sound: bool,
    pub set: RomSetDef,
}

/// Every game of this catalogue.
#[rustfmt::skip]
pub const GAMES: &[&GameBoardSet] = &[
    &TS2, &TS2U, &TS2UA, &TS2J, &TS2JA, &STARGLAD, &STARGLADJ, &GLPRACR, &GLPRACRJ,
    &SFEX, &SFEXU, &SFEXA, &SFEXJ, &SFEXP, &SFEXPU1, &SFEXPJ, &SFEXPJ1,
];

const fn rom(
    (region, offset, length): (RegionId, usize, usize),
    name: &'static str,
    crc32: u32,
    hash: &[u8; 40],
) -> RomEntry {
    RomEntry {
        name,
        region,
        offset,
        length,
        sha1: sha1(hash),
        crc32,
        op: LoadOp::Raw,
        flags: RomFlags::NONE,
    }
}

const fn country(name: &'static str, crc32: u32, hash: &[u8; 40]) -> RomEntry {
    rom((COUNTRY, 0, PROGRAM), name, crc32, hash)
}

/// A 2 MiB ROM at `mib` MiB.
const fn data2(mib: usize, name: &'static str, crc32: u32, hash: &[u8; 40]) -> RomEntry {
    rom((DATA, mib * MIB, 2 * MIB), name, crc32, hash)
}

/// A 4 MiB ROM at `mib` MiB.
const fn data4(mib: usize, name: &'static str, crc32: u32, hash: &[u8; 40]) -> RomEntry {
    rom((DATA, mib * MIB, 4 * MIB), name, crc32, hash)
}

/// Sound program in socket 2E (0) or 3E (1).
const fn program(socket: usize, name: &'static str, crc32: u32, hash: &[u8; 40]) -> RomEntry {
    let place = (RegionId::AudioCpu, socket * SOUND_PROGRAM, SOUND_PROGRAM);
    rom(place, name, crc32, hash)
}

const fn samples(name: &'static str, crc32: u32, hash: &[u8; 40]) -> RomEntry {
    RomEntry {
        op: LoadOp::Word16Swap,
        ..rom((RegionId::Samples, 0, 4 * MIB), name, crc32, hash)
    }
}

const fn key(name: &'static str, crc32: u32, hash: &[u8; 40]) -> RomEntry {
    rom((GAME_KEY, 0, KEY), name, crc32, hash)
}

const fn region(id: RegionId, length: usize) -> RomRegion {
    RomRegion {
        id,
        length,
        erased: 0xff,
    }
}

/// Sockets of a game board whose data ends at `mib` MiB.
const fn regions(mib: usize) -> [RomRegion; 5] {
    [
        region(COUNTRY, PROGRAM),
        region(DATA, mib * MIB),
        region(RegionId::AudioCpu, 2 * SOUND_PROGRAM),
        region(RegionId::Samples, 4 * MIB),
        region(GAME_KEY, KEY),
    ]
}

/// The Capcom motherboard, with the Japanese BIOS.
#[rustfmt::skip]
pub const COH1000C: RomSetDef = RomSetDef {
    regions: &[region(RegionId::MainCpu, PROGRAM), region(MOTHERBOARD_KEY, KEY)],
    entries: &[
        rom((RegionId::MainCpu, 0, PROGRAM), "m534002c-13.ic353", 0x5003_3af6, b"486d92ff6c7f1e54f8e0ef41cd9116eca0e10e1a"),
        rom((MOTHERBOARD_KEY, 0, KEY), "cp01.ic652", 0xbb7b_a033, b"966f3aee5d00e1312c455f855915d621e6cb0672"),
    ],
    ..RomSetDef::empty("coh1000c")
};

/// Battle Arena Toshinden 2 (Europe 951124).
#[rustfmt::skip]
pub const TS2: GameBoardSet = GameBoardSet {
    title: "Battle Arena Toshinden 2 (Europe 951124)",
    motherboard: Motherboard::Coh1000c,
    panel: Panel::SixButtons,
    sound: true,
    set: RomSetDef {
        bios_sets: &[COH1000C.set_name],
        device_sets: &[QSOUND.set_name],
        regions: &regions(14),
        entries: &[
            country("ts2e_04.2h", 0x7a3b_535f, b"f17f0dad81e50a7f4ccd042a26af1d472df4785f"),
            data4(0, "ts2-05m.3h", 0x7f42_28e2, b"3690a76d19d97e55bc7b05a8456328697cfd7a77"),
            data2(4, "ts2-06m.4h", 0x67be_6797, b"521f69439ba7666f54d1008a291f3391f3a16499"),
            data2(6, "ts2-07m.5h", 0xdb73_e2b8, b"239243f44c41df765789c14cc4036bb02e2ab373"),
            data2(8, "ts2-08m.2k", 0x01a4_8431, b"6e395af726da91909e07dac25bb9b70b3ccebd4e"),
            data2(10, "ts2-09m.3k", 0x83f4_08de, b"415787c4dca604dd5611e16936a0ffa981dedf78"),
            data2(12, "ts2-10m.4k", 0xad90_679a, b"19dd30764f892ee7f89c78ccbccdaf4d6b0e6e09"),
            program(0, "ts2_02.2e", 0x2f45_c461, b"513b6b9b5a2f7c567c30c958e0e13834cd9bd266"),
            samples("ts2-01m.3b", 0xd7a5_05e0, b"f1b0cdea712101f695bd326eccd753eb79a07490"),
            key("cp02", 0x40b0_b697, b"a8ee10fc9c0257de0a9ed0db29ea08afe900405f"),
        ],
        ..RomSetDef::empty("ts2")
    },
};

/// Battle Arena Toshinden 2 (USA 951124).
#[rustfmt::skip]
pub const TS2U: GameBoardSet = GameBoardSet {
    title: "Battle Arena Toshinden 2 (USA 951124)",
    motherboard: Motherboard::Coh1000c,
    panel: Panel::SixButtons,
    sound: true,
    set: RomSetDef {
        parent: Some("ts2"),
        entries: &[
            country("ts2u_04.2h", 0xddb5_2e7c, b"e77891abae7681d911ef6eba2e0920d81433ebe6"),
        ],
        ..RomSetDef::empty("ts2u")
    },
};

/// Battle Arena Toshinden 2 (USA 951124, 32Mb mask ROMs).
#[rustfmt::skip]
pub const TS2UA: GameBoardSet = GameBoardSet {
    title: "Battle Arena Toshinden 2 (USA 951124, 32Mb mask ROMs)",
    motherboard: Motherboard::Coh1000c,
    panel: Panel::SixButtons,
    sound: true,
    set: RomSetDef {
        archive_parent: Some("ts2"),
        bios_sets: &[COH1000C.set_name],
        device_sets: &[QSOUND.set_name],
        regions: &regions(14),
        entries: &[
            country("ts2u_04.2h", 0xddb5_2e7c, b"e77891abae7681d911ef6eba2e0920d81433ebe6"),
            data4(0, "ts2-05m.3h", 0x7f42_28e2, b"3690a76d19d97e55bc7b05a8456328697cfd7a77"),
            data4(4, "ts2-06m", 0xcd7e_0a27, b"325b5f2e653cdea07cddc9d20d12b5ab50dca949"),
            data4(8, "ts2-08m", 0xb1f7_f115, b"3f416d2aac07aa73a99593b5a21b047da60cea6a"),
            data2(12, "ts2-10m.4k", 0xad90_679a, b"19dd30764f892ee7f89c78ccbccdaf4d6b0e6e09"),
            program(0, "ts2_02.2e", 0x2f45_c461, b"513b6b9b5a2f7c567c30c958e0e13834cd9bd266"),
            samples("ts2-01m.3b", 0xd7a5_05e0, b"f1b0cdea712101f695bd326eccd753eb79a07490"),
            key("cp02", 0x40b0_b697, b"a8ee10fc9c0257de0a9ed0db29ea08afe900405f"),
        ],
        ..RomSetDef::empty("ts2ua")
    },
};

/// Battle Arena Toshinden 2 (Japan 951124).
#[rustfmt::skip]
pub const TS2J: GameBoardSet = GameBoardSet {
    title: "Battle Arena Toshinden 2 (Japan 951124)",
    motherboard: Motherboard::Coh1000c,
    panel: Panel::SixButtons,
    sound: true,
    set: RomSetDef {
        parent: Some("ts2"),
        entries: &[
            country("ts2j_04.2h", 0x4aba_8c5e, b"a56001bf50bfc1b03036e88ae1febd1aac8c63c0"),
        ],
        ..RomSetDef::empty("ts2j")
    },
};

/// Battle Arena Toshinden 2 (Japan 951124, 32Mb mask ROMs).
#[rustfmt::skip]
pub const TS2JA: GameBoardSet = GameBoardSet {
    title: "Battle Arena Toshinden 2 (Japan 951124, 32Mb mask ROMs)",
    motherboard: Motherboard::Coh1000c,
    panel: Panel::SixButtons,
    sound: true,
    set: RomSetDef {
        archive_parent: Some("ts2"),
        bios_sets: &[COH1000C.set_name],
        device_sets: &[QSOUND.set_name],
        regions: &regions(14),
        entries: &[
            country("ts2j_04.2h", 0x4aba_8c5e, b"a56001bf50bfc1b03036e88ae1febd1aac8c63c0"),
            data4(0, "ts2-05m.3h", 0x7f42_28e2, b"3690a76d19d97e55bc7b05a8456328697cfd7a77"),
            data4(4, "ts2-06m", 0xcd7e_0a27, b"325b5f2e653cdea07cddc9d20d12b5ab50dca949"),
            data4(8, "ts2-08m", 0xb1f7_f115, b"3f416d2aac07aa73a99593b5a21b047da60cea6a"),
            data2(12, "ts2-10m.4k", 0xad90_679a, b"19dd30764f892ee7f89c78ccbccdaf4d6b0e6e09"),
            program(0, "ts2_02.2e", 0x2f45_c461, b"513b6b9b5a2f7c567c30c958e0e13834cd9bd266"),
            samples("ts2-01m.3b", 0xd7a5_05e0, b"f1b0cdea712101f695bd326eccd753eb79a07490"),
            key("cp02", 0x40b0_b697, b"a8ee10fc9c0257de0a9ed0db29ea08afe900405f"),
        ],
        ..RomSetDef::empty("ts2ja")
    },
};

/// Star Gladiator Episode I: Final Crusade (USA 960627).
#[rustfmt::skip]
pub const STARGLAD: GameBoardSet = GameBoardSet {
    title: "Star Gladiator Episode I: Final Crusade (USA 960627)",
    motherboard: Motherboard::Coh1000c,
    panel: Panel::FourButtons,
    sound: true,
    set: RomSetDef {
        bios_sets: &[COH1000C.set_name],
        device_sets: &[QSOUND.set_name],
        regions: &regions(24),
        entries: &[
            country("ps1u_04.2h", 0x121f_b234, b"697d18d37afd95f302b40a5a6a78d8c92a41ea73"),
            data4(0, "ps1-05m.3h", 0x8ad7_2c4f, b"c848c37eb5365000b4d4720b5c08d89ddd8e2c33"),
            data4(4, "ps1-06m.4h", 0x95d8_ed61, b"e9f259d589dc38a8321a6fea1f5dac741cadc0ff"),
            data4(8, "ps1-07m.5h", 0xc067_52db, b"0884b308e9cd9dde8660b422bc8fec9a362bcb52"),
            data4(12, "ps1-08m.2k", 0x381f_9ded, b"b7878a90740f5b3c5881ac7d46e2b84b18727337"),
            data4(16, "ps1-09m.3k", 0xbd89_4812, b"9f0c3365e685a53ae793f4a256a6c177a843a424"),
            data4(20, "ps1-10m.4k", 0xff80_c18a, b"8d01717eed6ec1f508fe7c445da941fb84ef7d22"),
            program(0, "ps1_02a.2e", 0xb854_df92, b"ea71a613b5b19ec7e9c6e342e7743d320582a6bb"),
            program(1, "ps1_03a.3e", 0xa256_2fbb, b"3de02a4aa7ea620961ca2a5c331f38134033db79"),
            samples("ps1-01m.3b", 0x0bfb_17aa, b"cf4482785a2a33ad814c8b1461c5bc8e8e027895"),
            key("cp03", 0x2797_0400, b"b240e3587d39315840c7471a0e97d7cd8275886c"),
        ],
        ..RomSetDef::empty("starglad")
    },
};

/// Star Gladiator Episode I: Final Crusade (Japan 960627).
#[rustfmt::skip]
pub const STARGLADJ: GameBoardSet = GameBoardSet {
    title: "Star Gladiator Episode I: Final Crusade (Japan 960627)",
    motherboard: Motherboard::Coh1000c,
    panel: Panel::FourButtons,
    sound: true,
    set: RomSetDef {
        parent: Some("starglad"),
        entries: &[
            country("ps1j_04.2h", 0xf865_006d, b"6abb476777a4309b1a60f12e6313c051db195808"),
        ],
        ..RomSetDef::empty("stargladj")
    },
};

/// Gallop Racer (English Ver 10.17.K).
#[rustfmt::skip]
pub const GLPRACR: GameBoardSet = GameBoardSet {
    title: "Gallop Racer (English Ver 10.17.K)",
    motherboard: Motherboard::Coh1000c,
    panel: Panel::OnePlayer,
    sound: false,
    set: RomSetDef {
        bios_sets: &[COH1000C.set_name],
        device_sets: &[QSOUND.set_name],
        regions: &regions(12),
        entries: &[
            country("gra_ep-eng.2h", 0xf3ab_9c85, b"ce9d5d0406a6854975d5c71935fe917706334429"),
            data4(0, "gra-05m.3h", 0x7805_3700, b"38727c8cc34bb57b7b7e73041e382fb0361f184e"),
            data4(4, "gra-06m.4h", 0xd73b_392b, b"241ddf474cea035e81a2abc580d3c0395ee925bb"),
            data4(8, "gra-07m.5h", 0xacae_fe3a, b"32d596b0f975e1558fa7929c3166d8dad40a1c80"),
            key("cp05", 0xae93_0900, b"01fd03487943e21e3634285ef50107c6c2c4f6ca"),
        ],
        ..RomSetDef::empty("glpracr")
    },
};

/// Gallop Racer (Japanese Ver 9.01.12).
#[rustfmt::skip]
pub const GLPRACRJ: GameBoardSet = GameBoardSet {
    title: "Gallop Racer (Japanese Ver 9.01.12)",
    motherboard: Motherboard::Coh1000c,
    panel: Panel::OnePlayer,
    sound: false,
    set: RomSetDef {
        parent: Some("glpracr"),
        entries: &[
            country("gpaj_04.2h", 0x53bf_551c, b"320632b5010630cee4c5ccb1578d5ee6d2754632"),
        ],
        ..RomSetDef::empty("glpracrj")
    },
};

/// Street Fighter EX (Europe 961219).
#[rustfmt::skip]
pub const SFEX: GameBoardSet = GameBoardSet {
    title: "Street Fighter EX (Europe 961219)",
    motherboard: Motherboard::Coh1002c,
    panel: Panel::SixButtons,
    sound: true,
    set: RomSetDef {
        bios_sets: &[COH1000C.set_name],
        device_sets: &[QSOUND.set_name],
        regions: &regions(24),
        entries: &[
            country("sfee_04a.2h", 0x092c_fa2e, b"8af38a3f4f89f661233995a672faf486e71b79bc"),
            data4(0, "sfe-05m.3h", 0xeab7_81fe, b"205476cb72c8dac915e140fb32243dfc5d209ba4"),
            data4(4, "sfe-06m.4h", 0x999d_e60c, b"092882698c411fc5c3bcb43105bf1886f94b8e40"),
            data4(8, "sfe-07m.5h", 0x7611_7b0a, b"027233199170fa6e5b32f28da2031638c6d3d14a"),
            data4(12, "sfe-08m.2k", 0xa36b_bec5, b"fa22ea50d4d8bed2ded97a346f61b2f5f68769b9"),
            data4(16, "sfe-09m.3k", 0x62c4_24cc, b"ea19c49b486473b150dbf8541286e225655496db"),
            data4(20, "sfe-10m.4k", 0x8379_1a8b, b"534969797640834ca692c11d0ce7c3a060fc7e4b"),
            program(0, "sfe_02.2e", 0x1908_475c, b"99f68cff2d92f5697eec0846201f6fb317d5dc08"),
            program(1, "sfe_03.3e", 0x95c1_e2e0, b"383bbe9613798a3ac6944d18768280a840994e40"),
            samples("sfe-01m.3b", 0xf5af_ff0d, b"7f9ac32ba0a3d9c6fef367e36a92d47c9ac1feb3"),
            key("cp04", 0xe0dc_24ae, b"17d6e3dc11308195f4c46a6cd8093db9eaf584e5"),
        ],
        ..RomSetDef::empty("sfex")
    },
};

/// Street Fighter EX (USA 961219).
#[rustfmt::skip]
pub const SFEXU: GameBoardSet = GameBoardSet {
    title: "Street Fighter EX (USA 961219)",
    motherboard: Motherboard::Coh1002c,
    panel: Panel::SixButtons,
    sound: true,
    set: RomSetDef {
        parent: Some("sfex"),
        entries: &[
            country("sfeu_04b.2h", 0xde02_bd29, b"62a88a30f73db661f5b98fc7e2d34d51acb965cc"),
        ],
        ..RomSetDef::empty("sfexu")
    },
};

/// Street Fighter EX (Asia 961219).
#[rustfmt::skip]
pub const SFEXA: GameBoardSet = GameBoardSet {
    title: "Street Fighter EX (Asia 961219)",
    motherboard: Motherboard::Coh1002c,
    panel: Panel::SixButtons,
    sound: true,
    set: RomSetDef {
        parent: Some("sfex"),
        entries: &[
            country("sfea_04a.2h", 0x0824_7bd4, b"07f356ef2827b3fbd0bfaf2010915315d9d60ef1"),
        ],
        ..RomSetDef::empty("sfexa")
    },
};

/// Street Fighter EX (Japan 961130).
#[rustfmt::skip]
pub const SFEXJ: GameBoardSet = GameBoardSet {
    title: "Street Fighter EX (Japan 961130)",
    motherboard: Motherboard::Coh1002c,
    panel: Panel::SixButtons,
    sound: true,
    set: RomSetDef {
        parent: Some("sfex"),
        entries: &[
            country("sfej_04.2h", 0xea10_0607, b"27ef8c619804999d32d14fcc5ec783c057b4dc73"),
        ],
        ..RomSetDef::empty("sfexj")
    },
};

/// Street Fighter EX Plus (USA 970407).
#[rustfmt::skip]
pub const SFEXP: GameBoardSet = GameBoardSet {
    title: "Street Fighter EX Plus (USA 970407)",
    motherboard: Motherboard::Coh1002c,
    panel: Panel::SixButtons,
    sound: true,
    set: RomSetDef {
        bios_sets: &[COH1000C.set_name],
        device_sets: &[QSOUND.set_name],
        regions: &regions(24),
        entries: &[
            country("sfpu_04a.2h", 0x4617_adc2, b"200307904349ad7e5d7d76d8c904b6b10424c7ef"),
            data4(0, "sfp-05m.3h", 0xac7d_cc5e, b"216de2de691a9bd7982d5d6b5b1e3e35ff381a2f"),
            data4(4, "sfp-06m.4h", 0x1d50_4758, b"bd56141aba35dbb5b318445ba5db12eff7442221"),
            data4(8, "sfp-07m.5h", 0x0f58_5f30, b"24ffdbc360f8eddb702905c99d315614327861a7"),
            data4(12, "sfp-08m.2k", 0x65ea_bc61, b"bbeb3bcd8dd8f7f88ed82412a81134a3d6f6ffd9"),
            data4(16, "sfp-09m.3k", 0x15f8_b71e, b"efb28fbe750f443550ee9718385355aae7e858c9"),
            data4(20, "sfp-10m.4k", 0xc1ec_f652, b"616e14ff63d38272730c810b933a6b3412e2da17"),
            program(0, "sfe_02.2e", 0x1908_475c, b"99f68cff2d92f5697eec0846201f6fb317d5dc08"),
            program(1, "sfe_03.3e", 0x95c1_e2e0, b"383bbe9613798a3ac6944d18768280a840994e40"),
            samples("sfe-01m.3b", 0xf5af_ff0d, b"7f9ac32ba0a3d9c6fef367e36a92d47c9ac1feb3"),
            key("cp04", 0xe0dc_24ae, b"17d6e3dc11308195f4c46a6cd8093db9eaf584e5"),
        ],
        ..RomSetDef::empty("sfexp")
    },
};

/// Street Fighter EX Plus (USA 970311).
#[rustfmt::skip]
pub const SFEXPU1: GameBoardSet = GameBoardSet {
    title: "Street Fighter EX Plus (USA 970311)",
    motherboard: Motherboard::Coh1002c,
    panel: Panel::SixButtons,
    sound: true,
    set: RomSetDef {
        parent: Some("sfexp"),
        entries: &[
            country("sfpu_04.2h", 0x305e_4ec0, b"0df9572d7fc1bbc7131483960771d016fa5487a5"),
        ],
        ..RomSetDef::empty("sfexpu1")
    },
};

/// Street Fighter EX Plus (Japan 970407).
#[rustfmt::skip]
pub const SFEXPJ: GameBoardSet = GameBoardSet {
    title: "Street Fighter EX Plus (Japan 970407)",
    motherboard: Motherboard::Coh1002c,
    panel: Panel::SixButtons,
    sound: true,
    set: RomSetDef {
        parent: Some("sfexp"),
        entries: &[
            country("sfpj_04a.2h", 0x6e99_a0f7, b"8f22bc545dd0e3eff24ab62ce5af1998d48d3770"),
        ],
        ..RomSetDef::empty("sfexpj")
    },
};

/// Street Fighter EX Plus (Japan 970311).
#[rustfmt::skip]
pub const SFEXPJ1: GameBoardSet = GameBoardSet {
    title: "Street Fighter EX Plus (Japan 970311)",
    motherboard: Motherboard::Coh1002c,
    panel: Panel::SixButtons,
    sound: true,
    set: RomSetDef {
        parent: Some("sfexp"),
        entries: &[
            country("sfpj_04.2h", 0x18d0_43f5, b"9e6e24a722d13888fbfd391ddb1a5045b162488c"),
        ],
        ..RomSetDef::empty("sfexpj1")
    },
};
