// SPDX-License-Identifier: MPL-2.0
//! Mega Drive cartridge bus device — connector selects, driven-lane reads and deterministic board state.
//!
//! # Used in
//!
//! Mega Drive / Genesis cartridge slot (B-series connector), bare and under Mega CD / 32X composition.
//! Image normalization in `image`, PCB wiring and loader selection in `board`, register decode in `mapper`,
//! serial and parallel EEPROM in `eeprom`, NOR flash in `flash`, exception rows in `profiles`.
//!
//! # Overview
//!
//! An image supplies bytes; a board profile supplies address decode, wiring, mapper state and memory devices.
//! Selection order is project policy: explicit board metadata, then a verified revision match, then unambiguous
//! format/header declarations; ambiguous saves and nonstandard banking need profile selection or an unresolved
//! diagnostic rather than speculative RAM. A plain image can use a linear board profile.
//!
//! # Register / port map
//!
//!
//!```text
//! Connector signal | Behaviour | Evidence
//! B17 `/CE0`, also called `/C_CE` | Primary cartridge select. Normally selects `$000000–$3FFFFF`. In the swapped cartridge/expansion configuration selects the upper 4 MiB window instead. | \[1\], K2
//! B26 `/ASEL` or `/LO_MEM` | Low-memory select spans `$000000–$7FFFFF` in the pinout. Custom boards can qualify addresses independently of `/CE0`. | \[1\]
//! B16 `/OE`, B18 `/AS`, B28 `/LWR`, B29 `/UWR` | Read enable and address strobe, plus independent low and high write strobes. Odd byte uses D7–D0 and `/LWR`. Even byte uses D15–D8 and `/UWR`. A word write asserts both. A1 is the lowest address pin. | \[1\]
//! B31 `/TIME` | Selects `$A13000–$A130FF` on reads and writes. The selected board decodes the register, byte lane and direction. Include read side effects. The 32X adapter also uses `$A130EC–$A130EF` for its ID. | \[1\], \[3\], \[4\]
//! B32 `/CART`, B27 `/VRES`, B20 `/DTACK` | Cartridge presence input to console, reset signal, and cartridge-access acknowledge input to console. Keep these as bus-level hooks for profiles that use them. | \[1\]
//!```
//!
//! # Behaviour and quirks
//!
//! 1. **Cartridge selection and bus cycles.**
//!
//! An image supplies bytes. A board profile supplies address decode, wiring, mapper
//! state, and memory devices. The project requires all documented mapper profiles,
//! including flash cartridges, all open ROM formats and no emulator-imposed
//! image size ceiling. The capacity and unreachable banks of each hardware
//! profile still apply. Use explicit board metadata where available, then a
//! verified revision match, then unambiguous format/header declarations. A plain
//! image can use a linear board profile. Ambiguous saves and nonstandard banking
//! need profile selection or an unresolved diagnostic rather than speculative RAM.
//! This selection order is project policy. Companion
//! crates/top-cart/src/board.rs documents the default loader policy per
//! header declaration, the > 4 MiB banking catalog (including Terraonion `MegaSD`
//! and Mega `EverDrive` PRO/X7), and the secondary known-exceptions table
//! (board-profiles.csv).
//! [U-0018]
//! tracks the remaining open fallback and > 32 MiB questions.
//!
//!
//!```text
//! Connector signal | Behaviour | Evidence
//! B17 `/CE0`, also called `/C_CE` | Primary cartridge select. Normally selects `$000000–$3FFFFF`. In the swapped cartridge/expansion configuration selects the upper 4 MiB window instead. | \[1\], K2
//! B26 `/ASEL` or `/LO_MEM` | Low-memory select spans `$000000–$7FFFFF` in the pinout. Custom boards can qualify addresses independently of `/CE0`. | \[1\]
//! B16 `/OE`, B18 `/AS`, B28 `/LWR`, B29 `/UWR` | Read enable and address strobe, plus independent low and high write strobes. Odd byte uses D7–D0 and `/LWR`. Even byte uses D15–D8 and `/UWR`. A word write asserts both. A1 is the lowest address pin. | \[1\]
//! B31 `/TIME` | Selects `$A13000–$A130FF` on reads and writes. The selected board decodes the register, byte lane and direction. Include read side effects. The 32X adapter also uses `$A130EC–$A130EF` for its ID. | \[1\], \[3\], \[4\]
//! B32 `/CART`, B27 `/VRES`, B20 `/DTACK` | Cartridge presence input to console, reset signal, and cartridge-access acknowledge input to console. Keep these as bus-level hooks for profiles that use them. | \[1\]
//!```
//!
//! Read results carry a driven-bit mask. A window miss or unconnected lane has
//! no cartridge driver unless another decoded device drives it. Delegate
//! composition with bus residue, transfer timing and master-specific visibility
//! to the MD bus header in `crates/top-core/src/md/board.rs`. Feed 68000, banked Z80 and VDP DMA transactions
//! through the bus with their own strobes and ownership. A mapper latch takes
//! effect at the target write's effect edge for subsequent accesses. Exact
//! assertion and sampling edges remain [U-0120].
//! Use an address mask only for physically unwired lines or a documented alias.
//! A missing byte, absent ROM chip and an intentional driven constant are
//! distinct decode outcomes. Puggsy identifies a fake save device via write/read
//! probing and Fido Dido is reported to fail with forced zero on a cartridge miss
//! (\[2\]). Both are reasons to test undriven cycles using the bus specification.
//!
//!
//! 2. **Sega Channel, `TeraDrive` and SVP boundaries.**
//!
//! - Sega Channel is an add-on cartridge/receiver with downloadable program
//!   storage. Its downloaded image and physical adapter are different media
//!   profiles. The reviewed GPGX source contains a commented stub that passes
//!   through the bus. It is no register-level reference (\[10\]).
//! - `TeraDrive` combines a PC and Mega Drive with cartridge support. The
//!   PC/MD sharing and boot logic belong to the machine configuration.
//!   BlastEm’s `TeraDrive` hardware notes describe boot firmware probing both
//!   cartridge/expansion ranges for nonempty data and looking for a
//!   shifted Sega signature. This is `TeraDrive` boot software behavior (\[11\]).
//! - SVP implementation is E2.10. Preserve cartridge ROM at
//!   `$000000–$1FFFFF`, shared DRAM `$300000–$31FFFF` and aliases through
//!   `$37FFFF`, cell-arranged windows `$390000–$39FFFF` and
//!   `$3A0000–$3AFFFF`, and system I/O hooks at `$A15000–$A1500F`
//!   (command/result at `$A15000/02`, status at `$A15004`, other hooks for
//!   the SVP spec). Forward eligible VDP DMA and CPU cycles through the bus.
//!   Reserve the `SV` declaration at `$1C8` for SVP interpretation (\[12\]).
//!
//!
//! 3. **Deterministic state and timing.**
//!
//! This is the project integration contract. A profile owns selection
//! latches, protection and reset state, writable cartridge memory, pending
//! serial/flash operations and board-controlled signals. A checkpoint stores
//! all guest-observable state and outstanding deadlines. Persistence stores
//! the committed retained bytes, following the project's confirmation policy.
//! Powered device state and reset of the console or a bus master are separate
//! events. Use master clock timestamps for device deadlines and bus access
//! edges, with no independent wall-clock scheduling. The sources establish
//! some peripheral timings (\[5\]–\[7\], \[8\], \[9\]). Exact select and reset edge offsets,
//! reset classes, DMA and Z80 strobes, and any board-inserted wait states
//! are covered by the bus specification and [U-0120]
//! or the board-specific questions below. A convenient zero-cycle mapper
//! delay beyond the bus cycle is a modeling choice pending those measurements.
//!
//!
//! # Known unknowns
//!
//! - [U-0120] — exact cartridge select assertion and sampling edges.
//! - [U-0018] — reliable generic fallback for missing or bad board metadata, and > 32 MiB questions (see `board` and `profiles`).
//! - [U-0010] — unseeded SRAM power-up patterns and physical alias extents are board-specific.
//!
//! # References
//!
//! 1. Connector wiring and access selects | [Melair cartridge pinout](https://mrmelair.com/2019/01/17/sega-megadrive-genesis-cartridge-pinout/), [ChN cartridge build and pinout](https://www.chn-dev.net/Projects/MultiConsoleCopier/), Sega MDII service manuals 001, 001-2, 001-3 schematics for board connections | `single-source` for select windows and timing interpretation
//!
//! 2. Protection and compatibility symptoms | Known-bugs research, MD-073–088, 106, 110–111, 120–124, 130, 132, 134–135 and CD-044 | `single-source` per report
//!
//! 3. 32X ID window | Sega Mega Drive Technical Info #9, MD-TECH-09-100694, Address Checker Memory Mapping p. 6 | `official`
//!
//! 4. Standard mapper write widths and reset at startup | ref: PicoDrive@91a378c:pico/carthw/carthw.c:15–101 | `single-source`
//!
//! 5. X24C01/02 protocol and part timings | [Xicor Data Book](https://bitsavers.trailing-edge.com/components/xicor/1990_Xicor_Data_Book.pdf), X24C01 and X24C02 individual data sheets | `official`
//!
//! 6. Conventional 24C01C/02C/04C/08C/16C protocol, timing and addressing | [Microchip DS20006141A](https://ww1.microchip.com/downloads/en/DeviceDoc/AT24C01C-AT24C02C-AT24C04C-AT24C08C-Data-Sheet-20006141A.pdf), AC characteristics and device operation; [DS20006051](https://ww1.microchip.com/downloads/aemDocuments/documents/MPD/ProductDocuments/DataSheets/AT24C16C-16-Kbit-I2C-Serial-EEPROM-DS20006051.pdf), same sections | `official`
//!
//! 7. 24C65 cache, pointer and programming times | [Microchip DS21073J](https://ww1.microchip.com/downloads/en/DeviceDoc/21073j.pdf), §§1, 3–5, 7–8 | `official`
//!
//! 8. PRO/CORE EDIO, addressing, status and FIFO behaviour | ref: mega-ed-pub@7064f45:edio/everdrive.h:13–141; ref: mega-ed-pub@7064f45:fpga/mapper/lib_base/base_io.sv:32–139, 146–238, 243–364; ref: mega-ed-pub@7064f45:fpga/mapper/lib_base/everdrive.sv:185–193 | `official`
//!
//! 9. FM1208S Sonic 3 variant and FM1808 part behaviours | [Sonic 3 FeRAM adapter](https://test.hackaday.io/project/13425-sonic-3-feram-adapter/discussion-173644); [Radio 2005-11, Japanese Sonic 3 PCB tracing, fig. 9](https://tehnoarhiv.cc/ra/2005-11.pdf); [Ramtron FM1808 data sheet](https://www.tme.eu/Document/c5908833f432af44bdcf17ff6a3c32df/fm1808ds_r3_1.pdf), AC characteristics | `single-source` for mapped board details, `official` for FM1808
//!
//! 10. Sega Channel device preservation record and stub | [Video Game History Foundation, Sega Channel recovery](https://gamehistory.org/segachannel/); ref: Genesis-Plus-GX@2499cd3:core/cart_hw/md_cart.c:2581–2590 | `single-source`
//!
//! 11. `TeraDrive` machine identity and cartridge | [BlastEm TeraDrive hardware notes](https://www.retrodev.com/blastem/trac/wiki/TeradriveHardwareNotes), TMSS Firmware; [MAME's TeraDrive machine definition](https://github.com/mamedev/mame/blob/master/src/mame/pc/teradrive.cpp) | `single-source`
//!
//! 12. SVP bus hooks | archived project notes `knowledge/platforms/sega-mega-drive-svp.md`, “External memory” and “68000-side registers,” citing notaz SVP documentation and ares | `single-source` for unverified hooks
//!
//! [U-0010]: archived source
//! [U-0018]: archived source
//! [U-0120]: archived source
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

