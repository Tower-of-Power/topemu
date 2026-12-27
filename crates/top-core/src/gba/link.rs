// SPDX-License-Identifier: MPL-2.0
//! Local GBA serial links (ADR-0034 D14).
//!
//! Serial timing and electrical behavior are specified in [`super::sio`].
//! The ordered seats have a shared SC and SD, with a crossed or daisy-chained
//! Normal data path. Multiplayer uses the ordered token chain in both cases.
//! Wireless seats have separate pins and a shared radio schedule.

use alloc::vec::Vec;
use core::num::NonZeroU64;
use sha2::{Digest, Sha256};
use top_bus::{
    Size,
    av::{FrameSink, PcmBatch, PixelCode, Span},
};
use top_gba::link_cable::{BAUD, Cable, FRAME_BITS, Round};
use top_gba::sio::rfu::WirelessPair;
use top_state::{MachineIdentity, MemBlock, Pod, StateError, Stateful, Synced, file};
use top_time::{DomainId, Time, civil::ClockAct};

use super::{
    GBA_BEHAVIOR_EPOCH, GbaConfig, GbaConfigError, GbaCut, GbaIdentity, GbaInputEvent, GbaLinkExt,
    InputError, OWNER, OwnerKey, RunError, SeatId, SioPins, SioSignals, System,
    board::{self, Lead, Machine, Overwritten},
    queue_seat_input,
    sio::Mode,
    state::Scalars,
};
use crate::{
    Composition, Exec, Execution, MachineOwner, Resource, ResourceTable, TableKind, static_table,
};

mod state;
pub use state::{GbaLinkFileTools, GbaLinkSlot, gba_link_layout, gba_wireless_layout};
pub use top_gba::link_cable::GbaLinkTopology;

const MAX_SEATS: usize = 4;
pub const GBA_LINK_TAG: [u8; 4] = *b"GBLK";

// Bus master IDs are local to each board. The link scheduler supplies the
// seat dimension; its execution table describes one board's resources.
static TABLE: &ResourceTable = static_table!(ResourceTable::exact::<
    { board::MASTER_COUNT },
    { Resource::Global as usize + 1 },
>(|seed| seed ^ 0x4742_4c4b_0001_0001));

pub struct GbaLinkConfig {
    pub instance: NonZeroU64,
    pub topology: GbaLinkTopology,
    pub seats: Vec<GbaConfig>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GbaLinkError {
    Topology,
    Seat(SeatId, GbaConfigError),
    State(StateError),
}

/// Stamped output delivered per seat, in timestamp order within that seat.
pub trait GbaLinkOutput {
    fn wants_pixels(&self) -> bool {
        true
    }
    fn span(&mut self, _seat: SeatId, _span: Span, _codes: &[PixelCode]) {}
    fn positioned_span(&mut self, seat: SeatId, _x: u16, span: Span, codes: &[PixelCode]) {
        self.span(seat, span, codes);
    }
    fn pcm(&mut self, _seat: SeatId, _batch: PcmBatch<'_>) {}
    fn reset(&mut self, _seat: SeatId, _at: GbaCut) {}
    /// The physical raster boundary belongs to the prefix only after its edge.
    fn field(&mut self, _seat: SeatId, _at: GbaCut, _index: u64) {}
}

impl GbaLinkOutput for () {
    fn wants_pixels(&self) -> bool {
        false
    }
}

struct SeatOutput<'a> {
    seat: SeatId,
    out: &'a mut dyn GbaLinkOutput,
}

impl FrameSink for SeatOutput<'_> {
    fn wants_pixels(&self) -> bool {
        self.out.wants_pixels()
    }

    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.out.span(self.seat, span, codes);
    }

    fn positioned_span(&mut self, x: u16, span: Span, codes: &[PixelCode]) {
        self.out.positioned_span(self.seat, x, span, codes);
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.out.pcm(self.seat, batch);
    }
}

#[derive(Clone, Copy, Pod)]
pub struct GbaLinkScalars {
    #[id(1)]
    cable: Cable,
    #[id(2)]
    seats: [Scalars; MAX_SEATS],
    #[id(3)]
    wireless: Option<WirelessPair>,
}

