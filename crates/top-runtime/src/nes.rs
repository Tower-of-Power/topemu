// SPDX-License-Identifier: MPL-2.0
//! Shared NES / Famicom runtime loader, typed board-choice & ambiguity
//! resolution, `.pal` file import, badge projection, and ADR-0005 integrity
//! enforcement for desktop and headless frontends (ADR-0005, ADR-0029 §§1.2–1.3, 6.2, 9).

use std::{
    fmt,
    fs::File,
    io::{self, Read},
    num::{NonZeroU8, NonZeroU64},
    path::Path,
};

pub use top_content::firmware::fds::{
    FDS_BIOS_ID, FDS_BIOS_LEN, FDS_BIOS_SHA256, FDS_BIOS_SIZE, FdsFirmwareError, ResolvedFdsBios,
    resolve_fds_bios, resolve_fds_bios_with_expected,
};
use top_content::nes::{
    self as content_nes,
    container::{Console, DiskKind, HardwareFields, NesContainer, OtherMedia, Timing},
    loader::{Load, LoadError, Provenance, ResolvedCartridge},
};
use top_core::nes::prelude::*;
pub use top_core::nes::{ExpansionAudioRouting, FdsLoadError, NromPrgRamPolicy};
use top_core::nes::{FdsBoard, NesBoard, NesBootMedia, NesConfig, NesConsoleProfile, NesTapeImage};
use top_host_api::DebugError;
use top_session::{
    IntegrityClaim, NES_EXPANSION_AUDIO_MOD_KEY, NES_JOYPAD, NES_SPRITE_LIMIT_KEY, Nes3dView,
    NesAspectMode, NesBootError, NesBootOptions, NesConsoleChoice, NesCropPreset, NesCustomPalette,
    NesPalError, NesPaletteMode, NesPowerOnRamChoice, NesRegionChoice, NesSession, NtscFilter,
    PAL_EXPANDED_BYTES,
};

/// Explicit NES cartridge board/submapper override stored in `config.game_boards`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NesBoardChoice {
    #[default]
    Auto,
    Nrom,
    UxromBusConflicts,
    UxromNoBusConflicts,
    CnromBusConflicts,
    CnromNoBusConflicts,
    AxromBusConflicts,
    AxromNoBusConflicts,
    ColorDreams,
    Gxrom,
    Nina001,
    Bnrom,
    Bf9093,
    Bf9097,
    Mmc1,
    Mmc1Serom,
    Mmc3Standard,
    Mmc3Alternate,
    Mmc3McAcc,
    Mmc6,
    DxRom,
}

impl NesBoardChoice {
    pub const ALL: [Self; 21] = [
        Self::Auto,
        Self::Nrom,
        Self::UxromBusConflicts,
        Self::UxromNoBusConflicts,
        Self::CnromBusConflicts,
        Self::CnromNoBusConflicts,
        Self::AxromBusConflicts,
        Self::AxromNoBusConflicts,
        Self::ColorDreams,
        Self::Gxrom,
        Self::Nina001,
        Self::Bnrom,
        Self::Bf9093,
        Self::Bf9097,
        Self::Mmc1,
        Self::Mmc1Serom,
        Self::Mmc3Standard,
        Self::Mmc3Alternate,
        Self::Mmc3McAcc,
        Self::Mmc6,
        Self::DxRom,
    ];

