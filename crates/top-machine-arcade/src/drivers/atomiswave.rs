// SPDX-License-Identifier: MPL-2.0
//! # Sammy Atomiswave (System X) arcade cabinet driver
//!
//! ## Overview
//!
//! Composes [`top_holly_board::HollyBoard`] (`BoardProfile::ATOMISWAVE`,
//! 16 MiB main SDRAM / 8 MiB CLX2 VRAM / 2 MiB AICA wave RAM on the
//! `529_200_000_000 Hz` `DomainId::Arcade` grid) with a static
//! [`AtomiswaveEndpoints`] adapter backed by `top-arcade-atomiswave`
//! ([`BootMemory`], [`Cartridge`], [`CabinetIo`]) and a two-port JAMMA Maple
//! FT0 bridge exposing Push 1–5 (including C), Start, Test and Service
//! (`docs/research/atomiswave/README.md` §§1–6, `plan.md` §§2.2, 4–5).
//!
//! ## Register / physical memory map
//!
//! ```text
//! 0000_0000..=0001_FFFF  Boot flash (IC23 128 KiB, or active 128 KiB IC48 slice)
//! 0002_0000..=001F_FFFF  Unmapped (early boot decode ends at 128 KiB)
//! 0020_0000..=0021_FFFF  128 KiB battery-backed SRAM (BS62LV1023TC, direct R/W)
//! 005F_6800..=005F_69FF  Holly system bus, TA DMA, interrupt masks/status
//! 005F_6C00..=005F_6CFF  Holly Maple host (ports 0..1 JAMMA FT0; 2..3 silent)
//! 005F_7000..=005F_70FF  Cartridge ports (+00/+04 prog, +0C rec, +10/+14/+18 file, +80 PIO)
//! 005F_7400..=005F_74FF  Holly G1 DMA & cycle-timing registers
//! 005F_7800..=005F_78FF  Holly G2 DMA control
//! 005F_7C00..=005F_7CFF  Holly graphics DMA control
//! 005F_8000..=005F_9FFF  Holly PowerVR2 CORE, TA, SPG, fog & palette tables
//! 0060_0280..=0060_028C  Direct G2 cabinet I/O (coins, ext ID, meters/lockouts, ext out)
//! 0070_0000..=0070_7FFF  Yamaha AICA sound registers (ARM7DI reset at +2C00)
//! 0071_0000..=0071_000B  AICA 32.768 kHz battery-backed real-time clock
//! 0080_0000..=009F_FFFF  2 MiB AICA wave RAM
//! 0400_0000..=047F_FFFF  8 MiB CLX2 VRAM (64-bit wide path)
//! 0500_0000..=057F_FFFF  8 MiB CLX2 VRAM (32-bit narrow path)
//! 0C00_0000..=0FFF_FFFF  16 MiB SH-4 main SDRAM (4 mirrors)
//! 1000_0000..=11FF_FFFF  TA polygon, YUV and direct texture FIFOs
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Exclusive Arcade cut and deterministic scheduling.** Events strictly
//!    before `target` execute in `plan.md` §4 tie order: SPG raster and render
//!    progress, 44.1 kHz AICA + ARM7DI sample (pulling 48 kHz host audio via
//!    `CdResampler` strictly before pushing), boot flash completion, Maple
//!    DMA, Holly bus/G1/sort DMA (deferred on SH-4 bus lock / `TAS`), SH-4
//!    on-chip clocks and DMAC, then SH-4 instruction parts. Splitting a run at
//!    any arbitrary tick produces bit-identical state, frames and audio
//!    (`choice`, `plan.md` §4). Between events an instruction part that stays
//!    in main RAM, texture memory and the boot flash in read-array mode leaves
//!    the clocks behind (`HollyBoard::part_cpu_free`); a cut brings them up to
//!    the last part. In Balanced the parts between two events run in cached
//!    blocks where the result is the same (`HollyBoard::run_blocks`).
//! 2. **G1 cartridge transport and failure isolation.** PIO reads at `+0x80`
//!    sample the socket at the program address without moving the latch. G1 DMA
//!    transfers commit 32-byte units at the provisional 27 core clocks/byte
//!    comparison rate (`single-source`, U-5910). Reverse transfers (`GDDIR=0`),
//!    `SB_GDAPRO` denials, mid-transfer cancellation (`GDEN=0`), and reads past
//!    cartridge storage bounds fail or stop cleanly without advancing past the
//!    committed bytes or raising `G1_DMA_DONE`. An absent socket or bank past
//!    the last populated byte is such a bound. DMA words and the file origin of
//!    a directory record pass through the logic of the cartridge board; PIO
//!    reads the socket as stored. The logic gives a result for every word, so
//!    it never stops a transfer, and the readiness poll does not run it.
//! 3. **Cabinet I/O polarity and Maple FT0 bridge.** Logical inputs are
//!    active-high; active-low hardware polarity is applied inside `CabinetIo`.
//!    Maple ports 0 and 1 answer `DeviceRequest`, `AllStatusRequest`,
//!    `DeviceReset`, `DeviceKill`, and `GetCondition` (FT0 with Push 1–5 / C,
//!    Start, U/D/L/R, and port 0 Test/Service). Coins route strictly via G2
//!    `0x0060_0280` and never alter FT0 masks (`single-source`, U-5920..U-5921).
//! 4. **SW-1 video sense.** `PDTRA` input bits 9:8 tentatively expose SW-1
//!    (`0b00` for 31 kHz VGA, `0b10` for 15 kHz RGB) matching the Dreamcast
//!    comparison sense pending DIP wiring verification (`single-source`,
//!    U-5905).
//! 5. **Commercial cartridges are checked once, at power-on.** The catalogue
//!    gives the board, the ROM addresses and the key of each set. The cabinet
//!    starts when the restored program adds up to the key, and is refused with
//!    `StateError::IncompatibleOption` and the reason when it does not
//!    (`top_arcade_atomiswave::protection`). A set that needs the network
//!    board, or a cartridge that is not in the catalogue, is refused too.
//!    Project-authored diagnostic sets and the firmware with an empty slot
//!    (`NO_CARTRIDGE`) have no key.
//! 6. **Firmware in a flash that does not answer.** The boot flash shares the
//!    G1 bus with the slot and is closed while the slot's DMA runs, and it
//!    gives its status instead of its content while it erases or programs. The
//!    firmware nevertheless polls `SB_GDST` from the flash, and before it
//!    starts a game it erases the sectors at `10000`, `18000` and `1C000` and
//!    writes the first 64 bytes of the game's header to `18000`, all with code
//!    and constants in the same flash. It turns both caches on first, and its
//!    loops fit in lines already read. An access that a cache covers therefore
//!    gets the content of the flash (`observed` on `awbios`; the lines
//!    themselves are not modelled, see `top_sh7750::cache` quirk 7).
//! 7. **Empty slot.** Holly completes a DMA from an empty slot, and every byte
//!    reads `FF` (`choice`, U-5911). The firmware reads 256 bytes at program
//!    offset 0, finds no header and stops at its fatal cartridge error (U-5904).
//! 8. **Two fields make one picture at 15 kHz.** With SW-1 off the firmware
//!    sets an interlaced mode: 525 lines in two fields, 240 picture lines in
//!    each, and a frame buffer of 480 lines that the fields read in turn
//!    (`observed` on `awbios`). Field 1 fills the even rows of the output and
//!    field 2 the odd rows. A frame is given at the end of each field, so it
//!    has the rows of the field before it too, and whatever moves between two
//!    fields looks combed. With SW-1 on, which is the default, each field is a
//!    whole picture of 480 lines.
//!
//! ## Known unknowns
//!
//! - `U-5900` — `W129AG` clock generator ratios.
//! - `U-5901` — Address images and reset reads.
//! - `U-5902` — Boot flash decoding and persistence.
//! - `U-5903` — Ownership of retained settings.
//! - `U-5904` — Firmware entry and failure order.
//! - `U-5905` — Switch sampling and video routing.
//! - `U-5910` — G1 transfer visibility and cycle-register timing.
//! - `U-5911` — Bank and socket boundaries.
//! - `U-5912` — Cartridge write capability.
//! - `U-5920` — JAMMA Maple bridge timing and ID strings.
//! - `U-5921` — Coin meters, lockouts and chute levels.
//! - `U-5930` — Analogue audio path and mixing.
//!
//! ## References
//!
//! - `docs/research/atomiswave/README.md:1–500` (hardware survey).
//! - `docs/research/atomiswave/plan.md:54–143,219–357` (reuse, grid, state, M0a/M1/M2).
//! - `crates/top-holly-board/src/board.rs:1–1817` (shared SH-4/Holly/PVR2/AICA runner).
//! - `crates/top-arcade-atomiswave/src/lib.rs:1–158` (boot flash, SRAM, cart, cabinet I/O).

