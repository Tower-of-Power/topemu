// SPDX-License-Identifier: MPL-2.0
//! Synthetic MEI CD-ROM drive, XBUS DMA, CD-DA, malformed-media, ADR-0026 tie,
//! mid-transfer savestate, debug writer-attribution, and Milestone C BIOS smoke
//! tests for `System<Tdo>`.
//!
//! All inline `ARMv3` big-endian instruction words below were assembled with
//! `/usr/bin/llvm-mc --triple=armeb-none-eabi --show-encoding`.

extern crate std;

use alloc::{boxed::Box, string::String, sync::Arc, vec, vec::Vec};
use core::num::NonZeroU64;
use core::sync::atomic::{AtomicUsize, Ordering};

use top_bus::{Apply, CycleKind, CycleStatus, Event, Flow, Observer, ProbeEvent, Size};
use top_state::{MemBlock, MemClass, MemId, StateError, Stateful, xxh64};
use top_time::{TdoStandard, TdoTimebase, Time};

use super::{
    DRIVE_BUF_KEY, DRIVE_BUF_LEN, DriveMotion, DriveTiming, MeiDrive, MeiDriveState, PREGAP_FRAMES,
    ROM_LEN, Tdo, TdoConfig, TdoDisc, TdoDiscError, TdoFirmware, TdoFirmwareClass, TdoMachine,
    TdoProfile, XBUS_DMA_MASTER_ID, XBUS_DMA_MIN_BEAT_B_TICKS, XbusFabric, XbusFabricState,
    bus::CpuTransfer,
    frame_to_msf, msf_to_frame,
    prelude::*,
    tests::tamper,
    xbus::{
        SENSE_ADDRESS, SENSE_CMD_FIELD, SENSE_DISC_ABSENT, SENSE_END_OF_RANGE, SENSE_ILLEGAL_REQ,
        SENSE_MEDIA_CHANGED, SENSE_NOT_READY, SENSE_OK, SENSE_RESET, SENSE_UNRECOVERED_READ,
    },
};
use top_core::{
    CdMedia, CdSector, CdTrack, Frame, FrameSource, Inspect, MediaFault, Play, Rewind, RuleMatch,
    RunOutcome, SectorKind, System, TableKind,
};
use top_madam::abort;

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

// --- Synthetic big-endian ARMv3 test ROMs (assembled via llvm-mc) ---

const ROM_MEI_TOC_SUBQ_SEEK_AND_DMA: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018), // ldr pc, [pc, #24]
    (0x0004, 0xEAFF_FFFE), // vec_halt: b .
    (0x0008, 0xEAFF_FFFD), // b vec_halt
    (0x000C, 0xEAFF_FFFC), // b vec_halt
    (0x0010, 0xEAFF_FFFB), // b vec_halt
    (0x0014, 0xEAFF_FFFA), // b vec_halt
    (0x0018, 0xEAFF_FFF9), // b vec_halt
    (0x001C, 0xEAFF_FFF8), // b vec_halt
    (0x0020, 0x0300_0040), // .word 0x0300_0040 ; reset target
    (0x0040, 0xE59F_110C), // ldr r1, =0x0340_0000 (CLIO)
    (0x0044, 0xE59F_810C), // ldr r8, =0x0330_0000 (MADAM)
    (0x0048, 0xE3A0_0000), // mov r0, #0
    (0x004C, 0xE580_0100), // str r0, [r0, #0x100] ; drop overlay
    (0x0050, 0xE581_0500), // str r0, [r1, #0x500] ; select unit 0
    (0x0054, 0xE59F_4124), // ldr r4, =cmd_8b
    (0x0058, 0xE59F_30FC), // ldr r3, =0x0000_0400
    (0x005C, 0xE3A0_2008), // mov r2, #8
    (0x0060, 0xEB00_002B), // bl send_and_recv
    (0x0064, 0xE59F_4118), // ldr r4, =cmd_8c_t1
    (0x0068, 0xE59F_30F0), // ldr r3, =0x0000_0410
    (0x006C, 0xE3A0_200A), // mov r2, #10
    (0x0070, 0xEB00_0027), // bl send_and_recv
    (0x0074, 0xE59F_410C), // ldr r4, =cmd_8d
    (0x0078, 0xE59F_30E4), // ldr r3, =0x0000_0420
    (0x007C, 0xE3A0_2008), // mov r2, #8
    (0x0080, 0xEB00_0023), // bl send_and_recv
    (0x0084, 0xE59F_4100), // ldr r4, =cmd_01
    (0x0088, 0xE59F_30D8), // ldr r3, =0x0000_0430
    (0x008C, 0xE3A0_2002), // mov r2, #2
    (0x0090, 0xEB00_001F), // bl send_and_recv
    (0x0094, 0xE59F_40F4), // ldr r4, =cmd_87
    (0x0098, 0xE59F_30CC), // ldr r3, =0x0000_0440
    (0x009C, 0xE3A0_200C), // mov r2, #12
    (0x00A0, 0xEB00_001B), // bl send_and_recv
    (0x00A4, 0xE59F_00C8), // ldr r0, =0x0000_1000
    (0x00A8, 0xE588_0540), // str r0, [r8, #0x540] ; MADAM XBUS addr
    (0x00AC, 0xE59F_00C4), // ldr r0, =0x0000_0FFC ; 4096 - 4
    (0x00B0, 0xE588_0544), // str r0, [r8, #0x544] ; MADAM XBUS len
    (0x00B4, 0xE59F_00C0), // ldr r0, =0x0000_1000 ; 4096
    (0x00B8, 0xE581_040C), // str r0, [r1, #0x40c] ; CLIO XFRCNT
    (0x00BC, 0xE3A0_0B02), // mov r0, #0x800       ; DMAON
    (0x00C0, 0xEA00_0FCE), // b release_xbus_and_enable_dma
    (0x00C4, 0xE3A0_0601), // mov r0, #0x100000    ; DMAREQEN bit 20
    (0x00C8, 0xE581_0304), // str r0, [r1, #0x304]
    (0x00CC, 0xE59F_40C0), // ldr r4, =cmd_10
    (0x00D0, 0xEB00_0008), // bl send_only
    (0x00D4, 0xE591_0040), // wait_dex: ldr r0, [r1, #0x40]
    (0x00D8, 0xE310_0202), // tst r0, #0x2000_0000
    (0x00DC, 0x0AFF_FFFC), // beq wait_dex
    (0x00E0, 0xE3A0_5001), // mov r5, #1
    (0x00E4, 0xE59F_3084), // ldr r3, =0x0000_0450
    (0x00E8, 0xE3A0_2002), // mov r2, #2
    (0x00EC, 0xEB00_000E), // bl recv_only
    (0x00F0, 0xE3A0_6055), // mov r6, #0x55
    (0x00F4, 0xEAFF_FFFE), // done1: b .
    (0x00F8, 0xE3A0_7000), // send_only: mov r7, #0
    (0x00FC, 0xE7D4_0007), // so_loop: ldrb r0, [r4, r7]
    (0x0100, 0xE581_0580), // str r0, [r1, #0x580]
    (0x0104, 0xE287_7001), // add r7, r7, #1
    (0x0108, 0xE357_0007), // cmp r7, #7
    (0x010C, 0x1AFF_FFFA), // bne so_loop
    (0x0110, 0xE1A0_F00E), // mov pc, lr
    (0x0114, 0xE3A0_7000), // send_and_recv: mov r7, #0
    (0x0118, 0xE7D4_0007), // sr_send: ldrb r0, [r4, r7]
    (0x011C, 0xE581_0580), // str r0, [r1, #0x580]
    (0x0120, 0xE287_7001), // add r7, r7, #1
    (0x0124, 0xE357_0007), // cmp r7, #7
    (0x0128, 0x1AFF_FFFA), // bne sr_send
    (0x012C, 0xE591_0540), // recv_only: ldr r0, [r1, #0x540]
    (0x0130, 0xE310_0010), // tst r0, #0x10
    (0x0134, 0x0AFF_FFFC), // beq recv_only
    (0x0138, 0xE3A0_7000), // mov r7, #0
    (0x013C, 0xE591_0580), // sr_recv: ldr r0, [r1, #0x580]
    (0x0140, 0xE7C3_0007), // strb r0, [r3, r7]
    (0x0144, 0xE287_7001), // add r7, r7, #1
    (0x0148, 0xE157_0002), // cmp r7, r2
    (0x014C, 0x1AFF_FFFA), // bne sr_recv
    (0x0150, 0xE1A0_F00E), // mov pc, lr
    (0x0154, 0x0340_0000), // c_clio
    (0x0158, 0x0330_0000), // c_madam
    (0x015C, 0x0000_0400), // buf_8b
    (0x0160, 0x0000_0410), // buf_8c
    (0x0164, 0x0000_0420), // buf_8d
    (0x0168, 0x0000_0430), // buf_01
    (0x016C, 0x0000_0440), // buf_87
    (0x0170, 0x0000_0450), // buf_10
    (0x0174, 0x0000_1000), // dma_dst
    (0x0178, 0x0000_0FFC), // dma_len
    (0x017C, 0x0000_1000), // dma_xfr
    (0x0180, 0x0300_0200), // cmd_8b
    (0x0184, 0x0300_0208), // cmd_8c_t1
    (0x0188, 0x0300_0210), // cmd_8d
    (0x018C, 0x0300_0218), // cmd_01
    (0x0190, 0x0300_0220), // cmd_87
    (0x0194, 0x0300_0228), // cmd_10
    (0x0200, 0x8B00_0000),
    (0x0204, 0x0000_0000),
    (0x0208, 0x8C00_0100),
    (0x020C, 0x0000_0000),
    (0x0210, 0x8D00_0000),
    (0x0214, 0x0000_0000),
    (0x0218, 0x0102_0002),
    (0x021C, 0x0200_0000),
    (0x0220, 0x8700_0000),
    (0x0224, 0x0000_0000),
    (0x0228, 0x1000_0200),
    (0x022C, 0x0000_0200),
    (0x4000, 0xE3A0_C080), // mov r12, #0x80 ; ARMCTL
    (0x4004, 0xE581_C404), // str r12, [r1, #0x404] ; release XBUS
    (0x4008, 0xE581_0400), // str r0, [r1, #0x400] ; SetExpCtl
    (0x400C, 0xEAFF_F02C), // b back to DMA setup
];

const ROM_CDDA_DMA_READ: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018), // ldr pc, [pc, #24]
    (0x0004, 0xEAFF_FFFE), // vec_halt: b .
    (0x0008, 0xEAFF_FFFD),
    (0x000C, 0xEAFF_FFFC),
    (0x0010, 0xEAFF_FFFB),
    (0x0014, 0xEAFF_FFFA),
    (0x0018, 0xEAFF_FFF9),
    (0x001C, 0xEAFF_FFF8),
    (0x0020, 0x0300_0040),
    (0x0040, 0xE59F_1084), // ldr r1, =0x0340_0000
    (0x0044, 0xE59F_8084), // ldr r8, =0x0330_0000
    (0x0048, 0xE3A0_0000), // mov r0, #0
    (0x004C, 0xE580_0100), // str r0, [r0, #0x100]
    (0x0050, 0xE581_0500), // str r0, [r1, #0x500]
    (0x0054, 0xE59F_0078), // ldr r0, =0x0000_2000
    (0x0058, 0xE588_0540), // str r0, [r8, #0x540]
    (0x005C, 0xE59F_0074), // ldr r0, =0x0000_125C (4704 - 4)
    (0x0060, 0xE588_0544), // str r0, [r8, #0x544]
    (0x0064, 0xE59F_0070), // ldr r0, =0x0000_1260 (4704)
    (0x0068, 0xE581_040C), // str r0, [r1, #0x40c]
    (0x006C, 0xE3A0_0B02), // mov r0, #0x800
    (0x0070, 0xEA00_0FE2), // b release_xbus_and_enable_dma
    (0x0074, 0xE3A0_0601), // mov r0, #0x100000
    (0x0078, 0xE581_0304), // str r0, [r1, #0x304]
    (0x007C, 0xE59F_4060), // ldr r4, =cmd_10
    (0x0080, 0xE3A0_7000), // mov r7, #0
    (0x0084, 0xE7D4_0007), // send_l: ldrb r0, [r4, r7]
    (0x0088, 0xE581_0580), // str r0, [r1, #0x580]
    (0x008C, 0xE287_7001), // add r7, r7, #1
    (0x0090, 0xE357_0007), // cmp r7, #7
    (0x0094, 0x1AFF_FFFA), // bne send_l
    (0x0098, 0xE591_0040), // wait_d: ldr r0, [r1, #0x40]
    (0x009C, 0xE310_0202), // tst r0, #0x2000_0000
    (0x00A0, 0x0AFF_FFFC), // beq wait_d
    (0x00A4, 0xE591_0540), // wait_s: ldr r0, [r1, #0x540]
    (0x00A8, 0xE310_0010), // tst r0, #0x10
    (0x00AC, 0x0AFF_FFFC), // beq wait_s
    (0x00B0, 0xE59F_3028), // ldr r3, =0x0000_0500
    (0x00B4, 0xE591_0580), // ldr r0, [r1, #0x580]
    (0x00B8, 0xE5C3_0000), // strb r0, [r3]
    (0x00BC, 0xE591_0580), // ldr r0, [r1, #0x580]
    (0x00C0, 0xE5C3_0001), // strb r0, [r3, #1]
    (0x00C4, 0xE3A0_60AA), // mov r6, #0xAA
    (0x00C8, 0xEAFF_FFFE), // done2: b .
    (0x00CC, 0x0340_0000),
    (0x00D0, 0x0330_0000),
    (0x00D4, 0x0000_2000),
    (0x00D8, 0x0000_125C),
    (0x00DC, 0x0000_1260),
    (0x00E0, 0x0000_0500),
    (0x00E4, 0x0300_0120),
    (0x0120, 0x1000_0200),
    (0x0124, 0x0000_0200),
    (0x4000, 0xE3A0_C080), // mov r12, #0x80 ; ARMCTL
    (0x4004, 0xE581_C404), // str r12, [r1, #0x404] ; release XBUS
    (0x4008, 0xE581_0400), // str r0, [r1, #0x400] ; SetExpCtl
    (0x400C, 0xEAFF_F018), // b back to DMA setup
];

const ROM_XBUS_ABORT_TIE: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018), // ldr pc, [pc, #24]
    (0x0004, 0xEAFF_FFFE),
    (0x0008, 0xEAFF_FFFD),
    (0x000C, 0xEAFF_FFFC),
    (0x0010, 0xEAFF_FFFB),
    (0x0014, 0xEAFF_FFFA),
    (0x0018, 0xEAFF_FFF9),
    (0x001C, 0xEAFF_FFF8),
    (0x0020, 0x0300_0040),
    (0x0040, 0xE59F_1074), // ldr r1, =0x0340_0000
    (0x0044, 0xE59F_8074), // ldr r8, =0x0330_0000
    (0x0048, 0xE3A0_0000), // mov r0, #0
    (0x004C, 0xE580_0100), // str r0, [r0, #0x100]
    (0x0050, 0xE581_0500), // str r0, [r1, #0x500]
    (0x0054, 0xE59F_0068), // ldr r0, =0x0000_1000
    (0x0058, 0xE588_0540), // str r0, [r8, #0x540]
    (0x005C, 0xE59F_0064), // ldr r0, =0x0000_07FC
    (0x0060, 0xE588_0544), // str r0, [r8, #0x544]
    (0x0064, 0xE59F_0060), // ldr r0, =0x0000_0800
    (0x0068, 0xE581_040C), // str r0, [r1, #0x40c]
    (0x006C, 0xE3A0_0B02), // mov r0, #0x800
    (0x0070, 0xEA00_0FE2), // b release_xbus_and_enable_dma
    (0x0074, 0xE3A0_0601), // mov r0, #0x100000
    (0x0078, 0xE581_0304), // str r0, [r1, #0x304]
    (0x007C, 0xE59F_404C), // ldr r4, =cmd_10
    (0x0080, 0xE3A0_7000), // mov r7, #0
    (0x0084, 0xE7D4_0007), // send_l3: ldrb r0, [r4, r7]
    (0x0088, 0xE581_0580), // str r0, [r1, #0x580]
    (0x008C, 0xE287_7001), // add r7, r7, #1
    (0x0090, 0xE357_0007), // cmp r7, #7
    (0x0094, 0x1AFF_FFFA), // bne send_l3
    (0x0098, 0xE3A0_5001), // mov r5, #1 ; read armed
    (0x009C, 0xE3A0_0008), // mov r0, #0x08 ; single-byte Abort
    (0x00A0, 0xE1A0_0000), // nop
    (0x00A4, 0xE1A0_0000), // nop
    (0x00A8, 0xE1A0_0000), // nop
    (0x00AC, 0xE1A0_0000), // nop
    (0x00B0, 0xE581_0580), // str r0, [r1, #0x580] ; Abort strobe!
    (0x00B4, 0xE3A0_6001), // mov r6, #1
    (0x00B8, 0xEAFF_FFFE), // done3: b .
    (0x00BC, 0x0340_0000),
    (0x00C0, 0x0330_0000),
    (0x00C4, 0x0000_1000),
    (0x00C8, 0x0000_07FC),
    (0x00CC, 0x0000_0800),
    (0x00D0, 0x0300_0100),
    (0x0100, 0x1000_0200),
    (0x0104, 0x0000_0100),
    (0x4000, 0xE3A0_C080), // mov r12, #0x80 ; ARMCTL
    (0x4004, 0xE581_C404), // str r12, [r1, #0x404] ; release XBUS
    (0x4008, 0xE581_0400), // str r0, [r1, #0x400] ; SetExpCtl
    (0x400C, 0xEAFF_F018), // b back to DMA setup
];

fn build_rom(words: &[(u32, u32)]) -> Box<[u8]> {
    let mut rom = vec![0u8; ROM_LEN];
    for &(offset, word) in words {
        let start = offset as usize;
        rom[start..start + 4].copy_from_slice(&word.to_be_bytes());
    }
    rom.into_boxed_slice()
}

fn synthetic_mode1_sector(lba: u32) -> CdSector {
    let mut raw = [0u8; 2352];
    raw[0..12].copy_from_slice(&[
        0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00,
    ]);
    let (m, s, f) = frame_to_msf(lba + PREGAP_FRAMES);
    raw[12] = ((m / 10) << 4) | (m % 10);
    raw[13] = ((s / 10) << 4) | (s % 10);
    raw[14] = ((f / 10) << 4) | (f % 10);
    raw[15] = 0x01;
    let seed = lba.to_le_bytes()[0];
    for (idx, byte) in raw[16..2064].iter_mut().enumerate() {
        let low = idx.to_le_bytes()[0];
        let hi = idx.to_le_bytes()[1];
        *byte = seed.wrapping_mul(17).wrapping_add(low) ^ hi.wrapping_mul(31);
    }
    CdSector {
        raw,
        subcode: [0; 96],
    }
}

fn synthetic_audio_sector(tag: u8) -> CdSector {
    let mut raw = [0u8; 2352];
    for pair in 0..588usize {
        let lo = pair.to_le_bytes()[0];
        let hi = pair.to_le_bytes()[1];
        let left = i16::from_le_bytes([lo.wrapping_add(tag), hi ^ 0x10]);
        let right = i16::from_le_bytes([lo ^ tag, hi.wrapping_add(0x20)]);
        let base = pair * 4;
        raw[base..base + 2].copy_from_slice(&left.to_le_bytes());
        raw[base + 2..base + 4].copy_from_slice(&right.to_le_bytes());
    }
    CdSector {
        raw,
        subcode: [0; 96],
    }
}

fn make_mixed_disc(data_sectors: u32, audio_sectors: u32) -> TdoDisc {
    let track2_start = PREGAP_FRAMES + data_sectors;
    let lead_out = track2_start + audio_sectors;
    let tracks = vec![
        CdTrack {
            start: 0,
            index_one: PREGAP_FRAMES,
            data: true,
        },
        CdTrack {
            start: track2_start,
            index_one: track2_start,
            data: false,
        },
    ]
    .into_boxed_slice();
    let mut sectors = Vec::with_capacity(lead_out as usize);
    for frame in 0..lead_out {
        if frame < PREGAP_FRAMES {
            sectors.push(CdSector {
                raw: [0; 2352],
                subcode: [0; 96],
            });
        } else if frame < track2_start {
            sectors.push(synthetic_mode1_sector(frame - PREGAP_FRAMES));
        } else {
            let tag = (frame - track2_start).to_le_bytes()[0].wrapping_add(1);
            sectors.push(synthetic_audio_sector(tag));
        }
    }
    let media = CdMedia::try_new(tracks, lead_out)
        .unwrap()
        .with_sectors(sectors.into_boxed_slice())
        .unwrap();
    TdoDisc::from_media(media).unwrap()
}

fn make_audio_only_disc(track1_sectors: u32, track2_sectors: u32) -> TdoDisc {
    let t2_pregap = PREGAP_FRAMES + track1_sectors;
    let t2_index1 = t2_pregap + 2;
    let lead_out = t2_index1 + track2_sectors;
    let tracks = vec![
        CdTrack {
            start: 0,
            index_one: PREGAP_FRAMES,
            data: false,
        },
        CdTrack {
            start: t2_pregap,
            index_one: t2_index1,
            data: false,
        },
    ]
    .into_boxed_slice();
    let mut sectors = Vec::with_capacity(lead_out as usize);
    for frame in 0..lead_out {
        if frame < PREGAP_FRAMES {
            sectors.push(CdSector {
                raw: [0; 2352],
                subcode: [0; 96],
            });
        } else {
            let tag = (frame - PREGAP_FRAMES).to_le_bytes()[0].wrapping_add(0x40);
            sectors.push(synthetic_audio_sector(tag));
        }
    }
    let media = CdMedia::try_new(tracks, lead_out)
        .unwrap()
        .with_sectors(sectors.into_boxed_slice())
        .unwrap();
    TdoDisc::from_media(media).unwrap()
}

