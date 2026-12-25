// SPDX-License-Identifier: MPL-2.0
//! Four-seat Game Boy assembly for the DMG-07 adapter.
//!
//! The hardware specification and hub implementation live in `top_gb::dmg07`.

use core::{convert::Infallible, num::NonZeroU64};

use sha2::{Digest, Sha256};
use top_bus::av::{Level, PcmBatch};
use top_state::{
    Form, Get, MachineIdentity, MemBlock, Pod, Put, Scratch, StateError, Stateful, Synced,
};
use top_time::{DomainId, GbTimebase, Time, civil::ClockAct};

use super::{
    Gb, GbCart, GbFrameBoundary, GbInput, GbParameters, GbQuadExt, GbScalars, KEY, Machine,
    pair::{
        GbPairLcd, Panel, PanelState, SeatPanelOutput, describe, hash_scalar, panel_buffers,
        panel_lcd, queue_input, scoped_copy, seat_path, step_seat,
    },
};
use crate::{
    Composition, Exec, Execution, MachineOwner, Play, ResourceTable, RunOutcome, SubmitError,
    System, TableKind,
};

use top_gb::dmg07::{DEADLINE_NONE, HubControl, WireDelivery};
pub use top_gb::dmg07::{
    DMG07_BIT_TICKS, DMG07_BYTE_TICKS, DMG07_PING_BYTE_GAP_TICKS, DMG07_PING_DEFAULT_GAP_TICKS,
    Dmg07Hub, Dmg07Phase, GbQuadSeat, tx_byte_gap_ticks, tx_packet_gap_ticks,
};
pub use top_gb::link::LINK_DELAY_TICKS;

pub const QUAD_DELIVERY_TICKS: u64 = GbTimebase::FIELD;
const FILE_HEADER: &[u8; 6] = b"GB4P\x00\x01";
/// Initial cable attachment. Live changes are part of the hub snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Dmg07Options {
    /// Low four bits select the initially attached cables, in seat order.
    /// Bits for absent seats are ignored.
    pub attached: u8,
}