#[doc(hidden)]
pub struct MountedLink {
    topology: GbaLinkTopology,
    identities: Vec<GbaIdentity>,
}

pub struct GbaLinkMachine {
    seats: Vec<Machine>,
    config: MountedLink,
    cable: Cable,
    wireless: Option<WirelessPair>,
    fingerprint: [u8; 16],
    /// RAM overwritten by each seat's current lead. Empty between runs.
    undo: [Vec<Overwritten>; MAX_SEATS],
}

pub struct GbaLink;

impl MachineOwner for GbaLink {
    type Key = OwnerKey;
}

impl GbaLink {
    /// Mount every seat and its serial attachment before the first instruction.
    ///
    /// # Errors
    /// Rejects invalid topology, invalid seat media or incompatible state layout.
    pub fn power_on(config: GbaLinkConfig) -> Result<System<Self>, GbaLinkError> {
        let count = config.seats.len();
        if !config.topology.accepts(count) {
            return Err(GbaLinkError::Topology);
        }
        let cable = Cable {
            count: seat_id(count).0,
            topology: config.topology as u8,
            round: None,
        };
        let mut hash = Sha256::new();
        hash.update(GBA_LINK_TAG);
        hash.update([cable.topology, cable.count]);
        hash.update(file::layout::<Cable>().to_be_bytes());
        let wireless = (config.topology == GbaLinkTopology::Wireless).then(|| {
            let (tag, version, layout) = gba_wireless_layout();
            hash.update(tag);
            hash.update(version.to_be_bytes());
            hash.update(layout.to_be_bytes());
            WirelessPair::default()
        });
        let mut seats = Vec::with_capacity(count);
        for (i, seat) in config.seats.into_iter().enumerate() {
            let err = |error| GbaLinkError::Seat(seat_id(i), error);
            // The cable state record carries no log-port instance.
            if seat.identity.extensions_sha256 == super::log_ports::gba_log_ports_extensions() {
                return Err(err(GbaConfigError::UnsupportedDevice));
            }
            let fingerprint = seat.validate().map_err(err)?;
            hash.update(fingerprint);
            let mut board = Machine::mount(seat, fingerprint).map_err(err)?;
            board.blocks_mut(|block| {
                let mut id = block.id();
                id.path = scope(i, id.path);
                let mut scoped = MemBlock::new(id, block.class(), block.len());
                let written = scoped.write(0, block.bytes());
                debug_assert!(written);
                *block = scoped;
            });
            seats.push(board);
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        let machine = GbaLinkMachine {
            config: MountedLink {
                topology: config.topology,
                identities: seats.iter().map(|s| s.identity).collect(),
            },
            cable,
            wireless,
            fingerprint,
            seats,
            undo: Default::default(),
        };
        let mut synced = Synced::new(
            machine,
            config.instance,
            &MachineIdentity {
                fingerprint,
                behaviour_epoch: GBA_BEHAVIOR_EPOCH,
                tables: TABLE.fingerprint(),
                continuations: &[super::gba_file_layouts()[0].2],
                host_event_capacity: board::INPUT_CAPACITY * u16::from(cable.count),
            },
        )
        .map_err(GbaLinkError::State)?;
        synced.set_cut(Time::gba(0));
        Ok(System::from_synced(synced))
    }
}

impl Composition for GbaLink {
    type Machine = GbaLinkMachine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Gba;

    fn table(_: TableKind) -> &'static ResourceTable {
        TABLE
    }

    fn admits<X: Exec>(_: &Self::Machine, _: &X, _: TableKind) -> bool {
        !X::OBSERVED
    }

    fn scalar_seed(m: &Self::Machine) -> GbaLinkScalars {
        m.scalars()
    }

    fn run<X: Exec>(m: &mut Self::Machine, exec: &mut Execution<'_, X>, _: u64) {
        loop {
            m.run_quiet(exec.target(), &mut ());
            let at = m.next();
            exec.check_frontier(at.min(exec.target()));
            if at >= exec.target() {
                break;
            }
            exec.verify_cut(at);
            m.step::<false>(at, &mut ());
        }
    }
}

fn indices<const REVERSE: bool>(count: usize) -> impl Iterator<Item = usize> {
    (0..count).map(move |i| if REVERSE { count - 1 - i } else { i })
}

