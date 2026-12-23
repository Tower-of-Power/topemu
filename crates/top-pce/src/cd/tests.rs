// SPDX-License-Identifier: MPL-2.0

use alloc::{boxed::Box, vec};

use top_disc::{CdMedia, CdSector, CdTrack};
use top_state::{MemBlock, MemClass};
use top_time::PceTimebase as Grid;

use super::{BusPhase, Drive, PlayState, STAGED};

fn disc() -> CdMedia {
    let tracks = Box::new([
        CdTrack {
            start: 0,
            index_one: 150,
            data: true,
        },
        CdTrack {
            start: 153,
            index_one: 153,
            data: false,
        },
        CdTrack {
            start: 155,
            index_one: 155,
            data: false,
        },
    ]);
    let mut sectors = vec![
        CdSector {
            raw: [0; 2352],
            subcode: [0x40; 96]
        };
        157
    ];
    sectors[150].raw[16..20].copy_from_slice(&[0x01, 0x7f, 0x80, 0xfe]);
    for (n, sector) in sectors[153..].iter_mut().enumerate() {
        let left = (2000 + i16::try_from(n).unwrap()).to_le_bytes();
        let right = (-3000 - i16::try_from(n).unwrap()).to_le_bytes();
        for sample in sector.raw.chunks_exact_mut(4) {
            sample.copy_from_slice(&[left[0], left[1], right[0], right[1]]);
        }
    }
    CdMedia::new(tracks, 157)
        .unwrap()
        .with_sectors(sectors.into_boxed_slice())
        .unwrap()
}

#[test]
fn read6_zero_count_transfers_all_256_sectors() {
    let tracks = Box::new([CdTrack {
        start: 0,
        index_one: 150,
        data: true,
    }]);
    let mut sectors = vec![
        CdSector {
            raw: [0; 2352],
            subcode: [0; 96]
        };
        406
    ];
    for (index, sector) in sectors[150..].iter_mut().enumerate() {
        sector.raw[16] = u8::try_from(index).unwrap();
    }
    // Ordinary licensed boot record in the second data sector.
    sectors[151].raw[16..20].copy_from_slice(&[2, 0, 0, 1]);
    sectors[151].raw[48..71].copy_from_slice(b"PC Engine CD-ROM SYSTEM");
    let disc = CdMedia::new(tracks, 406)
        .unwrap()
        .with_sectors(sectors.into_boxed_slice())
        .unwrap();
    let mut w = Witness::with_disc(disc);
    w.command(&[8, 0, 0, 0, 0, 0]);
    for index in 0..=u8::MAX {
        while w.port(0) & 0x40 == 0 {
            assert_eq!(w.phase(), BusPhase::DataIn);
            assert!(w.at < 5 * 1000 * Grid::MILLISECOND);
            w.next(w.drive.next_edge().unwrap());
        }
        let payload = w.read_payload::<2048>();
        if index == 1 {
            assert_eq!(&payload[..4], &[2, 0, 0, 1]);
            assert_eq!(&payload[32..55], b"PC Engine CD-ROM SYSTEM");
        } else {
            assert_eq!(payload[0], index);
        }
    }
    w.after(1000);
    w.finish(0);
}

struct Witness {
    drive: Drive,
    at: u64,
}

impl Witness {
    fn new() -> Self {
        Self::with_disc(disc())
    }

    fn with_disc(disc: CdMedia) -> Self {
        Self {
            drive: Drive::new(
                Box::new([disc]),
                MemBlock::new(STAGED, MemClass::Volatile, 2048),
            ),
            at: 0,
        }
    }

    fn next(&mut self, to: u64) {
        while let Some(edge) = self.drive.next_edge().filter(|&edge| edge <= to) {
            self.at = edge;
            self.drive.service(edge);
        }
        self.at = to;
    }

    fn after(&mut self, cycles: u64) {
        self.next(self.at + cycles * Grid::CD_SERVICE);
    }

    fn write(&mut self, port: u8, byte: u8) {
        self.drive.write(port, byte, self.at);
    }

    fn port(&self, port: u8) -> u8 {
        self.drive.peek(port)
    }

    fn phase(&self) -> BusPhase {
        self.drive.view(false).phase
    }

    fn command(&mut self, cdb: &[u8]) {
        self.write(0, 0);
        self.after(25_000);
        assert_eq!(self.phase(), BusPhase::Command);
        for (i, &byte) in cdb.iter().enumerate() {
            if i != 0 {
                self.after(999);
                assert_eq!(self.port(0) & 0x40, 0);
                self.after(1);
            }
            assert_eq!(self.port(0), 0xd0);
            self.write(1, byte);
            self.ack_byte();
        }
    }

