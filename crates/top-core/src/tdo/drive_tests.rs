// SPDX-License-Identifier: MPL-2.0
//! Synthetic MEI CD-ROM drive, XBUS DMA, CD-DA, malformed-media, ADR-0026 tie,
//! mid-transfer savestate, debug writer-attribution, and Milestone C BIOS smoke
//! tests for `System<Tdo>`.
//!
//! All inline ARMv3 big-endian instruction words below were assembled with
//! `/usr/bin/llvm-mc --triple=armeb-none-eabi --show-encoding`.

use alloc::{boxed::Box, string::String, sync::Arc, vec, vec::Vec};
use core::num::NonZeroU64;

use top_bus::{Apply, CycleKind, Event, Flow, Observer, ProbeEvent};
use top_state::{MemBlock, MemClass, MemId, StateError, Stateful, xxh64};
use top_time::{TdoStandard, TdoTimebase, Time};

use super::{
    DRIVE_BUF_KEY, DRIVE_BUF_LEN, DriveMotion, DriveTiming, MeiDrive, MeiDriveState, PREGAP_FRAMES,
    ROM_LEN, Tdo, TdoConfig, TdoDisc, TdoDiscError, TdoFirmware, TdoMachine, TdoProfile,
    XBUS_DMA_MASTER_ID, XBUS_DMA_MIN_BEAT_B_TICKS, XbusFabric, XbusFabricState, frame_to_msf,
    msf_to_frame,
    xbus::{
        SENSE_ADDRESS, SENSE_CMD_FIELD, SENSE_DISC_ABSENT, SENSE_END_OF_RANGE, SENSE_ILLEGAL_REQ,
        SENSE_MEDIA_CHANGED, SENSE_NOT_READY, SENSE_OK, SENSE_UNRECOVERED_READ,
    },
};
use crate::{
    CdMedia, CdSector, CdTrack, Frame, FrameSource, Inspect, MediaFault, Play, Rewind, RuleMatch,
    RunOutcome, SectorKind, System, TableKind,
};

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
    (0x00C0, 0xE581_0400), // str r0, [r1, #0x400] ; SetExpCtl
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
    (0x0070, 0xE581_0400), // str r0, [r1, #0x400]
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
    (0x0070, 0xE581_0400), // str r0, [r1, #0x400]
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
    System::<Tdo>::tdo_power_on_with_disc(
        TdoConfig::stock(TdoProfile::Fz1Usa),
        firmware,
        disc,
        INSTANCE,
    )
    .unwrap()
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

fn drain_reply(drive: &mut MeiDrive, buf: &mut MemBlock, at: u64, tb: TdoTimebase) -> Vec<u8> {
    drive.publish_due(at, buf, tb);
    let mut out = Vec::new();
    while drive.peek_status_len() > 0 {
        out.push(drive.read_status());
    }
    out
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
    assert_eq!(&dram[0x0420..0x0428], &[0x8D, 0x80, 0, 2, 0, 0, 0, 0xE3]);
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
        straight.machine.sys.bus.drive.load_state(st).unwrap();
        let mut xst = *straight.tdo_xbus().state();
        xst.dma_next_beat_at = armed_cut;
        straight.machine.sys.bus.xbus.load_state(xst).unwrap();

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

    let mut bad_gen = MeiDriveState::power_on(true);
    bad_gen.media_generation = 2;
    bad_gen.data_len = 16;
    bad_gen.data_generation = 1;
    assert_eq!(bad_gen.validate(), Err(StateError::InvalidScalar));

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
    let mut bad_scalars = live.machine.sys.scalars();
    bad_scalars.xbus.dma_active = true;
    bad_scalars.xbus.dma_armed = true;
    bad_scalars.xbus.dma_write = false;
    bad_scalars.xbus.dma_generation = bad_scalars.drive.media_generation.wrapping_add(1);
    assert_eq!(
        TdoMachine::validate(&bad_scalars, &live.machine.sys.parameters),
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
