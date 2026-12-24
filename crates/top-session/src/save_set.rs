// SPDX-License-Identifier: MPL-2.0
//! Every save medium of a session, and what of it still has to reach the disk
//! (ADR-0070 §2.5 and §2.10).
//!
//! The session tells the set what the guest wrote. The runtime takes one write
//! after another out of it and says how each ended. Neither a file nor a time is
//! known here.
//!
//! # Rules
//!
//! 1. Bytes come from [`SaveSet::confirm`], which a session calls at a confirmed
//!    cut only (ADR-0003 §10), or from the player's own [`SaveSet::keep`]. A
//!    prediction is never offered.
//! 2. A medium has one write under way at a time. One that fails is offered
//!    again with the same bytes, and a newer image waits for it.
//! 3. A state of another time that brings other bytes detaches the medium
//!    ([`Lineage::Foreign`]). What the guest had saved before is still written.
//!    After that the file rests, and the guest goes on with bytes of its own.
//! 4. A sealed set has no way to a file: it offers nothing and keeps nothing.

use alloc::{
    borrow::ToOwned,
    collections::{BTreeMap, VecDeque},
    sync::Arc,
    vec::Vec,
};

use top_host_api::SaveId;

use crate::persistence::WriteAck;

/// How the machine came to a state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Lineage {
    /// Back inside the session's own time: rewind, run-ahead or rollback. The
    /// next confirmed cut goes on from there.
    Retained,
    /// Any other state, even if its bytes happen to match.
    Foreign,
}

/// Why a medium no longer goes to its file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DetachReason {
    /// A state brought other save data.
    Loaded,
    /// Another process has the file.
    Locked,
    /// Somebody replaced the file while the session ran.
    Replaced,
    /// The file has a length or a format that does not fit, and the player
    /// started without it.
    Unfit,
}

/// Something to tell the player once.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SaveNotice {
    pub id: SaveId,
    pub detached: DetachReason,
}

/// One write for the runtime.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SaveOffer {
    pub id: SaveId,
    /// Number of the write, for [`SaveSet::acknowledge`].
    pub write: u64,
    pub image: Arc<[u8]>,
    /// What the file holds if nobody else touched it. The writer compares before
    /// it replaces the file.
    pub expected: Arc<[u8]>,
    /// The player asked to keep these saves: back the file up and replace it,
    /// whatever it holds.
    pub keep: bool,
}

struct Pending {
    write: u64,
    image: Arc<[u8]>,
    keep: bool,
    /// The runtime has it and has not answered.
    under_way: bool,
}

struct Medium {
    /// What the file should hold: the last confirmed image while attached.
    wanted: Vec<u8>,
    /// What the disk has confirmed. The first image, if there is no file.
    persisted: Arc<[u8]>,
    pending: Option<Pending>,
    /// The reason, and the image of the guest since then.
    detached: Option<(DetachReason, Vec<u8>)>,
    /// A write is due although the image is the same.
    touched: bool,
    keep: bool,
    revision: u64,
}

impl Medium {
    fn due(&self) -> bool {
        match &self.pending {
            Some(pending) => !pending.under_way,
            None => self.touched || self.keep || self.wanted[..] != self.persisted[..],
        }
    }

    fn image(&self) -> &[u8] {
        match &self.detached {
            Some((_, image)) => image,
            None => &self.wanted,
        }
    }

    /// Takes a new image for the file.
    fn want(&mut self, image: &[u8]) {
        if self.wanted != image {
            image.clone_into(&mut self.wanted);
            self.revision += 1;
        }
    }
}

/// One for a session, whatever the number of media. An id that was never added
/// is a fault of the session and does nothing.
#[derive(Default)]
pub struct SaveSet {
    media: BTreeMap<SaveId, Medium>,
    notices: VecDeque<SaveNotice>,
    writes: u64,
    sealed: bool,
}

impl SaveSet {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The set of a session that comes from a record: a movie, a netplay peer
    /// or a compared bench (ADR-0070 C6).
    #[must_use]
    pub fn sealed() -> Self {
        Self {
            sealed: true,
            ..Self::default()
        }
    }

