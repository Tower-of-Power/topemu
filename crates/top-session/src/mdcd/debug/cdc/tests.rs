// SPDX-License-Identifier: MPL-2.0
use super::*;

const PCM: u8 = 4;
const PRG: u8 = 5;
const WORD: u8 = 7;

/// A recorder fed by hand, one edge per step.
struct Rig {
    recorder: Recorder,
    pass: Option<Box<Pass>>,
    disc: Option<u32>,
    edge: u64,
}

impl Rig {
    fn new() -> Self {
        let mut recorder = Recorder::default();
        recorder.start(Time::drive(0));
        let pass = recorder.begin(Time::drive(0));
        Self {
            recorder,
            pass,
            disc: Some(0),
            edge: 0,
        }
    }

    fn at(&mut self) -> Time {
        self.edge += 1;
        Time::drive(self.edge)
    }

    fn push(&mut self, event: CdcEvent) {
        self.pass.as_mut().unwrap().push(event);
    }

    /// Store `bytes` of a sector from its start.
    fn sector(&mut self, lba: i32, ring: u16, bytes: u16) {
        for index in 0..bytes {
            let at = self.at();
            self.push(CdcEvent::Store {
                at,
                lba,
                user: Some(16),
                index,
                ring: ring.wrapping_add(index) & RING,
            });
        }
    }

    fn trigger(&mut self, destination: u8, ring: u16, length: u32) {
        let at = self.at();
        self.push(CdcEvent::Trigger {
            at,
            destination,
            ring,
            length,
        });
    }

    fn strobe(&mut self, destination: u8, fetch: u16, counts: [u8; 2], latched: bool) {
        let at = self.at();
        self.push(CdcEvent::Strobe {
            at,
            destination,
            fetch: fetch & RING,
            fetched: counts[0],
            buffered: counts[1],
            latched,
        });
    }

    fn word(&mut self, destination: u8, ring: u16) {
        self.strobe(destination, ring, [1, 0], false);
        self.strobe(destination, ring.wrapping_add(1), [1, 0], true);
    }

    fn commit(&mut self, store: StoreId, offset: u32, interleaved: bool) {
        let at = self.at();
        self.push(CdcEvent::Commit {
            at,
            store,
            offset,
            interleaved,
        });
    }

    /// Retain the pass and open the next one.
    fn settle(&mut self) -> MdCdcProvenance {
        let cut = self.at();
        self.recorder.retain(cut, self.disc, self.pass.take());
        let view = self.recorder.view(cut, None).unwrap();
        self.pass = self.recorder.begin(cut);
        view
    }
}

fn sources(view: &MdCdcProvenance) -> Vec<Option<(i32, u16, u32)>> {
    view.transfers
        .iter()
        .map(|row| row.source.map(|from| (from.lba, from.offset, row.bytes)))
        .collect()
}

#[test]
fn rows_split_at_the_ring_wrap_and_follow_split_word_ram() {
    let mut rig = Rig::new();
    rig.sector(20, 0x3ffa, 12);
    rig.trigger(WORD, 0x3ffc, 8);
    for (ring, offset) in [
        (0x3ffc, 0x402),
        (0x3ffe, 0x406),
        (0x4000, 0x40a),
        (0x4002, 0x40e),
    ] {
        rig.word(WORD, ring);
        rig.commit(mcd::WORD, offset, true);
    }
    let view = rig.settle();
    assert_eq!(view.sectors.len(), 1);
    assert_eq!((view.sectors[0].ring, view.sectors[0].bytes), (0x3ffa, 12));
    assert_eq!(sources(&view), [Some((20, 2, 4)), Some((20, 6, 4))]);
    let rings: Vec<_> = view.transfers.iter().map(|row| row.ring).collect();
    assert_eq!(rings, [Some(0x3ffc), Some(0)]);
    let to = view.transfers[1].destination.unwrap();
    assert_eq!(
        (to.start, to.offset(2), to.interleaved),
        (0x40a, 0x40e, true)
    );
    assert_eq!(view.transfers[0].request, view.transfers[1].request);
}

#[test]
fn a_byte_keeps_the_sector_it_left_the_ring_with() {
    let mut rig = Rig::new();
    rig.sector(20, 0, 4);
    rig.trigger(PRG, 0, 2);
    rig.strobe(PRG, 0, [2, 0], false);
    // The decoder stores another sector over the byte in the FIFO.
    rig.sector(21, 0, 4);
    rig.strobe(PRG, 2, [0, 1], true);
    rig.commit(mcd::PRG, 0x100, false);
    rig.trigger(PRG, 0, 2);
    rig.word(PRG, 0);
    rig.commit(mcd::PRG, 0x102, false);
    let view = rig.settle();
    assert_eq!(sources(&view), [Some((20, 0, 2)), Some((21, 0, 2))]);
    let ids: Vec<_> = view
        .transfers
        .iter()
        .map(|row| row.request.unwrap().id)
        .collect();
    assert_eq!(ids, [1, 2]);
}

