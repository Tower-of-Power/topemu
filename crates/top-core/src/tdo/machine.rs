// SPDX-License-Identifier: MPL-2.0
//! `System<Tdo>` composition and ADR-0026 tie-ordered event scheduler.

use core::num::NonZeroU64;

use top_arm::armv3::{Arm60, Arm60Config, Arm60Inputs, Arm60State};
use top_bus::{
    Access, Apply, AsyncIn, Bus, Class, Cycle, CycleKind, CycleReq, CycleStatus, Event, Finish,
    Limit, Master, MasterId, Observer, ProbeEvent, Received, SampleAt, Size, SourceId, Timing,
    arbitration::{Deadline, DmaChannel, SharedBus},
    arm::{ArmCycleKind, ArmMeta},
    av::{AudioSink, FrameSink, PixelCode, Span},
    guest::{GuestAccess, GuestCpu, GuestDetail, GuestDiagnostic, GuestDiagnosticKind},
    tdo_observe::{TdoMeiPacket, TdoRasterStamp, TdoSystemEvent, TdoTransferSource},
};
use top_clio::{Clio, VdlpDot};
use top_dspp::{Dspp, FIFO_DEPTH};
use top_madam::{
    AUDIO_BURST_WORDS, AUDIO_INTER_BURST_B_TICKS, AudioDmaDirection, CEL_BURST_MAX,
    CelCommitOutcome, CelEndRecord, CelFbRead, CelFetchRecord, CelFetchWord, CelPhase,
    CelPixelCommit, CelSnapshot, EO_CRC_BASE, MAX_CEL_FETCH_WORDS, MAX_VDL_ENTRY_WORDS, Madam,
    MatrixSnapshot, SAM_LINE_BYTES, SAM_PAGE_BYTES, SAM_PAGE_WORDS, SAM_SPORT_OFFSET,
    SAM_VDL_CURR_OFFSET, SAM_VDL_PREV_OFFSET, SportOutcome, VdlDmaSnapshot, VdlFetchRecord,
    VdlRowCapture, read_sam_row_pixel,
};
use top_state::{MachineIdentity, Slot as StateSlot, Synced};
use top_time::{DomainId, TdoTimebase, Time};

use super::{
    audio::TdoAudioState,
    bus::{CpuTransfer, TdoBoardState, TdoBus, TdoTarget},
    config::{TdoBootError, TdoConfig, TdoFirmware},
    debug::Tap,
    faults,
    pbus_chain::{TdoController, TdoPbusState},
    state::{TdoParameters, TdoScalars},
    video::{NoVideo, SinkOut},
    xbus::{MeiDrive, TRAY_OP_CLOSE, TRAY_OP_CLOSE_EMPTY, TRAY_OP_OPEN, TdoDisc, XbusFabric},
};
use crate::{
    Rewind, RunOutcome, System,
    exec::{Composition, Exec, Execution, Resource, ResourceTable, TableKind},
};

pub(super) const POLICY: &[u8] = b"tdo/epoch-15/tie-11";
pub(super) const BEHAVIOUR_EPOCH: u32 = 15;
/// CLIO `INT0` bit 9: MADAM CEL engine completion / pause (`SPR`).
const CLIO_INT0_SPR: u32 = 1 << 9;
crate::exec::register_masters!(Slot {
    Arm,
    Pbus,
    XbusDma,
    MadamSport,
    MadamVdl,
    AudioDma,
    MadamCel,
});
/// Observation master ID for the ARM60 CPU.
pub const ARM_MASTER_ID: MasterId = Slot::Arm as MasterId;
/// Physical bus master for MADAM's player-port DMA channel.
pub const PBUS_MASTER_ID: MasterId = Slot::Pbus as MasterId;
/// Bus master ID attributed to MADAM/CLIO XBUS DMA physical RAM accesses.
pub const XBUS_DMA_MASTER_ID: MasterId = Slot::XbusDma as MasterId;
/// Observation master ID for MADAM SPORT VRAM transfers.
pub const MADAM_SPORT_MASTER_ID: MasterId = Slot::MadamSport as MasterId;
/// Observation master ID for MADAM VDL / SAM video DMA reads.
pub const MADAM_VDL_MASTER_ID: MasterId = Slot::MadamVdl as MasterId;
/// Physical bus master for MADAM's CLIO audio DMA channels (EI 0..=12, EO 0..=3).
pub const AUDIO_DMA_MASTER_ID: MasterId = Slot::AudioDma as MasterId;
/// Physical bus master for MADAM's CEL engine (CCB fetches and pixel VRAM writes).
pub const MADAM_CEL_MASTER_ID: MasterId = Slot::MadamCel as MasterId;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Dma {
    Pbus,
    Audio,
    Cel,
    Xbus,
}

// ADR-0026 step 4 service order, independent of master numbering.
const CHANNELS: [DmaChannel<Dma>; 4] = [
    DmaChannel {
        key: Dma::Pbus,
        master: PBUS_MASTER_ID,
    },
    DmaChannel {
        key: Dma::Audio,
        master: AUDIO_DMA_MASTER_ID,
    },
    DmaChannel {
        key: Dma::Cel,
        master: MADAM_CEL_MASTER_ID,
    },
    DmaChannel {
        key: Dma::Xbus,
        master: XBUS_DMA_MASTER_ID,
    },
];

fn pbus_eligible(requested: bool, serial: Option<u64>) -> bool {
    requested && serial.is_none()
}

#[derive(Clone, Copy)]
struct DebugSignals {
    irq: [u32; 2],
    cel_busy: bool,
    vblank: bool,
}

impl DebugSignals {
    fn read(bus: &TdoBus) -> Self {
        Self {
            irq: [
                bus.clio.int0_pending_effective(),
                bus.clio.int1_pending_effective(),
            ],
            cel_busy: bus.madam.cel_busy(),
            vblank: !bus.clio.is_active_display_line(),
        }
    }

    fn emit_changes<X: Exec>(
        before: &mut Option<Self>,
        bus: &TdoBus,
        run: &mut Execution<'_, X>,
        at: u64,
    ) {
        if !(X::OBSERVED && X::Obs::TDO_SYSTEM) {
            return;
        }
        let Some(before) = before else { return };
        let after = Self::read(bus);
        let stamp = raster_stamp(&bus.clio, at);
        if after.irq != before.irq {
            run.tdo_system(
                stamp,
                TdoSystemEvent::Interrupts {
                    before: before.irq,
                    after: after.irq,
                },
            );
        }
        if after.cel_busy != before.cel_busy {
            run.tdo_system(stamp, TdoSystemEvent::CelBusy(after.cel_busy));
        }
        if after.vblank != before.vblank {
            run.tdo_system(stamp, TdoSystemEvent::VBlank(after.vblank));
        }
        *before = after;
    }
}

fn raster_stamp(clio: &Clio, tick: u64) -> TdoRasterStamp {
    TdoRasterStamp {
        tick,
        field: clio.field_index(),
        line: clio.vcnt(),
        dot: clio.hcnt(),
    }
}

fn debug_transfer<X: Exec>(
    run: &mut Execution<'_, X>,
    stamp: TdoRasterStamp,
    source: TdoTransferSource,
    kind: CycleKind,
    address: u32,
    data: u32,
) {
    if X::OBSERVED && X::Obs::TDO_SYSTEM {
        run.tdo_system(
            stamp,
            TdoSystemEvent::Transfer {
                source,
                kind,
                address,
                data,
            },
        );
    }
}

/// A command is accepted only at the unit-zero command port and on a
/// successful CPU strobe. The final byte is still in the bus data word.
fn debug_mei_command(
    bus: &TdoBus,
    kind: CycleKind,
    address: u32,
    data: u32,
) -> Option<TdoMeiPacket> {
    if !kind.is_write()
        || !(0x0340_0580..=0x0340_05bf).contains(&address)
        || bus.clio.xbus_dev_sel() & 0x0f != 0
    {
        return None;
    }
    let drive = bus.drive.state();
    let byte = data.to_le_bytes()[0];
    let mut bytes = [0; 32];
    let len = match drive.cmd_len {
        0 if byte == 0x08 => {
            bytes[0] = byte;
            1
        }
        6 => {
            bytes[..7].copy_from_slice(&drive.cmd_buf);
            bytes[6] = byte;
            7
        }
        _ => return None,
    };
    Some(TdoMeiPacket { bytes, len })
}

impl TdoBoardState {
    fn shared_bus(&self, dma_effect: Option<u64>) -> SharedBus {
        SharedBus {
            cpu_end: self.in_flight_end,
            cpu_active: self.in_flight_active,
            cpu_locked: self.arm_swap_locked,
            dma_effect,
        }
    }
}

pub(super) static TABLE: ResourceTable = ResourceTable::exact::<
    { Slot::COUNT },
    { Resource::Global as usize + 1 },
>(|seed| top_state::xxh64(seed, POLICY));
static AUDIT_TABLE: ResourceTable = ResourceTable {
    audit: true,
    ..TABLE
};

pub(super) trait VideoOut {
    const EMIT: bool;
    fn span(&mut self, span: Span, codes: &[PixelCode]);
}

/// 3DO Interactive Multiplayer family marker for [`System<Tdo>`].
pub enum Tdo {}

/// Complete 3DO machine owning ARM60, MADAM, CLIO, XBUS, empty drive, board
/// decode state, physical RAM/VRAM/NVRAM blocks, and normalized firmware.
pub struct TdoMachine {
    pub(super) arm: Arm60,
    pub(super) bus: TdoBus,
    pub(super) parameters: TdoParameters,
}

impl TdoMachine {
    /// Returns the static retail ARM60 configuration used by `TdoMachine`.
    #[must_use]
    pub(super) const fn arm_config() -> Arm60Config {
        Arm60Config::tdo_retail(ARM_MASTER_ID)
    }

    fn arm_inputs(&self) -> Arm60Inputs {
        let board = &self.bus.board;
        Arm60Inputs {
            reset: AsyncIn {
                // Arm60::reset_decision consumes edge_id/since/released; CORE1 pulses
                // always set reset_released, so level stays 0.
                level: 0,
                edge_id: board.reset_edge_id,
                since: board.reset_since,
                released: board.reset_released,
            },
            fiq: Received {
                level: u8::from(board.fiq_line),
                since: board.fiq_since,
                edge_id: board.fiq_edge_id,
            },
            irq: Received::default(),
        }
    }

    /// Computes the next strictly-or-equal non-dot event tick `<= horizon` where
    /// any device (48 kHz audio output, reset, CLIO timer visit, drive
    /// publication, DSPP/`AUDWS`, PBUS, audio DMA, CEL, XBUS DMA, or ARM60 phase)
    /// needs service.
    fn next_non_dot_tick(&self, cursor: u64, horizon: u64) -> u64 {
        let next = self.next_device_tick(cursor, horizon, true, true);
        let arm = self.next_arm_tick().unwrap_or(horizon).max(cursor);
        next.min(arm)
    }

    fn next_device_tick(
        &self,
        cursor: u64,
        horizon: u64,
        schedule_timers: bool,
        reference_raster: bool,
    ) -> u64 {
        let board = &self.bus.board;
        let mut next = Deadline::new(horizon);
        next.include(Some(self.bus.audio.next_output_tick(self.bus.output_pair)));
        next.include(Some(self.bus.audio.next_dac_tick));
        next.include(board.pending_soft_reset.then_some(board.soft_reset_at));
        next.include(self.bus.drive.next_tray_event());

        if schedule_timers {
            let timer_b = self.bus.clio.ticks_until_next_timer_step();
            let next_timer = board
                .b_tick_epoch
                .saturating_add(timer_b.saturating_mul(self.bus.bus_period));
            next.include(Some(next_timer));
        }

        next.include(self.bus.drive.next_publication());
        if reference_raster {
            next.include(self.bus.pbus.next_beam_edge(
                &self.bus.clio,
                board.dot_epoch,
                self.bus.timebase,
            ));
            next.include(self.next_dspp_wakeup());
        }
        next.include(self.bus.madam.next_matrix_edge());
        let serial = self.bus.pbus.next_edge();
        next.include(serial);
        for channel in CHANNELS {
            next.include(match channel.key {
                Dma::Pbus => self.next_pbus_dma_tick(cursor, serial),
                Dma::Audio => self.next_audio_dma_tick(cursor),
                Dma::Cel => self.next_cel_tick(cursor),
                Dma::Xbus if reference_raster => self
                    .bus
                    .xbus
                    .next_dma_beat(&self.bus.drive, self.bus.clio.xbus_dma_allowed()),
                Dma::Xbus => None,
            });
        }
        next.next_at(cursor).unwrap_or(horizon)
    }

