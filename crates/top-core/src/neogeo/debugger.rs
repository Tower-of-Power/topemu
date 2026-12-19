// SPDX-License-Identifier: MPL-2.0
//! Debugger access to a Neo Geo cartridge console at an exclusive cut.
//!
//! The stoppable run follows ADR-0013 §§1–3 with the two-CPU matrix of
//! ADR-0021: the 68000 is rank 0, the Z80 rank 1. The read views borrow
//! storage and decode the 68000 map without strobing a device: a peek at a
//! port answers nothing rather than a value that would differ from the bus
//! read, and the Z80 bank-select ports never move a bank.
use super::{
    Board, Cabinet, CartRamProfile, Fetch, Fit, FixBank, Kof98OverlayState, MemoryCard, NeoGeo,
    NeoGeoMachine, ProtectionKind, PvcDevice, RtcPolicy, SmaVariant, TABLE, Upd4990a, inspect,
    latch,
    memory::{self, SOUND_RAM, WORK},
};
use crate::{
    Composition, DebugWriteMemoryError, Execution, Inspect, Rewind, RuleMatch, RunOutcome, System,
    exec::{DebugHistory, Pass, RunMark, flatten, match_announced, site_order, take_ties},
};
use alloc::vec::Vec;
use top_bus::Observer;
use top_state::Slot;
use top_time::Time;

/// Byte size and non-zero byte count of the optional 8 KiB cartridge RAM block.
fn cart_ram_stats(block: Option<&top_state::MemBlock>) -> (usize, usize) {
    block.map_or((0, 0), |ram| {
        let bytes = ram.bytes();
        let nonzero = bytes.iter().filter(|&&b| b != 0).count();
        (bytes.len(), nonzero)
    })
}

/// A Neo Geo processor, in the order of its bus masters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NeoGeoCpu {
    /// The 68000 main CPU.
    Main,
    /// The Z80 sound CPU.
    Sound,
}

/// Physical storage the debugger borrows at a cut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NeoGeoDebugMemory {
    /// 64 KiB work RAM at `0x100000`.
    Work,
    /// 2 KiB Z80 RAM at `0xf800`.
    SoundRam,
    /// Both palette banks, bank 0 first.
    Palette,
    /// The cartridge program region.
    Program,
    /// The BIOS image.
    Bios,
    /// The 64 KiB MVS battery RAM (empty on the AES).
    Backup,
    /// The 2 KiB JEIDA memory card (AES and MVS).
    Card,
    /// The LSPC's VRAM as big-endian words: the fix map at word `$7000`, the
    /// bank marker words at `$7500` and the sprite control blocks from `$8000`.
    Vram,
    /// The cartridge C image: 128 bytes per sprite tile.
    Sprites,
    /// The cartridge S ROM: 32 bytes per fix tile, banked above 128 KiB.
    CartridgeFix,
    /// The board SFIX ROM, empty on the AES.
    BoardFix,
    /// Optional 8 KiB `BrezzaSoft` battery-backed cartridge RAM (`$200000..=$201FFF`).
    CartRam,
    /// The 8 KiB volatile `NEO-PVC` cartridge RAM at `$2FE000..=$2FFFFF` (empty unless PVC).
    PvcRam,
}

/// Which fix source the system latch selects.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NeoGeoFixSource {
    /// The cartridge S ROM. The AES always uses it.
    Cartridge,
    /// The board SFIX ROM.
    Board,
}

/// Live state of the fitted cartridge runtime protection device, for the
/// debugger banks/protection panel model (T-NEO-DBG6, I-NG-PROT1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NeoGeoProtectionView {
    /// Plain cartridge (no runtime protection device).
    None,
    /// `PRO-CT0` / `ALPHA-8921` challenge-response serializer (S-NG-PROT R4).
    ProCt0 {
        shift_register: u32,
        load: bool,
        even: bool,
        h: bool,
    },
    /// KOF98 `$000100..=$000103` header overlay (S-NG-PROT R3).
    Kof98Overlay { state: Kof98OverlayState },
    /// Metal Slug X serial protection state (S-NG-PROT R5).
    MslugxSerial {
        command: u16,
        counter: u16,
        workram_hack_enabled: bool,
        workram_hack_fired: bool,
    },
    /// `BrezzaSoft` 8 KiB battery-backed cartridge RAM (`jockeygp`, S-NG-PROT R6).
    CartRam8K { bytes: usize, nonzero_bytes: usize },
    /// `BrezzaSoft` 8 KiB battery-backed cartridge RAM plus V-Liner I/O ports
    /// (`vliner*`, S-NG-PROT R6).
    VlinerIo {
        cart_ram_bytes: usize,
        nonzero_bytes: usize,
        panel: u16,
        aux: u16,
    },
    /// `NEO-PVC` cartridge RAM, colour conversion and banking (S-NG-PROT R2).
    Pvc {
        bank_base: u32,
        unpack_input: u16,
        unpack_gb: u16,
        unpack_dr: u16,
        pack_gb: u16,
        pack_dr: u16,
        pack_output: u16,
        bank_regs: [u8; 4],
    },
    /// `NEO-SMA` ID, LFSR RNG and banked P window state (S-NG-PROT R1).
    Sma {
        variant: SmaVariant,
        rng: u16,
        bank_index: u8,
        bank_base: usize,
        plain_latch_active: bool,
    },
}

