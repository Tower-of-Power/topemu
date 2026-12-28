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
//! 4. `HuC6270` quirk 1 gives one PC Engine VDC $8000 populated words. A write
//!    above them is dropped and still advances the address, and nothing is
//!    mirrored (single-source, Mesen2). U-1628 covers reads there. The VDC
//!    serves the write later than the port access, so no instruction is named.
//! 5. Board quirk 3 leaves the physical banks $88 to $F6 and $FC to $FE open on every
//!    supported board. The physical bus is undriven there. The $FF that a read returns is
//!    the board model's fixed fill (single-source, Mesen2), and a write has no effect.
//!    Banks that optional hardware can fill are left out, because programs probe them. So
//!    are opcode, operand and dummy accesses, which are not the program's data.
//!
//! `HuC6270` quirk 1 also permits reusing the low write latch. There is no general
//! requirement for consecutive ST0/ST1/ST2 writes.

use top_core::pce::{PceFact, PceObservation, TransferPhase, VideoOwner};
use top_host_api::{
    PceAccessRole, PceAddress, PceFault, PceFaultKind, PceFaultsView, ProfileAddress, Time,
};
use top_time::PceTimebase as Grid;

const PAD_USUAL_CLOCKS: u64 = 27;

/// Whether no supported board puts anything in the bank of `physical`.
const fn empty_bank(physical: u32) -> bool {
    matches!(physical >> 13, 0x88..=0xf6 | 0xfc..=0xfe)
}

#[derive(Default)]
pub(super) struct Faults {
    rows: [Option<PceFault>; 6],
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
            PceFact::Transfer {
                address: PceAddress::Mapped { physical, .. },
                role:
                    PceAccessRole::Data
                    | PceAccessRole::Stack
                    | PceAccessRole::BlockRead
                    | PceAccessRole::BlockWrite,
                phase: TransferPhase::Strobe { storage: None, .. },
                ..
            } if empty_bank(physical) => {
                self.report(5, PceFaultKind::EmptyBank, at, None, None);
                if let Some(row) = &mut self.rows[5] {
                    row.physical = Some(physical);
                }
            }
            PceFact::ActivePaletteWrite => {
                self.report(1, PceFaultKind::ActivePaletteWrite, at, None, None);
            }
            PceFact::VideoBus {
                owner: VideoOwner::CpuPort,
                address,
                write: true,
                storage: None,
                ..
            } => {
                self.report(4, PceFaultKind::UnpopulatedVramWrite, at, None, None);
                if let Some(row) = &mut self.rows[4] {
                    // The queued write can follow the instruction that asked for it.
                    row.instruction = None;
                    row.vram = Some(address);
                }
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
            vram: None,
            physical: None,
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
    use top_core::MemId;

    #[test]
    fn only_observed_eligible_pulses_that_disappear_inside_the_block_are_reported() {
        let mut faults = Faults::default();
        let pc = ProfileAddress {
            context: None,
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

    #[test]
    fn only_a_cpu_write_to_an_unpopulated_word_is_reported() {
        let mut faults = Faults::default();
        let store = MemId {
            path: *b"VRAM",
            key: 0,
        };
        for (owner, address, write, storage) in [
            (VideoOwner::CpuPort, 0x7fff, true, Some(store)),
            (VideoOwner::CpuPort, 0x8000, false, None),
            (VideoOwner::VramDma, 0x8000, true, None),
        ] {
            faults.event(video(owner, address, write, storage));
        }
        assert!(faults.view().findings.is_empty());
        for address in [0x8000, 0x8001] {
            faults.event(video(VideoOwner::CpuPort, address, true, None));
        }
        let view = faults.view();
        assert_eq!(view.findings.len(), 1);
        let found = view.findings[0];
        assert_eq!(found.kind, PceFaultKind::UnpopulatedVramWrite);
        assert_eq!((found.vram, found.count), (Some(0x8001), 2));
        assert_eq!(found.instruction, None);
    }

    #[test]
    fn a_data_access_to_an_empty_bank_is_reported_and_a_probe_of_optional_hardware_is_not() {
        let mut faults = Faults::default();
        let pc = ProfileAddress {
            context: None,
            pc: 0xe000,
            bank: Some(0),
        };
        faults.opcode(pc, 0xad);
        let access = |bank: u32, role, write| PceObservation {
            at: Time::pce(3 * Grid::MASTER),
            fact: PceFact::Transfer {
                seq: 0,
                address: PceAddress::Mapped {
                    logical: 0x4010,
                    physical: bank << 13 | 0x10,
                },
                role,
                write,
                phase: TransferPhase::Strobe {
                    data: 0xff,
                    open_bus: !write,
                    storage: None,
                },
            },
        };
        for (bank, role) in [
            (0x80, PceAccessRole::Data),
            (0xf7, PceAccessRole::Data),
            (0xff, PceAccessRole::Data),
            (0x90, PceAccessRole::Dummy),
            (0x90, PceAccessRole::Opcode),
        ] {
            faults.event(access(bank, role, false));
        }
        assert!(faults.view().findings.is_empty());
        faults.event(access(0x88, PceAccessRole::Data, false));
        faults.event(access(0xfe, PceAccessRole::BlockWrite, true));
        let view = faults.view();
        assert_eq!(view.findings.len(), 1);
        let found = view.findings[0];
        assert_eq!(found.kind, PceFaultKind::EmptyBank);
        assert_eq!((found.physical, found.count), (Some(0x1f_c010), 2));
        assert_eq!(found.instruction, Some(pc));
    }

    fn video(
        owner: VideoOwner,
        address: u16,
        write: bool,
        storage: Option<MemId>,
    ) -> PceObservation {
        PceObservation {
            at: Time::pce(3 * Grid::MASTER),
            fact: PceFact::VideoBus {
                owner,
                address,
                word: 0,
                write,
                storage,
            },
        }
    }
}
