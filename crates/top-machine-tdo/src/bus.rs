// SPDX-License-Identifier: MPL-2.0
//! 3DO board decode, physical memory blocks (`DRAM`, `VRAM`, `NVRAM`), and
//! MMIO / XBUS / abort routing (ADR-0026, `board.rs`).

use top_bus::{
    CycleKind, CycleStatus, Size,
    arm::{ArmEndian, extract_read},
};
use top_clio::{
    Clio, ClioReadOutcome, ClioWriteOutcome, DSPPGW_RESET, DSPPGW_RUN, DsppHostMirror,
    DsppResetKind, XbusCpuWriteOp,
};
use top_dspp::Dspp;
use top_madam::{
    AudioDmaBeat, AudioDmaDirection, Madam, MadamBusRegion, PbusBeat, RamAddress, SAM_KEY,
    SAM_MEM_LEN, SportOutcome, abort, mctl,
};
use top_state::{MemBlock, MemClass, MemId, Pod, StateError};
use top_time::TdoTimebase;

use super::{
    audio::{TdoAudioState, TdoPcmCapture},
    config::{TdoConfig, TdoFirmware},
    nvram::format_empty,
    pbus_chain::TdoPbusState,
    xbus::{DRIVE_BUF_KEY, DRIVE_BUF_LEN, DriveTiming, MeiDrive, TdoDisc, XbusFabric, XbusFault},
};

/// Fitted retail DRAM size (2 MiB, two 1 MiB sets).
pub const DRAM_LEN: usize = 2 * 1024 * 1024;
/// Fitted retail VRAM size (1 MiB, one set).
pub const VRAM_LEN: usize = 1024 * 1024;
/// Fitted retail battery-backed SRAM / NVRAM size (32 KiB).
pub const NVRAM_LEN: usize = 32 * 1024;

/// Unclaimed bus readback fallback (`board.rs` note 4).
pub const UNCLAIMED_WORD: u32 = 0xBADA_CCE5;

/// Board memory key for 2 MiB DRAM (`TDOB` path `[0, 0, 0, 0]`, key 16).
pub const DRAM_KEY: u8 = 16;
/// Board memory key for 1 MiB VRAM (`TDOB` path `[0, 0, 0, 0]`, key 17).
pub const VRAM_KEY: u8 = 17;
/// Board memory key for 32 KiB durable NVRAM (`TDOB` path `[0, 0, 0, 0]`, key 18).
pub const NVRAM_KEY: u8 = 18;

pub(super) const DRAM_ID: MemId = MemId {
    path: [0; 4],
    key: DRAM_KEY,
};
pub(super) const VRAM_ID: MemId = MemId {
    path: [0; 4],
    key: VRAM_KEY,
};
pub(super) const NVRAM_ID: MemId = MemId {
    path: [0; 4],
    key: NVRAM_KEY,
};
pub(super) const SAM_ID: MemId = MemId {
    path: [2, 0, 0, 0],
    key: SAM_KEY,
};
pub(super) const DRIVE_BUF_ID: MemId = MemId {
    path: DRIVE_PATH,
    key: DRIVE_BUF_KEY,
};

const ANVIL_ROM2_ENABLE: u32 = 1 << 5;
const CLIO_INT1_PBUS: u32 = 1 << 0;
const CLIO_INT0_DEXINT: u32 = 1 << 29;
const CLIO_EXP_DMARST: u32 = 1 << 14;
const MADAM_XBUS_CUR_ADDR: u32 = 0x0540;
const MADAM_XBUS_CUR_LEN: u32 = 0x0544;
const MADAM_XBUS_NEXT_ADDR: u32 = 0x0548;
const MADAM_XBUS_NEXT_LEN: u32 = 0x054C;
const MADAM_DMA_EXHAUSTED: u32 = 0xFFFF_FFFC;
const DRIVE_PATH: [u8; 4] = [5, 1, 0, 0];

/// Board-level decode, interrupt, reset, clock-frontier, and in-flight CPU
/// cycle continuation (`TDOB` chunk, path `[0, 0, 0, 0]`).
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "Independent board decode, interrupt, reset and cycle latches"
)]
pub struct TdoBoardState {
    #[id(1)]
    pub overlay_active: bool,
    #[id(2)]
    pub video_setup_reached: bool,
    #[id(3)]
    pub fiq_line: bool,
    #[id(4)]
    pub fiq_since: u64,
    #[id(5)]
    pub fiq_edge_id: u64,
    #[id(6)]
    pub reset_edge_id: u64,
    #[id(7)]
    pub reset_since: u64,
    #[id(8)]
    pub reset_released: Option<u64>,
    #[id(9)]
    pub pending_soft_reset: bool,
    #[id(10)]
    pub soft_reset_clear_dipir: bool,
    #[id(11)]
    pub soft_reset_at: u64,
    #[id(12)]
    pub b_tick_epoch: u64,
    #[id(13)]
    pub dot_epoch: u64,
    #[id(14)]
    pub last_cycle_internal: bool,
    #[id(15)]
    pub in_flight_active: bool,
    #[id(16)]
    pub in_flight_seq: u32,
    #[id(17)]
    pub in_flight_kind: u8,
    #[id(18)]
    pub in_flight_size: u8,
    #[id(19)]
    pub in_flight_addr: u32,
    #[id(20)]
    pub in_flight_data: u32,
    #[id(21)]
    pub in_flight_fc: u8,
    #[id(22)]
    pub in_flight_grant: u64,
    #[id(23)]
    pub in_flight_effect: u64,
    #[id(24)]
    pub in_flight_end: u64,
    #[id(25)]
    pub reset_pending_arm: bool,
    #[id(26)]
    pub arm_reset_held: bool,
    // The read phase of SWP holds the RAM port through the write grant.
    #[id(27)]
    pub(crate) arm_swap_locked: bool,
    // Revisit a posted ARM request when the held DMA slot releases.
    #[id(28)]
    pub(crate) arm_retry_at: Option<u64>,
}