use crate::{Parameters, Sink};
use alloc::{boxed::Box, vec, vec::Vec};
use top_aica::Clock;
use top_arcade::{
    BoardId, CabinetInput, CabinetSwitches, GameDef, LoadedRegions, PlayerInput, RegionId,
    romset::atomiswave as sets,
};
use top_arcade_atomiswave::{
    cart::{
        Cartridge, CartridgeBoard, CartridgeImage, CartridgeState, G1_TICKS_PER_UNIT,
        MAX_CART_BYTES, SINGLE_BANK_CART_BYTES, StreamSource, TYPE1_DATA_BASE, TYPE2_DATA_BASE,
    },
    io::{
        BUS_PERIOD, CORE_PERIOD, CabinetIo, CabinetIoState, DipSwitches, G2_IO_BASE,
        HOST_SAMPLE_PERIOD, MODULE_PERIOD, NATIVE_SAMPLE_PERIOD, VideoMode,
    },
    memory::{
        BOOT_FLASH_BASE, BootFlashConfig, BootFlashKind, BootFlashState, BootMemory, FLASH_ERASED,
        SRAM_BASE, SRAM_BYTES,
    },
};
use top_arm::armv3::Arm60State;
use top_audio::CdResampler;
use top_bus::work::Workers;
use top_core::{Exec, Execution};
use top_holly::{
    bus_dma::{
        BusDma, Channel, G1Endpoint, G1Fault, G1Poll, G1Readiness, G1Timing, Move, UNIT_BYTES,
    },
    control::Control,
    core_regs::{CoreRegs, FB_R_CTRL, FbRCtrl, SPG_CONTROL, SpgControl, VO_CONTROL, VoControl},
    maple::{MapleContinuation, MapleEndpoint, MapleHost, MapleReplyPoll, Pattern, RawHeader},
    render::{Duration, RenderControl},
    sb::Interrupts,
    spg::Spg,
    ta_bin::TileAccelerator,
    ta_dma::TaDma,
    vo::border_colour,
    yuv::YuvConverter,
};
use top_holly_board::{
    BoardEndpoints, BoardProfile, FreeClocks, HollyBlockRunner, HollyBoard, HollyBoardState,
    SoundState,
};
use top_maple::{
    frame::{Address, Command},
    function::{DEVICE_INFO_WORDS, DeviceInfo, FunctionSet, padded},
};
use top_pvr2::readout::Output;
use top_sh7750::{
    Sh7750,
    chip::Owed,
    cpg::{Block, Overflow},
};
use top_state::{
    MemBlock, Pod, Put, StateError,
    file::{Error as FileError, Schema, Visitor},
    scalar_hash,
};
use top_time::Time;

pub use top_arcade::romset::atomiswave::{
    AWBIOS, AWBIOS_DIAGNOSTIC, CARTRIDGES, CartridgeKind, CartridgeSet, DIAGNOSTIC_GAME, DRIVER,
    NO_CARTRIDGE,
};

/// Canonical visible framebuffer width (640 px VGA / 15 kHz active window).
pub const WIDTH: usize = 640;
/// Canonical visible framebuffer height (480 lines, or two fields of 240).
pub const HEIGHT: usize = 480;

/// Holly bus DMA channel count (`Channel::ALL.len()`).
const CHANNELS: usize = 6;
/// Bus clocks per rendered 32×32 tile (`choice`, U-5228).
const TILE_CLOCKS: u32 = 32 * 32;
/// 32 bytes across the 64-bit root bus (sort DMA, graphics DMA).
const ROOT_UNIT: u64 = 4 * BUS_PERIOD;
/// 32 bytes across the 16-bit 25 MHz G2 bus (AICA / G2 external DMA).
const G2_UNIT: u64 = 64 * BUS_PERIOD;
/// Upper bound on core cycles for a single SH-4 step (for snapshot validation).
const LONGEST_STEP: u64 = 0x1_0000;
/// Maximum reply frame length for JAMMA FT0 Maple responses (`1` header + `48` payload words).
const MAX_MAPLE_REPLY: usize = 49;
/// Atomiswave JAMMA FT0 function definition word: 6 axes + Push 1–5/C, Start, D-pad, Service, Test.
const AW_FT0_DEFINITION: u32 = 0x003F_66FF;
/// Free-status field length in bytes (matches standard Maple controller layout).
const FREE_FIELD_BYTES: usize = 40;
/// `PDTRA` cable sense bits 9:8 for 15 kHz RGB (`0b10`) vs. 31 kHz VGA (`0b00`) (provisional, U-5905).
const PDTRA_RGB_15KHZ: u32 = 0x0200;
const PDTRA_CABLE_MASK: u32 = 0x0300;
/// Refusal of a set that needs the network board of its cabinet.
pub const NETWORK_BOARD_OPTION: &str = "The Atomiswave network board is not emulated";
/// Refusal of a cartridge set that is not in [`CARTRIDGES`].
pub const UNKNOWN_CARTRIDGE_OPTION: &str = "The Atomiswave cartridge has no known key";
/// Refusal of saved boot flash changes that do not describe the firmware.
pub const BOOT_FLASH_CHANGES_OPTION: &str =
    "The saved Atomiswave boot flash changes do not fit the firmware";
/// Where the firmware keeps the start of the game's header in the 128 KiB of
/// the boot flash that it sees, and how much of it (quirk 6).
pub const COPIED_HEADER_AT: usize = 0x1_8000;
pub const COPIED_HEADER_BYTES: usize = 64;

/// Chunk tags locked in `schemas/arcade.lock` (plus shared `AR60` in `schemas/shared.lock`).
pub const CHUNK_BOARD: [u8; 4] = *b"AAWB";
pub const CHUNK_SH4: [u8; 4] = *b"AAWS";
pub const CHUNK_HOLLY: [u8; 4] = *b"AAWH";
pub const CHUNK_AUDIO: [u8; 4] = *b"AAWA";
pub const CHUNK_ARM: [u8; 4] = *b"AR60";
pub const CHUNK_CART: [u8; 4] = *b"AAWC";
pub const CHUNK_FLASH: [u8; 4] = *b"AAWF";
pub const CHUNK_MAPLE: [u8; 4] = *b"AAWM";
pub const CHUNK_RESAMPLER: [u8; 4] = *b"AAWR";

/// Immutable Atomiswave cabinet configuration bound into machine identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Config {
    pub flash_kind: BootFlashKind,
    pub flash_config: BootFlashConfig,
    pub cart_board: CartridgeBoard,
    /// Key of the board logic, on a commercial cartridge.
    pub cart_key: Option<u8>,
    pub dips: u8,
}

impl Config {
    /// Bytes folded into the machine fingerprint to distinguish board revisions
    /// and cartridge populations even when regions overlap. A commercial
    /// cartridge also folds its `cart_key` in.
    #[must_use]
    pub const fn identity_bytes(self) -> [u8; 3] {
        [self.flash_kind as u8, self.cart_board as u8, self.dips]
    }
}

/// Listening state of one Atomiswave JAMMA Maple port (ports 0 and 1).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
#[repr(u8)]
enum MaplePortMode {
    #[default]
    Waiting = 0,
    Running = 1,
    Killed = 2,
}

/// Serializable state of the two-port Atomiswave JAMMA Maple bridge (path 7).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct MapleBridgeState {
    #[id(1)]
    modes: [MaplePortMode; 2],
    #[id(2)]
    reply_active: bool,
    #[id(3)]
    reply_port: u8,
    #[id(4)]
    reply_len: u8,
    #[id(5)]
    reply_words: [u32; MAX_MAPLE_REPLY],
}

impl MapleBridgeState {
    #[must_use]
    pub const fn reset_state() -> Self {
        Self {
            modes: [MaplePortMode::Waiting; 2],
            reply_active: false,
            reply_port: 0,
            reply_len: 0,
            reply_words: [0; MAX_MAPLE_REPLY],
        }
    }

