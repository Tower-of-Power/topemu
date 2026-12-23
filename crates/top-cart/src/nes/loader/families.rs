// SPDX-License-Identifier: MPL-2.0
//! Board families of the released catalogue that have no implementation yet.
//!
//! A refused cartridge reports the family by name, so that a user can find the
//! board. The numbers come from the header census of issue #2131; the names
//! come from the `NESdev` wiki page of each mapper and from its submapper list
//! (<https://www.nesdev.org/wiki/NES_2.0_submappers>). A mapper without an entry
//! is reported by number only.

/// Name of the hardware behind an unsupported mapper number.
pub(super) const fn unsupported_board(mapper: u16) -> Option<&'static str> {
    Some(match mapper {
        13 => "Nintendo CPROM",
        36 | 132 | 173 => "TXC 05-00002-010",
        37 | 47 => "Nintendo MMC3 multi-game board",
        67 => "Sunsoft-3",
        72 => "Jaleco JF-17",
        73 => "Konami VRC3",
        76 => "Namcot 3446",
        77 => "Irem Napoleon Senki board",
        83 => "Cony / Yoko ASIC",
        86 => "Jaleco JF-13",
        89 => "Sunsoft-2 on the Sunsoft-3 board",
        90 => "J.Y. Company ASIC",
        92 => "Jaleco JF-17 variant",
        95 => "Namcot 3425",
        96 => "Bandai Oeka Kids tablet board",
        97 => "Irem TAM-S1",
        99 => "Nintendo Vs. System",
        105 => "Nintendo NES-EVENT",
        115 | 121 => "Kasheng MMC3 clone",
        116 => "Gouder SOMARI-P",
        141 => "Sachen 8259A",
        150 => "Sachen SA-015 / SA-630",
        155 => "Nintendo MMC1A",
        157 => "Bandai Datach Joint ROM System",
        162 => "Waixing FS304",
        163 => "Nanjing FC-001",
        168 => "RacerMate Challenge II",
        176 => "8025 enhanced MMC3",
        177 => "Hengge BNROM variant",
        178 => "Waixing FS305 / Nanjing NJ0430",
        185 => "Nintendo CNROM with CHR-ROM disable",
        188 => "Bandai Karaoke Studio",
        189 => "TXC / Yoko MMC3 variant",
        195 => "Waixing FS303",
        199 => "Waixing FS309",
        224 => "Jncota KT-008",
        241 => "Hengge BxROM with work RAM",
        253 => "Waixing VRC4 clone",
        268 => "AA6023 (COOLBOY / MINDKIDS)",
        518 => "Subor UNL-DANCE2000",
        547 => "Konami QTa adapter",
        552 => "Taito X1-017",
        555 => "Nintendo Campus Challenge 1991",
        558 => "Yancheng YC-03-09",
        _ => return None,
    })
}

/// Name of a refused variant of a mapper that has an implementation.
pub(super) const fn unsupported_variant(mapper: u16, submapper: u8) -> Option<&'static str> {
    Some(match (mapper, submapper) {
        (1, 6) => "Famicom Network System 2ME",
        (4, 5) => "MMC3 with the T9552 scrambling chip",
        (19, 2) => "Namco 163 without expansion sound",
        (206, 1) => "Namcot 3407 / 3417 / 3451",
        _ => return None,
    })
}
