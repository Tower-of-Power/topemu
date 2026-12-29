// SPDX-License-Identifier: MPL-2.0
//! Two Lynx boards on the shared `ComLynx` wire (ADR-0027 §7).
//! The digital wire uses the ideal open-collector model in U-2263 and U-2264.
//! Both receivers see the same Phase-0 level. Drive changes from either board
//! take effect on the wire at the next tick.

use alloc::{boxed::Box, vec::Vec};
use core::{convert::Infallible, num::NonZeroU64};

use sha2::{Digest, Sha256};
use top_bus::{
    Observer,
    av::{AudioSink, PcmBatch, PixelCode},
};
use top_mikey::LcdPixel;
use top_state::{
    Form, Get, MachineIdentity, MemBlock, MemClass, MemId, Pod, Put, Scratch, Slot, StateError,
    Stateful, Synced,
    file::{
        self, Directory, Error, FileMachine, Identity, IdentityField, LoadReport, MediaPolicy,
        Medium, PowerOn, Schema, Visitor,
    },
};
use top_time::{DomainId, LynxTimebase, Time};

use super::{
    FIELD_MAX, LYNX_HEIGHT, LYNX_PIXEL_BLANK, LYNX_WIDTH, Lynx, LynxDurableSnapshot, LynxInput,
    Machine,
    board::HOST_SLOTS,
    lynx_gbr_pixel,
    state::{LynxScalars, Parameters, seat_path},
};
use crate::{
    Inspect, Play, Rewind, RuleMatch, RunOutcome, SubmitError, System,
    exec::{
        Composition, DebugHistory, Exec, Execution, Pass, Resource, ResourceTable, RunMark,
        TableKind, flatten, site_order, take_ties,
    },
};

const PAIR_SEATS: usize = 2;
const MAX_SEATS: usize = LynxSeat::ALL.len();
const PANEL_BYTES: usize = LYNX_WIDTH * LYNX_HEIGHT * 2;
const PANEL_PATH: [u8; 4] = [9, 0, 0, 0];
const POLICY: &[u8] = b"Lynx/ComLynx/link-v1";
const ROOT: [u8; 4] = [0; 4];
static PAIR_TABLE: ResourceTable =
    ResourceTable::exact::<4, { Resource::Global as usize + 1 }>(|seed| {
        top_state::xxh64(seed, POLICY)
    });
static TABLE: ResourceTable =
    ResourceTable::exact::<8, { Resource::Global as usize + 1 }>(|seed| {
        top_state::xxh64(seed, POLICY)
    });

fn link_table(seats: usize) -> &'static ResourceTable {
    if seats == PAIR_SEATS {
        &PAIR_TABLE
    } else {
        &TABLE
    }
}

fn cable_mask(count: usize) -> u8 {
    u8::MAX >> (MAX_SEATS - count)
}

/// A zero-based seat on a local `ComLynx` link.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum LynxSeat {
    #[default]
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
}

impl LynxSeat {
    pub const ALL: [Self; 8] = [
        Self::A,
        Self::B,
        Self::C,
        Self::D,
        Self::E,
        Self::F,
        Self::G,
        Self::H,
    ];

    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    const fn prefix(self) -> u8 {
        self as u8 + 1
    }

    const fn mask(self) -> u8 {
        1 << self.index()
    }
}

/// A completed panel. Pixel samples are packed as big-endian 16-bit words,
/// in native raster order. Zero means blank, and a driven colour is
/// `0x1000 | GBR` using the canonical 12-bit Lynx palette encoding.
#[derive(Clone, Copy)]
pub struct LynxLinkPicture<'a> {
    pub at: Time,
    pub pixels: &'a [u8],
}

impl LynxLinkPicture<'_> {
    /// Resolve a packed sample to its canonical Lynx LCD pixel code.
    #[must_use]
    pub fn pixel(self, x: usize, y: usize) -> Option<PixelCode> {
        if x >= LYNX_WIDTH || y >= LYNX_HEIGHT {
            return None;
        }
        let offset = (y * LYNX_WIDTH + x) * 2;
        let sample = u16::from_be_bytes(self.pixels.get(offset..offset + 2)?.try_into().ok()?);
        Some(if sample == 0 {
            LYNX_PIXEL_BLANK
        } else {
            lynx_gbr_pixel(sample)
        })
    }
}

/// Seat-qualified output from a settled link interval.
pub trait LynxLinkOutput {
    fn picture(&mut self, _seat: LynxSeat, _picture: LynxLinkPicture<'_>) {}
    fn pcm(&mut self, _seat: LynxSeat, _batch: PcmBatch<'_>) {}
}

impl LynxLinkOutput for () {}

struct SeatAudio<'a, O>(&'a mut O, LynxSeat);

impl<O: LynxLinkOutput> AudioSink for SeatAudio<'_, O> {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.0.pcm(self.1, batch);
    }
}

