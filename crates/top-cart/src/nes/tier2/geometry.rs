// SPDX-License-Identifier: MPL-2.0
//! Tier-2 loader constraints from the parent module §4.

#[cfg(any(feature = "board-exceptions", feature = "identify"))]
use super::{KIB, Mirroring};
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
use crate::nes::{
    container::Nametables,
    loader::{BoardProfile, GeometryError, LoadError},
};

pub(in crate::nes) struct Profile {
    submappers: u8,
    #[cfg(any(feature = "board-exceptions", feature = "identify"))]
    prg: (usize, usize, usize),
    #[cfg(any(feature = "board-exceptions", feature = "identify"))]
    chr: (usize, usize, bool),
}

impl Profile {
    pub(in crate::nes) const fn supports(&self, submapper: u8) -> bool {
        submapper < 8 && self.submappers & (1 << submapper) != 0
    }

    #[cfg(any(feature = "board-exceptions", feature = "identify"))]
    pub(in crate::nes) fn validate(
        &self,
        board: &BoardProfile,
        prg: usize,
        chr: usize,
        trainer: &[u8],
    ) -> Result<(), LoadError> {
        let (min, unit, max) = self.prg;
        if !(min * KIB..=max * KIB).contains(&prg) || prg % (unit * KIB) != 0 {
            return Err(LoadError::Geometry(GeometryError::PrgRom { bytes: prg }));
        }
        let (unit, max, required) = self.chr;
        if chr > max * KIB || chr % (unit * KIB) != 0 || (required && chr == 0) {
            return Err(LoadError::Geometry(GeometryError::ChrRom { bytes: chr }));
        }
        if board.mapper.value == 285 && !matches!(prg / KIB, 128 | 512) {
            return Err(LoadError::Geometry(GeometryError::PrgRom { bytes: prg }));
        }
        // Preserve the full legacy range of 91.0. Only its M2 variant
        // and the three single-game SOMARI-P wirings have fixed chip pairs.
        match (board.mapper.value, board.submapper.value) {
            (91, 1) | (116, 2) if prg != 128 * KIB => {
                return Err(LoadError::Geometry(GeometryError::PrgRom { bytes: prg }));
            }
            (116, 1) if prg != 256 * KIB => {
                return Err(LoadError::Geometry(GeometryError::PrgRom { bytes: prg }));
            }
            (91, 1) if chr != 512 * KIB => {
                return Err(LoadError::Geometry(GeometryError::ChrRom { bytes: chr }));
            }
            (116, sub) => {
                let allowed = match sub {
                    0 => matches!((prg / KIB, chr / KIB), (128, 256 | 512) | (256, 256)),
                    1 => chr == 256 * KIB,
                    _ => chr == 128 * KIB,
                };
                if !allowed {
                    return Err(LoadError::Geometry(GeometryError::ChrRom { bytes: chr }));
                }
            }
            (208, 0) if prg > 128 * KIB => {
                return Err(LoadError::Geometry(GeometryError::PrgRom { bytes: prg }));
            }
            _ => {}
        }
        // The large A9461 has both outer bits connected. The two
        // Rex Soft populations exchange the ROM sizes.
        match board.mapper.value {
            219 if !matches!(prg / KIB, 128 | 512) => {
                return Err(LoadError::Geometry(GeometryError::PrgRom { bytes: prg }));
            }
            117 | 219 if chr != prg => {
                return Err(LoadError::Geometry(GeometryError::ChrRom { bytes: chr }));
            }
            263 if prg + chr != 384 * KIB => {
                return Err(LoadError::Geometry(GeometryError::ChrRom { bytes: chr }));
            }
            _ => {}
        }
        if matches!(board.mapper.value, 83 | 264) {
            let kind = super::yoko::kind(board.mapper.value, board.submapper.value);
            let (prg_max, chr_max) = super::yoko::rom_limits(kind);
            if prg > prg_max {
                return Err(LoadError::Geometry(GeometryError::PrgRom { bytes: prg }));
            }
            if chr > chr_max {
                return Err(LoadError::Geometry(GeometryError::ChrRom { bytes: chr }));
            }
        }
        validate_chr_memory(board, chr)?;
        validate_prg_memory(board, trainer)?;

        let mapper = board.mapper.value;
        let submapper = board.submapper.value;
        let mirroring = board.mirroring.value;
        if (mirroring == Nametables::MapperControlled && !mapper_mirroring(mapper, submapper))
            || (mirroring == Nametables::Fixed(Mirroring::FourScreen)
                && !matches!(mapper, 75 | 77 | 137 | 262))
            || (mapper == 262 && mirroring != Nametables::Fixed(Mirroring::FourScreen))
            || (matches!(mapper, 168 | 355) && mirroring != Nametables::Fixed(Mirroring::Vertical))
            || ((super::mmc3_variants::handles(mapper)
                || (mapper, submapper) == (4, 5)
                || mapper == 249
                || (mapper, submapper) == (91, 1)
                || matches!(
                    mapper,
                    90 | 104 | 117 | 164 | 208 | 209 | 211 | 257 | 513 | 514 | 515 | 558 | 560
                )
                || matches!(mapper, 14 | 116 | 158 | 292 | 298 | 516 | 523 | 542 | 544))
                && matches!(
                    mirroring,
                    Nametables::Fixed(Mirroring::OneScreenLow | Mirroring::OneScreenHigh)
                ))
        {
            return Err(LoadError::Geometry(GeometryError::Mirroring(mirroring)));
        }
        if board.bus_conflicts.value && !always_conflicts(mapper) && !matches!(mapper, 94 | 180) {
            return Err(LoadError::Geometry(GeometryError::BusConflicts));
        }
        Ok(())
    }
}

