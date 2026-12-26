// SPDX-License-Identifier: MPL-2.0
//! Board families of the released catalogue that have no implementation yet.
//!
//! A refused cartridge reports the family by name, so that a user can find the
//! board. The numbers come from the header census of issue #2131; the names
//! come from the [NESdev mapper index](https://www.nesdev.org/wiki/Mapper)
//! and the linked pages for each number (single-source), plus its submapper list
//! (<https://www.nesdev.org/wiki/NES_2.0_submappers>). A mapper without an entry
//! is reported by number only.

/// Name of the hardware behind an unsupported mapper number.
pub(super) const fn unsupported_board(mapper: u16) -> Option<&'static str> {
    Some(match mapper {
        14 => "Gouder SL-1632",
        90 | 209 | 211 => "J.Y. Company ASIC",
        96 => "Bandai Oeka Kids tablet board",
        99 => "Nintendo Vs. System",
        104 => "Pegasus Golden Five",
        116 => "Gouder SOMARI-P",
        117 => "Future Media",
        123 => "Kasheng H2288",
        157 => "Bandai Datach Joint ROM System",
        158 => "Tengen 800037",
        164 => "Dongda PEC-9588 / Yancheng cy2000-3",
        168 => "RacerMate Challenge II",
        188 => "Bandai Karaoke Studio",
        198 => "Xiangfeng MMC3 variant",
        208 => "MMC3 variant with extra PRG registers",
        219 => "Kasheng A9461",
        244 => "C&E Decathlon",
        257 => "Dongda PEC-586 family",
        262 => "Sachen SHERO",
        263 => "Rex Soft KOF97",
        285 => "A65AS / JY-066",
        292 => "Flying Star BMW8544",
        298 => "TF1201",
        328 => "RT-01 test cartridge",
        329 => "Keyboard Transformer",
        355 => "Hwang Shinwei 3D-BLOCK",
        440 => "Dongda Sonic REC-9388",
        442 => "Golden Key educational computer",
        481 => "Subor 045N",
        497 => "Subor LOGO",
        512 => "Sachen MMC3 variant with extra VRAM",
        513 => "Sachen SA-9602B",
        514 => "Subor Karaoke",
        515 => "Family Noraebang",
        516 => "EduBank Cocoma Pack",
        517 => "Kkachi karaoke",
        521 => "DREAMTECH01",
        523 => "Jncota FS005 variant",
        533 => "Sachen 3014",
        542 => "VRC4 variant with CIRAM banking",
        544 => "Waixing FS306",
        547 => "Konami QTa adapter",
        553 => "Sachen 3013",
        555 => "Nintendo Campus Challenge 1991",
        558 => "Yancheng YC-03-09",
        560 => "C/E BASIC",
        _ => return None,
    })
}

/// Name of a refused variant of a mapper that has an implementation.
pub(super) const fn unsupported_variant(mapper: u16, submapper: u8) -> Option<&'static str> {
    Some(match (mapper, submapper) {
        (1, 6) => "Famicom Network System 2ME",
        (4, 5) => "MMC3 with the T9552 scrambling chip",
        (91, 1) => "EJ-006-1",
        (163, 1) => "Nanjing NJ-YUYIN0106",
        (178, 1) => "Mapper 178 with infrared sensor",
        (178, 2) => "Mapper 178 with LPC speech",
        (185, 0) => "Nintendo CNROM with an unlisted CHR-ROM enable value",
        _ => return None,
    })
}
