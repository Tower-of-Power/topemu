// SPDX-License-Identifier: MPL-2.0
//! # Sega NAOMI arcade cabinet driver
//!
//! ## Overview
//!
//! Composes [`top_holly_board::HollyBoard`] (`BoardProfile::NAOMI`: 32 MiB
//! main SDRAM, 16 MiB CLX2 VRAM, 8 MiB AICA wave RAM on the `529_200_000_000 Hz`
//! `DomainId::Arcade` rational grid) with a static [`NaomiEndpoints`] adapter
//! backed by `top-arcade-naomi` ([`BootMemory`] 2 MiB read-only `IC27` EPROM +
//! 32 KiB direct battery-backed SRAM, [`Cartridge`] G1 word-latched PIO/DMA,
//! dual `93C46` serial EEPROMs [`NaomiEeproms`], and [`JvsIoNode`] Type 1
//! `837-13551` cabinet I/O bridged over `315-6146` MIE via Holly
//! [`MapleContinuation`]) (`docs/research/naomi/README.md` §§1–4, 6;
//! `docs/research/naomi/plan.md` §§1–5 M1).
//!
//! ## Register / physical memory map
//!
//! ```text
//! 0000_0000..=001F_FFFF  Boot EPROM (IC27 27C160, 2 MiB read-only)
//! 0020_0000..=0020_7FFF  32 KiB direct battery-backed SRAM (no flash decode)
//! 0020_8000..=005F_67FF  Unmapped (0040_0000..=005F_5FFF raises inhibited-area error)
//! 005F_6800..=005F_69FF  Holly system bus, TA DMA, interrupt masks/status
//! 005F_6C00..=005F_6CFF  Holly Maple host (port 0: 315-6146 MIE/JVS; 1..3 silent)
//! 005F_7000..=005F_70FF  G1 board ports (+00/+04 PIO addr, +08 PIO data,
//!                        +0C/+10 DMA addr, +14 board blocks, +78/+7C cart ID)
//! 005F_7400..=005F_74FF  Holly G1 DMA & cycle-timing registers
//! 005F_7800..=005F_78FF  Holly G2 DMA control
//! 005F_7C00..=005F_7CFF  Holly graphics DMA control
//! 005F_8000..=005F_9FFF  CLX2 A PowerVR2 CORE, TA, SPG, fog & palette tables
//! 0070_0000..=0070_7FFF  Yamaha AICA sound registers (ARM7DI reset at +2C00)
//! 0071_0000..=0071_000B  AICA 32.768 kHz battery-backed real-time clock
//! 0080_0000..=00FF_FFFF  8 MiB AICA shared wave RAM
//! 0400_0000..=04FF_FFFF  16 MiB CLX2 A VRAM (64-bit wide path)
//! 0500_0000..=05FF_FFFF  16 MiB CLX2 A VRAM (32-bit narrow path, U-5841)
//! 0C00_0000..=0DFF_FFFF  32 MiB SH-4 main SDRAM (mirrored at 0E00_0000)
//! 1000_0000..=11FF_FFFF  CLX2 A TA polygon, YUV and direct texture FIFOs
//!
//! Serial EEPROMs (93C46, 128 B each, distinct durable MemBlocks):
//!   Mainboard ×16: SH-4 PDTRA bits 2/3/5 = SK/DI/CS, bit 4 = DO
//!   MIE ×8:        315-6146 GPIO 3 bits 4/5/6 = DI/CS/SK, GPIO 5 bit 7 = DO
//!   SW1:1 monitor: MIE GPIO 5 bit 0 (1 = 31 kHz VGA, 0 = 15 kHz RGB)
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Exclusive Arcade cut and deterministic scheduling.** Events strictly
//!    before `target` execute in `plan.md` §4 tie order: SPG raster and render
//!    progress, 44.1 kHz AICA + ARM7DI sample (pulling 48 kHz host audio via
//!    `CdResampler` before pushing), dual `93C46` EEPROM programming deadlines,
//!    Maple DMA + `MapleContinuation`, Holly bus/G1/sort DMA (deferred on SH-4
//!    bus lock / `TAS`), SH-4 on-chip clocks and DMAC, then SH-4 instruction
//!    parts (`choice`, `plan.md` §4).
//! 2. **Boot EPROM vs. battery SRAM.** `IC27` is read-only; writes never mutate
//!    ROM or enter a flash FSM. `0x0020_0000..=0x0020_7FFF` is 32 KiB direct
//!    battery SRAM (`single-source`, `README.md` §3).
//! 3. **G1 independent PIO/DMA latches and protection boundary.** PIO
//!    (`+0x00/+0x04/+0x08`) and DMA (`+0x0C/+0x10/+0x14`) keep separate 32-bit
//!    latches where bit 31 enables auto-advance (`+2` per PIO word, `+32` per
//!    DMA burst) and bit 31 = 0 holds fixed-address mode (`single-source`,
//!    U-5842, U-5843). Debugger peeks never advance PIO or touch serial pins.
//!    Protected/encrypted commercial NAOMI sets (M1, M2 `315-5881`, M4
//!    `PIC16C621A`, GD-ROM/DIMM) refuse execution cleanly with
//!    `StateError::IncompatibleOption` (no keys, no substitutions, no
//!    title-keyed hacks; `plan.md` §§1 D6, 5 M1 & M3).
//! 4. **MIE (`315-6146`) Maple command `0x86` and Type 1 JVS I/O.** Port 0
//!    answers standard Maple lifecycle commands plus raw vendor command `0x86`
//!    (`0x03`/`0x0B` MIE ×8 EEPROM read/write, `0x13`/`0x15`/`0x17`/`0x19`/
//!    `0x33` JVS wire send/receive/retain/combined, `0x31` DIP/GPIO 5 sample),
//!    streaming replies longer than 8 words across 32-byte staging chunks via
//!    [`MapleContinuation`] (`single-source`, `README.md` §6, U-5860). Coin
//!    counters increment strictly on `0 -> 1` edges modulo `16,384`; repeated
//!    JVS `0x21` polls never double-count (`README.md` §9 quirk 7).
//! 5. **Dual 93C46 EEPROMs.** Mainboard ×16 EEPROM connects to SH-4 `PDTRA`
//!    bits 2..5; MIE ×8 EEPROM connects to MIE GPIO 3/5 and subcommands
//!    `0x03`/`0x0B`. Both persist independently of 32 KiB SRAM (`README.md` §3).
//!
//! ## Known unknowns
//!
//! - `U-5840` — NAOMI motherboard clock rates and phase relationships.
//! - `U-5841` — Narrow 16 MiB VRAM bank and page address bit selection.
//! - `U-5842` — G1 DMA tail bytes and board-count vs. Holly-length conflict.
//! - `U-5843` — G1 bus ownership, busy edges and transfer timing.
//! - `U-5860` — MIE Z80 instruction timing and Maple reply deadlines.
//! - `U-5861` — JVS address sense timing, turnaround and recovery.
//! - `U-5862` — Pointer and optical sampling latency.
//!
//! ## References
//!
//! - `docs/research/naomi/README.md:1–777` (hardware survey).
//! - `docs/research/naomi/plan.md:1–532` (reuse, grid, state layout, M1/M3).
//! - `crates/top-holly-board/src/board.rs:1–1907` (shared SH-4/Holly/PVR2/AICA runner).
//! - `crates/top-arcade-naomi/src/lib.rs:1–156` (memory, G1 cart, dual EEPROM, JVS).

