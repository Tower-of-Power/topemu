// SPDX-License-Identifier: MPL-2.0
//! Short ownership swap that hands one owned observation packet from the
//! emulation thread to the UI. The mutex is held only to swap two packet
//! buffers; producers build outside it and consumers decode outside it.
//! Play never takes this lock. Buffers are reserved before a run.

use std::sync::Mutex;

use top_host_api::observe::ObservationPacket;

/// One latest packet, exchanged by swapping owned buffers. The accepted
/// `(session, epoch, generation, revision)` high-water mark lives beside
/// the packet, independent of recycled buffers, so a delayed older packet
/// stays stale even after the slot was swapped out (schema \u00a74).
pub struct SharedObservation {
    inner: Mutex<Shared>,
}

struct Shared {
    packet: ObservationPacket,
    high: Option<(u64, u64, u64, u64)>,
    delivered: Option<(PacketIdentity, u64)>,
}

/// Identity a consumer will accept. Anything else is a stale generation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PacketIdentity {
    pub session: u64,
    pub epoch: u64,
    pub generation: u64,
}

impl PacketIdentity {
    #[must_use]
    pub fn of(packet: &ObservationPacket) -> Self {
        Self {
            session: packet.header.session,
            epoch: packet.header.epoch,
            generation: packet.header.generation,
        }
    }
}

