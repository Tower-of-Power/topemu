// SPDX-License-Identifier: MPL-2.0
//! Atomic state of the link, its optional wireless adapters and its ordered seats.

use alloc::vec::Vec;
use top_state::{
    Form, Get, Pod, Put, Scratch, Slot, StateError, Stateful,
    file::{
        self, Directory, Error, FileMachine, Identity, IdentityField, LoadReport, MediaPolicy,
        Medium, Schema, Visitor,
    },
};
use top_time::Time;

use super::{
    BAUD, Cable, FRAME_BITS, GBA_BEHAVIOR_EPOCH, GBA_LINK_TAG, GbaLink, GbaLinkMachine,
    GbaLinkScalars, GbaLinkTopology, MAX_SEATS, Machine, MemBlock, MountedLink, System,
    WirelessPair, scope,
};
use crate::gba::{GbaContent, GbaLinkStateExt, OWNER, layout_identity};

const RFU: Schema<WirelessPair> = Schema {
    tag: *b"GRFU",
    version: 1,
    previous: None,
};

impl Stateful for GbaLinkMachine {
    type Scalars = GbaLinkScalars;
    type Config = MountedLink;
    const CHUNK: [u8; 4] = GBA_LINK_TAG;
    const VERSION: u16 = 1;

    fn config(&self) -> &MountedLink {
        &self.config
    }

    fn save_scalars(&self, out: &mut GbaLinkScalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, src: &GbaLinkScalars) {
        self.cable = src.cable;
        self.wireless = src.wireless;
        for (seat, state) in self.seats.iter_mut().zip(&src.seats) {
            seat.load_scalars(state);
        }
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

    fn describe_positional<W: Put>(&self, w: &mut W) {
        w.put(&GBA_LINK_TAG);
        Self::VERSION.put(w);
        Cable::describe(w);
        self.cable.count.put(w);
        if self.wireless.is_some() {
            w.put(&RFU.tag);
            RFU.version.put(w);
            WirelessPair::describe(w);
        }
        for seat in &self.seats {
            Machine::describe_instances(w);
            seat.describe_reader(w);
            seat.describe_sensors(w);
            seat.describe_rtc(w);
        }
    }

    fn positional_scalar_len(&self) -> usize {
        Cable::WIRE_LEN
            + self.wireless.as_ref().map_or(0, |_| WirelessPair::WIRE_LEN)
            + self.seats.len() * super::Scalars::LINK_BASE_LEN
            + self
                .seats
                .iter()
                .map(|seat| seat.reader_wire_len() + seat.sensors_wire_len() + seat.rtc_wire_len())
                .sum::<usize>()
    }

    fn put_positional<W: Put>(&self, s: &GbaLinkScalars, w: &mut W) {
        s.cable.put(w);
        if let Some(pair) = &s.wireless {
            pair.put(w);
        }
        for seat in &s.seats[..self.seats.len()] {
            seat.put_link(w);
        }
    }

    fn get_positional<R: Get>(&self, s: &mut GbaLinkScalars, r: &mut R) -> Result<(), StateError> {
        s.cable.get(r)?;
        s.wireless = self.wireless;
        if let Some(pair) = &mut s.wireless {
            pair.get(r)?;
        }
        for (seat, state) in self.seats.iter().zip(&mut s.seats) {
            state.get_link(r)?;
            seat.get_reader(state, r)?;
            seat.get_sensors(state, r)?;
            seat.get_rtc(state, r)?;
        }
        Ok(())
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &GbaLinkScalars, mut f: F) {
        f(
            [0; 4],
            GBA_LINK_TAG,
            top_state::scalar_hash([0; 4], GBA_LINK_TAG, &s.cable),
        );
        if let Some(pair) = &s.wireless {
            f(
                [0; 4],
                RFU.tag,
                top_state::scalar_hash([0; 4], RFU.tag, pair),
            );
        }
        for (i, seat) in s.seats.iter().take(usize::from(s.cable.count)).enumerate() {
            Machine::scalar_instances(seat, |path, tag, digest| f(scope(i, path), tag, digest));
        }
    }

    fn validate(s: &GbaLinkScalars, config: &MountedLink) -> Result<(), StateError> {
        let count = config.identities.len();
        if usize::from(s.cable.count) != count
            || s.cable.topology != config.topology as u8
            || s.wireless.is_some() != (config.topology == GbaLinkTopology::Wireless)
        {
            return Err(StateError::InvalidScalar);
        }
        if let Some(pair) = &s.wireless {
            let sockets = [0_usize, 1].map(|i| (&s.seats[i].sio, s.seats[i].serial_paused()));
            if s.cable.round.is_some()
                || !pair.valid(sockets)
                || s.seats[..count].iter().any(|seat| seat.sio.multi_busy())
            {
                return Err(StateError::InvalidScalar);
            }
        }
        if let Some(round) = s.cable.round {
            if usize::from(round.baud) >= BAUD.len()
                || round.bit >= s.cable.count * FRAME_BITS
                || (!round.children_busy && round.bit != 0)
                || round.start > s.seats[0].tick()
                || !s.seats[..count].iter().enumerate().all(|(i, seat)| {
                    seat.sio.mode() == super::Mode::Multi
                        && seat.sio.multi_busy() == (i == 0 || round.children_busy)
                })
            {
                return Err(StateError::InvalidScalar);
            }
        } else if s.seats[..count]
            .iter()
            .any(|seat| seat.sio.multi_busy() && !seat.serial_paused())
        {
            return Err(StateError::InvalidScalar);
        }
        for (seat, id) in s.seats.iter().zip(&config.identities) {
            Machine::validate(seat, id)?;
        }
        Ok(())
    }

    fn validate_attachments(&self, s: &GbaLinkScalars) -> Result<(), StateError> {
        for (seat, state) in self.seats.iter().zip(&s.seats) {
            seat.validate_attachments(state)?;
        }
        Ok(())
    }

    fn validate_cut(s: &GbaLinkScalars, config: &MountedLink, cut: Time) -> Result<(), StateError> {
        Self::validate(s, config)?;
        if s.wireless
            .as_ref()
            .is_some_and(|pair| pair.next() < cut.edge)
        {
            return Err(StateError::InvalidScalar);
        }
        if let Some(round) = s.cable.round {
            let parent = &s.seats[0];
            let next = round.next(s.cable.count);
            if next < parent.tick() || parent.wire_due(next) < cut.edge {
                return Err(StateError::InvalidScalar);
            }
        }
        for (seat, id) in s.seats.iter().zip(&config.identities) {
            Machine::validate_cut(seat, id, cut)?;
        }
        Ok(())
    }
}

struct SeatVisitor<'a, V> {
    index: usize,
    visitor: &'a mut V,
}

