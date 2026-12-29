// SPDX-License-Identifier: MPL-2.0
//! Synthetic-disc mechanical and transfer timing tests for GD-08 (U-5261).

use std::sync::Arc;

use top_disc::{
    CdMedia, CdTrack, Frame, FrameSource, MediaFault, SectorKind, gdi_layout, parse_gdi,
};
use top_gdrom::regs::{
    DiscFormat, DriveStatus, ERROR_ABRT, FEATURES_DMA, STATUS_BSY, STATUS_CHECK, STATUS_DRQ,
    STATUS_DSC,
};
use top_gdrom::timing::{
    self, DENSITY_SWITCH_NS, DMA_BURST_MWDMA0_NS, DMA_BURST_MWDMA1_NS, DMA_BURST_MWDMA2_NS,
    DMA_BURST_SWDMA0_NS, DMA_BURST_SWDMA2_NS, HEAD_SETTLE_NS, MAX_TRAVEL_NS, NANOS_PER_SECOND,
    PACKET_NS, PHASE_HANDOFF_NS, RESET_NS, SPIN_UP_LOAD_NS, SPIN_UP_WAKE_NS, ZERO_SEEK_SETTLE_NS,
};
use top_gdrom::{
    DriveState, GdRom, HIGH_DENSITY_START_FAD, Identity, Motion, Register, Sense, Wait,
};
use top_state::{Pod, Put};

const DATA: u8 = 0x20;
const MS: u64 = 1_000_000;

/// Zero-allocation deterministic frame source for synthetic GD-ROM and CD tests.
struct SynthSource {
    audio_range: Option<(u32, u32)>,
    tag: u8,
}

impl FrameSource for SynthSource {
    fn identity(&self) -> [u8; 32] {
        [self.tag; 32]
    }

    fn media_digest(&self) -> [u8; 32] {
        [self.tag ^ 0x5A; 32]
    }

    fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        let fill = frame.to_le_bytes()[0] ^ frame.to_le_bytes()[1];
        let is_audio = self
            .audio_range
            .is_some_and(|(start, end)| (start..end).contains(&frame));
        if is_audio {
            out.kind = SectorKind::Audio;
            out.raw.fill(fill);
        } else {
            out.kind = SectorKind::Mode1;
            out.raw.fill(0);
            out.raw[15] = 1;
            out.raw[16..2064].fill(fill);
        }
        out.subcode.fill(0);
        Ok(())
    }
}

/// Full-capacity synthetic GD-ROM: single-density tracks 1–2 (`150..750`) and
/// high-density track 3 (`45,150..549,300`).
fn full_gdrom() -> CdMedia {
    let list = b"3\n1 0 4 2048 low.bin 0\n2 450 0 2352 audio.raw 0\n3 45000 4 2048 high.bin 0\n";
    let tracks = parse_gdi(list).expect("gdi");
    let source = SynthSource {
        audio_range: Some((600, 750)),
        tag: 0x11,
    };
    gdi_layout(&tracks, &[450, 150, 504_150])
        .expect("layout")
        .with_frame_source(Arc::new(source))
        .expect("source")
}

