// SPDX-License-Identifier: MPL-2.0
//! Issue `#752` (`I-3DO-OPT`) synthetic tests for flow-controlled Fast CD,
//! ADR-0026 ARM60 clock multipliers, Fast CEL timing, identity separation,
//! mid-transfer/mid-CEL savestate round-trips, and `t-1`/`t`/`t+1` tie witnesses.
//!
//! All inline `ARMv3` big-endian instruction words below were assembled with
//! `/usr/bin/llvm-mc --triple=armeb-none-eabi --show-encoding`.

use alloc::{boxed::Box, vec, vec::Vec};
use core::convert::Infallible;
use core::num::NonZeroU64;

use top_bus::{
    Apply, CycleKind, Event, Flow, Observer, ProbeEvent,
    av::{FrameSink, PixelCode, SourceId, Span},
};
use top_clio::VdlDmaControl;
use top_madam::{CelPhase, ccb_flags, cel_status, mctl};
use top_state::{MemBlock, MemClass, MemId, xxh64};
use top_time::{Ratio, TdoStandard, TdoTimebase, Time};

use super::{
    ARM_MASTER_ID, DRIVE_BUF_KEY, DRIVE_BUF_LEN, DriveTiming, MADAM_CEL_MASTER_ID, MeiDrive,
    PREGAP_FRAMES, ROM_LEN, Tdo, TdoBootError, TdoCdSpeed, TdoCelSpeed, TdoClockMultiplier,
    TdoClockMultiplierError, TdoConfig, TdoDisc, TdoExecutionProfile, TdoFirmware,
    TdoFirmwareClass, TdoProfile, frame_to_msf, msf_to_frame,
    prelude::*,
    qualified_tdo_cd_speeds, tdo_cd_speed_native_only_reason, tdo_cd_speed_qualification,
    tests::{file_bytes, positional_bytes, run_to, tamper},
};
use top_core::{CdMedia, CdSector, CdTrack, Inspect, Rewind, RunOutcome, System, TableKind};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

// Tight deterministic counter loop in ROM1: increments r4 forever.
const ROM_ARM_COUNT_LOOP: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018), // ldr pc, [pc, #24]
    (0x0004, 0xEAFF_FFFE), // b .
    (0x0008, 0xEAFF_FFFE),
    (0x000C, 0xEAFF_FFFE),
    (0x0010, 0xEAFF_FFFE),
    (0x0014, 0xEAFF_FFFE),
    (0x0018, 0xEAFF_FFFE),
    (0x001C, 0xEAFF_FFFE),
    (0x0020, 0x0300_0040),
    (0x0040, 0xE3A0_4000), // mov r4, #0
    (0x0044, 0xE284_4001), // loop: add r4, r4, #1
    (0x0048, 0xEAFF_FFFD), // b loop
];

// Parameterized MEI XBUS DMA read ROM: arms MADAM XBUS DMA into DRAM 0x0001_0000,
// sends 7-byte MEI 0x10 read command at 0x0300_0100, counts CLIO INT0.DEXINT polls
// in r5, reads the 2-byte status reply into r8/r9, and latches r6 = 0x55.
fn build_dma_read_rom(byte_len: u32, start_frame: u32, sector_count: u8) -> Box<[u8]> {
    let (m, s, f) = frame_to_msf(start_frame);
    let cmd_hi = u32::from_be_bytes([0x10, m, s, f]);
    let cmd_lo = u32::from_be_bytes([0x00, 0x00, sector_count, 0x00]);
    let words: &[(u32, u32)] = &[
        (0x0000, 0xE59F_F018), // ldr pc, [pc, #24]
        (0x0004, 0xEAFF_FFFE),
        (0x0008, 0xEAFF_FFFE),
        (0x000C, 0xEAFF_FFFE),
        (0x0010, 0xEAFF_FFFE),
        (0x0014, 0xEAFF_FFFE),
        (0x0018, 0xEAFF_FFFE),
        (0x001C, 0xEAFF_FFFE),
        (0x0020, 0x0300_0040),
        (0x0040, 0xE59F_1098), // ldr r1, [pc, #152]  ; 0x00E0 -> CLIO
        (0x0044, 0xE59F_8098), // ldr r8, [pc, #152]  ; 0x00E4 -> MADAM
        (0x0048, 0xE3A0_0000), // mov r0, #0
        (0x004C, 0xE580_0100), // str r0, [r0, #0x100] ; drop overlay
        (0x0050, 0xE581_0500), // str r0, [r1, #0x500] ; select unit 0
        (0x0054, 0xE59F_008C), // ldr r0, [pc, #140]  ; 0x00E8 -> dst
        (0x0058, 0xE588_0540), // str r0, [r8, #0x540]
        (0x005C, 0xE59F_0088), // ldr r0, [pc, #136]  ; 0x00EC -> len - 4
        (0x0060, 0xE588_0544), // str r0, [r8, #0x544]
        (0x0064, 0xE59F_0084), // ldr r0, [pc, #132]  ; 0x00F0 -> xfrcnt
        (0x0068, 0xE581_040C), // str r0, [r1, #0x40c]
        (0x006C, 0xE3A0_0B02), // mov r0, #0x800       ; DMAON
        (0x0070, 0xEA00_0026), // b release_xbus_and_enable_dma
        (0x0074, 0xE3A0_0601), // mov r0, #0x100000    ; DMAREQEN bit 20
        (0x0078, 0xE581_0304), // str r0, [r1, #0x304]
        (0x007C, 0xE59F_4070), // ldr r4, [pc, #112]  ; 0x00F4 -> cmd_10
        (0x0080, 0xE3A0_7000), // mov r7, #0
        (0x0084, 0xE7D4_0007), // send_loop: ldrb r0, [r4, r7]
        (0x0088, 0xE581_0580), // str r0, [r1, #0x580]
        (0x008C, 0xE287_7001), // add r7, r7, #1
        (0x0090, 0xE357_0007), // cmp r7, #7
        (0x0094, 0x1AFF_FFFA), // bne send_loop
        (0x0098, 0xE3A0_5000), // mov r5, #0
        (0x009C, 0xE591_0040), // wait_dex: ldr r0, [r1, #0x40]
        (0x00A0, 0xE285_5001), // add r5, r5, #1
        (0x00A4, 0xE310_0202), // tst r0, #0x2000_0000
        (0x00A8, 0x0AFF_FFFB), // beq wait_dex
        (0x00AC, 0xE591_0540), // wait_stat: ldr r0, [r1, #0x540]
        (0x00B0, 0xE310_0010), // tst r0, #0x10
        (0x00B4, 0x0AFF_FFFC), // beq wait_stat
        (0x00B8, 0xE591_8580), // ldr r8, [r1, #0x580]
        (0x00BC, 0xE591_9580), // ldr r9, [r1, #0x580]
        (0x00C0, 0xE3A0_6055), // mov r6, #0x55
        (0x00C4, 0xEAFF_FFFE), // b .
        (0x00E0, 0x0340_0000), // CLIO
        (0x00E4, 0x0330_0000), // MADAM
        (0x00E8, 0x0001_0000), // DRAM dst
        (0x00EC, byte_len - 4),
        (0x00F0, byte_len),
        (0x00F4, 0x0300_0100), // cmd_10 ptr
        (0x0100, cmd_hi),
        (0x0104, cmd_lo),
        (0x0110, 0xE3A0_C080), // mov r12, #0x80 ; ARMCTL
        (0x0114, 0xE581_C404), // str r12, [r1, #0x404] ; release XBUS
        (0x0118, 0xE581_0400), // str r0, [r1, #0x400] ; SetExpCtl
        (0x011C, 0xEAFF_FFD4), // b 0x0074
    ];
    build_rom(words)
}

