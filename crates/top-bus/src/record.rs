// SPDX-License-Identifier: MPL-2.0
use top_state::{pod_enum, pod_struct};
use top_time::Ratio;

use crate::{Cycle, CycleKind, CycleReq, CycleStatus, SampleAt, TargetId, Timing};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum RecordPhase {
    #[default]
    Idle = 0,
    Posted = 1,
    Granted = 2,
    Effected = 3,
}

pod_enum!(RecordPhase: u8 { Idle = 0, Posted = 1, Granted = 2, Effected = 3 });

/// The transaction record of one master (ADR-0002 §4.3). It is machine
/// state, and it changes only through the transitions below, each of which
/// refuses an illegal step and leaves the record as it was.
///
/// All edges are on the requesting master's own clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Transaction {
    phase: RecordPhase,
    req: CycleReq,
    target: TargetId,
    charged: u32,
    grant: u64,
    effect: Option<u64>,
    end: Option<u64>,
    sample_edge: Option<u64>,
    sample_open: bool,
    sample_taken: bool,
    retained: u32,
    status: CycleStatus,
    abandoned: bool,
}

pod_struct!(Transaction {
    1 => phase: RecordPhase, 2 => req: CycleReq, 3 => target: u16, 4 => charged: u32,
    5 => grant: u64, 6 => effect: Option<u64>, 7 => end: Option<u64>, 8 => sample_edge: Option<u64>,
    9 => sample_open: bool, 10 => sample_taken: bool, 11 => retained: u32, 12 => status: CycleStatus,
    13 => abandoned: bool,
});

impl Transaction {
    /// A published request: nothing occupied, nothing applied, nothing charged.
    #[must_use]
    #[inline]
    pub fn posted(req: CycleReq) -> Self {
        Self {
            phase: RecordPhase::Posted,
            req,
            ..Self::default()
        }
    }

    #[must_use]
    pub const fn phase(&self) -> RecordPhase {
        self.phase
    }

    /// The request as latched. A reissue must equal it.
    #[must_use]
    pub const fn req(&self) -> &CycleReq {
        &self.req
    }

    /// The decoded target, latched at grant.
    #[must_use]
    pub const fn target(&self) -> TargetId {
        self.target
    }

    /// Write another name for the decoded target of a granted cycle, for a
    /// saved copy. Two schedules can latch different names for one device.
    /// Nothing else changes, and a record without a grant has no target.
    pub fn rename_target(&mut self, target: TargetId) {
        if matches!(self.phase, RecordPhase::Granted | RecordPhase::Effected) {
            self.target = target;
        }
    }

    /// Clocks debited for this cycle at grant, once (ADR-0002 §9).
    #[must_use]
    pub const fn charged(&self) -> u32 {
        self.charged
    }

    #[inline]
    fn set_timing(&mut self, timing: Timing) {
        self.grant = timing.grant;
        self.effect = timing.effect;
        self.end = timing.end;
        self.sample_edge = if let SampleAt::At(edge) = timing.sample {
            Some(edge)
        } else {
            None
        };
        self.sample_open = timing.sample == SampleAt::Open;
    }

    /// Posted to Granted: latches the target, the timing and the charge.
    /// The timing may be open (no effect and no end yet).
    #[must_use = "a refused grant leaves the request posted"]
    #[inline]
    pub fn grant(&mut self, target: TargetId, timing: Timing, charged: u32) -> bool {
        if self.phase != RecordPhase::Posted
            || charged == 0
            || !timing.valid_for(self.req.request.edge)
        {
            return false;
        }
        self.set_timing(timing);
        self.target = target;
        self.charged = charged;
        self.phase = RecordPhase::Granted;
        true
    }

    /// An open wait is readied: schedules the effect and the end, and gives
    /// an `Open` sample its edge. A sample that already had an edge keeps it.
    #[must_use = "a refused resolution leaves the wait open"]
    pub fn resolve_open(&mut self, effect: u64, end: u64, sample: SampleAt) -> bool {
        let timing = Timing {
            grant: self.grant,
            sample,
            effect: Some(effect),
            end: Some(end),
        };
        if self.phase != RecordPhase::Granted
            || self.end.is_some()
            || !timing.valid_for(self.req.request.edge)
            || (!self.sample_open && self.latched_sample() != sample)
            || (self.sample_taken && self.sample_edge.is_some_and(|edge| edge >= effect))
        {
            return false;
        }
        self.set_timing(timing);
        true
    }

