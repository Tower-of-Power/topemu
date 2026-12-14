// SPDX-License-Identifier: MPL-2.0
//! Host-only last-writer history for stand-alone MD RAM. The board supplies
//! physical mutations in application order. The CPU's write probe supplies
//! exact provenance when it consumes the receipt.

use super::{M68K, Z80};
use alloc::{vec, vec::Vec};
use top_core::{Apply, Event, Flow, MdRam, MdRamWrite, Observer, ProbeEvent, Rewind, Time};
use top_host_api::{AppliedWrite, LastWriter, WriterOrigin};

const WORK_BYTES: usize = 0x1_0000;
const SOUND_BYTES: usize = 0x2000;

pub(super) struct Writers {
    from: Time,
    through: Time,
    bytes: Vec<Option<AppliedWrite>>,
    // Only the current core call is staged. Retention folds it into the
    // fixed-size table in board application order.
    journal: Vec<(MdRamWrite, WriterOrigin)>,
    shadow: Shadow,
    #[cfg(test)]
    pub(crate) publications: usize,
    #[cfg(test)]
    pub(crate) applications: usize,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Shadow {
    pcs: [Option<u32>; 2],
    pending: [Option<usize>; 2],
}

impl Writers {
    pub fn new(cut: Time) -> Self {
        Self {
            from: cut,
            through: cut,
            bytes: vec![None; WORK_BYTES + SOUND_BYTES],
            journal: Vec::new(),
            shadow: Shadow::default(),
            #[cfg(test)]
            publications: 0,
            #[cfg(test)]
            applications: 0,
        }
    }

    pub fn reset(&mut self, cut: Time) {
        self.from = cut;
        self.through = cut;
        self.bytes.fill(None);
        self.journal.clear();
        self.shadow = Shadow::default();
    }

    pub fn retain(&mut self, cut: Time) {
        self.through = cut;
        self.shadow.pending = [None; 2];
        for (write, origin) in self.journal.drain(..) {
            #[cfg(test)]
            {
                self.publications += 1;
            }
            let index = index(write.storage, write.offset);
            let record = AppliedWrite {
                origin,
                source: if write.master == 0 { M68K } else { Z80 },
                lanes: write.lanes,
                value: u64::from(write.value & 0xff),
                at: write.at,
            };
            if write.lanes == 3 {
                debug_assert_eq!(write.offset & 1, 0, "word writes start on an even byte");
                self.bytes[index] = Some(AppliedWrite {
                    value: u64::from(write.value >> 8),
                    ..record
                });
                self.bytes[index + 1] = Some(record);
            } else {
                self.bytes[index] = Some(record);
            }
        }
    }

    pub fn discard(&mut self) {
        self.journal.clear();
        self.shadow.pending = [None; 2];
    }

    pub fn last_writer(&self, storage: MdRam, offset: u16) -> LastWriter {
        self.bytes[index(storage, offset)].map_or(
            LastWriter::UnknownBeforeCoverage {
                from: self.from,
                through: self.through,
            },
            |write| LastWriter::Covered {
                from: self.from,
                through: self.through,
                write,
            },
        )
    }
}

fn index(storage: MdRam, offset: u16) -> usize {
    usize::from(offset)
        + match storage {
            MdRam::Work => 0,
            MdRam::Sound => WORK_BYTES,
        }
}

fn origin(master: u8, pc: Option<u32>) -> WriterOrigin {
    let mask = if master == 0 { 0xff_ffff } else { 0xffff };
    pc.map_or(WriterOrigin::Unknown, |pc| WriterOrigin::Instruction {
        pc: pc & mask,
    })
}

pub(super) struct WriterObserver<'a, O> {
    pub base: &'a mut O,
    pub writers: &'a mut Writers,
}

