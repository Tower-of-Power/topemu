// SPDX-License-Identifier: MPL-2.0
//! # Sega NAOMI arcade cabinet driver
//!
//! ## Overview
//!
//! Composes [`top_holly_board::HollyBoard`] (`BoardProfile::NAOMI`: 32 MiB
//! main SDRAM, 16 MiB CLX2 VRAM, 8 MiB AICA wave RAM on the `529_200_000_000 Hz`
//! `DomainId::Arcade` rational grid) with a static [`NaomiEndpoints`] adapter
//! backed by `top-arcade-naomi` ([`BootMemory`] 2 MiB read-only `IC27` EPROM +
//! 32 KiB direct battery-backed SRAM, [`Cartridge`] G1 word-latched PIO/DMA with
//! the [`X76F100`] serial memory and the `315-5881` of an M2 board, the
//! mainboard `93C46` [`BoardEeprom`], and the `315-6146` MIE [`NaomiMie`] with
//! its own `93C46` and a Type 1 `837-13551` JVS board)
//! (`docs/research/naomi/README.md` §§1–4, 6; `docs/research/naomi/plan.md`
//! §§1–5 M1–M2).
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
//!   Mainboard ×16: SH-4 PDTRA bits 2/3/5 = SK/DI/CS, bit 4 = DO; the other
//!                  inputs of the port read 0 (U-5845)
//!   MIE ×8:        315-6146 GPIO 3 bits 4/5/6 = DI/CS/SK, GPIO 5 bit 7 = DO
//!   Cartridge:     X76F100 of an M2 board, 005F_7078 bits 0/1/2/3 =
//!                  SDA/SCL/CS/RST, 005F_707C bit 15 = SDA
//!   SW1:1 monitor: MIE GPIO 5 bit 0 (1 = 31 kHz VGA, 0 = 15 kHz RGB)
//!   SW1:2 to :4:   MIE GPIO 5 bits 1 to 3 (1 = off, U-5865)
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Exclusive Arcade cut and deterministic scheduling.** Events strictly
//!    before `target` execute in `plan.md` §4 tie order: SPG raster and render
//!    progress, 44.1 kHz AICA + ARM7DI sample (pulling 48 kHz host audio via
//!    `CdResampler` before pushing), mainboard `93C46` programming deadline,
//!    MIE catch-up (quirk 4), Maple DMA + `MapleContinuation`, Holly bus/G1/sort
//!    DMA (deferred on SH-4 bus lock / `TAS`), SH-4 on-chip clocks and DMAC, then
//!    SH-4 instruction parts (`choice`, `plan.md` §4). Between events an
//!    instruction part that stays in main RAM and texture memory leaves the
//!    clocks and the MIE behind (`HollyBoard::part_cpu_free`); a cut brings the
//!    clocks up to the last part. In Balanced the parts between two events run
//!    in cached blocks (`HollyBoard::run_blocks`). What a run gives does not
//!    depend on either.
//! 2. **Boot EPROM vs. battery SRAM.** `IC27` is read-only; writes never mutate
//!    ROM or enter a flash FSM. `0x0020_0000..=0x0020_7FFF` is 32 KiB direct
//!    battery SRAM (`single-source`, `README.md` §3). The region of the board is
//!    a byte of this EPROM and not a strap, so the recipe selects it with the
//!    boot EPROM entry and the program reads it from there (`single-source`,
//!    \[N 3464–3512]).
//! 3. **G1 independent PIO/DMA latches and protection boundary.** PIO
//!    (`+0x00/+0x04/+0x08`) and DMA (`+0x0C/+0x10/+0x14`) keep separate 32-bit
//!    latches where bit 31 enables auto-advance (`+2` per PIO word, `+32` per
//!    DMA burst) and bit 31 = 0 holds fixed-address mode (`single-source`,
//!    U-5842, U-5843). A write to the PIO data port advances its latch too.
//!    Debugger peeks never advance PIO or touch serial pins.
//!    An M2 board (`171-7919A`) decodes its own sockets
//!    ([`top_arcade_naomi::cart::population`]). When the recipe of the set has
//!    the key of a `315-5881`, that chip is on the board, and the PIO latch
//!    reaches it with bit 30 ([`top_arcade_naomi::cart::cipher`]). The key is a
//!    part of the board and of its identity (`plan.md` §1 D6).
//!    A set runs when each region that it declares is a part that this driver
//!    connects. A set that declares another device (the key of an M1 board, an
//!    M4 `PIC16C621A`, the flash of a DIMM) is refused with
//!    `StateError::IncompatibleOption`, with or without contents for it (no
//!    substitutions; `plan.md` §§1 D6, 5 M1 & M3). A set without cartridge ROM
//!    is the motherboard with an empty connector, and its bus reads `0xFF`.
//!    A GD-ROM set is a media board that starts with its game in the DIMM
//!    memory, as a cabinet that was switched off and on again (`choice`,
//!    [`retained`], U-5853, U-5855). Its second SH-4 and its drive do not run.
//!    The caller supplies the memory with
//!    [`LoadedRegions::with_disk_contents`]. It is part of the identity of the
//!    set and not of a savestate. Only this start has such contents, so its
//!    states and movies never fit a start that runs the media board.
//!    A port that no part drives reads `FFFF`: the mailbox of a DIMM board
//!    (`+0x3C` to `+0x4C`) on a ROM cartridge, and the ports of a communication
//!    or multiboard link (`consensus`, \[O]; the exceptions are in U-5856). The
//!    boot ROM takes any other value at `+0x3C` as a DIMM board and then stops
//!    with error 22 (`observed`).
//! 4. **MIE (`315-6146`) in the schedule.** The part runs its own Z80 program,
//!    a required file of the set; nothing answers in its place. Its clock is one
//!    T-state per `33_075` ticks (16 MHz, provisional: U-5840, U-5860), counted
//!    from tick 0 and never restarted, not even by a board reset. At each event
//!    and at each cut the driver runs the T-states that start strictly before
//!    that tick, so the position does not depend on where a run is divided. The
//!    MIE and the SH-4 meet only in the Maple engine: a request that the host
//!    sends at tick `t` reaches the MIE at the first T-state boundary at or
//!    after `t`, and the host asks for the reply again no earlier than the MIE
//!    can have one (`choice`). A host timeout does not stop the MIE.
//! 5. **JVS I/O board at protocol level.** The Type 1 `837-13551` is a JVS node
//!    model; the program of its `TMP90PH44` is not executed (U-5864). Coin
//!    counters increment on `0 -> 1` edges modulo `16,384`, so a repeated JVS
//!    `0x21` poll never counts twice (`README.md` §9 quirk 7).
//! 6. **Two 93C46 EEPROMs.** The mainboard ×16 part follows the SH-4 `PDTRA`
//!    pins and the MIE ×8 part follows the GPIO pins of the MIE. Nothing joins
//!    them, and both persist independently of the SRAM (`README.md` §3). The
//!    first contents of the mainboard part are the factory image of the set. A
//!    save always replaces it. Without either, the part is erased (`0xFF`).
//! 7. **Cartridge serial memory.** The four outputs of the board ID latch are
//!    the pins of the `X76F100`, and the ID port returns only its SDA output
//!    (`single-source`, \[M]). A board reset leaves the part in standby with
//!    all pins low (`single-source`, \[X]). A nonvolatile cycle goes on
//!    (`choice`). A set with an M2 board and without the image of this part is
//!    refused by name: a blank part would answer the program with other
//!    passwords. The first contents are the image of the set and a save always
//!    replaces them. The recipes hold a generic image and not a dump of the
//!    cartridge (U-5847). A cabinet without the part writes its chunk too, in
//!    the reset state. The chunk of the `315-5881` follows the same rule.
//!
//! ## Known unknowns
//!
//! - `U-5840` — NAOMI motherboard clock rates and phase relationships.
//! - `U-5841` — Narrow 16 MiB VRAM bank and page address bit selection.
//! - `U-5842` — G1 DMA tail bytes and board-count vs. Holly-length conflict.
//! - `U-5843` — G1 bus ownership, busy edges and transfer timing.
//! - `U-5844` — X76F100 behaviour outside the documented sequences.
//! - `U-5845` — What the board drives on the other SH-4 port pins.
//! - `U-5846` — Address bit 30 on an M2 board without the `315-5881`.
//! - `U-5847` — Whether a game checks the contents of its `X76F100`.
//! - `U-5848` — The `315-5881` port at other offsets, by DMA and in time.
//! - `U-5853` — Which DIMM memory ranges survive a power-off.
//! - `U-5855` — What a media board does when it starts with a valid game.
//! - `U-5856` — The level of G1 ports that no board drives.
//! - `U-5860` — MIE Z80 instruction timing and Maple reply deadlines.
//! - `U-5861` — JVS address sense timing, turnaround and recovery.
//! - `U-5862` — Pointer and optical sampling latency.
//! - `U-5863` — MIE requests over eight words, other interrupt levels, reset flag.
//! - `U-5864` — Type 1 I/O microcontroller program and its reply timing.
//! - `U-5865` — Function and level of the switches SW1:2 to SW1:4.
//!
//! ## References
//!
//! - `docs/research/naomi/README.md:1–777` (hardware survey).
//! - `docs/research/naomi/plan.md:1–532` (reuse, grid, state layout, M1/M3).
//! - `crates/top-holly-board/src/board.rs:1–1907` (shared SH-4/Holly/PVR2/AICA runner).
//! - `crates/top-arcade-naomi/src/lib.rs:1–156` (memory, G1 cart, dual EEPROM, JVS).
//! - \[N] MAME `163c0f30944484b8689670514e2d4e06ffbf1f40`,
//!   `src/mame/sega/naomi.cpp:1221–1239` (SH-4 port), `:3464–3512` (region byte).
//! - \[M] The same revision, `src/mame/sega/naomibd.cpp:186–199` (board ID pins).
//! - \[O] The same revision, `src/mame/sega/naomibd.cpp:63–75,201–205`. Flycast
//!   `fca27f0acddac84e997ecf4bfb2e6e12a8df8ecc`, `core/hw/naomi/naomi.cpp:85–101`
//!   and `naomi_cart.cpp:878–940`.
//! - \[X] The same revision, `src/devices/machine/x76f100.cpp:83–99` (reset).

