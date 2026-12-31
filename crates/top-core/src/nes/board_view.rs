// SPDX-License-Identifier: MPL-2.0
//! Strictly peek-only NES cartridge board bank map and mapper IRQ snapshot
//! (`ADR-0029` §§6.1, 8; `S-NES-BOARD` §§3–6).
//!
//! # Overview
//!
//! Projects the live cartridge banking map across every merged board family
//! (`NROM`, discrete Tier-1 boards, `MMC3`/`MMC6`/`MC-ACC`/`DxROM`, `MMC1`,
//! `FME-7`/`5A`/`5B`, `MMC2`/`MMC4`, `VRC2`/`VRC4`, Namco `163`, `VRC6a`/`VRC6b`,
//! `FDS`, `VRC7`, `MMC5`/`MMC5A`, and the Tier-2 mappers) together with
//! mapper IRQ counter/reload state and board-specific register latches.
//!
//! # Guarantees
//!
//! 1. All reads borrow `&NesMachine` exclusively and inspect immutable
//!    cartridge state snapshots (`save_state`, `config`, `prg_rom_offset`,
//!    `mirroring`, `debug_snapshot`) without clocking any latch, `A12` filter,
//!    IRQ counter, or sound-RAM cursor. \[1]
//! 2. CPU cartridge space `$6000–$FFFF` is projected onto five 8 KiB windows
//!    (`$6000`, `$8000`, `$A000`, `$C000`, `$E000`) whose physical offsets match
//!    live CPU fetches bit-for-bit. \[2]
//! 3. CHR banking delegates to [`super::ppu_view::chr_bank_map`], and logical
//!    nametables `$2000–$2FFF` distinguish `CIRAM` pages from cartridge
//!    CHR-mapped nametables (Namco `163`, `VRC6`, `Sunsoft-4`), `MMC5` `ExRAM`,
//!    and `MMC5` fill mode. \[1]\[2]
//!
//! # Known unknowns
//!
//! None beyond the underlying board unknowns (`U-1140`–`U-1149`, `U-1152`–`U-1168`,
//! `U-1180`, `U-1181`).
//!
//! # References
//!
//! 1. `crates/top-core/src/nes/ppu_view.rs:267-490`,
//!    `crates/top-core/src/nes/board.rs:1-695`.
//! 2. `crates/top-cart/src/nes/{nrom,discrete,mmc1,mmc3,fme7,mmc24,vrc24,n163,vrc6,fds,vrc7,mmc5,tier2}.rs`.

use top_cart::nes::tier2::{Tier2Board, Tier2NametableTarget, Tier2WramStatus};

use super::{
    DiscreteVariant, FdsBoard, Mirroring, Mmc1Variant, Mmc3Revision, Mmc5Board, Mmc5Revision,
    Mmc24Variant, N163AudioLevel, NesBoard, NesBoardTrait, NesChrBankMap, NesMachine, Vrc6Board,
    Vrc6Variant, Vrc7Board, Vrc7Variant, Vrc24Variant, physical_nametable_pages,
};

const PRG_8K: usize = 0x2000;
const CHR_1K: usize = 0x0400;
const N163_CIRAM_START: u8 = 0xe0;

const MMC3_A12_HIGH: u8 = 1 << 0;
const MMC3_IRQ_RELOAD: u8 = 1 << 1;
const MMC3_IRQ_ENABLED: u8 = 1 << 2;
const MMC3_IRQ_PENDING: u8 = 1 << 3;

const FME7_IRQ_ENABLE: u8 = 0x01;
const FME7_COUNT_ENABLE: u8 = 0x80;

const VRC_IRQ_AFTER_ACK: u8 = 1;
const VRC_IRQ_ENABLE: u8 = 2;
const VRC_IRQ_CYCLE_MODE: u8 = 4;

const FDS_IRQ_TIMER_PENDING: u8 = 1 << 0;
const FDS_IRQ_DISK_PENDING: u8 = 1 << 1;
const FDS_IRQ_DISK_ENABLED: u8 = 1 << 2;

const MMC5_IRQ_SCANLINE_ENABLED: u8 = 1 << 0;
const MMC5_IRQ_SCANLINE_PENDING: u8 = 1 << 1;
const MMC5_IRQ_IN_FRAME: u8 = 1 << 2;
const MMC5_IRQ_PCM_ENABLED: u8 = 1 << 3;
const MMC5_IRQ_PCM_PENDING: u8 = 1 << 4;
const MMC5_IRQ_TIMER_PENDING: u8 = 1 << 5;

const TIER2_IRQ_ENABLED: u8 = 1 << 0;
const TIER2_IRQ_PENDING: u8 = 1 << 1;
const TIER2_IRQ_RELOAD: u8 = 1 << 2;
const TIER2_IRQ_A12_HIGH: u8 = 1 << 3;
const TIER2_IRQ_CPU_MODE: u8 = 1 << 4;

/// Mounted cartridge board family and resolved wiring variant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NesBoardKind {
    Nrom,
    Discrete(DiscreteVariant),
    Mmc3(Mmc3Revision),
    Mmc1(Mmc1Variant),
    Fme7 {
        expansion_audio: bool,
    },
    Mmc24(Mmc24Variant),
    Vrc24(Vrc24Variant),
    N163 {
        audio_level: N163AudioLevel,
        expansion_audio: bool,
    },
    Vrc6 {
        variant: Vrc6Variant,
        expansion_audio: bool,
    },
    Fds,
    Vrc7 {
        variant: Vrc7Variant,
        expansion_audio: bool,
    },
    Mmc5 {
        revision: Mmc5Revision,
        expansion_audio: bool,
    },
    Tier2 {
        mapper: u16,
        submapper: u8,
    },
}

impl NesBoardKind {
    /// Canonical iNES / NES 2.0 mapper number (`0` for `NROM` and `FDS`).
    #[must_use]
    pub const fn mapper_number(self) -> u16 {
        match self {
            Self::Nrom | Self::Fds => 0,
            Self::Mmc1(Mmc1Variant::Mmc1a) => 155,
            Self::Mmc1(_) => 1,
            Self::Discrete(variant) => match variant {
                DiscreteVariant::Uxrom => 2,
                DiscreteVariant::Cnrom => 3,
                DiscreteVariant::Axrom => 7,
                DiscreteVariant::ColorDreams => 11,
                DiscreteVariant::Bnrom | DiscreteVariant::Nina001 => 34,
                DiscreteVariant::Gxrom => 66,
                DiscreteVariant::Bf9093 | DiscreteVariant::Bf9097 => 71,
            },
            Self::Mmc3(Mmc3Revision::DxRom | Mmc3Revision::DxRomFixed) => 206,
            Self::Mmc3(_) => 4,
            Self::Mmc5 { .. } => 5,
            Self::Fme7 { .. } => 69,
            Self::Mmc24(Mmc24Variant::Mmc2) => 9,
            Self::Mmc24(Mmc24Variant::Mmc4) => 10,
            Self::Vrc24(variant) => match variant {
                Vrc24Variant::Vrc4a | Vrc24Variant::Vrc4c | Vrc24Variant::Legacy21 => 21,
                Vrc24Variant::Vrc2a => 22,
                Vrc24Variant::Vrc4f
                | Vrc24Variant::Vrc4e
                | Vrc24Variant::Vrc2b
                | Vrc24Variant::Legacy23 => 23,
                Vrc24Variant::Vrc4b
                | Vrc24Variant::Vrc4d
                | Vrc24Variant::Vrc2c
                | Vrc24Variant::Legacy25 => 25,
            },
            Self::N163 { .. } => 19,
            Self::Vrc6 { variant, .. } => match variant {
                Vrc6Variant::Vrc6a => 24,
                Vrc6Variant::Vrc6b => 26,
            },
            Self::Vrc7 { .. } => 85,
            Self::Tier2 { mapper, .. } => mapper,
        }
    }

    /// Short human-readable board label for debugger panels.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Nrom => "NROM",
            Self::Discrete(variant) => match variant {
                DiscreteVariant::Uxrom => "UxROM",
                DiscreteVariant::Cnrom => "CNROM",
                DiscreteVariant::Axrom => "AxROM",
                DiscreteVariant::ColorDreams => "Color Dreams",
                DiscreteVariant::Bnrom => "BNROM",
                DiscreteVariant::Nina001 => "NINA-001",
                DiscreteVariant::Gxrom => "GxROM",
                DiscreteVariant::Bf9093 => "BF9093",
                DiscreteVariant::Bf9097 => "BF9097",
            },
            Self::Mmc3(revision) => match revision {
                Mmc3Revision::Standard => "MMC3",
                Mmc3Revision::Mmc6 => "MMC6",
                Mmc3Revision::McAcc => "MC-ACC",
                Mmc3Revision::Alternate => "MMC3A",
                Mmc3Revision::DxRom => "DxROM",
                Mmc3Revision::DxRomFixed => "Namcot 3407",
            },
            Self::Mmc1(variant) => match variant {
                Mmc1Variant::Standard => "MMC1",
                Mmc1Variant::Serom => "SEROM",
                Mmc1Variant::Snrom => "SNROM",
                Mmc1Variant::Sorom => "SOROM",
                Mmc1Variant::Surom => "SUROM",
                Mmc1Variant::Sxrom => "SXROM",
                Mmc1Variant::Mmc1a => "MMC1A",
            },
            Self::Fme7 {
                expansion_audio: true,
            } => "Sunsoft 5B",
            Self::Fme7 {
                expansion_audio: false,
            } => "FME-7",
            Self::Mmc24(Mmc24Variant::Mmc2) => "MMC2",
            Self::Mmc24(Mmc24Variant::Mmc4) => "MMC4",
            Self::Vrc24(variant) => match variant {
                Vrc24Variant::Vrc4a => "VRC4a",
                Vrc24Variant::Vrc4b => "VRC4b",
                Vrc24Variant::Vrc4c => "VRC4c",
                Vrc24Variant::Vrc4d => "VRC4d",
                Vrc24Variant::Vrc4e => "VRC4e",
                Vrc24Variant::Vrc4f => "VRC4f",
                Vrc24Variant::Vrc2a => "VRC2a",
                Vrc24Variant::Vrc2b => "VRC2b",
                Vrc24Variant::Vrc2c => "VRC2c",
                Vrc24Variant::Legacy21 => "VRC4 (Legacy 21)",
                Vrc24Variant::Legacy23 => "VRC2/4 (Legacy 23)",
                Vrc24Variant::Legacy25 => "VRC2/4 (Legacy 25)",
            },
            Self::N163 { .. } => "Namco 163",
            Self::Vrc6 {
                variant: Vrc6Variant::Vrc6a,
                ..
            } => "VRC6a",
            Self::Vrc6 {
                variant: Vrc6Variant::Vrc6b,
                ..
            } => "VRC6b",
            Self::Fds => "FDS",
            Self::Vrc7 {
                variant: Vrc7Variant::Vrc7a,
                ..
            } => "VRC7a",
            Self::Vrc7 {
                variant: Vrc7Variant::Vrc7b,
                ..
            } => "VRC7b",
            Self::Vrc7 {
                variant: Vrc7Variant::Legacy85,
                ..
            } => "VRC7",
            Self::Mmc5 {
                revision: Mmc5Revision::Mmc5,
                ..
            } => "MMC5",
            Self::Mmc5 {
                revision: Mmc5Revision::Mmc5A,
                ..
            } => "MMC5A",
            Self::Tier2 { mapper, submapper } => tier2_name(mapper, submapper),
        }
    }
}