fn seat_id(index: usize) -> SeatId {
    SeatId(index.to_le_bytes()[0])
}

impl GbaLinkMachine {
    fn scalars(&self) -> GbaLinkScalars {
        GbaLinkScalars {
            cable: self.cable,
            wireless: self.wireless,
            seats: core::array::from_fn(|i| self.seats.get(i).unwrap_or(&self.seats[0]).scalars()),
        }
    }

    fn next(&self) -> u64 {
        let wire = self.cable.round.map_or(u64::MAX, |r| {
            self.seats[0].firmware.power.next(r.next(self.cable.count))
        });
        let next = wire.min(self.radio_deadline());
        self.seats.iter().map(Machine::next).fold(next, u64::min)
    }

    fn radio_deadline(&self) -> u64 {
        self.wireless.as_ref().map_or(u64::MAX, WirelessPair::next)
    }

    fn ready(&self) -> bool {
        self.seats
            .iter()
            .all(|seat| seat.devices.sio.mode() == Mode::Multi)
    }

    /// Compute one immutable pin vector. Low drivers win on the shared wires.
    fn levels(&self) -> [SioPins; MAX_SEATS] {
        let mut drives_low = [0; MAX_SEATS];
        let mut shared_low = 0;
        for (drive_low, seat) in drives_low.iter_mut().zip(&self.seats) {
            let drive = seat.devices.sio.drive();
            *drive_low = drive.mask.bits() & !drive.levels.bits();
            shared_low |= (*drive_low | seat.devices.sio.external_low()) & 3;
        }
        if let Some(round) = self.cable.round {
            shared_low |= 1 | (u8::from(!round.sd()) << 1);
            // The token travels on each sender's SO to the next seat's SI.
            if let Some(previous) = round.slot().checked_sub(1) {
                drives_low[previous] |= 8;
            }
        }
        core::array::from_fn(|i| {
            let Some(seat) = self.seats.get(i) else {
                return SioPins::from_bits(15);
            };
            let sio = &seat.devices.sio;
            let si_low = if i == 0 && sio.mode() == Mode::Multi {
                4
            } else if self.config.topology == GbaLinkTopology::Crossed && sio.mode() != Mode::Multi
            {
                (drives_low[i ^ 1] & 8) >> 1
            } else if let Some(previous) = i.checked_sub(1) {
                (drives_low[previous] & 8) >> 1
            } else {
                u8::from(matches!(sio.mode(), Mode::Normal8 | Mode::Normal32)) << 2
            };
            SioPins::from_bits(!(shared_low | si_low | drives_low[i] | sio.external_low()))
        })
    }

    fn resolve<const REVERSE: bool>(&mut self, edge: u64, shift: bool) -> [SioSignals; MAX_SEATS] {
        if let Some(pair) = &mut self.wireless {
            let mut signals = [SioSignals::default(); MAX_SEATS];
            for (i, seat) in self.seats.iter_mut().enumerate() {
                let running = shift && seat.sio_running(edge);
                signals[i] = pair.resolve(
                    i,
                    &mut seat.devices.sio,
                    top_time::gba::MasterCycle(seat.board.tick),
                    edge,
                    running,
                );
            }
            if !shift {
                let sockets = [0_usize, 1].map(|i| {
                    let seat = &self.seats[i];
                    (&seat.devices.sio, seat.firmware.power.waiting())
                });
                pair.settle(edge, sockets);
            }
            return signals;
        }
        if shift {
            let pins = self.levels();
            for i in indices::<REVERSE>(self.seats.len()) {
                let seat = &mut self.seats[i];
                if seat.sio_running(edge) {
                    seat.devices.sio.present(!pins[i].sc);
                }
            }
        }
        let pins = self.levels();
        let mut signals = [SioSignals::default(); MAX_SEATS];
        for i in indices::<REVERSE>(self.seats.len()) {
            let seat = &mut self.seats[i];
            let shift = shift && seat.sio_running(edge);
            signals[i] = seat.devices.sio.receive(
                top_time::gba::MasterCycle(seat.board.tick),
                pins[i],
                shift,
            );
        }
        signals
    }