use crate::{Parameters, Sink};
use alloc::{boxed::Box, vec, vec::Vec};
use top_aica::Clock;
use top_arcade::{BoardId, CabinetInput, GameDef, LoadedRegions, RegionId, romset::naomi as sets};
use top_arcade_naomi::{
    cart::{
        CART_ID_OUT_MASK, CART_ID_RETURN_BIT, CART_OFFSET_MASK, Cartridge, CartridgeDescriptor,
        CartridgeImage, CartridgeState, G1_TICKS_PER_UNIT, MAX_CART_BYTES, REG_CART_ID_IN,
        REG_CART_ID_OUT, cipher,
        population::{Board, Layout, SerialPart, Socket},
    },
    io::{
        BUS_PERIOD, BoardEeprom, BoardEepromState, CORE_PERIOD, DEFAULT_EEPROM_TIMING,
        EEPROM_BYTES, HOST_SAMPLE_PERIOD, JvsIoNode, MODULE_PERIOD, NATIVE_SAMPLE_PERIOD,
        SH4_EEPROM_DO_BIT, validate_mainboard_eeprom,
    },
    memory::{
        BOOT_ROM_BYTES, BOOT_ROM_ERASED, BoardConfig, BoardGeneration, BoardMemoryState,
        BootMemory, SRAM_BYTES,
    },
    mie::{MIE_CPU_CHUNK, MIE_CPU_VERSION, Z80State},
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
    maple::{MapleContinuation, MapleHost},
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
use top_pvr2::readout::Output;
use top_sega_315_5881::Sega315_5881;
use top_sh7750::{
    Sh7750,
    chip::Owed,
    cpg::{Block, Overflow},
};
use top_state::{
    MemBlock, MemId, Pod, Put, StateError, Stateful,
    file::{Error as FileError, Schema, Visitor},
    scalar_hash,
};
use top_time::Time;
use top_x76f100::X76F100;

mod mie;

pub use mie::{MieScalars, NaomiMie};
pub use top_arcade::romset::naomi::{
    DIAGNOSTIC_GAME, DRIVER, MIE, NAOMI, NAOMI_BIOS_DIAGNOSTIC, NO_CARTRIDGE,
    cartridges::{CARTRIDGES, CartridgeSet},
    discs::IKARUGA_GAME,
};
pub use top_arcade_naomi::dimm::retained;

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
/// The parts of a set that this driver connects. Any other region that a set
/// declares is a device without a model here.
const CONNECTED: [RegionId; 8] = [
    sets::BOOT_EPROM,
    sets::FACTORY_EEPROM,
    sets::MIE_PROGRAM,
    sets::CART_ROM,
    sets::CART_M2,
    sets::CART_SERIAL,
    sets::SECURITY_PIC,
    sets::GD_DISK,
];
/// The word of a G1 board port that no part drives (`consensus`, U-5856).
const OPEN_PORT: u16 = 0xFFFF;
/// The `X76F100` of the cartridge.
const CART_SERIAL_MEM_ID: MemId = MemId {
    path: [6, 0, 1, 0],
    key: 1,
};
/// Typical nonvolatile cycle of the `X76F100`, `5 ms`.
const CART_SERIAL_WRITE: u64 = 5_000 * 529_200;
/// Bytes in a save of the `X76F100`.
pub const CART_SERIAL_BYTES: usize = top_x76f100::STORE_LEN;

/// Refusal label for a set with a cartridge or media device that is not
/// connected (M3/M4 boundary).
pub const PROTECTED_CART_OPTION: &str = "NAOMI cartridge protection";
/// Refusal label for a set without the program of the MIE, or with one that
/// does not have the size of its ROM.
pub const MIE_PROGRAM_OPTION: &str = "NAOMI MIE program (315-6146.bin)";
/// Refusal label for an M2 or media board without the image of its serial memory.
pub const CART_SERIAL_OPTION: &str = "NAOMI cartridge serial memory (x76f100_eeprom.bin)";

/// Refusal label for a GD-ROM set without its security PIC or without the game
/// that the disc puts in the memory of the media board.
pub const DIMM_CONTENTS_OPTION: &str = "NAOMI GD-ROM disc and security PIC";

/// Chunk tags locked in `schemas/arcade.lock` (plus shared `AR60`, `X76F` and
/// `5881` in `schemas/shared.lock`).
pub const CHUNK_BOARD: [u8; 4] = *b"ANMB";
pub const CHUNK_SH4: [u8; 4] = *b"ANMS";
pub const CHUNK_HOLLY: [u8; 4] = *b"ANMH";
pub const CHUNK_AUDIO: [u8; 4] = *b"ANMA";
pub const CHUNK_ARM: [u8; 4] = *b"AR60";
pub const CHUNK_RESAMPLER: [u8; 4] = *b"ANMR";
pub const CHUNK_CART: [u8; 4] = *b"ANMC";
pub const CHUNK_CART_SERIAL: [u8; 4] = X76F100::CHUNK;
pub const CHUNK_CART_CIPHER: [u8; 4] = Sega315_5881::CHUNK;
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
    /// 133 B `X76F100` of the cartridge (its image and the password counter).
    pub cart_serial: Option<&'a [u8]>,
}

