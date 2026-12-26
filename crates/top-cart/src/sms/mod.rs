// SPDX-License-Identifier: MPL-2.0
//! Cartridge wiring and byte-wide storage for the SMS/GG and SG/SC boards.
//!
//! Cartridge identification and board selection (demo policy, system §2.1). Citations refer to the numbered references in `crates/top-core/src/sms/mod.rs`.
//!
//! #### 2.1 Image and board selection (demo policy)
//!
//! Keep the entire input. Use a 64-bit length and checked host offsets that can represent the full payload. A raw input is all payload, including any 512-byte tail. Only skip a 512-byte prefix when the caller identifies a copier container with that explicit header length, or a supported container parser verifies its format and payload bounds. A size remainder, filename or incidental signature alone never removes bytes. Hash the entire extracted payload, in order, before mapping, without padding, mirroring or header-based clipping. A declared container too short for its header is a format error. Project vision, `cartridge policy` (`crates/top-cart/src/lib.rs`).
//!
//! 1. An explicit user board selection wins, followed by an explicit board in the manifest. Each names a supported mapping and optional physical SRAM geometry. Report an unsupported explicit board rather than substituting another.
//! 2. Next, an optional exception matches SHA-256 of the full payload. Each entry needs a board reference and the particular wiring difference (e.g. serial EEPROM at $8000 instead of parallel SRAM). A title or filename cannot select a board. No game database is required.
//! 3. Otherwise use Linear for lengths up to and including 48 KiB, Sega above 48 KiB. Read a complete Sega header if present (§2.2) for platform/region/size metadata. Headerless images take the same size path. Neither a header checksum nor bytes that resemble CPU stores select Codemasters, Korean, MSX, Janggun or another board. Broader detection belongs to a separate CART2 review.
//!
//! **Linear.** In $0000–$BFFF read the byte at the CPU address when present, otherwise $FF. Ignore ROM writes. A 16 KiB raw image therefore returns $FF at $4000. GPGX repeats small images across the lower two slots and handles the upper window separately. The demo chooses direct offsets so partial and arbitrary-size raw images have a defined end. `ref: Genesis-Plus-GX@2499cd3:core/cart_hw/sms_cart.c:1039-1097` (single-source for the alternative).
//!
//! **Physical width.** The documented Sega boards have differing connected page bits. The largest known revision in \[5], “ROM mapping”, uses six significant bits for 64 × 16 KiB (1 MiB). The early 315-5208 uses three, 315-5235 uses five. \[6], \[5] (single-source for board widths).
//!
//! **Sega image policy.** For the default mapper choose three bits through 128 KiB, five through 512 KiB, six through 1 MiB, and eight above 1 MiB. The eight-bit compatibility extension can address 4 MiB. An explicit physical board always uses its specified width. For each slot, add any applied page shift (§2.3), then keep the selected low bits. If the payload is a power-of-two number of *complete* 16 KiB pages, wrap that page number modulo the page count. For all other sizes use the resulting page directly. Read $FF at any resulting offset beyond the actual end, including missing bytes of a partial page. The fixed first KiB always uses offset zero plus the CPU address. For example, a 65 KiB image exposes just the first 1 KiB of page 4 and returns $FF for page 5. A 5 MiB image loads in full with only its first 4 MiB reachable on the default board. An explicitly selected supported extended board takes precedence and uses its own addressing contract. Payload size alone never creates extra register bits.
//!
//!
//! SG/SC program media, RAM decoding and headerless media resolution (project policy). Citations refer to the numbered references in the SG/SC section of `crates/top-core/src/sms/mod.rs`.
//!
//! ### Program media and RAM decoding
//!
//! | Board or medium | CPU-visible behaviour | Evidence |
//! |---|---|---|
//! | Plain game or My Card | Up to 48 KiB linear from zero. Small boards can have holes or aliases depending on chip enables. Safari Hunting enables ROM only at $0000–3FFF. Card Catcher inserts a Sega My Card in the cartridge connector of SG, II, SC or OMV. Released cards are up to 32 KiB. | \[2] §3 (`hw-measured` for Safari wiring), \[10] (`official`). |
//! | Split ROM | A documented arrangement maps an 8 KiB device at $0000 with repetitions to $7FFF and another at $8000. A 40 KiB address-layout image can contain those repetitions. Preserve the layout. | \[12] (`single-source`). |
//! | Othello cartridge / The Castle | Both decode writable RAM at $8000–9FFF. Othello has 2 KiB, tentatively repeated four times. The Castle has 8 KiB. These are cartridge chips independent of base work RAM. | \[4] lines 458–504 (`single-source`), [U-0523] for mirrors. |
//! | Taiwanese Dahjee pass-through A / B | A supplies 8 KiB at $2000–3FFF, upper work RAM present. B supplies 8 KiB at $C000–DFFF repeated at $E000–FFFF. A's upper RAM owner/size is disputed. | \[4] lines 653–711, \[11], [U-0523] (`single-source`). |
//! | SC BASIC II A / II B / III A / III B | All have 32 KiB ROM at $0000–7FFF. II A uses internal RAM only. II B adds 2 KiB at $8000–87FF. III A adds 16 KiB at $8000–BFFF. These retain internal RAM at $C000. III B supplies 32 KiB at $8000–FFFF and supplants internal RAM. These are distinct physical configurations even when ROM size matches. | \[1] §2-8 (`official`), \[2] §§2–3 (`hw-measured` RAM-disable experiment on one Level III). |
//! | Loretta no Shouzou | Reported PCB 171-5363-01 with Sega 315-5208. Use the `Sega mapper protocol` (`crates/top-core/src/sms/mod.rs`) for banked ROM (three 16 KiB windows, first KiB fixed, $FFFD–FFFF page latches). CPU writes through the upper work-RAM region still strobe cartridge registers. This part uses three page bits, exposing up to 128 KiB. Its physical power-on page selection is open in [U-0456]. | \[13] (`single-source` for this cartridge). |
//! | Terebi Oekaki | 8 KiB ROM at zero. $6000 selects tablet axis, $8000 reads pen/busy status, $A000 reads axis data. The interface is modelled in `tablet` (`crates/top-cart/src/sms/tablet.rs`). The verified SG payload selects `sg-tablet` automatically. | \[2] §3 (`single-source`). |
//! | SC Survivors Mk II multicart | Lower 32 KiB is a selected ROM block, upper 32 KiB RAM. Writes $E0–FF select ROM. D7 clear selects block 63, D7 set uses D6 as block bit 5 and D4:0 as low bits. | \[4] lines 1117–1153 (`single-source`). |
//!
//! **Othello Multivision.** The FG-1000/2000 model has 2 KiB RAM mirrored every $800 at $C000–FFFF, onboard Othello when empty, and a cartridge window through $BFFF. Sound and VDP use the SG ranges. In $C0–FF the low three address bits select keypad groups 0–3 (1–6, 7–0, A–F, G/H), or pad banks 4/6 and 5/7. Keys pull low, starting at D0 in each group. FG-2000 adds the second controller. Cartridge insertion takes precedence in the model. The electrical selection is [U-0523]. \[3] lines 174–193, 244–268, 353–408, 545–571 (`single-source`).
//!
//! ### Headerless media resolution · proposed Phase 7 policy
//!
//! Apply after the Phase 7 ADR amendment. The earlier demo's rejection of SG is an explicit staging decision. Use the same resolver for scan, open and pathless libretro loads. `ADR-0015` (`docs/adr/0015-sms-gg-family.md`), Phase 7 plan.
//!
//! 1. An explicit supported system choice wins. Otherwise a headerless .sg selects SG and .sc selects SC. Strong conflicting family headers produce a typed ambiguity with candidates and a retry path. Preserve the existing MD/SMS/GG resolver for their media. With only neutral bytes or .bin, length and Z80-like bytes cannot identify SG versus SC. Honour existing successful loads and allow a system override.
//! 2. After verified extraction hash **all** payload bytes with SHA-256 and checked 64-bit length. Strip a prefix only if verified as a container/copier structure. Keep duplicate-looking pages, odd tails and every over-addressable byte. Names, opcode scans and mandatory catalogues play no role.
//! 3. Resolve the board within the selected family in this order: explicit override, manifest wiring, full-payload SHA-256 board-evidence exception, provisional compatibility exception, then default. Report the selection source and addressable extent. A board-evidence exception requires confirmed physical wiring for the payload.
//!
//!    A compatibility exception is provisional loader policy for a payload whose wiring lacks board evidence and cannot be selected by a structural rule. With the same payload and input schedule, reproduce a failure on the default board and recovery on the chosen wiring. In the `SG/SC exception table` (`crates/top-cart/src/sms/sg_exceptions.rs`), tie the full SHA-256 to an issue recording the build, fields and class before and after the board change. Track the physical question in U-0530 or a dedicated unknown. Identify the selection to the user as “board chosen by compatibility exception” and allow an override. Promote the entry when the physical wiring is confirmed, replace it when a structural rule can decide, and remove it if the comparison stops reproducing. A change in the automatically selected wiring can cause a pre-existing state to fail its identity check before public release. `A-SG decision` (`docs/adr/0015-sms-gg-family.md` system resolution board resolution and persistence)
//!
//!    For either system the default board is plain linear through 48 KiB inclusive and Sega paged above that. Both defaults retain the base work RAM at $C000–FFFF (1 KiB mirrored on SG, 2 KiB mirrored on SC). The plain board maps each supplied byte at its file offset. From the first absent byte through $BFFF reads return $FF and writes have no effect. Never repeat a short image at 16 KiB boundaries. For example, a 16 KiB image ends at $3FFF and reads $FF at both $4000 and $8000. This fill is a project choice under ADR-0015. Safari Hunting's ROM enable supports a hole, while a split board can alias ROM. The byte seen in a physical hole is `unknown` ([U-0523]).
//!
//!    Thus a bare 32 KiB `.sc` defaults to internal RAM only (BASIC II A memory layout). $8000–BFFF reads $FF and ignores writes. A 32 KiB `.sg` has the same hole with SG work RAM above it. Equal ROM lengths cannot identify a BASIC pack's RAM wiring ([U-0529]). A typed SC board override selects BASIC II A, II B, III A or III B. For II B, add RAM only at $8000–87FF and leave $8800–BFFF as a hole. For III A, add RAM throughout $8000–BFFF. Both retain the internal RAM mirrors. For III B, replace the entire $8000–FFFF range with 32 KiB of cartridge RAM and disable internal RAM. The physical capacities are documented in \[1] §2-8 (`official`), and the hole fill for an unspecified decode follows project policy.
//! 4. A 48 KiB+1 image retains its partial fourth page. A 5 MiB image hashes and loads in full, even though eight page bits expose at most 4 MiB. Preserve selectable alternatives and identify a known board needing additional hardware. Never reject a working image because its length is unusual, an exception is missing, or a hardware aperture is smaller than the file.
//!
//!
//! [U-0456]: archived source
//! [U-0523]: archived source
//! [U-0529]: archived source
//! [U-0530]: archived source