#[cfg(feature = "identify")]
pub mod a2600;
mod a2600_scheme;
pub mod a5200;
pub mod a7800;
pub mod a8;
pub use a2600_scheme::{MapperError as A2600MapperError, Scheme as A2600Scheme};
mod board;
#[cfg(feature = "identify")]
mod cart_envelope;
pub mod channelf;
mod eeprom;
mod flash;
pub mod gamedrive;
pub mod gb;
pub mod gba;
pub mod host_files;
mod host_text;
#[cfg(feature = "identify")]
pub mod identify;
mod image;
pub mod intv;
pub mod jaguar;
mod lock_on;
pub mod lynx;
mod mapper;
mod meganet;
pub mod megasd;
mod megasd_v3;
pub mod microwire;
pub mod n64;
pub mod neogeo;
pub mod nes;
pub mod ngp;
mod origin;
mod paprium;
pub mod pce;
mod pier_spi;
#[cfg(feature = "board-exceptions")]
mod profiles;
#[cfg(feature = "identify")]
pub mod releases;
mod reset_pair;
pub mod skunkboard;
mod slot;
pub mod sms;
pub mod snes;
mod transport;
#[cfg(feature = "identify")]
pub mod tvboy;
pub mod vb;
pub mod wswan;
pub mod x32;
pub mod x32cd;
mod xband;
pub mod xband_asic;

use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};
use top_bus::{CycleKind, CycleReq, CycleStatus, Device, LineSink, Response, Size, Target};
use top_state::{MemBlock, MemClass, MemId, StateError, Stateful, pod_struct};
use top_time::Time;

pub use board::{
    Board, CdBackupSize, HeaderRule, Lane, Mapper, ParallelKind, ParallelSave, ProfileReason,
    Provenance, Save, SaveGate, Selection, SelectionError,
};
pub use eeprom::{Eeprom, Eeprom24c, Part, Serial as Eeprom24cState, Wiring};
pub use flash::{Flash, FlashBank, SectorRegion};
pub use image::{
    Format, HEADER_PREFIX, Header, Image, ImageError, Territories, header_from_prefix,
};

pub use lock_on::LockOnMedia;
/// Bytes the Mega Net UART queues in each direction.
pub use meganet::QUEUE as MEGANET_QUEUE;
pub use slot::SlotPath;
pub use xband::XBAND_GAME_PATH;

use eeprom::Serial;
use mapper::{APERTURE, Latches};
use slot::CartSlot;
use transport::{BUFFER, TRANSPORT_LEN, Transport};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CartError {
    Board,
    NoNativeInterface,
    SaveLength,
    ImageTooLarge { bytes: usize, capacity: usize },
}

/// Data and driven bits in the same right-justified layout as `CycleReq::data`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Driven {
    pub data: u16,
    pub mask: u16,
}

impl Driven {
    const OPEN: Self = Self { data: 0, mask: 0 };

    fn from_word(beat: Beat, data: u16, mask: u16) -> Self {
        let mask = mask & beat.mask;
        let shift = if beat.mask == 0xff00 { 8 } else { 0 };
        Self {
            data: (data & mask) >> shift,
            mask: mask >> shift,
        }
    }
}

/// ROM bytes of a linear cartridge, sampled only at an eligible address.
#[derive(Clone, Copy, Debug)]
pub struct LinearRom<'a> {
    bytes: &'a [u8],
    mask: u32,
    cheats: Option<&'a top_cheats::Patches>,
}

impl<'a> LinearRom<'a> {
    #[must_use]
    pub const fn new(bytes: &'a [u8], mask: u32) -> Self {
        Self {
            bytes,
            mask,
            cheats: None,
        }
    }

    #[must_use]
    pub fn read(self, req: &CycleReq) -> Driven {
        let Some(beat) = Beat::new(req).filter(|_| !req.kind.is_write()) else {
            return Driven::OPEN;
        };
        if beat.addr >= APERTURE {
            return Driven::OPEN;
        }
        let high = self.bytes.get((beat.addr & self.mask) as usize).copied();
        let low = self
            .bytes
            .get(((beat.addr + 1) & self.mask) as usize)
            .copied();
        let mask = u16::from_be_bytes([high.map_or(0, |_| 0xff), low.map_or(0, |_| 0xff)]);
        let mut bytes = [high.unwrap_or(0), low.unwrap_or(0)];
        if let Some(word) = self.cheats.and_then(|patches| patches.rom_word(beat.addr)) {
            let replaced = (word & mask) | (u16::from_be_bytes(bytes) & !mask);
            bytes = replaced.to_be_bytes();
        }
        let data = u16::from_be_bytes(bytes);
        Driven::from_word(beat, data, mask)
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Beat {
    addr: u32,
    data: u16,
    mask: u16,
}

impl Beat {
    fn new(req: &CycleReq) -> Option<Self> {
        if req.addr > 0xff_ffff || matches!(req.kind, CycleKind::Pin | CycleKind::Iack) {
            return None;
        }
        let [lo, hi, ..] = req.data.to_le_bytes();
        let (data, mask) = match req.size {
            Size::Byte if req.addr & 1 == 0 => (u16::from(lo) << 8, 0xff00),
            Size::Byte => (u16::from(lo), 0xff),
            Size::Word if req.addr & 1 == 0 => (u16::from_le_bytes([lo, hi]), 0xffff),
            Size::Word | Size::Long => return None,
        };
        Some(Self {
            addr: req.addr & !1,
            data,
            mask,
        })
    }

    const fn high(self) -> bool {
        self.mask & 0xff00 != 0
    }
    const fn low(self) -> bool {
        self.mask & 0xff != 0
    }
    const fn word(self) -> bool {
        self.mask == 0xffff
    }
    const fn high_byte(self) -> u8 {
        self.data.to_be_bytes()[0]
    }
    const fn low_byte(self) -> u8 {
        self.data.to_be_bytes()[1]
    }
    fn handler_byte(self) -> u8 {
        if self.low() {
            self.low_byte()
        } else {
            self.high_byte()
        }
    }
    const fn time_port(self) -> bool {
        self.addr & 0xff_ff00 == 0xa1_3000
    }
}

#[derive(Clone, Copy)]
pub struct CartScalars {
    mapper: Latches,
    serial: Serial,
    flash: flash::Mode,
    transport: Transport,
    pier_spi: pier_spi::Spi,
    paprium: paprium::Paprium,
    megasd: megasd::State,
}

pod_struct!(CartScalars { 1 => mapper: Latches, 2 => serial: Serial, 3 => flash: flash::Mode,
    4 => transport: Transport, 5 => pier_spi: pier_spi::Spi, 6 => paprium: paprium::Paprium, 7 => megasd: megasd::State; since(3) });

// Frozen CART v2 File layout. Other cartridge profiles migrate with MD+ absent;
// a pre-MD+ file cannot acquire the new explicit profile through migration.
#[derive(Clone, Copy)]
struct CartScalarsV2 {
    mapper: Latches,
    serial: Serial,
    flash: flash::Mode,
    transport: Transport,
    pier_spi: pier_spi::Spi,
    paprium: paprium::Paprium,
}
pod_struct!(CartScalarsV2 { 1 => mapper: Latches, 2 => serial: Serial, 3 => flash: flash::Mode,
    4 => transport: Transport, 5 => pier_spi: pier_spi::Spi, 6 => paprium: paprium::Paprium });

#[derive(Clone, Copy)]
struct CartScalarsV3 {
    mapper: Latches,
    serial: Serial,
    flash: flash::Mode,
    transport: Transport,
    pier_spi: pier_spi::Spi,
    paprium: paprium::Paprium,
    megasd: megasd_v3::StateV3,
}
pod_struct!(CartScalarsV3 { 1 => mapper: Latches, 2 => serial: Serial, 3 => flash: flash::Mode,
    4 => transport: Transport, 5 => pier_spi: pier_spi::Spi, 6 => paprium: paprium::Paprium,
    7 => megasd: megasd_v3::StateV3; since(3) });

impl CartScalars {
    /// Visit the cartridge File chunk, migrating v2/v3 into the clocked layout.
    ///
    /// # Errors
    /// Propagates schema, payload and visitor failures.
    pub fn visit_file<V: top_state::file::Visitor>(
        &mut self,
        path: [u8; 4],
        visitor: &mut V,
    ) -> Result<(), top_state::file::Error> {
        use top_state::file::Schema;
        visitor.instance(
            path,
            &Schema {
                tag: *b"CART",
                version: 4,
                previous: Some(|prior, current: &mut Self| {
                    let mut old = CartScalarsV3 {
                        mapper: current.mapper,
                        serial: current.serial,
                        flash: current.flash,
                        transport: current.transport,
                        pier_spi: current.pier_spi,
                        paprium: current.paprium,
                        megasd: current.megasd.into(),
                    };
                    prior.decode(
                        &Schema {
                            tag: *b"CART",
                            version: 3,
                            previous: Some(|prior, current: &mut CartScalarsV3| {
                                let mut old = CartScalarsV2 {
                                    mapper: current.mapper,
                                    serial: current.serial,
                                    flash: current.flash,
                                    transport: current.transport,
                                    pier_spi: current.pier_spi,
                                    paprium: current.paprium,
                                };
                                prior.decode(
                                    &Schema {
                                        tag: *b"CART",
                                        version: 2,
                                        previous: None,
                                    },
                                    &mut old,
                                )?;
                                *current = CartScalarsV3 {
                                    mapper: old.mapper,
                                    serial: old.serial,
                                    flash: old.flash,
                                    transport: old.transport,
                                    pier_spi: old.pier_spi,
                                    paprium: old.paprium,
                                    megasd: megasd::State::cold().into(),
                                };
                                Ok(())
                            }),
                        },
                        &mut old,
                    )?;
                    *current = Self {
                        mapper: old.mapper,
                        serial: old.serial,
                        flash: old.flash,
                        transport: old.transport,
                        pier_spi: old.pier_spi,
                        paprium: old.paprium,
                        megasd: old.megasd.into(),
                    };
                    Ok(())
                }),
            },
            self,
        )
    }

    #[must_use]
    pub const fn eeprom_deadline(&self) -> Option<u64> {
        self.serial.deadline
    }

    #[must_use]
    pub const fn megasd_pcm_hz(&self) -> u64 {
        self.megasd.cursor.hz
    }

    #[must_use]
    pub fn megasd_pcm_at(&self) -> Option<u64> {
        (self.megasd.cursor.hz != 0).then_some(self.megasd.cursor.at)
    }

    /// Pending MD+ completion edge, used to reject overdue File images.
    #[must_use]
    pub fn megasd_deadline(&self) -> Option<u64> {
        let command = if self.megasd.pending {
            self.megasd.completion_tick
        } else {
            u64::MAX
        };
        let edge = command.min(self.megasd.pcm_deadline());
        (edge != u64::MAX).then_some(edge)
    }

    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            mapper: Latches::reset(),
            serial: Serial::cold(),
            flash: flash::Mode::Array,
            transport: Transport::reset(),
            pier_spi: pier_spi::Spi::cold(),
            paprium: paprium::Paprium::reset(),
            megasd: megasd::State::cold(),
        }
    }
}