/// Side-effect-free snapshot of the cartridge bank latches and runtime
/// protection state at the current cut, for the debugger banks/protection
/// panel model (T-NEO-DBG6, I-NG-PROT1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoGeoBanksProtectionView {
    /// Whether a cartridge is fitted in slot 0.
    pub cartridge_present: bool,
    /// Active P bank latch (`0..=7`).
    pub p_bank: u8,
    /// P byte offset mapped to `$200000` (plain banked window).
    pub p_bank_base: usize,
    /// NEO-ZMC Z80 bank numbers for windows `$F000`, `$E000`, `$C000`, `$8000`.
    pub z80_banks: [u8; 4],
    /// The recipe's fix bank type.
    pub fix_bank: FixBank,
    /// Active runtime protection device and its live chip state.
    pub protection: NeoGeoProtectionView,
}

/// Side-effect-free snapshot of the Neo Geo cartridge system state at a cut,
/// for the debugger system panel (T-NEO-DBG6, #944).
#[allow(clippy::struct_excessive_bools)] // Independent hardware latch and level flags.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NeoGeoSystemSnapshot {
    pub board: Board,
    pub cut: Time,
    pub tick_hz: u64,
    pub latch_bits: u8,
    pub shadow: bool,
    pub cartridge_vectors: bool,
    pub cartridge_source: bool,
    pub sram_writable: bool,
    pub palette_bank: bool,
    pub card_lock1_q2: bool,
    pub card_lock2_q3: bool,
    pub card_writable: bool,
    pub card_normal_space: bool,
    pub irq_flops: u8,
    pub irq_level: u8,
    pub watchdog_due: u64,
    pub dips: u8,
    pub boot_dips: u8,
    pub coins: u8,
    pub service: bool,
    pub test: bool,
    pub fit: Fit,
    pub cabinet: Option<Cabinet>,
    pub rtc_policy: RtcPolicy,
    pub rtc: Option<Upd4990a>,
    pub rtc_bits: u8,
    pub backup_view: Option<inspect::BackupRamView>,
    pub card: MemoryCard,
    pub card_view: inspect::CardFormatView,
    pub active_slot: u8,
    pub slot_count: u8,
    pub fix_source: NeoGeoFixSource,
    pub banks_protection: NeoGeoBanksProtectionView,
    pub cart_link_status: Option<u8>,
    pub debug_dip_ptr: Option<u32>,
    pub debug_dips: Option<[u8; 2]>,
}

impl System<NeoGeo> {
    /// The debugger epoch. An edit that changes the machine advances it, which
    /// invalidates retained receipts and the history of the stop.
    #[must_use]
    pub const fn neogeo_debug_epoch(&self) -> u64 {
        self.debug_epoch
    }

    /// One byte of the 68000 map with no side effect, or `None` for a port or
    /// unmapped address.
    #[must_use]
    pub fn neogeo_debug_main_byte(&self, address: u32) -> Option<u8> {
        self.machine.sys.peek(address & 0xff_ffff)
    }

    /// One byte of the Z80 map with no side effect. A bank-select port is not
    /// part of the memory map, so a peek never moves a bank.
    #[must_use]
    pub fn neogeo_debug_sound_byte(&self, address: u16) -> u8 {
        self.machine.sys.z80_peek(address)
    }

