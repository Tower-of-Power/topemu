// SPDX-License-Identifier: MPL-2.0
//! Atomiswave ROM cartridge PCB profiles and G1 DMA endpoint model.
//!
//! # Cartridge PCB coverage (`README.md` §4, `plan.md` §5 M3b)
//!
//! | PCB | Part / CPLD | Population | Addressing |
//! |---|---|---|---|
//! | Type 1 | `AM3AGB-04` (`XC9536`) | 8 MiB program flash (`IC18`) + up to 8 × 16 MiB mask ROMs (`IC10..IC17`) | Program at `0x0000_0000`; optional upper-half reflection or `IC10` at `0x0080_0000`; `IC11..IC17` at `0x0100_0000..0x0700_0000` (128 MiB) |
//! | Type 2 | `AM3ALW-02` (`XCR3128XL`) | `FMEM1`/`FMEM2` 8 MiB flash in 16 MiB mirrored slots + 4 × 128 MiB banks of 3 × 32 MiB mask slots (`0x0200_0000`, `0x0400_0000`, `0x0600_0000`) | Bank bits `1..=0` latched by writing `+0x80` when `prog_addr == 0x007F_FFFF`; up to 320 MiB populated (`ngbc`) |
//! | Type 3 | Sega `171-8355A` (`XC9536`) | Up to 8 × 16 MiB `MirrorFlash` parts (`U3, U1, U4, U2, U15, U17, U14, U16`) | Consecutive 16 MiB slots from `0x0000_0000` (128 MiB) + presentation rotation metadata (`blokpong`) |
//! | Dev | `SYSTEMX 3MODE Rev.B` (`XC9536XL` + Spartan-II) | 16 × 8 MiB flash slots (`IC12..=IC27`) | Consecutive 8 MiB slots from `0x0000_0000` (128 MiB; replacement prototype layouts such as `rumblefp`) |
//!
//! # Register map (`0x005F_7000` base, low 16 bits of 32-bit slots)
//!
//! ```text
//! +0x00 / +0x04  W    Program word address low / high (2 bytes per unit)
//! +0x0C          W    Directory record index (64-byte stride from data_base)
//! +0x10          W    File-origin record index (reads LE u32 at record +8)
//! +0x14 / +0x18  W    File word displacement low / high (re-selects stream)
//! +0x80          R/W  PIO word at prog_addr * 2 (stationary latch); Type 2
//!                     write at prog_addr == 0x007F_FFFF latches bank 0..=3
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Sparse sockets and explicit erase byte.** Only populated sockets are
//!    allocated; unpopulated holes, absent banks, and reads past `size` return
//!    the recipe's explicit `erased` byte (`0x00` for `dolphin`, `0xFF` for
//!    `ngbc`). `is_populated` distinguishes a populated byte equal to `erased`
//!    from a true unpopulated hole (`choice`, U-5911).
//! 2. **Mirrored flash slots without byte duplication.** `place_socket_mirrored`
//!    models Type 2 8 MiB `FMEM1`/`FMEM2` chips mirrored across 16 MiB slots
//!    and Type 1 optional upper-half reflection without doubling backing memory
//!    (`single-source`, U-5911).
//! 3. **Bank boundary and fixed program space.** Data and file streams mask
//!    local byte offsets to 27 bits (`LOCAL_DATA_MASK`, 128 MiB) within the
//!    selected bank, while program PIO and program DMA ignore the bank latch
//!    (`single-source`, U-5911).
//! 4. **PIO vs. protected G1 DMA separation.** PIO reads (`read_pio`) and
//!    protected G1 DMA commits (`commit_dma_unit_protected`) are separate
//!    transactions. Protected DMA stages and transforms every 16-bit word
//!    through [`crate::protection::ProtectionDevice`] before mutating output or
//!    advancing cursors (`README.md` §4, `plan.md` §5 M2). The board logic also
//!    reads the file origin at record `+8` when a program writes `+0x10`,
//!    `+0x14` or `+0x18`. On a protected board that longword passes through the
//!    same transform as the DMA words ([`Cartridge::write_reg_protected`],
//!    `single-source` \[3] `awboard.cpp:350–377`).
//! 5. **Presentation rotation metadata.** Vertical cabinets (such as Type 3
//!    `blokpong`) store [`DisplayRotation`] on [`CartridgeImage`] as pure
//!    presentation metadata; ROM/DMA addressing is never altered (`README.md`
//!    §6, `plan.md` §4).
//!
//! # Known unknowns
//!
//! - `U-5910` — G1 transfer visibility and cycle-register timing.
//! - `U-5911` — Bank and socket boundary behaviour across PCB populations.
//! - `U-5912` — Cartridge write capability and flash overlays.
//!
//! # References
//!
//! - \[1] `docs/research/atomiswave/README.md:148–256`.
//! - \[2] `docs/research/atomiswave/plan.md:274–302`.
//! - \[3] MAME `src/mame/sega/dc_atomiswave.cpp:97–320,1008–1096,1539`,
//!   `src/mame/sega/awboard.cpp:10–157,284–397`.
//! - \[4] Flycast `core/hw/naomi/awcartridge.cpp:16–93,170–232,410–487`.

use crate::{
    io::CORE_PERIOD,
    protection::{ProtectionDevice, ProtectionError},
};
use alloc::{boxed::Box, vec::Vec};
use top_state::{Pod, StateError};

/// Maximum cartridge address space (320 MiB, matching Type 2 `ngbc` layout).
pub const MAX_CART_BYTES: usize = 320 * 1024 * 1024;
/// Standard 128 MiB single-bank cartridge address space (Type 1, Type 3, Dev).
pub const SINGLE_BANK_CART_BYTES: usize = 128 * 1024 * 1024;
/// Number of 128 MiB banks selectable on Type 2 cartridges (`0..=3`).
pub const BANK_COUNT: u8 = 4;
/// Stride between Type 2 data banks (128 MiB).
pub const BANK_STRIDE: u32 = 0x0800_0000;
/// 27-bit local data/file offset mask within a 128 MiB bank (`README.md` §4).
pub const LOCAL_DATA_MASK: u32 = BANK_STRIDE - 1;
/// Program word index whose `+0x80` write latches Type 2 bank bits `1..=0`.
pub const TYPE2_BANK_SELECT_WORD: u32 = 0x007F_FFFF;

/// Type 1 (`AM3AGB-04`) program flash capacity (`IC18`, 8 MiB).
pub const TYPE1_PROGRAM_BYTES: u32 = 0x0080_0000;
/// Type 1 (`AM3AGB-04`) optional upper-half mask socket base (`IC10`, 8 MiB).
pub const TYPE1_IC10_BASE: u32 = 0x0080_0000;
/// Default Type 1 data-area base (`IC11` at 16 MiB).
pub const TYPE1_DATA_BASE: u32 = 0x0100_0000;
/// Type 1 (`AM3AGB-04`) mask ROM socket stride (`16 MiB`).
pub const TYPE1_SLOT_BYTES: u32 = 0x0100_0000;
/// Maximum number of mask ROM sockets on Type 1 (`IC10..=IC17`).
pub const TYPE1_MAX_MASK_SOCKETS: u8 = 8;
/// Silkscreen mask ROM labels on Type 1 (`AM3AGB-04`).
pub const TYPE1_MASK_SOCKET_LABELS: [&str; 8] = [
    "IC10", "IC11", "IC12", "IC13", "IC14", "IC15", "IC16", "IC17",
];

/// Type 2 (`AM3ALW-02`) flash chip size (`FMEM1`/`FMEM2`, 8 MiB).
pub const TYPE2_FLASH_CHIP_BYTES: u32 = 0x0080_0000;
/// Type 2 (`AM3ALW-02`) mirrored flash slot span (`16 MiB`).
pub const TYPE2_FLASH_SLOT_BYTES: u32 = 0x0100_0000;
/// Type 2 (`AM3ALW-02`) primary program flash slot base (`FMEM1`).
pub const TYPE2_FMEM1_BASE: u32 = 0x0000_0000;
/// Type 2 (`AM3ALW-02`) secondary flash slot base (`FMEM2`).
pub const TYPE2_FMEM2_BASE: u32 = 0x0100_0000;
/// Default Type 2 data-area base (slot 0 at 32 MiB within each 128 MiB bank).
pub const TYPE2_DATA_BASE: u32 = 0x0200_0000;
/// Type 2 (`AM3ALW-02`) mask ROM slot size (`32 MiB`).
pub const TYPE2_SLOT_BYTES: u32 = 0x0200_0000;
/// Number of 32 MiB data slots per 128 MiB Type 2 bank.
pub const TYPE2_SLOTS_PER_BANK: u8 = 3;
/// Intra-bank byte bases of the three 32 MiB data slots on Type 2 (`AM3ALW-02`).
pub const TYPE2_DATA_SLOT_OFFSETS: [u32; 3] = [0x0200_0000, 0x0400_0000, 0x0600_0000];
/// Maximum number of 32 MiB mask ROM sockets across 4 banks on Type 2.
pub const TYPE2_MAX_MASK_SOCKETS: u8 = 12;

