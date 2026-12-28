// SPDX-License-Identifier: MPL-2.0
//! Standalone assembly tests for `top-machine-hyperscan` (ADR-0083 / HS12):
//! colour conversion, canonical TV fields (NTSC/PAL, progressive/interlaced),
//! 48 kHz stereo PCM, `plan.md` §3 worked cut check, mid-raster + live DMA +
//! partial CPU cycle savestate round-trips, dirty SDRAM page tracking,
//! hostile state rejection, and `MediaFault` prefix retention.

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::num::NonZeroU64;

use top_bus::av::{
    AudioSink, AvSink, FieldWriter, FrameSink, Parity, PcmBatch, PixelCode, SourceId, SourceLine,
    SourceSpan, Span, VideoStandard,
};
use top_core::{Play, RunOutcome, System};
use top_disc::cdrom::edc;
use top_disc::subchannel::SubQ;
use top_disc::{CdMedia, CdSector, CdTrack, DiscSet, Frame, FrameSource, MediaFault, SectorKind};
use top_score7::{Kind, Request};
use top_spg290::CLOCK;
use top_spg290::audio::SPU;
use top_spg290::cd::{CD, CTRL_SEEK, RAW_SECTOR_BYTES};
use top_spg290::video::{MIU, PPU, TV};
use top_state::file::{self, Directory, FillProfile, PowerOn};
use top_state::{PAGE, StateError, Stateful};
use top_time::{HyperScanTimebase, Time};

use crate::{
    ACTIVE_LINES, AUDIO_PERIOD, BEHAVIOUR_EPOCH, CD_SECTOR_1X_TICKS, HyperScanExt, HyperScanSystem,
    MACHINE_TAG, MAX_LINE_PIXELS, Machine, SEEK_BASE_TICKS, SPIN_UP_TICKS, Setup, apply_fade,
    decode_rgb555, decode_rgb565, decode_ycbcr_pair,
};

const INSTANCE: NonZeroU64 = NonZeroU64::new(1).unwrap();
const SLEEP_INSN: u32 = 0x0c00_00c4;
const QVGA_NTSC: u32 = 0x1100;
const QVGA_NTSC_YCBCR: u32 = 0x1000;
const QVGA_NTSC_RGB555: u32 = 0x1500;
const VGA_NTSC_INTERLACED: u32 = 0x1105;
const HVGA_PAL: u32 = 0x110a;
const VGA_PAL_INTERLACED: u32 = 0x1107;

fn encode_word(buf: &mut [u8], offset: usize, word: u32) {
    let encoded = 0x8000_8000 | ((word & !0x7fff) << 1) | (word & 0x7fff);
    buf[offset..offset + 4].copy_from_slice(&encoded.to_le_bytes());
}

fn sleep_rom() -> Arc<[u8]> {
    let mut rom = vec![0_u8; 64];
    encode_word(&mut rom, 0, SLEEP_INSN);
    rom.into()
}

/// Authored S+core 7 loop that continuously writes incrementing counters into
/// uncached SDRAM (`0x8008_0000`) so CPU bus beats and instruction phases are
/// active at arbitrary cuts.
fn busy_sdram_rom() -> Arc<[u8]> {
    let mut rom = vec![0_u8; 64];
    let ldis_r4 = (5_u32 << 25) | (4_u32 << 20) | (6_u32 << 17) | (0x8008_u32 << 1);
    let addi_r5_1 = (1_u32 << 25) | (5_u32 << 20) | (1_u32 << 1);
    let sw_r5_r4 = 0x2852_0000;
    let jump_loop = (2_u32 << 25) | 0x0100_0008;

    encode_word(&mut rom, 0, ldis_r4);
    encode_word(&mut rom, 4, addi_r5_1);
    encode_word(&mut rom, 8, sw_r5_r4);
    encode_word(&mut rom, 12, addi_r5_1);
    encode_word(&mut rom, 16, jump_loop);
    rom.into()
}

fn to_bcd(value: u32) -> u8 {
    let hi = u8::try_from(value / 10).unwrap();
    let lo = u8::try_from(value % 10).unwrap();
    (hi << 4) | lo
}

fn msf_bcd(frame: u32) -> [u8; 3] {
    [
        to_bcd(frame / 4_500),
        to_bcd((frame / 75) % 60),
        to_bcd(frame % 75),
    ]
}

fn build_mode1_sector(abs_frame: u32, rel_frame: u32, index: u8, tag: u8) -> CdSector {
    let mut raw = [0_u8; RAW_SECTOR_BYTES];
    raw[0] = 0x00;
    raw[1..11].fill(0xff);
    raw[11] = 0x00;
    raw[12..15].copy_from_slice(&msf_bcd(abs_frame));
    raw[15] = 0x01;
    for (i, byte) in raw[16..2064].iter_mut().enumerate() {
        *byte = tag.wrapping_add(u8::try_from(i & 0xff).unwrap());
    }
    let crc = edc(&raw[..2064]);
    raw[2064..2068].copy_from_slice(&crc.to_le_bytes());
    let rel = msf_bcd(rel_frame);
    let abs = msf_bcd(abs_frame);
    let q = SubQ::sealed([
        0x41, 0x01, index, rel[0], rel[1], rel[2], 0, abs[0], abs[1], abs[2],
    ]);
    let mut subcode = [0_u8; 96];
    q.pack(&mut subcode);
    CdSector { raw, subcode }
}

