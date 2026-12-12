// SPDX-License-Identifier: MPL-2.0
use top_core::{
    Time,
    observe::{ObservationFact, Stage, claim_index},
};
#[derive(Clone, Copy, Debug)]
struct Drive {
    at: Time,
    before: top_core::observe::Irq,
    causes: top_core::observe::IplCauses,
    last_beat: Option<top_core::observe::Beat>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Correlations {
    anchor: Option<top_core::observe::Anchor>,
    previous_anchor: Option<top_core::observe::Anchor>,
    drive: Option<Drive>,
}

impl Correlations {
    pub fn apply(&mut self, fact: &mut ObservationFact) {
        use top_core::observe::{
            Anchor, Detail, KIND_IRQ_LINE, KIND_IRQ_PENDING, KIND_LINE_START, SLOT_IPL,
        };
        if let Detail::Raster { after, .. } = fact.context.detail
            && fact.kind == KIND_LINE_START
        {
            self.previous_anchor = self.anchor;
            self.anchor = Some(Anchor {
                sequence: self.anchor.map_or(0, |a| a.sequence.wrapping_add(1)),
                at: fact.at,
                position: after,
            });
        }
        fact.context.anchor = [self.anchor, self.previous_anchor]
            .into_iter()
            .flatten()
            .find(|a| {
                a.at.edge < fact.at.edge || a.at == fact.at && fact.stage >= Stage::DeviceChange
            });
        let change = match fact.context.detail {
            Detail::Control {
                irq: [before, after],
                ..
            } if before.enabled != after.enabled => Some(before),
            Detail::Interrupt { before, .. } if fact.kind == KIND_IRQ_PENDING => Some(before),
            Detail::Acknowledge { before, after, .. } if before != after => Some(before),
            _ => None,
        };
        if let Some(before) = change {
            if self.drive.is_none_or(|drive| drive.at != fact.at) {
                self.drive = Some(Drive {
                    at: fact.at,
                    before,
                    causes: top_core::observe::IplCauses::default(),
                    last_beat: None,
                });
            }
            let Some(drive) = self.drive.as_mut() else {
                return;
            };
            if let Some(index) = claim_index(fact.claim) {
                drive.causes.claims |= 1 << index;
            }
            if fact.stage == Stage::HostChange {
                drive.causes.host_order = Some(fact.application_order);
            }
            if let Some(beat) = fact.context.beat {
                if let Some(tx) = drive
                    .causes
                    .transactions
                    .get_mut(usize::from(beat.request.master))
                {
                    *tx = Some(top_core::observe::TransactionId {
                        request: beat.request.request.edge,
                        sequence: beat.request.seq,
                    });
                }
                drive.last_beat = Some(beat);
            }
        }
        if fact.kind == KIND_IRQ_LINE
            && fact.slot == SLOT_IPL
            && let Some(drive) = self.drive.filter(|drive| drive.at == fact.at)
            && let Detail::Ipl { before, causes, .. } = &mut fact.context.detail
        {
            *before = drive.before;
            *causes = drive.causes;
            fact.context.beat = drive.last_beat;
            fact.initiator = drive
                .last_beat
                .and_then(|b| top_core::observe::cpu_source(b.request.master));
            if claim_index(top_core::observe::CLAIM_IRQ_ACK)
                .is_some_and(|id| causes.claims & (1 << id) != 0)
            {
                fact.claim = top_core::observe::CLAIM_IRQ_ACK;
            }
        }
    }
}