fn boot_with_disc(words: &[(u32, u32)], disc: TdoDisc) -> System<Tdo> {
    let firmware = TdoFirmware::synthetic(build_rom(words), None).unwrap();
    let mut system = System::<Tdo>::tdo_power_on_with_disc(
        TdoConfig::stock(TdoProfile::Fz1Usa),
        firmware,
        disc,
        INSTANCE,
    )
    .unwrap();
    // These firmware fragments start after cold-boot media acknowledgement.
    tamper(&mut system, |m| m.bus.drive.write_poll(0x80));
    system
}

fn run_to(sys: &mut System<Tdo>, edge: u64) {
    let mut slot = sys.slot();
    let target = Time::tdo(edge);
    assert_eq!(
        sys.run_until(&mut Play, target, &mut slot),
        RunOutcome::Reached(target)
    );
}

fn positional_bytes(sys: &System<Tdo>) -> Vec<u8> {
    let mut out = vec![0u8; sys.tdo_positional_len()];
    let mut scratch = sys.state_scratch();
    sys.tdo_save_positional(&mut out, &mut scratch).unwrap();
    out
}

fn file_bytes(sys: &System<Tdo>) -> Vec<u8> {
    let mut tools = sys.tdo_file_tools().unwrap();
    let mut out = vec![0u8; tools.bound];
    let len = sys.tdo_save_file(&mut out, &mut tools).unwrap();
    out.truncate(len);
    out
}

fn send_mei_cmd(drive: &mut MeiDrive, cmd: [u8; 7], timing: DriveTiming) {
    for byte in cmd {
        drive.write_command(byte, timing);
    }
}

fn xbus_cpu_strobe(sys: &mut System<Tdo>, at: u64, offset: u32, write: Option<u32>) -> u32 {
    let cycle_end = at + u64::from(sys.tdo_timebase().dspp());
    let transfer = CpuTransfer {
        kind: if write.is_some() {
            CycleKind::Write
        } else {
            CycleKind::Read
        },
        size: Size::Long,
        addr: 0x0340_0000 + offset,
        data: write.unwrap_or_default(),
        privileged: true,
        effect_tick: at,
        cycle_end,
    };
    let (value, status, _) = tamper(sys, |m| m.bus.apply_cpu_transfer(transfer));
    assert_eq!(status, CycleStatus::Ok);
    value
}

#[test]
fn xbus_expansion_reset_edges_and_cold_media_ack() {
    let mut system = super::tests::boot_synthetic(TdoProfile::Fz1Usa, &[(0, 0xEAFF_FFFE)]);
    let bus_period = u64::from(system.tdo_timebase().dspp());
    assert_eq!(xbus_cpu_strobe(&mut system, 0, 0x0540, None), 0x80);
    xbus_cpu_strobe(&mut system, 0, 0x0540, Some(0x80));
    assert_eq!(system.tdo_clio().peek_word(0x0410), 0x8000);
    assert_eq!(xbus_cpu_strobe(&mut system, 0, 0x0540, None), 0);

    xbus_cpu_strobe(&mut system, 0, 0x0028, Some(0x30));
    run_to(&mut system, bus_period);
    assert_eq!(system.tdo_clio().peek_word(0x0410), 0x8000);
    run_to(&mut system, bus_period + 1);
    assert_eq!(system.tdo_clio().peek_word(0x0410), 0x4000);
    assert_eq!(system.tdo_clio().peek_word(0x0060) & 2, 0);

    let at = system.cut().edge;
    xbus_cpu_strobe(&mut system, at, 0x0580, Some(0x83));
    assert_eq!(system.tdo_drive().state().cmd_len, 1);
    xbus_cpu_strobe(&mut system, at, 0x0400, Some(0x8000));
    assert_eq!(system.tdo_drive().state().cmd_len, 0);
    assert!(!system.tdo_drive().peek_media_access());
    xbus_cpu_strobe(&mut system, at, 0x0580, Some(0x83));
    assert_eq!(xbus_cpu_strobe(&mut system, at, 0x0580, None), 0);
    assert_eq!(xbus_cpu_strobe(&mut system, at, 0x05c0, None), 0);
    assert_eq!(system.tdo_drive().state().cmd_len, 0);
    assert_eq!(xbus_cpu_strobe(&mut system, at, 0x0404, None), 0xc080);
    xbus_cpu_strobe(&mut system, at, 0x0404, Some(0x8000));
    assert_eq!(xbus_cpu_strobe(&mut system, at, 0x0540, None), 0x80);
    assert_eq!(xbus_cpu_strobe(&mut system, at, 0x0400, None), 0x0080);
}

const ARM_NOP: u32 = 0xE1A0_0000;

fn xbus_witness_rom(value: u32, operations: [u32; 5]) -> [(u32, u32); 10] {
    [
        (0, 0xE59F_1018), // ldr r1, =0x0340_0000
        (4, 0xE59F_0018), // ldr r0, =value
        (8, operations[0]),
        (12, operations[1]),
        (16, operations[2]),
        (20, operations[3]),
        (24, operations[4]),
        (28, 0xEAFF_FFFE), // b .
        (32, 0x0340_0000),
        (36, value),
    ]
}

fn granted_xbus_tick(sys: &mut System<Tdo>, offset: u32) -> u64 {
    let period = u64::from(sys.tdo_timebase().dspp());
    let start = sys.cut().edge.div_ceil(period) * period;
    (0..300)
        .find_map(|step| {
            run_to(sys, start + step * period);
            let board = &sys.machine().bus.board;
            (board.in_flight_active && board.in_flight_addr == 0x0340_0000 + offset)
                .then_some(board.in_flight_effect)
        })
        .expect("granted ARM MMIO cycle")
}

fn arm_xbus_write_dma(sys: &mut System<Tdo>, words: u32, first_beat: u64, arm_owns_bus: bool) {
    assert!(first_beat >= sys.cut().edge);
    tamper(sys, |m| {
        let bus = &mut m.bus;
        bus.madam.write_word(0x0540, 0x1000);
        bus.madam.write_word(0x0544, 4 * (words - 1));
        let _ = bus.clio.write_word(0x040c, 4 * words);
        let _ = bus.clio.write_word(0x0400, 0x0a00);
        let _ = bus.clio.write_word(0x0304, 1 << 20);
        assert!(
            bus.clio.arm_ctl(),
            "arming DMA leaves ARM bus ownership intact"
        );
        if !arm_owns_bus {
            let _ = bus.clio.write_word(0x0404, 0x80);
        }
        bus.xbus
            .arm_dma(true, true, bus.drive.peek_media_generation(), first_beat);
    });
}

fn assert_xbus_dma_completed(sys: &System<Tdo>, beats: u32) {
    assert_eq!(sys.tdo_xbus().state().dma_seq, beats);
    assert!(!sys.tdo_xbus().state().dma_armed);
    assert_eq!(sys.tdo_clio().xbus_xfrcnt(), 0);
    assert_eq!(sys.tdo_clio().peek_word(0x0304) & (1 << 20), 0);
    assert_eq!(sys.tdo_clio().exp_ctl(), 0x0e80); // DMAON | DMAACT | DMAWR | ARMCTL
    assert_ne!(sys.tdo_clio().peek_word(0x0040) & (1 << 29), 0);
}

#[test]
fn xbus_cpu_grant_pauses_dma_at_beat_boundaries() {
    for offset in [0x0500, 0x0400] {
        let rom = xbus_witness_rom(
            0x80,
            [0xE581_0000 | offset, ARM_NOP, 0xE581_0404, ARM_NOP, ARM_NOP],
        ); // str r0, [r1, #offset]; nop; str r0, [r1, #0x404]
        for (delta, committed) in [(-1, 1), (0, 1), (1, 0)] {
            let mut sys = super::tests::boot_synthetic(TdoProfile::Fz1Usa, &rom);
            let period = u64::from(sys.tdo_timebase().dspp());
            let t = granted_xbus_tick(&mut sys, offset);
            arm_xbus_write_dma(&mut sys, 2, t.checked_add_signed(delta).unwrap(), false);

            // The granted CPU strobe runs in step 5, after the tied beat in step 4.
            run_to(&mut sys, t + 2);
            assert_eq!(sys.tdo_clio().exp_ctl(), 0x0e80);
            assert!(sys.tdo_xbus().state().dma_armed);
            assert_eq!(sys.tdo_xbus().state().dma_seq, committed);
            assert_eq!(sys.tdo_clio().xbus_xfrcnt(), 8 - 4 * committed);
            assert_eq!(sys.tdo_madam().peek_word(0x0540), 0x1000 + 4 * committed);

            let paused_file = file_bytes(&sys);
            let mut tools = sys.tdo_file_tools().unwrap();
            sys.tdo_load_file(&paused_file, &mut tools).unwrap();
            let resume = granted_xbus_tick(&mut sys, 0x0404);
            assert_eq!(sys.tdo_xbus().state().dma_seq, committed);
            run_to(&mut sys, resume + 100 * period);
            assert_xbus_dma_completed(&sys, 2);
        }
    }
}

#[test]
fn xbus_cpu_release_resumes_dma_after_the_strobe() {
    let rom = xbus_witness_rom(0x80, [0xE581_0404, ARM_NOP, ARM_NOP, ARM_NOP, ARM_NOP]);
    for delta in [-1, 0, 1] {
        let mut sys = super::tests::boot_synthetic(TdoProfile::Fz1Usa, &rom);
        let t = granted_xbus_tick(&mut sys, 0x0404);
        arm_xbus_write_dma(&mut sys, 1, t.checked_add_signed(delta).unwrap(), true);
        run_to(&mut sys, t + 1);
        assert!(!sys.tdo_clio().arm_ctl());
        assert_eq!(sys.tdo_clio().xbus_xfrcnt(), 4);
        assert_eq!(sys.tdo_xbus().state().dma_seq, 0);
        run_to(&mut sys, t + 2);
        assert_xbus_dma_completed(&sys, 1);
    }
}

#[test]
fn xbus_eod_and_cpu_expctl_read_ties() {
    // ldr r2, [r1, #0x400]; ldr r3, [r1, #0x304]; ldr r4, [r1, #0x40]
    let rom = xbus_witness_rom(0, [0xE591_2400, 0xE591_3304, 0xE591_4040, ARM_NOP, ARM_NOP]);
    for (delta, sampled) in [(-1, 0x0e80), (0, 0x0e80), (1, 0x0e00)] {
        let mut sys = super::tests::boot_synthetic(TdoProfile::Fz1Usa, &rom);
        let period = u64::from(sys.tdo_timebase().dspp());
        let t = granted_xbus_tick(&mut sys, 0x0400);
        arm_xbus_write_dma(&mut sys, 1, t.checked_add_signed(delta).unwrap(), false);
        let int0_read = granted_xbus_tick(&mut sys, 0x0040);
        run_to(&mut sys, int0_read + 2 * period);
        let regs = sys.tdo_registers().r;
        assert_eq!(regs[2], sampled);
        assert_eq!(regs[3] & (1 << 20), 0);
        assert_ne!(regs[4] & (1 << 29), 0);
        assert_xbus_dma_completed(&sys, 1);
    }
}

#[test]
fn xbus_dipir_reset_applies_at_the_deferred_cycle_end() {
    let rom = xbus_witness_rom(0x30, [0xE581_0028, ARM_NOP, ARM_NOP, ARM_NOP, ARM_NOP]);
    let mut sys = super::tests::boot_synthetic(TdoProfile::Fz1Usa, &rom);
    let strobe = granted_xbus_tick(&mut sys, 0x0028);
    tamper(&mut sys, |m| {
        let clio = &mut m.bus.clio;
        assert!(clio.record_dipir(0x80));
        assert!(clio.record_dipir(0x81));
        clio.soft_reset(true);
        assert!(clio.record_dipir(0));
        let _ = clio.write_word(0x0304, (1 << 20) | 1);
    });

    run_to(&mut sys, strobe + 1);
    assert!(sys.machine().bus.board.pending_soft_reset);
    let t = sys.machine().bus.board.soft_reset_at;
    assert!(t > strobe + 1);
    for cut in [t - 1, t] {
        run_to(&mut sys, cut);
        assert!(sys.machine().bus.board.pending_soft_reset);
        assert_eq!(sys.tdo_clio().peek_word(0x0410), 0x8000);
        assert_eq!(sys.tdo_clio().peek_word(0x0414), 0x4081);
        assert_ne!(sys.tdo_clio().peek_word(0x0060) & 2, 0);
        assert_eq!(sys.tdo_clio().peek_word(0x0304), (1 << 20) | 1);
    }
    run_to(&mut sys, t + 1);
    assert!(!sys.machine().bus.board.pending_soft_reset);
    assert_eq!(sys.tdo_clio().peek_word(0x0410), 0x4000);
    assert_eq!(sys.tdo_clio().peek_word(0x0414), 0);
    assert_eq!(sys.tdo_clio().peek_word(0x0060) & 2, 0);
    assert_eq!(sys.tdo_clio().peek_word(0x0304), 1);
}

#[test]
fn xbus_reset_release_latches_media_access_between_live_poll_reads() {
    for (release, value, before_poll) in
        [(0x0404, 0x8000, 0), (0x0540, 0x80, 8), (0x0540, 0x80, 0x88)]
    {
        // Read POLL before and after the release, acknowledge, and read DIPIR1.
        let rom = xbus_witness_rom(
            value,
            [
                0xE591_2540,
                0xE581_0000 | release,
                0xE591_3540,
                0xE581_3540,
                0xE591_4410,
            ],
        );
        let mut sys = super::tests::boot_synthetic(TdoProfile::Fz1Usa, &rom);
        let period = u64::from(sys.tdo_timebase().dspp());
        if release == 0x0404 {
            tamper(&mut sys, |m| m.bus.drive.write_poll(0x80));
            xbus_cpu_strobe(&mut sys, 0, 0x0400, Some(0x8000));
        } else {
            // Enter local reset, with or without acknowledging the old MDAFF.
            let reset_poll = if before_poll == 0x88 { 0x08 } else { 0x88 };
            tamper(&mut sys, |m| m.bus.drive.write_poll(reset_poll));
        }

        // The first POLL read and the release can share an address, so first
        // locate the read and cross it before looking for the write.
        let first_poll = granted_xbus_tick(&mut sys, 0x0540);
        run_to(&mut sys, first_poll + 1);
        let t = granted_xbus_tick(&mut sys, release);
        for cut in [t - 1, t] {
            run_to(&mut sys, cut);
            assert_eq!(sys.tdo_drive().peek_media_access(), before_poll == 0x88);
            assert_eq!(sys.tdo_clio().peek_word(0x0410), 0);
        }
        run_to(&mut sys, t + 1);
        assert!(sys.tdo_drive().peek_media_access());
        assert_eq!(
            sys.tdo_clio().peek_word(0x0410),
            if before_poll == 0x88 { 0x8000 } else { 0 }
        );
        let dipir_read = granted_xbus_tick(&mut sys, 0x0410);
        run_to(&mut sys, dipir_read + 2 * period);
        let regs = sys.tdo_registers().r;
        assert_eq!(regs[2], before_poll);
        assert_eq!(regs[3], 0x80);
        assert_eq!(regs[4], 0x8000);
        assert!(!sys.tdo_drive().peek_media_access());
    }
}

#[test]
fn mei_reply_publication_precedes_tied_arm_reads() {
    for cmd in [
        [0x8d, 0, 0, 0, 0, 0, 0],
        [0x83, 0, 0, 0, 0, 0, 0],
        [0x09, 3, 0, 0, 0, 0, 0],
    ] {
        for (offset, published) in [(0x0540, 0x10), (0x0580, u32::from(cmd[0]))] {
            // The second read checks the opcode or status byte after publication.
            let rom = xbus_witness_rom(
                0,
                [0xE591_2000 | offset, 0xE591_3580, ARM_NOP, ARM_NOP, ARM_NOP],
            );
            for delta in [-1, 0, 1] {
                let mut sys = boot_with_disc(&rom, make_mixed_disc(4, 2));
                let period = u64::from(sys.tdo_timebase().dspp());
                let t = granted_xbus_tick(&mut sys, offset);
                let publication = t.checked_add_signed(delta).unwrap();
                assert!(publication >= sys.cut().edge);
                let timing = DriveTiming {
                    now: sys.cut().edge,
                    bus_period: period,
                    timebase: sys.tdo_timebase(),
                };
                tamper(&mut sys, |m| {
                    let drive = &mut m.bus.drive;
                    send_mei_cmd(drive, cmd, timing);
                    let mut state = *drive.state();
                    assert!(state.status_len >= 2 && !state.status_published);
                    state.reply_ready_at = publication;
                    drive.load_state(state).unwrap();
                });

                run_to(&mut sys, t + 50 * period);
                let regs = sys.tdo_registers().r;
                assert_eq!(regs[2], if delta <= 0 { published } else { 0 });
                let opcode_consumed = offset == 0x0580 && delta <= 0;
                let expected_next = match cmd[0] {
                    0x09 => 0xe1,
                    _ => 0,
                };
                assert_eq!(
                    regs[3],
                    if opcode_consumed {
                        expected_next
                    } else {
                        u32::from(cmd[0])
                    }
                );
            }
        }
    }
}

fn drain_reply(drive: &mut MeiDrive, buf: &mut MemBlock, at: u64, tb: TdoTimebase) -> Vec<u8> {
    drive.publish_due(at, buf, tb);
    let mut out = Vec::new();
    while drive.peek_status_len() > 0 {
        out.push(drive.read_status());
    }
    out
}

#[test]
fn mei_local_reset_holds_and_latches_media_access() {
    let t = DriveTiming {
        now: 0,
        bus_period: 1,
        timebase: TdoTimebase::new(TdoStandard::Ntsc),
    };
    let mut drive = MeiDrive::power_on_with_disc(make_mixed_disc(4, 2));
    assert_eq!(drive.read_poll(), 0x80);
    drive.write_poll(0x04);
    assert_eq!(drive.read_poll(), 0x84);
    assert!(!drive.irq_asserted());

    send_mei_cmd(&mut drive, [0x09, 3, 0, 0, 0, 0, 0], t);
    assert!(!drive.peek_double_speed());
    send_mei_cmd(&mut drive, [0x10, 0, 2, 0, 0, 0, 1], t);
    assert_eq!(drive.peek_motion(), DriveMotion::Reading);
    drive.write_command(0x83, t);
    drive.write_poll(0x0f);
    assert_eq!(drive.read_poll(), 0x8f);
    assert_eq!(drive.peek_motion(), DriveMotion::Ready);
    assert!(drive.peek_disc_present());
    assert_eq!(drive.peek_last_sense(), SENSE_OK);
    assert_eq!(
        drive.state().mode_pages,
        MeiDriveState::power_on(true).mode_pages
    );
    assert_eq!(drive.state().cmd_len, 0);
    assert_eq!(drive.state().status_len, 0);
    assert_eq!(drive.state().data_len, 0);
    assert_eq!(drive.next_publication(), None);

    drive.write_poll(0x8f);
    send_mei_cmd(&mut drive, [0x83, 0, 0, 0, 0, 0, 0], t);
    assert_eq!(drive.read_status(), 0);
    assert_eq!(drive.read_poll(), 0x0f);
    assert_eq!(drive.next_publication(), None);
    drive.write_poll(0x04);
    assert_eq!(drive.read_poll(), 0x84);
    drive.write_poll(0x84);
    assert_eq!(drive.read_poll(), 0x04);
    drive.open_tray_now();
    assert_eq!(drive.read_poll(), 0x84);
    assert!(!drive.irq_asserted());
}

#[test]
fn mei_mode_set_cancels_data_but_page_three_preserves_cdda() {
    let t = DriveTiming {
        now: 0,
        bus_period: 1,
        timebase: TdoTimebase::new(TdoStandard::Ntsc),
    };
    let mut drive = MeiDrive::power_on_with_disc(make_mixed_disc(4, 2));
    send_mei_cmd(&mut drive, [0x10, 0, 2, 0, 0, 0, 2], t);
    assert_eq!(drive.peek_motion(), DriveMotion::Reading);
    send_mei_cmd(&mut drive, [0x09, 3, 0, 0, 0, 0, 0], t);
    assert_eq!(drive.peek_motion(), DriveMotion::Ready);
    assert!(!drive.state().read_active);
    assert_eq!(drive.peek_data_len(), 0);

    send_mei_cmd(&mut drive, [0x10, 0, 2, 4, 0, 0, 2], t);
    assert!(drive.state().read_is_audio);
    let cdda_next = drive.state().next_sector_at;
    send_mei_cmd(&mut drive, [0x09, 3, 0x80, 0, 0, 0, 0], t);
    assert!(drive.state().read_active);
    assert_eq!(drive.state().next_sector_at, cdda_next);
    assert_eq!(drive.state().read_remaining, 2);
    send_mei_cmd(&mut drive, [0x09, 5, 0, 1, 0, 2, 0], t);
    assert!(!drive.state().read_active);
    assert_eq!(drive.peek_motion(), DriveMotion::Ready);
}

#[derive(Default)]
struct DmaTrace {
    cycles: Vec<(u8, Event)>,
    probes: Vec<ProbeEvent>,
}

impl Observer for DmaTrace {
    const ENABLED: bool = true;
    type Reason = Vec<RuleMatch<()>>;

    fn event(&mut self, master: u8, event: &Event) {
        self.cycles.push((master, *event));
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        self.probes.push(*event);
        Flow::Continue
    }
}

impl Rewind for DmaTrace {
    type Mark = (usize, usize);

    fn mark(&mut self) -> Self::Mark {
        (self.cycles.len(), self.probes.len())
    }

    fn rewind(&mut self, &(cycles, probes): &Self::Mark) {
        self.cycles.truncate(cycles);
        self.probes.truncate(probes);
    }
}

struct FaultingSource {
    fail_frame: u32,
}

impl FrameSource for FaultingSource {
    fn identity(&self) -> [u8; 32] {
        [0x5A; 32]
    }

    fn media_digest(&self) -> [u8; 32] {
        [0xA5; 32]
    }

    fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        if frame == self.fail_frame {
            return Err(MediaFault {
                frame,
                container: String::from("synthetic"),
                path: String::new(),
                code: 1,
                reason: String::from("injected sector read fault"),
            });
        }
        out.raw.fill(0x33);
        out.subcode.fill(0);
        out.kind = SectorKind::Mode1;
        Ok(())
    }
}

#[test]
fn mei_toc_session_subq_seek_and_xbus_dma_end_to_end() {
    let disc = make_mixed_disc(8, 8);
    let expected_s0 = synthetic_mode1_sector(0);
    let expected_s1 = synthetic_mode1_sector(1);

    let mut sys = boot_with_disc(ROM_MEI_TOC_SUBQ_SEEK_AND_DMA, disc);
    let tb = sys.tdo_timebase();
    // 2 sectors at 2x take ~13.33 ms; 25 ms budget gives ample headroom.
    let budget = tb.ticks_per_second() / 40;
    run_to(&mut sys, budget);

    assert_eq!(sys.tdo_registers().r[5], 1, "DEXINT must fire");
    assert_eq!(sys.tdo_registers().r[6], 0x55, "completion status drained");

    let dram = sys.tdo_dram();
    assert_eq!(&dram[0x0400..0x0408], &[0x8B, 0x00, 1, 2, 0, 2, 16, 0xE3]);
    assert_eq!(
        &dram[0x0410..0x041A],
        &[0x8C, 0x00, 0x14, 1, 0x00, 0, 2, 0, 0x00, 0xE3]
    );
    assert_eq!(&dram[0x0420..0x0428], &[0x8D, 0, 0, 0, 0, 0, 0, 0xE3]);
    assert_eq!(&dram[0x0430..0x0432], &[0x01, 0xE3]);
    assert_eq!(
        &dram[0x0440..0x044C],
        &[0x87, 0x00, 0x41, 0x01, 0x01, 0, 2, 2, 0, 0, 2, 0xE3]
    );
    assert_eq!(&dram[0x0450..0x0452], &[0x10, 0xE3]);
    assert_eq!(&dram[0x1000..0x1800], &expected_s0.raw[16..2064]);
    assert_eq!(&dram[0x1800..0x2000], &expected_s1.raw[16..2064]);
}

#[test]
fn a_debugger_sees_every_xbus_dma_write_to_ram() {
    use super::debug::{RamWriter, checked_ram_writes};

    let mut sys = boot_with_disc(ROM_MEI_TOC_SUBQ_SEEK_AND_DMA, make_mixed_disc(8, 8));
    let budget = sys.tdo_timebase().ticks_per_second() / 40;
    let writes = checked_ram_writes(&mut sys, Time::tdo(budget));
    let bytes: u32 = writes
        .iter()
        .filter(|write| {
            write.writer == RamWriter::XbusDma && (0x1000..0x2000).contains(&write.offset)
        })
        .map(|write| write.lanes.count_ones())
        .sum();
    assert_eq!(bytes, 0x1000);
}

#[test]
fn optical_1x_vs_2x_cadence_4mbs_burst_and_32kib_backpressure() {
    let tb = TdoTimebase::new(TdoStandard::Ntsc);
    let bus_period = u64::from(tb.dspp());
    let disc = make_mixed_disc(24, 4);
    let mut drive = MeiDrive::power_on_with_disc(disc);
    let mut buf = MemBlock::new(
        MemId {
            path: [5, 1, 0, 0],
            key: DRIVE_BUF_KEY,
        },
        MemClass::Volatile,
        DRIVE_BUF_LEN,
    );

    // Cold mode page 3 [0x80, 0, 0, 0, 0] matches native 2x capability.
    assert!(drive.peek_double_speed());
    assert_eq!(drive.state().mode_pages[3], [0x80, 0, 0, 0, 0]);
    assert_eq!(
        XbusFabric::dma_beat_b_ticks(0, 0, false),
        XBUS_DMA_MIN_BEAT_B_TICKS
    );

    // 2x optical cadence (150 sectors/s) vs 4 MB/s DMA host burst.
    let t0 = 1_000_000u64;
    let timing0 = DriveTiming {
        now: t0,
        bus_period,
        timebase: tb,
    };
    send_mei_cmd(&mut drive, [0x10, 0, 2, 0, 0, 0, 20], timing0);
    assert_eq!(drive.state().next_sector_at, t0 + tb.sector_150());

    // Fill all 16 x 2048 = 32,768 bytes, then verify sector 17 triggers backpressure.
    let mut t = t0;
    for sector in 0..16u16 {
        t = t0 + u64::from(sector + 1) * tb.sector_150();
        drive.publish_due(t, &mut buf, tb);
        assert_eq!(
            usize::from(drive.peek_data_len()),
            usize::from(sector + 1) * 2048
        );
        assert!(!drive.state().read_stalled);
    }
    let t_stall = t + tb.sector_150();
    drive.publish_due(t_stall, &mut buf, tb);
    assert!(drive.state().read_stalled);
    assert_eq!(usize::from(drive.peek_data_len()), DRIVE_BUF_LEN);
    assert_eq!(drive.state().read_remaining, 4);

    // Drain 1 sector via PIO (shared stream with DMA) -> backpressure clears.
    let expected_s0 = synthetic_mode1_sector(0);
    let drain_timing = DriveTiming {
        now: t_stall + bus_period,
        bus_period,
        timebase: tb,
    };
    for &expected_byte in &expected_s0.raw[16..2064] {
        assert_eq!(drive.read_data_pio(&buf, drain_timing), expected_byte);
    }
    assert!(!drive.state().read_stalled);
    assert_eq!(
        drive.state().next_sector_at,
        t_stall + bus_period + tb.sector_150()
    );

    // Switch guest to 1x via mode page 3 ([0x00, 0, 0, 0, 0]) and verify 75/s cadence.
    let t_1x = t_stall + 10 * bus_period;
    let timing_1x = DriveTiming {
        now: t_1x,
        bus_period,
        timebase: tb,
    };
    send_mei_cmd(&mut drive, [0x09, 0x03, 0x00, 0, 0, 0, 0], timing_1x);
    let reply_mode = drain_reply(&mut drive, &mut buf, t_1x + bus_period, tb);
    assert_eq!(reply_mode, vec![0x09, 0xE1]);
    assert!(!drive.peek_double_speed());

    send_mei_cmd(&mut drive, [0x10, 0, 2, 0, 0, 0, 1], timing_1x);
    assert_eq!(drive.state().next_sector_at, t_1x + tb.sector_75());
    // 512 DMA beats at 4 MB/s take 12,800 B-ticks, strictly faster than 2x or 1x optical.
    let dma_sector_ticks = 512 * XBUS_DMA_MIN_BEAT_B_TICKS * bus_period;
    assert!(dma_sector_ticks * 10 < tb.sector_150());
}

#[test]
fn cdda_audio_disc_digital_xbus_dma_on_44100hz_grid_and_transport() {
    let disc = make_audio_only_disc(6, 4);
    assert!(disc.is_audio_only());
    let expected_a0 = synthetic_audio_sector(0x40);
    let expected_a1 = synthetic_audio_sector(0x41);

    let mut sys = boot_with_disc(ROM_CDDA_DMA_READ, disc.clone());
    let tb = sys.tdo_timebase();
    // Exact Red Book 44.1 kHz relationship: 1 sector = 588 stereo pairs.
    assert_eq!(tb.sector_75(), 588 * u64::from(tb.cdda_pair()));

    // 2 CD-DA sectors at 75/s take ~26.67 ms; run 40 ms.
    run_to(&mut sys, tb.ticks_per_second() / 25);
    assert_eq!(sys.tdo_registers().r[6], 0xAA);
    assert_eq!(&sys.tdo_dram()[0x0500..0x0502], &[0x10, 0xE3]);
    assert_eq!(&sys.tdo_dram()[0x2000..0x2930], &expected_a0.raw);
    assert_eq!(&sys.tdo_dram()[0x2930..0x3260], &expected_a1.raw);

    // Direct audio transport commands: 0x0F play track, 0x0D pause/resume, 0x87 pregap Q.
    let bus_period = u64::from(tb.dspp());
    let mut drive = MeiDrive::power_on_with_disc(disc);
    let mut buf = MemBlock::new(
        MemId {
            path: [5, 1, 0, 0],
            key: DRIVE_BUF_KEY,
        },
        MemClass::Volatile,
        DRIVE_BUF_LEN,
    );
    let t = 500_000u64;
    let timing = DriveTiming {
        now: t,
        bus_period,
        timebase: tb,
    };

    // Seek into Track 2 pregap (frame 156 = 00:02:06, 2 frames before Track 2 INDEX 01 = 158).
    send_mei_cmd(&mut drive, [0x01, 0x02, 0, 2, 6, 0, 0], timing);
    assert_eq!(
        drain_reply(&mut drive, &mut buf, t + bus_period, tb),
        vec![0x01, 0xE3]
    );
    send_mei_cmd(&mut drive, [0x87, 0, 0, 0, 0, 0, 0], timing);
    assert_eq!(
        drain_reply(&mut drive, &mut buf, t + bus_period, tb),
        vec![0x87, 0x00, 0x01, 0x02, 0x00, 0, 2, 6, 0, 0, 2, 0xE3]
    );

    // Play Track 1 (0x0F), advance 1 sector on 75/s grid, pause (0x0D 0x00), resume (0x0D 0x80).
    send_mei_cmd(&mut drive, [0x0F, 1, 0, 1, 0, 0, 0], timing);
    assert_eq!(
        drain_reply(&mut drive, &mut buf, t + bus_period, tb),
        vec![0x0F, 0xE3]
    );
    assert_eq!(drive.peek_motion(), DriveMotion::Playing);
    assert_eq!(drive.peek_head_frame(), 150);

    drive.publish_due(t + tb.sector_75(), &mut buf, tb);
    assert_eq!(drive.peek_head_frame(), 151);

    let pause_timing = DriveTiming {
        now: t + tb.sector_75() + bus_period,
        bus_period,
        timebase: tb,
    };
    send_mei_cmd(&mut drive, [0x0D, 0x00, 0, 0, 0, 0, 0], pause_timing);
    let _ = drain_reply(&mut drive, &mut buf, pause_timing.now + bus_period, tb);
    assert_eq!(drive.peek_motion(), DriveMotion::Paused);
    drive.publish_due(pause_timing.now + 5 * tb.sector_75(), &mut buf, tb);
    assert_eq!(drive.peek_head_frame(), 151);

    let resume_timing = DriveTiming {
        now: pause_timing.now + 6 * tb.sector_75(),
        bus_period,
        timebase: tb,
    };
    send_mei_cmd(&mut drive, [0x0D, 0x80, 0, 0, 0, 0, 0], resume_timing);
    let _ = drain_reply(&mut drive, &mut buf, resume_timing.now + bus_period, tb);
    assert_eq!(drive.peek_motion(), DriveMotion::Playing);
    drive.publish_due(resume_timing.now + tb.sector_75(), &mut buf, tb);
    assert_eq!(drive.peek_head_frame(), 152);

    // Lead-out TOC entry (0x8C track 0xAA) and audio track control 0x10.
    send_mei_cmd(&mut drive, [0x8C, 0, 0xAA, 0, 0, 0, 0], resume_timing);
    assert_eq!(
        drain_reply(&mut drive, &mut buf, resume_timing.now + bus_period, tb),
        vec![0x8C, 0x00, 0x10, 0xAA, 0x00, 0, 2, 12, 0x00, 0xE3]
    );
}

#[test]
fn malformed_media_and_invalid_mei_commands_never_panic() {
    // Malformed TOC and missing backing rejections.
    assert_eq!(
        TdoDisc::from_media(CdMedia::default()).err(),
        Some(TdoDiscError::EmptyToc)
    );
    let no_backing = CdMedia::try_new(
        vec![CdTrack {
            start: 0,
            index_one: 150,
            data: true,
        }]
        .into_boxed_slice(),
        160,
    )
    .unwrap();
    assert_eq!(
        TdoDisc::from_media(no_backing).err(),
        Some(TdoDiscError::MissingSectorBacking)
    );
    assert_eq!(msf_to_frame(100, 0, 0), None);
    assert_eq!(msf_to_frame(0, 60, 0), None);
    assert_eq!(msf_to_frame(0, 0, 75), None);

    let tb = TdoTimebase::new(TdoStandard::Ntsc);
    let bus_period = u64::from(tb.dspp());
    let timing = DriveTiming {
        now: 1000,
        bus_period,
        timebase: tb,
    };
    let mut buf = MemBlock::new(
        MemId {
            path: [5, 1, 0, 0],
            key: DRIVE_BUF_KEY,
        },
        MemClass::Volatile,
        DRIVE_BUF_LEN,
    );

    // Faulting FrameSource mid-read sets SENSE_UNRECOVERED_READ without panic.
    let fault_media = CdMedia::try_new(
        vec![CdTrack {
            start: 0,
            index_one: 150,
            data: true,
        }]
        .into_boxed_slice(),
        160,
    )
    .unwrap()
    .with_frame_source(Arc::new(FaultingSource { fail_frame: 151 }))
    .unwrap();
    let fault_disc = TdoDisc::from_media(fault_media).unwrap();
    let mut drive = MeiDrive::power_on_with_disc(fault_disc);

    send_mei_cmd(&mut drive, [0x10, 0, 2, 0, 0, 0, 2], timing);
    drive.publish_due(1000 + tb.sector_150(), &mut buf, tb);
    assert_eq!(drive.peek_data_len(), 2048);
    drive.publish_due(1000 + 2 * tb.sector_150(), &mut buf, tb);
    assert_eq!(drive.peek_last_sense(), SENSE_UNRECOVERED_READ);
    let err_reply = drain_reply(&mut drive, &mut buf, 1000 + 2 * tb.sector_150(), tb);
    assert_eq!(err_reply, vec![0x10, 0xF2]);
}

#[test]
fn invalid_mei_commands_and_empty_tray_sense_rules() {
    let tb = TdoTimebase::new(TdoStandard::Ntsc);
    let bus_period = u64::from(tb.dspp());
    let timing = DriveTiming {
        now: 1000,
        bus_period,
        timebase: tb,
    };
    let mut buf = MemBlock::new(
        MemId {
            path: [5, 1, 0, 0],
            key: DRIVE_BUF_KEY,
        },
        MemClass::Volatile,
        DRIVE_BUF_LEN,
    );
    let mut drive = MeiDrive::power_on_with_disc(make_mixed_disc(6, 2));

    // Invalid MSF, out-of-range read, bad track, bad mode page, bad sector length.
    for (cmd, expected_sense) in [
        ([0x10, 0, 60, 0, 0, 0, 1], SENSE_ADDRESS),
        ([0x10, 0, 2, 5, 0, 0, 20], SENSE_END_OF_RANGE),
        ([0x10, 99, 59, 74, 0xFF, 0xFF, 0xFF], SENSE_END_OF_RANGE),
        ([0x8C, 0, 0, 0, 0, 0, 0], SENSE_ADDRESS),
        ([0x8C, 0, 5, 0, 0, 0, 0], SENSE_ADDRESS),
        ([0x09, 6, 0, 0, 0, 0, 0], SENSE_ILLEGAL_REQ),
        ([0x09, 0, 0, 0x04, 0xD2, 0, 0], SENSE_CMD_FIELD),
    ] {
        send_mei_cmd(&mut drive, cmd, timing);
        let reply = drain_reply(&mut drive, &mut buf, 1000 + bus_period, tb);
        assert_eq!(reply.len(), 2);
        assert_ne!(reply[1] & 0x10, 0, "error bit set for cmd {:02X}", cmd[0]);
        assert_eq!(drive.peek_last_sense(), expected_sense);
    }

    // Spin down -> media commands return SENSE_NOT_READY.
    send_mei_cmd(&mut drive, [0x03, 0, 0, 0, 0, 0, 0], timing);
    let _ = drain_reply(&mut drive, &mut buf, 1000 + bus_period, tb);
    assert!(!drive.peek_spindle_up());
    assert!(drive.peek_disc_present());
    send_mei_cmd(&mut drive, [0x8B, 0, 0, 0, 0, 0, 0], timing);
    let _ = drain_reply(&mut drive, &mut buf, 1000 + bus_period, tb);
    assert_eq!(drive.peek_last_sense(), SENSE_NOT_READY);

    // Empty tray close keeps disc_present and spindle_up clear (drive.rs note 9).
    let mut empty = MeiDrive::power_on();
    send_mei_cmd(&mut empty, [0x06, 0, 0, 0, 0, 0, 0], timing);
    let _ = drain_reply(&mut empty, &mut buf, 1000 + bus_period, tb);
    assert!(!empty.peek_door_closed());
    send_mei_cmd(&mut empty, [0x07, 0, 0, 0, 0, 0, 0], timing);
    let close_reply = drain_reply(&mut empty, &mut buf, 1000 + bus_period, tb);
    assert_eq!(close_reply, vec![0x07, 0x83]);
    assert!(empty.peek_door_closed());
    assert!(!empty.peek_disc_present());
    assert!(!empty.peek_spindle_up());
    send_mei_cmd(&mut empty, [0x8B, 0, 0, 0, 0, 0, 0], timing);
    let _ = drain_reply(&mut empty, &mut buf, 1000 + bus_period, tb);
    assert_eq!(empty.peek_last_sense(), SENSE_DISC_ABSENT);
    // 0x82 consumes recorded sense.
    send_mei_cmd(&mut empty, [0x82, 0, 0, 0, 0, 0, 0], timing);
    let sense_reply = drain_reply(&mut empty, &mut buf, 1000 + bus_period, tb);
    assert_eq!(sense_reply[1], SENSE_DISC_ABSENT);
    assert_eq!(empty.peek_last_sense(), SENSE_OK);

    // Tray close with a mounted disc latches SENSE_MEDIA_CHANGED.
    drive.open_tray_now();
    drive.close_tray_now(false);
    assert_eq!(drive.peek_last_sense(), SENSE_MEDIA_CHANGED);
}

#[test]
fn adr0026_tie_tray_change_vs_sector_publication_and_xbus_dma() {
    let disc = make_mixed_disc(6, 2);
    let expected_first_word = synthetic_mode1_sector(0).raw[16..20].to_vec();

    // Find the exact sector-1 publication tick `t_pub` once `0x10` is armed.
    let mut probe = boot_with_disc(ROM_MEI_TOC_SUBQ_SEEK_AND_DMA, disc.clone());
    let tb = probe.tdo_timebase();
    let step = u64::from(tb.line());
    let mut armed_at = 0u64;
    for _ in 0..20 {
        armed_at += step;
        run_to(&mut probe, armed_at);
        if probe.tdo_drive().state().read_active {
            break;
        }
    }
    assert!(probe.tdo_drive().state().read_active);
    let t_pub = probe.tdo_drive().state().next_sector_at;
    let final_cut = t_pub + 500_000;

    for (tray_at, expect_beat0) in [(t_pub - 1, false), (t_pub, false), (t_pub + 1, true)] {
        // 1. Uninterrupted run.
        let mut straight = boot_with_disc(ROM_MEI_TOC_SUBQ_SEEK_AND_DMA, disc.clone());
        run_to(&mut straight, armed_at);
        straight.tdo_schedule_tray_open(tray_at);
        run_to(&mut straight, final_cut);

        assert!(!straight.tdo_drive().peek_door_closed());
        assert_eq!(straight.tdo_drive().peek_media_generation(), 1);
        assert!(!straight.tdo_xbus().state().dma_armed);
        if expect_beat0 {
            assert_eq!(&straight.tdo_dram()[0x1000..0x1004], &expected_first_word);
            assert_eq!(&straight.tdo_dram()[0x1004..0x1008], &[0, 0, 0, 0]);
        } else {
            assert_eq!(&straight.tdo_dram()[0x1000..0x1004], &[0, 0, 0, 0]);
        }

        // 2. Split run + File restore right before `tray_at` (half-open retention).
        let mut split = boot_with_disc(ROM_MEI_TOC_SUBQ_SEEK_AND_DMA, disc.clone());
        run_to(&mut split, armed_at);
        split.tdo_schedule_tray_open(tray_at);
        run_to(&mut split, tray_at);
        // Half-open [from, tray_at): tray change due at `tray_at` has NOT fired yet.
        assert!(split.tdo_drive().peek_door_closed());
        let wire = file_bytes(&split);

        let mut restored = boot_with_disc(ROM_MEI_TOC_SUBQ_SEEK_AND_DMA, disc.clone());
        let mut tools = restored.tdo_file_tools().unwrap();
        restored.tdo_load_file(&wire, &mut tools).unwrap();
        run_to(&mut split, final_cut);
        run_to(&mut restored, final_cut);

        let straight_pos = xxh64(0, &positional_bytes(&straight));
        let straight_file = xxh64(0, &file_bytes(&straight));
        assert_eq!(xxh64(0, &positional_bytes(&split)), straight_pos);
        assert_eq!(xxh64(0, &file_bytes(&split)), straight_file);
        assert_eq!(xxh64(0, &positional_bytes(&restored)), straight_pos);
        assert_eq!(xxh64(0, &file_bytes(&restored)), straight_file);
    }
}