fn synthetic_disc() -> DiscSet {
    const DATA_SECTORS: u32 = 16;
    const LEAD_OUT: u32 = 150 + DATA_SECTORS;
    let mut sectors = Vec::with_capacity(usize::try_from(LEAD_OUT).unwrap());
    for frame in 0..150_u32 {
        sectors.push(build_mode1_sector(frame, 150 - frame, 0, 0));
    }
    for lba in 0..DATA_SECTORS {
        sectors.push(build_mode1_sector(
            150 + lba,
            lba,
            1,
            u8::try_from(0x30 + lba).unwrap(),
        ));
    }
    let tracks = vec![CdTrack {
        start: 0,
        index_one: 150,
        data: true,
    }]
    .into_boxed_slice();
    let media = CdMedia::new(tracks, LEAD_OUT)
        .unwrap()
        .with_sectors(sectors.into_boxed_slice())
        .unwrap();
    DiscSet::new(vec![media].into_boxed_slice()).unwrap()
}

struct PcmCollector {
    next: Option<u64>,
    frames: Vec<[i16; 2]>,
}

impl PcmCollector {
    fn new() -> Self {
        Self {
            next: None,
            frames: Vec::new(),
        }
    }
}

impl AudioSink for PcmCollector {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, top_audio::RATE);
        if let Some(expected) = self.next {
            assert_eq!(batch.first, expected, "non-contiguous PCM batch");
        }
        self.next = Some(batch.first + u64::try_from(batch.frames.len()).unwrap());
        self.frames.extend_from_slice(batch.frames);
    }
}

struct FieldBuf {
    lines: Vec<SourceLine>,
    spans: Vec<SourceSpan>,
    codes: Vec<PixelCode>,
}

impl FieldBuf {
    fn new() -> Self {
        Self {
            lines: vec![SourceLine::default(); ACTIVE_LINES],
            spans: vec![SourceSpan::default(); ACTIVE_LINES],
            codes: vec![PixelCode(0); ACTIVE_LINES * MAX_LINE_PIXELS],
        }
    }

    fn writer(&mut self) -> FieldWriter<'_> {
        FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes)
    }
}

struct NullVideo;

impl FrameSink for NullVideo {
    fn wants_pixels(&self) -> bool {
        false
    }
    fn span(&mut self, _: Span, _: &[PixelCode]) {}
}

fn paint_rgb565(
    sys: &mut System<HyperScanSystem>,
    base: usize,
    width: usize,
    height: usize,
    seed: u16,
) {
    let mut buf = vec![0_u8; width * height * 2];
    for y in 0..height {
        let y16 = u16::try_from(y).unwrap();
        for x in 0..width {
            let x16 = u16::try_from(x).unwrap();
            let px = seed ^ x16.rotate_left(5) ^ y16.wrapping_mul(257);
            let off = (y * width + x) * 2;
            buf[off..off + 2].copy_from_slice(&px.to_le_bytes());
        }
    }
    assert!(sys.hyperscan_write_sdram(base, &buf).unwrap());
}

fn save_file(sys: &System<HyperScanSystem>) -> Vec<u8> {
    let mut scratch = sys.state_scratch();
    let (bytes, _) = sys.hyperscan_file_requirements(&mut scratch).unwrap();
    let mut out = vec![0_u8; bytes];
    let len = sys.hyperscan_save_file(&mut out, &mut scratch).unwrap();
    out.truncate(len);
    out
}

fn load_file(
    sys: &mut System<HyperScanSystem>,
    data: &[u8],
) -> Result<file::LoadReport, file::Error> {
    let mut scratch = sys.state_scratch();
    let (_, entries) = sys.hyperscan_file_requirements(&mut scratch).unwrap();
    let mut dir = Directory::new(entries);
    sys.hyperscan_load_file(data, &mut scratch, &mut dir)
}

fn power_on_zero(rom: Arc<[u8]>, discs: DiscSet) -> System<HyperScanSystem> {
    HyperScanSystem::power_on(
        Setup {
            parallel_rom: rom,
            internal_rom: None,
            discs,
            power: PowerOn {
                seed: 0,
                profile: FillProfile::Zeros,
            },
        },
        INSTANCE,
    )
    .unwrap()
    .unwrap()
}

fn configure_busy_workload(sys: &mut System<HyperScanSystem>) {
    paint_rgb565(sys, 0, 320, 240, 0x33cc);
    // Zero the PPU bitmap line table so `PowerOn::default()`'s non-zero fill
    // does not supply an out-of-range row address and drop the PPU frame.
    let line_table = vec![0_u8; ACTIVE_LINES * 4];
    assert!(sys.hyperscan_write_sdram(0x0005_0000, &line_table).unwrap());
    assert!(sys.hyperscan_write_soc(CLOCK + 4, 3, u32::MAX).unwrap());
    assert!(sys.hyperscan_write_soc(MIU + 4, 0x30000, u32::MAX).unwrap());
    assert!(sys.hyperscan_write_soc(TV, QVGA_NTSC, u32::MAX).unwrap());
    assert!(sys.hyperscan_write_soc(PPU, 0x1000, u32::MAX).unwrap());
    assert!(
        sys.hyperscan_write_soc(PPU + 0xc4, 0x30000, u32::MAX)
            .unwrap()
    );
    assert!(
        sys.hyperscan_write_soc(PPU + 0x2c, 0x1009, u32::MAX)
            .unwrap()
    );
    assert!(sys.hyperscan_write_soc(PPU + 0xa0, 0, u32::MAX).unwrap());
    assert!(
        sys.hyperscan_write_soc(PPU + 0x30, 0x50000, u32::MAX)
            .unwrap()
    );
    assert!(
        sys.hyperscan_write_soc(SPU + 0x1004, 127, u32::MAX)
            .unwrap()
    );
    assert!(
        sys.hyperscan_write_soc(SPU + 0x1040, 0x1800, u32::MAX)
            .unwrap()
    );
    assert!(
        sys.hyperscan_write_soc(SPU + 0x1044, 0xe800, u32::MAX)
            .unwrap()
    );
    assert!(
        sys.hyperscan_write_soc(CD + 0x60, 0x8006_0000, u32::MAX)
            .unwrap()
    );
    assert!(
        sys.hyperscan_write_soc(CD + 0x64, 0x8006_1fff, u32::MAX)
            .unwrap()
    );
    assert!(
        sys.hyperscan_write_soc(CD + 0x68, 0x8006_0000, u32::MAX)
            .unwrap()
    );
    assert!(sys.hyperscan_write_soc(CD + 0x6c, 256, u32::MAX).unwrap());
    assert!(sys.hyperscan_write_soc(CD + 0x70, 1, u32::MAX).unwrap());
    assert!(sys.hyperscan_write_soc(CD + 0x48, 0x00, u32::MAX).unwrap());
    assert!(sys.hyperscan_write_soc(CD + 0x4c, 0x02, u32::MAX).unwrap());
    assert!(sys.hyperscan_write_soc(CD + 0x50, 0x00, u32::MAX).unwrap());
    assert!(
        sys.hyperscan_write_soc(CD + 0x44, (1 << 8) | CTRL_SEEK, u32::MAX)
            .unwrap()
    );
    sys.hyperscan_set_waits(2).unwrap();
    assert!(
        sys.hyperscan_queue_dma(Request {
            address: 0x0007_0000,
            kind: Kind::Store,
            mask: u32::MAX,
            data: 0xdead_beef,
        })
        .unwrap()
    );
}

