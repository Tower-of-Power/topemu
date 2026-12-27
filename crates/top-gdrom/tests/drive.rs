// SPDX-License-Identifier: MPL-2.0
//! The drive against Sega's packet specification, on discs made here.
use top_disc::{CdMedia, CdSector, CdTrack, DiscType, LeadIn, open_gdi};
use top_gdrom::{GdRom, Identity, Motion, Register, Sense, Wait};
use top_state::{Pod, Put};

const DATA: u8 = 0x20;
const LEAD_OUT: u32 = 45_164;

/// Tracks 1 (data) and 2 (audio) of four frames; from frame 45,150 track 3
/// (data, eight frames) and track 4 (audio, six frames).
fn gdrom() -> CdMedia {
    let list = b"4\n1 0 4 2352 a 0\n2 4 0 2352 b 0\n3 45000 4 2048 c 0\n4 45008 0 2352 d 0\n";
    open_gdi(list, |name| {
        let (frames, size) = match name {
            "a" | "b" => (4, 2352),
            "c" => (8, 2048),
            _ => (6, 2352),
        };
        let mut bytes = Vec::new();
        for frame in 0..frames {
            let mut sector = vec![name.as_bytes()[0] + frame; size];
            if name == "a" {
                sector[15] = 1;
            }
            bytes.extend(sector);
        }
        Some(bytes)
    })
    .expect("disc")
}

