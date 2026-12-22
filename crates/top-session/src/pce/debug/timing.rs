// SPDX-License-Identifier: MPL-2.0
//! Timing panels built from retained `HuC6280` transfer and interrupt facts.
//!
//! The `HuC6280` module header describes block transfers (§7), IRQ priority and
//! sampling (§8), clock changes (§11), and the fixed video wait and contention
//! retry (§12). This log measures the observed edges and counts each retry
//! quantum. A write finishes its fixed idle after the strobe. Block and speed
//! instruction intervals cover fetch through retirement.

use alloc::collections::VecDeque;

use top_core::pce::{
    IRQ1_VECTOR, IRQ2_VECTOR, NMI_VECTOR, PceFact, PceObservation, TIMER_VECTOR, TransferPhase,
};
use top_host_api::{
    PceAccessRole, PceAddress, PceBankAddress, PceInstructionTiming, PceIrqLatency, PceIrqSource,
    PceTimingView, PceVideoWait, Time,
};
use top_time::PceTimebase as Grid;

const ROWS: usize = 512;

pub(super) struct Ring<T> {
    rows: VecDeque<T>,
    evictions: u64,
}

impl<T> Default for Ring<T> {
    fn default() -> Self {
        Self {
            rows: VecDeque::new(),
            evictions: 0,
        }
    }
}

impl<T> Ring<T> {
    pub(super) fn push(&mut self, row: T) {
        if self.rows.len() == ROWS {
            self.rows.pop_front();
            self.evictions = self.evictions.saturating_add(1);
        }
        self.rows.push_back(row);
    }
}

#[derive(Default)]
struct Live {
    wait: Option<PceVideoWait>,
    instruction: Option<PceInstructionTiming>,
    /// IRQ2, IRQ1, timer and NMI, in this order.
    asserted: [Option<Time>; 4],
    eligible: [Option<Time>; 3],
    /// Snapshot from the last CPU poll, which can precede a strobe that
    /// deasserts the sampled pin.
    sampled: [IrqEdges; 3],
    accept: Option<(Time, [IrqEdges; 4])>,
}

#[derive(Clone, Copy, Default)]
struct IrqEdges {
    asserted: Option<Time>,
    eligible: Option<Time>,
}

#[derive(Default)]
pub(super) struct Timing {
    live: Live,
    gaps: u64,
    waits: Ring<PceVideoWait>,
    instructions: Ring<PceInstructionTiming>,
    irqs: Ring<PceIrqLatency>,
    pub(super) recording: bool,
}

impl Timing {
    pub(super) fn gap(&mut self) {
        self.live = Live::default();
        self.gaps = self.gaps.saturating_add(1);
    }

    pub(super) fn clear(&mut self) {
        self.live = Live::default();
        self.waits = Ring::default();
        self.instructions = Ring::default();
        self.irqs = Ring::default();
        self.gaps = 0;
    }

    pub(super) fn view(&self) -> PceTimingView {
        PceTimingView {
            recording: self.recording,
            gaps: self.gaps,
            wait_evictions: self.waits.evictions,
            instruction_evictions: self.instructions.evictions,
            irq_evictions: self.irqs.evictions,
            waits: self.waits.rows.iter().copied().collect(),
            instructions: self.instructions.rows.iter().copied().collect(),
            irqs: self.irqs.rows.iter().copied().collect(),
        }
    }

