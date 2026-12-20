// SPDX-License-Identifier: MPL-2.0
//! Bounded synchronous transfers for masters with no intervening sample or
//! asynchronous capture duties (ADR-0002 §4.2). The caller owns scheduling.
//! Keep the continuation across cuts and resume it on the same bus.
//! This adapter holds transient state only. Masters that can save mid-cycle
//! must persist their own request and phase and use [`Bus`] directly.

use crate::{Access, Bus, Cycle, CycleReq, CycleStatus, Finish};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Suspension {
    /// No request was issued.
    HorizonReached,
    /// Published but not yet granted.
    Posted,
    /// Granted but the effect is not yet available.
    Pending,
}

#[derive(Debug)]
pub enum SyncError {
    /// A retired cycle. Its end edge still advances the master.
    BusFault(Cycle),
    /// Resume this transfer instead of allocating another sequence number.
    Suspended(Suspension, Transfer),
}

/// One request, including its original retry token and clock edge.
#[derive(Debug)]
pub struct Transfer {
    request: CycleReq,
    phase: Suspension,
}

impl Transfer {
    /// Attempt a new request on the master's own clock grid.
    ///
    /// # Errors
    /// Returns a retired bus fault or a suspension with its continuation.
    pub fn start(bus: &mut impl Bus, request: CycleReq) -> Result<Cycle, SyncError> {
        Self {
            request,
            phase: Suspension::HorizonReached,
        }
        .resume(bus)
    }

    /// Retry a posted request unchanged or finish an existing grant, even at
    /// the horizon. Only a fresh issue checks the exclusive start bound.
    ///
    /// # Errors
    /// Returns a retired bus fault or another suspension without spinning.
    pub fn resume(mut self, bus: &mut impl Bus) -> Result<Cycle, SyncError> {
        let req = &self.request;
        if self.phase == Suspension::HorizonReached && req.request.edge >= bus.until() {
            return Err(SyncError::Suspended(self.phase, self));
        }
        if self.phase != Suspension::Pending {
            match bus.cycle(req) {
                Access::Done(done) => return retire(done),
                Access::Posted => {
                    self.phase = Suspension::Posted;
                    return Err(SyncError::Suspended(self.phase, self));
                }
                Access::Granted(_) => self.phase = Suspension::Pending,
            }
        }
        match bus.finish(req.master, req.seq) {
            Finish::Done(done) => retire(done),
            Finish::Pending => Err(SyncError::Suspended(self.phase, self)),
        }
    }
}

fn retire(done: Cycle) -> Result<Cycle, SyncError> {
    match done.status {
        CycleStatus::BusError => Err(SyncError::BusFault(done)),
        CycleStatus::Ok | CycleStatus::OpenBus => Ok(done),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MasterId, SampleAt, Timing};

    struct Script {
        until: u64,
        issues: u8,
        finishes: u8,
        request: CycleReq,
        inline: Option<Cycle>,
    }

    impl Bus for Script {
        fn cycle(&mut self, req: &CycleReq) -> Access {
            assert_eq!(req, &self.request);
            self.issues += 1;
            if let Some(done) = self.inline {
                return Access::Done(done);
            }
            match self.issues {
                1 => Access::Posted,
                2 => Access::Granted(Timing {
                    grant: 4,
                    sample: SampleAt::None,
                    effect: Some(5),
                    end: Some(6),
                }),
                _ => panic!("reissued a grant"),
            }
        }

        fn finish(&mut self, master: MasterId, seq: u32) -> Finish {
            assert_eq!((master, seq), (self.request.master, self.request.seq));
            self.finishes += 1;
            if self.finishes == 1 {
                Finish::Pending
            } else {
                Finish::Done(Cycle {
                    grant: 4,
                    sample: SampleAt::None,
                    effect: 5,
                    end: 6,
                    data: 0,
                    status: CycleStatus::BusError,
                })
            }
        }

        fn until(&self) -> u64 {
            self.until
        }
        fn abandon(&mut self, _: MasterId, _: u64) -> u64 {
            unreachable!()
        }
        fn dismiss(&mut self, _: MasterId, _: u64) {
            unreachable!()
        }
        fn granted(&self, _: MasterId, _: u32) -> bool {
            unreachable!()
        }
        fn charge(&mut self, _: u16) -> u32 {
            unreachable!()
        }
    }

    #[test]
    fn inline_success_preserves_payload_and_occupancy_past_the_bound() {
        for status in [CycleStatus::Ok, CycleStatus::OpenBus] {
            let request = CycleReq::default();
            let done = Cycle {
                grant: 0,
                sample: SampleAt::None,
                effect: 1,
                end: 6,
                data: 42,
                status,
            };
            let mut bus = Script {
                until: 2,
                issues: 0,
                finishes: 0,
                request,
                inline: Some(done),
            };
            assert_eq!(Transfer::start(&mut bus, request).unwrap(), done);
            assert_eq!((bus.issues, bus.finishes), (1, 0));
        }
    }

    #[test]
    fn only_a_retired_error_is_a_fault() {
        let request = CycleReq {
            master: 3,
            seq: 42,
            ..CycleReq::default()
        };
        let mut bus = Script {
            until: request.request.edge,
            issues: 0,
            finishes: 0,
            request,
            inline: None,
        };
        let Err(SyncError::Suspended(Suspension::HorizonReached, fresh)) =
            Transfer::start(&mut bus, request)
        else {
            panic!()
        };
        assert_eq!(bus.issues, 0);
        bus.until += 1;
        let Err(SyncError::Suspended(Suspension::Posted, posted)) = fresh.resume(&mut bus) else {
            panic!()
        };
        assert_eq!((bus.issues, bus.finishes), (1, 0));
        bus.until = request.request.edge;
        let Err(SyncError::Suspended(Suspension::Pending, pending)) = posted.resume(&mut bus)
        else {
            panic!()
        };
        assert_eq!((bus.issues, bus.finishes), (2, 1));
        let Err(SyncError::BusFault(fault)) = pending.resume(&mut bus) else {
            panic!()
        };
        assert_eq!((bus.issues, bus.finishes), (2, 2));
        assert_eq!((fault.status, fault.end), (CycleStatus::BusError, 6));
    }
}