impl TdoBoardState {
    /// Cold power-on board scalar state with reset ROM overlay active.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            overlay_active: true,
            video_setup_reached: false,
            fiq_line: false,
            fiq_since: 0,
            fiq_edge_id: 0,
            reset_edge_id: 0,
            reset_since: 0,
            reset_released: None,
            pending_soft_reset: false,
            soft_reset_clear_dipir: false,
            soft_reset_at: 0,
            b_tick_epoch: 0,
            dot_epoch: 0,
            last_cycle_internal: false,
            in_flight_active: false,
            in_flight_seq: 0,
            in_flight_kind: 0,
            in_flight_size: 4,
            in_flight_addr: 0,
            in_flight_data: 0,
            in_flight_fc: 0,
            in_flight_grant: 0,
            in_flight_effect: 0,
            in_flight_end: 0,
            reset_pending_arm: false,
            arm_reset_held: false,
            arm_swap_locked: false,
            arm_retry_at: None,
        }
    }

    /// Validates static field ranges independent of cut edge.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if any in-flight or reset field is malformed.
    pub const fn validate(&self) -> Result<(), StateError> {
        if self.in_flight_fc > 7 {
            return Err(StateError::InvalidScalar);
        }
        if self.in_flight_active {
            let valid_kind = matches!(self.in_flight_kind, 0 | 1 | 2 | 6 | 7);
            let valid_size = matches!(self.in_flight_size, 1 | 4);
            if !valid_kind
                || !valid_size
                || self.in_flight_grant > self.in_flight_effect
                || self.in_flight_effect > self.in_flight_end
            {
                return Err(StateError::InvalidScalar);
            }
        }
        if self.pending_soft_reset && self.soft_reset_at == u64::MAX {
            return Err(StateError::InvalidScalar);
        }
        match self.reset_released {
            Some(released) if released < self.reset_since || released == u64::MAX => {
                return Err(StateError::InvalidScalar);
            }
            Some(_) | None => {}
        }
        Ok(())
    }

    /// Validates board frontiers against `cut` on `TdoTimebase`. `held` is how
    /// far after the cut a CPU cycle can be granted.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if any frontier exceeds its limit.
    pub const fn validate_cut(&self, cut: u64, held: u64) -> Result<(), StateError> {
        if let Err(err) = self.validate() {
            return Err(err);
        }
        if self.b_tick_epoch > cut || self.dot_epoch > cut || self.fiq_since > cut.saturating_add(1)
        {
            return Err(StateError::InvalidScalar);
        }
        if self.in_flight_active
            && (self.in_flight_grant > cut.saturating_add(held) || cut > self.in_flight_effect)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// Parameters of one granted ARM60 bus strobe delivered at `effect_tick`.
#[derive(Clone, Copy)]
pub(crate) struct CpuTransfer {
    pub(crate) kind: CycleKind,
    pub(crate) size: Size,
    pub(crate) addr: u32,
    pub(crate) data: u32,
    pub(crate) privileged: bool,
    pub(crate) effect_tick: u64,
    pub(crate) cycle_end: u64,
}

/// Decoded board target ID used in observation events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub(crate) enum TdoTarget {
    Dram = 0,
    Vram = 1,
    Rom = 2,
    Nvram = 3,
    Sport = 4,
    Madam = 5,
    Clio = 6,
    Unclaimed = 7,
}

/// One committed 32-bit XBUS DMA beat for observation and watch hooks (ADR-0026 step 4).
#[derive(Clone, Copy)]
pub(crate) struct XbusDmaBeat {
    pub(crate) seq: u32,
    pub(crate) target: TdoTarget,
    pub(crate) kind: CycleKind,
    pub(crate) addr: u32,
    pub(crate) word: u32,
    /// Leading bytes of `word` that the beat moved.
    pub(crate) count: usize,
    pub(crate) status: CycleStatus,
    pub(crate) grant: u64,
    pub(crate) end: u64,
}

/// Complete board device and memory container driven by `TdoMachine`.
pub(crate) struct TdoBus {
    pub(crate) board: TdoBoardState,
    pub(crate) dram: MemBlock,
    pub(crate) vram: MemBlock,
    pub(crate) nvram: MemBlock,
    pub(crate) drive_buf: MemBlock,
    pub(crate) sam: MemBlock,
    pub(crate) madam: Madam,
    pub(crate) clio: Clio,
    pub(crate) dspp: Dspp,
    pub(crate) xbus: XbusFabric,
    pub(crate) drive: MeiDrive,
    pub(crate) pbus: TdoPbusState,
    pub(crate) audio: TdoAudioState,
    pub(crate) pcm: TdoPcmCapture,
    pub(crate) firmware: TdoFirmware,
    pub(crate) config: TdoConfig,
    pub(crate) timebase: TdoTimebase,
    pub(crate) arm_period: u64,
    pub(crate) bus_period: u64,
    pub(crate) dspp_period: u64,
    pub(crate) dot_period: u64,
    pub(crate) output_pair: u64,
}

impl TdoBus {
    #[must_use]
    pub(crate) fn power_on(
        config: TdoConfig,
        firmware: TdoFirmware,
        disc: Option<TdoDisc>,
    ) -> Self {
        let timebase = TdoTimebase::new(config.profile.standard());
        let (arm_p, bus_p) = config.multiplier.arm_bus_periods(timebase);
        let asic = config.profile.asic();
        let mut nvram = MemBlock::new(NVRAM_ID, MemClass::Durable, NVRAM_LEN);
        format_empty(&mut nvram);
        let drive = MeiDrive::power_on_with_speed(disc, config.cd_speed);
        let mut bus = Self {
            board: TdoBoardState::power_on(),
            dram: MemBlock::new(DRAM_ID, MemClass::Volatile, DRAM_LEN),
            vram: MemBlock::new(VRAM_ID, MemClass::Volatile, VRAM_LEN),
            nvram,
            drive_buf: MemBlock::new(DRIVE_BUF_ID, MemClass::Volatile, DRIVE_BUF_LEN),
            sam: MemBlock::new(SAM_ID, MemClass::Volatile, SAM_MEM_LEN),
            madam: Madam::power_on_with_cel_timing(
                asic.madam_revision(),
                config.cel_speed.madam_policy(),
            ),
            clio: Clio::power_on(asic.clio_revision(), config.profile.clio_standard()),
            dspp: Dspp::power_on(),
            xbus: XbusFabric::power_on(),
            drive,
            pbus: TdoPbusState::power_on(),
            audio: TdoAudioState::power_on(timebase),
            pcm: TdoPcmCapture::new(),
            firmware,
            config,
            timebase,
            arm_period: u64::from(arm_p),
            bus_period: u64::from(bus_p),
            dspp_period: u64::from(timebase.dspp()),
            dot_period: u64::from(timebase.dot()),
            output_pair: u64::from(timebase.output_pair()),
        };
        bus.sync_dspp_to_clio();
        bus
    }