/// Default Type 3 (`171-8355A`) data-area base (`U1` at 16 MiB).
pub const TYPE3_DATA_BASE: u32 = 0x0100_0000;
/// Type 3 (`171-8355A`) `MirrorFlash` slot size (`16 MiB`).
pub const TYPE3_SLOT_BYTES: u32 = 0x0100_0000;
/// Maximum number of `MirrorFlash` sockets on Type 3 (`171-8355A`).
pub const TYPE3_MAX_SOCKETS: u8 = 8;
/// Physical socket population order for Type 3 (`171-8355A`, `README.md` §4).
pub const TYPE3_SOCKET_ORDER: [&str; 8] = ["U3", "U1", "U4", "U2", "U15", "U17", "U14", "U16"];

/// Default Development (`SYSTEMX 3MODE Rev.B`) data-area base (`IC13` at 8 MiB).
pub const DEV_DATA_BASE: u32 = 0x0080_0000;
/// Development (`SYSTEMX 3MODE Rev.B`) flash slot size (`8 MiB`).
pub const DEV_SLOT_BYTES: u32 = 0x0080_0000;
/// Maximum number of 8 MiB flash slots on Development (`IC12..=IC27`).
pub const DEV_MAX_SOCKETS: u8 = 16;
/// Silkscreen flash socket labels on `SYSTEMX 3MODE Rev.B` (`README.md` §4).
pub const DEV_SOCKET_LABELS: [&str; 16] = [
    "IC12", "IC13", "IC14", "IC15", "IC16", "IC17", "IC18", "IC19", "IC20", "IC21", "IC22", "IC23",
    "IC24", "IC25", "IC26", "IC27",
];
/// Directory record stride in bytes.
pub const RECORD_BYTES: u32 = 64;
/// Byte offset of the LE `u32` file-data byte origin inside a directory record.
pub const RECORD_ORIGIN_OFFSET: u32 = 8;
/// Standard aligned Holly G1 DMA unit size in bytes.
pub const G1_UNIT_BYTES: usize = 32;
/// Provisional G1 byte transfer period (27 SH-4 core clocks/byte, Flycast
/// comparison point; U-5910).
pub const G1_TICKS_PER_BYTE: u64 = 27 * CORE_PERIOD;
/// Provisional G1 transfer period for a full 32-byte unit (`864` core clocks).
pub const G1_TICKS_PER_UNIT: u64 = G1_UNIT_BYTES as u64 * G1_TICKS_PER_BYTE;

/// Register offsets relative to `0x005F_7000` (low 16 bits of 32-bit slots).
pub const REG_PROG_LO: u16 = 0x00;
pub const REG_PROG_HI: u16 = 0x04;
pub const REG_RECORD: u16 = 0x0C;
pub const REG_FILE_RECORD: u16 = 0x10;
pub const REG_FILE_LO: u16 = 0x14;
pub const REG_FILE_HI: u16 = 0x18;
pub const REG_PIO_DATA: u16 = 0x80;

/// Cartridge PCB family (`README.md` §4).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum CartridgeBoard {
    Unpopulated = 0,
    /// `AM3AGB-04`: 8 MiB program flash + up to eight 16 MiB mask parts.
    Type1 = 1,
    /// `AM3ALW-02`: 4 × 128 MiB data banks switched via `+0x80` at word `0x007F_FFFF`.
    Type2 = 2,
    /// Sega `171-8355A`: up to eight 16 MiB `MirrorFlash` parts.
    Type3 = 3,
    /// `SYSTEMX 3MODE Rev.B`: sixteen 8 MiB flash slots.
    Development = 4,
}

/// Presentation-only cabinet monitor rotation metadata (`README.md` §6, `plan.md` §4).
///
/// Rotation affects host presentation only and never alters cartridge or DMA
/// addressing (e.g., Type 3 `blokpong`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum DisplayRotation {
    #[default]
    Rot0 = 0,
    Rot90 = 1,
    Rot180 = 2,
    Rot270 = 3,
}

impl DisplayRotation {
    /// Clockwise rotation angle in degrees (`0`, `90`, `180`, or `270`).
    #[must_use]
    pub const fn degrees(self) -> u16 {
        match self {
            Self::Rot0 => 0,
            Self::Rot90 => 90,
            Self::Rot180 => 180,
            Self::Rot270 => 270,
        }
    }

    /// Whether the cabinet monitor is mounted vertically (`90°` or `270°`).
    #[must_use]
    pub const fn is_vertical(self) -> bool {
        matches!(self, Self::Rot90 | Self::Rot270)
    }
}

/// Static hardware geometry profile of an Atomiswave cartridge PCB (`README.md` §4).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CartridgePcbProfile {
    pub board: CartridgeBoard,
    pub pcb_id: &'static str,
    pub cpld: &'static str,
    pub max_bytes: usize,
    pub default_data_base: u32,
    pub bank_count: u8,
    pub program_slot_bytes: u32,
    pub data_slot_bytes: u32,
    pub max_data_sockets: u8,
    pub supports_bank_select: bool,
    pub supports_flash_mirror: bool,
}

impl CartridgeBoard {
    /// Return the static PCB hardware profile for this cartridge board family.
    #[must_use]
    pub const fn profile(self) -> CartridgePcbProfile {
        match self {
            Self::Unpopulated => CartridgePcbProfile {
                board: Self::Unpopulated,
                pcb_id: "unpopulated",
                cpld: "",
                max_bytes: 0,
                default_data_base: 0,
                bank_count: 0,
                program_slot_bytes: 0,
                data_slot_bytes: 0,
                max_data_sockets: 0,
                supports_bank_select: false,
                supports_flash_mirror: false,
            },
            Self::Type1 => CartridgePcbProfile {
                board: Self::Type1,
                pcb_id: "AM3AGB-04",
                cpld: "XC9536",
                max_bytes: SINGLE_BANK_CART_BYTES,
                default_data_base: TYPE1_DATA_BASE,
                bank_count: 1,
                program_slot_bytes: TYPE1_PROGRAM_BYTES,
                data_slot_bytes: TYPE1_SLOT_BYTES,
                max_data_sockets: TYPE1_MAX_MASK_SOCKETS,
                supports_bank_select: false,
                supports_flash_mirror: true,
            },
            Self::Type2 => CartridgePcbProfile {
                board: Self::Type2,
                pcb_id: "AM3ALW-02",
                cpld: "XCR3128XL",
                max_bytes: MAX_CART_BYTES,
                default_data_base: TYPE2_DATA_BASE,
                bank_count: BANK_COUNT,
                program_slot_bytes: TYPE2_FLASH_CHIP_BYTES,
                data_slot_bytes: TYPE2_SLOT_BYTES,
                max_data_sockets: TYPE2_MAX_MASK_SOCKETS,
                supports_bank_select: true,
                supports_flash_mirror: true,
            },
            Self::Type3 => CartridgePcbProfile {
                board: Self::Type3,
                pcb_id: "171-8355A",
                cpld: "XC9536",
                max_bytes: SINGLE_BANK_CART_BYTES,
                default_data_base: TYPE3_DATA_BASE,
                bank_count: 1,
                program_slot_bytes: TYPE3_SLOT_BYTES,
                data_slot_bytes: TYPE3_SLOT_BYTES,
                max_data_sockets: TYPE3_MAX_SOCKETS,
                supports_bank_select: false,
                supports_flash_mirror: false,
            },
            Self::Development => CartridgePcbProfile {
                board: Self::Development,
                pcb_id: "SYSTEMX 3MODE Rev.B",
                cpld: "XC9536XL + Spartan-II",
                max_bytes: SINGLE_BANK_CART_BYTES,
                default_data_base: DEV_DATA_BASE,
                bank_count: 1,
                program_slot_bytes: DEV_SLOT_BYTES,
                data_slot_bytes: DEV_SLOT_BYTES,
                max_data_sockets: DEV_MAX_SOCKETS,
                supports_bank_select: false,
                supports_flash_mirror: false,
            },
        }
    }
}