#[allow(clippy::too_many_lines, reason = "one table holds every board")]
pub(in crate::nes) const fn profile(mapper: u16) -> Option<Profile> {
    let (submappers, prg, chr) = match mapper {
        4 => (0x20, (32, 8, 512), (1, 256, false)),
        16 => (0x31, (32, 16, 256), (1, 256, true)),
        157 => (1, (32, 16, 256), (8, 0, false)),
        27 => (1, (32, 32, 32), (8, 8, true)),
        244 => (1, (128, 128, 128), (64, 64, true)),
        285 => (3, (128, 128, 512), (8, 0, false)),
        481 => (1, (256, 256, 256), (8, 0, false)),
        497 => (1, (32, 32, 32), (8, 0, false)),
        521 => (1, (144, 144, 144), (8, 0, false)),
        533 => (1, (32, 32, 32), (16, 16, true)),
        553 => (1, (16, 16, 16), (8, 8, true)),
        96 => (1, (128, 128, 128), (8, 0, false)),
        188 => (1, (128, 128, 256), (8, 0, false)),
        159 => (1, (32, 16, 256), (1, 256, true)),
        153 => (1, (512, 16, 512), (8, 0, false)),
        118 => (1, (32, 8, 512), (1, 128, false)),
        119 => (1, (32, 8, 512), (1, 64, true)),
        180 => (7, (32, 16, 4096), (8, 8, false)),
        78 => (0x0b, (32, 16, 128), (8, 128, true)),
        28 => (1, (32, 16, 8192), (8, 32, false)),
        18 => (1, (32, 8, 2048), (1, 256, false)),
        32 => (3, (32, 8, 256), (1, 256, false)),
        33 => (1, (32, 8, 512), (1, 512, true)),
        48 => (3, (32, 8, 512), (1, 512, true)),
        64 => (1, (32, 8, 2048), (1, 256, true)),
        158 | 298 => (1, (128, 128, 128), (128, 128, true)),
        516 | 523 => (1, (512, 512, 512), (512, 512, true)),
        542 | 544 => (1, (256, 256, 256), (512, 512, true)),
        104 => (1, (1280, 1280, 1280), (8, 0, false)),
        117 => (1, (128, 128, 256), (128, 256, true)),
        257 => (4, (512, 512, 512), (8, 0, false)),
        514 => (1, (1024, 1024, 1024), (8, 0, false)),
        515 => (1, (1024, 16, 3072), (8, 0, false)),
        560 => (3, (64, 64, 64), (128, 128, true)),
        105 => (1, (256, 256, 256), (8, 0, false)),
        555 => (1, (512, 512, 512), (256, 256, true)),
        65 | 80 | 207 => (1, (32, 8, 512), (1, 256, true)),
        547 => (1, (640, 8, 640), (128, 128, true)),
        552 => (1, (32, 8, 512), (1, 256, true)),
        68 => (3, (32, 16, 256), (2, 512, false)),
        67 => (1, (32, 16, 256), (2, 128, true)),
        70 | 152 => (1, (32, 16, 128), (8, 128, true)),
        75 => (1, (32, 8, 2048), (4, 128, false)),
        73 => (1, (32, 16, 128), (8, 0, false)),
        79 | 148 => (1, (32, 32, 64), (8, 64, true)),
        36 => (1, (32, 32, 128), (8, 128, true)),
        132 => (1, (16, 16, 64), (8, 32, true)),
        136 => (1, (32, 32, 64), (8, 64, true)),
        147 => (1, (32, 32, 128), (8, 128, true)),
        172 => (1, (32, 32, 32), (8, 32, true)),
        173 => (1, (16, 16, 32), (8, 32, true)),
        83 => (0x0f, (32, 16, 4096), (8, 1024, true)),
        264 => (1, (32, 16, 4096), (8, 512, true)),
        14 => (1, (256, 256, 256), (512, 512, true)),
        116 => (7, (128, 128, 256), (128, 512, true)),
        292 => (1, (128, 128, 128), (512, 512, true)),
        91 => (3, (32, 8, 512), (8, 1024, true)),
        156 => (1, (32, 16, 2048), (8, 1024, true)),
        518 => (1, (32, 16, 2048), (8, 0, false)),
        519 => (1, (32, 16, 1024), (8, 1024, true)),
        38 => (1, (32, 32, 128), (8, 32, true)),
        41 => (1, (32, 32, 256), (8, 128, true)),
        107 => (1, (32, 32, 4096), (8, 2048, true)),
        133 => (1, (32, 32, 64), (8, 32, true)),
        143 => (1, (16, 16, 32), (8, 8, true)),
        144 => (1, (32, 32, 128), (8, 128, true)),
        145 | 149 => (1, (16, 16, 32), (8, 16, true)),
        193 => (1, (32, 8, 128), (4, 256, true)),
        81 => (1, (32, 16, 64), (8, 32, true)),
        190 => (1, (32, 16, 256), (2, 512, true)),
        228 => (1, (32, 32, 1536), (8, 512, true)),
        246 => (1, (32, 8, 512), (2, 512, true)),
        13 => (1, (32, 32, 32), (8, 0, false)),
        137 => (1, (32, 32, 128), (8, 32, true)),
        138 | 243 => (1, (32, 32, 128), (8, 128, true)),
        139 => (1, (32, 32, 128), (8, 512, true)),
        141 => (1, (32, 32, 128), (8, 256, false)),
        150 => (1, (32, 32, 128), (8, 64, true)),
        89 => (1, (32, 16, 128), (8, 128, true)),
        90 | 209 | 211 => (1, (32, 8, 2048), (1, 2048, false)),
        97 => (1, (32, 16, 256), (8, 0, false)),
        // Submappers 4..=7. The enable value of submapper 0 is not known.
        185 => (0xf0, (16, 16, 32), (8, 8, true)),
        113 => (1, (32, 32, 256), (8, 128, true)),
        77 => (1, (32, 32, 512), (8, 32, true)),
        87 => (1, (16, 16, 32), (8, 32, true)),
        140 => (1, (32, 32, 128), (8, 128, true)),
        72 => (1, (32, 16, 128), (8, 128, true)),
        86 => (1, (32, 32, 128), (8, 64, true)),
        92 => (1, (32, 16, 256), (8, 128, true)),
        88 | 154 => (1, (32, 8, 128), (1, 128, true)),
        37 => (1, (256, 256, 256), (256, 256, true)),
        47 => (1, (256, 256, 256), (256, 256, true)),
        45 => (1, (32, 16, 8192), (8, 4096, true)),
        215 => (3, (32, 16, 2048), (8, 2048, true)),
        112 => (1, (32, 8, 512), (1, 512, true)),
        74 | 192 => (1, (32, 8, 512), (1, 256, true)),
        250 => (1, (32, 8, 512), (1, 256, true)),
        189 => (1, (32, 32, 256), (8, 256, true)),
        121 => (1, (32, 8, 512), (8, 512, true)),
        123 => (1, (128, 128, 256), (256, 256, true)),
        198 => (1, (640, 640, 640), (8, 0, false)),
        219 => (1, (128, 128, 512), (128, 512, true)),
        262 => (1, (512, 512, 512), (512, 512, true)),
        263 => (1, (128, 128, 256), (128, 256, true)),
        512 => (1, (256, 256, 256), (128, 128, true)),
        195 => (1, (32, 8, 512), (1, 256, true)),
        199 => (1, (32, 8, 1024), (8, 0, false)),
        176 => (0x3f, (32, 16, 32768), (8, 32768, false)),
        12 => (1, (32, 8, 512), (8, 512, true)),
        187 => (1, (32, 16, 256), (8, 512, true)),
        191 => (3, (32, 8, 256), (8, 256, true)),
        194 => (1, (32, 8, 512), (1, 256, true)),
        245 => (1, (32, 8, 1024), (8, 0, false)),
        // The file order is known only where every scrambled line is connected.
        249 => (1, (256, 256, 512), (256, 256, true)),
        328 => (1, (16, 16, 16), (2, 2, true)),
        355 => (1, (32, 32, 32), (8, 0, false)),
        115 => (1, (32, 16, 512), (8, 512, true)),
        114 => (3, (32, 16, 256), (8, 512, true)),
        224 => (1, (32, 16, 32768), (8, 0, false)),
        126 => (1, (32, 16, 4096), (8, 4096, false)),
        422 => (3, (32, 16, 4096), (8, 4096, false)),
        534 => (3, (16, 16, 4096), (8, 4096, false)),
        268 => (0x0f, (32, 16, 32768), (8, 1024, false)),
        76 => (1, (32, 8, 128), (2, 128, true)),
        95 => (1, (32, 8, 128), (1, 64, true)),
        162 => (1, (32, 32, 2048), (8, 0, false)),
        163 => (1, (32, 32, 2048), (8, 0, false)),
        164 => (1, (32, 32, 2048), (8, 0, false)),
        165 => (1, (32, 8, 512), (4, 512, true)),
        167 => (1, (32, 16, 1024), (8, 0, false)),
        168 => (1, (64, 64, 64), (8, 0, false)),
        178 => (7, (32, 32, 8192), (8, 0, false)),
        208 => (3, (32, 32, 512), (8, 256, true)),
        513 => (1, (512, 512, 2048), (8, 0, false)),
        551 => (1, (32, 32, 8192), (8, 2048, true)),
        558 => (1, (32, 32, 2048), (8, 0, false)),
        177 => (1, (32, 32, 1024), (8, 0, false)),
        227 => (1, (128, 128, 1024), (8, 0, false)),
        240 => (1, (32, 32, 512), (8, 128, true)),
        241 => (1, (32, 32, 8192), (8, 0, false)),
        242 => (1, (128, 128, 640), (8, 0, false)),
        93 => (1, (32, 16, 128), (8, 0, false)),
        94 => (7, (32, 16, 128), (8, 0, false)),
        184 => (1, (16, 16, 32), (4, 32, true)),
        210 => (7, (32, 8, 512), (1, 256, true)),
        216 => (1, (32, 32, 64), (8, 64, false)),
        232 => (3, (64, 64, 256), (8, 0, false)),
        234 => (1, (32, 32, 1024), (8, 1024, true)),
        252 | 253 => (1, (32, 8, 512), (1, 512, true)),
        _ => return None,
    };
    #[cfg(not(any(feature = "board-exceptions", feature = "identify")))]
    let _ = (prg, chr);
    Some(Profile {
        submappers,
        #[cfg(any(feature = "board-exceptions", feature = "identify"))]
        prg,
        #[cfg(any(feature = "board-exceptions", feature = "identify"))]
        chr,
    })
}