/// Immutable restore configuration derived from the original normalized image.
/// The extent is not serialized and does not change board/media identity.
#[derive(Clone, Copy)]
pub struct CartConfig {
    board: Board,
    image_bytes: usize,
    xband_offline: bool,
}

impl CartConfig {
    /// Original normalized input length, excluding compatibility zero fill.
    #[must_use]
    pub const fn image_bytes(&self) -> usize {
        self.image_bytes
    }

    fn prepare(board: Board, image: Image) -> Result<(Self, Vec<u8>), CartError> {
        board.check_image_size(image.bytes().len())?;
        if let Mapper::Codemasters2In1 { split } = board.mapper
            && image.bytes().len() <= split as usize
        {
            return Err(CartError::Board);
        }
        let config = Self {
            board,
            image_bytes: image.bytes().len(),
            xband_offline: false,
        };
        let mut rom = image.into_bytes();
        if board.mapper == Mapper::SsfWide8 {
            // Single-source compatibility policy (§6): only backing is padded.
            // Original length/identity stay unchanged; no execution guard is injected.
            let padded = config
                .bank_count()
                .checked_mul(mapper::WINDOW as usize)
                .ok_or(CartError::Board)?;
            rom.resize(padded, 0);
        }
        Ok((config, rom))
    }

    fn bank_count(&self) -> usize {
        self.image_bytes.div_ceil(mapper::WINDOW as usize)
    }
}

pub struct Cartridge {
    // Derived runtime deadline; rebuilt on restore, never serialized.
    output_change: u64,
    device_window: core::ops::Range<u32>,
    config: CartConfig,
    scalars: CartScalars,
    rom: Arc<[u8]>,
    writable: Option<MemBlock>,
    save: Option<MemBlock>,
    backup: Option<MemBlock>,
    transport: Option<MemBlock>,
    paprium: Option<paprium::Memory>,
    megasd_tracks: Box<[megasd::Track]>,
    /// Mega Net UART registers and both byte queues.
    meganet: Option<MemBlock>,
    xband_sram: Option<xband_asic::Sram>,
    /// The board's own cartridge edge. `Empty` unless it passes through.
    through: CartSlot,
    /// Session cheat patches consulted on ROM reads. Empty unless the
    /// host enabled cheats; never serialized (see top-cheats).
    cheats: top_cheats::Patches,
}

/// Durable backup memory a flash cartridge carries beside its save device.
/// Longest run [`Cartridge::rom_run`] resolves at once: one SH-2 cache line.
const ROM_RUN: u32 = 16;

const fn backup_len(mapper: Mapper) -> usize {
    match mapper {
        Mapper::EverDriveV2 => 0x8000,
        Mapper::EverDriveX | Mapper::EverDriveCdRam256 => 0x4_0000,
        Mapper::EverDrivePro => 0x80000,
        Mapper::MegaSdSsf2 => 0x4000,
        Mapper::EverDriveCdRam128 => 0x2_0000,
        Mapper::CdBackup(size) => size.bytes(),
        _ => 0,
    }
}

impl Cartridge {
    /// Builds a cartridge from normalized bytes and verified wiring. The
    /// caller supplies an instance path and incorporates image and board
    /// identity into the machine identity.
    ///
    /// For `Mapper::LockOn`, the combined backing has the base at offset 0,
    /// top at `0x200000` and optional UPMEM at `0x600000`.
    ///
    /// # Errors
    /// The board descriptor contains an invalid aperture, device or clock,
    /// or the image does not fit the specified writable ROM capacity.
    pub fn new(image: Image, board: Board, path: [u8; 4]) -> Result<Self, CartError> {
        if !valid_board(board) {
            return Err(CartError::Board);
        }
        let (config, rom) = CartConfig::prepare(board, image)?;
        let psram_bytes = board.psram_bytes.map(|bytes| bytes.get() as usize);
        let id = |key| MemId { path, key };
        let save = save_memory(board, id(2));
        let (save, xband_sram) = if board.mapper == Mapper::Xband {
            match save.map(xband_asic::Sram::from_block) {
                Some(Ok(sram)) => (None, Some(sram)),
                Some(Err(block)) => (Some(block), None),
                None => (None, None),
            }
        } else {
            (save, None)
        };
        let writable = if let Save::Flash(f) = board.save {
            let mut base = vec![0xff; f.bytes as usize];
            for (dst, src) in base
                .iter_mut()
                .take(if f.upper_rom {
                    f.aperture as usize
                } else {
                    f.bytes as usize
                })
                .zip(&rom)
            {
                *dst = *src;
            }
            Some(MemBlock::media_backed(id(1), base.into_boxed_slice()))
        } else {
            let limit = writable_address_limit(board.mapper);
            (limit != 0).then(|| {
                let mut base = rom.clone();
                if let Some(capacity) = psram_bytes {
                    base.resize(capacity, 0);
                }
                MemBlock::media_backed(id(1), base.into_boxed_slice())
            })
        };
        let backup_len = backup_len(board.mapper);
        let backup = (backup_len != 0).then(|| MemBlock::new(id(3), MemClass::Durable, backup_len));
        let transport = (board.md_plus
            || matches!(
                board.mapper,
                Mapper::EverDriveX | Mapper::EverDriveV2 | Mapper::EverDrivePro
            ))
        .then(|| MemBlock::new(id(4), MemClass::Volatile, TRANSPORT_LEN));
        let paprium = match board.mapper {
            Mapper::PapriumReplacement { sdram_bytes, .. } => {
                Some(paprium::Memory::new(path, &rom, sdram_bytes))
            }
            _ => None,
        };
        let meganet = (board.mapper == Mapper::MegaNet)
            .then(|| MemBlock::new(id(7), MemClass::Volatile, meganet::LEN));
        Ok(Self {
            output_change: u64::MAX,
            device_window: device_window(board),
            config,
            scalars: CartScalars {
                mapper: Latches::for_image(board.mapper, config.bank_count()),
                megasd: board
                    .megasd
                    .map_or(megasd::State::cold(), megasd::State::reset),
                ..CartScalars::power_on()
            },
            rom: rom.into(),
            writable,
            save,
            backup,
            transport,
            paprium,
            megasd_tracks: Box::new([]),
            meganet,
            xband_sram,
            through: CartSlot::Empty,
            cheats: top_cheats::Patches::new(),
        })
    }

    #[must_use]
    pub const fn board(&self) -> Board {
        self.config.board
    }

    /// Install the session's enabled cheat patches. Only the ROM part
    /// is consulted here, on cartridge reads; the session applies the
    /// RAM part itself. Passing an empty set restores the stock read
    /// path. A game on the XBAND edge takes the patches alone. Both lock-on
    /// units take them, since each answers in its own part of the map.
    pub fn set_cheats(&mut self, patches: top_cheats::Patches) {
        let shared = self.config.board.mapper != Mapper::Xband;
        match self.through.cart_mut() {
            Some(cart) if shared => {
                cart.set_cheats(patches.clone());
                self.cheats = patches;
            }
            Some(cart) => cart.set_cheats(patches),
            None => self.cheats = patches,
        }
    }

    /// The installed cheat patches, empty when cheats are off.
    #[must_use]
    pub fn cheats(&self) -> &top_cheats::Patches {
        &self.cheats
    }

    /// MD+ intent and diagnostic status for explicit `MegaSD` profiles.
    #[must_use]
    pub fn megasd_state(&self) -> Option<&megasd::State> {
        self.config.board.megasd.map(|_| &self.scalars.megasd)
    }

    /// Install immutable imported metadata for an explicit MD+ profile.
    /// Identity must already bind this projection via `Config::with_tracks`.
    /// This does not select a profile or attach Mega CD/MSU-MD hardware.
    ///
    /// # Errors
    /// Refuses another pack/projection, invalid extents or an absent profile.
    pub fn install_megasd_tracks(&mut self, tracks: &[megasd::Track]) -> Result<(), CartError> {
        let config = self.config.board.megasd.ok_or(CartError::Board)?;
        if !megasd::valid_tracks(config, tracks) {
            return Err(CartError::Board);
        }
        self.megasd_tracks = tracks.into();
        self.scalars.megasd.tracks_not_installed = false;
        Ok(())
    }

    /// Enable rational PCM timing for a prepared resident pack.
    ///
    /// # Errors
    /// Refuses missing metadata, unsupported clock ratios or a different saved clock.
    pub fn enable_megasd_pcm(&mut self, hz: u64, at: u64) -> Result<(), CartError> {
        if self.config.board.megasd.is_none()
            || self.scalars.megasd.tracks_not_installed
            || !matches!(hz, 161_079_525 | 159_610_272)
            || (self.scalars.megasd.cursor.hz != 0 && self.scalars.megasd.cursor.hz != hz)
        {
            return Err(CartError::Board);
        }
        let cursor = &mut self.scalars.megasd.cursor;
        if cursor.hz == 0 {
            cursor.hz = hz;
            cursor.at = at;
            if self.scalars.megasd.fade_sectors != 0 {
                self.scalars.megasd.fade_start_tick = at;
            }
        }
        self.refresh_output_change();
        Ok(())
    }

    /// Advances only the PCM cursor/envelope; command effects remain scheduler-owned.
    pub fn advance_megasd_pcm(&mut self, at: u64) {
        if self.config.board.megasd.is_some() {
            self.scalars.megasd.advance_pcm(at);
            self.refresh_output_change();
        }
    }

    /// PRO D11's output to the composition's cartridge/expansion select.
    #[must_use]
    pub fn aperture_swapped(&self) -> bool {
        self.scalars.mapper.swapped(self.config.board.mapper)
    }