    fn round_edge(&mut self, edge: u64) -> [SioSignals; MAX_SEATS] {
        let mut signals = [SioSignals::default(); MAX_SEATS];
        let Some(mut round) = self.cable.round else {
            // A child asleep at an abort reports its missed round on the
            // first live oscillator edge, with the old receive words.
            for (i, seat) in self.seats.iter_mut().enumerate() {
                if seat.devices.sio.multi_busy()
                    && seat.firmware.power.next(seat.board.tick) == edge
                {
                    signals[i] = seat.devices.sio.multi_finish(seat_id(i).0, true);
                }
            }
            return signals;
        };
        if !self.ready()
            || !self.seats[0].devices.sio.multi_busy()
            || self.seats[1..].iter().any(|seat| !seat.sio_running(edge))
        {
            return self.finish_round(edge, true);
        }
        if self.seats[0]
            .firmware
            .power
            .next(round.next(self.cable.count))
            != edge
        {
            return signals;
        }
        if !round.children_busy {
            round.children_busy = true;
            for seat in &mut self.seats[1..] {
                seat.devices.sio.multi_begin();
            }
            self.cable.round = Some(round);
            return signals;
        }
        let next = round.bit + 1;
        if next % FRAME_BITS == 0 {
            for seat in &mut self.seats {
                seat.devices.sio.multi_word(round.slot(), round.recv);
            }
            if next == self.cable.count * FRAME_BITS {
                return self.finish_round(edge, round.error);
            }
            round.send = self.seats[usize::from(next / FRAME_BITS)]
                .devices
                .sio
                .multi_send();
            round.recv = 0;
        }
        round.bit = next;
        self.cable.round = Some(round);
        self.sample_multi();
        signals
    }

    fn sample_multi(&mut self) {
        let sd = self.levels()[0].sd;
        if let Some(round) = &mut self.cable.round {
            round.sample(sd);
        }
    }

    fn finish_round(&mut self, edge: u64, error: bool) -> [SioSignals; MAX_SEATS] {
        self.cable.round = None;
        let mut signals = [SioSignals::default(); MAX_SEATS];
        for (i, seat) in self.seats.iter_mut().enumerate() {
            if seat.devices.sio.multi_busy() && seat.sio_running(edge) {
                signals[i] = seat.devices.sio.multi_finish(seat_id(i).0, error);
            }
        }
        signals
    }

    fn bus_wires(&mut self, edge: u64) -> [SioSignals; MAX_SEATS] {
        if self.wireless.is_some() {
            return [SioSignals::default(); MAX_SEATS];
        }
        let ready = self.ready();
        let can_start = ready
            && self.cable.round.is_none()
            && self
                .seats
                .iter()
                .all(|seat| seat.sio_running(edge) && !seat.devices.sio.multi_busy());
        let parent = &mut self.seats[0];
        let start = parent.devices.sio.take_multi_start();
        if let Some(baud) = start.filter(|_| can_start) {
            parent.devices.sio.multi_begin();
            // The beat may be a debugger effect off the oscillator grid.
            let local = parent.board.tick;
            let start = local.saturating_sub(u64::from(parent.firmware.power.edge(local) > edge));
            self.cable.round = Some(Round {
                start,
                baud,
                send: parent.devices.sio.multi_send(),
                ..Round::default()
            });
            self.sample_multi();
        }
        for seat in &mut self.seats {
            seat.devices.sio.multi_ready(ready);
            seat.devices.sio.take_multi_start();
        }
        if self.cable.round.is_some() && !ready {
            self.finish_round(edge, true)
        } else {
            [SioSignals::default(); MAX_SEATS]
        }
    }