#[test]
fn adr0026_tie_command_strobe_vs_sector_publication_and_xbus_dma() {
    let disc = make_mixed_disc(4, 2);
    let expected_first_word = synthetic_mode1_sector(0).raw[16..20].to_vec();

    // Discover the exact legal ARM60 effect tick `t_cmd` of the `0x08` Abort write.
    let mut finder = boot_with_disc(ROM_XBUS_ABORT_TIE, disc.clone());
    let tb = finder.tdo_timebase();
    let mut trace = Inspect::trace(DmaTrace::default(), TableKind::Exact);
    let mut slot = finder.slot();
    let discover_end = Time::tdo(4 * u64::from(tb.line()));
    assert_eq!(
        finder.run_until(&mut trace, discover_end, &mut slot),
        RunOutcome::Reached(discover_end)
    );
    assert_eq!(finder.tdo_registers().r[6], 1);

    let t_cmd = trace
        .obs
        .cycles
        .iter()
        .find_map(|&(master, ev)| match ev {
            Event::Cycle {
                kind: CycleKind::Write,
                addr: 0x0340_0580,
                data: 0x08,
                effect,
                ..
            } if master == 0 => Some(effect),
            _ => None,
        })
        .expect("0x08 Abort strobe observed on legal ARM60 edge");

    // Step to right after `0x10` read arms (`r5 == 1`) before `t_cmd`.
    let bus_period = u64::from(tb.dspp());
    let mut armed_probe = boot_with_disc(ROM_XBUS_ABORT_TIE, disc.clone());
    let mut armed_cut = 0u64;
    for _ in 0..4000 {
        armed_cut += bus_period;
        run_to(&mut armed_probe, armed_cut);
        if armed_probe.tdo_registers().r[5] == 1 {
            break;
        }
    }
    assert_eq!(armed_probe.tdo_registers().r[5], 1);
    assert!(armed_cut + 2 < t_cmd);
    let final_cut = t_cmd + 200_000;

    for (pub_at, expect_beat0) in [
        (t_cmd - 1, true),  // command at t+1: beat 0 commits before abort
        (t_cmd, true),      // tied at t: step 3+4 publish & beat 0 win before step 5 abort
        (t_cmd + 1, false), // command at t-1: abort wins before publication
    ] {
        let mut straight = boot_with_disc(ROM_XBUS_ABORT_TIE, disc.clone());
        run_to(&mut straight, armed_cut);
        assert!(straight.tdo_drive().state().read_active);
        // Align fixture-owned optical sector phase while keeping CPU strobe on legal edge.
        let mut st = *straight.tdo_drive().state();
        st.next_sector_at = pub_at;
        tamper(&mut straight, |m| m.bus.drive.load_state(st).unwrap());
        let mut xst = *straight.tdo_xbus().state();
        xst.dma_next_beat_at = armed_cut;
        tamper(&mut straight, |m| m.bus.xbus.load_state(xst).unwrap());

        let saved_before = file_bytes(&straight);
        run_to(&mut straight, final_cut);

        if expect_beat0 {
            assert_eq!(&straight.tdo_dram()[0x1000..0x1004], &expected_first_word);
            assert_eq!(&straight.tdo_dram()[0x1004..0x1008], &[0, 0, 0, 0]);
        } else {
            assert_eq!(&straight.tdo_dram()[0x1000..0x1004], &[0, 0, 0, 0]);
        }
        assert_eq!(straight.tdo_drive().peek_data_len(), 0);
        assert_eq!(straight.tdo_drive().peek_motion(), DriveMotion::Ready);

        // Split + File restore at `armed_cut` and again at `t_cmd` match uninterrupted digests.
        let mut restored = boot_with_disc(ROM_XBUS_ABORT_TIE, disc.clone());
        let mut tools = restored.tdo_file_tools().unwrap();
        restored.tdo_load_file(&saved_before, &mut tools).unwrap();
        run_to(&mut restored, t_cmd);
        let mid_pos = positional_bytes(&restored);
        let mut scratch = restored.state_scratch();
        restored
            .tdo_load_positional(&mid_pos, &mut scratch)
            .unwrap();
        run_to(&mut restored, final_cut);

        assert_eq!(
            xxh64(0, &positional_bytes(&restored)),
            xxh64(0, &positional_bytes(&straight))
        );
        assert_eq!(
            xxh64(0, &file_bytes(&restored)),
            xxh64(0, &file_bytes(&straight))
        );
    }
}

#[test]
fn mid_transfer_savestate_round_trips() {
    let disc = make_mixed_disc(6, 2);
    let tb = TdoTimebase::new(TdoStandard::Ntsc);
    let end = tb.ticks_per_second() / 40;

    // Uninterrupted baseline.
    let mut straight = boot_with_disc(ROM_MEI_TOC_SUBQ_SEEK_AND_DMA, disc.clone());
    run_to(&mut straight, end);
    let straight_pos = xxh64(0, &positional_bytes(&straight));
    let straight_file = xxh64(0, &file_bytes(&straight));

    // Cut mid-transfer while sector 1 is partially drained in `drive_buf` and DMA is active.
    let mut live = boot_with_disc(ROM_MEI_TOC_SUBQ_SEEK_AND_DMA, disc.clone());
    let mut mid = 0u64;
    let step = u64::from(tb.line());
    for _ in 0..400 {
        mid += step;
        run_to(&mut live, mid);
        let d = live.tdo_drive();
        if d.peek_data_len() > 0 && d.peek_data_len() < 2048 && live.tdo_xbus().state().dma_active {
            break;
        }
    }
    assert!(
        live.tdo_drive().peek_data_len() > 0 && live.tdo_xbus().state().dma_active,
        "expected live mid-transfer cut with staged drive_buf bytes"
    );

    // 1. Slot round-trip.
    let mut slot = live.slot();
    live.save(&mut slot).unwrap();
    run_to(&mut live, mid + 250_000);
    live.load(&mut slot).unwrap();

    // 2. Positional round-trip into a fresh machine.
    let pos_wire = positional_bytes(&live);
    let mut from_pos = boot_with_disc(ROM_MEI_TOC_SUBQ_SEEK_AND_DMA, disc.clone());
    let mut scratch = from_pos.state_scratch();
    from_pos
        .tdo_load_positional(&pos_wire, &mut scratch)
        .unwrap();
    run_to(&mut from_pos, end);
    assert_eq!(xxh64(0, &positional_bytes(&from_pos)), straight_pos);
    assert_eq!(xxh64(0, &file_bytes(&from_pos)), straight_file);

    // 3. File round-trip into a fresh machine.
    let file_wire = file_bytes(&live);
    let mut from_file = boot_with_disc(ROM_MEI_TOC_SUBQ_SEEK_AND_DMA, disc);
    let mut tools = from_file.tdo_file_tools().unwrap();
    from_file.tdo_load_file(&file_wire, &mut tools).unwrap();
    run_to(&mut from_file, end);
    assert_eq!(xxh64(0, &positional_bytes(&from_file)), straight_pos);
    assert_eq!(xxh64(0, &file_bytes(&from_file)), straight_file);
}

#[test]
fn malformed_drive_and_xbus_state_rejected() {
    let disc = make_mixed_disc(6, 2);

    let mut bad_head = MeiDriveState::power_on(true);
    bad_head.data_head = 32_768;
    assert_eq!(
        MeiDrive::from_state(bad_head, Some(disc.clone())).err(),
        Some(StateError::InvalidScalar)
    );

    let mut bad_len = MeiDriveState::power_on(true);
    bad_len.data_len = 32_769;
    assert_eq!(bad_len.validate(), Err(StateError::InvalidScalar));

    let mut stale_buffer = MeiDriveState::power_on(true);
    stale_buffer.media_generation = 2;
    stale_buffer.data_len = 16;
    stale_buffer.data_generation = 1;
    assert_eq!(stale_buffer.validate(), Err(StateError::InvalidScalar));

    let mut bad_read_gen = MeiDriveState::power_on(true);
    bad_read_gen.motion = DriveMotion::Reading;
    bad_read_gen.read_active = true;
    bad_read_gen.read_remaining = 1;
    bad_read_gen.media_generation = 3;
    bad_read_gen.read_generation = 2;
    assert_eq!(bad_read_gen.validate(), Err(StateError::InvalidScalar));

    let mut bad_speed = MeiDriveState::power_on(true);
    bad_speed.double_speed = false;
    assert_eq!(bad_speed.validate(), Err(StateError::InvalidScalar));

    let mut bad_motion = MeiDriveState::power_on(false);
    bad_motion.motion = DriveMotion::Ready;
    assert_eq!(bad_motion.validate(), Err(StateError::InvalidScalar));

    let mut bad_disc_frame = MeiDriveState::power_on(true);
    bad_disc_frame.head_frame = disc.lead_out();
    assert_eq!(
        MeiDrive::from_state(bad_disc_frame, Some(disc.clone())).err(),
        Some(StateError::InvalidScalar)
    );
    assert_eq!(
        MeiDrive::from_state(MeiDriveState::power_on(true), None).err(),
        Some(StateError::InvalidScalar)
    );

    let mut bad_xbus = XbusFabricState::power_on();
    bad_xbus.dma_active = true;
    assert_eq!(
        XbusFabric::from_state(bad_xbus).err(),
        Some(StateError::InvalidScalar)
    );

    // Cross-device generation fence rejection in TdoMachine::validate.
    let live = boot_with_disc(ROM_MEI_TOC_SUBQ_SEEK_AND_DMA, disc);
    let mut bad_scalars = live.machine().scalars();
    bad_scalars.xbus.dma_active = true;
    bad_scalars.xbus.dma_armed = true;
    bad_scalars.xbus.dma_write = false;
    bad_scalars.xbus.dma_generation = bad_scalars.drive.media_generation.wrapping_add(1);
    assert_eq!(
        TdoMachine::validate(&bad_scalars, &live.machine().parameters),
        Err(StateError::InvalidScalar)
    );
}

#[test]
fn debug_dma_physical_writer_attribution_and_passive_peeks() {
    let disc = make_audio_only_disc(4, 2);
    let mut sys = boot_with_disc(ROM_CDDA_DMA_READ, disc);
    let tb = sys.tdo_timebase();
    let end = Time::tdo(tb.ticks_per_second() / 25);

    let mut trace = Inspect::trace(DmaTrace::default(), TableKind::Exact);
    let mut slot = sys.slot();
    assert_eq!(
        sys.run_until(&mut trace, end, &mut slot),
        RunOutcome::Reached(end)
    );

    let dma_cycles = trace
        .obs
        .cycles
        .iter()
        .filter(|&&(master, ev)| {
            master == XBUS_DMA_MASTER_ID
                && matches!(
                    ev,
                    Event::Cycle {
                        kind: CycleKind::Write,
                        addr: 0x0000_2000..=0x0000_325C,
                        ..
                    }
                )
        })
        .count();
    assert_eq!(dma_cycles, 2 * 588);

    let dma_probes = trace
        .obs
        .probes
        .iter()
        .filter(|ev| {
            matches!(
                ev,
                ProbeEvent::After {
                    master,
                    pc: None,
                    kind: CycleKind::Write,
                    addr: 0x0000_2000..=0x0000_325C,
                    ..
                } if *master == XBUS_DMA_MASTER_ID
            )
        })
        .count();
    assert_eq!(dma_probes, 2 * 588);

    // Passive peeks leave machine state bit-for-bit unchanged.
    let before = xxh64(0, &positional_bytes(&sys));
    let _ = sys.tdo_peek_word(0x0340_0540);
    let _ = sys.tdo_peek_word(0x0340_0580);
    let _ = sys.tdo_peek_word(0x0340_05C0);
    let _ = sys.tdo_peek_byte(0x0000_2000);
    let _ = sys.tdo_drive().peek_poll();
    let _ = sys.tdo_drive().peek_status_len();
    let _ = sys.tdo_drive().peek_data_len();
    let _ = sys.tdo_drive_buffer().len();
    let after = xxh64(0, &positional_bytes(&sys));
    assert_eq!(before, after);
}

#[test]
#[ignore = "needs local panafz1.bin via TOP_3DO_FZ1_BIOS and audio CD via TOP_3DO_AUDIO_CD"]
fn fz1_usa_stock_bios_audio_cd_milestone_c_smoke() {
    extern crate std;
    use sha1::{Digest as _, Sha1};

    const EXPECTED_BIOS_SHA1: &str = "34bf189111295f74d7b7dfc1f304d98b8d36325a";

    let bios_path =
        std::env::var("TOP_3DO_FZ1_BIOS").expect("set TOP_3DO_FZ1_BIOS to local panafz1.bin path");
    let cd_path = std::env::var("TOP_3DO_AUDIO_CD")
        .expect("set TOP_3DO_AUDIO_CD to local audio CD .bin or .cue path");

    let bios_raw = std::fs::read(&bios_path).expect("read local panafz1.bin");
    assert_eq!(bios_raw.len(), ROM_LEN);
    let mut sha1_hex = String::with_capacity(40);
    for byte in Sha1::digest(&bios_raw) {
        use core::fmt::Write as _;
        let _ = write!(sha1_hex, "{byte:02x}");
    }
    assert_eq!(sha1_hex, EXPECTED_BIOS_SHA1, "unexpected panafz1.bin SHA-1");

    let disc = load_audio_cd_from_path(&cd_path);
    assert!(disc.is_audio_only(), "TOP_3DO_AUDIO_CD must be an audio CD");

    let firmware = TdoFirmware::from_stock_bytes(
        TdoProfile::Fz1Usa,
        bios_raw.clone().into_boxed_slice(),
        None,
    )
    .expect("stock FZ-1 USA firmware admission");
    let mut sys = System::<Tdo>::tdo_power_on_with_disc(
        TdoConfig::stock(TdoProfile::Fz1Usa),
        firmware,
        disc.clone(),
        INSTANCE,
    )
    .expect("power on FZ-1 USA with audio CD");

    let ticks_per_sec = sys.tdo_timebase().ticks_per_second();
    let slice = ticks_per_sec / 20;
    let max_budget = 10 * ticks_per_sec;
    let mut now = 0u64;
    while now < max_budget && !sys.tdo_video_setup_reached() {
        now += slice;
        run_to(&mut sys, now);
    }
    assert!(
        sys.tdo_video_setup_reached(),
        "FZ-1 USA BIOS did not reach video setup with audio CD mounted"
    );

    // Run additional slices so BIOS queries TOC / enters audio player path.
    for _ in 0..20 {
        now += slice;
        run_to(&mut sys, now);
    }

    let saved = file_bytes(&sys);
    let mut restored = System::<Tdo>::tdo_power_on_with_disc(
        TdoConfig::stock(TdoProfile::Fz1Usa),
        TdoFirmware::from_stock_bytes(TdoProfile::Fz1Usa, bios_raw.into_boxed_slice(), None)
            .unwrap(),
        disc,
        INSTANCE,
    )
    .unwrap();
    let mut tools = restored.tdo_file_tools().unwrap();
    restored.tdo_load_file(&saved, &mut tools).unwrap();

    let next_target = now + slice;
    run_to(&mut sys, next_target);
    run_to(&mut restored, next_target);
    assert_eq!(
        xxh64(0, &file_bytes(&sys)),
        xxh64(0, &file_bytes(&restored))
    );
}

fn load_audio_cd_from_path(path_str: &str) -> TdoDisc {
    extern crate std;
    let path = std::path::Path::new(path_str);
    let ext_is_cue = path
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|ext| ext.eq_ignore_ascii_case("cue"));
    if ext_is_cue {
        let cue = std::fs::read_to_string(path).expect("read audio CD .cue");
        let dir = path.parent().unwrap_or_else(|| std::path::Path::new("."));
        let mut bin_file: Option<std::path::PathBuf> = None;
        let mut track_starts: Vec<u32> = Vec::new();
        for line in cue.lines() {
            let trimmed = line.trim();
            if let Some(rel) = trimmed
                .strip_prefix("FILE ")
                .and_then(|rest| rest.split('"').nth(1))
            {
                bin_file = Some(dir.join(rel));
            } else if let Some(frame) = parse_cue_index01(trimmed) {
                track_starts.push(frame + PREGAP_FRAMES);
            }
        }
        let raw_bin = std::fs::read(bin_file.expect("CUE FILE entry")).expect("read CUE .bin");
        assert!(
            !raw_bin.is_empty() && raw_bin.len() % 2352 == 0,
            "audio BIN must be a non-empty multiple of 2352 bytes"
        );
        let bin_sectors = u32::try_from(raw_bin.len() / 2352).expect("sector count fits u32");
        let lead_out = PREGAP_FRAMES + bin_sectors;
        if track_starts.is_empty() {
            track_starts.push(PREGAP_FRAMES);
        }
        let tracks: Vec<CdTrack> = track_starts
            .iter()
            .enumerate()
            .map(|(idx, &index_one)| CdTrack {
                start: if idx == 0 { 0 } else { index_one },
                index_one,
                data: false,
            })
            .collect();
        let sectors = build_audio_sectors_from_bin(&raw_bin);
        let media = CdMedia::try_new(tracks.into_boxed_slice(), lead_out)
            .expect("valid CUE audio timeline")
            .with_sectors(sectors)
            .expect("attach CUE audio sectors");
        TdoDisc::from_media(media).expect("admit CUE audio disc")
    } else {
        let raw_bin = std::fs::read(path).expect("read raw audio CD .bin");
        assert!(
            !raw_bin.is_empty() && raw_bin.len() % 2352 == 0,
            "raw audio BIN must be a non-empty multiple of 2352 bytes"
        );
        let bin_sectors = u32::try_from(raw_bin.len() / 2352).expect("sector count fits u32");
        let lead_out = PREGAP_FRAMES + bin_sectors;
        let tracks = vec![CdTrack {
            start: 0,
            index_one: PREGAP_FRAMES,
            data: false,
        }]
        .into_boxed_slice();
        let sectors = build_audio_sectors_from_bin(&raw_bin);
        let media = CdMedia::try_new(tracks, lead_out)
            .expect("valid raw audio timeline")
            .with_sectors(sectors)
            .expect("attach raw audio sectors");
        TdoDisc::from_media(media).expect("admit raw audio disc")
    }
}

fn parse_cue_index01(trimmed: &str) -> Option<u32> {
    let rest = trimmed.strip_prefix("INDEX 01 ")?.trim();
    let mut parts = rest.split(':');
    let m = parts.next()?.parse::<u8>().ok()?;
    let s = parts.next()?.parse::<u8>().ok()?;
    let f = parts.next()?.parse::<u8>().ok()?;
    msf_to_frame(m, s, f)
}

fn build_audio_sectors_from_bin(raw_bin: &[u8]) -> Box<[CdSector]> {
    let mut sectors = Vec::with_capacity(PREGAP_FRAMES as usize + raw_bin.len() / 2352);
    for _ in 0..PREGAP_FRAMES {
        sectors.push(CdSector {
            raw: [0; 2352],
            subcode: [0; 96],
        });
    }
    for chunk in raw_bin.chunks_exact(2352) {
        let mut raw = [0u8; 2352];
        raw.copy_from_slice(chunk);
        sectors.push(CdSector {
            raw,
            subcode: [0; 96],
        });
    }
    sectors.into_boxed_slice()
}

// --- I-3DO-CD2 (#706): Opera FS boot/handoff, DIPIR fencing, and streaming tie tests ---

const GUEST_LAUNCHME_CODE: &[(u32, u32)] = &[
    (0x0000, 0xE3A0_4000), // mov r4, #0 ; checksum = 0
    (0x0004, 0xE3A0_5000), // mov r5, #0 ; byte offset = 0
    (0x0008, 0xE790_3005), // ldr r3, [r0, r5] ; load word from LaunchMe
    (0x000C, 0xE084_4003), // add r4, r4, r3 ; checksum += word
    (0x0010, 0xE1A0_4FE4), // mov r4, r4, ror #31 ; rotl 1
    (0x0014, 0xE024_4003), // eor r4, r4, r3 ; xor word
    (0x0018, 0xE285_5004), // add r5, r5, #4 ; offset += 4
    (0x001C, 0xE155_0001), // cmp r5, r1 ; done all 6144 bytes?
    (0x0020, 0x1AFF_FFF8), // bne sum_loop ; loop
    (0x0024, 0xE59F_3018), // ldr r3, [pc, #24] ; 'PORT'
    (0x0028, 0xE582_3020), // str r3, [r2, #0x20] ; trace[8] = 'PORT'
    (0x002C, 0xE582_4024), // str r4, [r2, #0x24] ; trace[9] = checksum
    (0x0030, 0xE241_5004), // sub r5, r1, #4 ; 0x17FC
    (0x0034, 0xE790_3005), // ldr r3, [r0, r5] ; sector-2 sentinel
    (0x0038, 0xE582_3028), // str r3, [r2, #0x28] ; trace[10] = sentinel
    (0x003C, 0xE59F_6004), // ldr r6, [pc, #4] ; 0x0000_C0DE
    (0x0040, 0xEAFF_FFFE), // b guest_halt ; halt in guest LaunchMe
    (0x0044, 0x504F_5254), // 'PORT'
    (0x0048, 0x0000_C0DE), // guest handoff done
];