#[test]
fn rgb565_rgb555_ycbcr_and_fade_decode_deterministically() {
    assert_eq!(decode_rgb565(0x0000), [0, 0, 0]);
    assert_eq!(decode_rgb565(0xf800), [255, 0, 0]);
    assert_eq!(decode_rgb565(0x07e0), [0, 255, 0]);
    assert_eq!(decode_rgb565(0x001f), [0, 0, 255]);
    assert_eq!(decode_rgb565(0xffff), [255, 255, 255]);

    assert_eq!(decode_rgb555(0x0000), [0, 0, 0]);
    assert_eq!(decode_rgb555(0x7c00), [255, 0, 0]);
    assert_eq!(decode_rgb555(0x03e0), [0, 255, 0]);
    assert_eq!(decode_rgb555(0x001f), [0, 0, 255]);
    assert_eq!(decode_rgb555(0x7fff), [255, 255, 255]);
    assert_eq!(decode_rgb555(0xffff), [255, 255, 255]);

    assert_eq!(apply_fade([200, 100, 50], 0), [200, 100, 50]);
    assert_eq!(apply_fade([200, 100, 50], 255), [0, 0, 0]);
    assert_eq!(apply_fade([255, 255, 255], 128), [127, 127, 127]);

    let even = u16::from_le_bytes([0x40, 0x80]);
    let odd = u16::from_le_bytes([0xc0, 0x80]);
    assert_eq!(
        decode_ycbcr_pair(even, odd, 0),
        [[0x40, 0x40, 0x40], [0xc0, 0xc0, 0xc0]]
    );
    assert_eq!(
        decode_ycbcr_pair(even.swap_bytes(), odd.swap_bytes(), 1 << 10),
        [[0x40, 0x40, 0x40], [0xc0, 0xc0, 0xc0]]
    );
    let red_even = u16::from_le_bytes([0x80, 0x80]);
    let red_odd = u16::from_le_bytes([0x80, 0xf0]);
    let [p0, p1] = decode_ycbcr_pair(red_even, red_odd, 0);
    assert_eq!(p0, p1);
    assert!(p0[0] > 0x80 && p0[2] == 0x80);
}

#[test]
fn ntsc_qvga_progressive_and_stereo_pcm_field() {
    let mut sys = power_on_zero(sleep_rom(), DiscSet::default());
    paint_rgb565(&mut sys, 0, 320, 240, 0x1234);
    assert!(sys.hyperscan_write_soc(CLOCK + 4, 3, u32::MAX).unwrap());
    assert!(sys.hyperscan_write_soc(TV, QVGA_NTSC, u32::MAX).unwrap());
    assert!(
        sys.hyperscan_write_soc(SPU + 0x1004, 127, u32::MAX)
            .unwrap()
    );
    assert!(
        sys.hyperscan_write_soc(SPU + 0x1040, 0x2000, u32::MAX)
            .unwrap()
    );
    assert!(
        sys.hyperscan_write_soc(SPU + 0x1044, 0xe000, u32::MAX)
            .unwrap()
    );

    let target = sys.hyperscan_field_target().unwrap();
    assert_eq!(
        target.target,
        Time::hyperscan(HyperScanTimebase::NTSC_FIELD)
    );
    let mut storage = FieldBuf::new();
    let mut pcm = PcmCollector::new();
    let mut recovery = sys.slot();
    {
        let mut writer = storage.writer();
        let mut sink = AvSink {
            video: &mut writer,
            audio: &mut pcm,
        };
        assert!(matches!(
            sys.run_hyperscan_with_output(&mut Play, target.target, &mut recovery, &mut sink),
            RunOutcome::Reached(t) if t == target.target
        ));
        let field = sys.hyperscan_finish_field(target, writer).unwrap();
        assert_eq!(field.source, SourceId::Spg290);
        assert!(field.info.complete);
        assert_eq!(field.info.standard, VideoStandard::Ntsc);
        assert_eq!(field.info.parity, Parity::Progressive);
        assert_eq!(field.lines.len(), ACTIVE_LINES);
        assert!(field.digest().is_some());
    }
    let expected_pairs = HyperScanTimebase::NTSC_FIELD / AUDIO_PERIOD;
    assert_eq!(u64::try_from(pcm.frames.len()).unwrap(), expected_pairs);
    assert_eq!(sys.hyperscan_audio_position(), expected_pairs);
    assert!(pcm.frames.iter().any(|&[l, r]| l > 0 && r < 0));
}