    #[must_use]
    pub fn parse(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice| choice.key() == key)
    }

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Nrom => "nrom",
            Self::UxromBusConflicts => "uxrom-bc",
            Self::UxromNoBusConflicts => "uxrom-no-bc",
            Self::CnromBusConflicts => "cnrom-bc",
            Self::CnromNoBusConflicts => "cnrom-no-bc",
            Self::AxromBusConflicts => "axrom-bc",
            Self::AxromNoBusConflicts => "axrom-no-bc",
            Self::ColorDreams => "color-dreams",
            Self::Gxrom => "gxrom",
            Self::Nina001 => "nina-001",
            Self::Bnrom => "bnrom",
            Self::Bf9093 => "bf9093",
            Self::Bf9097 => "bf9097",
            Self::Mmc1 => "mmc1",
            Self::Mmc1Serom => "mmc1-serom",
            Self::Mmc3Standard => "mmc3-std",
            Self::Mmc3Alternate => "mmc3-alt",
            Self::Mmc3McAcc => "mmc3-mcacc",
            Self::Mmc6 => "mmc6",
            Self::DxRom => "dxrom",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto (staged loader)",
            Self::Nrom => "NROM (Mapper 0)",
            Self::UxromBusConflicts => "UxROM with bus conflicts (Mapper 2.2)",
            Self::UxromNoBusConflicts => "UxROM without bus conflicts (Mapper 2.1)",
            Self::CnromBusConflicts => "CNROM with bus conflicts (Mapper 3.2)",
            Self::CnromNoBusConflicts => "CNROM without bus conflicts (Mapper 3.1)",
            Self::AxromBusConflicts => "AxROM with bus conflicts (Mapper 7.2)",
            Self::AxromNoBusConflicts => "AxROM without bus conflicts (Mapper 7.1)",
            Self::ColorDreams => "Color Dreams (Mapper 11)",
            Self::Gxrom => "GxROM (Mapper 66)",
            Self::Nina001 => "AVE NINA-001 (Mapper 34.1, CHR-ROM)",
            Self::Bnrom => "BNROM (Mapper 34.2, CHR-RAM)",
            Self::Bf9093 => "Codemasters BF9093 (Mapper 71.0, fixed mirroring)",
            Self::Bf9097 => "Codemasters BF9097 (Mapper 71.1, 1-screen mirroring)",
            Self::Mmc1 => "MMC1 / SxROM (Mapper 1)",
            Self::Mmc1Serom => "MMC1 SEROM fixed-PRG (Mapper 1.5)",
            Self::Mmc3Standard => "MMC3B/C standard IRQ (Mapper 4.0)",
            Self::Mmc3Alternate => "MMC3A / NEC alternate IRQ (Mapper 4.4)",
            Self::Mmc3McAcc => "Acclaim MC-ACC (Mapper 4.3)",
            Self::Mmc6 => "MMC6 (Mapper 4.1)",
            Self::DxRom => "NAMCOT-108 / DxROM (Mapper 206)",
        }
    }

    /// Populate explicit `HardwareFields` overrides for the staged loader.
    pub const fn apply(self, fields: &mut HardwareFields) {
        match self {
            Self::Auto => {}
            Self::Nrom => {
                fields.mapper = Some(0);
                fields.submapper = Some(0);
            }
            Self::UxromBusConflicts => {
                fields.mapper = Some(2);
                fields.submapper = Some(2);
                fields.bus_conflicts = Some(true);
            }
            Self::UxromNoBusConflicts => {
                fields.mapper = Some(2);
                fields.submapper = Some(1);
                fields.bus_conflicts = Some(false);
            }
            Self::CnromBusConflicts => {
                fields.mapper = Some(3);
                fields.submapper = Some(2);
                fields.bus_conflicts = Some(true);
            }
            Self::CnromNoBusConflicts => {
                fields.mapper = Some(3);
                fields.submapper = Some(1);
                fields.bus_conflicts = Some(false);
            }
            Self::AxromBusConflicts => {
                fields.mapper = Some(7);
                fields.submapper = Some(2);
                fields.bus_conflicts = Some(true);
            }
            Self::AxromNoBusConflicts => {
                fields.mapper = Some(7);
                fields.submapper = Some(1);
                fields.bus_conflicts = Some(false);
            }
            Self::ColorDreams => {
                fields.mapper = Some(11);
                fields.submapper = Some(0);
            }
            Self::Gxrom => {
                fields.mapper = Some(66);
                fields.submapper = Some(0);
            }
            Self::Nina001 => {
                fields.mapper = Some(34);
                fields.submapper = Some(1);
            }
            Self::Bnrom => {
                fields.mapper = Some(34);
                fields.submapper = Some(2);
            }
            Self::Bf9093 => {
                fields.mapper = Some(71);
                fields.submapper = Some(0);
            }
            Self::Bf9097 => {
                fields.mapper = Some(71);
                fields.submapper = Some(1);
            }
            Self::Mmc1 => {
                fields.mapper = Some(1);
                fields.submapper = Some(0);
            }
            Self::Mmc1Serom => {
                fields.mapper = Some(1);
                fields.submapper = Some(5);
            }
            Self::Mmc3Standard => {
                fields.mapper = Some(4);
                fields.submapper = Some(0);
            }
            Self::Mmc3Alternate => {
                fields.mapper = Some(4);
                fields.submapper = Some(4);
            }
            Self::Mmc3McAcc => {
                fields.mapper = Some(4);
                fields.submapper = Some(3);
            }
            Self::Mmc6 => {
                fields.mapper = Some(4);
                fields.submapper = Some(1);
            }
            Self::DxRom => {
                fields.mapper = Some(206);
                fields.submapper = Some(0);
            }
        }
    }
}

/// Typed board ambiguity requiring explicit user choice when legacy iNES 1.0
/// headers omit submapper wiring and no verified hash correction exists.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NesBoardAmbiguity {
    /// Legacy iNES 1.0 Mapper 34 can wire either BNROM (submapper 2, CHR-RAM)
    /// or AVE NINA-001 (submapper 1, CHR-ROM).
    LegacyMapper34 {
        chr_len: usize,
        candidates: [NesBoardChoice; 2],
    },
    /// Legacy iNES 1.0 Mapper 71 can wire either BF9093 (submapper 0, fixed
    /// mirroring) or BF9097 (submapper 1, mapper-controlled 1-screen mirroring).
    LegacyMapper71 { candidates: [NesBoardChoice; 2] },
}

impl NesBoardAmbiguity {
    /// Ordered board choices to offer in the ambiguity prompt (recommended first).
    #[must_use]
    pub const fn candidates(self) -> [NesBoardChoice; 2] {
        match self {
            Self::LegacyMapper34 { candidates, .. } | Self::LegacyMapper71 { candidates } => {
                candidates
            }
        }
    }

    /// Human-readable technical reason for diagnostics and prompt details.
    #[must_use]
    pub const fn reason(self) -> &'static str {
        match self {
            Self::LegacyMapper34 { .. } => {
                "iNES 1.0 Mapper 34 omits submapper wiring (BNROM vs NINA-001)"
            }
            Self::LegacyMapper71 { .. } => {
                "iNES 1.0 Mapper 71 omits submapper wiring (BF9093 vs BF9097)"
            }
        }
    }
}