    /// Validate bridge invariants before restore.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if port or length is out of range.
    pub const fn validate(&self) -> Result<(), StateError> {
        if self.reply_port >= 2 || (self.reply_len as usize) > MAX_MAPLE_REPLY {
            return Err(StateError::InvalidScalar);
        }
        if !self.reply_active && self.reply_len != 0 {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// Static Atomiswave JAMMA Maple bridge (ports 0 and 1) owning [`CabinetIo`].
///
/// Owns `CabinetIo` directly so Maple FT0 replies and G2 `0x0060_0280..=0x0060_028C`
/// registers share one authoritative input/switch state without duplication.
pub struct AtomiswaveMaple {
    io: CabinetIo,
    state: MapleBridgeState,
}

impl AtomiswaveMaple {
    #[must_use]
    pub const fn new(dips: DipSwitches) -> Self {
        Self {
            io: CabinetIo::new(dips),
            state: MapleBridgeState::reset_state(),
        }
    }

    #[must_use]
    pub const fn io(&self) -> &CabinetIo {
        &self.io
    }

    pub const fn io_mut(&mut self) -> &mut CabinetIo {
        &mut self.io
    }

    #[must_use]
    pub const fn save_state(&self) -> MapleBridgeState {
        self.state
    }

    /// Validate and restore Maple bridge state.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] on invalid bridge scalars.
    pub const fn load_state(&mut self, state: MapleBridgeState) -> Result<(), StateError> {
        if let Err(err) = state.validate() {
            return Err(err);
        }
        self.state = state;
        Ok(())
    }

    pub const fn reset(&mut self) {
        self.state = MapleBridgeState::reset_state();
    }

    fn device_info() -> DeviceInfo {
        DeviceInfo {
            functions: FunctionSet::CONTROLLER,
            function_data: [AW_FT0_DEFINITION, 0, 0],
            area_code: 0xFF,
            connector_direction: 0,
            product_name: padded(b"Atomiswave Controller"),
            licence: padded(b"Produced By or Under License From SAMMY CORPORATION."),
            standby_current: 430,
            maximum_current: 500,
        }
    }

    fn free_status() -> [u32; FREE_FIELD_BYTES / 2] {
        let version: [u8; FREE_FIELD_BYTES] = padded(b"Version 1.000,2002/12/01,AM3AGA-04");
        let module: [u8; FREE_FIELD_BYTES] = padded(b"Atomiswave JAMMA I/O Bridge");
        let mut words = [0u32; FREE_FIELD_BYTES / 2];
        let bytes = version.chunks_exact(4).chain(module.chunks_exact(4));
        for (word, chunk) in words.iter_mut().zip(bytes) {
            *word = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        words
    }

    fn set_reply(&mut self, port: u8, header: RawHeader, cmd: Command, payload: &[u32]) {
        let count = payload.len().min(MAX_MAPLE_REPLY - 1);
        let words_u8 = u8::try_from(count).unwrap_or(0);
        let reply_header = header.reply(cmd as u8, words_u8);
        self.state.reply_words[0] = reply_header.to_word();
        self.state.reply_words[1..=count].copy_from_slice(&payload[..count]);
        self.state.reply_active = true;
        self.state.reply_port = port;
        self.state.reply_len = u8::try_from(count + 1).unwrap_or(0);
    }
}

impl MapleEndpoint for AtomiswaveMaple {
    fn submit_frame(&mut self, port: u8, words: &[u32], _now: u64) {
        self.state.reply_active = false;
        self.state.reply_len = 0;
        if port >= 2 {
            return;
        }
        let Some(&header_word) = words.first() else {
            return;
        };
        let header = RawHeader::from_word(header_word);
        let recipient = Address(header.recipient);
        if !recipient.is_main() || recipient.port() != port {
            return;
        }
        let slot = usize::from(port);
        let command = Command::from_byte(header.command);
        match (self.state.modes[slot], command) {
            (MaplePortMode::Waiting, Some(Command::DeviceRequest)) => {
                self.state.modes[slot] = MaplePortMode::Running;
            }
            (MaplePortMode::Killed | MaplePortMode::Waiting, _) => return,
            (MaplePortMode::Running, _) => {}
        }
        let declared = usize::from(header.payload_words).min(words.len().saturating_sub(1));
        let payload = &words[1..=declared];
        match command {
            Some(Command::DeviceRequest) => {
                let info = Self::device_info().to_words();
                self.set_reply(port, header, Command::DeviceStatus, &info);
            }
            Some(Command::AllStatusRequest) => {
                let info = Self::device_info().to_words();
                let free = Self::free_status();
                let mut all = [0u32; DEVICE_INFO_WORDS + FREE_FIELD_BYTES / 2];
                all[..DEVICE_INFO_WORDS].copy_from_slice(&info);
                all[DEVICE_INFO_WORDS..].copy_from_slice(&free);
                self.set_reply(port, header, Command::DeviceAllStatus, &all);
            }
            Some(Command::DeviceReset) => {
                self.state.modes[slot] = MaplePortMode::Waiting;
                self.set_reply(port, header, Command::DeviceReply, &[]);
            }
            Some(Command::DeviceKill) => {
                self.state.modes[slot] = MaplePortMode::Killed;
                self.set_reply(port, header, Command::DeviceReply, &[]);
            }
            Some(Command::GetCondition) => {
                if payload.first() != Some(&FunctionSet::CONTROLLER.to_wire()) {
                    self.set_reply(port, header, Command::FunctionNotSupported, &[]);
                    return;
                }
                let cond = self.io.ft0_condition(port).to_le_bytes();
                let data = [
                    FunctionSet::CONTROLLER.to_wire(),
                    u32::from_le_bytes([cond[0], cond[1], cond[2], cond[3]]),
                    u32::from_le_bytes([cond[4], cond[5], cond[6], cond[7]]),
                ];
                self.set_reply(port, header, Command::DataTransfer, &data);
            }
            _ => {
                self.set_reply(port, header, Command::UnknownCommand, &[]);
            }
        }
    }

    fn poll_reply(&mut self, port: u8, _now: u64, out: &mut [u32]) -> MapleReplyPoll {
        if !self.state.reply_active || self.state.reply_port != port {
            return MapleReplyPoll::Silent;
        }
        let len = usize::from(self.state.reply_len).min(out.len());
        out[..len].copy_from_slice(&self.state.reply_words[..len]);
        self.state.reply_active = false;
        self.state.reply_len = 0;
        MapleReplyPoll::Chunk {
            words: len,
            is_final: true,
        }
    }

    fn line_pattern(&mut self, port: u8, pattern: Pattern, _now: u64) {
        if port < 2 && pattern == Pattern::Reset {
            self.state.modes[usize::from(port)] = MaplePortMode::Waiting;
        }
    }
}

/// Static G1 DMA adapter connecting [`Cartridge`] to Holly's [`G1Endpoint`].
pub struct AtomiswaveG1 {
    cart: Cartridge,
    /// Populated program socket limit for `StreamSource::Program` truncation checks.
    program_limit: u64,
}

impl AtomiswaveG1 {
    /// The cartridge, or the empty slot, on the G1 bus.
    #[must_use]
    pub fn new(cart: Cartridge) -> Self {
        let program_limit = u64::from(cart.image().program_end());
        Self {
            cart,
            program_limit,
        }
    }

    #[must_use]
    pub const fn cartridge(&self) -> &Cartridge {
        &self.cart
    }

    pub const fn cartridge_mut(&mut self) -> &mut Cartridge {
        &mut self.cart
    }

    fn stream_remaining(&self) -> u64 {
        // Holly moves the bytes whether or not a cartridge drives them.
        if self.cart.image().board() == CartridgeBoard::Unpopulated {
            return u64::MAX;
        }
        let end = match self.cart.state().source {
            StreamSource::Program => self.program_limit,
            StreamSource::Record | StreamSource::File => u64::from(self.cart.image().size()),
        };
        end.saturating_sub(self.cart.current_stream_physical_addr())
    }
}

impl G1Endpoint for AtomiswaveG1 {
    fn readiness(&self, request: Move) -> G1Readiness {
        if !request.to_memory {
            return G1Readiness::Error(G1Fault::UnsupportedDirection);
        }
        if self.stream_remaining() < UNIT_BYTES as u64 {
            return G1Readiness::Error(G1Fault::EndpointFault);
        }
        G1Readiness::Ready {
            transfer_ticks: G1_TICKS_PER_UNIT,
        }
    }

    fn peek_unit(&self, request: Move, out: &mut [u8; UNIT_BYTES]) -> u8 {
        if !request.to_memory {
            return 0;
        }
        *out = self.cart.peek_unit(UNIT_BYTES);
        u8::try_from(UNIT_BYTES).unwrap_or(32)
    }

    fn commit_unit(&mut self, request: Move, _data: &[u8; UNIT_BYTES], valid_bytes: u8) {
        if !request.to_memory {
            return;
        }
        let mut st = self.cart.save_state();
        st.stream_pos = st.stream_pos.saturating_add(u64::from(valid_bytes));
        st.dma_dest = request.memory.wrapping_add(u32::from(valid_bytes));
        st.dma_transferred = st.dma_transferred.saturating_add(u32::from(valid_bytes));
        let _ = self.cart.load_state(st);
    }
}

/// Static [`BoardEndpoints`] implementation for Sammy Atomiswave.
pub struct AtomiswaveEndpoints {
    memory: BootMemory,
    g1: AtomiswaveG1,
    maple: AtomiswaveMaple,
}

impl AtomiswaveEndpoints {
    #[must_use]
    pub const fn new(memory: BootMemory, g1: AtomiswaveG1, dips: DipSwitches) -> Self {
        Self {
            memory,
            g1,
            maple: AtomiswaveMaple::new(dips),
        }
    }

    #[must_use]
    pub const fn boot_memory(&self) -> &BootMemory {
        &self.memory
    }

    pub const fn boot_memory_mut(&mut self) -> &mut BootMemory {
        &mut self.memory
    }

    #[must_use]
    pub const fn cartridge(&self) -> &Cartridge {
        self.g1.cartridge()
    }

    #[must_use]
    pub const fn cabinet_io(&self) -> &CabinetIo {
        self.maple.io()
    }
}

fn read_memory_word(mem: &mut BootMemory, now: u64, base: u32, offset: u32, width: u8) -> u32 {
    let mut bytes = [0u8; 4];
    let len = usize::from(width.min(4));
    for (i, slot) in bytes[..len].iter_mut().enumerate() {
        let addr = base
            .wrapping_add(offset)
            .wrapping_add(u32::try_from(i).unwrap_or(0));
        *slot = mem.read_byte(now, addr).unwrap_or(FLASH_ERASED);
    }
    u32::from_le_bytes(bytes)
}

fn peek_memory_word(mem: &BootMemory, base: u32, offset: u32, width: u8) -> u32 {
    let mut bytes = [0u8; 4];
    let len = usize::from(width.min(4));
    for (i, slot) in bytes[..len].iter_mut().enumerate() {
        let addr = base
            .wrapping_add(offset)
            .wrapping_add(u32::try_from(i).unwrap_or(0));
        *slot = mem.peek_byte(addr).unwrap_or(FLASH_ERASED);
    }
    u32::from_le_bytes(bytes)
}

fn write_memory_word(mem: &mut BootMemory, now: u64, base: u32, offset: u32, width: u8, val: u32) {
    let bytes = val.to_le_bytes();
    let len = usize::from(width.min(4));
    for (i, &byte) in bytes[..len].iter().enumerate() {
        let addr = base
            .wrapping_add(offset)
            .wrapping_add(u32::try_from(i).unwrap_or(0));
        let _ = mem.write_byte(now, addr, byte);
    }
}

impl BoardEndpoints for AtomiswaveEndpoints {
    type G1 = AtomiswaveG1;
    type Maple = AtomiswaveMaple;

    fn read_boot(&mut self, offset: u32, width: u8, now: u64) -> u32 {
        read_memory_word(&mut self.memory, now, BOOT_FLASH_BASE, offset, width)
    }

    fn write_boot(&mut self, offset: u32, width: u8, value: u32, now: u64) {
        write_memory_word(&mut self.memory, now, BOOT_FLASH_BASE, offset, width, value);
    }

    fn peek_boot(&self, offset: u32, width: u8) -> u32 {
        peek_memory_word(&self.memory, BOOT_FLASH_BASE, offset, width)
    }

    fn boot_reads_array(&self) -> bool {
        self.memory.reads_array()
    }

    fn read_backup(&mut self, offset: u32, width: u8, now: u64) -> u32 {
        read_memory_word(&mut self.memory, now, SRAM_BASE, offset, width)
    }

    fn write_backup(&mut self, offset: u32, width: u8, value: u32, now: u64) {
        write_memory_word(&mut self.memory, now, SRAM_BASE, offset, width, value);
    }

    fn peek_backup(&self, offset: u32, width: u8) -> u32 {
        peek_memory_word(&self.memory, SRAM_BASE, offset, width)
    }

    fn read_g1_reg(&mut self, offset: u32, width: u8, _now: u64) -> u32 {
        self.peek_g1_reg(offset, width)
    }

    fn write_g1_reg(&mut self, offset: u32, _width: u8, value: u32, _now: u64) {
        let slot = u16::try_from(offset & 0xFC).unwrap_or(0);
        if offset.trailing_zeros() >= 2 {
            let [lo, hi, ..] = value.to_le_bytes();
            let _ = self.g1.cart.write_reg(slot, u16::from_le_bytes([lo, hi]));
        }
    }

    fn peek_g1_reg(&self, offset: u32, _width: u8) -> u32 {
        let slot = u16::try_from(offset & 0xFC).unwrap_or(0);
        let word = self.g1.cartridge().read_reg(slot).map_or(0, u32::from);
        let shift = (offset & 3) * 8;
        word >> shift
    }

    fn g1(&self) -> &Self::G1 {
        &self.g1
    }

    fn g1_mut(&mut self) -> &mut Self::G1 {
        &mut self.g1
    }

    fn maple(&self) -> &Self::Maple {
        &self.maple
    }

    fn maple_mut(&mut self) -> &mut Self::Maple {
        &mut self.maple
    }

    fn read_g2(&mut self, physical: u32, width: u8, _now: u64) -> Option<u32> {
        self.peek_g2(physical, width)
    }

    fn write_g2(&mut self, physical: u32, _width: u8, value: u32, now: u64) -> bool {
        if !(G2_IO_BASE..G2_IO_BASE + 0x800).contains(&physical) {
            return false;
        }
        let rel = u16::try_from(physical - G2_IO_BASE).unwrap_or(0);
        let slot = rel & !3;
        let shift = (rel & 3) * 8;
        self.maple.io_mut().write_g2(now, slot, value << shift)
    }

    fn peek_g2(&self, physical: u32, _width: u8) -> Option<u32> {
        if !(G2_IO_BASE..G2_IO_BASE + 0x800).contains(&physical) {
            return None;
        }
        let rel = u16::try_from(physical - G2_IO_BASE).unwrap_or(0);
        let slot = rel & !3;
        let shift = (rel & 3) * 8;
        self.maple.io().read_g2(slot).map(|word| word >> shift)
    }

    fn external_audio_sample(&mut self, _now: u64) -> [i16; 2] {
        [0, 0]
    }

    fn port_levels(&self, outputs: u32, levels: u32) -> u32 {
        let sense = match self.maple.io().dips().video_mode() {
            VideoMode::Vga31kHz => 0,
            VideoMode::Rgb15kHz => PDTRA_RGB_15KHZ,
        };
        (levels & outputs) | (sense & PDTRA_CABLE_MASK & !outputs)
    }

    fn next_event_at(&self) -> Option<u64> {
        self.memory.next_deadline()
    }

    fn step_to(&mut self, now: u64) {
        self.memory.settle(now);
    }

    fn reset(&mut self) {
        self.g1.cartridge_mut().reset();
        self.maple.reset();
    }
}

/// Deterministic event scheduler state on the `529_200_000_000 Hz` Arcade grid.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Schedule {
    #[id(1)]
    pub next_cpu: u64,
    #[id(2)]
    pub step_start: u64,
    #[id(3)]
    pub raster: u64,
    #[id(4)]
    pub render: u64,
    #[id(5)]
    pub on_chip: [u64; 3],
    #[id(6)]
    pub crystal: u64,
    #[id(7)]
    pub sample: u64,
    #[id(8)]
    pub host_sample_index: u64,
    #[id(9)]
    pub channels: [Option<u64>; CHANNELS],
    #[id(10)]
    pub sort: Option<u64>,
    #[id(11)]
    pub dmac: Option<u64>,
    #[id(12)]
    pub maple: Option<u64>,
    #[id(13)]
    pub maple_waiting_delay: bool,
    #[id(14)]
    pub demanded: bool,
    #[id(15)]
    pub fields: u64,
    #[id(16)]
    pub tick: u64,
}

impl Schedule {
    const fn free_clocks(&mut self) -> FreeClocks<'_> {
        FreeClocks {
            raster: &mut self.raster,
            render: &mut self.render,
            crystal: &mut self.crystal,
            on_chip: &mut self.on_chip,
        }
    }

    fn owed_at(&mut self, tick: u64) -> Owed {
        let given = &mut self.on_chip;
        let mut owed = [0u32; 3];
        for (i, period) in [CORE_PERIOD, BUS_PERIOD, MODULE_PERIOD]
            .into_iter()
            .enumerate()
        {
            let all = tick / period;
            owed[i] = clocks(all.saturating_sub(given[i]));
            given[i] = all;
        }
        Owed {
            core: owed[0],
            bus: owed[1],
            peripheral: owed[2],
        }
    }

    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            next_cpu: 0,
            step_start: 0,
            raster: 0,
            render: 0,
            on_chip: [0; 3],
            crystal: 0,
            sample: NATIVE_SAMPLE_PERIOD,
            host_sample_index: 0,
            channels: [None; CHANNELS],
            sort: None,
            dmac: None,
            maple: None,
            maple_waiting_delay: false,
            demanded: false,
            fields: 0,
            tick: 0,
        }
    }

