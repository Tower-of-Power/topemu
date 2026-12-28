// SPDX-License-Identifier: MPL-2.0
//! Terminal processor memory accesses (ADR-0087).
//!
//! 1. Check the logical attempt before issue. The CPU chooses check order,
//!    charges a local failure and owns exception entry and restart. It
//!    decides whether later units issue and which registers still commit.
//! 2. At the effect edge gate the target with [`Response::apply`]. A refused
//!    unit changes no target bytes. Earlier accepted units stay committed.
//! 3. Classify only a completed [`Cycle`]. Posting and waiting are still the
//!    responsibility of [`crate::Bus`]. All types here are transient.
//!
//! References: `docs/adr/0087-bus-access-exceptions.md` §§1–5,
//! `crates/top-bus/src/record.rs:182–218` (effect and retirement) and
//! `crates/top-bus/src/sync.rs:46–80` (suspension and terminal status).

use core::num::NonZeroU8;

use crate::observe::EvidencePart;
use crate::{Cycle, CycleStatus};

/// One terminal result. Use `()` for a store with no returned value.
pub type Outcome<T> = Result<T, Fault>;

/// Architectural purpose, independent of physical routing and bus pins.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Intent {
    Fetch,
    Read,
    Write,
}

/// Required byte boundary. Width alone does not determine it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Alignment {
    One = 1,
    Two = 2,
    Four = 4,
    Eight = 8,
}

/// One independently accepted unit, before translation or address masking.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Attempt {
    pub address: u32,
    pub intent: Intent,
    /// Byte count, including widths that have no single [`crate::Size`].
    pub width: NonZeroU8,
    pub alignment: Alignment,
}

/// A CPU or translating port rejected the attempt before issue.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CheckFault {
    /// Invalid address independent of alignment.
    Address,
    Alignment,
    TranslationMiss,
    MultipleHit,
    Protection,
    /// A permitted store requires a first-write trap.
    InitialWrite,
}

/// The authority that terminated an issued cycle supplies this distinction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Refusal {
    /// Also used when only the bus error signal is known.
    BusError,
    Timeout,
    /// An on-bus memory management unit signalled an error.
    Mmu,
}

/// The phase determines which timing information exists.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cause {
    /// Charge these nominal CPU clocks once, skipping a zero charge.
    Before { reason: CheckFault, clocks: u16 },
    /// Advance through `cycle.end`. Its data is opaque error detail.
    Refused { reason: Refusal, cycle: Cycle },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Fault {
    pub attempt: Attempt,
    pub cause: Cause,
}

/// Value-only input for an armed fault watch. Use the attempt edge before
/// issue or the effect edge on refusal. Never attribute physical storage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FaultEvent {
    /// Producer, domain time, ordinal and byte position within the operand.
    pub part: EvidencePart,
    pub pc: Option<u32>,
    pub fault: Fault,
}

impl Attempt {
    #[must_use]
    pub const fn is_aligned(self) -> bool {
        self.address & (self.alignment as u32 - 1) == 0
    }

    /// Keep a successful translation or other check result. Issue only on
    /// success, using `?` or [`Result::and_then`]. The caller orders checks.
    ///
    /// # Errors
    /// Returns the failed check with its original address and local cost.
    #[inline]
    pub fn preflight<T>(self, check: Result<T, CheckFault>, clocks: u16) -> Outcome<T> {
        check.map_err(|reason| Fault {
            attempt: self,
            cause: Cause::Before { reason, clocks },
        })
    }

    /// Classify a retired cycle from either inline completion or a grant.
    /// Use retained error detail only. No target access is allowed here.
    ///
    /// # Errors
    /// Returns the whole refused cycle on [`CycleStatus::BusError`].
    #[inline]
    pub fn retire(self, cycle: Cycle, classify: impl FnOnce(u32) -> Refusal) -> Outcome<Cycle> {
        match cycle.status {
            CycleStatus::Ok | CycleStatus::OpenBus => Ok(cycle),
            CycleStatus::BusError => Err(Fault {
                attempt: self,
                cause: Cause::Refused {
                    reason: classify(cycle.data),
                    cycle,
                },
            }),
        }
    }
}