/// Detect legacy iNES 1.0 board ambiguities that need an explicit board choice.
#[must_use]
pub fn detect_ambiguity(
    cart: &ResolvedCartridge<'_>,
    explicit_choice: NesBoardChoice,
) -> Option<NesBoardAmbiguity> {
    if !matches!(explicit_choice, NesBoardChoice::Auto) {
        return None;
    }
    if !matches!(cart.container, NesContainer::Ines1) {
        return None;
    }
    let verified = matches!(
        cart.board.submapper.provenance,
        Provenance::Explicit
            | Provenance::HashVerified { .. }
            | Provenance::CompatibilityException { .. }
            | Provenance::Nes2Header
            | Provenance::UnifBoard
    );
    if verified {
        return None;
    }
    match (cart.board.mapper.value, cart.board.submapper.value) {
        (34, _) => {
            let chr_len = cart.chips.chr_len();
            let candidates = if chr_len == 0 {
                [NesBoardChoice::Bnrom, NesBoardChoice::Nina001]
            } else {
                [NesBoardChoice::Nina001, NesBoardChoice::Bnrom]
            };
            Some(NesBoardAmbiguity::LegacyMapper34 {
                chr_len,
                candidates,
            })
        }
        (71, 0) => Some(NesBoardAmbiguity::LegacyMapper71 {
            candidates: [NesBoardChoice::Bf9093, NesBoardChoice::Bf9097],
        }),
        _ => None,
    }
}

/// Console metadata badge displayed beside `"NES / Famicom"` library entries
/// (ADR-0029 §1.3).
#[must_use]
pub const fn console_badge(cart: &ResolvedCartridge<'_>) -> &'static str {
    match (cart.effective_timing.value, cart.console.value) {
        (Timing::Dendy, _) => "Dendy",
        (Timing::Pal, Console::Nes) => "PAL NES",
        (_, Console::Nes) => "NES-001",
        (_, Console::Nes101) => "NES-101",
        (_, Console::Famicom) => "Famicom",
        (_, Console::AvFamicom) => "AV Famicom",
    }
}

/// Timing / region metadata badge displayed on `"NES / Famicom"` library entries.
#[must_use]
pub const fn region_badge(cart: &ResolvedCartridge<'_>) -> &'static str {
    match cart.timing.value {
        Timing::Ntsc => "NTSC",
        Timing::Pal => "PAL",
        Timing::Dendy => "Dendy",
        Timing::MultiRegion => "Multi-region",
    }
}

/// Human-readable container label for Famicom Disk System images.
#[must_use]
pub const fn fds_container_label(kind: DiskKind) -> &'static str {
    match kind {
        DiskKind::FwNesHeadered => "fwNES (.fds)",
        DiskKind::FwNesHeaderless => "fwNES headerless (.fds)",
        DiskKind::Qd => "Quick Disk (.qd)",
    }
}

/// Ordered side labels for an FDS disk image (`Side A`, `Side B`, or
/// `Disk 1 · Side A`, `Disk 1 · Side B`, `Disk 2 · Side A`, ... for multi-disk sets).
#[must_use]
pub fn fds_side_labels(side_count: usize) -> Vec<String> {
    if side_count <= 2 {
        return (0..side_count)
            .map(|index| {
                let letter = if index == 0 { 'A' } else { 'B' };
                format!("Side {letter}")
            })
            .collect();
    }
    (0..side_count)
        .map(|index| {
            let disk = index / 2 + 1;
            let letter = if index % 2 == 0 { 'A' } else { 'B' };
            format!("Disk {disk} · Side {letter}")
        })
        .collect()
}

/// Short human-readable mapper label for status bar and library details.
#[must_use]
#[allow(clippy::too_many_lines, reason = "one table names every board")]
pub const fn mapper_label(mapper: u16, submapper: u8) -> &'static str {
    match (mapper, submapper) {
        (0, _) => "NROM",
        (1, 5) => "MMC1 (SEROM)",
        (1, _) => "MMC1 / SxROM",
        (2, _) => "UxROM",
        (3, _) => "CNROM",
        (4, 1) => "MMC6",
        (4, 3) => "MC-ACC",
        (4, 4) => "MMC3A / NEC",
        (4, 5) => "MMC3 + T9552",
        (249, _) => "MMC3 + T9552 (249)",
        (4, _) => "MMC3",
        (5, _) => "Nintendo MMC5",
        (7, _) => "AxROM",
        (9, _) => "MMC2",
        (10, _) => "MMC4",
        (11, _) => "Color Dreams",
        (19, 2) => "Namco 163 (no expansion sound)",
        (19, _) => "Namco 163",
        (21 | 22 | 23 | 25, _) => "Konami VRC2/VRC4",
        (24 | 26, _) => "Konami VRC6",
        (34, 1) => "NINA-001",
        (34, 2) => "BNROM",
        (34, _) => "BNROM / NINA-001",
        (66, _) => "GxROM",
        (69, _) => "Sunsoft FME-7",
        (71, 1) => "BF9097",
        (71, _) => "BF9093",
        (85, _) => "Konami VRC7",
        (155, _) => "MMC1A / SxROM",
        (206, 1) => "Namcot 3407/3417/3451",
        (206, _) => "DxROM",
        (16, 4) => "Bandai FCG",
        (157, _) => "Bandai Datach Joint ROM System",
        (16 | 153 | 159, _) => "Bandai LZ93D50",
        (18, _) => "Jaleco SS 88006",
        (28, _) => "Action 53",
        (32, 1) => "Irem G-101A",
        (32, _) => "Irem G-101",
        (33, _) => "Taito TC0190",
        (48, _) => "Taito TC0690",
        (64, _) => "Tengen RAMBO-1",
        (105, _) => "NES-EVENT",
        (555, _) => "NES-EVENT2",
        (65, _) => "Irem H3001",
        (68, _) => "Sunsoft-4",
        (67, _) => "Sunsoft-3",
        (70 | 152, _) => "Bandai 74x161/161/32",
        (75, _) => "Konami VRC1",
        (73, _) => "Konami VRC3",
        (78, 3) => "Irem IF-12",
        (78, _) => "Jaleco JF-16",
        (79, _) => "AVE NINA-03/06",
        (80, _) => "Taito X1-005",
        (552, _) => "Taito X1-017",
        (87, _) => "Jaleco JF-05/10",
        (88, _) => "Namco 3433/3443",
        (93, _) => "Sunsoft-2",
        (94, _) => "HVC-UN1ROM",
        (113, _) => "HES multicart",
        (77, _) => "74x161/161/21/138",
        (118, _) => "TxSROM",
        (119, _) => "TQROM",
        (140, _) => "Jaleco JF-11/14",
        (72, _) => "Jaleco JF-17",
        (86, _) => "Jaleco JF-13",
        (92, _) => "Jaleco JF-17 variant",
        (148, _) => "Tengen 800008 / Sachen SA-008-A",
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
        (89, _) => "Sunsoft-2 (Sunsoft-3 board)",
        (90, _) => "J.Y. Company ASIC (90)",
        (97, _) => "Irem TAM-S1",
        (209, _) => "J.Y. Company ASIC (209)",
        (211, _) => "J.Y. Company ASIC (211)",
        (185, _) => "CNROM (CHR-ROM disable)",
        (154, _) => "Namco 3453",
        (37, _) => "Nintendo MMC3 multicart (37)",
        (47, _) => "Nintendo NES-QJ",
        (76, _) => "Namcot 3446",
        (95, _) => "Namcot 3425",
        (162, _) => "Waixing FS304",
        (165, _) => "Waixing MMC3 latch",
        (167, _) => "Subor (167)",
        (163, _) => "Nanjing FC-001",
        (164, _) => "Dongda PEC-9588 / Yancheng cy2000-3",
        (168, _) => "RacerMate Challenge II",
        (178, 1) => "Waixing FS305 / NJ0430 (IR sensor)",
        (178, 2) => "Waixing FS305 / NJ0430 (LPC speech)",
        (178, _) => "Waixing FS305 / NJ0430",
        (208, 1) => "JJ-01 MMC3 (208.1)",
        (208, _) => "Gouder Street Fighter IV",
        (513, _) => "Sachen SA-9602B",
        (515, _) => "Family Noraebang",
        (558, _) => "Yancheng YC-03-09",
        (551, _) => "Jncota FS305 variant (551)",
        (177, _) => "Hengge BNROM with WRAM banks",
        (227, _) => "Address-latch multicart (227)",
        (240, _) => "GNROM with WRAM (240)",
        (241, _) => "BNROM with WRAM (241)",
        (242, _) => "Address-latch multicart (242)",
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
        _ => "NES Board",
    }
}