    /// Cartridge-supplied acknowledge outside the normal cartridge aperture.
    #[must_use]
    pub fn acknowledges(&self, address: u32) -> bool {
        self.cd_ram_id().is_some() && address == 0xc0_0022
    }

    fn cd_ram_id(&self) -> Option<u16> {
        match self.config.board.mapper {
            Mapper::EverDriveCdRam128 => Some(0x0404),
            Mapper::EverDriveCdRam256 => Some(0x0505),
            _ => None,
        }
    }

    // Gate array §8 (crates/top-mcd/src/gate.rs). The retail board
    // drives D7..0 only. Its data and write latch share the flash
    // boards' storage mechanics, but its ID, /DTACK and readback differ.
    fn read_cd_ram(&self, addr: u32) -> Option<(u16, u16)> {
        let retail = matches!(self.config.board.mapper, Mapper::CdBackup(_));
        let id = match self.config.board.mapper {
            Mapper::CdBackup(size) => u16::from(size.id()),
            _ => self.cd_ram_id()?,
        };
        let data = match addr {
            0x40_0000..=0x5f_ffff if retail || addr < 0x50_0000 => id,
            0x60_0000..=0x6f_ffff => {
                let ram = self.backup.as_ref()?;
                let index = ((addr - 0x60_0000) as usize / 2) % ram.len();
                u16::from(ram.get(index)?)
            }
            0x70_0000..=0x7f_ffff if retail => u16::from(self.scalars.mapper.control),
            _ => return Some((0, 0)),
        };
        Some((data, if retail { 0x00ff } else { 0xffff }))
    }

    fn write_cd_ram(&mut self, beat: Beat) {
        if !beat.low() {
            return;
        }
        match beat.addr {
            0x60_0000..=0x6f_ffff if self.scalars.mapper.control & 1 != 0 => {
                if let Some(ram) = &mut self.backup {
                    let index = ((beat.addr - 0x60_0000) as usize / 2) % ram.len();
                    let _ = ram.set(index, beat.low_byte());
                }
            }
            0x70_0000..=0x7f_ffff => self.scalars.mapper.control = beat.low_byte() & 1,
            _ => {}
        }
    }

    #[must_use]
    pub const fn jcart_th(&self) -> bool {
        self.scalars.mapper.th
    }

    /// Supplies the active-low pad values for each shared TH level. Pad
    /// protocol and timeout state are owned by the controller devices.
    pub fn jcart_pad(&mut self, port: usize, th_low: u8, th_high: u8) {
        if let Some(pad) = [
            &mut self.scalars.mapper.pad_one,
            &mut self.scalars.mapper.pad_two,
        ]
        .into_iter()
        .nth(port)
        {
            *pad = [th_low & 0x3f, th_high & 0x3f];
        }
    }

    /// Console reset keeps retained arrays and powered EEPROM state.
    pub fn reset(&mut self) {
        if let Some(cart) = self.through.cart_mut() {
            cart.reset();
        }
        self.scalars.mapper = self
            .scalars
            .mapper
            .after_reset(self.config.board.mapper, self.config.bank_count());
        self.scalars.serial.mux_rom = true;
        self.scalars.flash = flash::Mode::Array;
        self.scalars.transport = Transport::reset();
        let pcm_hz = self.scalars.megasd.cursor.hz;
        self.scalars.megasd = self
            .config
            .board
            .megasd
            .map_or(megasd::State::cold(), megasd::State::reset);
        self.scalars.megasd.cursor.hz = pcm_hz;
        if let Some(config) = self.config.board.megasd {
            self.scalars.megasd.tracks_not_installed =
                !megasd::valid_tracks(config, &self.megasd_tracks);
        }
        self.refresh_output_change();
        if let Some(mem) = &mut self.transport {
            let _ = mem.fill(0, mem.len(), 0);
        }
        if let Some(mem) = &mut self.paprium {
            self.scalars.paprium = paprium::Paprium::reset();
            mem.seed_shared(&self.rom);
        }
    }

    /// Returns the persisted byte representation. For flash this is the
    /// selected save span, while snapshots also track other programmed cells.
    #[must_use]
    pub fn export_save(&self) -> &[u8] {
        if let Save::Flash(f) = self.config.board.save {
            return self
                .writable
                .as_ref()
                .and_then(|m| m.bytes().get(f.save_start as usize..=f.save_end as usize))
                .unwrap_or_default();
        }
        if let Some(save) = self.save_block().filter(|m| m.class() == MemClass::Durable) {
            return save.bytes();
        }
        self.backup.as_ref().map_or(&[], MemBlock::bytes)
    }

    /// Imports a complete save byte array through the page write barrier.
    ///
    /// # Errors
    /// The byte count differs from the configured save geometry.
    pub fn import_save(&mut self, bytes: &[u8]) -> Result<(), CartError> {
        if bytes.len() != self.export_save().len() {
            return Err(CartError::SaveLength);
        }
        if let Save::Flash(f) = self.config.board.save {
            if let Some(mem) = self.writable.as_mut() {
                let _ = mem.write(f.save_start as usize, bytes);
            }
        } else if let Some(mem) = self
            .xband_sram
            .as_mut()
            .map(xband_asic::Sram::block_mut)
            .or(self.save.as_mut())
            .filter(|m| m.class() == MemClass::Durable)
            .or(self.backup.as_mut())
        {
            let _ = mem.write(0, bytes);
        }
        Ok(())
    }

    /// Encodes all programmed NOR cells, including ones outside the
    /// declared raw save span. The frontend associates the patch with the
    /// corresponding base image identity.
    #[must_use]
    pub fn export_flash_patch(&self) -> Option<Vec<u8>> {
        match self.config.board.save {
            Save::Flash(_) => self.writable.as_ref()?.export_media_patch(),
            _ => None,
        }
    }

    /// Imports a canonical NOR patch for a known matching base image.
    ///
    /// # Errors
    /// The board lacks NOR flash or the patch is invalid.
    pub fn import_flash_patch(&mut self, patch: &[u8]) -> Result<(), StateError> {
        if matches!(self.config.board.save, Save::Flash(_))
            && let Some(mem) = &mut self.writable
        {
            return mem.import_media_patch(patch);
        }
        Err(StateError::Layout)
    }

    /// Exposes backup RAM when a board also has a separate parallel save.
    #[must_use]
    pub fn export_backup(&self) -> Option<&[u8]> {
        self.backup.as_ref().map(MemBlock::bytes)
    }

    /// # Errors
    /// The board lacks backup RAM or the byte count differs from capacity.
    pub fn import_backup(&mut self, bytes: &[u8]) -> Result<(), CartError> {
        let mem = self
            .backup
            .as_mut()
            .filter(|mem| mem.len() == bytes.len())
            .ok_or(CartError::SaveLength)?;
        let _ = mem.write(0, bytes);
        Ok(())
    }

    #[must_use]
    pub fn everdrive_led(&self) -> bool {
        matches!(
            self.config.board.mapper,
            Mapper::EverDriveX | Mapper::EverDriveV2 | Mapper::EverDrivePro
        ) && self.scalars.mapper.control & 0x10 != 0
    }

    #[must_use]
    pub fn everdrive_x_32x_mode(&self) -> bool {
        matches!(
            self.config.board.mapper,
            Mapper::EverDriveX | Mapper::EverDriveV2
        ) && self.scalars.mapper.control & 0x40 != 0
    }

    /// The composition can route window 7 to a `MegaSD` PCM peer.
    #[must_use]
    pub fn megasd_pcm_selected(&self) -> bool {
        self.config.board.mapper == Mapper::MegaSdSsf2 && self.scalars.mapper.megasd_pcm()
    }

    pub fn peer_push(&mut self, byte: u8) -> bool {
        self.transport
            .as_mut()
            .is_some_and(|mem| self.scalars.transport.push_rx(mem, byte))
    }

    pub fn peer_pop(&mut self) -> Option<u8> {
        self.scalars.transport.pop_tx(self.transport.as_mut()?)
    }

    pub fn peer_clear_busy(&mut self, mask: u8) {
        self.scalars.transport.clear_busy(mask);
    }

    pub fn peer_game_mode(&mut self, game: bool) {
        self.scalars.transport.game_mode = game;
    }

    /// Whether this board carries the Mega Net modem UART.
    #[must_use]
    pub const fn has_meganet(&self) -> bool {
        self.meganet.is_some()
    }

    /// Queue bytes from the modem for the guest; returns how many fitted.
    /// The host calls this between fields, never during one.
    pub fn meganet_push_rx(&mut self, bytes: &[u8]) -> usize {
        self.meganet
            .as_mut()
            .map_or(0, |mem| meganet::push_rx(mem, bytes))
    }

    /// Free space in the Mega Net receive queue.
    #[must_use]
    pub fn meganet_rx_free(&self) -> usize {
        self.meganet.as_ref().map_or(0, meganet::rx_free)
    }

    /// Move the bytes the guest wrote to the UART to `out`.
    pub fn meganet_take_tx(&mut self, out: &mut Vec<u8>) {
        if let Some(mem) = &mut self.meganet {
            meganet::take_tx(mem, out);
        }
    }

    /// Drive the modem's data-carrier-detect line (MSR bit 7).
    pub fn meganet_set_carrier(&mut self, carrier: bool) {
        if let Some(mem) = &mut self.meganet {
            meganet::set_carrier(mem, carrier);
        }
    }

    pub fn take_menu_strobe(&mut self) -> bool {
        core::mem::replace(&mut self.scalars.transport.menu_strobe, false)
    }

    #[must_use]
    pub const fn pending_spi(&self) -> Option<(u16, u8)> {
        match self.scalars.transport.spi_tx {
            Some(data) => Some((data, self.scalars.transport.spi_flags)),
            None => None,
        }
    }

    pub fn peer_spi_complete(&mut self, received: u16, sdhc: bool) {
        self.scalars.transport.spi_tx = None;
        self.scalars.transport.spi_rx = received;
        self.scalars.transport.sdhc = sdhc;
    }

    /// Starts service of a submitted Paprium replacement command and sets
    /// both busy bits. The peer schedules this and completion in emulated time.
    pub fn paprium_take_command(&mut self) -> Option<u16> {
        self.scalars.paprium.take_command(self.paprium.as_mut()?)
    }

    /// Completes service, applies the defined mapper commands, and publishes
    /// the response. The compatibility handshake always responds with $00FF.
    pub fn paprium_complete(&mut self, response: u16) -> bool {
        self.paprium
            .as_mut()
            .is_some_and(|mem| self.scalars.paprium.complete(response, mem))
    }

    /// Shared command arguments and data for a deterministic peer.
    #[must_use]
    pub fn paprium_shared(&self) -> Option<&[u8]> {
        Some(self.paprium.as_ref()?.shared.bytes())
    }

    /// Writes shared data through the checkpoint write barrier.
    pub fn paprium_write_shared(&mut self, offset: usize, data: &[u8]) -> bool {
        self.paprium
            .as_mut()
            .is_some_and(|mem| mem.shared.write(offset, data))
    }

