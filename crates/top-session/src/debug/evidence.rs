// SPDX-License-Identifier: MPL-2.0
//! Bounded physical instruction evidence (ADR-0084, ADR-0013 §§1–3).
//!
//! A family adapter owns one stage only while armed. Gate sampling, resolution
//! and forwarding on `ENABLED`, `PHYSICAL_EVIDENCE` and `wants_physical_evidence`,
//! independently of trace. Resolve backing at the effect and forward each
//! complete sample once via After, with its original effect time and sequence.
//! Use composition order before filtering and one clock domain per producer.
//! Feed `Insn` and `InsnEnd` probes and the CPU's decode associations through the
//! same source. Flush future boundaries at each exclusive cut. Expose the
//! journal only after the retained pass. Discard it on load or an unobserved gap.
//!
//! The last two 68000 fetches point into immutable cycle rows. A write, remap
//! or later fetch cannot change an open instruction.
//! Only the indices, ordinals and open starts need copying at S and T. Never
//! update an earlier start in place when its completion arrives.

use alloc::{boxed::Box, vec, vec::Vec};
use top_core::{InputKind, ProbeEvent, Rewind, Time, observe::DecodeEvent};
use top_host_api::{
    DebugError,
    evidence::{
        CycleKind, CycleRole, CycleStatus, EvidenceBacking, EvidenceKey, EvidenceKind,
        EvidencePart, EvidencePlane, EvidenceRecord, EvidenceView, MAX_BYTES, MAX_NAME_BYTES,
        MAX_PLANES, MAX_PRODUCERS, MAX_RECORDS, MAX_STORES, ProducerDescriptor, ProducerId, Size,
        StoreDescriptor,
    },
};
use top_probe::listing;
use top_time::DomainId;

/// One addressed fragment of a transfer, in ADR-0084 byte order.
#[derive(Clone, Copy, Debug)]
pub struct Fragment {
    pub byte: u32,
    pub size: Size,
    pub data: u32,
    pub status: CycleStatus,
    pub backing: EvidenceBacking,
}

/// All fragments of a single committed effect, in increasing byte order.
#[derive(Clone, Copy, Debug)]
pub struct Sample<'a> {
    pub seq: u32,
    pub logical: u64,
    pub kind: CycleKind,
    /// The adapter's cycle role. A matching Z80 decode request qualifies
    /// program reads even when they use ordinary memory cycles.
    pub role: CycleRole,
    pub fragments: &'a [Fragment],
}

/// Starts and completions are separate facts. Consumption rows between them
/// have their own keys because operands can be fetched after `Insn`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Boundary {
    Start {
        key: EvidenceKey,
        pc: u32,
    },
    End {
        key: EvidenceKey,
        /// None when attaching inside an instruction.
        start: Option<EvidenceKey>,
        /// Unknown without a start or when the stream is incomplete.
        bytes: Option<u32>,
    },
}

#[derive(Clone, Copy)]
struct Fetch {
    first: usize,
    end: usize,
}

#[derive(Clone, Copy)]
struct Open {
    start: EvidenceKey,
    pc: u32,
    bytes: u32,
    expected: Option<u32>,
}

#[derive(Clone, Copy, Default)]
struct Shadow {
    last: Option<EvidenceKey>,
    z80: Option<(u32, u32, u8)>,
    ir: Option<Fetch>,
    irc: Option<Fetch>,
    open: Option<Open>,
    end: Option<Time>,
}

// Reserve the dictionary at its maximum and charge every live join, even
// though each only references existing rows. ADR-0013 permits two live marks.
const COPIES: usize = 3;
const JOINS: usize = 5;
const CAPACITY: usize = MAX_RECORDS - COPIES * JOINS * MAX_PRODUCERS;
const _: () = assert!(
    MAX_PRODUCERS
        * (size_of::<ProducerDescriptor>() + 2 * MAX_NAME_BYTES + COPIES * size_of::<Shadow>())
        + MAX_STORES * (size_of::<StoreDescriptor>() + MAX_NAME_BYTES)
        + MAX_PLANES * size_of::<EvidencePlane>()
        + CAPACITY * (size_of::<EvidenceRecord>() + size_of::<Boundary>())
        <= MAX_BYTES
);