struct FinishedPicture {
    seat: LynxSeat,
    at: u64,
    pixels: Box<[u8]>,
}

#[derive(Clone, Copy, Pod)]
struct Panel {
    #[id(1)]
    front: bool,
    #[id(2)]
    last: Option<u64>,
}

impl Panel {
    const COLD: Self = Self {
        front: false,
        last: None,
    };

    fn back(self) -> usize {
        usize::from(!self.front) * PANEL_BYTES
    }

    fn front(self, mem: &MemBlock) -> &[u8] {
        let start = usize::from(self.front) * PANEL_BYTES;
        &mem.bytes()[start..start + PANEL_BYTES]
    }

    fn clear_back(self, mem: &mut MemBlock) {
        assert!(mem.fill(self.back(), PANEL_BYTES, 0));
    }

    fn write(self, mem: &mut MemBlock, pixel: LcdPixel) {
        let sample = if pixel.blank { 0 } else { 0x1000 | pixel.gbr };
        let offset = (usize::from(pixel.raster) * LYNX_WIDTH + usize::from(pixel.x)) * 2;
        assert!(mem.write(self.back() + offset, &sample.to_be_bytes()));
    }
}

#[derive(Clone, Copy, Pod)]
struct LinkState<const N: usize> {
    #[id(1)]
    seat_count: u8,
    #[id(2)]
    anchor_seat: u8,
    #[id(3)]
    cable_mask: u8,
    #[id(4)]
    wire_high: bool,
    #[id(5)]
    staged_high: [bool; N],
    #[id(6)]
    pending_edge: Option<u64>,
    #[id(7)]
    panels: [Panel; N],
}

// Preserve the #408 Positional and state-hash layout for two seats.
type PairLinkState = LinkState<PAIR_SEATS>;

impl LinkState<MAX_SEATS> {
    fn pair(self) -> PairLinkState {
        PairLinkState {
            seat_count: self.seat_count,
            anchor_seat: self.anchor_seat,
            cable_mask: self.cable_mask,
            wire_high: self.wire_high,
            staged_high: [self.staged_high[0], self.staged_high[1]],
            pending_edge: self.pending_edge,
            panels: [self.panels[0], self.panels[1]],
        }
    }

    fn set_pair(&mut self, pair: PairLinkState) {
        self.seat_count = pair.seat_count;
        self.anchor_seat = pair.anchor_seat;
        self.cable_mask = pair.cable_mask;
        self.wire_high = pair.wire_high;
        self.staged_high[..PAIR_SEATS].copy_from_slice(&pair.staged_high);
        self.pending_edge = pair.pending_edge;
        self.panels[..PAIR_SEATS].copy_from_slice(&pair.panels);
    }

    const fn connected(self, seat: LynxSeat) -> bool {
        self.cable_mask & seat.mask() != 0
    }

    fn resolved(self) -> bool {
        LynxSeat::ALL
            .into_iter()
            .all(|seat| !self.connected(seat) || self.staged_high[seat.index()])
    }

    fn stage_edge(&mut self, next: u64) {
        self.pending_edge = (self.wire_high != self.resolved()).then_some(next);
    }

    fn settle(&mut self, at: u64) {
        if self.pending_edge == Some(at) {
            self.wire_high = self.resolved();
            self.pending_edge = None;
        }
    }
}

pub enum LynxLink {}

pub struct LynxLinkConfig {
    anchor: LynxSeat,
    seats: Vec<Parameters>,
}

#[derive(Clone, Copy, Pod)]
pub struct LynxLinkScalars {
    #[id(1)]
    link: LinkState<MAX_SEATS>,
    #[id(2)]
    seats: [LynxScalars; MAX_SEATS],
}

pub struct LynxLinkMachine {
    config: LynxLinkConfig,
    link: LinkState<MAX_SEATS>,
    seats: Vec<Machine>,
    pictures: Vec<MemBlock>,
}

impl LynxLinkMachine {
    fn scalars(&self) -> LynxLinkScalars {
        let mut seats = [self.seats[0].scalars(); MAX_SEATS];
        for (scalars, seat) in seats[1..].iter_mut().zip(&self.seats[1..]) {
            *scalars = seat.scalars();
        }
        LynxLinkScalars {
            link: self.link,
            seats,
        }
    }

    fn describe_link<W: Put>(count: usize, w: &mut W) {
        w.put(&ROOT);
        w.put(&Self::CHUNK);
        Self::VERSION.put(w);
        if count == PAIR_SEATS {
            PairLinkState::describe(w);
        } else {
            LinkState::<MAX_SEATS>::describe(w);
        }
        for seat in &LynxSeat::ALL[..count] {
            LynxScalars::describe_scoped(w, seat.prefix());
        }
    }