    /// Supplies replacement SDRAM contents, for example while servicing DMA.
    pub fn paprium_write_sdram(&mut self, offset: usize, data: &[u8]) -> bool {
        self.paprium
            .as_mut()
            .is_some_and(|mem| mem.sdram.write(offset, data))
    }

    /// Sets the source byte address for subsequent SDRAM aperture reads.
    pub fn paprium_set_pointer(&mut self, address: u32) -> bool {
        if self.paprium.is_none() {
            return false;
        }
        self.scalars.paprium.set_pointer(address);
        true
    }

    #[must_use]
    pub const fn md_plus_command(&self) -> Option<u16> {
        self.scalars.transport.command
    }

    pub fn md_plus_ack(&mut self, response: u16) {
        self.scalars.transport.ack_command(response);
    }

    #[must_use]
    pub fn md_plus_buffer(&self) -> Option<&[u8]> {
        self.config.board.md_plus.then_some(())?;
        self.transport.as_ref()?.bytes().get(BUFFER..)
    }

    pub fn md_plus_write_buffer(&mut self, offset: usize, data: &[u8]) -> bool {
        self.config.board.md_plus
            && offset
                .checked_add(data.len())
                .is_some_and(|end| end <= 2048)
            && self
                .transport
                .as_mut()
                .is_some_and(|mem| mem.write(BUFFER + offset, data))
    }

    /// Within the normal cartridge aperture, reads outside this word-aligned
    /// range have immutable, linear ROM backing for the board's lifetime.
    #[must_use]
    pub fn device_window(&self) -> core::ops::Range<u32> {
        debug_assert_eq!(self.device_window, self.fresh_device_window());
        self.device_window.clone()
    }

    /// Whether ROM reads can be affected by an active cheat.
    #[must_use]
    pub fn rom_patched(&self) -> bool {
        !self.cheats.rom_is_empty() || self.through.cart().is_some_and(Self::rom_patched)
    }

