// SPDX-License-Identifier: MPL-2.0
//! Units on cartridge and expansion slots, for every family (ADR-0100).
//!
//! Two independent halves. The declarations ([`SlotDecl`], [`UnitDecl`]) say
//! what may be plugged where, and an [`Assembly`] is one checked choice, fixed
//! at power-on. The bus contract ([`SlotBus`], [`SlotUnit`], [`PassThrough`])
//! is how a passive unit meets the bus it is plugged into. Neither holds
//! state, reads a clock or registers a chunk.
//!
//! 1. A cycle has two halves. Every unit on the bus drives or stays silent
//!    without a side effect, then all of them commit the settled value.
//! 2. A pass-through unit decides what the unit behind it sees from its
//!    latches before the cycle. A write that moves a latch acts on the next.
//! 3. Units are visited in path order: root slots by number, and a unit
//!    before whatever is plugged into it.
//!
//! Controller ports change while the machine runs and have their own model,
//! `top_io::tree` (ADR-0092).

use top_state::{ChunkId, Put};
use top_time::DomainId;

use crate::DevicePath;

const LEVELS: usize = 1 + DevicePath::CONSOLE.sockets.len();
const VERSION: u8 = 1;

/// A connector and what fits it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SlotDecl {
    /// On the machine, a number that no controller port of the family uses.
    /// On a unit, 1 to 255.
    pub number: u32,
    pub units: &'static [UnitDecl],
}

/// One kind of unit at one position. The same hardware behind another slot
/// is another declaration, because its instance paths differ.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UnitDecl {
    /// Permanent within its slot, never 0.
    pub id: u32,
    pub kind: UnitKind,
    pub image: Image,
    /// The slot where this unit offers the bus it is plugged into again.
    pub through: Option<SlotDecl>,
    /// Connectors on a bus of the unit's own.
    pub own: &'static [SlotDecl],
    pub video: Output,
    pub audio: Output,
    /// Chunk instances of this unit. A unit that contains a machine lists
    /// only its connector, in the lock file of the host. Units in the `own`
    /// slots of that machine use its lock file and its paths.
    pub state: &'static [StateId],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnitKind {
    /// Changes only in a bus cycle.
    Passive,
    /// Has an oscillator or a processor that serves the slot. It runs by
    /// catch-up ([`SlotUnit::advance`]) and starts no cycle on the host bus.
    Clocked,
    Active(Active),
}

/// Why a unit is active. At least one of the first four holds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Active {
    /// Rows it adds to the arbiter of the host.
    pub masters: u8,
    /// It has a bus master on a bus of its own that does not serve the slot.
    pub independent: bool,
    /// The time domains it brings, without the host's.
    pub domains: &'static [DomainId],
    /// The family whose whole machine is inside, by slug.
    pub contains: Option<&'static str>,
    pub host: Host,
}

/// What the console does while an active unit is fitted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Host {
    Runs,
    /// Keeps its power-on state. It gets no cycle, input or interrupt.
    Cold,
}

/// Whether the unit takes an image of its own.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Image {
    None,
    /// The unit works without it, and its absence is part of the identity.
    Optional,
    Required,
}

/// How a picture or sound source of a unit reaches the output.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Output {
    None,
    /// A mixer combines it with the host's.
    Mixed,
    /// A switch passes either this one or the host's.
    Selected,
}

/// A chunk at an instance path.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StateId {
    pub path: [u8; 4],
    pub chunk: ChunkId,
}

/// What is wrong with a family's declarations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeclError {
    /// A reserved, repeated or out-of-range slot number or unit id.
    Number,
    /// More slots in a row than a [`DevicePath`] can name.
    TooDeep,
    /// An active unit without a reason to be one, a repeated chunk instance,
    /// or a cold host that something still needs.
    Unit,
}