    /// Current `AUDWS` stereo sample interval in `TdoTimebase` ticks.
    #[must_use]
    pub(super) fn current_dac_period(&self) -> u64 {
        if self.clio.audout_enabled() {
            u64::from(self.clio.audout_xaclk_divider()) * u64::from(self.timebase.xaclk())
        } else {
            u64::from(self.timebase.cdda_pair())
        }
    }

    /// Synchronizes CLIO's host-visible DSPP status registers and FIFO flags from `Dspp`.
    pub(super) fn sync_dspp_to_clio(&mut self) {
        let (input_status, output_status) = self.dspp.host_fifo_status();
        self.clio.sync_dspp_fifos(input_status, output_status);
        self.sync_dspp_run_to_clio();
    }

    /// As [`Self::sync_dspp_to_clio`], after ticks without FIFO activity. The
    /// 17 FIFO status bytes are not copied: they change only in ticks with
    /// FIFO activity, and every host write and DMA beat that changes them
    /// calls [`Self::sync_dspp_to_clio`] itself. A new writer must do so too.
    pub(super) fn sync_dspp_run_to_clio(&mut self) {
        debug_assert_eq!(
            self.clio.dspp_fifos(),
            self.dspp.host_fifo_status(),
            "a DSPP FIFO writer did not show its change to the host"
        );
        let pipeline = self.dspp.peek_pipeline();
        let mirror = DsppHostMirror {
            semaphore: self.dspp.peek_semaphore(),
            noise: self.dspp.noise(),
            pc: pipeline.pc(),
            nr: pipeline.nr(),
            sleeping: pipeline.sleeping(),
            running: self.dspp.running(),
            interrupt_word: self.dspp.peek_eo(0x3EE),
            reload: self.dspp.peek_eo(0x3EF),
            fifo_errors: self.dspp.fifo_errors(),
        };
        self.clio.sync_dspp_host(&mirror);
    }

    /// Executes one committed MADAM CLIO audio DMA beat against physical RAM
    /// (bypassing the ARM reset overlay) and returns the transferred 32-bit word.
    pub(super) fn apply_audio_dma_beat(&mut self, beat: AudioDmaBeat) -> u32 {
        let ch = usize::from(beat.channel);
        let word = match beat.direction {
            AudioDmaDirection::RamToDspp => {
                let data = match self.ram_target(beat.address) {
                    Some((TdoTarget::Dram, offset)) => read_be_word(self.dram.bytes(), offset),
                    Some((TdoTarget::Vram, offset)) => read_be_word(self.vram.bytes(), offset),
                    _ => 0,
                };
                let [b3, b2, b1, b0] = data.to_be_bytes();
                let hi = u16::from_be_bytes([b3, b2]);
                let lo = u16::from_be_bytes([b1, b0]);
                let _ = self.dspp.push_ei(ch, hi);
                let _ = self.dspp.push_ei(ch, lo);
                if beat.eod {
                    self.dspp.set_ei_end_of_dma(ch, true);
                    self.clio.disable_dma_channel(beat.crc);
                }
                if beat.eol && self.clio.ei_dma_eol_mode(beat.channel) {
                    self.clio.raise_ei_dma_irq(beat.channel);
                }
                data
            }
            AudioDmaDirection::DsppToRam => {
                let hi = self.dspp.pop_eo(ch).unwrap_or(0);
                let lo = self.dspp.pop_eo(ch).unwrap_or(0);
                let data = (u32::from(hi) << 16) | u32::from(lo);
                match self.ram_target(beat.address) {
                    Some((TdoTarget::Dram, offset)) => {
                        write_mem(&mut self.dram, offset, Size::Long, data);
                    }
                    Some((TdoTarget::Vram, offset)) => {
                        write_mem(&mut self.vram, offset, Size::Long, data);
                    }
                    _ => {}
                }
                if beat.eol {
                    self.clio.raise_eo_dma_irq(beat.channel);
                }
                if beat.eod {
                    self.clio.disable_dma_channel(beat.crc);
                }
                data
            }
        };
        self.sync_dspp_to_clio();
        word
    }

    fn peek_dspp_eo_word(&self, offset: u32) -> Option<u32> {
        if (0x3800..=0x39FC).contains(&offset) {
            let base = 0x300 + u16::try_from((offset - 0x3800) >> 1).ok()?;
            let hi = self.dspp.peek_eo(base);
            let lo = self.dspp.peek_eo(base + 1);
            Some((u32::from(hi) << 16) | u32::from(lo))
        } else if (0x3C00..=0x3FFC).contains(&offset) {
            let addr = 0x300 + u16::try_from((offset - 0x3C00) >> 2).ok()?;
            Some(u32::from(self.dspp.peek_eo(addr)))
        } else {
            None
        }
    }

    fn write_dspp_mem(&mut self, packed: bool, is_program: bool, offset: u32, value: u32) {
        let [b3, b2, b1, b0] = value.to_be_bytes();
        let hi = u16::from_be_bytes([b3, b2]);
        let lo = u16::from_be_bytes([b1, b0]);
        if is_program {
            if packed {
                if let Ok(base) = u16::try_from((offset >> 2) * 2) {
                    self.dspp.write_n(base, hi);
                    self.dspp.write_n(base.wrapping_add(1), lo);
                }
            } else if let Ok(addr) = u16::try_from(offset >> 2) {
                self.dspp.write_n(addr, lo);
            }
        } else if packed && offset < 0x100 {
            if let Ok(base) = u16::try_from((offset >> 2) * 2) {
                self.dspp.write_ei(base, hi);
                self.dspp.write_ei(base + 1, lo);
            }
        } else if !packed && offset < 0x200 {
            if let Ok(addr) = u16::try_from(offset >> 2) {
                self.dspp.write_ei(addr, lo);
            }
        }
    }

    #[must_use]
    pub(crate) const fn drive_timing(&self, now: u64) -> DriveTiming {
        DriveTiming {
            now,
            bus_period: self.bus_period,
            timebase: self.timebase,
        }
    }

    /// Disarms any XBUS-to-RAM DMA whose admitted generation no longer matches
    /// the drive's live `media_generation`.
    pub(crate) fn fence_xbus_dma(&mut self) {
        self.xbus
            .fence_generation(self.drive.peek_media_generation());
    }