/// Error reading or validating an external `.pal` palette file.
#[derive(Debug)]
pub enum NesPalFileError {
    Io(io::Error),
    Invalid(NesPalError),
}

impl fmt::Display for NesPalFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => fmt::Display::fmt(error, f),
            Self::Invalid(error) => fmt::Display::fmt(error, f),
        }
    }
}

impl std::error::Error for NesPalFileError {}

/// Load and validate a 192-byte or 1,536-byte external `.pal` file from disk.
///
/// # Errors
/// Returns I/O errors or [`NesPalError::InvalidLength`] for invalid lengths.
pub fn load_pal_file(path: &Path) -> Result<(Vec<u8>, NesCustomPalette), NesPalFileError> {
    let file = File::open(path).map_err(NesPalFileError::Io)?;
    let limit = u64::try_from(PAL_EXPANDED_BYTES)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    let mut bytes = Vec::with_capacity(PAL_EXPANDED_BYTES);
    file.take(limit)
        .read_to_end(&mut bytes)
        .map_err(NesPalFileError::Io)?;
    let palette = NesCustomPalette::from_pal_bytes(&bytes).map_err(NesPalFileError::Invalid)?;
    Ok((bytes, palette))
}

/// Runtime launch parameters for constructing a [`NesSession`] from staged bytes.
#[derive(Clone, Debug)]
pub struct NesLaunch<'a> {
    pub board_choice: NesBoardChoice,
    pub region: NesRegionChoice,
    pub console: NesConsoleChoice,
    pub power_on_ram: NesPowerOnRamChoice,
    pub power_on_ram_seed: u64,
    pub expansion_routing: Option<ExpansionAudioRouting>,
    pub nrom_prg_ram: NromPrgRamPolicy,
    pub palette_mode: NesPaletteMode,
    pub custom_palette: Option<NesCustomPalette>,
    pub crop: NesCropPreset,
    pub filter: NtscFilter,
    pub aspect: NesAspectMode,
    pub stereo: Nes3dView,
    pub run_ahead: Option<NonZeroU8>,
    pub port_devices: [u32; 2],
    pub initial_battery: Option<&'a [u8]>,
    /// Firmware bytes for the verified FDS BIOS slot.
    pub fds_bios: Option<&'a [u8]>,
    /// Expected SHA-256 for explicitly selected owner firmware.
    pub fds_bios_sha256: Option<[u8; 32]>,
    /// Base-bound disk delta from the FDS save file.
    pub fds_delta: Option<&'a [u8]>,
    pub fds_write_protected: bool,
    /// Reserve the DA-15 port for Family BASIC even without a NES 2.0 device hint.
    pub family_basic: bool,
    /// Optional initial waveform for the Family BASIC recorder.
    pub initial_tape: Option<&'a NesTapeImage>,
    pub patch_digests: &'a [[u8; 32]],
    pub machine_altering_options: Vec<String>,
    pub claim: Option<IntegrityClaim>,
    pub instance: NonZeroU64,
    /// When `true`, legacy iNES 1.0 Mapper 34/71 without an explicit choice
    /// return [`NesLaunchError::AmbiguousBoard`] instead of falling back.
    pub require_ambiguity_resolution: bool,
}