impl Default for Dmg07Options {
    fn default() -> Self {
        Self { attached: 0x0f }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbQuadIdentity {
    /// The boot digest is included in each occupied seat's parameters.
    pub seats: [Option<(GbParameters, [u8; 32])>; 4],
    pub options: Dmg07Options,
    pub behaviour_epoch: u32,
    pub schema: u64,
    pub fingerprint: [u8; 16],
}

/// Output from an exclusive advance. Clock callbacks observe delivery time.
pub trait GbQuadOutput {
    fn pcm(&mut self, _seat: GbQuadSeat, _batch: PcmBatch<'_>) {}
    fn picture(&mut self, _seat: GbQuadSeat, _boundary: GbFrameBoundary, _pixels: &[u8]) {}
    fn clock(&mut self, _seat: GbQuadSeat, _at: u64, _to_seat: bool, _from_seat: bool) {}
}

impl GbQuadOutput for () {}

impl<O: GbQuadOutput> SeatPanelOutput<GbQuadSeat> for O {
    fn pcm(&mut self, seat: GbQuadSeat, batch: PcmBatch<'_>) {
        GbQuadOutput::pcm(self, seat, batch);
    }

    fn picture(&mut self, seat: GbQuadSeat, boundary: GbFrameBoundary, pixels: &[u8]) {
        GbQuadOutput::picture(self, seat, boundary, pixels);
    }
}

/// A seeded optional scalar slot. In the positional format, empty seats have
/// fixed-width zero padding and can only decode another empty slot.
#[derive(Clone, Copy)]
struct SeatScalars(Option<GbScalars>);

impl Pod for SeatScalars {
    const WIRE_LEN: usize = 1 + GbScalars::WIRE_LEN;

    fn put<W: Put>(&self, w: &mut W) {
        if let Some(scalars) = self.0 {
            true.put(w);
            scalars.put(w);
        } else {
            w.put(&[0; Self::WIRE_LEN]);
        }
    }

    fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        match (r.get::<1>()?, &mut self.0) {
            ([1], Some(scalars)) => scalars.get(r),
            ([0], None) if r.get::<{ GbScalars::WIRE_LEN }>()? == [0; GbScalars::WIRE_LEN] => {
                Ok(())
            }
            _ => Err(StateError::InvalidScalar),
        }
    }

    fn describe<W: Put>(w: &mut W) {
        bool::describe(w);
        GbScalars::describe(w);
    }
}

#[derive(Clone, Copy, Pod)]
struct AdapterState {
    #[id(1)]
    hub: Dmg07Hub,
    #[id(2)]
    panels: [PanelState; 4],
}

#[derive(Clone, Copy, Pod)]
pub struct GbQuadScalars {
    #[id(1)]
    adapter: AdapterState,
    #[id(2)]
    boards: [SeatScalars; 4],
}

pub enum GbQuad {}

pub struct GbQuadMachine {
    boards: [Option<Machine>; 4],
    config: [Option<GbParameters>; 4],
    options: Dmg07Options,
    hub: Dmg07Hub,
    panels: [PanelState; 4],
    pictures: [Option<[MemBlock; 2]>; 4],
}

impl GbQuadMachine {
    fn scalars(&self) -> GbQuadScalars {
        GbQuadScalars {
            adapter: AdapterState {
                hub: self.hub,
                panels: self.panels,
            },
            boards: self
                .boards
                .each_ref()
                .map(|board| SeatScalars(board.as_ref().map(Machine::scalars))),
        }
    }

    fn advance<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        from: u64,
        out: &mut impl GbQuadOutput,
    ) {
        let mut previous = from;
        let mut rtc = from.saturating_sub(1);
        loop {
            let deadlines = self.boards.each_ref().map(|board| {
                board
                    .as_ref()
                    .map_or(DEADLINE_NONE, Machine::next_event_tick)
            });
            let at = deadlines.into_iter().fold(self.hub.deadline(), u64::min);
            let to = at.min(exec.stop_at());
            let through = if at < exec.stop_at() {
                to
            } else {
                to.saturating_sub(1)
            };
            for board in self.boards.iter_mut().flatten() {
                board.cart.tick_rumble(to - previous);
                board.cart.tick_rtc(through.saturating_sub(rtc));
            }
            if at >= exec.stop_at() {
                break;
            }
            previous = at;
            rtc = at;
            exec.verify_cut(at);
            self.step(at, deadlines.map(|deadline| deadline == at), exec, out);
        }
        for (i, (board, buffers)) in self.boards.iter_mut().zip(&mut self.pictures).enumerate() {
            if let (Some(board), Some(buffers)) = (board, buffers) {
                let mut panel = Panel {
                    seat: GbQuadSeat::ALL[i],
                    state: &mut self.panels[i],
                    buffers,
                    outward: out,
                };
                board.advance_audio(exec.stop_at(), false, &mut panel);
            }
        }
    }

    fn step<X: Exec>(
        &mut self,
        at: u64,
        due: [bool; 4],
        exec: &mut Execution<'_, X>,
        out: &mut impl GbQuadOutput,
    ) {
        for (i, (board, buffers)) in self.boards.iter_mut().zip(&mut self.pictures).enumerate() {
            if due[i]
                && let (Some(board), Some(buffers)) = (board, buffers)
            {
                let mut panel = Panel {
                    seat: GbQuadSeat::ALL[i],
                    state: &mut self.panels[i],
                    buffers,
                    outward: out,
                };
                panel.prepare(board, exec, at);
            }
        }
        self.hub.apply_control(at);
        self.deliver(at, out);
        for (i, (board, buffers)) in self.boards.iter_mut().zip(&mut self.pictures).enumerate() {
            if due[i]
                && let (Some(board), Some(buffers)) = (board, buffers)
            {
                let mut panel = Panel {
                    seat: GbQuadSeat::ALL[i],
                    state: &mut self.panels[i],
                    buffers,
                    outward: out,
                };
                let _ = step_seat(board, at, exec, &mut panel);
            }
        }
        self.hub.step(at);
    }

    fn deliver(&mut self, at: u64, out: &mut impl GbQuadOutput) {
        if self.hub.wire_at != at {
            return;
        }
        let Some(wire) = self.hub.wire_queue.take() else {
            return;
        };
        self.hub.wire_at = DEADLINE_NONE;
        let mut rx = 0;
        for seat in GbQuadSeat::ALL {
            let i = seat as usize;
            let mask = seat.mask();
            if wire.replies & mask != 0 {
                self.hub.shift_in[i] = (self.hub.shift_in[i] << 1) | u8::from(wire.rx & mask != 0);
            }
            if wire.clock & mask != 0
                && let Some(board) = &mut self.boards[i]
            {
                let incoming = wire.tx & mask != 0;
                let outgoing =
                    board
                        .serial
                        .clock_external_bit(incoming)
                        .is_some_and(|(bit, irq)| {
                            if irq {
                                board.board.if_reg |= 0x08;
                            }
                            bit
                        });
                rx |= u8::from(outgoing) << i;
                out.clock(seat, at, incoming, outgoing);
            }
        }
        if wire.clock != 0 {
            self.hub.stage_wire(
                at,
                WireDelivery {
                    replies: wire.clock,
                    rx,
                    ..WireDelivery::default()
                },
            );
        }
    }
}

impl Stateful for GbQuadMachine {
    type Scalars = GbQuadScalars;
    type Config = [Option<GbParameters>; 4];
    const CHUNK: [u8; 4] = *b"GB4P";
    const VERSION: u16 = 1;