// Reuses the verified PIO multi-sector tie ROM layout from `drive_tests.rs`:
// reads 2 data sectors via PIO, sets r5=1 after sector 0 drains, then polls
// RD_POL (0x0340_0540) and records poll + first byte of sector 1 in DRAM 0x0600/0x0604.
const ROM_FAST_CD_PIO_TIE: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018),
    (0x0004, 0xEAFF_FFFE),
    (0x0008, 0xEAFF_FFFE),
    (0x000C, 0xEAFF_FFFE),
    (0x0010, 0xEAFF_FFFE),
    (0x0014, 0xEAFF_FFFE),
    (0x0018, 0xEAFF_FFFE),
    (0x001C, 0xEAFF_FFFE),
    (0x0020, 0x0300_0040),
    (0x0040, 0xE59F_1078), // ldr r1, =0x0340_0000 (0x00C0)
    (0x0044, 0xE3A0_0000), // mov r0, #0
    (0x0048, 0xE580_0100), // str r0, [r0, #0x100]
    (0x004C, 0xE581_0500), // str r0, [r1, #0x500]
    (0x0050, 0xE59F_406C), // ldr r4, =0x0300_00D0 (0x00C4)
    (0x0054, 0xE3A0_7000), // mov r7, #0
    (0x0058, 0xE7D4_0007), // send: ldrb r0, [r4, r7]
    (0x005C, 0xE581_0580), // str r0, [r1, #0x580]
    (0x0060, 0xE287_7001), // add r7, r7, #1
    (0x0064, 0xE357_0007), // cmp r7, #7
    (0x0068, 0x1AFF_FFFA), // bne send
    (0x006C, 0xE591_0540), // wait_s0: ldr r0, [r1, #0x540]
    (0x0070, 0xE310_0020), // tst r0, #0x20
    (0x0074, 0x0AFF_FFFC), // beq wait_s0
    (0x0078, 0xE3A0_7B02), // mov r7, #0x800 (2048)
    (0x007C, 0xE591_05C0), // drain0: ldr r0, [r1, #0x5C0]
    (0x0080, 0xE257_7001), // subs r7, r7, #1
    (0x0084, 0x1AFF_FFFC), // bne drain0
    (0x0088, 0xE3A0_5001), // mov r5, #1
    (0x008C, 0xE59F_3034), // ldr r3, =0x0000_0600 (0x00C8)
    (0x0090, 0xE591_2540), // ldr r2, [r1, #0x540] ; tied RD_POL
    (0x0094, 0xE583_2000), // str r2, [r3]
    (0x0098, 0xE591_0540), // wait_s1: ldr r0, [r1, #0x540]
    (0x009C, 0xE310_0020), // tst r0, #0x20
    (0x00A0, 0x0AFF_FFFC), // beq wait_s1
    (0x00A4, 0xE591_05C0), // ldr r0, [r1, #0x5C0]
    (0x00A8, 0xE583_0004), // str r0, [r3, #4]
    (0x00AC, 0xE3A0_6001), // mov r6, #1
    (0x00B0, 0xEAFF_FFFE), // b .
    (0x00C0, 0x0340_0000),
    (0x00C4, 0x0300_00D0),
    (0x00C8, 0x0000_0600),
    (0x00D0, 0x1000_0200),
    (0x00D4, 0x0000_0200),
];

// Drops reset overlay, configures MADAM, launches CCB at DRAM 0x0200, counts
// SPRON polls in r6, reads VRAM[0] into r7 and Status into r9, then halts.
const ROM_CEL_POLL: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018),
    (0x0004, 0xEAFF_FFFE),
    (0x0008, 0xEAFF_FFFE),
    (0x000C, 0xEAFF_FFFE),
    (0x0010, 0xEAFF_FFFE),
    (0x0014, 0xEAFF_FFFE),
    (0x0018, 0xEAFF_FFFE),
    (0x001C, 0xEAFF_FFFE),
    (0x0020, 0x0300_0040),
    (0x0040, 0xE3A0_0000), // mov r0, #0
    (0x0044, 0xE580_0100), // str r0, [r0, #0x100]
    (0x0048, 0xE59F_1058), // ldr r1, =MADAM (0x00A8)
    (0x004C, 0xE59F_0058), // ldr r0, =REGCTL0 (0x00AC)
    (0x0050, 0xE581_0130), // str r0, [r1, #0x130]
    (0x0054, 0xE59F_0054), // ldr r0, =REGCTL1 (0x00B0)
    (0x0058, 0xE581_0134), // str r0, [r1, #0x134]
    (0x005C, 0xE59F_3050), // ldr r3, =VRAM (0x00B4)
    (0x0060, 0xE581_3138), // str r3, [r1, #0x138] ; REGCTL2 (read base)
    (0x0064, 0xE581_313C), // str r3, [r1, #0x13C] ; REGCTL3 (write base)
    (0x0068, 0xE59F_0048), // ldr r0, =CCOBCTL0 (0x00B8)
    (0x006C, 0xE581_0110), // str r0, [r1, #0x110]
    (0x0070, 0xE3A0_0C02), // mov r0, #0x200
    (0x0074, 0xE581_05A4), // str r0, [r1, #0x5A4]
    (0x0078, 0xE3A0_6000), // mov r6, #0
    (0x007C, 0xE3A0_0001), // mov r0, #1
    (0x0080, 0xE581_0100), // str r0, [r1, #0x100] ; SPRSTRT
    (0x0084, 0xE591_0028), // poll: ldr r0, [r1, #0x28]
    (0x0088, 0xE310_0010), // tst r0, #0x10
    (0x008C, 0x1286_6001), // addne r6, r6, #1
    (0x0090, 0x1AFF_FFFB), // bne poll
    (0x0094, 0xE593_7000), // ldr r7, [r3]
    (0x0098, 0xE591_9028), // ldr r9, [r1, #0x28]
    (0x009C, 0xE3A0_8055), // mov r8, #0x55
    (0x00A0, 0xEAFF_FFFE), // b .
    (0x00A8, 0x0330_0000), // MADAM
    (0x00AC, 0x0000_1414), // REGCTL0 (320px read+write)
    (0x00B0, 0x00EF_013F), // REGCTL1 (319, 239)
    (0x00B4, 0x0020_0000), // VRAM
    (0x00B8, 0x2000_0000), // CCOBCTL0 (bit0=math)
];

// Drops reset overlay, configures MADAM, primes NEXTCCB = 0x0200, sets r0 = 1,
// and jumps to DRAM 0x0400 where the test places SPRSTRT + N*NOP + LDR VRAM.
const ROM_CEL_TIE_DRAM: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018),
    (0x0004, 0xEAFF_FFFE),
    (0x0008, 0xEAFF_FFFE),
    (0x000C, 0xEAFF_FFFE),
    (0x0010, 0xEAFF_FFFE),
    (0x0014, 0xEAFF_FFFE),
    (0x0018, 0xEAFF_FFFE),
    (0x001C, 0xEAFF_FFFE),
    (0x0020, 0x0300_0040),
    (0x0040, 0xE3A0_0000), // mov r0, #0
    (0x0044, 0xE580_0100), // str r0, [r0, #0x100]
    (0x0048, 0xE59F_1030), // ldr r1, =MADAM (0x0080)
    (0x004C, 0xE59F_0030), // ldr r0, =REGCTL0 (0x0084)
    (0x0050, 0xE581_0130), // str r0, [r1, #0x130]
    (0x0054, 0xE59F_002C), // ldr r0, =REGCTL1 (0x0088)
    (0x0058, 0xE581_0134), // str r0, [r1, #0x134]
    (0x005C, 0xE59F_3028), // ldr r3, =VRAM (0x008C)
    (0x0060, 0xE581_313C), // str r3, [r1, #0x13C]
    (0x0064, 0xE59F_0024), // ldr r0, =CCOBCTL0 (0x0090)
    (0x0068, 0xE581_0110), // str r0, [r1, #0x110]
    (0x006C, 0xE3A0_0C02), // mov r0, #0x200
    (0x0070, 0xE581_05A4), // str r0, [r1, #0x5A4]
    (0x0074, 0xE3A0_0001), // mov r0, #1
    (0x0078, 0xE3A0_FC04), // mov pc, #0x400
    (0x0080, 0x0330_0000),
    (0x0084, 0x0000_1414),
    (0x0088, 0x00EF_013F),
    (0x008C, 0x0020_0000),
    (0x0090, 0x6000_0000),
];