    /// The latched timing. Its sample is `None` once the core has consumed it.
    #[must_use]
    #[inline]
    pub const fn timing(&self) -> Timing {
        Timing {
            grant: self.grant,
            sample: if self.sample_taken {
                SampleAt::None
            } else {
                self.latched_sample()
            },
            effect: self.effect,
            end: self.end,
        }
    }

    /// The next unapplied effect, if one has been scheduled.
    #[must_use]
    pub const fn pending_effect(&self) -> Option<u64> {
        if matches!(self.phase, RecordPhase::Granted) {
            self.effect
        } else {
            None
        }
    }

    const fn latched_sample(&self) -> SampleAt {
        if self.sample_open {
            SampleAt::Open
        } else if let Some(edge) = self.sample_edge {
            SampleAt::At(edge)
        } else {
            SampleAt::None
        }
    }

    /// A due or successful early `finish` acknowledges a sample taken
    /// before the effect, including a grant-anchored sample taken while a
    /// wait was open. A refused early call leaves this mark unchanged.
    #[inline]
    pub fn mark_sample_taken(&mut self) {
        self.sample_taken |= self
            .sample_edge
            .is_some_and(|sample| self.effect.is_none_or(|effect| sample < effect));
    }

    /// Granted to Effected: the target was sampled and changed, once. The
    /// data and status are retained until `retire`.
    #[must_use = "a refused effect was not applied"]
    #[inline]
    pub fn apply_effect(&mut self, data: u32, status: CycleStatus) -> bool {
        if self.phase != RecordPhase::Granted || self.effect.is_none() {
            return false;
        }
        if self.abandoned {
            *self = Self::default();
            return true;
        }
        self.retained = data;
        self.status = status;
        self.phase = RecordPhase::Effected;
        true
    }

    /// Effected to Idle, with the result. A sample the core still owes
    /// (a one-call `Access::Done`) is reported in the result.
    #[inline]
    pub fn retire(&mut self) -> Option<Cycle> {
        if self.phase != RecordPhase::Effected {
            return None;
        }
        let result = Cycle {
            grant: self.grant,
            sample: self.timing().sample,
            effect: self.effect?,
            end: self.end?,
            data: self.retained,
            status: self.status,
        };
        *self = Self::default();
        Some(result)
    }

    /// Whether this master's retry token has an outstanding receipt.
    #[must_use]
    #[inline]
    pub fn granted(&self, master: crate::MasterId, seq: u32) -> bool {
        matches!(self.phase, RecordPhase::Granted | RecordPhase::Effected)
            && self.req.master == master
            && self.req.seq == seq
    }

    /// Disposes of this master's transaction on reset (ADR-0007 §5).
    /// Returns the end of any occupancy that still stands.
    pub fn abandon(&mut self) -> Option<u64> {
        let occupancy = if matches!(self.req.kind, CycleKind::Pin) {
            None
        } else {
            self.end
        };
        if self.phase == RecordPhase::Granted && occupancy.is_some() {
            self.abandoned = true;
        } else {
            *self = Self::default();
        }
        occupancy
    }

    /// Whether the composition owes an effect whose result is discarded.
    #[must_use]
    pub const fn is_abandoned(&self) -> bool {
        self.abandoned
    }

    /// Whether a decoded record is one the transitions can produce. Every
    /// state has exactly one encoding, so equal records hash equal.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        match self.phase {
            RecordPhase::Idle => *self == Self::default(),
            RecordPhase::Posted => *self == Self::posted(self.req),
            RecordPhase::Granted | RecordPhase::Effected => {
                let mut unsampled = *self;
                unsampled.sample_taken = false;
                self.charged != 0
                    && unsampled.timing().valid_for(self.req.request.edge)
                    && !(self.sample_open && self.sample_edge.is_some())
                    && (!self.sample_taken
                        || self
                            .sample_edge
                            .is_some_and(|sample| self.effect.is_none_or(|effect| sample < effect)))
                    && if self.phase == RecordPhase::Effected {
                        self.effect.is_some() && !self.abandoned
                    } else {
                        self.retained == 0
                            && self.status == CycleStatus::Ok
                            && (!self.abandoned
                                || (self.end.is_some() && self.req.kind != CycleKind::Pin))
                    }
            }
        }
    }
}

impl Timing {
    /// The validity conditions of ADR-0002 §3.1: `request <= grant <
    /// effect <= end`, and an in-cycle sample strictly after the grant and
    /// no later than the end.
    #[must_use]
    #[inline]
    pub fn valid_for(self, request: u64) -> bool {
        if self.grant < request {
            return false;
        }
        match (self.effect, self.end, self.sample) {
            (None, None, SampleAt::None | SampleAt::Open) => true,
            (None, None, SampleAt::At(edge)) => edge > self.grant,
            (Some(effect), Some(end), sample) if self.grant < effect && effect <= end => {
                match sample {
                    SampleAt::None => true,
                    SampleAt::At(edge) => self.grant < edge && edge <= end,
                    SampleAt::Open => false,
                }
            }
            _ => false,
        }
    }
}