/// Active cartridge stream selected by the latest offset register write.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum StreamSource {
    /// Program space at `prog_addr * 2` (fixed socket; bank never applied).
    Program = 0,
    /// Directory record space at `data_base + record_index * 64` (banked).
    Record = 1,
    /// File space at `data_base + record_origin + file_word_offset * 2` (banked).
    File = 2,
}

/// Errors building a sparse cartridge image.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CartError {
    /// Declared cartridge size or data base exceeds `MAX_CART_BYTES`.
    ExceedsMaxSize,
    /// Socket slice is empty or extends past the cartridge size.
    SocketOutOfBounds,
    /// Two socket slices overlap in cartridge byte space.
    OverlappingSocket,
    /// PCB-specific helper was called on a different [`CartridgeBoard`].
    WrongBoard,
    /// Socket or bank index is out of range for the PCB profile.
    InvalidSlot,
    /// Mirrored slot span must be a non-zero multiple of the backing slice length.
    InvalidMirrorSpan,
}

/// Errors returned when committing a protected G1 DMA unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum G1ProtectedError {
    /// Underlying G1 DMA timing, buffer, or `GDAPRO` failure.
    Dma(G1Error),
    /// Protection device board mismatch or transform failure.
    Protection(ProtectionError),
}

/// Direction of a Holly G1 DMA request (`GDDIR`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum G1Direction {
    /// Host RAM to cartridge (reverse transfer, not a cartridge read).
    ToCart = 0,
    /// Cartridge to host RAM (`GDDIR = 1`).
    FromCart = 1,
}

/// Errors returned by the G1 DMA endpoint.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum G1Error {
    None = 0,
    /// Reverse direction (`ToCart`) was refused rather than treated as a read.
    ReverseDirection = 1,
    /// Destination address falls outside the `GDAPRO` allowed interval.
    ProtectionViolation = 2,
    /// A new DMA was requested while a transfer is still busy.
    AlreadyBusy = 3,
    /// Commit was attempted while idle or before the unit deadline.
    NotReady = 4,
    /// Caller supplied an output slice shorter than the ready unit.
    BufferTooSmall = 5,
    /// Deadline arithmetic overflowed `u64`.
    TickOverflow = 6,
}

/// Parameters captured when `GDST` starts a G1 DMA transfer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct G1DmaRequest {
    /// Starting main-memory destination (`GDSTAR`).
    pub dest: u32,
    /// Requested transfer length in bytes (`GDLEN`).
    pub length: u32,
    /// Transfer direction (`GDDIR`).
    pub direction: G1Direction,
    /// Optional inclusive-start, exclusive-end `GDAPRO` destination window.
    pub allowed_range: Option<(u32, u32)>,
}

/// Side-effect-free readiness poll of the G1 DMA endpoint.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum G1Poll {
    Idle,
    Pending {
        next_deadline: u64,
    },
    Ready {
        dest: u32,
        len: usize,
        is_final: bool,
    },
    Completed,
    Error(G1Error),
}

/// Result of committing one G1 DMA unit into host memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct G1Commit {
    pub dest: u32,
    pub len: usize,
    pub completed: bool,
}

/// Observational view of the first 256-byte cartridge header (`README.md` §4).
/// Never used to bypass firmware boot or checksum verification.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CartridgeHeader {
    pub board_id: [u8; 16],
    pub vendor: [u8; 32],
    pub title: [u8; 32],
    pub year: [u8; 4],
    pub month: [u8; 2],
    pub day: [u8; 2],
    pub game_entry: u32,
    pub test_entry: u32,
}

impl CartridgeHeader {
    /// Parse the observational header at byte offset 0 of a cartridge image.
    #[must_use]
    pub fn parse(image: &CartridgeImage) -> Option<Self> {
        if (image.size() as usize) < 0x100 {
            return None;
        }
        let mut raw = [0u8; 0x70];
        image.read_slice(0, &mut raw);
        let mut board_id = [0u8; 16];
        board_id.copy_from_slice(&raw[0x00..0x10]);
        let mut vendor = [0u8; 32];
        vendor.copy_from_slice(&raw[0x10..0x30]);
        let mut title = [0u8; 32];
        title.copy_from_slice(&raw[0x30..0x50]);
        let mut year = [0u8; 4];
        year.copy_from_slice(&raw[0x50..0x54]);
        let mut month = [0u8; 2];
        month.copy_from_slice(&raw[0x54..0x56]);
        let mut day = [0u8; 2];
        day.copy_from_slice(&raw[0x56..0x58]);
        let game_entry = u32::from_le_bytes([raw[0x64], raw[0x65], raw[0x66], raw[0x67]]);
        let test_entry = u32::from_le_bytes([raw[0x6C], raw[0x6D], raw[0x6E], raw[0x6F]]);
        Some(Self {
            board_id,
            vendor,
            title,
            year,
            month,
            day,
            game_entry,
            test_entry,
        })
    }
}

fn check_device_board<D: ProtectionDevice>(
    image: &CartridgeImage,
    device: &D,
) -> Result<(), ProtectionError> {
    if device.board() == image.board {
        Ok(())
    } else {
        Err(ProtectionError::BoardMismatch {
            expected: image.board,
            actual: device.board(),
        })
    }
}

/// The longword at physical address `addr`, read through `device`.
fn read_origin_protected<D: ProtectionDevice>(
    image: &CartridgeImage,
    addr: u64,
    device: &D,
) -> Result<u32, ProtectionError> {
    check_device_board(image, device)?;
    let word = |at: u64| device.transform_dma_word(at, image.read_u16_le(at));
    Ok(u32::from(word(addr)?) | (u32::from(word(addr + 2)?) << 16))
}

struct SocketSlice {
    base: u32,
    span: u32,
    bytes: Box<[u8]>,
}

impl SocketSlice {
    const fn end(&self) -> u64 {
        (self.base as u64) + (self.span as u64)
    }
}

/// Immutable sparse ROM image backing up to 320 MiB with an explicit erase byte.
///
/// Only populated sockets are allocated; gaps and out-of-range reads yield
/// `erased`. This image lives outside [`CartridgeState`] so rewind snapshots
/// never copy ROM bytes (`plan.md` §3.1).
pub struct CartridgeImage {
    board: CartridgeBoard,
    size: u32,
    data_base: u32,
    erased: u8,
    rotation: DisplayRotation,
    sockets: Vec<SocketSlice>,
}

impl CartridgeImage {
    /// Construct an empty sparse cartridge backing with the given capacity and
    /// unpopulated erase byte.
    ///
    /// # Errors
    /// Returns [`CartError::ExceedsMaxSize`] if `size` or `data_base` exceeds
    /// [`MAX_CART_BYTES`].
    pub fn new(
        board: CartridgeBoard,
        size: usize,
        data_base: u32,
        erased: u8,
    ) -> Result<Self, CartError> {
        if size > MAX_CART_BYTES || (data_base as usize) > MAX_CART_BYTES {
            return Err(CartError::ExceedsMaxSize);
        }
        let size = u32::try_from(size).map_err(|_| CartError::ExceedsMaxSize)?;
        Ok(Self {
            board,
            size,
            data_base,
            erased,
            rotation: DisplayRotation::Rot0,
            sockets: Vec::new(),
        })
    }

    /// Construct an empty Type 1 (`AM3AGB-04`, 128 MiB) sparse cartridge image.
    ///
    /// # Errors
    /// Infallible for valid constants; returns [`CartError`] for API uniformity.
    pub fn for_type1(erased: u8) -> Result<Self, CartError> {
        Self::new(
            CartridgeBoard::Type1,
            SINGLE_BANK_CART_BYTES,
            TYPE1_DATA_BASE,
            erased,
        )
    }

    /// Construct an empty Type 2 (`AM3ALW-02`, 320 MiB banked) sparse cartridge
    /// image.
    ///
    /// # Errors
    /// Infallible for valid constants; returns [`CartError`] for API uniformity.
    pub fn for_type2(erased: u8) -> Result<Self, CartError> {
        Self::new(
            CartridgeBoard::Type2,
            MAX_CART_BYTES,
            TYPE2_DATA_BASE,
            erased,
        )
    }