/// Whether a register write always meets the ROM output on the data bus.
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub(in crate::nes) const fn always_conflicts(mapper: u16) -> bool {
    match mapper {
        70 | 152 => true,
        72 => true,
        78 => true,
        92 => true,
        93 => true,
        77 => true,
        148 => true,
        244 | 533 => true,
        13 => true,
        89 => true,
        96 | 185 | 188 => true,
        41 | 144 | 149 => true,
        234 => true,
        _ => false,
    }
}

pub(in crate::nes) const fn mapper_mirroring(mapper: u16, submapper: u8) -> bool {
    matches!(
        (mapper, submapper),
        (12 | 14 | 16 | 18 | 27 | 28 | 33 | 37 | 41 | 45 | 47 | 48 | 64 | 65 | 67 | 68 | 74 | 75 | 78 | 80 | 83 | 89 | 90 | 95 | 97 | 105 | 112..=119 | 121 | 123 | 126 | 137..=139 | 141 | 150 | 152..=154 | 156..=159 | 164 | 165 | 167 | 172 | 176..=178 | 187..=189 | 191..=195 | 198 | 199 | 207 | 208 | 209 | 211 | 215 | 219 | 224 | 227 | 228 | 234 | 242 | 243 | 245 | 249 | 250 | 252 | 253 | 257 | 263 | 264 | 268 | 285 | 292 | 298 | 422 | 512 | 513 | 514 | 516 | 518 | 519 | 534 | 542 | 544 | 547 | 552 | 555, _) | (4, 5) | (32, 0) | (91, 1) | (210, 2)
    )
}