#[test]
fn ntsc_interlaced_and_pal_progressive_fields() {
    let mut inter = power_on_zero(sleep_rom(), DiscSet::default());
    paint_rgb565(&mut inter, 0, 640, 480, 0x55aa);
    assert!(inter.hyperscan_write_soc(CLOCK + 4, 3, u32::MAX).unwrap());
    assert!(
        inter
            .hyperscan_write_soc(TV, VGA_NTSC_INTERLACED, u32::MAX)
            .unwrap()
    );
    let mut recovery = inter.slot();
    let mut digests = [0_u64; 2];
    for (idx, expected_parity) in [(0, Parity::Even), (1, Parity::Odd)] {
        let field_target = inter.hyperscan_field_target().unwrap();
        let mut storage = FieldBuf::new();
        let mut writer = storage.writer();
        assert!(matches!(
            inter.run_hyperscan_with_output(&mut Play, field_target.target, &mut recovery, &mut writer),
            RunOutcome::Reached(t) if t == field_target.target
        ));
        let field = inter.hyperscan_finish_field(field_target, writer).unwrap();
        assert!(field.info.complete);
        assert_eq!(field.info.standard, VideoStandard::Ntsc);
        assert_eq!(field.info.parity, expected_parity);
        assert_eq!(field.codes.len(), ACTIVE_LINES * 640);
        digests[idx] = field.digest().unwrap();
    }
    assert_ne!(digests[0], digests[1]);

    let mut pal = power_on_zero(sleep_rom(), DiscSet::default());
    paint_rgb565(&mut pal, 0, 640, 240, 0x0f0f);
    assert!(pal.hyperscan_write_soc(CLOCK + 4, 3, u32::MAX).unwrap());
    assert!(pal.hyperscan_write_soc(TV, HVGA_PAL, u32::MAX).unwrap());
    let pal_target = pal.hyperscan_field_target().unwrap();
    assert_eq!(
        pal_target.target,
        Time::hyperscan(HyperScanTimebase::PAL_FIELD)
    );
    let mut storage = FieldBuf::new();
    let mut writer = storage.writer();
    let mut recovery = pal.slot();
    assert!(matches!(
        pal.run_hyperscan_with_output(&mut Play, pal_target.target, &mut recovery, &mut writer),
        RunOutcome::Reached(t) if t == pal_target.target
    ));
    let field = pal.hyperscan_finish_field(pal_target, writer).unwrap();
    assert!(field.info.complete);
    assert_eq!(field.info.standard, VideoStandard::Pal);
    assert_eq!(field.info.parity, Parity::Progressive);
    assert!(field.digest().is_some());
}

fn configure_2x_cd_and_tone(sys: &mut System<HyperScanSystem>) {
    assert!(sys.hyperscan_write_soc(CD + 0x04, 0x020, u32::MAX).unwrap());
    assert!(sys.hyperscan_write_soc(CD + 0x08, 1, u32::MAX).unwrap());
    assert!(sys.hyperscan_write_soc(CD + 0x0c, 0, u32::MAX).unwrap());
    assert!(
        sys.hyperscan_write_soc(CD + 0x60, 0x8001_0000, u32::MAX)
            .unwrap()
    );
    assert!(
        sys.hyperscan_write_soc(CD + 0x64, 0x8001_3fff, u32::MAX)
            .unwrap()
    );
    assert!(
        sys.hyperscan_write_soc(CD + 0x68, 0x8001_0000, u32::MAX)
            .unwrap()
    );
    assert!(sys.hyperscan_write_soc(CD + 0x6c, 2048, u32::MAX).unwrap());
    assert!(sys.hyperscan_write_soc(CD + 0x70, 2, u32::MAX).unwrap());
    assert!(sys.hyperscan_write_soc(CD + 0x48, 0x00, u32::MAX).unwrap());
    assert!(sys.hyperscan_write_soc(CD + 0x4c, 0x02, u32::MAX).unwrap());
    assert!(sys.hyperscan_write_soc(CD + 0x50, 0x00, u32::MAX).unwrap());
    assert!(
        sys.hyperscan_write_soc(CD + 0x44, (2 << 8) | CTRL_SEEK, u32::MAX)
            .unwrap()
    );
    assert!(
        sys.hyperscan_write_soc(SPU + 0x1004, 100, u32::MAX)
            .unwrap()
    );
    assert!(
        sys.hyperscan_write_soc(SPU + 0x1040, 0x1234, u32::MAX)
            .unwrap()
    );
    assert!(
        sys.hyperscan_write_soc(SPU + 0x1044, 0xedcc, u32::MAX)
            .unwrap()
    );
}

fn run_audio_only(
    sys: &mut System<HyperScanSystem>,
    rec: &mut top_state::Slot<Machine>,
    target: Time,
    pcm: &mut PcmCollector,
) {
    let mut sink = AvSink {
        video: &mut NullVideo,
        audio: pcm,
    };
    assert_eq!(
        sys.run_hyperscan_with_output(&mut Play, target, rec, &mut sink),
        RunOutcome::Reached(target)
    );
}

fn run_av_to(
    sys: &mut System<HyperScanSystem>,
    rec: &mut top_state::Slot<Machine>,
    target: Time,
    writer: &mut FieldWriter<'_>,
    pcm: &mut PcmCollector,
) {
    let mut sink = AvSink {
        video: writer,
        audio: pcm,
    };
    assert_eq!(
        sys.run_hyperscan_with_output(&mut Play, target, rec, &mut sink),
        RunOutcome::Reached(target)
    );
}

