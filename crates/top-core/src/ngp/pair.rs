// SPDX-License-Identifier: MPL-2.0
//! Two Pocket boards on one 12.288 MHz grid, joined at the five-pin
//! communication connector. The link carries guest bytes in both directions.
//!
//! 1. SIO0 ($50 buffer, $51 control, $52 mode, $53 baud) sends TXD to
//!    the opposite RXD. The BIOS contract is 19,200 bit/s, 8N1 with flow
//!    control. RTS ($B2.0) high pauses the other transmitter at CTS0
//!    ($18.2) if $52.6 is set. It cannot revoke a frame in flight
//!    (official [1], wiring inferred [2]). Both $B1.2 inputs read low
//!    with the cable fitted (single-source [3], U-1357).
//! 2. At each tick both boards sample the old pins. Settle both boards
//!    before crossing starts and RTS. A changed CTS is polled on the next
//!    tick. A start clocks the peer's existing 8N1 receiver immediately,
//!    so the stop sample is 9.5 bits after launch, not after TX completion.
//!    With the selected generator or T2 stopped, TX waits and RX misses
//!    starts. After the stop sample the next start can resynchronize the
//!    receiver even if its final T2 tap lags. This is a matched-clock byte
//!    model. Propagation, mismatched rates, gear changes and interrupted
//!    frames need measurements (U-1320, U-1357).
//! 3. SNK lists both Japanese editions of Dive Alert (Barn and Rebecca)
//!    for the cable (official [4]). The games own identification, buffering
//!    and any exchange above the UART. No title-specific protocol is assumed.
//!
//! References
//! 1. SNK, Serial Communication Reference Manual, rel 1.0, 1998-12-09,
//!    summarized in docs/research/ngp-dreamcast-link.md:60–70.
//! 2. Toshiba TMP95C061, pp. 124–145, and board map in
//!    crates/top-core/src/ngp/mcu.rs:45,70–73,140,388.
//! 3. NGPC Dev Wiki, panel lines, crates/top-core/src/ngp/mod.rs:155–165.
//! 4. SNK hardware page and software indices, 1999-10-26 and 2000-01-21,
//!    docs/research/ngp-wireless-adapter.md:17–19,35.

use super::{
    CAPACITY, Cpu, EPOCH, Exec, Execution, Frame, Input, KEY, Machine, MachineOwner, Ngp, Resource,
    ResourceTable, RunFault, RunOutcome, Scalars, Slot, SubmitError, System, TableKind, Untraced,
    link::{Link, Wire},
    owner,
    state::{SeatConfig, scoped},
};
use crate::{Composition, Play, av::AudioSink};
use alloc::{boxed::Box, vec, vec::Vec};
use core::{convert::Infallible, num::NonZeroU64};
use sha2::{Digest, Sha256};
use top_cart::ngp::normalize;
use top_state::{
    MachineIdentity, MemBlock, Pod, Put, StateError, Stateful, Synced,
    file::{
        self, Directory, Error, FileMachine, Identity, IdentityField, LoadReport, MediaPolicy,
        Schema, Visitor,
    },
    scalar_hash,
};
use top_time::{DomainId, Time};

const PREFIX: [u8; 2] = *b"AB";
const PATH: [u8; 4] = *b"NGPR";
const REVISION: &[u8] = b"NGPR v1: simultaneous SIO0 starts, crossed RTS/CTS";
static TABLE: ResourceTable =
    ResourceTable::exact::<2, { Resource::Global as usize + 1 }>(|seed| {
        top_state::xxh64(seed, REVISION)
    });

/// The seat order is part of the joint media identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgpSeat {
    A,
    B,
}

/// A joint run, recovery slot and File for two Pocket boards.
pub struct NgpPair;

pub struct NgpPairMachine {
    seats: [Machine; 2],
    config: [SeatConfig; 2],
    fingerprints: [[u8; 16]; 2],
}

/// Only the live UART payloads, receive phases and pending CTS polls need
/// a new chunk. The MCU already saves the transmit clocks and interrupt flags.
#[derive(Clone, Copy, Pod)]
pub struct Cable {
    #[id(1)]
    wires: [Wire; 2],
}

#[derive(Clone, Copy, Pod)]
pub struct PairScalars {
    #[id(1)]
    cable: Cable,
    #[id(2)]
    seats: [Scalars; 2],
}