const ROM_OPERA_FS_BOOT_AND_HANDOFF: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018), // ldr pc, [pc, #24] ; reset -> 0x0300_0040
    (0x0004, 0xEAFF_FFFE), // b vec_halt ; undef
    (0x0008, 0xEAFF_FFFD), // b vec_halt ; swi
    (0x000C, 0xEAFF_FFFC), // b vec_halt ; pabort
    (0x0010, 0xEAFF_FFFB), // b vec_halt ; dabort
    (0x0014, 0xEAFF_FFFA), // b vec_halt ; addrexc
    (0x0018, 0xEAFF_FFF9), // b vec_halt ; irq
    (0x001C, 0xEAFF_FFF8), // b vec_halt ; fiq
    (0x0020, 0x0300_0040), // reset target
    (0x0040, 0xE59F_12D8), // ldr r1, [pc, #728] ; CLIO
    (0x0044, 0xE59F_82D8), // ldr r8, [pc, #728] ; MADAM
    (0x0048, 0xE59F_92D8), // ldr r9, [pc, #728] ; trace 0x0800
    (0x004C, 0xE3A0_0000), // mov r0, #0 ; 0
    (0x0050, 0xE580_0100), // str r0, [r0, #0x100] ; drop overlay
    (0x0054, 0xE581_0500), // str r0, [r1, #0x500] ; select unit 0
    (0x0058, 0xE59F_4310), // ldr r4, [pc, #784] ; cmd 0x83
    (0x005C, 0xE59F_32C8), // ldr r3, [pc, #712] ; 0x0400
    (0x0060, 0xE3A0_200C), // mov r2, #12 ; 12 bytes
    (0x0064, 0xEB00_009D), // bl send_and_recv ; ReadID
    (0x0068, 0xE5D3_0001), // ldrb r0, [r3, #1] ; mfg hi
    (0x006C, 0xE5D3_2002), // ldrb r2, [r3, #2] ; mfg lo
    (0x0070, 0xE182_0400), // orr r0, r2, r0, lsl #8 ; mfg
    (0x0074, 0xE5D3_2003), // ldrb r2, [r3, #3] ; dev hi
    (0x0078, 0xE182_0400), // orr r0, r2, r0, lsl #8 ; mfg|dev_hi
    (0x007C, 0xE5D3_2004), // ldrb r2, [r3, #4] ; dev lo
    (0x0080, 0xE182_6400), // orr r6, r2, r0, lsl #8 ; 0x0010_0001
    (0x0084, 0xE59F_42E8), // ldr r4, [pc, #744] ; cmd 0x8B
    (0x0088, 0xE59F_32A0), // ldr r3, [pc, #672] ; 0x0410
    (0x008C, 0xE3A0_2008), // mov r2, #8 ; 8 bytes
    (0x0090, 0xEB00_0092), // bl send_and_recv ; ReadDiscData
    (0x0094, 0xE59F_02B0), // ldr r0, [pc, #688] ; 'STG1'
    (0x0098, 0xE589_0000), // str r0, [r9, #0x00] ; trace[0] = STG1
    (0x009C, 0xE589_6004), // str r6, [r9, #0x04] ; trace[1] = mfg/dev
    (0x00A0, 0xE59F_42D0), // ldr r4, [pc, #720] ; cmd 0x10 label
    (0x00A4, 0xEB00_0086), // bl send_only ; send ReadData label
    (0x00A8, 0xE59F_328C), // ldr r3, [pc, #652] ; 0x2000
    (0x00AC, 0xE3A0_7000), // mov r7, #0 ; idx
    (0x00B0, 0xE591_0540), // ldr r0, [r1, #0x540] ; RD_POL
    (0x00B4, 0xE310_0020), // tst r0, #0x20 ; DATA_VALID
    (0x00B8, 0x0AFF_FFFC), // beq pio_wait ; wait data
    (0x00BC, 0xE591_05C0), // ldr r0, [r1, #0x5C0] ; RD_DATA
    (0x00C0, 0xE7C3_0007), // strb r0, [r3, r7] ; store label byte
    (0x00C4, 0xE287_7001), // add r7, r7, #1 ; idx++
    (0x00C8, 0xE357_0B02), // cmp r7, #0x800 ; 2048
    (0x00CC, 0x1AFF_FFF7), // bne pio_wait ; loop PIO
    (0x00D0, 0xE59F_325C), // ldr r3, [pc, #604] ; 0x0420
    (0x00D4, 0xE3A0_2002), // mov r2, #2 ; 2 bytes
    (0x00D8, 0xEB00_0086), // bl recv_only ; drain label status
    (0x00DC, 0xE59F_3258), // ldr r3, [pc, #600] ; 0x2000
    (0x00E0, 0xE593_0000), // ldr r0, [r3, #0] ; word 0
    (0x00E4, 0xE59F_2270), // ldr r2, [pc, #624] ; 0x015A_5A5A
    (0x00E8, 0xE150_0002), // cmp r0, r2 ; match w0
    (0x00EC, 0x1A00_0072), // bne fail_halt ; bad w0
    (0x00F0, 0xE593_0004), // ldr r0, [r3, #4] ; word 1
    (0x00F4, 0xE3C0_00FF), // bic r0, r0, #0xFF ; mask flags
    (0x00F8, 0xE59F_2260), // ldr r2, [pc, #608] ; 0x5A5A_0100
    (0x00FC, 0xE150_0002), // cmp r0, r2 ; match w1
    (0x0100, 0x1A00_006D), // bne fail_halt ; bad w1
    (0x0104, 0xE593_A064), // ldr r10, [r3, #0x64] ; root avatar 0
    (0x0108, 0xE3CA_A4FF), // bic r10, r10, #0xFF000000 ; mask flaw pref
    (0x010C, 0xE59F_023C), // ldr r0, [pc, #572] ; 'STG2'
    (0x0110, 0xE589_0008), // str r0, [r9, #0x08] ; trace[2] = STG2
    (0x0114, 0xE589_A00C), // str r10, [r9, #0x0C] ; trace[3] = root_avatar0
    (0x0118, 0xE3A0_B000), // mov r11, #0 ; dir_rel = 0
    (0x011C, 0xE08A_600B), // add r6, r10, r11 ; vol_block
    (0x0120, 0xE3A0_0202), // mov r0, #0x20000000 ; DEXINT
    (0x0124, 0xE581_0044), // str r0, [r1, #0x44] ; clear DEXINT
    (0x0128, 0xE59F_0210), // ldr r0, [pc, #528] ; 0x3000
    (0x012C, 0xE588_0540), // str r0, [r8, #0x540] ; MADAM addr
    (0x0130, 0xE59F_0210), // ldr r0, [pc, #528] ; 0x07FC
    (0x0134, 0xE588_0544), // str r0, [r8, #0x544] ; MADAM len
    (0x0138, 0xE3A0_0B02), // mov r0, #0x800 ; 2048
    (0x013C, 0xE581_040C), // str r0, [r1, #0x40C] ; XFRCNT
    (0x0140, 0xE3A0_0B02), // mov r0, #0x800 ; DMAON
    (0x0144, 0xEA00_0FAD), // b release_xbus_and_enable_dma
    (0x0148, 0xE3A0_0601), // mov r0, #0x100000 ; DMAREQEN[20]
    (0x014C, 0xE581_0304), // str r0, [r1, #0x304] ; enable DMA
    (0x0150, 0xE3A0_0010), // mov r0, #0x10 ; ReadData
    (0x0154, 0xE581_0580), // str r0, [r1, #0x580] ; b0
    (0x0158, 0xE3A0_0000), // mov r0, #0 ; M
    (0x015C, 0xE581_0580), // str r0, [r1, #0x580] ; b1
    (0x0160, 0xE3A0_0002), // mov r0, #2 ; S
    (0x0164, 0xE581_0580), // str r0, [r1, #0x580] ; b2
    (0x0168, 0xE581_6580), // str r6, [r1, #0x580] ; b3 = F
    (0x016C, 0xE3A0_0000), // mov r0, #0 ; 0
    (0x0170, 0xE581_0580), // str r0, [r1, #0x580] ; b4
    (0x0174, 0xE581_0580), // str r0, [r1, #0x580] ; b5
    (0x0178, 0xE3A0_0001), // mov r0, #1 ; count=1
    (0x017C, 0xE581_0580), // str r0, [r1, #0x580] ; b6
    (0x0180, 0xE591_0040), // ldr r0, [r1, #0x40] ; INT0
    (0x0184, 0xE310_0202), // tst r0, #0x20000000 ; DEXINT
    (0x0188, 0x0AFF_FFFC), // beq dir_wait_dex ; wait dir DMA
    (0x018C, 0xE3A0_0202), // mov r0, #0x20000000 ; DEXINT
    (0x0190, 0xE581_0044), // str r0, [r1, #0x44] ; clear DEXINT
    (0x0194, 0xE59F_3198), // ldr r3, [pc, #408] ; 0x0420
    (0x0198, 0xE3A0_2002), // mov r2, #2 ; 2 bytes
    (0x019C, 0xEB00_0055), // bl recv_only ; drain dir status
    (0x01A0, 0xE59F_3198), // ldr r3, [pc, #408] ; 0x3000
    (0x01A4, 0xE593_4010), // ldr r4, [r3, #0x10] ; first_entry
    (0x01A8, 0xE593_700C), // ldr r7, [r3, #0x0C] ; first_unused
    (0x01AC, 0xE154_0007), // cmp r4, r7 ; end of block?
    (0x01B0, 0xAA00_0010), // bge next_dir_block ; next block
    (0x01B4, 0xE083_2004), // add r2, r3, r4 ; entry ptr
    (0x01B8, 0xE592_0020), // ldr r0, [r2, #0x20] ; name[0..4]
    (0x01BC, 0xE59F_61A0), // ldr r6, [pc, #416] ; 'Laun'
    (0x01C0, 0xE150_0006), // cmp r0, r6 ; match
    (0x01C4, 0x1A00_0006), // bne entry_next ; skip
    (0x01C8, 0xE592_0024), // ldr r0, [r2, #0x24] ; name[4..8]
    (0x01CC, 0xE59F_6194), // ldr r6, [pc, #404] ; 'chMe'
    (0x01D0, 0xE150_0006), // cmp r0, r6 ; match
    (0x01D4, 0x1A00_0002), // bne entry_next ; skip
    (0x01D8, 0xE5D2_0028), // ldrb r0, [r2, #0x28] ; name[8]
    (0x01DC, 0xE350_0000), // cmp r0, #0 ; NUL?
    (0x01E0, 0x0A00_0008), // beq found_launchme ; found!
    (0x01E4, 0xE592_0040), // ldr r0, [r2, #0x40] ; last_avatar_idx
    (0x01E8, 0xE280_0001), // add r0, r0, #1 ; avatar_count
    (0x01EC, 0xE284_4044), // add r4, r4, #0x44 ; +0x44
    (0x01F0, 0xE084_4100), // add r4, r4, r0, lsl #2 ; +4*count
    (0x01F4, 0xEAFF_FFEC), // b entry_loop ; loop
    (0x01F8, 0xE593_B000), // ldr r11, [r3, #0x00] ; next_block
    (0x01FC, 0xE35B_0000), // cmp r11, #0 ; >= 0?
    (0x0200, 0xAAFF_FFC5), // bge dir_loop ; walk chain
    (0x0204, 0xEA00_002C), // b fail_halt ; not found
    (0x0208, 0xE592_A044), // ldr r10, [r2, #0x44] ; LaunchMe avatar
    (0x020C, 0xE3CA_A4FF), // bic r10, r10, #0xFF000000 ; mask flaw pref
    (0x0210, 0xE592_B014), // ldr r11, [r2, #0x14] ; block_count
    (0x0214, 0xE59F_0138), // ldr r0, [pc, #312] ; 'STG3'
    (0x0218, 0xE589_0010), // str r0, [r9, #0x10] ; trace[4] = STG3
    (0x021C, 0xE589_A014), // str r10, [r9, #0x14] ; trace[5] = block
    (0x0220, 0xE589_B018), // str r11, [r9, #0x18] ; trace[6] = count
    (0x0224, 0xE3A0_0202), // mov r0, #0x20000000 ; DEXINT
    (0x0228, 0xE581_0044), // str r0, [r1, #0x44] ; clear DEXINT
    (0x022C, 0xE59F_3110), // ldr r3, [pc, #272] ; 0x0001_0000
    (0x0230, 0xE588_3540), // str r3, [r8, #0x540] ; MADAM addr
    (0x0234, 0xE1A0_458B), // mov r4, r11, lsl #11 ; byte_len
    (0x0238, 0xE244_0004), // sub r0, r4, #4 ; byte_len - 4
    (0x023C, 0xE588_0544), // str r0, [r8, #0x544] ; MADAM len
    (0x0240, 0xE581_440C), // str r4, [r1, #0x40C] ; XFRCNT
    (0x0244, 0xE3A0_0B02), // mov r0, #0x800 ; DMAON
    (0x0248, 0xEA00_0F70), // b release_xbus_and_enable_dma
    (0x024C, 0xE3A0_0601), // mov r0, #0x100000 ; DMAREQEN[20]
    (0x0250, 0xE581_0304), // str r0, [r1, #0x304] ; enable DMA
    (0x0254, 0xE3A0_0010), // mov r0, #0x10 ; ReadData
    (0x0258, 0xE581_0580), // str r0, [r1, #0x580] ; b0
    (0x025C, 0xE3A0_0000), // mov r0, #0 ; M
    (0x0260, 0xE581_0580), // str r0, [r1, #0x580] ; b1
    (0x0264, 0xE3A0_0002), // mov r0, #2 ; S
    (0x0268, 0xE581_0580), // str r0, [r1, #0x580] ; b2
    (0x026C, 0xE581_A580), // str r10, [r1, #0x580] ; b3 = F
    (0x0270, 0xE3A0_0000), // mov r0, #0 ; 0
    (0x0274, 0xE581_0580), // str r0, [r1, #0x580] ; b4
    (0x0278, 0xE581_0580), // str r0, [r1, #0x580] ; b5
    (0x027C, 0xE581_B580), // str r11, [r1, #0x580] ; b6 = count
    (0x0280, 0xE3A0_5001), // mov r5, #1 ; LaunchMe DMA live
    (0x0284, 0xE591_0040), // ldr r0, [r1, #0x40] ; INT0
    (0x0288, 0xE310_0202), // tst r0, #0x20000000 ; DEXINT
    (0x028C, 0x0AFF_FFFC), // beq bin_wait_dex ; wait DMA
    (0x0290, 0xE3A0_0202), // mov r0, #0x20000000 ; DEXINT
    (0x0294, 0xE581_0044), // str r0, [r1, #0x44] ; clear DEXINT
    (0x0298, 0xE59F_3098), // ldr r3, [pc, #152] ; 0x0430
    (0x029C, 0xE3A0_2002), // mov r2, #2 ; 2 bytes
    (0x02A0, 0xEB00_0014), // bl recv_only ; drain status
    (0x02A4, 0xE59F_00AC), // ldr r0, [pc, #172] ; 'STG4'
    (0x02A8, 0xE589_001C), // str r0, [r9, #0x1C] ; trace[7] = STG4
    (0x02AC, 0xE59F_0090), // ldr r0, [pc, #144] ; 0x0001_0000
    (0x02B0, 0xE1A0_1004), // mov r1, r4 ; byte_len
    (0x02B4, 0xE1A0_2009), // mov r2, r9 ; trace base
    (0x02B8, 0xE1A0_F000), // mov pc, r0 ; handoff to LaunchMe
    (0x02BC, 0xE59F_60A8), // ldr r6, [pc, #168] ; 0xDEAD
    (0x02C0, 0xEAFF_FFFE), // b fail_spin ; halt
    (0x02C4, 0xE3A0_7000), // mov r7, #0 ; 0
    (0x02C8, 0xE7D4_0007), // ldrb r0, [r4, r7] ; byte
    (0x02CC, 0xE581_0580), // str r0, [r1, #0x580] ; WR_COM
    (0x02D0, 0xE287_7001), // add r7, r7, #1 ; idx++
    (0x02D4, 0xE357_0007), // cmp r7, #7 ; 7
    (0x02D8, 0x1AFF_FFFA), // bne so_loop ; loop
    (0x02DC, 0xE1A0_F00E), // mov pc, lr ; ret
    (0x02E0, 0xE3A0_7000), // mov r7, #0 ; 0
    (0x02E4, 0xE7D4_0007), // ldrb r0, [r4, r7] ; byte
    (0x02E8, 0xE581_0580), // str r0, [r1, #0x580] ; WR_COM
    (0x02EC, 0xE287_7001), // add r7, r7, #1 ; idx++
    (0x02F0, 0xE357_0007), // cmp r7, #7 ; 7
    (0x02F4, 0x1AFF_FFFA), // bne sr_send ; loop
    (0x02F8, 0xE591_0540), // ldr r0, [r1, #0x540] ; RD_POL
    (0x02FC, 0xE310_0010), // tst r0, #0x10 ; STAT_VALID
    (0x0300, 0x0AFF_FFFC), // beq recv_only ; wait
    (0x0304, 0xE3A0_7000), // mov r7, #0 ; 0
    (0x0308, 0xE591_0580), // ldr r0, [r1, #0x580] ; RD_STAT
    (0x030C, 0xE7C3_0007), // strb r0, [r3, r7] ; store
    (0x0310, 0xE287_7001), // add r7, r7, #1 ; idx++
    (0x0314, 0xE157_0002), // cmp r7, r2 ; count
    (0x0318, 0x1AFF_FFFA), // bne sr_recv ; loop
    (0x031C, 0xE1A0_F00E), // mov pc, lr ; ret
    (0x0320, 0x0340_0000), // CLIO
    (0x0324, 0x0330_0000), // MADAM
    (0x0328, 0x0000_0800), // trace
    (0x032C, 0x0000_0400), // buf ReadID
    (0x0330, 0x0000_0410), // buf TOC
    (0x0334, 0x0000_0420), // buf st1
    (0x0338, 0x0000_0430), // buf st2
    (0x033C, 0x0000_2000), // buf label
    (0x0340, 0x0000_3000), // buf dir
    (0x0344, 0x0001_0000), // load base
    (0x0348, 0x0000_07FC), // 2048 - 4
    (0x034C, 0x5354_4731), // 'STG1'
    (0x0350, 0x5354_4732), // 'STG2'
    (0x0354, 0x5354_4733), // 'STG3'
    (0x0358, 0x5354_4734), // 'STG4'
    (0x035C, 0x015A_5A5A), // label w0
    (0x0360, 0x5A5A_0100), // label w1
    (0x0364, 0x4C61_756E), // 'Laun'
    (0x0368, 0x6368_4D65), // 'chMe'
    (0x036C, 0x0000_DEAD), // fail
    (0x0370, 0x0300_037C), // ptr 83
    (0x0374, 0x0300_0384), // ptr 8B
    (0x0378, 0x0300_038C), // ptr 10
    (0x037C, 0x8300_0000), // 83
    (0x0380, 0x0000_0000), // pad
    (0x0384, 0x8B00_0000), // 8B
    (0x0388, 0x0000_0000), // pad
    (0x038C, 0x1000_0200), // 10 00:02:00
    (0x0390, 0x0000_0100), // cnt 1
    (0x4000, 0xE3A0_C080), // mov r12, #0x80 ; ARMCTL
    (0x4004, 0xE581_C404), // str r12, [r1, #0x404] ; release XBUS
    (0x4008, 0xE581_0400), // str r0, [r1, #0x400] ; SetExpCtl
    (0x400C, 0xEAFF_F04D), // b back to DMA setup
    (0x4010, 0xE3A0_C080), // mov r12, #0x80 ; ARMCTL
    (0x4014, 0xE581_C404), // str r12, [r1, #0x404] ; release XBUS
    (0x4018, 0xE581_0400), // str r0, [r1, #0x400] ; SetExpCtl
    (0x401C, 0xEAFF_F08A), // b back to DMA setup
];

const ROM_MULTI_SECTOR_PIO_TIE: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018), // ldr pc, [pc, #24] ; reset
    (0x0004, 0xEAFF_FFFE), // b vec_halt ; undef
    (0x0008, 0xEAFF_FFFD), // b vec_halt ; swi
    (0x000C, 0xEAFF_FFFC), // b vec_halt ; pabort
    (0x0010, 0xEAFF_FFFB), // b vec_halt ; dabort
    (0x0014, 0xEAFF_FFFA), // b vec_halt ; addrexc
    (0x0018, 0xEAFF_FFF9), // b vec_halt ; irq
    (0x001C, 0xEAFF_FFF8), // b vec_halt ; fiq
    (0x0020, 0x0300_0040), // reset target
    (0x0040, 0xE59F_1088), // ldr r1, [pc, #136] ; CLIO
    (0x0044, 0xE3A0_0000), // mov r0, #0 ; 0
    (0x0048, 0xE580_0100), // str r0, [r0, #0x100] ; drop overlay
    (0x004C, 0xE581_0500), // str r0, [r1, #0x500] ; select unit 0
    (0x0050, 0xE3A0_0010), // mov r0, #0x10 ; op
    (0x0054, 0xE581_0580), // str r0, [r1, #0x580] ; b0
    (0x0058, 0xE3A0_0000), // mov r0, #0 ; M
    (0x005C, 0xE581_0580), // str r0, [r1, #0x580] ; b1
    (0x0060, 0xE3A0_0002), // mov r0, #2 ; S
    (0x0064, 0xE581_0580), // str r0, [r1, #0x580] ; b2
    (0x0068, 0xE3A0_0000), // mov r0, #0 ; F
    (0x006C, 0xE581_0580), // str r0, [r1, #0x580] ; b3
    (0x0070, 0xE581_0580), // str r0, [r1, #0x580] ; b4
    (0x0074, 0xE581_0580), // str r0, [r1, #0x580] ; b5
    (0x0078, 0xE3A0_0002), // mov r0, #2 ; cnt=2
    (0x007C, 0xE581_0580), // str r0, [r1, #0x580] ; b6
    (0x0080, 0xE3A0_7000), // mov r7, #0 ; idx
    (0x0084, 0xE591_0540), // ldr r0, [r1, #0x540] ; RD_POL
    (0x0088, 0xE310_0020), // tst r0, #0x20 ; DATA_VALID
    (0x008C, 0x0AFF_FFFC), // beq s0_wait ; wait s0
    (0x0090, 0xE591_05C0), // ldr r0, [r1, #0x5C0] ; RD_DATA
    (0x0094, 0xE287_7001), // add r7, r7, #1 ; idx++
    (0x0098, 0xE357_0B02), // cmp r7, #0x800 ; 2048
    (0x009C, 0x1AFF_FFF8), // bne s0_wait ; loop s0
    (0x00A0, 0xE3A0_5001), // mov r5, #1 ; s0 drained
    (0x00A4, 0xE1A0_0000), // nop ; pad
    (0x00A8, 0xE1A0_0000), // nop ; pad
    (0x00AC, 0xE1A0_0000), // nop ; pad
    (0x00B0, 0xE1A0_0000), // nop ; pad
    (0x00B4, 0xE591_4540), // ldr r4, [r1, #0x540] ; tied RD_POL
    (0x00B8, 0xE591_35C0), // ldr r3, [r1, #0x5C0] ; tied RD_DATA
    (0x00BC, 0xE3A0_2C06), // mov r2, #0x600 ; 0x0600
    (0x00C0, 0xE582_4000), // str r4, [r2, #0] ; store poll
    (0x00C4, 0xE582_3004), // str r3, [r2, #4] ; store data
    (0x00C8, 0xE3A0_6001), // mov r6, #1 ; done
    (0x00CC, 0xEAFF_FFFE), // b done_loop ; halt
    (0x00D0, 0x0340_0000), // CLIO
];