    /// Run the edges before `limit` on which no seat's devices and no wire
    /// act. See `gba/quiet.rs`.
    ///
    /// Until a seat stores to an I/O register the others cannot notice it, so
    /// each seat runs ahead on its own memory. The seats with the least
    /// progress act next. When one of them is about to store, the seats ahead
    /// fall back to that edge, which all of them then take together.
    fn run_quiet(&mut self, limit: u64, out: &mut dyn GbaLinkOutput) {
        let limit = limit.min(self.radio_deadline());
        let edge = |seat: &Machine| seat.firmware.power.next(seat.board.tick);
        let first = edge(&self.seats[0]);
        if self.seats.iter().any(|seat| edge(seat) != first)
            || self.cable.round.is_none()
                && self.seats.iter().any(|seat| seat.devices.sio.multi_busy())
        {
            return;
        }
        let wire = self
            .cable
            .round
            .map_or(u64::MAX, |round| round.next(self.cable.count))
            .saturating_sub(self.seats[0].board.tick);
        let mut left = self.seats.iter().fold(wire, |left, seat| {
            left.min(seat.quiet_end(limit).saturating_sub(seat.board.tick))
        });
        if left == 0 {
            return;
        }
        let count = self.seats.len();
        let mut starts = [0; MAX_SEATS];
        let mut deadlines = [None; MAX_SEATS];
        for (i, seat) in self.seats.iter().enumerate() {
            starts[i] = seat.board.tick;
            deadlines[i] = seat.devices.cart.next_deadline();
        }
        let mut leads = [const { None }; MAX_SEATS];
        loop {
            let at = self
                .seats
                .iter()
                .zip(starts)
                .map(|(seat, start)| seat.board.tick - start)
                .min()
                .unwrap_or(left);
            if at >= left {
                break;
            }
            let behind = |seat: &Machine, i: usize| seat.board.tick == starts[i] + at;
            if (0..count).any(|i| behind(&self.seats[i], i) && self.seats[i].stores_io()) {
                self.fall_back(&starts, &leads, at);
                self.quiet_edge(out);
                break;
            }
            for i in 0..count {
                let seat = &mut self.seats[i];
                if !behind(seat, i) {
                    continue;
                }
                let end = starts[i] + left;
                self.undo[i].clear();
                let lead = seat.lead();
                if seat.advance_alone(end, &mut self.undo[i]) {
                    leads[i] = Some(lead);
                } else {
                    let (phase, _) = seat.quiet_bus(&mut SeatOutput {
                        seat: seat_id(i),
                        out,
                    });
                    seat.finish_edge(&phase, &mut None);
                }
                if !seat.stays_quiet(deadlines[i]) {
                    // The next edge needs every seat.
                    left = seat.board.tick - starts[i];
                }
            }
        }
        self.fall_back(&starts, &leads, left);
        for (i, seat) in self.seats.iter_mut().enumerate() {
            seat.settle(&mut SeatOutput {
                seat: seat_id(i),
                out,
            });
        }
    }

    /// Take the seats that ran past `at` back to it.
    fn fall_back(&mut self, starts: &[u64; MAX_SEATS], leads: &[Option<Lead>; MAX_SEATS], at: u64) {
        for (i, seat) in self.seats.iter_mut().enumerate() {
            let end = starts[i] + at;
            if seat.board.tick > end {
                if let Some(lead) = &leads[i] {
                    seat.fall_back(lead, &mut self.undo[i], end);
                }
            }
        }
    }

    /// One bus edge of every seat, with the wires but no other device.
    fn quiet_edge(&mut self, out: &mut dyn GbaLinkOutput) {
        // Sample before HALTCNT can gate the anchor's oscillator. Other
        // sockets can arm a reverse clock on this very same edge.
        let anchor = &self.seats[0];
        let edge = anchor.firmware.power.edge(anchor.board.tick);
        let mut phases = [const { None }; MAX_SEATS];
        for (i, seat) in self.seats.iter_mut().enumerate() {
            let mut out = SeatOutput {
                seat: seat_id(i),
                out,
            };
            phases[i] = Some(seat.quiet_bus(&mut out).0);
        }
        let round = self.bus_wires(edge);
        let writes = self.resolve::<false>(edge, false);
        for (i, seat) in self.seats.iter_mut().enumerate() {
            if let Some(phase) = &phases[i] {
                seat.post_sio(edge, combine(round[i], writes[i]), phase.oscillator);
                seat.finish_edge(phase, &mut None);
            }
        }
    }