impl Machine {
    fn endpoint(&self) -> &Link {
        self.link.as_deref().expect("paired at power-on")
    }

    fn endpoint_mut(&mut self) -> &mut Link {
        self.link.as_deref_mut().expect("paired at power-on")
    }

    fn connect(&mut self, prefix: u8, cts_high: bool) {
        // Keep the original cartridge as the XOR base even when a flash
        // save has already changed the live contents at power-on.
        let mut bases = normalize(&self.config.profile, &self.config.cart);
        self.blocks_mut(|block| {
            let mut id = block.id();
            id.path = scoped(prefix, id.path);
            let mut copy = if block.class() == top_state::MemClass::MediaBacked {
                let base = bases[usize::from(id.key - 1)].take().expect("fitted flash");
                MemBlock::media_backed(id, base)
            } else {
                MemBlock::new(id, block.class(), block.len())
            };
            let written = copy.write(0, block.bytes());
            debug_assert!(written);
            *block = copy;
        });
        self.link = Some(Box::new(Link::cable(cts_high)));
    }

    fn cross(&mut self, at: u64, sender: &mut Self) {
        let cts_high = sender.board.io[0] != 0;
        let link = self.endpoint_mut();
        if link.inputs.cts_high != cts_high {
            link.inputs.cts_high = cts_high;
            link.wire.poll = Some(at + 1);
        }
        if let Some(byte) = sender.endpoint_mut().started.take() {
            self.mcu.cable_start(
                at,
                self.link.as_deref_mut().expect("paired at power-on"),
                byte,
            );
        }
    }
}

impl NgpPair {
    /// Couple two independently resolved boards before either CPU runs.
    /// # Errors
    /// Refuses advanced, provisional or already connected seats and invalid layouts.
    pub fn from_seats(
        seats: [System<Ngp>; 2],
        instance: NonZeroU64,
    ) -> Result<System<Self>, StateError> {
        let mut hash = Sha256::new();
        hash.update(REVISION);
        let fingerprints = seats
            .each_ref()
            .map(|seat| seat.state().configuration_fingerprint());
        for (seat, fingerprint) in seats.iter().zip(fingerprints) {
            seat.ensure_state_supported()?;
            if seat.cut() != Time::ngp(0) {
                return Err(StateError::InvalidScalar);
            }
            hash.update(fingerprint);
        }
        let [a, b] = seats;
        let mut seats = [a.into_machine(&KEY)?, b.into_machine(&KEY)?];
        let rts = seats.each_ref().map(|s| s.board.io[0] != 0);
        seats[0].connect(PREFIX[0], rts[1]);
        seats[1].connect(PREFIX[1], rts[0]);
        let config = seats.each_ref().map(|s| SeatConfig::from(&s.config));
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        let identity = MachineIdentity {
            fingerprint,
            behaviour_epoch: EPOCH,
            tables: TABLE.fingerprint(),
            continuations: &[
                Cpu::continuation_digest(),
                crate::cpu_identity::z80_continuations(),
            ],
            host_event_capacity: u16::try_from(2 * CAPACITY).map_err(|_| StateError::Layout)?,
        };
        let mut synced = Synced::new(
            NgpPairMachine {
                seats,
                config,
                fingerprints,
            },
            instance,
            &identity,
        )?;
        synced.set_cut(Time::ngp(0));
        Ok(System::from_synced(synced))
    }
}

impl MachineOwner for NgpPair {
    type Key = owner::Key;
}

impl Composition for NgpPair {
    type Machine = NgpPairMachine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Ngp;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn scalar_seed(m: &NgpPairMachine) -> PairScalars {
        PairScalars {
            cable: m.cable(),
            seats: m.seats.each_ref().map(Machine::scalars),
        }
    }

    fn device_can_stop(_: &NgpPairMachine) -> bool {
        true
    }

    fn run<X: Exec>(m: &mut NgpPairMachine, exec: &mut Execution<'_, X>, from: u64) {
        Self::run_interval(m, exec, from, Time::ngp(exec.target()))
            .expect("retained Pocket pair prefix");
    }