/// Board decision at the effect edge, before touching the target.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Response {
    Accept,
    /// Board-supplied value, without a responding target.
    OpenBus(u32),
    /// Opaque detail retained for the CPU, never a successful read.
    Refuse(u32),
}

impl Response {
    /// Put all target effects inside `access`, including destructive reads.
    /// Record the returned pair once with [`crate::Transaction::apply_effect`].
    #[must_use]
    #[inline]
    pub fn apply(self, access: impl FnOnce() -> u32) -> (u32, CycleStatus) {
        match self {
            Self::Accept => (access(), CycleStatus::Ok),
            Self::OpenBus(data) => (data, CycleStatus::OpenBus),
            Self::Refuse(detail) => (detail, CycleStatus::BusError),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::observe::{EvidenceKey, ProducerId};
    use crate::{CycleKind, CycleReq, SampleAt, Size, Timing, Transaction};
    use top_time::Time;

    fn attempt(address: u32, intent: Intent, width: u8, alignment: Alignment) -> Attempt {
        Attempt {
            address,
            intent,
            width: NonZeroU8::new(width).unwrap(),
            alignment,
        }
    }

    fn completed((data, status): (u32, CycleStatus)) -> Cycle {
        Cycle {
            grant: 12,
            sample: SampleAt::At(14),
            effect: 19,
            end: 21,
            data,
            status,
        }
    }

    #[test]
    fn alignment_is_independent_of_transfer_width() {
        for width in [1, 2, 3, 4, 8] {
            for (alignment, boundary) in [
                (Alignment::One, 1),
                (Alignment::Two, 2),
                (Alignment::Four, 4),
                (Alignment::Eight, 8),
            ] {
                for address in (u32::MAX - 7)..=u32::MAX {
                    let unit = attempt(address, Intent::Read, width, alignment);
                    assert_eq!(unit.is_aligned(), address % boundary == 0);
                    assert_eq!(unit.width.get(), width);
                }
            }
        }
    }

    #[test]
    fn local_failures_keep_the_logical_attempt_and_never_issue() {
        let cases = [
            (CheckFault::Address, Intent::Fetch, 0),
            (CheckFault::Alignment, Intent::Write, 4),
            (CheckFault::TranslationMiss, Intent::Read, 2),
            (CheckFault::MultipleHit, Intent::Fetch, 3),
            (CheckFault::Protection, Intent::Read, 1),
            (CheckFault::InitialWrite, Intent::Write, 1),
        ];
        for (reason, intent, clocks) in cases {
            let address = if reason == CheckFault::Alignment {
                0x8000_0003
            } else {
                0x8000_0000
            };
            let unit = attempt(address, intent, 4, Alignment::Two);
            let mut issued = None;
            let result = unit
                .preflight(Err::<u32, _>(reason), clocks)
                .inspect(|&addr| {
                    issued = Some(addr);
                });
            assert_eq!(issued, None);
            assert_eq!(
                result,
                Err(Fault {
                    attempt: unit,
                    cause: Cause::Before { reason, clocks },
                })
            );
        }
    }

    #[test]
    fn successful_translation_leaves_the_logical_fault_address_intact() {
        let unit = attempt(0xf000_0042, Intent::Read, 4, Alignment::Two);
        let physical = unit.preflight(Ok(0x42), 4).unwrap();
        let mut port = Some(7);
        let response = Response::Refuse(1).apply(|| port.take().unwrap());
        let cycle = completed(response);
        let fault = unit
            .retire(cycle, |detail| {
                assert_eq!(detail, 1);
                Refusal::Mmu
            })
            .unwrap_err();
        assert_eq!(port, Some(7));
        assert_eq!(physical, 0x42);
        assert_eq!(fault.attempt.address, 0xf000_0042);
        assert_eq!(
            fault.cause,
            Cause::Refused {
                reason: Refusal::Mmu,
                cycle,
            }
        );
    }

    #[test]
    fn only_acceptance_reads_the_port_and_neither_success_classifies_a_fault() {
        let unit = attempt(0x80, Intent::Fetch, 2, Alignment::Two);
        let mut reads = 0;
        for (response, expected) in [
            (Response::OpenBus(0xffff), (0xffff, CycleStatus::OpenBus)),
            (Response::Accept, (0x1234, CycleStatus::Ok)),
        ] {
            let result = response.apply(|| {
                reads += 1;
                0x1234
            });
            assert_eq!(result, expected);
            let cycle = completed(result);
            assert_eq!(
                unit.retire(cycle, |_| panic!("classified success")),
                Ok(cycle)
            );
        }
        assert_eq!(reads, 1);
    }

    #[test]
    fn timeout_after_an_open_wait_preserves_the_charge_and_end_edge() {
        let unit = attempt(0x8000, Intent::Write, 2, Alignment::Two);
        let mut record = Transaction::posted(CycleReq {
            addr: unit.address,
            size: Size::Word,
            kind: CycleKind::Write,
            data: 0xfeed,
            request: Time::md(10),
            ..CycleReq::default()
        });
        assert!(record.grant(
            7,
            Timing {
                grant: 12,
                sample: SampleAt::Open,
                effect: None,
                end: None,
            },
            4,
        ));
        assert_eq!(record.retire(), None);
        assert!(record.resolve_open(19, 21, SampleAt::At(14)));
        record.mark_sample_taken();
        let (detail, status) = Response::Refuse(0).apply(|| panic!("wrote on timeout"));
        assert!(record.apply_effect(detail, status));
        assert_eq!(record.charged(), 4);
        let cycle = record.retire().unwrap();
        assert_eq!(record.retire(), None);
        assert_eq!(
            unit.retire(cycle, |_| Refusal::Timeout),
            Err(Fault {
                attempt: unit,
                cause: Cause::Refused {
                    reason: Refusal::Timeout,
                    cycle: Cycle {
                        sample: SampleAt::None,
                        ..completed((0, CycleStatus::BusError))
                    },
                },
            })
        );
    }

    #[test]
    fn a_caller_can_stop_after_a_refused_write_and_keep_the_prefix() {
        let mut target = [0; 3];
        let mut event = None;
        let result = [Response::Accept, Response::Refuse(0), Response::Accept]
            .into_iter()
            .zip([0x1000, 0x1004, 0x1008])
            .zip(&mut target)
            .try_for_each(|((response, address), word)| {
                let unit = attempt(address, Intent::Write, 4, Alignment::Four);
                let cycle = completed(response.apply(|| {
                    *word = address;
                    address
                }));
                unit.retire(cycle, |_| Refusal::BusError)
                    .inspect_err(|&fault| {
                        event = Some(FaultEvent {
                            part: EvidencePart {
                                event: EvidenceKey {
                                    producer: ProducerId(7),
                                    at: Time::md(cycle.effect),
                                    ordinal: 1,
                                },
                                byte: address - 0x1000,
                            },
                            pc: Some(0x200),
                            fault,
                        });
                    })
                    .map(|_| ())
            });
        assert_eq!(target, [0x1000, 0, 0]);
        let observed = event.unwrap();
        assert_eq!(observed.fault, result.unwrap_err());
        assert_eq!(observed.fault.attempt.address, 0x1004);
        assert_eq!(observed.part.byte, 4);
        assert_eq!(observed.part.event.at, Time::md(19));
    }

    #[test]
    fn a_caller_can_finish_block_reads_after_a_fault_but_suppress_register_loads() {
        let mut ports = [Some(1), Some(2), Some(3)];
        let mut registers = [10, 20, 30];
        let mut abort = None;
        let beats = [
            (0x1000, Response::Accept),
            (0x1004, Response::Refuse(0)),
            (0x1008, Response::Accept),
        ];
        for ((address, response), (port, register)) in
            beats.into_iter().zip(ports.iter_mut().zip(&mut registers))
        {
            let unit = attempt(address, Intent::Read, 4, Alignment::Four);
            let cycle = completed(response.apply(|| port.take().unwrap()));
            match unit.retire(cycle, |_| Refusal::BusError) {
                Err(fault) => abort = Some(fault),
                Ok(done) if abort.is_none() => *register = done.data,
                Ok(_) => {}
            }
        }
        assert_eq!(abort.unwrap().attempt.address, 0x1004);
        assert_eq!(ports, [None, Some(2), None]);
        assert_eq!(registers, [1, 20, 30]);
    }
}