    pub(super) fn observe(&mut self, PceObservation { at, fact }: PceObservation) {
        match fact {
            PceFact::Transfer {
                seq,
                address,
                role,
                write,
                phase,
            } => {
                self.transfer(seq, address, role, write, phase, at);
            }
            PceFact::VideoWaitEnd { seq, master_clocks } => {
                self.finish_wait(seq, master_clocks, at);
            }
            PceFact::InstructionStart {
                cpu,
                cycle_master_clocks,
            } => {
                self.live.instruction =
                    PceBankAddress::new(cpu.mpr[usize::from(cpu.pc >> 13)], cpu.pc & 0x1fff).map(
                        |bank| PceInstructionTiming {
                            pc: cpu.pc,
                            bank,
                            opcode: 0,
                            start: at,
                            end: at,
                            start_cycle_master_clocks: cycle_master_clocks,
                            block_reads: 0,
                            block_writes: 0,
                            video_wait_master_clocks: 0,
                        },
                    );
            }
            PceFact::InstructionRetired { pc, opcode, .. } => self.retire(pc, opcode, at),
            PceFact::IrqPins { levels, changed } => {
                for (mask, index) in [(1, 0), (2, 1), (4, 3)] {
                    if changed & mask != 0 {
                        self.irq_level(index, levels & mask != 0, at);
                    }
                }
            }
            PceFact::IrqTimer(high) => self.irq_level(2, high, at),
            PceFact::IrqSample { masked, .. } => self.sample(masked, at),
            PceFact::IrqAccept => {
                let [irq2, irq1, timer] = self.live.sampled;
                let nmi = IrqEdges {
                    asserted: self.live.asserted[3].take(),
                    eligible: None,
                };
                self.live.accept = Some((at, [irq2, irq1, timer, nmi]));
            }
            PceFact::Handler { vector, pc } => self.handler(vector, pc, at),
            PceFact::Reset => self.gap(),
            _ => {}
        }
    }

    fn transfer(
        &mut self,
        seq: u32,
        address: PceAddress,
        role: PceAccessRole,
        write: bool,
        phase: TransferPhase,
        at: Time,
    ) {
        if matches!(phase, TransferPhase::Strobe { .. })
            && let Some(instruction) = &mut self.live.instruction
        {
            match role {
                PceAccessRole::BlockRead => instruction.block_reads += 1,
                PceAccessRole::BlockWrite => instruction.block_writes += 1,
                PceAccessRole::Opcode => {
                    if let PceAddress::Mapped { physical, .. } = address
                        && let Some(bank) = PceBankAddress::from_physical(physical)
                    {
                        instruction.bank = bank;
                    }
                }
                _ => {}
            }
        }
        if !matches!(
            address,
            PceAddress::Mapped {
                physical: 0x1f_e000..=0x1f_e7ff,
                ..
            } | PceAddress::St(_)
        ) || role == PceAccessRole::ResetVector
        {
            return;
        }
        if phase == TransferPhase::Request {
            self.live.wait = Some(PceVideoWait {
                seq,
                address,
                role,
                write,
                request: at,
                strobe: at,
                end: at,
                fixed_master_clocks: 0,
                contention_master_clocks: 0,
            });
        } else if let Some(wait) = self.live.wait.as_mut().filter(|wait| wait.seq == seq) {
            match phase {
                TransferPhase::Retry => wait.contention_master_clocks += Grid::RETRY / Grid::MASTER,
                TransferPhase::Strobe { .. } => {
                    wait.address = address;
                    wait.strobe = at;
                }
                TransferPhase::Request => {}
            }
        }
    }

    fn finish_wait(&mut self, seq: u32, master_clocks: u8, at: Time) {
        let Some(mut wait) = self.live.wait.take().filter(|wait| wait.seq == seq) else {
            self.gaps = self.gaps.saturating_add(1);
            return;
        };
        wait.end = at;
        wait.fixed_master_clocks = master_clocks;
        if let Some(instruction) = &mut self.live.instruction {
            instruction.video_wait_master_clocks +=
                u64::from(master_clocks) + wait.contention_master_clocks;
        }
        self.waits.push(wait);
    }

    fn retire(&mut self, pc: u16, opcode: u8, at: Time) {
        let instruction = self.live.instruction.take();
        if !matches!(opcode, 0x54 | 0xd4 | 0x73 | 0xc3 | 0xd3 | 0xe3 | 0xf3) {
            return;
        }
        if let Some(mut row) = instruction.filter(|row| row.pc == pc) {
            row.opcode = opcode;
            row.end = at;
            self.instructions.push(row);
        } else {
            self.gaps = self.gaps.saturating_add(1);
        }
    }