    fn config(&self) -> &Self::Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, src: &Self::Scalars) {
        for (board, state) in self.boards.iter_mut().zip(src.boards) {
            if let (Some(board), SeatScalars(Some(scalars))) = (board, state) {
                board.load_scalars(&scalars);
            }
        }
        self.hub = src.adapter.hub;
        self.panels = src.adapter.panels;
    }

    fn describe_instances<W: Put>(w: &mut W) {
        describe::<AdapterState, _>(w, [0; 4], Self::CHUNK, Self::VERSION);
        for i in 0..4 {
            top_state::describe_instance::<Machine, _>([seat_path(i), 0, 0, 0], w);
        }
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        Self::describe_instances(w);
        self.config.each_ref().map(Option::is_some).put(w);
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Self::Scalars, mut f: F) {
        hash_scalar(&mut f, [0; 4], Self::CHUNK, &s.adapter);
        for (i, state) in s.boards.iter().enumerate() {
            if let Some(board) = &state.0 {
                hash_scalar(&mut f, [seat_path(i), 0, 0, 0], Machine::CHUNK, board);
            }
        }
    }

    fn validate(s: &Self::Scalars, config: &Self::Config) -> Result<(), StateError> {
        let mut occupied = 0;
        for seat in GbQuadSeat::ALL {
            let i = seat as usize;
            let panel = s.adapter.panels[i];
            match (s.boards[i].0.as_ref(), config[i].as_ref()) {
                (Some(board), Some(params)) if panel.x <= 160 => {
                    Machine::validate(board, params)?;
                    occupied |= seat.mask();
                }
                (None, None) if panel.x == 0 && !panel.picture => {}
                _ => return Err(StateError::InvalidScalar),
            }
        }
        if occupied & 1 == 0 || !s.adapter.hub.valid(occupied) {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(s: &Self::Scalars, config: &Self::Config, cut: Time) -> Result<(), StateError> {
        Self::validate(s, config)?;
        let hub = &s.adapter.hub;
        let index = s.boards[0]
            .0
            .as_ref()
            .ok_or(StateError::InvalidScalar)?
            .mixer
            .index;
        if hub.packet_start_at > cut.edge
            || hub.next_edge_at < cut.edge
            || hub.wire_queue.is_some() && hub.wire_at != cut.edge
            || hub.control.is_some_and(|control| control.at != cut.edge)
            || u128::from(index) != (u128::from(cut.edge) * 375).saturating_sub(1) / 131_072
        {
            return Err(StateError::InvalidScalar);
        }
        for (state, params) in s.boards.iter().zip(config) {
            if let (Some(board), Some(params)) = (&state.0, params) {
                Machine::validate_timing(board, params, cut)?;
                if board.mixer.index != index {
                    return Err(StateError::InvalidScalar);
                }
            }
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        for (board, buffers) in self.boards.iter().zip(&self.pictures) {
            if let (Some(board), Some(buffers)) = (board, buffers) {
                board.blocks(&mut f);
                buffers.iter().for_each(&mut f);
            }
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        for (board, buffers) in self.boards.iter_mut().zip(&mut self.pictures) {
            if let (Some(board), Some(buffers)) = (board, buffers) {
                board.blocks_mut(&mut f);
                buffers.iter_mut().for_each(&mut f);
            }
        }
    }
}

static QUAD_TABLE: ResourceTable =
    ResourceTable::exact::<1, { crate::Resource::Global as usize + 1 }>(|seed| {
        top_state::xxh64(seed, b"GB/four-seat/dmg07/one-tick-link/v1")
    });

impl Composition for GbQuad {
    type Machine = GbQuadMachine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Gb;

    fn table(_: TableKind) -> &'static ResourceTable {
        &QUAD_TABLE
    }

    fn reference_bounds(_: &GbQuadMachine, from: Time, target: Time) -> Option<(u64, u64)> {
        GbTimebase.reference_bounds(from, target)
    }

    fn scalar_seed(m: &GbQuadMachine) -> GbQuadScalars {
        m.scalars()
    }

    fn run<X: Exec>(m: &mut GbQuadMachine, exec: &mut Execution<'_, X>, from: u64) {
        m.advance(exec, from, &mut ());
    }
}

impl MachineOwner for GbQuad {
    type Key = super::owner::Key;
}

fn check_input_time(system: &System<GbQuad>, at: Time) -> Result<(), SubmitError> {
    if !GbTimebase.is_live(at) {
        return Err(SubmitError::Invalid);
    }
    if at.edge < system.cut().edge {
        return Err(SubmitError::Past);
    }
    system.state().canonical().map_err(|_| SubmitError::Invalid)
}

impl GbQuadExt for System<GbQuad> {
    const PRESERVES_STATE_ON_LOAD_FAILURE: bool = true;

    fn gb_quad_from_seats(
        seats: [Option<System<Gb>>; 4],
        mut options: Dmg07Options,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        if seats[0].is_none() || options.attached & !0x0f != 0 {
            return Err(StateError::InvalidScalar);
        }
        let mut occupied = 0;
        for seat in GbQuadSeat::ALL {
            if let Some(system) = &seats[seat as usize] {
                system.state().canonical()?;
                if system.cut() != Time::gb(0) {
                    return Err(StateError::InvalidScalar);
                }
                occupied |= seat.mask();
            }
        }
        options.attached &= occupied;
        let mut boards = seats.map(|seat| {
            seat.map(|system| {
                system
                    .into_machine(&KEY)
                    .expect("seat checked as canonical")
            })
        });
        let mut digest = Sha256::new();
        digest.update(b"GB four-seat DMG-07 v1");
        digest.update([occupied, options.attached]);
        for (i, board) in boards.iter_mut().enumerate() {
            if let Some(board) = board {
                digest.update(board.fingerprint(super::state::POLICY, &[]));
                board.blocks_mut(|block| *block = scoped_copy(i, block));
            }
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&digest.finalize()[..16]);
        let config = boards
            .each_ref()
            .map(|board| board.as_ref().map(|board| board.parameters));
        let pictures = core::array::from_fn(|i| boards[i].as_ref().map(|_| panel_buffers(i)));
        let mut machine = Synced::new(
            GbQuadMachine {
                boards,
                config,
                options,
                hub: Dmg07Hub::new(options.attached, 0),
                panels: [PanelState::ZERO; 4],
                pictures,
            },
            instance,
            &MachineIdentity {
                fingerprint,
                behaviour_epoch: super::state::BEHAVIOUR_EPOCH,
                tables: QUAD_TABLE.fingerprint(),
                continuations: &[],
                host_event_capacity: u16::try_from(4 * super::HOST_EVENT_SLOTS + 1)
                    .unwrap_or_default(),
            },
        )?;
        machine.set_cut(Time::gb(0));
        Ok(Self::from_synced(machine))
    }

    fn gb_quad_identity(&self) -> GbQuadIdentity {
        let m = self.machine();
        GbQuadIdentity {
            seats: m
                .boards
                .each_ref()
                .map(|board| board.as_ref().map(|b| (b.parameters, b.medium.hash))),
            options: m.options,
            behaviour_epoch: self.behaviour_epoch(),
            schema: self.state().schema_digest(),
            fingerprint: self.state().identity_fingerprint(),
        }
    }

    fn gb_quad_boot_image(&self, seat: GbQuadSeat) -> Option<&[u8]> {
        self.machine().boards[seat as usize].as_ref()?.boot.image()
    }

    fn gb_quad_hub(&self) -> &Dmg07Hub {
        &self.machine().hub
    }

    fn gb_quad_lcd(&self, seat: GbQuadSeat) -> Option<GbPairLcd<'_>> {
        let m = self.machine();
        let i = seat as usize;
        let board = m.boards[i].as_ref()?;
        Some(panel_lcd(
            m.panels[i],
            m.pictures[i].as_ref()?,
            board.ppu.line,
        ))
    }

    fn gb_quad_pcm_positions(&self) -> [Option<u64>; 4] {
        self.machine()
            .boards
            .each_ref()
            .map(|board| board.as_ref().map(|board| board.mixer.index))
    }

    fn gb_quad_cart(&self, seat: GbQuadSeat) -> Option<&GbCart> {
        match &self.machine().boards[seat as usize] {
            Some(board) => Some(&board.cart),
            None => None,
        }
    }

    fn gb_quad_change_clock(&mut self, seat: GbQuadSeat, act: ClockAct) -> Result<(), SubmitError> {
        self.access(&KEY).admit_with(
            |_| SubmitError::Invalid,
            |m| {
                m.boards[seat as usize]
                    .as_mut()
                    .is_some_and(|board| board.cart.change_clock(act))
                    .then_some(())
                    .ok_or(SubmitError::Invalid)
            },
        )
    }

    fn gb_quad_confirm_saved(&mut self, seat: GbQuadSeat, generation: u64) -> bool {
        self.access(&KEY).with_auxiliary(|m| {
            m.boards[seat as usize]
                .as_mut()
                .is_some_and(|board| board.cart.confirm_saved(generation))
        })
    }

    fn gb_quad_rumble(&self, seat: GbQuadSeat) -> Option<Level> {
        self.gb_quad_cart(seat)?.rumble_level(u32::from(seat as u8))
    }

    fn gb_quad_peek(&self, seat: GbQuadSeat, addr: u16) -> Option<u8> {
        self.machine().boards[seat as usize]
            .as_ref()
            .map(|board| board.peek(addr, self.cut().edge))
    }

    fn gb_quad_set_cable(&mut self, seat: GbQuadSeat, attached: bool) -> Result<(), StateError> {
        self.state().canonical()?;
        let at = self.cut().edge;
        if self.machine().boards[seat as usize].is_none() {
            return Err(StateError::InvalidScalar);
        }
        self.access(&KEY).drive(|m| {
            let control = m.hub.control.get_or_insert(HubControl {
                at,
                attached: m.hub.port_attached,
                reset: false,
            });
            if attached {
                control.attached |= seat.mask();
            } else {
                // An unplug and replug admitted at the same tick still loses power.
                control.reset |= seat == GbQuadSeat::A && control.attached & seat.mask() != 0;
                control.attached &= !seat.mask();
            }
        });
        Ok(())
    }

    fn gb_quad_submit(
        &mut self,
        seat: GbQuadSeat,
        at: Time,
        input: GbInput,
    ) -> Result<(), SubmitError> {
        check_input_time(self, at)?;
        if self.machine().boards[seat as usize].is_none() {
            return Ok(());
        }
        self.access(&KEY).admit_with(
            |_| SubmitError::Invalid,
            |m| {
                m.boards[seat as usize].as_mut().map_or(Ok(()), |board| {
                    queue_input(&mut board.board.events, at.edge, input)
                })
            },
        )
    }

    fn gb_quad_reset(&mut self) -> Result<(), SubmitError> {
        let at = self.cut();
        check_input_time(self, at)?;
        self.access(&KEY).admit_with(
            |_| SubmitError::Invalid,
            |m| {
                if m.boards
                    .iter()
                    .flatten()
                    .any(|board| board.board.events.last().is_some_and(|e| e.at.is_some()))
                {
                    return Err(SubmitError::Full);
                }
                for board in m.boards.iter_mut().flatten() {
                    queue_input(&mut board.board.events, at.edge, GbInput::Reset)?;
                }
                let control = m.hub.control.get_or_insert(HubControl {
                    at: at.edge,
                    attached: m.hub.port_attached,
                    reset: false,
                });
                control.reset = true;
                Ok(())
            },
        )
    }

    fn gb_quad_next_cut(&self) -> Time {
        let start = self.cut().edge / QUAD_DELIVERY_TICKS * QUAD_DELIVERY_TICKS;
        Time::gb(
            start
                .saturating_add(QUAD_DELIVERY_TICKS)
                .min(GbTimebase::HORIZON - 1),
        )
    }

    fn gb_quad_run(
        &mut self,
        exec: &mut Play,
        horizon: Time,
        out: &mut impl GbQuadOutput,
    ) -> RunOutcome<Infallible> {
        let from = self.cut();
        if GbQuad::reference_bounds(self.machine(), from, horizon).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if let Err(error) = self.state().canonical() {
            return RunOutcome::StateError(error);
        }
        let target = Time::gb(horizon.edge.min(self.gb_quad_next_cut().edge));
        if target != from {
            let mut access = self.access(&KEY);
            let mut pass = access.begin_pass();
            let mut run = Execution::new_reference(exec, target, &QUAD_TABLE);
            pass.machine_mut().advance(&mut run, from.edge, out);
            pass.commit(target);
        }
        RunOutcome::Reached(target)
    }

    fn gb_quad_state_len(&self) -> usize {
        FILE_HEADER.len() + self.gb_quad_positional_len() + 8
    }

    fn gb_quad_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<GbQuadMachine>,
    ) -> Result<(), StateError> {
        if out.len() != self.gb_quad_state_len() {
            return Err(StateError::Layout);
        }
        let (body, trailer) = out.split_at_mut(out.len() - 8);
        body[..FILE_HEADER.len()].copy_from_slice(FILE_HEADER);
        top_state::encode(
            self.state(),
            Form::Positional,
            &mut body[FILE_HEADER.len()..],
            scratch,
        )?;
        trailer.copy_from_slice(&top_state::xxh64(0, body).to_be_bytes());
        Ok(())
    }

    fn gb_quad_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<GbQuadMachine>,
    ) -> Result<(), StateError> {
        if input.len() != self.gb_quad_state_len() {
            return Err(StateError::Layout);
        }
        let (body, trailer) = input.split_at(input.len() - 8);
        if trailer != top_state::xxh64(0, body).to_be_bytes() {
            return Err(StateError::Envelope);
        }
        let payload = body.strip_prefix(FILE_HEADER).ok_or(StateError::Envelope)?;
        self.gb_quad_restore(payload, scratch)
    }

    fn gb_quad_positional_len(&self) -> usize {
        top_state::size_bound(self.state())
    }

    fn gb_quad_restore(
        &mut self,
        image: &[u8],
        scratch: &mut Scratch<GbQuadMachine>,
    ) -> Result<(), StateError> {
        if image.len() != self.gb_quad_positional_len() {
            return Err(StateError::Layout);
        }
        self.access(&KEY).replace_state(|machine| {
            top_state::decode_checked(
                machine,
                Form::Positional,
                image,
                scratch,
                GbQuadMachine::validate_cut,
            )
        })
    }
}