#[allow(clippy::too_many_lines, reason = "one table names every board")]
const fn tier2_name(mapper: u16, submapper: u8) -> &'static str {
    match (mapper, submapper) {
        (16, 4) => "Bandai FCG-1/2",
        (16, 5) => "Bandai LZ93D50",
        (16, _) => "Bandai FCG",
        (18, _) => "Jaleco SS 88006",
        (28, _) => "Action 53",
        (32, 1) => "Irem G-101A",
        (32, _) => "Irem G-101",
        (33, _) => "Taito TC0190",
        (48, _) => "Taito TC0690",
        (64, _) => "RAMBO-1",
        (105, _) => "NES-EVENT",
        (555, _) => "NES-EVENT2",
        (65, _) => "Irem H3001",
        (68, _) => "Sunsoft-4",
        (67, _) => "Sunsoft-3",
        (70, _) => "Bandai 74x161",
        (75, _) => "VRC1",
        (73, _) => "VRC3",
        (78, 3) => "Holy Diver",
        (78, _) => "Jaleco JF-16",
        (79, _) => "NINA-03/06",
        (80, _) => "Taito X1-005",
        (552, _) => "Taito X1-017",
        (87, _) => "Jaleco JF-05..10",
        (88, _) => "Namco 3433/3443",
        (93, _) => "Sunsoft-2",
        (94, _) => "UN1ROM",
        (113, _) => "HES",
        (77, _) => "74x161/161/21/138",
        (118, _) => "TxSROM",
        (119, _) => "TQROM",
        (140, _) => "Jaleco JF-11/14",
        (72, _) => "Jaleco JF-17",
        (86, _) => "Jaleco JF-13",
        (92, _) => "Jaleco JF-17 variant",
        (148, _) => "Tengen 800008 / SA-008-A",
        (36, _) => "TXC 01-22000-400",
        (132, _) => "TXC 01-22003-400",
        (136, _) => "Sachen 3011",
        (83, _) => "Cony / Yoko",
        (264, _) => "Yoko NC-14",
        (14, _) => "Gouder SL-1632",
        (116, 0) => "Gouder SOMARI-P (Huang-1 W)",
        (116, 1) => "Gouder SOMARI-P (Huang-1 P)",
        (116, 2) => "Gouder SOMARI-P (Huang-2)",
        (292, _) => "Flying Star BMW8544",
        (91, 1) => "EJ-006-1",
        (91, _) => "J.Y. Company JY830623C",
        (156, _) => "Daou DIS23C01",
        (104, _) => "Pegasus Golden Five",
        (117, _) => "Future Media",
        (257, 2) => "Dongda PEC-586 (Chinese)",
        (514, _) => "Subor Karaoke",
        (560, 0) => "Hongda C/E BASIC",
        (560, 1) => "Subor C/E BASIC",
        (518, _) => "Subor UNL-DANCE2000",
        (27, _) => "Mi Hun Che",
        (244, _) => "C&E Decathlon",
        (285, 0) => "A65AS",
        (285, 1) => "JY-066",
        (328, _) => "RT-01 test cartridge",
        (355, _) => "Hwang Shinwei 3D-BLOCK",
        (481, _) => "Subor 045N",
        (497, _) => "Subor LOGO",
        (521, _) => "DREAMTECH01",
        (533, _) => "Sachen 3014",
        (553, _) => "Sachen 3013",
        (519, _) => "UNL-EH8813A",
        (96, _) => "Bandai Oeka Kids",
        (188, _) => "Bandai Karaoke Studio",
        (547, _) => "Konami QTa (VRC5)",
        (38, _) => "Bit Corp. PCI556",
        (41, _) => "Caltron 6-in-1",
        (107, _) => "Magicseries",
        (133, _) => "Sachen SA-72008",
        (143, _) => "Sachen NROM (143)",
        (144, _) => "Death Race 50282",
        (145, _) => "Sachen SA-72007",
        (149, _) => "Sachen SA-0036",
        (193, _) => "NTDEC TC-112",
        (81, _) => "NTDEC N715021",
        (190, _) => "Zemina (190)",
        (228, _) => "Active Enterprises",
        (246, _) => "G0151-1",
        (147, _) => "Sachen 3018",
        (172, _) => "Super Mega P-4070",
        (173, _) => "Idea-Tek (TXC 05-00002-010)",
        (13, _) => "CPROM",
        (45, _) => "GA23C multicart",
        (74, _) => "Waixing 43-393",
        (112, _) => "Mapper 112",
        (215, 1) => "UNL-8237A",
        (215, _) => "UNL-8237",
        (114, _) => "MMC3 clone (114)",
        (115, _) => "Kasheng SFC-02B",
        (189, _) => "TXC 01-22017-000",
        (192, _) => "Waixing FS308",
        (250, _) => "Nitra MMC3",
        (121, _) => "Kasheng A9711 / A9713",
        (123, _) => "Kasheng H2288",
        (198, _) => "Xiangfeng Cartoon MMC3",
        (219, _) => "Kasheng A9461",
        (262, _) => "Sachen SHERO",
        (263, _) => "Rex Soft KOF97",
        (512, _) => "Sachen MMC3 with cartridge VRAM",
        (158, _) => "Tengen 800037",
        (298, _) => "TF1201",
        (516, _) => "EduBank Cocoma Pack",
        (523, _) => "Jncota FS005 variant",
        (542, _) => "VRC4 variant with CIRAM banking",
        (544, _) => "Waixing FS306",
        (126, _) => "TEC9719",
        (422, _) => "ING003C",
        (534, _) => "ING-022",
        (195, _) => "Waixing FS303",
        (176, _) => "8025 enhanced MMC3",
        (12, _) => "Gouder SL-5020B",
        (187, _) => "Kasheng A98402",
        (191, _) => "Xianfeng Cartoon MMC3 clone",
        (194, _) => "MMC3 clone with CHR-RAM (194)",
        (245, _) => "Waixing F003",
        (199, _) => "Waixing FS309",
        (224, _) => "Jncota KT-008",
        (268, _) => "AA6023",
        (137, _) => "Sachen 8259D",
        (138, _) => "Sachen 8259B",
        (139, _) => "Sachen 8259C",
        (141, _) => "Sachen 8259A",
        (150, _) => "Sachen SA-015 / SA-630",
        (243, _) => "Sachen SA-020A",
        (89, _) => "Sunsoft-2 (Sunsoft-3 PCB)",
        (90, _) => "J.Y. Company ASIC (90)",
        (97, _) => "Irem TAM-S1",
        (209, _) => "J.Y. Company ASIC (209)",
        (211, _) => "J.Y. Company ASIC (211)",
        (185, _) => "CNROM (CHR disable)",
        (152, _) => "Bandai 74x161A",
        (153, _) => "Bandai FCG-3",
        (154, _) => "Namco 3453",
        (37, _) => "MMC3 multicart (37)",
        (47, _) => "NES-QJ",
        (76, _) => "Namcot 3446",
        (95, _) => "Namcot 3425",
        (162, _) => "Waixing FS304",
        (164, _) => "Dongda PEC-9588 / Yancheng cy2000-3",
        (165, _) => "Waixing MMC3 latch",
        (167, _) => "Subor (167)",
        (168, _) => "RacerMate Challenge II",
        (163, _) => "Nanjing FC-001",
        (178, 1) => "Waixing FS305 (IR sensor)",
        (178, 2) => "Waixing FS305 (LPC speech)",
        (178, _) => "Waixing FS305",
        (208, 1) => "JJ-01 MMC3 (208.1)",
        (208, _) => "Gouder Street Fighter IV",
        (513, _) => "Sachen SA-9602B",
        (515, _) => "Family Noraebang",
        (551, _) => "Jncota (551)",
        (558, _) => "Yancheng YC-03-09",
        (4, 5) => "MMC3 + T9552",
        (249, _) => "MMC3 + T9552 (249)",
        (177, _) => "BNROM with WRAM banks",
        (227, _) => "Address latch, 1 MiB",
        (240, _) => "GNROM with WRAM",
        (241, _) => "BNROM with WRAM",
        (242, _) => "Address latch, 512 KiB",
        (157, _) => "Bandai Datach Joint ROM System",
        (159, _) => "Bandai LZ93D50 (24C01)",
        (180, _) => "HVC-UNROMA",
        (184, _) => "Sunsoft-1",
        (207, _) => "Taito X1-005A",
        (210, 1) => "Namco 175",
        (210, 2) => "Namco 340",
        (210, _) => "Namco 175/340",
        (216, _) => "Address latch (216)",
        (232, 1) => "Camerica BF9096A",
        (232, _) => "Camerica BF9096",
        (234, _) => "AVE Maxi 15",
        (252 | 253, _) => "Waixing VRC4e",
        _ => "Tier-2",
    }
}

/// Backing storage mapped into one 8 KiB CPU cartridge window (`$6000–$FFFF`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NesPrgBacking {
    /// Undriven / disabled window returning CPU open bus.
    OpenBus,
    /// A fixed byte driven by discrete logic throughout the window.
    Constant(u8),
    /// Cartridge PRG-ROM (or FDS BIOS ROM) mapped at the given 8 KiB bank index and byte offset.
    PrgRom { bank_8k: u16, offset: usize },
    /// Cartridge PRG-RAM mapped at the given 8 KiB bank index and byte offset.
    PrgRam {
        bank: u16,
        offset: usize,
        writable: bool,
    },
    /// `VRC2` Microwire 1-bit latch at `$6000–$6FFF` when no PRG-RAM is populated.
    Microwire { latch: u8 },
    /// Bandai `LZ93D50` serial `I2C` EEPROM SDA readback bit (`$6000–$7FFF` bit 4).
    Eeprom { sda_high: bool },
    /// Karaoke Studio microphone and buttons on D2-D0.
    KaraokeMicrophone,
}

/// One 8 KiB CPU cartridge mapping slot (`$6000`, `$8000`, `$A000`, `$C000`, or `$E000`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesPrgWindow {
    /// Window base CPU address (`$6000`, `$8000`, `$A000`, `$C000`, or `$E000`).
    pub cpu_start: u16,
    /// Window size in bytes (`8_192`).
    pub size_bytes: u16,
    /// Active storage routed into this window.
    pub backing: NesPrgBacking,
    /// `true` when hardware or the current PRG mode fixes this window's bank.
    pub fixed: bool,
}