    /// Borrow immutable storage for a ROM-only beat at this bus address.
    /// Keep the entire parallel-save window on the device path even while
    /// disabled. A latch write can change either lane there at its effect
    /// edge, but cannot change the backing of an eligible beat.
    #[must_use]
    pub fn linear_rom(&self, addr: u32) -> Option<LinearRom<'_>> {
        (addr < APERTURE && !self.device_window().contains(&addr)).then_some(LinearRom {
            bytes: &self.rom,
            mask: self.config.board.rom_mask,
            cheats: (!self.cheats.rom_is_empty()).then_some(&self.cheats),
        })
    }

    /// The bytes of an aligned run that is nothing but stored ROM right now, or
    /// `None` when any of it needs [`Self::read_driven`].
    ///
    /// A run can be one bus beat or a whole SH-2 cache line. The bank and save
    /// latches are read here on every call, so there is no resolved mapping to
    /// keep in step with their writes.
    ///
    /// The general path keeps every other case:
    /// - a run that is unaligned, longer than [`ROM_RUN`], or outside the
    ///   cartridge aperture;
    /// - a mapper other than linear, standard SSF or wide SSF;
    /// - a board with a device of its own: J-Cart, `MegaSD`, writable ROM, a
    ///   command transport (MD+ and MSU), Paprium or a modem;
    /// - a cartridge plugged into this one;
    /// - an active ROM cheat;
    /// - an open parallel save aperture anywhere in the 16-byte line, and the
    ///   whole upper 2 MiB of a serial save board;
    /// - a flash save board;
    /// - an address past the end of the image.
    #[must_use]
    #[inline]
    pub fn rom_run(&self, addr: u32, len: u32) -> Option<&[u8]> {
        let board = &self.config.board;
        if !len.is_power_of_two()
            || len > ROM_RUN
            || addr & (len - 1) != 0
            || addr >= APERTURE
            || board.rom_mask & (len - 1) != len - 1
            || !matches!(
                board.mapper,
                Mapper::Linear | Mapper::Ssf | Mapper::SsfWide8
            )
            || board.jcart
            || board.megasd.is_some()
            || self.writable.is_some()
            || self.transport.is_some()
            || self.paprium.is_some()
            || self.meganet.is_some()
            || self.through.cart().is_some()
            || !self.cheats.rom_is_empty()
        {
            return None;
        }
        match board.save {
            Save::None => {}
            Save::Parallel(save) => {
                // Both bounds are widened to whole runs of the largest size.
                if (addr | (ROM_RUN - 1)) >= save.start
                    && (addr & !(ROM_RUN - 1)) <= (save.end | 1)
                    && self.parallel_open(save)
                {
                    return None;
                }
            }
            // Every supported serial wiring leaves the first 2 MiB to ROM.
            Save::Eeprom(_) if addr < 0x20_0000 => {}
            Save::Eeprom(_) | Save::Flash(_) => return None,
        }
        // The banks are far larger than a run and aligned to their own size,
        // so the first byte's mapping holds for all of it.
        let physical = self
            .scalars
            .mapper
            .rom_index(board.mapper, addr, self.rom.len())?;
        let start = (physical & board.rom_mask) as usize;
        self.rom.get(start..start + len as usize)
    }

    /// Current parallel SRAM enable and write permission, without a port read.
    #[must_use]
    pub fn debug_sram_gate(&self) -> (bool, bool) {
        let board = self.config.board;
        match board.save {
            Save::Parallel(save) if save.kind == ParallelKind::Sram => {
                self.scalars.mapper.save_gate(board, save.gate)
            }
            _ => (false, false),
        }
    }

    fn parallel_open(&self, save: ParallelSave) -> bool {
        self.scalars
            .mapper
            .save_gate(self.config.board, save.gate)
            .0
    }

    /// Immutable backing for a window whose addresses the caller has certified
    /// with `device_window` and its board decode. This is not a mapper read.
    #[must_use]
    pub fn shared_rom(&self) -> (Arc<[u8]>, u32) {
        (Arc::clone(&self.rom), self.config.board.rom_mask)
    }

    /// Normalized cartridge image bytes in file order, excluding mapper padding.
    #[must_use]
    pub fn debug_rom(&self) -> &[u8] {
        &self.rom[..self.config.image_bytes()]
    }

    fn save_block(&self) -> Option<&MemBlock> {
        self.xband_sram
            .as_ref()
            .map(xband_asic::Sram::block)
            .or(self.save.as_ref())
    }

    fn save_block_mut(&mut self) -> Option<&mut MemBlock> {
        self.xband_sram
            .as_mut()
            .map(xband_asic::Sram::block_mut)
            .or(self.save.as_mut())
    }

    /// Physical SRAM bytes in chip order, independent of lane wiring and save gates.
    #[must_use]
    pub fn debug_sram(&self) -> Option<&[u8]> {
        match self.config.board.save {
            Save::Parallel(save) if save.kind == ParallelKind::Sram => {
                self.save_block().map(MemBlock::bytes)
            }
            _ => None,
        }
    }

    /// Physical byte of this cartridge's debugger SRAM visible to an
    /// instruction fetch, with the current mapper, gate and lane selection.
    #[must_use]
    pub fn debug_sram_offset(&self, address: u32) -> Option<usize> {
        let bus = address & !1;
        if self.selected_unit(bus).is_some() || self.debug_port(address) {
            return None;
        }
        let lane = self.logical_address(bus)? | (address & 1);
        let (save, _) = self.parallel(lane)?;
        (save.kind == ParallelKind::Sram).then(|| save.index(lane))?
    }

    /// Debug parallel-SRAM byte write through the write barrier. `None`
    /// when no parallel SRAM is fitted (absent, flash or EEPROM save), or
    /// the offset is outside it; `Some(false)` on a no-op.
    pub fn debug_set_sram_byte(&mut self, offset: usize, value: u8) -> Option<bool> {
        let Save::Parallel(save) = self.config.board.save else {
            return None;
        };
        if save.kind != ParallelKind::Sram {
            return None;
        }
        let mem = self.save_block_mut()?;
        if offset >= mem.len() {
            return None;
        }
        if mem.bytes()[offset] == value {
            return Some(false);
        }
        let _ = mem.set(offset, value);
        Some(true)
    }

    /// Whether a strobed lane selects persistent cartridge storage.
    /// This query uses the current mapper state at the effect edge.
    #[must_use]
    pub fn selects_save(&self, req: &CycleReq) -> bool {
        let Some(beat) = Beat::new(req) else {
            return false;
        };
        if let Some(unit) = self.selected_unit(beat.addr) {
            return !self.selector_write(beat, req) && unit.selects_save(req);
        }
        if matches!(self.config.board.mapper, Mapper::CdBackup(_)) {
            return beat.low()
                && (0x60_0000..=0x6f_ffff).contains(&beat.addr)
                && (!req.kind.is_write() || self.scalars.mapper.control & 1 != 0);
        }
        if beat.time_port() {
            return req.kind.is_write()
                && matches!(self.config.board.mapper, Mapper::PierSolar { .. })
                && beat.addr == 0xa1_3008
                && beat.low();
        }
        let Some(addr) = self.logical_address(beat.addr) else {
            return false;
        };
        let beat = Beat { addr, ..beat };
        match self.config.board.save {
            Save::Parallel(_) => [(addr, beat.high()), (addr + 1, beat.low())]
                .into_iter()
                .any(|(lane, strobed)| {
                    strobed
                        && self
                            .parallel(lane)
                            .is_some_and(|(save, _)| save.index(lane).is_some())
                }),
            Save::Flash(f) => f.translate(addr, self.scalars.mapper.flash_bank).is_some(),
            Save::Eeprom(e) => {
                if req.kind.is_write() {
                    Self::serial_lines(e.wiring, beat, &self.scalars.serial).is_some()
                } else {
                    self.serial_drive(addr).1 & beat.mask != 0
                }
            }
            Save::None => [(addr, beat.high()), (addr + 1, beat.low())]
                .into_iter()
                .any(|(lane, strobed)| {
                    strobed
                        && self
                            .scalars
                            .mapper
                            .banked_save(self.config.board.mapper, lane)
                            .is_some()
                }),
        }
    }

    /// The emulator-only wide SSF board can drive its standard odd-lane
    /// SRAM through the 32X native window while the adapter hides ROM.
    #[must_use]
    pub fn selects_wide_ssf_32x_sram(&self, req: &CycleReq) -> bool {
        self.config.board.mapper == Mapper::SsfWide8
            && matches!(
                self.config.board.save,
                Save::Parallel(ParallelSave {
                    kind: ParallelKind::Sram,
                    lane: Lane::Odd,
                    gate: SaveGate::Standard { .. },
                    ..
                })
            )
            && self.selects_save(req)
    }

    /// Would a byte peek reach a peripheral or a read-triggered mapper window?
    /// The debugger can sample ordinary storage without issuing that read.
    #[must_use]
    pub fn debug_port(&self, address: u32) -> bool {
        let bus = address & !1;
        if let Some(unit) = self.selected_unit(bus) {
            return unit.debug_port(address);
        }
        if self.config.board.megasd.is_some()
            && self.scalars.megasd.overlay
            && (0x03_f7f6..=0x03_fffe).contains(&bus)
        {
            return true;
        }
        if bus >= 0xa0_0000 || mapper::pier_read_select(self.config.board.mapper, bus) {
            return true;
        }
        if self.config.board.mapper == Mapper::Xband && (0x3a_0000..0x3c_0000).contains(&bus) {
            return true;
        }
        if self.meganet.is_some() && meganet::register(bus | 1).is_some() {
            return true;
        }
        let Some(addr) = self.logical_address(bus) else {
            return false;
        };
        self.selected_read_port(addr)
    }

    // A read-triggered mapper window can still supply ROM. Only classify
    // the peripheral that actually drives this decoded address here.
    fn selected_read_port(&self, addr: u32) -> bool {
        self.config.board.jcart && (0x38_0000..APERTURE).contains(&addr)
            || self.serial_drive(addr).1 != 0
            || self.paprium.is_some() && self.scalars.paprium.selects_sdram(addr)
            || self.transport.as_ref().is_some_and(|mem| {
                self.scalars
                    .transport
                    .read_overlay(self.config.board, addr, mem)
                    .is_some()
            })
    }

    /// Pure, bit-accurate sample. Advance device deadlines before sampling
    /// and call `apply` once at the bus effect edge.
    #[must_use]
    pub fn read_driven(&self, req: &CycleReq, effect: Time) -> Driven {
        let Some(beat) = Beat::new(req).filter(|_| !req.kind.is_write()) else {
            return Driven::OPEN;
        };
        if let Some(driven) = self.read_xband(beat, req) {
            return driven;
        }
        if let Some(unit) = self.selected_unit(beat.addr) {
            return unit.read_driven(req, effect);
        }
        let (data, mask) = if let Some(word) = self
            .config
            .board
            .megasd
            .and_then(|_| self.scalars.megasd.read(beat.addr))
        {
            word
        } else if let Some(word) = self.read_cd_ram(beat.addr) {
            word
        } else if beat.time_port() {
            self.read_time(beat, effect.edge)
        } else if let Some(addr) = self.logical_address(beat.addr) {
            self.read_selected(addr)
        } else if beat.addr < 2 * APERTURE && self.config.board.mapper == Mapper::Flatmap64 {
            let [high, low] = [beat.addr, beat.addr + 1].map(|addr| {
                self.rom
                    .get((addr & self.config.board.rom_mask) as usize)
                    .copied()
            });
            (
                u16::from_be_bytes([high.unwrap_or(0), low.unwrap_or(0)]),
                u16::from_be_bytes([high.map_or(0, |_| 0xff), low.map_or(0, |_| 0xff)]),
            )
        } else {
            (0, 0)
        };
        Driven::from_word(beat, data, mask)
    }

    fn read_time(&self, beat: Beat, edge: u64) -> (u16, u16) {
        if let Some(mem) = &self.transport
            && let Some(word) =
                self.scalars
                    .transport
                    .read_port(beat.addr, self.config.board, edge, mem)
        {
            return word;
        }
        match self.config.board.mapper {
            Mapper::PierSolar { .. } if beat.addr == 0xa1_300a => {
                (u16::from(self.scalars.pier_spi.output), 1)
            }
            Mapper::EverDrivePro if beat.addr == 0xa1_30d8 => self
                .indirect_read()
                .map_or((0, 0), |b| (u16::from(b), 0xff)),
            Mapper::Radica64 | Mapper::Radica128 => (0xffff, 0xffff),
            Mapper::Multicart1800 { menu } if beat.word() => (u16::from(menu), 0xffff),
            Mapper::Sf004 => (u16::from(self.scalars.mapper.sf_readback()), 0xffff),
            _ => (0, 0),
        }
    }

    fn read_selected(&self, addr: u32) -> (u16, u16) {
        if let Some(mem) = &self.meganet
            && (meganet::FIRST..APERTURE).contains(&addr)
        {
            // Only the odd lane of the decoded registers is driven.
            return meganet::register(addr | 1).map_or((0, 0), |index| {
                (u16::from(meganet::read(mem, index)), 0x00ff)
            });
        }
        if let Some(mem) = &self.transport
            && let Some(word) = self
                .scalars
                .transport
                .read_overlay(self.config.board, addr, mem)
        {
            return word;
        }
        if self.config.board.mapper == Mapper::Sf001 && self.scalars.mapper.control & 0x40 != 0 {
            return (0, 0);
        }
        let serial = self.serial_drive(addr);
        if self.config.board.jcart && (0x38_0000..APERTURE).contains(&addr) {
            let m = self.scalars.mapper;
            let [first, second] =
                [m.pad_one, m.pad_two].map(|pad| u16::from(pad[usize::from(m.th)]));
            return (
                first | (u16::from(m.th) << 6) | (second << 8) | serial.0,
                0x7f7f | serial.1,
            );
        }
        if serial.1 != 0 {
            return serial;
        }
        let replacement = (!self.cheats.rom_is_empty())
            .then(|| self.cheats.rom_word(addr))
            .flatten()
            .map(u16::to_be_bytes);
        let hi = self.read_byte(addr, replacement.map(|bytes| bytes[0]));
        let lo = self.read_byte(addr + 1, replacement.map(|bytes| bytes[1]));
        let data = u16::from_be_bytes([hi.unwrap_or(0), lo.unwrap_or(0)]);
        let mask = u16::from_be_bytes([hi.map_or(0, |_| 0xff), lo.map_or(0, |_| 0xff)]);
        match self.data_poll(addr) {
            Some((lane, status)) => ((data & !lane) | status, mask & !(lane & 0x7f7f)),
            None => (data, mask),
        }
    }

    /// The byte lane of a parallel EEPROM with a write pending, and the
    /// polling bit it drives there. The other pins of the lane float.
    fn data_poll(&self, addr: u32) -> Option<(u16, u16)> {
        let (save, _) = self
            .parallel(addr)
            .filter(|(save, _)| save.kind == ParallelKind::ParallelEeprom)?;
        let high = self.scalars.serial.data_poll()?;
        let lane = if save.lane == Lane::Even {
            0xff00
        } else {
            0x00ff
        };
        Some((lane, if high { lane & 0x8080 } else { 0 }))
    }

    fn serial_drive(&self, addr: u32) -> (u16, u16) {
        let Save::Eeprom(e) = self.config.board.save else {
            return (0, 0);
        };
        let bit = match e.wiring {
            Wiring::Sega if (0x20_0000..APERTURE).contains(&addr) => 1,
            Wiring::Ea if (0x20_0000..APERTURE).contains(&addr) => 0x80,
            Wiring::Acclaim16 if (0x20_0000..APERTURE).contains(&addr) => 2,
            Wiring::Acclaim32
                if (0x20_0000..0x30_0000).contains(&addr) && !self.scalars.serial.mux_rom =>
            {
                1
            }
            Wiring::Codemasters if (0x38_0000..APERTURE).contains(&addr) => 0x80,
            _ => 0,
        };
        (if self.scalars.serial.line() { bit } else { 0 }, bit)
    }

    fn logical_address(&self, addr: u32) -> Option<u32> {
        if self.config.board.mapper == Mapper::Xband {
            return xband::logical_address(self.scalars.mapper.xband_asic(), addr);
        }
        if self.aperture_swapped() {
            addr.checked_sub(APERTURE).filter(|&a| a < APERTURE)
        } else {
            let end = match self.config.board.save {
                Save::Flash(f) if f.upper_rom => 2 * APERTURE,
                Save::Flash(f) => f.aperture.max(APERTURE),
                _ => APERTURE,
            };
            (addr < end).then_some(addr)
        }
    }

    fn parallel(&self, addr: u32) -> Option<(ParallelSave, bool)> {
        let Save::Parallel(p) = self.config.board.save else {
            return None;
        };
        if matches!(self.config.board.mapper, Mapper::LockOn { .. })
            && (addr < 0x20_0000 || (addr >= 0x30_0000 && self.scalars.mapper.control & 1 != 0))
        {
            return None;
        }
        let (enabled, writable) = self.scalars.mapper.save_gate(self.config.board, p.gate);
        (enabled && p.aperture(addr)).then_some((p, writable))
    }

    fn read_byte(&self, addr: u32, replacement: Option<u8>) -> Option<u8> {
        if let Some(mem) = &self.paprium {
            return self.scalars.paprium.read(addr, mem, || {
                self.mapped_rom(addr & self.config.board.rom_mask, replacement)
            });
        }
        if let Some((p, _)) = self.parallel(addr) {
            if let Some(index) = p.index(addr) {
                return self.save_block()?.get(index);
            }
            if !p.other_lane_rom {
                return None;
            }
        }
        if let Save::Flash(f) = self.config.board.save {
            if let Some(physical) = f.translate(addr, self.scalars.mapper.flash_bank) {
                return self
                    .scalars
                    .flash
                    .read(physical, f, self.writable.as_ref()?);
            }
            return (f.upper_rom && addr >= APERTURE)
                .then(|| {
                    self.rom
                        .get((addr & self.config.board.rom_mask) as usize)
                        .map(|&byte| replacement.unwrap_or(byte))
                })
                .flatten();
        }
        if let Some(offset) = self
            .scalars
            .mapper
            .banked_save(self.config.board.mapper, addr)
        {
            return self.backup.as_ref()?.get(offset as usize);
        }
        self.mapped_rom(self.program_index(addr)?, replacement)
    }

    fn program_index(&self, addr: u32) -> Option<u32> {
        let board = self.config.board;
        let index = self
            .scalars
            .mapper
            .rom_index(board.mapper, addr, self.rom.len())?;
        Some(index & board.rom_mask)
    }

    fn mapped_rom(&self, index: u32, replacement: Option<u8>) -> Option<u8> {
        let index = index as usize;
        self.writable
            .as_ref()
            .and_then(|m| m.get(index))
            .or_else(|| self.rom.get(index).map(|&byte| replacement.unwrap_or(byte)))
    }

    fn indirect_read(&self) -> Option<u8> {
        let addr = self.scalars.transport.indirect & 0x7fff_ffff;
        match addr {
            0..=0x00ff_ffff => self.mapped_rom(addr, None),
            0x0100_0000..=0x0107_ffff if matches!(self.config.board.save, Save::Parallel(_)) => {
                self.save.as_ref()?.get((addr - 0x0100_0000) as usize)
            }
            0x0108_0000..=0x010f_ffff => self.backup.as_ref()?.get((addr - 0x0108_0000) as usize),
            _ => None,
        }
    }

    fn indirect_write(&mut self, byte: u8) {
        let addr = self.scalars.transport.indirect;
        let memory = match addr {
            0x8000_0000..=0x80ff_ffff => self.writable.as_mut().map(|m| (m, addr - 0x8000_0000)),
            0x8100_0000..=0x8107_ffff if matches!(self.config.board.save, Save::Parallel(_)) => {
                self.save.as_mut().map(|m| (m, addr - 0x8100_0000))
            }
            0x8108_0000..=0x810f_ffff => self.backup.as_mut().map(|m| (m, addr - 0x8108_0000)),
            _ => None,
        };
        if let Some((mem, index)) = memory {
            let _ = mem.set(index as usize, byte);
        }
        self.scalars.transport.inc_address();
    }

    /// Applies the target effect exactly once per completed bus beat.
    pub fn apply(&mut self, req: &CycleReq, effect: Time) {
        let _ = self.apply_with_sram_report(req, effect);
    }

    /// Apply a completed bus beat and report a write to parallel save RAM,
    /// including a write that stores the existing byte.
    pub fn apply_with_sram_report(&mut self, req: &CycleReq, effect: Time) -> bool {
        let Some(beat) = Beat::new(req) else {
            return false;
        };
        if !self.selector_write(beat, req)
            && self.selects_through(beat.addr)
            && let Some(unit) = self.through.cart_mut()
        {
            let wrote = unit.apply_with_sram_report(req, effect);
            if req.kind.is_write() {
                self.refresh_output_change();
            }
            return wrote;
        }
        if req.kind.is_write() && self.config.board.megasd.is_some() {
            self.scalars.megasd.advance_pcm(effect.edge);
            let handled = self.scalars.megasd.write(beat, effect.edge);
            self.refresh_output_change();
            if handled {
                return false;
            }
        }
        if let (Mapper::PapriumReplacement { cpu, .. }, Some(mem)) =
            (self.config.board.mapper, &mut self.paprium)
        {
            if req.kind.is_write() {
                self.scalars.paprium.write(beat, req.master == cpu, mem);
            } else if req.master == cpu {
                self.scalars.paprium.read_effect(beat.addr);
            }
            return false;
        }
        if !req.kind.is_write() {
            if beat.low()
                && let Some(mem) = &mut self.meganet
                && let Some(index) = meganet::register(beat.addr | 1)
            {
                meganet::read_effect(mem, index);
            }
            self.scalars
                .mapper
                .read_effect(self.config.board.mapper, beat);
            if let Some(mem) = &mut self.transport {
                self.scalars
                    .transport
                    .read_effect(beat, self.config.board, mem);
            }
        } else if matches!(self.config.board.mapper, Mapper::CdBackup(_))
            || self.cd_ram_id().is_some()
        {
            self.write_cd_ram(beat);
        } else if beat.time_port() {
            self.write_time(beat);
            if matches!(self.config.board.mapper, Mapper::LockOnUnit { .. })
                && let Some(top) = self.through.cart_mut()
            {
                // `/TIME` reaches both units, so the save latch stays with
                // the cartridge that owns the save.
                top.apply(req, effect);
            }
        } else {
            if self.config.board.mapper == Mapper::Xband && self.through.cart().is_some() {
                self.scalars.mapper.select_xband_game(beat);
            }
            self.scalars.mapper.write(self.config.board.mapper, beat);
            if let Some(addr) = self.logical_address(beat.addr) {
                return self.write_selected(Beat { addr, ..beat }, effect.edge);
            }
        }
        false
    }

    fn write_time(&mut self, beat: Beat) {
        if self.config.board.mapper == Mapper::SsfWide8 {
            self.scalars
                .mapper
                .write_wide(beat, self.config.bank_count());
        } else {
            self.scalars.mapper.write(self.config.board.mapper, beat);
        }
        if matches!(self.config.board.mapper, Mapper::PierSolar { .. })
            && beat.addr == 0xa1_3008
            && beat.low()
            && let Some(mem) = &mut self.save
        {
            self.scalars.pier_spi.drive(beat.low_byte(), mem);
        }
        if let Some(mem) = &mut self.transport {
            self.scalars
                .transport
                .write_port(beat, self.config.board, mem);
        }
        if self.config.board.mapper == Mapper::EverDrivePro && beat.addr == 0xa1_30d8 && beat.low()
        {
            self.indirect_write(beat.low_byte());
        }
        if let Save::Flash(f) = self.config.board.save
            && let Some(bank) = f.bank
            && beat.low()
            && beat.addr | 1 == bank.register
        {
            self.scalars.mapper.flash_bank = beat.low_byte() == bank.select;
        }
    }

    fn write_selected(&mut self, beat: Beat, edge: u64) -> bool {
        if let Some(mem) = &mut self.meganet
            && (meganet::FIRST..APERTURE).contains(&beat.addr)
        {
            if beat.low()
                && let Some(index) = meganet::register(beat.addr | 1)
            {
                meganet::write(mem, index, beat.low_byte());
            }
            return false;
        }
        if let Some(mem) = &mut self.transport
            && self
                .scalars
                .transport
                .write_overlay(self.config.board, beat, mem)
        {
            return false;
        }
        if self.config.board.jcart && (0x38_0000..APERTURE).contains(&beat.addr) {
            self.scalars.mapper.th = beat.handler_byte() & 1 != 0;
            return false;
        }
        if self.write_serial(beat, edge) {
            return false;
        }
        if let Save::Flash(f) = self.config.board.save
            && let Some(addr) = f.translate(beat.addr, self.scalars.mapper.flash_bank)
            && let Some(mem) = &mut self.writable
        {
            self.scalars.flash.write(addr, beat.data, beat.mask, f, mem);
            return false;
        }
        if beat.addr >= APERTURE {
            return false;
        }
        if let Some(loaded) = self.write_parallel_eeprom(beat, edge) {
            return loaded;
        }
        let high = beat.high() && self.write_byte(beat.addr, beat.high_byte());
        let low = beat.low() && self.write_byte(beat.addr + 1, beat.low_byte());
        high || low
    }

    /// `None` when no parallel EEPROM decodes this beat, otherwise whether it
    /// latched a byte.
    fn write_parallel_eeprom(&mut self, beat: Beat, edge: u64) -> Option<bool> {
        let (save, writable) = self
            .parallel(beat.addr)
            .filter(|(save, _)| save.kind == ParallelKind::ParallelEeprom)?;
        let (addr, value, strobed) = if save.lane == Lane::Even {
            (beat.addr, beat.high_byte(), beat.high())
        } else {
            (beat.addr + 1, beat.low_byte(), beat.low())
        };
        let offset = save.index(addr)?;
        let mem = self.save.as_mut()?;
        let loaded = strobed
            && writable
            && self.scalars.serial.load_byte(
                offset,
                value,
                edge,
                self.config.board.ticks_per_ms,
                mem,
            );
        self.refresh_output_change();
        Some(loaded)
    }

    fn write_serial(&mut self, beat: Beat, edge: u64) -> bool {
        let (Save::Eeprom(e), Some(mem)) = (self.config.board.save, &mut self.save) else {
            return false;
        };
        let serial = &mut self.scalars.serial;
        let Some(lines) = Self::serial_lines(e.wiring, beat, serial) else {
            return false;
        };
        if e.wiring == Wiring::Acclaim32 && beat.word() {
            serial.mux_rom = beat.low_byte() & 1 != 0;
        }
        serial.advance(e, edge, mem);
        serial.lines(e, lines.0, lines.1, edge, mem);
        self.refresh_output_change();
        true
    }

    fn serial_lines(wiring: Wiring, beat: Beat, serial: &eeprom::Serial) -> Option<(bool, bool)> {
        let addr = beat.addr;
        let low = beat.low_byte();
        let lines = match wiring {
            Wiring::Sega if (0x20_0000..APERTURE).contains(&addr) && beat.low() => {
                (low & 2 != 0, low & 1 != 0)
            }
            Wiring::Ea if (0x20_0000..APERTURE).contains(&addr) && beat.low() => {
                (low & 0x40 != 0, low & 0x80 != 0)
            }
            Wiring::Acclaim16 if (0x20_0000..APERTURE).contains(&addr) => {
                let byte = beat.handler_byte();
                (byte & 2 != 0, byte & 1 != 0)
            }
            Wiring::Acclaim32 if (0x20_0000..0x30_0000).contains(&addr) => (
                if beat.high() {
                    beat.high_byte() & 1 != 0
                } else {
                    serial.scl
                },
                if beat.low() { low & 1 != 0 } else { serial.sda },
            ),
            Wiring::Codemasters if (0x30_0000..0x38_0000).contains(&addr) => {
                let byte = beat.handler_byte();
                (byte & 2 != 0, byte & 1 != 0)
            }
            _ => return None,
        };
        Some(lines)
    }

    fn write_byte(&mut self, addr: u32, value: u8) -> bool {
        if let Some((p, writable)) = self.parallel(addr) {
            if let Some(index) = p.index(addr) {
                if writable && let Some(mem) = self.save_block_mut() {
                    return mem.set(index, value);
                }
                return false;
            }
            if !p.other_lane_rom {
                return false;
            }
        }
        if !self.scalars.mapper.writable_rom(self.config.board.mapper) {
            return false;
        }
        if let Some(offset) = self
            .scalars
            .mapper
            .banked_save(self.config.board.mapper, addr)
        {
            if let Some(mem) = &mut self.backup {
                return mem.set(offset as usize, value);
            }
        } else if let Some(index) =
            self.scalars
                .mapper
                .rom_index(self.config.board.mapper, addr, self.rom.len())
            && let Some(mem) = &mut self.writable
        {
            let _ = mem.set((index & self.config.board.rom_mask) as usize, value);
        }
        false
    }

    /// Advances EEPROM programming; the time must be in MD reference ticks.
    pub fn advance_to(&mut self, to: Time) {
        if let Some(cart) = self.through.cart_mut() {
            cart.advance_to(to);
            self.refresh_output_change();
        }
        if let Some(config) = self.config.board.megasd {
            self.scalars
                .megasd
                .advance(config, &self.megasd_tracks, to.edge);
            self.refresh_output_change();
        }
        match (self.config.board.save, &mut self.save) {
            (Save::Eeprom(e), Some(mem)) => {
                self.scalars.serial.advance(e, to.edge, mem);
                self.refresh_output_change();
            }
            (Save::Parallel(p), Some(mem)) if p.kind == ParallelKind::ParallelEeprom => {
                self.scalars.serial.finish_page(to.edge, mem);
                self.refresh_output_change();
            }
            _ => {}
        }
    }

    fn fresh_device_window(&self) -> core::ops::Range<u32> {
        if self.config.board.megasd.is_some() {
            if self.scalars.megasd.overlay {
                0x03_f7f6..0x04_0000
            } else {
                APERTURE..APERTURE
            }
        } else {
            device_window(self.config.board)
        }
    }

    fn fresh_output_change(&self) -> u64 {
        self.scalars
            .serial
            .deadline
            .unwrap_or(u64::MAX)
            .min(self.scalars.megasd_deadline().unwrap_or(u64::MAX))
            .min(self.through.next_change())
    }

    fn refresh_output_change(&mut self) {
        if self.config.board.megasd.is_some() {
            self.device_window = self.fresh_device_window();
        }
        self.output_change = self.fresh_output_change();
    }

    /// This board's own memory, without the units plugged into it.
    fn own_blocks(&self, f: &mut impl FnMut(&MemBlock)) {
        for block in [
            self.writable.as_ref(),
            self.save_block(),
            self.backup.as_ref(),
            self.transport.as_ref(),
            self.meganet.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            f(block);
        }
        if let Some(mem) = &self.paprium {
            f(&mem.shared);
            f(&mem.sdram);
        }
    }

    fn own_blocks_mut(&mut self, f: &mut impl FnMut(&mut MemBlock)) {
        for block in [
            self.writable.as_mut(),
            self.xband_sram
                .as_mut()
                .map(xband_asic::Sram::block_mut)
                .or(self.save.as_mut()),
            self.backup.as_mut(),
            self.transport.as_mut(),
            self.meganet.as_mut(),
        ]
        .into_iter()
        .flatten()
        {
            f(block);
        }
        if let Some(mem) = &mut self.paprium {
            f(&mut mem.shared);
            f(&mut mem.sdram);
        }
    }
}