#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub(in crate::nes) const fn memory_aperture(
    mapper: u16,
    submapper: u8,
) -> Option<(u16, u16, usize)> {
    let capacity = match (mapper, submapper) {
        (80 | 207, _) => return Some((0x7f00, 0x0100, 128)),
        (547 | 555, _) => 16 * KIB,
        (552, _) => return Some((0x6000, 0x1400, 5 * KIB)),
        (246, _) => return Some((0x6800, 0x0800, 2 * KIB)),
        // Only the battery chip at $6000 belongs to the save aperture on 198.
        (190 | 198 | 257 | 497 | 512 | 514 | 523 | 544 | 560, _) => 8 * KIB,
        (199, _) => return Some((0x5000, 0x3000, 32 * KIB)),
        (176, 2) => return Some((0x5000, 0x3000, 32 * KIB)),
        (4, 5) | (249, _) => 8 * KIB,
        (16, 0 | 5) => 256,
        (157 | 159, _) => 128,
        (164, _) => 512,
        (558, _) => 8 * KIB,
        (210, 1) => 2 * KIB,
        (73, _) => 8 * KIB,
        (18 | 32 | 68 | 90 | 118 | 153 | 209 | 211, _) => 8 * KIB,
        (105, _) => 8 * KIB,
        (83, 2) => 32 * KIB,
        (162 | 163 | 551, _) => 8 * KIB,
        (165, _) => 8 * KIB,
        (167, _) => 8 * KIB,
        (178, 0 | 2) => 32 * KIB,
        (74 | 192, _) => 8 * KIB,
        (195, _) => 8 * KIB,
        (156 | 518, _) => 8 * KIB,
        (176, _) => 8 * KIB,
        (191 | 194 | 245, _) => 8 * KIB,
        (224 | 268, _) => 8 * KIB,
        (126 | 422 | 534, _) => 8 * KIB,
        (177, _) => 32 * KIB,
        (227 | 240 | 241 | 242, _) => 8 * KIB,
        (252 | 253, _) => 8 * KIB,
        _ => return None,
    };
    Some((0x6000, 0x2000, capacity))
}

