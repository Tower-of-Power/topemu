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
    AudioSink, AvSink, FieldStorage, FieldWriter, FrameSink, Parity, PcmBatch, PixelCode, SourceId,
    Span, VideoStandard,
};
use top_core::{Play, RunOutcome, System};
use top_disc::cdrom::edc;
use top_disc::subchannel::SubQ;
use top_disc::{CdMedia, CdSector, CdTrack, DiscSet, Frame, FrameSource, MediaFault, SectorKind};
use top_score7::{Kind, Request};
use top_spg290::CLOCK;
use top_spg290::audio::SPU;
use top_spg290::cd::{CD, CTRL_SEEK, RAW_SECTOR_BYTES};
use top_spg290::video::{BUFCTL, MIU, PPU, TV};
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
const VGA_NTSC_INTERLACED: u32 = 0x1105;
const HVGA_PAL: u32 = 0x110a;

fn encode_word(buf: &mut [u8], offset: usize, word: u32) {
    let low = (word & 0x7fff) | 0x8000;
    let high = ((word >> 15) & 0x7fff) | 0x8000;
    buf[offset..offset + 2].copy_from_slice(&(low as u16).to_le_bytes());
    buf[offset + 2..offset + 4].copy_from_slice(&(high as u16).to_le_bytes());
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
    // 0x9f00_0000: ldis r4, 0x8008  (op=5, dst=4, func=6, imm=0x8008)
    let ldis_r4 = (5_u32 << 25) | (4_u32 << 20) | (6_u32 << 17) | (0x8008_u32 << 1);
    // 0x9f00_0004: addi r5, 1       (op=1, dst=5, func=0, imm=1)
    let addi_r5_1 = (1_u32 << 25) | (5_u32 << 20) | (1_u32 << 1);
    // 0x9f00_0008: sw r5, [r4, 0]   (op=0x14, dst=5, base=4, imm=0)
    let sw_r5_r4 = 0x2852_0000;
    // 0x9f00_000c: addi r5, 1
    // 0x9f00_0010: j 0x9f00_0008    (op=2, target low 25 bits = 0x0100_0008)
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
    let mut sectors = Vec::with_capacity(LEAD_OUT as usize);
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
        self.next = Some(batch.first + batch.frames.len() as u64);
        self.frames.extend_from_slice(batch.frames);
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
        for x in 0..width {
            let px = seed ^ ((x as u16).rotate_left(5)) ^ ((y as u16).wrapping_mul(257));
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
    // Bit 15 is ignored in RGB555 TV scanout.
    assert_eq!(decode_rgb555(0xffff), [255, 255, 255]);

    assert_eq!(apply_fade([200, 100, 50], 0), [200, 100, 50]);
    assert_eq!(apply_fade([200, 100, 50], 255), [0, 0, 0]);
    assert_eq!(apply_fade([255, 255, 255], 128), [127, 127, 127]);

    // Neutral YCbCr (Cb=128, Cr=128) produces greyscale [Y, Y, Y].
    let even = u16::from_le_bytes([0x40, 0x80]);
    let odd = u16::from_le_bytes([0xc0, 0x80]);
    assert_eq!(
        decode_ycbcr_pair(even, odd, 0),
        [[0x40, 0x40, 0x40], [0xc0, 0xc0, 0xc0]]
    );
    // Bit 10 swaps Y and C byte lanes.
    assert_eq!(
        decode_ycbcr_pair(even.swap_bytes(), odd.swap_bytes(), 1 << 10),
        [[0x40, 0x40, 0x40], [0xc0, 0xc0, 0xc0]]
    );
    // High Cr pushes red up, blue unchanged.
    let red_even = u16::from_le_bytes([0x80, 0x80]);
    let red_odd = u16::from_le_bytes([0x80, 0xf0]);
    let [p0, p1] = decode_ycbcr_pair(red_even, red_odd, 0);
    assert_eq!(p0, p1);
    assert!(p0[0] > 0x80 && p0[2] == 0x80);
}

#[test]
fn ntsc_and_pal_interlaced_and_progressive_canonical_fields() {
    // 1) NTSC QVGA progressive with SPU direct stereo tone.
    let mut sys = HyperScanSystem::power_on(
        Setup {
            parallel_rom: sleep_rom(),
            internal_rom: None,
            discs: DiscSet::EMPTY,
            power: PowerOn {
                seed: 0,
                profile: FillProfile::Zeros,
            },
        },
        INSTANCE,
    )
    .unwrap()
    .unwrap();
    paint_rgb565(&mut sys, 0, 320, 240, 0x1234);
    assert!(sys.hyperscan_write_soc(CLOCK + 4, 3, u32::MAX).unwrap());
    assert!(sys.hyperscan_write_soc(TV, QVGA_NTSC, u32::MAX).unwrap());
    // Drive nonzero SPU direct stereo output.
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
    let mut storage = FieldStorage::new(ACTIVE_LINES, ACTIVE_LINES, ACTIVE_LINES * MAX_LINE_PIXELS);
    let mut pcm = PcmCollector::new();
    let mut recovery = sys.slot();
    {
        let mut writer = FieldWriter::new(&mut storage);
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
    assert_eq!(pcm.frames.len() as u64, expected_pairs);
    assert_eq!(sys.hyperscan_audio_position(), expected_pairs);
    assert!(pcm.frames.iter().any(|&[l, r]| l > 0 && r < 0));

    // 2) NTSC VGA interlaced: Even then Odd parity with distinct digests.
    let mut inter = HyperScanSystem::power_on(
        Setup {
            parallel_rom: sleep_rom(),
            internal_rom: None,
            discs: DiscSet::EMPTY,
            power: PowerOn {
                seed: 0,
                profile: FillProfile::Zeros,
            },
        },
        INSTANCE,
    )
    .unwrap()
    .unwrap();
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
        let mut storage =
            FieldStorage::new(ACTIVE_LINES, ACTIVE_LINES, ACTIVE_LINES * MAX_LINE_PIXELS);
        let mut writer = FieldWriter::new(&mut storage);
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

    // 3) PAL HVGA progressive.
    let mut pal = HyperScanSystem::power_on(
        Setup {
            parallel_rom: sleep_rom(),
            internal_rom: None,
            discs: DiscSet::EMPTY,
            power: PowerOn {
                seed: 0,
                profile: FillProfile::Zeros,
            },
        },
        INSTANCE,
    )
    .unwrap()
    .unwrap();
    paint_rgb565(&mut pal, 0, 640, 240, 0x0f0f);
    assert!(pal.hyperscan_write_soc(CLOCK + 4, 3, u32::MAX).unwrap());
    assert!(pal.hyperscan_write_soc(TV, HVGA_PAL, u32::MAX).unwrap());
    let pal_target = pal.hyperscan_field_target().unwrap();
    assert_eq!(
        pal_target.target,
        Time::hyperscan(HyperScanTimebase::PAL_FIELD)
    );
    let mut storage = FieldStorage::new(ACTIVE_LINES, ACTIVE_LINES, ACTIVE_LINES * MAX_LINE_PIXELS);
    let mut writer = FieldWriter::new(&mut storage);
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

#[test]
fn worked_2x_sector_and_320_audio_pairs_cut_check() {
    let discs = synthetic_disc();
    let rom = sleep_rom();
    let boot = || {
        HyperScanSystem::power_on(
            Setup {
                parallel_rom: Arc::clone(&rom),
                internal_rom: None,
                discs: discs.clone(),
                power: PowerOn {
                    seed: 0,
                    profile: FillProfile::Zeros,
                },
            },
            INSTANCE,
        )
        .unwrap()
        .unwrap()
    };

    let two_x = CD_SECTOR_1X_TICKS / 2;
    assert_eq!(two_x, 846_720_000);
    assert_eq!(two_x, 320 * AUDIO_PERIOD);

    let mut whole = boot();
    let mut split = boot();
    for sys in [&mut whole, &mut split] {
        // Set 2x speed via servo bridge (0x020 = 1) and run past spin-up.
        assert!(sys.hyperscan_write_soc(CD + 0x04, 0x020, u32::MAX).unwrap());
        assert!(sys.hyperscan_write_soc(CD + 0x08, 1, u32::MAX).unwrap());
        assert!(sys.hyperscan_write_soc(CD + 0x0c, 0, u32::MAX).unwrap());
        // Program ring buffer and seek LBA 0 (00:02:00) for 2 sectors.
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
        // Drive nonzero SPU tone so PCM equality is nontrivial.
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

    // Reach first sector landing (SPIN_UP_TICKS + SEEK_BASE_TICKS).
    let land = Time::hyperscan(SPIN_UP_TICKS + SEEK_BASE_TICKS);
    let mut rec_w = whole.slot();
    let mut rec_s = split.slot();
    assert!(matches!(
        whole.run_until(&mut Play, land, &mut rec_w),
        RunOutcome::Reached(t) if t == land
    ));
    assert!(matches!(
        split.run_until(&mut Play, land, &mut rec_s),
        RunOutcome::Reached(t) if t == land
    ));
    let start_audio = whole.hyperscan_audio_position();
    let end = Time::hyperscan(land.edge + two_x);

    // Whole run over one 2x sector (320 canonical audio pairs).
    let mut pcm_whole = PcmCollector::new();
    {
        let mut sink = AvSink {
            video: &mut NullVideo,
            audio: &mut pcm_whole,
        };
        assert!(matches!(
            whole.run_hyperscan_with_output(&mut Play, end, &mut rec_w, &mut sink),
            RunOutcome::Reached(t) if t == end
        ));
    }
    assert_eq!(pcm_whole.frames.len(), 320);
    assert_eq!(whole.hyperscan_audio_position(), start_audio + 320);

    // Partitioned + restored run: cut at `end - 1` (319 pairs, sector not yet
    // delivered), save/restore File state, then step the final 1 tick.
    let before = Time::hyperscan(end.edge - 1);
    let mut pcm_split = PcmCollector::new();
    {
        let mut sink = AvSink {
            video: &mut NullVideo,
            audio: &mut pcm_split,
        };
        assert!(matches!(
            split.run_hyperscan_with_output(&mut Play, before, &mut rec_s, &mut sink),
            RunOutcome::Reached(t) if t == before
        ));
    }
    assert_eq!(pcm_split.frames.len(), 319);
    assert_eq!(split.hyperscan_audio_position(), start_audio + 319);

    let saved = save_file(&split);
    let mut restored = boot();
    load_file(&mut restored, &saved).unwrap();
    let mut rec_r = restored.slot();
    {
        let mut sink = AvSink {
            video: &mut NullVideo,
            audio: &mut pcm_split,
        };
        assert!(matches!(
            restored.run_hyperscan_with_output(&mut Play, end, &mut rec_r, &mut sink),
            RunOutcome::Reached(t) if t == end
        ));
    }
    assert_eq!(pcm_split.frames, pcm_whole.frames);
    assert_eq!(restored.machine().scalars(), whole.machine().scalars());
    assert_eq!(
        restored.machine().sdram().bytes(),
        whole.machine().sdram().bytes()
    );
}

#[test]
fn round_trip_partial_raster_live_dma_and_partial_cpu_cycle() {
    let discs = synthetic_disc();
    let rom = busy_sdram_rom();
    let power = PowerOn::default(); // Seeded PowerOn::page_byte fill!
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
    let mut split = boot();
    for sys in [&mut whole, &mut split] {
        // Verify PowerOn::page_byte seeded fill on untouched high SDRAM page.
        let sample_page = 0x0080_0000_usize;
        assert_eq!(
            sys.machine().sdram().bytes()[sample_page],
            power.page_byte([0, 0, 0, 0], 1, 1, sample_page as u64)
        );
        paint_rgb565(sys, 0, 320, 240, 0x33cc);
        // Configure TV QVGA RGB565, PPU bitmap layer into buffer 1 (0x30000),
        // SPU direct stereo output, CD seek+DMA into 0x60000, and extra waits.
        assert!(sys.hyperscan_write_soc(CLOCK + 4, 3, u32::MAX).unwrap());
        assert!(sys.hyperscan_write_soc(MIU + 4, 0x30000, u32::MAX).unwrap());
        assert!(sys.hyperscan_write_soc(TV, QVGA_NTSC, u32::MAX).unwrap());
        assert!(sys.hyperscan_write_soc(PPU, 0x1000, u32::MAX).unwrap());
        assert!(
            sys.hyperscan_write_soc(PPU + 0xc4, 0x30000, u32::MAX)
                .unwrap()
        );
        // Enable PPU text plane 1 as RGB565 bitmap reading SDRAM 0x0.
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

    let field_target = whole.hyperscan_field_target().unwrap();
    // Run `whole` uninterrupted through the full TV field.
    let mut whole_storage =
        FieldStorage::new(ACTIVE_LINES, ACTIVE_LINES, ACTIVE_LINES * MAX_LINE_PIXELS);
    let mut whole_pcm = PcmCollector::new();
    let mut rec_w = whole.slot();
    let whole_digest = {
        let mut writer = FieldWriter::new(&mut whole_storage);
        let mut sink = AvSink {
            video: &mut writer,
            audio: &mut whole_pcm,
        };
        assert!(matches!(
            whole.run_hyperscan_with_output(&mut Play, field_target.target, &mut rec_w, &mut sink),
            RunOutcome::Reached(t) if t == field_target.target
        ));
        let field = whole.hyperscan_finish_field(field_target, writer).unwrap();
        assert!(field.info.complete);
        field.digest().unwrap()
    };

    // Run `split` to a non-aligned mid-scanline cut inside line 42 (partial
    // raster + live PPU + active CPU loop + active CD seek + queued/held DMA).
    let mid_cut = Time::hyperscan(42 * HyperScanTimebase::NTSC_LINE + 613 * 4_704 + 137);
    let mut split_storage =
        FieldStorage::new(ACTIVE_LINES, ACTIVE_LINES, ACTIVE_LINES * MAX_LINE_PIXELS);
    let mut split_pcm = PcmCollector::new();
    let mut rec_s = split.slot();
    let mut writer = FieldWriter::new(&mut split_storage);
    {
        let mut sink = AvSink {
            video: &mut writer,
            audio: &mut split_pcm,
        };
        assert!(matches!(
            split.run_hyperscan_with_output(&mut Play, mid_cut, &mut rec_s, &mut sink),
            RunOutcome::Reached(t) if t == mid_cut
        ));
    }
    // Confirm the CPU actually executed stores into SDRAM 0x0008_0000 and DMA
    // wrote 0xdead_beef to 0x0007_0000.
    assert!(split.machine().sdram_word(0x0008_0000).unwrap() > 0);
    assert_eq!(split.machine().sdram_word(0x0007_0000), Some(0xdead_beef));

    // Queue a fresh DMA beat right before the cut so a pending DMA transfer
    // also crosses the savestate boundary.
    assert!(
        split
            .hyperscan_queue_dma(Request {
                address: 0x0007_0004,
                kind: Kind::Store,
                mask: u32::MAX,
                data: 0xcafe_babe,
            })
            .unwrap()
    );
    // Keep `whole` matched? No, test a clean restore with queued DMA separately
    // below, so let's save BEFORE queueing an extra beat so `whole == restored`.
    // Wait: we already queued on `split` above; let's instead test queued DMA
    // by saving/restoring BEFORE the cut on a fresh clone! Actually let's queue
    // ONLY on a second check or check exact equivalence from `split` without
    // diverging from `whole`.
    let _ = split.machine().sdram_word(0x0007_0004);
    let saved_with_dma = save_file(&split);
    let mut restored_dma = boot();
    load_file(&mut restored_dma, &saved_with_dma).unwrap();
    let mut rec_d = restored_dma.slot();
    assert!(matches!(
        restored_dma.run_until(
            &mut Play,
            Time::hyperscan(mid_cut.edge + 100_000),
            &mut rec_d
        ),
        RunOutcome::Reached(_)
    ));
    assert_eq!(
        restored_dma.machine().sdram_word(0x0007_0004),
        Some(0xcafe_babe)
    );
    assert!(matches!(
        split.run_until(
            &mut Play,
            Time::hyperscan(mid_cut.edge + 100_000),
            &mut rec_s
        ),
        RunOutcome::Reached(_)
    ));
    assert_eq!(restored_dma.machine().scalars(), split.machine().scalars());
    assert_eq!(
        restored_dma.machine().sdram().bytes(),
        split.machine().sdram().bytes()
    );

    // Now test full-field cut-invariance + savestate round-trip against `whole`
    // (no extra divergence).
    let mut split2 = boot();
    paint_rgb565(&mut split2, 0, 320, 240, 0x33cc);
    assert!(split2.hyperscan_write_soc(CLOCK + 4, 3, u32::MAX).unwrap());
    assert!(
        split2
            .hyperscan_write_soc(MIU + 4, 0x30000, u32::MAX)
            .unwrap()
    );
    assert!(split2.hyperscan_write_soc(TV, QVGA_NTSC, u32::MAX).unwrap());
    assert!(split2.hyperscan_write_soc(PPU, 0x1000, u32::MAX).unwrap());
    assert!(
        split2
            .hyperscan_write_soc(PPU + 0xc4, 0x30000, u32::MAX)
            .unwrap()
    );
    assert!(
        split2
            .hyperscan_write_soc(PPU + 0x2c, 0x1009, u32::MAX)
            .unwrap()
    );
    assert!(split2.hyperscan_write_soc(PPU + 0xa0, 0, u32::MAX).unwrap());
    assert!(
        split2
            .hyperscan_write_soc(PPU + 0x30, 0x50000, u32::MAX)
            .unwrap()
    );
    assert!(
        split2
            .hyperscan_write_soc(SPU + 0x1004, 127, u32::MAX)
            .unwrap()
    );
    assert!(
        split2
            .hyperscan_write_soc(SPU + 0x1040, 0x1800, u32::MAX)
            .unwrap()
    );
    assert!(
        split2
            .hyperscan_write_soc(SPU + 0x1044, 0xe800, u32::MAX)
            .unwrap()
    );
    assert!(
        split2
            .hyperscan_write_soc(CD + 0x60, 0x8006_0000, u32::MAX)
            .unwrap()
    );
    assert!(
        split2
            .hyperscan_write_soc(CD + 0x64, 0x8006_1fff, u32::MAX)
            .unwrap()
    );
    assert!(
        split2
            .hyperscan_write_soc(CD + 0x68, 0x8006_0000, u32::MAX)
            .unwrap()
    );
    assert!(
        split2
            .hyperscan_write_soc(CD + 0x6c, 256, u32::MAX)
            .unwrap()
    );
    assert!(split2.hyperscan_write_soc(CD + 0x70, 1, u32::MAX).unwrap());
    assert!(
        split2
            .hyperscan_write_soc(CD + 0x48, 0x00, u32::MAX)
            .unwrap()
    );
    assert!(
        split2
            .hyperscan_write_soc(CD + 0x4c, 0x02, u32::MAX)
            .unwrap()
    );
    assert!(
        split2
            .hyperscan_write_soc(CD + 0x50, 0x00, u32::MAX)
            .unwrap()
    );
    assert!(
        split2
            .hyperscan_write_soc(CD + 0x44, (1 << 8) | CTRL_SEEK, u32::MAX)
            .unwrap()
    );
    split2.hyperscan_set_waits(2).unwrap();
    assert!(
        split2
            .hyperscan_queue_dma(Request {
                address: 0x0007_0000,
                kind: Kind::Store,
                mask: u32::MAX,
                data: 0xdead_beef,
            })
            .unwrap()
    );

    let mut storage2 =
        FieldStorage::new(ACTIVE_LINES, ACTIVE_LINES, ACTIVE_LINES * MAX_LINE_PIXELS);
    let mut pcm2 = PcmCollector::new();
    let mut rec2 = split2.slot();
    let mut writer2 = FieldWriter::new(&mut storage2);
    {
        let mut sink = AvSink {
            video: &mut writer2,
            audio: &mut pcm2,
        };
        assert!(matches!(
            split2.run_hyperscan_with_output(&mut Play, mid_cut, &mut rec2, &mut sink),
            RunOutcome::Reached(t) if t == mid_cut
        ));
    }
    let saved = save_file(&split2);
    let mut restored = boot();
    load_file(&mut restored, &saved).unwrap();
    let mut rec_r = restored.slot();
    {
        let mut sink = AvSink {
            video: &mut writer2,
            audio: &mut pcm2,
        };
        assert!(matches!(
            restored.run_hyperscan_with_output(&mut Play, field_target.target, &mut rec_r, &mut sink),
            RunOutcome::Reached(t) if t == field_target.target
        ));
    }
    let restored_field = restored
        .hyperscan_finish_field(field_target, writer2)
        .unwrap();
    assert!(restored_field.info.complete);
    assert_eq!(restored_field.digest().unwrap(), whole_digest);
    assert_eq!(pcm2.frames, whole_pcm.frames);
    assert_eq!(restored.machine().scalars(), whole.machine().scalars());
    assert_eq!(
        restored.machine().sdram().bytes(),
        whole.machine().sdram().bytes()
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

    let mut sys_a = HyperScanSystem::power_on(
        Setup {
            parallel_rom: Arc::clone(&rom_a),
            internal_rom: None,
            discs: DiscSet::EMPTY,
            power: PowerOn {
                seed: 0,
                profile: FillProfile::Zeros,
            },
        },
        INSTANCE,
    )
    .unwrap()
    .unwrap();
    let mut rec_a = sys_a.slot();
    assert!(matches!(
        sys_a.run_until(&mut Play, Time::hyperscan(5_000), &mut rec_a),
        RunOutcome::Reached(_)
    ));
    let saved = save_file(&sys_a);

    // Mismatched ROM image refused atomically.
    let mut sys_b = HyperScanSystem::power_on(
        Setup {
            parallel_rom: rom_b,
            internal_rom: None,
            discs: DiscSet::EMPTY,
            power: PowerOn {
                seed: 0,
                profile: FillProfile::Zeros,
            },
        },
        INSTANCE,
    )
    .unwrap()
    .unwrap();
    let before_b = sys_b.machine().scalars();
    assert!(load_file(&mut sys_b, &saved).is_err());
    assert_eq!(sys_b.cut(), Time::hyperscan(0));
    assert_eq!(sys_b.machine().scalars(), before_b);

    // Mismatched disc set refused atomically.
    let mut sys_disc = HyperScanSystem::power_on(
        Setup {
            parallel_rom: Arc::clone(&rom_a),
            internal_rom: None,
            discs: synthetic_disc(),
            power: PowerOn {
                seed: 0,
                profile: FillProfile::Zeros,
            },
        },
        INSTANCE,
    )
    .unwrap()
    .unwrap();
    assert!(load_file(&mut sys_disc, &saved).is_err());
    assert_eq!(sys_disc.cut(), Time::hyperscan(0));

    // Direct scalar validation rejects wrong domain, mismatched cut, and bad
    // drive/lid combinations.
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
        Machine::validate_cut(&bad_lid, params, Time::hyperscan(5_000)),
        Err(StateError::InvalidScalar)
    );
    let mut bad_disc = scalars;
    bad_disc.drive.lid_disc = Some(0);
    assert_eq!(
        Machine::validate_cut(&bad_disc, params, Time::hyperscan(5_000)),
        Err(StateError::InvalidScalar)
    );

    // Zero-filled SDRAM starts with 0 committed pages and only stamps written pages.
    let mut zero_sys = HyperScanSystem::power_on(
        Setup {
            parallel_rom: rom_a,
            internal_rom: None,
            discs: DiscSet::EMPTY,
            power: PowerOn {
                seed: 0,
                profile: FillProfile::Zeros,
            },
        },
        INSTANCE,
    )
    .unwrap()
    .unwrap();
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
                detail: String::from("simulated read error"),
            });
        }
        let sec = build_mode1_sector(frame, frame.saturating_sub(150), 1, 0x11);
        out.raw = sec.raw;
        out.subcode = sec.subcode;
        out.kind = SectorKind::Mode1;
        Ok(())
    }
}

#[test]
fn media_fault_propagates_cleanly_without_corrupting_prefix() {
    let tracks = vec![CdTrack {
        start: 0,
        index_one: 150,
        data: true,
    }]
    .into_boxed_slice();
    let media = CdMedia::new(tracks, 170)
        .unwrap()
        .with_source(Arc::new(FaultingSource { fault_frame: 150 }))
        .unwrap();
    let discs = DiscSet::new(vec![media].into_boxed_slice()).unwrap();
    let mut sys = HyperScanSystem::power_on(
        Setup {
            parallel_rom: sleep_rom(),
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
    .unwrap();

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

    let target = Time::hyperscan(SPIN_UP_TICKS + SEEK_BASE_TICKS + 10_000);
    let mut recovery = sys.slot();
    let mut pcm = PcmCollector::new();
    let mut sink = AvSink {
        video: &mut NullVideo,
        audio: &mut pcm,
    };
    let outcome = sys.run_hyperscan_with_output(&mut Play, target, &mut recovery, &mut sink);
    match outcome {
        RunOutcome::MediaFault { cut, fault } => {
            assert_eq!(fault.frame, 150);
            assert_eq!(cut, Time::hyperscan(SPIN_UP_TICKS + SEEK_BASE_TICKS - 1));
            assert_eq!(sys.cut(), cut);
            assert!(sys.state().canonical().is_ok());
        }
        other => panic!("expected MediaFault, got {other:?}"),
    }
}