    fn reset_devices(&mut self) {
        self.channels = [None; CHANNELS];
        self.sort = None;
        self.dmac = None;
        self.maple = None;
        self.maple_waiting_delay = false;
        self.demanded = false;
        self.step_start = self.next_cpu;
    }

    fn hold_dma(&mut self, at: u64) {
        for slot in self
            .channels
            .iter_mut()
            .chain([&mut self.sort, &mut self.dmac])
        {
            if *slot == Some(at) {
                *slot = Some(at.saturating_add(CORE_PERIOD));
            }
        }
    }

    fn validate(&self, cut: u64) -> Result<(), StateError> {
        let [core, bus, module] = self.on_chip;
        let counted_ok = self.tick == cut
            && self.raster <= cut
            && self
                .render
                .checked_mul(BUS_PERIOD)
                .is_some_and(|t| t <= cut)
            && core.checked_mul(CORE_PERIOD).is_some_and(|t| t <= cut)
            && bus.checked_mul(BUS_PERIOD).is_some_and(|t| t <= cut)
            && module.checked_mul(MODULE_PERIOD).is_some_and(|t| t <= cut)
            && self.crystal <= BoardProfile::ATOMISWAVE.clocks.crystal_cycles(cut)
            && self.sample >= NATIVE_SAMPLE_PERIOD
            && self.sample % NATIVE_SAMPLE_PERIOD == 0
            && self.sample <= cut.saturating_add(NATIVE_SAMPLE_PERIOD)
            && self.host_sample_index == cut.div_ceil(HOST_SAMPLE_PERIOD)
            && self.next_cpu % CORE_PERIOD == 0
            && self.step_start % CORE_PERIOD == 0
            && self.step_start <= self.next_cpu
            && self.next_cpu >= cut
            && self.next_cpu - cut <= LONGEST_STEP * CORE_PERIOD;
        if !counted_ok {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// Path `[1, 0, 0, 0]` (`AAWB`): schedule and cabinet I/O latches.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct BoardScalars {
    #[id(1)]
    pub schedule: Schedule,
    #[id(2)]
    pub io: CabinetIoState,
}

/// Path `[3, 0, 0, 0]` (`AAWH`): Holly CORE, TA, YUV, SPG, DMA and Maple host.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct HollyScalars {
    #[id(1)]
    pub core: CoreRegs,
    #[id(2)]
    pub irq: Interrupts,
    #[id(3)]
    pub control: Control,
    #[id(4)]
    pub spg: Spg,
    #[id(5)]
    pub render: RenderControl,
    #[id(6)]
    pub ta: TileAccelerator,
    #[id(7)]
    pub yuv: YuvConverter,
    #[id(8)]
    pub ta_dma: TaDma,
    #[id(9)]
    pub bus_dma: BusDma,
    #[id(10)]
    pub g1_timing: G1Timing,
    #[id(11)]
    pub maple: MapleHost,
    #[id(12)]
    pub maple_cont: MapleContinuation,
    #[id(13)]
    pub pending_render: bool,
    #[id(14)]
    pub pending_reset: bool,
}

/// Path `[4, 0, 0, 0]` (`AAWA`): AICA sound registers, ARM clock debt and RTC.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct AudioScalars {
    #[id(1)]
    pub sound: SoundState,
    #[id(2)]
    pub rtc: Clock,
}