impl UnitDecl {
    fn slots(&'static self) -> impl Iterator<Item = &'static SlotDecl> + Clone {
        self.through.iter().chain(self.own)
    }

    fn holds_host(&self) -> bool {
        matches!(self.kind, UnitKind::Active(active) if active.host == Host::Cold)
    }

    /// Whether what is plugged into slot `number` belongs to a machine of
    /// another family inside this unit.
    fn is_guest_slot(&self, number: u32) -> bool {
        matches!(self.kind, UnitKind::Active(active) if active.contains.is_some())
            && self.own.iter().any(|slot| slot.number == number)
    }

    fn is_consistent(&self, depth: usize) -> bool {
        for (i, id) in self.state.iter().enumerate() {
            if self.state[..i].contains(id) {
                return false;
            }
        }
        let UnitKind::Active(active) = self.kind else {
            return true;
        };
        let reason = active.masters != 0
            || active.independent
            || !active.domains.is_empty()
            || active.contains.is_some();
        // A cold host arbitrates nothing, forwards nothing and shows nothing.
        let cold = depth == 0
            && active.masters == 0
            && active.contains.is_some()
            && self.through.is_none()
            && [self.video, self.audio] == [Output::Selected; 2];
        reason && active.contains != Some("") && (active.host == Host::Runs || cold)
    }
}

fn validate_level(
    mut slots: impl Iterator<Item = &'static SlotDecl> + Clone,
    depth: usize,
) -> Result<(), DeclError> {
    while let Some(slot) = slots.next() {
        if slot.number == DevicePath::CONSOLE.port
            || (depth != 0 && !(1..=255).contains(&slot.number))
            || slots.clone().any(|other| other.number == slot.number)
        {
            return Err(DeclError::Number);
        }
        for (i, unit) in slot.units.iter().enumerate() {
            if unit.id == 0 || slot.units[..i].iter().any(|other| other.id == unit.id) {
                return Err(DeclError::Number);
            }
            if !unit.is_consistent(depth) {
                return Err(DeclError::Unit);
            }
            if unit.slots().next().is_some() {
                if depth + 1 == LEVELS {
                    return Err(DeclError::TooDeep);
                }
                validate_level(unit.slots(), depth + 1)?;
            }
        }
    }
    Ok(())
}

/// Check the slots of a machine and every unit they offer.
///
/// # Errors
/// Refuses ambiguous numbers, excess depth and contradictory units.
pub fn validate(slots: &'static [SlotDecl]) -> Result<(), DeclError> {
    validate_level(slots.iter(), 0)
}

/// A unit chosen for a slot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Part {
    pub at: DevicePath,
    /// The id of its declaration in that slot.
    pub unit: u32,
    /// The family's fingerprint of its settings and firmware.
    pub config: [u8; 16],
    /// The digest of its own image.
    pub image: Option<[u8; 32]>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Refusal {
    Declaration(DeclError),
    /// The part that [`Assembly::new`] names.
    Part {
        at: DevicePath,
        unit: u32,
        why: Reason,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reason {
    /// Parts out of path order, or two in one slot.
    Order,
    /// No fitted unit offers this slot.
    NoSlot,
    /// The slot does not take this unit.
    Incompatible,
    MissingImage,
    UnexpectedImage,
    /// Another fitted unit owns one of its chunk instances.
    StateClash,
    /// Another unit holds the console cold, so this slot is dead.
    HostCold,
}

/// What is plugged in, from power-on to power-off.
#[derive(Clone, Copy, Debug)]
pub struct Assembly<'a> {
    slots: &'static [SlotDecl],
    parts: &'a [Part],
}

impl<'a> Assembly<'a> {
    /// Check `parts`, given in path order. An empty slot has no part.
    ///
    /// # Errors
    /// Names the first part that does not fit behind those before it. When
    /// all of them fit, names the first one that a cold host leaves dead.
    /// Rules between two slots that a declaration cannot state stay with the
    /// family.
    pub fn new(slots: &'static [SlotDecl], parts: &'a [Part]) -> Result<Self, Refusal> {
        validate(slots).map_err(Refusal::Declaration)?;
        let refuse = |part: &Part, why| Refusal::Part {
            at: part.at,
            unit: part.unit,
            why,
        };
        for (i, part) in parts.iter().enumerate() {
            let fitted = Self {
                slots,
                parts: &parts[..i],
            };
            fitted.admit(part).map_err(|why| refuse(part, why))?;
        }
        let this = Self { slots, parts };
        let cold = this.units().find(|(_, unit)| unit.holds_host());
        if let Some((holder, _)) = cold {
            let mut others = parts.iter();
            if let Some(part) = others.find(|part| part.at.port != holder.at.port) {
                return Err(refuse(part, Reason::HostCold));
            }
        }
        Ok(this)
    }

    fn admit(self, part: &Part) -> Result<(), Reason> {
        if self.parts.last().is_some_and(|last| last.at >= part.at) {
            return Err(Reason::Order);
        }
        let (slot, guest) = self.locate(part.at).ok_or(Reason::NoSlot)?;
        let unit = slot
            .units
            .iter()
            .find(|unit| unit.id == part.unit)
            .ok_or(Reason::Incompatible)?;
        match (unit.image, part.image) {
            (Image::Required, None) => return Err(Reason::MissingImage),
            (Image::None, Some(_)) => return Err(Reason::UnexpectedImage),
            _ => {}
        }
        for (other, declared) in self.units() {
            let shared = unit.state.iter().any(|id| declared.state.contains(id));
            if shared && self.guest(other.at) == guest {
                return Err(Reason::StateClash);
            }
        }
        Ok(())
    }

    /// The slot at `at`, empty or not. `None` when no fitted unit offers it.
    #[must_use]
    pub fn slot(self, at: DevicePath) -> Option<&'static SlotDecl> {
        self.locate(at).map(|(slot, _)| slot)
    }

    /// The unit whose contained machine owns what is plugged in at `at`: its
    /// chunks, paths and lock file. `None` when that is the host.
    #[must_use]
    pub fn guest(self, at: DevicePath) -> Option<DevicePath> {
        self.locate(at)?.1
    }

    fn locate(self, at: DevicePath) -> Option<(&'static SlotDecl, Option<DevicePath>)> {
        if !at.is_valid() {
            return None;
        }
        let mut slot = self.slots.iter().find(|slot| slot.number == at.port)?;
        let mut parent = DevicePath::port(at.port);
        let mut guest = None;
        for (level, socket) in at.sockets.into_iter().enumerate() {
            if socket == 0 {
                break;
            }
            let part = self.parts.iter().find(|part| part.at == parent)?;
            let unit = slot.units.iter().find(|unit| unit.id == part.unit)?;
            slot = unit.slots().find(|slot| slot.number == u32::from(socket))?;
            if unit.is_guest_slot(slot.number) {
                guest = Some(parent);
            }
            parent.sockets[level] = socket;
        }
        Some((slot, guest))
    }

    /// Every part with its declaration, in path order.
    pub fn units(self) -> impl Iterator<Item = (&'a Part, &'static UnitDecl)> {
        self.parts.iter().filter_map(move |part| {
            let mut units = self.slot(part.at)?.units.iter();
            Some((part, units.find(|unit| unit.id == part.unit)?))
        })
    }

    /// The part at `at` and those behind it on the same bus, outwards.
    pub fn chain(self, at: DevicePath) -> impl Iterator<Item = (&'a Part, &'static UnitDecl)> {
        let mut next = Some(at);
        core::iter::from_fn(move || {
            let at = next.take()?;
            let (part, unit) = self.units().find(|(part, _)| part.at == at)?;
            next = unit.through.and_then(|slot| child(at, slot.number));
            Some((part, unit))
        })
    }

    /// Canonical bytes for the identity of a machine that adopts them: what
    /// is plugged where. An empty slot adds nothing, and neither does an
    /// assembly without parts.
    pub fn write(self, out: &mut impl Put) {
        if self.parts.is_empty() {
            return;
        }
        out.put(&[VERSION]);
        for part in self.parts {
            out.put(&[1]);
            out.put(&part.at.port.to_be_bytes());
            out.put(&part.at.sockets);
            out.put(&part.unit.to_be_bytes());
            out.put(&part.config);
            out.put(&[u8::from(part.image.is_some())]);
            if let Some(digest) = &part.image {
                out.put(digest);
            }
        }
        out.put(&[0]);
    }
}

fn child(mut at: DevicePath, number: u32) -> Option<DevicePath> {
    let end = at.sockets.iter_mut().find(|socket| **socket == 0)?;
    *end = u8::try_from(number).ok()?;
    Some(at)
}

/// The signals of one connector. It need not have an address: a cycle can be
/// a bus state that every device decodes with registers of its own.
pub trait SlotBus {
    /// What the console puts on the connector, a written value included.
    type Cycle;
    type Data: Copy;
    /// Levels the units pull towards the console. The default pulls none.
    type Lines: Default;