    /// Commits one granted 32-bit XBUS DMA beat due at `at` (ADR-0026 step 4).
    pub(crate) fn step_xbus_dma(&mut self, at: u64) -> Option<XbusDmaBeat> {
        let state = self.xbus.state();
        if !state.dma_armed || !state.dma_active {
            return None;
        }
        let state = *state;
        let dev_sel = self.clio.xbus_dev_sel();
        if !self.clio.xbus_dma_allowed() {
            return None;
        }
        if !state.dma_write
            && self
                .xbus
                .fence_generation(self.drive.peek_media_generation())
        {
            return None;
        }
        if at < state.dma_next_beat_at {
            return None;
        }

        let (cur_addr, cur_len) = self.prepare_xbus_dma_descriptor(state.dma_use_xfrcnt)?;

        let xfrcnt = self.clio.xbus_xfrcnt();
        let max_bytes = if state.dma_use_xfrcnt {
            usize::try_from(xfrcnt.min(4)).unwrap_or(4)
        } else {
            4
        };
        let phys_addr = cur_addr & 0x00FF_FFFC;
        if self.ram_target(phys_addr).is_none() {
            self.clio.latch_badbits_priv();
            self.xbus.disarm_dma();
            self.clio.finish_xbus_dma();
            return None;
        }

        let (target, kind, word, count) = if state.dma_write {
            // Read-only MEI drive ignores DATA writes; RAM read still executes for bus observation.
            let (tgt, w) = self.read_physical_ram_word(phys_addr);
            (tgt, CycleKind::Read, w, max_bytes)
        } else {
            if (dev_sel & 0x0F) != 0 {
                return None;
            }
            let timing = self.drive_timing(at);
            let (bytes, taken) = self.drive.pop_dma_beat(
                &self.drive_buf,
                max_bytes,
                state.dma_generation,
                timing,
            )?;
            let tgt = self.write_physical_ram_bytes(phys_addr, &bytes[..taken]);
            (tgt, CycleKind::Write, u32::from_be_bytes(bytes), taken)
        };

        let done = self.advance_xbus_dma_descriptors(
            cur_addr,
            cur_len,
            state.dma_write,
            state.dma_use_xfrcnt,
            xfrcnt,
            count,
        );
        let beat_b =
            XbusFabric::dma_beat_b_ticks(self.clio.xbus_type0_4(), dev_sel, state.dma_write);
        let next_at = at.saturating_add(beat_b.saturating_mul(self.bus_period));
        let seq = self.xbus.advance_dma_beat(next_at);
        if done {
            self.complete_xbus_dma();
        }
        self.clio.set_exint(self.xbus.exint_asserted(&self.drive));

        Some(XbusDmaBeat {
            seq,
            target,
            kind,
            addr: phys_addr,
            word,
            count,
            status: CycleStatus::Ok,
            grant: at,
            end: next_at,
        })
    }

    fn prepare_xbus_dma_descriptor(&mut self, use_xfrcnt: bool) -> Option<(u32, u32)> {
        if use_xfrcnt && self.clio.xbus_xfrcnt() == 0 {
            self.complete_xbus_dma();
            return None;
        }
        let cur_addr = self.madam.peek_word(MADAM_XBUS_CUR_ADDR);
        let cur_len = self.madam.peek_word(MADAM_XBUS_CUR_LEN);
        if (cur_len & 0x8000_0000) == 0 {
            return Some((cur_addr, cur_len));
        }
        let next_addr = self.madam.peek_word(MADAM_XBUS_NEXT_ADDR);
        let next_len = self.madam.peek_word(MADAM_XBUS_NEXT_LEN);
        if next_addr != 0 && (next_len & 0x8000_0000) == 0 {
            self.madam.write_word(MADAM_XBUS_CUR_ADDR, next_addr);
            self.madam.write_word(MADAM_XBUS_CUR_LEN, next_len);
            self.madam.write_word(MADAM_XBUS_NEXT_ADDR, 0);
            self.madam
                .write_word(MADAM_XBUS_NEXT_LEN, MADAM_DMA_EXHAUSTED);
            return Some((next_addr, next_len));
        }
        self.complete_xbus_dma();
        None
    }

    fn advance_xbus_dma_descriptors(
        &mut self,
        cur_addr: u32,
        cur_len: u32,
        dma_write: bool,
        use_xfrcnt: bool,
        xfrcnt: u32,
        count: usize,
    ) -> bool {
        let new_addr = cur_addr.wrapping_add(4);
        let new_len = cur_len.wrapping_sub(4);
        let eol = cur_len < 4;
        let new_xfrcnt = if use_xfrcnt {
            xfrcnt.saturating_sub(u32::try_from(count).unwrap_or(4))
        } else {
            xfrcnt
        };
        self.clio.set_xbus_xfrcnt(new_xfrcnt);
        let xfr_done = use_xfrcnt && new_xfrcnt == 0;
        let next_addr = self.madam.peek_word(MADAM_XBUS_NEXT_ADDR);
        let next_len = self.madam.peek_word(MADAM_XBUS_NEXT_LEN);

        if !xfr_done && eol && next_addr != 0 && (next_len & 0x8000_0000) == 0 {
            self.madam.write_word(MADAM_XBUS_CUR_ADDR, next_addr);
            self.madam.write_word(MADAM_XBUS_CUR_LEN, next_len);
            self.madam.write_word(MADAM_XBUS_NEXT_ADDR, 0);
            self.madam
                .write_word(MADAM_XBUS_NEXT_LEN, MADAM_DMA_EXHAUSTED);
            if !dma_write || (self.clio.dma_mode() & CLIO_INT0_DEXINT) != 0 {
                self.clio.raise_int0(CLIO_INT0_DEXINT);
            }
            false
        } else {
            self.madam.write_word(MADAM_XBUS_CUR_ADDR, new_addr);
            self.madam.write_word(
                MADAM_XBUS_CUR_LEN,
                if eol { MADAM_DMA_EXHAUSTED } else { new_len },
            );
            xfr_done || eol
        }
    }

    fn complete_xbus_dma(&mut self) {
        self.xbus.disarm_dma();
        self.clio.finish_xbus_dma();
        self.clio.raise_int0(CLIO_INT0_DEXINT);
    }

    pub(super) fn ram_target(&self, addr: u32) -> Option<(TdoTarget, usize)> {
        self.madam
            .ram_layout()
            .decode(addr)
            .map(|mapped| match mapped {
                RamAddress::Dram(offset) => (TdoTarget::Dram, offset),
                RamAddress::Vram(offset) => (TdoTarget::Vram, offset),
            })
    }