fn build_rom(words: &[(u32, u32)]) -> Box<[u8]> {
    let mut rom = vec![0u8; ROM_LEN];
    for &(addr, word) in words {
        let idx = usize::try_from(addr).unwrap();
        rom[idx..idx + 4].copy_from_slice(&word.to_be_bytes());
    }
    rom.into_boxed_slice()
}

fn write_dram_words(sys: &mut System<Tdo>, offset: usize, words: &[u32]) {
    for (idx, &word) in words.iter().enumerate() {
        assert!(tamper(sys, |m| m
            .bus
            .dram
            .write(offset + idx * 4, &word.to_be_bytes())));
    }
}

fn write_vram_words(sys: &mut System<Tdo>, offset: usize, words: &[u32]) {
    for (idx, &word) in words.iter().enumerate() {
        assert!(tamper(sys, |m| m
            .bus
            .vram
            .write(offset + idx * 4, &word.to_be_bytes())));
    }
}

fn read_dram_be32(sys: &System<Tdo>, addr: usize) -> u32 {
    let b = &sys.tdo_dram()[addr..addr + 4];
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn synthetic_data_sector(lba: u32) -> CdSector {
    let mut raw = [0u8; 2352];
    raw[..12].copy_from_slice(&[
        0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00,
    ]);
    let (m, s, f) = frame_to_msf(lba + PREGAP_FRAMES);
    raw[12] = m;
    raw[13] = s;
    raw[14] = f;
    raw[15] = 1;
    let seed = (lba & 0xFF).to_le_bytes()[0];
    for (idx, byte) in raw[16..2064].iter_mut().enumerate() {
        let low = (idx & 0xFF).to_le_bytes()[0];
        let hi = ((idx >> 8) & 0x07).to_le_bytes()[0];
        *byte = seed.wrapping_mul(29).wrapping_add(low) ^ hi.wrapping_mul(17);
    }
    CdSector {
        raw,
        subcode: [0; 96],
    }
}

fn synthetic_audio_sector(tag: u8) -> CdSector {
    let mut raw = [0u8; 2352];
    for (idx, byte) in raw.iter_mut().enumerate() {
        let low = (idx & 0xFF).to_le_bytes()[0];
        *byte = tag ^ low.wrapping_mul(3);
    }
    CdSector {
        raw,
        subcode: [0; 96],
    }
}

fn make_mixed_disc(data_sectors: u32, audio_sectors: u32) -> TdoDisc {
    let t2_start = PREGAP_FRAMES + data_sectors;
    let lead_out = t2_start + audio_sectors;
    let tracks = vec![
        CdTrack {
            start: 0,
            index_one: PREGAP_FRAMES,
            data: true,
        },
        CdTrack {
            start: t2_start,
            index_one: t2_start,
            data: false,
        },
    ];
    let mut sectors = Vec::with_capacity(usize::try_from(lead_out).unwrap());
    for _ in 0..PREGAP_FRAMES {
        sectors.push(CdSector {
            raw: [0; 2352],
            subcode: [0; 96],
        });
    }
    for lba in 0..data_sectors {
        sectors.push(synthetic_data_sector(lba));
    }
    for a in 0..audio_sectors {
        let tag = (0x50 + (a & 0x3F)).to_le_bytes()[0];
        sectors.push(synthetic_audio_sector(tag));
    }
    let media = CdMedia::try_new(tracks.into_boxed_slice(), lead_out)
        .unwrap()
        .with_sectors(sectors.into_boxed_slice())
        .unwrap();
    TdoDisc::from_media(media).unwrap()
}

fn send_mei_cmd(drive: &mut MeiDrive, cmd: [u8; 7], timing: DriveTiming) {
    for byte in cmd {
        drive.write_command(byte, timing);
    }
}

#[derive(Default)]
struct CycleTrace {
    cycles: Vec<(u8, Event)>,
    cel_end_at: Option<u64>,
}

impl Observer for CycleTrace {
    type Reason = Infallible;
    const ENABLED: bool = true;

    fn event(&mut self, master: u8, event: &Event) {
        self.cycles.push((master, *event));
    }

    fn apply(&mut self, _resource: u16, event: &Apply) {
        if event.source == top_bus::SourceId::Master(MADAM_CEL_MASTER_ID)
            && event.class == top_bus::Class::Sample
            && event.written & cel_status::SPREND != 0
        {
            self.cel_end_at = Some(event.at.edge);
        }
    }

    fn probe(&mut self, _event: &ProbeEvent, _resumed: bool) -> Flow<Self::Reason> {
        Flow::Continue
    }
}

impl Rewind for CycleTrace {
    type Mark = (usize, Option<u64>);

    fn mark(&mut self) -> Self::Mark {
        (self.cycles.len(), self.cel_end_at)
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        let (cycles, cel_end_at) = *mark;
        self.cycles.truncate(cycles);
        self.cel_end_at = cel_end_at;
    }
}

#[test]
fn arm_clock_multiplier_admitted_and_rejected_ratios() {
    let ntsc = TdoTimebase::new(TdoStandard::Ntsc);
    let pal = TdoTimebase::new(TdoStandard::Pal);

    let expected = [
        (
            TdoClockMultiplier::X1,
            (1, 1),
            "1x",
            (21_168, 10_584),
            (1_248_912, 624_456),
            false,
        ),
        (
            TdoClockMultiplier::X6_5,
            (6, 5),
            "6/5",
            (17_640, 8_820),
            (1_040_760, 520_380),
            true,
        ),
        (
            TdoClockMultiplier::X3_2,
            (3, 2),
            "3/2",
            (14_112, 7_056),
            (832_608, 416_304),
            true,
        ),
        (
            TdoClockMultiplier::X8_5,
            (8, 5),
            "8/5",
            (13_230, 6_615),
            (780_570, 390_285),
            true,
        ),
        (
            TdoClockMultiplier::X9_5,
            (9, 5),
            "9/5",
            (11_760, 5_880),
            (693_840, 346_920),
            true,
        ),
        (
            TdoClockMultiplier::X2,
            (2, 1),
            "2x",
            (10_584, 5_292),
            (624_456, 312_228),
            true,
        ),
        (
            TdoClockMultiplier::X3,
            (3, 1),
            "3x",
            (7_056, 3_528),
            (416_304, 208_152),
            true,
        ),
        (
            TdoClockMultiplier::X4,
            (4, 1),
            "4x",
            (5_292, 2_646),
            (312_228, 156_114),
            true,
        ),
    ];

    for (mult, (p, q), key, ntsc_p, pal_p, overclock) in expected {
        assert_eq!(TdoClockMultiplier::try_from_parts(p, q), Ok(mult));
        let ratio = Ratio::new(u16::try_from(p).unwrap(), u16::try_from(q).unwrap()).unwrap();
        assert_eq!(TdoClockMultiplier::try_from_ratio(ratio), Ok(mult));
        assert_eq!(TdoClockMultiplier::from_key(key), Ok(mult));
        assert_eq!(mult.key(), key);
        assert_eq!(mult.is_overclock(), overclock);
        assert_eq!(mult.arm_bus_periods(ntsc), ntsc_p);
        assert_eq!(mult.arm_bus_periods(pal), pal_p);
    }

    // Unreduced equivalent ratios and decimal key aliases succeed cleanly.
    assert_eq!(
        TdoClockMultiplier::try_from_parts(12, 10),
        Ok(TdoClockMultiplier::X6_5)
    );
    assert_eq!(
        TdoClockMultiplier::from_key("1.5x"),
        Ok(TdoClockMultiplier::X3_2)
    );
    assert_eq!(
        TdoClockMultiplier::from_key("stock"),
        Ok(TdoClockMultiplier::X1)
    );
}

#[test]
fn arm_clock_multiplier_rejects_underclocks_eleven_tenths_and_out_of_range() {
    // Excluded underclocks (0.5x - 0.9x).
    for (p, q, key) in [
        (1, 2, "0.5x"),
        (3, 5, "0.6x"),
        (7, 10, "0.7x"),
        (4, 5, "0.8x"),
        (9, 10, "0.9x"),
    ] {
        assert_eq!(
            TdoClockMultiplier::try_from_parts(p, q),
            Err(TdoClockMultiplierError::UnderclockNotAdmitted { num: p, den: q })
        );
        assert_eq!(
            TdoClockMultiplier::from_key(key),
            Err(TdoClockMultiplierError::UnderclockNotAdmitted { num: p, den: q })
        );
    }

    // Excluded 11/10 and non-grid binary32-like ratios.
    assert_eq!(
        TdoClockMultiplier::try_from_parts(11, 10),
        Err(TdoClockMultiplierError::UnsupportedRatio { num: 11, den: 10 })
    );
    assert_eq!(
        TdoClockMultiplier::from_key("11/10"),
        Err(TdoClockMultiplierError::UnsupportedRatio { num: 11, den: 10 })
    );
    assert_eq!(
        TdoClockMultiplier::from_key("1.1x"),
        Err(TdoClockMultiplierError::UnsupportedRatio { num: 11, den: 10 })
    );
    assert_eq!(
        TdoClockMultiplier::try_from_parts(15_000_001, 12_500_000),
        Err(TdoClockMultiplierError::UnsupportedRatio {
            num: 15_000_001,
            den: 12_500_000,
        })
    );

    // Out-of-range ratios (> 4x), zero parts, and invalid keys.
    assert_eq!(
        TdoClockMultiplier::try_from_parts(5, 1),
        Err(TdoClockMultiplierError::ExceedsMaximum { num: 5, den: 1 })
    );
    assert_eq!(
        TdoClockMultiplier::try_from_parts(9, 2),
        Err(TdoClockMultiplierError::ExceedsMaximum { num: 9, den: 2 })
    );
    assert_eq!(
        TdoClockMultiplier::from_key("5x"),
        Err(TdoClockMultiplierError::ExceedsMaximum { num: 5, den: 1 })
    );
    assert_eq!(
        TdoClockMultiplier::try_from_parts(0, 1),
        Err(TdoClockMultiplierError::InvalidRatio)
    );
    assert_eq!(
        TdoClockMultiplier::try_from_parts(1, 0),
        Err(TdoClockMultiplierError::InvalidRatio)
    );
    assert_eq!(
        TdoClockMultiplier::from_key("turbo"),
        Err(TdoClockMultiplierError::UnknownKey)
    );
}

#[test]
fn arm_clock_multiplier_live_throughput_preserves_stock_clocks() {
    let rom = build_rom(ROM_ARM_COUNT_LOOP);
    let cut = 50_000_000u64;
    let mut prev_count = 0u32;
    let mut base_raster = None;
    let mut base_audio = None;
    for mult in TdoClockMultiplier::ALL {
        let cfg = TdoConfig::stock(TdoProfile::Fz1Usa)
            .with_multiplier_ratio(mult.ratio())
            .unwrap();
        let fw = TdoFirmware::synthetic(rom.clone(), None).unwrap();
        let mut sys = System::<Tdo>::tdo_power_on(cfg, fw, INSTANCE).unwrap();
        run_to(&mut sys, cut);
        let count = sys.tdo_registers().r[4];
        assert!(count > prev_count, "expected {mult:?} > previous");
        prev_count = count;
        let raster = (sys.tdo_clio().vcnt(), sys.tdo_clio().hcnt());
        let audio = sys.tdo_audio().output_index;
        if let Some(expected_raster) = base_raster {
            assert_eq!(raster, expected_raster, "raster clock drifted at {mult:?}");
            assert_eq!(
                audio,
                base_audio.unwrap(),
                "audio clock drifted at {mult:?}"
            );
        } else {
            base_raster = Some(raster);
            base_audio = Some(audio);
        }
    }
}

#[test]
fn fast_cd_qualified_vs_rejected_board_ceilings() {
    let rom = build_rom(ROM_ARM_COUNT_LOOP);
    let fw = TdoFirmware::synthetic(rom, None).unwrap();

    // Panasonic discrete MEI boards admit all flow-controlled speeds through Max.
    for profile in [
        TdoProfile::Fz1Usa,
        TdoProfile::Fz1Japan,
        TdoProfile::Fz10UsaEarly,
    ] {
        let qual = tdo_cd_speed_qualification(profile, TdoFirmwareClass::Stock);
        assert_eq!(qual.ceiling, TdoCdSpeed::Max);
        assert_eq!(qual.qualified, &TdoCdSpeed::ALL);
        assert!(qual.restriction_reason.is_none());
        assert!(tdo_cd_speed_native_only_reason(profile, TdoFirmwareClass::Stock).is_none());
        for speed in TdoCdSpeed::ALL {
            let cfg = TdoConfig::stock(profile).with_cd_speed(speed);
            assert!(System::<Tdo>::tdo_power_on(cfg, fw.clone(), INSTANCE).is_ok());
        }
    }

    // GoldStar GDO-101M admits up to 8x and rejects 16x / Max with an explicit reason.
    let gs_qual =
        tdo_cd_speed_qualification(TdoProfile::GoldStarGdo101mUsa, TdoFirmwareClass::Stock);
    assert_eq!(gs_qual.ceiling, TdoCdSpeed::Fast8x);
    assert_eq!(
        qualified_tdo_cd_speeds(TdoProfile::GoldStarGdo101mUsa, TdoFirmwareClass::Stock),
        &[TdoCdSpeed::Native, TdoCdSpeed::Fast4x, TdoCdSpeed::Fast8x]
    );
    assert!(gs_qual.restriction_reason.is_some());
    assert!(
        System::<Tdo>::tdo_power_on(
            TdoConfig::stock(TdoProfile::GoldStarGdo101mUsa).with_cd_speed(TdoCdSpeed::Fast8x),
            fw.clone(),
            INSTANCE,
        )
        .is_ok()
    );
    for rejected in [TdoCdSpeed::Fast16x, TdoCdSpeed::Max] {
        let err = System::<Tdo>::tdo_power_on(
            TdoConfig::stock(TdoProfile::GoldStarGdo101mUsa).with_cd_speed(rejected),
            fw.clone(),
            INSTANCE,
        )
        .err()
        .expect("rate above GoldStar ceiling must fail");
        assert!(matches!(
            err,
            TdoBootError::UnsupportedCdSpeed {
                profile: TdoProfile::GoldStarGdo101mUsa,
                requested,
                ceiling: TdoCdSpeed::Fast8x,
                reason,
            } if requested == rejected && !reason.is_empty()
        ));
    }

    // Provisional / Anvil / unqualified rows are Native-only with explicit reasons.
    for profile in [
        TdoProfile::SanyoTryJapan,
        TdoProfile::Fz10EuropeAnvil,
        TdoProfile::Fz10JapanAnvil,
        TdoProfile::Fz1Europe,
    ] {
        let reason = tdo_cd_speed_native_only_reason(profile, TdoFirmwareClass::Stock)
            .expect("native-only profile must report explicit reason");
        assert!(!reason.is_empty());
        assert_eq!(
            qualified_tdo_cd_speeds(profile, TdoFirmwareClass::Stock),
            &[TdoCdSpeed::Native]
        );
        assert!(
            System::<Tdo>::tdo_power_on(TdoConfig::stock(profile), fw.clone(), INSTANCE).is_ok()
        );
        for rejected in TdoCdSpeed::FLOW_CONTROLLED {
            let err = System::<Tdo>::tdo_power_on(
                TdoConfig::stock(profile).with_cd_speed(rejected),
                fw.clone(),
                INSTANCE,
            )
            .err()
            .expect("native-only profile must reject Fast CD");
            assert!(matches!(
                err,
                TdoBootError::UnsupportedCdSpeed {
                    profile: p,
                    requested,
                    ceiling: TdoCdSpeed::Native,
                    reason: err_reason,
                } if p == profile && requested == rejected && err_reason == reason
            ));
        }
    }
}

#[test]
fn fast_cd_backpressure_overrun_and_cdda_unit_cadence() {
    let disc = make_mixed_disc(24, 4);
    let tb = TdoTimebase::new(TdoStandard::Ntsc);
    let bus_period = u64::from(tb.dspp());
    for standard in [TdoStandard::Ntsc, TdoStandard::Pal] {
        let grid = TdoTimebase::new(standard);
        assert_eq!(
            TdoCdSpeed::Native.data_sector_period(true, grid),
            grid.sector_150()
        );
        assert_eq!(
            TdoCdSpeed::Native.data_sector_period(false, grid),
            grid.sector_75()
        );
        assert_eq!(
            TdoCdSpeed::Fast4x.data_sector_period(true, grid) * 2,
            grid.sector_150()
        );
        assert_eq!(
            TdoCdSpeed::Fast8x.data_sector_period(true, grid) * 4,
            grid.sector_150()
        );
        assert_eq!(
            TdoCdSpeed::Fast16x.data_sector_period(true, grid) * 8,
            grid.sector_150()
        );
        assert_eq!(
            TdoCdSpeed::Max.data_sector_period(true, grid) * 256,
            grid.sector_150()
        );
    }

    let mut drive = MeiDrive::power_on_with_speed(Some(disc.clone()), TdoCdSpeed::Fast8x);
    let mut buf = MemBlock::new(
        MemId {
            path: [5, 1, 0, 0],
            key: DRIVE_BUF_KEY,
        },
        MemClass::Volatile,
        DRIVE_BUF_LEN,
    );
    let fast_period = TdoCdSpeed::Fast8x.data_sector_period(true, tb);
    let t0 = 100_000u64;
    let timing0 = DriveTiming {
        now: t0,
        bus_period,
        timebase: tb,
    };
    send_mei_cmd(&mut drive, [0x10, 0, 2, 0, 0, 0, 20], timing0);
    assert_eq!(drive.state().next_sector_at, t0 + fast_period);
    assert_eq!(drive.peek_read_overruns(), 0);

    let mut tick = t0;
    for sector in 0..16u16 {
        tick = t0 + u64::from(sector + 1) * fast_period;
        drive.publish_due(tick, &mut buf, tb);
        assert!(!drive.peek_read_stalled());
        assert_eq!(drive.peek_read_overruns(), 0);
    }
    let t_stall = tick + fast_period;
    drive.publish_due(t_stall, &mut buf, tb);
    assert!(drive.peek_read_stalled());
    assert_eq!(drive.peek_read_overruns(), 1);
    assert_eq!(usize::from(drive.peek_data_len()), DRIVE_BUF_LEN);
    assert_eq!(drive.state().read_remaining, 4);

    let expected_s0 = synthetic_data_sector(0);
    let drain_timing = DriveTiming {
        now: t_stall + bus_period,
        bus_period,
        timebase: tb,
    };
    for &expected_byte in &expected_s0.raw[16..2064] {
        assert_eq!(drive.read_data_pio(&buf, drain_timing), expected_byte);
    }
    assert!(!drive.peek_read_stalled());
    assert_eq!(drive.peek_read_overruns(), 1);
    assert_eq!(
        drive.state().next_sector_at,
        t_stall + bus_period + fast_period
    );

    // MSF/TOC stays in 75-frame Red Book units and CD-DA keeps native 75/s even at Max.
    let mut max_drive = MeiDrive::power_on_with_speed(Some(disc), TdoCdSpeed::Max);
    let audio_start = PREGAP_FRAMES + 24;
    let (aud_m, aud_s, aud_f) = frame_to_msf(audio_start);
    assert_eq!(msf_to_frame(aud_m, aud_s, aud_f), Some(audio_start));
    send_mei_cmd(
        &mut max_drive,
        [0x0E, aud_m, aud_s, aud_f, 0xFF, 0xFF, 0xFF],
        timing0,
    );
    assert_eq!(max_drive.state().play_next_sector_at, t0 + tb.sector_75());
    send_mei_cmd(
        &mut max_drive,
        [0x10, aud_m, aud_s, aud_f, 0, 0, 2],
        timing0,
    );
    assert_eq!(max_drive.state().next_sector_at, t0 + tb.sector_75());
}

#[test]
fn fast_cd_sustained_xbus_dma_and_cdda_invariance() {
    let disc = make_mixed_disc(24, 4);
    let audio_start = PREGAP_FRAMES + 24;

    let rom_4sec = build_dma_read_rom(4 * 2048, PREGAP_FRAMES, 4);
    let fw_4sec = TdoFirmware::synthetic(rom_4sec, None).unwrap();
    let mut native_sys = System::<Tdo>::tdo_power_on_with_disc(
        TdoConfig::stock(TdoProfile::Fz1Usa),
        fw_4sec.clone(),
        disc.clone(),
        INSTANCE,
    )
    .unwrap();
    let mut fast_sys = System::<Tdo>::tdo_power_on_with_disc(
        TdoConfig::stock(TdoProfile::Fz1Usa).with_cd_speed(TdoCdSpeed::Fast8x),
        fw_4sec,
        disc.clone(),
        INSTANCE,
    )
    .unwrap();

    tamper(&mut native_sys, |m| m.bus.drive.write_poll(0x80));
    tamper(&mut fast_sys, |m| m.bus.drive.write_poll(0x80));
    let early_cut = 3_000_000_000u64;
    run_to(&mut fast_sys, early_cut);
    run_to(&mut native_sys, early_cut);
    assert_eq!(fast_sys.tdo_registers().r[6], 0x55);
    assert_eq!(native_sys.tdo_registers().r[6], 0);

    run_to(&mut native_sys, 8_500_000_000);
    assert_eq!(native_sys.tdo_registers().r[6], 0x55);
    assert_eq!(
        &fast_sys.tdo_dram()[0x0001_0000..0x0001_2000],
        &native_sys.tdo_dram()[0x0001_0000..0x0001_2000]
    );
    assert!(fast_sys.tdo_registers().r[5] < native_sys.tdo_registers().r[5]);

    // Sustained 20-sector (40 KiB > 32 KiB buffer) XBUS DMA transfer under Max.
    let rom_20sec = build_dma_read_rom(20 * 2048, PREGAP_FRAMES, 20);
    let fw_20sec = TdoFirmware::synthetic(rom_20sec, None).unwrap();
    let mut max_sys = System::<Tdo>::tdo_power_on_with_disc(
        TdoConfig::stock(TdoProfile::Fz1Usa).with_cd_speed(TdoCdSpeed::Max),
        fw_20sec,
        disc.clone(),
        INSTANCE,
    )
    .unwrap();
    tamper(&mut max_sys, |m| m.bus.drive.write_poll(0x80));
    run_to(&mut max_sys, 4_000_000_000);
    assert_eq!(max_sys.tdo_registers().r[6], 0x55);
    assert_eq!(max_sys.tdo_registers().r[8], 0x10);
    // Producer outruns DMA on a 20-sector Max read (> 32 KiB buffer), exercising
    // live backpressure/overrun reporting and clean recovery to completion.
    assert!(max_sys.tdo_drive().peek_read_overruns() >= 1);
    assert!(!max_sys.tdo_drive().peek_read_stalled());
    for lba in 0..20u32 {
        let expected = synthetic_data_sector(lba);
        let dst = 0x0001_0000 + usize::try_from(lba).unwrap() * 2048;
        assert_eq!(
            &max_sys.tdo_dram()[dst..dst + 2048],
            &expected.raw[16..2064]
        );
    }

    // CD-DA 2-sector XBUS DMA read stays at identical native 75/s cadence under Max.
    let rom_audio = build_dma_read_rom(2 * 2352, audio_start, 2);
    let fw_audio = TdoFirmware::synthetic(rom_audio, None).unwrap();
    let mut audio_native = System::<Tdo>::tdo_power_on_with_disc(
        TdoConfig::stock(TdoProfile::Fz1Usa),
        fw_audio.clone(),
        disc.clone(),
        INSTANCE,
    )
    .unwrap();
    let mut audio_max = System::<Tdo>::tdo_power_on_with_disc(
        TdoConfig::stock(TdoProfile::Fz1Usa).with_cd_speed(TdoCdSpeed::Max),
        fw_audio,
        disc,
        INSTANCE,
    )
    .unwrap();
    tamper(&mut audio_native, |m| m.bus.drive.write_poll(0x80));
    tamper(&mut audio_max, |m| m.bus.drive.write_poll(0x80));
    let audio_end = 8_000_000_000u64;
    run_to(&mut audio_native, audio_end);
    run_to(&mut audio_max, audio_end);
    assert_eq!(audio_native.tdo_registers().r[6], 0x55);
    assert_eq!(audio_max.tdo_registers().r[6], 0x55);
    assert_eq!(
        audio_native.tdo_registers().r[5],
        audio_max.tdo_registers().r[5]
    );
    assert_eq!(
        &audio_native.tdo_dram()[0x0001_0000..0x0001_1260],
        &audio_max.tdo_dram()[0x0001_0000..0x0001_1260]
    );
}

#[test]
fn fast_cd_mid_transfer_slot_positional_file_round_trips() {
    let disc = make_mixed_disc(6, 2);
    let fast_cfg = TdoConfig::stock(TdoProfile::Fz1Usa).with_cd_speed(TdoCdSpeed::Fast8x);
    let rom_4sec = build_dma_read_rom(4 * 2048, PREGAP_FRAMES, 4);
    let fw_4sec = TdoFirmware::synthetic(rom_4sec, None).unwrap();
    let mid_cut = 1_000_000_000u64;
    let end_cut = 3_000_000_000u64;

    let mut straight =
        System::<Tdo>::tdo_power_on_with_disc(fast_cfg, fw_4sec.clone(), disc.clone(), INSTANCE)
            .unwrap();
    tamper(&mut straight, |m| m.bus.drive.write_poll(0x80));
    run_to(&mut straight, mid_cut);
    assert!(straight.tdo_drive().state().read_active);
    let mut slot = straight.slot();
    straight.save(&mut slot).unwrap();
    let pos_mid = positional_bytes(&straight);
    let file_mid = file_bytes(&straight);
    run_to(&mut straight, end_cut);
    assert_eq!(straight.tdo_registers().r[6], 0x55);

    let mut from_pos =
        System::<Tdo>::tdo_power_on_with_disc(fast_cfg, fw_4sec.clone(), disc.clone(), INSTANCE)
            .unwrap();
    let mut scratch = from_pos.state_scratch();
    from_pos
        .tdo_load_positional(&pos_mid, &mut scratch)
        .unwrap();
    run_to(&mut from_pos, end_cut);

    let mut from_file =
        System::<Tdo>::tdo_power_on_with_disc(fast_cfg, fw_4sec, disc, INSTANCE).unwrap();
    let mut tools = from_file.tdo_file_tools().unwrap();
    from_file.tdo_load_file(&file_mid, &mut tools).unwrap();
    run_to(&mut from_file, end_cut);

    let straight_pos = xxh64(0, &positional_bytes(&straight));
    assert_eq!(xxh64(0, &positional_bytes(&from_pos)), straight_pos);
    assert_eq!(xxh64(0, &positional_bytes(&from_file)), straight_pos);

    straight.load(&mut slot).unwrap();
    run_to(&mut straight, end_cut);
    assert_eq!(xxh64(0, &positional_bytes(&straight)), straight_pos);
}

#[test]
fn fast_cd_tie_witness_t_minus_1_t_t_plus_1() {
    let disc = make_mixed_disc(6, 2);
    let expected_s1_b0 = synthetic_data_sector(1).raw[16];
    let tb = TdoTimebase::new(TdoStandard::Ntsc);
    let line = u64::from(tb.line());
    let fast_cfg = TdoConfig::stock(TdoProfile::Fz1Usa).with_cd_speed(TdoCdSpeed::Fast4x);
    let fw = TdoFirmware::synthetic(build_rom(ROM_FAST_CD_PIO_TIE), None).unwrap();

    let mut probe =
        System::<Tdo>::tdo_power_on_with_disc(fast_cfg, fw.clone(), disc.clone(), INSTANCE)
            .unwrap();
    tamper(&mut probe, |m| m.bus.drive.write_poll(0x80));
    let s0_done_cut = super::drive_tests::drain_first_pio_sector(&mut probe);

    let mut trace = Inspect::trace(CycleTrace::default(), TableKind::Exact);
    let mut probe_slot = probe.slot();
    let probe_end = Time::tdo(s0_done_cut + 2 * line);
    assert_eq!(
        probe.run_until(&mut trace, probe_end, &mut probe_slot),
        RunOutcome::Reached(probe_end)
    );
    let t_poll = trace
        .obs
        .cycles
        .iter()
        .find_map(|&(master, ev)| match ev {
            Event::Cycle {
                kind: CycleKind::Read,
                addr: 0x0340_0540,
                effect,
                ..
            } if master == ARM_MASTER_ID && effect > s0_done_cut => Some(effect),
            _ => None,
        })
        .expect("tied RD_POL strobe observed under Fast4x");
    let final_cut = t_poll + 2 * line;

    for (pub_at, expect_valid) in [(t_poll - 1, true), (t_poll, true), (t_poll + 1, false)] {
        let mut run_sys =
            System::<Tdo>::tdo_power_on_with_disc(fast_cfg, fw.clone(), disc.clone(), INSTANCE)
                .unwrap();
        tamper(&mut run_sys, |m| m.bus.drive.write_poll(0x80));
        super::drive_tests::defer_second_pio_sector(&mut run_sys);
        run_to(&mut run_sys, s0_done_cut);
        let mut st = *run_sys.tdo_drive().state();
        st.next_sector_at = pub_at;
        tamper(&mut run_sys, |m| m.bus.drive.load_state(st).unwrap());
        let saved_file = file_bytes(&run_sys);
        run_to(&mut run_sys, final_cut);

        assert_eq!(run_sys.tdo_registers().r[6], 1);
        let sampled_poll = read_dram_be32(&run_sys, 0x0600);
        let sampled_data = read_dram_be32(&run_sys, 0x0604);
        assert_eq!((sampled_poll & 0x20) != 0, expect_valid);
        assert_eq!(sampled_data, u32::from(expected_s1_b0));

        let mut restored =
            System::<Tdo>::tdo_power_on_with_disc(fast_cfg, fw.clone(), disc.clone(), INSTANCE)
                .unwrap();
        let mut file_tools = restored.tdo_file_tools().unwrap();
        restored
            .tdo_load_file(&saved_file, &mut file_tools)
            .unwrap();
        run_to(&mut restored, t_poll);
        let mid_pos = positional_bytes(&restored);
        let mut pos_scratch = restored.state_scratch();
        restored
            .tdo_load_positional(&mid_pos, &mut pos_scratch)
            .unwrap();
        run_to(&mut restored, final_cut);

        assert_eq!(
            xxh64(0, &positional_bytes(&restored)),
            xxh64(0, &positional_bytes(&run_sys))
        );
    }
}

fn install_blended_32x2_ccb(sys: &mut System<Tdo>) {
    // Pre-seed VRAM row 0 with a non-zero background to exercise PIXC RMW blending.
    let mut bg = [0u32; 32];
    for (idx, word) in bg.iter_mut().enumerate() {
        let p = u16::try_from((idx * 3 + 5) & 0x1F).unwrap();
        let px = (p << 10) | (p << 5) | p;
        *word = (u32::from(px) << 16) | u32::from(px);
    }
    write_vram_words(sys, 0x0000, &bg);

    // 32x2 unpacked uncoded 16bpp source at DRAM 0x1000.
    let mut src = Vec::with_capacity(64);
    for row in 0..2u16 {
        for pair in 0..16u16 {
            let lo = ((pair * 2 + 1) << 10) | ((row * 10 + 7) << 5) | (pair + 2);
            let hi = ((pair * 2 + 2) << 10) | ((row * 10 + 9) << 5) | (pair + 3);
            src.push((u32::from(lo) << 16) | u32::from(hi));
        }
    }
    write_dram_words(sys, 0x1000, &src);

    // CCB at DRAM 0x0200 with 50/50 PIXC RMW blend (PPMPC = 0x1F81_1F81).
    let ccb = [
        ccb_flags::LAST
            | ccb_flags::SPABS
            | ccb_flags::LDSIZE
            | ccb_flags::LDPPMP
            | ccb_flags::CCBPRE
            | ccb_flags::YOXY
            | ccb_flags::ACW
            | ccb_flags::BGND,
        0,
        0x1000,
        0,
        0,
        0,
        1 << 20,
        0,
        0,
        1 << 16,
        0x1F81_1F81,
        (1 << 6) | 0x16, // VCNT=1 (2 rows), linear 16bpp
        (14 << 16) | 31, // WOFFSET10=14 ((14+2)*4=64B/row), TLHPCNT=31 (32px)
    ];
    write_dram_words(sys, 0x0200, &ccb);
}

#[test]
fn fast_cel_latency_reduction_pixel_equivalence_and_round_trips() {
    let rom = build_rom(ROM_CEL_POLL);
    let fw = TdoFirmware::synthetic(rom, None).unwrap();
    let exact_cfg = TdoConfig::stock(TdoProfile::Fz1Usa).with_cel_speed(TdoCelSpeed::Exact);
    let fast_cfg = TdoConfig::stock(TdoProfile::Fz1Usa).with_cel_speed(TdoCelSpeed::Fast);

    let mut exact = System::<Tdo>::tdo_power_on(exact_cfg, fw.clone(), INSTANCE).unwrap();
    let mut fast = System::<Tdo>::tdo_power_on(fast_cfg, fw.clone(), INSTANCE).unwrap();
    install_blended_32x2_ccb(&mut exact);
    install_blended_32x2_ccb(&mut fast);

    let end_cut = 4 * u64::from(exact.tdo_timebase().line());
    let run_to_cel_end = |sys: &mut System<Tdo>| {
        let mut inspect = Inspect::trace(CycleTrace::default(), TableKind::Exact);
        let mut slot = sys.slot();
        let target = Time::tdo(end_cut);
        assert_eq!(
            sys.run_until(&mut inspect, target, &mut slot),
            RunOutcome::Reached(target)
        );
        inspect.obs.cel_end_at.expect("CEL completed")
    };
    let exact_end = run_to_cel_end(&mut exact);
    let fast_end = run_to_cel_end(&mut fast);

    assert_eq!(exact.tdo_registers().r[8], 0x55);
    assert_eq!(fast.tdo_registers().r[8], 0x55);
    assert_ne!(exact.tdo_registers().r[9] & cel_status::SPREND, 0);
    assert_ne!(fast.tdo_registers().r[9] & cel_status::SPREND, 0);
    // Shared-bus contention can allow the same number of ARM polls even
    // when the CEL completes earlier. Compare the observed completion edges.
    assert!(
        fast_end < exact_end,
        "Fast CEL {fast_end}, Exact CEL {exact_end}"
    );
    // Final rendered VRAM is byte-for-byte identical.
    assert_eq!(exact.tdo_vram(), fast.tdo_vram());
    assert_eq!(exact.tdo_registers().r[7], fast.tdo_registers().r[7]);

    // Mid-CEL Slot, Positional, and File round-trips under Fast CEL while an RMW
    // beat is actively in flight.
    let mut mid_sys = System::<Tdo>::tdo_power_on(fast_cfg, fw.clone(), INSTANCE).unwrap();
    install_blended_32x2_ccb(&mut mid_sys);
    let bus_period = u64::from(mid_sys.tdo_timebase().dspp());
    let mut cut = 0u64;
    let mut search_slot = mid_sys.slot();
    while cut < end_cut {
        cut += bus_period;
        let target = Time::tdo(cut);
        assert_eq!(
            mid_sys.run_until(&mut top_core::Play, target, &mut search_slot),
            RunOutcome::Reached(target)
        );
        if mid_sys.tdo_peek_cel_state().phase == CelPhase::ScanPixel
            && mid_sys.tdo_peek_cel_state().active_effect.is_some()
        {
            break;
        }
    }
    assert_eq!(mid_sys.tdo_peek_cel_state().phase, CelPhase::ScanPixel);
    assert!(mid_sys.tdo_peek_cel_state().active_effect.is_some());

    let mut slot = mid_sys.slot();
    mid_sys.save(&mut slot).unwrap();
    let pos_mid = positional_bytes(&mid_sys);
    let file_mid = file_bytes(&mid_sys);
    run_to(&mut mid_sys, end_cut);
    let expected_hash = xxh64(0, &positional_bytes(&mid_sys));
    assert_eq!(mid_sys.tdo_vram(), fast.tdo_vram());

    let mut from_pos = System::<Tdo>::tdo_power_on(fast_cfg, fw.clone(), INSTANCE).unwrap();
    let mut scratch = from_pos.state_scratch();
    from_pos
        .tdo_load_positional(&pos_mid, &mut scratch)
        .unwrap();
    run_to(&mut from_pos, end_cut);
    assert_eq!(xxh64(0, &positional_bytes(&from_pos)), expected_hash);

    let mut from_file = System::<Tdo>::tdo_power_on(fast_cfg, fw, INSTANCE).unwrap();
    let mut tools = from_file.tdo_file_tools().unwrap();
    from_file.tdo_load_file(&file_mid, &mut tools).unwrap();
    run_to(&mut from_file, end_cut);
    assert_eq!(xxh64(0, &positional_bytes(&from_file)), expected_hash);

    mid_sys.load(&mut slot).unwrap();
    run_to(&mut mid_sys, end_cut);
    assert_eq!(xxh64(0, &positional_bytes(&mid_sys)), expected_hash);
}

#[derive(Default)]
struct DotLog(Vec<(u16, u64, PixelCode)>);

impl FrameSink for DotLog {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        for (i, &code) in codes.iter().enumerate() {
            let offset = u64::try_from(i).unwrap() * span.period;
            self.0.push((span.raster, span.start + offset, code));
        }
    }
}