/// Complete serializable scalar state of an Atomiswave cabinet.
#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    pub board: BoardScalars,
    #[id(2)]
    pub sh4: Sh7750,
    #[id(3)]
    pub holly: HollyScalars,
    #[id(4)]
    pub audio: AudioScalars,
    #[id(5)]
    pub arm: Arm60State,
    #[id(6)]
    pub cart: CartridgeState,
    #[id(7)]
    pub flash: BootFlashState,
    #[id(8)]
    pub maple: MapleBridgeState,
    #[id(9)]
    pub resampler: CdResampler,
}

macro_rules! instances {
    ($s:ident, $each:ident) => {
        $each!([1, 0, 0, 0], CHUNK_BOARD, 1_u16, BoardScalars, $s.board);
        $each!([2, 0, 0, 0], CHUNK_SH4, 1_u16, Sh7750, $s.sh4);
        $each!([3, 0, 0, 0], CHUNK_HOLLY, 1_u16, HollyScalars, $s.holly);
        $each!([4, 0, 0, 0], CHUNK_AUDIO, 1_u16, AudioScalars, $s.audio);
        $each!([4, 1, 0, 0], CHUNK_ARM, 1_u16, Arm60State, $s.arm);
        $each!([5, 0, 0, 0], CHUNK_CART, 1_u16, CartridgeState, $s.cart);
        $each!([6, 0, 0, 0], CHUNK_FLASH, 1_u16, BootFlashState, $s.flash);
        $each!([7, 0, 0, 0], CHUNK_MAPLE, 1_u16, MapleBridgeState, $s.maple);
        $each!(
            [9, 0, 0, 0],
            CHUNK_RESAMPLER,
            1_u16,
            CdResampler,
            $s.resampler
        );
    };
}

impl Scalars {
    fn holly_board_state(&self) -> HollyBoardState {
        HollyBoardState {
            kind: BoardProfile::ATOMISWAVE.kind,
            now: self.board.schedule.tick,
            sh4: self.sh4,
            core: self.holly.core,
            irq: self.holly.irq,
            control: self.holly.control,
            spg: self.holly.spg,
            render: self.holly.render,
            ta: self.holly.ta,
            yuv: self.holly.yuv,
            ta_dma: self.holly.ta_dma,
            bus_dma: self.holly.bus_dma,
            g1_timing: self.holly.g1_timing,
            maple: self.holly.maple,
            maple_cont: self.holly.maple_cont,
            sound: self.audio.sound,
            arm: self.arm,
            rtc: self.audio.rtc,
            resampler: self.resampler,
            pending_render: self.holly.pending_render,
            pending_reset: self.holly.pending_reset,
        }
    }

    pub(crate) fn describe_instances<W: Put>(w: &mut W) {
        macro_rules! describe {
            ($path:expr, $tag:expr, $version:expr, $ty:ty, $field:expr) => {
                w.put(&$path);
                w.put(&$tag);
                $version.put(w);
                <$ty>::describe(w);
            };
        }
        instances!(unused, describe);
    }

    pub(crate) fn hashes(&self, mut emit: impl FnMut([u8; 4], [u8; 4], u64)) {
        macro_rules! hash {
            ($path:expr, $tag:expr, $version:expr, $ty:ty, $field:expr) => {
                emit($path, $tag, scalar_hash($path, $tag, &$field));
            };
        }
        instances!(self, hash);
    }

    pub(crate) fn visit_file<V: Visitor>(&mut self, visitor: &mut V) -> Result<(), FileError> {
        macro_rules! visit {
            ($path:expr, $tag:expr, $version:expr, $ty:ty, $field:expr) => {
                visitor.instance(
                    $path,
                    &Schema {
                        tag: $tag,
                        version: $version,
                        previous: None,
                    },
                    &mut $field,
                )?;
            };
        }
        instances!(self, visit);
        Ok(())
    }

    /// Validate all Atomiswave scalar invariants at published `cut`.
    ///
    /// # Errors
    /// Rejects out-of-range cuts, DIP/input masks, chip states or mismatched config.
    pub fn validate_cut(&self, config: &Config, cut: Time) -> Result<(), StateError> {
        if cut.domain != top_time::DomainId::Arcade {
            return Err(StateError::InvalidScalar);
        }
        let tick = cut.edge;
        self.board.schedule.validate(tick)?;
        self.board.io.validate()?;
        if self.board.io.dips.packed() != config.dips {
            return Err(StateError::InvalidScalar);
        }
        self.cart.validate(config.cart_board)?;
        self.flash.validate(&config.flash_config, tick)?;
        self.maple.validate()?;
        if !self.sh4.is_valid()
            || !self.holly.ta.is_valid()
            || !self.holly.bus_dma.is_valid()
            || !self.holly.maple_cont.is_valid()
            || !self.resampler.valid()
        {
            return Err(StateError::InvalidScalar);
        }
        top_holly_board::Sound::validate(&self.audio.sound, &self.arm)?;
        Ok(())
    }
}

/// Assembled Sammy Atomiswave cabinet owned by [`crate::ArcadeMachine::Atomiswave`].
pub struct Cabinet {
    pub(crate) params: Parameters,
    pub(crate) game: &'static GameDef,
    board: HollyBoard,
    endpoints: AtomiswaveEndpoints,
    schedule: Schedule,
    frame_rgb: Box<[u8]>,
    pixels: Box<[u32]>,
    scanline: Vec<Output>,
    /// The cached blocks of Balanced.
    runner: Option<Box<HollyBlockRunner>>,
    /// Brings every clock up to the present before each part, which is the
    /// reference for the clocks that run free.
    #[cfg(test)]
    pub(crate) settle_each_part: bool,
}

/// Regions that hold cartridge ROMs.
const CART_REGIONS: [RegionId; 3] = [sets::CART_PROGRAM, sets::CART_DATA, sets::CARTRIDGE];

fn declares(game: &GameDef, region: RegionId) -> bool {
    game.set.regions.iter().any(|r| r.id == region)
}

/// Whether `game` needs the network board of its cabinet, which is not
/// emulated. Its files can be checked, but it cannot start.
#[must_use]
pub fn needs_network_board(game: &GameDef) -> bool {
    game.driver.board_id == BoardId::Atomiswave && declares(game, sets::COMM_MODULE)
}

/// The board and the key of a commercial cartridge.
fn catalogued(game: &GameDef) -> Option<&'static CartridgeSet> {
    CARTRIDGES
        .iter()
        .copied()
        .find(|cartridge| cartridge.game.set.set_name == game.set.set_name)
}

/// Retained memories of a cabinet. Each one has its own save file.
#[derive(Clone, Copy, Debug, Default)]
pub struct Saves<'a> {
    /// 128 KiB battery SRAM.
    pub sram: Option<&'a [u8]>,
    /// [`BootMemory::flash_changes`] of the same firmware image.
    pub boot_flash: Option<&'a [u8]>,
}

/// The boot flash that the regions fit, with its firmware image.
#[must_use]
pub fn boot_flash_image(regions: &LoadedRegions) -> Option<(BootFlashKind, &[u8])> {
    let ic23 = regions
        .get(sets::BOOT_FLASH_IC23)
        .map(|image| (BootFlashKind::Ic23, image));
    ic23.or_else(|| {
        regions
            .get(sets::BOOT_FLASH_IC48)
            .map(|image| (BootFlashKind::Ic48, image))
    })
}

fn build_boot_memory(
    regions: &LoadedRegions,
    saves: Saves<'_>,
) -> Result<(BootMemory, BootFlashKind, BootFlashConfig), StateError> {
    let (kind, flash_bytes) = boot_flash_image(regions).ok_or(StateError::Identity)?;
    let config = match kind {
        BootFlashKind::Ic23 => BootFlashConfig::ic23_default(),
        BootFlashKind::Ic48 => BootFlashConfig::ic48_default(),
    };
    let mut mem = BootMemory::new(config, flash_bytes, 0).map_err(|_| StateError::Identity)?;
    if let Some(changes) = saves.boot_flash {
        mem.load_flash_changes(changes)
            .map_err(|_| StateError::IncompatibleOption(BOOT_FLASH_CHANGES_OPTION))?;
    }
    if let Some(sram) = saves.sram {
        if sram.len() != SRAM_BYTES {
            return Err(StateError::InvalidScalar);
        }
        mem.load_sram(sram).map_err(|_| StateError::InvalidScalar)?;
    }
    Ok((mem, kind, config))
}

/// The cartridge that `cartridge` describes, with the ROM bytes of `regions`.
fn commercial_cartridge(
    cartridge: &CartridgeSet,
    regions: &LoadedRegions,
) -> Result<Cartridge, StateError> {
    let set = cartridge.game.set;
    let bytes = regions.get(sets::CARTRIDGE).ok_or(StateError::Identity)?;
    let erased = set
        .regions
        .iter()
        .find(|r| r.id == sets::CARTRIDGE)
        .map_or(0xFF, |r| r.erased);
    let (board, limit) = match cartridge.board {
        CartridgeKind::Type1 => (CartridgeBoard::Type1, SINGLE_BANK_CART_BYTES),
        CartridgeKind::Type2 => (CartridgeBoard::Type2, MAX_CART_BYTES),
        CartridgeKind::Type3 => (CartridgeBoard::Type3, SINGLE_BANK_CART_BYTES),
        CartridgeKind::Development => (CartridgeBoard::Development, SINGLE_BANK_CART_BYTES),
    };
    let size = bytes.len().min(limit);
    // The header states the data-area base (`Cartridge::keyed`).
    let mut image =
        CartridgeImage::new(board, size, 0, erased).map_err(|_| StateError::Identity)?;
    let mut roms: Vec<_> = set
        .entries
        .iter()
        .filter(|e| e.region == sets::CARTRIDGE)
        .map(|e| (e.offset, e.offset + e.length))
        .collect();
    roms.sort_unstable();
    // Where two ROMs meet, the socket with the higher address answers.
    let limits = roms.iter().skip(1).map(|&(base, _)| base).chain([size]);
    for (&(base, end), limit) in roms.iter().zip(limits) {
        let rom = bytes
            .get(base..end.min(limit))
            .ok_or(StateError::Identity)?;
        let base = u32::try_from(base).map_err(|_| StateError::Identity)?;
        image
            .place_socket(base, rom.into())
            .map_err(|_| StateError::Identity)?;
    }
    Cartridge::keyed(image, cartridge.key)
        .map_err(|error| StateError::IncompatibleOption(error.reason()))
}