mod header;
mod mapper;
mod sg_exceptions;
pub mod tablet;

use alloc::boxed::Box;
use top_state::{MemBlock, MemClass, MemId};

pub use header::Header;
use mapper::PAGE_SIZE;
pub use mapper::{Latches, Mapper, SegaWiring};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(u8)]
pub enum System {
    MasterSystem = 1,
    GameGear,
    Sg1000,
    Sc3000,
}

/// Identity of a complete, extracted payload. The loader supplies its SHA-256.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct PayloadIdentity {
    pub sha256: [u8; 32],
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(u8)]
pub enum SramSize {
    KiB8 = 8,
    KiB16 = 16,
    KiB32 = 32,
}

impl SramSize {
    #[must_use]
    pub const fn bytes(self) -> usize {
        self as usize * 1024
    }
}

/// Physical parallel SRAM geometry. The Sega aperture has two 16 KiB
/// banks in slot 2 and bank zero in the upper CPU window.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum SramGeometry {
    Sega(SramSize),
    Codemasters,
    Sg(SgWiring),
}

impl SramGeometry {
    #[must_use]
    pub const fn bytes(self) -> usize {
        match self {
            Self::Sega(size) => size.bytes(),
            Self::Codemasters => SramSize::KiB8.bytes(),
            Self::Sg(wiring) => wiring.ram().1,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct SaveKey {
    pub system: System,
    pub sha256: [u8; 32],
    pub geometry: SramGeometry,
}

#[derive(Clone, Copy, Debug)]
pub struct BatterySave<'a> {
    pub key: SaveKey,
    pub bytes: &'a [u8],
}

/// Fixed SG/SC chip enables. BASIC overrides use 32 KiB of ROM wiring.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(u8)]
pub enum SgWiring {
    Linear = 0,
    SplitRom,
    Othello,
    Castle,
    DahjeeA,
    DahjeeB,
    BasicIIA,
    BasicIIB,
    BasicIIIA,
    BasicIIIB,
    Tablet,
}

impl SgWiring {
    #[must_use]
    pub const fn ram(self) -> (u16, usize, usize) {
        match self {
            Self::Othello => (0x8000, 0x800, 0x2000),
            Self::Castle => (0x8000, 0x2000, 0x2000),
            Self::DahjeeA => (0x2000, 0x2000, 0x2000),
            Self::DahjeeB => (0xc000, 0x2000, 0x4000),
            Self::BasicIIB => (0x8000, 0x800, 0x800),
            Self::BasicIIIA => (0x8000, 0x4000, 0x4000),
            Self::BasicIIIB => (0x8000, 0x8000, 0x8000),
            _ => (0, 0, 0),
        }
    }

    #[must_use]
    pub const fn is_basic(self) -> bool {
        matches!(
            self,
            Self::BasicIIA | Self::BasicIIB | Self::BasicIIIA | Self::BasicIIIB
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Board {
    mapper: Mapper,
    sram: Option<SramSize>,
}

impl Board {
    pub const LINEAR: Self = Self {
        mapper: Mapper::Linear,
        sram: None,
    };

    #[must_use]
    pub const fn sega(wiring: SegaWiring, sram: Option<SramSize>) -> Self {
        Self {
            mapper: Mapper::Sega(wiring),
            sram,
        }
    }

    #[must_use]
    pub const fn codemasters(sram: bool) -> Self {
        Self {
            mapper: Mapper::Codemasters,
            sram: if sram { Some(SramSize::KiB8) } else { None },
        }
    }

    /// Fixed SG/SC wiring with volatile expansion RAM.
    #[must_use]
    pub const fn sg(wiring: SgWiring) -> Self {
        Self {
            mapper: Mapper::Sg(wiring, false),
            sram: None,
        }
    }

    /// Construct explicitly battery-backed fixed wiring from a manifest.
    /// BASIC packs are always volatile.
    #[must_use]
    pub const fn sg_battery(wiring: SgWiring) -> Option<Self> {
        if wiring.ram().1 == 0 || wiring.is_basic() {
            return None;
        }
        Some(Self {
            mapper: Mapper::Sg(wiring, true),
            sram: None,
        })
    }

    #[must_use]
    pub const fn for_sg_payload(bytes: u64) -> Self {
        if bytes <= 0xc000 {
            Self::sg(SgWiring::Linear)
        } else {
            Self {
                mapper: Mapper::SgPaged(SegaWiring::Pages8),
                sram: None,
            }
        }
    }

    /// Discrete SG cartridge with the documented three-bit Sega pager.
    pub const SG_LORETTA: Self = Self {
        mapper: Mapper::SgPaged(SegaWiring::Pages3),
        sram: None,
    };

    #[must_use]
    pub const fn disables_wram(self) -> bool {
        matches!(
            self.mapper,
            Mapper::Sg(SgWiring::BasicIIIB | SgWiring::DahjeeB, _)
        )
    }

    #[must_use]
    pub const fn cont_low(self) -> bool {
        matches!(
            self.mapper,
            Mapper::Sg(SgWiring::BasicIIIA | SgWiring::BasicIIIB, _)
        )
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self.mapper {
            Mapper::Linear => "Linear",
            Mapper::Sega(_) => "Sega",
            Mapper::Codemasters if self.sram.is_some() => "Codemasters with save RAM",
            Mapper::Codemasters => "Codemasters",
            Mapper::Korean => "Korean 16 KiB",
            Mapper::Msx => "MSX / Zemina",
            Mapper::Nemesis => "Nemesis",
            Mapper::FourPak => "4-Pak All Action",
            Mapper::HiCom => "Hi-Com",
            Mapper::SgPaged(_) => "SG/SC Sega paged",
            Mapper::Sg(wiring, _) => match wiring {
                SgWiring::Linear => "SG/SC linear",
                SgWiring::SplitRom => "SG split ROM",
                SgWiring::Othello => "Othello",
                SgWiring::Castle => "The Castle",
                SgWiring::DahjeeA => "Dahjee A",
                SgWiring::DahjeeB => "Dahjee B",
                SgWiring::BasicIIA => "BASIC II A",
                SgWiring::BasicIIB => "BASIC II B",
                SgWiring::BasicIIIA => "BASIC III A",
                SgWiring::BasicIIIB => "BASIC III B",
                SgWiring::Tablet => "Sega Graphic Board (GB-800)",
            },
        }
    }

    /// Highest reachable payload offset plus one. Fixed RAM windows may
    /// leave holes below this limit. Bytes beyond it still belong to the image.
    #[must_use]
    pub const fn sg_rom_aperture(self, bytes: u64) -> Option<u64> {
        let limit = match self.mapper {
            Mapper::Sg(SgWiring::Tablet, _) => 0x2000,
            Mapper::Sg(wiring, _) if wiring.is_basic() => 0x8000,
            Mapper::Sg(SgWiring::SplitRom, _) if bytes <= 0x4000 => 0x4000,
            Mapper::Sg(SgWiring::Othello | SgWiring::Castle, _) => 0x8000,
            Mapper::Sg(SgWiring::DahjeeA, _) if bytes > 0x2000 && bytes <= 0x4000 => 0x2000,
            Mapper::Sg(..) => 0xc000,
            Mapper::SgPaged(wiring) => (wiring.mask() as u64 + 1) * PAGE_SIZE as u64,
            _ => return None,
        };
        Some(if bytes < limit { bytes } else { limit })
    }

    #[must_use]
    pub const fn mapper(self) -> Mapper {
        self.mapper
    }

    #[must_use]
    pub const fn geometry(self) -> Option<SramGeometry> {
        match (self.mapper, self.sram) {
            (Mapper::Sg(wiring, true), _) => Some(SramGeometry::Sg(wiring)),
            (Mapper::Codemasters, Some(_)) => Some(SramGeometry::Codemasters),
            (_, Some(size)) => Some(SramGeometry::Sega(size)),
            (_, None) => None,
        }
    }

    #[must_use]
    pub const fn identity_bytes(self) -> [u8; 2] {
        let mapper = match self.mapper {
            Mapper::Linear => 0,
            Mapper::Sega(wiring) => wiring as u8,
            Mapper::Codemasters => 6,
            Mapper::Korean => 7,
            Mapper::Msx => 8,
            Mapper::Nemesis => 9,
            Mapper::FourPak => 10,
            Mapper::HiCom => 11,
            Mapper::Sg(wiring, battery) => return [0x80 + wiring as u8, battery as u8],
            Mapper::SgPaged(wiring) => return [0x90, wiring as u8],
        };
        let size = match self.sram {
            Some(size) => size as u8,
            None => 0,
        };
        [mapper, size]
    }

    /// Decode a board from its two-byte [`Self::identity_bytes`] encoding.
    #[must_use]
    pub const fn from_identity_bytes(bytes: [u8; 2]) -> Option<Self> {
        let [mapper, size] = bytes;
        match mapper {
            0x80..=0x8a => {
                let wiring = match mapper - 0x80 {
                    0 => SgWiring::Linear,
                    1 => SgWiring::SplitRom,
                    2 => SgWiring::Othello,
                    3 => SgWiring::Castle,
                    4 => SgWiring::DahjeeA,
                    5 => SgWiring::DahjeeB,
                    6 => SgWiring::BasicIIA,
                    7 => SgWiring::BasicIIB,
                    8 => SgWiring::BasicIIIA,
                    9 => SgWiring::BasicIIIB,
                    10 if size == 0 => SgWiring::Tablet,
                    _ => return None,
                };
                let battery = match size {
                    0 => false,
                    1 => true,
                    _ => return None,
                };
                Some(Self {
                    mapper: Mapper::Sg(wiring, battery),
                    sram: None,
                })
            }
            0x90 => {
                let wiring = match size {
                    1 => SegaWiring::Pages3,
                    2 => SegaWiring::Pages5,
                    3 => SegaWiring::Pages5Shift,
                    4 => SegaWiring::Pages6,
                    5 => SegaWiring::Pages8,
                    _ => return None,
                };
                Some(Self {
                    mapper: Mapper::SgPaged(wiring),
                    sram: None,
                })
            }
            _ => {
                let sram = match size {
                    0 => None,
                    8 => Some(SramSize::KiB8),
                    16 => Some(SramSize::KiB16),
                    32 => Some(SramSize::KiB32),
                    _ => return None,
                };
                let mapper = match mapper {
                    0 if sram.is_none() => Mapper::Linear,
                    1 => Mapper::Sega(SegaWiring::Pages3),
                    2 => Mapper::Sega(SegaWiring::Pages5),
                    3 => Mapper::Sega(SegaWiring::Pages5Shift),
                    4 => Mapper::Sega(SegaWiring::Pages6),
                    5 => Mapper::Sega(SegaWiring::Pages8),
                    6 if matches!(sram, None | Some(SramSize::KiB8)) => Mapper::Codemasters,
                    7 if sram.is_none() => Mapper::Korean,
                    8 if sram.is_none() => Mapper::Msx,
                    9 if sram.is_none() => Mapper::Nemesis,
                    10 if sram.is_none() => Mapper::FourPak,
                    11 if sram.is_none() => Mapper::HiCom,
                    _ => return None,
                };
                Some(Self { mapper, sram })
            }
        }
    }

    #[must_use]
    pub const fn for_payload(bytes: u64) -> Self {
        if bytes <= 0xc000 {
            Self::LINEAR
        } else {
            Self::sega(SegaWiring::for_payload(bytes), Some(SramSize::KiB32))
        }
    }
}

/// Stable frontend keys. Auto follows the same selection as a caller with
/// no override. Nemesis 2 uses the ordinary MSX / Zemina layout.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BoardChoice(Option<Board>);

impl BoardChoice {
    const SEGA: Board = Board::sega(SegaWiring::Pages8, Some(SramSize::KiB32));

    pub const OPTIONS: &[(&str, &str, Self)] = &[
        ("auto", "Auto", Self(None)),
        ("sms-linear", "Linear", Self(Some(Board::LINEAR))),
        ("sms-sega", "Sega", Self(Some(Self::SEGA))),
        (
            "sms-codemasters",
            "Codemasters",
            Self(Some(Board::codemasters(false))),
        ),
        (
            "sms-codemasters-sram",
            "Codemasters with save RAM",
            Self(Some(Board::codemasters(true))),
        ),
        ("sms-korean", "Korean 16 KiB", Self::rom(Mapper::Korean)),
        ("sms-msx", "MSX / Zemina", Self::rom(Mapper::Msx)),
        ("sms-nemesis", "Nemesis", Self::rom(Mapper::Nemesis)),
        ("sms-4-pak", "4-Pak All Action", Self::rom(Mapper::FourPak)),
        ("sms-hi-com", "Hi-Com", Self::rom(Mapper::HiCom)),
        Self::sg("sg-linear", SgWiring::Linear),
        Self::sg("sg-split-rom", SgWiring::SplitRom),
        Self::sg("sg-othello", SgWiring::Othello),
        Self::sg("sg-castle", SgWiring::Castle),
        Self::sg("sg-dahjee-a", SgWiring::DahjeeA),
        Self::sg("sg-dahjee-b", SgWiring::DahjeeB),
        (
            "sg-loretta",
            "Loretta paging",
            Self(Some(Board::SG_LORETTA)),
        ),
        Self::sg("sc-basic-ii-a", SgWiring::BasicIIA),
        Self::sg("sc-basic-ii-b", SgWiring::BasicIIB),
        Self::sg("sc-basic-iii-a", SgWiring::BasicIIIA),
        Self::sg("sc-basic-iii-b", SgWiring::BasicIIIB),
        Self::sg("sg-tablet", SgWiring::Tablet),
    ];

    const fn sg(key: &'static str, wiring: SgWiring) -> (&'static str, &'static str, Self) {
        let board = Board::sg(wiring);
        (key, board.label(), Self(Some(board)))
    }

    /// Keep a stored preference only when it applies to the selected system.
    #[must_use]
    pub const fn for_system(self, system: System) -> Self {
        let Some(board) = self.0 else {
            return self;
        };
        let discrete = matches!(system, System::Sg1000 | System::Sc3000);
        match board.mapper() {
            Mapper::Sg(wiring, _) if wiring.is_basic() && !matches!(system, System::Sc3000) => {
                Self(None)
            }
            Mapper::Sg(..) | Mapper::SgPaged(_) if discrete => self,
            Mapper::Sg(..) | Mapper::SgPaged(_) => Self(None),
            _ if discrete => Self(None),
            _ => self,
        }
    }

    /// Explicit board request after filtering by the selected system.
    #[must_use]
    pub const fn request(self) -> Option<BoardRequest> {
        match self.0 {
            Some(board) => Some(BoardRequest::Supported(board)),
            None => None,
        }
    }

    const fn rom(mapper: Mapper) -> Self {
        Self(Some(Board { mapper, sram: None }))
    }

    #[must_use]
    pub fn from_key(key: &str) -> Self {
        Self::parse_key(key).unwrap_or_default()
    }

    #[must_use]
    pub fn parse_key(key: &str) -> Option<Self> {
        Self::OPTIONS
            .iter()
            .find_map(|&(id, _, choice)| (key == id).then_some(choice))
    }

    #[must_use]
    pub fn key(self) -> &'static str {
        Self::OPTIONS
            .iter()
            .find_map(|&(id, _, choice)| (self == choice).then_some(id))
            .unwrap_or("auto")
    }

    #[must_use]
    pub fn select(self, bytes: u64) -> Selection {
        let board = match self.0 {
            Some(board) if board == Self::SEGA => {
                Board::sega(SegaWiring::for_payload(bytes), Some(SramSize::KiB32))
            }
            Some(board) => board,
            None => Board::for_payload(bytes),
        };
        let provenance = if self.0.is_some() {
            Provenance::Override
        } else {
            Provenance::Default
        };
        Selection { board, provenance }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BoardRequest {
    Supported(Board),
    /// The identified wiring needs a cartridge implementation this build lacks.
    Unavailable(&'static str),
}

#[derive(Clone, Copy, Debug)]
pub struct Exception {
    pub sha256: [u8; 32],
    pub board: BoardRequest,
    pub reference: &'static str,
    pub wiring: &'static str,
    pub sweep: Option<SweepEvidence>,
}

/// Evidence for a provisional SG/SC loader choice under ADR-0015.
#[derive(Clone, Copy, Debug)]
pub struct SweepEvidence {
    pub issue: u16,
    pub observation: &'static str,
    /// Revision of the sweep that recorded the original failure.
    pub build: &'static str,
    /// Driver evidence for the wiring. Physical payload identity is tracked by U-0530.
    pub driver_reference: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Provenance {
    Override,
    Manifest,
    Exception {
        compatibility: bool,
        reference: &'static str,
        wiring: &'static str,
    },
    Default,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Selection {
    pub board: Board,
    pub provenance: Provenance,
}

impl Selection {
    #[must_use]
    pub const fn inferred(self) -> bool {
        matches!(self.provenance, Provenance::Default)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProfileRequired {
    pub board: &'static str,
    pub provenance: Provenance,
}

/// Resolve board wiring by explicit override, manifest, documented exception,
/// then actual payload length. The exception list may be empty.
///
/// # Errors
/// Returns the name and provenance of an unavailable board.
pub fn select_board(
    identity: PayloadIdentity,
    override_board: Option<BoardRequest>,
    manifest: Option<BoardRequest>,
    exceptions: &[Exception],
) -> Result<Selection, ProfileRequired> {
    resolve_board(
        identity,
        override_board,
        manifest,
        exceptions,
        Board::for_payload,
    )
}

/// Select fixed or paged SG/SC wiring by the same full-payload precedence.
///
/// # Errors
/// Returns the name and provenance of an unavailable board.
pub fn select_sg_board(
    identity: PayloadIdentity,
    override_board: Option<BoardRequest>,
    manifest: Option<BoardRequest>,
    exceptions: &[Exception],
) -> Result<Selection, ProfileRequired> {
    resolve_board(
        identity,
        override_board,
        manifest,
        exceptions,
        Board::for_sg_payload,
    )
}

/// Built-in SG/SC board exceptions for the requested family. Pass these to
/// [`select_sg_board`] after verifying the full payload identity.
#[must_use]
pub const fn sg_board_exceptions(system: System) -> &'static [Exception] {
    match system {
        System::Sg1000 => sg_exceptions::SG,
        System::Sc3000 => sg_exceptions::SC,
        System::MasterSystem | System::GameGear => &[],
    }
}

fn resolve_board(
    identity: PayloadIdentity,
    override_board: Option<BoardRequest>,
    manifest: Option<BoardRequest>,
    exceptions: &[Exception],
    fallback: fn(u64) -> Board,
) -> Result<Selection, ProfileRequired> {
    let (request, provenance) = if let Some(board) = override_board {
        (board, Provenance::Override)
    } else if let Some(board) = manifest {
        (board, Provenance::Manifest)
    } else if let Some(exception) = exceptions.iter().find(|e| e.sha256 == identity.sha256) {
        (
            exception.board,
            Provenance::Exception {
                compatibility: exception.sweep.is_some(),
                reference: exception.reference,
                wiring: exception.wiring,
            },
        )
    } else {
        (
            BoardRequest::Supported(fallback(identity.bytes)),
            Provenance::Default,
        )
    };
    match request {
        BoardRequest::Supported(board) => Ok(Selection { board, provenance }),
        BoardRequest::Unavailable(board) => Err(ProfileRequired { board, provenance }),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CartError {
    PayloadLength,
    SaveKey,
    SaveLength,
    Wiring,
}

pub struct Cartridge {
    payload: Box<[u8]>,
    identity: PayloadIdentity,
    board: Board,
    latches: Latches,
    tablet: Option<tablet::GraphicBoard>,
    wrap_mask: usize,
    save_key: Option<SaveKey>,
    ram: Option<MemBlock>,
    /// Session cheat patches consulted on ROM reads. Empty unless the
    /// host enabled cheats; never serialized (see top-cheats).
    cheats: top_cheats::Patches,
}

impl Cartridge {
    /// Build from a full, extracted payload and its verified identity.
    /// `sram_id` selects the block path and key for this cartridge instance.
    ///
    /// # Errors
    /// The payload length differs from its identity, or a provided battery
    /// save does not match the selected system, payload and SRAM geometry.
    pub fn new(
        payload: Box<[u8]>,
        identity: PayloadIdentity,
        system: System,
        board: Board,
        save: Option<BatterySave<'_>>,
        sram_id: MemId,
    ) -> Result<Self, CartError> {
        if u64::try_from(payload.len()).ok() != Some(identity.bytes) {
            return Err(CartError::PayloadLength);
        }
        let sg = matches!(system, System::Sg1000 | System::Sc3000);
        if sg != matches!(board.mapper, Mapper::Sg(..) | Mapper::SgPaged(_))
            || matches!(board.mapper, Mapper::Sg(wiring, _) if wiring.is_basic())
                && system != System::Sc3000
        {
            return Err(CartError::Wiring);
        }
        let key = board.geometry().map(|geometry| SaveKey {
            system,
            sha256: identity.sha256,
            geometry,
        });
        if let Some(save) = save {
            let Some(key) = key.filter(|key| *key == save.key) else {
                return Err(CartError::SaveKey);
            };
            if save.bytes.len() != key.geometry.bytes() {
                return Err(CartError::SaveLength);
            }
        }
        let ram = if let Some(key) = key {
            let block = MemBlock::new(sram_id, MemClass::Durable, key.geometry.bytes());
            Some(initialize_sram(block, save))
        } else if let Mapper::Sg(wiring, _) = board.mapper {
            let bytes = wiring.ram().1;
            (bytes != 0).then(|| MemBlock::new(sram_id, MemClass::Volatile, bytes))
        } else {
            None
        };

        let page_size = match board.mapper {
            Mapper::Msx | Mapper::Nemesis => PAGE_SIZE / 2,
            _ => PAGE_SIZE,
        };
        let pages = payload.len() / page_size;
        let wrap_mask = if payload.len() % page_size == 0 && pages.is_power_of_two() {
            pages - 1
        } else {
            usize::MAX
        };
        Ok(Self {
            payload,
            identity,
            board,
            latches: Latches::reset(board.mapper),
            tablet: (board == Board::sg(SgWiring::Tablet)).then(tablet::GraphicBoard::new),
            wrap_mask,
            save_key: key,
            ram,
            cheats: top_cheats::Patches::new(),
        })
    }

    #[must_use]
    pub const fn board(&self) -> Board {
        self.board
    }

    /// Install the session's enabled cheat patches. Only the ROM part
    /// is consulted here, on payload reads; the session applies the
    /// RAM part itself.
    pub fn set_cheats(&mut self, patches: top_cheats::Patches) {
        self.cheats = patches;
    }

    #[must_use]
    pub const fn identity(&self) -> PayloadIdentity {
        self.identity
    }

    #[must_use]
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    #[must_use]
    pub const fn latches(&self) -> Latches {
        self.latches
    }

    #[must_use]
    pub const fn tablet(&self) -> Option<tablet::GraphicBoard> {
        self.tablet
    }

    pub fn tablet_mut(&mut self) -> Option<&mut tablet::GraphicBoard> {
        self.tablet.as_mut()
    }

    pub fn reset(&mut self) {
        if let Some(board) = &mut self.tablet {
            let pen = board.pen();
            *board = tablet::GraphicBoard::new();
            board.set_pen(pen);
        }
        self.latches = Latches::reset(self.board.mapper);
        if self.save_key.is_none()
            && let Some(ram) = &mut self.ram
        {
            let _ = ram.fill(0, ram.len(), 0);
        }
    }

    /// Restore previously validated scalar state.
    pub fn load_latches(&mut self, latches: Latches) {
        debug_assert!(latches.valid_for(self.board));
        self.latches = latches;
    }

    #[must_use]
    pub fn battery_save(&self) -> Option<BatterySave<'_>> {
        self.save_key
            .zip(self.ram.as_ref())
            .map(|(key, block)| BatterySave {
                key,
                bytes: block.bytes(),
            })
    }

    #[must_use]
    pub fn sram(&self) -> Option<&MemBlock> {
        self.ram.as_ref()
    }

    #[must_use]
    pub fn sram_mut(&mut self) -> Option<&mut MemBlock> {
        self.ram.as_mut()
    }

    /// Untimed reads sample a settled converter.
    #[must_use]
    pub fn read(&self, address: u16) -> u8 {
        self.read_at(address, u64::MAX)
    }

    /// Sample a selected cartridge at the read effect. Unclaimed space reads high.
    #[must_use]
    pub fn read_at(&self, address: u16, at: u64) -> u8 {
        if let Some(board) = &self.tablet {
            match tablet::Register::decode(address) {
                Some(tablet::Register::Status) => return board.status(at),
                Some(tablet::Register::Data) => return board.data(at),
                _ if address >= 0x2000 => return 0xff,
                _ => {}
            }
        }
        if let Mapper::Sg(wiring, _) = self.board.mapper {
            if let Some(offset) = sg_ram_offset(wiring, address) {
                return self.read_sram(offset);
            }
            if address >= 0xc000 || wiring.is_basic() && address >= 0x8000 {
                return 0xff;
            }
        }
        let offset = match (self.board.mapper, address) {
            (_, 0xc000..=0xffff) => {
                return self
                    .upper_offset(address)
                    .map_or(0xff, |offset| self.read_sram(offset));
            }
            (Mapper::Sega(_), 0x8000..=0xbfff) if self.latches.slot_two_ram() => {
                return self.read_sram(self.latches.slot_two_offset(address));
            }
            (Mapper::Codemasters, _) if self.latches.codemasters_ram(address) => {
                return self.read_sram(usize::from(address - 0xa000));
            }
            (mapper, _) => {
                self.latches
                    .mapped_offset(mapper, address, self.payload.len(), self.wrap_mask)
            }
        };
        let byte = self.payload.get(offset).copied().unwrap_or(0xff);
        // A Game Genie substitutes this byte when the Z80 address and
        // the compare byte match. The empty set pays one branch.
        if !self.cheats.rom_is_empty()
            && let Some(value) = self.cheats.rom_byte(u32::from(address), byte)
        {
            return value;
        }
        byte
    }

    /// Store to the selected SRAM aperture as decoded before any mapper strobe.
    ///
    /// # Panics
    /// Panics if the physical SRAM block is inconsistent with its geometry.
    pub fn store(&mut self, address: u16, value: u8) {
        let offset = match (self.board.mapper, address) {
            (Mapper::Sg(wiring, _), _) => sg_ram_offset(wiring, address),
            (Mapper::Sega(_), 0x8000..=0xbfff) if self.latches.slot_two_ram() => {
                Some(self.latches.slot_two_offset(address))
            }
            (Mapper::Codemasters, _) if self.latches.codemasters_ram(address) => {
                Some(usize::from(address - 0xa000))
            }
            (_, 0xc000..=0xffff) => self.upper_offset(address),
            _ => None,
        };
        if let Some((offset, block)) = offset.zip(self.sram_mut()) {
            assert!(block.set(offset % block.len(), value));
        }
    }

    /// An untimed strobe completes any conversion immediately.
    pub fn strobe(&mut self, address: u16, value: u8) {
        self.strobe_at(address, value, 0, 0);
    }

    /// Clock the selected mapper after the RAM responders have stored the byte.
    pub fn strobe_at(&mut self, address: u16, value: u8, at: u64, ticks_per_second: u64) {
        if let Some(board) = &mut self.tablet
            && tablet::Register::decode(address) == Some(tablet::Register::AxisSelect)
        {
            board.select_axis(value, at, tablet::conversion_ticks(ticks_per_second));
        }
        self.latches
            .write(self.board.mapper, self.board.sram.is_some(), address, value);
    }

    fn upper_offset(&self, address: u16) -> Option<usize> {
        (matches!(self.board.mapper, Mapper::Sega(_)) && self.latches.upper_ram())
            .then(|| usize::from(address - 0xc000))
    }

    fn read_sram(&self, offset: usize) -> u8 {
        self.sram()
            .map_or(0xff, |block| block.bytes()[offset % block.len()])
    }
}

fn sg_ram_offset(wiring: SgWiring, address: u16) -> Option<usize> {
    let (start, bytes, aperture) = wiring.ram();
    let offset = usize::from(address.checked_sub(start)?);
    (offset < aperture).then(|| offset % bytes)
}

fn initialize_sram(mut block: MemBlock, save: Option<BatterySave<'_>>) -> MemBlock {
    if let Some(save) = save {
        assert!(block.write(0, save.bytes));
    } else {
        assert!(block.fill(0, block.len(), 0xff));
    }
    block
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{vec, vec::Vec};

    const SYSTEM: System = System::MasterSystem;
    const MEM: MemId = MemId {
        path: [0; 4],
        key: 2,
    };

    fn identify(rom: &[u8]) -> PayloadIdentity {
        // Board and mapping tests take already verified identity as input.
        PayloadIdentity {
            bytes: rom.len() as u64,
            sha256: [0x51; 32],
        }
    }

    fn cart(rom: Vec<u8>, board: Option<Board>) -> Cartridge {
        let identity = identify(&rom);
        let board = board.unwrap_or_else(|| Board::for_payload(identity.bytes));
        Cartridge::new(rom.into_boxed_slice(), identity, SYSTEM, board, None, MEM).unwrap()
    }

    #[test]
    fn sg_paging_keeps_partial_pages_and_caps_addressable_extent() {
        for bytes in [0xc001, 5 * 1024 * 1024] {
            let mut rom = vec![0; bytes];
            rom[bytes - 1] = 0x7d;
            let identity = identify(&rom);
            let mut cartridge = Cartridge::new(
                rom.into(),
                identity,
                System::Sg1000,
                Board::for_sg_payload(identity.bytes),
                None,
                MEM,
            )
            .unwrap();
            assert_eq!(cartridge.payload().last(), Some(&0x7d));
            assert!(cartridge.sram().is_none());
            cartridge.strobe(0xffff, if bytes == 0xc001 { 3 } else { 255 });
            if bytes == 0xc001 {
                assert_eq!(
                    [cartridge.read(0x8000), cartridge.read(0x8001)],
                    [0x7d, 0xff]
                );
            } else {
                assert_eq!(cartridge.read(0xbfff), 0);
            }
            cartridge.strobe(0xfffc, 0x18);
            assert_eq!(cartridge.read(0xc000), 0xff);
        }
    }

    #[test]
    fn typed_basic_wiring_preserves_payload_outside_the_rom_aperture() {
        let board = Board::sg(SgWiring::BasicIIA);
        for bytes in [0x7fff, 0x8001] {
            let rom = vec![0x42; bytes];
            let identity = identify(&rom);
            let cart =
                Cartridge::new(rom.into(), identity, System::Sc3000, board, None, MEM).unwrap();
            assert_eq!(cart.identity(), identity);
            assert_eq!(cart.payload().len(), bytes);
            assert_eq!(cart.read(0x7ffe), 0x42);
            assert_eq!(cart.read(0x8000), 0xff);
        }
    }

    #[test] // single-source, S-SG-SYS program media and RAM decoding
    fn sg_wirings_decode_rom_ram_and_page_strobes() {
        let open = |system, payload: Vec<u8>, board| {
            let identity = PayloadIdentity {
                bytes: payload.len() as u64,
                sha256: [0; 32],
            };
            Cartridge::new(payload.into(), identity, system, board, None, MEM).unwrap()
        };
        let mut packed = vec![0x11; 0x2000];
        packed.extend(vec![0x22; 0x2000]);
        for payload in [packed, [vec![0x11; 0x8000], vec![0x22; 0x2000]].concat()] {
            let mut cart = open(System::Sg1000, payload, Board::sg(SgWiring::SplitRom));
            for (addr, expected) in [
                (0, 0x11),
                (0x2000, 0x11),
                (0x7fff, 0x11),
                (0x8000, 0x22),
                (0x9fff, 0x22),
                (0xa000, 0xff),
            ] {
                cart.store(addr, 0x80);
                cart.strobe(addr, 0x80);
                assert_eq!(cart.read(addr), expected, "{addr:04x}");
            }
        }
        for (wiring, first, mirror, limit, wram_enabled) in [
            (SgWiring::Othello, 0x8000, Some(0x800), 0x9fff, true),
            (SgWiring::Castle, 0x8000, None, 0x9fff, true),
            (SgWiring::DahjeeA, 0x2000, None, 0x3fff, true),
            (SgWiring::DahjeeB, 0xc000, Some(0x2000), 0xffff, false),
            (SgWiring::BasicIIIA, 0x8000, None, 0xbfff, true),
            (SgWiring::BasicIIIB, 0x8000, None, 0xffff, false),
        ] {
            let board = Board::sg(wiring);
            assert_eq!(!board.disables_wram(), wram_enabled);
            let system = if wiring.is_basic() {
                System::Sc3000
            } else {
                System::Sg1000
            };
            let mut cart = open(system, vec![0x33; 0xc000], board);
            cart.store(first, 0x41);
            cart.store(limit, 0x42);
            assert_eq!(cart.read(first), 0x41);
            assert_eq!(cart.read(limit), 0x42);
            cart.store(first - 1, 0x80);
            assert_eq!(cart.read(first - 1), 0x33);
            if let Some(stride) = mirror {
                for alias in (first..limit).step_by(stride) {
                    assert_eq!(cart.read(alias), 0x41);
                }
                cart.store(first + u16::try_from(stride).unwrap(), 0x43);
                assert_eq!(cart.read(first), 0x43);
            }
        }

        let mut cart = open(
            System::Sg1000,
            (0..8).flat_map(|page| vec![0x10 + page; 0x4000]).collect(),
            Board::SG_LORETTA,
        );
        for address in [0x8000, 0xfffc] {
            cart.store(address, 7);
            cart.strobe(address, 7);
            assert_eq!(cart.read(0x8000), 0x12);
        }
        for (latch, window, page) in [
            (0xfffd, 0x0400, 5),
            (0xfffe, 0x4000, 6),
            (0xffff, 0x8000, 7),
        ] {
            cart.store(latch, 0xf8 | page);
            assert_ne!(cart.read(window), 0x10 + page);
            cart.strobe(latch, 0xf8 | page);
            assert_eq!(cart.read(window), 0x10 + page);
        }
        assert_eq!(cart.read(0x03ff), 0x10);
        assert!(!cart.board().disables_wram());
    }

    #[test]
    fn builtin_sg_cartridge_entries_have_unique_hashes_and_board_or_sweep_evidence() {
        let mut hashes = alloc::collections::BTreeSet::new();
        for system in [System::Sg1000, System::Sc3000] {
            for entry in sg_board_exceptions(system) {
                assert!(
                    hashes.insert(entry.sha256),
                    "duplicate hash {:02x?}",
                    entry.sha256
                );
                assert!(!entry.wiring.trim().is_empty());
                assert!(BoardChoice::OPTIONS.iter().any(|&(_, _, choice)| {
                    choice.for_system(system).request() == Some(entry.board)
                }));
                if entry.board == BoardRequest::Supported(Board::sg(SgWiring::Tablet)) {
                    assert_eq!(system, System::Sg1000);
                    assert_eq!(entry.reference, "GB-800");
                    assert!(entry.sweep.is_none());
                    continue;
                }
                assert_eq!(entry.reference, "U-0530");
                let evidence = entry.sweep.expect("compatibility requires sweep evidence");
                assert_eq!(evidence.build, "7713c17f");
                assert!(!evidence.observation.trim().is_empty());
                assert!(matches!(evidence.issue, 561..=564));
                assert_eq!(
                    evidence.driver_reference.is_some(),
                    matches!(
                        entry.sha256[..4],
                        [0x30, 0x5a, 0xd1, 0xed] | [0xae, 0x20, 0x56, 0x8a]
                    )
                );
            }
        }
        assert_eq!(hashes.len(), 28);
    }

    #[test]
    fn builtin_sg_cartridge_wiring_is_scoped_to_the_family_and_full_hash() {
        for (system, other) in [
            (System::Sg1000, System::Sc3000),
            (System::Sc3000, System::Sg1000),
        ] {
            let exceptions = sg_board_exceptions(system);
            assert!(!exceptions.is_empty());
            for entry in exceptions {
                let mut identity = PayloadIdentity {
                    bytes: if entry.sweep.is_none() { 8192 } else { 0x8000 },
                    sha256: entry.sha256,
                };
                let BoardRequest::Supported(board) = entry.board else {
                    panic!("expected supported sweep wiring");
                };
                let selected = select_sg_board(identity, None, None, exceptions).unwrap();
                assert_eq!(selected.board, board);
                assert_eq!(
                    selected.provenance,
                    Provenance::Exception {
                        compatibility: entry.sweep.is_some(),
                        reference: entry.reference,
                        wiring: entry.wiring,
                    }
                );
                let linear = Board::sg(SgWiring::Linear);
                let explicit = Some(BoardRequest::Supported(linear));
                assert_eq!(
                    select_sg_board(identity, explicit, None, exceptions).unwrap(),
                    Selection {
                        board: linear,
                        provenance: Provenance::Override,
                    }
                );
                assert!(
                    select_sg_board(identity, None, None, sg_board_exceptions(other))
                        .unwrap()
                        .inferred()
                );
                identity.sha256[31] ^= 1;
                let fallback = select_sg_board(identity, None, None, exceptions).unwrap();
                assert_eq!(fallback.board, linear);
                assert!(fallback.inferred());
            }
        }
    }

    #[test]
    fn sg_tablet_decodes_the_rom_and_resets_the_converter_but_keeps_the_pen() {
        let payload = vec![0x42; 0xc000];
        let identity = identify(&payload);
        let mut cart = Cartridge::new(
            payload.into(),
            identity,
            System::Sg1000,
            Board::sg(SgWiring::Tablet),
            None,
            MEM,
        )
        .unwrap();
        assert_eq!(cart.read(0x1fff), 0x42);
        for address in [0x2000, 0x5fff, 0x6000, 0x7fff] {
            assert_eq!(cart.read(address), 0xff);
        }
        cart.tablet_mut()
            .unwrap()
            .set_pen(tablet::Pen::at_pixel(12, 45, true));
        cart.strobe_at(0x6000, 0, 200, 1_000_000);
        for address in [0x5fff, 0x8000, 0xa000, 0xbfff] {
            cart.strobe_at(address, 1, 250, 1_000_000);
        }
        assert_eq!(cart.read_at(0x8000, 299), tablet::STATUS_BUSY);
        assert_eq!(cart.read_at(0xa000, 299), 12);
        assert_eq!(cart.read_at(0x9fff, 300), 0);
        assert_eq!(cart.read_at(0xbfff, 300), 77);
        cart.strobe_at(0x7fff, 1, 301, 1_000_000);
        cart.reset();
        assert_eq!(cart.read_at(0x8000, 302), 0);
        assert_eq!(cart.read_at(0xa000, 302), 12);
    }

    #[test]
    fn sg_tablet_board_evidence_matches_the_complete_program_digest() {
        let identity = PayloadIdentity {
            bytes: 8192,
            sha256: *b"\xfd\x29\x91\xf6\xc0\xfd\x3e\x4c\xa4\x78\xed\x16\xb7\x3a\xef\x25\x74\x6c\x94\x82\xc8\x89\x6f\xd3\xbc\x3a\xe7\x12\xdc\x16\x6e\xe0",
        };
        let entries = sg_board_exceptions(System::Sg1000);
        let selection = select_sg_board(identity, None, None, entries).unwrap();
        assert_eq!(selection.board, Board::sg(SgWiring::Tablet));
        assert_eq!(selection.board.identity_bytes(), [0x8a, 0]);
        assert_eq!(selection.board.sg_rom_aperture(0x8000), Some(8192));
        let manifest = Some(BoardRequest::Supported(Board::sg(SgWiring::Linear)));
        assert_eq!(
            select_sg_board(identity, None, manifest, entries)
                .unwrap()
                .provenance,
            Provenance::Manifest
        );
    }

    #[test]
    fn sg_wiring_precedence_and_backed_geometry_are_explicit() {
        let identity = PayloadIdentity {
            bytes: 0x8000,
            sha256: [5; 32],
        };
        let guessed = select_sg_board(identity, None, None, &[]).unwrap();
        assert_eq!(guessed.board, Board::sg(SgWiring::Linear));
        let manifest = Board::sg_battery(SgWiring::Castle).unwrap();
        let other = Board::sg(SgWiring::BasicIIIB);
        let exceptions = [Exception {
            sha256: identity.sha256,
            board: BoardRequest::Supported(other),
            reference: "synthetic",
            wiring: "32 KiB mapped RAM",
            sweep: None,
        }];
        let declared = Some(BoardRequest::Supported(manifest));
        let override_board = Some(BoardRequest::Supported(Board::sg(SgWiring::BasicIIA)));
        assert_eq!(
            select_sg_board(identity, override_board, declared, &exceptions)
                .unwrap()
                .provenance,
            Provenance::Override
        );
        assert_eq!(
            select_sg_board(identity, None, declared, &exceptions)
                .unwrap()
                .board,
            manifest
        );
        assert_eq!(
            select_sg_board(identity, None, None, &exceptions)
                .unwrap()
                .board,
            other
        );
        let open = |system, board, save| {
            Cartridge::new(vec![0; 0x8000].into(), identity, system, board, save, MEM)
        };
        let mut sg = open(System::Sg1000, manifest, None).unwrap();
        sg.store(0x8000, 0x43);
        sg.reset();
        let save = sg.battery_save().unwrap();
        assert_eq!(save.key.geometry, SramGeometry::Sg(SgWiring::Castle));
        assert_eq!(save.bytes[0], 0x43);
        assert_eq!(
            open(System::Sg1000, manifest, Some(save))
                .unwrap()
                .read(0x8000),
            0x43
        );
        assert!(matches!(
            open(System::Sc3000, manifest, Some(save)),
            Err(CartError::SaveKey)
        ));
        assert!(matches!(
            open(System::Sg1000, Board::sg(SgWiring::Castle), Some(save)),
            Err(CartError::SaveKey)
        ));
        for basic in [
            SgWiring::BasicIIA,
            SgWiring::BasicIIB,
            SgWiring::BasicIIIA,
            SgWiring::BasicIIIB,
        ] {
            assert_eq!(Board::sg_battery(basic), None);
        }
    }

    #[test]
    fn extended_mapper_writes_do_not_change_linear_or_sega_latches() {
        for board in [Board::LINEAR, Board::sega(SegaWiring::Pages3, None)] {
            let mut cart = cart(vec![0; 0x8000], Some(board));
            let original = cart.latches;
            for address in [0, 1, 2, 3, 0x3ffe, 0x4000, 0x7fff, 0x8000, 0xa000, 0xbfff] {
                cart.strobe(address, 0xff);
            }
            assert_eq!(cart.latches, original);
        }
    }

    #[test]
    fn board_selection_precedence_and_unsupported_wiring() {
        let identity = PayloadIdentity {
            bytes: 48 * 1024 + 1,
            sha256: [7; 32],
        };
        let forced = Board::sega(SegaWiring::Pages6, Some(SramSize::KiB8));
        let manifest = Board::sega(SegaWiring::Pages5, None);
        let exceptions = [Exception {
            sha256: identity.sha256,
            board: BoardRequest::Supported(Board::LINEAR),
            reference: "synthetic board",
            wiring: "direct address decode",
            sweep: None,
        }];
        let choose =
            |user, declared, list: &[Exception]| select_board(identity, user, declared, list);
        let user = Some(BoardRequest::Supported(forced));
        let declared = Some(BoardRequest::Supported(manifest));
        assert_eq!(
            choose(user, declared, &exceptions).unwrap(),
            Selection {
                board: forced,
                provenance: Provenance::Override,
            }
        );
        assert_eq!(
            choose(None, declared, &exceptions).unwrap(),
            Selection {
                board: manifest,
                provenance: Provenance::Manifest,
            }
        );
        let provenance = Provenance::Exception {
            compatibility: false,
            reference: "synthetic board",
            wiring: "direct address decode",
        };
        assert_eq!(
            choose(None, None, &exceptions).unwrap(),
            Selection {
                board: Board::LINEAR,
                provenance,
            }
        );
        let mut other = exceptions;
        other[0].sha256[31] ^= 1;
        assert_eq!(
            choose(None, None, &other).unwrap(),
            Selection {
                board: Board::sega(SegaWiring::Pages3, Some(SramSize::KiB32)),
                provenance: Provenance::Default,
            }
        );
        let unavailable = BoardRequest::Unavailable("Codemasters");
        assert_eq!(
            choose(Some(unavailable), declared, &exceptions),
            Err(ProfileRequired {
                board: "Codemasters",
                provenance: Provenance::Override,
            })
        );
        assert_eq!(
            choose(None, Some(unavailable), &exceptions),
            Err(ProfileRequired {
                board: "Codemasters",
                provenance: Provenance::Manifest,
            })
        );
        other[0] = Exception {
            board: unavailable,
            ..exceptions[0]
        };
        assert_eq!(
            choose(None, None, &other),
            Err(ProfileRequired {
                board: "Codemasters",
                provenance,
            })
        );
        assert_eq!(Board::for_payload(48 * 1024), Board::LINEAR);
    }

    fn pages(count: u8, size: usize) -> Vec<u8> {
        (0..count)
            .flat_map(|page| core::iter::repeat_n(page, size))
            .collect()
    }

    fn chosen(key: &str, len: usize) -> Board {
        BoardChoice::from_key(key).select(len as u64).board
    }

    #[test]
    fn frontend_overrides_roundtrip_and_preserve_auto_fallback() {
        for &(key, _, choice) in BoardChoice::OPTIONS {
            assert_eq!(BoardChoice::from_key(key), choice);
            assert_eq!(choice.key(), key);
            for len in [0xc000, 0xc001, 0x50_0200] {
                let selection = choice.select(len);
                if key == "auto" {
                    assert_eq!(selection.board, Board::for_payload(len));
                    assert_eq!(selection.provenance, Provenance::Default);
                } else {
                    assert_eq!(selection.provenance, Provenance::Override);
                }
            }
        }
        let forced = chosen("sms-sega", PAGE_SIZE);
        assert!(matches!(forced.mapper(), Mapper::Sega(SegaWiring::Pages3)));
        assert_eq!(chosen("sms-linear", 0x50_0200), Board::LINEAR);
        assert_eq!(BoardChoice::from_key("md-option").key(), "auto");
    }

    #[test]
    fn codemasters_slot_wide_write_and_sram_policy_u0457() {
        let mut rom_only = cart(pages(130, PAGE_SIZE), Some(Board::codemasters(false)));
        assert_eq!(
            [
                rom_only.read(0),
                rom_only.read(0x4000),
                rom_only.read(0x8000)
            ],
            [0, 1, 0]
        );
        for (reg, probe, page) in [(0x03ff, 0, 3), (0x4abc, 0x4000, 0x81), (0xbfff, 0xa000, 2)] {
            rom_only.strobe(reg, page);
            assert_eq!(rom_only.read(probe), page);
        }
        assert!(rom_only.sram().is_none());

        let mut backed = cart(pages(8, PAGE_SIZE), Some(Board::codemasters(true)));
        backed.strobe(0x4001, 4);
        backed.strobe(0x7fff, 0x81);
        assert_eq!(backed.read(0x4000), 4);
        assert_eq!(backed.read(0xa011), 0xff);
        backed.store(0xa011, 0x52);
        backed.strobe(0xa011, 0x52);
        assert_eq!(backed.read(0xa011), 0x52);
        assert_eq!(backed.read(0x8000), 0);
        backed.strobe(0x9fff, 5);
        assert_eq!(backed.read(0x9fff), 5);
        assert_eq!(backed.read(0xa011), 0x52);
        backed.strobe(0x4000, 2);
        assert_eq!(backed.read(0x4000), 2);
        assert_eq!(backed.read(0xa011), 5);
        backed.reset();
        assert_eq!([backed.read(0x4000), backed.read(0x8000)], [1, 0]);
        backed.strobe(0x4000, 0x80);
        assert_eq!(backed.read(0xa011), 0x52);
    }

    #[test]
    fn korean_a_exact_strobe_and_reset_single_source() {
        let mut cartridge = cart(pages(8, PAGE_SIZE), Some(chosen("sms-korean", 0x20000)));
        assert_eq!(cartridge.read(0x8000), 2);
        for address in [0x8000, 0xa001, 0xbfff, 0xffff] {
            cartridge.strobe(address, 5);
            assert_eq!(cartridge.read(0xa000), 2);
        }
        cartridge.strobe(0xa000, 13);
        assert_eq!(
            [
                cartridge.read(0),
                cartridge.read(0x7fff),
                cartridge.read(0x8000)
            ],
            [0, 1, 5]
        );
        cartridge.reset();
        assert_eq!(cartridge.read(0xbfff), 2);
    }

    #[test]
    fn msx_and_nemesis_window_order_and_single_source_reset() {
        const BANK: usize = 0x2000;
        for (key, first) in [("sms-msx", 0), ("sms-nemesis", 7)] {
            let mut cartridge = cart(pages(8, BANK), Some(chosen(key, 8 * BANK)));
            let window = |cart: &Cartridge| {
                [0, 0x2000, 0x4000, 0x6000, 0x8000, 0xa000].map(|address| cart.read(address))
            };
            assert_eq!(window(&cartridge), [first, 1, 2, 3, 4, 5]);
            cartridge.strobe(4, 6);
            cartridge.strobe(0x2000, 6);
            assert_eq!(window(&cartridge), [first, 1, 2, 3, 4, 5]);
            for (register, value) in [(0, 3), (1, 2), (2, 5), (3, 12)] {
                cartridge.strobe(register, value);
            }
            assert_eq!(window(&cartridge), [first, 1, 5, 4, 3, 2]);
            cartridge.reset();
            assert_eq!(window(&cartridge), [first, 1, 2, 3, 4, 5]);
        }
    }

    #[test]
    fn four_pak_recomputes_slot_two_on_either_write_single_source() {
        let mut cartridge = cart(pages(64, PAGE_SIZE), Some(chosen("sms-4-pak", 0x10_0000)));
        assert_eq!(
            [
                cartridge.read(0),
                cartridge.read(0x4000),
                cartridge.read(0x8000)
            ],
            [0, 1, 2]
        );
        for address in [0x3fff, 0x7ffe, 0xbffe] {
            cartridge.strobe(address, 9);
        }
        assert_eq!(
            [
                cartridge.read(0),
                cartridge.read(0x4000),
                cartridge.read(0x8000)
            ],
            [0, 1, 2]
        );
        cartridge.strobe(0x3ffe, 0x24);
        assert_eq!([cartridge.read(0), cartridge.read(0x8000)], [0x24, 0x20]);
        cartridge.strobe(0x7fff, 11);
        cartridge.strobe(0xbfff, 8);
        assert_eq!([cartridge.read(0x4000), cartridge.read(0xbfff)], [11, 0x28]);
        cartridge.strobe(0x3ffe, 0x35);
        assert_eq!(cartridge.read(0x8000), 0x38);
        cartridge.reset();
        cartridge.strobe(0xbfff, 8);
        assert_eq!(cartridge.read(0x8000), 8);
    }

    #[test]
    fn hi_com_wraps_three_banks_and_keeps_partial_tail_single_source() {
        const BANK: usize = 0x8000;
        let mut image = pages(3, BANK);
        image.truncate(2 * BANK + 1);
        let mut cartridge = cart(image, Some(chosen("sms-hi-com", 3 * BANK)));
        assert_eq!(cartridge.read(0x7fff), 0);
        cartridge.strobe(0xdfff, 4);
        assert_eq!(cartridge.read(0), 0);
        cartridge.strobe(0xffff, 4);
        assert_eq!(cartridge.read(0x7fff), 1);
        cartridge.strobe(0xffff, 5);
        assert_eq!(
            [cartridge.read(0), cartridge.read(1), cartridge.read(0x8000)],
            [2, 0xff, 0xff]
        );
        cartridge.reset();
        assert_eq!(cartridge.read(0), 0);
    }

    #[test]
    fn raw_tail_is_directly_readable_on_linear_board() {
        let mut rom = vec![0; PAGE_SIZE + 512];
        rom[0..3].copy_from_slice(&[0x32, 0xff, 0xff]);
        rom[PAGE_SIZE..].fill(0x6a);
        let mut cartridge = cart(rom, None);
        cartridge.strobe(0xffff, 0xff);
        assert_eq!(cartridge.read(0x4000), 0x6a);
        assert_eq!(cartridge.read(0x41ff), 0x6a);
        assert_eq!(cartridge.read(0x4200), 0xff);
        assert_eq!(cartridge.latches(), Latches::power_on());
    }

    #[test]
    fn sega_partial_pages_and_wrapping_only_complete_powers_of_two() {
        let mut rom = vec![0x31; 65 * 1024];
        rom[4 * PAGE_SIZE..].fill(0x45);
        let mut partial = cart(rom, None);
        partial.strobe(0xffff, 4);
        assert_eq!(partial.read(0x83ff), 0x45);
        assert_eq!(partial.read(0x8400), 0xff);
        partial.strobe(0xffff, 5);
        assert_eq!(partial.read(0x8000), 0xff);

        let mut rom = vec![0x26; 4 * PAGE_SIZE];
        rom[PAGE_SIZE] = 0x55;
        let mut full = cart(rom, None);
        full.strobe(0xffff, 5);
        assert_eq!(full.read(0x8000), 0x55);

        let mut uneven = cart(vec![0x58; 5 * PAGE_SIZE], None);
        uneven.strobe(0xffff, 5);
        assert_eq!(uneven.read(0x8000), 0xff);
        uneven.strobe(0xffff, 12);
        assert_eq!(uneven.read(0x8000), 0x58);
    }

    #[test]
    fn sega_wiring_boundaries_reach_each_connected_page_bit() {
        for (bytes, page, expected) in [
            (0x2_0000, 8, 0),
            (0x2_0001, 8, 8),
            (0x7_ffff, 16, 16),
            (0x8_0000, 16, 16),
            (0x8_0001, 32, 32),
            (0x10_0000, 63, 63),
            (0x10_0001, 64, 64),
        ] {
            let mut rom = vec![0; bytes];
            for (page, bank) in (0u8..).zip(rom.chunks_mut(PAGE_SIZE)) {
                bank.fill(page);
            }
            let mut cartridge = cart(rom, None);
            cartridge.strobe(0xffff, page);
            assert_eq!(cartridge.read(0x8000), expected, "payload {bytes:#x}");
        }
    }

    #[test]
    fn sega_keeps_fixed_kib_and_updates_all_slots_on_shift_strobe() {
        let mut rom = vec![0; 32 * PAGE_SIZE];
        for (page, bank) in (0u8..).zip(rom.chunks_exact_mut(PAGE_SIZE)) {
            bank.fill(page);
        }
        let mut cartridge = cart(rom, None);
        cartridge.strobe(0xfffc, 1);
        assert_eq!(cartridge.read(0x0400), 0);
        assert_eq!(cartridge.read(0x4000), 1);
        assert_eq!(cartridge.read(0x8000), 2);
        cartridge.strobe(0xfffe, 10);
        assert_eq!(cartridge.read(0x03ff), 0);
        assert_eq!(cartridge.read(0x0400), 24);
        assert_eq!(cartridge.read(0x4000), 2);
        assert_eq!(cartridge.read(0x8000), 26);

        for (control, shift) in [(2, 16), (3, 8), (0, 0)] {
            cartridge.strobe(0xfffc, control);
            cartridge.strobe(0xffff, 0);
            assert_eq!(cartridge.read(0x8000), shift);
        }
    }

    #[test]
    fn sega_keeps_a_large_payload_and_uses_only_eight_register_bits() {
        let mut rom = vec![0; 5 * 1024 * 1024 + 1];
        rom[255 * PAGE_SIZE] = 0xaa;
        rom[256 * PAGE_SIZE] = 0xbb;
        rom[5 * 1024 * 1024] = 0xcc;
        let mut cartridge = cart(rom, None);
        assert_eq!(cartridge.identity().bytes, 5 * 1024 * 1024 + 1);
        assert_eq!(cartridge.payload()[256 * PAGE_SIZE], 0xbb);
        assert_eq!(cartridge.payload().last(), Some(&0xcc));
        cartridge.strobe(0xffff, 0xff);
        assert_eq!(cartridge.read(0x8000), 0xaa);
        cartridge.strobe(0xffff, 0);
        assert_eq!(cartridge.read(0x8000), 0);
    }

    #[test]
    fn sega_sram_aperture_mirrors_physical_size_and_restores_rom() {
        for size in [
            None,
            Some(SramSize::KiB8),
            Some(SramSize::KiB16),
            Some(SramSize::KiB32),
        ] {
            let board = Board::sega(SegaWiring::Pages3, size);
            let mut cartridge = cart(vec![0xaa; 4 * PAGE_SIZE], Some(board));
            cartridge.strobe(0xfffc, 8);
            assert_eq!(cartridge.read(0x8000), 0xff);
            cartridge.store(0x8000, 0x31);
            cartridge.strobe(0xfffc, 0x1c);
            assert_eq!(cartridge.read(0xc000), size.map_or(0xff, |_| 0x31));
            cartridge.store(0x8000, 0x52);
            assert_eq!(
                cartridge.read(0xc000),
                match size {
                    None => 0xff,
                    Some(SramSize::KiB32) => 0x31,
                    _ => 0x52,
                }
            );
            assert_eq!(
                cartridge.read(0xa000),
                if size == Some(SramSize::KiB8) {
                    0x52
                } else {
                    0xff
                }
            );
            cartridge.strobe(0xfffc, 0);
            assert_eq!(cartridge.read(0x8000), 0xaa);
        }
    }

    #[test]
    fn board_identity_bytes_round_trip_and_reject_invalid() {
        let mut boards = vec![
            Board::LINEAR,
            Board::codemasters(false),
            Board::codemasters(true),
            Board::SG_LORETTA,
        ];
        for wiring in [
            SegaWiring::Pages3,
            SegaWiring::Pages5,
            SegaWiring::Pages5Shift,
            SegaWiring::Pages6,
            SegaWiring::Pages8,
        ] {
            for sram in [
                None,
                Some(SramSize::KiB8),
                Some(SramSize::KiB16),
                Some(SramSize::KiB32),
            ] {
                boards.push(Board::sega(wiring, sram));
            }
        }
        for &(_, _, choice) in BoardChoice::OPTIONS {
            if let Some(BoardRequest::Supported(board)) = choice.request() {
                boards.push(board);
            }
        }
        for wiring in [
            SgWiring::Othello,
            SgWiring::Castle,
            SgWiring::DahjeeA,
            SgWiring::DahjeeB,
        ] {
            boards.push(Board::sg_battery(wiring).unwrap());
        }
        for board in boards {
            assert_eq!(
                Board::from_identity_bytes(board.identity_bytes()),
                Some(board)
            );
        }
        for invalid in [
            [0, 8],
            [6, 16],
            [7, 8],
            [12, 0],
            [0x80, 2],
            [0x8b, 0],
            [0x8a, 1],
            [0x90, 0],
            [0x90, 6],
            [0xff, 0],
        ] {
            assert_eq!(Board::from_identity_bytes(invalid), None, "{invalid:?}");
        }
    }
}