/// Backing page mapped into one logical PPU nametable slot (`$2000`, `$2400`, `$2800`, `$2C00`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NesNametableSlot {
    /// Console `CIRAM` or four-screen board RAM 1 KiB page (`0..=3`).
    CiramPage(u8),
    /// Cartridge CHR-ROM / CHR-RAM 1 KiB bank mapped as a nametable (`N163`, `VRC6`, `Sunsoft-4`).
    ChrBank1k(u16),
    /// `MMC5` internal 1 KiB `ExRAM` mapped as a nametable (`$5105` source `2`).
    ExRam,
    /// `MMC5` constant fill nametable (`$5105` source `3`, tile `$5106`, palette `$5107`).
    FillMode { tile: u8, palette: u8 },
}

/// Peek-only mapper IRQ counter, reload, prescaler, and status snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NesBoardIrqState {
    /// Board has no mapper IRQ hardware.
    None,
    /// `MMC3` / `MMC6` / `MC-ACC` / `TxSROM` / `TQROM` `A12`-clocked IRQ counter.
    Mmc3 {
        revision: Mmc3Revision,
        counter: u8,
        latch: u8,
        /// `bit 0 = A12 high`, `bit 1 = reload pending`, `bit 2 = enabled`, `bit 3 = pending`.
        signals: u8,
        a12_low_edges: u8,
        prescaler: u8,
    },
    /// Sunsoft `FME-7` / `5A` / `5B` 16-bit `M2`-cycle countdown IRQ.
    Fme7 {
        counter: u16,
        /// `bit 0 = IRQ enabled`, `bit 7 = counter decrement enabled`.
        control: u8,
        pending: bool,
    },
    /// Konami `VRC4` 8-bit scanline/cycle IRQ with 341-dot prescaler.
    Vrc4 {
        counter: u8,
        reload: u8,
        /// `bit 0 = enable after ack`, `bit 1 = enabled`, `bit 2 = cycle mode`.
        control: u8,
        prescaler: u16,
        pending: bool,
    },
    /// Namco `163` 15-bit `M2`-cycle saturating IRQ counter (`$0000..=$7FFF`).
    N163 {
        counter: u16,
        enabled: bool,
        pending: bool,
    },
    /// Konami `VRC6` 8-bit scanline/cycle IRQ with 341-dot prescaler.
    Vrc6 {
        counter: u8,
        reload: u8,
        /// `bit 0 = enable after ack`, `bit 1 = enabled`, `bit 2 = cycle mode`.
        control: u8,
        prescaler: u16,
        pending: bool,
    },
    /// Famicom Disk System `RP2C33` 16-bit `M2` timer IRQ and disk transfer IRQ.
    Fds {
        timer_counter: u16,
        timer_reload: u16,
        /// `bit 0 = repeat`, `bit 1 = timer IRQ enabled`.
        timer_control: u8,
        /// `bit 0 = timer pending`, `bit 1 = disk pending`,
        /// `bit 2 = disk IRQ enabled`, `bit 3 = byte transferred`.
        irq_flags: u8,
    },
    /// Konami `VRC7` 8-bit scanline/cycle IRQ with 341-dot prescaler.
    Vrc7 {
        counter: u8,
        reload: u8,
        /// `bit 0 = enable after ack`, `bit 1 = enabled`, `bit 2 = cycle mode`.
        control: u8,
        prescaler: u16,
        pending: bool,
    },
    /// Nintendo `MMC5` / `MMC5A` scanline, PCM, and `MMC5A` `M2` timer IRQ state.
    Mmc5 {
        scanline_counter: u8,
        irq_scanline: u8,
        timer_counter: u16,
        /// `bit 0 = scanline enabled`, `bit 1 = scanline pending`, `bit 2 = in frame`,
        /// `bit 3 = PCM IRQ enabled`, `bit 4 = PCM IRQ pending`, `bit 5 = MMC5A timer pending`.
        flags: u8,
    },
    /// Tier-2 `M2` or `A12` IRQ counter.
    Tier2 {
        mapper: u16,
        counter: u16,
        latch: u16,
        /// `bit 0 = enabled`, `bit 1 = pending`, `bit 2 = reload pending`,
        /// `bit 3 = A12 high`, `bit 4 = CPU mode (RAMBO-1)`, `bit 5 = force clock (RAMBO-1)`.
        flags: u8,
        width: u8,
        delay: u8,
        low_edges: u8,
        divider: u8,
    },
}

impl NesBoardIrqState {
    /// Whether the mounted board implements a mapper IRQ generator.
    #[must_use]
    pub const fn is_present(self) -> bool {
        !matches!(self, Self::None)
    }

    /// Whether the mapper is currently pulling `/IRQ` low.
    #[must_use]
    pub const fn irq_pending(self) -> bool {
        match self {
            Self::None => false,
            Self::Mmc3 { signals, .. } => (signals & MMC3_IRQ_PENDING) != 0,
            Self::Fme7 { pending, .. }
            | Self::Vrc4 { pending, .. }
            | Self::N163 { pending, .. }
            | Self::Vrc6 { pending, .. }
            | Self::Vrc7 { pending, .. } => pending,
            Self::Fds { irq_flags, .. } => {
                (irq_flags & (FDS_IRQ_TIMER_PENDING | FDS_IRQ_DISK_PENDING)) != 0
            }
            Self::Mmc5 { flags, .. } => {
                let scanline = (flags & (MMC5_IRQ_SCANLINE_ENABLED | MMC5_IRQ_SCANLINE_PENDING))
                    == (MMC5_IRQ_SCANLINE_ENABLED | MMC5_IRQ_SCANLINE_PENDING);
                let pcm = (flags & (MMC5_IRQ_PCM_ENABLED | MMC5_IRQ_PCM_PENDING))
                    == (MMC5_IRQ_PCM_ENABLED | MMC5_IRQ_PCM_PENDING);
                scanline || pcm || (flags & MMC5_IRQ_TIMER_PENDING) != 0
            }
            Self::Tier2 { flags, .. } => (flags & TIER2_IRQ_PENDING) != 0,
        }
    }

    /// Whether mapper IRQ assertion is currently enabled.
    #[must_use]
    pub const fn irq_enabled(self) -> bool {
        match self {
            Self::None => false,
            Self::Mmc3 { signals, .. } => (signals & MMC3_IRQ_ENABLED) != 0,
            Self::Fme7 { control, .. } => (control & FME7_IRQ_ENABLE) != 0,
            Self::Vrc4 { control, .. }
            | Self::Vrc6 { control, .. }
            | Self::Vrc7 { control, .. } => (control & VRC_IRQ_ENABLE) != 0,
            Self::N163 { enabled, .. } => enabled,
            Self::Fds {
                timer_control,
                irq_flags,
                ..
            } => (timer_control & 2) != 0 || (irq_flags & FDS_IRQ_DISK_ENABLED) != 0,
            Self::Mmc5 { flags, .. } => {
                (flags & (MMC5_IRQ_SCANLINE_ENABLED | MMC5_IRQ_PCM_ENABLED)) != 0
            }
            Self::Tier2 { flags, .. } => (flags & TIER2_IRQ_ENABLED) != 0,
        }
    }

    /// Current live IRQ counter value, if the board has one.
    #[must_use]
    pub const fn counter(self) -> Option<u16> {
        match self {
            Self::None => None,
            Self::Mmc3 { counter, .. }
            | Self::Vrc4 { counter, .. }
            | Self::Vrc6 { counter, .. }
            | Self::Vrc7 { counter, .. } => Some(u16::from_le_bytes([counter, 0])),
            Self::Mmc5 {
                scanline_counter, ..
            } => Some(u16::from_le_bytes([scanline_counter, 0])),
            Self::Fme7 { counter, .. }
            | Self::N163 { counter, .. }
            | Self::Tier2 { counter, .. } => Some(counter),
            Self::Fds { timer_counter, .. } => Some(timer_counter),
        }
    }

    /// Configured IRQ reload/target value, if the board has one.
    #[must_use]
    pub const fn reload_value(self) -> Option<u16> {
        match self {
            Self::Mmc3 { latch, .. } => Some(u16::from_le_bytes([latch, 0])),
            Self::Vrc4 { reload, .. } | Self::Vrc6 { reload, .. } | Self::Vrc7 { reload, .. } => {
                Some(u16::from_le_bytes([reload, 0]))
            }
            Self::Fds { timer_reload, .. } => Some(timer_reload),
            Self::Mmc5 { irq_scanline, .. } => Some(u16::from_le_bytes([irq_scanline, 0])),
            Self::Tier2 { latch, .. } => Some(latch),
            Self::None | Self::Fme7 { .. } | Self::N163 { .. } => None,
        }
    }

    /// Whether an explicit counter reload is pending on the next clock.
    #[must_use]
    pub const fn reload_pending(self) -> bool {
        match self {
            Self::Mmc3 { signals, .. } => (signals & MMC3_IRQ_RELOAD) != 0,
            Self::Tier2 { flags, .. } => (flags & TIER2_IRQ_RELOAD) != 0,
            _ => false,
        }
    }

    /// Latched `A12` pin level on `MMC3`-family or `A12`-clocked Tier-2 boards (`48`, `64`, `117`, `158`).
    #[must_use]
    pub const fn mmc3_a12_high(self) -> Option<bool> {
        match self {
            Self::Mmc3 { signals, .. } => Some((signals & MMC3_A12_HIGH) != 0),
            Self::Tier2 {
                mapper: 48 | 64 | 117 | 158,
                flags,
                ..
            } => Some((flags & TIER2_IRQ_A12_HIGH) != 0),
            _ => None,
        }
    }

    /// Count of consecutive `A12`-low edges on `MMC3`-family or `A12`-clocked Tier-2 boards.
    #[must_use]
    pub const fn mmc3_a12_low_edges(self) -> Option<u8> {
        match self {
            Self::Mmc3 { a12_low_edges, .. } => Some(a12_low_edges),
            Self::Tier2 {
                mapper: 48 | 64 | 117 | 158,
                low_edges,
                ..
            } => Some(low_edges),
            _ => None,
        }
    }

    /// Whether `FME-7` counter decrement (`command $D` bit 7) is enabled.
    #[must_use]
    pub const fn fme7_counter_enabled(self) -> Option<bool> {
        if let Self::Fme7 { control, .. } = self {
            Some((control & FME7_COUNT_ENABLE) != 0)
        } else {
            None
        }
    }

    /// Whether `VRC4`/`VRC6`/`VRC7` is in CPU-cycle mode (`true`) or 341-dot scanline mode (`false`).
    #[must_use]
    pub const fn vrc4_cycle_mode(self) -> Option<bool> {
        match self {
            Self::Vrc4 { control, .. }
            | Self::Vrc6 { control, .. }
            | Self::Vrc7 { control, .. }
            | Self::Tier2 {
                mapper: 298 | 542 | 544,
                width: control,
                ..
            } => Some((control & VRC_IRQ_CYCLE_MODE) != 0),
            _ => None,
        }
    }