struct Journal {
    records: Vec<EvidenceRecord>,
    boundaries: Vec<Boundary>,
    dropped: u64,
    capacity: usize,
}

impl Journal {
    fn admit(&mut self, count: usize) -> bool {
        if count <= self.capacity - self.records.len() - self.boundaries.len() {
            return true;
        }
        self.lose(count);
        false
    }

    fn lose(&mut self, count: usize) {
        self.dropped = self.dropped.saturating_add(count as u64);
    }
}

/// One bounded history. A disabled session needs no stage or shadow table.
pub struct Stage<'a> {
    dictionary: EvidenceView<'a>,
    sources: Box<[Shadow]>,
    journal: Journal,
}

impl<'a> Stage<'a> {
    /// Reserve a shared limit for cycles, instruction fragments and boundaries.
    ///
    /// # Errors
    /// Reject malformed dictionaries or capacities beyond the staging budget.
    pub fn new(
        producers: &'a [ProducerDescriptor],
        stores: &'a [StoreDescriptor],
        planes: &'a [EvidencePlane],
        capacity: usize,
    ) -> Result<Self, DebugError> {
        if capacity > CAPACITY {
            return Err(DebugError::InvalidTarget);
        }
        let dictionary = EvidenceView::new(producers, stores, planes, &[], 0)?;
        Ok(Self {
            dictionary,
            sources: vec![Shadow::default(); producers.len()].into_boxed_slice(),
            journal: Journal {
                records: Vec::with_capacity(capacity),
                boundaries: Vec::with_capacity(capacity),
                dropped: 0,
                capacity,
            },
        })
    }

    /// Maximum combined row count after reserving shadow and rollback space.
    pub const MAX_ROWS: usize = CAPACITY;

    /// Borrow the producer's state, independent of ISA or trace selection.
    pub fn source(&mut self, producer: ProducerId) -> Option<Source<'_>> {
        let index = self
            .dictionary
            .producers()
            .binary_search_by_key(&producer, |p| p.id)
            .ok()?;
        Some(Source {
            producer,
            shadow: &mut self.sources[index],
            journal: &mut self.journal,
        })
    }

    /// Borrow the evidence at a retained cut.
    ///
    /// # Errors
    /// Refuse invalid adapter input such as undeclared spans.
    pub fn view(&self) -> Result<EvidenceView<'_>, DebugError> {
        EvidenceView::new(
            self.dictionary.producers(),
            self.dictionary.stores(),
            self.dictionary.planes(),
            &self.journal.records,
            self.journal.dropped,
        )
    }

    #[must_use]
    pub fn boundaries(&self) -> &[Boundary] {
        &self.journal.boundaries
    }
}

/// Checkpoint local to this stage and run.
pub struct Mark {
    sources: Box<[Shadow]>,
    records: usize,
    boundaries: usize,
    dropped: u64,
}

impl Rewind for Stage<'_> {
    type Mark = Mark;

    fn mark(&mut self) -> Mark {
        Mark {
            sources: self.sources.clone(),
            records: self.journal.records.len(),
            boundaries: self.journal.boundaries.len(),
            dropped: self.journal.dropped,
        }
    }

    fn rewind(&mut self, mark: &Mark) {
        self.sources.copy_from_slice(&mark.sources);
        self.journal.records.truncate(mark.records);
        self.journal.boundaries.truncate(mark.boundaries);
        self.journal.dropped = mark.dropped;
    }
}

/// Temporary access to one producer in the shared history.
pub struct Source<'a> {
    producer: ProducerId,
    shadow: &'a mut Shadow,
    journal: &'a mut Journal,
}