/// The remainder of one master's cost ratio (ADR-0002 §9). The ratio
/// itself is the composition's: it is identity that a host event can change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cost {
    remainder: u16,
}

pod_struct!(Cost { 1 => remainder: u16 });

impl Cost {
    /// A cost whose remainder a composition keeps in its own state.
    #[must_use]
    pub const fn with_remainder(remainder: u16) -> Self {
        Self { remainder }
    }

    #[must_use]
    pub const fn remainder(self) -> u16 {
        self.remainder
    }

    #[must_use]
    pub fn is_valid(self, ratio: Ratio) -> bool {
        self.remainder < ratio.parts().1
    }

    /// `nominal` clocks of the master's own work, scaled by `ratio`, with
    /// a floor of one clock per step.
    pub fn charge(&mut self, ratio: Ratio, nominal: u16) -> u32 {
        let (p, q) = ratio.parts();
        if ratio == Ratio::IDENTITY {
            return u32::from(nominal.max(1));
        }
        let total = u64::from(nominal) * u64::from(p) + u64::from(self.remainder);
        if total < u64::from(q) {
            self.remainder = 0;
            return 1;
        }
        self.remainder = u16::try_from(total % u64::from(q)).unwrap_or_default();
        u32::try_from(total / u64::from(q)).unwrap_or(u32::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_time::Time;

    #[test]
    fn grant_effect_and_retirement_are_distinct() {
        let mut record = Transaction::posted(CycleReq {
            request: Time::md(2),
            ..CycleReq::default()
        });
        assert!(!record.grant(
            0,
            Timing {
                grant: 2,
                sample: SampleAt::None,
                effect: Some(2),
                end: Some(3),
            },
            1
        ));
        assert!(record.grant(
            7,
            Timing {
                grant: 2,
                sample: SampleAt::Open,
                effect: None,
                end: None,
            },
            4
        ));
        assert!(!record.apply_effect(7, CycleStatus::Ok));
        assert!(record.resolve_open(5, 6, SampleAt::At(5)));
        assert!(record.apply_effect(7, CycleStatus::Ok));
        assert!(!record.apply_effect(8, CycleStatus::Ok));
        record.mark_sample_taken();
        let result = record.retire().unwrap();
        assert_eq!((result.grant, result.effect, result.end), (2, 5, 6));
        assert_eq!(result.data, 7);
        assert_eq!(result.sample, SampleAt::At(5));
        assert_eq!(record.phase(), RecordPhase::Idle);
    }

    #[test]
    fn an_in_cycle_sample_lies_strictly_after_its_grant() {
        let timed = |sample| Timing {
            grant: 2,
            sample,
            effect: Some(5),
            end: Some(6),
        };
        let open = |sample| Timing {
            grant: 2,
            sample,
            effect: None,
            end: None,
        };
        let grants = |timing| Transaction::posted(CycleReq::default()).grant(0, timing, 4);
        assert!(!grants(timed(SampleAt::At(2))));
        assert!(grants(timed(SampleAt::At(3))));
        assert!(grants(timed(SampleAt::At(6))));
        assert!(!grants(timed(SampleAt::At(7))));
        assert!(!grants(timed(SampleAt::Open)));
        assert!(!grants(open(SampleAt::At(2))));
        assert!(grants(open(SampleAt::At(3))));
        assert!(grants(open(SampleAt::Open)));
    }

    #[test]
    fn every_reachable_record_is_valid_and_round_trips() {
        use top_state::Pod;
        let mut record = Transaction::default();
        let check = |record: &Transaction| {
            assert!(record.is_valid());
            let mut bytes = [0; Transaction::WIRE_LEN];
            let mut writer = Writer(&mut bytes, 0);
            record.put(&mut writer);
            assert_eq!(writer.1, Transaction::WIRE_LEN);
            let mut decoded = Transaction::default();
            decoded.get(&mut &bytes[..]).unwrap();
            assert_eq!(&decoded, record);
        };
        check(&record);
        record = Transaction::posted(CycleReq {
            fc: 5,
            refresh: Some(0x807F),
            ..CycleReq::default()
        });
        check(&record);
        assert!(record.grant(
            3,
            Timing {
                grant: 1,
                sample: SampleAt::Open,
                effect: None,
                end: None,
            },
            4
        ));
        check(&record);
        assert!(record.resolve_open(4, 5, SampleAt::At(4)));
        check(&record);
        record.mark_sample_taken();
        check(&record);
        assert!(record.apply_effect(0x1234, CycleStatus::BusError));
        check(&record);
        // An effected record that claims no charge is one no execution reaches.
        let mut bytes = [0; Transaction::WIRE_LEN];
        record.put(&mut Writer(&mut bytes, 0));
        let charged = 1 + CycleReq::WIRE_LEN + 2;
        bytes[charged..charged + 4].fill(0);
        let mut forged = Transaction::default();
        forged.get(&mut &bytes[..]).unwrap();
        assert!(!forged.is_valid());
        // A function code has three bits.
        record.put(&mut Writer(&mut bytes, 0));
        let fc = 1 + CycleReq::WIRE_LEN - 2 - 3 - 1;
        assert_eq!(bytes[fc], 5);
        bytes[fc] = 8;
        assert!(forged.get(&mut &bytes[..]).is_err());
    }

    struct Writer<'a>(&'a mut [u8], usize);

    impl top_state::Put for Writer<'_> {
        fn put(&mut self, bytes: &[u8]) {
            self.0[self.1..self.1 + bytes.len()].copy_from_slice(bytes);
            self.1 += bytes.len();
        }
    }