impl Default for NesLaunch<'_> {
    fn default() -> Self {
        Self {
            board_choice: NesBoardChoice::Auto,
            region: NesRegionChoice::Auto,
            console: NesConsoleChoice::Auto,
            power_on_ram: NesPowerOnRamChoice::AllZero,
            power_on_ram_seed: 0x544f_5045_4d55_0001,
            expansion_routing: None,
            nrom_prg_ram: NromPrgRamPolicy::HeaderOnly,
            palette_mode: NesPaletteMode::Auto,
            custom_palette: None,
            crop: NesCropPreset::Ntsc8,
            filter: NtscFilter::Off,
            aspect: NesAspectMode::NativePar,
            stereo: Nes3dView::Off,
            run_ahead: None,
            port_devices: [NES_JOYPAD, NES_JOYPAD],
            initial_battery: None,
            fds_bios: None,
            fds_bios_sha256: None,
            fds_delta: None,
            fds_write_protected: false,
            family_basic: false,
            initial_tape: None,
            patch_digests: &[],
            machine_altering_options: Vec::new(),
            claim: None,
            instance: NonZeroU64::MIN,
            require_ambiguity_resolution: true,
        }
    }
}

/// Combined staged-loader, ambiguity, integrity, and boot error for NES launches.
#[derive(Debug)]
pub enum NesLaunchError {
    Load(LoadError),
    OtherMedia(top_content::nes::container::OtherMedia),
    AmbiguousBoard(NesBoardAmbiguity),
    IncompatibleConsoleTiming,
    Integrity(DebugError),
    Boot(NesBootError),
    Fds(FdsLoadError),
}

impl fmt::Display for NesLaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Load(error) => fmt::Display::fmt(error, f),
            Self::OtherMedia(media) => write!(
                f,
                "This NES media ({media:?}) is not a supported cartridge image in this build."
            ),
            Self::AmbiguousBoard(amb) => write!(f, "Ambiguous NES board: {}", amb.reason()),
            Self::IncompatibleConsoleTiming => f.write_str(
                "The chosen NES console model and timing region cannot be paired on stock hardware.",
            ),
            Self::Integrity(error) => write!(f, "NES integrity gate refused launch: {error:?}"),
            Self::Boot(error) => fmt::Display::fmt(error, f),
            Self::Fds(error) => fmt::Display::fmt(error, f),
        }
    }
}

impl std::error::Error for NesLaunchError {}

/// Build explicit [`HardwareFields`] from [`NesLaunch`] selections.
#[must_use]
pub fn explicit_hardware_fields(launch: &NesLaunch<'_>) -> HardwareFields {
    let mut fields = HardwareFields::default();
    launch.board_choice.apply(&mut fields);
    if let Some(timing) = launch.region.to_timing() {
        fields.timing = Some(timing);
    }
    if let Some(profile) = launch.console.profile() {
        fields.console = Some(match profile {
            NesConsoleProfile::Nes001 | NesConsoleProfile::PalNes => Console::Nes,
            NesConsoleProfile::Nes101 => Console::Nes101,
            NesConsoleProfile::FamicomRf | NesConsoleProfile::Dendy => Console::Famicom,
            NesConsoleProfile::AvFamicom => Console::AvFamicom,
        });
        if fields.timing.is_none() {
            fields.timing = match profile {
                NesConsoleProfile::PalNes => Some(Timing::Pal),
                NesConsoleProfile::Dendy => Some(Timing::Dendy),
                _ => None,
            };
        }
    }
    fields
}

/// Resolve stock/override [`NesConsoleProfile`] from a resolved cartridge and
/// launch preferences.
#[must_use]
pub const fn resolve_console_profile(
    cart: &ResolvedCartridge<'_>,
    region: NesRegionChoice,
    console: NesConsoleChoice,
) -> Option<NesConsoleProfile> {
    if let Some(explicit) = console.profile() {
        return match region {
            NesRegionChoice::Auto => Some(explicit),
            NesRegionChoice::Pal => Some(NesConsoleProfile::PalNes),
            NesRegionChoice::Dendy => Some(NesConsoleProfile::Dendy),
            NesRegionChoice::Ntsc => Some(match explicit {
                NesConsoleProfile::PalNes | NesConsoleProfile::Dendy => NesConsoleProfile::Nes001,
                ntsc => ntsc,
            }),
        };
    }
    if let Some(profile) = content_nes::core_profile(cart) {
        return Some(profile);
    }
    match cart.effective_timing.value {
        Timing::Pal => Some(NesConsoleProfile::PalNes),
        Timing::Dendy => Some(NesConsoleProfile::Dendy),
        Timing::Ntsc | Timing::MultiRegion => Some(NesConsoleProfile::Nes001),
    }
}

/// Runtime-layer ADR-0005 integrity gate check on [`NesLaunch`] parameters
/// before constructing a core machine (ADR-0029 §9).
///
/// # Errors
/// Refuses non-stock NES options (`expansion_routing`, `nrom_prg_ram`,
/// conflicting board overrides, `run_ahead`, `machine_altering_options`)
/// whenever a claim is requested.
pub fn check_runtime_integrity(
    config: NesConfig,
    conflicting_board_override: bool,
    launch: &NesLaunch<'_>,
) -> Result<(), DebugError> {
    if launch.claim.is_none() {
        return Ok(());
    }
    if config.expansion_routing != config.profile.default_expansion_routing() {
        return Err(DebugError::IntegrityOption(
            "Non-stock NES expansion-audio routing mod is refused under Hardcore, Ranked, and Verify.",
        ));
    }
    if config.nrom_prg_ram != NromPrgRamPolicy::HeaderOnly {
        return Err(DebugError::IntegrityOption(
            "Non-stock NROM PRG-RAM override is refused under Hardcore, Ranked, and Verify.",
        ));
    }
    if conflicting_board_override {
        return Err(DebugError::IntegrityOption(
            "Conflicting NES board override is refused under Hardcore, Ranked, and Verify.",
        ));
    }
    if !launch.machine_altering_options.is_empty() {
        return Err(DebugError::IntegrityOption(
            "Non-stock NES machine-altering options are refused under Hardcore, Ranked, and Verify.",
        ));
    }
    if launch.run_ahead.is_some() {
        return Err(DebugError::IntegrityOption(
            "NES run-ahead is refused under Hardcore, Ranked, and Verify.",
        ));
    }
    Ok(())
}