    /// Two units drive in one cycle. `near` is closer to the console.
    fn settle(near: Self::Data, far: Self::Data) -> Self::Data;
    fn join(near: Self::Lines, far: Self::Lines) -> Self::Lines;
}

/// A passive or clocked unit on a bus. Times are ticks of the host.
pub trait SlotUnit<B: SlotBus> {
    /// The value it puts on the bus, or `None` when it stays silent. The
    /// console supplies open bus when nobody drives.
    fn drive(&self, cycle: &B::Cycle) -> Option<B::Data>;

    /// End the cycle with the settled value. Every side effect belongs here,
    /// a clear on read included.
    fn commit(&mut self, cycle: &B::Cycle, data: B::Data);

    #[must_use]
    fn lines(&self) -> B::Lines {
        B::Lines::default()
    }

    /// The next tick at which its lines or outputs can change by themselves.
    #[must_use]
    fn next_change(&self) -> Option<u64> {
        None
    }

    /// Catch up to `to`. The host calls it before anything can observe the
    /// unit, and at [`Self::next_change`].
    fn advance(&mut self, _to: u64) {}
}

/// A unit that offers its bus again.
pub trait PassThrough<B: SlotBus>: SlotUnit<B> {
    /// The cycle as the unit behind sees it, or `None` to keep it out. The
    /// address and the selects may change. The data may not, because both
    /// units share the data wires.
    fn forward(&self, cycle: &B::Cycle) -> Option<B::Cycle>;

