// SPDX-License-Identifier: MPL-2.0
//! Evidence used by the PC Engine guest diagnostics.
//!
//! 1. Board quirk 10 gives about 1.25 µs as the usual controller settling
//!    interval. Warn about earlier reads as an advisory. U-1653 tracks the
//!    actual electrical limits.
//! 2. `HuC6260` quirk 2 documents palette-port contention during active output
//!    (hardware observations). Report the access with a potential artifact,
//!    leaving the actual pixels and duration to U-1631.
//! 3. `HuC6280` §§7–8 document level-sensitive IRQ1/IRQ2 and deferred
//!    acceptance until block retirement. Require an eligible sample and a
//!    later sample confirming withdrawal during that same block instruction.
//!
//! `HuC6270` quirk 1 permits reusing the low write latch. There is no general
//! requirement for consecutive ST0/ST1/ST2 writes.

use top_core::pce::{PceFact, PceObservation, TransferPhase};
use top_host_api::{
    PceAccessRole, PceAddress, PceFault, PceFaultKind, PceFaultsView, ProfileAddress, Time,
};
use top_time::PceTimebase as Grid;

const PAD_USUAL_CLOCKS: u64 = 27;

#[derive(Default)]
pub(super) struct Faults {
    rows: [Option<PceFault>; 4],
    select: Option<(Time, u8)>,
    instruction: Option<ProfileAddress>,
    block: bool,
    pulses: [Option<Time>; 2],
}

impl Faults {
    pub(super) fn clear(&mut self) {
        self.rows.fill(None);
    }

    pub(super) fn gap(&mut self) {
        self.select = None;
        self.instruction = None;
        self.block = false;
        self.pulses.fill(None);
    }

    pub(super) fn view(&self) -> PceFaultsView {
        PceFaultsView {
            findings: self.rows.iter().flatten().copied().collect(),
        }
    }

    pub(super) fn opcode(&mut self, address: ProfileAddress, opcode: u8) {
        self.instruction = Some(address);
        self.block = top_probe::huc6280::opcode(opcode).mode == top_probe::huc6280::Mode::Blk;
        self.pulses.fill(None);
    }

    pub(super) fn event(&mut self, PceObservation { at, fact }: PceObservation) {
        match fact {
            PceFact::ControllerPins(pins) => self.select = Some((at, pins)),
            PceFact::Transfer {
                address:
                    PceAddress::Mapped {
                        physical: 0x1f_f000..=0x1f_f3ff,
                        ..
                    },
                role,
                phase: TransferPhase::Strobe { .. },
                write: false,
                ..
            } if role != PceAccessRole::BlockRead => {
                if let Some((selected, pins)) = self.select
                    && pins & 2 == 0
                {
                    let clocks = at.edge.saturating_sub(selected.edge) / Grid::MASTER;
                    if clocks < PAD_USUAL_CLOCKS {
                        self.report(0, PceFaultKind::PadSelectInterval, at, Some(clocks), None);
                    }
                }
            }
            PceFact::ActivePaletteWrite => {
                self.report(1, PceFaultKind::ActivePaletteWrite, at, None, None);
            }
            PceFact::IrqSample { raw, masked } if self.block => {
                for (index, bit) in [(0, 1), (1, 2)] {
                    if masked & bit != 0 {
                        self.pulses[index].get_or_insert(at);
                    } else if raw & bit == 0
                        && let Some(since) = self.pulses[index].take()
                    {
                        let clocks = (at.edge - since.edge) / Grid::MASTER;
                        self.report(
                            index + 2,
                            PceFaultKind::BlockIrqWithdrawn,
                            at,
                            Some(clocks),
                            Some(bit),
                        );
                    }
                }
            }
            PceFact::InstructionRetired { .. } | PceFact::IrqAccept => {
                self.instruction = None;
                self.block = false;
                self.pulses.fill(None);
            }
            PceFact::Reset => self.gap(),
            _ => {}
        }
    }

    fn report(
        &mut self,
        slot: usize,
        kind: PceFaultKind,
        at: Time,
        interval: Option<u64>,
        source: Option<u8>,
    ) {
        let row = self.rows[slot].get_or_insert(PceFault {
            kind,
            first: at,
            last: at,
            count: 0,
            instruction: self.instruction,
            interval,
            source,
        });
        row.last = at;
        row.count = row.count.saturating_add(1);
        row.instruction = self.instruction;
        row.interval = interval;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_observed_eligible_pulses_that_disappear_inside_the_block_are_reported() {
        let mut faults = Faults::default();
        let pc = ProfileAddress {
            pc: 0xe000,
            bank: Some(0),
        };
        faults.opcode(pc, 0x73);
        for (clock, raw, masked) in [(3, 3, 2), (6, 2, 0), (12, 0, 0)] {
            faults.event(PceObservation {
                at: Time::pce(clock * Grid::MASTER),
                fact: PceFact::IrqSample { raw, masked },
            });
        }
        let view = faults.view();
        assert_eq!(view.findings.len(), 1);
        assert_eq!(view.findings[0].kind, PceFaultKind::BlockIrqWithdrawn);
        assert_eq!(view.findings[0].source, Some(2));
        assert_eq!(view.findings[0].interval, Some(9));
    }
}