/// Synthetic single-density CD-ROM extending past FAD `45,150` (`150..100,000`).
fn long_cdrom() -> CdMedia {
    let track = CdTrack {
        start: 0,
        index_one: 150,
        data: true,
    };
    let source = SynthSource {
        audio_range: None,
        tag: 0x22,
    };
    CdMedia::new(Box::new([track]), 100_000)
        .expect("cd")
        .with_frame_source(Arc::new(source))
        .expect("source")
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

/// Deterministic nanosecond scheduler driving a single [`GdRom`].
struct TimedRig {
    drive: GdRom,
    media: CdMedia,
    now_ns: u64,
    wait_due: Option<u64>,
    motion_due: Option<u64>,
    last_wait: Option<Wait>,
    last_motion: Option<Motion>,
}

impl TimedRig {
    fn power_on(media: CdMedia) -> Self {
        let drive = GdRom::new(Identity::RETAIL, Some(&media));
        let mut rig = Self {
            drive,
            media,
            now_ns: 0,
            wait_due: None,
            motion_due: None,
            last_wait: None,
            last_motion: None,
        };
        rig.sync();
        rig
    }

    fn ready(media: CdMedia) -> Self {
        let mut rig = Self::power_on(media);
        rig.advance_ns(SPIN_UP_LOAD_NS);
        // Clear initial unit attention (LID_CLOSED).
        assert_eq!(rig.packet_pio(&[0]).1, 6);
        assert_eq!(rig.sense(), Sense::LID_CLOSED);
        assert_eq!(rig.packet_pio(&[0]).1, 0);
        rig.drive.write(Register::ByteCountLow, 0);
        rig.drive.write(Register::ByteCountHigh, 0);
        rig
    }

    fn sync(&mut self) {
        let wait = self.drive.wait();
        if wait != self.last_wait {
            self.last_wait = wait;
            self.wait_due = None;
        }
        match self.drive.wait_duration_ns() {
            Some(dur) => {
                self.wait_due.get_or_insert(self.now_ns + dur);
            }
            None => self.wait_due = None,
        }
        let motion = self.drive.motion();
        if motion != self.last_motion {
            self.last_motion = motion;
            self.motion_due = None;
        }
        match self.drive.motion_duration_ns() {
            Some(dur) => {
                self.motion_due.get_or_insert(self.now_ns + dur);
            }
            None => self.motion_due = None,
        }
    }

    fn advance_ns(&mut self, delta: u64) {
        let target = self.now_ns + delta;
        loop {
            let next = [self.wait_due, self.motion_due].into_iter().flatten().min();
            let Some(at) = next.filter(|&at| at <= target) else {
                self.now_ns = target;
                return;
            };
            self.now_ns = at;
            if self.wait_due == Some(at) {
                self.wait_due = None;
                self.drive.elapse(Some(&self.media)).expect("elapse");
            }
            if self.motion_due == Some(at) {
                self.motion_due = None;
                self.drive.settle(Some(&self.media));
            }
            self.sync();
        }
    }

    fn step_wait(&mut self) -> u64 {
        let due = self.wait_due.expect("pending wait");
        let delta = due - self.now_ns;
        self.advance_ns(delta);
        delta
    }

    fn status(&mut self) -> u8 {
        u8::try_from(self.drive.read(Register::AlternateStatus)).expect("status byte")
    }

    fn read_status(&mut self) -> u8 {
        u8::try_from(self.drive.read(Register::StatusCommand)).expect("status byte")
    }

    fn sector_number(&mut self) -> u8 {
        u8::try_from(self.drive.read(Register::SectorNumber)).expect("sector number")
    }

    fn send_packet(&mut self, start: &[u8]) {
        let mut packet = [0; 12];
        packet[..start.len()].copy_from_slice(start);
        self.drive.write(Register::StatusCommand, 0xA0);
        self.sync();
        assert_eq!(self.status() & STATUS_BSY, STATUS_BSY);
        assert_eq!(self.step_wait(), PHASE_HANDOFF_NS);
        assert_eq!(self.status() & (STATUS_BSY | STATUS_DRQ), STATUS_DRQ);
        for pair in packet.chunks_exact(2) {
            let word = u16::from_le_bytes([pair[0], pair[1]]);
            self.drive.write(Register::Data, word);
        }
        self.sync();
        assert_eq!(self.drive.wait(), Some(Wait::Packet));
        assert_eq!(self.step_wait(), PACKET_NS);
    }

    fn packet_pio(&mut self, start: &[u8]) -> (Vec<u8>, u8) {
        self.send_packet(start);
        self.finish_pio()
    }

    fn finish_pio(&mut self) -> (Vec<u8>, u8) {
        let mut data = Vec::new();
        loop {
            while self.drive.wait().is_some() {
                self.step_wait();
            }
            assert!(self.drive.interrupt());
            let status = u8::try_from(self.drive.read(Register::StatusCommand)).expect("status");
            if status & STATUS_DRQ == 0 {
                let err = u8::try_from(self.drive.read(Register::ErrorFeatures)).expect("error");
                return (data, err >> 4);
            }
            let count = self.drive.read(Register::ByteCountLow)
                | (self.drive.read(Register::ByteCountHigh) << 8);
            for at in 0..count.div_ceil(2) {
                let bytes = self.drive.read(Register::Data).to_le_bytes();
                let take = usize::from((count - at * 2).min(2));
                data.extend_from_slice(&bytes[..take]);
            }
            self.sync();
        }
    }

    fn sense(&mut self) -> Sense {
        let (block, key) = self.packet_pio(&[0x13, 0, 0, 0, 10]);
        assert_eq!((key, block.len()), (0, 10));
        Sense {
            key: block[2],
            code: block[8],
            qualifier: block[9],
        }
    }

    fn place(&mut self) -> (u8, u32) {
        let (block, key) = self.packet_pio(&[0x10, 0, 0, 0, 10]);
        assert_eq!(key, 0);
        let fad = u32::from_be_bytes([0, block[5], block[6], block[7]]);
        (block[0], fad)
    }

    fn set_mode_speed(&mut self, speed: u8) {
        self.drive.write(Register::ByteCountLow, 0);
        self.drive.write(Register::ByteCountHigh, 0);
        self.send_packet(&[0x12, 0, 2, 0, 2]);
        assert!(self.drive.interrupt());
        let _ = self.drive.read(Register::StatusCommand);
        self.drive.write(Register::Data, u16::from(speed));
        self.sync();
        let (data, key) = self.finish_pio();
        assert!(data.is_empty());
        assert_eq!(key, 0);
        assert_eq!(self.drive.read_speed(), speed);
    }

    fn open_lid(&mut self) {
        self.drive.open_lid();
        if matches!(self.drive.wait(), Some(Wait::Sector { .. })) {
            self.wait_due = None;
        }
        self.sync();
    }

    fn close_lid(&mut self, disc: bool) {
        self.drive.close_lid(disc);
        self.sync();
    }
}

fn read_packet(fad: u32, sectors: u8) -> [u8; 11] {
    let [_, a, b, c] = fad.to_be_bytes();
    [0x30, DATA, a, b, c, 0, 0, 0, 0, 0, sectors]
}

fn seek_packet(fad: u32) -> [u8; 5] {
    let [_, a, b, c] = fad.to_be_bytes();
    [0x21, 1, a, b, c]
}

fn round_trip_state(drive: &GdRom) -> DriveState {
    let mut encoded = Bytes(Vec::new());
    drive.state().put(&mut encoded);
    let mut decoded = *GdRom::new(Identity::RETAIL, None).state();
    decoded.get(&mut encoded.0.as_slice()).expect("decode");
    decoded
}

#[test]
fn spin_up_latency_from_power_on_tray_close_and_standby() {
    let mut rig = TimedRig::power_on(full_gdrom());
    assert_eq!(rig.drive.wait(), Some(Wait::Reset));
    assert_eq!(rig.drive.wait_duration_ns(), Some(RESET_NS));
    assert_eq!(rig.drive.motion(), Some(Motion::Load));
    assert_eq!(rig.drive.motion_duration_ns(), Some(SPIN_UP_LOAD_NS));

    // Reset completes at 1 ms while the disc is still spinning up.
    rig.advance_ns(RESET_NS);
    assert_eq!(rig.drive.wait(), None);
    assert_eq!(rig.sector_number() & 0x0F, DriveStatus::Busy as u8);

    // Still busy just before the 1,000 ms cold load finishes.
    rig.advance_ns(SPIN_UP_LOAD_NS - RESET_NS - 1);
    assert_eq!(rig.sector_number() & 0x0F, DriveStatus::Busy as u8);
    rig.advance_ns(1);
    assert_eq!(rig.sector_number(), 0x81);
    assert_eq!(rig.drive.disc_format(), DiscFormat::GdRom);
    assert_eq!(rig.packet_pio(&[0]).1, 6);
    assert_eq!(rig.sense(), Sense::LID_CLOSED);
    assert_eq!(
        rig.place(),
        (DriveStatus::Pause as u8, HIGH_DENSITY_START_FAD)
    );

    // Tray open stops the drive; tray close triggers a fresh 1,000 ms spin-up.
    rig.open_lid();
    assert_eq!(rig.sector_number() & 0x0F, DriveStatus::Open as u8);
    assert_eq!(rig.drive.motion(), None);
    rig.close_lid(true);
    assert_eq!(rig.drive.motion(), Some(Motion::Load));
    assert_eq!(rig.drive.motion_duration_ns(), Some(SPIN_UP_LOAD_NS));
    rig.advance_ns(SPIN_UP_LOAD_NS - 1);
    assert_eq!(rig.sector_number() & 0x0F, DriveStatus::Busy as u8);
    rig.advance_ns(1);
    assert_eq!(rig.sector_number(), 0x81);
    assert_eq!(rig.packet_pio(&[0]).1, 6);
    assert_eq!(rig.sense(), Sense::LID_CLOSED);

    // Stop to standby, then verify wake-up from standby adds SPIN_UP_WAKE_NS.
    assert_eq!(rig.packet_pio(&[0x21, 3]).1, 0);
    assert_eq!(rig.place(), (DriveStatus::Standby as u8, 150));
    rig.send_packet(&read_packet(150, 1));
    let wake_sector_ns = rig.drive.wait_duration_ns().expect("sector wait");
    assert_eq!(
        wake_sector_ns,
        SPIN_UP_WAKE_NS + timing::sector_period_ns(DiscFormat::GdRom, 150, 0)
    );
    let (data, key) = rig.finish_pio();
    assert_eq!((data.len(), key), (2048, 0));
    assert_eq!(rig.place(), (DriveStatus::Pause as u8, 151));
}

#[test]
fn seek_curve_scales_monotonically_and_meets_official_one_third_stroke_bound() {
    assert_eq!(
        timing::seek_latency_ns(DiscFormat::GdRom, 45_150, 45_150),
        0
    );
    let short = timing::seek_latency_ns(DiscFormat::GdRom, 45_150, 45_158);
    let medium = timing::seek_latency_ns(DiscFormat::GdRom, 45_150, 55_150);
    let one_third = timing::seek_latency_ns(DiscFormat::GdRom, 45_150, 213_200);
    let full_hd = timing::seek_latency_ns(DiscFormat::GdRom, 45_150, 549_300);
    assert!(short > HEAD_SETTLE_NS && short < 85 * MS);
    assert!(short < medium && medium < one_third && one_third < full_hd);
    // Official Sega spec §4.1.1: <= 250 ms one-third-stroke access.
    assert!(one_third <= 250 * MS, "one_third={one_third}");
    assert!(full_hd <= HEAD_SETTLE_NS + MAX_TRAVEL_NS);

    // Exercise live Seek packets and DSC/status transitions.
    let mut rig = TimedRig::ready(full_gdrom());
    assert_eq!(rig.packet_pio(&seek_packet(45_150)).1, 0);
    assert_eq!(rig.drive.motion_duration_ns(), Some(ZERO_SEEK_SETTLE_NS));
    rig.advance_ns(ZERO_SEEK_SETTLE_NS);
    assert_eq!(rig.status() & STATUS_DSC, STATUS_DSC);

    // Short seek vs long seek on the live drive.
    assert_eq!(rig.packet_pio(&seek_packet(45_158)).1, 0);
    assert_eq!(rig.status() & STATUS_DSC, 0);
    assert_eq!(rig.place(), (DriveStatus::Seek as u8, 45_150));
    let short_dur = rig.drive.motion_duration_ns().expect("short seek");
    assert_eq!(short_dur, short);
    let remaining = rig.motion_due.expect("short seek due") - rig.now_ns;
    assert!(remaining > 1);
    rig.advance_ns(remaining - 1);
    assert_eq!(rig.status() & STATUS_DSC, 0);
    rig.advance_ns(1);
    assert_eq!(rig.status() & STATUS_DSC, STATUS_DSC);
    assert_eq!(rig.place(), (DriveStatus::Pause as u8, 45_158));

    assert_eq!(rig.packet_pio(&seek_packet(213_208)).1, 0);
    let long_dur = rig.drive.motion_duration_ns().expect("long seek");
    assert_eq!(long_dur, one_third);
    assert!(long_dur > short_dur);
    rig.advance_ns(long_dur);
    assert_eq!(rig.place(), (DriveStatus::Pause as u8, 213_208));
}

#[test]
fn density_area_crossing_adds_switch_penalty_only_on_gdrom() {
    assert!(timing::crosses_density_boundary(
        DiscFormat::GdRom,
        150,
        45_150
    ));
    assert!(timing::crosses_density_boundary(
        DiscFormat::GdRom,
        45_150,
        150
    ));
    assert!(!timing::crosses_density_boundary(
        DiscFormat::GdRom,
        45_150,
        90_150
    ));
    assert!(!timing::crosses_density_boundary(
        DiscFormat::CdRom,
        150,
        45_150
    ));

    let same_dist_hd = timing::seek_latency_ns(DiscFormat::GdRom, 45_150, 90_150);
    let cross_low_to_high = timing::seek_latency_ns(DiscFormat::GdRom, 150, 45_150);
    let cross_high_to_low = timing::seek_latency_ns(DiscFormat::GdRom, 45_150, 150);
    assert_eq!(cross_low_to_high, same_dist_hd + DENSITY_SWITCH_NS);
    assert_eq!(cross_high_to_low, cross_low_to_high);

    // On a standard CD, crossing FAD 45,150 has no density-switch penalty.
    let cd_seek = timing::seek_latency_ns(DiscFormat::CdRom, 150, 45_150);
    assert_eq!(cd_seek, same_dist_hd);

    // Live GD-ROM seek from high-density (45,150) to low-density (150) and back.
    let mut gd = TimedRig::ready(full_gdrom());
    assert_eq!(gd.packet_pio(&seek_packet(150)).1, 0);
    assert_eq!(gd.drive.motion_duration_ns(), Some(cross_high_to_low));
    gd.advance_ns(cross_high_to_low);
    assert_eq!(gd.place(), (DriveStatus::Pause as u8, 150));

    assert_eq!(gd.packet_pio(&seek_packet(45_150)).1, 0);
    assert_eq!(gd.drive.motion_duration_ns(), Some(cross_low_to_high));
    gd.advance_ns(cross_low_to_high);
    assert_eq!(gd.place(), (DriveStatus::Pause as u8, 45_150));

    // Live CD-ROM seek across FAD 45,150 pays no density switch.
    let mut cd = TimedRig::ready(long_cdrom());
    assert_eq!(cd.drive.disc_format(), DiscFormat::CdRom);
    assert_eq!(cd.packet_pio(&seek_packet(45_150)).1, 0);
    assert_eq!(cd.drive.motion_duration_ns(), Some(cd_seek));
}

#[test]
fn read_cadence_follows_cav_high_density_clv_low_density_and_mode_speed() {
    assert_eq!(timing::sectors_per_second(DiscFormat::GdRom, 150, 0), 300);
    assert_eq!(
        timing::sectors_per_second(DiscFormat::GdRom, 45_150, 0),
        450
    );
    assert_eq!(
        timing::sectors_per_second(DiscFormat::GdRom, 549_300, 0),
        900
    );
    let mid_sps = timing::sectors_per_second(DiscFormat::GdRom, 297_225, 0);
    assert!(mid_sps > 450 && mid_sps < 900);

    let mut rig = TimedRig::ready(full_gdrom());
    // Consecutive reads at inner HD edge (6x = 450 sps).
    rig.send_packet(&read_packet(45_150, 3));
    let mut inner_periods = Vec::new();
    for _ in 0..3 {
        inner_periods.push(rig.step_wait());
        let _ = rig.drive.read(Register::StatusCommand);
        for _ in 0..1024 {
            let _ = rig.drive.read(Register::Data);
        }
        rig.sync();
    }
    assert_eq!(inner_periods, [NANOS_PER_SECOND / 450; 3]);
    let (_, key) = rig.finish_pio();
    assert_eq!(key, 0);

    // Seek to outer HD edge (~12x = 899..=900 sps) and verify faster streaming.
    assert_eq!(rig.packet_pio(&seek_packet(549_296)).1, 0);
    let dur = rig.drive.motion_duration_ns().expect("seek outer");
    rig.advance_ns(dur);
    rig.send_packet(&read_packet(549_296, 2));
    let outer_first = rig.step_wait();
    let _ = rig.drive.read(Register::StatusCommand);
    for _ in 0..1024 {
        let _ = rig.drive.read(Register::Data);
    }
    rig.sync();
    let outer_second = rig.step_wait();
    let (_, key) = rig.finish_pio();
    assert_eq!(key, 0);
    assert!(outer_first < inner_periods[0] / 2 + 10_000);
    assert_eq!(outer_first, outer_second);

    // SetMode speed code 2 caps outer HD reads down to 2x (150 sps).
    rig.set_mode_speed(2);
    assert_eq!(rig.drive.sector_rate(549_298), 150);
    rig.send_packet(&read_packet(549_298, 1));
    assert_eq!(rig.step_wait(), NANOS_PER_SECOND / 150);
    assert_eq!(rig.finish_pio().1, 0);

    // Single-density CD stays at 4x (300 sps) even past FAD 45,150.
    let cd = TimedRig::ready(long_cdrom());
    assert_eq!(cd.drive.sector_rate(150), 300);
    assert_eq!(cd.drive.sector_rate(60_000), 300);
}

#[test]
fn pio_blocks_and_g1_dma_readiness_and_transfer_mode_pacing() {
    let mut rig = TimedRig::ready(full_gdrom());
    // Verify G1 DMA burst durations for SetFeatures ATA transfer modes.
    assert_eq!(rig.drive.dma_burst_ns(), DMA_BURST_MWDMA2_NS);
    for (mode, expected_ns) in [
        (0x10, DMA_BURST_SWDMA0_NS),
        (0x11, DMA_BURST_MWDMA0_NS),
        (0x12, DMA_BURST_SWDMA2_NS),
        (0x20, DMA_BURST_MWDMA0_NS),
        (0x21, DMA_BURST_MWDMA1_NS),
        (0x22, DMA_BURST_MWDMA2_NS),
    ] {
        rig.drive.write(Register::ErrorFeatures, 0x83);
        rig.drive.write(Register::ReasonCount, u16::from(mode));
        rig.drive.write(Register::StatusCommand, 0xEF);
        rig.sync();
        assert_eq!(rig.step_wait(), PHASE_HANDOFF_NS);
        assert_eq!(rig.read_status() & STATUS_CHECK, 0);
        assert_eq!(rig.drive.dma_transfer_mode(), mode);
        assert_eq!(rig.drive.dma_burst_ns(), expected_ns);
    }

    // PIO split into two blocks per sector uses Wait::Block (10 us) between blocks.
    let pio_limit: u16 = 1024;
    rig.drive.write(Register::ErrorFeatures, 0);
    rig.drive.write(Register::ByteCountLow, pio_limit & 0xFF);
    rig.drive.write(Register::ByteCountHigh, pio_limit >> 8);
    rig.send_packet(&read_packet(45_150, 1));
    assert_eq!(rig.step_wait(), NANOS_PER_SECOND / 450);
    assert!(rig.drive.interrupt());
    assert_eq!(rig.read_status() & STATUS_DRQ, STATUS_DRQ);
    for _ in 0..512 {
        let _ = rig.drive.read(Register::Data);
    }
    rig.sync();
    assert_eq!(rig.drive.wait(), Some(Wait::Block));
    assert_eq!(rig.step_wait(), PHASE_HANDOFF_NS);
    assert!(rig.drive.interrupt());
    assert_eq!(rig.read_status() & STATUS_DRQ, STATUS_DRQ);
    for _ in 0..512 {
        let _ = rig.drive.read(Register::Data);
    }
    rig.sync();
    assert_eq!(rig.drive.wait(), Some(Wait::Status));
    assert_eq!(rig.step_wait(), PHASE_HANDOFF_NS);
    assert!(rig.drive.interrupt());
    assert_eq!(rig.read_status() & STATUS_DRQ, 0);

    // G1 DMA read makes 2048 bytes ready per sector without PIO IRQs, then raises completion IRQ.
    rig.drive
        .write(Register::ErrorFeatures, u16::from(FEATURES_DMA));
    rig.send_packet(&read_packet(45_151, 2));
    for expected_fad in [45_151_u32, 45_152] {
        assert_eq!(rig.drive.dma_ready(), 0);
        assert_eq!(rig.step_wait(), NANOS_PER_SECOND / 450);
        assert_eq!(rig.drive.dma_ready(), 2048);
        assert!(!rig.drive.interrupt());
        let mut buf = [0_u8; 2048];
        assert_eq!(rig.drive.dma_read(&mut buf), 2048);
        let fill = expected_fad.to_le_bytes()[0] ^ expected_fad.to_le_bytes()[1];
        assert!(buf.iter().all(|&byte| byte == fill));
        rig.sync();
    }
    assert_eq!(rig.drive.wait(), Some(Wait::Status));
    assert_eq!(rig.step_wait(), PHASE_HANDOFF_NS);
    assert!(rig.drive.interrupt());
    assert_eq!(rig.read_status() & STATUS_CHECK, 0);
}

#[test]
fn tray_open_nop_and_soft_reset_cancel_inflight_seeks_and_reads() {
    // Tray open mid-seek cancels the seek immediately.
    let mut rig = TimedRig::ready(full_gdrom());
    assert_eq!(rig.packet_pio(&seek_packet(300_000)).1, 0);
    let dur = rig.drive.motion_duration_ns().expect("seek");
    rig.advance_ns(dur / 2);
    assert_eq!(rig.sector_number() & 0x0F, DriveStatus::Seek as u8);
    rig.open_lid();
    assert_eq!(rig.drive.motion(), None);
    assert_eq!(rig.drive.motion_duration_ns(), None);
    assert_eq!(rig.sector_number() & 0x0F, DriveStatus::Open as u8);

    // Tray open mid-read shortens the cancelled sector wait to PHASE_HANDOFF_NS and reports NO_DISC.
    let mut rig = TimedRig::ready(full_gdrom());
    rig.send_packet(&read_packet(150, 2));
    let full_wait = rig.drive.wait_duration_ns().expect("cross-area read");
    assert!(full_wait > DENSITY_SWITCH_NS);
    rig.advance_ns(50 * MS);
    rig.open_lid();
    assert_eq!(rig.drive.wait_duration_ns(), Some(PHASE_HANDOFF_NS));
    assert_eq!(rig.step_wait(), PHASE_HANDOFF_NS);
    assert!(rig.drive.interrupt());
    let status = u8::try_from(rig.drive.read(Register::StatusCommand)).expect("status");
    assert_eq!(status & STATUS_CHECK, STATUS_CHECK);
    assert_eq!(rig.sense(), Sense::NO_DISC);

    // ATA NOP aborts a busy sector wait and finishes in PHASE_HANDOFF_NS with ABRT.
    let mut rig = TimedRig::ready(full_gdrom());
    rig.send_packet(&read_packet(300_000, 1));
    rig.advance_ns(20 * MS);
    rig.drive.write(Register::StatusCommand, 0x00);
    rig.sync();
    assert_eq!(rig.drive.wait(), Some(Wait::Command));
    assert_eq!(rig.step_wait(), PHASE_HANDOFF_NS);
    assert!(rig.drive.interrupt());
    assert_eq!(
        rig.drive.read(Register::ErrorFeatures),
        u16::from(ERROR_ABRT)
    );
    assert_eq!(
        rig.place(),
        (DriveStatus::Pause as u8, HIGH_DENSITY_START_FAD)
    );

    // ATA SoftReset aborts an active read and restarts the 1 ms reset + 1 s load.
    rig.drive.write(Register::DriveSelect, 0x0A);
    rig.send_packet(&read_packet(300_000, 1));
    rig.advance_ns(20 * MS);
    rig.drive.write(Register::StatusCommand, 0x08);
    rig.sync();
    assert_eq!(rig.drive.wait(), Some(Wait::Reset));
    assert_eq!(rig.drive.wait_duration_ns(), Some(RESET_NS));
    assert_eq!(rig.drive.motion(), Some(Motion::Load));
    assert_eq!(rig.drive.motion_duration_ns(), Some(SPIN_UP_LOAD_NS));
    assert_eq!(rig.drive.read(Register::DriveSelect), 0x0A);
}

#[test]
fn save_load_round_trip_mid_seek_and_mid_read_matches_uninterrupted() {
    // Mid-seek save/load round-trip.
    let mut live = TimedRig::ready(full_gdrom());
    assert_eq!(live.packet_pio(&seek_packet(300_000)).1, 0);
    let seek_dur = live.drive.motion_duration_ns().expect("seek");
    let half = seek_dur / 2;
    live.advance_ns(half);
    assert_eq!(live.sector_number() & 0x0F, DriveStatus::Seek as u8);

    let saved = round_trip_state(&live.drive);
    let mut restored = TimedRig {
        drive: GdRom::new(Identity::RETAIL, None),
        media: full_gdrom(),
        now_ns: live.now_ns,
        wait_due: live.wait_due,
        motion_due: live.motion_due,
        last_wait: live.last_wait,
        last_motion: live.last_motion,
    };
    restored.drive.restore(&saved).expect("restore");
    assert_eq!(restored.drive.state(), live.drive.state());

    let remain = seek_dur - half;
    live.advance_ns(remain);
    restored.advance_ns(remain);
    assert_eq!(live.drive.state(), restored.drive.state());
    assert_eq!(restored.place(), (DriveStatus::Pause as u8, 300_000));

    // Mid-read (cross-density DMA) save/load round-trip.
    let mut live = TimedRig::ready(full_gdrom());
    live.drive
        .write(Register::ErrorFeatures, u16::from(FEATURES_DMA));
    live.send_packet(&read_packet(150, 3));
    let first_wait = live.drive.wait_duration_ns().expect("cross-density wait");
    live.advance_ns(first_wait / 2);
    assert_eq!(live.status() & STATUS_BSY, STATUS_BSY);

    let saved = round_trip_state(&live.drive);
    let mut restored = TimedRig {
        drive: GdRom::new(Identity::RETAIL, None),
        media: full_gdrom(),
        now_ns: live.now_ns,
        wait_due: live.wait_due,
        motion_due: live.motion_due,
        last_wait: live.last_wait,
        last_motion: live.last_motion,
    };
    restored.drive.restore(&saved).expect("restore");

    let drain = |rig: &mut TimedRig| -> (Vec<u8>, u64) {
        let mut out = Vec::new();
        for _ in 0..3 {
            rig.step_wait();
            let mut sector = [0_u8; 2048];
            assert_eq!(rig.drive.dma_read(&mut sector), 2048);
            out.extend_from_slice(&sector);
            rig.sync();
        }
        rig.step_wait();
        assert!(rig.drive.interrupt());
        assert_eq!(rig.read_status() & STATUS_CHECK, 0);
        (out, rig.now_ns)
    };
    let (live_bytes, live_end) = drain(&mut live);
    let (restored_bytes, restored_end) = drain(&mut restored);
    assert_eq!(live_bytes, restored_bytes);
    assert_eq!(live_bytes.len(), 3 * 2048);
    assert_eq!(live_end, restored_end);
    assert_eq!(live.drive.state(), restored.drive.state());
}
