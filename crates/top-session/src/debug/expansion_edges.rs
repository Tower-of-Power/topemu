// SPDX-License-Identifier: MPL-2.0
//! Expansion transfers share the physical CDL's opcode order within each CPU.
//! Each admitted start remembers the action leading into it. No speculative
//! callback changes an older row. Rewind restores lengths and pending actions.
//! At freeze, replay the retained prefix in hardware order against its pins.
//!
//! SH-2 observations (high confidence for the implemented model):
//! 1. The branch leaves PC at the slot and latches a target. EX reports that
//!    target on the slot, after the instruction breakpoint and UBC veto.
//! 2. Only a retiring slot redirects the queue. Require that redirect and
//!    consumption at the latched PC. Entry and reset flush pending transfers,
//!    even when the handler happens to start at the expected destination.
//!
//! References: `crates/top-sh7604/src/isa.rs:369-402,631-656,698-708`,
//! `crates/top-sh7604/src/master.rs:654-663,1663-1690,2604-2629,2756-2786,4212-4218,4265-4269,4529-4572`.

use super::evidence::EdgeRecorder;
use alloc::{vec, vec::Vec};
use top_core::{
    observe::{StackBoundary, StackFlow},
    sh2_decode::{Instruction, decode},
};
use top_host_api::{
    DebugError, MdEdgeCut,
    evidence::{
        ContinuitySegment, EvidenceBacking, EvidenceCut, EvidenceKey, EvidenceKind, EvidenceRecord,
        EvidenceView, OccurrenceId, ProducerKind, QualifiedLocation, Size,
    },
};
use top_probe::flow::{Flow, FlowEvent, Transfer, TransferKind};
use top_time::{DomainTimebase, Epoch};

// The joint dictionary has seven entries including two non-CPU producers.
const N: usize = 7;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Incoming {
    #[default]
    Next,
    Jump,
    Call,
    Return,
    Interrupt,
    Exception,
    SlotJump,
    SlotCall,
    SlotReturn,
    Commit,
    Unavailable,
    Gap,
}

impl Incoming {
    fn slot(self) -> bool {
        matches!(self, Self::SlotJump | Self::SlotCall | Self::SlotReturn)
    }

    fn retirement(self, from: QualifiedLocation) -> Flow {
        let kind = match self {
            Self::Jump | Self::SlotJump => TransferKind::Jump,
            Self::Call | Self::SlotCall => TransferKind::Call,
            Self::Return | Self::SlotReturn => TransferKind::Return { expected: None },
            Self::Interrupt => return Flow::Interrupt(from),
            Self::Exception => return Flow::Exception,
            Self::Gap | Self::Unavailable => return Flow::Gap,
            Self::Next | Self::Commit => return Flow::Retire(None),
        };
        Flow::Retire(Some(Transfer {
            kind,
            delayed: self.slot(),
            read: None,
        }))
    }
}

#[derive(Default, Clone, Copy)]
struct Cpu {
    pending: Option<(u32, Incoming)>,
    slot_target: Option<u32>,
    jump: bool,
    prefix: bool,
    missing_byte: bool,
}

impl Cpu {
    fn take(&mut self, pc: u32) -> Incoming {
        match self.pending.take() {
            Some((target, action)) if target == pc => action,
            Some(_) => Incoming::Gap,
            None => Incoming::Next,
        }
    }
}

#[derive(Default, Clone, Copy)]
pub(crate) struct Mark {
    cpus: [Cpu; 8], // indexed by hardware master, Sub is 7
    lengths: [usize; N],
    dropped: u64,
}

#[derive(Default)]
pub(crate) struct Log {
    cursor: Mark,
    incoming: [Vec<Incoming>; N],
}

// Even after a clear each producer can retain its own allocation.
pub(crate) const BUDGET: usize = EdgeRecorder::MAX_PAYLOAD_BYTES
    + N * top_host_api::evidence::MAX_RECORDS * size_of::<Incoming>()
    + top_host_api::evidence::MAX_RECORDS * size_of::<Pin>()
    + 4 * size_of::<Mark>()
    + size_of::<Log>();