    /// Read-only view of a block of storage.
    #[must_use]
    pub fn neogeo_debug_memory(&self, memory: NeoGeoDebugMemory) -> &[u8] {
        let sys = &self.machine.sys;
        match memory {
            NeoGeoDebugMemory::Work => sys.memory.ram[WORK].bytes(),
            NeoGeoDebugMemory::SoundRam => sys.memory.ram[SOUND_RAM].bytes(),
            NeoGeoDebugMemory::Palette => sys.memory.video.palette_bytes(),
            NeoGeoDebugMemory::Program => sys.config.cartridge.as_ref().map_or(&[], |c| &c.p),
            NeoGeoDebugMemory::Bios => sys.config.firmware.bios(),
            NeoGeoDebugMemory::Backup => sys.memory.backup.as_ref().map_or(&[], |ram| ram.bytes()),
            NeoGeoDebugMemory::Card => sys.memory.card.bytes(),
            NeoGeoDebugMemory::Vram => sys.memory.video.vram_bytes(),
            NeoGeoDebugMemory::Sprites => sys.config.cartridge.as_ref().map_or(&[], |c| &c.c),
            NeoGeoDebugMemory::CartridgeFix => sys.config.cartridge.as_ref().map_or(&[], |c| &c.s),
            NeoGeoDebugMemory::BoardFix => sys.config.firmware.sfix().unwrap_or(&[]),
            NeoGeoDebugMemory::CartRam => sys
                .memory
                .cart_ram
                .as_ref()
                .map_or(&[], top_state::MemBlock::bytes),
            NeoGeoDebugMemory::PvcRam => sys
                .memory
                .pvc_ram
                .as_ref()
                .map_or(&[], top_state::MemBlock::bytes),
        }
    }

    /// The fix source in effect now, and the recipe's bank type that applies to
    /// it ([`FixBank::None`] for the board SFIX).
    #[must_use]
    pub fn neogeo_debug_fix_source(&self) -> (NeoGeoFixSource, FixBank) {
        let sys = &self.machine.sys;
        let fetch = memory::fetch(&sys.config, &sys.controls);
        let source = if sys
            .controls
            .regs
            .latch
            .cartridge_source(sys.config.board.has_system_pair())
        {
            NeoGeoFixSource::Cartridge
        } else {
            NeoGeoFixSource::Board
        };
        (source, fetch.banking)
    }

    /// The pens of one sprite tile through the same adapter the renderer uses:
    /// `[row][column]` of the final 16 by 16 pixels, before any flip.
    #[must_use]
    pub fn neogeo_debug_sprite_tile(&self, tile: u32) -> [[u8; 16]; 16] {
        let sys = &self.machine.sys;
        let fetch = memory::fetch(&sys.config, &sys.controls);
        core::array::from_fn(|row| {
            core::array::from_fn(|col| fetch.sprite_pen(tile, row, col).to_le_bytes()[0] & 15)
        })
    }

    /// The pens of one fix tile of one bank through the same adapter the
    /// renderer uses: `[row][column]` of the 8 by 8 pixels.
    #[must_use]
    pub fn neogeo_debug_fix_tile(&self, tile: u16, bank: u8) -> [[u8; 8]; 8] {
        let sys = &self.machine.sys;
        let fetch = memory::fetch(&sys.config, &sys.controls);
        core::array::from_fn(|row| {
            core::array::from_fn(|col| fetch.fix_pen(tile, bank, row, col).to_le_bytes()[0] & 15)
        })
    }

    /// The bank of every fix map cell, row then column, from the same adapter
    /// the renderer asks. `out` is filled up to 40 by 32 cells. A peek.
    pub fn neogeo_debug_fix_banks(&self, out: &mut [u8]) {
        let sys = &self.machine.sys;
        let fetch = memory::fetch(&sys.config, &sys.controls);
        let vram = sys.memory.video.vram_bytes();
        let word = |index: usize| {
            vram.get(index * 2..index * 2 + 2)
                .map_or(0xffff, |pair| u16::from_be_bytes([pair[0], pair[1]]))
        };
        for (index, slot) in out.iter_mut().enumerate().take(40 * 32) {
            let row = index / 40;
            let column = index % 40;
            *slot = fetch.fix_bank(&word, column, row);
        }
    }

    /// Latches and the beam at this cut, without strobing a port.
    #[must_use]
    pub fn neogeo_lspc_controls(&self) -> super::LspcControls {
        self.machine.sys.memory.video.controls(self.cut().edge)
    }