    fn next_dot_tick(&self) -> u64 {
        if self.bus.clio.dot_emitted() {
            self.bus.board.dot_epoch.saturating_add(self.bus.dot_period)
        } else {
            self.bus.board.dot_epoch
        }
    }

    fn dspp_is_quiescent(&self) -> bool {
        if !self.bus.dspp.running() {
            return true;
        }
        let pipeline = self.bus.dspp.peek_pipeline();
        pipeline.sleeping()
            && pipeline.compute_ticks_remaining() == 0
            && !pipeline.writeback_pending()
    }

    fn next_dspp_wakeup(&self) -> Option<u64> {
        let next_tick = self.bus.audio.dspp_next_tick;
        if !self.dspp_is_quiescent() {
            return Some(next_tick);
        }
        if !self.bus.dspp.audlock() && self.bus.dspp.peek_eo(0x3EF) != 0 {
            let skip = u64::from(self.bus.dspp.peek_counter());
            return Some(next_tick.saturating_add(skip.saturating_mul(self.bus.dspp_period)));
        }
        None
    }

    fn next_arm_tick(&self) -> Option<u64> {
        let board = &self.bus.board;
        if board.reset_pending_arm {
            return Some(board.reset_since);
        }
        if board.arm_reset_held {
            return board
                .reset_released
                .map(|released| released.max(self.arm.now()));
        }
        Some(SharedBus::cpu_wakeup(self.arm.now(), board.arm_retry_at))
    }

    fn next_pbus_dma_tick(&self, cursor: u64, serial: Option<u64>) -> Option<u64> {
        let madam = self.bus.madam.state();
        if let Some(effect) = madam.pbus_effect() {
            return Some(effect);
        }
        if !pbus_eligible(madam.pbus_requested(), serial) {
            return None;
        }
        let mut bus = self.bus.board.shared_bus(None);
        bus.cpu_end = bus
            .cpu_end
            .max(madam.audio_effect().unwrap_or(0))
            .max(madam.cel_effect().unwrap_or(0));
        bus.dma_wakeup(cursor, true)
    }

    fn next_audio_dma_tick(&self, cursor: u64) -> Option<u64> {
        let madam = self.bus.madam.state();
        if let Some(effect) = madam.audio_effect() {
            return Some(effect);
        }
        if self.bus.board.arm_swap_locked {
            return None;
        }
        let slot_free = cursor
            .max(self.bus.board.in_flight_end)
            .max(madam.pbus_effect().unwrap_or(0))
            .max(madam.cel_effect().unwrap_or(0));
        if madam.audio_beats_left() > 0 {
            return Some(slot_free);
        }
        let eligible = self
            .bus
            .dspp
            .enabled_fifo_dma_requests(self.bus.clio.audio_dma_enables());
        (eligible != 0).then_some(slot_free.max(madam.audio_gap_until()))
    }

    fn next_cel_tick(&self, cursor: u64) -> Option<u64> {
        let madam = self.bus.madam.state();
        if madam.cel_phase() == CelPhase::Idle {
            return None;
        }
        if let Some(effect) = madam.cel_effect() {
            return Some(effect);
        }
        match madam.cel_phase() {
            CelPhase::SetupWait | CelPhase::EndCcb => Some(cursor.max(madam.cel_ready_at())),
            CelPhase::FetchCcb if self.bus.madam.peek_cel_state().ccb_addr == 0 => {
                Some(cursor.max(madam.cel_ready_at()))
            }
            CelPhase::FetchCcb | CelPhase::ScanPixel => {
                if self.bus.board.arm_swap_locked {
                    return None;
                }
                Some(
                    cursor
                        .max(self.bus.board.in_flight_end)
                        .max(madam.cel_ready_at())
                        .max(madam.pbus_effect().unwrap_or(0))
                        .max(madam.audio_effect().unwrap_or(0)),
                )
            }
            CelPhase::Idle => None,
        }
    }

    fn step_dspp_tick<D: super::debug::Tap>(&mut self, audws_falling: bool, debug: &mut D) {
        if D::ENABLED {
            debug.dspp_tick(self.bus.audio.dspp_next_tick);
        }
        let previous_errors = if D::FAULTS {
            self.bus.dspp.fifo_errors()
        } else {
            0
        };
        let events = self.bus.dspp.tick_observed(audws_falling, debug);
        if D::FAULTS {
            let rising = self.bus.dspp.fifo_errors() & !previous_errors;
            faults::fifo_faults(debug, self.bus.audio.dspp_next_tick, rising);
        }
        self.apply_dspp_events(events);
        self.bus.audio.dspp_next_tick = self
            .bus
            .audio
            .dspp_next_tick
            .saturating_add(self.bus.dspp_period);
    }

    fn apply_dspp_events(&mut self, events: top_dspp::TickEvents) {
        if events.frame.is_some_and(|frame| frame.overrun) {
            self.bus.clio.latch_dspp_error();
        }
        if events.interrupt.is_some() {
            self.bus.clio.raise_dspp_irq();
        }
        let mut drained = events.ei_drained;
        while drained != 0 {
            let channel = u8::try_from(drained.trailing_zeros()).unwrap_or(0);
            drained &= drained - 1;
            if !self.bus.clio.ei_dma_eol_mode(channel) {
                self.bus.clio.raise_ei_dma_irq(channel);
            }
        }
    }

    fn catch_up_dspp_before<D: super::debug::Tap>(&mut self, limit: u64, debug: &mut D) {
        let mut stepped = false;
        while self.bus.audio.dspp_next_tick < limit {
            self.step_dspp_tick(false, debug);
            stepped = true;
        }
        if stepped {
            self.bus.sync_dspp_to_clio();
        }
    }

    fn advance_dspp_and_audws<D: super::debug::Tap>(&mut self, at: u64, debug: &mut D) {
        self.catch_up_dspp_before(at, debug);
        let audws_due = at == self.bus.audio.next_dac_tick;
        let x25m_due = at == self.bus.audio.dspp_next_tick;
        if x25m_due {
            let audws_edge = audws_due && self.bus.clio.audout_enabled();
            self.step_dspp_tick(audws_edge, debug);
            if audws_due {
                let sample = if self.bus.clio.audout_enabled() {
                    self.bus.dspp.peek_pcm()
                } else {
                    [0; 2]
                };
                let dac_period = self.bus.current_dac_period();
                self.bus.audio.push_dac_sample(at, dac_period, sample);
            }
            self.bus.sync_dspp_to_clio();
        } else if audws_due {
            if self.bus.clio.audout_enabled() {
                if let Some(frame) = self.bus.dspp.audws_falling_edge() {
                    if D::ENABLED {
                        debug.dspp_tick(at);
                        debug.frame(frame.overrun);
                    }
                    if frame.overrun {
                        self.bus.clio.latch_dspp_error();
                    }
                }
            }
            let sample = if self.bus.clio.audout_enabled() {
                self.bus.dspp.peek_pcm()
            } else {
                [0; 2]
            };
            let dac_period = self.bus.current_dac_period();
            self.bus.audio.push_dac_sample(at, dac_period, sample);
            self.bus.sync_dspp_to_clio();
        }
    }

    fn audio_channel_has_word(&self, crc: u8) -> bool {
        if crc >= EO_CRC_BASE {
            let ch = usize::from(crc - EO_CRC_BASE);
            let count = self.bus.dspp.peek_eo_status(ch).unwrap_or(0) & 0x0F;
            count >= 1
        } else {
            let ch = usize::from(crc);
            let count = self.bus.dspp.peek_ei_status(ch).unwrap_or(0) & 0x0F;
            count <= u16::from(FIFO_DEPTH) - 2
        }
    }

    fn audio_burst_words(&self, crc: u8) -> u8 {
        if crc >= EO_CRC_BASE {
            let ch = usize::from(crc - EO_CRC_BASE);
            let count = (self.bus.dspp.peek_eo_status(ch).unwrap_or(0) & 0x0F).to_le_bytes()[0];
            count.div_ceil(2).min(AUDIO_BURST_WORDS)
        } else {
            let ch = usize::from(crc);
            let count = (self.bus.dspp.peek_ei_status(ch).unwrap_or(0) & 0x0F).to_le_bytes()[0];
            (FIFO_DEPTH.saturating_sub(count) / 2).min(AUDIO_BURST_WORDS)
        }
    }

    fn arbitrate_audio_dma(&mut self, at: u64) {
        let bus_period = self.bus.bus_period;
        let effect = at.saturating_add(2 * bus_period);
        let gap_until = at
            .saturating_add(AUDIO_INTER_BURST_B_TICKS.saturating_mul(bus_period))
            .min(u64::MAX - 1);

        if self.bus.madam.state().audio_beats_left() > 0 {
            let crc = self.bus.madam.state().audio_channel();
            let enabled = (self.bus.clio.audio_dma_enables() & (1 << u32::from(crc))) != 0;
            if enabled && self.bus.madam.state().audio_cur_len_negative(crc) {
                let is_eo = crc >= EO_CRC_BASE;
                self.bus.clio.latch_badbits_nfw(crc, is_eo);
                if is_eo {
                    self.bus.dspp.clear_eo_flush(usize::from(crc - EO_CRC_BASE));
                }
                self.bus.madam.finish_audio_burst(gap_until);
                self.bus.sync_dspp_to_clio();
                return;
            }
            if enabled && self.audio_channel_has_word(crc) {
                let granted = self.bus.madam.grant_audio_continuation(effect);
                debug_assert!(granted);
            } else {
                self.bus.madam.finish_audio_burst(gap_until);
            }
            return;
        }

        if at < self.bus.madam.state().audio_gap_until() {
            return;
        }

        let mut eligible = self
            .bus
            .dspp
            .enabled_fifo_dma_requests(self.bus.clio.audio_dma_enables());
        while eligible != 0 {
            let bit = eligible.trailing_zeros();
            let crc = u8::try_from(bit).unwrap_or(0);
            eligible &= !(1 << bit);
            let is_eo = crc >= EO_CRC_BASE;
            if self.bus.madam.state().audio_cur_len_negative(crc) {
                self.bus.clio.latch_badbits_nfw(crc, is_eo);
                if is_eo {
                    self.bus.dspp.clear_eo_flush(usize::from(crc - EO_CRC_BASE));
                }
                self.bus.sync_dspp_to_clio();
                continue;
            }
            let words = self.audio_burst_words(crc);
            if words != 0 {
                let granted = self.bus.madam.grant_audio_dma(crc, words, effect);
                debug_assert!(granted);
                return;
            }
        }
    }

    /// Advance the PBUS wire, commit held PBUS, CLIO audio, or MADAM CEL DMA beats, and
    /// arbitrate a free RAM slot (PBUS channel 8 > CLIO audio > MADAM CEL > fresh ARM60).
    fn service_dma<B: Exec>(&mut self, run: &mut Execution<'_, B>, at: u64, debug: &mut impl Tap) {
        self.bus
            .pbus
            .advance(at, u64::from(self.bus.timebase.dspp()));
        if let Some(beat) = self.bus.madam.commit_pbus(at) {
            let data = self.bus.exchange_pbus(at, beat);
            if B::OBSERVED && B::Obs::TDO_SYSTEM && self.bus.ram_target(beat.destination).is_some()
            {
                debug_transfer(
                    run,
                    raster_stamp(&self.bus.clio, at),
                    TdoTransferSource::Pbus,
                    CycleKind::Write,
                    beat.destination,
                    data,
                );
            }
            if B::OBSERVED && self.bus.ram_target(beat.destination).is_some() {
                run.apply(
                    Resource::Board as u16,
                    &Apply {
                        source: SourceId::Master(PBUS_MASTER_ID),
                        class: Class::Change,
                        at: Time::tdo(at),
                        order: 4,
                        addr: beat.destination,
                        written: data,
                        sampled: 0,
                        status: CycleStatus::Ok,
                    },
                );
                run.probe(&ProbeEvent::After {
                    master: PBUS_MASTER_ID,
                    addr: beat.destination,
                    size: Size::Long,
                    pc: None,
                    data,
                    kind: CycleKind::Write,
                    at,
                });
            }
        } else if let Some(beat) = self.bus.madam.commit_audio_dma(at, self.bus.bus_period) {
            let data = self.bus.apply_audio_dma_beat(beat);
            if B::OBSERVED && B::Obs::TDO_SYSTEM && self.bus.ram_target(beat.address).is_some() {
                let kind = match beat.direction {
                    AudioDmaDirection::RamToDspp => CycleKind::Read,
                    AudioDmaDirection::DsppToRam => CycleKind::Write,
                };
                debug_transfer(
                    run,
                    raster_stamp(&self.bus.clio, at),
                    TdoTransferSource::Audio,
                    kind,
                    beat.address,
                    data,
                );
            }
            if B::OBSERVED && self.bus.ram_target(beat.address).is_some() {
                let (class, written, sampled, kind) = match beat.direction {
                    AudioDmaDirection::RamToDspp => (Class::Sample, 0, data, CycleKind::Read),
                    AudioDmaDirection::DsppToRam => (Class::Change, data, 0, CycleKind::Write),
                };
                run.apply(
                    Resource::Board as u16,
                    &Apply {
                        source: SourceId::Master(AUDIO_DMA_MASTER_ID),
                        class,
                        at: Time::tdo(at),
                        order: 4,
                        addr: beat.address,
                        written,
                        sampled,
                        status: CycleStatus::Ok,
                    },
                );
                run.probe(&ProbeEvent::After {
                    master: AUDIO_DMA_MASTER_ID,
                    addr: beat.address,
                    size: Size::Long,
                    pc: None,
                    data,
                    kind,
                    at,
                });
            }
        } else {
            self.commit_cel_beat(run, at, debug);
        }
        self.service_cel_internal(run, at);
        self.arbitrate_dma(run, at);
    }