impl<O: Observer> Observer for WriterObserver<'_, O> {
    type Reason = O::Reason;
    const ENABLED: bool = true;
    const BUS_PROBES: u8 = O::BUS_PROBES | top_core::bus_probes::WRITE;
    const BUS_STREAMS: bool = O::BUS_STREAMS;
    const MD_RAM_WRITES: bool = true;
    const STACK_BOUNDARIES: bool = O::STACK_BOUNDARIES;

    fn md_stack(&mut self, master: u8, event: top_core::observe::StackBoundary, bank: u16) {
        self.base.md_stack(master, event, bank);
    }

    fn md_ram_write(&mut self, write: MdRamWrite) {
        let master = usize::from(write.master);
        if let Some(&pc) = self.writers.shadow.pcs.get(master)
            && let Some(pending) = self.writers.shadow.pending.get_mut(master)
        {
            #[cfg(test)]
            {
                self.writers.applications += 1;
            }
            let origin = origin(write.master, pc);
            *pending = Some(self.writers.journal.len());
            self.writers.journal.push((write, origin));
        }
    }

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        use top_core::observe::InputKind;
        let shadow = &mut self.writers.shadow;
        let write_probe = if O::BUS_PROBES & top_core::bus_probes::READ != 0
            && let ProbeEvent::AfterWithStatus {
                master,
                addr,
                size,
                pc,
                data,
                kind,
                at,
                ..
            } = *event
        {
            ProbeEvent::After {
                master,
                addr,
                size,
                pc,
                data,
                kind,
                at,
            }
        } else {
            *event
        };
        match write_probe {
            ProbeEvent::Insn { master, pc, .. } => {
                if let Some(slot) = shadow.pcs.get_mut(usize::from(master)) {
                    *slot = Some(pc);
                }
            }
            ProbeEvent::InsnEnd { master, .. }
            | ProbeEvent::Accept {
                master,
                kind: InputKind::Interrupt | InputKind::Reset,
                ..
            } => {
                if let Some(slot) = shadow.pcs.get_mut(usize::from(master)) {
                    *slot = None;
                }
            }
            ProbeEvent::After {
                master,
                addr,
                pc,
                at,
                kind,
                ..
            } if kind.is_write() => {
                if let Some(pending) = shadow.pending.get_mut(usize::from(master))
                    && let Some(index) = *pending
                    && let Some((write, stored_origin)) = self.writers.journal.get_mut(index)
                    && write.at.edge == at
                    && write.address == addr
                {
                    *stored_origin = origin(master, pc);
                    *pending = None;
                }
            }
            _ => {}
        }
        self.base.probe(event, resumed)
    }

    fn event(&mut self, master: u8, event: &Event) {
        self.base.event(master, event);
    }

    fn apply(&mut self, resource: u16, event: &Apply) {
        self.base.apply(resource, event);
    }
}

impl<O: Rewind> Rewind for WriterObserver<'_, O> {
    type Mark = (O::Mark, Shadow, usize, [Option<WriterOrigin>; 2]);

    fn mark(&mut self) -> Self::Mark {
        (
            self.base.mark(),
            self.writers.shadow,
            self.writers.journal.len(),
            self.writers
                .shadow
                .pending
                .map(|i| i.map(|i| self.writers.journal[i].1)),
        )
    }

    fn rewind(&mut self, (base, shadow, len, origins): &Self::Mark) {
        self.base.rewind(base);
        self.writers.shadow = *shadow;
        self.writers.journal.truncate(*len);
        for (index, origin) in shadow.pending.into_iter().zip(*origins) {
            if let Some((index, origin)) = index.zip(origin) {
                self.writers.journal[index].1 = origin;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_probe::Mux;

    #[test]
    fn later_application_wins_on_the_same_edge() {
        let mut writers = Writers::new(Time::md(0));
        let mut mux = Mux::default();
        let mut observer = WriterObserver {
            base: &mut mux,
            writers: &mut writers,
        };
        let write = MdRamWrite {
            master: 0,
            storage: MdRam::Sound,
            address: 0xa0_0001,
            offset: 1,
            lanes: 1,
            value: 0x11,
            at: Time::md(42),
        };
        observer.md_ram_write(write);
        observer.md_ram_write(MdRamWrite {
            master: 1,
            address: 0x2001,
            value: 0x22,
            ..write
        });
        writers.retain(Time::md(43));
        assert_eq!(
            writers.last_writer(MdRam::Sound, 1),
            LastWriter::Covered {
                from: Time::md(0),
                through: Time::md(43),
                write: AppliedWrite {
                    origin: WriterOrigin::Unknown,
                    source: Z80,
                    lanes: 1,
                    value: 0x22,
                    at: Time::md(42),
                },
            }
        );
    }
}