#[test]
fn worked_2x_sector_and_320_audio_pairs_cut_check() {
    let discs = synthetic_disc();
    let rom = sleep_rom();
    let boot = || power_on_zero(Arc::clone(&rom), discs.clone());
    let two_x = CD_SECTOR_1X_TICKS / 2;
    assert_eq!(two_x, 846_720_000);
    assert_eq!(two_x, 320 * AUDIO_PERIOD);

    let mut whole = boot();
    let mut split = boot();
    configure_2x_cd_and_tone(&mut whole);
    configure_2x_cd_and_tone(&mut split);

    let land = Time::hyperscan(SPIN_UP_TICKS + SEEK_BASE_TICKS);
    let mut rec_w = whole.slot();
    let mut rec_s = split.slot();
    assert_eq!(
        whole.run_until(&mut Play, land, &mut rec_w),
        RunOutcome::Reached(land)
    );
    assert_eq!(
        split.run_until(&mut Play, land, &mut rec_s),
        RunOutcome::Reached(land)
    );
    let start_audio = whole.hyperscan_audio_position();
    assert_eq!(
        whole.machine().board().cd_drive().head_position(),
        7_500 + 151
    );
    let end = Time::hyperscan(land.edge + two_x);

    let mut pcm_whole = PcmCollector::new();
    run_audio_only(&mut whole, &mut rec_w, end, &mut pcm_whole);
    assert_eq!(pcm_whole.frames.len(), 320);
    assert_eq!(whole.hyperscan_audio_position(), start_audio + 320);
    assert_eq!(
        whole.machine().board().cd_drive().head_position(),
        7_500 + 152
    );
    assert!(whole.machine().board().soc.cd_request().is_some());
    assert_eq!(whole.machine().sdram_word(0x0001_0000), Some(0xffff_ff00));
    assert_eq!(whole.machine().sdram_word(0x0001_0010), Some(0x3332_3130));

    let before = Time::hyperscan(end.edge - 1);
    let mut pcm_split = PcmCollector::new();
    run_audio_only(&mut split, &mut rec_s, before, &mut pcm_split);
    assert_eq!(pcm_split.frames.len(), 319);
    assert_eq!(split.hyperscan_audio_position(), start_audio + 319);
    assert_eq!(
        split.machine().board().cd_drive().head_position(),
        7_500 + 151
    );
    assert_eq!(split.machine().sdram_word(0x0001_0000), Some(0xffff_ff00));
    assert_eq!(split.machine().sdram_word(0x0001_0010), Some(0x3332_3130));
    assert_eq!(split.machine().sdram_word(0x0001_0800), Some(0));
    assert_eq!(split.machine().sdram_word(0x0001_0810), Some(0));
    assert!(split.machine().board().soc.cd_request().is_none());

    let saved = save_file(&split);
    let mut restored = boot();
    load_file(&mut restored, &saved).unwrap();
    let mut rec_r = restored.slot();
    run_audio_only(&mut restored, &mut rec_r, end, &mut pcm_split);
    assert_eq!(pcm_split.frames, pcm_whole.frames);
    assert_eq!(
        restored.machine().board().cd_drive().head_position(),
        7_500 + 152
    );
    assert!(restored.machine().board().soc.cd_request().is_some());
    assert_eq!(restored.machine().scalars(), whole.machine().scalars());
    assert_eq!(
        restored.machine().sdram().bytes(),
        whole.machine().sdram().bytes()
    );

    let settle = Time::hyperscan(end.edge + 10_000_000);
    assert_eq!(
        whole.run_until(&mut Play, settle, &mut rec_w),
        RunOutcome::Reached(settle)
    );
    assert_eq!(
        restored.run_until(&mut Play, settle, &mut rec_r),
        RunOutcome::Reached(settle)
    );
    assert_eq!(
        restored.machine().sdram_word(0x0001_0800),
        Some(0xffff_ff00)
    );
    assert_eq!(
        restored.machine().sdram_word(0x0001_0810),
        Some(0x3433_3231)
    );
    assert_eq!(
        restored.machine().sdram().bytes(),
        whole.machine().sdram().bytes()
    );
}

#[test]
fn round_trip_partial_raster_live_dma_and_partial_cpu_cycle() {
    let discs = synthetic_disc();
    let rom = busy_sdram_rom();
    let power = PowerOn::default();
    let boot = || {
        HyperScanSystem::power_on(
            Setup {
                parallel_rom: Arc::clone(&rom),
                internal_rom: None,
                discs: discs.clone(),
                power,
            },
            INSTANCE,
        )
        .unwrap()
        .unwrap()
    };

    let mut whole = boot();
    let sample_page = 0x0080_0000_usize;
    assert_eq!(
        whole.machine().sdram().bytes()[sample_page],
        power.page_byte([0, 0, 0, 0], 1, 1, u64::try_from(sample_page).unwrap())
    );
    configure_busy_workload(&mut whole);

    let field_target = whole.hyperscan_field_target().unwrap();
    let mut whole_storage = FieldBuf::new();
    let mut whole_pcm = PcmCollector::new();
    let mut rec_w = whole.slot();
    let whole_digest = {
        let mut writer = whole_storage.writer();
        run_av_to(
            &mut whole,
            &mut rec_w,
            field_target.target,
            &mut writer,
            &mut whole_pcm,
        );
        let field = whole.hyperscan_finish_field(field_target, writer).unwrap();
        assert!(field.info.complete);
        field.digest().unwrap()
    };

    let mid_cut = Time::hyperscan(42 * HyperScanTimebase::NTSC_LINE + 613 * 4_704 + 137);
    let mut split = boot();
    configure_busy_workload(&mut split);
    let mut storage = FieldBuf::new();
    let mut split_pcm = PcmCollector::new();
    let mut rec_s = split.slot();
    let mut writer = storage.writer();
    run_av_to(&mut split, &mut rec_s, mid_cut, &mut writer, &mut split_pcm);
    if !split.machine().board().has_active_grant() {
        let next_edge = Time::hyperscan(mid_cut.edge + 4_704);
        run_av_to(
            &mut split,
            &mut rec_s,
            next_edge,
            &mut writer,
            &mut split_pcm,
        );
    }
    assert!(split.machine().sdram_word(0x0008_0000).unwrap() > 0);
    assert_eq!(split.machine().sdram_word(0x0007_0000), Some(0xdead_beef));
    let mid_raster = split.machine().board().soc.tv_raster().unwrap();
    assert_eq!(mid_raster.line, 42);
    assert!(mid_raster.clock > mid_raster.active_start_clock());
    assert!(split.machine().board().soc.ppu_request().is_some());
    assert!(split.machine().board().has_active_grant());

    let saved = save_file(&split);
    let mut restored = boot();
    load_file(&mut restored, &saved).unwrap();
    let mut rec_r = restored.slot();
    run_av_to(
        &mut restored,
        &mut rec_r,
        field_target.target,
        &mut writer,
        &mut split_pcm,
    );
    let restored_field = restored
        .hyperscan_finish_field(field_target, writer)
        .unwrap();
    assert!(restored_field.info.complete);
    assert_eq!(restored_field.digest().unwrap(), whole_digest);
    assert_eq!(split_pcm.frames, whole_pcm.frames);
    assert_eq!(restored.machine().scalars(), whole.machine().scalars());
    assert_eq!(
        restored.machine().sdram().bytes(),
        whole.machine().sdram().bytes()
    );
}

