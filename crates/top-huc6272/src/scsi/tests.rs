// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;
use core::{cell::Cell, convert::Infallible};
use top_state::Pod;

use super::*;

struct Writer<'a>(&'a mut Vec<u8>);
impl top_state::Put for Writer<'_> {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

struct Disc {
    reads: Cell<u32>,
    sector: [u8; RAW],
}

impl Disc {
    fn new() -> Self {
        // XA Form 2 gives an independent EDC witness without P/Q parity.
        let mut sector = [0; RAW];
        sector[1..11].fill(255);
        sector[15] = 2;
        sector[18] = 0x20;
        sector[22] = 0x20;
        sector[24] = 0x6d;
        let edc = super::commands::edc(&sector[16..2348]);
        sector[2348..].copy_from_slice(&edc.to_le_bytes());
        Self {
            reads: Cell::new(0),
            sector,
        }
    }
}

impl CdDisc for Disc {
    type Fault = Infallible;

    fn last_track(&self) -> u8 {
        2
    }

    fn track(&self, number: u8) -> Option<Track> {
        match number {
            1 => Some(Track {
                lba: 0,
                adr: 1,
                control: 4,
            }),
            2 => Some(Track {
                lba: 3,
                adr: 1,
                control: 0,
            }),
            _ => None,
        }
    }

    fn lead_out(&self) -> u32 {
        5
    }

    fn read(
        &self,
        lba: u32,
        raw: &mut [u8; RAW],
        subcode: &mut [u8; PW],
    ) -> Result<bool, Self::Fault> {
        self.reads.set(self.reads.get() + 1);
        if lba < 3 {
            *raw = self.sector;
        } else {
            for pair in raw.chunks_exact_mut(4) {
                pair.copy_from_slice(&[0x34, 0x12, 0xcc, 0xed]);
            }
        }
        // Position track 2, INDEX 01 at 00:02:03. CRC generated from the
        // ten position bytes, then published one Q bit per P–W symbol.
        let q = [0x01, 0x02, 0x01, 0, 0, 0, 0, 0, 2, 3, 0x47, 0x0f];
        for (i, symbol) in subcode.iter_mut().enumerate() {
            *symbol = ((q[i / 8] >> (7 - i % 8)) & 1) << 6;
        }
        Ok(lba < 3)
    }
}

fn lines(drive: &mut CdDrive, media: Option<&Disc>, host: ScsiInitiator) -> ScsiTarget {
    let mut bus = drive.bus(media);
    bus.drive(host);
    let response = bus.target();
    bus.drive(host);
    assert_eq!(bus.target(), response);
    response
}

fn target(drive: &mut CdDrive) -> ScsiTarget {
    drive.bus::<Disc>(None).target()
}

fn byte(drive: &mut CdDrive, disc: Option<&Disc>, data: Option<u8>) -> ScsiTarget {
    let offered = target(drive);
    assert!(offered.req);
    let accepted = lines(
        drive,
        disc,
        ScsiInitiator {
            ack: true,
            data,
            ..ScsiInitiator::default()
        },
    );
    assert!(!accepted.req);
    assert_eq!(accepted.phase, offered.phase);
    lines(drive, disc, ScsiInitiator::default());
    offered
}

fn begin(drive: &mut CdDrive, disc: Option<&Disc>, cdb: &[u8]) {
    // The console target enters COMMAND on SEL even without a driven ID.
    assert_eq!(
        lines(
            drive,
            disc,
            ScsiInitiator {
                sel: true,
                ..ScsiInitiator::default()
            }
        )
        .phase,
        ScsiPhase::Command
    );
    assert!(lines(drive, disc, ScsiInitiator::default()).req);
    for &command in cdb {
        assert_eq!(byte(drive, disc, Some(command)).phase, ScsiPhase::Command);
    }
}

fn reply(drive: &mut CdDrive, disc: Option<&Disc>) -> (Vec<u8>, u8) {
    let mut data = Vec::new();
    while target(drive).phase == ScsiPhase::DataIn {
        data.push(byte(drive, disc, None).data.unwrap());
    }
    let status = byte(drive, disc, None);
    assert_eq!(status.phase, ScsiPhase::Status);
    let message = byte(drive, disc, None);
    assert_eq!(message.phase, ScsiPhase::MessageIn);
    assert_eq!(message.data, Some(0));
    assert_eq!(target(drive).phase, ScsiPhase::BusFree);
    (data, status.data.unwrap())
}

fn command(drive: &mut CdDrive, disc: Option<&Disc>, cdb: &[u8]) -> (Vec<u8>, u8) {
    begin(drive, disc, cdb);
    reply(drive, disc)
}