/// A diagnostic cartridge: a program region at 0 and a data region at the
/// data-area base of the smallest board that holds them. A diagnostic that has
/// only a boot flash leaves the slot empty.
fn diagnostic_cartridge(regions: &LoadedRegions) -> Result<Cartridge, StateError> {
    if CART_REGIONS.iter().all(|&r| regions.get(r).is_none()) {
        return Ok(Cartridge::new(CartridgeImage::unpopulated(0xFF)));
    }
    let program = regions.get(sets::CART_PROGRAM).unwrap_or_default();
    let data = regions.get(sets::CART_DATA).unwrap_or_default();
    let fits = |data_base: u32, limit: usize| {
        program.len() <= data_base as usize && data.len() <= limit - data_base as usize
    };
    let (board, data_base) = if fits(TYPE1_DATA_BASE, SINGLE_BANK_CART_BYTES) {
        (CartridgeBoard::Type1, TYPE1_DATA_BASE)
    } else if fits(TYPE2_DATA_BASE, MAX_CART_BYTES) {
        (CartridgeBoard::Type2, TYPE2_DATA_BASE)
    } else {
        return Err(StateError::Identity);
    };
    let size = if data.is_empty() {
        program.len()
    } else {
        data_base as usize + data.len()
    };
    let mut image =
        CartridgeImage::new(board, size, data_base, 0xFF).map_err(|_| StateError::Identity)?;
    for (base, bytes) in [(0, program), (data_base, data)] {
        if !bytes.is_empty() {
            image
                .place_socket(base, bytes.into())
                .map_err(|_| StateError::Identity)?;
        }
    }
    Ok(Cartridge::new(image))
}

impl Cabinet {
    /// Assemble an Atomiswave cabinet from verified regions, DIPs and its
    /// retained memories.
    ///
    /// # Errors
    /// Refuses a commercial cartridge whose program does not match its key, a
    /// set that needs the network board, a cartridge that the catalogue does
    /// not hold, invalid DIP bits, missing boot flash, oversized cartridge
    /// regions, wrong-length SRAM or boot flash changes of another image.
    pub(crate) fn new(
        game: &'static GameDef,
        regions: &LoadedRegions,
        dips_byte: u8,
        saves: Saves<'_>,
    ) -> Result<Box<Self>, StateError> {
        Self::with_cartridge(game, regions, dips_byte, saves, catalogued(game))
    }

    /// [`Self::new`] with the board and key of the cartridge given.
    pub(crate) fn with_cartridge(
        game: &'static GameDef,
        regions: &LoadedRegions,
        dips_byte: u8,
        saves: Saves<'_>,
        cartridge: Option<&CartridgeSet>,
    ) -> Result<Box<Self>, StateError> {
        if needs_network_board(game) || regions.get(sets::COMM_MODULE).is_some() {
            return Err(StateError::IncompatibleOption(NETWORK_BOARD_OPTION));
        }
        let dips = DipSwitches::from_packed(dips_byte).ok_or(StateError::InvalidScalar)?;
        let (memory, flash_kind, flash_config) = build_boot_memory(regions, saves)?;
        let cart = if let Some(cartridge) = cartridge {
            commercial_cartridge(cartridge, regions)?
        } else if CART_REGIONS
            .iter()
            .all(|&r| !declares(game, r) && regions.get(r).is_none())
        {
            Cartridge::new(CartridgeImage::unpopulated(0xFF))
        } else if game.set.set_name.starts_with("aw_diag") {
            diagnostic_cartridge(regions)?
        } else {
            // A cartridge set that lost its images is not an empty slot.
            return Err(StateError::IncompatibleOption(UNKNOWN_CARTRIDGE_OPTION));
        };
        let config = Config {
            flash_kind,
            flash_config,
            cart_board: cart.image().board(),
            cart_key: cart.logic().key(),
            dips: dips_byte,
        };
        let g1 = AtomiswaveG1::new(cart);
        let mut board = HollyBoard::power_on(BoardProfile::ATOMISWAVE);
        let endpoints = AtomiswaveEndpoints::new(memory, g1, dips);
        board.sync_lines(&endpoints);
        let params = Parameters::atomiswave(game.driver, dips_byte, regions, config);
        Ok(Box::new(Self {
            params,
            game,
            board,
            endpoints,
            schedule: Schedule::power_on(),
            frame_rgb: vec![0u8; WIDTH * HEIGHT * 3].into_boxed_slice(),
            pixels: vec![0xFF00_0000u32; WIDTH * HEIGHT].into_boxed_slice(),
            scanline: vec![Output::default(); WIDTH],
            runner: None,
            #[cfg(test)]
            settle_each_part: false,
        }))
    }

    #[must_use]
    pub const fn board(&self) -> &HollyBoard {
        &self.board
    }

    #[must_use]
    pub const fn endpoints(&self) -> &AtomiswaveEndpoints {
        &self.endpoints
    }

    #[must_use]
    pub const fn boot_memory(&self) -> &BootMemory {
        self.endpoints.boot_memory()
    }

    #[must_use]
    pub const fn cartridge(&self) -> &Cartridge {
        self.endpoints.cartridge()
    }