// A latch can never move a device into the certified ROM. Exclude both
// byte lanes of every parallel-save word, even if the save is disabled.
fn device_window(board: Board) -> core::ops::Range<u32> {
    if board.megasd.is_some() {
        // MegaSD powers on with the overlay closed. Runtime mutations refresh
        // this descriptor together with the device's output deadline.
        return APERTURE..APERTURE;
    }
    if board.mapper == Mapper::MegaNet {
        // ROM below the UART window stays on the linear path.
        return meganet::FIRST..APERTURE;
    }
    if matches!(board.mapper, Mapper::LockOnUnit { .. }) {
        // The base chip is always linear. The rest follows the edge.
        return 0x20_0000..APERTURE;
    }
    if board.mapper != Mapper::Linear || board.jcart || board.md_plus {
        return 0..APERTURE;
    }
    match board.save {
        Save::None => APERTURE..APERTURE,
        Save::Parallel(save) => (save.start & !1)..((save.end | 1) + 1),
        // Every supported serial wiring leaves the first 2 MiB to ROM.
        Save::Eeprom(_) => 0x20_0000..APERTURE,
        Save::Flash(_) => 0..APERTURE,
    }
}

/// The memory of the board's own save device, erased where the part is an EEPROM.
fn save_memory(board: Board, id: MemId) -> Option<MemBlock> {
    match board.save {
        Save::None if matches!(board.mapper, Mapper::PierSolar { .. }) => {
            let mut block = MemBlock::new(id, MemClass::Durable, pier_spi::CAPACITY);
            let _ = block.fill(0, block.len(), 0xff);
            Some(block)
        }
        Save::None | Save::Flash(_) => None,
        Save::Parallel(p) => {
            let class = if p.retained {
                MemClass::Durable
            } else {
                MemClass::Volatile
            };
            let mut block = MemBlock::new(id, class, p.bytes as usize);
            if p.kind == ParallelKind::ParallelEeprom {
                let _ = block.fill(0, block.len(), 0xff);
            }
            Some(block)
        }
        Save::Eeprom(e) => {
            let mut block = MemBlock::new(id, MemClass::Durable, usize::from(e.part.capacity()));
            let _ = block.fill(0, block.len(), 0xff);
            Some(block)
        }
    }
}