    fn run_interval<X: Exec>(
        m: &mut NgpPairMachine,
        exec: &mut Execution<'_, X>,
        _: u64,
        _: Time,
    ) -> Result<(), (Time, RunFault)> {
        loop {
            let next = m.seats.each_ref().map(Machine::next);
            let at = next[0].min(next[1]);
            exec.check_frontier(at);
            if at >= exec.target() {
                break;
            }
            exec.verify_cut(at);
            for (seat, due) in m.seats.iter_mut().zip(next) {
                if due == at {
                    seat.step::<X, Untraced>(exec, at)
                        .map_err(|reason| (Time::ngp(at), RunFault::UnknownHardware(reason)))?;
                }
            }
            let [a, b] = &mut m.seats;
            a.cross(at, b);
            b.cross(at, a);
        }
        for seat in &mut m.seats {
            seat.finish_cut(exec.target(), exec.policy().hooks());
        }
        Ok(())
    }
}

impl NgpPairMachine {
    fn cable(&self) -> Cable {
        Cable {
            wires: self.seats.each_ref().map(|seat| seat.endpoint().wire),
        }
    }

    fn media(&self) -> PairMedia {
        let [a, b] = self.seats.each_ref().map(|seat| &seat.config);
        let manifest = [&a.bios, &a.cart, &b.bios, &b.cart].map(|image| file::Medium {
            hash: Sha256::digest(image).into(),
            len: image.len() as u64,
        });
        PairMedia {
            manifest,
            fingerprints: self.fingerprints,
        }
    }
}

struct PairMedia {
    manifest: [file::Medium; 4],
    fingerprints: [[u8; 16]; 2],
}

impl PairMedia {
    fn with_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 1,
            release: EPOCH,
            power: file::PowerOn {
                seed: 0,
                profile: file::FillProfile::Zeros,
            },
            fields: &[
                IdentityField {
                    name: "NGP cable",
                    bytes: REVISION,
                },
                IdentityField {
                    name: "NGP seat A",
                    bytes: &self.fingerprints[0],
                },
                IdentityField {
                    name: "NGP seat B",
                    bytes: &self.fingerprints[1],
                },
            ],
            manifest: &self.manifest,
        })
    }
}

impl Stateful for NgpPairMachine {
    type Scalars = PairScalars;
    type Config = [SeatConfig; 2];
    const CHUNK: [u8; 4] = *b"NGPR";
    const VERSION: u16 = 1;