    #[must_use]
    fn forward_lines(&self, far: B::Lines) -> B::Lines {
        far
    }
}

/// `None` is an empty slot.
impl<B: SlotBus, U: SlotUnit<B>> SlotUnit<B> for Option<U> {
    fn drive(&self, cycle: &B::Cycle) -> Option<B::Data> {
        self.as_ref()?.drive(cycle)
    }

    fn commit(&mut self, cycle: &B::Cycle, data: B::Data) {
        if let Some(unit) = self {
            unit.commit(cycle, data);
        }
    }

    fn lines(&self) -> B::Lines {
        self.as_ref().map_or_else(B::Lines::default, U::lines)
    }

    fn next_change(&self) -> Option<u64> {
        self.as_ref()?.next_change()
    }

    fn advance(&mut self, to: u64) {
        if let Some(unit) = self {
            unit.advance(to);
        }
    }
}

/// A pass-through unit and what is plugged into it, held by value.
///
/// It routes a cycle anew in each half, so nothing may advance it between
/// [`SlotUnit::drive`] and [`SlotUnit::commit`]. A connector whose cycle takes
/// effect at a later tick keeps the sampled route in its own state instead. A
/// unit that transforms the data on its way composes its occupant itself.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Through<U, D> {
    pub unit: U,
    pub next: D,
}

impl<B: SlotBus, U: PassThrough<B>, D: SlotUnit<B>> SlotUnit<B> for Through<U, D> {
    fn drive(&self, cycle: &B::Cycle) -> Option<B::Data> {
        let near = self.unit.drive(cycle);
        let far = self.unit.forward(cycle);
        match (near, far.and_then(|cycle| self.next.drive(&cycle))) {
            (Some(near), Some(far)) => Some(B::settle(near, far)),
            (near, far) => near.or(far),
        }
    }

    fn commit(&mut self, cycle: &B::Cycle, data: B::Data) {
        let far = self.unit.forward(cycle);
        self.unit.commit(cycle, data);
        if let Some(cycle) = far {
            self.next.commit(&cycle, data);
        }
    }

    fn lines(&self) -> B::Lines {
        let far = self.unit.forward_lines(self.next.lines());
        B::join(self.unit.lines(), far)
    }

    fn next_change(&self) -> Option<u64> {
        let changes = [self.unit.next_change(), self.next.next_change()];
        changes.into_iter().flatten().min()
    }

    fn advance(&mut self, to: u64) {
        self.unit.advance(to);
        self.next.advance(to);
    }
}

#[cfg(test)]
mod tests;