    /// Adds a medium with the bytes that the machine started with: those of its
    /// file, or its first image. An unchanged first image makes no file.
    pub fn add(&mut self, id: SaveId, image: &[u8]) {
        let old = self.media.insert(
            id,
            Medium {
                wanted: image.to_vec(),
                persisted: image.into(),
                pending: None,
                detached: None,
                touched: false,
                keep: false,
                revision: 0,
            },
        );
        debug_assert!(old.is_none(), "{id:?} is in the set");
    }

    /// Takes what the guest has written, at a confirmed cut only.
    pub fn confirm(&mut self, id: SaveId, image: &[u8]) {
        let Some(medium) = self.media.get_mut(&id) else {
            debug_assert!(false, "{id:?} is not in the set");
            return;
        };
        match &mut medium.detached {
            Some((_, own)) if own == image => {}
            Some((_, own)) => image.clone_into(own),
            None => medium.want(image),
        }
    }

    /// Asks for a write although the memory is the same: the guest wrote the
    /// clock that shares its battery (ADR-0070 C4). At a confirmed cut only.
    pub fn touch(&mut self, id: SaveId) {
        if let Some(medium) = self.media.get_mut(&id)
            && medium.detached.is_none()
        {
            medium.touched = true;
            medium.revision += 1;
        }
    }

    /// Says that the machine went to a state in which the medium has these
    /// bytes. A [`Lineage::Foreign`] one with other bytes than the last
    /// confirmed ones detaches it.
    pub fn restored(&mut self, id: SaveId, image: &[u8], lineage: Lineage) {
        if lineage == Lineage::Retained {
            return;
        }
        let Some(medium) = self.media.get_mut(&id) else {
            debug_assert!(false, "{id:?} is not in the set");
            return;
        };
        if medium.image() == image {
            return;
        }
        if let Some((_, own)) = &mut medium.detached {
            image.clone_into(own);
        } else if self.sealed {
            medium.want(image);
        } else {
            medium.detached = Some((DetachReason::Loaded, image.to_vec()));
            self.notices.push_back(SaveNotice {
                id,
                detached: DetachReason::Loaded,
            });
        }
    }

    /// The media with something to write, and a number that changes with each
    /// change. The runtime waits until it rests (ADR-0070 B2).
    pub fn waiting(&self) -> impl Iterator<Item = (SaveId, u64)> {
        self.media
            .iter()
            .filter(|(_, medium)| !self.sealed && medium.due())
            .map(|(&id, medium)| (id, medium.revision))
    }

    /// Takes the next write of a medium. Its image does not change any more.
    /// `None` if nothing is due, one is under way or the set is sealed.
    pub fn offer(&mut self, id: SaveId) -> Option<SaveOffer> {
        if self.sealed {
            return None;
        }
        let medium = self.media.get_mut(&id).filter(|medium| medium.due())?;
        let pending = medium.pending.get_or_insert_with(|| {
            self.writes += 1;
            medium.touched = false;
            Pending {
                write: self.writes,
                image: medium.wanted.as_slice().into(),
                keep: core::mem::take(&mut medium.keep),
                under_way: true,
            }
        });
        pending.under_way = true;
        Some(SaveOffer {
            id,
            write: pending.write,
            image: Arc::clone(&pending.image),
            expected: Arc::clone(&medium.persisted),
            keep: pending.keep,
        })
    }

    /// Says how a write ended. An answer to another write does nothing.
    pub fn acknowledge(&mut self, id: SaveId, write: u64, ack: WriteAck) {
        let Some(medium) = self.media.get_mut(&id) else {
            return;
        };
        if ack == WriteAck::Complete {
            if let Some(pending) = medium.pending.take_if(|pending| pending.write == write) {
                medium.persisted = pending.image;
            }
        } else if let Some(pending) = &mut medium.pending
            && pending.write == write
        {
            pending.under_way = false;
        }
    }