    /// `VRC4`/`VRC6`/`VRC7` after-acknowledge IRQ enable latch (`bit 0`).
    #[must_use]
    pub const fn vrc4_enable_after_ack(self) -> Option<bool> {
        match self {
            Self::Vrc4 { control, .. }
            | Self::Vrc6 { control, .. }
            | Self::Vrc7 { control, .. }
            | Self::Tier2 {
                mapper: 542 | 544,
                width: control,
                ..
            } => Some((control & VRC_IRQ_AFTER_ACK) != 0),
            _ => None,
        }
    }

    /// Whether `FDS` 16-bit timer IRQ is pending (`$4030.0`).
    #[must_use]
    pub const fn fds_timer_irq_pending(self) -> Option<bool> {
        if let Self::Fds { irq_flags, .. } = self {
            Some((irq_flags & FDS_IRQ_TIMER_PENDING) != 0)
        } else {
            None
        }
    }

    /// Whether `FDS` disk byte-transfer IRQ is pending.
    #[must_use]
    pub const fn fds_disk_irq_pending(self) -> Option<bool> {
        if let Self::Fds { irq_flags, .. } = self {
            Some((irq_flags & FDS_IRQ_DISK_PENDING) != 0)
        } else {
            None
        }
    }

    /// Whether `MMC5` PPU scanline detector currently reports in-frame (`$5204.6`).
    #[must_use]
    pub const fn mmc5_in_frame(self) -> Option<bool> {
        if let Self::Mmc5 { flags, .. } = self {
            Some((flags & MMC5_IRQ_IN_FRAME) != 0)
        } else {
            None
        }
    }

    /// Whether `RAMBO-1` (64 and 158) is in CPU `M2 ÷ 4` mode (`true`) vs `A12` mode (`false`).
    #[must_use]
    pub const fn tier2_cpu_mode(self) -> Option<bool> {
        if let Self::Tier2 {
            mapper: 64 | 158,
            flags,
            ..
        } = self
        {
            Some((flags & TIER2_IRQ_CPU_MODE) != 0)
        } else {
            None
        }
    }
}

/// Board-specific register latches exposed for the NES board panel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NesBoardRegisters {
    Nrom,
    Discrete {
        prg_bank: u8,
        chr_bank_0: u8,
        chr_bank_1: u8,
        bus_conflicts: bool,
    },
    Mmc1 {
        shift: u8,
        control: u8,
        chr: [u8; 2],
        prg: u8,
        last_chr: u8,
    },
    Mmc3 {
        select: u8,
        banks: [u8; 8],
        ram_protect: u8,
    },
    Fme7 {
        command: u8,
        prg_window: u8,
        prg_banks: [u8; 3],
        chr_banks: [u8; 8],
    },
    Mmc24 {
        prg_bank: u8,
        chr_banks: [u8; 4],
        latch_fe: [bool; 2],
    },
    Vrc24 {
        prg_banks: [u8; 2],
        chr_banks: [u16; 8],
        prg_control: u8,
        microwire: u8,
    },
    N163 {
        prg_banks: [u8; 3],
        chr_banks: [u8; 8],
        nt_banks: [u8; 4],
        ciram_disable: u8,
        wram_protect: u8,
        sound_addr: u8,
        sound_auto_inc: bool,
        sound_disable: bool,
    },
    Vrc6 {
        prg_bank_16k: u8,
        prg_bank_8k: u8,
        chr_banks: [u8; 8],
        ppu_mode: u8,
        audio_scaling: u8,
    },
    Fds {
        io_enable: u8,
        control: u8,
        external: u8,
        read_data: u8,
        write_data: u8,
        side_count: u8,
        side: u8,
        head_position: u32,
        head_delay: u16,
        crc_accum: u16,
        /// `bit 0 = inserted`, `bit 1 = scanning`, `bit 2 = synchronized`,
        /// `bit 3 = write protected`, `bit 4 = bad CRC`.
        drive_flags: u8,
    },
    Vrc7 {
        prg_banks: [u8; 3],
        chr_banks: [u8; 8],
        wram_enable: bool,
        sound_disable: bool,
    },
    Mmc5 {
        prg_mode: u8,
        prg_banks: [u8; 5],
        prg_ram_protect: [u8; 2],
        chr_mode: u8,
        chr_upper: u8,
        chr_banks: [u16; 12],
        exram_mode: u8,
        nt_mapping: u8,
        fill_tile: u8,
        fill_color: u8,
        split_mode: u8,
        split_scroll: u8,
        split_bank: u8,
        split_y: u8,
        mul_a: u8,
        mul_b: u8,
        status_flags: u8,
    },
    Tier2 {
        mapper: u16,
        submapper: u8,
        prg_regs: [u8; 3],
        chr_regs: [u8; 8],
        select: u8,
        outer: u8,
        mode: u8,
        ram_control: u8,
        nametables: [u8; 2],
        rom_timer: u32,
        bus_conflicts: bool,
    },
}

/// Complete peek-only snapshot of mounted cartridge board banking, IRQ, and latches.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesBoardSnapshot {
    pub kind: NesBoardKind,
    pub mapper: u16,
    pub mirroring: Mirroring,
    pub prg_rom_bytes: usize,
    pub prg_ram_bytes: usize,
    pub chr_rom_bytes: usize,
    pub chr_ram_bytes: usize,
    pub battery: bool,
    /// Five 8 KiB CPU cartridge slots: `$6000`, `$8000`, `$A000`, `$C000`, `$E000`.
    pub prg_windows: [NesPrgWindow; 5],
    /// Eight 1 KiB PPU pattern-table slots (`$0000..=$1C00`) and CHR chip metadata.
    pub chr_map: NesChrBankMap,
    /// Four 1 KiB PPU nametable slots (`$2000`, `$2400`, `$2800`, `$2C00`).
    pub nametable_map: [NesNametableSlot; 4],
    /// Mapper IRQ counter, reload, prescaler, and line state.
    pub irq: NesBoardIrqState,
    /// Raw mapper-specific bank and control latches.
    pub registers: NesBoardRegisters,
}

#[must_use]
#[cfg_attr(test, allow(clippy::match_same_arms))]
pub(super) fn capture(machine: &NesMachine) -> NesBoardSnapshot {
    let chr_map = super::ppu_view::chr_bank_map(machine);
    let mirroring = machine.cart.mirroring();
    let prg_rom_bytes = machine.cart.prg_len();
    let prg_ram_len = machine.cart.prg_ram_len();
    let chr_rom_bytes = machine.cart.chr_len();
    let chr_ram_len = machine.cart.chr_ram_len();
    let battery = machine.cart.battery();

    let (kind, prg_windows, nametable_map, irq, registers) = match &machine.cart {
        NesBoard::Nrom(board) => {
            let w6000 = if prg_ram_len != 0 {
                ram_window(0x6000, 0, 0, true, false)
            } else {
                open_window(0x6000, true)
            };
            let windows = [
                w6000,
                rom_window(board, 0x8000, true),
                rom_window(board, 0xa000, true),
                rom_window(board, 0xc000, true),
                rom_window(board, 0xe000, true),
            ];
            (
                NesBoardKind::Nrom,
                windows,
                ciram_nametables(mirroring),
                NesBoardIrqState::None,
                NesBoardRegisters::Nrom,
            )
        }
        NesBoard::Discrete(board) => capture_discrete(board, mirroring),
        NesBoard::Mmc1(board) => capture_mmc1(board, mirroring),
        NesBoard::Mmc3(board) => capture_mmc3(board, mirroring),
        NesBoard::Fme7(board) => capture_fme7(board, mirroring),
        NesBoard::Mmc24(board) => capture_mmc24(board, mirroring),
        NesBoard::Vrc24(board) => capture_vrc24(board, mirroring),
        NesBoard::N163(board) => capture_n163(board),
        NesBoard::Vrc6(board) => capture_vrc6(board),
        NesBoard::Fds(board) => capture_fds(board, mirroring),
        NesBoard::Vrc7(board) => capture_vrc7(board, mirroring),
        NesBoard::Mmc5(board) => capture_mmc5(board),
        NesBoard::Tier2(board) => capture_tier2(board),
        #[cfg(test)]
        NesBoard::StandInMmc3(_) | NesBoard::StandInMmc5(_) | NesBoard::StandInFds(_) => {
            let windows = [
                open_window(0x6000, true),
                open_window(0x8000, true),
                open_window(0xa000, true),
                open_window(0xc000, true),
                open_window(0xe000, true),
            ];
            (
                NesBoardKind::Nrom,
                windows,
                ciram_nametables(mirroring),
                NesBoardIrqState::None,
                NesBoardRegisters::Nrom,
            )
        }
    };

    NesBoardSnapshot {
        kind,
        mapper: kind.mapper_number(),
        mirroring,
        prg_rom_bytes,
        prg_ram_bytes: prg_ram_len,
        chr_rom_bytes,
        chr_ram_bytes: chr_ram_len,
        battery,
        prg_windows,
        chr_map,
        nametable_map,
        irq,
        registers,
    }
}

type BoardParts = (
    NesBoardKind,
    [NesPrgWindow; 5],
    [NesNametableSlot; 4],
    NesBoardIrqState,
    NesBoardRegisters,
);

fn capture_discrete(board: &super::DiscreteBoard, mirroring: Mirroring) -> BoardParts {
    let config = board.config();
    let state = board.save_state();
    let w6000 = if config.prg_ram_len != 0 {
        ram_window(0x6000, 0, 0, true, false)
    } else {
        open_window(0x6000, true)
    };
    let fixed_flags = match config.variant {
        DiscreteVariant::Cnrom => [true, true, true, true],
        DiscreteVariant::Uxrom | DiscreteVariant::Bf9093 | DiscreteVariant::Bf9097 => {
            [false, false, true, true]
        }
        DiscreteVariant::Axrom
        | DiscreteVariant::ColorDreams
        | DiscreteVariant::Bnrom
        | DiscreteVariant::Nina001
        | DiscreteVariant::Gxrom => [false, false, false, false],
    };
    let windows = [
        w6000,
        rom_window(board, 0x8000, fixed_flags[0]),
        rom_window(board, 0xa000, fixed_flags[1]),
        rom_window(board, 0xc000, fixed_flags[2]),
        rom_window(board, 0xe000, fixed_flags[3]),
    ];
    (
        NesBoardKind::Discrete(config.variant),
        windows,
        ciram_nametables(mirroring),
        NesBoardIrqState::None,
        NesBoardRegisters::Discrete {
            prg_bank: state.prg_bank,
            chr_bank_0: state.chr_bank_0,
            chr_bank_1: state.chr_bank_1,
            bus_conflicts: config.bus_conflicts,
        },
    )
}