    fn advance<X: Exec, const REVERSE: bool>(
        &mut self,
        run: &mut Execution<'_, X>,
        mut at: u64,
        mut output: Option<&mut impl LynxLinkOutput>,
    ) {
        let mut completed = Vec::new();
        let mut seats = LynxSeat::ALL;
        let order = &mut seats[..self.seats.len()];
        if REVERSE {
            order.reverse();
        }
        while at < run.stop_at {
            self.link.settle(at);
            let deadline = self
                .seats
                .iter()
                .map(|seat| seat.link_deadline(at))
                .chain(self.link.pending_edge)
                .min()
                .unwrap_or(run.stop_at)
                .min(run.stop_at);
            // Observed execution stays in tick order. Play can advance the
            // boards independently until the first potentially observable tick.
            let end = if X::OBSERVED || deadline <= at {
                at + 1
            } else {
                deadline
            };
            for &seat in order.iter() {
                self.advance_seat(run, seat, at..end, output.as_ref().map(|_| &mut completed));
            }
            let mut pulled_low = 0;
            for (i, (drive, seat)) in self
                .link
                .staged_high
                .iter_mut()
                .zip(&self.seats)
                .enumerate()
            {
                *drive = seat.bus.mikey.tx_pin_drive();
                pulled_low |= u8::from(!*drive) << i;
            }
            let next_high = self.link.cable_mask & pulled_low == 0;
            self.link.pending_edge = (self.link.wire_high != next_high).then_some(end);
            run.verify_cut(end - 1);
            if let Some(output) = &mut output {
                completed.sort_unstable_by_key(|picture| (picture.at, picture.seat.index()));
                for picture in completed.drain(..) {
                    output.picture(
                        picture.seat,
                        LynxLinkPicture {
                            at: Time::lynx(picture.at),
                            pixels: &picture.pixels,
                        },
                    );
                }
            }
            at = end;
        }
    }

    fn advance_seat<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        seat: LynxSeat,
        ticks: core::ops::Range<u64>,
        mut completed: Option<&mut Vec<FinishedPicture>>,
    ) {
        let connected = self.link.connected(seat);
        let wire_high = !connected || self.link.wire_high;
        // The observer's exact table has four master slots for pairs and eight
        // for larger links. A large link reports both bus users under the
        // seat's shared bus master.
        let masters = if self.seats.len() <= 4 {
            (2 * seat as u8, 2 * seat as u8 + 1)
        } else {
            (seat as u8, seat as u8)
        };
        let board = &mut self.seats[seat.index()];
        let panel = &mut self.link.panels[seat.index()];
        let mem = &mut self.pictures[seat.index()];
        if !X::OBSERVED {
            struct LinkPlaySink<'a> {
                seat: LynxSeat,
                panel: &'a mut Panel,
                mem: &'a mut MemBlock,
                completed: Option<&'a mut Vec<FinishedPicture>>,
            }
            impl super::board::PlaySink for LinkPlaySink<'_> {
                #[inline]
                fn pixel(&mut self, pixel: top_mikey::LcdPixel, _at: u64) {
                    self.panel.write(self.mem, pixel);
                }

                #[inline]
                fn power(&mut self) {
                    self.panel.clear_back(self.mem);
                }

                #[inline]
                fn field_edge(&mut self, at: u64) {
                    self.panel.front = !self.panel.front;
                    self.panel.last = Some(at);
                    if let Some(completed) = &mut self.completed {
                        completed.push(FinishedPicture {
                            seat: self.seat,
                            at,
                            pixels: self.panel.front(self.mem).into(),
                        });
                    }
                    self.panel.clear_back(self.mem);
                }
            }
            let mut sink = LinkPlaySink {
                seat,
                panel,
                mem,
                completed,
            };
            board.run_link_play(run, ticks, wire_high, connected, masters, &mut sink);
            return;
        }
        for at in ticks {
            if board.link_power_due(at) {
                panel.clear_back(mem);
            }
            let fields = board.bus.board.fields;
            if let Some(pixel) = board.link_tick(run, at, wire_high, connected, masters) {
                panel.write(mem, pixel);
            }
            for _ in 0..board.bus.board.fields.wrapping_sub(fields) {
                panel.front = !panel.front;
                panel.last = Some(at);
                if let Some(completed) = &mut completed {
                    completed.push(FinishedPicture {
                        seat,
                        at,
                        pixels: panel.front(mem).into(),
                    });
                }
                panel.clear_back(mem);
            }
        }
    }
}

impl Stateful for LynxLinkMachine {
    type Scalars = LynxLinkScalars;
    type Config = LynxLinkConfig;
    const CHUNK: [u8; 4] = *b"LXLK";
    const VERSION: u16 = 1;