    fn arbitrate_dma<B: Exec>(&mut self, run: &mut Execution<'_, B>, at: u64) {
        let madam = self.bus.madam.state();
        let active_dma = madam.active_dma_effect();
        let mut bus = self.bus.board.shared_bus(active_dma);
        bus.cpu_end = bus
            .cpu_end
            .max(madam.audio_effect().unwrap_or(0))
            .max(madam.cel_effect().unwrap_or(0));
        if bus.cpu_active || at < bus.cpu_end || bus.cpu_locked || bus.dma_effect.is_some() {
            return;
        }
        let eligible = pbus_eligible(madam.pbus_requested(), self.bus.pbus.next_edge());
        if bus.can_grant(at, eligible) {
            let effect = at + 2 * self.bus.bus_period;
            let granted = self.bus.madam.grant_pbus(effect);
            debug_assert!(granted);
            return;
        }
        self.arbitrate_audio_dma(at);
        if self.bus.madam.state().active_dma_effect().is_some() {
            return;
        }
        self.arbitrate_cel(run, at);
    }

    fn commit_cel_beat<B: Exec, D: Tap>(
        &mut self,
        run: &mut Execution<'_, B>,
        at: u64,
        debug: &mut D,
    ) {
        if self.bus.madam.state().cel_effect() != Some(at) {
            return;
        }
        let mut fetch_words = [CelFetchWord { addr: 0, data: 0 }; MAX_CEL_FETCH_WORDS];
        let log = B::OBSERVED.then_some(&mut fetch_words);
        let (outcome, missing) = if D::FAULTS {
            self.bus.madam.commit_cel_with_range_check::<true>(
                at,
                self.bus.bus_period,
                &mut self.bus.dram,
                &mut self.bus.vram,
                log,
            )
        } else {
            (
                self.bus.madam.commit_cel(
                    at,
                    self.bus.bus_period,
                    &mut self.bus.dram,
                    &mut self.bus.vram,
                    log,
                ),
                None,
            )
        };
        match outcome {
            CelCommitOutcome::None => {}
            CelCommitOutcome::FetchedCcb(rec) => {
                if D::FAULTS
                    && let Some(address) = missing
                {
                    debug.guest_fault(faults::cel_fault(at, rec.ccb_addr, address));
                }
                run.count(|c| c.masters[usize::from(MADAM_CEL_MASTER_ID)].cycles += 1);
                if B::OBSERVED {
                    emit_cel_fetch_obs(run, rec, &fetch_words[..rec.word_count], at, &self.bus);
                }
            }
            CelCommitOutcome::ReadFbPixel(rd) => {
                run.count(|c| c.masters[usize::from(MADAM_CEL_MASTER_ID)].cycles += 1);
                if B::OBSERVED {
                    emit_cel_fb_read_obs(run, rd, at, &self.bus);
                }
            }
            CelCommitOutcome::WrotePixel(px) => {
                run.count(|c| c.masters[usize::from(MADAM_CEL_MASTER_ID)].cycles += 1);
                if B::OBSERVED {
                    emit_cel_pixel_obs(run, px, at, &self.bus);
                }
            }
        }
    }

    fn service_cel_internal<B: Exec>(&mut self, run: &mut Execution<'_, B>, at: u64) {
        if let Some(end) = self.bus.madam.advance_cel_internal(at) {
            if end.raise_spr_irq {
                self.bus.clio.raise_int0(CLIO_INT0_SPR);
            }
            if B::OBSERVED {
                emit_cel_end_obs(run, end, at);
            }
        }
    }

    fn arbitrate_cel<B: Exec>(&mut self, run: &mut Execution<'_, B>, at: u64) {
        if !self.bus.madam.cel_active() {
            return;
        }
        let burst = self.bus.madam.state().cel_burst_count();
        let cpu_waiting = self.bus.board.arm_retry_at == Some(at);
        let fiq_yield = self.bus.clio.fiq_asserted() && burst > 0;
        let yield_to_cpu = (cpu_waiting && burst >= CEL_BURST_MAX) || fiq_yield;
        let _ = self.bus.madam.grant_cel(
            at,
            self.bus.bus_period,
            &self.bus.dram,
            &self.bus.vram,
            yield_to_cpu,
        );
        if self.bus.madam.state().cel_phase() == CelPhase::EndCcb {
            self.service_cel_internal(run, at);
        }
    }

    /// Advances CLIO B-clock timers up to `at` (inclusive when `inclusive` is
    /// `true`, strictly before `at` when `false`).
    fn advance_clio_timers_to(&mut self, at: u64, inclusive: bool) {
        let limit = if inclusive {
            at
        } else {
            let Some(prev) = at.checked_sub(1) else {
                return;
            };
            prev
        };

        if limit >= self.bus.board.b_tick_epoch {
            let elapsed_b = (limit - self.bus.board.b_tick_epoch) / self.bus.bus_period;
            if elapsed_b > 0 {
                self.bus.clio.advance_b_ticks(elapsed_b);
                self.bus.board.b_tick_epoch += elapsed_b * self.bus.bus_period;
            }
        }
    }

    /// Batches contiguous blank dots strictly before `end_dots` when no sync
    /// (`VINT`/`PCSC`) or active VDLP pixel lies inside the skipped interval.
    fn skip_blank_dot_run<X: Exec, V: VideoOut>(
        &mut self,
        run: &mut Execution<'_, X>,
        end_dots: u64,
        video: &mut V,
    ) -> bool {
        if !self.bus.clio.dot_emitted() {
            return false;
        }
        let h = self.bus.clio.hcnt();
        let line_dots = self.bus.clio.line_dots();
        let next_h = h + 1;
        if next_h >= line_dots {
            return false;
        }
        let blank_end = if !self.bus.clio.vint_sampled() && next_h <= 4 {
            if next_h == 4 {
                return false;
            }
            4
        } else if self.bus.clio.vdlp_line_active() {
            let h_start = self.bus.clio.vdlp_h_start();
            let h_end = h_start + self.bus.clio.vdlp_active_dots();
            if next_h < h_start {
                h_start
            } else if next_h >= h_end {
                line_dots
            } else {
                return false;
            }
        } else {
            line_dots
        };

        let blank_avail = blank_end.saturating_sub(next_h);
        if blank_avail == 0 {
            return false;
        }
        let first_start = self.bus.board.dot_epoch.saturating_add(self.bus.dot_period);
        if first_start >= end_dots {
            return false;
        }
        let time_avail = (end_dots - 1 - first_start) / self.bus.dot_period + 1;
        let count = u16::try_from(time_avail.min(u64::from(blank_avail))).unwrap_or(blank_avail);
        if count == 0 {
            return false;
        }

        if V::EMIT {
            const ZERO_CHUNK: [PixelCode; 64] =
                [PixelCode::rgb888(top_bus::av::SourceId::TdoClio, None); 64];
            let raster = self.bus.clio.vcnt();
            let period = self.bus.dot_period;
            let mut emitted = 0u16;
            while emitted < count {
                let chunk = (count - emitted).min(64);
                let start = first_start + u64::from(emitted) * self.bus.dot_period;
                video.span(
                    Span {
                        raster,
                        start,
                        period,
                    },
                    &ZERO_CHUNK[..usize::from(chunk)],
                );
                emitted += chunk;
            }
        }

        self.bus.clio.skip_blank_dots(count);
        let last_dot_at = first_start + u64::from(count - 1) * self.bus.dot_period;
        self.bus.board.dot_epoch = last_dot_at;
        if X::OBSERVED {
            run.verify_cut(last_dot_at);
        }
        true
    }

    /// Runs MADAM's per-line VDL DMA fetch, CLIO VDLP scanline latch, and SAM
    /// row capture at `hcnt == 0` in ADR-0026 Step 2 (before tied CPU/SPORT stores).
    fn begin_line_dma<X: Exec>(&mut self, run: &mut Execution<'_, X>, at: u64) {
        if !self.bus.clio.is_active_display_line() {
            let _ = self.bus.clio.begin_vdl_scanline(None, false, true);
            return;
        }
        let clut_en = self.bus.madam.clut_dma_enabled();
        let video_en = self.bus.madam.video_dma_enabled();
        if !clut_en && !video_en {
            let _ = self.bus.clio.begin_vdl_scanline(None, false, true);
            return;
        }

        let forced = self.bus.clio.is_vdl_start_line();
        let mut entry_buf = [0u32; MAX_VDL_ENTRY_WORDS];
        let fetch = self
            .bus
            .madam
            .fetch_vdl_entry(forced, self.bus.vram.bytes(), &mut entry_buf);
        if X::OBSERVED {
            if let Some(rec) = fetch {
                emit_vdl_entry_obs(run, rec, &entry_buf[..rec.word_count], at);
                if X::Obs::TDO_SYSTEM {
                    debug_transfer(
                        run,
                        raster_stamp(&self.bus.clio, at),
                        TdoTransferSource::Vdl,
                        CycleKind::Read,
                        rec.addr,
                        entry_buf[0],
                    );
                }
            }
        }

        let entry_slice = fetch.map(|rec| &entry_buf[..rec.word_count]);
        let (width, bitmap_active) = self
            .bus
            .clio
            .begin_vdl_scanline(entry_slice, video_en, false);

        if bitmap_active && width > 0 {
            let cap = self
                .bus
                .madam
                .capture_vdl_rows(width, &self.bus.vram, &mut self.bus.sam);
            if X::OBSERVED {
                emit_vdl_row_obs(run, cap, self.bus.sam.bytes(), at);
                if X::Obs::TDO_SYSTEM {
                    let pixel = read_sam_row_pixel(self.bus.sam.bytes(), SAM_VDL_CURR_OFFSET, 0);
                    debug_transfer(
                        run,
                        raster_stamp(&self.bus.clio, at),
                        TdoTransferSource::Vdl,
                        CycleKind::Read,
                        cap.curr_addr,
                        u32::from(pixel),
                    );
                }
            }
        }
        self.bus.madam.consume_vdl_line();
    }