    fn ack_byte(&mut self) {
        let mask = self.port(2) & 0x7f;
        self.write(2, 0x80 | mask);
        assert_eq!(self.port(0) & 0x40, 0);
        assert_eq!(self.port(2), mask | 0x80);
        self.write(2, mask);
    }

    fn read_payload<const N: usize>(&mut self) -> [u8; N] {
        assert_eq!(self.phase(), BusPhase::DataIn);
        core::array::from_fn(|_| {
            assert_eq!(self.port(0), 0xc8);
            let peek = self.port(1);
            assert_eq!(self.drive.read(8, self.at), peek);
            assert_eq!(self.port(0), 0x88);
            self.after(6);
            assert_ne!(self.port(2) & 0x80, 0);
            self.after(1);
            assert_eq!(self.port(2) & 0x80, 0);
            peek
        })
    }

    fn finish(&mut self, status: u8) {
        assert_eq!(self.phase(), BusPhase::Status);
        assert_eq!(self.port(0), 0xd8);
        assert_eq!(self.port(1), status);
        self.ack_byte();
        assert_eq!(self.phase(), BusPhase::MessageIn);
        assert_eq!(self.port(0), 0xf8);
        assert_eq!(self.port(1), 0);
        self.ack_byte();
        assert_eq!(self.phase(), BusPhase::BusFree);
        assert_eq!(self.port(3) & 0x60, 0);
    }
}

#[test]
fn read6_keeps_initial_data_irq_low_and_completes_after_the_last_ack() {
    // Primary reference timing and IRQ rules, CD spec §§1–4 (single-source).
    let mut w = Witness::new();
    w.write(2, 0x60);
    w.command(&[8, 0, 0, 0, 1, 0]);
    assert_eq!(w.port(0), 0x88);
    assert!(!w.drive.state.irq_level());
    let ready =
        super::transport::service_edge(w.at + super::playback::millis(150) + Grid::DATA_SECTOR);
    w.next(ready - 1);
    assert_eq!(w.port(0), 0x88);
    w.next(ready);
    assert!(!w.drive.state.irq_level());
    let reply: [u8; 2048] = w.read_payload();
    assert_eq!(&reply[..4], &[1, 0x7f, 0x80, 0xfe]);
    assert_eq!(w.phase(), BusPhase::DataIn);
    w.after(1000);
    assert!(w.drive.state.irq_level());
    w.finish(0);
    assert!(!w.drive.state.irq_level());
    assert_eq!(
        w.drive.commands().next().unwrap().bytes[..6],
        [8, 0, 0, 0, 1, 0]
    );
}

#[test]
fn directory_subq_reselection_and_reset() {
    let mut w = Witness::new();
    let mut cmd = [0; 10];
    cmd[0] = 0xde;
    w.command(&cmd);
    w.after(3000);
    assert_eq!(w.read_payload::<4>(), [1, 3, 0, 0]);
    w.after(1000);
    w.finish(0);

    cmd[1] = 1;
    w.command(&cmd);
    w.after(3000);
    assert_eq!(w.read_payload::<4>(), [0, 2, 7, 0]);
    w.after(1000);
    w.finish(0);

    cmd[1] = 2;
    cmd[2] = 0;
    w.command(&cmd);
    w.after(3000);
    assert_eq!(w.read_payload::<4>(), [0, 2, 0, 4]);
    w.after(1000);
    w.finish(0);

    cmd[0] = 0xdd;
    w.command(&cmd);
    w.after(1000);
    assert_ne!(w.port(3) & 0x40, 0);
    assert_eq!(w.read_payload::<10>(), [1, 0x41, 1, 1, 0, 0, 0, 0, 0, 0]);
    w.write(0, 0);
    for _ in 0..8 {
        assert_eq!(w.phase(), BusPhase::Status);
        assert_eq!(w.port(1), 0);
        w.ack_byte();
    }
    assert_eq!(w.phase(), BusPhase::MessageIn);
    w.write(2, 0x70);
    w.write(4, 2);
    assert_eq!(w.phase(), BusPhase::BusFree);
    assert_eq!(w.port(0), 0x80);
    assert_eq!(w.port(2), 0);
    assert_eq!(w.port(3) & 0x60, 0);
    w.after(300_000);
    assert_eq!(w.phase(), BusPhase::BusFree);
    w.drive.read(7, w.at);
    assert_eq!(w.port(3) & 0x10, 0);
    w.write(4, 0);
    w.command(&[0; 6]);
    w.after(150_000);
    w.finish(0);
}