fn capture_mmc1(board: &super::Mmc1Board, mirroring: Mirroring) -> BoardParts {
    let config = board.config();
    let state = board.save_state();
    let prg_ram_len = board.prg_ram_len();
    let w6000 = if board.prg_ram_write_enabled(0x6000) && prg_ram_len != 0 {
        let chr_4k = (state.control & 0x10) != 0;
        let pins = state.chr[usize::from(state.last_chr) * usize::from(chr_4k)];
        let bank = match config.variant {
            Mmc1Variant::Sorom => u16::from((pins >> 3) & 1),
            Mmc1Variant::Sxrom => u16::from((pins >> 2) & 3),
            Mmc1Variant::Standard
            | Mmc1Variant::Serom
            | Mmc1Variant::Snrom
            | Mmc1Variant::Surom
            | Mmc1Variant::Mmc1a => 0,
        };
        let offset = (usize::from(bank) * PRG_8K) % prg_ram_len;
        ram_window(0x6000, bank, offset, true, false)
    } else {
        open_window(0x6000, false)
    };
    let fixed_flags = if config.variant == Mmc1Variant::Serom {
        [true, true, true, true]
    } else if config.variant == Mmc1Variant::Mmc1a && state.prg & 0x10 != 0 {
        // PRG register bit 3 also selects half of the fixed window.
        [false, false, false, false]
    } else {
        match (state.control >> 2) & 3 {
            2 => [true, true, false, false],
            3 => [false, false, true, true],
            _ => [false, false, false, false],
        }
    };
    let windows = [
        w6000,
        rom_window(board, 0x8000, fixed_flags[0]),
        rom_window(board, 0xa000, fixed_flags[1]),
        rom_window(board, 0xc000, fixed_flags[2]),
        rom_window(board, 0xe000, fixed_flags[3]),
    ];
    (
        NesBoardKind::Mmc1(config.variant),
        windows,
        ciram_nametables(mirroring),
        NesBoardIrqState::None,
        NesBoardRegisters::Mmc1 {
            shift: state.shift,
            control: state.control,
            chr: state.chr,
            prg: state.prg,
            last_chr: state.last_chr,
        },
    )
}

fn capture_mmc3(board: &super::Mmc3Board, mirroring: Mirroring) -> BoardParts {
    let config = board.config();
    let state = board.save_state();
    let w6000 = match config.revision {
        Mmc3Revision::DxRom | Mmc3Revision::DxRomFixed => open_window(0x6000, true),
        Mmc3Revision::Mmc6 => {
            if config.prg_ram_len != 0
                && (state.select & 0x20) != 0
                && (state.ram_protect & 0xa0) != 0
            {
                let writable =
                    board.prg_ram_write_enabled(0x7000) || board.prg_ram_write_enabled(0x7200);
                ram_window(0x6000, 0, 0, writable, false)
            } else {
                open_window(0x6000, false)
            }
        }
        Mmc3Revision::Standard | Mmc3Revision::McAcc | Mmc3Revision::Alternate => {
            if config.prg_ram_len != 0 && (state.ram_protect & 0x80) != 0 {
                ram_window(0x6000, 0, 0, (state.ram_protect & 0x40) == 0, false)
            } else {
                open_window(0x6000, false)
            }
        }
    };
    let swap = (state.select & 0x40) != 0;
    let unbanked = config.revision == Mmc3Revision::DxRomFixed;
    let windows = [
        w6000,
        rom_window(board, 0x8000, swap || unbanked),
        rom_window(board, 0xa000, unbanked),
        rom_window(board, 0xc000, !swap),
        rom_window(board, 0xe000, true),
    ];
    let irq = if config.revision.is_namco108() {
        NesBoardIrqState::None
    } else {
        NesBoardIrqState::Mmc3 {
            revision: config.revision,
            counter: state.irq_counter,
            latch: state.irq_latch,
            signals: state.signals,
            a12_low_edges: state.a12_low_edges,
            prescaler: state.prescaler,
        }
    };
    (
        NesBoardKind::Mmc3(config.revision),
        windows,
        ciram_nametables(mirroring),
        irq,
        NesBoardRegisters::Mmc3 {
            select: state.select,
            banks: state.banks,
            ram_protect: state.ram_protect,
        },
    )
}

fn capture_fme7(board: &super::Fme7Board, mirroring: Mirroring) -> BoardParts {
    let config = board.config();
    let state = board.save_state();
    let w6000 = if (state.prg_window & 0x40) == 0 {
        rom_window(board, 0x6000, false)
    } else if (state.prg_window & 0x80) != 0 && config.prg_ram_len != 0 {
        let bank = u16::from(state.prg_window & 0x3f);
        let offset = (usize::from(bank) * PRG_8K) % config.prg_ram_len;
        ram_window(0x6000, bank, offset, true, false)
    } else {
        open_window(0x6000, false)
    };
    let windows = [
        w6000,
        rom_window(board, 0x8000, false),
        rom_window(board, 0xa000, false),
        rom_window(board, 0xc000, false),
        rom_window(board, 0xe000, true),
    ];
    (
        NesBoardKind::Fme7 {
            expansion_audio: config.expansion_audio,
        },
        windows,
        ciram_nametables(mirroring),
        NesBoardIrqState::Fme7 {
            counter: state.irq_counter,
            control: state.irq_control,
            pending: state.irq_pending,
        },
        NesBoardRegisters::Fme7 {
            command: state.command,
            prg_window: state.prg_window,
            prg_banks: state.prg_banks,
            chr_banks: state.chr_banks,
        },
    )
}

fn capture_mmc24(board: &super::Mmc24Board, mirroring: Mirroring) -> BoardParts {
    let config = board.config();
    let state = board.save_state();
    let w6000 = if config.prg_ram_len != 0 {
        ram_window(0x6000, 0, 0, true, false)
    } else {
        open_window(0x6000, true)
    };
    let a000_fixed = config.variant == Mmc24Variant::Mmc2;
    let windows = [
        w6000,
        rom_window(board, 0x8000, false),
        rom_window(board, 0xa000, a000_fixed),
        rom_window(board, 0xc000, true),
        rom_window(board, 0xe000, true),
    ];
    (
        NesBoardKind::Mmc24(config.variant),
        windows,
        ciram_nametables(mirroring),
        NesBoardIrqState::None,
        NesBoardRegisters::Mmc24 {
            prg_bank: state.prg_bank,
            chr_banks: state.chr_banks,
            latch_fe: state.latch_fe,
        },
    )
}

fn capture_vrc24(board: &super::Vrc24Board, mirroring: Mirroring) -> BoardParts {
    let config = board.config();
    let state = board.save_state();
    let has_irq = config.variant.has_irq();
    let w6000 = if !has_irq && config.prg_ram_len == 0 {
        NesPrgWindow {
            cpu_start: 0x6000,
            size_bytes: 0x2000,
            backing: NesPrgBacking::Microwire {
                latch: state.microwire,
            },
            fixed: true,
        }
    } else if config.prg_ram_len != 0 && board.wram_enabled() {
        ram_window(0x6000, 0, 0, true, false)
    } else {
        open_window(0x6000, false)
    };
    let swap = has_irq && (state.prg_control & 0x02) != 0;
    let windows = [
        w6000,
        rom_window(board, 0x8000, swap),
        rom_window(board, 0xa000, false),
        rom_window(board, 0xc000, !swap),
        rom_window(board, 0xe000, true),
    ];
    let irq = if has_irq {
        NesBoardIrqState::Vrc4 {
            counter: state.irq_counter,
            reload: state.irq_reload,
            control: state.irq_control,
            prescaler: state.irq_prescaler,
            pending: state.irq_pending,
        }
    } else {
        NesBoardIrqState::None
    };
    (
        NesBoardKind::Vrc24(config.variant),
        windows,
        ciram_nametables(mirroring),
        irq,
        NesBoardRegisters::Vrc24 {
            prg_banks: state.prg_banks,
            chr_banks: state.chr_banks,
            prg_control: state.prg_control,
            microwire: state.microwire,
        },
    )
}

fn capture_n163(board: &super::N163Board) -> BoardParts {
    let config = board.config();
    let state = board.save_state();
    let w6000 = if config.prg_ram_len != 0 {
        let writable = (state.wram_protect & 0xf0) == 0x40 && (state.wram_protect & 0x0f) != 0x0f;
        ram_window(0x6000, 0, 0, writable, false)
    } else {
        open_window(0x6000, true)
    };
    let windows = [
        w6000,
        rom_window(board, 0x8000, false),
        rom_window(board, 0xa000, false),
        rom_window(board, 0xc000, false),
        rom_window(board, 0xe000, true),
    ];
    let total_1k = (board.chr_len().max(config.chr_ram_len) / CHR_1K).max(1);
    let nametable_map = state.nt_banks.map(|bank| {
        if bank >= N163_CIRAM_START {
            NesNametableSlot::CiramPage(bank & 1)
        } else {
            let wrapped = u16::try_from(usize::from(bank) % total_1k).unwrap_or(0);
            NesNametableSlot::ChrBank1k(wrapped)
        }
    });
    (
        NesBoardKind::N163 {
            audio_level: config.audio_level,
            expansion_audio: config.expansion_audio,
        },
        windows,
        nametable_map,
        NesBoardIrqState::N163 {
            counter: state.irq_counter,
            enabled: state.irq_enabled,
            pending: state.irq_pending,
        },
        NesBoardRegisters::N163 {
            prg_banks: state.prg_banks,
            chr_banks: state.chr_banks,
            nt_banks: state.nt_banks,
            ciram_disable: state.ciram_disable,
            wram_protect: state.wram_protect,
            sound_addr: state.sound_addr,
            sound_auto_inc: state.sound_auto_inc,
            sound_disable: state.sound_disable,
        },
    )
}

fn capture_vrc6(board: &Vrc6Board) -> BoardParts {
    let config = board.config();
    let state = board.save_state();
    let w6000 = if config.prg_ram_len != 0 && board.wram_enabled() {
        ram_window(0x6000, 0, 0, true, false)
    } else {
        open_window(0x6000, false)
    };
    let windows = [
        w6000,
        rom_window(board, 0x8000, false),
        rom_window(board, 0xa000, false),
        rom_window(board, 0xc000, false),
        rom_window(board, 0xe000, true),
    ];
    let total_1k = (board.chr_len().max(config.chr_ram_len) / CHR_1K).max(1);
    let chr_nt = (state.ppu_mode & 0x10) != 0;
    let nametable_map = board.nametable_pages().map(|page| {
        if chr_nt {
            let wrapped = u16::try_from(usize::from(page) % total_1k).unwrap_or(0);
            NesNametableSlot::ChrBank1k(wrapped)
        } else {
            NesNametableSlot::CiramPage(page & 1)
        }
    });
    (
        NesBoardKind::Vrc6 {
            variant: config.variant,
            expansion_audio: config.expansion_audio,
        },
        windows,
        nametable_map,
        NesBoardIrqState::Vrc6 {
            counter: state.irq_counter,
            reload: state.irq_reload,
            control: state.irq_control,
            prescaler: state.irq_prescaler,
            pending: state.irq_pending,
        },
        NesBoardRegisters::Vrc6 {
            prg_bank_16k: state.prg_bank_16k,
            prg_bank_8k: state.prg_bank_8k,
            chr_banks: state.chr_banks,
            ppu_mode: state.ppu_mode,
            audio_scaling: state.audio_scaling,
        },
    )
}