    /// Says that the file is not the medium's any more. Nothing goes to it from
    /// now on, not even what waits. For a state use [`Self::restored`].
    pub fn detach(&mut self, id: SaveId, why: DetachReason) {
        let Some(medium) = self.media.get_mut(&id) else {
            debug_assert!(false, "{id:?} is not in the set");
            return;
        };
        let before = medium.detached.as_ref().map(|(why, _)| *why);
        let image = medium.image().to_vec();
        medium.wanted = medium.persisted.to_vec();
        medium.pending = None;
        medium.touched = false;
        medium.keep = false;
        medium.detached = Some((why, image));
        if !self.sealed && before != Some(why) {
            self.notices.push_back(SaveNotice { id, detached: why });
        }
    }

    /// Why the medium does not go to its file. `None` while it does.
    #[must_use]
    pub fn detached(&self, id: SaveId) -> Option<DetachReason> {
        let (why, _) = self.media.get(&id)?.detached.as_ref()?;
        Some(*why)
    }

    /// *Keep these saves*: the medium takes these bytes and goes to its file
    /// again. A write that failed gives way to it. The caller has the file's
    /// lock. Returns `false` for a sealed set and for an unknown medium.
    pub fn keep(&mut self, id: SaveId, image: &[u8]) -> bool {
        let Some(medium) = self.media.get_mut(&id).filter(|_| !self.sealed) else {
            return false;
        };
        medium.detached = None;
        medium.pending.take_if(|pending| !pending.under_way);
        medium.keep = true;
        medium.want(image);
        medium.revision += 1;
        true
    }

    /// The last confirmed image, for an export.
    #[must_use]
    pub fn image(&self, id: SaveId) -> Option<&[u8]> {
        self.media.get(&id).map(Medium::image)
    }