    /// Whether an ARM cycle is an ordinary aligned word access to RAM or a
    /// read of ROM, which no other device can observe as it happens.
    pub(super) fn is_plain_memory(&self, kind: CycleKind, size: Size, addr: u32) -> bool {
        let ram = addr < 0x0030_0000 && self.ram_target(addr).is_some();
        let rom = matches!(addr, 0x0300_0000..=0x030f_ffff | 0x0600_0000..=0x060f_ffff);
        addr.trailing_zeros() >= 2
            && size == Size::Long
            && !matches!(kind, CycleKind::RmwRead | CycleKind::RmwWrite)
            && (ram || rom && !kind.is_write())
    }

    /// Whether an ARM60 access stays inside a Play turn: guest RAM and ROM
    /// reads, with the ROM overlay and the write fence. Only ARM60 changes
    /// those two, so no device has to be serviced first.
    #[inline]
    pub(super) const fn is_turn_local(kind: CycleKind, addr: u32) -> bool {
        addr < 0x0300_0000
            || matches!(addr, 0x0300_0000..=0x030f_ffff | 0x0600_0000..=0x060f_ffff)
                && !kind.is_write()
    }

    fn read_physical_ram_word(&self, addr: u32) -> (TdoTarget, u32) {
        match self.ram_target(addr) {
            Some((TdoTarget::Dram, offset)) => {
                (TdoTarget::Dram, read_be_word(self.dram.bytes(), offset))
            }
            Some((TdoTarget::Vram, offset)) => {
                (TdoTarget::Vram, read_be_word(self.vram.bytes(), offset))
            }
            _ => (TdoTarget::Unclaimed, UNCLAIMED_WORD),
        }
    }

    fn write_physical_ram_bytes(&mut self, addr: u32, bytes: &[u8]) -> TdoTarget {
        match self.ram_target(addr) {
            Some((TdoTarget::Dram, offset)) => {
                assert!(self.dram.write(offset, bytes));
                TdoTarget::Dram
            }
            Some((TdoTarget::Vram, offset)) => {
                assert!(self.vram.write(offset, bytes));
                TdoTarget::Vram
            }
            _ => TdoTarget::Unclaimed,
        }
    }

    fn read_cpu_ram_word(&self, addr: u32) -> u32 {
        if self.board.overlay_active {
            self.read_selected_rom_word(addr)
        } else {
            self.read_physical_ram_word(addr).1
        }
    }

    #[must_use]
    pub(crate) const fn anvil_rom2_active(&self) -> bool {
        self.config.profile.asic().is_anvil()
            && (self.madam.anvil_feature() & ANVIL_ROM2_ENABLE) != 0
    }

    #[must_use]
    pub(crate) fn classify_region(&self, addr: u32, is_write: bool) -> MadamBusRegion {
        match addr {
            0x0000_0000..=0x02FF_FFFF => {
                if !is_write && self.board.overlay_active {
                    MadamBusRegion::Rom
                } else {
                    MadamBusRegion::Ram
                }
            }
            0x0300_0000..=0x030F_FFFF | 0x0600_0000..=0x060F_FFFF => MadamBusRegion::Rom,
            0x0310_0000..=0x031F_FFFF => MadamBusRegion::SlowBusShort,
            0x0320_0000..=0x032F_FFFF => {
                if is_write {
                    MadamBusRegion::SportWrite
                } else {
                    MadamBusRegion::SportRead
                }
            }
            0x0330_0000..=0x0330_07FF => MadamBusRegion::Madam,
            0x0340_0000..=0x0340_3FFF => MadamBusRegion::Clio,
            0x0380_0000..=0x038F_FFFF if self.anvil_rom2_active() => MadamBusRegion::Rom,
            _ => MadamBusRegion::Ram,
        }
    }

    #[must_use]
    pub(crate) fn classify_target(&self, addr: u32, is_write: bool) -> TdoTarget {
        match addr {
            0x0000_0000..=0x02FF_FFFF => {
                if !is_write && self.board.overlay_active {
                    TdoTarget::Rom
                } else {
                    self.ram_target(addr)
                        .map_or(TdoTarget::Unclaimed, |(target, _)| target)
                }
            }
            0x0300_0000..=0x030F_FFFF | 0x0600_0000..=0x060F_FFFF => TdoTarget::Rom,
            0x0314_0000..=0x0317_FFFF => TdoTarget::Nvram,
            0x0320_0000..=0x032F_FFFF => TdoTarget::Sport,
            0x0330_0000..=0x0330_07FF => TdoTarget::Madam,
            0x0340_0000..=0x0340_3FFF => TdoTarget::Clio,
            0x0380_0000..=0x038F_FFFF if self.anvil_rom2_active() => TdoTarget::Rom,
            _ => TdoTarget::Unclaimed,
        }
    }

    fn read_selected_rom_word(&self, offset: u32) -> u32 {
        let aligned = (offset & 0x000F_FFFC) as usize;
        if self.clio.rom2_selected() {
            self.firmware
                .rom2()
                .map_or(0, |bank| read_be_word(bank, aligned))
        } else {
            read_be_word(self.firmware.rom1(), aligned)
        }
    }

    fn read_rom2_word(&self, offset: u32) -> u32 {
        let aligned = (offset & 0x000F_FFFC) as usize;
        self.firmware
            .rom2()
            .map_or(0, |bank| read_be_word(bank, aligned))
    }

    /// DMA uses the physical RAM port and cannot see the ARM reset overlay.
    pub(super) fn exchange_pbus(&mut self, at: u64, beat: PbusBeat) -> u32 {
        let send = match self.ram_target(beat.source) {
            Some((TdoTarget::Dram, offset)) => read_be_word(self.dram.bytes(), offset),
            Some((TdoTarget::Vram, offset)) => read_be_word(self.vram.bytes(), offset),
            _ => u32::MAX,
        };
        let clock = u64::from(self.timebase.dspp());
        let receive = self.pbus.exchange_word(at, clock, send, beat.complete);
        match self.ram_target(beat.destination) {
            Some((TdoTarget::Dram, offset)) => {
                write_mem(&mut self.dram, offset, Size::Long, receive);
            }
            Some((TdoTarget::Vram, offset)) => {
                write_mem(&mut self.vram, offset, Size::Long, receive);
            }
            _ => {}
        }
        if beat.complete {
            self.clio.raise_int1(CLIO_INT1_PBUS);
        }
        receive
    }