const ROM_DIPIR_DMA_FENCE_TIE: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018), // ldr pc, [pc, #24] ; reset
    (0x0004, 0xEAFF_FFFE), // b vec_halt ; undef
    (0x0008, 0xEAFF_FFFD), // b vec_halt ; swi
    (0x000C, 0xEAFF_FFFC), // b vec_halt ; pabort
    (0x0010, 0xEAFF_FFFB), // b vec_halt ; dabort
    (0x0014, 0xEAFF_FFFA), // b vec_halt ; addrexc
    (0x0018, 0xEAFF_FFF9), // b vec_halt ; irq
    (0x001C, 0xEAFF_FFF8), // b vec_halt ; fiq
    (0x0020, 0x0300_0040), // reset target
    (0x0040, 0xE59F_1084), // ldr r1, [pc, #132] ; CLIO
    (0x0044, 0xE59F_8084), // ldr r8, [pc, #132] ; MADAM
    (0x0048, 0xE3A0_0000), // mov r0, #0 ; 0
    (0x004C, 0xE580_0100), // str r0, [r0, #0x100] ; drop overlay
    (0x0050, 0xE581_0500), // str r0, [r1, #0x500] ; select unit 0
    (0x0054, 0xE59F_0078), // ldr r0, [pc, #120] ; 0x1000
    (0x0058, 0xE588_0540), // str r0, [r8, #0x540] ; MADAM addr
    (0x005C, 0xE59F_0074), // ldr r0, [pc, #116] ; 0x07FC
    (0x0060, 0xE588_0544), // str r0, [r8, #0x544] ; MADAM len
    (0x0064, 0xE3A0_0B02), // mov r0, #0x800 ; 2048
    (0x0068, 0xE581_040C), // str r0, [r1, #0x40C] ; XFRCNT
    (0x006C, 0xEA00_0FE3), // b release_xbus_and_enable_dma
    (0x0070, 0xE3A0_0601), // mov r0, #0x100000 ; DMAREQEN[20]
    (0x0074, 0xE581_0304), // str r0, [r1, #0x304] ; enable DMA
    (0x0078, 0xE3A0_0010), // mov r0, #0x10 ; op
    (0x007C, 0xE581_0580), // str r0, [r1, #0x580] ; b0
    (0x0080, 0xE3A0_0000), // mov r0, #0 ; M
    (0x0084, 0xE581_0580), // str r0, [r1, #0x580] ; b1
    (0x0088, 0xE3A0_0002), // mov r0, #2 ; S
    (0x008C, 0xE581_0580), // str r0, [r1, #0x580] ; b2
    (0x0090, 0xE3A0_0000), // mov r0, #0 ; F
    (0x0094, 0xE581_0580), // str r0, [r1, #0x580] ; b3
    (0x0098, 0xE581_0580), // str r0, [r1, #0x580] ; b4
    (0x009C, 0xE581_0580), // str r0, [r1, #0x580] ; b5
    (0x00A0, 0xE3A0_0001), // mov r0, #1 ; cnt=1
    (0x00A4, 0xE581_0580), // str r0, [r1, #0x580] ; b6
    (0x00A8, 0xE3A0_5001), // mov r5, #1 ; armed
    (0x00AC, 0xE3A0_0080), // mov r0, #0x80 ; MDAFF clear
    (0x00B0, 0xE1A0_0000), // nop ; pad
    (0x00B4, 0xE1A0_0000), // nop ; pad
    (0x00B8, 0xE1A0_0000), // nop ; pad
    (0x00BC, 0xE1A0_0000), // nop ; pad
    (0x00C0, 0xE581_0540), // str r0, [r1, #0x540] ; tied WR_POL -> DIPIR
    (0x00C4, 0xE3A0_6001), // mov r6, #1 ; done
    (0x00C8, 0xEAFF_FFFE), // b done_loop ; halt
    (0x00CC, 0x0340_0000), // CLIO
    (0x00D0, 0x0330_0000), // MADAM
    (0x00D4, 0x0000_1000), // dst
    (0x00D8, 0x0000_07FC), // 2048 - 4
    (0x4000, 0xE3A0_C080), // mov r12, #0x80 ; ARMCTL
    (0x4004, 0xE581_C404), // str r12, [r1, #0x404] ; release XBUS
    (0x4008, 0xE581_0400), // str r0, [r1, #0x400] ; SetExpCtl
    (0x400C, 0xEAFF_F017), // b back to DMA setup
];

const ROM_DIPIR_ABORT_AND_SOFTRES_RECOVERY: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018), // ldr pc, [pc, #24] ; reset
    (0x0004, 0xEAFF_FFFE), // b vec_halt ; undef
    (0x0008, 0xEAFF_FFFD), // b vec_halt ; swi
    (0x000C, 0xEAFF_FFFC), // b vec_halt ; pabort
    (0x0010, 0xE59F_F018), // ldr pc, [pc, #24] ; dabort
    (0x0014, 0xEAFF_FFFA), // b vec_halt ; addrexc
    (0x0018, 0xEAFF_FFF9), // b vec_halt ; irq
    (0x001C, 0xEAFF_FFF8), // b vec_halt ; fiq
    (0x0020, 0x0300_0040), // reset target
    (0x0030, 0x0300_0120), // dabort target
    (0x0040, 0xE59F_10EC), // ldr r1, [pc, #236] ; CLIO
    (0x0044, 0xE59F_80EC), // ldr r8, [pc, #236] ; MADAM
    (0x0048, 0xE3A0_3000), // mov r3, #0 ; 0
    (0x004C, 0xE59F_20EC), // ldr r2, [pc, #236] ; ldr pc, [pc, #24]
    (0x0050, 0xE583_2010), // str r2, [r3, #0x10] ; DRAM dabort vec + drop overlay
    (0x0054, 0xE59F_20E8), // ldr r2, [pc, #232] ; dabort_handler
    (0x0058, 0xE583_2030), // str r2, [r3, #0x30] ; DRAM dabort target
    (0x005C, 0xE3A0_A000), // mov r10, #0 ; abort count
    (0x0060, 0xE3A0_B000), // mov r11, #0 ; abort cause mask
    (0x0064, 0xE591_0028), // ldr r0, [r1, #0x28] ; CSTATBITS
    (0x0068, 0xE310_0040), // tst r0, #0x40 ; DIPIRES?
    (0x006C, 0x1A00_0012), // bne warm_dipir_path ; warm DIPIR reset
    (0x0070, 0xE3A0_0000), // mov r0, #0 ; unit 0
    (0x0074, 0xE581_0500), // str r0, [r1, #0x500] ; select unit 0
    (0x0078, 0xE3A0_0006), // mov r0, #0x06 ; eject -> sets MDAFF
    (0x007C, 0xEB00_0019), // bl send_simple_cmd ; 0x06
    (0x0080, 0xE3A0_0007), // mov r0, #0x07 ; WR_COM while MDAFF set
    (0x0084, 0xE581_0580), // str r0, [r1, #0x580] ; fault #1: record_dipir + CLIOT
    (0x0088, 0xE59F_30AC), // ldr r3, [pc, #172] ; 0x0700
    (0x008C, 0xE591_0410), // ldr r0, [r1, #0x410] ; DIPIR1
    (0x0090, 0xE583_0000), // str r0, [r3, #0x00] ; out[0] = active DIPIR1
    (0x0094, 0xE591_0060), // ldr r0, [r1, #0x60] ; INT1
    (0x0098, 0xE583_0004), // str r0, [r3, #0x04] ; out[1] = INT1
    (0x009C, 0xE591_0580), // ldr r0, [r1, #0x580] ; fault #2: RD_STAT blocked
    (0x00A0, 0xE583_A008), // str r10, [r3, #0x08] ; out[2] = abort count (2)
    (0x00A4, 0xE583_B018), // str r11, [r3, #0x18] ; out[6] = abort cause (CLIOT)
    (0x00A8, 0xE3A0_0080), // mov r0, #0x80 ; MDAFF clear
    (0x00AC, 0xE581_0540), // str r0, [r1, #0x540] ; WR_POL(0x80)
    (0x00B0, 0xE3A0_0030), // mov r0, #0x30 ; SOFTRES | CLRDIP
    (0x00B4, 0xE581_0028), // str r0, [r1, #0x28] ; DIPIR reset
    (0x00B8, 0xEAFF_FFFE), // b wait_reset ; wait reset
    (0x00BC, 0xE59F_3078), // ldr r3, [pc, #120] ; 0x0700
    (0x00C0, 0xE583_000C), // str r0, [r3, #0x0C] ; out[3] = warm CSTATBITS
    (0x00C4, 0xE591_0410), // ldr r0, [r1, #0x410] ; warm DIPIR1 (OLDDPR)
    (0x00C8, 0xE583_0010), // str r0, [r3, #0x10] ; out[4] = warm DIPIR1
    (0x00CC, 0xE3A0_0000), // mov r0, #0 ; unit 0
    (0x00D0, 0xE581_0500), // str r0, [r1, #0x500] ; select unit 0
    (0x00D4, 0xE3A0_0083), // mov r0, #0x83 ; ReadID allowed after DIPIR reset
    (0x00D8, 0xEB00_0002), // bl send_simple_cmd ; 0x83
    (0x00DC, 0xE583_A014), // str r10, [r3, #0x14] ; out[5] = warm aborts (0)
    (0x00E0, 0xE3A0_60D1), // mov r6, #0xD1 ; done
    (0x00E4, 0xEAFF_FFFE), // b rec_halt ; halt
    (0x00E8, 0xE581_0580), // str r0, [r1, #0x580] ; b0
    (0x00EC, 0xE3A0_0000), // mov r0, #0 ; 0
    (0x00F0, 0xE581_0580), // str r0, [r1, #0x580] ; b1
    (0x00F4, 0xE581_0580), // str r0, [r1, #0x580] ; b2
    (0x00F8, 0xE581_0580), // str r0, [r1, #0x580] ; b3
    (0x00FC, 0xE581_0580), // str r0, [r1, #0x580] ; b4
    (0x0100, 0xE581_0580), // str r0, [r1, #0x580] ; b5
    (0x0104, 0xE581_0580), // str r0, [r1, #0x580] ; b6
    (0x0108, 0xE591_0540), // ldr r0, [r1, #0x540] ; RD_POL
    (0x010C, 0xE310_0010), // tst r0, #0x10 ; STAT_VALID
    (0x0110, 0x0AFF_FFFC), // beq ssc_wait ; wait
    (0x0114, 0xE591_4580), // ldr r4, [r1, #0x580] ; reply[0]
    (0x0118, 0xE591_5580), // ldr r5, [r1, #0x580] ; reply[1]
    (0x011C, 0xE1A0_F00E), // mov pc, lr ; ret
    (0x0120, 0xE28A_A001), // add r10, r10, #1 ; count abort
    (0x0124, 0xE598_C020), // ldr r12, [r8, #0x20] ; read MADAM ABORT
    (0x0128, 0xE18B_B00C), // orr r11, r11, r12 ; accumulate abort bits
    (0x012C, 0xE588_C020), // str r12, [r8, #0x20] ; clear MADAM ABORT
    (0x0130, 0xE25E_F004), // subs pc, lr, #4 ; return past faulting insn
    (0x0134, 0x0340_0000), // CLIO
    (0x0138, 0x0330_0000), // MADAM
    (0x013C, 0x0000_0700), // out
    (0x0140, 0xE59F_F018), // ldr pc, [pc, #24]
    (0x0144, 0x0300_0120), // dabort addr
];

const ROM_DMA_COMPLETION_VS_CPU_READ_TIE: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018), // ldr pc, [pc, #24] ; reset
    (0x0004, 0xEAFF_FFFE), // b vec_halt ; undef
    (0x0008, 0xEAFF_FFFD), // b vec_halt ; swi
    (0x000C, 0xEAFF_FFFC), // b vec_halt ; pabort
    (0x0010, 0xEAFF_FFFB), // b vec_halt ; dabort
    (0x0014, 0xEAFF_FFFA), // b vec_halt ; addrexc
    (0x0018, 0xEAFF_FFF9), // b vec_halt ; irq
    (0x001C, 0xEAFF_FFF8), // b vec_halt ; fiq
    (0x0020, 0x0300_0040), // reset target
    (0x0040, 0xE59F_1090), // ldr r1, [pc, #144] ; CLIO
    (0x0044, 0xE59F_8090), // ldr r8, [pc, #144] ; MADAM
    (0x0048, 0xE3A0_0000), // mov r0, #0 ; 0
    (0x004C, 0xE580_0100), // str r0, [r0, #0x100] ; drop overlay
    (0x0050, 0xE581_0500), // str r0, [r1, #0x500] ; select unit 0
    (0x0054, 0xE59F_2084), // ldr r2, [pc, #132] ; 0x1000
    (0x0058, 0xE588_2540), // str r2, [r8, #0x540] ; MADAM addr
    (0x005C, 0xE588_0544), // str r0, [r8, #0x544] ; MADAM len = 0 (4 B final beat)
    (0x0060, 0xE3A0_0004), // mov r0, #4 ; 4
    (0x0064, 0xE581_040C), // str r0, [r1, #0x40C] ; XFRCNT = 4
    (0x0068, 0xE3A0_0B02), // mov r0, #0x800 ; DMAON
    (0x006C, 0xEA00_0FE3), // b release_xbus_and_enable_dma
    (0x0070, 0xE3A0_0601), // mov r0, #0x100000 ; DMAREQEN[20]
    (0x0074, 0xE581_0304), // str r0, [r1, #0x304] ; enable DMA
    (0x0078, 0xE3A0_0010), // mov r0, #0x10 ; op
    (0x007C, 0xE581_0580), // str r0, [r1, #0x580] ; b0
    (0x0080, 0xE3A0_0000), // mov r0, #0 ; M
    (0x0084, 0xE581_0580), // str r0, [r1, #0x580] ; b1
    (0x0088, 0xE3A0_0002), // mov r0, #2 ; S
    (0x008C, 0xE581_0580), // str r0, [r1, #0x580] ; b2
    (0x0090, 0xE3A0_0000), // mov r0, #0 ; F
    (0x0094, 0xE581_0580), // str r0, [r1, #0x580] ; b3
    (0x0098, 0xE581_0580), // str r0, [r1, #0x580] ; b4
    (0x009C, 0xE581_0580), // str r0, [r1, #0x580] ; b5
    (0x00A0, 0xE3A0_0001), // mov r0, #1 ; cnt=1
    (0x00A4, 0xE581_0580), // str r0, [r1, #0x580] ; b6
    (0x00A8, 0xE3A0_5001), // mov r5, #1 ; armed
    (0x00AC, 0xE1A0_0000), // nop ; pad
    (0x00B0, 0xE1A0_0000), // nop ; pad
    (0x00B4, 0xE1A0_0000), // nop ; pad
    (0x00B8, 0xE1A0_0000), // nop ; pad
    (0x00BC, 0xE592_4000), // ldr r4, [r2, #0] ; tied CPU read [0x1000]
    (0x00C0, 0xE591_3040), // ldr r3, [r1, #0x40] ; read CLIO INT0
    (0x00C4, 0xE3A0_0C07), // mov r0, #0x700 ; 0x0700
    (0x00C8, 0xE580_4000), // str r4, [r0, #0] ; store sampled word
    (0x00CC, 0xE580_3004), // str r3, [r0, #4] ; store sampled INT0
    (0x00D0, 0xE3A0_6001), // mov r6, #1 ; done
    (0x00D4, 0xEAFF_FFFE), // b done_loop ; halt
    (0x00D8, 0x0340_0000), // CLIO
    (0x00DC, 0x0330_0000), // MADAM
    (0x00E0, 0x0000_1000), // dst
    (0x4000, 0xE3A0_C080), // mov r12, #0x80 ; ARMCTL
    (0x4004, 0xE581_C404), // str r12, [r1, #0x404] ; release XBUS
    (0x4008, 0xE581_0400), // str r0, [r1, #0x400] ; SetExpCtl
    (0x400C, 0xEAFF_F017), // b back to DMA setup
];

const ROM_CHAINED_XBUS_DMA: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018), // ldr pc, [pc, #24] ; reset
    (0x0004, 0xEAFF_FFFE), // b vec_halt ; undef
    (0x0008, 0xEAFF_FFFD), // b vec_halt ; swi
    (0x000C, 0xEAFF_FFFC), // b vec_halt ; pabort
    (0x0010, 0xEAFF_FFFB), // b vec_halt ; dabort
    (0x0014, 0xEAFF_FFFA), // b vec_halt ; addrexc
    (0x0018, 0xEAFF_FFF9), // b vec_halt ; irq
    (0x001C, 0xEAFF_FFF8), // b vec_halt ; fiq
    (0x0020, 0x0300_0040), // reset target
    (0x0040, 0xE59F_10C0), // ldr r1, [pc, #192] ; CLIO
    (0x0044, 0xE59F_80C0), // ldr r8, [pc, #192] ; MADAM
    (0x0048, 0xE3A0_0000), // mov r0, #0 ; 0
    (0x004C, 0xE580_0100), // str r0, [r0, #0x100] ; drop overlay
    (0x0050, 0xE581_0500), // str r0, [r1, #0x500] ; select unit 0
    (0x0054, 0xE59F_00B4), // ldr r0, [pc, #180] ; 0x1000
    (0x0058, 0xE588_0540), // str r0, [r8, #0x540] ; CUR_ADDR = 0x1000
    (0x005C, 0xE59F_00B4), // ldr r0, [pc, #180] ; 0x07FC
    (0x0060, 0xE588_0544), // str r0, [r8, #0x544] ; CUR_LEN = 2048 - 4
    (0x0064, 0xE59F_00A8), // ldr r0, [pc, #168] ; 0x3000
    (0x0068, 0xE588_0548), // str r0, [r8, #0x548] ; NEXT_ADDR = 0x3000
    (0x006C, 0xE59F_00A4), // ldr r0, [pc, #164] ; 0x07FC
    (0x0070, 0xE588_054C), // str r0, [r8, #0x54C] ; NEXT_LEN = 2048 - 4
    (0x0074, 0xE3A0_0A01), // mov r0, #0x1000 ; 4096
    (0x0078, 0xE581_040C), // str r0, [r1, #0x40C] ; XFRCNT = 4096
    (0x007C, 0xE3A0_0B02), // mov r0, #0x800 ; DMAON
    (0x0080, 0xEA00_0FDE), // b release_xbus_and_enable_dma
    (0x0084, 0xE3A0_0601), // mov r0, #0x100000 ; DMAREQEN[20]
    (0x0088, 0xE581_0304), // str r0, [r1, #0x304] ; enable DMA
    (0x008C, 0xE3A0_0010), // mov r0, #0x10 ; op
    (0x0090, 0xE581_0580), // str r0, [r1, #0x580] ; b0
    (0x0094, 0xE3A0_0000), // mov r0, #0 ; M
    (0x0098, 0xE581_0580), // str r0, [r1, #0x580] ; b1
    (0x009C, 0xE3A0_0002), // mov r0, #2 ; S
    (0x00A0, 0xE581_0580), // str r0, [r1, #0x580] ; b2
    (0x00A4, 0xE3A0_0000), // mov r0, #0 ; F
    (0x00A8, 0xE581_0580), // str r0, [r1, #0x580] ; b3
    (0x00AC, 0xE581_0580), // str r0, [r1, #0x580] ; b4
    (0x00B0, 0xE581_0580), // str r0, [r1, #0x580] ; b5
    (0x00B4, 0xE3A0_0002), // mov r0, #2 ; cnt=2
    (0x00B8, 0xE581_0580), // str r0, [r1, #0x580] ; b6
    (0x00BC, 0xE591_0040), // ldr r0, [r1, #0x40] ; INT0
    (0x00C0, 0xE310_0202), // tst r0, #0x20000000 ; DEXINT
    (0x00C4, 0x0AFF_FFFC), // beq w1 ; wait EOL #1
    (0x00C8, 0xE3A0_0202), // mov r0, #0x20000000 ; DEXINT
    (0x00CC, 0xE581_0044), // str r0, [r1, #0x44] ; clear
    (0x00D0, 0xE3A0_5001), // mov r5, #1 ; saw EOL #1
    (0x00D4, 0xE591_0040), // ldr r0, [r1, #0x40] ; INT0
    (0x00D8, 0xE310_0202), // tst r0, #0x20000000 ; DEXINT
    (0x00DC, 0x0AFF_FFFC), // beq w2 ; wait EOD #2
    (0x00E0, 0xE3A0_0202), // mov r0, #0x20000000 ; DEXINT
    (0x00E4, 0xE581_0044), // str r0, [r1, #0x44] ; clear
    (0x00E8, 0xE3A0_5002), // mov r5, #2 ; saw EOD #2
    (0x00EC, 0xE591_0540), // ldr r0, [r1, #0x540] ; RD_POL
    (0x00F0, 0xE310_0010), // tst r0, #0x10 ; STAT_VALID
    (0x00F4, 0x0AFF_FFFC), // beq ws ; wait stat
    (0x00F8, 0xE591_3580), // ldr r3, [r1, #0x580] ; tag
    (0x00FC, 0xE591_4580), // ldr r4, [r1, #0x580] ; status
    (0x0100, 0xE3A0_60CC), // mov r6, #0xCC ; done
    (0x0104, 0xEAFF_FFFE), // b done_loop ; halt
    (0x0108, 0x0340_0000), // CLIO
    (0x010C, 0x0330_0000), // MADAM
    (0x0110, 0x0000_1000), // dst1
    (0x0114, 0x0000_3000), // dst2
    (0x0118, 0x0000_07FC), // 2048 - 4
    (0x4000, 0xE3A0_C080), // mov r12, #0x80 ; ARMCTL
    (0x4004, 0xE581_C404), // str r12, [r1, #0x404] ; release XBUS
    (0x4008, 0xE581_0400), // str r0, [r1, #0x400] ; SetExpCtl
    (0x400C, 0xEAFF_F01C), // b back to DMA setup
];

struct OperaEntrySpec<'a> {
    flags: u32,
    id: u32,
    file_type: [u8; 4],
    byte_length: u32,
    block_count: u32,
    name: &'a [u8],
    avatars: &'a [u32],
}