fn index(key: EvidenceKey) -> usize {
    usize::from(key.producer.0 - 1)
}

// Only byte records have matching transfer observations. Mode 1 also
// retains SSP1601 words under the same producer ID as the 32X CD slave.
fn instruction_byte(row: &EvidenceRecord) -> bool {
    row.size == Size::Byte && matches!(row.kind, EvidenceKind::Instruction { .. })
}

fn opcode(row: &EvidenceRecord) -> bool {
    row.part.byte == 0 && instruction_byte(row)
}

// A stale operand invalidates the outgoing transfer. An incoming edge
// still has a destination if the opcode itself remains pinned.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Pin {
    Missing,
    OpcodeOnly,
    Complete,
}

// Each consumed byte can have a different event, mapping or store, with
// other producers and bus cycles in between. Fold each byte's own pin into
// its instruction start before replaying starts in cut order.
fn instruction_pins(view: EvidenceView<'_>, current_bytes: &[bool]) -> Vec<Pin> {
    #[derive(Clone, Copy)]
    struct Open {
        start: usize,
        next: u32,
        opcode_bytes: u32,
        required: u32,
    }

    let rows = view.records();
    let mut pins = vec![Pin::Missing; rows.len()];
    let mut open: [Option<Open>; N] = [None; N];
    for (pos, row) in rows.iter().enumerate() {
        if !instruction_byte(row) {
            continue;
        }
        let i = index(row.part.event);
        if row.part.byte == 0 {
            let width = if row.part.event.producer == super::md_evidence::SOUND {
                1
            } else {
                2
            };
            open[i] = Some(Open {
                start: pos,
                next: 0,
                opcode_bytes: width,
                required: width,
            });
        }
        // Clear can leave the suffix of an earlier instruction.
        let Some(current) = &mut open[i] else {
            continue;
        };
        let first = &rows[current.start];
        let pin = &mut pins[current.start];
        if first.logical != row.logical
            || current.next != row.part.byte
            || !matches!(row.backing, EvidenceBacking::Physical(_))
            || !current_bytes[pos]
        {
            if current.next >= current.opcode_bytes {
                *pin = Pin::OpcodeOnly;
            }
            // No later byte can repair a hole.
            open[i] = None;
            continue;
        }
        if current.next == 1
            && matches!(
                view.producers()[i].kind,
                ProducerKind::Cpu { isa: "m68000" }
            )
        {
            let word = u16::try_from(first.data << 8 | row.data).expect("two byte records");
            current.required = u32::from(top_probe::listing::m68k_bytes(word));
        }
        current.next += 1;
        if current.next >= current.required {
            *pin = Pin::Complete;
        } else if current.next >= current.opcode_bytes {
            *pin = Pin::OpcodeOnly;
        }
    }
    pins
}

impl Log {
    pub fn mark(&self) -> Mark {
        self.cursor
    }

    pub fn rewind(&mut self, mark: Mark) {
        self.cursor = mark;
        for (rows, len) in self.incoming.iter_mut().zip(mark.lengths) {
            rows.truncate(len);
        }
    }

    // Cooperative 32X can already have executed a private suffix beyond T.
    pub fn clear_prefix(&mut self, prefix: &[EvidenceRecord]) {
        self.cursor.dropped = 0;
        let mut counts = [0; N];
        for row in prefix.iter().filter(|r| opcode(r)) {
            counts[index(row.part.event)] += 1;
        }
        for (i, count) in counts.into_iter().enumerate() {
            self.incoming[i].drain(..count);
            self.cursor.lengths[i] -= count;
        }
    }

    fn append(&mut self, key: EvidenceKey, action: Incoming) {
        let i = index(key);
        self.incoming[i].push(action);
        self.cursor.lengths[i] += 1;
    }

    pub fn reset(&mut self, master: u8) {
        self.cursor.cpus[usize::from(master)] = Cpu::default();
    }

    pub fn missing(&mut self, master: u8) {
        self.reset(master);
        self.cursor.dropped = self.cursor.dropped.saturating_add(1);
    }