    /// Side-effect-free snapshot of the cartridge bank latches and runtime
    /// protection device state at this cut (banks/protection panel model).
    #[must_use]
    pub fn neogeo_debug_banks_protection(&self) -> NeoGeoBanksProtectionView {
        let sys = &self.machine.sys;
        let c = &sys.controls;
        let protection = match sys.config.protection() {
            ProtectionKind::None => match sys.config.cart_ram_profile() {
                CartRamProfile::None => NeoGeoProtectionView::None,
                CartRamProfile::Ram8K => {
                    let (bytes, nonzero_bytes) = cart_ram_stats(sys.memory.cart_ram.as_ref());
                    NeoGeoProtectionView::CartRam8K {
                        bytes,
                        nonzero_bytes,
                    }
                }
                CartRamProfile::Ram8KVlinerIo => {
                    let (cart_ram_bytes, nonzero_bytes) =
                        cart_ram_stats(sys.memory.cart_ram.as_ref());
                    NeoGeoProtectionView::VlinerIo {
                        cart_ram_bytes,
                        nonzero_bytes,
                        panel: c.vliner_io.panel(),
                        aux: c.vliner_io.aux(),
                    }
                }
            },
            ProtectionKind::ProCt0 => NeoGeoProtectionView::ProCt0 {
                shift_register: c.protection.pro_ct0.shift_register(),
                load: c.protection.pro_ct0.load_pin(),
                even: c.protection.pro_ct0.even_pin(),
                h: c.protection.pro_ct0.h_pin(),
            },
            ProtectionKind::Kof98Overlay => NeoGeoProtectionView::Kof98Overlay {
                state: c.protection.kof98.state(),
            },
            ProtectionKind::MslugxSerial => NeoGeoProtectionView::MslugxSerial {
                command: c.protection.mslugx.command(),
                counter: c.protection.mslugx.counter(),
                workram_hack_enabled: sys.config.mslugx_workram_hack_enabled(),
                workram_hack_fired: c.protection.mslugx.workram_hack_fired(),
            },
            ProtectionKind::Pvc => {
                let ram = sys
                    .memory
                    .pvc_ram
                    .as_ref()
                    .map_or(&[][..], top_state::MemBlock::bytes);
                let byte = |off: usize| ram.get(off).copied().unwrap_or(0);
                let word = |off: usize| u16::from_be_bytes([byte(off), byte(off + 1)]);
                NeoGeoProtectionView::Pvc {
                    bank_base: c.protection.pvc.bank_base(),
                    unpack_input: word(PvcDevice::UNPACK_IN_OFFSET),
                    unpack_gb: word(PvcDevice::UNPACK_GB_OFFSET),
                    unpack_dr: word(PvcDevice::UNPACK_GB_OFFSET + 2),
                    pack_gb: word(PvcDevice::PACK_IN_OFFSET),
                    pack_dr: word(PvcDevice::PACK_IN_OFFSET + 2),
                    pack_output: word(PvcDevice::PACK_OUT_OFFSET),
                    bank_regs: [
                        byte(PvcDevice::BANK_LO_OFFSET),
                        byte(PvcDevice::BANK_MARKER_OFFSET),
                        byte(PvcDevice::BANK_HI_OFFSET),
                        byte(PvcDevice::BANK_MID_OFFSET),
                    ],
                }
            }
            kind => {
                if let Some(variant) = kind.sma_variant() {
                    let plain_latch_active = c.protection.sma.plain_latch_active();
                    let bank_base = if plain_latch_active {
                        c.pwin.banked_base(sys.config.p_len())
                    } else {
                        c.protection.sma.banked_base(variant)
                    };
                    NeoGeoProtectionView::Sma {
                        variant,
                        rng: c.protection.sma.rng(),
                        bank_index: c.protection.sma.bank_index(),
                        bank_base,
                        plain_latch_active,
                    }
                } else {
                    NeoGeoProtectionView::None
                }
            }
        };
        let p_bank_base = if sys.config.protection() == ProtectionKind::Pvc {
            c.protection.pvc.bank_base() as usize
        } else if let Some(variant) = sys.config.protection().sma_variant()
            && !c.protection.sma.plain_latch_active()
        {
            c.protection.sma.banked_base(variant)
        } else {
            c.pwin.banked_base(sys.config.p_len())
        };
        NeoGeoBanksProtectionView {
            cartridge_present: sys.config.cartridge.is_some(),
            p_bank: c.pwin.bank(),
            p_bank_base,
            z80_banks: c.banks.banks(),
            fix_bank: sys
                .config
                .cartridge
                .as_ref()
                .map_or(FixBank::None, |cart| cart.fix_bank),
            protection,
        }
    }