    /// Side-effect-free aligned big-endian word peek across the full 3DO map.
    ///
    /// Peeking CLIO `CmdStat`/`Data` returns CLIO's latched register view
    /// rather than the drive FIFO head.
    #[must_use]
    pub(crate) fn peek_word(&self, addr: u32) -> u32 {
        let aligned = addr & !3;
        match aligned {
            0x0000_0000..=0x02FF_FFFF => self.read_cpu_ram_word(aligned),
            0x0300_0000..=0x030F_FFFF | 0x0600_0000..=0x060F_FFFF => {
                self.read_selected_rom_word(aligned)
            }
            0x0314_0000..=0x0317_FFFF => {
                let idx = ((aligned >> 2) & 0x7FFF) as usize;
                u32::from(self.nvram.bytes()[idx])
            }
            0x0318_0000..=0x032F_FFFF => 0,
            0x0330_0000..=0x0330_07FF => self.madam.peek_word(aligned & 0x07FC),
            0x0340_0000..=0x0340_3FFF => {
                let offset = aligned & 0x3FFC;
                if (0x0540..=0x057C).contains(&offset) {
                    let dev_sel = self.clio.peek_word(0x0500).to_le_bytes()[0];
                    u32::from(self.xbus.peek_poll(&self.drive, dev_sel))
                } else if let Some(word) = self.peek_dspp_eo_word(offset) {
                    word
                } else {
                    self.clio.peek_word(offset)
                }
            }
            0x0380_0000..=0x038F_FFFF if self.anvil_rom2_active() => self.read_rom2_word(aligned),
            _ => UNCLAIMED_WORD,
        }
    }

    /// Side-effect-free byte peek across the full 3DO map (big-endian lane order).
    #[must_use]
    pub(crate) fn peek_byte(&self, addr: u32) -> u8 {
        let word = self.peek_word(addr);
        extract_read(word, Size::Byte, addr, ArmEndian::Big).to_le_bytes()[0]
    }

    /// Executes one granted ARM60 bus strobe at `transfer.effect_tick` (ADR-0026 step 5).
    ///
    /// Returns `(data, status, sport_outcome)` with `data` right-justified for `Size::Byte` or
    /// aligned big-endian word for `Size::Long`.
    pub(crate) fn apply_cpu_transfer(
        &mut self,
        transfer: CpuTransfer,
    ) -> (u32, CycleStatus, Option<SportOutcome>) {
        if transfer.kind.is_write() {
            let (status, sport) = self.cpu_write(transfer);
            (0, status, sport)
        } else {
            self.cpu_read(
                transfer.size,
                transfer.addr,
                transfer.privileged,
                transfer.effect_tick,
            )
        }
    }

    fn cpu_read(
        &mut self,
        size: Size,
        addr: u32,
        privileged: bool,
        effect_tick: u64,
    ) -> (u32, CycleStatus, Option<SportOutcome>) {
        let aligned = addr & !3;
        match aligned {
            0x0000_0000..=0x02FF_FFFF => (
                extract_be(self.read_cpu_ram_word(aligned), size, addr),
                CycleStatus::Ok,
                None,
            ),
            0x0300_0000..=0x030F_FFFF | 0x0600_0000..=0x060F_FFFF => {
                let word = self.read_selected_rom_word(aligned);
                (extract_be(word, size, addr), CycleStatus::Ok, None)
            }
            0x0314_0000..=0x0317_FFFF => {
                let idx = ((aligned >> 2) & 0x7FFF) as usize;
                let word = u32::from(self.nvram.bytes()[idx]);
                (extract_be(word, size, addr), CycleStatus::Ok, None)
            }
            0x0318_0000..=0x031F_FFFF => (0, CycleStatus::Ok, None),
            0x0320_0000..=0x032F_FFFF => self.read_sport(aligned, privileged),
            0x0330_0000..=0x0330_07FF => {
                if !privileged {
                    self.madam.record_abort(abort::USER_MMIO);
                    return (0, CycleStatus::BusError, None);
                }
                let word = self.madam.read_word(aligned & 0x07FC);
                (extract_be(word, size, addr), CycleStatus::Ok, None)
            }
            0x0340_0000..=0x0340_3FFF => {
                self.read_clio(aligned & 0x3FFC, size, addr, privileged, effect_tick)
            }
            0x0380_0000..=0x038F_FFFF if self.anvil_rom2_active() => {
                let word = self.read_rom2_word(aligned);
                (extract_be(word, size, addr), CycleStatus::Ok, None)
            }
            _ => (
                extract_be(UNCLAIMED_WORD, size, addr),
                CycleStatus::Ok,
                None,
            ),
        }
    }

    fn cpu_write(&mut self, transfer: CpuTransfer) -> (CycleStatus, Option<SportOutcome>) {
        let CpuTransfer {
            size,
            addr,
            data,
            privileged,
            effect_tick,
            cycle_end,
            ..
        } = transfer;
        let aligned = addr & !3;
        match aligned {
            0x0000_0000..=0x02FF_FFFF => {
                if addr < 0x0100_0000 {
                    self.board.overlay_active = false;
                }
                if !privileged && !self.madam.fence_allows_user_write(addr) {
                    self.madam.record_abort(abort::FENCE);
                    return (CycleStatus::BusError, None);
                }
                match self.ram_target(addr) {
                    Some((TdoTarget::Dram, offset)) => {
                        write_mem(&mut self.dram, offset, size, data);
                    }
                    Some((TdoTarget::Vram, offset)) => {
                        write_mem(&mut self.vram, offset, size, data);
                    }
                    _ => {}
                }
                (CycleStatus::Ok, None)
            }
            0x0300_0000..=0x030F_FFFF | 0x0600_0000..=0x060F_FFFF => {
                self.madam.record_abort(abort::ROM_WRITE);
                (CycleStatus::BusError, None)
            }
            0x0380_0000..=0x038F_FFFF if self.anvil_rom2_active() => {
                self.madam.record_abort(abort::ROM_WRITE);
                (CycleStatus::BusError, None)
            }
            0x0314_0000..=0x0317_FFFF => {
                // 32 KiB NVRAM wired on D[7:0] (word lane or byte offset +3; ADR-0026).
                if size != Size::Byte || (addr & 3) == 3 {
                    let idx = ((aligned >> 2) & 0x7FFF) as usize;
                    let byte = data.to_le_bytes()[0];
                    assert!(self.nvram.set(idx, byte));
                }
                (CycleStatus::Ok, None)
            }
            0x0320_0000..=0x032F_FFFF => {
                if !privileged {
                    self.madam.record_abort(abort::USER_MMIO);
                    return (CycleStatus::BusError, None);
                }
                if size == Size::Byte {
                    self.madam.record_abort(abort::BITE);
                    return (CycleStatus::BusError, None);
                }
                let serial_active = self.sport_serial_clocks_active();
                let outcome =
                    self.madam
                        .sport_write(aligned, data, serial_active, &mut self.vram, &self.sam);
                let status = self.sport_status(outcome);
                (status, Some(outcome))
            }
            0x0330_0000..=0x0330_07FF => (
                self.write_madam(aligned & 0x07FC, size, data, privileged, effect_tick),
                None,
            ),
            0x0340_0000..=0x0340_3FFF => (
                self.write_clio(
                    aligned & 0x3FFC,
                    size,
                    data,
                    privileged,
                    effect_tick,
                    cycle_end,
                ),
                None,
            ),
            _ => (CycleStatus::Ok, None),
        }
    }