#[test]
fn a_new_request_keeps_the_word_that_waits_for_its_slot() {
    let mut rig = Rig::new();
    rig.sector(20, 0, 8);
    rig.trigger(PRG, 0, 4);
    rig.word(PRG, 0);
    rig.commit(mcd::PRG, 0x100, false);
    rig.word(PRG, 2);
    rig.trigger(PRG, 4, 2);
    rig.commit(mcd::PRG, 0x102, false);
    rig.word(PRG, 4);
    rig.commit(mcd::PRG, 0x104, false);
    let view = rig.settle();
    assert_eq!(sources(&view), [Some((20, 0, 4)), Some((20, 4, 2))]);
    let ids: Vec<_> = view
        .transfers
        .iter()
        .map(|row| row.request.unwrap().id)
        .collect();
    assert_eq!(ids, [1, 2]);

    // An abort discards it.
    rig.word(PRG, 6);
    let at = rig.at();
    rig.push(CdcEvent::Abort { at });
    rig.commit(mcd::PRG, 0x106, false);
    let row = rig.settle().transfers[2];
    assert_eq!((row.request, row.ring, row.source), (None, None, None));
}

#[test]
fn a_row_keeps_the_disc_it_was_read_from() {
    let mut rig = Rig::new();
    rig.sector(20, 0, 4);
    rig.settle();
    // The other disc goes on at the next byte of the same LBA.
    rig.disc = Some(1);
    for index in 4..8 {
        let at = rig.at();
        rig.push(CdcEvent::Store {
            at,
            lba: 20,
            user: Some(16),
            index,
            ring: index,
        });
    }
    rig.trigger(PRG, 2, 4);
    for (ring, offset) in [(2, 0), (4, 2)] {
        rig.word(PRG, ring);
        rig.commit(mcd::PRG, offset, false);
    }
    let view = rig.settle();
    let sectors: Vec<_> = view
        .sectors
        .iter()
        .map(|row| (row.disc, row.start, row.bytes))
        .collect();
    assert_eq!(sectors, [(Some(0), 0, 4), (Some(1), 4, 4)]);
    let from: Vec<_> = view
        .transfers
        .iter()
        .map(|row| row.source.map(|from| (from.disc, from.offset)))
        .collect();
    assert_eq!(from, [Some((Some(0), 2)), Some((Some(1), 4))]);
}

#[test]
fn rows_keep_where_the_user_data_of_their_sector_starts() {
    let mut rig = Rig::new();
    for (lba, user, ring) in [(20, Some(24), 0), (21, None, 2)] {
        for index in 0..2 {
            let at = rig.at();
            rig.push(CdcEvent::Store {
                at,
                lba,
                user,
                index,
                ring: ring + index,
            });
        }
    }
    rig.trigger(PRG, 0, 4);
    for ring in [0, 2] {
        rig.word(PRG, ring);
        rig.commit(mcd::PRG, ring.into(), false);
    }
    let view = rig.settle();
    let sectors: Vec<_> = view.sectors.iter().map(|row| row.user).collect();
    let sources: Vec<_> = view
        .transfers
        .iter()
        .map(|row| row.source.unwrap().user)
        .collect();
    assert_eq!(sectors, [Some(24), None]);
    assert_eq!(sources, sectors);
}

#[test]
fn wave_ram_takes_bytes_and_the_ports_take_words() {
    let mut rig = Rig::new();
    rig.sector(20, 0, 16);
    rig.trigger(PCM, 0, 3);
    for i in 0..3 {
        rig.strobe(PCM, i, [1, 0], true);
        rig.commit(mcd::PCM, u32::from(i) + 8, false);
    }
    for (destination, ring, main) in [(2, 4, true), (3, 6, false)] {
        rig.trigger(destination, ring, 2);
        rig.word(destination, ring);
        let at = rig.at();
        rig.push(CdcEvent::HostRead { at, main });
    }
    let view = rig.settle();
    let kinds: Vec<_> = view
        .transfers
        .iter()
        .map(|row| (row.kind, row.bytes, row.destination.map(|to| to.start)))
        .collect();
    assert_eq!(
        kinds,
        [
            (Kind::PcmDma, 3, Some(8)),
            (Kind::MainHost, 2, None),
            (Kind::SubHost, 2, None),
        ]
    );
    assert_eq!(view.transfers[2].source.unwrap().offset, 6);
}

#[test]
fn a_block_describes_the_sector_at_its_first_ring_byte() {
    let mut rig = Rig::new();
    rig.sector(20, 0, 2352);
    rig.sector(21, 2352, 2352);
    let at = rig.at();
    // P/Q correction finishes the previous block.
    rig.push(CdcEvent::Block {
        at,
        ring: 0,
        header: [0, 2, 0x20, 1],
        subheader: [0; 4],
        status: [0x80, 0, 0, 0x20],
        control: [0x86, 0],
    });
    let view = rig.settle();
    let block = view.sectors[0].block.unwrap();
    assert!(block.at == at && block.error_free() && block.corrected());
    assert_eq!(view.sectors[1].block, None);
}