    /// Advances one video dot at `at` (updating `HCNT`/`VCNT`/`PCSC`/`VINT`,
    /// running MADAM VDL/SAM capture at line start, and emitting one dot).
    fn step_video_dot<X: Exec, V: VideoOut, D: super::debug::Tap>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        video: &mut V,
        debug: &mut D,
    ) {
        if self.bus.clio.dot_emitted() {
            let events = self.bus.clio.advance_dots(1);
            if X::OBSERVED && X::Obs::TDO_SYSTEM {
                let stamp = raster_stamp(&self.bus.clio, at);
                if events.field_end {
                    run.tdo_system(stamp, TdoSystemEvent::FieldStart);
                }
                if events.vint0 {
                    run.tdo_system(stamp, TdoSystemEvent::Vint(0));
                }
                if events.vint1 {
                    run.tdo_system(stamp, TdoSystemEvent::Vint(1));
                }
            }
            self.bus.board.dot_epoch = at;
            if events.pcsc {
                self.bus.madam.on_pcsc();
                if events.watchdog_reset {
                    self.catch_up_dspp_before(at, debug);
                    self.apply_reset_at(at, true);
                } else {
                    if events.field_end {
                        self.bus.madam.on_field_end();
                    }
                    self.begin_line_dma(run, at);
                }
            }
        }

        if !V::EMIT {
            self.bus.clio.discard_current_dot();
            return;
        }
        let code = if let Some(col) = self.bus.clio.vdlp_source_column() {
            let width = self.bus.madam.peek_vdl_state().row_pixels.max(1);
            self.bus
                .clio
                .render_current_dot(vdlp_dot(self.bus.sam.bytes(), width, col))
        } else {
            self.bus.clio.render_blank_dot()
        };

        if V::EMIT {
            video.span(
                Span {
                    raster: self.bus.clio.vcnt(),
                    start: at,
                    period: self.bus.dot_period,
                },
                &[code],
            );
        }
    }

    /// Step 1: apply deferred soft reset (after its requesting bus cycle ended)
    /// or cold-like watchdog reset before autonomous work.
    fn apply_reset_at(&mut self, at: u64, watchdog: bool) {
        let xbus_was_in_reset = self.bus.clio.xbus_in_reset();
        if watchdog {
            // CORE1 reuses MADAM/XBUS soft-reset scope pending board.rs note 8 and U-1008/U-1009.
            self.bus.clio.watchdog_reset();
            self.bus.madam.soft_reset();
            self.bus.madam.on_field_end();
            self.bus.dspp = Dspp::power_on();
            self.bus.xbus.soft_reset();
            self.bus.board.pending_soft_reset = false;
            let dac_period = self.bus.current_dac_period();
            self.bus.audio.resync_dac_schedule(at, dac_period);
        } else {
            let clear_dipir = self.bus.board.soft_reset_clear_dipir;
            self.bus.clio.soft_reset(clear_dipir);
            self.bus.madam.soft_reset();
            self.bus.dspp.set_running(false);
            self.bus.xbus.soft_reset();
            self.bus.board.pending_soft_reset = false;
            self.bus.board.soft_reset_clear_dipir = false;
        }
        if xbus_was_in_reset {
            self.bus.drive.latch_media_access();
        }
        self.bus.sync_dspp_to_clio();
        self.bus.pbus.reset_link();
        self.bus.board.overlay_active = true;
        self.bus.board.in_flight_active = false;
        self.bus.board.in_flight_end = at;
        self.bus.board.arm_swap_locked = false;
        self.bus.board.arm_retry_at = None;
        self.bus.board.reset_edge_id = self.bus.board.reset_edge_id.wrapping_add(1);
        self.bus.board.reset_since = at;
        self.bus.board.reset_released = Some(at.saturating_add(self.bus.bus_period));
        self.bus.board.reset_pending_arm = true;
    }

    /// Step 6: recompute CLIO's active-low `nFIQ` from settled pending/enables
    /// and record any transition for the next legal CPU sample edge (`at + 1`),
    /// so a tied sample at `at` observes pre-`at` `nFIQ` (ADR-0026 step 6).
    fn settle_fiq(&mut self, at: u64) {
        self.bus
            .clio
            .set_exint(self.bus.xbus.exint_asserted(&self.bus.drive));
        let asserted = self.bus.clio.fiq_asserted();
        if asserted != self.bus.board.fiq_line {
            self.bus.board.fiq_line = asserted;
            self.bus.board.fiq_since = at.saturating_add(1);
            self.bus.board.fiq_edge_id = self.bus.board.fiq_edge_id.wrapping_add(1);
        }
    }

    fn service_tray(&mut self, at: u64) {
        if self.bus.drive.apply_due_tray(at) {
            self.bus.fence_xbus_dma();
            self.bus
                .clio
                .set_exint(self.bus.xbus.exint_asserted(&self.bus.drive));
        }
    }

    fn service_drive<X: Exec>(&mut self, run: &mut Execution<'_, X>, at: u64) {
        let before = if X::OBSERVED && X::Obs::TDO_SYSTEM {
            let drive = self.bus.drive.state();
            Some((
                drive.status_published,
                drive.read_next_frame,
                drive.data_len,
                drive.double_speed && !drive.read_is_audio,
            ))
        } else {
            None
        };
        self.bus
            .drive
            .publish_due(at, &mut self.bus.drive_buf, self.bus.timebase);
        if X::OBSERVED && X::Obs::TDO_SYSTEM {
            if let Some((published, next_frame, data_len, double_speed)) = before {
                self.observe_drive_publication(
                    run,
                    at,
                    published,
                    next_frame,
                    data_len,
                    double_speed,
                );
            }
        }
        self.bus
            .clio
            .set_exint(self.bus.xbus.exint_asserted(&self.bus.drive));
    }

    fn observe_drive_publication<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        at: u64,
        published: bool,
        next_frame: u32,
        data_len: u16,
        double_speed: bool,
    ) {
        if !(X::OBSERVED && X::Obs::TDO_SYSTEM) {
            return;
        }
        let drive = self.bus.drive.state();
        let stamp = raster_stamp(&self.bus.clio, at);
        if drive.status_published && (!published || drive.reply_ready_at == at) {
            let mut bytes = [0; 32];
            for (offset, out) in bytes
                .iter_mut()
                .take(usize::from(drive.status_len))
                .enumerate()
            {
                let index = (usize::from(drive.status_head) + offset) % drive.status_fifo.len();
                *out = drive.status_fifo[index];
            }
            run.tdo_system(
                stamp,
                TdoSystemEvent::MeiResponse(TdoMeiPacket {
                    bytes,
                    len: drive.status_len,
                }),
            );
        }
        let acquired =
            drive.data_len > data_len && drive.read_next_frame == next_frame.saturating_add(1);
        if let Some(disc) = self.bus.drive.disc().filter(|_| acquired) {
            run.tdo_system(
                stamp,
                TdoSystemEvent::MeiSector {
                    frame: next_frame,
                    double_speed,
                    media: disc.manifest_digest(),
                },
            );
        }
    }

    pub(super) fn run_with_video<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        from: u64,
        video: &mut impl FrameSink,
    ) {
        if video.wants_pixels() {
            self.run_loop(run, from, &mut SinkOut(video), &mut ());
        } else {
            self.run_loop(run, from, &mut NoVideo, &mut ());
        }
    }

    /// Runs the machine over the half-open interval `[from, run.stop_at)` in
    /// strict ADR-0026 tie order (steps 1–6).
    pub(super) fn run_loop<X: Exec, V: VideoOut, D: super::debug::Tap>(
        &mut self,
        run: &mut Execution<'_, X>,
        from: u64,
        video: &mut V,
        debug: &mut D,
    ) -> u64 {
        if !X::OBSERVED && !D::ENABLED {
            return self.run_play_loop(run, from, video, debug);
        }
        let mut cursor = from;
        while cursor < run.stop_at {
            let horizon = if D::ENABLED {
                debug.ceiling(run.stop_at)
            } else {
                run.stop_at
            };
            let next_other = self.next_non_dot_tick(cursor, horizon);
            let next_dot = self.next_dot_tick();
            if next_dot < next_other && self.skip_blank_dot_run(run, next_other, video) {
                cursor = self.bus.board.dot_epoch.saturating_add(1).max(cursor);
                continue;
            }
            let next = next_other.min(next_dot);
            if next >= horizon {
                // Sync partial B-clock timer and DSPP counts strictly before the horizon.
                self.advance_clio_timers_to(horizon, false);
                self.catch_up_dspp_before(horizon, debug);
                return horizon;
            }
            let at = next.max(cursor);
            self.service_scheduled_edge(run, at, video, debug, true);
            cursor = at.saturating_add(1);
            if D::ENABLED && cursor >= debug.ceiling(run.stop_at) {
                return cursor;
            }
        }
        run.stop_at
    }

    // A Play window ends at the next device deadline or at an earlier bus
    // strobe that can touch MMIO. Ordinary ARM phases and DSPP issue between
    // these edges cannot observe the pending raster or its captured SAM.
    fn run_play_loop<X: Exec, V: VideoOut, D: super::debug::Tap>(
        &mut self,
        run: &mut Execution<'_, X>,
        from: u64,
        video: &mut V,
        debug: &mut D,
    ) -> u64 {
        let horizon = run.stop_at;
        let mut cursor = from;
        let mut codes = [PixelCode::rgb888(top_bus::av::SourceId::TdoClio, None); 944];
        while cursor < horizon {
            if !self.can_defer_raster() || self.cut_follows_blank_dot(horizon) {
                let other = self.next_non_dot_tick(cursor, horizon);
                let dot = self.next_dot_tick();
                if dot < other && self.skip_blank_dot_run(run, other, video) {
                    cursor = self.bus.board.dot_epoch.saturating_add(1).max(cursor);
                    if cursor >= horizon {
                        return horizon;
                    }
                    continue;
                }
                let at = dot.min(other).max(cursor);
                if at >= horizon {
                    break;
                }
                self.service_scheduled_edge(run, at, video, debug, true);
                cursor = at.saturating_add(1);
                continue;
            }

            let clio = &self.bus.clio;
            let raster =
                self.bus.board.dot_epoch.saturating_add(
                    u64::from(clio.line_dots() - clio.hcnt()) * self.bus.dot_period,
                );
            let batch_arm = !self.bus.board.arm_swap_locked
                && !self.bus.board.reset_pending_arm
                && !self.bus.board.arm_reset_held
                && !self.bus.board.overlay_active
                && self.bus.board.arm_retry_at.is_none()
                && self.arm.now() >= cursor
                && self.bus.madam.state().active_dma_effect().is_none();
            let end =
                self.next_device_tick(cursor, raster.min(horizon), clio.timers_enabled(), false);
            let at = if batch_arm {
                self.run_play_window(run, debug, end)
            } else {
                let end = end.min(self.next_arm_tick().unwrap_or(end).max(cursor));
                self.run_dspp_window(end).unwrap_or(end)
            };
            if at >= horizon {
                break;
            }

            let at = at.max(cursor);
            let sync_raster = at == raster
                || self.bus.board.pending_soft_reset && self.bus.board.soft_reset_at <= at
                || self.bus.pbus.next_edge() == Some(at)
                || self.bus.madam.state().pbus_effect() == Some(at)
                || self.next_arm_tick().is_some_and(|edge| edge <= at);
            if sync_raster {
                self.flush_scanline_before(at, video, &mut codes);
            }
            self.service_scheduled_edge(run, at, video, debug, sync_raster);
            cursor = at.saturating_add(1);
        }
        if self.can_defer_raster() {
            self.flush_scanline_before(horizon, video, &mut codes);
        }
        self.advance_clio_timers_to(horizon, false);
        self.catch_up_dspp_before(horizon, debug);
        horizon
    }

    fn can_defer_raster(&self) -> bool {
        let board = &self.bus.board;
        let xbus = self.bus.xbus.state();
        // XBUS descriptor preparation can happen on a dot even when the
        // optical FIFO cannot supply a beat. Keep its original wakeups.
        self.bus.clio.dot_emitted()
            && self.bus.clio.vint_sampled()
            && !(xbus.dma_armed && xbus.dma_active)
            && !self.bus.pbus.armed_guns()
            && self.bus.clio.badbits() & top_clio::AUDIO_DMA_MASK == self.bus.dspp.fifo_errors()
            && board.fiq_line == self.bus.clio.fiq_asserted()
            && (self.bus.clio.int0_pending_effective() & 4 != 0)
                == self.bus.xbus.exint_asserted(&self.bus.drive)
    }

    // A cut one tick after a skipped blank dot exits the reference loop
    // directly, before its usual partial timer/DSPP synchronization.
    fn cut_follows_blank_dot(&self, cut: u64) -> bool {
        let clio = &self.bus.clio;
        let delta = cut
            .saturating_sub(1)
            .saturating_sub(self.bus.board.dot_epoch);
        let period = self.bus.dot_period;
        if delta == 0
            || delta >= u64::from(clio.line_dots() - clio.hcnt()) * period
            || delta % period != 0
        {
            return false;
        }
        let h = u64::from(clio.hcnt()) + delta / period;
        let active = u64::from(clio.vdlp_h_start());
        h < active || h >= active + u64::from(clio.vdlp_active_dots())
    }

    fn flush_scanline_before<V: VideoOut>(
        &mut self,
        cut: u64,
        video: &mut V,
        codes: &mut [PixelCode; 944],
    ) {
        let first = self.bus.board.dot_epoch.saturating_add(self.bus.dot_period);
        if first >= cut {
            return;
        }
        let period = self.bus.dot_period;
        let count = 1 + (cut - 1 - first) / period;
        let remaining = self.bus.clio.line_dots() - 1 - self.bus.clio.hcnt();
        let count = u16::try_from(count.min(u64::from(remaining))).unwrap_or(remaining);
        if count == 0 {
            return;
        }
        if V::EMIT {
            let sam = self.bus.sam.bytes();
            let width = self.bus.madam.peek_vdl_state().row_pixels.max(1);
            let pixels = &mut codes[..usize::from(count)];
            self.bus
                .clio
                .render_scanline_dots(pixels, |col, previous, tap| {
                    let row = if previous {
                        SAM_VDL_PREV_OFFSET
                    } else {
                        SAM_VDL_CURR_OFFSET
                    };
                    let column = match tap {
                        0 => col.saturating_sub(1),
                        2 => (col + 1).min(width - 1),
                        _ => col,
                    };
                    read_sam_row_pixel(sam, row, column)
                });
            video.span(
                Span {
                    raster: self.bus.clio.vcnt(),
                    start: first,
                    period,
                },
                pixels,
            );
        } else {
            self.bus.clio.discard_scanline_dots(count);
        }
        self.bus.board.dot_epoch = first + u64::from(count - 1) * period;
    }

    fn run_play_window<X: Exec, D: super::debug::Tap>(
        &mut self,
        run: &mut Execution<'_, X>,
        debug: &mut D,
        end: u64,
    ) -> u64 {
        let inputs = self.arm_inputs();
        let dspp_start = self.bus.audio.dspp_next_tick;
        let mut issued = false;
        let mut at = end;
        let mut arm_at = self.arm.now();
        loop {
            // The DSPP issue phase precedes a tied CPU phase. The next
            // device deadline itself is reserved for the full edge path.
            let limit = arm_at.saturating_add(1).min(end);
            if let Some(event_at) = self.advance_play_dspp(limit, &mut issued) {
                at = event_at;
                break;
            }
            if arm_at >= end {
                break;
            }
            let deferred = self.arm_phase::<X, D, true>(run, arm_at, debug, &inputs);
            let next_arm = self.arm.now();
            if deferred || next_arm <= arm_at {
                at = arm_at;
                break;
            }
            arm_at = next_arm;
        }
        self.sync_dspp_window(dspp_start, issued);
        at
    }

    fn run_dspp_window(&mut self, limit: u64) -> Option<u64> {
        let start = self.bus.audio.dspp_next_tick;
        let mut issued = false;
        let event = self.advance_play_dspp(limit, &mut issued);
        self.sync_dspp_window(start, issued);
        event
    }

    fn sync_dspp_window(&mut self, start: u64, issued: bool) {
        if issued {
            self.bus.sync_dspp_to_clio();
        } else if self.bus.audio.dspp_next_tick != start {
            self.bus.clio.sync_dspp_noise(self.bus.dspp.noise());
        }
    }

    fn advance_play_dspp(&mut self, limit: u64, issued: &mut bool) -> Option<u64> {
        let start = self.bus.audio.dspp_next_tick;
        if start >= limit {
            return None;
        }
        let period = self.bus.dspp_period;
        let ticks = 1 + (limit - 1 - start) / period;
        let result = self.bus.dspp.run_ticks(ticks);
        *issued |= result.issued;
        self.bus.audio.dspp_next_tick = start.saturating_add(result.ticks.saturating_mul(period));
        result.event.map(|events| {
            self.apply_dspp_events(events);
            start + (result.ticks - 1) * period
        })
    }

    fn service_scheduled_edge<X: Exec, V: VideoOut, D: super::debug::Tap>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        video: &mut V,
        debug: &mut D,
        sync_raster: bool,
    ) {
        let mut debug_signals =
            (X::OBSERVED && X::Obs::TDO_SYSTEM).then(|| DebugSignals::read(&self.bus));

        // Step 1: close preceding held audio coverage through `at`, then apply
        // deferred soft reset and scheduled host tray/media changes due at `at`
        // before autonomous device work (ADR-0026 step 1).
        if self.bus.audio.next_output_tick(self.bus.output_pair) == at {
            let frame = self.bus.audio.emit_sample(at);
            self.bus.pcm.record(frame);
        }
        if self.bus.board.pending_soft_reset && self.bus.board.soft_reset_at <= at {
            self.catch_up_dspp_before(at, debug);
            self.apply_reset_at(at, false);
        }
        self.service_tray(at);
        if X::OBSERVED && X::Obs::TDO_SYSTEM {
            DebugSignals::emit_changes(&mut debug_signals, &self.bus, run, at);
        }

        // Step 2: advance CLIO timers, VINT comparators, PCSC -> MADAM HCNT = 1,
        // VDL/SAM capture (before tied SPORT/RAM stores), dot scanout, and watchdog expiry.
        self.advance_clio_timers_to(at, true);
        if X::OBSERVED && X::Obs::TDO_SYSTEM {
            DebugSignals::emit_changes(&mut debug_signals, &self.bus, run, at);
        }
        if sync_raster && self.next_dot_tick() <= at {
            self.step_video_dot(run, at, video, debug);
        }
        if X::OBSERVED && X::Obs::TDO_SYSTEM {
            DebugSignals::emit_changes(&mut debug_signals, &self.bus, run, at);
        }

        // Sample the settled raster before a PBUS Load at this edge.
        if self.bus.board.dot_epoch == at {
            self.bus
                .pbus
                .capture_beam(&self.bus.clio, self.bus.timebase);
        }

        // Step 3: publish due drive status/sectors/audio for surviving generation,
        // then advance DSPP X25M ticks and AUDWS frame/DAC edges before MADAM DMA.
        self.service_drive(run, at);
        if X::OBSERVED && X::Obs::TDO_SYSTEM {
            DebugSignals::emit_changes(&mut debug_signals, &self.bus, run, at);
        }
        self.advance_dspp_and_audws(at, debug);
        if X::OBSERVED && X::Obs::TDO_SYSTEM {
            DebugSignals::emit_changes(&mut debug_signals, &self.bus, run, at);
        }

        // Step 4: advance MADAM matrix engine edges, commit granted MADAM DMA
        // (PBUS ch 8, CLIO audio, and CEL engine), arbitrate free RAM slots,
        // and step XBUS DMA beats ahead of ARM60.
        let _ = self.bus.madam.advance_matrix(at);
        self.service_dma(run, at, debug);
        self.step_xbus_dma(run, at, XBUS_DMA_MASTER_ID);
        if X::OBSERVED && X::Obs::TDO_SYSTEM {
            DebugSignals::emit_changes(&mut debug_signals, &self.bus, run, at);
        }

        // Step 5: run ARM60 phases due at `at` (granted strobe, in-cycle sample,
        // internal step, reset transition, or fresh cycle grant) using pre-`at` `nFIQ` history.
        self.run_arm_edge(run, at, debug);
        if X::OBSERVED && X::Obs::TDO_SYSTEM {
            DebugSignals::emit_changes(&mut debug_signals, &self.bus, run, at);
        }

        // Step 6: recompute `nFIQ` from settled state; visible on next legal edge.
        let was_fiq = X::OBSERVED && X::Obs::TDO_SYSTEM && self.bus.board.fiq_line;
        self.settle_fiq(at);
        if X::OBSERVED && X::Obs::TDO_SYSTEM {
            DebugSignals::emit_changes(&mut debug_signals, &self.bus, run, at);
        }
        if X::OBSERVED && X::Obs::TDO_SYSTEM && was_fiq != self.bus.board.fiq_line {
            run.tdo_system(
                raster_stamp(&self.bus.clio, at),
                TdoSystemEvent::Fiq {
                    asserted: self.bus.board.fiq_line,
                    visible_at: self.bus.board.fiq_since,
                },
            );
        }

        if X::OBSERVED {
            run.verify_cut(at);
        }
    }

    pub(super) fn debug_edge_due(&self, edge: u64) -> bool {
        self.next_dot_tick() <= edge || self.next_non_dot_tick(edge, edge.saturating_add(1)) <= edge
    }

    fn run_arm_edge<X: Exec, D: super::debug::Tap>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        debug: &mut D,
    ) {
        if self.next_arm_tick().is_some_and(|edge| edge <= at) {
            let inputs = self.arm_inputs();
            let _ = self.arm_phase::<X, D, false>(run, at, debug, &inputs);
        }
    }

    fn arm_phase<X: Exec, D: super::debug::Tap, const MEMORY_ONLY: bool>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        debug: &mut D,
        inputs: &Arm60Inputs,
    ) -> bool {
        if D::ENABLED {
            debug.arm_context(self.arm.state());
        }
        let horizon = at.saturating_add(1);
        let mut port = TdoArmBus::<X, D, MEMORY_ONLY> {
            bus: &mut self.bus,
            run,
            now: at,
            horizon,
            debug,
            deferred: false,
        };
        let limit = Limit {
            until: horizon,
            steps: 64,
        };
        let _ = self.arm.run(&mut port, inputs, limit);
        port.deferred || port.bus.board.arm_retry_at.is_some()
    }

    fn step_xbus_dma<X: Exec>(&mut self, run: &mut Execution<'_, X>, at: u64, master: MasterId) {
        if let Some(beat) = self.bus.step_xbus_dma(at) {
            run.count(|c| c.masters[usize::from(master)].cycles += 1);
            if X::OBSERVED && X::Obs::TDO_SYSTEM {
                debug_transfer(
                    run,
                    raster_stamp(&self.bus.clio, at),
                    TdoTransferSource::Xbus,
                    beat.kind,
                    beat.addr,
                    beat.word,
                );
            }
            if X::OBSERVED {
                run.event(
                    master,
                    &Event::Cycle {
                        seq: beat.seq,
                        target: beat.target as u16,
                        kind: beat.kind,
                        addr: beat.addr,
                        data: beat.word,
                        status: beat.status,
                        request: beat.grant,
                        grant: beat.grant,
                        effect: at,
                        end: beat.end,
                    },
                );
                run.probe(&ProbeEvent::After {
                    master,
                    addr: beat.addr,
                    size: Size::Long,
                    pc: None,
                    data: beat.word,
                    kind: beat.kind,
                    at,
                });
            }
        }
    }
}