impl<V: Visitor> Visitor for SeatVisitor<'_, V> {
    fn instance<T: Pod>(
        &mut self,
        path: [u8; 4],
        schema: &Schema<T>,
        value: &mut T,
    ) -> Result<(), Error> {
        self.visitor
            .instance(scope(self.index, path), schema, value)
    }

    fn reading(&self) -> bool {
        self.visitor.reading()
    }

    fn migrated(&mut self) {
        self.visitor.migrated();
    }
}

impl FileMachine for GbaLinkMachine {
    fn visit<V: Visitor>(s: &mut GbaLinkScalars, v: &mut V) -> Result<(), Error> {
        visit(s, usize::from(s.cable.count).min(MAX_SEATS), v)
    }

    fn visit_configured<V: Visitor>(&self, s: &mut GbaLinkScalars, v: &mut V) -> Result<(), Error> {
        visit(s, self.seats.len(), v)
    }
}

fn visit<V: Visitor>(s: &mut GbaLinkScalars, count: usize, v: &mut V) -> Result<(), Error> {
    v.instance(
        [0; 4],
        &Schema {
            tag: GBA_LINK_TAG,
            version: 1,
            previous: None,
        },
        &mut s.cable,
    )?;
    if let Some(pair) = &mut s.wireless {
        v.instance([0; 4], &RFU, pair)?;
    }
    for (index, seat) in s.seats[..count].iter_mut().enumerate() {
        Machine::visit(seat, &mut SeatVisitor { index, visitor: v })?;
    }
    Ok(())
}

#[must_use]
pub fn gba_wireless_layout() -> ([u8; 4], u16, u64) {
    (RFU.tag, RFU.version, file::layout::<WirelessPair>())
}

#[must_use]
pub fn gba_link_layout() -> ([u8; 4], u16, u64) {
    (
        GBA_LINK_TAG,
        GbaLinkMachine::VERSION,
        file::layout::<Cable>(),
    )
}

struct FileHeader {
    fingerprint: [u8; 16],
    manifest: Vec<Medium>,
}