fn write_be32(buf: &mut [u8], offset: usize, value: u32) {
    buf[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
}

fn read_dram_be32(sys: &System<Tdo>, addr: usize) -> u32 {
    let dram = sys.tdo_dram();
    u32::from_be_bytes([dram[addr], dram[addr + 1], dram[addr + 2], dram[addr + 3]])
}

fn write_opera_dir_header(block: &mut [u8; 2048], next: i32, prev: i32, first_unused: u32) {
    block[0x00..0x04].copy_from_slice(&next.to_be_bytes());
    block[0x04..0x08].copy_from_slice(&prev.to_be_bytes());
    write_be32(block, 0x08, 0);
    write_be32(block, 0x0C, first_unused);
    write_be32(block, 0x10, 0x14);
}

fn write_opera_entry(block: &mut [u8; 2048], offset: usize, spec: &OperaEntrySpec<'_>) -> usize {
    write_be32(block, offset, spec.flags);
    write_be32(block, offset + 0x04, spec.id);
    block[offset + 0x08..offset + 0x0C].copy_from_slice(&spec.file_type);
    write_be32(block, offset + 0x0C, 2048);
    write_be32(block, offset + 0x10, spec.byte_length);
    write_be32(block, offset + 0x14, spec.block_count);
    write_be32(block, offset + 0x18, 1);
    write_be32(block, offset + 0x1C, 0);
    let len = spec.name.len().min(32);
    block[offset + 0x20..offset + 0x20 + len].copy_from_slice(&spec.name[..len]);
    let last_idx = u32::try_from(spec.avatars.len().saturating_sub(1)).unwrap();
    write_be32(block, offset + 0x40, last_idx);
    for (idx, &avatar) in spec.avatars.iter().enumerate() {
        write_be32(block, offset + 0x44 + idx * 4, avatar);
    }
    0x44 + spec.avatars.len() * 4
}

fn wrap_mode1_payload(lba: u32, payload: &[u8; 2048]) -> CdSector {
    let mut raw = [0u8; 2352];
    raw[0..12].copy_from_slice(&[
        0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00,
    ]);
    let (m, s, f) = frame_to_msf(lba + PREGAP_FRAMES);
    raw[12] = ((m / 10) << 4) | (m % 10);
    raw[13] = ((s / 10) << 4) | (s % 10);
    raw[14] = ((f / 10) << 4) | (f % 10);
    raw[15] = 0x01;
    raw[16..2064].copy_from_slice(payload);
    CdSector {
        raw,
        subcode: [0; 96],
    }
}

fn build_synthetic_launchme_image() -> (Vec<u8>, u32) {
    let mut img = vec![0u8; 6144];
    for &(offset, word) in GUEST_LAUNCHME_CODE {
        write_be32(&mut img, offset as usize, word);
    }
    let mut offset = 0x004Cusize;
    while offset < 6140 {
        let off_u32 = u32::try_from(offset).unwrap();
        let word = off_u32.wrapping_mul(0x0101_0003) ^ 0x5A3C_A5C3;
        write_be32(&mut img, offset, word);
        offset += 4;
    }
    write_be32(&mut img, 6140, 0x3D0B_0077);

    let mut checksum = 0u32;
    for chunk in img.chunks_exact(4) {
        let word = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        checksum = checksum.wrapping_add(word).rotate_left(1) ^ word;
    }
    (img, checksum)
}

fn write_synthetic_opera_label(label: &mut [u8; 2048], vol_blocks: u32) {
    // Volume block 0: Opera v1 volume label (`0x00..0x84`) + synthetic romtags (`0x84..0x104`).
    label[0x00] = 0x01;
    label[0x01..0x06].copy_from_slice(&[0x5A; 5]);
    label[0x06] = 0x01;
    label[0x07] = 0x01;
    label[0x08..0x1D].copy_from_slice(b"Synthetic OperaFS CD2");
    label[0x28..0x30].copy_from_slice(b"CD2_BOOT");
    write_be32(label, 0x48, 0x3D0C_D201);
    write_be32(label, 0x4C, 2048);
    write_be32(label, 0x50, vol_blocks);
    write_be32(label, 0x54, 1);
    write_be32(label, 0x58, 2);
    write_be32(label, 0x5C, 2048);
    write_be32(label, 0x60, 1);
    write_be32(label, 0x64, 0x0100_0002); // Root avatar 0 at LBA 2 with flaw pref 0x01.
    write_be32(label, 0x68, 0x0000_0004); // Root avatar 1 at LBA 4.
    // Synthetic ROM tags describing `os` (LBA 10, 4096 B) and `BannerScreen` (LBA 12, 2048 B).
    write_be32(label, 0x84, 0x000F_0001);
    write_be32(label, 0x88, 10);
    write_be32(label, 0x8C, 4096);
    write_be32(label, 0x94, 0x000F_0002);
    write_be32(label, 0x98, 12);
    write_be32(label, 0x9C, 2048);
}

fn write_synthetic_opera_dirs(blocks: &mut [[u8; 2048]]) {
    // Root directory chain block 0 (LBA 2): `os` + `BannerScreen`.
    let mut dir0_off = 0x14usize;
    dir0_off += write_opera_entry(
        &mut blocks[2],
        dir0_off,
        &OperaEntrySpec {
            flags: 0x0000_0002,
            id: 2,
            file_type: *b"OS  ",
            byte_length: 4096,
            block_count: 2,
            name: b"os",
            avatars: &[10],
        },
    );
    dir0_off += write_opera_entry(
        &mut blocks[2],
        dir0_off,
        &OperaEntrySpec {
            flags: 0x4000_0002,
            id: 3,
            file_type: *b"BANR",
            byte_length: 2048,
            block_count: 1,
            name: b"BannerScreen",
            avatars: &[12],
        },
    );
    write_opera_dir_header(&mut blocks[2], 1, -1, u32::try_from(dir0_off).unwrap());

    // Root directory chain block 1 (LBA 3): `System` subdirectory + `LaunchMe` boot binary.
    let mut dir1_off = 0x14usize;
    dir1_off += write_opera_entry(
        &mut blocks[3],
        dir1_off,
        &OperaEntrySpec {
            flags: 0x0000_0003,
            id: 4,
            file_type: *b"*dir",
            byte_length: 2048,
            block_count: 1,
            name: b"System",
            avatars: &[6],
        },
    );
    dir1_off += write_opera_entry(
        &mut blocks[3],
        dir1_off,
        &OperaEntrySpec {
            flags: 0xC000_0002,
            id: 5,
            file_type: *b"BOOT",
            byte_length: 6144,
            block_count: 3,
            name: b"LaunchMe",
            avatars: &[0x0200_000E],
        },
    );
    write_opera_dir_header(&mut blocks[3], -1, 0, u32::try_from(dir1_off).unwrap());

    // Replicate root avatar 1 at LBAs 4..=5 and `/System` subdirectory at LBA 6.
    blocks[4] = blocks[2];
    blocks[5] = blocks[3];
    let sub_end = 0x14
        + write_opera_entry(
            &mut blocks[6],
            0x14,
            &OperaEntrySpec {
                flags: 0xC000_0002,
                id: 6,
                file_type: *b"RTAG",
                byte_length: 2048,
                block_count: 1,
                name: b"romtags",
                avatars: &[8],
            },
        );
    write_opera_dir_header(&mut blocks[6], -1, -1, u32::try_from(sub_end).unwrap());
}

fn make_synthetic_operafs_disc() -> (TdoDisc, Vec<u8>, u32) {
    const VOL_BLOCKS: u32 = 32;
    let mut blocks = vec![[0u8; 2048]; VOL_BLOCKS as usize];

    write_synthetic_opera_label(&mut blocks[0], VOL_BLOCKS);
    write_synthetic_opera_dirs(&mut blocks);
    blocks[8][0..8].copy_from_slice(b"ROMTAGS1");
    blocks[10][0..8].copy_from_slice(b"SYNTH_OS");
    blocks[12][0..8].copy_from_slice(b"BANNER01");

    let (launchme_img, expected_checksum) = build_synthetic_launchme_image();
    blocks[14].copy_from_slice(&launchme_img[0..2048]);
    blocks[15].copy_from_slice(&launchme_img[2048..4096]);
    blocks[16].copy_from_slice(&launchme_img[4096..6144]);

    let lead_out = PREGAP_FRAMES + VOL_BLOCKS;
    let tracks = vec![CdTrack {
        start: 0,
        index_one: PREGAP_FRAMES,
        data: true,
    }]
    .into_boxed_slice();
    let mut sectors = Vec::with_capacity(lead_out as usize);
    for _ in 0..PREGAP_FRAMES {
        sectors.push(CdSector {
            raw: [0; 2352],
            subcode: [0; 96],
        });
    }
    for (lba, payload) in blocks.iter().enumerate() {
        sectors.push(wrap_mode1_payload(u32::try_from(lba).unwrap(), payload));
    }
    let media = CdMedia::try_new(tracks, lead_out)
        .unwrap()
        .with_sectors(sectors.into_boxed_slice())
        .unwrap();
    (
        TdoDisc::from_media(media).unwrap(),
        launchme_img,
        expected_checksum,
    )
}

fn boot_trace_digest(sys: &System<Tdo>) -> u64 {
    let mut buf = Vec::with_capacity(128);
    buf.extend_from_slice(&sys.tdo_dram()[0x0800..0x082C]);
    for reg in sys.tdo_registers().r {
        buf.extend_from_slice(&reg.to_be_bytes());
    }
    let trace_h = xxh64(0x3D0C_D201, &buf);
    let pos_h = xxh64(trace_h, &positional_bytes(sys));
    xxh64(pos_h, &file_bytes(sys))
}

#[test]
fn operafs_boot_handoff_and_mid_disc_load_savestate_round_trips() {
    let (disc, launchme_img, expected_checksum) = make_synthetic_operafs_disc();
    let tb = TdoTimebase::new(TdoStandard::Ntsc);
    let end = tb.ticks_per_second() / 10; // 100 ms budget (~45 ms actual boot).

    // 1. Uninterrupted Opera FS traversal, multi-sector XBUS DMA load, and guest handoff.
    let mut straight = boot_with_disc(ROM_OPERA_FS_BOOT_AND_HANDOFF, disc.clone());
    run_to(&mut straight, end);

    assert_eq!(straight.tdo_registers().r[6], 0x0000_C0DE);
    assert_eq!(read_dram_be32(&straight, 0x0800), 0x5354_4731); // STG1
    assert_eq!(read_dram_be32(&straight, 0x0804), 0x0010_0001); // MEI ID
    assert_eq!(read_dram_be32(&straight, 0x0808), 0x5354_4732); // STG2
    assert_eq!(read_dram_be32(&straight, 0x080C), 2); // root avatar 0
    assert_eq!(read_dram_be32(&straight, 0x0810), 0x5354_4733); // STG3
    assert_eq!(read_dram_be32(&straight, 0x0814), 14); // LaunchMe block
    assert_eq!(read_dram_be32(&straight, 0x0818), 3); // LaunchMe sectors
    assert_eq!(read_dram_be32(&straight, 0x081C), 0x5354_4734); // STG4
    assert_eq!(read_dram_be32(&straight, 0x0820), 0x504F_5254); // PORT
    assert_eq!(read_dram_be32(&straight, 0x0824), expected_checksum);
    assert_eq!(read_dram_be32(&straight, 0x0828), 0x3D0B_0077);
    assert_eq!(&straight.tdo_dram()[0x0430..0x0432], &[0x10, 0xE3]);
    assert_eq!(
        &straight.tdo_dram()[0x0001_0000..0x0001_1800],
        launchme_img.as_slice()
    );
    let straight_digest = boot_trace_digest(&straight);

    // 2. Cut mid-disc-load while `LaunchMe` 3-sector DMA is actively streaming into DRAM.
    let mut live = boot_with_disc(ROM_OPERA_FS_BOOT_AND_HANDOFF, disc.clone());
    let step = u64::from(tb.line());
    let mut mid = 0u64;
    for _ in 0..1000 {
        mid += step;
        run_to(&mut live, mid);
        let d = live.tdo_drive();
        if live.tdo_registers().r[5] == 1
            && live.tdo_xbus().state().dma_active
            && d.peek_data_len() > 0
            && d.peek_data_len() < 2048
            && d.state().read_remaining > 0
        {
            break;
        }
    }
    assert!(
        live.tdo_registers().r[5] == 1
            && live.tdo_xbus().state().dma_active
            && live.tdo_drive().peek_data_len() > 0
            && live.tdo_drive().state().read_remaining > 0,
        "expected mid-disc-load cut during LaunchMe multi-sector DMA"
    );

    // 2a. Slot save/restore mid-disc-load.
    let mut slot = live.slot();
    live.save(&mut slot).unwrap();
    run_to(&mut live, mid + 300_000);
    live.load(&mut slot).unwrap();
    let pos_wire = positional_bytes(&live);
    let file_wire = file_bytes(&live);
    run_to(&mut live, end);
    assert_eq!(boot_trace_digest(&live), straight_digest);

    // 2b. Positional restore mid-disc-load into a fresh machine.
    let mut from_pos = boot_with_disc(ROM_OPERA_FS_BOOT_AND_HANDOFF, disc.clone());
    let mut scratch = from_pos.state_scratch();
    from_pos
        .tdo_load_positional(&pos_wire, &mut scratch)
        .unwrap();
    run_to(&mut from_pos, end);
    assert_eq!(boot_trace_digest(&from_pos), straight_digest);

    // 2c. File restore mid-disc-load into a fresh machine.
    let mut from_file = boot_with_disc(ROM_OPERA_FS_BOOT_AND_HANDOFF, disc);
    let mut tools = from_file.tdo_file_tools().unwrap();
    from_file.tdo_load_file(&file_wire, &mut tools).unwrap();
    run_to(&mut from_file, end);
    assert_eq!(boot_trace_digest(&from_file), straight_digest);
}

#[test]
fn mei_commands_mode_pages_lock_and_subcode() {
    let tb = TdoTimebase::new(TdoStandard::Ntsc);
    let bus_period = u64::from(tb.dspp());
    let timing = DriveTiming {
        now: 10_000,
        bus_period,
        timebase: tb,
    };
    let mut buf = MemBlock::new(
        MemId {
            path: [5, 1, 0, 0],
            key: DRIVE_BUF_KEY,
        },
        MemClass::Volatile,
        DRIVE_BUF_LEN,
    );
    let disc = make_mixed_disc(20, 4);
    let mut drive = MeiDrive::power_on_with_disc(disc);

    // 0x80 data-path check, 0x84 read mode, 0x85 capacity, 0x8A disc code.
    send_mei_cmd(&mut drive, [0x80, 0, 0, 0, 0, 0, 0], timing);
    assert_eq!(
        drain_reply(&mut drive, &mut buf, timing.now + bus_period, tb),
        vec![0x80, 0xAA, 0x55, 0xE3]
    );
    send_mei_cmd(&mut drive, [0x84, 3, 0, 0, 0, 0, 0], timing);
    assert_eq!(
        drain_reply(&mut drive, &mut buf, timing.now + bus_period, tb),
        vec![0x84, 0x80, 0, 0, 0xE3]
    );
    send_mei_cmd(&mut drive, [0x85, 0, 0, 0, 0, 0, 0], timing);
    assert_eq!(
        drain_reply(&mut drive, &mut buf, timing.now + bus_period, tb),
        vec![0x85, 0x00, 0, 2, 24, 0x00, 0x00, 0xE3]
    );
    send_mei_cmd(&mut drive, [0x8A, 0, 0, 0, 0, 0, 0], timing);
    assert_eq!(
        drain_reply(&mut drive, &mut buf, timing.now + bus_period, tb),
        vec![0x8A, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xE3]
    );

    // 0x0C lock blocks software 0x06 eject; 0x0C unlock permits eject.
    send_mei_cmd(&mut drive, [0x0C, 1, 0, 0, 0, 0, 0], timing);
    assert_eq!(
        drain_reply(&mut drive, &mut buf, timing.now + bus_period, tb),
        vec![0x0C, 0xE3]
    );
    send_mei_cmd(&mut drive, [0x06, 0, 0, 0, 0, 0, 0], timing);
    assert_eq!(
        drain_reply(&mut drive, &mut buf, timing.now + bus_period, tb),
        vec![0x06, 0xF2]
    );
    assert_eq!(drive.peek_last_sense(), SENSE_ILLEGAL_REQ);
    assert!(drive.peek_door_closed());
    send_mei_cmd(&mut drive, [0x0C, 0, 0, 0, 0, 0, 0], timing);
    let _ = drain_reply(&mut drive, &mut buf, timing.now + bus_period, tb);
    send_mei_cmd(&mut drive, [0x06, 0, 0, 0, 0, 0, 0], timing);
    assert_eq!(
        drain_reply(&mut drive, &mut buf, timing.now + bus_period, tb),
        vec![0x06, 0x03]
    );
    assert!(!drive.peek_door_closed());
    send_mei_cmd(&mut drive, [0x07, 0, 0, 0, 0, 0, 0], timing);
    let _ = drain_reply(&mut drive, &mut buf, timing.now + bus_period, tb);
    send_mei_cmd(&mut drive, [0x0A, 0, 0, 0, 0, 0, 0], timing);
    let _ = drain_reply(&mut drive, &mut buf, timing.now + bus_period, tb);
    assert_eq!(drive.peek_last_sense(), SENSE_RESET);

    // Mode page 0 subcode flag 0x40 on 2352-byte sectors delivers 2448 bytes;
    // chunk_sectors > buffer capacity still signals data_valid on backpressure stall.
    send_mei_cmd(&mut drive, [0x09, 0, 0, 0x09, 0x30, 0x40, 0], timing);
    let _ = drain_reply(&mut drive, &mut buf, timing.now + bus_period, tb);
    send_mei_cmd(&mut drive, [0x09, 4, 20, 0, 0, 0, 0], timing);
    let _ = drain_reply(&mut drive, &mut buf, timing.now + bus_period, tb);
    send_mei_cmd(&mut drive, [0x10, 0, 2, 0, 0, 0, 15], timing);
    assert_eq!(drive.state().read_wire_sector_len, 2448);
    let mut t = timing.now;
    for _ in 0..14 {
        t += tb.sector_150();
        drive.publish_due(t, &mut buf, tb);
    }
    assert!(drive.state().read_stalled);
    assert!(drive.data_valid());
}

#[test]
fn chained_xbus_dma_and_d11_firmware_separation() {
    let tb = TdoTimebase::new(TdoStandard::Ntsc);
    let disc = make_mixed_disc(8, 2);

    // Chained MADAM CUR + NEXT XBUS DMA triggers both EOL and EOD DEXINT.
    let mut chained = boot_with_disc(ROM_CHAINED_XBUS_DMA, disc.clone());
    run_to(&mut chained, tb.ticks_per_second() / 40);
    assert_eq!(chained.tdo_registers().r[5], 2);
    assert_eq!(chained.tdo_registers().r[6], 0xCC);
    assert_eq!(chained.tdo_registers().r[3], 0x10);
    assert_eq!(chained.tdo_registers().r[4], 0xE3);
    let expected_s0 = synthetic_mode1_sector(0);
    let expected_s1 = synthetic_mode1_sector(1);
    assert_eq!(
        &chained.tdo_dram()[0x1000..0x1800],
        &expected_s0.raw[16..2064]
    );
    assert_eq!(
        &chained.tdo_dram()[0x3000..0x3800],
        &expected_s1.raw[16..2064]
    );

    // D11 separation: stock firmware admission rejects synthetic ROM while physical
    // disc readability remains independent and supplies unchanged sector bytes.
    assert!(
        TdoFirmware::from_stock_bytes(TdoProfile::Fz1Usa, build_rom(ROM_CHAINED_XBUS_DMA), None)
            .is_err()
    );
    let synth_fw = TdoFirmware::synthetic(build_rom(ROM_CHAINED_XBUS_DMA), None).unwrap();
    assert_eq!(synth_fw.class(), TdoFirmwareClass::OpenFirmware);
    let mut raw_frame = Frame::default();
    disc.read_frame(PREGAP_FRAMES, &mut raw_frame).unwrap();
    assert_eq!(raw_frame.raw, expected_s0.raw);
}

// The CPU takes longer to drain a sector over PIO than the optical drive
// takes to acquire the next one. Keep sector 1 scheduled until the test
// explicitly places its publication around the CPU poll.
pub(super) fn defer_second_pio_sector(sys: &mut System<Tdo>) -> u64 {
    let timebase = sys.tdo_timebase();
    run_to(sys, 4 * u64::from(timebase.line()));
    let first = sys.tdo_drive().state();
    assert_eq!(first.read_remaining, 2);
    let first_published = first.next_sector_at + 1;
    run_to(sys, first_published);
    let mut drive = *sys.tdo_drive().state();
    assert_eq!(drive.read_remaining, 1);
    drive.next_sector_at = first_published + 2 * timebase.field();
    tamper(sys, |m| m.bus.drive.load_state(drive).unwrap());
    first_published
}

pub(super) fn drain_first_pio_sector(sys: &mut System<Tdo>) -> u64 {
    let mut cut = defer_second_pio_sector(sys);
    let timebase = sys.tdo_timebase();
    let deadline = sys.tdo_drive().state().next_sector_at;
    let mut slot = sys.slot();
    while sys.tdo_registers().r[5] == 0 && cut < deadline {
        // Switch to bus edges before the last byte so the tied poll has
        // yet to execute when the CPU signals that sector 0 is drained.
        let stride = if sys.tdo_drive().peek_data_len() > 16 {
            timebase.line()
        } else {
            timebase.dspp()
        };
        cut += u64::from(stride);
        let target = Time::tdo(cut);
        assert_eq!(
            sys.run_until(&mut Play, target, &mut slot),
            RunOutcome::Reached(target)
        );
    }
    assert_eq!(sys.tdo_registers().r[5], 1);
    assert_eq!(sys.tdo_drive().peek_data_len(), 0);
    assert_eq!(sys.tdo_drive().state().read_remaining, 1);
    cut
}

#[test]
fn adr0026_tie_multi_sector_data_streaming_vs_cpu_pio() {
    let disc = make_mixed_disc(6, 2);
    let expected_s1_b0 = synthetic_mode1_sector(1).raw[16];
    let tb = TdoTimebase::new(TdoStandard::Ntsc);
    let line = u64::from(tb.line());
    let mut probe = boot_with_disc(ROM_MULTI_SECTOR_PIO_TIE, disc.clone());
    let s0_done_cut = drain_first_pio_sector(&mut probe);

    // Discover the exact legal ARM60 effect tick `t_poll` of the tied `RD_POL`.
    let mut trace = Inspect::trace(DmaTrace::default(), TableKind::Exact);
    let mut slot = probe.slot();
    let probe_end = Time::tdo(s0_done_cut + 2 * line);
    assert_eq!(
        probe.run_until(&mut trace, probe_end, &mut slot),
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
            } if master == 0 && effect > s0_done_cut => Some(effect),
            _ => None,
        })
        .expect("tied RD_POL strobe observed after sector 0 drain");
    assert!(s0_done_cut + 2 < t_poll);
    let final_cut = t_poll + 2 * line;

    for (pub_at, expect_valid) in [(t_poll - 1, true), (t_poll, true), (t_poll + 1, false)] {
        let mut straight = boot_with_disc(ROM_MULTI_SECTOR_PIO_TIE, disc.clone());
        defer_second_pio_sector(&mut straight);
        run_to(&mut straight, s0_done_cut);
        let mut st = *straight.tdo_drive().state();
        st.next_sector_at = pub_at;
        tamper(&mut straight, |m| m.bus.drive.load_state(st).unwrap());
        let saved_before = file_bytes(&straight);
        run_to(&mut straight, final_cut);

        assert_eq!(straight.tdo_registers().r[6], 1);
        let sampled_poll = read_dram_be32(&straight, 0x0600);
        let sampled_data = read_dram_be32(&straight, 0x0604);
        assert_eq!((sampled_poll & 0x20) != 0, expect_valid);
        assert_eq!(sampled_data, u32::from(expected_s1_b0));

        let mut restored = boot_with_disc(ROM_MULTI_SECTOR_PIO_TIE, disc.clone());
        let mut tools = restored.tdo_file_tools().unwrap();
        restored.tdo_load_file(&saved_before, &mut tools).unwrap();
        run_to(&mut restored, t_poll);
        let mid_pos = positional_bytes(&restored);
        let mut scratch = restored.state_scratch();
        restored
            .tdo_load_positional(&mid_pos, &mut scratch)
            .unwrap();
        run_to(&mut restored, final_cut);

        assert_eq!(
            xxh64(0, &positional_bytes(&restored)),
            xxh64(0, &positional_bytes(&straight))
        );
        assert_eq!(
            xxh64(0, &file_bytes(&restored)),
            xxh64(0, &file_bytes(&straight))
        );
    }
}