    /// Side-effect-free snapshot of the Neo Geo cartridge system panel state at
    /// this cut (T-NEO-DBG6, #944).
    ///
    /// Copies the uPD4990A before advancing it to the cut so the live chip
    /// state is never mutated, and reads backup RAM, memory card, link status,
    /// protection state and Debug DIPs without side effects.
    #[must_use]
    pub fn neogeo_debug_system(&self) -> NeoGeoSystemSnapshot {
        let cut = self.cut();
        let sys = &self.machine.sys;
        let board = sys.config.board;
        let has_pair = board.has_system_pair();
        let l = sys.controls.regs.latch;
        let is_mvs = board == Board::Mvs;
        let (rtc, rtc_bits) = if is_mvs {
            let mut copy = sys.controls.rtc;
            copy.advance(cut.edge);
            let bits = copy.read_bits(cut.edge);
            (Some(copy), bits)
        } else {
            (None, 0)
        };
        let backup_view = sys
            .memory
            .backup
            .as_ref()
            .map(|block| inspect::parse_backup_ram(block.bytes()));
        let card_view = inspect::parse_card_format(sys.memory.card.bytes());
        let (fix_source, _) = self.neogeo_debug_fix_source();
        let debug_dip_ptr = sys
            .config
            .cartridge
            .as_ref()
            .and_then(|cart| inspect::resolve_debug_dip_pointer(&cart.p));
        let debug_dips = debug_dip_ptr.and_then(|ptr| {
            let work = sys.memory.ram[WORK].bytes();
            let off0 = inspect::work_ram_offset(ptr)?;
            let off1 = inspect::work_ram_offset(ptr.checked_add(1)?)?;
            Some([*work.get(off0)?, *work.get(off1)?])
        });
        NeoGeoSystemSnapshot {
            board,
            cut,
            tick_hz: board.grid().ticks_per_second(),
            latch_bits: l.bits(),
            shadow: l.shadow(),
            cartridge_vectors: l.cartridge_vectors(),
            cartridge_source: l.cartridge_source(has_pair),
            sram_writable: l.sram_writable(),
            palette_bank: l.palette_bank(),
            card_lock1_q2: l.get(latch::Q_CARD_LOCK_1),
            card_lock2_q3: l.get(latch::Q_CARD_LOCK_2),
            card_writable: l.card_writable(),
            card_normal_space: l.card_normal_space(),
            irq_flops: sys.controls.regs.irq.flops(),
            irq_level: sys.controls.regs.irq.level(),
            watchdog_due: sys.controls.regs.watchdog.due(),
            dips: sys.controls.regs.inputs.dips,
            boot_dips: sys.config.cabinet.dips,
            coins: sys.controls.regs.inputs.coins,
            service: sys.controls.regs.inputs.service,
            test: sys.controls.regs.inputs.test,
            fit: sys.config.cabinet.fit,
            cabinet: is_mvs.then_some(sys.controls.cabinet),
            rtc_policy: sys.config.cabinet.policy,
            rtc,
            rtc_bits,
            backup_view,
            card: sys.controls.card,
            card_view,
            // Single-slot composition today; I-NG-SLOTS1 wires live slot switching.
            active_slot: 0,
            slot_count: 1,
            fix_source,
            banks_protection: self.neogeo_debug_banks_protection(),
            cart_link_status: self.neogeo_cart_link().map(super::CartLink::status),
            debug_dip_ptr,
            debug_dips,
        }
    }

    /// Write the two "Debug DIP" bytes in 68000 work RAM at the pointer stored
    /// at cartridge header offset `$00010E` (S-NG-SYS, U-2412, T-NEO-DBG6).
    ///
    /// This is a guest-RAM mutation and **must** go through the `top-session`
    /// debugger gate (ADR-0021). Returns the validated 32-bit work-RAM pointer
    /// (`$100000..=$1FFFFF`) on success.
    ///
    /// # Errors
    /// Returns [`DebugWriteMemoryError::Provisional`] if the machine is not at
    /// a canonical cut, or [`DebugWriteMemoryError::Unavailable`] if no valid
    /// work-RAM pointer exists at `$00010E`.
    pub fn neogeo_debug_write_debug_dips(
        &mut self,
        values: [u8; 2],
    ) -> Result<u32, DebugWriteMemoryError> {
        if self.machine.canonical().is_err() {
            return Err(DebugWriteMemoryError::Provisional);
        }
        let Some(ptr) = self
            .machine
            .sys
            .config
            .cartridge
            .as_ref()
            .and_then(|cart| inspect::resolve_debug_dip_pointer(&cart.p))
        else {
            return Err(DebugWriteMemoryError::Unavailable);
        };
        let (Some(off0), Some(off1)) = (
            inspect::work_ram_offset(ptr),
            ptr.checked_add(1).and_then(inspect::work_ram_offset),
        ) else {
            return Err(DebugWriteMemoryError::Unavailable);
        };
        let work = &mut self.machine.sys.memory.ram[WORK];
        if !work.set(off0, values[0]) || !work.set(off1, values[1]) {
            return Err(DebugWriteMemoryError::InvalidTarget);
        }
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(ptr)
    }

    /// The bank the renderer gives the fix map cell at `column` and `row` in the
    /// VRAM as it stands now.
    #[must_use]
    pub fn neogeo_debug_fix_bank(&self, column: usize, row: usize) -> u8 {
        let sys = &self.machine.sys;
        let fetch = memory::fetch(&sys.config, &sys.controls);
        let vram = sys.memory.video.vram_bytes();
        let word = |index: usize| {
            vram.get(index * 2..index * 2 + 2)
                .map_or(0xffff, |pair| u16::from_be_bytes([pair[0], pair[1]]))
        };
        fetch.fix_bank(&word, column, row)
    }