    fn irq_level(&mut self, index: usize, high: bool, at: Time) {
        if index == 3 {
            if high {
                self.live.asserted[index].get_or_insert(at);
            }
        } else {
            self.live.asserted[index] = high.then_some(at);
            self.live.eligible[index] = None;
        }
    }

    fn sample(&mut self, masked: u8, at: Time) {
        for index in 0..3 {
            self.live.sampled[index] = if masked & (1 << index) != 0 {
                IrqEdges {
                    asserted: self.live.asserted[index],
                    eligible: Some(*self.live.eligible[index].get_or_insert(at)),
                }
            } else {
                IrqEdges::default()
            };
        }
    }

    fn handler(&mut self, vector: u16, pc: u16, at: Time) {
        let (index, source) = match vector {
            IRQ2_VECTOR => (0, PceIrqSource::Irq2),
            IRQ1_VECTOR => (1, PceIrqSource::Irq1),
            TIMER_VECTOR => (2, PceIrqSource::Timer),
            NMI_VECTOR => (3, PceIrqSource::Nmi),
            _ => return,
        };
        let (accepted, edges) = self.live.accept.take().map_or_else(
            || (None, IrqEdges::default()),
            |(accept, edges)| (Some(accept), edges[index]),
        );
        if edges.asserted.is_none() || accepted.is_none() {
            self.gaps = self.gaps.saturating_add(1);
        }
        self.live.eligible = [None; 3];
        self.irqs.push(PceIrqLatency {
            source,
            asserted: edges.asserted,
            eligible: edges.eligible,
            accepted,
            handler: at,
            vector,
            pc,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(timing: &mut Timing, clocks: u64, fact: PceFact) {
        timing.observe(PceObservation {
            at: Time::pce(clocks * Grid::MASTER),
            fact,
        });
    }

    #[test]
    fn irq_pairing_uses_the_sample_before_a_strobe_deasserts_the_pin() {
        let mut timing = Timing::default();
        for (clock, fact) in [
            (
                3,
                PceFact::IrqPins {
                    levels: 2,
                    changed: 2,
                },
            ),
            (6, PceFact::IrqSample { raw: 2, masked: 0 }),
            (9, PceFact::IrqSample { raw: 2, masked: 2 }),
            (12, PceFact::IrqSample { raw: 2, masked: 2 }),
            (
                12,
                PceFact::IrqPins {
                    levels: 0,
                    changed: 2,
                },
            ),
            (12, PceFact::IrqAccept),
            (
                36,
                PceFact::Handler {
                    vector: IRQ1_VECTOR,
                    pc: 0xe123,
                },
            ),
        ] {
            feed(&mut timing, clock, fact);
        }
        let view = timing.view();
        assert_eq!(
            view.irqs,
            [PceIrqLatency {
                source: PceIrqSource::Irq1,
                asserted: Some(Time::pce(3 * Grid::MASTER)),
                eligible: Some(Time::pce(9 * Grid::MASTER)),
                accepted: Some(Time::pce(12 * Grid::MASTER)),
                handler: Time::pce(36 * Grid::MASTER),
                vector: IRQ1_VECTOR,
                pc: 0xe123,
            }]
        );
        assert_eq!(view.gaps, 0);
    }

    #[test]
    fn crossing_a_gap_never_reuses_irq_edges_and_eviction_is_counted() {
        let mut timing = Timing::default();
        feed(&mut timing, 1, PceFact::IrqTimer(true));
        feed(&mut timing, 2, PceFact::IrqAccept);
        timing.gap();
        for clocks in 3..=u64::try_from(ROWS).unwrap() + 3 {
            feed(
                &mut timing,
                clocks,
                PceFact::Handler {
                    vector: TIMER_VECTOR,
                    pc: 0xe123,
                },
            );
        }
        let view = timing.view();
        assert_eq!(view.irqs.len(), ROWS);
        assert!(
            view.irqs
                .iter()
                .all(|row| row.asserted.is_none() && row.accepted.is_none())
        );
        assert_eq!(view.gaps, u64::try_from(ROWS).unwrap() + 2);
        assert_eq!(view.irq_evictions, 1);
    }
}