    /// Construct an empty Type 3 (`171-8355A`, 128 MiB `MirrorFlash`) sparse
    /// cartridge image carrying presentation rotation metadata.
    ///
    /// # Errors
    /// Infallible for valid constants; returns [`CartError`] for API uniformity.
    pub fn for_type3(erased: u8, rotation: DisplayRotation) -> Result<Self, CartError> {
        let mut img = Self::new(
            CartridgeBoard::Type3,
            SINGLE_BANK_CART_BYTES,
            TYPE3_DATA_BASE,
            erased,
        )?;
        img.rotation = rotation;
        Ok(img)
    }

    /// Construct an empty Development (`SYSTEMX 3MODE Rev.B`, 128 MiB, 16 × 8 MiB
    /// flash slots) sparse cartridge image.
    ///
    /// # Errors
    /// Returns [`CartError::ExceedsMaxSize`] if `data_base` exceeds 128 MiB.
    pub fn for_development(erased: u8, data_base: u32) -> Result<Self, CartError> {
        if (data_base as usize) > SINGLE_BANK_CART_BYTES {
            return Err(CartError::ExceedsMaxSize);
        }
        Self::new(
            CartridgeBoard::Development,
            SINGLE_BANK_CART_BYTES,
            data_base,
            erased,
        )
    }

    /// Construct an unpopulated cartridge slot returning `erased` everywhere.
    #[must_use]
    pub const fn unpopulated(erased: u8) -> Self {
        Self {
            board: CartridgeBoard::Unpopulated,
            size: 0,
            data_base: 0,
            erased,
            rotation: DisplayRotation::Rot0,
            sockets: Vec::new(),
        }
    }

    /// Place a non-overlapping populated socket at `base`.
    ///
    /// # Errors
    /// Rejects empty, out-of-bounds, or overlapping socket slices.
    pub fn place_socket(&mut self, base: u32, bytes: Box<[u8]>) -> Result<(), CartError> {
        let span = u32::try_from(bytes.len()).map_err(|_| CartError::SocketOutOfBounds)?;
        self.place_socket_mirrored(base, span, bytes)
    }

    /// Place a non-overlapping socket at `base` spanning `span` bytes by
    /// repeating `bytes` (`span` must be a non-zero multiple of `bytes.len()`).
    ///
    /// Used to model 8 MiB flash chips mirrored across 16 MiB slots (`AM3ALW-02`
    /// `FMEM1`/`FMEM2`, or `AM3AGB-04` optional upper-half reflection) without
    /// duplicating backing memory.
    ///
    /// # Errors
    /// Rejects empty slices, invalid mirror spans, out-of-bounds spans, or
    /// overlapping sockets.
    pub fn place_socket_mirrored(
        &mut self,
        base: u32,
        span: u32,
        bytes: Box<[u8]>,
    ) -> Result<(), CartError> {
        let len = bytes.len();
        if len == 0 {
            return Err(CartError::SocketOutOfBounds);
        }
        let span_usize = span as usize;
        if span_usize < len || span_usize % len != 0 {
            return Err(CartError::InvalidMirrorSpan);
        }
        let end = u64::from(base)
            .checked_add(u64::from(span))
            .ok_or(CartError::SocketOutOfBounds)?;
        if end > u64::from(self.size) {
            return Err(CartError::SocketOutOfBounds);
        }
        let pos = self.sockets.partition_point(|s| s.base < base);
        if pos > 0 && self.sockets[pos - 1].end() > u64::from(base) {
            return Err(CartError::OverlappingSocket);
        }
        if pos < self.sockets.len() && end > u64::from(self.sockets[pos].base) {
            return Err(CartError::OverlappingSocket);
        }
        self.sockets.insert(pos, SocketSlice { base, span, bytes });
        Ok(())
    }

    /// Populate Type 1 (`AM3AGB-04`) program flash (`IC18`) at `0x0000_0000`.
    ///
    /// When `mirror_upper_half` is `true`, `bytes` is mirrored across the full
    /// first 16 MiB (`0x0000_0000..0x0100_0000`) as long as `TYPE1_SLOT_BYTES`
    /// is a multiple of `bytes.len()`; otherwise it occupies `0..bytes.len()`,
    /// leaving `0x0080_0000` free for `IC10` or erased fill (`U-5911`).
    ///
    /// # Errors
    /// Rejects non-Type 1 images, oversized payloads (`> 8 MiB`), invalid mirror
    /// spans, or overlaps.
    pub fn place_type1_program(
        &mut self,
        bytes: Box<[u8]>,
        mirror_upper_half: bool,
    ) -> Result<(), CartError> {
        if self.board != CartridgeBoard::Type1 {
            return Err(CartError::WrongBoard);
        }
        if bytes.len() > TYPE1_PROGRAM_BYTES as usize {
            return Err(CartError::SocketOutOfBounds);
        }
        if mirror_upper_half {
            self.place_socket_mirrored(0, TYPE1_SLOT_BYTES, bytes)
        } else {
            self.place_socket(0, bytes)
        }
    }

    /// Populate Type 1 (`AM3AGB-04`) mask ROM slot `slot` (`0` = `IC10` at
    /// `0x0080_0000` up to 8 MiB; `1..=7` = `IC11..=IC17` at `slot * 16 MiB`
    /// up to 16 MiB each).
    ///
    /// # Errors
    /// Rejects non-Type 1 images, invalid slots (`>= 8`), oversized payloads,
    /// or overlaps.
    pub fn place_type1_mask_slot(&mut self, slot: u8, bytes: Box<[u8]>) -> Result<(), CartError> {
        if self.board != CartridgeBoard::Type1 {
            return Err(CartError::WrongBoard);
        }
        let (base, max_len) = match slot {
            0 => (TYPE1_IC10_BASE, TYPE1_PROGRAM_BYTES as usize),
            1..=7 => (
                u32::from(slot) * TYPE1_SLOT_BYTES,
                TYPE1_SLOT_BYTES as usize,
            ),
            _ => return Err(CartError::InvalidSlot),
        };
        if bytes.len() > max_len {
            return Err(CartError::SocketOutOfBounds);
        }
        self.place_socket(base, bytes)
    }

    /// Compute the physical byte base of Type 2 (`AM3ALW-02`) data mask slot
    /// `(bank, slot)` (`bank` in `0..4`, `slot` in `0..3`), or `None` if out of
    /// range.
    #[must_use]
    pub const fn type2_data_slot_base(bank: u8, slot: u8) -> Option<u64> {
        if bank >= BANK_COUNT || slot >= TYPE2_SLOTS_PER_BANK {
            return None;
        }
        Some((bank as u64) * (BANK_STRIDE as u64) + (TYPE2_DATA_SLOT_OFFSETS[slot as usize] as u64))
    }

    /// Populate Type 2 (`AM3ALW-02`) `FMEM1` flash socket at `0x0000_0000`.
    /// When `mirror_16mib` is `true`, mirrors across the full 16 MiB slot.
    ///
    /// # Errors
    /// Rejects non-Type 2 images, payloads `> 8 MiB`, invalid mirror spans, or
    /// overlaps.
    pub fn place_type2_fmem1(
        &mut self,
        bytes: Box<[u8]>,
        mirror_16mib: bool,
    ) -> Result<(), CartError> {
        if self.board != CartridgeBoard::Type2 {
            return Err(CartError::WrongBoard);
        }
        if bytes.len() > TYPE2_FLASH_CHIP_BYTES as usize {
            return Err(CartError::SocketOutOfBounds);
        }
        if mirror_16mib {
            self.place_socket_mirrored(TYPE2_FMEM1_BASE, TYPE2_FLASH_SLOT_BYTES, bytes)
        } else {
            self.place_socket(TYPE2_FMEM1_BASE, bytes)
        }
    }

    /// Populate Type 2 (`AM3ALW-02`) optional `FMEM2` flash socket at
    /// `0x0100_0000`. When `mirror_16mib` is `true`, mirrors across the full
    /// 16 MiB slot (`0x0100_0000..0x0200_0000`).
    ///
    /// # Errors
    /// Rejects non-Type 2 images, payloads `> 8 MiB`, invalid mirror spans, or
    /// overlaps.
    pub fn place_type2_fmem2(
        &mut self,
        bytes: Box<[u8]>,
        mirror_16mib: bool,
    ) -> Result<(), CartError> {
        if self.board != CartridgeBoard::Type2 {
            return Err(CartError::WrongBoard);
        }
        if bytes.len() > TYPE2_FLASH_CHIP_BYTES as usize {
            return Err(CartError::SocketOutOfBounds);
        }
        if mirror_16mib {
            self.place_socket_mirrored(TYPE2_FMEM2_BASE, TYPE2_FLASH_SLOT_BYTES, bytes)
        } else {
            self.place_socket(TYPE2_FMEM2_BASE, bytes)
        }
    }