/// Immutable NAOMI cabinet configuration bound into machine identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Config {
    pub board: BoardConfig,
    pub cart: CartridgeDescriptor,
    /// The board on the G1 bus has a serial memory. An M2 and a media board
    /// have one, and the profile of `cart` does not tell a media board apart.
    pub cart_serial: bool,
    /// Key of the `315-5881` on the board. None when it has no such chip.
    pub cart_key: Option<u32>,
}

impl Config {
    /// Bytes folded into the machine fingerprint to distinguish board straps
    /// and cartridge profiles even when regions overlap.
    #[must_use]
    pub const fn identity_bytes(self) -> [u8; 6] {
        [
            self.board.generation as u8,
            self.board.monitor as u8,
            self.board.sw1_bits,
            self.cart.profile as u8,
            self.cart.expected_device as u8,
            self.cart.attached_device as u8,
        ]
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
        if self.cart.check_dma_access().is_err() {
            return G1Readiness::Error(G1Fault::EndpointFault);
        }
        G1Readiness::Ready {
            transfer_ticks: G1_TICKS_PER_UNIT,
        }
    }

    fn peek_unit(&self, request: Move, out: &mut [u8; UNIT_BYTES]) -> u8 {
        if !request.to_memory || self.cart.check_dma_access().is_err() {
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
    eeprom_main: BoardEeprom,
    maple: NaomiMie,
    /// Its pins always equal the board ID latch of the cartridge.
    cart_serial: Option<X76F100>,
}

impl NaomiEndpoints {
    #[must_use]
    pub const fn new(
        memory: BootMemory,
        g1: NaomiG1,
        eeprom_main: BoardEeprom,
        maple: NaomiMie,
        cart_serial: Option<X76F100>,
    ) -> Self {
        Self {
            memory,
            g1,
            eeprom_main,
            maple,
            cart_serial,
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

    /// Put the board ID latch on the pins of the serial memory.
    fn drive_cart_serial(&mut self, now: u64) {
        let [pins, _] = self.g1.cartridge().state().cart_id_out.to_le_bytes();
        if let Some(part) = &mut self.cart_serial {
            part.drive(now, pins);
        }
    }

    /// A board reset drops the transfer, also when the latch was clear.
    fn reset_cart_serial(&mut self, now: u64) {
        if let Some(part) = &mut self.cart_serial {
            part.drive(now, top_x76f100::CS);
        }
        self.drive_cart_serial(now);
    }

    /// The word of a G1 board port, all ones when no part drives it. With a
    /// serial memory on the board, its output is the ID return.
    fn g1_word(&self, slot: u16, latched: Option<u16>) -> u32 {
        let word = match &self.cart_serial {
            Some(part) if slot == REG_CART_ID_IN => {
                if part.data_out() {
                    CART_ID_RETURN_BIT
                } else {
                    0
                }
            }
            _ => latched.unwrap_or(OPEN_PORT),
        };
        u32::from(word)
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
    type Maple = NaomiMie;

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

    /// An EPROM has no commands and no operations.
    fn boot_reads_array(&self) -> bool {
        true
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
        let latched = if offset.trailing_zeros() >= 2 {
            self.g1.cartridge_mut().read_reg(slot).ok().flatten()
        } else {
            self.g1.cartridge().peek_reg(slot)
        };
        self.g1_word(slot, latched) >> ((offset & 3) * 8)
    }

    fn write_g1_reg(&mut self, offset: u32, _width: u8, value: u32, now: u64) {
        let slot = u16::try_from(offset & 0xFC).unwrap_or(0);
        if offset.trailing_zeros() >= 2 {
            let [lo, hi, ..] = value.to_le_bytes();
            let _ = self
                .g1
                .cartridge_mut()
                .write_reg(slot, u16::from_le_bytes([lo, hi]));
            if slot == REG_CART_ID_OUT {
                self.drive_cart_serial(now);
            }
        }
    }

    fn peek_g1_reg(&self, offset: u32, _width: u8) -> u32 {
        let slot = u16::try_from(offset & 0xFC).unwrap_or(0);
        self.g1_word(slot, self.g1.cartridge().peek_reg(slot)) >> ((offset & 3) * 8)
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
        // The other inputs read 0: U-5845.
        let inputs = u32::from(self.eeprom_main.read_port() & SH4_EEPROM_DO_BIT);
        (levels & outputs) | (inputs & !outputs)
    }

    fn next_event_at(&self) -> Option<u64> {
        let serial = self.cart_serial.as_ref().and_then(X76F100::busy_until);
        [self.eeprom_main.busy_until(), serial]
            .into_iter()
            .flatten()
            .min()
    }

    fn step_to(&mut self, now: u64) {
        self.eeprom_main.advance(now);
        if let Some(part) = &mut self.cart_serial {
            part.advance(now);
        }
        self.maple.run_until(now);
    }

    // The caller knows the time and drives the serial memory after this.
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
            && self.crystal <= BoardProfile::NAOMI.clocks.crystal_cycles(cut)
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
    pub eeprom_main: BoardEepromState,
    #[id(9)]
    pub mie: MieScalars,
    #[id(10)]
    pub mie_cpu: Z80State,
    /// The reset state on a cabinet without this part.
    #[id(11)]
    pub cart_serial: top_x76f100::State,
    /// The reset state on a cabinet without this part.
    #[id(12)]
    pub cart_cipher: top_sega_315_5881::State,
}

macro_rules! instances {
    ($s:ident, $each:ident) => {
        $each!([1, 0, 0, 0], CHUNK_BOARD, 2_u16, BoardScalars, $s.board);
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
            CART_SERIAL_MEM_ID.path,
            CHUNK_CART_SERIAL,
            X76F100::VERSION,
            top_x76f100::State,
            $s.cart_serial
        );
        $each!(
            cipher::RAM_ID.path,
            CHUNK_CART_CIPHER,
            Sega315_5881::VERSION,
            top_sega_315_5881::State,
            $s.cart_cipher
        );
        $each!(
            [8, 0, 0, 0],
            CHUNK_EEPROMS,
            2_u16,
            BoardEepromState,
            $s.eeprom_main
        );
        $each!([8, 0, 1, 0], CHUNK_MIE, 3_u16, MieScalars, $s.mie);
        $each!(
            [8, 0, 2, 0],
            MIE_CPU_CHUNK,
            MIE_CPU_VERSION,
            Z80State,
            $s.mie_cpu,
            cpu
        );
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
            ($path:expr, $tag:expr, $version:expr, $ty:ty, $field:expr $(, cpu)?) => {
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
            ($path:expr, $tag:expr, $version:expr, $ty:ty, $field:expr $(, cpu)?) => {
                emit($path, $tag, scalar_hash($path, $tag, &$field));
            };
        }
        instances!(self, hash);
    }

    pub(crate) fn visit_file<V: Visitor>(&mut self, visitor: &mut V) -> Result<(), FileError> {
        // Only the portable form of the Z80 translates its table indices.
        macro_rules! visit {
            ($path:expr, $tag:expr, $version:expr, $ty:ty, $field:expr, cpu) => {
                $field.visit_file($path, visitor)?;
            };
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

    /// The pins of the serial memory follow the board ID latch, and a cycle
    /// ends within its length of the cut. Without the part nothing runs.
    fn validate_cart_serial(&self, fitted: bool, tick: u64) -> Result<(), StateError> {
        let state = &self.cart_serial;
        let consistent = if fitted {
            X76F100::validate(state, &())?;
            u16::from(state.pins()) == self.cart.cart_id_out & CART_ID_OUT_MASK
                && state
                    .busy_until()
                    .is_none_or(|end| end >= tick && end - tick <= CART_SERIAL_WRITE)
        } else {
            *state == top_x76f100::State::reset()
        };
        consistent.then_some(()).ok_or(StateError::InvalidScalar)
    }

    /// Without the part its state is the one after power-on.
    fn validate_cart_cipher(&self, fitted: bool) -> Result<(), StateError> {
        let state = &self.cart_cipher;
        if fitted {
            Sega315_5881::validate(state, &())
        } else if *state == top_sega_315_5881::State::reset() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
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
        self.validate_cart_serial(config.cart_serial, tick)?;
        self.validate_cart_cipher(config.cart_key.is_some())?;
        validate_mainboard_eeprom(&self.eeprom_main)?;
        self.mie
            .validate(&self.mie_cpu, config.board.sw1_bits, tick)?;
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
    /// The cached blocks of Balanced.
    runner: Option<Box<HollyBlockRunner>>,
}

/// Refuse a set with a device that this driver does not connect.
///
/// The declarations of the set decide, together with those of the sets that it
/// depends on, which are in `regions`. A cartridge set whose ROM region is not
/// in `regions` is not an empty connector: those are the regions of another set.
fn check_population(game: &GameDef, regions: &LoadedRegions) -> Result<(), StateError> {
    if game.driver.board_id != BoardId::Naomi {
        return Err(StateError::Identity);
    }
    let set = game.set;
    let devices = || {
        let own = set.regions.iter().map(|r| r.id);
        own.chain(set.disks.iter().map(|d| d.region))
            .chain(regions.declared())
    };
    if devices().any(|id| !CONNECTED.contains(&id)) {
        return Err(StateError::IncompatibleOption(PROTECTED_CART_OPTION));
    }
    let lost = |id| set.regions.iter().any(|r| r.id == id) && regions.get(id).is_none();
    if lost(sets::CART_ROM) || lost(sets::CART_M2) {
        return Err(StateError::Identity);
    }
    if devices().any(|id| id == sets::GD_DISK) {
        let pic = regions.get(sets::SECURITY_PIC);
        if pic.is_none() || regions.disk_contents(sets::GD_DISK).is_none() {
            return Err(StateError::IncompatibleOption(DIMM_CONTENTS_OPTION));
        }
    } else if devices().any(|id| id == sets::SECURITY_PIC) {
        // The PIC of an M4 board has no model here.
        return Err(StateError::IncompatibleOption(PROTECTED_CART_OPTION));
    }
    Ok(())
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

/// Fit the ROMs of an M2 board. The region holds the program socket and then
/// whole mask ROM sockets in order. The board has a `315-5881` when there is a
/// key for it.
fn build_m2_board(roms: &[u8], key: Option<u32>) -> Result<Cartridge, StateError> {
    let refused = |_| StateError::Identity;
    let (program, data) = roms
        .split_at_checked(sets::cartridges::M2_PROGRAM_BYTES)
        .ok_or(StateError::Identity)?;
    let mut board = Board::new(Layout::Mask7919A, Some(SerialPart::X76F100)).map_err(refused)?;
    board
        .fit(Socket::Program, program.into())
        .map_err(refused)?;
    for (socket, rom) in (0..=u8::MAX).zip(data.chunks(sets::cartridges::M2_DATA_BYTES)) {
        board
            .fit(Socket::Data(socket), rom.into())
            .map_err(refused)?;
    }
    Cartridge::populated(board, key).map_err(refused)
}

fn build_cartridge(regions: &LoadedRegions, key: Option<u32>) -> Result<NaomiG1, StateError> {
    let descriptor = CartridgeDescriptor::plain();
    let roms = (regions.get(sets::CART_ROM), regions.get(sets::CART_M2));
    if let Some(game) = regions.disk_contents(sets::GD_DISK) {
        // The media board is in the connector.
        let memory = retained::Memory::new(game.into()).filter(|_| roms == (None, None));
        let memory = memory.ok_or(StateError::Identity)?;
        return Ok(NaomiG1::new(Cartridge::retained(memory)));
    }
    let cart_bytes = match roms {
        (None, None) => {
            return Ok(NaomiG1::new(Cartridge::new(CartridgeImage::unpopulated(
                0xFF,
            ))));
        }
        (Some(bytes), None) => bytes,
        (None, Some(roms)) => return build_m2_board(roms, key).map(NaomiG1::new),
        // There is one connector.
        (Some(_), Some(_)) => return Err(StateError::Identity),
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

/// Fit the serial memory of an M2 or media board, with the levels of the ID
/// latch at power-on. There is no substitute for a set without its image.
fn build_cart_serial(
    regions: &LoadedRegions,
    kept: Option<&[u8]>,
) -> Result<Option<X76F100>, StateError> {
    let image = regions.get(sets::CART_SERIAL);
    if regions.get(sets::CART_M2).is_none() && regions.disk_contents(sets::GD_DISK).is_none() {
        // The part is on those boards and nowhere else.
        return match (image, kept) {
            (None, None) => Ok(None),
            (Some(_), _) => Err(StateError::Identity),
            (None, Some(_)) => Err(StateError::InvalidScalar),
        };
    }
    let image = image
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or(StateError::IncompatibleOption(CART_SERIAL_OPTION))?;
    let store = kept.map_or(Ok(X76F100::store_from_image(image)), |bytes| {
        bytes.try_into().map_err(|_| StateError::InvalidScalar)
    })?;
    let mut part = X76F100::new(CART_SERIAL_MEM_ID, CART_SERIAL_WRITE, &store);
    part.drive(0, 0);
    Ok(Some(part))
}

/// The contents of an EEPROM at power-on, erased without an image.
fn kept_eeprom(saved: Option<&[u8]>) -> Result<[u8; EEPROM_BYTES], StateError> {
    saved.map_or(Ok([0xFF; EEPROM_BYTES]), |bytes| {
        bytes.try_into().map_err(|_| StateError::InvalidScalar)
    })
}

/// Fit the MIE. There is no substitute for a set without its program.
fn build_mie(
    regions: &LoadedRegions,
    sw1_bits: u8,
    kept_eeprom: &[u8; EEPROM_BYTES],
) -> Result<NaomiMie, StateError> {
    let program = regions
        .get(sets::MIE_PROGRAM)
        .filter(|program| program.len() == sets::MIE_PROGRAM_BYTES)
        .ok_or(StateError::IncompatibleOption(MIE_PROGRAM_OPTION))?;
    let eeprom = BoardEeprom::mie(kept_eeprom, DEFAULT_EEPROM_TIMING);
    NaomiMie::new(sw1_bits, program, eeprom)
}

/// The cartridge of a commercial set, which says what its board has.
fn catalogued(game: &GameDef) -> Option<&'static CartridgeSet> {
    CARTRIDGES
        .iter()
        .copied()
        .find(|cartridge| cartridge.game.set.set_name == game.set.set_name)
}

impl Cabinet {
    /// Assemble a NAOMI cabinet from verified regions, 4-bit SW1 DIPs and
    /// optional saves of the 32 KiB SRAM, both 93C46 EEPROMs and the serial
    /// memory of the cartridge.
    ///
    /// # Errors
    /// Refuses a set that declares a device without a model here, such as a
    /// protection device (`StateError::IncompatibleOption`), a GD-ROM set
    /// without its PIC or the contents of its disc (the same error), a set
    /// without the 2 KiB `315-6146` MIE program or an M2 board without the image
    /// of its serial memory (the same error, naming the file), invalid SW1 bits,
    /// missing 2 MiB `IC27` boot EPROM, cartridge regions that do not fit the
    /// board, or saves of the wrong length or for a part that is not there.
    pub(crate) fn new(
        game: &'static GameDef,
        regions: &LoadedRegions,
        dips_byte: u8,
        saves: Saves<'_>,
    ) -> Result<Box<Self>, StateError> {
        let chip = catalogued(game).and_then(|cartridge| cartridge.cipher);
        Self::with_key(game, regions, dips_byte, saves, chip.map(|chip| chip.key))
    }

    /// [`Self::new`] with the key of the `315-5881` given.
    pub(crate) fn with_key(
        game: &'static GameDef,
        regions: &LoadedRegions,
        dips_byte: u8,
        saves: Saves<'_>,
        key: Option<u32>,
    ) -> Result<Box<Self>, StateError> {
        check_population(game, regions)?;
        let board_config = BoardConfig::with_sw1(BoardGeneration::Naomi1, dips_byte)
            .map_err(|_| StateError::InvalidScalar)?;
        let memory = build_boot_memory(board_config, regions, saves.sram)?;
        let g1 = build_cartridge(regions, key)?;
        let cart_serial = build_cart_serial(regions, saves.cart_serial)?;
        let factory = regions.get(sets::FACTORY_EEPROM);
        let main_contents = kept_eeprom(saves.eeprom_main.or(factory))?;
        let eeprom_main = BoardEeprom::mainboard(&main_contents, DEFAULT_EEPROM_TIMING);
        let mie = build_mie(
            regions,
            board_config.sw1_bits,
            &kept_eeprom(saves.eeprom_mie)?,
        )?;
        let config = Config {
            board: board_config,
            cart: g1.cartridge().descriptor(),
            cart_serial: cart_serial.is_some(),
            cart_key: g1.cartridge().cipher().and(key),
        };
        let mut board = HollyBoard::power_on(BoardProfile::NAOMI);
        let endpoints = NaomiEndpoints::new(memory, g1, eeprom_main, mie, cart_serial);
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
            runner: None,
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

    /// The Type 1 JVS I/O board on the MIE.
    #[must_use]
    pub fn jvs(&self) -> Option<&JvsIoNode> {
        self.endpoints.maple.jvs()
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
        self.endpoints.eeprom_main.bytes()
    }

    #[must_use]
    pub fn eeprom_mie(&self) -> &[u8] {
        self.endpoints.maple.eeprom().bytes()
    }

    /// The `X76F100` of the cartridge as it is saved, on a board that has one.
    #[must_use]
    pub fn cart_serial(&self) -> Option<&[u8]> {
        self.endpoints.cart_serial.as_ref().map(X76F100::bytes)
    }

    /// Whether a GD-ROM set started with its game in the DIMM memory, with no
    /// media board at work ([`retained`]).
    #[must_use]
    pub const fn starts_in_dimm_memory(&self) -> bool {
        self.cartridge().is_retained()
    }

    pub(crate) fn set_inputs(&mut self, held: CabinetInput) {
        self.endpoints.maple.set_inputs(held);
    }

    pub(crate) fn inputs(&self) -> CabinetInput {
        self.endpoints.maple.held_input()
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
        self.endpoints.reset_cart_serial(self.schedule.tick);
        self.keep_pace(pixel_before);
        self.schedule.reset_devices();
        self.arm_devices(self.schedule.tick);
    }

    pub(crate) fn scalars(&self) -> Scalars {
        let hb = self.board.save_state();
        let mut cart_serial = top_x76f100::State::reset();
        if let Some(part) = &self.endpoints.cart_serial {
            part.save_scalars(&mut cart_serial);
        }
        let mut cart_cipher = top_sega_315_5881::State::reset();
        if let Some(port) = self.cartridge().cipher() {
            port.chip().save_scalars(&mut cart_cipher);
        }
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
            eeprom_main: self.endpoints.eeprom_main.save_state(),
            mie: self.endpoints.maple.save_state(),
            mie_cpu: self.endpoints.maple.save_cpu(),
            cart_serial,
            cart_cipher,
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
        let res = self.endpoints.eeprom_main.load_state(&s.eeprom_main);
        debug_assert!(res.is_ok(), "validated BoardEepromState");
        let res = self.endpoints.maple.load_state(&s.mie, &s.mie_cpu);
        debug_assert!(res.is_ok(), "validated MieScalars");
        if let Some(part) = &mut self.endpoints.cart_serial {
            part.load_scalars(&s.cart_serial);
        }
        if let Some(port) = self.endpoints.g1.cartridge_mut().cipher_mut() {
            port.chip_mut().load_scalars(&s.cart_cipher);
        }
        self.schedule = s.board.schedule;
        self.board.sync_lines(&self.endpoints);
        self.refresh_frame_from_vram();
    }

    pub(crate) fn blocks(&self, mut f: impl FnMut(&MemBlock)) {
        self.board.blocks(&mut f);
        f(self.endpoints.memory.sram_block());
        if let Some(part) = &self.endpoints.cart_serial {
            part.blocks(&mut f);
        }
        if let Some(port) = self.cartridge().cipher() {
            f(port.ram());
        }
        self.endpoints.eeprom_main.visit_blocks(&mut f);
        self.endpoints.maple.visit_blocks(f);
    }

    pub(crate) fn blocks_mut(&mut self, mut f: impl FnMut(&mut MemBlock)) {
        self.board.blocks_mut(&mut f);
        f(self.endpoints.memory.sram_block_mut());
        if let Some(part) = &mut self.endpoints.cart_serial {
            part.blocks_mut(&mut f);
        }
        if let Some(port) = self.endpoints.g1.cartridge_mut().cipher_mut() {
            f(port.ram_mut());
        }
        self.endpoints.eeprom_main.visit_blocks_mut(&mut f);
        self.endpoints.maple.visit_blocks_mut(f);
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
                stale |= self.events_at(due, sink, workers);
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
        // No event may be due between here and the cut, but the MIE still has
        // T-states that start before it.
        self.endpoints.maple.run_until(target);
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
            if !*stale && let Some(touched) = self.run_blocks(start, limit, stale, workers) {
                return touched;
            }
        }
        let part = self
            .board
            .part_cpu_free(&mut self.endpoints, self.schedule.free_clocks());
        let changed = part.touched || *stale;
        *stale = false;
        if changed {
            self.drive_eeprom(start);
        }
        if part.event.is_none() {
            self.schedule.next_cpu = start + CORE_PERIOD;
        } else {
            let step_ticks = u64::from(self.board.sh4().cpu.clocks().max(1)) * CORE_PERIOD;
            self.schedule.next_cpu = start.max(self.schedule.step_start + step_ticks);
        }
        if changed {
            *stale = self.service_requests(start, workers);
            self.arm_devices(start);
        }
        changed
    }

    /// Runs the SH-4 from `start` in cached blocks that end before `limit`.
    /// Returns whether the next event may have changed, or `None` when the
    /// next step goes part by part.
    fn run_blocks(
        &mut self,
        start: u64,
        limit: u64,
        stale: &mut bool,
        workers: &dyn Workers,
    ) -> Option<bool> {
        let pass = self.board.run_blocks(
            self.runner.as_mut()?,
            &mut self.endpoints,
            self.schedule.free_clocks(),
            limit.saturating_sub(start) / CORE_PERIOD,
        )?;
        self.schedule.next_cpu = start + pass.cycles * CORE_PERIOD;
        if let Some(tick) = pass.touched {
            self.drive_eeprom(tick);
            *stale = self.service_requests(tick, workers);
            self.arm_devices(tick);
        }
        Some(pass.touched.is_some())
    }

    /// Propagates the SH-4 PDTRA output pins to the mainboard ×16 93C46
    /// EEPROM. Only an on-chip access or a reset moves them, and the part
    /// ignores pins that stay. `arm_devices` refreshes DO (bit 4) before the
    /// next instruction.
    fn drive_eeprom(&mut self, tick: u64) {
        let pins = &self.board.sh4().on_chip.port;
        let driven = (pins.outputs() & pins.levels()).to_le_bytes()[0];
        self.endpoints.eeprom_main.write_port(tick, driven);
    }

    /// Runs everything that is due at `tick`. Returns true after a reset, which
    /// can move the SH-4 port pins without an instruction part.
    fn events_at(&mut self, tick: u64, sink: &mut impl Sink, workers: &dyn Workers) -> bool {
        let mut reset = false;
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
            reset = true;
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
        reset |= self.service_requests(tick, workers);
        self.arm_devices(tick);
        reset
    }

    /// Returns true after a board reset.
    fn service_requests(&mut self, tick: u64, workers: &dyn Workers) -> bool {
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
            self.endpoints.reset_cart_serial(tick);
            self.keep_pace(pixel_before);
            self.schedule.reset_devices();
            self.schedule.next_cpu = tick.div_ceil(CORE_PERIOD) * CORE_PERIOD;
            self.schedule.step_start = self.schedule.next_cpu;
        }
        req.reset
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