#[test]
fn adr0026_tie_dipir_dma_fencing() {
    let disc = make_mixed_disc(6, 2);
    let expected_word0 = synthetic_mode1_sector(0).raw[16..20].to_vec();
    let tb = TdoTimebase::new(TdoStandard::Ntsc);
    let bus_period = u64::from(tb.dspp());

    // Discover the exact legal ARM60 effect tick `t_wrpol` of `WR_POL(0x80)`.
    let mut finder = boot_with_disc(ROM_DIPIR_DMA_FENCE_TIE, disc.clone());
    let mut trace = Inspect::trace(DmaTrace::default(), TableKind::Exact);
    let mut slot = finder.slot();
    let discover_end = Time::tdo(4 * u64::from(tb.line()));
    assert_eq!(
        finder.run_until(&mut trace, discover_end, &mut slot),
        RunOutcome::Reached(discover_end)
    );
    let t_wrpol = trace
        .obs
        .cycles
        .iter()
        .find_map(|&(master, ev)| match ev {
            Event::Cycle {
                kind: CycleKind::Write,
                addr: 0x0340_0540,
                data: 0x80,
                effect,
                ..
            } if master == 0 => Some(effect),
            _ => None,
        })
        .expect("WR_POL(0x80) strobe observed on legal ARM60 edge");

    let mut armed_probe = boot_with_disc(ROM_DIPIR_DMA_FENCE_TIE, disc.clone());
    let mut armed_cut = 0u64;
    for _ in 0..4000 {
        armed_cut += bus_period;
        run_to(&mut armed_probe, armed_cut);
        if armed_probe.tdo_registers().r[5] == 1 {
            break;
        }
    }
    assert_eq!(armed_probe.tdo_registers().r[5], 1);
    assert!(armed_cut + 2 < t_wrpol);
    let final_cut = t_wrpol + 500_000;

    for (beat_at, expect_beat0) in [(t_wrpol - 1, true), (t_wrpol, true), (t_wrpol + 1, false)] {
        let mut straight = boot_with_disc(ROM_DIPIR_DMA_FENCE_TIE, disc.clone());
        run_to(&mut straight, armed_cut);
        let mut st = *straight.tdo_drive().state();
        st.media_access = true;
        st.next_sector_at = armed_cut + 1;
        tamper(&mut straight, |m| m.bus.drive.load_state(st).unwrap());
        let mut xst = *straight.tdo_xbus().state();
        xst.dma_next_beat_at = beat_at;
        tamper(&mut straight, |m| m.bus.xbus.load_state(xst).unwrap());

        let saved_before = file_bytes(&straight);
        run_to(&mut straight, final_cut);

        assert_eq!(straight.tdo_registers().r[6], 1);
        assert_eq!(straight.tdo_clio().peek_word(0x0410), 0x8000);
        assert!(!straight.tdo_clio().dipir_allows_dma(0));
        assert!(straight.tdo_xbus().state().dma_armed);
        if expect_beat0 {
            assert_eq!(&straight.tdo_dram()[0x1000..0x1004], &expected_word0);
            assert_eq!(&straight.tdo_dram()[0x1004..0x1008], &[0, 0, 0, 0]);
        } else {
            assert_eq!(&straight.tdo_dram()[0x1000..0x1004], &[0, 0, 0, 0]);
        }

        let mut restored = boot_with_disc(ROM_DIPIR_DMA_FENCE_TIE, disc.clone());
        let mut tools = restored.tdo_file_tools().unwrap();
        restored.tdo_load_file(&saved_before, &mut tools).unwrap();
        run_to(&mut restored, t_wrpol);
        let mid_pos = positional_bytes(&restored);
        let mut scratch = restored.state_scratch();
        restored
            .tdo_load_positional(&mid_pos, &mut scratch)
            .unwrap();
        run_to(&mut restored, final_cut);

        assert_eq!(
            xxh64(0, &positional_bytes(&restored)),
            xxh64(0, &positional_bytes(&straight))
        );
        assert_eq!(
            xxh64(0, &file_bytes(&restored)),
            xxh64(0, &file_bytes(&straight))
        );
    }
}

#[test]
fn dipir_cliot_abort_and_softres_recovery() {
    let tb = TdoTimebase::new(TdoStandard::Ntsc);
    let mut rec = boot_with_disc(ROM_DIPIR_ABORT_AND_SOFTRES_RECOVERY, make_mixed_disc(6, 2));
    run_to(&mut rec, 16 * u64::from(tb.line()));
    assert_eq!(rec.tdo_registers().r[6], 0xD1);
    assert_eq!(read_dram_be32(&rec, 0x0700), 0x8000); // active DIPIR1
    assert_ne!(read_dram_be32(&rec, 0x0704) & 0x02, 0); // INT1.DIPIR
    assert_eq!(read_dram_be32(&rec, 0x0708), 2); // WR_COM + RD_STAT CLIOT aborts
    assert_ne!(read_dram_be32(&rec, 0x070C) & 0x40, 0); // warm DIPIRES
    assert_eq!(read_dram_be32(&rec, 0x0710), 0x4000); // warm OLDDPR
    assert_eq!(read_dram_be32(&rec, 0x0714), 0); // 0 warm aborts
    assert_eq!(read_dram_be32(&rec, 0x0718), abort::CLIOT);
    assert_eq!(rec.tdo_registers().r[4], 0x83);
}

#[test]
fn adr0026_tie_xbus_dma_completion_vs_cpu_read() {
    let disc = make_mixed_disc(4, 2);
    let expected_word0 = u32::from_be_bytes([
        synthetic_mode1_sector(0).raw[16],
        synthetic_mode1_sector(0).raw[17],
        synthetic_mode1_sector(0).raw[18],
        synthetic_mode1_sector(0).raw[19],
    ]);
    let tb = TdoTimebase::new(TdoStandard::Ntsc);
    let bus_period = u64::from(tb.dspp());

    // Discover the exact legal ARM60 effect tick `t_cpu` of `ldr r4, [0x0000_1000]`.
    let mut finder = boot_with_disc(ROM_DMA_COMPLETION_VS_CPU_READ_TIE, disc.clone());
    let mut trace = Inspect::trace(DmaTrace::default(), TableKind::Exact);
    let mut slot = finder.slot();
    let discover_end = Time::tdo(4 * u64::from(tb.line()));
    assert_eq!(
        finder.run_until(&mut trace, discover_end, &mut slot),
        RunOutcome::Reached(discover_end)
    );
    let t_cpu = trace
        .obs
        .cycles
        .iter()
        .find_map(|&(master, ev)| match ev {
            Event::Cycle {
                kind: CycleKind::Read,
                addr: 0x0000_1000,
                effect,
                ..
            } if master == 0 => Some(effect),
            _ => None,
        })
        .expect("CPU read of 0x0000_1000 observed on legal ARM60 edge");

    let mut armed_probe = boot_with_disc(ROM_DMA_COMPLETION_VS_CPU_READ_TIE, disc.clone());
    let mut armed_cut = 0u64;
    for _ in 0..4000 {
        armed_cut += bus_period;
        run_to(&mut armed_probe, armed_cut);
        if armed_probe.tdo_registers().r[5] == 1 {
            break;
        }
    }
    assert_eq!(armed_probe.tdo_registers().r[5], 1);
    assert!(armed_cut + 2 < t_cpu);
    let final_cut = t_cpu + 2 * u64::from(tb.line());

    for (dma_at, expect_visible) in [(t_cpu - 1, true), (t_cpu, true), (t_cpu + 1, false)] {
        let mut straight = boot_with_disc(ROM_DMA_COMPLETION_VS_CPU_READ_TIE, disc.clone());
        run_to(&mut straight, armed_cut);
        let mut st = *straight.tdo_drive().state();
        st.next_sector_at = armed_cut + 1;
        tamper(&mut straight, |m| m.bus.drive.load_state(st).unwrap());
        let mut xst = *straight.tdo_xbus().state();
        xst.dma_next_beat_at = dma_at;
        tamper(&mut straight, |m| m.bus.xbus.load_state(xst).unwrap());

        let saved_before = file_bytes(&straight);
        run_to(&mut straight, final_cut);

        assert_eq!(straight.tdo_registers().r[6], 1);
        let sampled_word = read_dram_be32(&straight, 0x0700);
        let expected_sampled = if expect_visible { expected_word0 } else { 0 };
        assert_eq!(sampled_word, expected_sampled);
        assert_eq!(read_dram_be32(&straight, 0x1000), expected_word0);
        assert_ne!(straight.tdo_clio().peek_word(0x0040) & 0x2000_0000, 0);

        let mut restored = boot_with_disc(ROM_DMA_COMPLETION_VS_CPU_READ_TIE, disc.clone());
        let mut tools = restored.tdo_file_tools().unwrap();
        restored.tdo_load_file(&saved_before, &mut tools).unwrap();
        run_to(&mut restored, t_cpu);
        let mid_pos = positional_bytes(&restored);
        let mut scratch = restored.state_scratch();
        restored
            .tdo_load_positional(&mid_pos, &mut scratch)
            .unwrap();
        run_to(&mut restored, final_cut);

        assert_eq!(
            xxh64(0, &positional_bytes(&restored)),
            xxh64(0, &positional_bytes(&straight))
        );
        assert_eq!(
            xxh64(0, &file_bytes(&restored)),
            xxh64(0, &file_bytes(&straight))
        );
    }
}

#[test]
#[ignore = "needs local panafz1.bin via TOP_3DO_FZ1_BIOS and hash-pinned data disc (.iso/.bin/.cue/.chd) via TOP_3DO_CD2_DISC"]
fn fz1_usa_stock_bios_cd2_data_disc_milestone_c_smoke() {
    extern crate std;
    use sha1::{Digest as _, Sha1};

    const EXPECTED_BIOS_SHA1: &str = "34bf189111295f74d7b7dfc1f304d98b8d36325a";

    let bios_path =
        std::env::var("TOP_3DO_FZ1_BIOS").expect("set TOP_3DO_FZ1_BIOS to local panafz1.bin path");
    let disc_path = std::env::var("TOP_3DO_CD2_DISC")
        .expect("set TOP_3DO_CD2_DISC to local hash-pinned 3DO .iso/.bin/.cue/.chd path");

    let bios_raw = std::fs::read(&bios_path).expect("read local panafz1.bin");
    assert_eq!(bios_raw.len(), ROM_LEN);
    let mut sha1_hex = String::with_capacity(40);
    for byte in Sha1::digest(&bios_raw) {
        use core::fmt::Write as _;
        let _ = write!(sha1_hex, "{byte:02x}");
    }
    assert_eq!(sha1_hex, EXPECTED_BIOS_SHA1, "unexpected panafz1.bin SHA-1");

    let (disc, user_sha256) = load_cd2_data_disc_from_path(&disc_path);
    assert!(
        !disc.is_audio_only(),
        "TOP_3DO_CD2_DISC must contain a Mode 1 data track"
    );
    if let Ok(expected_sha256) = std::env::var("TOP_3DO_CD2_EXPECTED_SHA256") {
        assert_eq!(
            user_sha256,
            expected_sha256.to_ascii_lowercase(),
            "TOP_3DO_CD2_DISC normalized user-data SHA-256 mismatch"
        );
    }

    let firmware = TdoFirmware::from_stock_bytes(
        TdoProfile::Fz1Usa,
        bios_raw.clone().into_boxed_slice(),
        None,
    )
    .expect("stock FZ-1 USA firmware admission");
    let mut sys = System::<Tdo>::tdo_power_on_with_disc(
        TdoConfig::stock(TdoProfile::Fz1Usa),
        firmware,
        disc.clone(),
        INSTANCE,
    )
    .expect("power on FZ-1 USA with CD2 data disc");

    let ticks_per_sec = sys.tdo_timebase().ticks_per_second();
    let slice = ticks_per_sec / 20;
    let max_budget = 12 * ticks_per_sec;
    let mut now = 0u64;
    let mut saw_disc_read = false;
    while now < max_budget {
        now += slice;
        run_to(&mut sys, now);
        let d = sys.tdo_drive();
        if d.peek_motion() == DriveMotion::Reading || d.peek_head_frame() > PREGAP_FRAMES {
            saw_disc_read = true;
        }
        if sys.tdo_video_setup_reached() && saw_disc_read {
            break;
        }
    }
    assert!(
        sys.tdo_video_setup_reached(),
        "FZ-1 USA BIOS did not reach video setup with CD2 data disc"
    );
    assert!(
        saw_disc_read,
        "FZ-1 USA BIOS did not issue MEI disc reads against CD2 data disc"
    );

    // Mid-load File save/restore equality check.
    let saved = file_bytes(&sys);
    let mut restored = System::<Tdo>::tdo_power_on_with_disc(
        TdoConfig::stock(TdoProfile::Fz1Usa),
        TdoFirmware::from_stock_bytes(TdoProfile::Fz1Usa, bios_raw.into_boxed_slice(), None)
            .unwrap(),
        disc,
        INSTANCE,
    )
    .unwrap();
    let mut tools = restored.tdo_file_tools().unwrap();
    restored.tdo_load_file(&saved, &mut tools).unwrap();

    let next_target = now + 4 * slice;
    run_to(&mut sys, next_target);
    run_to(&mut restored, next_target);

    assert_eq!(boot_trace_digest(&sys), boot_trace_digest(&restored));
    assert_eq!(
        xxh64(0, &file_bytes(&sys)),
        xxh64(0, &file_bytes(&restored))
    );
}

/// A new directory under the system temporary directory, removed on drop.
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let count = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir()
                .join(std::format!("top-tdo-chd-{}-{count}", std::process::id()));
            match std::fs::create_dir(&dir) {
                Ok(()) => return Self(dir),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("create {}: {error}", dir.display()),
            }
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) fn load_cd2_data_disc_from_path(path_str: &str) -> (TdoDisc, String) {
    extern crate std;
    let path = std::path::Path::new(path_str);
    let ext = path
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or("");
    if ext.eq_ignore_ascii_case("chd") {
        let dir = Scratch::new();
        let cue_path = dir.0.join("disc.cue");
        let bin_path = dir.0.join("disc.bin");
        let status = std::process::Command::new("chdman")
            .arg("extractcd")
            .arg("-i")
            .arg(path)
            .arg("-o")
            .arg(&cue_path)
            .arg("-ob")
            .arg(&bin_path)
            .status()
            .expect("invoke chdman extractcd (install mame-tools or supply .iso/.bin/.cue)");
        assert!(status.success(), "chdman extractcd failed for {path_str}");
        let cue_str = cue_path.to_str().expect("UTF-8 temp CUE path");
        return load_cd2_cue_or_image(cue_str);
    }
    load_cd2_cue_or_image(path_str)
}

fn load_cd2_cue_or_image(path_str: &str) -> (TdoDisc, String) {
    extern crate std;
    let path = std::path::Path::new(path_str);
    let ext = path
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or("");
    if ext.eq_ignore_ascii_case("cue") {
        let cue = std::fs::read_to_string(path).expect("read CD2 .cue");
        let dir = path.parent().unwrap_or_else(|| std::path::Path::new("."));
        let mut bin_file: Option<std::path::PathBuf> = None;
        let mut track_defs: Vec<(u32, bool)> = Vec::new();
        let mut current_data = true;
        for line in cue.lines() {
            let trimmed = line.trim();
            if let Some(rel) = trimmed
                .strip_prefix("FILE ")
                .and_then(|rest| rest.split('"').nth(1))
            {
                bin_file = Some(dir.join(rel));
            } else if trimmed.starts_with("TRACK ") {
                current_data = !trimmed.contains("AUDIO");
            } else if let Some(frame) = parse_cue_index01(trimmed) {
                track_defs.push((frame + PREGAP_FRAMES, current_data));
            }
        }
        let raw_img = std::fs::read(bin_file.expect("CUE FILE entry")).expect("read CUE image");
        return build_cd2_disc_from_bytes(&raw_img, &track_defs);
    }
    let raw_img = std::fs::read(path).expect("read CD2 disc image");
    build_cd2_disc_from_bytes(&raw_img, &[(PREGAP_FRAMES, true)])
}

fn hex_digest_bytes(digest: &[u8]) -> String {
    use core::fmt::Write as _;
    let mut hex = String::with_capacity(digest.len() * 2);
    for &byte in digest {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

fn build_cd2_disc_from_bytes(raw_img: &[u8], track_defs: &[(u32, bool)]) -> (TdoDisc, String) {
    use sha2::{Digest as _, Sha256};

    const MODE1_SYNC: [u8; 12] = [
        0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00,
    ];

    let (sector_count, sectors, user_sha256) = if !raw_img.is_empty() && raw_img.len() % 2352 == 0 {
        let count = u32::try_from(raw_img.len() / 2352).expect("sector count fits u32");
        let mut hasher = Sha256::new();
        let mut out = Vec::with_capacity(PREGAP_FRAMES as usize + count as usize);
        for _ in 0..PREGAP_FRAMES {
            out.push(CdSector {
                raw: [0; 2352],
                subcode: [0; 96],
            });
        }
        for chunk in raw_img.chunks_exact(2352) {
            let mut raw = [0u8; 2352];
            raw.copy_from_slice(chunk);
            if raw[0..12] == MODE1_SYNC && raw[15] == 0x01 {
                hasher.update(&raw[16..2064]);
            }
            out.push(CdSector {
                raw,
                subcode: [0; 96],
            });
        }
        let digest: [u8; 32] = hasher.finalize().into();
        (count, out.into_boxed_slice(), hex_digest_bytes(&digest))
    } else if !raw_img.is_empty() && raw_img.len() % 2048 == 0 {
        let count = u32::try_from(raw_img.len() / 2048).expect("sector count fits u32");
        let mut hasher = Sha256::new();
        let mut out = Vec::with_capacity(PREGAP_FRAMES as usize + count as usize);
        for _ in 0..PREGAP_FRAMES {
            out.push(CdSector {
                raw: [0; 2352],
                subcode: [0; 96],
            });
        }
        for (lba, chunk) in raw_img.chunks_exact(2048).enumerate() {
            let mut payload = [0u8; 2048];
            payload.copy_from_slice(chunk);
            hasher.update(payload);
            out.push(wrap_mode1_payload(u32::try_from(lba).unwrap(), &payload));
        }
        let digest: [u8; 32] = hasher.finalize().into();
        (count, out.into_boxed_slice(), hex_digest_bytes(&digest))
    } else {
        panic!(
            "CD2 disc image length {} must be a non-empty multiple of 2048 or 2352 bytes",
            raw_img.len()
        );
    };

    let lead_out = PREGAP_FRAMES + sector_count;
    let defs = if track_defs.is_empty() {
        &[(PREGAP_FRAMES, true)][..]
    } else {
        track_defs
    };
    let tracks: Vec<CdTrack> = defs
        .iter()
        .enumerate()
        .map(|(idx, &(index_one, data))| CdTrack {
            start: if idx == 0 { 0 } else { index_one },
            index_one,
            data,
        })
        .collect();
    let media = CdMedia::try_new(tracks.into_boxed_slice(), lead_out)
        .expect("valid CD2 timeline")
        .with_sectors(sectors)
        .expect("attach CD2 sectors");
    (
        TdoDisc::from_media(media).expect("admit CD2 disc"),
        user_sha256,
    )
}