    /// Populate Type 2 (`AM3ALW-02`) 32 MiB data mask slot `(bank, slot)`.
    ///
    /// # Errors
    /// Rejects non-Type 2 images, invalid `bank`/`slot`, payloads `> 32 MiB`,
    /// addresses beyond `self.size` (e.g., bank 2 slot 1/2 or bank 3 past
    /// 320 MiB), or overlaps.
    pub fn place_type2_data_slot(
        &mut self,
        bank: u8,
        slot: u8,
        bytes: Box<[u8]>,
    ) -> Result<(), CartError> {
        if self.board != CartridgeBoard::Type2 {
            return Err(CartError::WrongBoard);
        }
        let Some(base_u64) = Self::type2_data_slot_base(bank, slot) else {
            return Err(CartError::InvalidSlot);
        };
        if bytes.len() > TYPE2_SLOT_BYTES as usize {
            return Err(CartError::SocketOutOfBounds);
        }
        let base = u32::try_from(base_u64).map_err(|_| CartError::SocketOutOfBounds)?;
        self.place_socket(base, bytes)
    }

    /// Byte base of Type 3 (`171-8355A`) `MirrorFlash` slot `0..8`
    /// (`U3, U1, U4, U2, U15, U17, U14, U16`).
    #[must_use]
    pub const fn type3_slot_base(slot: u8) -> Option<u32> {
        if slot >= TYPE3_MAX_SOCKETS {
            return None;
        }
        Some((slot as u32) * TYPE3_SLOT_BYTES)
    }

    /// Silkscreen socket label for Type 3 (`171-8355A`) slot `0..8`.
    #[must_use]
    pub const fn type3_socket_label(slot: u8) -> Option<&'static str> {
        if slot >= TYPE3_MAX_SOCKETS {
            return None;
        }
        Some(TYPE3_SOCKET_ORDER[slot as usize])
    }

    /// Populate Type 3 (`171-8355A`) 16 MiB `MirrorFlash` slot `0..8`.
    ///
    /// # Errors
    /// Rejects non-Type 3 images, invalid slots (`>= 8`), payloads `> 16 MiB`,
    /// or overlaps.
    pub fn place_type3_slot(&mut self, slot: u8, bytes: Box<[u8]>) -> Result<(), CartError> {
        if self.board != CartridgeBoard::Type3 {
            return Err(CartError::WrongBoard);
        }
        let Some(base) = Self::type3_slot_base(slot) else {
            return Err(CartError::InvalidSlot);
        };
        if bytes.len() > TYPE3_SLOT_BYTES as usize {
            return Err(CartError::SocketOutOfBounds);
        }
        self.place_socket(base, bytes)
    }

    /// Byte base of Development (`SYSTEMX 3MODE Rev.B`) flash slot `0..16`
    /// (`IC12..=IC27`).
    #[must_use]
    pub const fn dev_slot_base(slot: u8) -> Option<u32> {
        if slot >= DEV_MAX_SOCKETS {
            return None;
        }
        Some((slot as u32) * DEV_SLOT_BYTES)
    }

    /// Silkscreen socket label for Development (`SYSTEMX 3MODE Rev.B`) slot
    /// `0..16`.
    #[must_use]
    pub const fn dev_socket_label(slot: u8) -> Option<&'static str> {
        if slot >= DEV_MAX_SOCKETS {
            return None;
        }
        Some(DEV_SOCKET_LABELS[slot as usize])
    }

    /// Populate Development (`SYSTEMX 3MODE Rev.B`) 8 MiB flash slot `0..16`.
    ///
    /// # Errors
    /// Rejects non-Development images, invalid slots (`>= 16`), payloads
    /// `> 8 MiB`, or overlaps.
    pub fn place_dev_slot(&mut self, slot: u8, bytes: Box<[u8]>) -> Result<(), CartError> {
        if self.board != CartridgeBoard::Development {
            return Err(CartError::WrongBoard);
        }
        let Some(base) = Self::dev_slot_base(slot) else {
            return Err(CartError::InvalidSlot);
        };
        if bytes.len() > DEV_SLOT_BYTES as usize {
            return Err(CartError::SocketOutOfBounds);
        }
        self.place_socket(base, bytes)
    }

    #[must_use]
    pub const fn board(&self) -> CartridgeBoard {
        self.board
    }

    #[must_use]
    pub const fn pcb_profile(&self) -> CartridgePcbProfile {
        self.board.profile()
    }

    #[must_use]
    pub const fn rotation(&self) -> DisplayRotation {
        self.rotation
    }

    pub const fn set_rotation(&mut self, rotation: DisplayRotation) {
        self.rotation = rotation;
    }

    #[must_use]
    pub const fn with_rotation(mut self, rotation: DisplayRotation) -> Self {
        self.rotation = rotation;
        self
    }

    #[must_use]
    pub const fn size(&self) -> u32 {
        self.size
    }

    #[must_use]
    pub const fn data_base(&self) -> u32 {
        self.data_base
    }

    #[must_use]
    pub const fn erased(&self) -> u8 {
        self.erased
    }

    /// Number of populated socket slices stored in the sparse backing.
    #[must_use]
    pub fn socket_count(&self) -> usize {
        self.sockets.len()
    }

    /// Whether physical cartridge offset `addr` falls inside a populated socket
    /// (distinguishing real media bytes equal to `erased` from unpopulated holes
    /// or absent banks).
    #[must_use]
    pub fn is_populated(&self, addr: u64) -> bool {
        if addr >= u64::from(self.size) {
            return false;
        }
        let pos = self.sockets.partition_point(|s| u64::from(s.base) <= addr);
        pos > 0 && addr < self.sockets[pos - 1].end()
    }

    /// Physical `(base, end_exclusive)` range of the lowest populated socket.
    #[must_use]
    pub fn first_populated_range(&self) -> Option<(u32, u64)> {
        self.sockets.first().map(|s| (s.base, s.end()))
    }

    /// Physical `(base, end_exclusive)` range of the highest populated socket.
    #[must_use]
    pub fn last_populated_range(&self) -> Option<(u32, u64)> {
        self.sockets.last().map(|s| (s.base, s.end()))
    }

    /// Whether any socket populates the data space (`>= data_base`) of `bank`.
    #[must_use]
    pub fn bank_has_data(&self, bank: u8) -> bool {
        if bank >= BANK_COUNT {
            return false;
        }
        if bank > 0 && self.board != CartridgeBoard::Type2 {
            return false;
        }
        let bank_start = u64::from(bank) * u64::from(BANK_STRIDE);
        let data_start = bank_start + u64::from(self.data_base);
        let bank_end = bank_start + u64::from(BANK_STRIDE);
        self.sockets
            .iter()
            .any(|s| s.end() > data_start && u64::from(s.base) < bank_end)
    }

    /// Read one byte at physical cartridge offset `addr`, returning `erased`
    /// for sparse holes and addresses at or past `size`.
    #[must_use]
    pub fn read_byte(&self, addr: u64) -> u8 {
        if addr >= u64::from(self.size) {
            return self.erased;
        }
        let pos = self.sockets.partition_point(|s| u64::from(s.base) <= addr);
        if pos == 0 {
            return self.erased;
        }
        let slice = &self.sockets[pos - 1];
        if addr < slice.end() {
            let rel = usize::try_from(addr - u64::from(slice.base)).unwrap_or(usize::MAX);
            let off = rel % slice.bytes.len();
            slice.bytes.get(off).copied().unwrap_or(self.erased)
        } else {
            self.erased
        }
    }

    /// Read a little-endian 16-bit word at byte offset `addr`.
    #[must_use]
    pub fn read_u16_le(&self, addr: u64) -> u16 {
        let lo = self.read_byte(addr);
        let hi = self.read_byte(addr.saturating_add(1));
        u16::from_le_bytes([lo, hi])
    }

    /// Read a little-endian 32-bit word at byte offset `addr`.
    #[must_use]
    pub fn read_u32_le(&self, addr: u64) -> u32 {
        let mut buf = [0u8; 4];
        self.read_slice(addr, &mut buf);
        u32::from_le_bytes(buf)
    }

    /// Fill `dst` starting at physical cartridge offset `addr`.
    pub fn read_slice(&self, mut addr: u64, mut dst: &mut [u8]) {
        while !dst.is_empty() {
            if addr >= u64::from(self.size) {
                dst.fill(self.erased);
                return;
            }
            let pos = self.sockets.partition_point(|s| u64::from(s.base) <= addr);
            if pos > 0 {
                let slice = &self.sockets[pos - 1];
                if addr < slice.end() {
                    let rel = usize::try_from(addr - u64::from(slice.base)).unwrap_or(0);
                    let span_avail = (slice.span as usize).saturating_sub(rel);
                    let off = rel % slice.bytes.len();
                    let chunk_avail = slice.bytes.len() - off;
                    let take = span_avail.min(chunk_avail).min(dst.len());
                    dst[..take].copy_from_slice(&slice.bytes[off..off + take]);
                    addr = addr.saturating_add(take as u64);
                    dst = &mut dst[take..];
                    continue;
                }
            }
            let next_base = self
                .sockets
                .get(pos)
                .map_or(u64::from(self.size), |s| u64::from(s.base));
            let gap = next_base.saturating_sub(addr);
            let fill_len = usize::try_from(gap).unwrap_or(dst.len()).min(dst.len());
            dst[..fill_len].fill(self.erased);
            addr = addr.saturating_add(fill_len as u64);
            dst = &mut dst[fill_len..];
        }
    }
}