/// Parse non-stock NES option flags from a config option lookup into
/// `(Option<ExpansionAudioRouting>, Vec<String>)`.
#[must_use]
pub fn collect_non_stock_options<'a>(
    mut get: impl FnMut(&str) -> Option<&'a str>,
) -> (Option<ExpansionAudioRouting>, Vec<String>) {
    let expansion_routing = match get(NES_EXPANSION_AUDIO_MOD_KEY) {
        Some("nes001-mod") => Some(ExpansionAudioRouting::Nes001ExpAudioMod),
        Some("adapter-passthrough") => Some(ExpansionAudioRouting::AdapterPassthrough),
        _ => None,
    };
    let mut machine_altering = Vec::new();
    if get(NES_SPRITE_LIMIT_KEY) == Some("on") {
        machine_altering.push(NES_SPRITE_LIMIT_KEY.to_owned());
    }
    (expansion_routing, machine_altering)
}

/// Resolve raw NES/Famicom bytes through the shared staged loader and construct
/// a [`NesSession`], enforcing typed ambiguity detection and the ADR-0005
/// integrity gate at both runtime and session boundaries.
///
/// # Errors
/// Returns typed loader, ambiguity, integrity, or boot refusals.
pub fn build_nes_session_from_bytes(
    bytes: &[u8],
    launch: &NesLaunch<'_>,
) -> Result<NesSession, NesLaunchError> {
    let explicit = explicit_hardware_fields(launch);
    let resolution = content_nes::resolve(bytes, &explicit).map_err(NesLaunchError::Load)?;
    let cart = match resolution.media {
        Load::Cartridge(cart) => cart,
        Load::Other(OtherMedia::Disk { .. }) => return build_fds_session(bytes, launch),
        Load::Other(other) => return Err(NesLaunchError::OtherMedia(other)),
    };
    if launch.require_ambiguity_resolution
        && let Some(ambiguity) = detect_ambiguity(&cart, launch.board_choice)
    {
        return Err(NesLaunchError::AmbiguousBoard(ambiguity));
    }
    let profile = resolve_console_profile(&cart, launch.region, launch.console)
        .ok_or(NesLaunchError::IncompatibleConsoleTiming)?;
    let config = launch_config(profile, launch);
    let conflicting_board_override =
        !matches!(launch.board_choice, NesBoardChoice::Auto) && conflicting_board(&cart);

    check_runtime_integrity(config, conflicting_board_override, launch)
        .map_err(NesLaunchError::Integrity)?;

    NesSession::boot_resolved(
        config,
        &cart,
        Box::from(bytes),
        explicit,
        NesBootMedia {
            patch_digests: launch.patch_digests,
            battery_ram: launch.initial_battery,
            tape: launch.initial_tape,
        },
        boot_options(launch, conflicting_board_override),
        launch.claim,
        launch.instance,
    )
    .map_err(NesLaunchError::Boot)
}

/// Whether the file says another board than the one that was chosen.
pub(crate) const fn conflicting_board(cart: &ResolvedCartridge<'_>) -> bool {
    let board = &cart.board;
    board.mapper.conflicting_hints
        || board.submapper.conflicting_hints
        || board.bus_conflicts.conflicting_hints
}

fn launch_config(profile: NesConsoleProfile, launch: &NesLaunch<'_>) -> NesConfig {
    let mut config = NesConfig::new(profile);
    config.ram_pattern = launch.power_on_ram.to_pattern(launch.power_on_ram_seed);
    config.nrom_prg_ram = launch.nrom_prg_ram;
    config.family_basic = launch.family_basic || launch.initial_tape.is_some();
    if let Some(routing) = launch.expansion_routing {
        config.expansion_routing = routing;
    }
    config
}

fn boot_options(launch: &NesLaunch<'_>, conflicting_board_override: bool) -> NesBootOptions {
    NesBootOptions {
        palette_mode: launch.palette_mode,
        custom_palette: launch.custom_palette.clone(),
        crop: launch.crop,
        filter: launch.filter,
        aspect: launch.aspect,
        stereo: launch.stereo,
        region_choice: launch.region,
        console_choice: launch.console,
        power_on_ram_seed: launch.power_on_ram_seed,
        run_ahead: launch.run_ahead,
        port_devices: launch.port_devices,
        conflicting_board_override,
        machine_altering_options: launch.machine_altering_options.clone(),
    }
}