fn vdlp_dot(sam: &[u8], width: u16, col: u16) -> VdlpDot {
    let columns = [col.saturating_sub(1), col, (col + 1).min(width - 1)];
    VdlpDot {
        current: columns.map(|x| read_sam_row_pixel(sam, SAM_VDL_CURR_OFFSET, x)),
        previous: columns.map(|x| read_sam_row_pixel(sam, SAM_VDL_PREV_OFFSET, x)),
        overlay: None,
    }
}

struct TdoArmBus<'a, 'b, X: Exec, D, const MEMORY_ONLY: bool> {
    bus: &'a mut TdoBus,
    run: &'a mut Execution<'b, X>,
    debug: &'a mut D,
    now: u64,
    horizon: u64,
    deferred: bool,
}

impl<X: Exec, D: super::debug::Tap, const MEMORY_ONLY: bool> TdoArmBus<'_, '_, X, D, MEMORY_ONLY> {
    fn defer_cycle(&mut self, kind: CycleKind, size: Size, addr: u32) -> bool {
        if !MEMORY_ONLY {
            return false;
        }
        let ram = addr < 0x0030_0000 && self.bus.ram_target(addr).is_some();
        let rom = matches!(addr, 0x0300_0000..=0x030f_ffff | 0x0600_0000..=0x060f_ffff);
        self.deferred = addr & 3 != 0
            || size != Size::Long
            || matches!(kind, CycleKind::RmwRead | CycleKind::RmwWrite)
            || !(ram || rom && !kind.is_write());
        self.deferred
    }
}