fn capture_fds(board: &FdsBoard, mirroring: Mirroring) -> BoardParts {
    let drive = board.debug_drive();
    let windows = [
        ram_window(0x6000, 0, 0, true, true),
        ram_window(0x8000, 1, PRG_8K, true, true),
        ram_window(0xa000, 2, 2 * PRG_8K, true, true),
        ram_window(0xc000, 3, 3 * PRG_8K, true, true),
        rom_window(board, 0xe000, true),
    ];
    (
        NesBoardKind::Fds,
        windows,
        ciram_nametables(mirroring),
        NesBoardIrqState::Fds {
            timer_counter: drive.irq_counter,
            timer_reload: drive.irq_reload,
            timer_control: drive.irq_control,
            irq_flags: drive.irq_flags,
        },
        NesBoardRegisters::Fds {
            io_enable: drive.io_enable,
            control: drive.control,
            external: drive.external,
            read_data: drive.read_data,
            write_data: drive.write_data,
            side_count: drive.side_count,
            side: drive.side,
            head_position: drive.head_position,
            head_delay: drive.head_delay,
            crc_accum: drive.crc_accum,
            drive_flags: drive.drive_flags,
        },
    )
}

fn capture_vrc7(board: &Vrc7Board, mirroring: Mirroring) -> BoardParts {
    let state = board.save_state();
    let w6000 = if board.prg_ram_len() != 0 && board.wram_enabled() {
        ram_window(0x6000, 0, 0, true, false)
    } else {
        open_window(0x6000, false)
    };
    let windows = [
        w6000,
        rom_window(board, 0x8000, false),
        rom_window(board, 0xa000, false),
        rom_window(board, 0xc000, false),
        rom_window(board, 0xe000, true),
    ];
    (
        NesBoardKind::Vrc7 {
            variant: board.variant(),
            expansion_audio: board.has_expansion_audio(),
        },
        windows,
        ciram_nametables(mirroring),
        NesBoardIrqState::Vrc7 {
            counter: state.irq_counter,
            reload: state.irq_reload,
            control: state.irq_control,
            prescaler: state.irq_prescaler,
            pending: state.irq_pending,
        },
        NesBoardRegisters::Vrc7 {
            prg_banks: state.prg_banks,
            chr_banks: state.chr_banks,
            wram_enable: state.wram_enable,
            sound_disable: state.sound_disable,
        },
    )
}

fn capture_mmc5(board: &Mmc5Board) -> BoardParts {
    let state = board.save_state();
    let writable = board.prg_ram_write_enabled();
    let windows = [0x6000u16, 0x8000, 0xa000, 0xc000, 0xe000].map(|cpu_start| {
        match board.peek_prg_slot(cpu_start) {
            None => open_window(cpu_start, false),
            Some((false, bank_8k, offset)) => NesPrgWindow {
                cpu_start,
                size_bytes: 0x2000,
                backing: NesPrgBacking::PrgRom { bank_8k, offset },
                fixed: false,
            },
            Some((true, bank, offset)) => ram_window(cpu_start, bank, offset, writable, false),
        }
    });
    let nametable_map = core::array::from_fn(|quad| match (state.nt_mapping >> (quad * 2)) & 3 {
        0 => NesNametableSlot::CiramPage(0),
        1 => NesNametableSlot::CiramPage(1),
        2 => NesNametableSlot::ExRam,
        _ => NesNametableSlot::FillMode {
            tile: state.fill_tile,
            palette: state.fill_color & 3,
        },
    });
    let irq_flags = u8::from(state.irq_enabled())
        | (u8::from(state.scanline_irq_pending()) << 1)
        | (u8::from(state.in_frame()) << 2)
        | (u8::from(state.audio.pcm_irq_enabled()) << 3)
        | (u8::from(state.audio.pcm_irq_pending()) << 4)
        | (u8::from(state.timer_irq_pending()) << 5);
    (
        NesBoardKind::Mmc5 {
            revision: board.revision(),
            expansion_audio: board.has_expansion_audio(),
        },
        windows,
        nametable_map,
        NesBoardIrqState::Mmc5 {
            scanline_counter: state.scanline_counter,
            irq_scanline: state.irq_scanline,
            timer_counter: state.timer_counter,
            flags: irq_flags,
        },
        NesBoardRegisters::Mmc5 {
            prg_mode: state.prg_mode,
            prg_banks: state.prg_banks,
            prg_ram_protect: state.prg_ram_protect,
            chr_mode: state.chr_mode,
            chr_upper: state.chr_upper,
            chr_banks: state.chr_banks,
            exram_mode: state.exram_mode,
            nt_mapping: state.nt_mapping,
            fill_tile: state.fill_tile,
            fill_color: state.fill_color,
            split_mode: state.split_mode,
            split_scroll: state.split_scroll,
            split_bank: state.split_bank,
            split_y: state.split_y,
            mul_a: state.mul_a,
            mul_b: state.mul_b,
            status_flags: state.flags,
        },
    )
}

fn capture_tier2(board: &Tier2Board) -> BoardParts {
    let info = board.debug_snapshot();
    let w6000 = match info.wram {
        Tier2WramStatus::OpenBus => open_window(0x6000, false),
        Tier2WramStatus::Microwire { latch } => NesPrgWindow {
            cpu_start: 0x6000,
            size_bytes: 0x2000,
            backing: NesPrgBacking::Microwire { latch },
            fixed: true,
        },
        Tier2WramStatus::FixedRom => rom_window(board, 0x6000, true),
        Tier2WramStatus::KaraokeMicrophone => NesPrgWindow {
            cpu_start: 0x6000,
            size_bytes: 0x2000,
            backing: NesPrgBacking::KaraokeMicrophone,
            fixed: true,
        },
        Tier2WramStatus::Ram { offset, writable } => ram_window(0x6000, 0, offset, writable, false),
        Tier2WramStatus::Eeprom { sda_high } => NesPrgWindow {
            cpu_start: 0x6000,
            size_bytes: 0x2000,
            backing: NesPrgBacking::Eeprom { sda_high },
            fixed: true,
        },
    };
    let mut windows = [
        w6000,
        rom_window(board, 0x8000, info.prg_fixed[0]),
        rom_window(board, 0xa000, info.prg_fixed[1]),
        rom_window(board, 0xc000, info.prg_fixed[2]),
        rom_window(board, 0xe000, info.prg_fixed[3]),
    ];
    if info.mapper == 553 {
        let value = board.peek_cpu(0x8000, 0).resolve(0);
        for window in &mut windows[1..3] {
            window.backing = NesPrgBacking::Constant(value);
        }
    }
    let nametable_map = info.nametable_targets.map(|target| match target {
        Tier2NametableTarget::CiramPage(page) => NesNametableSlot::CiramPage(page),
        Tier2NametableTarget::ChrBank1k(bank) => NesNametableSlot::ChrBank1k(bank),
    });
    let irq = if let Some(mmc3) = info.mmc3 {
        NesBoardIrqState::Mmc3 {
            revision: Mmc3Revision::Standard,
            counter: mmc3.irq_counter,
            latch: mmc3.irq_latch,
            signals: mmc3.signals,
            a12_low_edges: mmc3.a12_low_edges,
            prescaler: mmc3.prescaler,
        }
    } else if let Some(t2_irq) = info.irq {
        NesBoardIrqState::Tier2 {
            mapper: info.mapper,
            counter: t2_irq.counter,
            latch: t2_irq.latch,
            flags: t2_irq.flags,
            width: t2_irq.width,
            delay: t2_irq.delay,
            low_edges: t2_irq.low,
            divider: t2_irq.divider,
        }
    } else {
        NesBoardIrqState::None
    };
    (
        NesBoardKind::Tier2 {
            mapper: info.mapper,
            submapper: info.submapper,
        },
        windows,
        nametable_map,
        irq,
        NesBoardRegisters::Tier2 {
            mapper: info.mapper,
            submapper: info.submapper,
            prg_regs: info.prg_regs,
            chr_regs: info.chr_regs,
            select: info.select,
            outer: info.outer,
            mode: info.mode,
            ram_control: info.ram_control,
            nametables: info.nametables,
            rom_timer: info.rom_timer,
            bus_conflicts: info.bus_conflicts,
        },
    )
}

const fn open_window(cpu_start: u16, fixed: bool) -> NesPrgWindow {
    NesPrgWindow {
        cpu_start,
        size_bytes: 0x2000,
        backing: NesPrgBacking::OpenBus,
        fixed,
    }
}

const fn ram_window(
    cpu_start: u16,
    bank: u16,
    offset: usize,
    writable: bool,
    fixed: bool,
) -> NesPrgWindow {
    NesPrgWindow {
        cpu_start,
        size_bytes: 0x2000,
        backing: NesPrgBacking::PrgRam {
            bank,
            offset,
            writable,
        },
        fixed,
    }
}

fn rom_window(board: &impl NesBoardTrait, cpu_start: u16, fixed: bool) -> NesPrgWindow {
    let backing = board
        .prg_rom_offset(cpu_start)
        .map_or(NesPrgBacking::OpenBus, |offset| NesPrgBacking::PrgRom {
            bank_8k: u16::try_from(offset / PRG_8K).unwrap_or(u16::MAX),
            offset,
        });
    NesPrgWindow {
        cpu_start,
        size_bytes: 0x2000,
        backing,
        fixed,
    }
}

const fn ciram_nametables(mirroring: Mirroring) -> [NesNametableSlot; 4] {
    let [a, b, c, d] = physical_nametable_pages(mirroring);
    [
        NesNametableSlot::CiramPage(a),
        NesNametableSlot::CiramPage(b),
        NesNametableSlot::CiramPage(c),
        NesNametableSlot::CiramPage(d),
    ]
}

#[cfg(test)]
mod tests {
    use super::super::{
        DiscreteBoard, DiscreteConfig, FDS_BIOS_LEN, Fme7Board, Fme7Config, Mmc1Board, Mmc1Config,
        Mmc3Board, Mmc3Config, Mmc5Config, Mmc24Board, Mmc24Config, N163Board, N163Config, Nes,
        NesBootMedia, NesConfig, Vrc6Config, Vrc7Config, Vrc24Board, Vrc24Config,
    };
    use super::super::{prelude::*, tests::tamper};
    use super::*;
    use crate::System;
    use alloc::{vec, vec::Vec};
    use core::num::NonZeroU64;
    use sha2::{Digest, Sha256};