    fn step<const REVERSE: bool>(&mut self, edge: u64, out: &mut dyn GbaLinkOutput) {
        let count = self.seats.len();
        let mut cart_irqs = [0; MAX_SEATS];
        for i in indices::<REVERSE>(count) {
            let seat = &mut self.seats[i];
            if seat.resets_at(edge) {
                if let Some(pair) = &mut self.wireless {
                    pair.reset(i);
                }
                out.reset(seat_id(i), GbaCut::new(edge));
            }
            let (_, cart_irq) = seat.begin_edge(
                edge,
                &mut SeatOutput {
                    seat: seat_id(i),
                    out,
                },
                false,
            );
            cart_irqs[i] = cart_irq;
        }
        if let Some(pair) = &mut self.wireless {
            pair.advance(edge);
        }
        let input = self.resolve::<REVERSE>(edge, true);
        let round = self.round_edge(edge);
        let mut clocked = false;
        for i in indices::<REVERSE>(count) {
            clocked |= self.seats[i].stage_sio_clock(edge);
        }
        let scheduled = self.resolve::<REVERSE>(edge, clocked);
        let mut phases = [const { None }; MAX_SEATS];
        for i in indices::<REVERSE>(count) {
            let seat = &mut self.seats[i];
            let mut output = SeatOutput {
                seat: seat_id(i),
                out,
            };
            let field = seat.board.fields;
            phases[i] = Some(seat.bus_phase(
                edge,
                &mut output,
                combine(input[i], combine(round[i], scheduled[i])),
                cart_irqs[i],
                &mut None,
                None,
            ));
            if seat.board.fields != field {
                out.field(seat_id(i), GbaCut::new(edge), seat.board.fields);
            }
        }
        let round = self.bus_wires(edge);
        let writes = self.resolve::<REVERSE>(edge, false);
        for i in indices::<REVERSE>(count) {
            if let Some(phase) = phases[i].as_ref() {
                let seat = &mut self.seats[i];
                seat.post_sio(edge, combine(round[i], writes[i]), phase.oscillator);
                seat.finish_edge(phase, &mut None);
            }
        }
    }
}

fn combine(a: SioSignals, b: SioSignals) -> SioSignals {
    SioSignals {
        serial_irq: a.serial_irq || b.serial_irq,
        gpio_si_wake: a.gpio_si_wake || b.gpio_si_wake,
    }
}

fn scope(index: usize, path: [u8; 4]) -> [u8; 4] {
    [b'A' + seat_id(index).0, path[1], path[2], path[3]]
}

/// Retained anchor of one host slice, including its original STOP ceiling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GbaLinkSlice {
    start: GbaCut,
    ceiling: GbaCut,
    field: u64,
}

impl GbaLinkExt for System<GbaLink> {
    fn new_gba_link(config: GbaLinkConfig) -> Result<Self, GbaLinkError> {
        GbaLink::power_on(config)
    }

    fn gba_link_cut(&self) -> GbaCut {
        GbaCut::new(self.cut().edge)
    }

    fn gba_link_identities(&self) -> &[GbaIdentity] {
        &self.machine().config.identities
    }

    fn gba_link_backup(&self, seat: SeatId) -> Option<&[u8]> {
        let board = self.machine().seats.get(usize::from(seat.0))?;
        let cart = board.devices.cart.0.as_ref()?;
        Some(cart.backup_bytes())
    }

    fn gba_link_fingerprint(&self) -> [u8; 16] {
        self.machine().fingerprint
    }

    fn gba_link_last_input_seq(&self, seat: SeatId) -> Option<u64> {
        let board = self.machine().seats.get(usize::from(seat.0))?;
        board.board.last_input.map(|input| input.seq)
    }

    fn gba_link_rtc(&self, seat: SeatId) -> Option<super::cart::RtcSeed> {
        let board = self.machine().seats.get(usize::from(seat.0))?;
        board.devices.cart.rtc_at(self.gba_link_cut())
    }

    fn gba_link_change_clock(&mut self, seat: SeatId, act: ClockAct) -> Result<(), InputError> {
        let cut = self.gba_link_cut();
        self.access(&OWNER).admit_with(
            |_| InputError::OutsideTimeline,
            |m| {
                let board = m.seats.get_mut(usize::from(seat.0));
                let board = board.ok_or(InputError::WrongSeat)?;
                board
                    .devices
                    .cart
                    .change_clock(cut, act)
                    .then_some(())
                    .ok_or(InputError::UnsupportedInput)
            },
        )
    }