#[test]
fn queued_dma_beat_round_trips_across_savestate() {
    let rom = busy_sdram_rom();
    let boot = || power_on_zero(Arc::clone(&rom), DiscSet::default());
    let mut live = boot();
    live.hyperscan_set_waits(2).unwrap();
    let cut = Time::hyperscan(12_000);
    let mut rec = live.slot();
    assert_eq!(
        live.run_until(&mut Play, cut, &mut rec),
        RunOutcome::Reached(cut)
    );
    assert!(
        live.hyperscan_queue_dma(Request {
            address: 0x0007_0004,
            kind: Kind::Store,
            mask: u32::MAX,
            data: 0xcafe_babe,
        })
        .unwrap()
    );

    let saved = save_file(&live);
    let mut restored = boot();
    load_file(&mut restored, &saved).unwrap();
    let end = Time::hyperscan(cut.edge + 100_000);
    let mut rec_r = restored.slot();
    assert_eq!(
        live.run_until(&mut Play, end, &mut rec),
        RunOutcome::Reached(end)
    );
    assert_eq!(
        restored.run_until(&mut Play, end, &mut rec_r),
        RunOutcome::Reached(end)
    );
    assert_eq!(
        restored.machine().sdram_word(0x0007_0004),
        Some(0xcafe_babe)
    );
    assert_eq!(restored.machine().scalars(), live.machine().scalars());
    assert_eq!(
        restored.machine().sdram().bytes(),
        live.machine().sdram().bytes()
    );
}

#[test]
fn rejects_corrupted_and_mismatched_state_files_atomically() {
    assert_eq!(MACHINE_TAG, *b"HSCN");
    assert_eq!(BEHAVIOUR_EPOCH, 1);

    let rom_a = sleep_rom();
    let mut rom_b = vec![0_u8; 64];
    encode_word(&mut rom_b, 0, SLEEP_INSN);
    rom_b[60] = 0x55;
    let rom_b: Arc<[u8]> = rom_b.into();

    let mut sys_a = power_on_zero(Arc::clone(&rom_a), DiscSet::default());
    let mut rec_a = sys_a.slot();
    let cut = Time::hyperscan(5_000);
    assert_eq!(
        sys_a.run_until(&mut Play, cut, &mut rec_a),
        RunOutcome::Reached(cut)
    );
    let saved = save_file(&sys_a);

    let mut sys_b = power_on_zero(rom_b, DiscSet::default());
    let before_b = sys_b.machine().scalars();
    assert!(load_file(&mut sys_b, &saved).is_err());
    assert_eq!(sys_b.cut(), Time::hyperscan(0));
    assert_eq!(sys_b.machine().scalars(), before_b);

    let mut sys_disc = power_on_zero(Arc::clone(&rom_a), synthetic_disc());
    assert!(load_file(&mut sys_disc, &saved).is_err());
    assert_eq!(sys_disc.cut(), Time::hyperscan(0));

    let scalars = sys_a.machine().scalars();
    let params = sys_a.machine().config();
    assert_eq!(
        Machine::validate_cut(&scalars, params, Time::md(5_000)),
        Err(StateError::InvalidScalar)
    );
    assert_eq!(
        Machine::validate_cut(&scalars, params, Time::hyperscan(4_999)),
        Err(StateError::InvalidScalar)
    );
    let mut bad_lid = scalars;
    bad_lid.drive.lid_open = true;
    assert_eq!(
        Machine::validate_cut(&bad_lid, params, cut),
        Err(StateError::InvalidScalar)
    );
    let mut bad_disc = scalars;
    bad_disc.drive.lid_disc = Some(0);
    assert_eq!(
        Machine::validate_cut(&bad_disc, params, cut),
        Err(StateError::InvalidScalar)
    );

    let mut zero_sys = power_on_zero(rom_a, DiscSet::default());
    assert_eq!(zero_sys.machine().sdram().committed_pages(), 0);
    assert!(
        zero_sys
            .hyperscan_write_sdram(PAGE * 3 + 4, &[1, 2, 3, 4])
            .unwrap()
    );
    assert_eq!(zero_sys.machine().sdram().committed_pages(), 1);
}

struct FaultingSource {
    fault_frame: u32,
}

impl FrameSource for FaultingSource {
    fn identity(&self) -> [u8; 32] {
        [0x42; 32]
    }

    fn media_digest(&self) -> [u8; 32] {
        [0x24; 32]
    }

    fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        if frame == self.fault_frame {
            return Err(MediaFault {
                frame,
                container: String::from("synthetic"),
                path: String::from("fault.bin"),
                code: 5,
                reason: String::from("simulated read error"),
            });
        }
        let sec = build_mode1_sector(frame, frame.saturating_sub(150), 1, 0x11);
        out.raw = sec.raw;
        out.subcode = sec.subcode;
        out.kind = SectorKind::Mode1;
        Ok(())
    }
}

fn faulting_system(fault_frame: u32) -> System<HyperScanSystem> {
    let tracks = vec![CdTrack {
        start: 0,
        index_one: 150,
        data: true,
    }]
    .into_boxed_slice();
    let media = CdMedia::new(tracks, 170)
        .unwrap()
        .with_frame_source(Arc::new(FaultingSource { fault_frame }))
        .unwrap();
    let mut sys = power_on_zero(
        sleep_rom(),
        DiscSet::new(vec![media].into_boxed_slice()).unwrap(),
    );
    assert!(
        sys.hyperscan_write_soc(CD + 0x60, 0x8001_0000, u32::MAX)
            .unwrap()
    );
    assert!(
        sys.hyperscan_write_soc(CD + 0x64, 0x8001_1fff, u32::MAX)
            .unwrap()
    );
    assert!(
        sys.hyperscan_write_soc(CD + 0x68, 0x8001_0000, u32::MAX)
            .unwrap()
    );
    assert!(sys.hyperscan_write_soc(CD + 0x6c, 2048, u32::MAX).unwrap());
    assert!(sys.hyperscan_write_soc(CD + 0x70, 1, u32::MAX).unwrap());
    assert!(sys.hyperscan_write_soc(CD + 0x48, 0x00, u32::MAX).unwrap());
    assert!(sys.hyperscan_write_soc(CD + 0x4c, 0x02, u32::MAX).unwrap());
    assert!(sys.hyperscan_write_soc(CD + 0x50, 0x00, u32::MAX).unwrap());
    assert!(
        sys.hyperscan_write_soc(CD + 0x44, (1 << 8) | CTRL_SEEK, u32::MAX)
            .unwrap()
    );
    sys
}

#[test]
fn media_fault_propagates_cleanly_without_corrupting_prefix() {
    let mut sys = faulting_system(150);
    let target = Time::hyperscan(SPIN_UP_TICKS + SEEK_BASE_TICKS + 10_000);
    let clean_cut = Time::hyperscan(SPIN_UP_TICKS + SEEK_BASE_TICKS - 1);
    let mut recovery = sys.slot();
    let mut pcm = PcmCollector::new();
    let outcome = {
        let mut sink = AvSink {
            video: &mut NullVideo,
            audio: &mut pcm,
        };
        sys.run_hyperscan_with_output(&mut Play, target, &mut recovery, &mut sink)
    };
    match outcome {
        RunOutcome::MediaFault { cut, fault } => {
            assert_eq!(fault.frame, 150);
            assert_eq!(cut, clean_cut);
            assert_eq!(sys.cut(), clean_cut);
            assert!(sys.state().canonical().is_ok());
        }
        other => panic!("expected MediaFault, got {other:?}"),
    }
    assert_eq!(
        u64::try_from(pcm.frames.len()).unwrap(),
        sys.hyperscan_audio_position()
    );

    let mut clean_sys = faulting_system(150);
    let mut clean_rec = clean_sys.slot();
    assert_eq!(
        clean_sys.run_until(&mut Play, clean_cut, &mut clean_rec),
        RunOutcome::Reached(clean_cut)
    );
    assert_eq!(sys.machine().scalars(), clean_sys.machine().scalars());
    assert_eq!(
        sys.machine().sdram().bytes(),
        clean_sys.machine().sdram().bytes()
    );

    let mut retry_sink = AvSink {
        video: &mut NullVideo,
        audio: &mut pcm,
    };
    let retry = sys.run_hyperscan_with_output(&mut Play, target, &mut recovery, &mut retry_sink);
    assert!(matches!(
        retry,
        RunOutcome::MediaFault { cut, fault } if cut == clean_cut && fault.frame == 150
    ));
}

#[test]
fn ycbcr_mid_pair_cut_invariance_matches_whole_field() {
    let rom = sleep_rom();
    let setup = || {
        let mut sys = power_on_zero(Arc::clone(&rom), DiscSet::default());
        paint_rgb565(&mut sys, 0, 320, 240, 0x8040);
        assert!(sys.hyperscan_write_soc(CLOCK + 4, 3, u32::MAX).unwrap());
        assert!(
            sys.hyperscan_write_soc(TV, QVGA_NTSC_YCBCR, u32::MAX)
                .unwrap()
        );
        sys
    };

    let mut whole = setup();
    let target = whole.hyperscan_field_target().unwrap();
    let mut rec_w = whole.slot();
    let mut whole_buf = FieldBuf::new();
    let whole_digest = {
        let mut writer = whole_buf.writer();
        assert_eq!(
            whole.run_hyperscan_with_output(&mut Play, target.target, &mut rec_w, &mut writer),
            RunOutcome::Reached(target.target)
        );
        let field = whole.hyperscan_finish_field(target, writer).unwrap();
        assert!(field.info.complete);
        field.digest().unwrap()
    };

    // Cut strictly between even pixel x=20 (clock 516) and odd pixel x=21 (clock 520) on line 5.
    let mid_pair = Time::hyperscan((5 * 1_716 + 518) * 4_704 + 123);
    let mut split = setup();
    let mut rec_s = split.slot();
    let mut split_buf = FieldBuf::new();
    let mut writer = split_buf.writer();
    assert_eq!(
        split.run_hyperscan_with_output(&mut Play, mid_pair, &mut rec_s, &mut writer),
        RunOutcome::Reached(mid_pair)
    );
    assert!(split.machine().board().soc.tv_pair().is_some());
    let saved = save_file(&split);
    let mut restored = setup();
    load_file(&mut restored, &saved).unwrap();
    let mut rec_r = restored.slot();
    assert_eq!(
        restored.run_hyperscan_with_output(&mut Play, target.target, &mut rec_r, &mut writer),
        RunOutcome::Reached(target.target)
    );
    let restored_field = restored.hyperscan_finish_field(target, writer).unwrap();
    assert!(restored_field.info.complete);
    assert_eq!(restored_field.digest().unwrap(), whole_digest);
}