fn install_bypass_vdl(sys: &mut System<Tdo>) {
    let display_cmd = 0xC000_0000 | (1 << 25) | (2 << 15) | (2 << 4);
    let vdl: [u32; 6] = [
        VdlDmaControl::BITMAP
            | VdlDmaControl::LOAD_CURRENT
            | VdlDmaControl::LOAD_PREVIOUS
            | (2 << 9)
            | 1,
        0x0020_0000,
        0x0020_0000,
        0x0021_0000,
        0xE000_0000,
        display_cmd,
    ];
    write_vram_words(sys, 0x0001_0000, &vdl);
    tamper(sys, |m| {
        m.bus.madam.write_word(0x0580, 0x0021_0000);
        m.bus
            .madam
            .write_word(0x0008, mctl::CLUT_DMA | mctl::VIDEO_DMA);
    });
}

fn setup_single_pixel_ccb(sys: &mut System<Tdo>, color: u16) {
    write_dram_words(sys, 0x1000, &[u32::from(color) << 16, 0]);
    let ccb = [
        ccb_flags::LAST
            | ccb_flags::SPABS
            | ccb_flags::LDSIZE
            | ccb_flags::LDPPMP
            | ccb_flags::CCBPRE
            | ccb_flags::YOXY
            | ccb_flags::ACW
            | ccb_flags::BGND,
        0,
        0x1000,
        0,
        0,
        0,
        1 << 20,
        0,
        0,
        1 << 16,
        0x1F00_1F00,
        0x0000_0016,
        1 << 12,
    ];
    write_dram_words(sys, 0x0200, &ccb);
}

