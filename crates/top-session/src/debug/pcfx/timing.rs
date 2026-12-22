// SPDX-License-Identifier: MPL-2.0
//! Pair retained CPU bus and interrupt edges in the PC-FX reference domain.

use alloc::collections::BTreeMap;

use top_core::{
    Time,
    pcfx::{CPU_EXCEPTION, IO, IRQ_LINES, MEMORY, PcfxBusRegion, PcfxTraceItem},
};
use top_host_api::pcfx_timing::{PcfxElapsed, PcfxTimingView};

#[derive(Clone, Default)]
pub(super) struct Timing {
    pub(super) through: Option<Time>,
    grant: Option<(u16, Time)>,
    region: Option<PcfxBusRegion>,
    irq: Option<(u32, Time)>,
    waits: BTreeMap<PcfxBusRegion, PcfxElapsed>,
    latency: BTreeMap<u8, PcfxElapsed>,
    bus_gaps: u64,
    irq_gaps: u64,
    timeline_gaps: u64,
    cache_evictions: u64,
    cache_evicted_subblocks: u64,
}

fn elapsed(counter: &mut PcfxElapsed, first: Time, last: Time) {
    let ticks = last.edge.saturating_sub(first.edge);
    counter.count = counter.count.saturating_add(1);
    counter.total_ticks = counter.total_ticks.saturating_add(ticks);
    counter.max_ticks = counter.max_ticks.max(ticks);
}

impl Timing {
    pub(super) fn bus_region(&mut self, region: PcfxBusRegion) {
        self.region = Some(region);
    }

    pub(super) fn trace(&mut self, item: PcfxTraceItem) {
        match item {
            PcfxTraceItem::Grant {
                space: space @ (MEMORY | IO),
                grant,
            } => {
                self.grant = Some((space, grant.grant));
            }
            PcfxTraceItem::Apply {
                space: space @ (MEMORY | IO),
                effect,
            } => match (self.grant.take(), self.region.take()) {
                (Some((granted, start)), Some(region)) if granted == space => {
                    elapsed(self.waits.entry(region).or_default(), start, effect.at);
                }
                _ => self.bus_gaps = self.bus_gaps.saturating_add(1),
            },
            PcfxTraceItem::Apply {
                space: IRQ_LINES,
                effect,
            } => {
                self.irq = effect
                    .written
                    .checked_sub(1)
                    .map(|level| (level, effect.at));
            }
            PcfxTraceItem::Apply {
                space: CPU_EXCEPTION,
                effect,
            } if (0xfe00..=0xfef0).contains(&effect.written)
                && effect.written.trailing_zeros() >= 4 =>
            {
                let level = ((effect.written >> 4) & 15).to_le_bytes()[0];
                match self.irq.take() {
                    Some((observed, start)) if observed == u32::from(level) => {
                        elapsed(self.latency.entry(level).or_default(), start, effect.at);
                    }
                    _ => self.irq_gaps = self.irq_gaps.saturating_add(1),
                }
            }
            _ => {}
        }
    }

    pub(super) fn reset(&mut self) {
        if self.grant.take().is_some() {
            self.bus_gaps = self.bus_gaps.saturating_add(1);
        }
        self.region = None;
        self.irq = None;
    }

    pub(super) fn eviction(&mut self, subblocks: u8) {
        self.cache_evictions = self.cache_evictions.saturating_add(1);
        self.cache_evicted_subblocks = self
            .cache_evicted_subblocks
            .saturating_add(u64::from(subblocks));
    }

    pub(super) fn discontinuity(&mut self) {
        *self = Self {
            timeline_gaps: self.timeline_gaps.saturating_add(1),
            ..Self::default()
        };
    }

    pub(super) fn view(&self) -> PcfxTimingView {
        PcfxTimingView {
            through: self.through,
            waits: self
                .waits
                .iter()
                .map(|(&region, &sample)| (region, sample))
                .collect(),
            irq_latency: self
                .latency
                .iter()
                .map(|(&level, &sample)| (level, sample))
                .collect(),
            bus_gaps: self.bus_gaps,
            irq_gaps: self.irq_gaps,
            timeline_gaps: self.timeline_gaps,
            cache_evictions: self.cache_evictions,
            cache_evicted_subblocks: self.cache_evicted_subblocks,
            ..PcfxTimingView::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_core::{Apply, ApplyClass, CycleStatus, Reservation, SourceId};

    #[test]
    fn timing_uses_actual_effect_and_does_not_reuse_an_irq_assertion() {
        let mut timing = Timing::default();
        timing.trace(PcfxTraceItem::Grant {
            space: MEMORY,
            grant: Reservation {
                master: 0,
                seq: 1,
                grant: Time::pcfx(12),
                end: Some(Time::pcfx(18)),
            },
        });
        let mut effect = Apply {
            source: SourceId::Master(0),
            class: ApplyClass::Sample,
            at: Time::pcfx(24),
            order: 0,
            addr: 0,
            written: 0,
            sampled: 0,
            status: CycleStatus::Ok,
        };
        timing.bus_region(PcfxBusRegion::Dram);
        timing.trace(PcfxTraceItem::Apply {
            space: MEMORY,
            effect,
        });
        effect.written = 9;
        timing.trace(PcfxTraceItem::Apply {
            space: IRQ_LINES,
            effect,
        });
        effect.at = Time::pcfx(30);
        effect.written = 0xfe80;
        timing.trace(PcfxTraceItem::Apply {
            space: CPU_EXCEPTION,
            effect,
        });
        timing.trace(PcfxTraceItem::Apply {
            space: CPU_EXCEPTION,
            effect,
        });
        let view = timing.view();
        assert_eq!(view.waits[0].1.total_ticks, 12);
        assert_eq!(view.irq_latency[0].1.total_ticks, 6);
        assert_eq!(view.irq_gaps, 1);
    }
}
