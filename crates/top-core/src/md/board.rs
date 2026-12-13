// SPDX-License-Identifier: MPL-2.0
use alloc::{boxed::Box, sync::Arc};

use top_bus::{Class, CycleKind, CycleReq, CycleStatus, Receiving, RecordPhase, Size, Transaction};
use top_state::{MemBlock, MemClass, MemId, StateError, pod_struct, xxh64};
use top_time::Time;

use crate::{Exec, Execution, Storage, exec::SubmitError};

use super::{
    BUSREQ, MAIN, MAIN_CLOCK, RESETS, Resource, SOUND, TIMEBASE,
    decode::{Map, Route, Target, bus_word, byte_value, lower, upper},
    effects::Object,
    scheduler::{Arbiter, GrantClass, Mode, align},
};

pub(super) const HOST_CAPACITY: u16 = 64;
const HOST_SLOTS: usize = HOST_CAPACITY as usize;

/// A periodic refresh profile, in MD ticks.
///
/// The collision rule is the **lockstep crossing profile** that
/// `docs/specs/md/bus.md` permits and tags `unknown`: a qualified beat pays
/// `wait` when its half-open `[grant, nominal end)` contains a period
/// boundary, and a boundary no beat contains is dropped. It is not the
/// measured rule. The measurement (Kabuto) is that the next bus access
/// after each period is slowed; whether an idle gap defers or drops the
/// charge is U-0005. Timing-sensitive test ROMs must not be gated on this
/// profile.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Refresh {
    pub period: u32,
    pub phase: u32,
    /// Added 68000 clocks on a qualified beat.
    pub wait: u8,
}

impl Default for Refresh {
    fn default() -> Self {
        Self {
            period: 1,
            phase: 0,
            wait: 0,
        }
    }
}

pod_struct!(Refresh { 1 => period: u32, 2 => phase: u32, 3 => wait: u8 });

impl Refresh {
    pub(super) fn extra(self, start: u64, length: u64) -> u64 {
        // SPEC-QUESTION: 1. Gap-expiring half-open crossing is a lockstep
        // placeholder (bus.md, U-0005), including phase zero.
        let period = u64::from(self.period);
        let phase = u64::from(self.phase);
        let origin = start % period;
        let offset = if origin <= phase {
            phase - origin
        } else {
            period - (origin - phase)
        };
        if offset < length {
            u64::from(self.wait) * u64::from(MAIN_CLOCK.period.get())
        } else {
            0
        }
    }

    fn valid(self, max_wait: u8) -> bool {
        self.phase < self.period && self.wait <= max_wait
    }
}

/// Straps and selectable baseline board policies from the MD bus spec.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent straps and board policies.
pub struct Board {
    pub overseas: bool,
    pub pal: bool,
    pub version: u8,
    pub tmss: bool,
    pub boot_tmss: bool,
    pub tas_work_ram_write: bool,
    pub external_refresh: Option<Refresh>,
    pub work_refresh: Option<Refresh>,
    /// Compare alternate same-edge arbitration for the lockstep gate.
    pub reverse_priority: bool,
}

pod_struct!(Board {
    1 => overseas: bool, 2 => pal: bool, 3 => version: u8, 4 => tmss: bool,
    5 => boot_tmss: bool, 6 => tas_work_ram_write: bool,
    7 => external_refresh: Option<Refresh>, 8 => work_refresh: Option<Refresh>,
    9 => reverse_priority: bool,
});

impl Board {
    /// Baseline cartridge boot with early-board straps. Refresh phase and
    /// collision rules are placeholders. Work RAM refresh is configurable.
    pub const EARLY_NTSC: Self = Self {
        overseas: true,
        pal: false,
        version: 0,
        tmss: false,
        boot_tmss: false,
        tas_work_ram_write: false,
        external_refresh: Some(Refresh {
            period: 2688,
            phase: 0,
            wait: 2,
        }),
        work_refresh: None,
        reverse_priority: false,
    };

    /// Configure cartridge boot and return the image for the selected board.
    /// Hosts pass a verified file, or an empty slice to use our open firmware.
    #[must_use]
    pub fn select_tmss(&mut self, enabled: bool, supplied: Box<[u8]>) -> Box<[u8]> {
        self.boot_tmss = enabled;
        if enabled {
            // Enabling firmware on the early-board preset selects the TMSS
            // version strap. Honor the straps on explicitly supplied TMSS boards.
            if !self.tmss && self.version == 0 {
                self.version = 1;
            }
            self.tmss = true;
            if supplied.is_empty() {
                return super::OPEN_TMSS_ROM.as_slice().into();
            }
        }
        supplied
    }