    fn boot_board(board: NesBoard) -> System<Nes> {
        System::<Nes>::nes_power_on_board_media(
            NesConfig::ntsc(),
            board,
            NesBootMedia {
                patch_digests: &[],
                battery_ram: None,
                tape: None,
            },
            NonZeroU64::MIN,
        )
        .unwrap()
    }

    fn dummy_prg(len: usize) -> Vec<u8> {
        let mut prg = vec![0xeau8; len];
        prg[len - 4..len - 2].copy_from_slice(&[0x00, 0x80]);
        prg
    }

    fn assert_peek_preserves_hash(sys: &mut System<Nes>) -> NesBoardSnapshot {
        let (mut scratch, mut cache) = sys.hash_tools();
        let before = sys.state_hash(&mut scratch, &mut cache).unwrap();
        let snap = sys.nes_debug_view().board_snapshot();
        assert_eq!(sys.state_hash(&mut scratch, &mut cache).unwrap(), before);
        snap
    }

    fn nes2_rom(mapper: u16, submapper: u8, prg_16k: u8, chr_8k: u8, prg_mem: u8) -> Vec<u8> {
        let prg_len = usize::from(prg_16k) * 0x4000;
        let chr_len = usize::from(chr_8k) * 0x2000;
        let mut rom = vec![0u8; 16 + prg_len + chr_len];
        rom[..4].copy_from_slice(b"NES\x1a");
        rom[4] = prg_16k;
        rom[5] = chr_8k;
        let m_lo = mapper.to_le_bytes()[0];
        let m_hi = mapper.to_le_bytes()[1];
        rom[6] = (m_lo << 4) | if (prg_mem & 0xf0) != 0 { 2 } else { 0 };
        rom[7] = (m_lo & 0xf0) | 0x08;
        rom[8] = (submapper << 4) | (m_hi & 0x0f);
        rom[10] = prg_mem;
        rom[16..16 + prg_len].fill(0xea);
        rom[16 + prg_len - 4..16 + prg_len - 2].copy_from_slice(&[0x00, 0x80]);
        rom
    }

    #[test]
    fn board_snapshot_covers_nrom_discrete_and_mmc1_preserving_hash() {
        let mut nrom = vec![0u8; 16 + 0x4000 + 0x2000];
        nrom[..4].copy_from_slice(b"NES\x1a");
        nrom[4] = 1;
        nrom[5] = 1;
        nrom[6] = 0x01;
        let mut sys =
            System::<Nes>::nes_power_on_ines(NesConfig::ntsc(), &nrom, NonZeroU64::MIN).unwrap();
        let snap = assert_peek_preserves_hash(&mut sys);
        assert_eq!(snap.kind, NesBoardKind::Nrom);
        assert_eq!(snap.mapper, 0);
        assert_eq!(snap.irq, NesBoardIrqState::None);
        assert_eq!(snap.prg_windows[0].backing, NesPrgBacking::OpenBus);
        assert_eq!(
            snap.prg_windows[1].backing,
            NesPrgBacking::PrgRom {
                bank_8k: 0,
                offset: 0
            }
        );

        let mut prg = vec![0xffu8; 4 * 0x4000];
        prg[4 * 0x4000 - 4..4 * 0x4000 - 2].copy_from_slice(&[0x00, 0xc0]);
        let uxrom = DiscreteBoard::new(
            prg.into_boxed_slice(),
            Vec::new().into_boxed_slice(),
            DiscreteConfig {
                variant: DiscreteVariant::Uxrom,
                submapper: 0,
                mirroring: Mirroring::Horizontal,
                prg_ram_len: 0,
                chr_ram_len: 0x2000,
                battery: false,
                bus_conflicts: true,
                payload_sha256: [1; 32],
            },
            None,
        )
        .unwrap();
        let mut sys = boot_board(NesBoard::Discrete(uxrom));
        tamper(&mut sys, |m| m.cart.write_cpu(0x8000, 2, 0));
        let snap = assert_peek_preserves_hash(&mut sys);
        assert_eq!(snap.kind, NesBoardKind::Discrete(DiscreteVariant::Uxrom));
        assert_eq!(snap.mapper, 2);
        assert!(!snap.prg_windows[1].fixed);
        assert!(snap.prg_windows[3].fixed);
        assert_eq!(
            snap.prg_windows[1].backing,
            NesPrgBacking::PrgRom {
                bank_8k: 4,
                offset: 4 * PRG_8K
            }
        );

        let mmc1 = Mmc1Board::new(
            dummy_prg(8 * 0x4000).into_boxed_slice(),
            vec![0u8; 8 * 0x1000].into_boxed_slice(),
            Mmc1Config {
                variant: Mmc1Variant::Standard,
                prg_ram_len: PRG_8K,
                prg_nvram_len: 0,
                chr_ram_len: 0,
                payload_sha256: [2; 32],
            },
            None,
        )
        .unwrap();
        let mut sys = boot_board(NesBoard::Mmc1(mmc1));
        for bit_idx in 0..5u64 {
            let bit = u8::try_from((3u64 >> bit_idx) & 1).unwrap_or(0);
            tamper(&mut sys, |m| m.cart.write_cpu(0xe000, bit, bit_idx * 2));
        }
        let snap = assert_peek_preserves_hash(&mut sys);
        assert_eq!(snap.kind, NesBoardKind::Mmc1(Mmc1Variant::Standard));
        assert_eq!(snap.mapper, 1);
        assert_eq!(
            snap.prg_windows[0].backing,
            NesPrgBacking::PrgRam {
                bank: 0,
                offset: 0,
                writable: true
            }
        );
        assert_eq!(
            snap.prg_windows[1].backing,
            NesPrgBacking::PrgRom {
                bank_8k: 6,
                offset: 6 * PRG_8K
            }
        );
    }

    #[test]
    fn board_snapshot_covers_mmc3_fme7_and_mmc24_preserving_hash() {
        let mmc3 = Mmc3Board::new(
            dummy_prg(8 * PRG_8K).into_boxed_slice(),
            vec![0u8; 16 * CHR_1K].into_boxed_slice(),
            Mmc3Config {
                revision: Mmc3Revision::Standard,
                mirroring: Mirroring::Vertical,
                prg_ram_len: PRG_8K,
                chr_ram_len: 0,
                prg_battery: false,
                chr_battery: false,
                payload_sha256: [3; 32],
            },
            None,
        )
        .unwrap();
        let mut sys = boot_board(NesBoard::Mmc3(mmc3));
        tamper(&mut sys, |m| {
            let cart = &mut m.cart;
            cart.write_cpu(0x8000, 0x46, 0);
            cart.write_cpu(0x8001, 0x03, 1);
            cart.write_cpu(0xa001, 0xc0, 2);
            cart.write_cpu(0xc000, 0x05, 3);
            cart.write_cpu(0xc001, 0x00, 4);
            cart.write_cpu(0xe001, 0x00, 5);
        });
        let snap = assert_peek_preserves_hash(&mut sys);
        assert_eq!(snap.kind, NesBoardKind::Mmc3(Mmc3Revision::Standard));
        assert_eq!(snap.irq.reload_value(), Some(5));
        assert!(snap.irq.reload_pending());
        assert!(snap.irq.irq_enabled());
        assert_eq!(
            snap.prg_windows[0].backing,
            NesPrgBacking::PrgRam {
                bank: 0,
                offset: 0,
                writable: false
            }
        );

        let fme7 = Fme7Board::new(
            dummy_prg(8 * PRG_8K).into_boxed_slice(),
            vec![0u8; 8 * CHR_1K].into_boxed_slice(),
            Fme7Config {
                mirroring: Mirroring::Vertical,
                prg_ram_len: PRG_8K,
                chr_ram_len: 0,
                battery: false,
                bus_conflicts: false,
                expansion_audio: true,
                payload_sha256: [4; 32],
            },
            None,
        )
        .unwrap();
        let mut sys = boot_board(NesBoard::Fme7(fme7));
        tamper(&mut sys, |m| {
            let cart = &mut m.cart;
            for (cmd, val, cyc) in [(8u8, 2u8, 0u64), (14, 1, 2), (15, 0, 4), (13, 0x81, 6)] {
                cart.write_cpu(0x8000, cmd, cyc);
                cart.write_cpu(0xa000, val, cyc + 1);
            }
            cart.tick_m2(8);
            cart.tick_m2(9);
        });
        let snap = assert_peek_preserves_hash(&mut sys);
        assert_eq!(snap.mapper, 69);
        assert_eq!(snap.irq.counter(), Some(0xffff));
        assert!(snap.irq.irq_pending());

        let mmc2 = Mmc24Board::new(
            dummy_prg(8 * PRG_8K).into_boxed_slice(),
            vec![0u8; 8 * 0x1000].into_boxed_slice(),
            Mmc24Config {
                variant: Mmc24Variant::Mmc2,
                mirroring: Mirroring::Vertical,
                prg_ram_len: 0,
                battery: false,
                payload_sha256: [5; 32],
            },
            None,
        )
        .unwrap();
        let mut sys = boot_board(NesBoard::Mmc24(mmc2));
        tamper(&mut sys, |m| m.cart.write_cpu(0xa000, 3, 0));
        let snap = assert_peek_preserves_hash(&mut sys);
        assert_eq!(snap.kind, NesBoardKind::Mmc24(Mmc24Variant::Mmc2));
        assert!(snap.prg_windows[2].fixed);
        assert!(matches!(
            snap.registers,
            NesBoardRegisters::Mmc24 {
                prg_bank: 3,
                latch_fe: [true, true],
                ..
            }
        ));
    }