impl<X: Exec, D: super::debug::Tap, const MEMORY_ONLY: bool> Bus
    for TdoArmBus<'_, '_, X, D, MEMORY_ONLY>
{
    const OBSERVED: bool = X::OBSERVED || D::ENABLED;
    const ACCESS_PROBES: bool = X::OBSERVED;
    const ARM60_ROTATION: bool = D::FAULTS;

    fn cycle(&mut self, req: &CycleReq) -> Access {
        if self.defer_cycle(req.kind, req.size, req.addr) {
            return Access::Posted;
        }
        let board = &self.bus.board;
        if board.in_flight_active && board.in_flight_seq == req.seq {
            return Access::Granted(Timing {
                grant: board.in_flight_grant,
                sample: SampleAt::At(board.in_flight_effect),
                effect: Some(board.in_flight_effect),
                end: Some(board.in_flight_end),
            });
        }
        if let Some(effect) = board
            .shared_bus(self.bus.madam.state().active_dma_effect())
            .cpu_retry()
        {
            self.bus.board.arm_retry_at = Some(effect);
            return Access::Posted;
        }
        self.bus.board.arm_retry_at = None;
        if req.kind == CycleKind::RmwRead {
            self.bus.board.arm_swap_locked = true;
        }
        let meta = req.arm_meta().unwrap_or(ArmMeta {
            cycle: ArmCycleKind::NonSequential,
            privileged: true,
        });
        let sequential = meta.cycle == ArmCycleKind::Sequential;
        let after_internal = self.bus.board.last_cycle_internal;
        let is_write = req.kind.is_write();
        let region = self.bus.classify_region(req.addr, is_write);
        let b_ticks = self
            .bus
            .madam
            .cpu_cycle_b_ticks(region, sequential, after_internal);
        let duration = u64::from(b_ticks).saturating_mul(self.bus.bus_period);
        let grant = self.now;
        let end = grant.saturating_add(duration);
        let effect = end.saturating_sub(self.bus.bus_period).max(grant);

        self.bus.board.last_cycle_internal = false;
        self.bus.board.in_flight_active = true;
        self.bus.board.in_flight_seq = req.seq;
        self.bus.board.in_flight_kind = req.kind as u8;
        self.bus.board.in_flight_size = req.size as u8;
        self.bus.board.in_flight_addr = req.addr;
        self.bus.board.in_flight_data = req.data;
        self.bus.board.in_flight_fc = req.fc;
        self.bus.board.in_flight_grant = grant;
        self.bus.board.in_flight_effect = effect;
        self.bus.board.in_flight_end = end;

        self.run
            .count(|c| c.masters[usize::from(ARM_MASTER_ID)].cycles += 1);

        Access::Granted(Timing {
            grant,
            sample: SampleAt::At(effect),
            effect: Some(effect),
            end: Some(end),
        })
    }

    fn finish(&mut self, _master: MasterId, seq: u32) -> Finish {
        let b = self.bus.board;
        if !b.in_flight_active || b.in_flight_seq != seq || self.now < b.in_flight_effect {
            return Finish::Pending;
        }
        let kind = decode_cycle_kind(b.in_flight_kind);
        let size = decode_size(b.in_flight_size);
        if self.defer_cycle(kind, size, b.in_flight_addr) {
            return Finish::Pending;
        }
        let privileged = ArmMeta::from_fc(b.in_flight_fc).is_none_or(|meta| meta.privileged);
        let target = if X::OBSERVED || D::FAULTS {
            self.bus.classify_target(b.in_flight_addr, kind.is_write())
        } else {
            TdoTarget::Unclaimed
        };
        let mei = if X::OBSERVED && X::Obs::TDO_SYSTEM {
            debug_mei_command(self.bus, kind, b.in_flight_addr, b.in_flight_data)
        } else {
            None
        };
        let transfer = CpuTransfer {
            kind,
            size,
            addr: b.in_flight_addr,
            data: b.in_flight_data,
            privileged,
            effect_tick: b.in_flight_effect,
            cycle_end: b.in_flight_end,
        };
        let active_pbus_write = D::FAULTS && faults::pbus_active_write(self.bus, transfer);
        let (data, status, sport) = self.bus.apply_cpu_transfer(transfer);
        if D::FAULTS
            && let Some(diagnostic) =
                faults::bus_fault(transfer, target, status, sport, active_pbus_write, data)
        {
            self.debug.guest_fault(diagnostic);
        }
        self.bus.board.in_flight_active = false;
        if kind == CycleKind::RmwWrite
            || (kind == CycleKind::RmwRead && status == CycleStatus::BusError)
        {
            self.bus.board.arm_swap_locked = false;
        }

        if D::ENABLED {
            let value = if kind.is_write() {
                b.in_flight_data
            } else {
                data
            };
            self.debug.arm_transfer(
                kind,
                size,
                b.in_flight_addr,
                value,
                b.in_flight_effect,
                status,
            );
        }

        if X::OBSERVED && X::Obs::TDO_SYSTEM {
            if let Some(packet) = mei.filter(|_| status == CycleStatus::Ok) {
                self.run.tdo_system(
                    raster_stamp(&self.bus.clio, b.in_flight_effect),
                    TdoSystemEvent::MeiCommand(packet),
                );
            }
        }

        if X::OBSERVED {
            let observed_data = if kind.is_write() {
                b.in_flight_data
            } else {
                data
            };
            self.run.event(
                ARM_MASTER_ID,
                &Event::Cycle {
                    seq,
                    target: target as u16,
                    kind,
                    addr: b.in_flight_addr,
                    data: observed_data,
                    status,
                    request: b.in_flight_grant,
                    grant: b.in_flight_grant,
                    effect: b.in_flight_effect,
                    end: b.in_flight_end,
                },
            );
            if let Some(sport_outcome) = sport {
                emit_sport_cycle_obs(self.run, sport_outcome, seq, &b, self.bus);
                emit_sport_probe_obs(self.run, sport_outcome, b.in_flight_effect, self.bus);
            }
        }

        Finish::Done(Cycle {
            grant: b.in_flight_grant,
            sample: SampleAt::At(b.in_flight_effect),
            effect: b.in_flight_effect,
            end: b.in_flight_end,
            data,
            status,
        })
    }

    fn charge(&mut self, clocks: u16) -> u32 {
        self.bus.board.last_cycle_internal = true;
        let ticks = u64::from(clocks).saturating_mul(self.bus.arm_period);
        u32::try_from(ticks).unwrap_or(u32::MAX)
    }

    fn until(&self) -> u64 {
        self.horizon
    }

    fn granted(&self, _master: MasterId, seq: u32) -> bool {
        self.bus.board.in_flight_active && self.bus.board.in_flight_seq == seq
    }

    fn abandon(&mut self, _master: MasterId, at: u64) -> u64 {
        self.bus.board.in_flight_active = false;
        self.bus.board.last_cycle_internal = false;
        self.bus.board.arm_swap_locked = false;
        self.bus.board.arm_retry_at = None;
        self.bus.board.reset_pending_arm = false;
        self.bus.board.arm_reset_held = true;
        at
    }

    fn dismiss(&mut self, _master: MasterId, _at: u64) {
        self.bus.board.reset_pending_arm = false;
    }

    fn exit_reset(&mut self, _master: MasterId, _at: u64) {
        self.bus.board.arm_reset_held = false;
    }

    fn wants_arm_swi(&self) -> bool {
        D::ENABLED && self.debug.wants_swi()
    }

    fn arm_swi(&mut self, commit: u64, pc: u32, opcode: u32, args: [u32; 4], r12: u32) {
        if D::ENABLED {
            self.debug.swi(
                super::debug::SwiEvent {
                    stamp: raster_stamp(&self.bus.clio, commit),
                    pc,
                    opcode,
                    args,
                    r12,
                },
                super::debug::ArmMemory::new(self.bus),
            );
        }
    }

    fn boundary(&mut self, master: MasterId, at: u64, handler: Option<u32>, commit: u64) {
        if D::ENABLED {
            self.debug.arm_boundary(at, handler, commit);
        }
        if X::OBSERVED {
            let event = match handler {
                Some(pc) => ProbeEvent::HandlerEntry { master, pc, at },
                None => ProbeEvent::InsnEnd { master, at },
            };
            self.run.probe_committed(&event, Some(commit));
        }
    }

    fn probe(&mut self, event: &ProbeEvent) {
        if D::ENABLED {
            self.debug.arm_probe(*event);
        }
        if X::OBSERVED {
            self.run.probe(event);
        }
    }

    fn arm60_rotation(&mut self, at: u64, pc: u32, address: u32, value: u32) {
        if D::FAULTS {
            self.debug.guest_fault(GuestDiagnostic {
                kind: GuestDiagnosticKind::TdoUnalignedWord,
                cpu: GuestCpu::Arm60,
                access: GuestAccess::Read,
                address,
                at,
                cause: None,
                detail: GuestDetail::TdoArm {
                    pc: Some(pc),
                    value,
                },
            });
        }
    }

    fn completed_probe(&mut self, event: ProbeEvent, _status: CycleStatus) {
        if X::OBSERVED {
            self.run.probe(&event);
        }
    }
}

const fn decode_cycle_kind(raw: u8) -> CycleKind {
    match raw {
        1 => CycleKind::Write,
        2 => CycleKind::Fetch,
        6 => CycleKind::RmwRead,
        7 => CycleKind::RmwWrite,
        _ => CycleKind::Read,
    }
}

const fn decode_size(raw: u8) -> Size {
    match raw {
        1 => Size::Byte,
        _ => Size::Long,
    }
}

impl Composition for Tdo {
    type Machine = TdoMachine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Tdo;

    fn table(kind: TableKind) -> &'static ResourceTable {
        match kind {
            TableKind::Fast | TableKind::Exact => &TABLE,
            TableKind::Audit => &AUDIT_TABLE,
        }
    }

    fn reference_bounds(machine: &TdoMachine, from: Time, target: Time) -> Option<(u64, u64)> {
        machine.bus.timebase.reference_bounds(from, target)
    }

    fn scalar_seed(machine: &TdoMachine) -> TdoScalars {
        machine.scalars()
    }

    fn run<X: Exec>(machine: &mut TdoMachine, run: &mut Execution<'_, X>, from: u64) {
        machine.run_loop(run, from, &mut NoVideo, &mut ());
    }
}

fn read_be_u32(bytes: &[u8], offset: usize) -> u32 {
    let chunk: [u8; 4] = bytes[offset..offset + 4]
        .try_into()
        .expect("aligned 4-byte slice within VRAM or SAM");
    u32::from_be_bytes(chunk)
}

/// Emits the VDL entry fetch observation (`seq: 0` per scanline).
fn emit_vdl_entry_obs<X: Exec>(
    run: &mut Execution<'_, X>,
    rec: VdlFetchRecord,
    words: &[u32],
    at: u64,
) {
    if X::OBSERVED {
        run.event(
            MADAM_VDL_MASTER_ID,
            &Event::Cycle {
                seq: 0,
                target: TdoTarget::Vram as u16,
                kind: CycleKind::Read,
                addr: rec.addr,
                data: words[0],
                status: CycleStatus::Ok,
                request: at,
                grant: at,
                effect: at,
                end: at,
            },
        );
        for (idx, &word) in words.iter().enumerate() {
            let phys = rec.addr.wrapping_add(u32::try_from(idx * 4).unwrap_or(0));
            run.probe(&ProbeEvent::Before {
                master: MADAM_VDL_MASTER_ID,
                addr: phys,
                kind: CycleKind::Read,
                at,
            });
            run.probe(&ProbeEvent::After {
                master: MADAM_VDL_MASTER_ID,
                addr: phys,
                size: Size::Long,
                pc: None,
                data: word,
                kind: CycleKind::Read,
                at,
            });
        }
    }
}

/// Emits the VDL row capture observation (`seq: 1` per scanline; probes cover the current row only).
fn emit_vdl_row_obs<X: Exec>(
    run: &mut Execution<'_, X>,
    cap: VdlRowCapture,
    sam_bytes: &[u8],
    at: u64,
) {
    if X::OBSERVED {
        let first_px = u32::from(read_sam_row_pixel(sam_bytes, SAM_VDL_CURR_OFFSET, 0));
        run.event(
            MADAM_VDL_MASTER_ID,
            &Event::Cycle {
                seq: 1,
                target: TdoTarget::Vram as u16,
                kind: CycleKind::Read,
                addr: cap.curr_addr,
                data: first_px,
                status: CycleStatus::Ok,
                request: at,
                grant: at,
                effect: at,
                end: at,
            },
        );
        for col in 0..cap.pixels {
            let phys = cap.curr_addr.wrapping_add(u32::from(col) * 4);
            let px = u32::from(read_sam_row_pixel(sam_bytes, SAM_VDL_CURR_OFFSET, col));
            run.probe(&ProbeEvent::Before {
                master: MADAM_VDL_MASTER_ID,
                addr: phys,
                kind: CycleKind::Read,
                at,
            });
            run.probe(&ProbeEvent::After {
                master: MADAM_VDL_MASTER_ID,
                addr: phys,
                size: Size::Word,
                pc: None,
                data: px,
                kind: CycleKind::Read,
                at,
            });
        }
    }
}