    pub fn take_notice(&mut self) -> Option<SaveNotice> {
        self.notices.pop_front()
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use top_host_api::DevicePath;

    use super::*;

    const FLASH: SaveId = SaveId {
        console: 0,
        decl: 0,
        at: DevicePath::CONSOLE,
    };

    fn card(port: u8) -> SaveId {
        SaveId {
            console: 0,
            decl: 1,
            at: DevicePath::port(port.into()),
        }
    }

    fn set() -> SaveSet {
        let mut set = SaveSet::new();
        set.add(FLASH, &[0; 4]);
        set
    }

    fn write(set: &mut SaveSet, id: SaveId) -> Option<(Vec<u8>, bool)> {
        let offer = set.offer(id)?;
        set.acknowledge(id, offer.write, WriteAck::Complete);
        Some((offer.image.to_vec(), offer.keep))
    }

    #[test]
    fn only_a_changed_image_is_written_and_only_once() {
        let mut set = set();
        set.confirm(FLASH, &[0; 4]);
        assert_eq!(set.waiting().count(), 0);
        assert_eq!(set.offer(FLASH), None);
        set.confirm(FLASH, &[1; 4]);
        let offer = set.offer(FLASH).unwrap();
        assert_eq!(
            (&offer.image[..], &offer.expected[..]),
            (&[1; 4][..], &[0; 4][..])
        );
        assert!(!offer.keep);
        // One is under way.
        set.confirm(FLASH, &[2; 4]);
        assert_eq!(set.offer(FLASH), None);
        set.acknowledge(FLASH, offer.write, WriteAck::Complete);
        let next = set.offer(FLASH).unwrap();
        assert_eq!(
            (&next.image[..], &next.expected[..]),
            (&[2; 4][..], &[1; 4][..])
        );
        set.acknowledge(FLASH, next.write, WriteAck::Complete);
        assert_eq!(set.offer(FLASH), None);
    }

    #[test]
    fn a_failed_write_comes_again_with_the_same_bytes() {
        let mut set = set();
        set.confirm(FLASH, &[1; 4]);
        let first = set.offer(FLASH).unwrap();
        set.confirm(FLASH, &[2; 4]);
        set.acknowledge(FLASH, first.write + 1, WriteAck::Incomplete);
        assert_eq!(set.offer(FLASH), None, "an answer to another write");
        set.acknowledge(FLASH, first.write, WriteAck::Incomplete);
        assert_eq!(set.offer(FLASH), Some(first.clone()));
        set.acknowledge(FLASH, first.write, WriteAck::Complete);
        assert_eq!(write(&mut set, FLASH), Some((vec![2; 4], false)));
    }

    #[test]
    fn a_change_moves_the_number_and_a_rest_does_not() {
        let mut set = set();
        set.confirm(FLASH, &[1; 4]);
        let before: Vec<_> = set.waiting().collect();
        set.confirm(FLASH, &[1; 4]);
        assert!(set.waiting().eq(before.iter().copied()));
        set.confirm(FLASH, &[2; 4]);
        assert!(set.waiting().ne(before));
        // Back to what the disk has: nothing to write.
        set.confirm(FLASH, &[0; 4]);
        assert_eq!(set.waiting().count(), 0);
    }

    #[test]
    fn a_guest_write_to_the_clock_is_a_write() {
        let mut set = set();
        set.touch(FLASH);
        assert_eq!(set.waiting().count(), 1);
        assert_eq!(write(&mut set, FLASH), Some((vec![0; 4], false)));
        assert_eq!(set.offer(FLASH), None);
    }

    #[test]
    fn a_rewind_keeps_the_file_and_offers_no_prediction() {
        let mut set = set();
        set.confirm(FLASH, &[1; 4]);
        set.restored(FLASH, &[9; 4], Lineage::Retained);
        assert_eq!(set.detached(FLASH), None);
        assert_eq!(write(&mut set, FLASH), Some((vec![1; 4], false)));
        set.confirm(FLASH, &[3; 4]);
        assert_eq!(write(&mut set, FLASH), Some((vec![3; 4], false)));
        assert_eq!(set.take_notice(), None);
    }

    #[test]
    fn a_state_with_other_bytes_detaches_and_what_was_saved_is_written() {
        let mut set = set();
        set.confirm(FLASH, &[1; 4]);
        set.restored(FLASH, &[1; 4], Lineage::Foreign);
        assert_eq!(set.detached(FLASH), None, "the same bytes");
        set.restored(FLASH, &[7; 4], Lineage::Foreign);
        set.restored(FLASH, &[8; 4], Lineage::Foreign);
        assert_eq!(set.detached(FLASH), Some(DetachReason::Loaded));
        let notice = SaveNotice {
            id: FLASH,
            detached: DetachReason::Loaded,
        };
        assert_eq!(set.take_notice(), Some(notice));
        assert_eq!(set.take_notice(), None, "told once");

        set.confirm(FLASH, &[9; 4]);
        set.touch(FLASH);
        assert_eq!(write(&mut set, FLASH), Some((vec![1; 4], false)));
        assert_eq!(set.offer(FLASH), None);
        assert_eq!(set.image(FLASH), Some(&[9; 4][..]));

        assert!(set.keep(FLASH, &[9; 4]));
        assert_eq!(set.detached(FLASH), None);
        assert_eq!(write(&mut set, FLASH), Some((vec![9; 4], true)));
        set.confirm(FLASH, &[10; 4]);
        assert_eq!(write(&mut set, FLASH), Some((vec![10; 4], false)));
    }

    #[test]
    fn keeping_what_the_file_should_hold_still_writes_it() {
        let mut set = set();
        set.detach(FLASH, DetachReason::Replaced);
        assert!(set.keep(FLASH, &[0; 4]));
        assert_eq!(write(&mut set, FLASH), Some((vec![0; 4], true)));
    }

    #[test]
    fn a_file_that_is_lost_gets_nothing_more() {
        let mut set = set();
        set.confirm(FLASH, &[1; 4]);
        let offer = set.offer(FLASH).unwrap();
        set.detach(FLASH, DetachReason::Replaced);
        set.acknowledge(FLASH, offer.write, WriteAck::Incomplete);
        assert_eq!(set.offer(FLASH), None);
        assert_eq!(set.waiting().count(), 0);
        assert_eq!(set.image(FLASH), Some(&[1; 4][..]));
        assert_eq!(set.detached(FLASH), Some(DetachReason::Replaced));
    }

    #[test]
    fn a_load_does_not_stop_a_write_that_is_under_way() {
        for ack in [WriteAck::Complete, WriteAck::Incomplete] {
            let mut set = set();
            set.confirm(FLASH, &[1; 4]);
            let offer = set.offer(FLASH).unwrap();
            set.restored(FLASH, &[7; 4], Lineage::Foreign);
            assert_eq!(set.offer(FLASH), None);
            set.acknowledge(FLASH, offer.write, ack);
            let again = (ack == WriteAck::Incomplete).then_some((vec![1; 4], false));
            assert_eq!(write(&mut set, FLASH), again);
            assert_eq!(set.offer(FLASH), None);
            assert_eq!(set.image(FLASH), Some(&[7; 4][..]));
        }
    }

    #[test]
    fn keeping_waits_for_a_write_and_replaces_a_failed_one() {
        let mut set = set();
        set.confirm(FLASH, &[1; 4]);
        let offer = set.offer(FLASH).unwrap();
        assert!(set.keep(FLASH, &[5; 4]));
        assert_eq!(set.offer(FLASH), None, "one is under way");
        set.acknowledge(FLASH, offer.write, WriteAck::Complete);
        assert_eq!(write(&mut set, FLASH), Some((vec![5; 4], true)));

        set.confirm(FLASH, &[6; 4]);
        let offer = set.offer(FLASH).unwrap();
        set.acknowledge(FLASH, offer.write, WriteAck::Incomplete);
        set.restored(FLASH, &[7; 4], Lineage::Foreign);
        assert!(set.keep(FLASH, &[7; 4]));
        assert_eq!(write(&mut set, FLASH), Some((vec![7; 4], true)));
        assert_eq!(set.offer(FLASH), None);
    }

    #[test]
    fn each_reason_is_told_once() {
        let mut set = set();
        set.restored(FLASH, &[7; 4], Lineage::Foreign);
        for why in [DetachReason::Replaced, DetachReason::Replaced] {
            set.detach(FLASH, why);
        }
        for detached in [DetachReason::Loaded, DetachReason::Replaced] {
            let id = FLASH;
            assert_eq!(set.take_notice(), Some(SaveNotice { id, detached }));
        }
        assert_eq!(set.take_notice(), None);
    }

    #[test]
    fn ten_media_go_their_own_ways() {
        let mut set = set();
        for port in 0..9 {
            set.add(card(port), &[0; 2]);
        }
        set.confirm(FLASH, &[1; 4]);
        for port in 0..9 {
            // The length of a medium can change.
            set.confirm(card(port), &vec![1; usize::from(port) + 1]);
        }
        set.restored(card(3), &[5; 2], Lineage::Foreign);
        let waiting: Vec<_> = set.waiting().map(|(id, _)| id).collect();
        assert_eq!(waiting.len(), 10);
        let offers: Vec<_> = waiting
            .into_iter()
            .map(|id| set.offer(id).unwrap())
            .collect();
        for offer in &offers {
            let ack = if offer.id == card(5) {
                WriteAck::Incomplete
            } else {
                WriteAck::Complete
            };
            set.acknowledge(offer.id, offer.write, ack);
        }
        assert!(set.waiting().map(|(id, _)| id).eq([card(5)]));
        assert_eq!(set.offer(card(5)).unwrap().image[..], [1; 6]);
        assert_eq!(set.detached(card(3)), Some(DetachReason::Loaded));
        assert_eq!(set.detached(card(4)), None);
    }

    #[test]
    fn a_sealed_set_offers_nothing() {
        let mut set = SaveSet::sealed();
        set.add(FLASH, &[0; 4]);
        set.confirm(FLASH, &[1; 4]);
        set.touch(FLASH);
        set.restored(FLASH, &[2; 4], Lineage::Foreign);
        assert_eq!(set.waiting().count(), 0);
        assert_eq!(set.offer(FLASH), None);
        assert!(!set.keep(FLASH, &[2; 4]));
        assert_eq!(set.take_notice(), None);
        assert_eq!(set.image(FLASH), Some(&[2; 4][..]));
    }
}