#[test]
fn a_discarded_run_leaves_no_row_owner_or_loss() {
    let mut rig = Rig::new();
    rig.sector(20, 0, 4);
    let mark = rig.pass.as_ref().unwrap().mark();
    rig.sector(99, 0, 4);
    rig.trigger(PRG, 0, 2);
    rig.pass.as_mut().unwrap().lost = 7;
    rig.pass.as_mut().unwrap().rewind(&mark);
    rig.trigger(PRG, 0, 2);
    rig.word(PRG, 0);
    rig.commit(mcd::PRG, 0, false);
    let view = rig.settle();
    assert_eq!((view.dropped, view.gaps, view.sectors.len()), (0, 0, 1));
    assert_eq!(sources(&view), [Some((20, 0, 2))]);
    assert_eq!(view.transfers[0].request.unwrap().id, 1);

    // A pass that never settles is not visible at all.
    rig.sector(30, 0, 4);
    assert_eq!(rig.recorder.view(view.cut, None).unwrap(), view);
}

#[test]
fn overflow_counts_and_forgets_the_ring() {
    let mut replay = Replay::new();
    let mut pass = Pass::new(4);
    for index in 0..6 {
        pass.push(CdcEvent::Store {
            at: Time::drive(index.into()),
            lba: 20,
            user: Some(16),
            index,
            ring: index,
        });
    }
    replay.retain(&mut pass);
    assert_eq!((replay.dropped, replay.gaps), (2, 1));
    assert_eq!(replay.sectors[0].bytes, 4);
    assert!(replay.owners.iter().all(Option::is_none));

    pass.push(CdcEvent::Strobe {
        at: Time::drive(10),
        destination: PCM,
        fetch: 0,
        fetched: 1,
        buffered: 0,
        latched: true,
    });
    pass.push(CdcEvent::Commit {
        at: Time::drive(11),
        store: mcd::PCM,
        offset: 0,
        interleaved: false,
    });
    replay.retain(&mut pass);
    let row = replay.transfers[0];
    assert_eq!((row.request, row.ring, row.source), (None, Some(0), None));
    assert_eq!((replay.dropped, replay.gaps), (2, 1));
}

#[test]
fn a_capture_started_in_a_transfer_does_not_guess_the_buffered_bytes() {
    let mut rig = Rig::new();
    rig.strobe(PRG, 0x102, [0, 2], false);
    rig.strobe(PRG, 0x102, [0, 1], true);
    rig.commit(mcd::PRG, 0x20, false);
    let row = rig.settle().transfers[0];
    assert_eq!((row.ring, row.bytes), (None, 2));
    assert_eq!((row.source, row.request), (None, None));
}

#[test]
fn full_histories_evict_the_oldest_rows() {
    let mut rig = Rig::new();
    let extra = 3;
    for i in 0..SECTORS + extra {
        rig.sector(i32::try_from(i).unwrap(), 0, 1);
    }
    for _ in 0..TRANSFERS + extra {
        rig.trigger(PCM, 0, 1);
        rig.strobe(PCM, 0, [1, 0], true);
        rig.commit(mcd::PCM, 0, false);
    }
    let view = rig.settle();
    assert_eq!((view.sectors.len(), view.sectors_evicted), (SECTORS, 3));
    assert_eq!(
        (view.transfers.len(), view.transfers_evicted),
        (TRANSFERS, 3)
    );
    assert_eq!((view.sectors[0].seq, view.transfers[0].seq), (3, 3));
    // The transfer still names its sector.
    assert_eq!(view.transfers[0].source.unwrap().lba, 1026);
}

#[test]
fn segments_never_repeat_and_a_frozen_history_stays() {
    let mut rig = Rig::new();
    rig.sector(20, 0, 4);
    let first = rig.settle();
    let cut = first.cut;
    rig.recorder.stop(None);
    assert!(!rig.recorder.running() && rig.recorder.begin(cut).is_none());
    let later = Time::drive(cut.edge + 100);
    let frozen = rig.recorder.view(later, None).unwrap();
    assert_eq!(
        frozen,
        MdCdcProvenance {
            running: false,
            ..first.clone()
        }
    );
    rig.recorder.start(later);
    let fresh = rig.recorder.view(later, None).unwrap();
    assert!(fresh.sectors.is_empty() && fresh.segment > first.segment);
    // A field ran without the observer.
    let resumed = Time::drive(later.edge + 100);
    assert_eq!(
        rig.recorder.view(resumed, None),
        Err(DebugError::Unavailable)
    );
    let pass = rig.recorder.begin(resumed);
    rig.recorder.retain(resumed, Some(0), pass);
    let after = rig.recorder.view(resumed, None).unwrap();
    assert!(after.segment > fresh.segment);
    rig.recorder.stop(None);
    rig.recorder.reset_timeline(resumed);
    assert_eq!(
        rig.recorder.view(resumed, None),
        Err(DebugError::Unavailable)
    );
}