impl FileHeader {
    fn new(machine: &GbaLinkMachine) -> Self {
        let mut manifest = Vec::with_capacity(machine.seats.len() * 2);
        for seat in &machine.seats {
            let boot = match seat.identity.boot.image() {
                super::super::BiosImage::Stock(hash) | super::super::BiosImage::Open(hash) => hash,
            };
            manifest.push(Medium {
                hash: boot,
                len: 0x4000,
            });
            if let GbaContent::Cartridge(media) | GbaContent::Multiboot(media) =
                seat.identity.content
            {
                manifest.push(Medium {
                    hash: media.sha256,
                    len: media.len,
                });
            }
        }
        Self {
            fingerprint: machine.fingerprint,
            manifest,
        }
    }

    fn with<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 1,
            release: GBA_BEHAVIOR_EPOCH,
            power: file::PowerOn {
                seed: 0,
                profile: file::FillProfile::Zeros,
            },
            fields: &[
                IdentityField {
                    name: "Machine",
                    bytes: &GBA_LINK_TAG,
                },
                IdentityField {
                    name: "Ordered GBA boards and cable",
                    bytes: &self.fingerprint,
                },
                IdentityField {
                    name: "GBA schema",
                    bytes: &layout_identity(),
                },
            ],
            manifest: &self.manifest,
        })
    }
}

pub type GbaLinkSlot = Slot<GbaLinkMachine>;

pub struct GbaLinkFileTools {
    header: FileHeader,
    scratch: Scratch<GbaLinkMachine>,
    directory: Directory,
    pub bound: usize,
}

impl GbaLinkStateExt for System<GbaLink> {
    fn gba_link_slot(&self) -> GbaLinkSlot {
        Slot::new(self.state(), self.machine().scalars())
    }

    fn save_gba_link_slot(&mut self, slot: &mut GbaLinkSlot) -> Result<(), StateError> {
        self.save(slot)
    }

    fn load_gba_link_slot(&mut self, slot: &mut GbaLinkSlot) -> Result<(), StateError> {
        self.load(slot)
    }

    fn gba_link_positional_size(&self) -> usize {
        top_state::size_bound(self.state())
    }

    fn gba_link_scratch(&self) -> Scratch<GbaLinkMachine> {
        Scratch::new(self.machine().scalars())
    }

    fn save_gba_link_positional(
        &self,
        bytes: &mut [u8],
        scratch: &mut Scratch<GbaLinkMachine>,
    ) -> Result<(), StateError> {
        top_state::encode(self.state(), Form::Positional, bytes, scratch)
    }

    fn load_gba_link_positional(
        &mut self,
        bytes: &[u8],
        scratch: &mut Scratch<GbaLinkMachine>,
    ) -> Result<(), StateError> {
        if bytes.len() != self.gba_link_positional_size() {
            return Err(StateError::Envelope);
        }
        self.access(&OWNER).replace_state(|machine| {
            top_state::decode_checked(
                machine,
                Form::Positional,
                bytes,
                scratch,
                GbaLinkMachine::validate_cut,
            )
        })
    }

    fn gba_link_file_tools(&self) -> Result<GbaLinkFileTools, Error> {
        let header = FileHeader::new(self.machine());
        let mut scratch = self.gba_link_scratch();
        let (bound, chunks) =
            header.with(|id| file::buffer_requirements(self.state(), id, &mut scratch))?;
        // The reader indexes the entire file before comparing identities.
        // Leave room for GRFU on cable links so a wireless file reaches
        // the topology check. The writer still uses its own exact bound.
        let entries = chunks
            .checked_add(usize::from(self.machine().wireless.is_none()))
            .ok_or(Error::Capacity)?;
        Ok(GbaLinkFileTools {
            header,
            scratch,
            directory: Directory::try_new(entries)?,
            bound,
        })
    }

    fn save_gba_link_file(
        &self,
        bytes: &mut [u8],
        tools: &mut GbaLinkFileTools,
    ) -> Result<usize, Error> {
        if tools.header.fingerprint != self.machine().fingerprint {
            return Err(Error::Identity("ordered GBA boards and cable"));
        }
        tools
            .header
            .with(|id| file::encode(self.state(), id, bytes, &mut tools.scratch))
    }

    fn load_gba_link_file(
        &mut self,
        bytes: &[u8],
        tools: &mut GbaLinkFileTools,
    ) -> Result<LoadReport, Error> {
        if tools.header.fingerprint != self.machine().fingerprint {
            return Err(Error::Identity("ordered GBA boards and cable"));
        }
        self.access(&OWNER).replace_state(|machine| {
            tools.header.with(|id| {
                file::decode(
                    machine,
                    id,
                    bytes,
                    &mut tools.scratch,
                    &mut tools.directory,
                    MediaPolicy::Require,
                )
            })
        })
    }
}