    fn gba_link_peek(&self, seat: SeatId, addr: u32, width: Size) -> Option<u32> {
        let board = self.machine().seats.get(usize::from(seat.0))?;
        Some(board.peek(self.gba_link_cut(), addr, width))
    }

    fn queue_gba_link_input(&mut self, input: GbaInputEvent) -> Result<(), InputError> {
        let cut = self.gba_link_cut();
        self.access(&OWNER).admit_with(
            |_| InputError::OutsideTimeline,
            |machine| {
                let seat = machine
                    .seats
                    .get_mut(usize::from(input.seat.0))
                    .ok_or(InputError::WrongSeat)?;
                queue_seat_input(seat, cut, input)
            },
        )
    }

    fn run_gba_link(
        &mut self,
        target: GbaCut,
        out: &mut dyn GbaLinkOutput,
    ) -> Result<GbaCut, RunError> {
        check_target(self, target)?;
        Ok(advance(self, target, None, GbaCut::new(u64::MAX), out).0)
    }

    fn run_gba_link_slice(&mut self, out: &mut dyn GbaLinkOutput) -> Result<GbaCut, RunError> {
        let slice = self.gba_link_slice();
        self.run_gba_link_slice_prefix(slice, slice.ceiling, out)
            .map(|(cut, _)| cut)
    }

    fn gba_link_anchor_picture(&self) -> (u64, bool) {
        let anchor = &self.machine().seats[0];
        let edge = self.gba_link_cut().edge();
        let boundary = anchor
            .firmware
            .power
            .next(anchor.devices.ppu.next_field_edge().0);
        (
            anchor.board.fields,
            edge == boundary && !anchor.resets_at(edge),
        )
    }

    fn gba_link_slice(&self) -> GbaLinkSlice {
        let start = self.gba_link_cut();
        let ceiling = GbaCut::new(start.edge().saturating_add(board::reference(board::FIELD)));
        let anchor = &self.machine().seats[0];
        let boundary = anchor
            .firmware
            .power
            .next(anchor.devices.ppu.next_field_edge().0);
        let field = anchor.board.fields
            + u64::from(boundary == start.edge() && !anchor.resets_at(boundary));
        GbaLinkSlice {
            start,
            ceiling,
            field,
        }
    }

    fn run_gba_link_slice_prefix(
        &mut self,
        slice: GbaLinkSlice,
        limit: GbaCut,
        out: &mut dyn GbaLinkOutput,
    ) -> Result<(GbaCut, bool), RunError> {
        let current = self.gba_link_cut();
        check_target(self, limit)?;
        if current < slice.start || current > slice.ceiling {
            return Err(RunError::PastCut);
        }
        Ok(advance(self, slice.ceiling, Some(slice.field), limit, out))
    }
}

/// Refuse a provisional machine and a target before the published cut.
fn check_target(system: &System<GbaLink>, target: GbaCut) -> Result<(), RunError> {
    system.state().canonical()?;
    if target < system.gba_link_cut() {
        return Err(RunError::PastCut);
    }
    Ok(())
}

/// Run to the limit or to the target: the ceiling, or the next field edge of
/// the anchor seat when that comes first. Reports whether the target was hit.
fn advance(
    system: &mut System<GbaLink>,
    ceiling: GbaCut,
    anchor_field: Option<u64>,
    limit: GbaCut,
    out: &mut dyn GbaLinkOutput,
) -> (GbaCut, bool) {
    let mut access = system.access(&OWNER);
    let mut pass = access.begin_pass();
    let machine = pass.machine_mut();
    let (cut, reached) = loop {
        let anchor = &machine.seats[0];
        let boundary = anchor
            .firmware
            .power
            .next(anchor.devices.ppu.next_field_edge().0);
        let target = if anchor_field == Some(anchor.board.fields) && !anchor.resets_at(boundary) {
            ceiling.edge().min(boundary)
        } else {
            ceiling.edge()
        };
        let end = limit.edge().min(target);
        machine.run_quiet(end, out);
        let edge = machine.next();
        if edge >= end {
            break (GbaCut::new(end), end == target);
        }
        machine.step::<false>(edge, out);
    };
    pass.commit(cut.into());
    (cut, reached)
}

#[cfg(test)]
mod tests;