fn build_fds_session(bytes: &[u8], launch: &NesLaunch<'_>) -> Result<NesSession, NesLaunchError> {
    let board = if let Some(expected) = launch.fds_bios_sha256 {
        FdsBoard::mount_verified(
            launch.fds_bios,
            expected,
            bytes,
            launch.fds_delta,
            launch.fds_write_protected,
        )
    } else {
        FdsBoard::mount(
            launch.fds_bios,
            bytes,
            launch.fds_delta,
            launch.fds_write_protected,
        )
    }
    .map_err(NesLaunchError::Fds)?;
    let console = launch
        .console
        .profile()
        .unwrap_or(NesConsoleProfile::FamicomRf);
    // The Famicom default uses NTSC. An explicit timing override changes the
    // CPU clock while the drive retains its 150-M2 byte period (S-NES-FDS §3).
    let profile = match launch.region {
        NesRegionChoice::Pal => NesConsoleProfile::PalNes,
        NesRegionChoice::Dendy => NesConsoleProfile::Dendy,
        NesRegionChoice::Ntsc
            if matches!(
                console,
                NesConsoleProfile::PalNes | NesConsoleProfile::Dendy
            ) =>
        {
            NesConsoleProfile::FamicomRf
        }
        NesRegionChoice::Auto | NesRegionChoice::Ntsc => console,
    };
    let config = launch_config(profile, launch);
    check_runtime_integrity(config, false, launch).map_err(NesLaunchError::Integrity)?;
    let system = top_core::System::nes_power_on_board_media(
        config,
        NesBoard::Fds(board),
        NesBootMedia {
            patch_digests: launch.patch_digests,
            battery_ram: launch.initial_battery,
            tape: launch.initial_tape,
        },
        launch.instance,
    )
    .map_err(|error| NesLaunchError::Boot(NesBootError::PowerOn(error)))?;
    let mut session = NesSession::from_system_with_options(system, boot_options(launch, false));
    if let Some(depth) = launch.run_ahead {
        session.set_run_ahead(depth.get()).map_err(|_| {
            NesLaunchError::Integrity(DebugError::IntegrityOption("FDS run-ahead was refused."))
        })?;
    }
    if let Some(claim) = launch.claim {
        session
            .enter_integrity_claim(claim)
            .map_err(NesLaunchError::Integrity)?;
    }
    Ok(session)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Command, CommandError, Event, MonotonicClock, NullAudioDevice, Runtime, RuntimeOptions,
    };
    use top_host_api::{HostEvent, HostEventKind};
    use top_session::{NES_NTSC_FILTER_KEY, NES_OVERSCAN_CROP_KEY, NES_RUN_AHEAD_KEY};

    fn ines_rom(mapper: u8, prg_banks: u8, chr_banks: u8, nes2: bool, timing_byte: u8) -> Vec<u8> {
        let mut rom =
            vec![0xeau8; 16 + usize::from(prg_banks) * 16_384 + usize::from(chr_banks) * 8_192];
        rom[..16].fill(0);
        rom[..4].copy_from_slice(b"NES\x1a");
        rom[4] = prg_banks;
        rom[5] = chr_banks;
        rom[6] = (mapper & 0x0f) << 4;
        rom[7] = (mapper & 0xf0) | if nes2 { 0x08 } else { 0x00 };
        if nes2 {
            rom[12] = timing_byte;
        }
        // Reset vector at top of last PRG bank -> $C000 JMP $C000.
        let prg_len = usize::from(prg_banks) * 16_384;
        rom[16] = 0x4c;
        rom[17] = 0x00;
        rom[18] = 0xc0;
        rom[16 + prg_len - 4] = 0x00;
        rom[16 + prg_len - 3] = 0xc0;
        rom
    }

    fn send_and_wait(
        runtime: &Runtime,
        tag: u64,
        cmd: Command,
    ) -> Result<crate::Reply, CommandError> {
        runtime.send(tag, cmd).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            for event in runtime.events().try_iter() {
                if let Event::Command { tag: got, result } = event
                    && got == tag
                {
                    return result;
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "runtime command {tag} timed out"
            );
            std::thread::yield_now();
        }
    }

    #[test]
    fn staged_loader_handles_boards_badges_and_typed_ambiguity() {
        // NROM (0), MMC1 (1), MMC3 (4) open directly without ambiguity prompts.
        for (mapper, prg, chr) in [(0, 1, 1), (1, 2, 1), (4, 2, 1)] {
            let rom = ines_rom(mapper, prg, chr, true, 0);
            let session = build_nes_session_from_bytes(&rom, &NesLaunch::default()).unwrap();
            assert_eq!(
                session.system().nes_config().profile,
                NesConsoleProfile::Nes001
            );
        }

        // Badge mapping covers NTSC NES-001, PAL NES, Famicom, and Dendy.
        let pal = ines_rom(0, 1, 1, true, 1);
        let Load::Cartridge(pal_cart) = content_nes::resolve(&pal, &HardwareFields::default())
            .unwrap()
            .media
        else {
            panic!("expected cartridge");
        };
        assert_eq!(console_badge(&pal_cart), "PAL NES");
        assert_eq!(region_badge(&pal_cart), "PAL");

        let dendy = ines_rom(0, 1, 1, true, 3);
        let Load::Cartridge(dendy_cart) = content_nes::resolve(&dendy, &HardwareFields::default())
            .unwrap()
            .media
        else {
            panic!("expected cartridge");
        };
        assert_eq!(console_badge(&dendy_cart), "Dendy");
        assert_eq!(region_badge(&dendy_cart), "Dendy");

        // Legacy iNES 1.0 Mapper 34 triggers typed LegacyMapper34 ambiguity, resolved explicitly.
        let m34 = ines_rom(34, 2, 0, false, 0);
        let err = build_nes_session_from_bytes(&m34, &NesLaunch::default())
            .err()
            .expect("legacy iNES 1.0 mapper 34 must report typed ambiguity");
        assert!(matches!(
            err,
            NesLaunchError::AmbiguousBoard(NesBoardAmbiguity::LegacyMapper34 {
                candidates: [NesBoardChoice::Bnrom, NesBoardChoice::Nina001],
                ..
            })
        ));
        let resolved = build_nes_session_from_bytes(
            &m34,
            &NesLaunch {
                board_choice: NesBoardChoice::Bnrom,
                ..NesLaunch::default()
            },
        );
        assert!(resolved.is_ok());

        // Legacy iNES 1.0 Mapper 71 triggers typed LegacyMapper71 ambiguity, resolved explicitly.
        let m71 = ines_rom(71, 2, 0, false, 0);
        assert!(matches!(
            build_nes_session_from_bytes(&m71, &NesLaunch::default()),
            Err(NesLaunchError::AmbiguousBoard(
                NesBoardAmbiguity::LegacyMapper71 { .. }
            ))
        ));
        assert!(
            build_nes_session_from_bytes(
                &m71,
                &NesLaunch {
                    board_choice: NesBoardChoice::Bf9097,
                    ..NesLaunch::default()
                },
            )
            .is_ok()
        );

        // External .pal file loader accepts 192 B and 1,536 B files and refuses invalid lengths.
        let dir = tempfile::tempdir().unwrap();
        let p192 = dir.path().join("custom192.pal");
        let p1536 = dir.path().join("custom1536.pal");
        let pbad = dir.path().join("bad.pal");
        std::fs::write(&p192, [0x40u8; 192]).unwrap();
        std::fs::write(&p1536, [0x80u8; 1536]).unwrap();
        std::fs::write(&pbad, [0x00u8; 64]).unwrap();
        assert_eq!(load_pal_file(&p192).unwrap().0.len(), 192);
        assert_eq!(load_pal_file(&p1536).unwrap().0.len(), 1536);
        assert!(matches!(
            load_pal_file(&pbad),
            Err(NesPalFileError::Invalid(NesPalError::InvalidLength {
                actual: 64
            }))
        ));
    }

    #[test]
    fn runtime_launch_refuses_non_stock_nes_options_under_all_claims() {
        let rom = ines_rom(0, 1, 1, true, 0);

        for claim in [
            IntegrityClaim::Hardcore,
            IntegrityClaim::Ranked,
            IntegrityClaim::Verify,
        ] {
            let launch = NesLaunch {
                expansion_routing: Some(ExpansionAudioRouting::Nes001ExpAudioMod),
                claim: Some(claim),
                ..NesLaunch::default()
            };
            assert!(matches!(
                build_nes_session_from_bytes(&rom, &launch),
                Err(NesLaunchError::Integrity(DebugError::IntegrityOption(_)))
            ));

            let hack_launch = NesLaunch {
                machine_altering_options: vec![NES_SPRITE_LIMIT_KEY.into()],
                claim: Some(claim),
                ..NesLaunch::default()
            };
            assert!(matches!(
                build_nes_session_from_bytes(&rom, &hack_launch),
                Err(NesLaunchError::Integrity(DebugError::IntegrityOption(_)))
            ));
        }

        // Runtime::send(SetIntegrityMode(true)) refuses a non-stock NES session.
        let (rt_mod, _frames) = Runtime::spawn_with(
            MonotonicClock::default(),
            None,
            RuntimeOptions {
                audio_device: Box::new(NullAudioDevice::default()),
                ..RuntimeOptions::default()
            },
            move |_| {
                build_nes_session_from_bytes(
                    &rom,
                    &NesLaunch {
                        expansion_routing: Some(ExpansionAudioRouting::Nes001ExpAudioMod),
                        ..NesLaunch::default()
                    },
                )
                .map_err(|err| io::Error::other(err.to_string()))
            },
        )
        .unwrap();
        assert!(matches!(
            send_and_wait(&rt_mod, 1, Command::SetIntegrityMode(true)),
            Err(CommandError::Debug(DebugError::IntegrityOption(_)))
        ));
        rt_mod.shutdown().unwrap();
    }

    #[test]
    fn runtime_driver_enforces_adr0005_integrity_gate_live() {
        let rom = ines_rom(0, 1, 1, true, 0);
        let (rt, _frames) = Runtime::spawn_with(
            MonotonicClock::default(),
            None,
            RuntimeOptions {
                audio_device: Box::new(NullAudioDevice::default()),
                ..RuntimeOptions::default()
            },
            move |_| {
                build_nes_session_from_bytes(&rom, &NesLaunch::default())
                    .map_err(|err| io::Error::other(err.to_string()))
            },
        )
        .unwrap();
        assert!(send_and_wait(&rt, 1, Command::SetIntegrityMode(true)).is_ok());
        for (tag, key, value) in [
            (2, NES_EXPANSION_AUDIO_MOD_KEY, "nes001-mod"),
            (3, NES_SPRITE_LIMIT_KEY, "on"),
            (5, NES_RUN_AHEAD_KEY, "1"),
        ] {
            let ev = HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: key.into(),
                    value: value.into(),
                },
            };
            assert!(
                matches!(
                    send_and_wait(&rt, tag, Command::Input(ev)),
                    Err(CommandError::Input(top_host_api::EventError::Refused))
                ),
                "runtime must refuse {key}={value} under integrity mode"
            );
        }
        // Final presentation options remain admitted through the runtime driver.
        for (tag, key, value) in [
            (6, NES_OVERSCAN_CROP_KEY, "off"),
            (7, NES_NTSC_FILTER_KEY, "composite"),
        ] {
            let ev = HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: key.into(),
                    value: value.into(),
                },
            };
            assert!(send_and_wait(&rt, tag, Command::Input(ev)).is_ok());
        }
        rt.shutdown().unwrap();
    }
}

#[cfg(test)]
pub(crate) mod fds_tests;
