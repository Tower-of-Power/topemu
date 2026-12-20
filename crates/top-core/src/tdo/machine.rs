// SPDX-License-Identifier: MPL-2.0
//! `System<Tdo>` composition and ADR-0026 tie-ordered event scheduler.

use core::num::NonZeroU64;

use top_arm::armv3::{Arm60, Arm60Config, Arm60Inputs, Arm60State};
use top_bus::{
    Access, Apply, AsyncIn, Bus, Class, Cycle, CycleKind, CycleReq, CycleStatus, Event, Finish,
    Limit, Master, MasterId, ProbeEvent, Received, SampleAt, Size, SourceId, Timing,
    arbitration::{Deadline, DmaChannel, SharedBus},
    arm::{ArmCycleKind, ArmMeta},
};
use top_clio::Clio;
use top_madam::Madam;
use top_state::{MachineIdentity, Synced};
use top_time::{DomainId, TdoTimebase, Time};

use super::{
    bus::{CpuTransfer, TdoBoardState, TdoBus, pbus_ram},
    config::{TdoBootError, TdoConfig, TdoFirmware},
    pbus_chain::{TdoController, TdoPbusState},
    state::{TdoParameters, TdoScalars},
    xbus::{MeiDrive, TRAY_OP_CLOSE, TRAY_OP_CLOSE_EMPTY, TRAY_OP_OPEN, TdoDisc, XbusFabric},
};
use crate::{
    System,
    exec::{Composition, Exec, Execution, Resource, ResourceTable, TableKind},
};

pub(super) const POLICY: &[u8] = b"tdo/epoch-4/tie-4";
pub(super) const BEHAVIOUR_EPOCH: u32 = 4;
crate::exec::register_masters!(Slot { Arm, Pbus, XbusDma });
pub(super) const ARM_MASTER_ID: MasterId = Slot::Arm as MasterId;
/// Physical bus master for MADAM's player-port DMA channel.
pub const PBUS_MASTER_ID: MasterId = Slot::Pbus as MasterId;
/// Bus master ID attributed to MADAM/CLIO XBUS DMA physical RAM accesses.
pub const XBUS_DMA_MASTER_ID: MasterId = Slot::XbusDma as MasterId;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Dma {
    Pbus,
    Xbus,
}

// ADR-0026 step 4 service order, independent of master numbering.
const CHANNELS: [DmaChannel<Dma>; 2] = [
    DmaChannel {
        key: Dma::Pbus,
        master: PBUS_MASTER_ID,
    },
    DmaChannel {
        key: Dma::Xbus,
        master: XBUS_DMA_MASTER_ID,
    },
];