fn valid_board(board: Board) -> bool {
    let valid_mapper = match board.mapper {
        Mapper::CdBackup(_) | Mapper::Flatmap64 | Mapper::MegaNet | Mapper::LockOnUnit { .. } => {
            board.save == Save::None && !board.jcart && !board.md_plus
        }
        Mapper::LockOn { top_mask, .. } => top_mask <= 0x3f_ffff,
        Mapper::Multicart1800 { menu } => menu <= 3,
        Mapper::Codemasters2In1 { split } => {
            reset_pair::valid_split(split)
                && board.save == Save::None
                && !board.jcart
                && !board.md_plus
        }
        Mapper::PierSolar { boot_offset } => {
            boot_offset.checked_add(0x7fff).is_some()
                && board.save == Save::None
                && !board.jcart
                && !board.md_plus
        }
        Mapper::PapriumReplacement { sdram_bytes, .. } => {
            sdram_bytes != 0 && board.save == Save::None && !board.jcart && !board.md_plus
        }
        _ => true,
    };
    valid_mapper
        && board.megasd.is_none_or(|c| {
            c.valid()
                && board.mapper == Mapper::Linear
                && !board.md_plus
                && !board.jcart
                && board.save == Save::None
        })
        && board
            .psram_bytes
            .is_none_or(|bytes| bytes.get() as usize <= writable_address_limit(board.mapper))
        && board.ticks_per_ms != 0
        && match board.save {
            Save::None => true,
            Save::Parallel(p) => {
                p.valid()
                    && (p.kind != ParallelKind::ParallelEeprom || board.mapper == Mapper::Linear)
            }
            Save::Eeprom(e) => e.straps <= 7 && e.page_ticks != 0,
            Save::Flash(f) => matches!(board.mapper, Mapper::Linear) && f.valid(),
        }
}

fn writable_address_limit(mapper: Mapper) -> usize {
    match mapper {
        Mapper::EverDriveX | Mapper::EverDriveV2 | Mapper::EverDrivePro => 0x100_0000,
        Mapper::MegaSdSsf2 => 0x80_0000,
        Mapper::MegaSdWritable => 0x40_0000,
        _ => 0,
    }
}

impl Target for Cartridge {
    // Base window /DTACK and refresh timing are in the composition.
    fn respond(&self, _: &CycleReq, grant: Time) -> Response {
        Response::Timed {
            effect: grant,
            ready: grant,
        }
    }

    // The generic Target response cannot carry partial drive. The MD bus
    // composition uses read_driven directly to merge the undriven bits.
    fn sample(&self, req: &CycleReq, effect: Time) -> (u32, CycleStatus) {
        let driven = self.read_driven(req, effect);
        let status = if driven.mask == 0 && !req.kind.is_write() {
            CycleStatus::OpenBus
        } else {
            CycleStatus::Ok
        };
        (u32::from(driven.data), status)
    }

    fn change(&mut self, req: &CycleReq, effect: Time, _: &mut dyn LineSink) {
        self.apply(req, effect);
    }
}

impl Device for Cartridge {
    fn advance(&mut self, to: Time, _: &mut dyn LineSink) {
        // A scheduler cut leaves device effects at the cut pending.
        if let Some(before_cut) = to.edge.checked_sub(1) {
            self.advance_to(Time::md(before_cut));
        }
    }

    fn next_output_change(&self) -> Time {
        debug_assert_eq!(self.output_change, self.fresh_output_change());
        Time::md(self.output_change)
    }
}

impl Stateful for Cartridge {
    type Scalars = CartScalars;
    type Config = CartConfig;
    const CHUNK: [u8; 4] = *b"CART";
    const VERSION: u16 = 4;

    fn config(&self) -> &CartConfig {
        &self.config
    }

    fn save_scalars(&self, out: &mut CartScalars) {
        *out = self.scalars;
    }

    fn load_scalars(&mut self, src: &CartScalars) {
        self.scalars = *src;
        self.refresh_output_change();
        if let Some(config) = self.config.board.megasd {
            self.scalars.megasd.tracks_not_installed =
                !megasd::valid_tracks(config, &self.megasd_tracks);
        }
    }

    fn validate(scalars: &CartScalars, extent: &CartConfig) -> Result<(), StateError> {
        let config = &extent.board;
        if config.mapper == Mapper::SsfWide8
            && (config.check_image_size(extent.image_bytes).is_err()
                || !scalars.mapper.valid_wide(extent.bank_count()))
        {
            return Err(StateError::InvalidScalar);
        }
        let serial_valid = match config.save {
            Save::Eeprom(e) => scalars.serial.valid(e.part),
            Save::Parallel(p) if p.kind == ParallelKind::ParallelEeprom => {
                scalars.serial.valid_page(config.ticks_per_ms)
            }
            _ => scalars.serial.deadline.is_none(),
        };
        if !valid_board(*config)
            || !serial_valid
            || !scalars.mapper.valid(config.mapper)
            || !scalars.megasd.valid(config.megasd)
            || !scalars.transport.valid()
            || !scalars.pier_spi.valid()
            || !scalars.paprium.valid()
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        for (_, unit) in self.units() {
            unit.own_blocks(&mut f);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, f: F) {
        self.chain_blocks_mut(f);
    }
}

#[cfg(test)]
mod megasd_migration_fixture {
    use super::*;
    use top_state::Pod;
    #[test]
    fn frozen_v3_reset_payload() {
        struct Bytes(Vec<u8>);
        impl top_state::Put for Bytes {
            fn put(&mut self, data: &[u8]) {
                self.0.extend_from_slice(data);
            }
        }
        let current = CartScalars::power_on();
        let old = CartScalarsV3 {
            mapper: current.mapper,
            serial: current.serial,
            flash: current.flash,
            transport: current.transport,
            pier_spi: current.pier_spi,
            paprium: current.paprium,
            megasd: current.megasd.into(),
        };
        let mut bytes = Bytes(vec![]);
        old.put_file(&mut bytes);
        let fixture: Vec<u8> = include_str!("../tests/fixtures/cart-v3-reset.hex")
            .trim()
            .as_bytes()
            .chunks_exact(2)
            .map(|pair| u8::from_str_radix(core::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect();
        assert_eq!(bytes.0.len(), fixture.len());
        assert_eq!(bytes.0, fixture);
    }
}

#[cfg(test)]
mod wide_tail_tests {
    use super::*;

    #[test] // single-source zero-fill basis; guard omission is project policy (§6).
    fn construction_preserves_every_original_byte_and_identity_length() {
        let bytes: Vec<u8> = (0..2 * mapper::WINDOW as usize + 3)
            .map(|offset| offset.to_le_bytes()[0])
            .collect();
        let hash = top_state::xxh64(0, &bytes);
        let len = bytes.len();
        let board = Board {
            mapper: Mapper::SsfWide8,
            ..Board::linear(1000)
        };
        let identity = board.fingerprint(0);
        let cart =
            Cartridge::new(Image::from_raw(bytes.into_boxed_slice()), board, *b"tail").unwrap();
        assert_eq!(cart.config().image_bytes(), len);
        assert_eq!(cart.config.bank_count(), 3);
        assert_eq!(top_state::xxh64(0, &cart.rom[..len]), hash);
        assert!(cart.rom[len..].iter().all(|&byte| byte == 0));
        assert_eq!(cart.board().fingerprint(0), identity);
    }
}