    #[must_use]
    pub fn neogeo_main_registers(&self) -> top_m68000::Registers {
        self.machine.sys.main.registers()
    }

    #[must_use]
    pub fn neogeo_sound_registers(&self) -> top_z80::Registers {
        self.machine.sys.sound.state().regs
    }

    /// The current or pending 68000 instruction at a debugger cut.
    #[must_use]
    pub fn neogeo_main_debug_pc(&self) -> u32 {
        self.machine.sys.main.debug_pc() & 0xff_ffff
    }

    /// Instruction at the cut, including an end announced beyond it.
    #[must_use]
    pub fn neogeo_debug_location(&self, cpu: NeoGeoCpu) -> Option<u32> {
        let master = match cpu {
            NeoGeoCpu::Main => super::MAIN,
            NeoGeoCpu::Sound => super::SOUND,
        };
        let owed = self.receipts.epoch == self.debug_epoch
            && self.receipts.boundaries[usize::from(master) * 2].is_some();
        let sys = &self.machine.sys;
        match cpu {
            NeoGeoCpu::Main => sys.main.debug_location(owed).map(|pc| pc & 0xff_ffff),
            NeoGeoCpu::Sound => sys.sound.debug_location(owed).map(u32::from),
        }
    }

    /// Read-only snapshot of the cartridge YM2610 (FM, SSG, ADPCM-A, ADPCM-B, timers, LFO).
    #[must_use]
    pub fn neogeo_ym2610_snapshot(&self) -> top_opnb::OpnbSnapshot {
        self.machine.sys.audio.chip.inspect()
    }

    /// Read-only snapshot of the 68000–Z80 sound link:
    /// `(command, reply, nmi_enabled, command_pending)`.
    #[must_use]
    pub const fn neogeo_sound_mailbox(&self) -> (u8, u8, bool, bool) {
        let link = self.machine.sys.controls.regs.link;
        (
            link.command_byte(),
            link.reply_byte(),
            link.nmi_enabled(),
            link.pending(),
        )
    }

    /// Read-only view of the cartridge ADPCM ROM regions `(V-A, optional V-B)`
    /// for VGM capture data blocks. Empty slices when no cartridge is fitted.
    #[must_use]
    pub fn neogeo_debug_pcm_regions(&self) -> (&[u8], Option<&[u8]>) {
        self.machine
            .sys
            .config
            .cartridge
            .as_ref()
            .map_or((&[], None), |c| (&c.va, c.vb.as_deref()))
    }

    /// Set the host-only YM2610 presentation mute/solo mask (T-NEO-DBG5).
    /// Canonical chip state, mixer state, savestate and PCM stay bit-identical.
    pub fn neogeo_set_ym2610_preview_mix(&mut self, mask: top_opnb::StemMask) {
        self.machine.sys.audio.set_preview_mix(mask);
    }

    /// Whether a host-only YM2610 preview mix is active.
    #[must_use]
    pub const fn neogeo_has_preview_mix(&self) -> bool {
        self.machine.sys.audio.preview.is_some()
    }

    /// Take the host-only preview frames produced by the most recent run, if
    /// preview mixing is active. Returns `(first_index, frames)`.
    pub fn neogeo_take_preview_audio(&mut self) -> Option<(u64, Vec<[i16; 2]>)> {
        let preview = self.machine.sys.audio.preview.as_mut()?;
        if preview.frames.is_empty() {
            return None;
        }
        let frames = core::mem::take(&mut preview.frames);
        Some((preview.first, frames))
    }

    /// Whether the 68000 is parked for Z80-only sound-command testing.
    #[must_use]
    pub const fn neogeo_debug_hold_68000(&self) -> bool {
        self.machine.sys.hold_68000
    }

    /// Park or release the 68000 at a canonical cut so the Z80 sound driver can
    /// run without the 68000 (T-NEO-DBG5). Must be gated by `top-session`.
    ///
    /// # Errors
    /// Returns [`DebugWriteMemoryError::Provisional`] if the machine is not at
    /// a canonical cut.
    pub fn neogeo_debug_set_hold_68000(&mut self, held: bool) -> Result<(), DebugWriteMemoryError> {
        if self.machine.canonical().is_err() {
            return Err(DebugWriteMemoryError::Provisional);
        }
        if self.machine.sys.hold_68000 != held {
            self.machine.sys.hold_68000 = held;
            self.debug_epoch = self.debug_epoch.wrapping_add(1);
        }
        Ok(())
    }