    fn config(&self) -> &Self::Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, src: &Self::Scalars) {
        self.link = src.link;
        for (seat, state) in self.seats.iter_mut().zip(&src.seats) {
            seat.load_scalars(state);
        }
    }

    fn describe_instances<W: Put>(w: &mut W) {
        Self::describe_link(MAX_SEATS, w);
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        Self::describe_link(self.seats.len(), w);
    }

    fn positional_scalar_len(&self) -> usize {
        let link = if self.seats.len() == PAIR_SEATS {
            PairLinkState::WIRE_LEN
        } else {
            LinkState::<MAX_SEATS>::WIRE_LEN
        };
        link + self.seats.len() * LynxScalars::WIRE_LEN
    }

    fn put_positional<W: Put>(&self, s: &Self::Scalars, w: &mut W) {
        if self.seats.len() == PAIR_SEATS {
            s.link.pair().put(w);
        } else {
            s.link.put(w);
        }
        for seat in &s.seats[..self.seats.len()] {
            seat.put(w);
        }
    }

    fn get_positional<R: Get>(&self, s: &mut Self::Scalars, r: &mut R) -> Result<(), StateError> {
        if self.seats.len() == PAIR_SEATS {
            let mut pair = s.link.pair();
            pair.get(r)?;
            s.link.set_pair(pair);
        } else {
            s.link.get(r)?;
        }
        for seat in &mut s.seats[..self.seats.len()] {
            seat.get(r)?;
        }
        Ok(())
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Self::Scalars, mut f: F) {
        let count = usize::from(s.link.seat_count);
        let hash = if count == PAIR_SEATS {
            top_state::scalar_hash(ROOT, Self::CHUNK, &s.link.pair())
        } else {
            top_state::scalar_hash(ROOT, Self::CHUNK, &s.link)
        };
        f(ROOT, Self::CHUNK, hash);
        for (seat, scalars) in LynxSeat::ALL[..count].iter().zip(&s.seats) {
            scalars.hash_scoped(seat.prefix(), &mut f);
        }
    }

    fn validate(s: &Self::Scalars, config: &Self::Config) -> Result<(), StateError> {
        s.validate_link(config)?;
        for (seat, params) in s.seats.iter().zip(&config.seats) {
            Machine::validate(seat, params)?;
        }
        Ok(())
    }

    fn validate_cut(s: &Self::Scalars, config: &Self::Config, cut: Time) -> Result<(), StateError> {
        s.validate_link(config)?;
        // Sample n - 1 closes at floor(n * 1000 / 3). A closure on the
        // exclusive cut itself must still be pending on both seats.
        let pcm_index = (u128::from(cut.edge) * 3).saturating_sub(1) / 1000;
        if !LynxTimebase.is_live(cut)
            || u128::from(s.seats[0].pcm_index()) != pcm_index
            || s.link.pending_edge.is_some_and(|edge| edge != cut.edge)
            || s.link
                .panels
                .iter()
                .any(|panel| panel.last.is_some_and(|edge| edge >= cut.edge))
        {
            return Err(StateError::InvalidScalar);
        }
        for (seat, params) in s.seats.iter().zip(&config.seats) {
            Machine::validate_cut(seat, params, cut)?;
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        for (seat, picture) in self.seats.iter().zip(&self.pictures) {
            seat.blocks(&mut f);
            f(picture);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        for (seat, picture) in self.seats.iter_mut().zip(&mut self.pictures) {
            seat.blocks_mut(&mut f);
            f(picture);
        }
    }

    fn validate_block_wire(
        &self,
        id: MemId,
        wire: &[u8],
        _scalars: &Self::Scalars,
        _cut: Time,
    ) -> Result<(), StateError> {
        if self.needs_block_wire(id)
            && wire.chunks_exact(2).any(|pixel| {
                let sample = u16::from_be_bytes([pixel[0], pixel[1]]);
                sample != 0 && !(0x1000..=0x1fff).contains(&sample)
            })
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

impl LynxLinkScalars {
    fn validate_link(&self, config: &LynxLinkConfig) -> Result<(), StateError> {
        let link = self.link;
        let count = config.seats.len();
        if usize::from(link.seat_count) != count
            || usize::from(link.anchor_seat) >= count
            || link.anchor_seat != config.anchor as u8
            || link.cable_mask & !cable_mask(count) != 0
            || link.pending_edge.is_some() != (link.wire_high != link.resolved())
            || self.seats[..count]
                .iter()
                .zip(link.staged_high)
                .any(|(seat, drive)| {
                    seat.tx_drive() != drive || seat.pcm_index() != self.seats[0].pcm_index()
                })
            || link.staged_high[count..].iter().any(|high| !high)
            || link.panels[count..]
                .iter()
                .any(|panel| panel.front || panel.last.is_some())
            || link
                .panels
                .iter()
                .any(|panel| panel.last.is_none() && panel.front)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

impl FileMachine for LynxLinkMachine {
    fn needs_block_wire(&self, id: MemId) -> bool {
        self.pictures.iter().any(|picture| picture.id() == id)
    }

    fn visit<V: Visitor>(s: &mut Self::Scalars, v: &mut V) -> Result<(), Error> {
        let count = usize::from(s.link.seat_count);
        visit_link(s, v, count)
    }

    fn visit_configured<V: Visitor>(&self, s: &mut Self::Scalars, v: &mut V) -> Result<(), Error> {
        visit_link(s, v, self.seats.len())
    }
}

fn visit_link<V: Visitor>(s: &mut LynxLinkScalars, v: &mut V, count: usize) -> Result<(), Error> {
    v.instance(
        ROOT,
        &Schema {
            tag: LynxLinkMachine::CHUNK,
            version: LynxLinkMachine::VERSION,
            previous: None,
        },
        &mut s.link,
    )?;
    for (seat, scalars) in LynxSeat::ALL[..count].iter().zip(&mut s.seats) {
        scalars.visit_scoped(v, seat.prefix())?;
    }
    Ok(())
}

impl Composition for LynxLink {
    type Machine = LynxLinkMachine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Lynx;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn reference_bounds(_: &LynxLinkMachine, from: Time, target: Time) -> Option<(u64, u64)> {
        LynxTimebase.reference_bounds(from, target)
    }

    fn scalar_seed(machine: &LynxLinkMachine) -> LynxLinkScalars {
        machine.scalars()
    }

    fn run<X: Exec>(machine: &mut LynxLinkMachine, run: &mut Execution<'_, X>, from: u64) {
        machine.advance::<X, false>(run, from, None::<&mut ()>);
    }
}

struct LinkIdentity {
    topology: [u8; 2],
    seats: Vec<[u8; 16]>,
    media: Vec<Medium>,
}

impl LinkIdentity {
    fn new(config: &LynxLinkConfig) -> Self {
        Self {
            topology: [
                u8::try_from(config.seats.len()).expect("seat count fits cable mask"),
                config.anchor as u8,
            ],
            seats: config.seats.iter().map(Parameters::fingerprint).collect(),
            media: config.seats.iter().flat_map(Parameters::media).collect(),
        }
    }

    fn fingerprint(&self) -> [u8; 16] {
        let mut digest = Sha256::new();
        digest.update(POLICY);
        digest.update(self.topology);
        for seat in &self.seats {
            digest.update(seat);
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&digest.finalize()[..16]);
        fingerprint
    }

    fn with_file<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 0,
            release: 1,
            power: PowerOn::default(),
            fields: &[
                IdentityField {
                    name: "composition",
                    bytes: POLICY,
                },
                IdentityField {
                    name: "link topology",
                    bytes: &self.topology,
                },
                IdentityField {
                    name: "ordered seat identities",
                    bytes: self.seats.as_flattened(),
                },
            ],
            manifest: &self.media,
        })
    }
}

/// Reusable File serializer and decode staging area for a `ComLynx` link.
pub struct LynxLinkFileTools {
    scratch: Scratch<LynxLinkMachine>,
    directory: Directory,
    pub bound: usize,
}

impl System<LynxLink> {
    /// Join two to eight cold Lynx machines, with each cable present and seat A as anchor.
    ///
    /// # Errors
    /// Rejects invalid topology, provisional or nonzero cuts, and invalid state layouts.
    pub fn lynx_link_from_seats(
        seats: impl IntoIterator<Item = System<Lynx>>,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        Self::lynx_link_from_seats_with_anchor(seats, LynxSeat::default(), instance)
    }

    /// Join two to eight cold Lynx machines and choose the seat that predicts the frame cut.
    ///
    /// # Errors
    /// Rejects invalid topology, provisional or nonzero cuts, and invalid state layouts.
    ///
    /// # Panics
    /// Panics if a seat exposes a block whose byte slice and declared length disagree.
    pub fn lynx_link_from_seats_with_anchor(
        seats: impl IntoIterator<Item = System<Lynx>>,
        anchor: LynxSeat,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        let seats: Vec<_> = seats.into_iter().take(MAX_SEATS + 1).collect();
        let count = seats.len();
        if !(PAIR_SEATS..=MAX_SEATS).contains(&count) || anchor.index() >= count {
            return Err(StateError::InvalidScalar);
        }
        for seat in &seats {
            seat.machine.canonical()?;
            if seat.cut() != Time::lynx(0) {
                return Err(StateError::InvalidScalar);
            }
        }
        let mut seats: Vec<_> = seats.into_iter().map(|seat| seat.machine.sys).collect();
        for (i, seat) in LynxSeat::ALL.into_iter().zip(&mut seats) {
            seat.blocks_mut(|block| {
                let old = block.id();
                let id = MemId {
                    path: seat_path(old.path, i.prefix()),
                    key: old.key,
                };
                let mut scoped = MemBlock::new(id, block.class(), block.len());
                assert!(scoped.write(0, block.bytes()));
                *block = scoped;
            });
        }
        let config = LynxLinkConfig {
            anchor,
            seats: seats.iter().map(|seat| seat.parameters.clone()).collect(),
        };
        let identity = LinkIdentity::new(&config);
        let mut link = LinkState {
            seat_count: identity.topology[0],
            anchor_seat: identity.topology[1],
            cable_mask: cable_mask(count),
            wire_high: true,
            staged_high: core::array::from_fn(|i| {
                seats
                    .get(i)
                    .is_none_or(|seat| seat.bus.mikey.tx_pin_drive())
            }),
            pending_edge: None,
            panels: [Panel::COLD; MAX_SEATS],
        };
        link.wire_high = link.resolved();
        let pictures = LynxSeat::ALL[..count]
            .iter()
            .map(|seat| {
                MemBlock::new(
                    MemId {
                        path: seat_path(PANEL_PATH, seat.prefix()),
                        key: 1,
                    },
                    MemClass::Volatile,
                    2 * PANEL_BYTES,
                )
            })
            .collect();
        let mut machine = Synced::new(
            LynxLinkMachine {
                config,
                link,
                seats,
                pictures,
            },
            instance,
            &MachineIdentity {
                fingerprint: identity.fingerprint(),
                behaviour_epoch: 1,
                tables: link_table(count).fingerprint(),
                continuations: &[],
                host_event_capacity: u16::try_from(count * HOST_SLOTS)
                    .expect("bounded Lynx input capacity"),
            },
        )?;
        machine.set_cut(Time::lynx(0));
        Ok(Self::new(machine))
    }

    #[must_use]
    pub fn lynx_link_seat_count(&self) -> usize {
        self.machine.sys.seats.len()
    }

    #[must_use]
    pub const fn lynx_link_anchor(&self) -> LynxSeat {
        self.machine.sys.config.anchor
    }

    #[must_use]
    pub fn lynx_link_fingerprint(&self) -> [u8; 16] {
        LinkIdentity::new(&self.machine.sys.config).fingerprint()
    }

    #[must_use]
    pub fn lynx_link_dirty_generation(&self, seat: LynxSeat) -> Option<u64> {
        self.machine
            .sys
            .seats
            .get(seat.index())?
            .bus
            .cart
            .dirty_generation()
    }

    #[must_use]
    pub fn lynx_link_durable_snapshot(&self, seat: LynxSeat) -> Option<LynxDurableSnapshot> {
        self.machine
            .sys
            .seats
            .get(seat.index())?
            .bus
            .cart
            .durable_snapshot()
    }

    pub fn lynx_link_confirm_saved(&mut self, seat: LynxSeat, generation: u64) -> bool {
        self.machine
            .sys
            .seats
            .get_mut(seat.index())
            .is_some_and(|board| board.bus.cart.confirm_saved(generation))
    }

    /// Guest flip, left-hand input mode, and Lynx II backlight availability.
    #[must_use]
    pub fn lynx_link_display_flags(&self, seat: LynxSeat) -> Option<(bool, bool, bool)> {
        let board = self.machine.sys.seats.get(seat.index())?;
        Some((
            board.bus.mikey.lcd().flipped(),
            board.bus.suzy.left_hand(),
            board.parameters.config.model.lynx_ii(),
        ))
    }

    /// Write one physical DRAM byte without touching an overlaid device.
    pub fn lynx_link_write_dram(&mut self, seat: LynxSeat, address: u16, value: u8) -> bool {
        let Some(board) = self.machine.sys.seats.get_mut(seat.index()) else {
            return false;
        };
        let written = board.bus.dram.set(usize::from(address), value);
        if written {
            self.debug_epoch = self.debug_epoch.wrapping_add(1);
        }
        written
    }

    /// Replace the physical ROM patches on one seat.
    pub fn lynx_link_patch_rom(&mut self, seat: LynxSeat, writes: &[(u8, u8, u16, u8)]) -> bool {
        let changed = self
            .machine
            .sys
            .seats
            .get_mut(seat.index())
            .is_some_and(|board| board.bus.cart.patch_rom(writes));
        if changed {
            self.debug_epoch = self.debug_epoch.wrapping_add(1);
        }
        changed
    }

    /// Predict the next exclusive cut on the designated anchor seat.
    #[must_use]
    pub fn next_frame_cut(&self) -> Time {
        let now = self.cut().edge;
        let limit = FIELD_MAX.min((LynxTimebase::HORIZON - 1).saturating_sub(now));
        let m = &self.machine.sys;
        let mut mikey = m.seats[m.config.anchor.index()].bus.mikey;
        mikey.tick_timers();
        let distance = mikey
            .predict_field(limit)
            .map_or(limit, |offset| offset + 1);
        Time::lynx(now + distance)
    }

    /// Attach or remove one cable at the current exclusive cut.
    pub fn lynx_link_set_connected(&mut self, seat: LynxSeat, connected: bool) {
        let at = self.cut().edge;
        if seat.index() >= self.lynx_link_seat_count() {
            return;
        }
        let link = &mut self.machine.sys.link;
        link.cable_mask = (link.cable_mask & !seat.mask()) | (u8::from(connected) * seat.mask());
        link.stage_edge(at);
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
    }

    /// Last settled wire level and the pending edge at the current cut, if any.
    #[must_use]
    pub const fn lynx_link_wire(&self) -> (bool, Option<u64>) {
        let link = &self.machine.sys.link;
        (link.wire_high, link.pending_edge)
    }

    /// Side-effect-free read of a seat's CPU address space.
    ///
    /// # Panics
    /// Panics if the seat is outside the configured link.
    #[must_use]
    pub fn lynx_link_peek(&self, seat: LynxSeat, address: u16) -> u8 {
        let m = &self.machine.sys;
        m.seats[seat.index()]
            .bus
            .peek_with_noexp(address, !m.link.connected(seat))
    }

    /// Last completed picture, retained even when a seat stalls across a cut.
    #[must_use]
    pub fn lynx_link_picture(&self, seat: LynxSeat) -> Option<LynxLinkPicture<'_>> {
        let m = &self.machine.sys;
        let panel = m.link.panels[seat.index()];
        let mem = m.pictures.get(seat.index())?;
        Some(LynxLinkPicture {
            at: Time::lynx(panel.last?),
            pixels: panel.front(mem),
        })
    }

    /// Stamped input for one seat.
    ///
    /// # Errors
    /// Rejects absent seats, foreign or past ticks, and full seat queues.
    pub fn submit_lynx_link(
        &mut self,
        seat: LynxSeat,
        at: Time,
        input: LynxInput,
    ) -> Result<(), SubmitError> {
        if seat.index() >= self.lynx_link_seat_count()
            || !LynxTimebase.is_live(at)
            || at.edge == u64::MAX
        {
            return Err(SubmitError::Invalid);
        }
        if at.edge < self.cut().edge {
            return Err(SubmitError::Past);
        }
        self.machine.sys.seats[seat.index()].queue_input(at, input)?;
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
    }

    /// Advance to a common exclusive cut and deliver completed pictures and
    /// aligned canonical PCM. Keep a predicted target across guest retiming.
    pub fn run_lynx_link_with_output(
        &mut self,
        target: Time,
        recovery: &mut Slot<LynxLinkMachine>,
        output: &mut impl LynxLinkOutput,
    ) -> RunOutcome<Infallible> {
        self.run_link_output::<false>(target, recovery, output)
    }

    fn run_link_output<const REVERSE: bool>(
        &mut self,
        target: Time,
        recovery: &mut Slot<LynxLinkMachine>,
        output: &mut impl LynxLinkOutput,
    ) -> RunOutcome<Infallible> {
        let from = self.cut();
        if LynxLink::reference_bounds(&self.machine.sys, from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if let Err(error) = self
            .machine
            .canonical()
            .and_then(|()| recovery.check(&self.machine))
        {
            return RunOutcome::StateError(error);
        }
        self.machine.begin_provisional();
        let mut at = from.edge;
        while at < target.edge {
            let end = Time::lynx(target.edge.min(at.saturating_add(FIELD_MAX)));
            let m = &mut self.machine.sys;
            for seat in &mut m.seats {
                seat.bus.pcm.arm(seat.bus.mixer.index());
            }
            let mut play = Play;
            let mut run = Execution::new_reference(&mut play, end, link_table(m.seats.len()));
            m.advance::<Play, REVERSE>(&mut run, at, Some(&mut *output));
            for (seat, board) in LynxSeat::ALL.into_iter().zip(&mut m.seats) {
                board
                    .bus
                    .pcm
                    .finish(true, &mut SeatAudio(&mut *output, seat));
            }
            at = end.edge;
        }
        self.machine.set_cut(target);
        RunOutcome::Reached(target)
    }

    /// Run with an armed observer and retain the common exclusive stop cut.
    /// All boards, their raster prefixes, and the staged wire edge roll back
    /// together if discovery executes any part of the stopping tick.
    #[allow(clippy::too_many_lines)] // Keep observer and machine rollback in one transaction.
    pub fn run_lynx_link_stoppable<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<LynxLinkMachine>,
        endpoint: &mut Slot<LynxLinkMachine>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        let from = self.cut();
        if LynxLink::reference_bounds(&self.machine.sys, from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if !inspect.stopping {
            return RunOutcome::InvalidPolicy;
        }
        if let Err(error) = endpoint.check(&self.machine) {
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
        let table = link_table(self.lynx_link_seat_count());
        let entry = RunMark::take(inspect);
        self.machine.begin_provisional();
        let mut run = Execution::new_reference(inspect, target, table);
        run.pass = Pass::Armed;
        run.from = from.edge;
        run.with_exact_matches();
        self.machine
            .sys
            .advance::<_, false>(&mut run, from.edge, None::<&mut ()>);
        let cut = Time::lynx(run.stop_at);
        let mut ties = Vec::new();
        take_ties(&mut run.requests, cut.edge, &mut ties);
        if run.through.is_some_and(|edge| edge >= cut.edge) {
            entry.restore(run.exec);
            if let Err(error) = top_state::load(&mut self.machine, recovery) {
                return RunOutcome::StateError(error);
            }
            self.machine.begin_provisional();
            let mut retain = Execution::new_reference(run.exec, cut, table);
            retain.pass = Pass::Retain;
            retain.from = from.edge;
            retain.with_exact_matches();
            self.machine
                .sys
                .advance::<_, false>(&mut retain, from.edge, None::<&mut ()>);
            take_ties(&mut retain.requests, cut.edge, &mut ties);
        }
        self.machine.set_cut(cut);
        let inspect = run.exec;
        if let Err(error) = self.save(endpoint) {
            entry.restore(inspect);
            return RunOutcome::StateError(
                top_state::load(&mut self.machine, recovery)
                    .err()
                    .unwrap_or(error),
            );
        }
        let mark = RunMark::take(inspect);
        self.machine.begin_provisional();
        let mut probe = Execution::new_reference(inspect, Time::lynx(cut.edge + 1), table);
        probe.pass = Pass::Ties;
        probe.from = cut.edge;
        probe.with_exact_matches();
        self.machine
            .sys
            .advance::<_, false>(&mut probe, cut.edge, None::<&mut ()>);
        take_ties(&mut probe.requests, cut.edge, &mut ties);
        let inspect = probe.exec;
        mark.restore(inspect);
        if let Err(error) = top_state::load(&mut self.machine, endpoint) {
            entry.restore(inspect);
            return RunOutcome::StateError(
                top_state::load(&mut self.machine, recovery)
                    .err()
                    .unwrap_or(error),
            );
        }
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
        stops.sort_by_key(|s| (s.at.edge, site_order(s.site), s.occurrence, s.rule_id));
        stops.dedup_by_key(|s| (s.at, s.site, s.occurrence, s.rule_id));
        if stops.is_empty() {
            RunOutcome::Reached(cut)
        } else {
            RunOutcome::Stopped { cut, stops }
        }
    }

    #[must_use]
    pub const fn lynx_link_positional_len(&self) -> usize {
        top_state::fixed_size_bound(&self.machine)
    }

    /// # Errors
    /// Refuses a provisional cut or short output buffer.
    pub fn lynx_link_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<LynxLinkMachine>,
    ) -> Result<(), StateError> {
        top_state::encode(&self.machine, Form::Positional, out, scratch)
    }

    /// # Errors
    /// Refuses incompatible or invalid states before mutating live state.
    pub fn lynx_link_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<LynxLinkMachine>,
    ) -> Result<(), StateError> {
        if input.len() != self.lynx_link_positional_len() {
            return Err(StateError::Layout);
        }
        top_state::decode(&mut self.machine, Form::Positional, input, scratch)?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// # Errors
    /// Refuses unrepresentable state buffer sizes.
    pub fn lynx_link_file_tools(&self) -> Result<LynxLinkFileTools, Error> {
        let mut scratch = self.state_scratch();
        let (bound, chunks) = LinkIdentity::new(&self.machine.sys.config)
            .with_file(|id| file::buffer_requirements(&self.machine, id, &mut scratch))?;
        Ok(LynxLinkFileTools {
            scratch,
            directory: Directory::try_new(chunks)?,
            bound,
        })
    }

    /// # Errors
    /// Refuses a provisional cut, unregistered schema, or short buffer.
    pub fn lynx_link_save_file(
        &self,
        out: &mut [u8],
        tools: &mut LynxLinkFileTools,
    ) -> Result<usize, Error> {
        LinkIdentity::new(&self.machine.sys.config)
            .with_file(|id| file::encode(&self.machine, id, out, &mut tools.scratch))
    }

    /// # Errors
    /// Refuses invalid identity, cut, or chunks before mutating live state.
    pub fn lynx_link_load_file(
        &mut self,
        input: &[u8],
        tools: &mut LynxLinkFileTools,
    ) -> Result<LoadReport, Error> {
        let report = LinkIdentity::new(&self.machine.sys.config).with_file(|id| {
            file::decode(
                &mut self.machine,
                id,
                input,
                &mut tools.scratch,
                &mut tools.directory,
                MediaPolicy::Require,
            )
        })?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(report)
    }
}

#[cfg(test)]
#[path = "link_tests.rs"]
mod tests;