    fn read_sport(
        &mut self,
        aligned: u32,
        privileged: bool,
    ) -> (u32, CycleStatus, Option<SportOutcome>) {
        if !privileged {
            self.madam.record_abort(abort::USER_MMIO);
            return (0, CycleStatus::BusError, None);
        }
        let serial_active = self.sport_serial_clocks_active();
        let outcome = self
            .madam
            .sport_read(aligned, serial_active, &self.vram, &mut self.sam);
        (0, self.sport_status(outcome), Some(outcome))
    }

    fn sport_serial_clocks_active(&self) -> bool {
        // Bitmap clocks are modeled. CLUT and slipstream clock windows remain U-1039.
        self.madam.video_dma_enabled() && self.clio.serial_clocks_active()
    }

    fn sport_status(&mut self, outcome: SportOutcome) -> CycleStatus {
        match outcome {
            SportOutcome::AbortedSerialClocks => CycleStatus::BusError,
            SportOutcome::PrivRange => {
                self.clio.latch_badbits_priv();
                CycleStatus::Ok
            }
            SportOutcome::Done
            | SportOutcome::LoadedSam { .. }
            | SportOutcome::WroteVram { .. } => CycleStatus::Ok,
        }
    }

    fn read_clio(
        &mut self,
        offset: u32,
        size: Size,
        addr: u32,
        privileged: bool,
        effect_tick: u64,
    ) -> (u32, CycleStatus, Option<SportOutcome>) {
        if !privileged {
            self.madam.record_abort(abort::USER_MMIO);
            return (0, CycleStatus::BusError, None);
        }
        if let Some(word) = self.peek_dspp_eo_word(offset) {
            return (extract_be(word, size, addr), CycleStatus::Ok, None);
        }
        match self.clio.read_word(offset) {
            ClioReadOutcome::Value(word) => (extract_be(word, size, addr), CycleStatus::Ok, None),
            ClioReadOutcome::Xbus { op, dev_sel } => {
                if !self.clio.dipir_allows_read(op, dev_sel) {
                    self.madam.record_abort(abort::CLIOT);
                    return (0, CycleStatus::BusError, None);
                }
                if self.clio.xbus_in_reset() && dev_sel.trailing_zeros() >= 4 {
                    return (0, CycleStatus::Ok, None);
                }
                let timing = self.drive_timing(effect_tick);
                match self
                    .xbus
                    .cpu_read(&mut self.drive, &self.drive_buf, op, dev_sel, timing)
                {
                    Ok(byte) => {
                        self.clio.set_exint(self.xbus.exint_asserted(&self.drive));
                        (
                            extract_be(u32::from(byte), size, addr),
                            CycleStatus::Ok,
                            None,
                        )
                    }
                    Err(XbusFault::Timeout) => {
                        self.madam.record_abort(abort::CLIOT);
                        (0, CycleStatus::BusError, None)
                    }
                }
            }
            ClioReadOutcome::Unmapped => (
                extract_be(UNCLAIMED_WORD, size, addr),
                CycleStatus::Ok,
                None,
            ),
        }
    }

    fn write_madam(
        &mut self,
        offset: u32,
        size: Size,
        data: u32,
        privileged: bool,
        effect_tick: u64,
    ) -> CycleStatus {
        if !privileged {
            self.madam.record_abort(abort::USER_MMIO);
            return CycleStatus::BusError;
        }
        if size == Size::Byte {
            self.madam.record_abort(abort::BITE);
            return CycleStatus::BusError;
        }
        if offset == 0x07FC {
            self.madam
                .trigger_matrix_at(data, effect_tick, self.bus_period);
        } else {
            self.madam.write_word(offset, data);
        }
        // PLAYXEN and signed PBUS_LEN writes can cancel the descriptor.
        // Let the active wire word finish before a subsequent frame loads.
        if matches!(offset, 0x0008 | 0x0574) && !self.madam.state().pbus_requested() {
            self.pbus.close_frame();
        }
        self.update_video_setup_latch();
        CycleStatus::Ok
    }