use crate::{Parameters, Sink};
use alloc::{boxed::Box, vec, vec::Vec};
use top_aica::Clock;
use top_arcade::{
    BoardId, CabinetInput, CabinetSwitches, GameDef, LoadedRegions, PlayerInput,
    romset::naomi as sets,
};
use top_arcade_naomi::{
    cart::{
        CART_OFFSET_MASK, Cartridge, CartridgeDescriptor, CartridgeImage, CartridgeState,
        G1_TICKS_PER_UNIT, MAX_CART_BYTES,
    },
    io::{
        BUS_PERIOD, CABINET_COIN1, CABINET_COIN2, CABINET_SERVICE, CABINET_TEST, CABINET_TILT,
        CORE_PERIOD, DEFAULT_EEPROM_TIMING, EEPROM_BYTES, GRID_HZ, HOST_SAMPLE_PERIOD, JvsIoNode,
        JvsIoState, MIE_GPIO3_CLK_BIT, MIE_GPIO3_CS_BIT, MIE_GPIO3_DI_BIT,
        MIE_GPIO5_MONITOR_31KHZ_BIT, MIE_GPIO5_SERVICE_N_BIT, MIE_GPIO5_TEST_N_BIT, MODULE_PERIOD,
        NATIVE_SAMPLE_PERIOD, NaomiEeproms, NaomiEepromsState, PLAYER_DOWN, PLAYER_LEFT,
        PLAYER_PUSH1, PLAYER_PUSH2, PLAYER_PUSH3, PLAYER_PUSH4, PLAYER_PUSH5, PLAYER_PUSH6,
        PLAYER_RIGHT, PLAYER_START, PLAYER_UP, RTC_HZ, SH4_EEPROM_DO_BIT,
    },
    memory::{
        BOOT_ROM_BYTES, BOOT_ROM_ERASED, BoardConfig, BoardGeneration, BoardMemoryState,
        BoardRegion, BootMemory, MonitorMode, SRAM_BYTES,
    },
};
use top_arm::armv3::Arm60State;
use top_audio::CdResampler;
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
use top_holly_board::{BoardEndpoints, BoardProfile, HollyBoard, HollyBoardState, SoundState};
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

pub use top_arcade::romset::naomi::{DIAGNOSTIC_GAME, DRIVER, NAOMI_BIOS_DIAGNOSTIC};

/// Canonical visible framebuffer width (640 px VGA / 15 kHz active window).
pub const WIDTH: usize = 640;
/// Canonical visible framebuffer height (480 lines progressive window).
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
/// `315-6146` MIE staging window size in 32-bit words (`32` bytes, `README.md` §6).
const MIE_STAGING_WORDS: usize = 8;
/// Maximum Maple reply words buffered by MIE (`1` header + `67` payload words).
const MAX_MAPLE_REPLY: usize = 68;
/// Maximum JVS wire frame bytes retained or buffered in MIE.
const MAX_JVS_WIRE: usize = 128;
/// Free-status field length in bytes (matches standard Maple layout).
const FREE_FIELD_BYTES: usize = 40;
/// `PDTRA` cable sense bits 9:8 for 15 kHz RGB (`0b10`) vs. 31 kHz VGA (`0b00`).
const PDTRA_RGB_15KHZ: u32 = 0x0200;
const PDTRA_CABLE_MASK: u32 = 0x0300;

/// NAOMI MIE Maple vendor command (`README.md` §6).
pub const MIE_CMD_SUB: u8 = 0x86;
/// MIE command `0x86` subcommand codes (`README.md` §6).
pub const MIE_SUB_EEPROM_READ: u8 = 0x03;
pub const MIE_SUB_EEPROM_WRITE: u8 = 0x0B;
pub const MIE_SUB_JVS_RETAIN: u8 = 0x13;
pub const MIE_SUB_JVS_RECV: u8 = 0x15;
pub const MIE_SUB_JVS_SEND: u8 = 0x17;
pub const MIE_SUB_JVS_SEND_RETAINED: u8 = 0x19;
pub const MIE_SUB_DIP_SAMPLE: u8 = 0x31;
pub const MIE_SUB_JVS_RECV_THEN_SEND: u8 = 0x33;

/// MIE JVS status byte returned in `0x15`/`0x33` replies.
pub const MIE_JVS_STATUS_EMPTY: u8 = 0;
pub const MIE_JVS_STATUS_OK: u8 = 1;
pub const MIE_JVS_STATUS_FRAME_ERR: u8 = 2;
pub const MIE_JVS_STATUS_OVERFLOW: u8 = 3;

/// Refusal label for protected/encrypted NAOMI commercial sets and unverified
/// media boards (M3/M4 boundary).
pub const PROTECTED_CART_OPTION: &str = "NAOMI cartridge protection";

/// Chunk tags locked in `schemas/arcade.lock` (plus shared `AR60` in `schemas/shared.lock`).
pub const CHUNK_BOARD: [u8; 4] = *b"ANMB";
pub const CHUNK_SH4: [u8; 4] = *b"ANMS";
pub const CHUNK_HOLLY: [u8; 4] = *b"ANMH";
pub const CHUNK_AUDIO: [u8; 4] = *b"ANMA";
pub const CHUNK_ARM: [u8; 4] = *b"AR60";
pub const CHUNK_RESAMPLER: [u8; 4] = *b"ANMR";
pub const CHUNK_CART: [u8; 4] = *b"ANMC";
pub const CHUNK_EEPROMS: [u8; 4] = *b"ANME";
pub const CHUNK_MIE: [u8; 4] = *b"ANMM";

/// Optional persistent storage images loaded at NAOMI cabinet power-on.
#[derive(Clone, Copy, Debug, Default)]
pub struct Saves<'a> {
    /// 32 KiB motherboard battery-backed SRAM (`0x0020_0000..=0x0020_7FFF`).
    pub sram: Option<&'a [u8]>,
    /// 128 B mainboard ×16 `93C46` serial EEPROM (SH-4 `PDTRA`).
    pub eeprom_main: Option<&'a [u8]>,
    /// 128 B MIE ×8 `93C46` serial EEPROM (`315-6146` GPIO 3/5).
    pub eeprom_mie: Option<&'a [u8]>,
}

/// Immutable NAOMI cabinet configuration bound into machine identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Config {
    pub board: BoardConfig,
    pub cart: CartridgeDescriptor,
}

impl Config {
    /// Bytes folded into the machine fingerprint to distinguish board straps
    /// and cartridge profiles even when regions overlap.
    #[must_use]
    pub const fn identity_bytes(self) -> [u8; 7] {
        [
            self.board.generation as u8,
            self.board.region as u8,
            self.board.monitor as u8,
            self.board.sw1_bits,
            self.cart.profile as u8,
            self.cart.expected_device as u8,
            self.cart.attached_device as u8,
        ]
    }
}

/// Listening state of the NAOMI Maple port 0 MIE bridge.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
#[repr(u8)]
enum MaplePortMode {
    #[default]
    Waiting = 0,
    Running = 1,
    Killed = 2,
}

/// Serializable state of the `315-6146` MIE Maple-to-JVS bridge and Type 1
/// (`837-13551`) cabinet I/O node (path `[8, 0, 1, 0]`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct MieBridgeState {
    #[id(1)]
    mode: MaplePortMode,
    #[id(2)]
    reply_active: bool,
    #[id(3)]
    reply_len: u8,
    #[id(4)]
    reply_cursor: u8,
    #[id(5)]
    reply_words: [u32; MAX_MAPLE_REPLY],
    #[id(6)]
    jvs_reply_status: u8,
    #[id(7)]
    jvs_reply_len: u8,
    #[id(8)]
    jvs_reply: [u8; MAX_JVS_WIRE],
    #[id(9)]
    jvs_retained_len: u8,
    #[id(10)]
    jvs_retained: [u8; MAX_JVS_WIRE],
    #[id(11)]
    jvs: JvsIoState,
    #[id(12)]
    held_input: CabinetInput,
}