    #[test]
    fn board_snapshot_covers_vrc24_n163_and_vrc6_preserving_hash() {
        let vrc4 = Vrc24Board::new(
            dummy_prg(8 * PRG_8K).into_boxed_slice(),
            vec![0u8; 16 * CHR_1K].into_boxed_slice(),
            Vrc24Config {
                variant: Vrc24Variant::Vrc4a,
                mirroring: Mirroring::Vertical,
                prg_ram_len: PRG_8K,
                chr_ram_len: 0,
                battery: false,
                payload_sha256: [6; 32],
            },
            None,
        )
        .unwrap();
        let mut sys = boot_board(NesBoard::Vrc24(vrc4));
        tamper(&mut sys, |m| {
            let cart = &mut m.cart;
            cart.write_cpu(0xf000, 0x0e, 0);
            cart.write_cpu(0xf002, 0x0f, 1);
            cart.write_cpu(0xf004, 0x07, 2);
            cart.tick_m2(3);
            cart.tick_m2(4);
        });
        let snap = assert_peek_preserves_hash(&mut sys);
        assert_eq!(snap.mapper, 21);
        assert_eq!(snap.irq.reload_value(), Some(0xfe));
        assert!(snap.irq.irq_pending());

        let n163 = N163Board::new(
            dummy_prg(8 * PRG_8K).into_boxed_slice(),
            vec![0u8; 16 * CHR_1K].into_boxed_slice(),
            N163Config {
                audio_level: N163AudioLevel::Medium,
                mirroring: Mirroring::Vertical,
                prg_ram_len: PRG_8K,
                chr_ram_len: 0,
                prg_battery: false,
                sound_ram_battery: false,
                expansion_audio: true,
                payload_sha256: [7; 32],
            },
            None,
        )
        .unwrap();
        let mut sys = boot_board(NesBoard::N163(n163));
        tamper(&mut sys, |m| {
            let cart = &mut m.cart;
            cart.write_cpu(0xc000, 0x03, 0);
            cart.write_cpu(0xc800, 0xe1, 1);
            cart.write_cpu(0x5000, 0xfe, 2);
            cart.write_cpu(0x5800, 0xff, 3);
            cart.tick_m2(4);
        });
        let snap = assert_peek_preserves_hash(&mut sys);
        assert_eq!(snap.nametable_map[0], NesNametableSlot::ChrBank1k(3));
        assert_eq!(snap.nametable_map[1], NesNametableSlot::CiramPage(1));
        assert!(snap.irq.irq_pending());

        let vrc6 = Vrc6Board::new(
            dummy_prg(4 * 0x4000).into_boxed_slice(),
            vec![0u8; 16 * CHR_1K].into_boxed_slice(),
            Vrc6Config {
                variant: Vrc6Variant::Vrc6a,
                mirroring: Mirroring::Vertical,
                prg_ram_len: PRG_8K,
                chr_ram_len: 0,
                battery: false,
                expansion_audio: true,
                payload_sha256: [8; 32],
            },
            None,
        )
        .unwrap();
        let mut sys = boot_board(NesBoard::Vrc6(vrc6));
        tamper(&mut sys, |m| {
            let cart = &mut m.cart;
            cart.write_cpu(0x8000, 0x02, 0);
            cart.write_cpu(0xb003, 0x90, 1); // WRAM enable + CHR nametables
            cart.write_cpu(0xe002, 0x05, 2); // R6 = 5
            cart.write_cpu(0xf000, 0xfe, 3);
            cart.write_cpu(0xf001, 0x07, 4); // cycle mode + enable + after-ack
            cart.tick_m2(5);
            cart.tick_m2(6);
        });
        let snap = assert_peek_preserves_hash(&mut sys);
        assert_eq!(
            snap.kind,
            NesBoardKind::Vrc6 {
                variant: Vrc6Variant::Vrc6a,
                expansion_audio: true
            }
        );
        assert_eq!(snap.mapper, 24);
        assert_eq!(snap.nametable_map[0], NesNametableSlot::ChrBank1k(5));
        assert_eq!(snap.irq.reload_value(), Some(0xfe));
        assert!(snap.irq.irq_pending());
    }

    #[test]
    fn board_snapshot_covers_fds_and_vrc7_preserving_hash() {
        let mut bios = [0xeau8; FDS_BIOS_LEN];
        bios[FDS_BIOS_LEN - 4..FDS_BIOS_LEN - 2].copy_from_slice(&[0x00, 0xe0]);
        let bios_hash: [u8; 32] = Sha256::digest(bios).into();
        let mut disk = vec![0u8; 65_500];
        disk[..15].copy_from_slice(b"\x01*NINTENDO-HVC*");
        disk[56] = 2;
        let fds = FdsBoard::mount_verified(Some(&bios), bios_hash, &disk, None, false).unwrap();
        let mut sys = boot_board(NesBoard::Fds(fds));
        tamper(&mut sys, |m| {
            let cart = &mut m.cart;
            cart.write_cpu(0x4023, 0x03, 0);
            cart.write_cpu(0x4020, 0x01, 1);
            cart.write_cpu(0x4021, 0x00, 2);
            cart.write_cpu(0x4022, 0x03, 3);
            cart.tick_m2(4);
            cart.tick_m2(5);
        });
        let snap = assert_peek_preserves_hash(&mut sys);
        assert_eq!(snap.kind, NesBoardKind::Fds);
        assert_eq!(snap.kind.name(), "FDS");
        assert_eq!(snap.irq.reload_value(), Some(1));
        assert_eq!(snap.irq.fds_timer_irq_pending(), Some(true));
        assert!(snap.irq.irq_pending());
        assert_eq!(
            snap.prg_windows[4].backing,
            NesPrgBacking::PrgRom {
                bank_8k: 0,
                offset: 0
            }
        );

        let vrc7 = Vrc7Board::new(
            dummy_prg(8 * PRG_8K).into_boxed_slice(),
            vec![0u8; 16 * CHR_1K].into_boxed_slice(),
            Vrc7Config {
                variant: Vrc7Variant::Vrc7a,
                mirroring: Mirroring::Vertical,
                prg_ram_len: PRG_8K,
                chr_ram_len: 0,
                battery: false,
                expansion_audio: true,
                payload_sha256: [9; 32],
            },
            None,
        )
        .unwrap();
        let mut sys = boot_board(NesBoard::Vrc7(vrc7));
        tamper(&mut sys, |m| {
            let cart = &mut m.cart;
            cart.write_cpu(0x8000, 0x03, 0);
            cart.write_cpu(0xe000, 0x81, 1);
            cart.write_cpu(0xe010, 0xfe, 2);
            cart.write_cpu(0xf000, 0x07, 3);
            cart.tick_m2(4);
            cart.tick_m2(5);
        });
        let snap = assert_peek_preserves_hash(&mut sys);
        assert_eq!(snap.mapper, 85);
        assert_eq!(snap.mirroring, Mirroring::Horizontal);
        assert_eq!(snap.irq.reload_value(), Some(0xfe));
        assert!(snap.irq.irq_pending());
    }

    #[test]
    fn board_snapshot_covers_mmc5_preserving_hash() {
        let mmc5 = Mmc5Board::new(
            dummy_prg(8 * PRG_8K).into_boxed_slice(),
            vec![0u8; 16 * CHR_1K].into_boxed_slice(),
            Mmc5Config {
                revision: Mmc5Revision::Mmc5A,
                mirroring: Mirroring::Vertical,
                prg_ram_len: PRG_8K,
                prg_nvram_len: 0,
                chr_ram_len: 0,
                split_sl_wiring: true,
                expansion_audio: true,
                payload_sha256: [10; 32],
            },
            None,
        )
        .unwrap();
        let mut sys = boot_board(NesBoard::Mmc5(mmc5));
        tamper(&mut sys, |m| {
            let cart = &mut m.cart;
            cart.write_cpu(0x5100, 0x03, 0);
            cart.write_cpu(0x5102, 0x02, 1);
            cart.write_cpu(0x5103, 0x01, 2);
            cart.write_cpu(0x5105, 0xe4, 3);
            cart.write_cpu(0x5106, 0x42, 4);
            cart.write_cpu(0x5107, 0x03, 5);
            cart.write_cpu(0x5114, 0x00, 6);
            cart.write_cpu(0x5203, 0x20, 7);
            cart.write_cpu(0x5204, 0x80, 8);
        });
        let snap = assert_peek_preserves_hash(&mut sys);
        assert_eq!(snap.mapper, 5);
        assert_eq!(snap.kind.name(), "MMC5A");
        assert_eq!(snap.nametable_map[2], NesNametableSlot::ExRam);
        assert_eq!(
            snap.nametable_map[3],
            NesNametableSlot::FillMode {
                tile: 0x42,
                palette: 3
            }
        );
        assert_eq!(
            snap.prg_windows[1].backing,
            NesPrgBacking::PrgRam {
                bank: 0,
                offset: 0,
                writable: true
            }
        );
        assert_eq!(snap.irq.reload_value(), Some(0x20));
        assert!(snap.irq.irq_enabled());
    }

    #[test]
    fn board_snapshot_covers_tier2_irq_eeprom_rom_nametables_and_txsrom_preserving_hash() {
        // Mapper 16.5 (Bandai LZ93D50 with 256-byte EEPROM + 16-bit M2 IRQ).
        let rom16 = nes2_rom(16, 5, 4, 2, 0x20);
        let mut sys16 =
            System::<Nes>::nes_power_on_ines(NesConfig::ntsc(), &rom16, NonZeroU64::MIN).unwrap();
        tamper(&mut sys16, |m| {
            let cart = &mut m.cart;
            cart.write_cpu(0x8008, 0x02, 0);
            cart.write_cpu(0x800b, 0x01, 1);
            cart.write_cpu(0x800c, 0x00, 2);
            cart.write_cpu(0x800a, 0x01, 3);
            cart.tick_m2(4);
            cart.tick_m2(5);
        });
        let snap16 = assert_peek_preserves_hash(&mut sys16);
        assert_eq!(
            snap16.kind,
            NesBoardKind::Tier2 {
                mapper: 16,
                submapper: 5
            }
        );
        assert!(matches!(
            snap16.prg_windows[0].backing,
            NesPrgBacking::Eeprom { .. }
        ));
        assert_eq!(snap16.irq.reload_value(), Some(1));
        assert!(snap16.irq.irq_pending());

        // Mapper 68 (Sunsoft-4 ROM nametables).
        let rom68 = nes2_rom(68, 0, 4, 16, 0x07);
        let mut sys68 =
            System::<Nes>::nes_power_on_ines(NesConfig::ntsc(), &rom68, NonZeroU64::MIN).unwrap();
        tamper(&mut sys68, |m| {
            let cart = &mut m.cart;
            cart.write_cpu(0xc000, 0x05, 0); // NT0 -> CHR 0x85
            cart.write_cpu(0xe000, 0x10, 1); // ROM nametables enabled, vertical
        });
        let snap68 = assert_peek_preserves_hash(&mut sys68);
        assert_eq!(snap68.mapper, 68);
        assert_eq!(snap68.nametable_map[0], NesNametableSlot::ChrBank1k(5));
        assert_eq!(snap68.irq, NesBoardIrqState::None);

        // Mapper 118 (TxSROM: embedded MMC3 IRQ + CHR bit-7 CIRAM nametable select).
        let rom118 = nes2_rom(118, 0, 4, 16, 0x00);
        let mut sys118 =
            System::<Nes>::nes_power_on_ines(NesConfig::ntsc(), &rom118, NonZeroU64::MIN).unwrap();
        tamper(&mut sys118, |m| {
            let cart = &mut m.cart;
            cart.write_cpu(0x8000, 0x00, 0);
            cart.write_cpu(0x8001, 0x80, 1); // R0 bit 7 = 1 -> NT0/NT1 -> CIRAM page 1
            cart.write_cpu(0xc000, 0x04, 2);
            cart.write_cpu(0xe001, 0x00, 3);
        });
        let snap118 = assert_peek_preserves_hash(&mut sys118);
        assert_eq!(snap118.mapper, 118);
        assert_eq!(snap118.nametable_map[0], NesNametableSlot::CiramPage(1));
        assert_eq!(snap118.irq.reload_value(), Some(4));
        assert!(snap118.irq.irq_enabled());
    }
}