    /// Clear 68000 sound-test hold on an external savestate load or integrity claim.
    pub fn neogeo_clear_hold_68000(&mut self) {
        self.machine.sys.hold_68000 = false;
    }

    /// Post a sound command byte directly to the Z80 command latch at the
    /// canonical cut, asserting Z80 NMI when enabled (T-NEO-DBG5). Must be
    /// gated by `top-session`.
    ///
    /// # Errors
    /// Returns [`DebugWriteMemoryError::Provisional`] if the machine is not at
    /// a canonical cut.
    pub fn neogeo_debug_send_sound_command(
        &mut self,
        command: u8,
    ) -> Result<(), DebugWriteMemoryError> {
        if self.machine.canonical().is_err() {
            return Err(DebugWriteMemoryError::Provisional);
        }
        let cut = self.cut().edge;
        let at = cut.saturating_sub(1);
        self.machine.sys.controls.regs.link.post(command, at);
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// Reset the Z80, YM2610, sound link and NEO-ZMC banks at the canonical cut
    /// without resetting the 68000 (T-NEO-DBG5). Must be gated by `top-session`.
    ///
    /// # Errors
    /// Returns [`DebugWriteMemoryError::Provisional`] if the machine is not at
    /// a canonical cut.
    pub fn neogeo_debug_reset_sound(&mut self) -> Result<(), DebugWriteMemoryError> {
        use top_time::Timebase as _;
        if self.machine.canonical().is_err() {
            return Err(DebugWriteMemoryError::Provisional);
        }
        let cut = self.cut().edge;
        let sys = &mut self.machine.sys;
        let board = sys.config.board();
        let grid = board.grid();
        sys.audio.silence_chip(cut);
        sys.audio.chip.reset_sound();
        sys.controls.regs.link.reset();
        sys.controls.banks = top_cart::neogeo::z80_banking::Z80Banks::linear();
        sys.controls.records[1] = top_bus::Transaction::default();
        sys.sound = top_z80::Z80::new(
            sys.config.sound_cpu(),
            top_z80::Registers::power_on(),
            grid.align_up(&super::sound_clock(board), sys.time(cut)),
        );
        self.receipts.boundaries[2..4].fill(None);
        self.receipts.irq_at[1] = None;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// [`Self::run_neogeo_stoppable`] that publishes the retained PCM once.
    ///
    /// A replay or a rejected tie pass rewinds the capture with the mixer, so
    /// the batch holds exactly the frames up to the returned cut.
    pub fn run_neogeo_stoppable_with_audio<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<NeoGeoMachine>,
        endpoint: &mut Slot<NeoGeoMachine>,
        audio: &mut impl top_bus::av::AudioSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        let first = self.machine.sys.audio.mixer.index();
        self.machine.sys.audio.begin_capture(first);
        let outcome = self.run_neogeo_stoppable(inspect, target, recovery, endpoint);
        let retained = self.machine.sys.audio.mixer.index().saturating_sub(first);
        if let Some(capture) = self.machine.sys.audio.finish_capture(retained)
            && matches!(
                outcome,
                RunOutcome::Reached(_)
                    | RunOutcome::Stopped { .. }
                    | RunOutcome::DeviceStopped { .. }
                    | RunOutcome::MediaFault { .. }
            )
            && !capture.frames.is_empty()
        {
            audio.push(top_bus::av::PcmBatch {
                first,
                rate: top_audio::RATE,
                frames: &capture.frames,
            });
        }
        outcome
    }

    /// Run to the first stop or exclusive target, retaining only its prefix.
    ///
    /// The caller lends a recovery slot for the start and one for the
    /// provisional endpoint check (ADR-0013 §§2–3).
    #[allow(clippy::too_many_lines)] // Save, rewind and publish share one transaction.
    pub fn run_neogeo_stoppable<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<NeoGeoMachine>,
        endpoint: &mut Slot<NeoGeoMachine>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        let from = self.cut();
        let domain = self.machine.sys.config.board().domain();
        let at = |edge: u64| Time { domain, edge };
        if NeoGeo::reference_bounds(&self.machine.sys, from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if !inspect.stopping {
            return RunOutcome::InvalidPolicy;
        }
        if let Err(error) = self
            .machine
            .canonical()
            .and_then(|()| endpoint.check(&self.machine))
        {
            return RunOutcome::StateError(error);
        }
        if target == from {
            return RunOutcome::Reached(from);
        }
        if let Err(error) = self.save(recovery) {
            return RunOutcome::StateError(error);
        }
        if let Some(history) = inspect.history {
            if history.instance != self.machine.instance()
                || history.epoch != self.debug_epoch
                || history.cut != from
            {
                inspect.invalidate_history();
            } else if history.admissions != self.debug_admissions {
                inspect.resume.clear();
            }
        }
        self.validate_receipts();
        let entry = RunMark::take(inspect);
        let mut announced =
            match_announced(inspect, &self.receipts.boundaries, target.edge, &entry);
        let horizon = announced
            .iter()
            .map(|hit| hit.cut.edge)
            .fold(target.edge, u64::min);
        self.machine.begin_provisional();
        let mut run = Execution::new_reference(inspect, at(horizon), &TABLE);
        run.pass = Pass::Armed;
        run.from = from.edge;
        run.irq_at = self.receipts.irq_at;
        run.with_matches();
        let fault =
            NeoGeo::run_interval(&mut self.machine.sys, &mut run, from.edge, at(horizon)).err();
        if let Some(fault) = fault
            && fault.0.edge <= run.stop_at
        {
            return match self.retain_fault_prefix(
                &mut run,
                recovery,
                &entry,
                (from, from.edge),
                fault,
            ) {
                Ok((cut, fault)) => fault.outcome(cut),
                Err(error) => RunOutcome::StateError(error),
            };
        }
        let cut = at(run.stop_at);
        let mut ties = Vec::new();
        take_ties(&mut announced, cut.edge, &mut ties);
        take_ties(&mut run.requests, cut.edge, &mut ties);
        let (boundaries, irq) = if run.through.is_some_and(|edge| edge >= cut.edge) {
            entry.restore(run.exec);
            if let Err(error) = top_state::load(&mut self.machine, recovery) {
                return RunOutcome::StateError(error);
            }
            self.machine.begin_provisional();
            let mut retained = Execution::new_reference(run.exec, cut, &TABLE);
            retained.pass = Pass::Retain;
            retained.from = from.edge;
            retained.irq_at = self.receipts.irq_at;
            retained.with_matches();
            if let Err(fault) =
                NeoGeo::run_interval(&mut self.machine.sys, &mut retained, from.edge, cut)
            {
                return match self.retain_fault_prefix(
                    &mut retained,
                    recovery,
                    &entry,
                    (from, from.edge),
                    fault,
                ) {
                    Ok((cut, fault)) => fault.outcome(cut),
                    Err(error) => RunOutcome::StateError(error),
                };
            }
            take_ties(&mut retained.requests, cut.edge, &mut ties);
            (retained.boundaries, retained.irq_at)
        } else {
            (run.boundaries, run.irq_at)
        };
        let inspect = run.exec;
        self.machine.set_cut(cut);
        if cut.edge != u64::MAX && self.machine.sys.next(cut.edge) == cut.edge {
            if let Err(error) = self.save(endpoint) {
                entry.restore(inspect);
                let error = top_state::load(&mut self.machine, recovery)
                    .err()
                    .unwrap_or(error);
                return RunOutcome::StateError(error);
            }
            let mark = RunMark::take(inspect);
            self.machine.begin_provisional();
            let mut instant = Execution::new_reference(inspect, at(cut.edge + 1), &TABLE);
            instant.pass = Pass::Ties;
            instant.from = cut.edge;
            instant.irq_at = irq;
            instant.with_matches();
            let fault = NeoGeo::run_interval(
                &mut self.machine.sys,
                &mut instant,
                cut.edge,
                at(cut.edge + 1),
            )
            .err();
            take_ties(&mut instant.requests, cut.edge, &mut ties);
            mark.restore(instant.exec);
            if let Err(error) = top_state::load(&mut self.machine, endpoint) {
                entry.restore(inspect);
                let error = top_state::load(&mut self.machine, recovery)
                    .err()
                    .unwrap_or(error);
                return RunOutcome::StateError(error);
            }
            if let Some((_, fault)) = fault {
                self.receipts.retain(&boundaries, irq, cut);
                return fault.outcome(cut);
            }
        }
        self.receipts.retain(&boundaries, irq, cut);
        inspect.history = Some(DebugHistory {
            instance: self.machine.instance(),
            epoch: self.debug_epoch,
            admissions: self.debug_admissions,
            cut,
        });
        if cut != from {
            inspect.resume.clear();
        }
        let mut stops = flatten(ties, |_| None);
        stops.sort_by_key(|s| {
            (
                s.at.edge,
                match s.source {
                    top_bus::SourceId::Master(id) => id,
                    _ => u8::MAX,
                },
                site_order(s.site),
                s.occurrence,
                s.rule_id,
            )
        });
        stops.dedup_by_key(|s| (s.at, s.site, s.occurrence, s.rule_id));
        if stops.is_empty() {
            RunOutcome::Reached(cut)
        } else {
            RunOutcome::Stopped { cut, stops }
        }
    }
}