    pub(super) fn validate(self, tmss_rom: &[u8]) -> Result<(), StateError> {
        if self.version > 15
            || (self.boot_tmss && tmss_rom.is_empty())
            || !(tmss_rom.is_empty() || (self.tmss && tmss_rom.len() == 2048))
            || self.external_refresh.is_some_and(|r| !r.valid(2))
            || self.work_refresh.is_some_and(|r| !r.valid(3))
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    pub(super) fn fingerprint(self, firmware: &[u8]) -> u64 {
        let digest = top_state::scalar_hash([0; 4], *b"BRD ", &self);
        xxh64(digest, firmware)
    }

    const fn version(self) -> u8 {
        0x20 | ((self.overseas as u8) << 7) | ((self.pal as u8) << 6) | self.version
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct PinChange {
    pub at: u64,
    pub asserted: bool,
}

impl PinChange {
    pub const NONE: Self = Self {
        at: u64::MAX,
        asserted: false,
    };
}

pod_struct!(PinChange { 1 => at: u64, 2 => asserted: bool });

#[derive(Clone, Copy)]
pub(super) struct HostChange {
    pub at: u64,
    pub asserted: bool,
    pub input: Option<HostInput>,
}

pod_struct!(HostChange { 1 => at: u64, 2 => asserted: bool, 3 => input: Option<HostInput> });

impl HostChange {
    const NONE: Self = Self {
        at: u64::MAX,
        asserted: false,
        input: None,
    };
}

#[derive(Clone, Copy, Default)]
pub(super) struct HostInput {
    pub port: top_io::PortId,
    pub record: top_io::InputRecord,
}

pod_struct!(HostInput { 1 => port: top_io::PortId, 2 => record: top_io::InputRecord });

#[derive(Clone, Copy)]
pub struct IslandScalars<const N: usize> {
    pub(super) main: top_m68000::Scalars,
    pub(super) sound: top_z80::Z80State,
    pub(super) board: Scalars<N>,
}

pod_struct!([const N: usize] IslandScalars<N> { 1 => board: Scalars<N>, 2 => main: top_m68000::Scalars, 3 => sound: top_z80::Z80State });

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent physical pin and map latches.
pub(super) struct Scalars<const N: usize> {
    pub transactions: [Transaction; N],
    targets: [Target; N],
    addresses: [u32; N],
    resources: [u8; N],
    pub reservations: [Arbiter; 2],
    pub svp_buses: [Arbiter; 2],
    // Exceptional DMA/VDP blocking is separate from the fixed handoff.
    pub bank_resume: u64,
    // Projected main exclusion while an outward bank byte is still open.
    pub bank_main_end: u64,
    pub mode: [Mode; N],
    pub reset: [Receiving<1>; N],
    pub decided: [u64; N],
    pub awaiting_release: [bool; N],
    pub open_ready: [Option<u64>; N],
    pub busreq: Receiving<0>,
    pub busack: Receiving<0>,
    pub ack_pending: PinChange,
    pub sound_wake: Option<u64>,
    pub main_wake: Option<u64>,
    pub host: [HostChange; HOST_SLOTS],
    pub pin: bool,
    bank: u16,
    pub(super) residue: u16,
    signature: [u16; 2],
    boot_internal: bool,
    development: bool,
    pub e_origin: u64,
    host_reset: bool,
    sound_reset: bool,
}

pod_struct!([const N: usize] Scalars<N> {
    1 => transactions: [Transaction; N], 2 => targets: [Target; N],
    3 => addresses: [u32; N], 4 => resources: [u8; N],
    5 => reservations: [Arbiter; 2], 6 => mode: [Mode; N],
    7 => reset: [Receiving<1>; N], 8 => decided: [u64; N],
    9 => busreq: Receiving<0>, 10 => busack: Receiving<0>,
    11 => ack_pending: PinChange, 12 => sound_wake: Option<u64>,
    13 => host: [HostChange; HOST_SLOTS], 14 => pin: bool,
    15 => bank: u16 => 0..512, 16 => residue: u16,
    17 => signature: [u16; 2], 18 => boot_internal: bool,
    19 => development: bool, 20 => e_origin: u64, 21 => host_reset: bool, 22 => sound_reset: bool,
    23 => awaiting_release: [bool; N], 24 => open_ready: [Option<u64>; N], 25 => main_wake: Option<u64>, 26 => svp_buses: [Arbiter; 2], 27 => bank_resume: u64, 28 => bank_main_end: u64,
});

// Portable board schema before fixed bank-access budgets.
#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent physical pin and map latches.
pub(super) struct ScalarsV3<const N: usize> {
    pub transactions: [Transaction; N],
    targets: [Target; N],
    addresses: [u32; N],
    resources: [u8; N],
    pub reservations: [Arbiter; 2],
    pub svp_buses: [Arbiter; 2],
    pub mode: [Mode; N],
    pub reset: [Receiving<1>; N],
    pub decided: [u64; N],
    pub awaiting_release: [bool; N],
    pub open_ready: [Option<u64>; N],
    pub busreq: Receiving<0>,
    pub busack: Receiving<0>,
    pub ack_pending: PinChange,
    pub sound_wake: Option<u64>,
    pub main_wake: Option<u64>,
    pub host: [HostChange; HOST_SLOTS],
    pub pin: bool,
    bank: u16,
    residue: u16,
    signature: [u16; 2],
    boot_internal: bool,
    development: bool,
    pub e_origin: u64,
    host_reset: bool,
    sound_reset: bool,
}

pod_struct!([const N: usize] ScalarsV3<N> {
    1 => transactions: [Transaction; N], 2 => targets: [Target; N],
    3 => addresses: [u32; N], 4 => resources: [u8; N],
    5 => reservations: [Arbiter; 2], 6 => mode: [Mode; N],
    7 => reset: [Receiving<1>; N], 8 => decided: [u64; N],
    9 => busreq: Receiving<0>, 10 => busack: Receiving<0>,
    11 => ack_pending: PinChange, 12 => sound_wake: Option<u64>,
    13 => host: [HostChange; HOST_SLOTS], 14 => pin: bool,
    15 => bank: u16 => 0..512, 16 => residue: u16,
    17 => signature: [u16; 2], 18 => boot_internal: bool,
    19 => development: bool, 20 => e_origin: u64, 21 => host_reset: bool, 22 => sound_reset: bool,
    23 => awaiting_release: [bool; N], 24 => open_ready: [Option<u64>; N], 25 => main_wake: Option<u64>, 26 => svp_buses: [Arbiter; 2],
});

impl<const N: usize> From<Scalars<N>> for ScalarsV3<N> {
    fn from(s: Scalars<N>) -> Self {
        Self {
            transactions: s.transactions,
            targets: s.targets,
            addresses: s.addresses,
            resources: s.resources,
            reservations: s.reservations,
            svp_buses: s.svp_buses,
            mode: s.mode,
            reset: s.reset,
            decided: s.decided,
            awaiting_release: s.awaiting_release,
            open_ready: s.open_ready,
            busreq: s.busreq,
            busack: s.busack,
            ack_pending: s.ack_pending,
            sound_wake: s.sound_wake,
            main_wake: s.main_wake,
            host: s.host,
            pin: s.pin,
            bank: s.bank,
            residue: s.residue,
            signature: s.signature,
            boot_internal: s.boot_internal,
            development: s.development,
            e_origin: s.e_origin,
            host_reset: s.host_reset,
            sound_reset: s.sound_reset,
        }
    }
}

impl<const N: usize> From<ScalarsV3<N>> for Scalars<N> {
    fn from(s: ScalarsV3<N>) -> Self {
        // A pre-contract pending byte may already have spent more than
        // its fixed budget behind CPU fetches. Keep the saved handoff
        // frontier as its migration origin rather than projecting a new
        // completion into the old request's past.
        let bank_resume = if s
            .transactions
            .get(usize::from(SOUND))
            .is_some_and(|r| r.phase() == RecordPhase::Posted && r.req().addr >= 0x8000)
        {
            align(
                usize::from(SOUND),
                s.reservations
                    .iter()
                    .filter_map(|r| r.release_edge())
                    .max()
                    .unwrap_or(0),
            )
        } else {
            0
        };
        Self {
            transactions: s.transactions,
            targets: s.targets,
            addresses: s.addresses,
            resources: s.resources,
            reservations: s.reservations,
            svp_buses: s.svp_buses,
            mode: s.mode,
            reset: s.reset,
            decided: s.decided,
            awaiting_release: s.awaiting_release,
            open_ready: s.open_ready,
            busreq: s.busreq,
            busack: s.busack,
            ack_pending: s.ack_pending,
            sound_wake: s.sound_wake,
            main_wake: s.main_wake,
            host: s.host,
            pin: s.pin,
            bank: s.bank,
            residue: s.residue,
            signature: s.signature,
            boot_internal: s.boot_internal,
            development: s.development,
            e_origin: s.e_origin,
            host_reset: s.host_reset,
            sound_reset: s.sound_reset,
            bank_resume,
            bank_main_end: 0,
        }
    }
}

impl<const N: usize> Scalars<N> {
    #[cfg(test)]
    pub fn seed_bank(&mut self, bank: u16) {
        self.bank = bank;
    }
    pub fn bank_value(&self) -> u16 {
        self.bank
    }

    /// Write the wake latches, which nothing will read again, in their one
    /// spelling, given each CPU's clock. The scheduler clears a wake lazily,
    /// when it next enters the CPU, so its live value at a cut depends on
    /// where a run call ended: Play can run a CPU past its wake, where Exact
    /// stops at every edge. Once settled it changes no schedule: a CPU that
    /// is not dormant and has reached its wake needs no wake. (The reset
    /// wait needs no settling: the CPU's exit phase clears it, reference 251.)
    pub fn settle_latches(&mut self, now: [u64; 2], modes: [Mode; 2]) {
        let stale = |wake: Option<u64>, i: usize| {
            wake.filter(|edge| modes[i] == Mode::Dormant || *edge > now[i])
        };
        self.main_wake = stale(self.main_wake, 0);
        self.sound_wake = stale(self.sound_wake, 1);
    }

    pub fn validate(&self, config: &Board) -> Result<(), StateError> {
        for (i, record) in self.transactions.iter().enumerate() {
            if !record.is_valid()
                || (record.phase() != RecordPhase::Idle
                    && (usize::from(record.req().master) != i
                        || record.req().request.domain != MAIN_CLOCK.domain))
                || (record.phase() == RecordPhase::Idle && self.route(i) != EMPTY_ROUTE)
                || (matches!(record.phase(), RecordPhase::Granted | RecordPhase::Effected)
                    && u16::from(self.targets[i] as u8) != record.target())
                || self.resources[i] & !3 != 0
                || self.decided[i] > self.reset[i].edge_id
                || self.open_ready[i].is_some_and(|at| {
                    self.mode[i] != Mode::Waiting
                        || record.pending_effect().is_none_or(|effect| effect <= at)
                })
            {
                return Err(StateError::InvalidScalar);
            }
        }
        let invalid_host = self.host.windows(2).any(|pair| pair[0].at > pair[1].at)
            || self.host.iter().any(|e| {
                (e.at == u64::MAX && (e.asserted || e.input.is_some()))
                    || (e.asserted && e.input.is_some())
            });
        let invalid_reset = self.reset.iter().any(|r| {
            r.level > 1
                || r.prev > 1
                || r.seen > 1
                || r.was > 1
                || r.changed_at.domain != MAIN_CLOCK.domain
                || r.seen_at > r.tap_edge
                || !r.captures_valid(RESET_ASSERTED)
        });
        let sound = &self.transactions[usize::from(SOUND)];
        let invalid_bank = self.bank_main_end != 0
            && (sound.phase() != RecordPhase::Granted
                || sound.timing().end.is_some()
                || !self.route(usize::from(SOUND)).uses(super::Resource::Main)
                || !self.reservations[0].holds_open(SOUND)
                || !self.reservations[1].holds_open(SOUND));
        if invalid_bank
            || self.bank_resume % u64::from(super::SOUND_CLOCK.period.get()) != 0
            || invalid_host
            || invalid_reset
            || self
                .reservations
                .iter()
                .chain(&self.svp_buses)
                .any(|arb| !arb.valid(N))
            || (self.boot_internal && !config.tmss)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    pub fn validate_profile(&self, pbc: bool) -> Result<(), StateError> {
        for (i, record) in self.transactions.iter().enumerate() {
            let route = self.route(i);
            if route.target.is_pbc() && (!pbc || i != usize::from(SOUND))
                || pbc
                    && matches!(record.phase(), RecordPhase::Granted | RecordPhase::Effected)
                    && (i != usize::from(SOUND)
                        || route != super::decode::pbc_sound(record.req())
                        || record.req().size != Size::Byte)
            {
                return Err(StateError::InvalidScalar);
            }
        }
        if self.host.iter().filter_map(|e| e.input).any(|input| {
            input.record.is_converter_pause() && (!pbc || input.port != top_io::PortId::One)
        }) {
            return Err(StateError::InvalidScalar);
        }
        if pbc
            && (self.reset[0].level != RESET_ASSERTED
                || self.reset[0].seen != RESET_ASSERTED
                || self.sound_reset
                || self.reset[usize::from(SOUND)].level != u8::from(self.host_reset)
                || self.boot_internal
                || self.main_wake.is_some()
                || self.busreq.level != 0
                || self.busack.level != 0
                || self.ack_pending != PinChange::NONE
                || self.bank != 0
                || self.reservations[0] != Arbiter::FREE
                || self.transactions.iter().enumerate().any(|(i, tx)| {
                    i != usize::from(SOUND)
                        && (self.mode[i] != Mode::Dormant || tx.phase() != RecordPhase::Idle)
                }))
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    pub const fn route(&self, i: usize) -> Route {
        Route {
            target: self.targets[i],
            address: self.addresses[i],
            buses: self.resources[i],
        }
    }

    pub fn set_route(&mut self, i: usize, route: Route) {
        self.targets[i] = route.target;
        self.addresses[i] = route.address;
        self.resources[i] = route.buses;
    }

    pub fn clear_route(&mut self, i: usize) {
        self.set_route(i, EMPTY_ROUTE);
    }

    pub fn queue_reset(&mut self, at: u64, asserted: bool) -> Result<(), SubmitError> {
        self.queue(HostChange {
            at,
            asserted,
            input: None,
        })
    }

    pub fn queue(&mut self, change: HostChange) -> Result<(), SubmitError> {
        let at = change.at;
        if at == u64::MAX {
            return Err(SubmitError::Invalid);
        }
        let free = self
            .host
            .iter()
            .position(|event| event.at == u64::MAX)
            .ok_or(SubmitError::Full)?;
        let position = self.host[..free].partition_point(|event| event.at <= at);
        self.host[position..=free].rotate_right(1);
        self.host[position] = change;
        Ok(())
    }

    pub fn pop_host(&mut self) -> Option<HostChange> {
        let event = self.host[0];
        if event.at == u64::MAX {
            return None;
        }
        self.host.rotate_left(1);
        self.host[HOST_SLOTS - 1] = HostChange::NONE;
        Some(event)
    }
}

// Every reset receiver on this board has one stage and counts changes
// into the asserted level (`RESETS`, `chips::RECEIVERS`).
const RESET_ASSERTED: u8 = 1;
const _: () = {
    assert!(matches!(
        RESETS[0].edge_rule,
        top_bus::EdgeRule::Into(RESET_ASSERTED)
    ));
    assert!(matches!(
        RESETS[1].edge_rule,
        top_bus::EdgeRule::Into(RESET_ASSERTED)
    ));
};

const EMPTY_ROUTE: Route = Route {
    target: Target::Open,
    address: 0,
    buses: 0,
};

pub(super) struct BoardState<const N: usize> {
    // Entry-local execution debit: drained before the scheduler can yield.
    pub bank_stolen: u32,
    pub config: Board,
    pub svp: bool,
    pub pbc: bool,
    pub state: Scalars<N>,
    // External source mutations; runtime effects refresh their own slots.
    pub schedule_dirty: u8,
    #[cfg(test)]
    pub capture_host_reset_at_write: bool,
    // Derived from each latched CPU grant and the fixed storage map.
    pub grant_classes: [Option<GrantClass>; N],
    pub work: MemBlock,
    pub sound: MemBlock,
    pub(super) fixture_rom: Arc<[u8]>,
    firmware: Box<[u8]>,
}

impl<const N: usize> BoardState<N> {
    #[cfg(any(test, feature = "calendar-verify"))]
    pub(super) fn oracle_copy(&self, receivers: &[top_bus::Receiver; N]) -> Self {
        let mut copy = Self::new(
            self.config,
            self.fixture_rom.as_ref().into(),
            self.firmware.clone(),
            receivers,
        );
        copy.state = self.state;
        copy.svp = self.svp;
        copy.pbc = self.pbc;
        copy.bank_stolen = self.bank_stolen;
        copy.schedule_dirty = self.schedule_dirty;
        copy.grant_classes = self.grant_classes;
        assert!(copy.work.write(0, self.work.bytes()));
        assert!(copy.sound.write(0, self.sound.bytes()));
        #[cfg(test)]
        {
            copy.capture_host_reset_at_write = self.capture_host_reset_at_write;
        }
        copy
    }

    pub fn new(
        config: Board,
        fixture_rom: Box<[u8]>,
        firmware: Box<[u8]>,
        receivers: &[top_bus::Receiver; N],
    ) -> Self {
        let block = |key, len| MemBlock::new(MemId { path: [0; 4], key }, MemClass::Volatile, len);
        Self {
            config,
            fixture_rom: fixture_rom.into(),
            svp: false,
            pbc: false,
            firmware,
            work: block(1, 0x10000),
            sound: block(2, 0x2000),
            schedule_dirty: 0,
            grant_classes: [None; N],
            #[cfg(test)]
            capture_host_reset_at_write: false,
            bank_stolen: 0,
            state: Scalars {
                transactions: [Transaction::default(); N],
                targets: [Target::Open; N],
                addresses: [0; N],
                resources: [0; N],
                reservations: [Arbiter::FREE; 2],
                svp_buses: [Arbiter::FREE; 2],
                bank_resume: 0,
                bank_main_end: 0,
                mode: core::array::from_fn(|i| if i == 1 { Mode::Dormant } else { Mode::Running }),
                reset: core::array::from_fn(|i| {
                    Receiving::new(u8::from(i == 1), Time::md(0), receivers[i].filter)
                }),
                decided: [0; N],
                awaiting_release: core::array::from_fn(|i| i == 1),
                open_ready: [None; N],
                busreq: Receiving::default(),
                busack: Receiving::default(),
                ack_pending: PinChange::NONE,
                sound_wake: None,
                main_wake: None,
                host: [HostChange::NONE; HOST_SLOTS],
                pin: false,
                bank: 0,
                residue: 0xffff,
                signature: [0; 2],
                boot_internal: config.boot_tmss,
                development: false,
                e_origin: 0,
                host_reset: false,
                sound_reset: true,
            },
        }
    }

    #[cfg(test)]
    pub(super) fn foreign_work_word(&mut self, addr: u32, write: Option<u16>) -> u16 {
        let index = (addr as usize & 0xffff) / 2;
        let old = storage_sample(StorageSample::Word(self.work.bytes()), index * 2).0;
        if let Some(value) = write {
            let ok = self.work.set_lane(index, value, true, true);
            assert!(ok);
        }
        old
    }

    pub fn effect_map_inputs(&self) -> (u16, [u16; 2], bool, bool) {
        (
            self.state.bank,
            self.state.signature,
            self.state.boot_internal,
            self.state.development,
        )
    }

    #[cfg(test)]
    pub(super) fn storage_backdoor(&mut self, at: u64) {
        let line = &mut self.state.busreq;
        line.drive(&TIMEBASE, &BUSREQ, 1, Time::md(at));
    }

    pub fn has_fixture_rom(&self) -> bool {
        !self.fixture_rom.is_empty()
    }

    pub(super) fn firmware_byte(&self, index: usize) -> Option<u8> {
        self.firmware.get(index & 0x7ff).copied()
    }

    pub(super) fn diagnostic_tmss(&self) -> crate::DiagnosticEvent {
        crate::DiagnosticEvent::Tmss {
            boot_rom: self.internal_boot(),
            unlocked: self.vdp_unlocked(),
        }
    }

    pub fn internal_boot(&self) -> bool {
        self.state.boot_internal && !self.firmware.is_empty()
    }

    fn vdp_unlocked(&self) -> bool {
        !self.config.tmss || self.state.signature == [0x5345, 0x4741]
    }

    pub(super) fn cold_export_vdp_locked(&self) -> bool {
        // The native board starts with no captured main RESET assertions.
        // A front-panel pulse advances this receiver, including after reload.
        self.state.reset[0].edge_id == 0
            && self.config.overseas
            && !self.vdp_unlocked()
            && !self.internal_boot()
    }

    pub fn route(&self, req: &CycleReq) -> Route {
        self.route_profile(req, self.pbc)
    }

    #[inline]
    pub(super) fn route_profile(&self, req: &CycleReq, pbc: bool) -> Route {
        if pbc && req.master == SOUND {
            return super::decode::pbc_sound(req);
        }
        if req.master == SOUND
            && req.addr <= 0x3fff
            && !matches!(
                req.kind,
                CycleKind::IoRead | CycleKind::IoWrite | CycleKind::Iack
            )
        {
            return Route {
                target: Target::SoundRam,
                address: req.addr,
                buses: Resource::Sound.bit(),
            };
        }
        Map {
            bank: self.state.bank,
            sound_accessible: self.state.busack.level != 0
                && self.state.busreq.level != 0
                && self.state.reset[1].level == 0,
            tmss: self.config.tmss,
            internal_boot: self.internal_boot(),
            // SPEC-QUESTION: 6. Use the baseline missing-/DTACK profile
            // pending per-ASIC signature qualification and re-lock traces.
            unlocked: self.vdp_unlocked(),
        }
        .route(req)
    }

    pub fn host_reset(&mut self, change: HostChange) {
        self.schedule_dirty |= 3;
        let at = Time::md(change.at);
        if super::pbc::WARM_RESET_Z80_ONLY && self.pbc {
            self.state.host_reset = change.asserted;
            self.drive_sound_reset(at);
            return;
        }
        let reset = &mut self.state.reset[0];
        let driven = at;
        #[cfg(test)]
        let driven = if self.capture_host_reset_at_write && change.asserted {
            Time::md(at.edge.saturating_sub(1))
        } else {
            driven
        };
        reset.drive(&TIMEBASE, &RESETS[0], u8::from(change.asserted), driven);
        #[cfg(test)]
        if self.capture_host_reset_at_write && change.asserted {
            // Script a write to the receiving stage at the host change's
            // instant, independent of the front-panel reset latency.
            reset.advance(&TIMEBASE, &RESETS[0], at);
        }
        // SPEC-QUESTION: 2. Front-panel reset scope is profile policy.
        self.state.host_reset = change.asserted;
        self.drive_sound_reset(at);
        if change.asserted {
            self.state.signature = [0; 2];
            self.state.boot_internal = self.config.boot_tmss;
        }
    }

    pub(super) fn enter_pbc(&mut self) {
        self.pbc = true;
        self.state.mode.fill(Mode::Dormant);
        self.state.mode[usize::from(SOUND)] = Mode::Running;
        self.state.reset[0] = Receiving::new(1, Time::md(0), RESETS[0].filter);
        self.state.reset[1] = Receiving::new(0, Time::md(0), RESETS[1].filter);
        self.state.awaiting_release[0] = true;
        self.state.awaiting_release[1] = false;
        self.state.sound_reset = false;
        assert!(self.sound.set(0x1fff, 0x06));
    }

    fn drive_sound_reset(&mut self, at: Time) {
        self.schedule_dirty |= 1 << SOUND;
        let level = u8::from(self.state.host_reset || self.state.sound_reset);
        let reset = &mut self.state.reset[1];
        if reset.level != level {
            reset.drive(&TIMEBASE, &RESETS[1], level, at);
        }
    }

    #[allow(clippy::too_many_lines, clippy::too_many_arguments)] // Board sampling keeps separate inputs for device and storage paths.
    pub fn read<X: Exec>(
        &self,
        route: Route,
        req: &CycleReq,
        at: u64,
        exec: &mut Execution<'_, X>,
        device: Option<(u16, u16)>,
        storage: Option<Object>,
        linear_rom: Option<top_cart::LinearRom<'_>>,
        audit_foreign: Option<u16>,
    ) -> (u32, CycleStatus) {
        if req.kind.is_write() || req.kind == CycleKind::Pin {
            return (0, CycleStatus::Ok);
        }
        let addr = route.address;
        let index = addr as usize;
        if storage == Some(Object::Sound) && req.size == Size::Byte {
            let result = (
                u32::from(storage_sample(StorageSample::Sound(self.sound.bytes()), index).0),
                CycleStatus::Ok,
            );
            audit(exec, Storage::SoundRam, req, Class::Sample, at, 3, result);
            return result;
        }
        let (value, driven) = if let Some(storage) = storage {
            match storage {
                Object::Cartridge => match linear_rom {
                    Some(rom) => storage_sample(StorageSample::Linear(rom, req, addr), index),
                    None => storage_sample(StorageSample::Word(&self.fixture_rom), index),
                },
                Object::Firmware => {
                    storage_sample(StorageSample::Word(&self.firmware), index & 0x7ff)
                }
                Object::Work => {
                    storage_sample(StorageSample::Word(self.work.bytes()), index & 0xffff)
                }
                Object::Sound => duplicate(
                    storage_sample(StorageSample::Sound(self.sound.bytes()), index)
                        .0
                        .to_le_bytes()[0],
                ),
                _ => unreachable!("composition rejected a non-storage object"),
            }
        } else if let Some(value) = device {
            value
        } else {
            match route.target {
                Target::SoundFloat | Target::Bank if req.master == MAIN => duplicate(0xff),
                Target::Version => duplicate(self.config.version()),
                // Isolated scheduler fixtures supply no chip endpoints.
                Target::Io | Target::Ym | Target::VdpData | Target::VdpCounter
                    if cfg!(any(test, feature = "md-bench")) =>
                {
                    (0, 0xffff)
                }
                Target::VdpStatus if cfg!(any(test, feature = "md-bench")) => (0, 0x03ff),
                Target::BusRequest if req.master == SOUND && upper(req, addr) => (0x0100, 0x0100),
                Target::BusRequest if upper(req, addr) => {
                    let at = Time::md(at);
                    let before = |line: &Receiving<0>| {
                        if line.changed_at == at {
                            line.prev
                        } else {
                            line.level
                        }
                    };
                    let reset = &self.state.reset[1];
                    let reset = if reset.changed_at == at {
                        reset.prev
                    } else {
                        reset.level
                    };
                    let granted = before(&self.state.busack) != 0
                        && before(&self.state.busreq) != 0
                        && reset == 0;
                    (u16::from(!granted) << 8, 0x0100)
                }
                Target::Signature => (self.state.signature[(index >> 1) & 1], 0xffff),
                Target::Autovector => return (24 + ((req.addr >> 1) & 7), CycleStatus::Ok),
                _ => (0, 0),
            }
        };
        // SPEC-QUESTION: 4. Power-on residue and lane decay are unknown.
        let reads_residue = driven != 0xffff && req.master != SOUND;
        let residue = if reads_residue {
            if let Some(foreign) = audit_foreign
                && let super::effects::Access::Shared(owner, bus) =
                    Object::Residue.access(N > 2, foreign)
                && req.master != owner
                && !self.state.reservations[bus as usize].holds_through(req.master, at)
            {
                exec.audit_access(
                    Storage::Residue,
                    req.master,
                    at,
                    crate::AuditDeclaration::Witness(bus),
                );
            }
            self.state.residue
        } else {
            0xffff
        };
        let word = (value & driven) | (residue & !driven);
        let [high, low] = word.to_be_bytes();
        let (data, mask) = if req.size == Size::Byte {
            if addr & 1 == 0 {
                (u32::from(high), 0xff00)
            } else {
                (u32::from(low), 0xff)
            }
        } else {
            (u32::from(word), 0xffff)
        };
        let result = (
            data,
            if driven & mask == 0 {
                CycleStatus::OpenBus
            } else {
                CycleStatus::Ok
            },
        );
        if audit_foreign.is_some() {
            let storage = match route.target {
                Target::Cartridge | Target::Svp if !exec.serial_cart_stream() => {
                    Some((Storage::Cartridge, master_mask::<N>()))
                }
                Target::TmssRom => Some((Storage::TmssRom, master_mask::<N>())),
                Target::WorkRam => Some((Storage::WorkRam, master_mask::<N>())),
                Target::SoundRam => Some((Storage::SoundRam, 3)),
                Target::BusRequest if req.master == MAIN && upper(req, addr) => {
                    Some((Storage::BusControl, 3))
                }
                Target::Signature => Some((Storage::BoardLatches, 3)),
                Target::VdpData | Target::VdpStatus | Target::VdpCounter => {
                    Some((Storage::VdpPort, 3))
                }
                _ => None,
            };
            if let Some((storage, peers)) = storage {
                exec.storage(storage, req, Class::Sample, at, peers, result);
            }
            if reads_residue {
                exec.storage(Storage::Residue, req, Class::Sample, at, 1, result);
            }
        }
        result
    }

    #[allow(clippy::too_many_lines, clippy::too_many_arguments)] // Board write decode and its storage hooks.
    pub fn change<X: Exec>(
        &mut self,
        route: Route,
        req: &CycleReq,
        data: u32,
        at: u64,
        storage: Option<Object>,
        exec: &mut Execution<'_, X>,
        receipt: impl FnOnce() -> (top_bus::Timing, CycleStatus),
    ) {
        let result = (data, CycleStatus::Ok);
        if req.kind == CycleKind::Fetch && req.master == MAIN {
            storage_change(
                StorageChange::Residue(&mut self.state.residue, data),
                req,
                0,
            );
            audit(exec, Storage::Residue, req, Class::Change, at, 1, result);
        }
        if let Some(storage) = storage {
            if req.kind.is_write() {
                match storage {
                    Object::Sound => {
                        storage_change(StorageChange::Sound(&mut self.sound), req, route.address);
                        if X::OBSERVED && <X::Obs as top_bus::Observer>::MD_RAM_WRITES {
                            observe_ram_write(exec, req, route.address, at, top_bus::MdRam::Sound);
                        }
                        audit(exec, Storage::SoundRam, req, Class::Change, at, 3, result);
                    }
                    Object::Work
                        if req.kind != CycleKind::RmwWrite || self.config.tas_work_ram_write =>
                    {
                        storage_change(StorageChange::Work(&mut self.work), req, route.address);
                        if X::OBSERVED && <X::Obs as top_bus::Observer>::MD_RAM_WRITES {
                            observe_ram_write(exec, req, route.address, at, top_bus::MdRam::Work);
                        }
                        audit(
                            exec,
                            Storage::WorkRam,
                            req,
                            Class::Change,
                            at,
                            master_mask::<N>(),
                            result,
                        );
                    }
                    _ => {}
                }
            }
            return;
        }
        if req.kind == CycleKind::Pin {
            self.state.pin = req.data != 0;
            audit(
                exec,
                Storage::BoardLatches,
                req,
                Class::Change,
                at,
                3,
                result,
            );
        }
        if !req.kind.is_write() {
            return;
        }
        let addr = route.address;
        let word = bus_word(req);
        match route.target {
            Target::Bank => {
                self.state.bank = (self.state.bank >> 1) | (u16::from(byte_value(req) & 1) << 8);
                audit(exec, Storage::Bank, req, Class::Change, at, 3, result);
            }
            Target::MemoryMode if upper(req, addr) => {
                self.state.development = word & 0x100 != 0;
                audit(
                    exec,
                    Storage::BoardLatches,
                    req,
                    Class::Change,
                    at,
                    3,
                    result,
                );
            }
            Target::BusRequest if upper(req, addr) => {
                audit(exec, Storage::BusControl, req, Class::Change, at, 3, result);
                let level = u8::from(word & 0x100 != 0);
                if self.state.busreq.level != level {
                    self.state
                        .busreq
                        .drive(&TIMEBASE, &BUSREQ, level, Time::md(at));
                    if X::OBSERVED && <X::Obs as top_bus::Observer>::MD_EVENTS {
                        use top_bus::{Observer, observe as obs};
                        let (timing, status) = receipt();
                        let cause = super::scheduler::bus_cause(
                            req,
                            route,
                            timing,
                            status,
                            self.config.reverse_priority,
                        );
                        let fact = obs::ObservationFact::new(
                            obs::CLAIM_Z80_REQUEST,
                            obs::KIND_Z80_BUS_REQUEST,
                            obs::SOURCE_Z80_OWNERSHIP,
                            obs::SOURCE_Z80,
                            Time::md(at),
                            cause,
                            obs::Detail::Ownership {
                                asserted: level != 0,
                                decision: None,
                            },
                        );
                        if let Some(observer) = exec.exec.observer() {
                            observer.md_fact(fact);
                        }
                    }
                    self.state.sound_wake = Some(align(usize::from(SOUND), at.saturating_add(1)));
                }
            }
            Target::Reset if upper(req, addr) => {
                self.state.sound_reset = word & 0x100 == 0;
                self.drive_sound_reset(Time::md(at));
                audit(exec, Storage::BusControl, req, Class::Change, at, 3, result);
            }
            Target::Signature => {
                self.state.signature[(addr as usize >> 1) & 1] = word;
                audit(
                    exec,
                    Storage::BoardLatches,
                    req,
                    Class::Change,
                    at,
                    3,
                    result,
                );
            }
            Target::BootSelect if !self.firmware.is_empty() => {
                self.state.boot_internal = word & 1 == 0;
                audit(
                    exec,
                    Storage::BoardLatches,
                    req,
                    Class::Change,
                    at,
                    3,
                    result,
                );
            }
            Target::VdpData | Target::VdpStatus | Target::VdpDebug | Target::Psg => {
                audit(exec, Storage::VdpPort, req, Class::Change, at, 3, result);
            }
            _ => {}
        }
    }
}

fn observe_ram_write<X: Exec>(
    exec: &mut Execution<'_, X>,
    req: &CycleReq,
    address: u32,
    at: u64,
    storage: top_bus::MdRam,
) {
    use top_bus::{MdRam, MdRamWrite, Observer};
    let (offset, lanes, value) = match storage {
        MdRam::Work => (
            address & 0xffff,
            u8::from(upper(req, address)) << 1 | u8::from(lower(req, address)),
            if req.size == Size::Byte {
                u16::from(byte_value(req))
            } else {
                bus_word(req)
            },
        ),
        MdRam::Sound => (address & 0x1fff, 1, u16::from(byte_value(req))),
    };
    if let Some(observer) = exec.exec.observer() {
        observer.md_ram_write(MdRamWrite {
            master: req.master,
            storage,
            address: req.addr,
            offset: u16::try_from(offset).expect("physical RAM offset"),
            lanes,
            value,
            at: Time::md(at),
        });
    }
}

const fn master_mask<const N: usize>() -> u8 {
    u8::MAX >> (8 - N)
}

fn audit<X: Exec>(
    exec: &mut Execution<'_, X>,
    storage: Storage,
    req: &CycleReq,
    class: Class,
    at: u64,
    peers: u8,
    result: (u32, CycleStatus),
) {
    if exec.audit() {
        exec.storage(storage, req, class, at, peers, result);
    }
}

fn duplicate(byte: u8) -> (u16, u16) {
    (u16::from_be_bytes([byte; 2]), 0xffff)
}

// The storage door takes only the selected backing object. Board and
// device state are deliberately absent from this interface.
#[derive(Clone, Copy)]
enum StorageSample<'a> {
    Word(&'a [u8]),
    Linear(top_cart::LinearRom<'a>, &'a CycleReq, u32),
    Sound(&'a [u8]),
}

fn storage_sample(sample: StorageSample<'_>, index: usize) -> (u16, u16) {
    match sample {
        StorageSample::Word(bytes) => lanes(bytes, index),
        StorageSample::Linear(rom, req, addr) => {
            let sample = rom.read(&CycleReq { addr, ..*req });
            let shift = if req.size == Size::Byte && addr & 1 == 0 {
                8
            } else {
                0
            };
            (sample.data << shift, sample.mask << shift)
        }
        StorageSample::Sound(bytes) => (u16::from(bytes[index & 0x1fff]), 0xff),
    }
}

enum StorageChange<'a> {
    Sound(&'a mut MemBlock),
    Work(&'a mut MemBlock),
    Residue(&'a mut u16, u32),
}

fn storage_change(change: StorageChange<'_>, req: &CycleReq, addr: u32) {
    match change {
        StorageChange::Sound(block) => {
            let ok = block.set(addr as usize & 0x1fff, byte_value(req));
            debug_assert!(ok);
        }
        StorageChange::Work(block) => {
            let ok = block.set_lane(
                (addr as usize & 0xffff) / 2,
                bus_word(req),
                upper(req, addr),
                lower(req, addr),
            );
            debug_assert!(ok);
        }
        StorageChange::Residue(residue, data) => {
            let [lo, hi, ..] = data.to_le_bytes();
            *residue = u16::from_le_bytes([lo, hi]);
        }
    }
}

fn lanes(bytes: &[u8], index: usize) -> (u16, u16) {
    let index = index & !1;
    let hi = bytes.get(index).copied();
    let lo = bytes.get(index + 1).copied();
    (
        u16::from_be_bytes([hi.unwrap_or(0), lo.unwrap_or(0)]),
        u16::from_be_bytes([u8::from(hi.is_some()) * 255, u8::from(lo.is_some()) * 255]),
    )
}

pub(super) fn resources(route: Route, req: &CycleReq) -> u8 {
    let bridge = (req.master == MAIN && route.uses(Resource::Sound))
        || (req.master == SOUND && route.uses(Resource::Main));
    let board = matches!(
        route.target,
        Target::BusRequest
            | Target::Reset
            | Target::Bank
            | Target::Signature
            | Target::BootSelect
            | Target::MemoryMode
            | Target::ResetPin
    );
    let vdp = matches!(
        route.target,
        Target::VdpData | Target::VdpStatus | Target::VdpCounter | Target::VdpDebug | Target::Psg
    );
    (route.buses | (u8::from(bridge) * Resource::Bridge.bit()))
        | (u8::from(board) * Resource::Board.bit())
        | (u8::from(vdp) * Resource::Vdp.bit())
}

#[cfg(test)]
#[test]
fn board_file_schema_and_legacy_budget() {
    extern crate std;
    use top_state::file::layout;
    let row = std::format!("4d442020 4 {:016x}", layout::<Scalars<3>>());
    assert!(
        include_str!("../../../../schema.lock")
            .lines()
            .any(|line| line == row),
        "missing {row}"
    );
    assert_eq!(layout::<ScalarsV3<3>>(), 0x0907_5fb5_33b7_0195);
    let mut board = BoardState::new(
        Board::EARLY_NTSC,
        Box::default(),
        Box::default(),
        &super::RESETS,
    );
    board.state.bank_resume = 90;
    let old = ScalarsV3::from(board.state);
    let migrated = Scalars::from(old);
    assert_eq!(migrated.bank_resume, 0);
    board.state.transactions[usize::from(SOUND)] = Transaction::posted(top_bus::CycleReq {
        master: SOUND,
        addr: 0x8000,
        request: Time::md(0),
        ..top_bus::CycleReq::default()
    });
    board.state.reservations[0] = Arbiter::reserved_for_test(MAIN, 4200);
    let pending = Scalars::from(ScalarsV3::from(board.state));
    assert_eq!(pending.bank_resume, 4230);
}