#[cfg(any(feature = "board-exceptions", feature = "identify"))]
fn validate_prg_memory(board: &BoardProfile, trainer: &[u8]) -> Result<(), LoadError> {
    let ram = board.prg_ram_bytes.value;
    let nvram = board.prg_nvram_bytes.value;
    let mapper = board.mapper.value;
    let submapper = board.submapper.value;
    let capacity = ram.max(nvram);
    let allowed = match (mapper, submapper) {
        (4, 5) | (249, _) => matches!(capacity, 0 | 8192),
        (16, 0) => ram == 0 && nvram == 256,
        (16, 5) => ram == 0 && matches!(nvram, 0 | 256),
        (157, _) => ram == 0 && matches!(nvram, 0 | 128),
        (159, _) => ram == 0 && nvram == 128,
        (153, _) => capacity == 8 * KIB,
        (73, _) => matches!(capacity, 0 | 8192),
        (80 | 207, _) => matches!(capacity, 0 | 128),
        (547, _) => ram == 8 * KIB && nvram == 8 * KIB && board.battery.value,
        (552, _) => capacity == 5 * KIB,
        (27 | 96 | 244 | 285 | 328 | 355 | 481 | 515 | 521 | 533 | 553, _) => {
            capacity == 0 && !board.battery.value
        }
        (14 | 104 | 116 | 117 | 292, _) | (91, 1) => capacity == 0 && !board.battery.value,
        (123 | 158 | 219 | 262 | 263 | 298 | 516 | 542, _) => capacity == 0 && !board.battery.value,
        (198, _) => ram == 4 * KIB && nvram == 8 * KIB && board.battery.value,
        (512 | 523 | 544, _) => ram == 0 && nvram == 8 * KIB && board.battery.value,
        (257 | 497 | 514 | 560, _) => ram == 8 * KIB && nvram == 0 && !board.battery.value,
        (555, _) => ram == 16 * KIB && !board.battery.value,
        (210, 1) => matches!(capacity, 0 | 2048),
        (83, 2) => matches!(capacity, 0 | 8192 | 32768),
        (162 | 163 | 551, _) => matches!(capacity, 0 | 8192),
        (90 | 209 | 211, _) => matches!(capacity, 0 | 8192),
        (164, _) => matches!(ram, 0 | 2048 | 8192) && matches!(nvram, 0 | 512),
        (168 | 208 | 513, _) | (178, 1) => {
            capacity == 0 && (matches!(mapper, 168 | 513) || !board.battery.value)
        }
        (558, _) => (ram == 0 && matches!(nvram, 0 | 512 | 8192)) || (nvram == 0 && ram == 8192),
        (165, _) => matches!(capacity, 0 | 8192),
        (167, _) => matches!(capacity, 0 | 8192),
        (178, 0 | 2) => matches!(capacity, 0 | 8192 | 16384 | 32768),
        (199, _) => matches!(capacity, 0 | 8192 | 32768),
        (195, _) => matches!(capacity, 0 | 8192),
        (156 | 518, _) => matches!(capacity, 0 | 8192),
        (176, 2) => matches!(capacity, 0 | 8192 | 32768),
        (176, _) => matches!(capacity, 0 | 8192),
        (191 | 194 | 245, _) => matches!(capacity, 0 | 8192),
        (177, _) => matches!(capacity, 0 | 8192 | 16384 | 32768),
        (227 | 240 | 241 | 242, _) => matches!(capacity, 0 | 8192),
        (252 | 253, _) => matches!(capacity, 0 | 8192),
        _ => capacity <= memory_aperture(mapper, submapper).map_or(0, |(_, _, cap)| cap),
    };
    if !allowed || (!matches!(mapper, 164 | 198 | 547) && ram.min(nvram) != 0) {
        return Err(LoadError::Geometry(GeometryError::PrgMemory { ram, nvram }));
    }
    if !trainer.is_empty()
        && (trainer.len() != 512
            || capacity < 512
            || matches!(mapper, 16 | 157 | 159 | 164 | 547)
            || (mapper == 558 && nvram == 512))
    {
        return Err(LoadError::Geometry(GeometryError::Trainer));
    }
    Ok(())
}