impl Source<'_> {
    /// Drop stale associations on a debugger edit or reset without reusing keys.
    pub fn invalidate(&mut self) {
        *self.shadow = Shadow {
            last: self.shadow.last,
            ..Shadow::default()
        };
    }

    fn key(&mut self, at: Time, count: usize) -> Option<EvidenceKey> {
        let ordinal = match self.shadow.last {
            None => Some(0),
            Some(last) if last.at == at => last.ordinal.checked_add(1),
            Some(last) if last.at.domain == at.domain && last.at.edge < at.edge => Some(0),
            Some(_) => None,
        };
        let Some(ordinal) = ordinal else {
            self.journal.lose(count);
            self.invalidate();
            return None;
        };
        let key = EvidenceKey {
            producer: self.producer,
            at,
            ordinal,
        };
        self.shadow.last = Some(key);
        self.journal.admit(count).then_some(key)
    }

    /// Forward instruction probes only once per occurrence. The adapter maps
    /// the master to this producer and supplies the CPU's clock domain.
    pub fn probe(&mut self, domain: DomainId, event: &ProbeEvent) {
        match *event {
            ProbeEvent::Insn { pc, at, .. } => {
                let at = Time { domain, edge: at };
                self.complete_through(at);
                self.shadow.open = None;
                if let Some(key) = self.key(at, 1) {
                    self.journal.boundaries.push(Boundary::Start { key, pc });
                    self.shadow.open = Some(Open {
                        start: key,
                        pc,
                        bytes: 0,
                        expected: None,
                    });
                }
            }
            ProbeEvent::InsnEnd { at, .. } => self.shadow.end = Some(Time { domain, edge: at }),
            ProbeEvent::Accept {
                at,
                kind: InputKind::Reset | InputKind::Halted,
                ..
            } => {
                self.complete_through(Time { domain, edge: at });
                self.invalidate();
            }
            _ => {}
        }
    }

    /// A future announcement stays private until its edge is retained.
    pub fn finish(&mut self, exclusive: Time) {
        if let Some(edge) = exclusive.edge.checked_sub(1) {
            self.complete_through(Time { edge, ..exclusive });
        }
    }

    fn complete_through(&mut self, at: Time) {
        if let Some(end) = self.shadow.end
            && end.domain == at.domain
            && end.edge <= at.edge
        {
            self.shadow.end = None;
            let open = self.shadow.open.take();
            if let Some(key) = self.key(end, 1) {
                self.journal.boundaries.push(Boundary::End {
                    key,
                    start: open.map(|o| o.start),
                    bytes: open
                        .filter(|o| o.bytes != 0 && o.expected.is_none_or(|n| n == o.bytes))
                        .map(|o| o.bytes),
                });
            }
        }
    }

    /// Stage a whole transfer at its effect, including data reads and writes.
    pub fn cycle(&mut self, at: Time, sample: Sample<'_>) {
        self.complete_through(at);
        let program = self.shadow.z80.take().filter(|&(seq, address, _)| {
            seq == sample.seq
                && u64::from(address) == sample.logical
                && matches!(sample.kind, CycleKind::Fetch | CycleKind::Read)
        });
        let Some(event) = self.key(at, sample.fragments.len()) else {
            if sample.kind == CycleKind::Fetch {
                self.shift(None);
            }
            if program.is_some() {
                self.shadow.open = None;
            }
            return;
        };
        let first = self.journal.records.len();
        let role = match (program, sample.kind) {
            (Some(_), CycleKind::Fetch) => CycleRole::Opcode,
            (Some(_), CycleKind::Read) => CycleRole::Operand,
            _ => sample.role,
        };
        for f in sample.fragments {
            self.journal.records.push(EvidenceRecord {
                part: EvidencePart {
                    event,
                    byte: f.byte,
                },
                logical: sample.logical,
                kind: EvidenceKind::Cycle {
                    kind: sample.kind,
                    role,
                    status: f.status,
                },
                backing: f.backing,
                size: f.size,
                data: f.data,
            });
        }
        let fetch = Fetch {
            first,
            end: self.journal.records.len(),
        };
        if let Some((_, _, value)) = program {
            self.consume(at, Some(fetch), &[value]);
        } else if sample.kind == CycleKind::Fetch {
            self.shift(Some(fetch));
        }
    }

    // Only decode can consume these candidates. A redirect always reads the
    // target pair before the next Insn. Even the discarded reads on expired
    // DBcc and TRAPV are displaced by that pair (top-m68000/microprogram.json
    // forms 1291, 1388 and 1402). No lookup by PC, data, or current bank.
    fn shift(&mut self, newest: Option<Fetch>) {
        self.shadow.ir = self.shadow.irc;
        self.shadow.irc = newest;
    }

    /// The Z80 callback immediately precedes After, even for an indexed
    /// terminal opcode. Consume its receipt exactly once on that transfer.
    /// The 68000 callback follows Insn or exposes IRC at a dispatch phase.
    pub fn decode(&mut self, at: Time, event: DecodeEvent) {
        self.complete_through(at);
        match event {
            DecodeEvent::M68kWord { address, word } => {
                let Some(open) = &mut self.shadow.open else {
                    return;
                };
                if open.pc.wrapping_add(open.bytes) != address
                    || open.expected.is_some_and(|len| open.bytes >= len)
                {
                    return;
                }
                let origin = if open.bytes == 0 {
                    open.expected = Some(u32::from(listing::m68k_bytes(word)));
                    self.shadow.ir.take()
                } else {
                    self.shadow.irc
                };
                let origin = origin.filter(|fetch| {
                    self.journal
                        .records
                        .get(fetch.first)
                        .is_some_and(|row| row.logical == u64::from(address & 0x00ff_ffff))
                });
                self.consume(at, origin, &word.to_be_bytes());
            }
            DecodeEvent::Z80Byte {
                seq,
                address,
                value,
            } => {
                self.shadow.z80 = Some((seq, address, value));
            }
        }
    }

    fn consume(&mut self, at: Time, origin: Option<Fetch>, data: &[u8]) {
        let Some(mut open) = self.shadow.open else {
            return;
        };
        let (size, value) = match *data {
            [byte] => (Size::Byte, u32::from(byte)),
            [a, b] => (Size::Word, u32::from(u16::from_le_bytes([a, b]))),
            _ => unreachable!(),
        };
        let origin = origin.filter(|fetch| {
            let parts = &self.journal.records[fetch.first..fetch.end];
            let mut offset = 0;
            for part in parts {
                let end = offset + part.size as usize;
                if part.part.byte as usize != offset
                    || data.get(offset..end) != Some(&part.data.to_le_bytes()[..part.size as usize])
                {
                    return false;
                }
                offset = end;
            }
            offset == data.len()
        });
        let count = origin.map_or(1, |fetch| fetch.end - fetch.first);
        let Some(event) = self.key(at, count) else {
            self.shadow.open = None;
            return;
        };
        let logical = u64::from(open.pc);
        if let Some(fetch) = origin {
            for index in fetch.first..fetch.end {
                let part = self.journal.records[index];
                self.journal.records.push(EvidenceRecord {
                    part: EvidencePart {
                        event,
                        byte: open.bytes + part.part.byte,
                    },
                    logical,
                    kind: EvidenceKind::Instruction {
                        fetch: Some(part.part),
                    },
                    ..part
                });
            }
        } else {
            self.journal.records.push(EvidenceRecord {
                part: EvidencePart {
                    event,
                    byte: open.bytes,
                },
                logical,
                kind: EvidenceKind::Instruction { fetch: None },
                backing: EvidenceBacking::Unknown,
                size,
                data: value,
            });
        }
        open.bytes += size as u32;
        self.shadow.open = Some(open);
    }
}

#[cfg(test)]
mod tests;