fn emit_cel_fetch_obs<X: Exec>(
    run: &mut Execution<'_, X>,
    rec: CelFetchRecord,
    words: &[CelFetchWord],
    at: u64,
    bus: &TdoBus,
) {
    if X::OBSERVED {
        let target = bus
            .ram_target(rec.ccb_addr)
            .map_or(TdoTarget::Unclaimed, |(target, _)| target);
        run.apply(
            Resource::Board as u16,
            &Apply {
                source: SourceId::Master(MADAM_CEL_MASTER_ID),
                class: Class::Start,
                at: Time::tdo(at),
                order: 4,
                addr: rec.ccb_addr,
                written: rec.flags,
                sampled: rec.next_ccb,
                status: CycleStatus::Ok,
            },
        );
        run.event(
            MADAM_CEL_MASTER_ID,
            &Event::Cycle {
                seq: rec.seq,
                target: target as u16,
                kind: CycleKind::Read,
                addr: rec.ccb_addr,
                data: rec.flags,
                status: CycleStatus::Ok,
                request: rec.grant,
                grant: rec.grant,
                effect: at,
                end: at,
            },
        );
        for &word in words {
            run.probe(&ProbeEvent::Before {
                master: MADAM_CEL_MASTER_ID,
                addr: word.addr,
                kind: CycleKind::Read,
                at,
            });
            run.probe(&ProbeEvent::After {
                master: MADAM_CEL_MASTER_ID,
                addr: word.addr,
                size: Size::Long,
                pc: None,
                data: word.data,
                kind: CycleKind::Read,
                at,
            });
        }
    }
}

fn emit_cel_fb_read_obs<X: Exec>(run: &mut Execution<'_, X>, rd: CelFbRead, at: u64, bus: &TdoBus) {
    if X::OBSERVED {
        let target = bus
            .ram_target(rd.addr)
            .map_or(TdoTarget::Unclaimed, |(target, _)| target);
        run.event(
            MADAM_CEL_MASTER_ID,
            &Event::Cycle {
                seq: rd.seq,
                target: target as u16,
                kind: CycleKind::Read,
                addr: rd.addr,
                data: u32::from(rd.pixel),
                status: CycleStatus::Ok,
                request: rd.grant,
                grant: rd.grant,
                effect: at,
                end: at,
            },
        );
        run.apply(
            Resource::Board as u16,
            &Apply {
                source: SourceId::Master(MADAM_CEL_MASTER_ID),
                class: Class::Sample,
                at: Time::tdo(at),
                order: 4,
                addr: rd.addr,
                written: 0,
                sampled: u32::from(rd.pixel),
                status: CycleStatus::Ok,
            },
        );
        run.probe(&ProbeEvent::Before {
            master: MADAM_CEL_MASTER_ID,
            addr: rd.addr,
            kind: CycleKind::Read,
            at,
        });
        run.probe(&ProbeEvent::After {
            master: MADAM_CEL_MASTER_ID,
            addr: rd.addr,
            size: Size::Word,
            pc: None,
            data: u32::from(rd.pixel),
            kind: CycleKind::Read,
            at,
        });
    }
}

fn emit_cel_pixel_obs<X: Exec>(
    run: &mut Execution<'_, X>,
    px: CelPixelCommit,
    at: u64,
    bus: &TdoBus,
) {
    if X::OBSERVED {
        let target = bus
            .ram_target(px.addr)
            .map_or(TdoTarget::Unclaimed, |(target, _)| target);
        run.event(
            MADAM_CEL_MASTER_ID,
            &Event::Cycle {
                seq: px.seq,
                target: target as u16,
                kind: CycleKind::Write,
                addr: px.addr,
                data: u32::from(px.pixel),
                status: CycleStatus::Ok,
                request: px.grant,
                grant: px.grant,
                effect: at,
                end: at,
            },
        );
        run.apply(
            Resource::Board as u16,
            &Apply {
                source: SourceId::Master(MADAM_CEL_MASTER_ID),
                class: Class::Change,
                at: Time::tdo(at),
                order: 4,
                addr: px.addr,
                written: u32::from(px.pixel),
                sampled: 0,
                status: CycleStatus::Ok,
            },
        );
        run.probe(&ProbeEvent::Before {
            master: MADAM_CEL_MASTER_ID,
            addr: px.addr,
            kind: CycleKind::Write,
            at,
        });
        run.probe(&ProbeEvent::After {
            master: MADAM_CEL_MASTER_ID,
            addr: px.addr,
            size: Size::Word,
            pc: None,
            data: u32::from(px.pixel),
            kind: CycleKind::Write,
            at,
        });
    }
}

fn emit_cel_end_obs<X: Exec>(run: &mut Execution<'_, X>, end: CelEndRecord, at: u64) {
    if X::OBSERVED {
        run.apply(
            Resource::Board as u16,
            &Apply {
                source: SourceId::Master(MADAM_CEL_MASTER_ID),
                class: Class::Sample,
                at: Time::tdo(at),
                order: 4,
                addr: end.ccb_addr,
                written: end.status,
                sampled: end.next_ccb,
                status: CycleStatus::Ok,
            },
        );
    }
}

fn emit_sport_cycle_obs<X: Exec>(
    run: &mut Execution<'_, X>,
    sport: SportOutcome,
    seq: u32,
    b: &super::bus::TdoBoardState,
    bus: &TdoBus,
) {
    if X::OBSERVED {
        let (kind, vram_offset, first_word) = match sport {
            SportOutcome::LoadedSam { vram_offset } => (
                CycleKind::Read,
                vram_offset,
                read_be_u32(bus.sam.bytes(), SAM_SPORT_OFFSET),
            ),
            SportOutcome::WroteVram { vram_offset } => (
                CycleKind::Write,
                vram_offset,
                read_be_u32(bus.vram.bytes(), vram_offset),
            ),
            SportOutcome::Done | SportOutcome::AbortedSerialClocks | SportOutcome::PrivRange => {
                return;
            }
        };
        let phys_base = bus
            .madam
            .ram_layout()
            .vram_base()
            .wrapping_add(u32::try_from(vram_offset).unwrap_or(0));
        if X::Obs::TDO_SYSTEM {
            debug_transfer(
                run,
                raster_stamp(&bus.clio, b.in_flight_effect),
                TdoTransferSource::Sport,
                kind,
                phys_base,
                first_word,
            );
        }
        run.event(
            MADAM_SPORT_MASTER_ID,
            &Event::Cycle {
                seq,
                target: TdoTarget::Vram as u16,
                kind,
                addr: phys_base,
                data: first_word,
                status: CycleStatus::Ok,
                request: b.in_flight_grant,
                grant: b.in_flight_grant,
                effect: b.in_flight_effect,
                end: b.in_flight_end,
            },
        );
    }
}

fn emit_sport_probe_obs<X: Exec>(
    run: &mut Execution<'_, X>,
    sport: SportOutcome,
    at: u64,
    bus: &TdoBus,
) {
    if X::OBSERVED {
        let (kind, vram_offset, bytes, base_off) = match sport {
            SportOutcome::LoadedSam { vram_offset } => (
                CycleKind::Read,
                vram_offset,
                bus.sam.bytes(),
                SAM_SPORT_OFFSET,
            ),
            SportOutcome::WroteVram { vram_offset } => {
                (CycleKind::Write, vram_offset, bus.vram.bytes(), vram_offset)
            }
            SportOutcome::Done | SportOutcome::AbortedSerialClocks | SportOutcome::PrivRange => {
                return;
            }
        };
        let phys_base = bus
            .madam
            .ram_layout()
            .vram_base()
            .wrapping_add(u32::try_from(vram_offset).unwrap_or(0));
        for word_idx in 0..SAM_PAGE_WORDS {
            let off = word_idx * 4;
            let phys = phys_base.wrapping_add(u32::try_from(off).unwrap_or(0));
            let word = read_be_u32(bytes, base_off + off);
            run.probe(&ProbeEvent::Before {
                master: MADAM_SPORT_MASTER_ID,
                addr: phys,
                kind,
                at,
            });
            run.probe(&ProbeEvent::After {
                master: MADAM_SPORT_MASTER_ID,
                addr: phys,
                size: Size::Long,
                pc: None,
                data: word,
                kind,
                at,
            });
        }
    }
}

impl System<Tdo> {
    /// Powers on a 3DO system with validated `firmware`, `config`, and an empty
    /// closed drive tray.
    ///
    /// # Errors
    /// Returns [`TdoBootError::State`] if the state container rejects the layout.
    pub fn tdo_power_on(
        config: TdoConfig,
        firmware: TdoFirmware,
        instance: NonZeroU64,
    ) -> Result<Self, TdoBootError> {
        Self::tdo_power_on_inner(config, firmware, None, instance)
    }

    /// Powers on a 3DO system with validated `firmware`, `config`, and a loaded
    /// optical disc in the closed MEI drive tray.
    ///
    /// # Errors
    /// Returns [`TdoBootError::State`] if the state container rejects the layout.
    pub fn tdo_power_on_with_disc(
        config: TdoConfig,
        firmware: TdoFirmware,
        disc: TdoDisc,
        instance: NonZeroU64,
    ) -> Result<Self, TdoBootError> {
        Self::tdo_power_on_inner(config, firmware, Some(disc), instance)
    }

    fn tdo_power_on_inner(
        config: TdoConfig,
        firmware: TdoFirmware,
        disc: Option<TdoDisc>,
        instance: NonZeroU64,
    ) -> Result<Self, TdoBootError> {
        config.validate(firmware.class())?;
        let parameters = TdoParameters::new(config, &firmware, disc.as_ref());
        let identity = MachineIdentity {
            fingerprint: parameters.fingerprint(),
            behaviour_epoch: BEHAVIOUR_EPOCH,
            tables: TABLE.fingerprint(),
            continuations: &[],
            host_event_capacity: 0,
        };
        let machine = TdoMachine {
            arm: Arm60::new(TdoMachine::arm_config()),
            bus: TdoBus::power_on(config, firmware, disc),
            parameters,
        };
        let mut synced = Synced::new(machine, instance, &identity).map_err(TdoBootError::State)?;
        synced.set_cut(Time::tdo(0));
        Ok(Self::new(synced))
    }

    /// Opens the MEI CD drive tray immediately, incrementing `media_generation`
    /// and fencing any in-flight XBUS DMA.
    pub fn tdo_open_tray(&mut self) {
        self.machine.sys.bus.drive.open_tray_now();
        self.machine.sys.bus.fence_xbus_dma();
        let exint = self
            .machine
            .sys
            .bus
            .xbus
            .exint_asserted(&self.machine.sys.bus.drive);
        self.machine.sys.bus.clio.set_exint(exint);
    }

    /// Closes the MEI CD drive tray immediately, mounting any staged disc or
    /// remaining empty if none is staged.
    pub fn tdo_close_tray(&mut self) {
        self.machine.sys.bus.drive.close_tray_now(false);
        self.machine.sys.bus.fence_xbus_dma();
        let exint = self
            .machine
            .sys
            .bus
            .xbus
            .exint_asserted(&self.machine.sys.bus.drive);
        self.machine.sys.bus.clio.set_exint(exint);
    }

    /// Closes the MEI CD drive tray empty, keeping disc presence and spindle clear.
    pub fn tdo_close_tray_empty(&mut self) {
        self.machine.sys.bus.drive.close_tray_now(true);
        self.machine.sys.bus.fence_xbus_dma();
        let exint = self
            .machine
            .sys
            .bus
            .xbus
            .exint_asserted(&self.machine.sys.bus.drive);
        self.machine.sys.bus.clio.set_exint(exint);
    }

    /// Schedules a host tray-open event to apply in ADR-0026 Step 1 at tick `at`.
    pub fn tdo_schedule_tray_open(&mut self, at: u64) {
        self.machine
            .sys
            .bus
            .drive
            .schedule_tray_op(TRAY_OP_OPEN, at);
    }

    /// Schedules a host tray-close event to apply in ADR-0026 Step 1 at tick `at`.
    pub fn tdo_schedule_tray_close(&mut self, at: u64) {
        self.machine
            .sys
            .bus
            .drive
            .schedule_tray_op(TRAY_OP_CLOSE, at);
    }

    /// Schedules a host empty tray-close event to apply in ADR-0026 Step 1 at tick `at`.
    pub fn tdo_schedule_tray_close_empty(&mut self, at: u64) {
        self.machine
            .sys
            .bus
            .drive
            .schedule_tray_op(TRAY_OP_CLOSE_EMPTY, at);
    }

    /// Returns the live ARM60 scalar state (registers, CPSR, SPSRs, pipeline).
    #[must_use]
    pub const fn tdo_registers(&self) -> &Arm60State {
        self.machine.sys.arm.state()
    }

    /// Side-effect-free big-endian aligned word peek across the 3DO address map.
    #[must_use]
    pub fn tdo_peek_word(&self, addr: u32) -> u32 {
        self.machine.sys.bus.peek_word(addr)
    }

    /// Side-effect-free byte peek across the 3DO address map.
    #[must_use]
    pub fn tdo_peek_byte(&self, addr: u32) -> u8 {
        self.machine.sys.bus.peek_byte(addr)
    }