    #[test]
    fn abandonment_discards_the_bus_result_and_cancels_the_pin_effect() {
        for kind in [CycleKind::Write, CycleKind::Pin] {
            let mut record = Transaction::posted(CycleReq {
                kind,
                ..CycleReq::default()
            });
            assert!(record.grant(
                0,
                Timing {
                    grant: 0,
                    effect: Some(3),
                    sample: SampleAt::None,
                    end: Some(6),
                },
                6
            ));
            if kind == CycleKind::Pin {
                assert_eq!(record.abandon(), None);
                assert!(!record.apply_effect(1, CycleStatus::Ok));
            } else {
                assert_eq!(record.abandon(), Some(6));
                assert!(record.is_valid());
                assert!(record.apply_effect(1, CycleStatus::Ok));
            }
            assert_eq!(record, Transaction::default());
            assert!(record.retire().is_none());
        }
    }

    #[test]
    fn open_grant_sample_consumption_survives_readiness_and_codec() {
        use top_state::Pod;

        let mut record = Transaction::posted(CycleReq::default());
        assert!(record.grant(
            0,
            Timing {
                grant: 0,
                sample: SampleAt::At(2),
                effect: None,
                end: None,
            },
            6
        ));
        record.mark_sample_taken();
        assert_eq!(record.timing().sample, SampleAt::None);
        let mut bytes = [0; Transaction::WIRE_LEN];
        record.put(&mut Writer(&mut bytes, 0));
        let mut restored = Transaction::default();
        restored.get(&mut &bytes[..]).unwrap();
        assert!(restored.is_valid());
        assert!(!restored.resolve_open(2, 6, SampleAt::At(2)));
        assert!(!restored.resolve_open(3, 6, SampleAt::None));
        assert!(restored.resolve_open(3, 6, SampleAt::At(2)));
        assert_eq!(restored.timing().sample, SampleAt::None);
        assert!(restored.apply_effect(0x5a, CycleStatus::Ok));
        let result = restored.retire().unwrap();
        assert_eq!(
            (result.effect, result.end, result.sample),
            (3, 6, SampleAt::None)
        );
    }

    #[test]
    fn result_preserves_only_a_sample_at_or_after_the_effect() {
        for sample in [2, 3, 4] {
            let mut record = Transaction::posted(CycleReq::default());
            assert!(record.grant(
                0,
                Timing {
                    grant: 0,
                    sample: SampleAt::At(sample),
                    effect: Some(3),
                    end: Some(6),
                },
                6
            ));
            record.mark_sample_taken();
            assert!(record.apply_effect(0x5a, CycleStatus::Ok));
            let expected = if sample < 3 {
                SampleAt::None
            } else {
                SampleAt::At(sample)
            };
            let result = record.retire().unwrap();
            assert_eq!((result.effect, result.end, result.sample), (3, 6, expected));
        }
    }

    #[test]
    fn cost_remainder_and_one_clock_floor() {
        let mut cost = Cost::default();
        let ratio = Ratio::new(2, 3).unwrap();
        assert_eq!(cost.charge(ratio, 2), 1);
        assert_eq!(cost.charge(ratio, 4), 3);
        assert_eq!(cost.charge(Ratio::new(1, 4).unwrap(), 2), 1);
        assert_eq!(cost.remainder, 0);
        assert_eq!(cost.charge(Ratio::IDENTITY, 0), 1);
    }
}