    #[must_use]
    pub const fn cabinet_io(&self) -> &CabinetIo {
        self.endpoints.cabinet_io()
    }

    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.schedule.tick
    }

    #[must_use]
    pub const fn fields_completed(&self) -> u64 {
        self.schedule.fields
    }

    #[must_use]
    pub fn frame_rgb(&self) -> &[u8] {
        &self.frame_rgb
    }

    #[must_use]
    pub fn sram(&self) -> &[u8] {
        self.endpoints.boot_memory().sram_bytes()
    }

    #[must_use]
    pub fn boot_flash(&self) -> &[u8] {
        self.endpoints.boot_memory().flash_bytes()
    }

    /// The part of the game's header that the firmware copies to `18000` of
    /// the boot flash (quirk 6).
    #[must_use]
    pub fn copied_header(&self) -> [u8; COPIED_HEADER_BYTES] {
        self.cartridge().first_bytes()
    }

    /// Host cache token of the boot flash ([`BootMemory::flash_revision`]).
    #[must_use]
    pub fn boot_flash_revision(&self) -> u64 {
        self.endpoints.boot_memory().flash_revision()
    }

    /// What the machine changed in the boot flash ([`BootMemory::flash_changes`]).
    #[must_use]
    pub fn boot_flash_changes(&self) -> Vec<u8> {
        self.endpoints.boot_memory().flash_changes()
    }

    /// The cartridge slot, to fit a cartridge that no set describes.
    #[cfg(test)]
    pub(crate) const fn slot_mut(&mut self) -> &mut AtomiswaveG1 {
        &mut self.endpoints.g1
    }

    pub(crate) fn set_inputs(&mut self, held: CabinetInput) {
        let players = held.players.map(|p| p.bits);
        let _ = self.endpoints.maple.io_mut().set_inputs(
            self.schedule.tick,
            players,
            held.switches.bits,
        );
    }

    pub(crate) fn inputs(&self) -> CabinetInput {
        let io = self.endpoints.cabinet_io().state();
        CabinetInput {
            players: io.players.map(|bits| PlayerInput { bits }),
            switches: CabinetSwitches { bits: io.switches },
        }
    }

    /// The SH-4 runs in cached blocks where the result is the same.
    #[must_use]
    pub const fn balanced(&self) -> bool {
        self.runner.is_some()
    }

    /// Turns the cached blocks on or off, at any cut. Off after a mount, and
    /// not part of a state.
    pub(crate) fn set_balanced(&mut self, on: bool) {
        if on != self.balanced() {
            self.runner = on.then(|| Box::new(HollyBlockRunner::new(self.board.profile())));
        }
    }

    /// Instructions that ran in the blocks.
    #[cfg(test)]
    pub(crate) fn block_instructions(&self) -> u64 {
        self.runner
            .as_ref()
            .map_or(0, |runner| runner.engine().stats().block_instructions)
    }

    pub(crate) fn reset(&mut self) {
        let pixel_before = self.pixel_period();
        self.board.reset(&mut self.endpoints);
        self.keep_pace(pixel_before);
        self.schedule.reset_devices();
        self.arm_devices(self.schedule.tick);
    }

    pub(crate) fn scalars(&self) -> Scalars {
        let hb = self.board.save_state();
        Scalars {
            board: BoardScalars {
                schedule: self.schedule,
                io: self.endpoints.cabinet_io().save_state(),
            },
            sh4: hb.sh4,
            holly: HollyScalars {
                core: hb.core,
                irq: hb.irq,
                control: hb.control,
                spg: hb.spg,
                render: hb.render,
                ta: hb.ta,
                yuv: hb.yuv,
                ta_dma: hb.ta_dma,
                bus_dma: hb.bus_dma,
                g1_timing: hb.g1_timing,
                maple: hb.maple,
                maple_cont: hb.maple_cont,
                pending_render: hb.pending_render,
                pending_reset: hb.pending_reset,
            },
            audio: AudioScalars {
                sound: hb.sound,
                rtc: hb.rtc,
            },
            arm: hb.arm,
            cart: self.endpoints.cartridge().save_state(),
            flash: self.endpoints.boot_memory().save_state(),
            maple: self.endpoints.maple.save_state(),
            resampler: hb.resampler,
        }
    }

    pub(crate) fn load_scalars(&mut self, s: &Scalars) {
        let hb = s.holly_board_state();
        let res = self.board.restore_state(&hb);
        debug_assert!(res.is_ok(), "validated HollyBoardState");
        let res = self.endpoints.maple.io_mut().load_state(s.board.io);
        debug_assert!(res.is_ok(), "validated CabinetIoState");
        let res = self.endpoints.g1.cartridge_mut().load_state(s.cart);
        debug_assert!(res.is_ok(), "validated CartridgeState");
        let res = self
            .endpoints
            .memory
            .load_state(s.flash, s.board.schedule.tick);
        debug_assert!(res.is_ok(), "validated BootFlashState");
        let res = self.endpoints.maple.load_state(s.maple);
        debug_assert!(res.is_ok(), "validated MapleBridgeState");
        self.schedule = s.board.schedule;
        self.board.sync_lines(&self.endpoints);
        self.refresh_frame_from_vram();
    }

    pub(crate) fn blocks(&self, mut f: impl FnMut(&MemBlock)) {
        self.board.blocks(&mut f);
        f(self.endpoints.memory.flash_block());
        f(self.endpoints.memory.sram_block());
    }

    pub(crate) fn blocks_mut(&mut self, mut f: impl FnMut(&mut MemBlock)) {
        self.board.blocks_mut(&mut f);
        f(self.endpoints.memory.flash_block_mut());
        f(self.endpoints.memory.sram_block_mut());
    }

    pub(crate) fn advance<X: Exec>(&mut self, exec: &mut Execution<'_, X>, sink: &mut impl Sink) {
        let before = self.schedule.tick;
        let target = exec.target();
        if target <= before {
            return;
        }
        let workers = exec.policy().workers();
        let mut due = self.due();
        // Controls or another state can have come since the last cut, so the
        // first part finds everything up to date.
        let mut stale = true;
        while self.schedule.next_cpu < target || due < target {
            if due <= self.schedule.next_cpu && due < target {
                self.events_at(due, sink, workers);
                due = self.due();
                continue;
            }
            if self.schedule.next_cpu < target
                && self.step_cpu_part(due.min(target), &mut stale, workers)
            {
                due = self.due();
            }
        }
        // The state at a cut does not tell which part settled last.
        self.settle_continuous(self.board.now(), sink);
        self.emit_host_audio_before(target, sink);
        self.schedule.tick = target;
        exec.note_commit(0, target - 1);
        exec.count(|c| c.masters[0].steps += target - before);
    }

    fn pixel_period(&self) -> u64 {
        let undivided = FbRCtrl(self.board.core().read(FB_R_CTRL)).vclk_undivided();
        self.board.profile().clocks.pixel_ticks(undivided)
    }

    fn keep_pace(&mut self, before: u64) {
        let after = self.pixel_period();
        if after != before {
            let now = self.board.now();
            let since = (now.saturating_sub(self.schedule.raster)) % after;
            self.schedule.raster = now.saturating_sub(since);
        }
    }

    fn settle_continuous(&mut self, tick: u64, sink: &mut impl Sink) {
        self.board.move_to(tick);
        let from = *self.board.spg();
        let raster = self.schedule.raster;
        self.board
            .settle_free(&mut self.endpoints, self.schedule.free_clocks());
        let to = *self.board.spg();
        if self.schedule.raster != raster && to.clock() == 0 {
            self.line_ended(from, to.line() == 0, sink);
        }
    }

    /// Runs the next part of the SH-4. Nothing is due before its start, so the
    /// clocks that run free stay behind until the part reaches a device. Returns
    /// true when the next event may have changed.
    fn step_cpu_part(&mut self, limit: u64, stale: &mut bool, workers: &dyn Workers) -> bool {
        let start = self.schedule.next_cpu;
        self.board.move_to(start);
        #[cfg(test)]
        {
            *stale |= self.settle_each_part;
        }
        if *stale {
            self.board
                .settle_free(&mut self.endpoints, self.schedule.free_clocks());
        }
        if !self.board.sh4().cpu.mid_step() {
            self.schedule.step_start = start;
            if self.board.sh4_mut().interrupt().is_some() {
                let step_ticks = u64::from(self.board.sh4().cpu.clocks().max(1)) * CORE_PERIOD;
                self.schedule.next_cpu = start + step_ticks;
                return false;
            }
            if self.board.sh4().cpu.asleep() {
                let aligned = limit.div_ceil(CORE_PERIOD) * CORE_PERIOD;
                self.schedule.next_cpu = aligned.max(start + CORE_PERIOD);
                return false;
            }
            if !*stale && let Some(touched) = self.run_blocks(start, limit, workers) {
                return touched;
            }
        }
        #[cfg(test)]
        if self.settle_each_part {
            self.part_with_settled_clocks(start, workers);
            return true;
        }
        let part = self
            .board
            .part_cpu_free(&mut self.endpoints, self.schedule.free_clocks());
        if part.event.is_none() {
            self.schedule.next_cpu = start + CORE_PERIOD;
        } else {
            let step_ticks = u64::from(self.board.sh4().cpu.clocks().max(1)) * CORE_PERIOD;
            self.schedule.next_cpu = start.max(self.schedule.step_start + step_ticks);
        }
        let changed = part.touched || *stale;
        *stale = false;
        if changed {
            self.service_requests(start, workers);
            self.arm_devices(start);
        }
        changed
    }

    /// Runs the SH-4 from `start` in cached blocks that end before `limit`.
    /// Returns whether the next event may have changed, or `None` when the
    /// next step goes part by part.
    fn run_blocks(&mut self, start: u64, limit: u64, workers: &dyn Workers) -> Option<bool> {
        let pass = self.board.run_blocks(
            self.runner.as_mut()?,
            &mut self.endpoints,
            self.schedule.free_clocks(),
            limit.saturating_sub(start) / CORE_PERIOD,
        )?;
        self.schedule.next_cpu = start + pass.cycles * CORE_PERIOD;
        if let Some(tick) = pass.touched {
            self.service_requests(tick, workers);
            self.arm_devices(tick);
        }
        Some(pass.touched.is_some())
    }

    #[cfg(test)]
    fn part_with_settled_clocks(&mut self, start: u64, workers: &dyn Workers) {
        let pixel_before = self.pixel_period();
        let mut schedule = self.schedule;
        let event = self
            .board
            .part_cpu_with_owed(&mut self.endpoints, || schedule.owed_at(start));
        self.schedule = schedule;
        self.schedule.next_cpu = if event.is_none() {
            start + CORE_PERIOD
        } else {
            let step_ticks = u64::from(self.board.sh4().cpu.clocks().max(1)) * CORE_PERIOD;
            start.max(self.schedule.step_start + step_ticks)
        };
        self.keep_pace(pixel_before);
        self.service_requests(start, workers);
        self.arm_devices(start);
    }

    fn events_at(&mut self, tick: u64, sink: &mut impl Sink, workers: &dyn Workers) {
        let pixel_before = self.pixel_period();
        self.settle_continuous(tick, sink);

        if self.schedule.sample == tick {
            self.emit_host_audio_before(tick, sink);
            let _ = self.board.step_sound_sample(&mut self.endpoints);
            self.schedule.sample = self.schedule.sample.saturating_add(NATIVE_SAMPLE_PERIOD);
        }

        self.endpoints.memory.settle(tick);

        if take(&mut self.schedule.maple, tick) {
            if self.schedule.maple_waiting_delay {
                self.schedule.maple_waiting_delay = false;
                self.board.maple_delay_over(&self.endpoints);
            }
            let _ = self.board.step_maple(&mut self.endpoints);
        }

        if self.board.sh4().cpu.holds_bus() {
            self.schedule.hold_dma(tick);
        }

        for (n, channel) in Channel::ALL.into_iter().enumerate() {
            if take(&mut self.schedule.channels[n], tick) {
                if channel == Channel::Drive {
                    let _ = self.board.step_g1_dma(&mut self.endpoints);
                } else {
                    let _ = self.board.step_bus_dma(channel, &mut self.endpoints);
                }
            }
        }

        if take(&mut self.schedule.sort, tick) {
            let _ = self.board.step_sort_dma(&mut self.endpoints);
        }

        let owed = self.schedule.owed_at(tick);
        if let Some(Overflow::Reset(kind)) =
            self.board.advance_sh4_clocks(owed, &mut self.endpoints)
        {
            self.board.sh4_mut().reset(kind);
        }

        if take(&mut self.schedule.dmac, tick)
            && let Some(unit) = self.board.step_sh4_dmac(&mut self.endpoints)
        {
            let both = unit.source.is_some() && unit.destination.is_some();
            let cost =
                u64::from(unit.bytes.div_ceil(8)) * if both { 2 * BUS_PERIOD } else { BUS_PERIOD };
            self.schedule.dmac = Some(tick.saturating_add(cost));
            if unit.channel == top_holly_board::TA_DMA_CHANNEL && unit.destination.is_none() {
                // Holly has its unit, and asks for the next one.
                self.schedule.demanded = false;
            }
        }

        self.keep_pace(pixel_before);
        self.service_requests(tick, workers);
        self.arm_devices(tick);
    }

    fn service_requests(&mut self, tick: u64, workers: &dyn Workers) {
        let req = self.board.take_requests();
        if req.render {
            let tiles =
                u32::try_from(self.board.render_snapshot().regions().count()).unwrap_or(u32::MAX);
            let end = tiles.max(1).saturating_mul(TILE_CLOCKS);
            let _ = self.board.execute_render(
                Duration {
                    isp: end,
                    tsp: end,
                    video: end,
                },
                &self.endpoints,
                workers,
            );
        }
        if req.reset {
            let pixel_before = self.pixel_period();
            self.board.reset(&mut self.endpoints);
            self.keep_pace(pixel_before);
            self.schedule.reset_devices();
            self.schedule.next_cpu = tick.div_ceil(CORE_PERIOD) * CORE_PERIOD;
            self.schedule.step_start = self.schedule.next_cpu;
        }
    }

    fn arm_devices(&mut self, now: u64) {
        // Maple host (delay after VBlank vs. active table/frame exchange).
        if self.board.maple().busy() && !self.board.maple().active() {
            if !self.schedule.maple_waiting_delay {
                self.schedule.maple_waiting_delay = true;
                let delay = self
                    .board
                    .profile()
                    .clocks
                    .ticks_from_ns(self.board.maple().delay_ns())
                    .max(1);
                self.schedule.maple = Some(now.saturating_add(delay));
            }
        } else if self.board.maple().active() {
            self.schedule.maple_waiting_delay = false;
            if let Some(poll_at) = self.board.maple_continuation().next_poll_at() {
                self.schedule.maple = Some(poll_at.max(now.saturating_add(1)));
            } else {
                arm(
                    &mut self.schedule.maple,
                    true,
                    now.saturating_add(BUS_PERIOD),
                );
            }
        } else {
            self.schedule.maple_waiting_delay = false;
            self.schedule.maple = None;
        }

        // Holly G1 DMA (Channel::Drive) via readiness poll.
        match self.board.g1_readiness(&self.endpoints) {
            G1Poll::Idle => self.schedule.channels[0] = None,
            G1Poll::Pending { retry_at, .. } => {
                self.schedule.channels[0] = retry_at.map(|at| at.max(now.saturating_add(1)));
            }
            G1Poll::Ready { transfer_ticks, .. } | G1Poll::End { transfer_ticks, .. } => {
                arm(
                    &mut self.schedule.channels[0],
                    true,
                    now.saturating_add(transfer_ticks.max(1)),
                );
            }
            G1Poll::Fault { .. } => {
                arm(
                    &mut self.schedule.channels[0],
                    true,
                    now.saturating_add(BUS_PERIOD),
                );
            }
        }

        // Other Holly bus DMA channels (G2 + Graphics).
        for (n, channel) in Channel::ALL.into_iter().enumerate().skip(1) {
            let active = self.board.bus_dma().next(channel).is_some();
            let cost = if channel == Channel::Graphics {
                ROOT_UNIT
            } else {
                G2_UNIT
            };
            arm(
                &mut self.schedule.channels[n],
                active,
                now.saturating_add(cost),
            );
        }

        // Holly TA sort DMA.
        let sort_active = self.board.ta_dma().sort().is_some();
        arm(
            &mut self.schedule.sort,
            sort_active,
            now.saturating_add(ROOT_UNIT),
        );

        // SH-4 on-chip DMAC (including TA channel 2 demand).
        let wanted = self.board.ta_dma().channel_2().is_some();
        self.schedule.demanded &= wanted;
        if wanted && !self.schedule.demanded {
            self.schedule.demanded = self
                .board
                .sh4_mut()
                .on_chip
                .dmac
                .demand(top_holly_board::TA_DMA_CHANNEL);
        }
        let dmac_ready = self.board.sh4().on_chip.cpg.clocked(Block::Dmac)
            && self.board.sh4().on_chip.dmac.pending();
        arm(
            &mut self.schedule.dmac,
            dmac_ready,
            now.saturating_add(BUS_PERIOD),
        );
    }

    fn due(&self) -> u64 {
        let s = &self.schedule;
        let mut due = s.sample;
        for slot in s
            .channels
            .into_iter()
            .chain([s.sort, s.dmac, s.maple])
            .flatten()
        {
            due = due.min(slot);
        }
        if let Some(flash_at) = self.endpoints.memory.next_deadline() {
            due = due.min(flash_at);
        }
        let raster_clocks = self.board.spg().clocks_to_event(self.board.core());
        due = due.min(
            s.raster
                .saturating_add(u64::from(raster_clocks).saturating_mul(self.pixel_period())),
        );
        if let Some(render_clocks) = self.board.render_control().next_event() {
            due = due.min(
                s.render
                    .saturating_add(u64::from(render_clocks))
                    .saturating_mul(BUS_PERIOD),
            );
        }
        let horizon = self.board.sh4_horizon();
        for (clocks_left, given, period) in [
            (horizon.core, s.on_chip[0], CORE_PERIOD),
            (horizon.bus, s.on_chip[1], BUS_PERIOD),
            (horizon.peripheral, s.on_chip[2], MODULE_PERIOD),
        ] {
            if let Some(c) = clocks_left {
                due = due.min(given.saturating_add(u64::from(c)).saturating_mul(period));
            }
        }
        due
    }

    fn emit_host_audio_before(&mut self, tick: u64, sink: &mut impl Sink) {
        while self
            .schedule
            .host_sample_index
            .saturating_mul(HOST_SAMPLE_PERIOD)
            < tick
        {
            let at = self.schedule.host_sample_index * HOST_SAMPLE_PERIOD;
            let sample = self.board.pull_host_audio_sample();
            sink.audio(at, sample);
            self.schedule.host_sample_index += 1;
        }
    }

    fn line_ended(&mut self, ended: Spg, field_done: bool, sink: &mut impl Sink) {
        self.rasterize_line(ended.field2(), ended.line());
        if field_done {
            self.schedule.fields = self.schedule.fields.saturating_add(1);
            let tick = self.schedule.raster.saturating_sub(1);
            sink.frame(tick, &self.pixels);
        }
    }

    fn rasterize_line(&mut self, field2: bool, line: u32) {
        let regs = self.board.core();
        let picture = self.board.picture(field2);
        if line < picture.first_line {
            return;
        }
        let row = (line - picture.first_line) as usize;
        let y = if SpgControl(regs.read(SPG_CONTROL)).interlace() {
            2 * row + usize::from(field2)
        } else {
            row
        };
        if y >= HEIGHT {
            return;
        }
        let shown = FbRCtrl(regs.read(FB_R_CTRL)).enable()
            && !VoControl(regs.read(VO_CONTROL)).blank_video();
        let border = border_colour(regs);
        let [_, br, bg, bb] = border.to_be_bytes();
        let border_argb = u32::from_be_bytes([0xFF, br, bg, bb]);
        let row_pixels = &mut self.pixels[y * WIDTH..(y + 1) * WIDTH];
        let row_rgb = &mut self.frame_rgb[y * WIDTH * 3..(y + 1) * WIDTH * 3];

        let width = (picture.width as usize).min(WIDTH);
        if shown
            && width > 0
            && self
                .board
                .read_scanline(field2, line, &mut self.scanline[..width])
        {
            for ((pixel, rgb), out) in row_pixels
                .iter_mut()
                .zip(row_rgb.chunks_exact_mut(3))
                .zip(&self.scanline[..width])
            {
                let [r, g, b] = out.colour;
                *pixel = u32::from_be_bytes([0xFF, r, g, b]);
                rgb[0] = r;
                rgb[1] = g;
                rgb[2] = b;
            }
            for (pixel, rgb) in row_pixels[width..]
                .iter_mut()
                .zip(row_rgb[width * 3..].chunks_exact_mut(3))
            {
                *pixel = border_argb;
                rgb[0] = br;
                rgb[1] = bg;
                rgb[2] = bb;
            }
        } else {
            row_pixels.fill(border_argb);
            for chunk in row_rgb.chunks_exact_mut(3) {
                chunk[0] = br;
                chunk[1] = bg;
                chunk[2] = bb;
            }
        }
    }

    fn refresh_frame_from_vram(&mut self) {
        let interlaced = SpgControl(self.board.core().read(SPG_CONTROL)).interlace();
        let (fields, rows): (&[bool], usize) = if interlaced {
            (&[false, true], HEIGHT / 2)
        } else {
            (&[false], HEIGHT)
        };
        for &field2 in fields {
            let first_line = self.board.picture(field2).first_line;
            for row in 0..rows {
                let line = first_line.saturating_add(u32::try_from(row).unwrap_or(0));
                self.rasterize_line(field2, line);
            }
        }
    }
}

fn arm(slot: &mut Option<u64>, active: bool, at: u64) {
    if !active {
        *slot = None;
    } else if slot.is_none() {
        *slot = Some(at);
    }
}

fn take(slot: &mut Option<u64>, at: u64) -> bool {
    let due = *slot == Some(at);
    if due {
        *slot = None;
    }
    due
}

const fn clocks(count: u64) -> u32 {
    if count > u32::MAX as u64 {
        u32::MAX
    } else {
        let b = count.to_le_bytes();
        u32::from_le_bytes([b[0], b[1], b[2], b[3]])
    }
}