    /// Returns whether the guest has reached first video setup (non-zero VDL
    /// head pointer at `MADAM 0x0580`, `MCTL` video DMA enabled, or non-zero
    /// `VINT0`/`VINT1` with video/CLUT DMA enabled).
    #[must_use]
    pub const fn tdo_video_setup_reached(&self) -> bool {
        self.machine.sys.bus.board.video_setup_reached
    }

    /// Returns `(configuration_fingerprint, behaviour_epoch, schema_digest)`.
    #[must_use]
    pub const fn tdo_state_identity(&self) -> ([u8; 16], u32, u64) {
        (
            self.machine.configuration_fingerprint(),
            self.machine.behaviour_epoch(),
            self.machine.schema_digest(),
        )
    }

    /// Returns the construction-bound 3DO configuration.
    #[must_use]
    pub const fn tdo_config(&self) -> TdoConfig {
        self.machine.sys.bus.config
    }

    /// Returns the resolved integer timebase grid.
    #[must_use]
    pub const fn tdo_timebase(&self) -> TdoTimebase {
        self.machine.sys.bus.timebase
    }

    /// Passive read-only view of MADAM.
    #[must_use]
    pub const fn tdo_madam(&self) -> &Madam {
        &self.machine.sys.bus.madam
    }

    /// Sets a controller slot's held `RetroPad` bits at the current cut.
    ///
    /// Slots are zero-indexed; slot zero starts with a neutral standard pad.
    /// Pass `None` to disconnect a pad. The new state is visible at the next
    /// PBUS `Load` edge. Returns false if the slot index is out of range.
    /// Host bits are B, Y, Select, Start, Up, Down, Left, Right, A, X, L, R
    /// from bit zero up. Y/B/A map to 3DO A/B/C, Select to Stop and Start
    /// to Play/Pause. Host X is unused.
    pub fn tdo_set_pad(&mut self, slot: u8, host: Option<u16>) -> bool {
        self.tdo_set_controller(slot, host.map(|buttons| TdoController::Pad { buttons }))
    }

    /// Submits held controls or swaps the device in a zero-indexed PBUS slot.
    ///
    /// The next `Load` applies the latest device type, buttons and absolute
    /// axes. Mouse deltas accumulate between `Load` edges. A gun's aim is armed
    /// at `Load` and the next capture is reported on the following `Load`.
    /// Pass `None` to disconnect the device. Returns false for an invalid
    /// slot. A swap leaves the current serial packet intact.
    pub fn tdo_set_controller(&mut self, slot: u8, host: Option<TdoController>) -> bool {
        let bus = &mut self.machine.sys.bus;
        bus.pbus.set_controller(slot, host, bus.timebase)
    }

    /// Passive read-only view of the PBUS wire.
    #[must_use]
    pub const fn tdo_pbus(&self) -> &TdoPbusState {
        &self.machine.sys.bus.pbus
    }

    /// Passive read-only view of CLIO.
    #[must_use]
    pub const fn tdo_clio(&self) -> &Clio {
        &self.machine.sys.bus.clio
    }

    /// Passive read-only view of the embedded DSPP core.
    #[must_use]
    pub const fn tdo_dspp(&self) -> &Dspp {
        &self.machine.sys.bus.dspp
    }

    /// Passive read-only view of the canonical 48 kHz audio resampler (`TAUD`).
    #[must_use]
    pub const fn tdo_audio(&self) -> &TdoAudioState {
        &self.machine.sys.bus.audio
    }

    /// Advances to `target` under `exec` and emits canonical 48 kHz stereo PCM
    /// (`SourceId::TdoClio`) into `sink` upon reaching `target`.
    pub fn tdo_run_until_audio<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut StateSlot<TdoMachine>,
        sink: &mut impl AudioSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        let first = self.machine.sys.bus.audio.output_index;
        self.machine.sys.bus.pcm.arm(first);
        let outcome = self.run_until(exec, target, recovery);
        let keep = matches!(outcome, RunOutcome::Reached(_));
        self.machine.sys.bus.pcm.finish(keep, sink);
        outcome
    }

    /// Returns whether the reset ROM overlay is currently active.
    #[must_use]
    pub const fn tdo_overlay_active(&self) -> bool {
        self.machine.sys.bus.board.overlay_active
    }

    /// Passive read-only view of 2 MiB DRAM.
    #[must_use]
    pub fn tdo_dram(&self) -> &[u8] {
        self.machine.sys.bus.dram.bytes()
    }

    /// Passive read-only view of 1 MiB VRAM.
    #[must_use]
    pub fn tdo_vram(&self) -> &[u8] {
        self.machine.sys.bus.vram.bytes()
    }

    /// Write to canonical physical DRAM or VRAM at the current cut.
    ///
    /// Returns false if the write does not fit in one RAM window. This uses
    /// the memory write barrier and leaves guest bus state and the ROM overlay alone.
    #[must_use]
    pub fn tdo_write_host_ram(&mut self, address: u32, bytes: &[u8]) -> bool {
        let bus = &mut self.machine.sys.bus;
        match address {
            0..=0x001F_FFFF => bus.dram.write(address as usize, bytes),
            0x0020_0000..=0x002F_FFFF => bus.vram.write((address - 0x0020_0000) as usize, bytes),
            _ => false,
        }
    }

    /// Passive read-only view of 32 KiB NVRAM.
    #[must_use]
    pub fn tdo_nvram(&self) -> &[u8] {
        self.machine.sys.bus.nvram.bytes()
    }

    /// Passive read-only view of the XBUS expansion fabric.
    #[must_use]
    pub const fn tdo_xbus(&self) -> &XbusFabric {
        &self.machine.sys.bus.xbus
    }

    /// Passive read-only view of the MEI CD-ROM drive (status/data FIFO lengths,
    /// generation, motion state, and poll flags without side effects).
    #[must_use]
    pub const fn tdo_drive(&self) -> &MeiDrive {
        &self.machine.sys.bus.drive
    }

    /// Passive read-only view of the MEI drive's 32 KiB staged sector buffer.
    #[must_use]
    pub fn tdo_drive_buffer(&self) -> &[u8] {
        self.machine.sys.bus.drive_buf.bytes()
    }

    /// Passive read-only view of MADAM's separately stored SAM block (`MADA` key 1).
    #[must_use]
    pub fn tdo_sam(&self) -> &[u8] {
        self.machine.sys.bus.sam.bytes()
    }

    /// Passive read-only view of the 2 KiB SPORT VRAM serial register.
    #[must_use]
    pub fn tdo_peek_sport_sam(&self) -> &[u8] {
        &self.machine.sys.bus.sam.bytes()[SAM_SPORT_OFFSET..SAM_SPORT_OFFSET + SAM_PAGE_BYTES]
    }

    /// Passive read-only view of the latched current VDL scanline SAM row.
    #[must_use]
    pub fn tdo_peek_vdl_current_row(&self) -> &[u8] {
        &self.machine.sys.bus.sam.bytes()[SAM_VDL_CURR_OFFSET..SAM_VDL_CURR_OFFSET + SAM_LINE_BYTES]
    }

    /// Passive read-only view of the latched previous VDL scanline SAM row.
    #[must_use]
    pub fn tdo_peek_vdl_previous_row(&self) -> &[u8] {
        &self.machine.sys.bus.sam.bytes()[SAM_VDL_PREV_OFFSET..SAM_VDL_PREV_OFFSET + SAM_LINE_BYTES]
    }

    /// Passive read-only view of MADAM's live VDL DMA sequencer state.
    #[must_use]
    pub const fn tdo_peek_vdl_state(&self) -> VdlDmaSnapshot {
        self.machine.sys.bus.madam.peek_vdl_state()
    }

    /// Passive read-only view of MADAM's latched 32-bit SPORT flash-fill color.
    #[must_use]
    pub const fn tdo_peek_sport_flash_color(&self) -> u32 {
        self.machine.sys.bus.madam.peek_sport_flash_color()
    }

    /// Passive read-only view of MADAM's live CEL engine state.
    #[must_use]
    pub const fn tdo_peek_cel_state(&self) -> CelSnapshot {
        self.machine.sys.bus.madam.peek_cel_state()
    }

    /// Reports whether MADAM's CEL engine is currently running (`Status.SPRON`).
    #[must_use]
    pub const fn tdo_cel_busy(&self) -> bool {
        self.machine.sys.bus.madam.cel_busy()
    }

    /// Reports whether MADAM's CEL engine is paused at a CCB boundary (`Status.SPRPAU`).
    #[must_use]
    pub const fn tdo_cel_paused(&self) -> bool {
        self.machine.sys.bus.madam.cel_paused()
    }

    /// Passive read-only view of MADAM's 32-entry 16-bit PLUT / PIP palette.
    #[must_use]
    pub const fn tdo_peek_plut(&self) -> &[u16; 32] {
        self.machine.sys.bus.madam.plut()
    }

    /// Passive read-only view of MADAM's matrix engine state.
    #[must_use]
    pub const fn tdo_peek_matrix_state(&self) -> MatrixSnapshot {
        self.machine.sys.bus.madam.peek_matrix_state()
    }

    /// Reports whether MADAM's matrix engine currently has an operation in flight.
    #[must_use]
    pub const fn tdo_matrix_busy(&self) -> bool {
        self.machine.sys.bus.madam.matrix_busy()
    }
}

#[cfg(test)]
mod arbitration_tests {
    use super::*;
    use crate::tdo::{TdoProfile, tests::boot_synthetic};

    #[test]
    fn registration_preserves_identity_and_service_order() {
        let legacy = ResourceTable::exact::<7, { Resource::Global as usize + 1 }>(|seed| {
            top_state::xxh64(seed, POLICY)
        });
        assert_eq!(TABLE.fingerprint(), legacy.fingerprint());
        assert_eq!(
            AUDIT_TABLE.fingerprint(),
            ResourceTable {
                audit: true,
                ..legacy
            }
            .fingerprint()
        );
        assert!(TABLE.closed(7));
        assert_eq!(ARM_MASTER_ID, 0);
        assert_eq!(MADAM_SPORT_MASTER_ID, 3);
        assert_eq!(MADAM_VDL_MASTER_ID, 4);
        assert_eq!(
            CHANNELS.map(|c| (c.key, c.master)),
            [
                (Dma::Pbus, 1),
                (Dma::Audio, 5),
                (Dma::Cel, 6),
                (Dma::Xbus, 2),
            ]
        );
    }

    #[test]
    fn pbus_matches_legacy_wakeup_and_post_commit_grant() {
        let mut board = TdoBoardState::power_on();
        board.in_flight_end = 10;
        for flags in 0..16 {
            let requested = flags & 1 != 0;
            let serial = (flags & 2 != 0).then_some(14);
            board.arm_swap_locked = flags & 4 != 0;
            board.in_flight_active = flags & 8 != 0;
            let eligible = pbus_eligible(requested, serial);
            for cursor in [9, 10, 11] {
                for effect in [None, Some(8), Some(10), Some(12)] {
                    // Freeze the pre-refactor truth table independently of SharedBus.
                    let legacy = effect.or_else(|| {
                        (requested && serial.is_none() && !board.arm_swap_locked)
                            .then_some(cursor.max(board.in_flight_end))
                    });
                    let bus = board.shared_bus(effect);
                    assert_eq!(bus.dma_wakeup(cursor, eligible), legacy);
                    assert_eq!(bus.cpu_retry(), effect);
                    // An effect at cursor is cleared before the grant check.
                    if effect != Some(cursor) {
                        assert_eq!(
                            bus.can_grant(cursor, eligible),
                            legacy == Some(cursor) && !board.in_flight_active
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn reset_overrides_stored_retry_after_dma_retires() {
        let mut system = boot_synthetic(TdoProfile::Fz1Usa, &[]);
        let machine = &mut system.machine.sys;
        let now = machine.arm.now();
        assert_eq!(machine.bus.madam.state().pbus_effect(), None);
        machine.bus.board.reset_pending_arm = false;
        machine.bus.board.arm_reset_held = false;
        machine.bus.board.arm_retry_at = Some(now + 7);
        assert_eq!(machine.next_arm_tick(), Some(now + 7));
        machine.bus.board.arm_reset_held = true;
        machine.bus.board.reset_released = None;
        assert_eq!(machine.next_arm_tick(), None);
        machine.bus.board.reset_released = Some(now + 3);
        assert_eq!(machine.next_arm_tick(), Some(now + 3));
        machine.bus.board.reset_pending_arm = true;
        machine.bus.board.reset_since = now + 1;
        assert_eq!(machine.next_arm_tick(), Some(now + 1));
    }
}