#[cfg(any(feature = "board-exceptions", feature = "identify"))]
fn validate_chr_memory(board: &BoardProfile, chr: usize) -> Result<(), LoadError> {
    let ram = board.chr_ram_bytes.value;
    let nvram = board.chr_nvram_bytes.value;
    match (board.mapper.value, chr) {
        (168, 0) if (ram == 32 * KIB && nvram == 32 * KIB) || (ram == 0 && nvram == 64 * KIB) => {
            return Ok(());
        }
        (513, 0) if ram == 0 && nvram == 32 * KIB => return Ok(()),
        (168 | 513, _) => return Err(LoadError::Geometry(GeometryError::ChrMemory { ram, nvram })),
        _ => {}
    }
    let valid = match (board.mapper.value, chr) {
        (13, _) => ram == 16 * KIB,
        (96 | 497, _) => ram == 32 * KIB,
        (28, 0) => matches!(ram, 8192 | 16384 | 32768),
        (74, _) => ram == 2 * KIB,
        (77, _) => ram == 8 * KIB,
        (192, _) => ram == 4 * KIB,
        (165, _) => ram == 4 * KIB,
        (195, _) => ram == 8 * KIB,
        (176, 0) => matches!(ram, 0x2000 | 0x8000 | 0x2_0000 | 0x4_0000),
        (176, _) => matches!(ram, 0 | 8192),
        (191 | 194, _) => ram == 2 * KIB,
        (252 | 253 | 544, _) => ram == 2 * KIB,
        (224 | 268, 0) => ram.is_power_of_two() && (8 * KIB..=256 * KIB).contains(&ram),
        (126 | 422 | 534, 0) => ram.is_power_of_two() && (8 * KIB..=256 * KIB).contains(&ram),
        (119 | 262 | 512 | 547 | 555, _) | (_, 0) => ram == 8 * KIB,
        (_, 1..) => ram == 0,
    };
    if !valid || nvram != 0 {
        return Err(LoadError::Geometry(GeometryError::ChrMemory { ram, nvram }));
    }
    Ok(())
}
