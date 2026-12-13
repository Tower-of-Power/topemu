// SPDX-License-Identifier: MPL-2.0
//! Cartridge identity and PCB wiring.

use core::num::NonZeroU32;
use top_bus::MasterId;
use top_state::{Pod, Put, Xxh64};

use crate::{CartError, Eeprom, Flash, Header, Image, Part, Wiring};

const LINEAR_LIMIT: usize = 0x40_0000;
const FLATMAP64_LIMIT: usize = 0x80_0000;
const SSF_LIMIT: usize = 0x200_0000;
const WIDE_SSF_LIMIT: usize = 0x800_0000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mapper {
    Linear,
    /// Linear cartridge ROM with an attached SVP coprocessor.
    Svp,
    Ssf,
    Flatmap64,
    EverDriveX,
    EverDriveV2,
    EverDrivePro,
    EverDriveCdRam128,
    EverDriveCdRam256,
    MegaSdSsf2,
    MegaSdWritable,
    LockOn {
        top_present: bool,
        top_mask: u32,
    },
    RealtecPins,
    RealtecSpan,
    MulticartBase,
    MulticartRotate,
    Radica64,
    Radica128,
    Multicart1800 {
        menu: u8,
    },
    Golden250,
    Wd1601,
    Sf001,
    Sf002,
    Sf004,
    /// P5/P6 compatibility model. The verified profile supplies the boot
    /// slice's byte offset in the normalized image.
    PierSolar {
        boot_offset: u32,
    },
    /// W1 public replacement boundary. The composition supplies the CPU
    /// initiator and the peer profile supplies the populated SDRAM capacity.
    PapriumReplacement {
        cpu: MasterId,
        sdram_bytes: u32,
    },
    /// Eight-bit wide SSF compatibility profile (single-source: `PicoDrive`).
    /// Slot 0 is fixed; standard SRAM and the 4 MiB aperture are independent.
    /// Not verified on hardware. The final bank is zero-padded at construction.
    SsfWide8,
    /// Tec Toy Mega Net: linear ROM below `$200000` and a modem UART on
    /// the odd bytes of `$200001`-`$20000F` (`crates/top-cart/src/meganet.rs`).
    MegaNet,
    /// Catapult XBAND (USA) modem cartridge.
    Xband,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Lane {
    Even = 0,
    Odd = 1,
    Both = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ParallelKind {
    Sram = 0,
    Fram = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveGate {
    Always,
    Standard { protect_wired: bool },
    Mapper,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParallelSave {
    /// First and last decoded byte on the wired lane(s), inclusive.
    pub start: u32,
    pub end: u32,
    pub lane: Lane,
    /// Physical capacity. Selected addresses beyond it repeat the chip.
    pub bytes: u32,
    pub gate: SaveGate,
    pub kind: ParallelKind,
    pub retained: bool,
    pub other_lane_rom: bool,
}

impl ParallelSave {
    pub(crate) fn valid(self) -> bool {
        self.start <= self.end
            && self.end < 0x80_0000
            && self.bytes != 0
            && self.bytes <= 0x80_0000
            && match self.lane {
                Lane::Even => (self.start | self.end) & 1 == 0,
                Lane::Odd => (self.start & self.end) & 1 == 1,
                Lane::Both => true,
            }
    }

    pub(crate) fn index(self, addr: u32) -> Option<usize> {
        let rel = addr.checked_sub(self.start)?;
        if addr > self.end {
            return None;
        }
        let offset = match self.lane {
            Lane::Both => rel,
            Lane::Odd | Lane::Even if rel & 1 == 0 => rel / 2,
            Lane::Odd | Lane::Even => return None,
        };
        Some((offset % self.bytes) as usize)
    }

    pub(crate) fn aperture(self, addr: u32) -> bool {
        addr & !1 >= self.start & !1 && addr & !1 <= self.end & !1
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Save {
    None,
    Parallel(ParallelSave),
    Eeprom(Eeprom),
    Flash(Flash),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Board {
    /// Loader metadata. Excluded from hardware and savestate identity.
    pub provenance: Provenance,
    pub mapper: Mapper,
    pub save: Save,
    /// Physical ROM address lines. Apply before checking for populated bytes.
    pub rom_mask: u32,
    pub jcart: bool,
    /// MD reference ticks per millisecond, from the composition's clock.
    pub ticks_per_ms: u32,
    pub md_plus: bool,
    /// Explicit `MegaSD` MD+ device; independent of the legacy transport flag.
    pub megasd: Option<crate::megasd::Config>,
    pub x_math: bool,
    /// Populated writable ROM memory on `EverDrive` and `MegaSD` profiles.
    /// Without verified capacity, only the loaded image is populated.
    pub psram_bytes: Option<NonZeroU32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provenance {
    PlainLinear,
    Explicit,
    Revision,
    Exception,
    HeaderDefault(HeaderRule),
    /// A known unresolved image loaded using the ordinary header rules.
    Unverified(Option<HeaderRule>),
    /// Save hardware unknown. The board loads with saves disabled.
    SaveDisabled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderRule {
    MegaSdSsf2,
    MegaSdWritable,
    SsfMarker,
    LargeSsf,
    WideSsfCompatibility,
    Flatmap64,
    SfProduct,
    ParallelRam,
    SegaEeprom,
    SvpMarker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection {
    Board(Board),
    /// The header does not determine a mapper that can address the image.
    NeedsProfile,
    ImageTooLarge {
        bytes: usize,
        capacity: usize,
    },
}

/// Which declaration still needs a board profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileReason {
    /// A product code in the `T-5740` family whose SPI wiring needs a profile.
    SerialEeprom,
    /// An extended mapper marker with an image larger than the board supports.
    ExtendedMapper,
    /// An image requiring an unidentified large-ROM board.
    LargeImage,
    /// The bounded wide-SSF compatibility profile cannot address this image.
    WideSsfCapacityExceeded,
    /// An unresolved catalog entry whose header also leaves the mapper open.
    KnownUnresolved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionError {
    NeedsProfile(ProfileReason),
    ImageTooLarge { bytes: usize, capacity: usize },
}

pub(super) enum ProfileMatch {
    None,
    #[cfg(feature = "board-exceptions")]
    Exception(Board),
    #[cfg(feature = "board-exceptions")]
    Unresolved,
}

impl ProfileMatch {
    fn unresolved(&self) -> bool {
        match self {
            #[cfg(feature = "board-exceptions")]
            Self::Unresolved => true,
            _ => false,
        }
    }
}

impl Board {
    #[must_use]
    pub fn fingerprint(self, seed: u64) -> u64 {
        let mut w = Xxh64::new(seed);
        self.describe_identity(&mut w);
        w.finish()
    }

    /// The canonical PCB configuration used by fingerprints and File identity.
    pub fn describe_identity(self, w: &mut impl Put) {
        w.put(b"MDPCB\0\x01");
        self.mapper.identity(w);
        self.save.identity(w);
        self.rom_mask.put(w);
        self.jcart.put(w);
        self.ticks_per_ms.put(w);
        self.md_plus.put(w);
        self.x_math.put(w);
        if let Some(config) = self.megasd {
            config.identity(w);
        }
        // Keep existing machine identities for profiles without a capacity.
        if let Some(bytes) = self.psram_bytes {
            w.put(b"PSRAM");
            bytes.get().put(w);
        }
    }

    #[must_use]
    pub const fn linear(ticks_per_ms: u32) -> Self {
        Self {
            provenance: Provenance::PlainLinear,
            mapper: Mapper::Linear,
            save: Save::None,
            rom_mask: u32::MAX,
            jcart: false,
            ticks_per_ms,
            md_plus: false,
            megasd: None,
            x_math: false,
            psram_bytes: None,
        }
    }

    /// Explicit board metadata, then verified revisions and optional
    /// exceptions, then the default loader rules.
    #[must_use]
    pub fn select(
        image: &Image,
        ticks_per_ms: u32,
        explicit: Option<Self>,
        revision: Option<Self>,
    ) -> Selection {
        match Self::select_explained(image, ticks_per_ms, explicit, revision) {
            Ok(board) => Selection::Board(board),
            Err(SelectionError::NeedsProfile(_)) => Selection::NeedsProfile,
            Err(SelectionError::ImageTooLarge { bytes, capacity }) => {
                Selection::ImageTooLarge { bytes, capacity }
            }
        }
    }

    /// Select the board and identify any declaration that needs a profile.
    ///
    /// # Errors
    /// Returns the reason a profile is needed, or the size and capacity
    /// when a supplied board cannot address the whole image.
    pub fn select_explained(
        image: &Image,
        ticks_per_ms: u32,
        explicit: Option<Self>,
        revision: Option<Self>,
    ) -> Result<Self, SelectionError> {
        #[cfg(feature = "board-exceptions")]
        let lookup = crate::profiles::lookup;
        #[cfg(not(feature = "board-exceptions"))]
        let lookup = |_: &Image, _: u32| ProfileMatch::None;
        Self::select_with_lookup(image, ticks_per_ms, explicit, revision, lookup)
    }

    pub(super) fn select_with_lookup(
        image: &Image,
        ticks_per_ms: u32,
        explicit: Option<Self>,
        revision: Option<Self>,
        lookup: impl FnOnce(&Image, u32) -> ProfileMatch,
    ) -> Result<Self, SelectionError> {
        let len = image.bytes().len();
        if let Some((mut board, provenance)) = explicit
            .map(|board| (board, Provenance::Explicit))
            .or_else(|| revision.map(|board| (board, Provenance::Revision)))
        {
            board.provenance = provenance;
            return board.finish_selection(len);
        }
        let profile = lookup(image, ticks_per_ms);
        #[cfg(feature = "board-exceptions")]
        if let ProfileMatch::Exception(board) = profile {
            return board.finish_selection(len);
        }
        match Self::select_from_header(image, ticks_per_ms) {
            Ok(mut board) => {
                if profile.unresolved() {
                    board.provenance = match board.provenance {
                        Provenance::HeaderDefault(rule) => Provenance::Unverified(Some(rule)),
                        Provenance::PlainLinear => Provenance::Unverified(None),
                        other => other,
                    };
                }
                Ok(board)
            }
            Err(reason) => Err(SelectionError::NeedsProfile(if profile.unresolved() {
                ProfileReason::KnownUnresolved
            } else {
                reason
            })),
        }
    }

    fn select_from_header(image: &Image, ticks_per_ms: u32) -> Result<Self, ProfileReason> {
        let len = image.bytes().len();
        let mut board = Self::linear(ticks_per_ms);
        let Some(header) = image.header() else {
            return Ok(board);
        };
        // A stale RA declaration cannot resolve this board's SPI wiring.
        if header.product().starts_with(b"T-5740") {
            return Err(ProfileReason::SerialEeprom);
        }

        let save_marker = &header.bytes()[0x1b0..0x1b2];
        let system = header.system();
        let system_end = system
            .iter()
            .rposition(|&byte| byte != b' ')
            .map_or(0, |i| i + 1);
        let system = &system[..system_end];
        let (mapper, rule) = if system == b"SEGA SSF2" {
            (Mapper::MegaSdSsf2, HeaderRule::MegaSdSsf2)
        } else if system == b"SEGA MEGASD" {
            (Mapper::MegaSdWritable, HeaderRule::MegaSdWritable)
        } else if len > SSF_LIMIT {
            if len > WIDE_SSF_LIMIT {
                return Err(ProfileReason::WideSsfCapacityExceeded);
            }
            (Mapper::SsfWide8, HeaderRule::WideSsfCompatibility)
        } else if system == b"SEGA SSF" {
            (Mapper::Ssf, HeaderRule::SsfMarker)
        } else if len > LINEAR_LIMIT {
            if len <= FLATMAP64_LIMIT && header.rom_range().1 == 0x7f_ffff && save_marker != b"RA" {
                (Mapper::Flatmap64, HeaderRule::Flatmap64)
            } else {
                (Mapper::Ssf, HeaderRule::LargeSsf)
            }
        } else if &header.bytes()[0x1c8..0x1ca] == b"SV" {
            (Mapper::Svp, HeaderRule::SvpMarker)
        } else {
            (sf_mapper(header), HeaderRule::SfProduct)
        };
        board.mapper = mapper;
        if board.check_image_size(len).is_err() {
            return Err(ProfileReason::ExtendedMapper);
        }
        let save_rule = if save_marker == b"FL" {
            return Ok(Board {
                provenance: save_disabled_provenance(mapper, rule),
                ..board
            });
        } else if save_marker == b"RA" && header.save_range().0 != 0xff_0000 {
            if let Some(p) = header.parallel_save() {
                board.save = Save::Parallel(p);
                Some(HeaderRule::ParallelRam)
            } else if let Some(e) = header.sega_eeprom(ticks_per_ms) {
                board.save = Save::Eeprom(e);
                Some(HeaderRule::SegaEeprom)
            } else {
                return Ok(Board {
                    provenance: save_disabled_provenance(mapper, rule),
                    ..board
                });
            }
        } else {
            None
        };
        board.provenance = if mapper == Mapper::SsfWide8 {
            Provenance::Unverified(Some(rule))
        } else if mapper != Mapper::Linear {
            Provenance::HeaderDefault(rule)
        } else if let Some(rule) = save_rule {
            Provenance::HeaderDefault(rule)
        } else {
            Provenance::PlainLinear
        };
        Ok(board)
    }

    fn finish_selection(self, len: usize) -> Result<Self, SelectionError> {
        if self.mapper == Mapper::SsfWide8 && len > WIDE_SSF_LIMIT {
            return Err(SelectionError::NeedsProfile(
                ProfileReason::WideSsfCapacityExceeded,
            ));
        }
        match self.check_image_size(len) {
            Err(CartError::ImageTooLarge { bytes, capacity }) => {
                Err(SelectionError::ImageTooLarge { bytes, capacity })
            }
            Err(_) => Err(SelectionError::NeedsProfile(
                ProfileReason::WideSsfCapacityExceeded,
            )),
            Ok(()) => Ok(self),
        }
    }

    pub(crate) fn check_image_size(self, bytes: usize) -> Result<(), CartError> {
        let capacity = match (self.mapper, self.save) {
            (Mapper::Linear, Save::Flash(f)) if f.upper_rom => FLATMAP64_LIMIT,
            (Mapper::Linear, Save::Flash(f)) if f.bank.is_some() => f.bytes as usize,
            (Mapper::Linear, Save::Flash(f)) => f.aperture as usize,
            (Mapper::Flatmap64 | Mapper::MegaSdSsf2, _) => FLATMAP64_LIMIT,
            (Mapper::Ssf, _) => SSF_LIMIT,
            (Mapper::SsfWide8, _) => WIDE_SSF_LIMIT,
            (Mapper::Xband, _) => 0x8_0000,
            // The UART decodes from $200000.
            (Mapper::MegaNet, _) => LINEAR_LIMIT / 2,
            (Mapper::EverDriveX | Mapper::EverDriveV2 | Mapper::EverDrivePro, _) => 0x100_0000,
            (
                Mapper::Linear
                | Mapper::Svp
                | Mapper::MegaSdWritable
                | Mapper::Sf001
                | Mapper::Sf002
                | Mapper::Sf004,
                _,
            ) => LINEAR_LIMIT,
            // Verified layouts can have holes, overlays and companion chips.
            _ => usize::MAX,
        };
        let capacity = self
            .psram_bytes
            .map_or(capacity, |psram| capacity.min(psram.get() as usize));
        let capacity = capacity.min((self.rom_mask as usize).saturating_add(1));
        if bytes > capacity {
            return Err(CartError::ImageTooLarge { bytes, capacity });
        }
        if self.mapper == Mapper::SsfWide8 && bytes == 0 {
            return Err(CartError::Board);
        }
        Ok(())
    }
}

fn save_disabled_provenance(mapper: Mapper, rule: HeaderRule) -> Provenance {
    if mapper == Mapper::SsfWide8 {
        Provenance::Unverified(Some(rule))
    } else {
        Provenance::SaveDisabled
    }
}

fn sf_mapper(header: Header<'_>) -> Mapper {
    if &header.bytes()[0x180..0x182] == b"SF" {
        let product = header.product().trim_ascii_end();
        if product.ends_with(b"001") {
            return Mapper::Sf001;
        }
        if product.ends_with(b"002") {
            return Mapper::Sf002;
        }
        if product.ends_with(b"004") {
            return Mapper::Sf004;
        }
    }
    Mapper::Linear
}

impl Header<'_> {
    fn sega_eeprom(self, ticks_per_ms: u32) -> Option<Eeprom> {
        let [b'R', b'A', 0xe8 | 0xa8, 0x40] = self.bytes()[0x1b0..0x1b4] else {
            return None;
        };
        (self.save_range() == (0x20_0001, 0x20_0001))
            .then(|| Eeprom::new(Part::X24c01, Wiring::Sega, 0, ticks_per_ms))
    }
}

impl Mapper {
    fn identity(self, w: &mut impl Put) {
        let tag: u8 = match self {
            Self::Linear => 0,
            Self::Ssf => 1,
            Self::EverDriveX => 2,
            Self::EverDriveV2 => 3,
            Self::EverDrivePro => 4,
            Self::EverDriveCdRam128 => 5,
            Self::EverDriveCdRam256 => 6,
            Self::MegaSdSsf2 => 7,
            Self::MegaSdWritable => 8,
            Self::LockOn { .. } => 9,
            Self::RealtecPins => 10,
            Self::RealtecSpan => 11,
            Self::MulticartBase => 12,
            Self::MulticartRotate => 13,
            Self::Radica64 => 14,
            Self::Radica128 => 15,
            Self::Multicart1800 { .. } => 16,
            Self::Golden250 => 17,
            Self::Wd1601 => 18,
            Self::Sf001 => 19,
            Self::Sf002 => 20,
            Self::Sf004 => 21,
            Self::PierSolar { .. } => 22,
            Self::PapriumReplacement { .. } => 23,
            Self::Svp => 24,
            Self::Flatmap64 => 25,
            Self::SsfWide8 => 26,
            Self::MegaNet => 27,
            Self::Xband => 28,
        };
        tag.put(w);
        match self {
            Self::LockOn {
                top_present,
                top_mask,
            } => {
                top_present.put(w);
                top_mask.put(w);
            }
            Self::Multicart1800 { menu } => menu.put(w),
            Self::PierSolar { boot_offset } => boot_offset.put(w),
            Self::PapriumReplacement { cpu, sdram_bytes } => {
                cpu.put(w);
                sdram_bytes.put(w);
            }
            _ => {}
        }
    }
}

impl Save {
    fn identity(self, w: &mut impl Put) {
        match self {
            Self::None => 0_u8.put(w),
            Self::Parallel(p) => {
                1_u8.put(w);
                p.start.put(w);
                p.end.put(w);
                (p.lane as u8).put(w);
                p.bytes.put(w);
                match p.gate {
                    SaveGate::Always => 0_u8.put(w),
                    SaveGate::Standard { protect_wired } => {
                        1_u8.put(w);
                        protect_wired.put(w);
                    }
                    SaveGate::Mapper => 2_u8.put(w),
                }
                (p.kind as u8).put(w);
                p.retained.put(w);
                p.other_lane_rom.put(w);
            }
            Self::Eeprom(e) => {
                2_u8.put(w);
                (e.part as u8).put(w);
                (e.wiring as u8).put(w);
                e.straps.put(w);
                e.page_ticks.put(w);
            }
            Self::Flash(f) => {
                3_u8.put(w);
                f.bytes.put(w);
                f.aperture.put(w);
                f.upper_rom.put(w);
                f.unlock.put(w);
                f.query_address.put(w);
                for table in [f.autoselect, f.query] {
                    (table.len() as u64).put(w);
                    for &(address, data) in table {
                        address.put(w);
                        data.put(w);
                    }
                }
                (f.sectors.len() as u64).put(w);
                for r in f.sectors {
                    r.count.put(w);
                    r.bytes_per_sector.put(w);
                }
                f.save_start.put(w);
                f.save_end.put(w);
                f.bank.is_some().put(w);
                if let Some(b) = f.bank {
                    b.register.put(w);
                    b.select.put(w);
                    b.window_start.put(w);
                }
            }
        }
    }
}