    pub fn boundary(&mut self, master: u8, event: StackBoundary) {
        let cpu = &mut self.cursor.cpus[usize::from(master)];
        let action = match event.flow {
            StackFlow::Call { .. } => Incoming::Call,
            StackFlow::Return { .. } => Incoming::Return,
            StackFlow::Interrupt => Incoming::Interrupt,
            StackFlow::Exception { .. } => Incoming::Exception,
            StackFlow::Ordinary if cpu.jump => Incoming::Jump,
            StackFlow::Ordinary => Incoming::Next,
        };
        let action = if cpu.missing_byte && action != Incoming::Next {
            Incoming::Unavailable
        } else {
            action
        };
        cpu.pending = (action != Incoming::Next).then_some((event.pc, action));
        cpu.jump = false;
    }

    pub fn bytes(&mut self, master: u8, start: bool, data: &[u8], row: Option<&EvidenceRecord>) {
        let cpu = &mut self.cursor.cpus[usize::from(master)];
        if start {
            let Some(row) = row else {
                self.missing(master);
                return;
            };
            let incoming = cpu.take(u32::try_from(row.logical).expect("MD PC"));
            cpu.missing_byte = false;
            cpu.jump = match *data {
                [hi, lo] => u16::from_be_bytes([hi, lo]) & 0xffc0 == 0x4ec0,
                [byte] => byte == 0xe9,
                _ => false,
            };
            cpu.prefix = master == 1 && matches!(data, [0xdd | 0xfd]);
            self.append(row.part.event, incoming);
        } else {
            // A missing final operand leaves no later offset to expose the
            // hole at freeze. Remember the failed admission across rewind.
            cpu.missing_byte |= row.is_none();
            if cpu.prefix {
                cpu.jump = data == [0xe9];
                cpu.prefix = matches!(data, [0xdd | 0xfd]);
            }
        }
    }

    pub fn sh(&mut self, master: u8, key: EvidenceKey, pc: u32, word: u16, slot: Option<u32>) {
        let cpu = &mut self.cursor.cpus[usize::from(master)];
        let mut incoming = cpu.take(pc);
        cpu.slot_target = None;
        if incoming.slot() {
            if slot.is_some() {
                cpu.slot_target = slot;
            } else {
                incoming = Incoming::Gap;
            }
        }
        if slot.is_none() {
            let action = match decode(word) {
                Instruction::Jmp | Instruction::Braf => Some(Incoming::SlotJump),
                Instruction::Jsr | Instruction::Bsrf => Some(Incoming::SlotCall),
                Instruction::Rts | Instruction::Rte => Some(Incoming::SlotReturn),
                _ => None,
            };
            cpu.pending = action.map(|kind| (pc.wrapping_add(2), kind));
        }
        self.append(key, incoming);
    }

    pub fn redirect(&mut self, master: u8) {
        let cpu = &mut self.cursor.cpus[usize::from(master)];
        cpu.pending = cpu.slot_target.take().map(|pc| (pc, Incoming::Commit));
    }