impl MieBridgeState {
    #[must_use]
    pub const fn reset_state() -> Self {
        Self {
            mode: MaplePortMode::Waiting,
            reply_active: false,
            reply_len: 0,
            reply_cursor: 0,
            reply_words: [0; MAX_MAPLE_REPLY],
            jvs_reply_status: MIE_JVS_STATUS_EMPTY,
            jvs_reply_len: 0,
            jvs_reply: [0; MAX_JVS_WIRE],
            jvs_retained_len: 0,
            jvs_retained: [0; MAX_JVS_WIRE],
            jvs: JvsIoState::reset_state(),
            held_input: CabinetInput::IDLE,
        }
    }

    /// Validate MIE bridge, staging buffer, JVS node and input invariants.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] on out-of-range lengths, invalid
    /// JVS node state, or input/JVS mismatch.
    pub fn validate(&self) -> Result<(), StateError> {
        if usize::from(self.reply_len) > MAX_MAPLE_REPLY
            || self.reply_cursor > self.reply_len
            || (!self.reply_active && (self.reply_len != 0 || self.reply_cursor != 0))
            || self.jvs_reply_status > MIE_JVS_STATUS_OVERFLOW
            || (self.jvs_reply_status != MIE_JVS_STATUS_OK && self.jvs_reply_len != 0)
            || usize::from(self.jvs_reply_len) > MAX_JVS_WIRE
            || usize::from(self.jvs_retained_len) > MAX_JVS_WIRE
            || !self.held_input.valid()
        {
            return Err(StateError::InvalidScalar);
        }
        self.jvs.validate()?;
        let expected_players = [
            map_player_to_jvs(self.held_input.players[0]),
            map_player_to_jvs(self.held_input.players[1]),
        ];
        let expected_switches = map_switches_to_jvs(self.held_input.switches);
        if self.jvs.players != expected_players || self.jvs.switches != expected_switches {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

const fn map_player_to_jvs(player: PlayerInput) -> u16 {
    let b = player.bits;
    let mut out = 0u16;
    if b & PlayerInput::START != 0 {
        out |= PLAYER_START;
    }
    if b & PlayerInput::UP != 0 {
        out |= PLAYER_UP;
    }
    if b & PlayerInput::DOWN != 0 {
        out |= PLAYER_DOWN;
    }
    if b & PlayerInput::LEFT != 0 {
        out |= PLAYER_LEFT;
    }
    if b & PlayerInput::RIGHT != 0 {
        out |= PLAYER_RIGHT;
    }
    if b & (1 << 4) != 0 {
        out |= PLAYER_PUSH1;
    }
    if b & (1 << 5) != 0 {
        out |= PLAYER_PUSH2;
    }
    if b & (1 << 6) != 0 {
        out |= PLAYER_PUSH3;
    }
    if b & (1 << 7) != 0 {
        out |= PLAYER_PUSH4;
    }
    if b & (1 << 8) != 0 {
        out |= PLAYER_PUSH5;
    }
    if b & (1 << 9) != 0 {
        out |= PLAYER_PUSH6;
    }
    out
}

const fn map_switches_to_jvs(switches: CabinetSwitches) -> u8 {
    let b = switches.bits;
    let mut out = 0u8;
    if b & CabinetSwitches::TEST != 0 {
        out |= CABINET_TEST;
    }
    if b & CabinetSwitches::TILT != 0 {
        out |= CABINET_TILT;
    }
    if b & CabinetSwitches::COIN1 != 0 {
        out |= CABINET_COIN1;
    }
    if b & CabinetSwitches::COIN2 != 0 {
        out |= CABINET_COIN2;
    }
    if b & CabinetSwitches::SERVICE1 != 0 {
        out |= CABINET_SERVICE;
    }
    out
}

/// Static NAOMI `315-6146` MIE Maple bridge owning the Type 1 JVS I/O node
/// and dual `93C46` EEPROMs so MIE command `0x86`, SH-4 `PDTRA` and cabinet
/// inputs share one authoritative state.
pub struct NaomiMieMaple {
    sw1_bits: u8,
    eeproms: NaomiEeproms,
    jvs: JvsIoNode,
    state: MieBridgeState,
}

impl NaomiMieMaple {
    #[must_use]
    pub fn new(sw1_bits: u8, eeproms: NaomiEeproms) -> Self {
        Self {
            sw1_bits,
            eeproms,
            jvs: JvsIoNode::new(),
            state: MieBridgeState::reset_state(),
        }
    }

    #[must_use]
    pub const fn eeproms(&self) -> &NaomiEeproms {
        &self.eeproms
    }

    pub const fn eeproms_mut(&mut self) -> &mut NaomiEeproms {
        &mut self.eeproms
    }

    #[must_use]
    pub const fn jvs(&self) -> &JvsIoNode {
        &self.jvs
    }

    #[must_use]
    pub const fn held_input(&self) -> CabinetInput {
        self.state.held_input
    }

    pub fn set_inputs(&mut self, held: CabinetInput) {
        self.state.held_input = held;
        let players = [
            map_player_to_jvs(held.players[0]),
            map_player_to_jvs(held.players[1]),
        ];
        let switches = map_switches_to_jvs(held.switches);
        let analog = self.jvs.state().analog;
        let _ = self.jvs.set_inputs(players, switches, analog);
        self.state.jvs = self.jvs.save_state();
    }

    #[must_use]
    pub fn save_state(&self) -> MieBridgeState {
        let mut st = self.state;
        st.jvs = self.jvs.save_state();
        st
    }

    /// Validate and restore MIE bridge + JVS node state.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] on invalid bridge or JVS scalars.
    pub fn load_state(&mut self, state: MieBridgeState) -> Result<(), StateError> {
        state.validate()?;
        self.jvs.load_state(state.jvs)?;
        self.state = state;
        Ok(())
    }

    pub fn reset(&mut self) {
        let held = self.state.held_input;
        let jvs_state = self.jvs.save_state();
        self.state = MieBridgeState::reset_state();
        self.state.held_input = held;
        self.state.jvs = jvs_state;
    }

    fn device_info() -> DeviceInfo {
        DeviceInfo {
            functions: FunctionSet(0),
            function_data: [0; 3],
            area_code: 0xFF,
            connector_direction: 0,
            product_name: padded(b"NAOMI MIE JVS Bridge"),
            licence: padded(b"Produced By or Under License From SEGA ENTERPRISES,LTD."),
            standby_current: 430,
            maximum_current: 500,
        }
    }

    fn free_status() -> [u32; FREE_FIELD_BYTES / 2] {
        let version: [u8; FREE_FIELD_BYTES] = padded(b"Version 1.000,1998/10/01,315-6146");
        let module: [u8; FREE_FIELD_BYTES] = padded(b"NAOMI 315-6146 MIE / 837-13551 JVS");
        let mut words = [0u32; FREE_FIELD_BYTES / 2];
        let bytes = version.chunks_exact(4).chain(module.chunks_exact(4));
        for (word, chunk) in words.iter_mut().zip(bytes) {
            *word = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        words
    }

    fn set_reply(&mut self, header: RawHeader, cmd: Command, payload: &[u32]) {
        let count = payload.len().min(MAX_MAPLE_REPLY - 1);
        let words_u8 = u8::try_from(count).unwrap_or(0);
        let reply_header = header.reply(cmd as u8, words_u8);
        self.state.reply_words[0] = reply_header.to_word();
        self.state.reply_words[1..=count].copy_from_slice(&payload[..count]);
        self.state.reply_active = true;
        self.state.reply_len = u8::try_from(count + 1).unwrap_or(0);
        self.state.reply_cursor = 0;
    }

    fn clock_mie_eeprom_byte(&mut self, now: u64, addr: u8, val: u8) {
        let mut clock_bits = |bits: u32, width: u32| {
            self.eeproms.write_mie_gpio3(now, MIE_GPIO3_CS_BIT);
            for i in (0..width).rev() {
                let di = if (bits >> i) & 1 != 0 {
                    MIE_GPIO3_DI_BIT
                } else {
                    0
                };
                self.eeproms.write_mie_gpio3(now, MIE_GPIO3_CS_BIT | di);
                self.eeproms
                    .write_mie_gpio3(now, MIE_GPIO3_CS_BIT | MIE_GPIO3_CLK_BIT | di);
            }
            self.eeproms.write_mie_gpio3(now, 0);
        };
        // ×8 EWEN: start 1, opcode 00, address 1100000 (10 bits).
        clock_bits(0b10_0110_0000, 10);
        // ×8 WRITE: start 1, opcode 01, 7-bit address, 8-bit data (18 bits).
        let write_cmd = (0b101u32 << 15) | (u32::from(addr & 0x7F) << 8) | u32::from(val);
        clock_bits(write_cmd, 18);
    }

    fn dispatch_jvs_wire(&mut self, wire: &[u8]) {
        match self.jvs.handle_wire_frame(wire, false) {
            Ok(Some(reply_wire)) if reply_wire.len() > MAX_JVS_WIRE => {
                self.state.jvs_reply_len = 0;
                self.state.jvs_reply_status = MIE_JVS_STATUS_OVERFLOW;
            }
            Ok(Some(reply_wire)) => {
                let len = reply_wire.len();
                self.state.jvs_reply[..len].copy_from_slice(&reply_wire);
                self.state.jvs_reply_len = u8::try_from(len).unwrap_or(0);
                self.state.jvs_reply_status = MIE_JVS_STATUS_OK;
            }
            Ok(None) => {
                self.state.jvs_reply_len = 0;
                self.state.jvs_reply_status = MIE_JVS_STATUS_EMPTY;
            }
            Err(_) => {
                self.state.jvs_reply_len = 0;
                self.state.jvs_reply_status = MIE_JVS_STATUS_FRAME_ERR;
            }
        }
        self.state.jvs = self.jvs.save_state();
    }

    fn build_jvs_recv_payload(&mut self, out: &mut [u32; MAX_MAPLE_REPLY - 1]) -> usize {
        let len = usize::from(self.state.jvs_reply_len);
        let status = self.state.jvs_reply_status;
        out[0] = u32::from_le_bytes([status, self.state.jvs_reply_len, 0, 0]);
        let word_count = len.div_ceil(4).min(out.len() - 1);
        for w in 0..word_count {
            let base = w * 4;
            let mut bytes = [0u8; 4];
            let avail = len.saturating_sub(base).min(4);
            bytes[..avail].copy_from_slice(&self.state.jvs_reply[base..base + avail]);
            out[1 + w] = u32::from_le_bytes(bytes);
        }
        self.state.jvs_reply_len = 0;
        self.state.jvs_reply_status = MIE_JVS_STATUS_EMPTY;
        1 + word_count
    }

    fn handle_mie_subcommand(&mut self, header: RawHeader, payload: &[u32], now: u64) {
        let mut bytes = [0u8; MAX_JVS_WIRE + 8];
        let mut byte_len = 0usize;
        for &word in payload {
            let chunk = word.to_le_bytes();
            let take = chunk.len().min(bytes.len() - byte_len);
            bytes[byte_len..byte_len + take].copy_from_slice(&chunk[..take]);
            byte_len += take;
        }
        let payload_bytes = &bytes[..byte_len];
        let Some(&subcmd) = payload_bytes.first() else {
            self.set_reply(header, Command::UnknownCommand, &[]);
            return;
        };

        match subcmd {
            MIE_SUB_EEPROM_READ => {
                let mut words = [0u32; EEPROM_BYTES / 4];
                for (dst, chunk) in words
                    .iter_mut()
                    .zip(self.eeproms.mie_bytes().chunks_exact(4))
                {
                    *dst = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                }
                self.set_reply(header, Command::DataTransfer, &words);
            }
            MIE_SUB_EEPROM_WRITE => {
                if payload_bytes.len() >= 3 {
                    self.clock_mie_eeprom_byte(now, payload_bytes[1], payload_bytes[2]);
                }
                self.set_reply(header, Command::DeviceReply, &[]);
            }
            MIE_SUB_JVS_RETAIN => {
                let frame_len = usize::from(payload_bytes.get(1).copied().unwrap_or(0))
                    .min(payload_bytes.len().saturating_sub(2))
                    .min(MAX_JVS_WIRE);
                self.state.jvs_retained[..frame_len]
                    .copy_from_slice(&payload_bytes[2..2 + frame_len]);
                self.state.jvs_retained_len = u8::try_from(frame_len).unwrap_or(0);
                self.set_reply(header, Command::DeviceReply, &[]);
            }
            MIE_SUB_JVS_RECV => {
                let mut out = [0u32; MAX_MAPLE_REPLY - 1];
                let count = self.build_jvs_recv_payload(&mut out);
                self.set_reply(header, Command::DataTransfer, &out[..count]);
            }
            MIE_SUB_JVS_SEND => {
                let frame_len = usize::from(payload_bytes.get(1).copied().unwrap_or(0))
                    .min(payload_bytes.len().saturating_sub(2))
                    .min(MAX_JVS_WIRE);
                self.dispatch_jvs_wire(&payload_bytes[2..2 + frame_len]);
                self.set_reply(header, Command::DeviceReply, &[]);
            }
            MIE_SUB_JVS_SEND_RETAINED => {
                let len = usize::from(self.state.jvs_retained_len);
                let mut copy = [0u8; MAX_JVS_WIRE];
                copy[..len].copy_from_slice(&self.state.jvs_retained[..len]);
                self.dispatch_jvs_wire(&copy[..len]);
                self.set_reply(header, Command::DeviceReply, &[]);
            }
            MIE_SUB_DIP_SAMPLE => {
                let monitor_bit = if self.sw1_bits & 1 != 0 {
                    MIE_GPIO5_MONITOR_31KHZ_BIT
                } else {
                    0
                };
                // Active-low Test and Service on MIE GPIO 5 (`README.md` §6).
                let held = self.state.held_input.switches.bits;
                let test_inactive = if held & CabinetSwitches::TEST == 0 {
                    MIE_GPIO5_TEST_N_BIT
                } else {
                    0
                };
                let service_inactive = if held & CabinetSwitches::SERVICE1 == 0 {
                    MIE_GPIO5_SERVICE_N_BIT
                } else {
                    0
                };
                let gpio5 = monitor_bit
                    | test_inactive
                    | service_inactive
                    | self.eeproms.read_mie_gpio5_do();
                let word = u32::from_le_bytes([self.sw1_bits, gpio5, 0, 0]);
                self.set_reply(header, Command::DataTransfer, &[word]);
            }
            MIE_SUB_JVS_RECV_THEN_SEND => {
                let mut out = [0u32; MAX_MAPLE_REPLY - 1];
                let count = self.build_jvs_recv_payload(&mut out);
                let frame_len = usize::from(payload_bytes.get(1).copied().unwrap_or(0))
                    .min(payload_bytes.len().saturating_sub(2))
                    .min(MAX_JVS_WIRE);
                self.dispatch_jvs_wire(&payload_bytes[2..2 + frame_len]);
                self.set_reply(header, Command::DataTransfer, &out[..count]);
            }
            _ => {
                self.set_reply(header, Command::UnknownCommand, &[]);
            }
        }
    }
}

impl MapleEndpoint for NaomiMieMaple {
    fn submit_frame(&mut self, port: u8, words: &[u32], now: u64) {
        self.state.reply_active = false;
        self.state.reply_len = 0;
        self.state.reply_cursor = 0;
        if port != 0 {
            return;
        }
        let Some(&header_word) = words.first() else {
            return;
        };
        let header = RawHeader::from_word(header_word);
        let recipient = Address(header.recipient);
        if !recipient.is_main() || recipient.port() != 0 {
            return;
        }
        let declared = usize::from(header.payload_words).min(words.len().saturating_sub(1));
        let payload = &words[1..=declared];

        if header.command == MIE_CMD_SUB {
            if self.state.mode == MaplePortMode::Killed {
                return;
            }
            self.handle_mie_subcommand(header, payload, now);
            return;
        }

        let command = Command::from_byte(header.command);
        match (self.state.mode, command) {
            (MaplePortMode::Waiting, Some(Command::DeviceRequest)) => {
                self.state.mode = MaplePortMode::Running;
            }
            (MaplePortMode::Killed | MaplePortMode::Waiting, _) => return,
            (MaplePortMode::Running, _) => {}
        }
        match command {
            Some(Command::DeviceRequest) => {
                let info = Self::device_info().to_words();
                self.set_reply(header, Command::DeviceStatus, &info);
            }
            Some(Command::AllStatusRequest) => {
                let info = Self::device_info().to_words();
                let free = Self::free_status();
                let mut all = [0u32; DEVICE_INFO_WORDS + FREE_FIELD_BYTES / 2];
                all[..DEVICE_INFO_WORDS].copy_from_slice(&info);
                all[DEVICE_INFO_WORDS..].copy_from_slice(&free);
                self.set_reply(header, Command::DeviceAllStatus, &all);
            }
            Some(Command::DeviceReset) => {
                self.state.mode = MaplePortMode::Waiting;
                self.set_reply(header, Command::DeviceReply, &[]);
            }
            Some(Command::DeviceKill) => {
                self.state.mode = MaplePortMode::Killed;
                self.set_reply(header, Command::DeviceReply, &[]);
            }
            _ => {
                self.set_reply(header, Command::UnknownCommand, &[]);
            }
        }
    }

    fn poll_reply(&mut self, port: u8, _now: u64, out: &mut [u32]) -> MapleReplyPoll {
        if port != 0 || !self.state.reply_active {
            return MapleReplyPoll::Silent;
        }
        let cursor = usize::from(self.state.reply_cursor);
        let total = usize::from(self.state.reply_len);
        let remaining = total.saturating_sub(cursor);
        let take = remaining.min(MIE_STAGING_WORDS).min(out.len());
        out[..take].copy_from_slice(&self.state.reply_words[cursor..cursor + take]);
        let next_cursor = cursor + take;
        let is_final = next_cursor >= total;
        if is_final {
            self.state.reply_active = false;
            self.state.reply_len = 0;
            self.state.reply_cursor = 0;
        } else {
            self.state.reply_cursor = u8::try_from(next_cursor).unwrap_or(0);
        }
        MapleReplyPoll::Chunk {
            words: take,
            is_final,
        }
    }

    fn line_pattern(&mut self, port: u8, pattern: Pattern, _now: u64) {
        if port == 0 && pattern == Pattern::Reset {
            self.state.mode = MaplePortMode::Waiting;
        }
    }
}

/// Static G1 DMA adapter connecting NAOMI [`Cartridge`] to Holly's [`G1Endpoint`].
pub struct NaomiG1 {
    cart: Cartridge,
}

impl NaomiG1 {
    #[must_use]
    pub const fn new(cart: Cartridge) -> Self {
        Self { cart }
    }

    #[must_use]
    pub const fn cartridge(&self) -> &Cartridge {
        &self.cart
    }

    pub const fn cartridge_mut(&mut self) -> &mut Cartridge {
        &mut self.cart
    }
}

impl G1Endpoint for NaomiG1 {
    fn readiness(&self, request: Move) -> G1Readiness {
        if !request.to_memory {
            return G1Readiness::Error(G1Fault::UnsupportedDirection);
        }
        if self.cart.descriptor().check_dma_access().is_err() {
            return G1Readiness::Error(G1Fault::EndpointFault);
        }
        G1Readiness::Ready {
            transfer_ticks: G1_TICKS_PER_UNIT,
        }
    }

    fn peek_unit(&self, request: Move, out: &mut [u8; UNIT_BYTES]) -> u8 {
        if !request.to_memory || self.cart.descriptor().check_dma_access().is_err() {
            return 0;
        }
        self.cart.peek_dma_bytes(0, out);
        u8::try_from(UNIT_BYTES).unwrap_or(32)
    }

    fn commit_unit(&mut self, request: Move, _data: &[u8; UNIT_BYTES], valid_bytes: u8) {
        if !request.to_memory {
            return;
        }
        let mut st = self.cart.save_state();
        if st.dma_advancing() {
            let mode = st.dma_addr & !CART_OFFSET_MASK;
            let next = (st.dma_addr & CART_OFFSET_MASK).wrapping_add(u32::from(valid_bytes))
                & CART_OFFSET_MASK;
            st.dma_addr = mode | next;
        }
        st.dma_dest = request.memory.wrapping_add(u32::from(valid_bytes));
        st.dma_transferred = st.dma_transferred.saturating_add(u32::from(valid_bytes));
        let _ = self.cart.load_state(st);
    }
}

/// Static [`BoardEndpoints`] implementation for Sega NAOMI.
pub struct NaomiEndpoints {
    memory: BootMemory,
    g1: NaomiG1,
    maple: NaomiMieMaple,
}

impl NaomiEndpoints {
    #[must_use]
    pub fn new(memory: BootMemory, g1: NaomiG1, eeproms: NaomiEeproms) -> Self {
        let sw1_bits = memory.config().sw1_bits;
        Self {
            memory,
            g1,
            maple: NaomiMieMaple::new(sw1_bits, eeproms),
        }
    }

    #[must_use]
    pub const fn boot_memory(&self) -> &BootMemory {
        &self.memory
    }

    #[must_use]
    pub const fn cartridge(&self) -> &Cartridge {
        self.g1.cartridge()
    }

    #[must_use]
    pub const fn eeproms(&self) -> &NaomiEeproms {
        self.maple.eeproms()
    }

    #[must_use]
    pub const fn jvs(&self) -> &JvsIoNode {
        self.maple.jvs()
    }

    fn drive_mainboard_eeprom(&mut self, now: u64, port_driven: u8) {
        self.maple
            .eeproms_mut()
            .write_mainboard_port(now, port_driven);
    }
}

fn read_boot_word(mem: &BootMemory, offset: u32, width: u8) -> u32 {
    let mut bytes = [0u8; 4];
    let len = usize::from(width.min(4));
    for (i, slot) in bytes[..len].iter_mut().enumerate() {
        let off = offset.wrapping_add(u32::try_from(i).unwrap_or(0));
        *slot = mem.read_boot_byte(off).unwrap_or(BOOT_ROM_ERASED);
    }
    u32::from_le_bytes(bytes)
}

fn read_sram_word(mem: &BootMemory, offset: u32, width: u8) -> u32 {
    let mut bytes = [0u8; 4];
    let len = usize::from(width.min(4));
    for (i, slot) in bytes[..len].iter_mut().enumerate() {
        let off = offset.wrapping_add(u32::try_from(i).unwrap_or(0));
        *slot = mem.read_sram_byte(off).unwrap_or(0);
    }
    u32::from_le_bytes(bytes)
}

impl BoardEndpoints for NaomiEndpoints {
    type G1 = NaomiG1;
    type Maple = NaomiMieMaple;

    fn read_boot(&mut self, offset: u32, width: u8, _now: u64) -> u32 {
        read_boot_word(&self.memory, offset, width)
    }

    fn write_boot(&mut self, offset: u32, width: u8, _value: u32, _now: u64) {
        let len = usize::from(width.min(4));
        for i in 0..len {
            let off = offset.wrapping_add(u32::try_from(i).unwrap_or(0));
            let _ = self.memory.write_boot_byte(off);
        }
    }

    fn peek_boot(&self, offset: u32, width: u8) -> u32 {
        read_boot_word(&self.memory, offset, width)
    }

    fn read_backup(&mut self, offset: u32, width: u8, _now: u64) -> u32 {
        read_sram_word(&self.memory, offset, width)
    }

    fn write_backup(&mut self, offset: u32, width: u8, value: u32, _now: u64) {
        let bytes = value.to_le_bytes();
        let len = usize::from(width.min(4));
        for (i, &byte) in bytes[..len].iter().enumerate() {
            let off = offset.wrapping_add(u32::try_from(i).unwrap_or(0));
            let _ = self.memory.write_sram_byte(off, byte);
        }
    }

    fn peek_backup(&self, offset: u32, width: u8) -> u32 {
        read_sram_word(&self.memory, offset, width)
    }

    fn read_g1_reg(&mut self, offset: u32, _width: u8, _now: u64) -> u32 {
        let slot = u16::try_from(offset & 0xFC).unwrap_or(0);
        let word = if offset.trailing_zeros() >= 2 {
            self.g1
                .cartridge_mut()
                .read_reg(slot)
                .ok()
                .flatten()
                .map_or(0, u32::from)
        } else {
            self.g1.cartridge().peek_reg(slot).map_or(0, u32::from)
        };
        word >> ((offset & 3) * 8)
    }

    fn write_g1_reg(&mut self, offset: u32, _width: u8, value: u32, _now: u64) {
        let slot = u16::try_from(offset & 0xFC).unwrap_or(0);
        if offset.trailing_zeros() >= 2 {
            let [lo, hi, ..] = value.to_le_bytes();
            let _ = self
                .g1
                .cartridge_mut()
                .write_reg(slot, u16::from_le_bytes([lo, hi]));
        }
    }

    fn peek_g1_reg(&self, offset: u32, _width: u8) -> u32 {
        let slot = u16::try_from(offset & 0xFC).unwrap_or(0);
        let word = self.g1.cartridge().peek_reg(slot).map_or(0, u32::from);
        word >> ((offset & 3) * 8)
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

    fn g1_external_irq(&self) -> bool {
        self.g1.cartridge().ext_irq_pending()
    }

    fn external_audio_sample(&mut self, _now: u64) -> [i16; 2] {
        [0, 0]
    }

    fn port_levels(&self, outputs: u32, levels: u32) -> u32 {
        let eeprom_do = u32::from(self.maple.eeproms().read_mainboard_port_do());
        let sense = match self.memory.config().monitor {
            MonitorMode::Vga31kHz => 0,
            MonitorMode::Rgb15kHz => PDTRA_RGB_15KHZ,
        };
        let board_inputs = eeprom_do | sense;
        let mask = u32::from(SH4_EEPROM_DO_BIT) | PDTRA_CABLE_MASK;
        (levels & outputs) | (board_inputs & mask & !outputs)
    }

    fn next_event_at(&self) -> Option<u64> {
        let main_due = self.maple.eeproms().mainboard().busy_until();
        let mie_due = self.maple.eeproms().mie().busy_until();
        match (main_due, mie_due) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) | (None, Some(a)) => Some(a),
            (None, None) => None,
        }
    }

    fn step_to(&mut self, now: u64) {
        self.maple.eeproms_mut().advance(now);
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
            && self.crystal <= crystal_cycles(cut)
            && self.sample >= NATIVE_SAMPLE_PERIOD
            && self.sample >= cut
            && self.sample % NATIVE_SAMPLE_PERIOD == 0
            && self.sample <= cut.saturating_add(NATIVE_SAMPLE_PERIOD)
            && self.host_sample_index == cut.div_ceil(HOST_SAMPLE_PERIOD)
            && self
                .channels
                .into_iter()
                .chain([self.sort, self.dmac, self.maple])
                .flatten()
                .all(|at| at >= cut)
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

/// Path `[1, 0, 0, 0]` (`ANMB`): NAOMI schedule and board memory controller state.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct BoardScalars {
    #[id(1)]
    pub schedule: Schedule,
    #[id(2)]
    pub memory: BoardMemoryState,
}

/// Path `[4, 0, 0, 0]` (`ANMH`): CLX2 A Holly CORE, TA, YUV, SPG, DMA and Maple host.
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

/// Path `[5, 0, 0, 0]` (`ANMA`): AICA sound registers, ARM clock debt and RTC.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct AudioScalars {
    #[id(1)]
    pub sound: SoundState,
    #[id(2)]
    pub rtc: Clock,
}

/// Complete serializable scalar state of a NAOMI cabinet.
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
    pub resampler: CdResampler,
    #[id(7)]
    pub cart: CartridgeState,
    #[id(8)]
    pub eeproms: NaomiEepromsState,
    #[id(9)]
    pub mie: MieBridgeState,
}

macro_rules! instances {
    ($s:ident, $each:ident) => {
        $each!([1, 0, 0, 0], CHUNK_BOARD, 1_u16, BoardScalars, $s.board);
        $each!([3, 0, 0, 0], CHUNK_SH4, 1_u16, Sh7750, $s.sh4);
        $each!([4, 0, 0, 0], CHUNK_HOLLY, 1_u16, HollyScalars, $s.holly);
        $each!([5, 0, 0, 0], CHUNK_AUDIO, 1_u16, AudioScalars, $s.audio);
        $each!([5, 0, 1, 0], CHUNK_ARM, 1_u16, Arm60State, $s.arm);
        $each!(
            [5, 0, 2, 0],
            CHUNK_RESAMPLER,
            1_u16,
            CdResampler,
            $s.resampler
        );
        $each!([6, 0, 0, 0], CHUNK_CART, 1_u16, CartridgeState, $s.cart);
        $each!(
            [8, 0, 0, 0],
            CHUNK_EEPROMS,
            1_u16,
            NaomiEepromsState,
            $s.eeproms
        );
        $each!([8, 0, 1, 0], CHUNK_MIE, 1_u16, MieBridgeState, $s.mie);
    };
}

impl Scalars {
    fn holly_board_state(&self) -> HollyBoardState {
        HollyBoardState {
            kind: BoardProfile::NAOMI.kind,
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

    /// Validate all NAOMI scalar invariants at published `cut`.
    ///
    /// # Errors
    /// Rejects out-of-range cuts, mismatched board straps, invalid chip states,
    /// invalid EEPROM/MIE/JVS states or invalid resampler state.
    pub fn validate_cut(&self, config: &Config, cut: Time) -> Result<(), StateError> {
        if cut.domain != top_time::DomainId::Arcade {
            return Err(StateError::InvalidScalar);
        }
        let tick = cut.edge;
        self.board.schedule.validate(tick)?;
        self.board.memory.validate(config.board.generation)?;
        if self.board.memory.config != config.board {
            return Err(StateError::InvalidScalar);
        }
        self.cart.validate()?;
        self.eeproms.validate()?;
        self.mie.validate()?;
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

/// Assembled Sega NAOMI cabinet owned by [`crate::ArcadeMachine::Naomi`].
pub struct Cabinet {
    pub(crate) params: Parameters,
    pub(crate) game: &'static GameDef,
    board: HollyBoard,
    endpoints: NaomiEndpoints,
    schedule: Schedule,
    frame_rgb: Box<[u8]>,
    pixels: Box<[u32]>,
    scanline: Vec<Output>,
}

/// Returns `true` only for unprotected project-authored diagnostic sets.
/// Commercial protected sets remain refused until M3/M4 verification.
fn is_unprotected_diagnostic(game: &GameDef) -> bool {
    game.driver.board_id == BoardId::Naomi && game.set.set_name.starts_with("naomi_diag")
}

fn build_boot_memory(
    board_config: BoardConfig,
    regions: &LoadedRegions,
    kept_sram: Option<&[u8]>,
) -> Result<BootMemory, StateError> {
    let Some(boot_rom) = regions.get(sets::BOOT_EPROM) else {
        return Err(StateError::Identity);
    };
    if boot_rom.len() != BOOT_ROM_BYTES {
        return Err(StateError::Identity);
    }
    let mut mem = BootMemory::new(board_config, boot_rom).map_err(|_| StateError::Identity)?;
    if let Some(sram) = kept_sram {
        if sram.len() != SRAM_BYTES {
            return Err(StateError::InvalidScalar);
        }
        mem.load_sram(sram).map_err(|_| StateError::InvalidScalar)?;
    }
    Ok(mem)
}

fn build_cartridge(
    regions: &LoadedRegions,
    descriptor: CartridgeDescriptor,
) -> Result<NaomiG1, StateError> {
    let Some(cart_bytes) = regions.get(sets::CART_ROM) else {
        return Ok(NaomiG1::new(Cartridge::new(CartridgeImage::unpopulated(
            0xFF,
        ))));
    };
    if cart_bytes.is_empty() {
        let img = CartridgeImage::new(descriptor, 0, 0xFF).map_err(|_| StateError::Identity)?;
        return Ok(NaomiG1::new(Cartridge::new(img)));
    }
    if cart_bytes.len() > MAX_CART_BYTES {
        return Err(StateError::Identity);
    }
    let mut img = CartridgeImage::new(descriptor, cart_bytes.len(), 0xFF)
        .map_err(|_| StateError::Identity)?;
    img.place_socket(0, cart_bytes.to_vec().into_boxed_slice())
        .map_err(|_| StateError::Identity)?;
    Ok(NaomiG1::new(Cartridge::new(img)))
}

fn build_eeproms(saves: Saves<'_>) -> Result<NaomiEeproms, StateError> {
    let main_arr: [u8; EEPROM_BYTES] = match saves.eeprom_main {
        Some(bytes) => bytes.try_into().map_err(|_| StateError::InvalidScalar)?,
        None => [0xFF; EEPROM_BYTES],
    };
    let mie_arr: [u8; EEPROM_BYTES] = match saves.eeprom_mie {
        Some(bytes) => bytes.try_into().map_err(|_| StateError::InvalidScalar)?,
        None => [0xFF; EEPROM_BYTES],
    };
    Ok(NaomiEeproms::new(
        &main_arr,
        &mie_arr,
        DEFAULT_EEPROM_TIMING,
    ))
}

impl Cabinet {
    /// Assemble a NAOMI cabinet from verified regions, 4-bit SW1 DIPs and
    /// optional 32 KiB SRAM + dual 93C46 EEPROM saves.
    ///
    /// # Errors
    /// Refuses protected/encrypted commercial sets and GD-ROM/DIMM sets
    /// (`StateError::IncompatibleOption`), invalid SW1 bits, missing 2 MiB
    /// `IC27` boot EPROM, oversized cartridge regions or wrong-length saves.
    pub(crate) fn new(
        game: &'static GameDef,
        regions: &LoadedRegions,
        dips_byte: u8,
        saves: Saves<'_>,
    ) -> Result<Box<Self>, StateError> {
        if !is_unprotected_diagnostic(game) {
            return Err(StateError::IncompatibleOption(PROTECTED_CART_OPTION));
        }
        if regions.get(sets::SECURITY_PIC).is_some()
            || regions.get(sets::DIMM_FLASH).is_some()
            || regions.get(sets::GD_DISK).is_some()
        {
            return Err(StateError::IncompatibleOption(PROTECTED_CART_OPTION));
        }
        let board_config =
            BoardConfig::with_sw1(BoardGeneration::Naomi1, BoardRegion::Japan, dips_byte)
                .map_err(|_| StateError::InvalidScalar)?;
        let memory = build_boot_memory(board_config, regions, saves.sram)?;
        let descriptor = CartridgeDescriptor::plain();
        let g1 = build_cartridge(regions, descriptor)?;
        let eeproms = build_eeproms(saves)?;
        let config = Config {
            board: board_config,
            cart: descriptor,
        };
        let mut board = HollyBoard::power_on(BoardProfile::NAOMI);
        let endpoints = NaomiEndpoints::new(memory, g1, eeproms);
        board.sync_lines(&endpoints);
        let params = Parameters::naomi(game.driver, dips_byte, regions, config);
        Ok(Box::new(Self {
            params,
            game,
            board,
            endpoints,
            schedule: Schedule::power_on(),
            frame_rgb: vec![0u8; WIDTH * HEIGHT * 3].into_boxed_slice(),
            pixels: vec![0xFF00_0000u32; WIDTH * HEIGHT].into_boxed_slice(),
            scanline: vec![Output::default(); WIDTH],
        }))
    }

    #[must_use]
    pub const fn board(&self) -> &HollyBoard {
        &self.board
    }

    #[must_use]
    pub const fn endpoints(&self) -> &NaomiEndpoints {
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
    pub const fn eeproms(&self) -> &NaomiEeproms {
        self.endpoints.eeproms()
    }

    #[must_use]
    pub const fn jvs(&self) -> &JvsIoNode {
        self.endpoints.jvs()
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
    pub fn eeprom_main(&self) -> &[u8] {
        self.endpoints.eeproms().mainboard_bytes()
    }

    #[must_use]
    pub fn eeprom_mie(&self) -> &[u8] {
        self.endpoints.eeproms().mie_bytes()
    }

    pub(crate) fn set_inputs(&mut self, held: CabinetInput) {
        self.endpoints.maple.set_inputs(held);
    }

    pub(crate) fn inputs(&self) -> CabinetInput {
        self.endpoints.maple.held_input()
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
                memory: self.endpoints.boot_memory().save_state(),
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
            resampler: hb.resampler,
            cart: self.endpoints.cartridge().save_state(),
            eeproms: self.endpoints.eeproms().save_state(),
            mie: self.endpoints.maple.save_state(),
        }
    }

    pub(crate) fn load_scalars(&mut self, s: &Scalars) {
        let hb = s.holly_board_state();
        let res = self.board.restore_state(&hb);
        debug_assert!(res.is_ok(), "validated HollyBoardState");
        let res = self.endpoints.memory.load_state(s.board.memory);
        debug_assert!(res.is_ok(), "validated BoardMemoryState");
        let res = self.endpoints.g1.cartridge_mut().load_state(s.cart);
        debug_assert!(res.is_ok(), "validated CartridgeState");
        let res = self.endpoints.maple.eeproms_mut().load_state(s.eeproms);
        debug_assert!(res.is_ok(), "validated NaomiEepromsState");
        let res = self.endpoints.maple.load_state(s.mie);
        debug_assert!(res.is_ok(), "validated MieBridgeState");
        self.schedule = s.board.schedule;
        self.board.sync_lines(&self.endpoints);
        self.refresh_frame_from_vram();
    }

    pub(crate) fn blocks(&self, mut f: impl FnMut(&MemBlock)) {
        self.board.blocks(&mut f);
        f(self.endpoints.memory.sram_block());
        self.endpoints.eeproms().visit_blocks(f);
    }

    pub(crate) fn blocks_mut(&mut self, mut f: impl FnMut(&mut MemBlock)) {
        self.board.blocks_mut(&mut f);
        f(self.endpoints.memory.sram_block_mut());
        self.endpoints.maple.eeproms_mut().visit_blocks_mut(f);
    }

    pub(crate) fn advance<X: Exec>(&mut self, exec: &mut Execution<'_, X>, sink: &mut impl Sink) {
        let before = self.schedule.tick;
        let target = exec.target();
        if target <= before {
            return;
        }
        let mut due = self.due();
        while self.schedule.next_cpu < target || due < target {
            if due <= self.schedule.next_cpu && due < target {
                self.events_at(due, sink);
                due = self.due();
                continue;
            }
            if self.schedule.next_cpu < target {
                self.step_cpu_part(due.min(target), sink);
                due = self.due();
            }
        }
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

    fn owed_at(&mut self, tick: u64) -> Owed {
        let given = &mut self.schedule.on_chip;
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

    fn settle_continuous(&mut self, tick: u64, sink: &mut impl Sink) {
        self.board.set_now(tick, &mut self.endpoints);
        let cycles = crystal_cycles(tick);
        if cycles > self.schedule.crystal {
            self.board.advance_rtc(cycles - self.schedule.crystal);
            self.schedule.crystal = cycles;
        }
        let pixel = self.pixel_period();
        let pixels = tick.saturating_sub(self.schedule.raster) / pixel;
        if pixels > 0 {
            let from = *self.board.spg();
            self.schedule.raster += pixels * pixel;
            self.board.advance_raster(clocks(pixels), &self.endpoints);
            let to = *self.board.spg();
            if to.clock() == 0 {
                self.line_ended(from, to.line() == 0, sink);
            }
        }
        let render = tick / BUS_PERIOD;
        if render > self.schedule.render {
            let passed = render - self.schedule.render;
            self.schedule.render = render;
            self.board.advance_render(clocks(passed), &self.endpoints);
        }
    }

    fn step_cpu_part(&mut self, limit: u64, sink: &mut impl Sink) {
        let start = self.schedule.next_cpu;
        self.settle_continuous(start, sink);
        if !self.board.sh4().cpu.mid_step() {
            self.schedule.step_start = start;
            self.board.sync_lines(&self.endpoints);
            if self.board.sh4_mut().interrupt().is_some() {
                let step_ticks = u64::from(self.board.sh4().cpu.clocks().max(1)) * CORE_PERIOD;
                self.schedule.next_cpu = start + step_ticks;
                return;
            }
            if self.board.sh4().cpu.asleep() {
                let aligned = limit.div_ceil(CORE_PERIOD) * CORE_PERIOD;
                self.schedule.next_cpu = aligned.max(start + CORE_PERIOD);
                return;
            }
        }
        let pixel_before = self.pixel_period();
        let mut on_chip = self.schedule.on_chip;
        let event = self.board.part_cpu_with_owed(&mut self.endpoints, || {
            let mut owed = [0u32; 3];
            for (i, period) in [CORE_PERIOD, BUS_PERIOD, MODULE_PERIOD]
                .into_iter()
                .enumerate()
            {
                let all = start / period;
                owed[i] = clocks(all.saturating_sub(on_chip[i]));
                on_chip[i] = all;
            }
            Owed {
                core: owed[0],
                bus: owed[1],
                peripheral: owed[2],
            }
        });
        self.schedule.on_chip = on_chip;

        // Propagate SH-4 PDTRA output pins to the mainboard ×16 93C46 EEPROM
        // and immediately refresh DO (bit 4) before the next instruction.
        let port = &self.board.sh4().on_chip.port;
        let driven = (port.outputs() & port.levels()).to_le_bytes()[0];
        self.endpoints.drive_mainboard_eeprom(start, driven);

        if event.is_none() {
            self.schedule.next_cpu = start + CORE_PERIOD;
        } else {
            let step_ticks = u64::from(self.board.sh4().cpu.clocks().max(1)) * CORE_PERIOD;
            self.schedule.next_cpu = start.max(self.schedule.step_start + step_ticks);
        }
        self.keep_pace(pixel_before);
        self.service_requests(start);
        self.arm_devices(start);
    }

    fn events_at(&mut self, tick: u64, sink: &mut impl Sink) {
        let pixel_before = self.pixel_period();
        self.settle_continuous(tick, sink);

        if self.schedule.sample == tick {
            self.emit_host_audio_before(tick, sink);
            let _ = self.board.step_sound_sample(&mut self.endpoints);
            self.schedule.sample = self.schedule.sample.saturating_add(NATIVE_SAMPLE_PERIOD);
        }

        self.endpoints.step_to(tick);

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

        let owed = self.owed_at(tick);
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
        }

        self.keep_pace(pixel_before);
        self.service_requests(tick);
        self.arm_devices(tick);
    }

    fn service_requests(&mut self, tick: u64) {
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
        // Maple host (delay after VBlank vs. active table/frame/continuation exchange).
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

        self.board.sync_lines(&self.endpoints);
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
        if let Some(ep_at) = self.endpoints.next_event_at() {
            due = due.min(ep_at);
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
        let repeat = picture.line_repeat.max(1);
        let interlaced = SpgControl(regs.read(SPG_CONTROL)).interlace();
        let y = if interlaced {
            (((line - picture.first_line) / repeat) as usize) * 2 + usize::from(field2)
        } else {
            (line - picture.first_line) as usize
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
        if interlaced {
            for field2 in [false, true] {
                let pic = self.board.picture(field2);
                let repeat = pic.line_repeat.max(1);
                for row in 0..(HEIGHT / 2) {
                    let line = pic
                        .first_line
                        .saturating_add(u32::try_from(row).unwrap_or(0).saturating_mul(repeat));
                    self.rasterize_line(field2, line);
                }
            }
        } else {
            let pic = self.board.picture(false);
            let lines = pic
                .height
                .saturating_mul(pic.line_repeat.max(1))
                .min(u32::try_from(HEIGHT).unwrap_or(u32::MAX));
            for offset in 0..lines {
                let line = pic.first_line.saturating_add(offset);
                self.rasterize_line(false, line);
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

const fn crystal_cycles(tick: u64) -> u64 {
    let secs = tick / GRID_HZ;
    let rem = tick % GRID_HZ;
    let frac = ((rem as u128) * (RTC_HZ as u128)) / (GRID_HZ as u128);
    let b = frac.to_le_bytes();
    let frac_u64 = u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
    secs.saturating_mul(RTC_HZ).saturating_add(frac_u64)
}