/// Serializable POD state of the cartridge selectors, bank latch and G1 DMA
/// channel (path 5 in `plan.md` §4).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct CartridgeState {
    #[id(1)]
    pub prog_addr: u32,
    #[id(2)]
    pub record_index: u16,
    #[id(3)]
    pub file_record: u16,
    #[id(4)]
    pub file_word_offset: u32,
    #[id(5)]
    pub file_origin: u32,
    #[id(6)]
    pub bank: u8,
    #[id(7)]
    pub source: StreamSource,
    #[id(8)]
    pub stream_pos: u64,
    #[id(9)]
    pub dma_busy: bool,
    #[id(10)]
    pub dma_completed: bool,
    #[id(11)]
    pub dma_error: G1Error,
    #[id(12)]
    pub dma_dest: u32,
    #[id(13)]
    pub dma_remaining: u32,
    #[id(14)]
    pub dma_transferred: u32,
    #[id(15)]
    pub dma_unit_deadline: u64,
    #[id(16)]
    pub dma_protect_enabled: bool,
    #[id(17)]
    pub dma_protect_start: u32,
    #[id(18)]
    pub dma_protect_end: u32,
    #[id(19)]
    pub ignored_write_count: u32,
}

impl CartridgeState {
    /// Reset state with all selectors, bank, stream cursor and DMA cleared.
    #[must_use]
    pub const fn reset_state() -> Self {
        Self {
            prog_addr: 0,
            record_index: 0,
            file_record: 0,
            file_word_offset: 0,
            file_origin: 0,
            bank: 0,
            source: StreamSource::Program,
            stream_pos: 0,
            dma_busy: false,
            dma_completed: false,
            dma_error: G1Error::None,
            dma_dest: 0,
            dma_remaining: 0,
            dma_transferred: 0,
            dma_unit_deadline: 0,
            dma_protect_enabled: false,
            dma_protect_start: 0,
            dma_protect_end: 0,
            ignored_write_count: 0,
        }
    }