#[test]
fn audio_seek_pause_meter_and_busy_completion() {
    let mut w = Witness::new();
    let mut cmd = [0; 10];
    cmd[0] = 0xd8;
    cmd[1] = 1;
    cmd[2] = 2;
    cmd[9] = 0x80;
    w.command(&cmd);
    assert_eq!(w.phase(), BusPhase::Busy);
    assert_eq!(w.drive.state.sample(), [0; 2]);
    while w.phase() == BusPhase::Busy {
        w.next(w.drive.next_edge().unwrap());
    }
    w.finish(0);
    w.next(w.drive.next_edge().unwrap());
    assert_eq!(w.drive.state.sample(), [2000, -3000]);
    w.write(5, 0);
    assert_eq!(w.port(3) & 2, 0);
    assert_eq!(i16::from_le_bytes([w.port(5), w.port(6)]), -3000);
    w.write(5, 0);
    assert_eq!(w.port(3) & 2, 0);
    w.after(235);
    w.write(5, 0);
    assert_eq!(w.port(3) & 2, 2);

    cmd[0] = 0xda;
    w.command(&cmd);
    w.finish(0);
    let pos = w.drive.view(false);
    w.after(1_000);
    let now = w.drive.view(false);
    assert_eq!(now.play_state, PlayState::Paused);
    assert_eq!((now.lba, now.frame), (pos.lba, pos.frame));
    assert_eq!(w.drive.state.sample(), [0; 2]);

    cmd[0] = 0xd9;
    cmd[1] = 2;
    cmd[2] = 3;
    w.command(&cmd);
    assert_eq!(w.phase(), BusPhase::Busy);
    w.next(w.at + 4 * Grid::CDDA_SECTOR);
    w.finish(0);
    assert_eq!(w.drive.view(false).play_state, PlayState::Stopped);
}

#[test]
fn tray_sense_and_raw_subcode_irq_are_independent() {
    let mut w = Witness::new();
    w.write(2, 0x10);
    w.next(Grid::CDDA_SECTOR * 2 + Grid::CDDA_PAIR * 3);
    assert!(w.drive.state.irq_level());
    assert_eq!(w.port(7), 0);
    assert_eq!(w.drive.read(7, w.at), 0);
    assert!(!w.drive.state.irq_level());
    w.next(Grid::CDDA_SECTOR * 2 + Grid::CDDA_PAIR * 6 + Grid::CD_SERVICE);
    assert_eq!(w.port(7), 0x80);

    w.drive.change_tray(true, Some(0));
    w.command(&[0; 6]);
    w.finish(1);
    w.command(&[3, 0, 0, 0, 0, 0]);
    let sense = w.read_payload::<18>();
    assert_eq!(
        [sense[0], sense[2], sense[7], sense[12]],
        [0x70, 2, 10, 0x0d]
    );
    w.after(1000);
    w.finish(0);
    w.drive.change_tray(false, Some(0));
    w.command(&[0; 6]);
    w.finish(1);
    w.command(&[3, 0, 0, 0, 0, 0]);
    let sense = w.read_payload::<18>();
    assert_eq!([sense[2], sense[12]], [6, 0x28]);
}

#[test]
fn debugger_data_sector_timestamp_matches_the_read_deadline() {
    let mut w = Witness::new();
    assert!(w.drive.debug.trace.is_none());
    w.drive.debug.trace = Some(Box::default());
    w.drive.trace_phase(w.at);
    w.command(&[8, 0, 0, 0, 1, 0]);
    let scheduled = w.drive.transfer();
    assert_eq!(scheduled.next_lba, 0);
    assert_eq!(scheduled.remaining, 1);
    let at = scheduled.deadline.unwrap();
    w.next(at);
    let trace = w.drive.debug.trace.as_ref().unwrap();
    let sector = trace.sectors.back().unwrap();
    assert_eq!((sector.at, sector.lba, sector.readable), (at, 0, true));
    assert_eq!(
        trace
            .phases
            .iter()
            .map(|row| row.phase)
            .collect::<alloc::vec::Vec<_>>(),
        [BusPhase::BusFree, BusPhase::Command, BusPhase::DataIn]
    );
    assert_eq!(w.drive.transfer().fifo_bytes, 2047);
    assert_eq!(w.drive.transfer().deadline, None);
}