    pub fn freeze<'a>(
        &self,
        cut: EvidenceCut<'a>,
        epoch: u64,
        current_bytes: &[bool],
    ) -> Result<MdEdgeCut<'a>, DebugError> {
        if current_bytes.len() != cut.view.records().len()
            || current_bytes.len() != cut.origins.len()
        {
            return Err(DebugError::Unavailable);
        }
        let origins = cut.origins.to_vec();
        let segment = ContinuitySegment(epoch);
        let mut recorder = EdgeRecorder::new(cut.view, segment, cut.cut, EdgeRecorder::MAX_EDGES)?;
        let mut replay: [Replay; N] = core::array::from_fn(|_| Replay::default());
        let mut unavailable = 0;
        let pins = instruction_pins(cut.view, current_bytes);
        for (pos, row) in cut.view.records().iter().enumerate() {
            if !opcode(row) {
                continue;
            }
            let key = row.part.event;
            let i = index(key);
            let cpu = &mut replay[i];
            let mut action = *self.incoming[i]
                .get(cpu.position)
                .ok_or(DebugError::InvalidTarget)?;
            let missing = pins[pos] == Pin::Missing;
            if (cpu.stale || missing || action == Incoming::Unavailable)
                && !action.slot()
                && !matches!(action, Incoming::Next | Incoming::Gap)
            {
                unavailable += 1;
                action = Incoming::Unavailable;
            }
            cpu.stale = pins[pos] != Pin::Complete || (action.slot() && cpu.stale);
            let location = match row.backing {
                EvidenceBacking::Physical(span) if !missing => {
                    // A complete transfer can outlive the sparse budget. Only
                    // its validated whole-store image can supply that edge.
                    let ordinal = origins[pos]
                        .generation
                        .or_else(|| {
                            cut.images
                                .iter()
                                .find(|image| image.store == span.store)
                                .map(|image| image.generation)
                        })
                        .ok_or(DebugError::Unavailable)?;
                    let occurrence = OccurrenceId { segment, ordinal };
                    cut.view
                        .location_scope(key.producer, row.logical, span, occurrence)?
                        .at(row.logical)
                }
                _ => None,
            };
            cpu.consume(&mut recorder, key, action, location);
        }
        Ok(MdEdgeCut {
            view: cut.view,
            cut: cut.cut,
            expansion_revision: Some(cut.mapping_revision),
            origins,
            images: cut.images.to_vec(),
            access: cut.access,
            edges: recorder.edges().copied().collect(),
            evicted: recorder.evicted(),
            lost: recorder.lost().saturating_add(self.cursor.dropped),
            unavailable,
        })
    }
}

#[derive(Default)]
struct Replay {
    position: usize,
    sequence: u64,
    last: Option<QualifiedLocation>,
    in_slot: bool,
    stale: bool,
}

impl Replay {
    fn consume(
        &mut self,
        recorder: &mut EdgeRecorder<'_>,
        mut key: EvidenceKey,
        incoming: Incoming,
        location: Option<QualifiedLocation>,
    ) {
        self.position += 1;
        // The CDL already merged the native clocks. The recorder compares
        // only successive phases of the same producer, always in one domain.
        let clock = DomainTimebase::new(Epoch::NTSC_CD);
        key.ordinal *= 2;
        let mut emit = |flow| {
            recorder.apply(
                FlowEvent {
                    key,
                    sequence: self.sequence,
                    flow,
                },
                &clock,
            );
            self.sequence += 1;
            key.ordinal += 1;
        };
        if let Some(from) = self.last {
            // A flush or missing redirect must never retire a pending slot.
            if self.in_slot == (incoming == Incoming::Commit) {
                emit(incoming.retirement(from));
            } else {
                emit(Flow::Gap);
            }
        }
        self.in_slot = incoming.slot() && self.last.is_some();
        self.last = location;
        emit(match location {
            Some(pc) if self.in_slot => Flow::DelaySlot(pc),
            Some(pc) => Flow::Execute(pc),
            None => Flow::Gap,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::{Time, evidence::ProducerId};

    #[test]
    fn flush_after_redirect_cannot_link_a_handler_at_the_expected_pc() {
        let mut log = Log::default();
        let key = |at| EvidenceKey {
            producer: ProducerId(3),
            at: Time::md(at),
            ordinal: 0,
        };
        log.sh(3, key(1), 8, 0x412b, None);
        log.sh(3, key(2), 10, 9, Some(0x20));
        log.redirect(3);
        let before_entry = log.mark();
        log.reset(3);
        log.sh(3, key(3), 0x20, 9, None);
        assert_eq!(log.incoming[2][2], Incoming::Next);
        log.rewind(before_entry);
        log.sh(3, key(3), 0x24, 9, None);
        assert_eq!(log.incoming[2][2], Incoming::Gap);
        log.rewind(before_entry);
        log.sh(3, key(3), 0x20, 9, None);
        assert_eq!(log.incoming[2][2], Incoming::Commit);
    }
}