    fn config(&self) -> &Self::Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut PairScalars) {
        out.cable = self.cable();
        for (seat, scalars) in self.seats.iter().zip(&mut out.seats) {
            seat.save_scalars(scalars);
        }
    }

    fn load_scalars(&mut self, src: &PairScalars) {
        for (i, seat) in self.seats.iter_mut().enumerate() {
            seat.load_scalars(&src.seats[i]);
            let link = seat.endpoint_mut();
            link.wire = src.cable.wires[i];
            link.inputs.cts_high = src.seats[1 - i].board.io[0] != 0;
        }
    }

    fn validate(s: &PairScalars, config: &Self::Config) -> Result<(), StateError> {
        for ((seat, cfg), wire) in s.seats.iter().zip(config).zip(s.cable.wires) {
            Machine::validate_seat(seat, cfg)?;
            let tx = seat.mcu.view().serial[0];
            if wire.holding.is_some() != tx.queued
                || wire.shifting.is_some() != (tx.remaining != 0)
                || wire.receiving.is_some_and(|rx| !rx.valid())
            {
                return Err(StateError::InvalidScalar);
            }
        }
        Ok(())
    }

    fn validate_cut(s: &PairScalars, config: &Self::Config, cut: Time) -> Result<(), StateError> {
        Self::validate(s, config)?;
        for ((seat, cfg), wire) in s.seats.iter().zip(config).zip(s.cable.wires) {
            Machine::validate_seat_cut(seat, cfg, cut)?;
            if wire.poll.is_some_and(|at| at != cut.edge) {
                return Err(StateError::InvalidScalar);
            }
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        for seat in &self.seats {
            seat.blocks(&mut f);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        for seat in &mut self.seats {
            seat.blocks_mut(&mut f);
        }
    }

    fn describe_instances<W: Put>(w: &mut W) {
        w.put(&PATH);
        w.put(&Self::CHUNK);
        Self::VERSION.put(w);
        Cable::describe(w);
        for prefix in PREFIX {
            Machine::describe_seat(prefix, w);
        }
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &PairScalars, mut f: F) {
        f(PATH, Self::CHUNK, scalar_hash(PATH, Self::CHUNK, &s.cable));
        for (seat, prefix) in s.seats.iter().zip(PREFIX) {
            Machine::seat_instances(seat, prefix, &mut f);
        }
    }
}

impl FileMachine for NgpPairMachine {
    fn visit<V: Visitor>(s: &mut PairScalars, v: &mut V) -> Result<(), Error> {
        v.instance(
            PATH,
            &Schema {
                tag: Self::CHUNK,
                version: Self::VERSION,
                previous: None,
            },
            &mut s.cable,
        )?;
        for (seat, prefix) in s.seats.iter_mut().zip(PREFIX) {
            Machine::visit_seat(seat, prefix, v)?;
        }
        Ok(())
    }
}

impl System<NgpPair> {
    /// # Errors
    /// Refuses invalid input, a past tick, or a full queue on the addressed board.
    pub fn submit_ngp_pair(
        &mut self,
        seat: NgpSeat,
        at: Time,
        input: Input,
    ) -> Result<(), SubmitError> {
        let cut = self.cut();
        self.access(&KEY).admit_with(
            |_| SubmitError::Invalid,
            |m| m.seats[seat as usize].submit(cut, at, input),
        )
    }

    /// # Errors
    /// Reports an invalid layout or an unrepresentable size.
    pub fn save_ngp_pair(&self) -> Result<Vec<u8>, Error> {
        let mut scratch = self.state_scratch();
        self.machine().media().with_identity(|id| {
            let (len, _) = file::buffer_requirements(self.state(), id, &mut scratch)?;
            let mut out = vec![0; len];
            let used = file::encode(self.state(), id, &mut out, &mut scratch)?;
            out.truncate(used);
            Ok(out)
        })
    }

    /// # Errors
    /// Refuses mismatched media, corrupt data or impossible cuts before importing either board.
    pub fn load_ngp_pair(&mut self, bytes: &[u8]) -> Result<LoadReport, Error> {
        let mut scratch = self.state_scratch();
        let media = self.machine().media();
        self.access(&KEY).replace_state(|machine| {
            media.with_identity(|id| {
                let (_, entries) = file::buffer_requirements(machine, id, &mut scratch)?;
                file::decode(
                    machine,
                    id,
                    bytes,
                    &mut scratch,
                    &mut Directory::try_new(entries + 2)?,
                    MediaPolicy::Require,
                )
            })
        })
    }

    #[must_use]
    pub fn ngp_pair_peek(&self, seat: NgpSeat, address: u32) -> u8 {
        let m = &self.machine().seats[seat as usize];
        m.board.read(
            &m.config,
            &m.memory,
            &m.mcu,
            m.link.as_deref(),
            &m.rtc,
            &m.flash,
            address & 0xff_ffff,
            self.cut().edge,
        )
    }

    #[must_use]
    pub fn ngp_pair_frame(&self, seat: NgpSeat) -> &Frame {
        &self.machine().seats[seat as usize].frame
    }

    /// Convert one panel using its own model's palette.
    pub fn ngp_pair_xrgb8888(&self, seat: NgpSeat, out: &mut [u32]) {
        self.machine().seats[seat as usize].xrgb8888(out);
    }

    #[must_use]
    pub fn ngp_pair_field_end(&self, seat: NgpSeat) -> Time {
        self.machine().seats[seat as usize].field_end(self.cut().edge)
    }

    /// Both mixers run. Only publish retained PCM from the chosen seat.
    pub fn run_ngp_pair_with_audio(
        &mut self,
        target: Time,
        recovery: &mut Slot<NgpPairMachine>,
        focus: NgpSeat,
        sink: &mut dyn AudioSink,
    ) -> RunOutcome<Infallible> {
        let index = focus as usize;
        self.access(&KEY)
            .with_auxiliary(|m| m.seats[index].audio.arm());
        let outcome = self.run_until(&mut Play, target, recovery);
        let capture = self
            .access(&KEY)
            .with_auxiliary(|m| m.seats[index].audio.output.take());
        if matches!(outcome, RunOutcome::Reached(_))
            && let Some(pcm) = capture
        {
            pcm.publish(sink);
        }
        outcome
    }
}