#[test]
fn inquiry_media_change_sense_and_toc() {
    let disc = Disc::new();
    let mut drive = CdDrive::power_on();
    let (inquiry, status) = command(&mut drive, None, &[0x12, 0, 0, 0, 36, 0]);
    assert_eq!(status, 0);
    assert_eq!(&inquiry[8..], b"NEC     CD-ROM DRIVE:FX 1.0 ");
    assert_eq!(command(&mut drive, None, &[0; 6]).1, 2);
    drive.media_changed(false);
    assert_eq!(command(&mut drive, Some(&disc), &[0; 6]).1, 2);
    let (sense, status) = command(&mut drive, Some(&disc), &[3, 0, 0, 0, 1, 0]);
    assert_eq!(status, 0);
    assert_eq!(sense.len(), 18);
    assert_eq!([sense[2], sense[12]], [6, 0x28]);
    assert_eq!(command(&mut drive, Some(&disc), &[0; 6]).1, 0);
    let (toc, status) = command(&mut drive, Some(&disc), &[0x43, 2, 0, 0, 0, 0, 0, 0, 28, 0]);
    assert_eq!(status, 0);
    assert_eq!(&toc[..4], &[0, 26, 1, 2]);
    assert_eq!(&toc[12..20], &[0, 0x10, 2, 0, 0, 0, 2, 3]);
    assert_eq!(&toc[20..], &[0, 0x10, 0xaa, 0, 0, 0, 2, 5]);
}

#[test]
fn paced_read_and_restore_with_ack_held_mid_sector() {
    let disc = Disc::new();
    let mut drive = CdDrive::power_on();
    begin(&mut drive, Some(&disc), &[0x15, 16, 0, 0, 12, 0]);
    for data in [0, 0, 0, 8, 0x81, 0, 0, 0, 0, 0, 9, 20] {
        assert_eq!(
            byte(&mut drive, Some(&disc), Some(data)).phase,
            ScsiPhase::DataOut
        );
    }
    assert_eq!(reply(&mut drive, Some(&disc)).1, 0);
    begin(&mut drive, Some(&disc), &[8, 0, 0, 0, 1, 0]);
    for _ in 1..SECTOR_CLOCKS {
        drive.clock(Some(&disc)).unwrap();
    }
    assert_eq!(disc.reads.get(), 0);
    assert!(!target(&mut drive).req);
    drive.clock(Some(&disc)).unwrap();
    assert_eq!(target(&mut drive).data, Some(0x6d));
    let ack = ScsiInitiator {
        ack: true,
        ..ScsiInitiator::default()
    };
    assert!(!lines(&mut drive, Some(&disc), ack).req);

    let mut wire = Vec::new();
    drive.state().put(&mut Writer(&mut wire));
    let mut state = CdDrive::power_on().state();
    state.get(&mut wire.as_slice()).unwrap();
    let mut restored = CdDrive::power_on();
    restored.restore(state, drive.buffer()).unwrap();
    assert_eq!(lines(&mut restored, Some(&disc), ack), target(&mut drive));
    for dev in [&mut drive, &mut restored] {
        lines(dev, Some(&disc), ScsiInitiator::default());
    }
    let expected = reply(&mut drive, Some(&disc));
    assert_eq!(expected.0.len(), 2323);
    assert_eq!(expected.1, 0);
    assert_eq!(reply(&mut restored, Some(&disc)), expected);
    assert_eq!(disc.reads.get(), 1);
}

#[test]
fn audio_sample_subcode_pause_and_reset() {
    let disc = Disc::new();
    let mut drive = CdDrive::power_on();
    assert_eq!(
        command(&mut drive, Some(&disc), &[0x45, 0, 0, 0, 0, 3, 0, 0, 1, 0]).1,
        0
    );
    for _ in 0..487 {
        assert_eq!(drive.clock(Some(&disc)).unwrap(), DriveOutput::default());
    }
    let mut read = None;
    assert_eq!(
        drive
            .clock_with_sectors(Some(&disc), Some(&mut |sector| read = Some(sector)))
            .unwrap(),
        DriveOutput {
            pcm: Some([0x1234, -0x1234]),
            subcode: Some(0)
        }
    );
    assert_eq!(read, Some(SectorRead::Audio(3)));
    let mut restored = CdDrive::power_on();
    restored.restore(drive.state(), drive.buffer()).unwrap();
    let mut symbols = Vec::new();
    for _ in 0..3500 {
        let output = drive.clock(Some(&disc)).unwrap();
        assert_eq!(restored.clock(Some(&disc)).unwrap(), output);
        if let Some(symbol) = output.subcode {
            symbols.push(symbol);
        }
    }
    assert_eq!(symbols, [0x80]);
    assert_eq!(disc.reads.get(), 1);
    let (q, status) = command(&mut drive, Some(&disc), &[0xdd, 10, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(status, 0);
    assert_eq!(q, [0, 1, 2, 1, 0, 0, 0, 0, 2, 3]);
    assert_eq!(
        command(&mut drive, Some(&disc), &[0xda, 0, 0, 0, 0, 0, 0, 0, 0, 0]).1,
        0
    );
    assert_eq!(drive.clock(Some(&disc)).unwrap().pcm, Some([0; 2]));
    assert_eq!(drive.clock(Some(&disc)).unwrap().pcm, None);
    let reset = ScsiInitiator {
        rst: true,
        ..ScsiInitiator::default()
    };
    assert_eq!(
        lines(&mut drive, Some(&disc), reset).phase,
        ScsiPhase::BusFree
    );
    let (q, _) = command(&mut drive, Some(&disc), &[0xdd, 10, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(q, [3, 1, 2, 1, 0, 0, 0, 0, 2, 3]);
}