    fn write_clio(
        &mut self,
        offset: u32,
        size: Size,
        data: u32,
        privileged: bool,
        effect_tick: u64,
        cycle_end: u64,
    ) -> CycleStatus {
        if !privileged {
            self.madam.record_abort(abort::USER_MMIO);
            return CycleStatus::BusError;
        }
        if size == Size::Byte {
            self.madam.record_abort(abort::BITE);
            return CycleStatus::BusError;
        }
        let xbus_was_in_reset = self.clio.xbus_in_reset();
        match self.clio.write_word(offset, data) {
            ClioWriteOutcome::SoftReset { clear_dipir } => {
                self.board.pending_soft_reset = true;
                self.board.soft_reset_clear_dipir = clear_dipir;
                self.board.soft_reset_at = cycle_end;
            }
            ClioWriteOutcome::Xbus { op, dev_sel } => {
                return self.write_clio_xbus(op, dev_sel, effect_tick);
            }
            ClioWriteOutcome::FifoInit(mask) => {
                for ch in 0..13 {
                    if mask & (1 << ch) != 0 {
                        self.dspp.reset_ei(ch);
                    }
                }
                for ch in 0..4 {
                    if mask & (1 << (16 + ch)) != 0 {
                        self.dspp.reset_eo(ch);
                    }
                }
                self.sync_dspp_to_clio();
            }
            ClioWriteOutcome::DsppReset(kind) => {
                self.dspp.reset(kind == DsppResetKind::Full);
                self.sync_dspp_to_clio();
            }
            ClioWriteOutcome::DsppSemaphore { value, ack_only } => {
                if ack_only {
                    self.dspp.acknowledge_semaphore();
                } else {
                    self.dspp.write_semaphore(value);
                }
                self.sync_dspp_to_clio();
            }
            ClioWriteOutcome::DsppMemWrite {
                packed,
                is_program,
                offset: mem_offset,
                value,
            } => {
                self.write_dspp_mem(packed, is_program, mem_offset, value);
                self.sync_dspp_to_clio();
            }
            ClioWriteOutcome::DsppControl {
                offset: ctrl_offset,
                value,
            } => {
                if ctrl_offset == 0x17FC {
                    if (value & DSPPGW_RESET) != 0 {
                        self.dspp.reset(false);
                    } else {
                        self.dspp.set_running((value & DSPPGW_RUN) != 0);
                    }
                    self.sync_dspp_to_clio();
                }
            }
            ClioWriteOutcome::Done => {
                if offset == 0x0024 {
                    let dac_period = self.current_dac_period();
                    self.audio.resync_dac_schedule(effect_tick, dac_period);
                }
                self.handle_clio_xbus_control(offset, data, effect_tick, xbus_was_in_reset);
            }
            ClioWriteOutcome::Unmapped => {}
        }
        self.update_video_setup_latch();
        CycleStatus::Ok
    }

    fn write_clio_xbus(
        &mut self,
        op: XbusCpuWriteOp,
        dev_sel: u8,
        effect_tick: u64,
    ) -> CycleStatus {
        if !self.clio.dipir_allows_write(op, dev_sel) {
            self.madam.record_abort(abort::CLIOT);
            return CycleStatus::BusError;
        }
        if self.clio.xbus_in_reset()
            && dev_sel.trailing_zeros() >= 4
            && !matches!(op, XbusCpuWriteOp::Select(_))
        {
            return CycleStatus::Ok;
        }
        if matches!(op, XbusCpuWriteOp::Poll(_) | XbusCpuWriteOp::CmdStat(_))
            && dev_sel.trailing_zeros() >= 4
            && self.drive.peek_media_access()
        {
            let _ = self.clio.record_dipir(dev_sel);
            if !self.clio.dipir_allows_write(op, dev_sel) {
                self.madam.record_abort(abort::CLIOT);
                return CycleStatus::BusError;
            }
        }
        let timing = self.drive_timing(effect_tick);
        if self
            .xbus
            .cpu_write(&mut self.drive, op, dev_sel, timing)
            .is_err()
        {
            self.madam.record_abort(abort::CLIOT);
            return CycleStatus::BusError;
        }
        self.fence_xbus_dma();
        self.clio.set_exint(self.xbus.exint_asserted(&self.drive));
        self.update_video_setup_latch();
        CycleStatus::Ok
    }

    fn handle_clio_xbus_control(
        &mut self,
        offset: u32,
        data: u32,
        effect_tick: u64,
        was_in_reset: bool,
    ) {
        if matches!(offset, 0x0400 | 0x0404) {
            let in_reset = self.clio.xbus_in_reset();
            if in_reset && !was_in_reset {
                self.drive.bus_reset();
                self.clio.set_exint(self.xbus.exint_asserted(&self.drive));
            }
            if was_in_reset && !in_reset {
                self.drive.latch_media_access();
            }
            if offset == 0x0400 && data & CLIO_EXP_DMARST != 0 {
                self.xbus.disarm_dma();
            }
        }
        if matches!(offset, 0x0304 | 0x0308 | 0x0400 | 0x0404) {
            self.sync_xbus_dma_arm(effect_tick);
        }
    }

    fn sync_xbus_dma_arm(&mut self, effect_tick: u64) {
        let requested = self.clio.xbus_dma_requested();
        if requested && !self.xbus.state().dma_armed {
            let dma_write = self.clio.xbus_dma_write();
            let use_xfrcnt = self.clio.xbus_xfrcnt() > 0;
            let beat_b = XbusFabric::dma_beat_b_ticks(
                self.clio.xbus_type0_4(),
                self.clio.xbus_dev_sel(),
                dma_write,
            );
            let first_beat_at = effect_tick.saturating_add(beat_b.saturating_mul(self.bus_period));
            self.xbus.arm_dma(
                dma_write,
                use_xfrcnt,
                self.drive.peek_media_generation(),
                first_beat_at,
            );
        } else if !requested && self.xbus.state().dma_armed {
            self.xbus.disarm_dma();
        }
    }

    /// Deterministic video-setup detection predicate (CORE1 acceptance gate):
    /// latches `true` once the guest writes a non-zero VDL head pointer
    /// (`MADAM 0x0580`), enables `MCTL` video DMA (`bit 14`), or programs a
    /// non-zero `VINT0`/`VINT1` comparator with `MCTL` video or CLUT DMA active.
    fn update_video_setup_latch(&mut self) {
        let vdl_head = self.madam.vdl_head() != 0;
        let video_dma = (self.madam.mctl() & mctl::VIDEO_DMA) != 0;
        let clut_or_video = (self.madam.mctl() & (mctl::VIDEO_DMA | mctl::CLUT_DMA)) != 0;
        let vint_set = self.clio.peek_word(0x0008) != 0 || self.clio.peek_word(0x000C) != 0;
        if vdl_head || video_dma || (vint_set && clut_or_video) {
            self.board.video_setup_reached = true;
        }
    }
}

fn read_be_word(bytes: &[u8], offset: usize) -> u32 {
    let chunk: [u8; 4] = bytes[offset..offset + 4]
        .try_into()
        .expect("aligned 4-byte slice within backing memory");
    u32::from_be_bytes(chunk)
}

fn write_mem(block: &mut MemBlock, addr: usize, size: Size, data: u32) {
    match size {
        Size::Byte => {
            assert!(block.set(addr, data.to_le_bytes()[0]));
        }
        Size::Word | Size::Long => {
            assert!(block.write(addr & !3, &data.to_be_bytes()));
        }
    }
}

const fn extract_be(word: u32, size: Size, addr: u32) -> u32 {
    match size {
        Size::Byte => extract_read(word, Size::Byte, addr, ArmEndian::Big),
        Size::Word | Size::Long => word,
    }
}