/// One Mode 2 data track with form 1 in even frames and form 2 in odd ones.
fn mode2(xa: bool) -> CdMedia {
    let sectors = (0..160u8)
        .map(|frame| {
            let mut raw = [frame; 2352];
            raw[12..16].copy_from_slice(&[0xA0, 0xA1, 0xA2, 2]);
            raw[16..24].copy_from_slice(&[1, 2, frame % 2 * 0x20, 4, 1, 2, frame % 2 * 0x20, 4]);
            CdSector {
                raw,
                subcode: [frame; 96],
            }
        })
        .collect();
    let track = CdTrack {
        start: 0,
        index_one: 150,
        data: true,
    };
    CdMedia::new(Box::new([track]), 160)
        .and_then(|media| media.with_sectors(sectors))
        .expect("disc")
        .with_lead_in(LeadIn {
            disc_type: xa.then_some(DiscType::Xa),
            wobble: None,
        })
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

struct Rig {
    drive: GdRom,
    media: CdMedia,
}

/// What a packet ended with: its data, and the sense key of the error.
type Outcome = (Vec<u8>, u8);

impl Rig {
    /// A drive that has spun up and has reported its unit attention.
    fn ready(media: CdMedia) -> Self {
        let mut rig = Self {
            drive: GdRom::new(Identity::BLANK, Some(&media)),
            media,
        };
        rig.elapse();
        rig.drive.settle(Some(&rig.media));
        assert_eq!(rig.packet(&[0]).1, 6);
        assert_eq!(rig.sense(), Sense::LID_CLOSED);
        assert_eq!(rig.packet(&[0]).1, 0);
        rig
    }

    fn elapse(&mut self) {
        self.drive.elapse(Some(&self.media)).expect("frame");
    }

    fn status(&mut self) -> u16 {
        self.drive.read(Register::AlternateStatus)
    }

    fn reason(&mut self) -> u16 {
        self.drive.read(Register::ReasonCount)
    }

    fn count(&mut self) -> u16 {
        self.drive.read(Register::ByteCountLow) | self.drive.read(Register::ByteCountHigh) << 8
    }

    fn limit(&mut self, bytes: u16) {
        self.drive.write(Register::ByteCountLow, bytes & 0xFF);
        self.drive.write(Register::ByteCountHigh, bytes >> 8);
    }

    /// Steps 2 to 6 of the packet flow: up to the busy drive.
    fn send(&mut self, start: &[u8]) {
        let mut packet = [0; 12];
        packet[..start.len()].copy_from_slice(start);
        self.drive.write(Register::StatusCommand, 0xA0);
        assert_eq!(self.status() & 0x80, 0x80);
        self.elapse();
        assert_eq!(self.status() & 0x88, 0x08);
        assert_eq!(self.reason(), 1);
        assert!(!self.drive.interrupt());
        for pair in packet.chunks(2) {
            assert_eq!(self.status() & 0x88, 0x08);
            let word = u16::from_le_bytes([pair[0], pair[1]]);
            self.drive.write(Register::Data, word);
        }
        assert_eq!(self.status() & 0x88, 0x80);
        assert_eq!(self.drive.wait(), Some(Wait::Packet));
    }

    /// Follows a packet to its end, reading by PIO.
    fn receive(&mut self) -> Outcome {
        let mut data = Vec::new();
        loop {
            while self.drive.wait().is_some() {
                assert!(!self.drive.interrupt());
                self.elapse();
            }
            assert!(self.drive.interrupt());
            let status = self.drive.read(Register::StatusCommand);
            assert!(!self.drive.interrupt());
            if status & 8 == 0 {
                assert_eq!(self.reason(), 3);
                let error = self.drive.read(Register::ErrorFeatures);
                assert_eq!(status & 1 != 0, error != 0);
                return (data, u8::try_from(error >> 4).unwrap());
            }
            assert_eq!(self.reason(), 2);
            let count = self.count();
            for at in 0..count.div_ceil(2) {
                let bytes = self.drive.read(Register::Data).to_le_bytes();
                data.extend(&bytes[..usize::from((count - at * 2).min(2))]);
            }
        }
    }

    fn packet(&mut self, start: &[u8]) -> Outcome {
        self.send(start);
        self.receive()
    }

    /// The data of a packet that must succeed.
    fn reply(&mut self, start: &[u8]) -> Vec<u8> {
        let (data, key) = self.packet(start);
        assert_eq!(key, 0, "{start:02X?}");
        data
    }

    fn sense(&mut self) -> Sense {
        let block = self.reply(&[0x13, 0, 0, 0, 10]);
        assert_eq!((block[0], block.len()), (0xF0, 10));
        Sense {
            key: block[2],
            code: block[8],
            qualifier: block[9],
        }
    }

    /// The sense of a packet that must fail.
    fn refused(&mut self, start: &[u8]) -> Sense {
        let (data, key) = self.packet(start);
        assert!(data.is_empty());
        let sense = self.sense();
        assert_eq!(sense.key, key);
        sense
    }

    fn settle(&mut self) {
        self.drive.settle(Some(&self.media));
    }

    /// Drive status and position from the status packet.
    fn place(&mut self) -> (u8, u32) {
        let block = self.reply(&[0x10, 0, 0, 0, 10]);
        let fad = u32::from_be_bytes([0, block[5], block[6], block[7]]);
        (block[0], fad)
    }

    fn play_frame(&mut self) -> u8 {
        let mut out = [0xEE; 2352];
        self.drive
            .play_frame(Some(&self.media), &mut out)
            .expect("frame");
        assert!(out.iter().all(|byte| *byte == out[0]));
        out[0]
    }
}

/// Byte 1 and the addresses of a read packet.
fn read(select: u8, fad: u32, sectors: u8) -> [u8; 11] {
    let [_, a, b, c] = fad.to_be_bytes();
    [0x30, select, a, b, c, 0, 0, 0, 0, 0, sectors]
}

fn play(start: u32, end: u32, repeat: u8) -> [u8; 11] {
    let mut packet = [0; 11];
    packet[..2].copy_from_slice(&[0x20, 1]);
    packet[2..5].copy_from_slice(&start.to_be_bytes()[1..]);
    packet[6] = repeat;
    packet[8..].copy_from_slice(&end.to_be_bytes()[1..]);
    packet
}

#[test]
fn power_on_spins_up_and_reports_the_disc_once() {
    let media = gdrom();
    let mut drive = GdRom::new(Identity::BLANK, Some(&media));
    assert_eq!(drive.wait(), Some(Wait::Reset));
    assert_eq!(drive.read(Register::StatusCommand), 0x80);
    drive.elapse(Some(&media)).unwrap();
    assert_eq!(drive.read(Register::StatusCommand), 0);
    assert_eq!(drive.read(Register::ErrorFeatures), 1);
    assert_eq!(drive.read(Register::ByteCountHigh), 0xEB);
    assert_eq!(drive.motion(), Some(Motion::Load));
    let mut rig = Rig { drive, media };
    assert_eq!(rig.refused(&[0]), Sense::BUSY);
    rig.settle();
    assert_eq!(rig.drive.read(Register::SectorNumber), 0x81);
    assert_eq!(rig.refused(&[0]), Sense::LID_CLOSED);
    rig.reply(&[0]);
    // Paused at 10 minutes and 2 seconds.
    assert_eq!(rig.place(), (1, 45_150));
}

#[test]
fn an_empty_drive() {
    let mut drive = GdRom::new(Identity::BLANK, None);
    drive.elapse(None).unwrap();
    assert_eq!(drive.motion(), None);
    assert_eq!(drive.read(Register::SectorNumber), 0x07);
    let mut rig = Rig {
        drive,
        media: gdrom(),
    };
    assert_eq!(rig.refused(&[0]), Sense::WAS_RESET);
    assert_eq!(rig.refused(&read(DATA, 45_150, 1)), Sense::NO_DISC);
    assert_eq!(rig.place(), (7, 150));
}

#[test]
fn ata_commands_without_a_packet() {
    let mut rig = Rig::ready(gdrom());
    // Diagnostic.
    rig.drive.write(Register::StatusCommand, 0x90);
    rig.elapse();
    assert!(rig.drive.interrupt());
    assert_eq!(rig.drive.read(Register::ErrorFeatures), 1);
    // The alternate status does not acknowledge, the status does.
    assert_eq!(rig.status(), 0x50);
    assert!(rig.drive.interrupt());
    assert_eq!(rig.drive.read(Register::StatusCommand), 0x50);
    assert!(!rig.drive.interrupt());
    // Set features: multi-word DMA mode 2 is accepted, a reserved mode and
    // another feature are not.
    for (features, mode, status) in [(0x83, 0x22, 0x50), (0x83, 0x18, 0x51), (0x02, 0x22, 0x51)] {
        rig.drive.write(Register::ErrorFeatures, features);
        rig.drive.write(Register::ReasonCount, mode);
        rig.drive.write(Register::StatusCommand, 0xEF);
        rig.elapse();
        assert_eq!(rig.drive.read(Register::StatusCommand), status);
    }
    // An unknown command and no operation report an abort.
    for command in [0x20, 0x00] {
        rig.drive.write(Register::StatusCommand, command);
        rig.elapse();
        assert_eq!(rig.drive.read(Register::ErrorFeatures), 4);
        assert_eq!(rig.drive.read(Register::StatusCommand), 0x51);
    }
}

#[test]
fn identify_device_is_one_block() {
    let mut device = [0; 80];
    for (value, byte) in (0..).zip(&mut device) {
        *byte = value;
    }
    let mut rig = Rig::ready(gdrom());
    rig.drive = GdRom::new(
        Identity {
            device,
            ..Identity::BLANK
        },
        None,
    );
    rig.elapse();
    rig.drive.write(Register::StatusCommand, 0xA1);
    rig.elapse();
    assert_eq!(rig.count(), 80);
    assert!(rig.drive.interrupt());
    assert_eq!(rig.drive.read(Register::StatusCommand) & 8, 8);
    for pair in device.chunks(2) {
        let word = u16::from_le_bytes([pair[0], pair[1]]);
        assert_eq!(rig.drive.read(Register::Data), word);
    }
    assert_eq!(rig.status() & 0x88, 0);
    assert!(!rig.drive.interrupt());
    assert_eq!(rig.drive.wait(), None);
}

#[test]
fn a_busy_drive_takes_only_reset_and_no_operation() {
    let mut rig = Rig::ready(gdrom());
    rig.send(&read(DATA, 45_150, 4));
    rig.elapse();
    assert!(matches!(rig.drive.wait(), Some(Wait::Sector { .. })));
    rig.drive.write(Register::StatusCommand, 0x90);
    assert!(matches!(rig.drive.wait(), Some(Wait::Sector { .. })));
    rig.drive.write(Register::StatusCommand, 0x00);
    rig.elapse();
    assert_eq!(rig.drive.read(Register::ErrorFeatures), 4);
    assert_eq!(rig.drive.wait(), None);
    assert_eq!(rig.place(), (1, 45_150));

    rig.reply(&[0x21, 3]);
    assert_eq!(rig.place().0, 2);
    rig.drive.write(Register::DriveSelect, 0x0A);
    rig.send(&read(DATA, 45_150, 4));
    rig.drive.write(Register::StatusCommand, 0x08);
    assert_eq!(rig.drive.wait(), Some(Wait::Reset));
    rig.elapse();
    assert!(!rig.drive.interrupt());
    assert_eq!(rig.drive.read(Register::DriveSelect), 0x0A);
    // A stopped disc starts to turn.
    assert_eq!(rig.drive.motion(), Some(Motion::Load));
    rig.settle();
    assert_eq!(rig.refused(&[0]), Sense::WAS_RESET);
    rig.reply(&[0]);
}

#[test]
fn mode_block_defaults_and_changes() {
    let mut rig = Rig::ready(gdrom());
    let block = rig.reply(&[0x11, 0, 0, 0, 32]);
    assert_eq!(block[..10], [0, 0, 0, 0, 0, 0xB4, 0x19, 0, 0, 8]);
    assert_eq!(block[10..], [b' '; 22]);
    assert_eq!(rig.reply(&[0x11, 0, 4, 0, 2]), [0, 0xB4]);
    assert!(rig.reply(&[0x11, 0, 0, 0, 0]).is_empty());
    assert_eq!(rig.reply(&[0x11, 0, 30, 0, 200]).len(), 2);
    assert_eq!(rig.refused(&[0x11, 0, 1, 0, 2]), Sense::INVALID_PARAMETER);

    let set = |rig: &mut Rig, offset: u8, data: &[u8]| {
        // The register still holds the size of the last block.
        rig.limit(0);
        rig.send(&[0x12, 0, offset, 0, u8::try_from(data.len()).unwrap()]);
        rig.elapse();
        assert!(rig.drive.interrupt());
        // The status register acknowledges the interrupt.
        assert_eq!(rig.drive.read(Register::StatusCommand) & 0x88, 8);
        assert_eq!(rig.reason(), 0);
        assert_eq!(usize::from(rig.count()), data.len());
        for pair in data.chunks(2) {
            let word = u16::from_le_bytes([pair[0], pair[1]]);
            rig.drive.write(Register::Data, word);
        }
        rig.receive().1
    };
    // Reserved bytes and bits stay zero, the texts stay as they are.
    assert_eq!(
        set(&mut rig, 2, &[3, 9, 1, 2, 0xFF, 9, 9, 5, 0x41, 0x41]),
        0
    );
    let block = rig.reply(&[0x11, 0, 0, 0, 32]);
    assert_eq!(block[..10], [0, 0, 3, 0, 1, 2, 0x39, 0, 0, 5]);
    assert_eq!(block[10..], [b' '; 22]);
    assert_eq!(rig.drive.read_speed(), 3);
    // A speed the drive does not have changes nothing.
    assert_eq!(set(&mut rig, 2, &[8, 0, 0, 0]), 5);
    assert_eq!(rig.reply(&[0x11, 0, 2, 0, 4]), [3, 0, 1, 2]);
    // The new standby time runs in pause and stops the disc.
    assert_eq!(rig.drive.motion(), Some(Motion::Idle { seconds: 0x102 }));
    rig.settle();
    assert_eq!(rig.place(), (2, 150));
    assert_eq!(rig.drive.motion(), None);
}

#[test]
fn table_of_contents_of_both_areas() {
    let mut rig = Rig::ready(gdrom());
    let low = rig.reply(&[0x14, 0, 0, 0x01, 0x98]);
    let high = rig.reply(&[0x14, 1, 0, 0x01, 0x98]);
    assert_eq!((low.len(), high.len()), (408, 408));
    assert_eq!(low[..8], [0x41, 0, 0, 150, 0x01, 0, 0, 154]);
    assert!(low[8..396].iter().all(|byte| *byte == 0xFF));
    // First track 1, last track 2, lead-out at 158.
    assert_eq!(low[396..], [0x41, 1, 0, 0, 0x01, 2, 0, 0, 0x01, 0, 0, 158]);
    assert!(high[..8].iter().all(|byte| *byte == 0xFF));
    // 45,150 is 00B05E, 45,158 is 00B066 and 45,164 is 00B06C.
    assert_eq!(high[8..16], [0x41, 0, 0xB0, 0x5E, 0x01, 0, 0xB0, 0x66]);
    assert_eq!(
        high[396..],
        [0x41, 3, 0, 0, 0x01, 4, 0, 0, 0x01, 0, 0xB0, 0x6C]
    );
    assert_eq!(rig.reply(&[0x14, 1, 0, 0, 12]), high[..12]);

    let mut cd = Rig::ready(mode2(true));
    assert_eq!(cd.drive.read(Register::SectorNumber), 0x21);
    assert_eq!(cd.refused(&[0x14, 1, 0, 1, 0x98]), Sense::WRONG_MEDIA);
    assert_eq!(cd.reply(&[0x14, 0, 0, 0, 4]), [0x41, 0, 0, 150]);
}

#[test]
fn sessions() {
    let mut rig = Rig::ready(gdrom());
    assert_eq!(rig.reply(&[0x15, 0, 0, 0, 6]), [1, 0, 2, 0, 0xB0, 0x6C]);
    assert_eq!(rig.reply(&[0x15, 0, 2, 0, 6]), [1, 0, 3, 0, 0xB0, 0x5E]);
    assert_eq!(rig.refused(&[0x15, 0, 3, 0, 6]), Sense::INVALID_PARAMETER);
}

#[test]
fn read_by_pio_in_blocks() {
    let mut rig = Rig::ready(gdrom());
    rig.limit(512);
    rig.send(&read(DATA, 45_151, 2));
    // The byte count is looked at now, not when the command was written.
    rig.limit(1501);
    rig.elapse();
    assert_eq!(
        rig.drive.wait(),
        Some(Wait::Sector {
            from: 45_150,
            to: 45_151,
            spin_up: false
        })
    );
    rig.elapse();
    assert_eq!(rig.count(), 1500);
    let (data, key) = rig.receive();
    assert_eq!((data.len(), key), (4096, 0));
    assert!(data[..2048].iter().all(|byte| *byte == b'c' + 1));
    assert!(data[2048..].iter().all(|byte| *byte == b'c' + 2));
    assert_eq!(rig.place(), (1, 45_153));
    // The same by time: 10 minutes, 2 seconds and 1 frame.
    rig.limit(0);
    let packet = [0x30, DATA | 1, 10, 2, 1, 0, 0, 0, 0, 0, 1];
    assert_eq!(rig.reply(&packet), data[..2048]);
    assert!(rig.reply(&read(DATA, 45_151, 0)).is_empty());
}

#[test]
fn read_by_dma() {
    let mut rig = Rig::ready(gdrom());
    rig.drive.write(Register::ErrorFeatures, 1);
    rig.send(&read(DATA, 45_150, 2));
    rig.elapse();
    for sector in 0..2 {
        assert_eq!(rig.drive.dma_ready(), 0);
        rig.elapse();
        assert_eq!(rig.drive.dma_ready(), 2048);
        assert!(!rig.drive.interrupt());
        let mut data = [0; 1500];
        assert_eq!(rig.drive.dma_read(&mut data), 1500);
        assert!(data.iter().all(|byte| *byte == b'c' + sector));
        assert_eq!(rig.drive.dma_read(&mut data), 548);
    }
    assert_eq!(rig.drive.wait(), Some(Wait::Status));
    assert_eq!(rig.receive(), (Vec::new(), 0));
    // Other packets answer by PIO whatever the features say.
    assert_eq!(rig.reply(&[0x10, 0, 0, 0, 10]).len(), 10);
}

#[test]
fn read_addresses_and_types_are_checked() {
    let mut rig = Rig::ready(gdrom());
    for fad in [149, LEAD_OUT] {
        assert_eq!(rig.refused(&read(DATA, fad, 1)), Sense::INVALID_ADDRESS);
    }
    // Between the two areas there are no sectors.
    assert_eq!(rig.refused(&read(DATA, 1000, 1)), Sense::NOT_LOCATED);
    // Audio is refused as Mode 1, and is whole whatever the parts say.
    assert_eq!(rig.refused(&read(DATA | 4, 154, 1)), Sense::WRONG_MODE);
    assert_eq!(rig.reply(&read(2, 154, 1)), [b'b'; 2352]);
    // The read runs into the audio track after one good sector.
    let (data, key) = rig.packet(&read(DATA | 4, 45_157, 2));
    assert_eq!((data.len(), key), (2048, 5));
    let block = rig.reply(&[0x13, 0, 0, 0, 10]);
    assert_eq!(block[4..], [0, 0, 0xB0, 0x66, 0x64, 0]);
    // The error is gone with the packet that read it.
    assert_eq!(rig.sense(), Sense::NONE);
}

#[test]
fn parts_of_a_sector() {
    let mut rig = Rig::ready(gdrom());
    assert_eq!(rig.reply(&read(0xA0, 45_150, 1)).len(), 2052);
    assert_eq!(rig.reply(&read(0x80, 45_150, 1)), [0x10, 0x02, 0x00, 1]);
    assert_eq!(rig.reply(&read(0x10, 45_150, 1)).len(), 2352);
    assert_eq!(rig.refused(&read(0, 45_150, 1)), Sense::INVALID_FIELD);

    let mut xa = Rig::ready(mode2(true));
    // Forms by the sector, by type, and as whole Mode 2.
    assert_eq!(xa.reply(&read(DATA, 150, 2)).len(), 2048 + 2324);
    assert_eq!(xa.reply(&read(DATA | 8, 152, 1)), [152; 2048]);
    assert_eq!(xa.reply(&read(DATA | 0xA, 151, 1)), [151; 2324]);
    assert_eq!(xa.refused(&read(DATA | 8, 151, 1)), Sense::WRONG_MODE);
    let whole = xa.reply(&read(DATA | 6, 150, 1));
    assert_eq!((whole.len(), whole[..4].to_vec()), (2336, vec![1, 2, 0, 4]));
    assert_eq!(xa.refused(&read(DATA | 0xC, 150, 1)), Sense::WRONG_MODE);
    // The subheader lies between header and data.
    assert_eq!(xa.refused(&read(0xA0, 150, 1)), Sense::INVALID_FIELD);
    assert_eq!(xa.reply(&read(0xE0, 150, 1)).len(), 4 + 8 + 2048);
    assert_eq!(xa.reply(&read(0x40, 151, 1)), [1, 2, 32, 4, 1, 2, 32, 4]);

    let mut plain = Rig::ready(mode2(false));
    assert_eq!(plain.reply(&read(DATA | 0xC, 150, 1)).len(), 2336);
    assert_eq!(plain.refused(&read(DATA, 150, 1)), Sense::WRONG_MODE);
}

#[test]
fn second_read_packet_moves_on_to_the_next_address() {
    let mut rig = Rig::ready(gdrom());
    let packet = [0x31, DATA, 0, 0xB0, 0x5E, 0, 0, 1, 0, 0xB0, 0x64];
    assert_eq!(rig.reply(&packet).len(), 2048);
    assert_eq!(
        rig.drive.motion(),
        Some(Motion::Seek {
            from: 45_151,
            to: 45_156,
            spin_up: false
        })
    );
    rig.settle();
    assert_eq!(rig.place(), (1, 45_156));
    let packet = [0x31, DATA, 0, 0xB0, 0x5E, 0, 0, 1, 0, 0, 0];
    assert_eq!(rig.refused(&packet), Sense::INVALID_ADDRESS);
}

#[test]
fn play_repeats_and_ends() {
    let mut rig = Rig::ready(gdrom());
    // Going on and scanning need a range first.
    assert_eq!(rig.refused(&[0x20, 7]), Sense::INVALID_FIELD);
    assert_eq!(rig.refused(&[0x22]), Sense::INVALID_FIELD);
    rig.reply(&play(45_158, 45_160, 1));
    assert_eq!(rig.status() & 0x10, 0);
    assert_eq!(rig.place(), (4, 45_150));
    assert!(!rig.drive.is_playing());
    rig.settle();
    assert_eq!(rig.status() & 0x10, 0x10);
    assert_eq!(rig.play_frame(), b'd');
    // Position: control, track, index, and one repeat left.
    let block = rig.reply(&[0x10, 0, 0, 0, 10]);
    assert_eq!(block, [3, 0x81, 0x01, 4, 1, 0, 0xB0, 0x67, 0, 0]);
    assert_eq!(rig.play_frame(), b'd' + 1);
    rig.settle();
    assert_eq!(rig.place(), (3, 45_158));
    // Pause, and go on from there.
    rig.play_frame();
    rig.reply(&[0x21, 4]);
    assert_eq!(rig.reply(&[0x40, 1, 0, 0, 2]), [0, 0x12]);
    assert_eq!(rig.play_frame(), 0);
    rig.reply(&[0x20, 7]);
    rig.settle();
    assert_eq!(rig.play_frame(), b'd' + 1);
    assert_eq!(rig.place().0, 1);
    // The end is reported once.
    assert_eq!(rig.reply(&[0x40, 1, 0, 0, 2]), [0, 0x13]);
    assert_eq!(rig.reply(&[0x40, 1, 0, 0, 2]), [0, 0x15]);

    // At the lead-out playing stops, repeats or not.
    rig.reply(&play(LEAD_OUT - 1, 0, 15));
    rig.settle();
    assert_eq!(rig.play_frame(), b'd' + 5);
    assert_eq!(rig.place(), (1, LEAD_OUT - 1));
    // Between the areas playing starts at the next program area, and data
    // is silent.
    rig.reply(&play(1000, 0, 0));
    rig.settle();
    assert_eq!(rig.place(), (3, 45_150));
    assert_eq!(rig.play_frame(), 0);
}

#[test]
fn scan_moves_in_steps_until_an_edge() {
    let mut rig = Rig::ready(gdrom());
    rig.reply(&play(45_150, 0, 0));
    rig.settle();
    rig.reply(&[0x22, 0, 0, 4]);
    rig.play_frame();
    assert_eq!(rig.place(), (5, 45_155));
    rig.reply(&[0x22, 0, 1, 0]);
    rig.play_frame();
    assert_eq!(rig.place(), (5, 45_153));
    rig.reply(&[0x22, 0, 0, 10]);
    rig.play_frame();
    assert_eq!(rig.place(), (1, LEAD_OUT - 1));
}

#[test]
fn subcode_replies() {
    let mut rig = Rig::ready(gdrom());
    rig.reply(&[0x21, 1, 0, 0xB0, 0x68]);
    rig.settle();
    let q = rig.reply(&[0x40, 1, 0, 0, 100]);
    assert_eq!(q, [0, 0x15, 0, 14, 0x01, 4, 1, 0, 0, 2, 0, 0, 0xB0, 0x68]);
    let code = rig.reply(&[0x40, 3, 0, 0, 100]);
    assert_eq!((code.len(), code[3], code[4], code[8]), (24, 24, 3, 0));
    assert_eq!(rig.refused(&[0x40, 4, 0, 0, 4]), Sense::INVALID_PARAMETER);

    let mut cd = Rig::ready(mode2(true));
    let all = cd.reply(&[0x40, 0, 0, 0, 100]);
    assert_eq!(all[..4], [0, 0x15, 0, 100]);
    assert_eq!(all[4..], [150; 96]);
}

#[test]
fn stop_and_read_again() {
    let mut rig = Rig::ready(gdrom());
    rig.reply(&[0x21, 3]);
    assert_eq!(rig.place(), (2, 150));
    rig.send(&read(DATA, 45_150, 1));
    rig.elapse();
    let wait = Wait::Sector {
        from: 150,
        to: 45_150,
        spin_up: true,
    };
    assert_eq!(rig.drive.wait(), Some(wait));
    assert_eq!(rig.receive().0.len(), 2048);
    assert_eq!(rig.place(), (1, 45_151));
}

#[test]
fn lid() {
    let mut rig = Rig::ready(gdrom());
    rig.reply(&[0x16]);
    assert_eq!((rig.place().0, rig.drive.motion()), (0, None));
    assert_eq!(rig.refused(&[0]), Sense::BUSY);
    rig.drive.open_lid();
    assert_eq!(rig.place(), (6, 150));
    assert_eq!(rig.refused(&[0]), Sense::NO_DISC);
    rig.media = mode2(true);
    rig.drive.close_lid(true);
    rig.settle();
    assert_eq!(rig.drive.read(Register::SectorNumber), 0x21);
    assert_eq!(rig.refused(&[0]), Sense::LID_CLOSED);
    assert_eq!(rig.reply(&[0x14, 0, 0, 0, 4]), [0x41, 0, 0, 150]);

    // Opened during a read, and closed again before the next sector.
    rig.send(&read(DATA, 150, 4));
    rig.elapse();
    rig.elapse();
    rig.drive.open_lid();
    rig.drive.close_lid(true);
    let (data, key) = rig.receive();
    assert_eq!((data.len(), key), (2048, 2));
    assert_eq!(rig.drive.motion(), Some(Motion::Load));
}

#[test]
fn the_disc_check_tells_discs_apart() {
    let rows = [
        (gdrom(), 1, 0x1F),
        (mode2(true), 1, 0x1F),
        (mode2(false), 2, 0),
    ];
    for (media, status, expected_byte) in rows {
        let mut rig = Rig::ready(media);
        assert!(rig.reply(&[0x70, 0x1F]).is_empty());
        assert_eq!(rig.place().0, 1);
        let reply = rig.reply(&[0x71, 0x1F]);
        assert_eq!(reply.len(), 1012);
        // Boot ROM record decoder: byte 1 is record length L, byte L - 1 is the decoded byte.
        let record_len = usize::from(reply[1]);
        assert!(record_len >= 2 && record_len <= reply.len());
        assert_eq!(reply[record_len - 1], expected_byte);
        assert_eq!(rig.place().0, status);
    }
}

#[test]
fn unknown_packets_are_refused() {
    let mut rig = Rig::ready(gdrom());
    for code in [0x01, 0x32, 0x72, 0xFF] {
        assert_eq!(rig.refused(&[code]), Sense::UNSUPPORTED);
    }
}

#[test]
fn a_saved_drive_goes_on_in_the_middle_of_a_block() {
    let mut rig = Rig::ready(gdrom());
    rig.limit(1000);
    rig.send(&read(DATA, 45_150, 2));
    rig.elapse();
    rig.elapse();
    assert_eq!(rig.drive.read(Register::StatusCommand) & 8, 8);
    for _ in 0..123 {
        rig.drive.read(Register::Data);
    }
    let mut bytes = Bytes(Vec::new());
    rig.drive.state().put(&mut bytes);
    let mut state = *GdRom::new(Identity::BLANK, None).state();
    state.get(&mut bytes.0.as_slice()).unwrap();
    let mut other = Rig {
        drive: GdRom::new(Identity::BLANK, None),
        media: gdrom(),
    };
    other.drive.restore(&state).unwrap();
    assert_eq!(other.drive.state(), rig.drive.state());
    let mut rest = Vec::new();
    for rig in [&mut rig, &mut other] {
        let mut words = Vec::new();
        while rig.status() & 8 != 0 {
            words.push(rig.drive.read(Register::Data));
        }
        rest.push((words, rig.receive()));
    }
    assert_eq!(rest[0], rest[1]);
    assert_eq!(rest[0].0.len(), 500 - 123);
}

#[test]
fn observed_writes_report_only_submitted_packets_and_distinguish_busy_exceptions() {
    use top_gdrom::Submission;

    let mut drive = GdRom::new(Identity::BLANK, None);
    let ata = |opcode, accepted| Some(Submission::Ata { opcode, accepted });
    assert_eq!(
        drive.write_observed(Register::StatusCommand, 0),
        ata(0, false)
    );
    drive.elapse(None).unwrap();
    assert_eq!(
        drive.write_observed(Register::StatusCommand, 0xA0),
        ata(0xA0, true)
    );
    drive.elapse(None).unwrap();
    for word in 0..5 {
        assert_eq!(drive.write_observed(Register::Data, word), None);
    }
    // Abort before the final word, then submit a fresh packet.
    assert_eq!(
        drive.write_observed(Register::StatusCommand, 8),
        ata(8, true)
    );
    assert_eq!(drive.write_observed(Register::Data, 0xFFFF), None);
    drive.elapse(None).unwrap();
    drive.write(Register::StatusCommand, 0xA0);
    drive.elapse(None).unwrap();
    for _ in 0..5 {
        drive.write(Register::Data, 0x4241);
    }
    assert_eq!(
        drive.write_observed(Register::Data, 0x4443),
        Some(Submission::Packet(*b"ABABABABABCD"))
    );
    assert_eq!(drive.write_observed(Register::Data, 0), None);
    assert_eq!(
        drive.write_observed(Register::StatusCommand, 0x90),
        ata(0x90, false)
    );
    assert_eq!(
        drive.write_observed(Register::StatusCommand, 0),
        ata(0, true)
    );
    assert_eq!(drive.wait(), Some(Wait::Command));
}