    /// Validate state invariants against the mounted board type before restore.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] when bank, stream bounds or DMA
    /// fields violate hardware invariants.
    pub const fn validate(&self, board: CartridgeBoard) -> Result<(), StateError> {
        if self.bank >= BANK_COUNT {
            return Err(StateError::InvalidScalar);
        }
        if !matches!(board, CartridgeBoard::Type2) && self.bank != 0 {
            return Err(StateError::InvalidScalar);
        }
        if matches!(self.source, StreamSource::Record | StreamSource::File)
            && self.stream_pos > LOCAL_DATA_MASK as u64
        {
            return Err(StateError::InvalidScalar);
        }
        if self.dma_busy {
            if self.dma_remaining == 0 || self.dma_completed {
                return Err(StateError::InvalidScalar);
            }
            if !matches!(self.dma_error, G1Error::None) {
                return Err(StateError::InvalidScalar);
            }
        } else if self.dma_remaining != 0 || self.dma_unit_deadline != 0 {
            return Err(StateError::InvalidScalar);
        }
        if self.dma_protect_enabled && self.dma_protect_start > self.dma_protect_end {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// Atomiswave G1 ROM board endpoint combining immutable sparse ROM backing
/// with mutable selectors and G1 DMA state.
pub struct Cartridge {
    image: CartridgeImage,
    state: CartridgeState,
}

impl Cartridge {
    /// Mount a sparse cartridge image in reset state.
    #[must_use]
    pub const fn new(image: CartridgeImage) -> Self {
        Self {
            image,
            state: CartridgeState::reset_state(),
        }
    }

    /// Reset selectors, bank latch, stream position and DMA state.
    pub const fn reset(&mut self) {
        self.state = CartridgeState::reset_state();
    }

    #[must_use]
    pub const fn image(&self) -> &CartridgeImage {
        &self.image
    }

    #[must_use]
    pub const fn state(&self) -> &CartridgeState {
        &self.state
    }

    /// Capture POD state for `top-state` snapshots.
    #[must_use]
    pub const fn save_state(&self) -> CartridgeState {
        self.state
    }

    /// Validate and restore POD state without altering live state on error.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `state` fails validation.
    pub const fn load_state(&mut self, state: CartridgeState) -> Result<(), StateError> {
        if let Err(err) = state.validate(self.image.board) {
            return Err(err);
        }
        self.state = state;
        Ok(())
    }

    /// Current G1 DMA destination address (`GDSTARD`).
    #[must_use]
    pub const fn gdstard(&self) -> u32 {
        self.state.dma_dest
    }

    /// Cumulative bytes committed by the current/last G1 DMA (`GDLEND`).
    #[must_use]
    pub const fn gdlend(&self) -> u32 {
        self.state.dma_transferred
    }

    #[must_use]
    pub const fn is_dma_busy(&self) -> bool {
        self.state.dma_busy
    }

    #[must_use]
    pub const fn dma_completed(&self) -> bool {
        self.state.dma_completed
    }

    #[must_use]
    pub const fn dma_error(&self) -> G1Error {
        self.state.dma_error
    }

    /// Next scheduled G1 DMA unit deadline, if busy.
    #[must_use]
    pub const fn next_dma_deadline(&self) -> Option<u64> {
        if self.state.dma_busy {
            Some(self.state.dma_unit_deadline)
        } else {
            None
        }
    }

    /// Acknowledge a latched DMA completion or error status.
    pub const fn ack_dma_status(&mut self) {
        if !self.state.dma_busy {
            self.state.dma_completed = false;
            self.state.dma_error = G1Error::None;
        }
    }

    /// Write a 16-bit cartridge port at offset relative to `0x005F_7000`.
    ///
    /// Returns `true` if `offset` maps to a known cartridge register. The file
    /// origin comes from the socket as stored; a board with protection logic
    /// uses [`Self::write_reg_protected`].
    pub fn write_reg(&mut self, offset: u16, value: u16) -> bool {
        self.write_reg_with(offset, value, CartridgeImage::read_u32_le)
    }

    /// [`Self::write_reg`] on a board whose logic is `device`: the file origin
    /// of a directory record passes through the transform (quirk 4).
    ///
    /// An origin the device cannot read latches as zero. The stream it would
    /// have selected is unusable: see [`Self::check_file_origin`].
    pub fn write_reg_protected<D: ProtectionDevice>(
        &mut self,
        offset: u16,
        value: u16,
        device: &D,
    ) -> bool {
        self.write_reg_with(offset, value, |image, addr| {
            read_origin_protected(image, addr, device).unwrap_or(0)
        })
    }

    /// Whether `device` can read the file origin of the selected record.
    ///
    /// # Errors
    /// Returns the refusal of the device, or
    /// [`ProtectionError::BoardMismatch`] when it belongs to another board.
    pub fn check_file_origin<D: ProtectionDevice>(
        &self,
        device: &D,
    ) -> Result<(), ProtectionError> {
        let addr = self.record_origin_addr(self.state.file_record);
        read_origin_protected(&self.image, addr, device).map(|_| ())
    }

    fn write_reg_with(
        &mut self,
        offset: u16,
        value: u16,
        read_origin: impl Fn(&CartridgeImage, u64) -> u32,
    ) -> bool {
        match offset {
            REG_PROG_LO => {
                self.state.prog_addr = (self.state.prog_addr & 0xFFFF_0000) | u32::from(value);
                self.select_program_stream();
                true
            }
            REG_PROG_HI => {
                self.state.prog_addr =
                    (self.state.prog_addr & 0x0000_FFFF) | (u32::from(value) << 16);
                self.select_program_stream();
                true
            }
            REG_RECORD => {
                self.state.record_index = value;
                self.select_record_stream();
                true
            }
            REG_FILE_RECORD => {
                self.state.file_record = value;
                self.state.file_origin = read_origin(&self.image, self.record_origin_addr(value));
                true
            }
            REG_FILE_LO => {
                self.state.file_word_offset =
                    (self.state.file_word_offset & 0xFFFF_0000) | u32::from(value);
                self.select_file_stream(read_origin);
                true
            }
            REG_FILE_HI => {
                self.state.file_word_offset =
                    (self.state.file_word_offset & 0x0000_FFFF) | (u32::from(value) << 16);
                self.select_file_stream(read_origin);
                true
            }
            REG_PIO_DATA => {
                if matches!(self.image.board, CartridgeBoard::Type2)
                    && self.state.prog_addr == TYPE2_BANK_SELECT_WORD
                {
                    self.state.bank = (value & 0x3) as u8;
                } else {
                    // Cartridge flash programming is unverified (U-5912); keep
                    // mounted socket ROM bytes immutable.
                    self.state.ignored_write_count =
                        self.state.ignored_write_count.saturating_add(1);
                }
                true
            }
            _ => false,
        }
    }

    /// Read a 16-bit cartridge port at offset relative to `0x005F_7000`.
    ///
    /// Only `+0x80` (`REG_PIO_DATA`) returns data; the program address latch
    /// remains stationary (`README.md` §4).
    #[must_use]
    pub fn read_reg(&self, offset: u16) -> Option<u16> {
        if offset == REG_PIO_DATA {
            Some(self.read_pio())
        } else {
            None
        }
    }

    /// PIO 16-bit read at the latched program word address (`prog_addr * 2`).
    /// Leaves `prog_addr` stationary and ignores the data bank latch.
    #[must_use]
    pub fn read_pio(&self) -> u16 {
        self.image.read_u16_le(u64::from(self.state.prog_addr) * 2)
    }

    /// Side-effect-free debugger peek of the current PIO word.
    #[must_use]
    pub fn peek_pio(&self) -> u16 {
        self.read_pio()
    }

    /// Side-effect-free debugger peek from the active stream without advancing
    /// `stream_pos` or mutating any register.
    pub fn peek_stream(&self, offset_from_cursor: u32, dst: &mut [u8]) {
        self.read_stream_at(self.state.stream_pos, u64::from(offset_from_cursor), dst);
    }

    /// The next `len` stream bytes (at most one unit) as `device` puts them on
    /// the G1 bus. Bytes past `len` are zero. Nothing advances.
    ///
    /// # Errors
    /// Returns the refusal of the device for any word of the unit, or
    /// [`ProtectionError::BoardMismatch`] when it belongs to another board.
    pub fn peek_unit_protected<D: ProtectionDevice>(
        &self,
        len: usize,
        device: &D,
    ) -> Result<[u8; G1_UNIT_BYTES], ProtectionError> {
        check_device_board(&self.image, device)?;
        let len = len.min(G1_UNIT_BYTES);
        let mut staged = [0u8; G1_UNIT_BYTES];
        let mut idx = 0usize;
        while idx < len {
            let byte_phys = self.resolve_stream_addr(self.state.stream_pos, idx as u64);
            let aligned_phys = byte_phys & !1;
            let raw_word = self.image.read_u16_le(aligned_phys);
            let [lo, hi] = device
                .transform_dma_word(aligned_phys, raw_word)?
                .to_le_bytes();
            if byte_phys & 1 == 0 {
                staged[idx] = lo;
                if idx + 1 < len {
                    staged[idx + 1] = hi;
                    idx += 2;
                } else {
                    idx += 1;
                }
            } else {
                staged[idx] = hi;
                idx += 1;
            }
        }
        Ok(staged)
    }

    /// Physical byte address of the next stream byte, given the active source
    /// and bank latch.
    #[must_use]
    pub const fn current_stream_physical_addr(&self) -> u64 {
        self.resolve_stream_addr(self.state.stream_pos, 0)
    }

    /// Start a G1 DMA transfer on the board timeline (`now` in Arcade ticks).
    ///
    /// Zero-length requests complete immediately without advancing the stream.
    /// Reverse-direction requests (`G1Direction::ToCart`) are rejected cleanly
    /// without touching the cartridge stream (`README.md` §4).
    ///
    /// # Errors
    /// Returns [`G1Error::AlreadyBusy`], [`G1Error::ReverseDirection`],
    /// [`G1Error::ProtectionViolation`] (for an inverted protection window), or
    /// [`G1Error::TickOverflow`].
    pub fn start_dma(&mut self, now: u64, req: G1DmaRequest) -> Result<(), G1Error> {
        if self.state.dma_busy {
            return Err(G1Error::AlreadyBusy);
        }
        if req.direction != G1Direction::FromCart {
            self.state.dma_completed = false;
            self.state.dma_error = G1Error::ReverseDirection;
            return Err(G1Error::ReverseDirection);
        }
        let (protect_enabled, protect_start, protect_end) = match req.allowed_range {
            Some((start, end)) if start <= end => (true, start, end),
            Some(_) => {
                self.state.dma_completed = false;
                self.state.dma_error = G1Error::ProtectionViolation;
                return Err(G1Error::ProtectionViolation);
            }
            None => (false, 0, 0),
        };

        self.state.dma_dest = req.dest;
        self.state.dma_transferred = 0;
        self.state.dma_error = G1Error::None;
        self.state.dma_protect_enabled = protect_enabled;
        self.state.dma_protect_start = protect_start;
        self.state.dma_protect_end = protect_end;

        if req.length == 0 {
            self.state.dma_busy = false;
            self.state.dma_remaining = 0;
            self.state.dma_unit_deadline = 0;
            self.state.dma_completed = true;
            return Ok(());
        }

        let first_unit = req.length.min(Self::unit_bytes_u32());
        let deadline = now
            .checked_add(u64::from(first_unit) * G1_TICKS_PER_BYTE)
            .ok_or(G1Error::TickOverflow)?;

        self.state.dma_busy = true;
        self.state.dma_completed = false;
        self.state.dma_remaining = req.length;
        self.state.dma_unit_deadline = deadline;
        Ok(())
    }

    /// Side-effect-free readiness poll at `now`. Never consumes stream bytes.
    #[must_use]
    pub const fn poll_dma(&self, now: u64) -> G1Poll {
        if !self.state.dma_busy {
            if !matches!(self.state.dma_error, G1Error::None) {
                return G1Poll::Error(self.state.dma_error);
            }
            if self.state.dma_completed {
                return G1Poll::Completed;
            }
            return G1Poll::Idle;
        }
        if now < self.state.dma_unit_deadline {
            return G1Poll::Pending {
                next_deadline: self.state.dma_unit_deadline,
            };
        }
        let unit_len = self.next_unit_len();
        if !self.unit_within_protection(self.state.dma_dest, unit_len) {
            return G1Poll::Error(G1Error::ProtectionViolation);
        }
        G1Poll::Ready {
            dest: self.state.dma_dest,
            len: unit_len as usize,
            is_final: self.state.dma_remaining == unit_len,
        }
    }

    /// Commit one ready G1 DMA unit (up to 32 bytes, or final 1..=31 byte tail)
    /// into `out` and advance stream/host cursors exactly once.
    ///
    /// Protection violations abort the transfer before copying bytes or
    /// advancing `stream_pos`, `GDSTARD`, or `GDLEND` (`plan.md` §4).
    ///
    /// # Errors
    /// Returns [`G1Error::NotReady`], [`G1Error::BufferTooSmall`],
    /// [`G1Error::ProtectionViolation`], or [`G1Error::TickOverflow`].
    pub fn commit_dma_unit(&mut self, now: u64, out: &mut [u8]) -> Result<G1Commit, G1Error> {
        if !self.state.dma_busy || now < self.state.dma_unit_deadline {
            return Err(G1Error::NotReady);
        }
        let unit_len = self.next_unit_len();
        let unit_usize = unit_len as usize;
        if out.len() < unit_usize {
            return Err(G1Error::BufferTooSmall);
        }
        if !self.unit_within_protection(self.state.dma_dest, unit_len) {
            self.state.dma_busy = false;
            self.state.dma_remaining = 0;
            self.state.dma_unit_deadline = 0;
            self.state.dma_completed = false;
            self.state.dma_error = G1Error::ProtectionViolation;
            return Err(G1Error::ProtectionViolation);
        }

        let remaining_after = self.state.dma_remaining - unit_len;
        let next_deadline = if remaining_after == 0 {
            0
        } else {
            let next_len = remaining_after.min(Self::unit_bytes_u32());
            now.checked_add(u64::from(next_len) * G1_TICKS_PER_BYTE)
                .ok_or(G1Error::TickOverflow)?
        };

        let dest = self.state.dma_dest;
        self.read_stream_at(self.state.stream_pos, 0, &mut out[..unit_usize]);
        self.advance_stream(u64::from(unit_len));

        self.state.dma_dest = self.state.dma_dest.wrapping_add(unit_len);
        self.state.dma_transferred = self.state.dma_transferred.saturating_add(unit_len);
        self.state.dma_remaining = remaining_after;

        if remaining_after == 0 {
            self.state.dma_busy = false;
            self.state.dma_completed = true;
            self.state.dma_unit_deadline = 0;
        } else {
            self.state.dma_unit_deadline = next_deadline;
        }

        Ok(G1Commit {
            dest,
            len: unit_usize,
            completed: remaining_after == 0,
        })
    }

    /// Commit one ready G1 DMA unit through an authorized [`ProtectionDevice`].
    ///
    /// Keeps PIO reads (`read_pio`) and immutable socket bytes separate from
    /// protected G1 DMA reads (`README.md` §4). Every 16-bit LE word in the
    /// unit is staged and transformed before `out` or any DMA/stream cursor is
    /// mutated; any protection error fails cleanly without partial mutation.
    ///
    /// # Errors
    /// Returns [`G1ProtectedError::Dma`] on timing, buffer, or `GDAPRO` errors,
    /// or [`G1ProtectedError::Protection`] on board mismatch or transform
    /// refusal.
    pub fn commit_dma_unit_protected<D: ProtectionDevice>(
        &mut self,
        now: u64,
        out: &mut [u8],
        device: &D,
    ) -> Result<G1Commit, G1ProtectedError> {
        check_device_board(&self.image, device).map_err(G1ProtectedError::Protection)?;
        if !self.state.dma_busy || now < self.state.dma_unit_deadline {
            return Err(G1ProtectedError::Dma(G1Error::NotReady));
        }
        let unit_len = self.next_unit_len();
        let unit_usize = unit_len as usize;
        if out.len() < unit_usize {
            return Err(G1ProtectedError::Dma(G1Error::BufferTooSmall));
        }
        if !self.unit_within_protection(self.state.dma_dest, unit_len) {
            self.state.dma_busy = false;
            self.state.dma_remaining = 0;
            self.state.dma_unit_deadline = 0;
            self.state.dma_completed = false;
            self.state.dma_error = G1Error::ProtectionViolation;
            return Err(G1ProtectedError::Dma(G1Error::ProtectionViolation));
        }

        let remaining_after = self.state.dma_remaining - unit_len;
        let next_deadline = if remaining_after == 0 {
            0
        } else {
            let next_len = remaining_after.min(Self::unit_bytes_u32());
            now.checked_add(u64::from(next_len) * G1_TICKS_PER_BYTE)
                .ok_or(G1ProtectedError::Dma(G1Error::TickOverflow))?
        };

        let staged = self
            .peek_unit_protected(unit_usize, device)
            .map_err(G1ProtectedError::Protection)?;

        let dest = self.state.dma_dest;
        out[..unit_usize].copy_from_slice(&staged[..unit_usize]);
        self.advance_stream(u64::from(unit_len));

        self.state.dma_dest = self.state.dma_dest.wrapping_add(unit_len);
        self.state.dma_transferred = self.state.dma_transferred.saturating_add(unit_len);
        self.state.dma_remaining = remaining_after;

        if remaining_after == 0 {
            self.state.dma_busy = false;
            self.state.dma_completed = true;
            self.state.dma_unit_deadline = 0;
        } else {
            self.state.dma_unit_deadline = next_deadline;
        }

        Ok(G1Commit {
            dest,
            len: unit_usize,
            completed: remaining_after == 0,
        })
    }

    /// Cancel an active G1 DMA transfer (`GDEN` cleared while busy).
    /// Already-committed bytes, `GDSTARD`, `GDLEND` and `stream_pos` are kept.
    pub const fn cancel_dma(&mut self) {
        if self.state.dma_busy {
            self.state.dma_busy = false;
            self.state.dma_remaining = 0;
            self.state.dma_unit_deadline = 0;
            self.state.dma_completed = false;
        }
    }

    const fn unit_bytes_u32() -> u32 {
        // G1_UNIT_BYTES is 32, always fits in u32.
        32
    }

    const fn next_unit_len(&self) -> u32 {
        let max_unit = Self::unit_bytes_u32();
        if self.state.dma_remaining < max_unit {
            self.state.dma_remaining
        } else {
            max_unit
        }
    }

    const fn unit_within_protection(&self, dest: u32, len: u32) -> bool {
        if !self.state.dma_protect_enabled {
            return true;
        }
        let Some(end) = dest.checked_add(len) else {
            return false;
        };
        dest >= self.state.dma_protect_start && end <= self.state.dma_protect_end
    }

    const fn select_program_stream(&mut self) {
        self.state.source = StreamSource::Program;
        self.state.stream_pos = (self.state.prog_addr as u64) * 2;
    }

    const fn select_record_stream(&mut self) {
        self.state.source = StreamSource::Record;
        let offset = self
            .image
            .data_base
            .wrapping_add((self.state.record_index as u32).wrapping_mul(RECORD_BYTES));
        self.state.stream_pos = (offset & LOCAL_DATA_MASK) as u64;
    }

    fn select_file_stream(&mut self, read_origin: impl Fn(&CartridgeImage, u64) -> u32) {
        self.state.source = StreamSource::File;
        self.state.file_origin =
            read_origin(&self.image, self.record_origin_addr(self.state.file_record));
        let byte_disp = self.state.file_word_offset.wrapping_mul(2);
        let local = self
            .image
            .data_base
            .wrapping_add(self.state.file_origin)
            .wrapping_add(byte_disp)
            & LOCAL_DATA_MASK;
        self.state.stream_pos = u64::from(local);
    }

    /// Physical byte address of the file origin in directory record
    /// `record_index` of the selected bank.
    fn record_origin_addr(&self, record_index: u16) -> u64 {
        let local = self
            .image
            .data_base
            .wrapping_add(u32::from(record_index).wrapping_mul(RECORD_BYTES))
            .wrapping_add(RECORD_ORIGIN_OFFSET)
            & LOCAL_DATA_MASK;
        u64::from(self.state.bank) * u64::from(BANK_STRIDE) + u64::from(local)
    }

    const fn resolve_stream_addr(&self, cursor: u64, delta: u64) -> u64 {
        match self.state.source {
            StreamSource::Program => cursor.saturating_add(delta),
            StreamSource::Record | StreamSource::File => {
                let bank_base = (self.state.bank as u64) * (BANK_STRIDE as u64);
                let local = cursor.wrapping_add(delta) & (LOCAL_DATA_MASK as u64);
                bank_base + local
            }
        }
    }

    fn read_stream_at(&self, cursor: u64, delta: u64, dst: &mut [u8]) {
        if dst.is_empty() {
            return;
        }
        match self.state.source {
            StreamSource::Program => {
                self.image.read_slice(cursor.saturating_add(delta), dst);
            }
            StreamSource::Record | StreamSource::File => {
                let bank_base = u64::from(self.state.bank) * u64::from(BANK_STRIDE);
                let stride = u64::from(BANK_STRIDE);
                let mut local = cursor.wrapping_add(delta) & u64::from(LOCAL_DATA_MASK);
                let mut rem = dst;
                while !rem.is_empty() {
                    let avail = usize::try_from(stride - local)
                        .unwrap_or(rem.len())
                        .min(rem.len());
                    self.image.read_slice(bank_base + local, &mut rem[..avail]);
                    local = (local + avail as u64) & u64::from(LOCAL_DATA_MASK);
                    rem = &mut rem[avail..];
                }
            }
        }
    }

    const fn advance_stream(&mut self, bytes: u64) {
        match self.state.source {
            StreamSource::Program => {
                self.state.stream_pos = self.state.stream_pos.saturating_add(bytes);
            }
            StreamSource::Record | StreamSource::File => {
                self.state.stream_pos =
                    self.state.stream_pos.wrapping_add(bytes) & (LOCAL_DATA_MASK as u64);
            }
        }
    }
}