fn probe_single_pixel_commit_edge(cfg: TdoConfig, fw: &TdoFirmware) -> u64 {
    let mut sys = System::<Tdo>::tdo_power_on(cfg, fw.clone(), INSTANCE).unwrap();
    setup_single_pixel_ccb(&mut sys, 0x03E0);
    write_dram_words(&mut sys, 0x0400, &[0xE581_0100, 0xEAFF_FFFE]);
    let mut inspect = Inspect::trace(CycleTrace::default(), TableKind::Exact);
    let mut slot = sys.slot();
    let end = Time::tdo(2 * u64::from(sys.tdo_timebase().line()));
    assert_eq!(
        sys.run_until(&mut inspect, end, &mut slot),
        RunOutcome::Reached(end)
    );
    inspect
        .obs
        .cycles
        .iter()
        .find_map(|&(m, ev)| match ev {
            Event::Cycle {
                addr: 0x0020_0000,
                kind: CycleKind::Write,
                effect,
                ..
            } if m == MADAM_CEL_MASTER_ID => Some(effect),
            _ => None,
        })
        .expect("CEL write edge")
}

#[test]
fn fast_cel_tie_witness_t_minus_1_t_t_plus_1() {
    let rom = build_rom(ROM_CEL_TIE_DRAM);
    let fw = TdoFirmware::synthetic(rom, None).unwrap();
    let exact_cfg = TdoConfig::stock(TdoProfile::Fz1Usa).with_cel_speed(TdoCelSpeed::Exact);
    let fast_cfg = TdoConfig::stock(TdoProfile::Fz1Usa).with_cel_speed(TdoCelSpeed::Fast);

    let t_exact = probe_single_pixel_commit_edge(exact_cfg, &fw);
    let t_fast = probe_single_pixel_commit_edge(fast_cfg, &fw);
    assert!(
        t_fast < t_exact,
        "Fast CEL ({t_fast}) must commit before Exact ({t_exact})"
    );

    // Pre-seed VRAM row 0 with red (0xFC00 -> 0xF8,0,0); Fast CEL writes green
    // (0x83E0 -> 0,0xF8,0) at `t_fast`. Align line-5 VDL SAM capture around `t_fast`:
    //   delta = -1 (`t_fast < t_cap`): line 5 sees NEW green.
    //   delta =  0 (`t_fast == t_cap`): Step 2 SAM capture beats Step 4 CEL -> OLD red, line 6 NEW green.
    //   delta = +1 (`t_fast > t_cap`): line 5 sees OLD red, line 6 NEW green.
    let red = PixelCode::rgb888(SourceId::TdoClio, Some([0xF8, 0x00, 0x00]));
    let green = PixelCode::rgb888(SourceId::TdoClio, Some([0x00, 0xF8, 0x00]));
    for (delta, expect_line5, expect_line6) in [
        (-1i64, green, green),
        (0i64, red, green),
        (1i64, red, green),
    ] {
        let mut sys = System::<Tdo>::tdo_power_on(fast_cfg, fw.clone(), INSTANCE).unwrap();
        setup_single_pixel_ccb(&mut sys, 0x03E0);
        write_vram_words(&mut sys, 0x0000, &[0xFC00_FC00]);
        write_dram_words(&mut sys, 0x0400, &[0xE581_0100, 0xEAFF_FFFE]);
        install_bypass_vdl(&mut sys);

        let line = u64::from(sys.tdo_timebase().line());
        let dot = u64::from(sys.tdo_timebase().dot());
        let t_capture = if delta < 0 {
            t_fast + 1
        } else {
            t_fast - u64::try_from(delta).unwrap()
        };
        let t_align = t_capture - dot;
        let mut s = sys.slot();
        assert_eq!(
            sys.run_tdo_until_video(Time::tdo(t_align), &mut s, &mut ()),
            RunOutcome::Reached(Time::tdo(t_align))
        );
        tamper(&mut sys, |m| {
            m.bus.clio.set_vcnt(4);
            m.bus.clio.set_hcnt(779);
            let _ = m.bus.clio.render_blank_dot();
            m.bus.board.dot_epoch = t_align;
        });

        let saved_file = file_bytes(&sys);
        let mut log = DotLog::default();
        let end = Time::tdo(t_capture + 2 * line);
        assert_eq!(
            sys.run_tdo_until_video(end, &mut s, &mut log),
            RunOutcome::Reached(end)
        );
        let line5 = log
            .0
            .iter()
            .find(|&&(r, t, _)| r == 5 && t == t_capture + 120 * dot)
            .expect("line 5 col 0");
        let line6 = log
            .0
            .iter()
            .find(|&&(r, t, _)| r == 6 && t == t_capture + line + 120 * dot)
            .expect("line 6 col 0");
        assert_eq!(line5.2, expect_line5, "delta={delta} line 5");
        assert_eq!(line6.2, expect_line6, "delta={delta} line 6");

        let mut restored = System::<Tdo>::tdo_power_on(fast_cfg, fw.clone(), INSTANCE).unwrap();
        let mut tools = restored.tdo_file_tools().unwrap();
        restored.tdo_load_file(&saved_file, &mut tools).unwrap();
        let mut restored_slot = restored.slot();
        let mut restored_log = DotLog::default();
        assert_eq!(
            restored.run_tdo_until_video(end, &mut restored_slot, &mut restored_log),
            RunOutcome::Reached(end)
        );
        assert_eq!(restored_log.0, log.0, "delta={delta} File restore video");
        assert_eq!(
            xxh64(0, &positional_bytes(&restored)),
            xxh64(0, &positional_bytes(&sys))
        );
    }
}