#[test]
fn rgb555_fade_and_underflow_fields() {
    // RGB555 + fade (128) through Batches emits attenuated non-zero RGB888 pixels.
    let mut rgb555 = power_on_zero(sleep_rom(), DiscSet::default());
    let white555 = vec![0xff_u8; 320 * 240 * 2];
    assert!(rgb555.hyperscan_write_sdram(0, &white555).unwrap());
    assert!(rgb555.hyperscan_write_soc(CLOCK + 4, 3, u32::MAX).unwrap());
    assert!(
        rgb555
            .hyperscan_write_soc(TV, QVGA_NTSC_RGB555, u32::MAX)
            .unwrap()
    );
    assert!(
        rgb555
            .hyperscan_write_soc(TV + 0x0c, 128, u32::MAX)
            .unwrap()
    );
    let t = rgb555.hyperscan_field_target().unwrap();
    let mut rec = rgb555.slot();
    let mut buf = FieldBuf::new();
    {
        let mut writer = buf.writer();
        assert_eq!(
            rgb555.run_hyperscan_with_output(&mut Play, t.target, &mut rec, &mut writer),
            RunOutcome::Reached(t.target)
        );
        let field = rgb555.hyperscan_finish_field(t, writer).unwrap();
        assert!(field.info.complete);
        let expected = PixelCode::rgb888(SourceId::Spg290, Some([127, 127, 127]));
        assert_eq!(field.codes[0], expected);
    }

    // SDRAM disabled during active scanout emits driven black [0, 0, 0] (not blanking).
    let mut underflow = power_on_zero(sleep_rom(), DiscSet::default());
    assert!(underflow.hyperscan_write_sdram(0, &white555).unwrap());
    assert!(
        underflow
            .hyperscan_write_soc(CLOCK + 4, 3, u32::MAX)
            .unwrap()
    );
    assert!(
        underflow
            .hyperscan_write_soc(CLOCK + 0x10, 0, u32::MAX)
            .unwrap()
    );
    assert!(
        underflow
            .hyperscan_write_soc(TV, QVGA_NTSC, u32::MAX)
            .unwrap()
    );
    let t = underflow.hyperscan_field_target().unwrap();
    let mut rec = underflow.slot();
    let mut buf = FieldBuf::new();
    {
        let mut writer = buf.writer();
        assert_eq!(
            underflow.run_hyperscan_with_output(&mut Play, t.target, &mut rec, &mut writer),
            RunOutcome::Reached(t.target)
        );
        let field = underflow.hyperscan_finish_field(t, writer).unwrap();
        assert!(field.info.complete);
        let black = PixelCode::rgb888(SourceId::Spg290, Some([0, 0, 0]));
        assert_eq!(field.codes[0], black);
    }
}

#[test]
fn pal_interlaced_and_start_cut_fields() {
    // PAL interlaced alternates Even and Odd parity with distinct digests.
    let mut pal = power_on_zero(sleep_rom(), DiscSet::default());
    paint_rgb565(&mut pal, 0, 640, 480, 0x2468);
    assert!(pal.hyperscan_write_soc(CLOCK + 4, 3, u32::MAX).unwrap());
    assert!(
        pal.hyperscan_write_soc(TV, VGA_PAL_INTERLACED, u32::MAX)
            .unwrap()
    );
    let mut rec = pal.slot();
    let mut digests = [0_u64; 2];
    for (idx, parity) in [(0, Parity::Even), (1, Parity::Odd)] {
        let t = pal.hyperscan_field_target().unwrap();
        let mut buf = FieldBuf::new();
        let mut writer = buf.writer();
        assert_eq!(
            pal.run_hyperscan_with_output(&mut Play, t.target, &mut rec, &mut writer),
            RunOutcome::Reached(t.target)
        );
        let field = pal.hyperscan_finish_field(t, writer).unwrap();
        assert!(field.info.complete);
        assert_eq!(field.info.standard, VideoStandard::Pal);
        assert_eq!(field.info.parity, parity);
        digests[idx] = field.digest().unwrap();
    }
    assert_ne!(digests[0], digests[1]);

    // Mid-scanline start records `start_cut` and marks the partial field incomplete.
    let mut mid = power_on_zero(sleep_rom(), DiscSet::default());
    assert!(mid.hyperscan_write_soc(CLOCK + 4, 3, u32::MAX).unwrap());
    assert!(mid.hyperscan_write_soc(TV, QVGA_NTSC, u32::MAX).unwrap());
    let start_at = Time::hyperscan(10 * HyperScanTimebase::NTSC_LINE + 500 * 4_704 + 100);
    let mut rec = mid.slot();
    assert_eq!(
        mid.run_until(&mut Play, start_at, &mut rec),
        RunOutcome::Reached(start_at)
    );
    let t = mid.hyperscan_field_target().unwrap();
    let mut buf = FieldBuf::new();
    let mut writer = buf.writer();
    assert_eq!(
        mid.run_hyperscan_with_output(&mut Play, t.target, &mut rec, &mut writer),
        RunOutcome::Reached(t.target)
    );
    let field = mid.hyperscan_finish_field(t, writer).unwrap();
    assert!(!field.info.aligned);
    assert!(!field.info.complete);
    assert_eq!(field.info.start_cut.map(|c| c.raster), Some(10));
}