impl SharedObservation {
    #[must_use]
    pub fn new(records: usize) -> Self {
        Self {
            inner: Mutex::new(Shared {
                packet: ObservationPacket::reserved(records),
                high: None,
                delivered: None,
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Swap a freshly built packet in; `next` leaves holding the recycled
    /// buffer. Returns false without swapping when `next` is not newer
    /// than the packet already published for the same session.
    pub fn publish(&self, next: &mut ObservationPacket) -> bool {
        let mut shared = self.lock();
        let incoming = (
            next.header.session,
            next.header.epoch,
            next.header.generation,
            next.header.revision,
        );
        let stale = match shared.high {
            Some(high) => {
                incoming.0 < high.0
                    || (incoming.0 == high.0
                        && (incoming.1, incoming.2, incoming.3) <= (high.1, high.2, high.3))
            }
            None => false,
        };
        if incoming.3 == 0 || stale {
            return false;
        }
        shared.high = Some(incoming);
        std::mem::swap(&mut shared.packet, next);
        next.records.clear();
        next.header.revision = 0;
        true
    }

    /// Swap the latest packet into the caller's recycled buffer when its
    /// identity matches `expected`. The caller decodes outside the lock.
    /// Returns false, leaving both buffers untouched, on a stale identity.
    pub fn acquire(&self, recycled: &mut ObservationPacket, expected: PacketIdentity) -> bool {
        let mut shared = self.lock();
        let revision = shared.packet.header.revision;
        if revision == 0
            || PacketIdentity::of(&shared.packet) != expected
            || shared
                .delivered
                .is_some_and(|(id, last)| id == expected && revision <= last)
        {
            return false;
        }
        shared.delivered = Some((expected, revision));
        std::mem::swap(&mut shared.packet, recycled);
        shared.packet.records.clear();
        shared.packet.header.revision = 0;
        true
    }

    /// Accepted high-water identity, independent of the recycled buffers.
    #[must_use]
    pub fn identity(&self) -> PacketIdentity {
        let shared = self.lock();
        match shared.high {
            Some((session, epoch, generation, _)) => PacketIdentity {
                session,
                epoch,
                generation,
            },
            None => PacketIdentity::of(&shared.packet),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(session: u64, epoch: u64, generation: u64, revision: u64) -> ObservationPacket {
        let mut packet = ObservationPacket::reserved(4);
        packet.header.session = session;
        packet.header.epoch = epoch;
        packet.header.generation = generation;
        packet.header.revision = revision;
        packet
    }

    #[test]
    fn handoff_swaps_buffers_and_rejects_stale_generations() {
        let shared = SharedObservation::new(4);
        let mut built = packet(9, 1, 1, 1);
        built
            .records
            .push(top_host_api::observe::ObservationRecord {
                claim: "DBG-IRQ-VINT",
                kind: 0x0011,
                phase: top_host_api::observe::Phase::Device,
                source: 0x0100,
                initiator: None,
                receiver: None,
                at: top_host_api::Time::md(1),
                key: top_host_api::observe::SemanticKey {
                    domain: 0,
                    edge: 1,
                    stage: top_host_api::observe::Stage::DeviceChange,
                    application_order: 0,
                    source: 0x0100,
                    slot: 5,
                    subevent: 0,
                },
                field_id: 0,
                context: top_host_api::observe::Context::default(),
                instruction: top_host_api::observe::CapturedBytes::default(),
                peek: top_host_api::observe::CapturedBytes::default(),
            });
        assert!(shared.publish(&mut built));
        // The producer got the recycled buffer back, emptied for reuse.
        assert!(built.records.is_empty());
        assert_eq!(built.header.revision, 0);
        assert_eq!(
            shared.identity(),
            PacketIdentity {
                session: 9,
                epoch: 1,
                generation: 1
            }
        );

        // An older revision for the same session is stale: no swap.
        let mut old = packet(9, 1, 1, 1);
        assert!(!shared.publish(&mut old));
        assert_eq!(shared.identity().session, 9);

        // Wrong generation is rejected without touching the caller buffer.
        let mut ui = ObservationPacket::reserved(4);
        assert!(!shared.acquire(
            &mut ui,
            PacketIdentity {
                session: 9,
                epoch: 1,
                generation: 2
            }
        ));
        assert!(ui.records.is_empty());

        // Matching identity swaps the packet out for decoding off-lock.
        assert!(shared.acquire(
            &mut ui,
            PacketIdentity {
                session: 9,
                epoch: 1,
                generation: 1
            }
        ));
        assert_eq!(ui.records.len(), 1);
        assert_eq!(ui.header.revision, 1);
        assert_eq!(ui.skipped_revisions(0), 0);

        // Freezing is a consumer-side swap of the acquired packet.
        let mut frozen = ObservationPacket::reserved(4);
        std::mem::swap(&mut frozen, &mut ui);
        frozen.header.historical = true;
        let mut next = packet(9, 1, 1, 4);
        assert!(shared.publish(&mut next));
        assert!(frozen.header.historical);
        assert_eq!(frozen.header.revision, 1);
        // The consumer skipped revisions 2 and 3 on the next acquire.
        assert!(shared.acquire(
            &mut ui,
            PacketIdentity {
                session: 9,
                epoch: 1,
                generation: 1
            }
        ));
        assert_eq!(ui.header.revision, 4);
        assert_eq!(ui.skipped_revisions(1), 2);
    }

    #[test]
    fn repeated_poll_preserves_the_delivered_packet_until_a_new_revision() {
        let shared = SharedObservation::new(4);
        let mut ui = packet(7, 1, 1, 0);
        let id = PacketIdentity::of(&ui);
        assert!(!shared.publish(&mut ui));
        assert!(!shared.acquire(&mut ui, shared.identity()));
        for revision in [1, 3] {
            assert!(shared.publish(&mut packet(7, 1, 1, revision)));
            assert!(shared.acquire(&mut ui, id));
            assert!(!shared.acquire(&mut ui, id));
            assert_eq!(ui.header.revision, revision);
        }
        let mut new_epoch = packet(7, 2, 1, 1);
        let next_id = PacketIdentity::of(&new_epoch);
        assert!(shared.publish(&mut new_epoch));
        assert!(shared.acquire(&mut ui, next_id));
        assert_eq!(ui.header.revision, 1);
    }

    #[test]
    fn delayed_older_revision_and_session_are_rejected() {
        let shared = SharedObservation::new(4);
        let mut five = packet(9, 1, 1, 5);
        assert!(shared.publish(&mut five));
        // Swap the packet out; the high-water mark must survive recycling.
        let mut ui = ObservationPacket::reserved(4);
        assert!(shared.acquire(
            &mut ui,
            PacketIdentity {
                session: 9,
                epoch: 1,
                generation: 1
            }
        ));
        assert_eq!(ui.header.revision, 5);
        let mut delayed_four = packet(9, 1, 1, 4);
        assert!(!shared.publish(&mut delayed_four));
        let mut older_session = packet(8, 9, 9, 99);
        assert!(!shared.publish(&mut older_session));
        let mut six = packet(9, 1, 1, 6);
        assert!(shared.publish(&mut six));
        assert_eq!(shared.identity().session, 9);
    }
}