#[test]
fn option_identity_separation_rejects_cross_option_states_atomically() {
    let rom = build_rom(ROM_ARM_COUNT_LOOP);
    let fw = TdoFirmware::synthetic(rom, None).unwrap();

    let stock_cfg = TdoConfig::stock(TdoProfile::Fz1Usa);
    let fast_cd_cfg = stock_cfg.with_cd_speed(TdoCdSpeed::Fast8x);
    let overclock_cfg = TdoConfig {
        multiplier: TdoClockMultiplier::X2,
        ..stock_cfg
    };
    let fast_cel_cfg = stock_cfg.with_cel_speed(TdoCelSpeed::Fast);
    let play_cfg = stock_cfg.with_execution(TdoExecutionProfile::Play);

    let mut stock = System::<Tdo>::tdo_power_on(stock_cfg, fw.clone(), INSTANCE).unwrap();
    run_to(&mut stock, 200_000);
    let stock_id = stock.tdo_state_identity().0;
    let stock_pos = positional_bytes(&stock);
    let stock_file = file_bytes(&stock);

    for other_cfg in [fast_cd_cfg, overclock_cfg, fast_cel_cfg, play_cfg] {
        let mut other = System::<Tdo>::tdo_power_on(other_cfg, fw.clone(), INSTANCE).unwrap();
        assert_ne!(other.tdo_state_identity().0, stock_id);
        let before = xxh64(0, &positional_bytes(&other));

        let mut scratch = other.state_scratch();
        assert!(other.tdo_load_positional(&stock_pos, &mut scratch).is_err());
        assert_eq!(xxh64(0, &positional_bytes(&other)), before);

        let mut tools = other.tdo_file_tools().unwrap();
        assert!(other.tdo_load_file(&stock_file, &mut tools).is_err());
        assert_eq!(xxh64(0, &positional_bytes(&other)), before);
    }
}