fn pbus_eligible(requested: bool, serial: Option<u64>) -> bool {
    requested && serial.is_none()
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

    /// Earliest service tick in `[cursor, horizon)` across reset, tray,
    /// CLIO timers and sync, drive publication, PBUS, XBUS and ARM.
    fn next_event_tick(&self, cursor: u64, horizon: u64) -> Option<u64> {
        let board = &self.bus.board;
        let mut next = Deadline::new(horizon);
        next.include(board.pending_soft_reset.then_some(board.soft_reset_at));
        next.include(self.bus.drive.next_tray_event());

        let timer_b = self.bus.clio.ticks_until_next_timer_step();
        let next_timer = board
            .b_tick_epoch
            .saturating_add(timer_b.saturating_mul(self.bus.bus_period));
        next.include(Some(next_timer));

        let sync_dots = dots_until_next_sync(&self.bus.clio);
        let next_dot = board
            .dot_epoch
            .saturating_add(u64::from(sync_dots).saturating_mul(self.bus.dot_period));
        next.include(Some(next_dot));

        next.include(self.bus.drive.next_publication());
        next.include(self.bus.pbus.next_beam_edge(
            &self.bus.clio,
            board.dot_epoch,
            self.bus.timebase,
        ));
        let serial = self.bus.pbus.next_edge();
        next.include(serial);
        for channel in CHANNELS {
            next.include(match channel.key {
                Dma::Pbus => {
                    let (bus, eligible) = self.pbus_request(serial);
                    bus.dma_wakeup(cursor, eligible)
                }
                Dma::Xbus => {
                    let dipir_ok = self.bus.clio.dipir_allows_dma(self.bus.clio.xbus_dev_sel());
                    self.bus.xbus.next_dma_beat(&self.bus.drive, dipir_ok)
                }
            });
        }
        next.include(self.next_arm_tick());
        next.next_at(cursor)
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

    fn pbus_request(&self, serial: Option<u64>) -> (SharedBus, bool) {
        let madam = self.bus.madam.state();
        (
            self.bus.board.shared_bus(madam.pbus_effect()),
            pbus_eligible(madam.pbus_requested(), serial),
        )
    }

    /// Advance the serial wire, then service a held or newly eligible grant.
    fn service_pbus<B: Exec>(&mut self, run: &mut Execution<'_, B>, at: u64, master: MasterId) {
        self.bus
            .pbus
            .advance(at, u64::from(self.bus.timebase.dspp()));
        if let Some(beat) = self.bus.madam.commit_pbus(at) {
            let data = self.bus.exchange_pbus(at, beat);
            if B::OBSERVED && pbus_ram(beat.destination).is_some() {
                run.apply(
                    Resource::Board as u16,
                    &Apply {
                        source: SourceId::Master(master),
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
                    master,
                    addr: beat.destination,
                    size: Size::Long,
                    pc: None,
                    data,
                    kind: CycleKind::Write,
                    at,
                });
            }
        }
        let (bus, eligible) = self.pbus_request(self.bus.pbus.next_edge());
        debug_assert_ne!(bus.dma_effect, Some(at));
        if bus.can_grant(at, eligible) {
            let effect = at + 2 * self.bus.bus_period;
            debug_assert!(self.bus.madam.state().pbus_effect().is_none());
            let granted = self.bus.madam.grant_pbus(effect);
            debug_assert!(granted);
        }
    }

    /// Advances CLIO B-clock timers and video dots up to `at` (inclusive when
    /// `inclusive` is `true`, strictly before `at` when `false`).
    fn advance_clio_to(&mut self, at: u64, inclusive: bool) -> bool {
        let mut watchdog_reset = false;
        let limit = if inclusive {
            at
        } else {
            let Some(prev) = at.checked_sub(1) else {
                return false;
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

        if limit >= self.bus.board.dot_epoch {
            let elapsed_dots = (limit - self.bus.board.dot_epoch) / self.bus.dot_period;
            if elapsed_dots > 0 {
                let dots_u32 = u32::try_from(elapsed_dots).unwrap_or(u32::MAX);
                let events = self.bus.clio.advance_dots(dots_u32);
                self.bus.board.dot_epoch += u64::from(dots_u32) * self.bus.dot_period;
                if events.pcsc {
                    self.bus.madam.on_pcsc();
                }
                if events.watchdog_reset {
                    watchdog_reset = true;
                }
            }
        }

        watchdog_reset
    }

    /// Step 1: apply deferred soft reset (after its requesting bus cycle ended)
    /// or cold-like watchdog reset before autonomous work.
    fn apply_reset_at(&mut self, at: u64, watchdog: bool) {
        if watchdog {
            // CORE1 reuses MADAM/XBUS soft-reset scope pending board.rs note 8 and U-1008/U-1009.
            self.bus.clio.watchdog_reset();
            self.bus.madam.soft_reset();
            self.bus.xbus.soft_reset();
            self.bus.board.pending_soft_reset = false;
        } else {
            let clear_dipir = self.bus.board.soft_reset_clear_dipir;
            self.bus.clio.soft_reset(clear_dipir);
            self.bus.madam.soft_reset();
            self.bus.xbus.soft_reset();
            self.bus.board.pending_soft_reset = false;
            self.bus.board.soft_reset_clear_dipir = false;
        }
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

    /// Runs the machine over the half-open interval `[from, run.stop_at)` in
    /// strict ADR-0026 tie order (steps 1–6).
    fn run_loop<X: Exec>(&mut self, run: &mut Execution<'_, X>, from: u64) {
        let mut cursor = from;
        while cursor < run.stop_at {
            let Some(at) = self.next_event_tick(cursor, run.stop_at) else {
                // No further discrete event inside [cursor, run.stop_at):
                // sync partial timer/dot counts strictly before stop_at.
                let _ = self.advance_clio_to(run.stop_at, false);
                break;
            };

            // Step 1: deferred soft reset and scheduled host tray/media changes
            // due at `at` apply before autonomous device work (ADR-0026 step 1).
            if self.bus.board.pending_soft_reset && self.bus.board.soft_reset_at <= at {
                self.apply_reset_at(at, false);
            }
            if self.bus.drive.apply_due_tray(at) {
                self.bus.fence_xbus_dma();
                self.bus
                    .clio
                    .set_exint(self.bus.xbus.exint_asserted(&self.bus.drive));
            }

            // Step 2: advance CLIO timers, VINT comparators, PCSC -> MADAM HCNT = 1,
            // and watchdog expiry (watchdog wins over any tied CPU kick in step 5).
            let watchdog_expired = self.advance_clio_to(at, true);
            if watchdog_expired {
                self.apply_reset_at(at, true);
            }

            // Sample the settled raster before a PBUS Load at this edge.
            if self.bus.board.dot_epoch == at {
                self.bus
                    .pbus
                    .capture_beam(&self.bus.clio, self.bus.timebase);
            }

            // Step 3: publish due drive status/sectors/audio for surviving generation.
            let timebase = self.bus.timebase;
            self.bus
                .drive
                .publish_due(at, &mut self.bus.drive_buf, timebase);
            self.bus
                .clio
                .set_exint(self.bus.xbus.exint_asserted(&self.bus.drive));

            // Step 4: commit granted PBUS work and XBUS DMA beats ahead of ARM.
            for channel in CHANNELS {
                match channel.key {
                    Dma::Pbus => self.service_pbus(run, at, channel.master),
                    Dma::Xbus => self.step_xbus_dma(run, at, channel.master),
                }
            }

            // Step 5: run ARM60 phases due at `at` (granted strobe, in-cycle sample,
            // internal step, reset transition, or fresh cycle grant) using pre-`at` `nFIQ` history.
            let inputs = self.arm_inputs();
            let arm_due = self.next_arm_tick().is_some_and(|edge| edge <= at);
            if arm_due {
                let mut port = TdoArmBus {
                    bus: &mut self.bus,
                    run,
                    now: at,
                    horizon: at.saturating_add(1),
                };
                let limit = Limit {
                    until: at.saturating_add(1),
                    steps: 64,
                };
                let _ = self.arm.run(&mut port, &inputs, limit);
            }

            // Step 6: recompute `nFIQ` from settled state; visible on next legal edge.
            self.settle_fiq(at);

            if X::OBSERVED {
                run.verify_cut(at);
            }

            cursor = at.saturating_add(1);
        }
    }

    fn step_xbus_dma<X: Exec>(&mut self, run: &mut Execution<'_, X>, at: u64, master: MasterId) {
        if let Some(beat) = self.bus.step_xbus_dma(at) {
            run.count(|c| c.masters[usize::from(master)].cycles += 1);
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

/// Computes the exact number of video dots until the next CLIO sync event
/// (`VINT` compare at dot 4..=5 or `PCSC` / line start at `line_dots`).
fn dots_until_next_sync(clio: &Clio) -> u16 {
    let hcnt = clio.peek_word(0x0030).to_le_bytes();
    let h = u16::from_le_bytes([hcnt[0], hcnt[1]]);
    if h < 4 {
        4 - h
    } else if h < 6 {
        1
    } else {
        clio.line_dots().saturating_sub(h).max(1)
    }
}

struct TdoArmBus<'a, 'b, X: Exec> {
    bus: &'a mut TdoBus,
    run: &'a mut Execution<'b, X>,
    now: u64,
    horizon: u64,
}

impl<X: Exec> Bus for TdoArmBus<'_, '_, X> {
    const OBSERVED: bool = X::OBSERVED;
    const ACCESS_PROBES: bool = X::OBSERVED;

    fn cycle(&mut self, req: &CycleReq) -> Access {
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
            .shared_bus(self.bus.madam.state().pbus_effect())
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
        let privileged = ArmMeta::from_fc(b.in_flight_fc).is_none_or(|meta| meta.privileged);
        let target = self.bus.classify_target(b.in_flight_addr, kind.is_write());
        let (data, status) = self.bus.apply_cpu_transfer(CpuTransfer {
            kind,
            size,
            addr: b.in_flight_addr,
            data: b.in_flight_data,
            privileged,
            effect_tick: b.in_flight_effect,
            cycle_end: b.in_flight_end,
        });
        self.bus.board.in_flight_active = false;
        if kind == CycleKind::RmwWrite
            || (kind == CycleKind::RmwRead && status == CycleStatus::BusError)
        {
            self.bus.board.arm_swap_locked = false;
        }

        if Self::OBSERVED {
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

    fn boundary(&mut self, master: MasterId, at: u64, handler: Option<u32>, commit: u64) {
        if Self::OBSERVED {
            let event = match handler {
                Some(pc) => ProbeEvent::HandlerEntry { master, pc, at },
                None => ProbeEvent::InsnEnd { master, at },
            };
            self.run.probe_committed(&event, Some(commit));
        }
    }

    fn probe(&mut self, event: &ProbeEvent) {
        if Self::OBSERVED {
            self.run.probe(event);
        }
    }

    fn completed_probe(&mut self, event: ProbeEvent, _status: CycleStatus) {
        if Self::ACCESS_PROBES {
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
        machine.run_loop(run, from);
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
}

#[cfg(test)]
mod arbitration_tests {
    use super::*;
    use crate::tdo::{TdoProfile, tests::boot_synthetic};

    #[test]
    fn registration_preserves_identity_and_service_order() {
        let legacy = ResourceTable::exact::<3, { Resource::Global as usize + 1 }>(|seed| {
            top_state::xxh64(seed, b"tdo/epoch-4/tie-4")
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
        assert!(TABLE.closed(3));
        assert_eq!(ARM_MASTER_ID, 0);
        assert_eq!(
            CHANNELS.map(|c| (c.key, c.master)),
            [(Dma::Pbus, 1), (Dma::Xbus, 2)]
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
