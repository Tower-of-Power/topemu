// SPDX-License-Identifier: MPL-2.0
//! Synthetic board-level CD servo, CD DMA and `#3363` (`top-disc`) integration
//! tests: authored S+core 7 ISO 9660 root read via vector 60 and read-to-clear,
//! ring wrap, count IRQ, lid-open during seek, CD-DA 44.1 kHz -> 48 kHz
//! playback, guest-visible read errors, bus faults and host `MediaFault`
//! separation.
//!
//! Confidence tags (per `docs/process/CLEAN-ROOM.md` and `top_spg290::cd` Q5):
//! - Register map `+0x00..=+0x70`, `P_CDS_CONF`, `P_CD_IRQEN`/`P_CD_IRQSTS`
//!   mask and read-to-clear semantics, 2368-byte frame size: `official`.
//! - 8051 servo commands (`0x030`, `0x079`, `0x340..=0x34C`) and lead-in TOC
//!   length: `single-source` (MAME/Flick).
//! - `+0x74`/`+0x78` IRQ offsets, mechanical seek/spin-up durations and extra
//!   16-byte tail defaults: `unknown` (provisional Q5).

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

use super::{Beat, HyperScan, Master, Memory, Reply, emit};
use crate::{
    AUDIO_PERIOD, CD_SECTOR_1X_TICKS, DiscSet, DrivePhase, LidAction, LidError, MediaFault,
    SEEK_BASE_TICKS, SPIN_UP_TICKS,
};
use top_disc::cdrom::edc;
use top_disc::iso9660::{DataTrack, primary_volume};
use top_disc::subchannel::SubQ;
use top_disc::{CdMedia, CdSector, CdTrack, Frame, FrameSource, SectorKind};
use top_spg290::cd::{
    CD, CFG_DESCRAMBLE_RAW, CFG_NO_SYNC_CDDA, CTRL_PAUSE, CTRL_RECEIVE, CTRL_SEEK, CTRL_STOP,
    DEFAULT_DMA_FRAME_BYTES, IRQ_DMA_DONE, IRQ_ERROR, IRQ_LID_OPEN, IRQ_SEEK_FOUND,
    RAW_SECTOR_BYTES, STS_CRC_ERR, STS_LAST_ERR, STS_SEEK_FOUND, STS_SEEK_LOST,
};
use top_spg290::{CLOCK, Reset};

fn write_reg(board: &mut HyperScan, address: u32, data: u32) {
    assert!(board.soc.write(address, data, u32::MAX));
}

fn servo_write(board: &mut HyperScan, addr: u16, data: u8) {
    write_reg(board, CD + 0x04, u32::from(addr));
    write_reg(board, CD + 0x08, u32::from(data));
    write_reg(board, CD + 0x0c, 0);
}

fn servo_read(board: &mut HyperScan, addr: u16) -> u8 {
    write_reg(board, CD + 0x04, u32::from(addr));
    write_reg(board, CD + 0x0c, 1);
    u8::try_from(board.soc.read(CD + 0x08).unwrap()).unwrap()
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

fn pack_subq(
    control: u8,
    track_bcd: u8,
    index_bcd: u8,
    rel_frame: u32,
    abs_frame: u32,
) -> [u8; 96] {
    let rel = msf_bcd(rel_frame);
    let abs = msf_bcd(abs_frame);
    let q = SubQ::sealed([
        (control << 4) | 1,
        track_bcd,
        index_bcd,
        rel[0],
        rel[1],
        rel[2],
        0,
        abs[0],
        abs[1],
        abs[2],
    ]);
    let mut subcode = [0_u8; 96];
    q.pack(&mut subcode);
    subcode
}

fn build_mode1_sector(abs_frame: u32, rel_frame: u32, index: u8, user: &[u8; 2048]) -> CdSector {
    let mut raw = [0_u8; RAW_SECTOR_BYTES];
    raw[0] = 0x00;
    raw[1..11].fill(0xff);
    raw[11] = 0x00;
    let abs = msf_bcd(abs_frame);
    raw[12..15].copy_from_slice(&abs);
    raw[15] = 0x01;
    raw[16..2064].copy_from_slice(user);
    let crc = edc(&raw[..2064]);
    raw[2064..2068].copy_from_slice(&crc.to_le_bytes());
    let subcode = pack_subq(4, 0x01, index, rel_frame, abs_frame);
    CdSector { raw, subcode }
}

fn write_both_u32(dst: &mut [u8], val: u32) {
    dst[..4].copy_from_slice(&val.to_le_bytes());
    dst[4..8].copy_from_slice(&val.to_be_bytes());
}

fn write_dir_record(dst: &mut [u8], lba: u32, size: u32, flags: u8, name: &[u8]) -> usize {
    let len = 33 + name.len() + usize::from(name.len() & 1 == 0);
    dst[0] = u8::try_from(len).unwrap();
    dst[1] = 0;
    write_both_u32(&mut dst[2..10], lba);
    write_both_u32(&mut dst[10..18], size);
    dst[25] = flags;
    dst[26] = 0;
    dst[27] = 0;
    dst[28..32].copy_from_slice(&[1, 0, 0, 1]);
    dst[32] = u8::try_from(name.len()).unwrap();
    dst[33..33 + name.len()].copy_from_slice(name);
    len
}

fn make_synthetic_iso_disc() -> DiscSet {
    const DATA_BLOCKS: u32 = 25;
    const LEAD_OUT: u32 = 150 + DATA_BLOCKS;
    let mut sectors = Vec::with_capacity(usize::try_from(LEAD_OUT).unwrap());
    let zero_block = [0_u8; 2048];
    for frame in 0..150_u32 {
        sectors.push(build_mode1_sector(frame, 150 - frame, 0, &zero_block));
    }

    let mut pvd = [0_u8; 2048];
    pvd[0] = 1;
    pvd[1..6].copy_from_slice(b"CD001");
    pvd[6] = 1;
    write_both_u32(&mut pvd[80..88], DATA_BLOCKS);
    pvd[128..132].copy_from_slice(&[0, 8, 8, 0]);
    let root_len = write_dir_record(&mut pvd[156..190], 18, 2048, 0x02, &[0]);
    assert_eq!(root_len, 34);

    let mut term = [0_u8; 2048];
    term[0] = 255;
    term[1..6].copy_from_slice(b"CD001");
    term[6] = 1;

    let mut root_dir = [0_u8; 2048];
    let mut off = 0;
    off += write_dir_record(&mut root_dir[off..], 18, 2048, 0x02, &[0]);
    off += write_dir_record(&mut root_dir[off..], 18, 2048, 0x02, &[1]);
    assert_eq!(off, 68);
    let _ = write_dir_record(&mut root_dir[off..], 19, 0x0e20, 0x00, b"HYPER.EXE;1");

    let mut exe_block = [0_u8; 2048];
    exe_block[..4].copy_from_slice(b"TOP1");

    for lba in 0..DATA_BLOCKS {
        let block = match lba {
            16 => &pvd,
            17 => &term,
            18 => &root_dir,
            19 => &exe_block,
            _ => &zero_block,
        };
        sectors.push(build_mode1_sector(150 + lba, lba, 1, block));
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

    // Cross-check the synthetic ISO 9660 volume with top-disc's parser.
    let mut reader = |lba: u32| -> Result<[u8; 2048], ()> {
        let sector = media.sector(150 + lba).ok_or(())?;
        let mut out = [0_u8; 2048];
        out.copy_from_slice(&sector.raw[16..2064]);
        Ok(out)
    };
    let mut track = DataTrack::new(DATA_BLOCKS, &mut reader);
    let volume = primary_volume(&mut track).ok().flatten().unwrap();
    let mut found = Vec::new();
    volume
        .visit_root_files(&mut track, |name, extent| {
            found.push((name.to_vec(), extent.start, extent.bytes));
        })
        .ok()
        .unwrap();
    assert_eq!(found, vec![(b"HYPER.EXE".to_vec(), 19, 0x0e20)]);

    DiscSet::new(vec![media].into_boxed_slice()).unwrap()
}

// Verified S+core 7 32-bit payload builders (see crates/top-score7/src/execute.rs).
const fn ldis(dst: u32, imm16: u32) -> u32 {
    (5 << 25) | (dst << 20) | (6 << 17) | ((imm16 & 0xffff) << 1)
}

const fn ldi(dst: u32, imm16: u32) -> u32 {
    (1 << 25) | (dst << 20) | (6 << 17) | ((imm16 & 0xffff) << 1)
}

const fn ori(dst: u32, imm16: u32) -> u32 {
    (1 << 25) | (dst << 20) | (5 << 17) | ((imm16 & 0xffff) << 1)
}

const fn addi(dst: u32, base: u32, imm14: u32) -> u32 {
    (8 << 25) | (dst << 20) | (base << 15) | ((imm14 & 0x3fff) << 1)
}

const fn lw(dst: u32, base: u32, offset: u32) -> u32 {
    (16 << 25) | (dst << 20) | (base << 15) | (offset & 0x7fff)
}

const fn lbu(dst: u32, base: u32, offset: u32) -> u32 {
    (22 << 25) | (dst << 20) | (base << 15) | (offset & 0x7fff)
}

const fn sw(src: u32, base: u32, offset: u32) -> u32 {
    (20 << 25) | (src << 20) | (base << 15) | (offset & 0x7fff)
}

const MTCR_R7_CR0: u32 = 0x0c70_0000;
const RTE: u32 = 0x0c00_0084;
const SLEEP: u32 = 0x0c00_00c4;

/// Project-authored S+core 7 program that seeks LBA 16 (PVD) and LBA 18 (root
/// directory) via CD DMA, wakes on vector 60, acknowledges `P_CD_IRQSTS` via
/// hardware read-to-clear, and records the discovered ISO 9660 root entry into
/// uncached SDRAM at `0x8000_0100`.
fn iso_reader_rom() -> [u8; 1024] {
    let mut rom = [0_u8; 1024];
    let program = [
        ldis(4, 0x8806), // r4 = CD base 0x8806_0000
        ldis(5, 0x8000),
        ori(5, 0x1000), // r5 = ring bottom 0x8000_1000
        ldis(6, 0x8000),
        ori(6, 0x2fff), // r6 = ring top 0x8000_2fff
        ldis(2, 0x8000),
        ori(2, 0x0100), // r2 = result area 0x8000_0100
        sw(5, 4, 0x60), // P_CD_BUF_BTM_ADDR
        sw(6, 4, 0x64), // P_CD_BUF_TOP_ADDR
        sw(5, 4, 0x68), // P_CD_WRITE_PTR
        ldi(8, 0x0940),
        sw(8, 4, 0x6c), // P_CD_FRAME_SIZE = 2368
        ldi(8, IRQ_SEEK_FOUND),
        sw(8, 4, 0x74), // mask IRQ_SEEK_FOUND; leave DMA_DONE/ERROR/LID unmasked
        ldi(7, 1),
        MTCR_R7_CR0, // enable interrupts
        // Phase 1: seek LBA 16 (00:02:16 = frame 166) with count = 1.
        ldi(8, 1),
        sw(8, 4, 0x70), // P_CD_FRAME_CNT = 1
        ldi(8, 0x00),
        sw(8, 4, 0x48), // SEEK_MM = 00
        ldi(8, 0x02),
        sw(8, 4, 0x4c), // SEEK_SS = 02
        ldi(8, 0x16),
        sw(8, 4, 0x50), // SEEK_FF = 16
        ldi(8, 0x0108),
        sw(8, 4, 0x44), // SECTOR_COUNT = 1, SEEK = 1
        SLEEP,          // wait for vector 60 (PVD DMA complete)
        // Inspect DMA'd PVD at r5 (Mode 1 user data starts at +16).
        lbu(11, 5, 17),  // 'C'
        lbu(12, 5, 18),  // 'D'
        lbu(13, 5, 174), // root directory LBA = 18
        sw(11, 2, 0x04),
        sw(12, 2, 0x08),
        sw(13, 2, 0x0c),
        // Phase 2: seek LBA 18 (00:02:18 = frame 168) into next 2368-byte slot.
        ldi(8, 1),
        sw(8, 4, 0x70),
        ldi(8, 0x18),
        sw(8, 4, 0x50), // SEEK_FF = 18
        ldi(8, 0x0108),
        sw(8, 4, 0x44),
        SLEEP, // wait for vector 60 (root directory DMA complete)
        // Inspect DMA'd root directory at r14 = r5 + 0x0940.
        addi(14, 5, 0x0940),
        lbu(15, 14, 117), // 'H' from "HYPER.EXE;1" (16 + 68 + 33)
        lbu(16, 14, 86),  // HYPER.EXE extent LBA = 19 (16 + 68 + 2)
        lbu(17, 14, 94),  // HYPER.EXE size low byte = 0x20 (16 + 68 + 10)
        lbu(18, 14, 95),  // HYPER.EXE size byte 1 = 0x0E (16 + 68 + 11)
        sw(15, 2, 0x10),
        sw(16, 2, 0x14),
        sw(17, 2, 0x18),
        sw(18, 2, 0x1c),
        ldi(19, 0x5a),
        sw(19, 2, 0x20), // completion sentinel
        SLEEP,
    ];
    for (i, &insn) in program.iter().enumerate() {
        emit(&mut rom, i * 4, insn);
    }
    // Vector 60 ISR (RESET + 0x200 + 60 * 4 = 0x2F0): read-to-clear P_CD_IRQSTS.
    emit(&mut rom, 0x2f0, lw(10, 4, 0x78));
    emit(&mut rom, 0x2f4, sw(10, 2, 0x00));
    emit(&mut rom, 0x2f8, RTE);
    rom
}

fn run_iso_firmware(discs: &DiscSet, cuts: &[u64]) -> (HyperScan, Vec<u8>, usize) {
    let rom = iso_reader_rom();
    let mut ram = vec![0xa5_u8; 0x4000];
    ram[0x0100..0x0140].fill(0);

    let mut board = HyperScan::default();
    board.move_lid(discs, LidAction::Open).unwrap();
    board.move_lid(discs, LidAction::Insert(0)).unwrap();
    board.move_lid(discs, LidAction::Close).unwrap();

    let mut cd_beats = 0_usize;
    let max_ticks = SPIN_UP_TICKS + 6 * CD_SECTOR_1X_TICKS;
    let mut elapsed_total = 0_u64;

    for &slice in cuts.iter().cycle() {
        let mut budget = slice;
        while budget > 0 {
            let mut memory = Memory {
                ram: &mut ram,
                parallel: &rom,
                internal: &[],
            };
            let (spent, event) = board.advance_with_disc(&mut memory, discs, budget).unwrap();
            budget -= spent;
            elapsed_total += spent;
            if let Some(Beat {
                master: Master::Cd,
                reply,
                ..
            }) = event.beat
            {
                assert_ne!(reply, Reply::Error);
                cd_beats += 1;
            }
            if ram[0x0120] == 0x5a {
                return (board, ram, cd_beats);
            }
            assert!(
                elapsed_total < max_ticks,
                "ISO firmware did not complete within budget (pc={:#x})",
                board.cpu().registers().pc
            );
        }
        // Checkpoint and restore board + RAM at every cut boundary.
        let snapshot = (board.clone(), ram.clone());
        (board, ram) = snapshot;
    }
    unreachable!()
}

#[test]
fn firmware_reads_synthetic_iso9660_root_via_cd_dma_and_vector_60_cut_invariant() {
    let discs = make_synthetic_iso_disc();
    let whole = run_iso_firmware(&discs, &[u64::MAX]);
    let partitioned = run_iso_firmware(
        &discs,
        &[1176, 4704, 1, 79_999, AUDIO_PERIOD - 7, 13, 250_000],
    );
    assert_eq!(whole, partitioned);

    let (mut board, ram, cd_beats) = whole;
    // Two 2368-byte Mode 1 sectors DMA'd as aligned 32-bit SDRAM beats.
    // Masking IRQ_SEEK_FOUND keeps it latched inside P_CD_IRQSTS until the
    // vector-60 ISR reads and clears both SEEK_FOUND and DMA_DONE together.
    assert_eq!(cd_beats, 2 * (DEFAULT_DMA_FRAME_BYTES / 4));
    assert_eq!(
        u32::from_le_bytes(ram[0x0100..0x0104].try_into().unwrap()),
        IRQ_SEEK_FOUND | IRQ_DMA_DONE
    );
    assert_eq!(ram[0x0104], b'C');
    assert_eq!(ram[0x0108], b'D');
    assert_eq!(ram[0x010c], 18); // Root directory LBA
    assert_eq!(ram[0x0110], b'H'); // First char of "HYPER.EXE;1"
    assert_eq!(ram[0x0114], 19); // HYPER.EXE extent LBA
    assert_eq!(ram[0x0118], 0x20); // HYPER.EXE size low byte
    assert_eq!(ram[0x011c], 0x0e); // HYPER.EXE size high byte

    // Extra 16 bytes at 2352..2368 of both frames zeroed cleanly; trailing canary untouched.
    assert_eq!(
        &ram[0x1000 + RAW_SECTOR_BYTES..0x1000 + DEFAULT_DMA_FRAME_BYTES],
        &[0_u8; 16]
    );
    assert_eq!(
        &ram[0x1940 + RAW_SECTOR_BYTES..0x1940 + DEFAULT_DMA_FRAME_BYTES],
        &[0_u8; 16]
    );
    assert_eq!(&ram[0x2280..0x2284], &[0xa5; 4]);

    // Synchronized Q subchannel matches LBA 18 (00:02:18 = frame 168), zero CRC errors,
    // and read-to-clear cleared P_CD_IRQSTS and deasserted vector 60.
    assert_eq!(servo_read(&mut board, 0x34c), 0x40);
    assert_eq!(servo_read(&mut board, 0x347), 0x00);
    assert_eq!(servo_read(&mut board, 0x348), 0x02);
    assert_eq!(servo_read(&mut board, 0x349), 0x18);
    assert_eq!(
        board.soc.read(CD + 0x54).unwrap() & (STS_CRC_ERR | STS_LAST_ERR | STS_SEEK_FOUND),
        STS_SEEK_FOUND
    );
    assert_eq!(board.soc.read(CD + 0x78), Some(0));
    assert_eq!(board.soc.vector(), 0);
}

#[test]
fn cd_dma_ring_wrap_and_count_irq_two_sectors_on_board() {
    let discs = make_synthetic_iso_disc();
    let mut rom = [0_u8; 4];
    emit(&mut rom, 0, SLEEP);
    let mut ram = vec![0xcc_u8; 0x3000];

    let mut board = HyperScan::default();
    board.move_lid(&discs, LidAction::Open).unwrap();
    board.move_lid(&discs, LidAction::Insert(0)).unwrap();
    board.move_lid(&discs, LidAction::Close).unwrap();

    // 4096-byte ring at 0x8000_1000..=0x8000_1FFF; two 2368-byte frames wrap at 0x2000 -> 0x1000.
    write_reg(&mut board, CD + 0x60, 0x8000_1000);
    write_reg(&mut board, CD + 0x64, 0x8000_1fff);
    write_reg(&mut board, CD + 0x68, 0x8000_1000);
    write_reg(
        &mut board,
        CD + 0x6c,
        u32::try_from(DEFAULT_DMA_FRAME_BYTES).unwrap(),
    );
    write_reg(&mut board, CD + 0x70, 2);
    write_reg(&mut board, CD + 0x74, IRQ_SEEK_FOUND);
    write_reg(&mut board, CD + 0x48, 0x00);
    write_reg(&mut board, CD + 0x4c, 0x02);
    write_reg(&mut board, CD + 0x50, 0x16); // frame 166 (LBA 16)
    write_reg(&mut board, CD + 0x44, (2 << 8) | CTRL_SEEK);

    let mut saw_mid_count_one = false;
    let mut total = 0_u64;
    let limit = SPIN_UP_TICKS + 4 * CD_SECTOR_1X_TICKS;
    while total < limit {
        let mut memory = Memory {
            ram: &mut ram,
            parallel: &rom,
            internal: &[],
        };
        let (spent, _) = board
            .advance_with_disc(&mut memory, &discs, u64::MAX)
            .unwrap();
        total += spent;
        if board.soc.read(CD + 0x70) == Some(1) {
            saw_mid_count_one = true;
            // After frame 1, count == 1 so IRQ_DMA_DONE must NOT have fired yet.
            assert_eq!(board.soc.read(CD + 0x78).unwrap() & IRQ_DMA_DONE, 0);
            assert_eq!(board.soc.vector(), 0);
        }
        if board.soc.vector() == 60 {
            break;
        }
    }
    assert!(saw_mid_count_one, "never observed P_CD_FRAME_CNT == 1");
    assert_eq!(board.soc.read(CD + 0x70), Some(0));
    assert_eq!(board.soc.vector(), 60);
    assert_eq!(
        board.soc.read_bus(CD + 0x78).unwrap() & IRQ_DMA_DONE,
        IRQ_DMA_DONE
    );
    assert_eq!(board.soc.vector(), 0);

    // 2 * 2368 = 4736 bytes into 4096-byte ring => final WRITE_PTR = 0x8000_1000 + 640 = 0x8000_1280.
    assert_eq!(board.soc.read(CD + 0x68), Some(0x8000_1280));
    // Guard bytes outside the ring remain untouched.
    assert_eq!(ram[0x0fff], 0xcc);
    assert_eq!(ram[0x2000], 0xcc);

    // Verify frame 2 (LBA 17, terminator) split cleanly across 0x1940..0x2000 and 0x1000..0x1280.
    let frame17 = discs.disc(0).unwrap().sector(167).unwrap();
    assert_eq!(&ram[0x1940..0x2000], &frame17.raw[..0x06c0]);
    assert_eq!(
        &ram[0x1000..0x1000 + (RAW_SECTOR_BYTES - 0x06c0)],
        &frame17.raw[0x06c0..]
    );
    assert_eq!(
        &ram[0x1000 + (RAW_SECTOR_BYTES - 0x06c0)..0x1280],
        &[0_u8; 16]
    );
}

fn mount_disc(board: &mut HyperScan, discs: &DiscSet) {
    board.move_lid(discs, LidAction::Open).unwrap();
    board.move_lid(discs, LidAction::Insert(0)).unwrap();
    board.move_lid(discs, LidAction::Close).unwrap();
}

fn step_ticks(board: &mut HyperScan, discs: &DiscSet, ram: &mut [u8], rom: &[u8], ticks: u64) {
    let mut remaining = ticks;
    while remaining > 0 {
        let mut memory = Memory {
            ram,
            parallel: rom,
            internal: &[],
        };
        let (spent, _) = board
            .advance_with_disc(&mut memory, discs, remaining)
            .unwrap();
        remaining -= spent;
    }
}

fn make_mixed_audio_disc() -> DiscSet {
    let mut sectors = Vec::with_capacity(170);
    let zero_block = [0_u8; 2048];
    for frame in 0..160_u32 {
        let (rel, idx) = if frame < 150 {
            (150 - frame, 0)
        } else {
            (frame - 150, 1)
        };
        sectors.push(build_mode1_sector(frame, rel, idx, &zero_block));
    }
    for frame in 160..170_u32 {
        let mut raw = [0_u8; RAW_SECTOR_BYTES];
        for sample in 0..(RAW_SECTOR_BYTES / 4) {
            let base = sample * 4;
            raw[base..base + 2].copy_from_slice(&12_000_i16.to_le_bytes());
            raw[base + 2..base + 4].copy_from_slice(&(-8_000_i16).to_le_bytes());
        }
        let subcode = pack_subq(0, 0x02, 0x01, frame - 160, frame);
        sectors.push(CdSector { raw, subcode });
    }
    let tracks = vec![
        CdTrack {
            start: 0,
            index_one: 150,
            data: true,
        },
        CdTrack {
            start: 160,
            index_one: 160,
            data: false,
        },
    ]
    .into_boxed_slice();
    let media = CdMedia::new(tracks, 170)
        .unwrap()
        .with_sectors(sectors.into_boxed_slice())
        .unwrap();
    DiscSet::new(vec![media].into_boxed_slice()).unwrap()
}

#[test]
fn lid_open_during_seek_aborts_and_reclose_recovers_with_leadin_toc() {
    let discs = make_synthetic_iso_disc();
    let mut rom = [0_u8; 4];
    emit(&mut rom, 0, SLEEP);
    let mut ram = vec![0x77_u8; 0x2000];
    let mut board = HyperScan::default();

    assert_eq!(
        board.move_lid(&discs, LidAction::Insert(0)),
        Err(LidError::Closed)
    );
    assert_eq!(
        board.move_lid(&discs, LidAction::Remove),
        Err(LidError::Closed)
    );
    board.move_lid(&discs, LidAction::Open).unwrap();
    assert_eq!(
        board.move_lid(&discs, LidAction::Insert(1)),
        Err(LidError::NoSuchDisc)
    );
    board.move_lid(&discs, LidAction::Insert(0)).unwrap();
    board.move_lid(&discs, LidAction::Close).unwrap();

    step_ticks(
        &mut board,
        &discs,
        &mut ram,
        &rom,
        SPIN_UP_TICKS + CD_SECTOR_1X_TICKS,
    );
    assert_eq!(board.cd_drive().phase(), DrivePhase::Tracking);
    assert_eq!(servo_read(&mut board, 0x34c), 0x40);
    assert_eq!(servo_read(&mut board, 0x341), 0x00);
    assert_eq!(servo_read(&mut board, 0x342), 0xa0);

    write_reg(&mut board, CD + 0x60, 0x8000_0000);
    write_reg(&mut board, CD + 0x64, 0x8000_1fff);
    write_reg(&mut board, CD + 0x68, 0x8000_0000);
    write_reg(
        &mut board,
        CD + 0x6c,
        u32::try_from(RAW_SECTOR_BYTES).unwrap(),
    );
    write_reg(&mut board, CD + 0x70, 1);
    write_reg(&mut board, CD + 0x48, 0x00);
    write_reg(&mut board, CD + 0x4c, 0x02);
    write_reg(&mut board, CD + 0x50, 0x16);
    write_reg(&mut board, CD + 0x44, (1 << 8) | CTRL_SEEK);

    step_ticks(&mut board, &discs, &mut ram, &rom, SEEK_BASE_TICKS / 2);
    assert!(matches!(
        board.cd_drive().phase(),
        DrivePhase::Seeking { .. }
    ));

    board.move_lid(&discs, LidAction::Open).unwrap();
    assert_eq!(board.cd_drive().phase(), DrivePhase::LidOpen);
    assert!(board.lid().is_open());
    assert_eq!(
        board.soc.read(CD + 0x54).unwrap() & STS_SEEK_LOST,
        STS_SEEK_LOST
    );
    assert_eq!(
        board.soc.read_bus(CD + 0x78),
        Some(IRQ_LID_OPEN | IRQ_ERROR)
    );
    assert_eq!(servo_read(&mut board, 0x34c), 0x00);
    servo_write(&mut board, 0x030, 0);
    assert_eq!(servo_read(&mut board, 0x07d), 0);
    assert!(ram.iter().all(|&b| b == 0x77));

    board.move_lid(&discs, LidAction::Close).unwrap();
    write_reg(&mut board, CD + 0x54, STS_SEEK_LOST);
    write_reg(&mut board, CD + 0x70, 1);
    write_reg(&mut board, CD + 0x44, (1 << 8) | CTRL_SEEK);
    let mut done = false;
    let mut ticks = 0_u64;
    while ticks < SPIN_UP_TICKS + 3 * CD_SECTOR_1X_TICKS {
        let mut memory = Memory {
            ram: &mut ram,
            parallel: &rom,
            internal: &[],
        };
        let (spent, _) = board
            .advance_with_disc(&mut memory, &discs, u64::MAX)
            .unwrap();
        ticks += spent;
        if board.soc.read(CD + 0x78).unwrap() & IRQ_DMA_DONE != 0 {
            done = true;
            break;
        }
    }
    assert!(done, "seek did not recover after re-closing lid");
    assert_eq!(&ram[17..22], b"CD001");
}

#[test]
fn cdda_track_dma_and_44100hz_to_48khz_audio_playback() {
    let discs = make_mixed_audio_disc();
    let mut rom = [0_u8; 4];
    emit(&mut rom, 0, SLEEP);
    let mut ram = vec![0_u8; 0x2000];
    let mut board = HyperScan::default();
    mount_disc(&mut board, &discs);

    write_reg(&mut board, CD + 0x40, CFG_NO_SYNC_CDDA | CFG_DESCRAMBLE_RAW);
    write_reg(&mut board, CD + 0x60, 0x8000_0000);
    write_reg(&mut board, CD + 0x64, 0x8000_1fff);
    write_reg(&mut board, CD + 0x68, 0x8000_0000);
    write_reg(&mut board, CD + 0x6c, 0);
    write_reg(&mut board, CD + 0x70, 1);
    write_reg(&mut board, CD + 0x48, 0x00);
    write_reg(&mut board, CD + 0x4c, 0x02);
    write_reg(&mut board, CD + 0x50, 0x10);
    write_reg(&mut board, CD + 0x44, CTRL_SEEK);

    let mut cdda_audio_seen = None;
    let mut total = 0_u64;
    while total < SPIN_UP_TICKS + 2 * CD_SECTOR_1X_TICKS {
        let mut memory = Memory {
            ram: &mut ram,
            parallel: &rom,
            internal: &[],
        };
        let (spent, event) = board
            .advance_with_disc(&mut memory, &discs, u64::MAX)
            .unwrap();
        total += spent;
        if event
            .audio
            .is_some_and(|(_, pair)| pair == [12_000, -8_000])
        {
            cdda_audio_seen = Some([12_000, -8_000]);
            break;
        }
    }
    assert_eq!(cdda_audio_seen, Some([12_000, -8_000]));
    assert_eq!(board.soc.read(CD + 0x54).unwrap() & STS_CRC_ERR, 0);
    assert_eq!(i16::from_le_bytes([ram[0], ram[1]]), 12_000);
    assert_eq!(i16::from_le_bytes([ram[2], ram[3]]), -8_000);

    board.move_lid(&discs, LidAction::Open).unwrap();
    let mut silent_pairs = 0;
    let mut after_open = 0_u64;
    while after_open < 3 * AUDIO_PERIOD {
        let mut memory = Memory {
            ram: &mut ram,
            parallel: &rom,
            internal: &[],
        };
        let (spent, event) = board
            .advance_with_disc(&mut memory, &discs, u64::MAX)
            .unwrap();
        after_open += spent;
        if event.audio.is_some_and(|(_, pair)| pair == [0, 0]) {
            silent_pairs += 1;
        }
    }
    assert!(silent_pairs >= 2, "CD-DA did not silence after lid open");
}

#[test]
fn audio_track_read_in_cdrom_mode_flags_crc_error() {
    let discs = make_mixed_audio_disc();
    let mut rom = [0_u8; 4];
    emit(&mut rom, 0, SLEEP);
    let mut ram = vec![0_u8; 0x2000];
    let mut board = HyperScan::default();
    mount_disc(&mut board, &discs);

    write_reg(&mut board, CD + 0x60, 0x8000_0000);
    write_reg(&mut board, CD + 0x64, 0x8000_1fff);
    write_reg(&mut board, CD + 0x68, 0x8000_0000);
    write_reg(
        &mut board,
        CD + 0x6c,
        u32::try_from(RAW_SECTOR_BYTES).unwrap(),
    );
    write_reg(&mut board, CD + 0x40, 0);
    write_reg(&mut board, CD + 0x48, 0x00);
    write_reg(&mut board, CD + 0x4c, 0x02);
    write_reg(&mut board, CD + 0x50, 0x10);
    write_reg(&mut board, CD + 0x44, (1 << 8) | CTRL_SEEK);

    let mut err_seen = false;
    let mut ticks = 0_u64;
    while ticks < SPIN_UP_TICKS + 3 * CD_SECTOR_1X_TICKS {
        let mut memory = Memory {
            ram: &mut ram,
            parallel: &rom,
            internal: &[],
        };
        let (spent, _) = board
            .advance_with_disc(&mut memory, &discs, u64::MAX)
            .unwrap();
        ticks += spent;
        if board.soc.read(CD + 0x54).unwrap() & STS_CRC_ERR != 0 {
            err_seen = true;
            break;
        }
    }
    assert!(err_seen, "audio track in data mode must flag CRC_ERR");
    assert_eq!(
        board.soc.read_bus(CD + 0x78).unwrap() & IRQ_ERROR,
        IRQ_ERROR
    );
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
                reason: String::from("simulated host read fault"),
            });
        }
        let sector = build_mode1_sector(frame, frame.saturating_sub(150), 1, &[0; 2048]);
        out.raw = sector.raw;
        out.subcode = sector.subcode;
        out.kind = SectorKind::Mode1;
        Ok(())
    }
}

#[test]
fn damaged_mode1_sector_sets_crc_error_without_media_fault() {
    let mut rom = [0_u8; 4];
    emit(&mut rom, 0, SLEEP);
    let mut ram = vec![0_u8; 0x2000];

    let mut sectors = Vec::with_capacity(170);
    let zero_block = [0_u8; 2048];
    for frame in 0..170_u32 {
        let mut s = build_mode1_sector(
            frame,
            frame.abs_diff(150),
            u8::from(frame >= 150),
            &zero_block,
        );
        if frame == 166 {
            s.raw[100] ^= 0x01; // corrupt user data -> bad EDC
        }
        sectors.push(s);
    }
    let damaged_media = CdMedia::new(
        vec![CdTrack {
            start: 0,
            index_one: 150,
            data: true,
        }]
        .into_boxed_slice(),
        170,
    )
    .unwrap()
    .with_sectors(sectors.into_boxed_slice())
    .unwrap();
    let damaged_discs = DiscSet::new(vec![damaged_media].into_boxed_slice()).unwrap();

    let mut board = HyperScan::default();
    board.move_lid(&damaged_discs, LidAction::Open).unwrap();
    board
        .move_lid(&damaged_discs, LidAction::Insert(0))
        .unwrap();
    board.move_lid(&damaged_discs, LidAction::Close).unwrap();
    write_reg(&mut board, CD + 0x60, 0x8000_0000);
    write_reg(&mut board, CD + 0x64, 0x8000_1fff);
    write_reg(&mut board, CD + 0x68, 0x8000_0000);
    write_reg(
        &mut board,
        CD + 0x6c,
        u32::try_from(RAW_SECTOR_BYTES).unwrap(),
    );
    write_reg(&mut board, CD + 0x70, 1);
    write_reg(&mut board, CD + 0x48, 0x00);
    write_reg(&mut board, CD + 0x4c, 0x02);
    write_reg(&mut board, CD + 0x50, 0x16);
    write_reg(&mut board, CD + 0x44, (1 << 8) | CTRL_SEEK);

    let mut saw_crc_err = false;
    let mut ticks = 0_u64;
    while ticks < SPIN_UP_TICKS + 3 * CD_SECTOR_1X_TICKS {
        let mut memory = Memory {
            ram: &mut ram,
            parallel: &rom,
            internal: &[],
        };
        let (spent, _) = board
            .advance_with_disc(&mut memory, &damaged_discs, u64::MAX)
            .unwrap();
        ticks += spent;
        if board.soc.read(CD + 0x54).unwrap() & STS_CRC_ERR != 0 {
            saw_crc_err = true;
            break;
        }
    }
    assert!(saw_crc_err);
    assert_eq!(
        board.soc.read(CD + 0x54).unwrap() & (STS_CRC_ERR | STS_LAST_ERR),
        STS_CRC_ERR | STS_LAST_ERR
    );
    assert_eq!(
        board.soc.read_bus(CD + 0x78).unwrap() & IRQ_ERROR,
        IRQ_ERROR
    );
}

#[test]
fn cd_dma_oob_bus_fault_flags_last_err_and_irq_error() {
    let mut rom = [0_u8; 4];
    emit(&mut rom, 0, SLEEP);
    let mut ram = vec![0_u8; 0x2000];
    let good_discs = make_synthetic_iso_disc();

    let mut board = HyperScan::default();
    board.set_waits(3);
    mount_disc(&mut board, &good_discs);
    write_reg(&mut board, CD + 0x60, 0x8100_0000);
    write_reg(&mut board, CD + 0x64, 0x8100_0fff);
    write_reg(&mut board, CD + 0x68, 0x8100_0000);
    write_reg(&mut board, CD + 0x6c, 16);
    write_reg(&mut board, CD + 0x48, 0x00);
    write_reg(&mut board, CD + 0x4c, 0x02);
    write_reg(&mut board, CD + 0x50, 0x16);
    write_reg(&mut board, CD + 0x44, (1 << 8) | CTRL_SEEK);

    let mut bus_error_seen = false;
    let mut ticks = 0_u64;
    while ticks < SPIN_UP_TICKS + 3 * CD_SECTOR_1X_TICKS {
        let mut memory = Memory {
            ram: &mut ram,
            parallel: &rom,
            internal: &[],
        };
        let (spent, event) = board
            .advance_with_disc(&mut memory, &good_discs, u64::MAX)
            .unwrap();
        ticks += spent;
        if matches!(
            event.beat,
            Some(Beat {
                master: Master::Cd,
                reply: Reply::Error,
                ..
            })
        ) {
            bus_error_seen = true;
            break;
        }
    }
    assert!(bus_error_seen);
    assert_eq!(
        board.soc.read(CD + 0x54).unwrap() & STS_LAST_ERR,
        STS_LAST_ERR
    );
    assert_eq!(
        board.soc.read_bus(CD + 0x78).unwrap() & IRQ_ERROR,
        IRQ_ERROR
    );
}

#[test]
fn cd_clock_pause_stalls_and_reset_cancels_held_cd_grant() {
    let mut rom = [0_u8; 4];
    emit(&mut rom, 0, SLEEP);
    let mut ram = vec![0_u8; 0x2000];
    let good_discs = make_synthetic_iso_disc();

    let mut board = HyperScan::default();
    board.set_waits(3);
    mount_disc(&mut board, &good_discs);
    write_reg(&mut board, CD + 0x60, 0x8000_0000);
    write_reg(&mut board, CD + 0x64, 0x8000_0fff);
    write_reg(&mut board, CD + 0x68, 0x8000_0000);
    write_reg(&mut board, CD + 0x6c, 64);
    write_reg(&mut board, CD + 0x48, 0x00);
    write_reg(&mut board, CD + 0x4c, 0x02);
    write_reg(&mut board, CD + 0x50, 0x16);
    write_reg(&mut board, CD + 0x44, (1 << 8) | CTRL_SEEK);

    let mut held_cd = false;
    let mut ticks = 0_u64;
    while ticks < SPIN_UP_TICKS + 3 * CD_SECTOR_1X_TICKS {
        let mut memory = Memory {
            ram: &mut ram,
            parallel: &rom,
            internal: &[],
        };
        let (spent, _) = board
            .advance_with_disc(&mut memory, &good_discs, u64::MAX)
            .unwrap();
        ticks += spent;
        if board
            .arbiter
            .held
            .is_some_and(|grant| grant.master == Master::Cd)
        {
            held_cd = true;
            break;
        }
    }
    assert!(held_cd);
    write_reg(&mut board, CLOCK + 0x44, 2);
    for _ in 0..16 {
        let mut memory = Memory {
            ram: &mut ram,
            parallel: &rom,
            internal: &[],
        };
        let (_, event) = board
            .advance_with_disc(&mut memory, &good_discs, u64::MAX)
            .unwrap();
        assert!(event.beat.is_none_or(|b| b.master != Master::Cd));
    }
    assert_eq!(board.arbiter.held.unwrap().master, Master::Cd);
    write_reg(&mut board, CLOCK + 0x44, 0);
    for _ in 0..16 {
        let mut memory = Memory {
            ram: &mut ram,
            parallel: &rom,
            internal: &[],
        };
        let (_, event) = board
            .advance_with_disc(&mut memory, &good_discs, u64::MAX)
            .unwrap();
        assert!(event.beat.is_none_or(|b| b.master != Master::Cd));
    }
    assert!(
        board
            .arbiter
            .held
            .is_none_or(|grant| grant.master != Master::Cd)
    );
}

#[test]
fn host_frame_source_media_fault_propagates_without_guest_data() {
    let mut rom = [0_u8; 4];
    emit(&mut rom, 0, SLEEP);
    let mut ram = vec![0_u8; 0x2000];

    let source: Arc<dyn FrameSource> = Arc::new(FaultingSource { fault_frame: 166 });
    let fault_media = CdMedia::new(
        vec![CdTrack {
            start: 0,
            index_one: 150,
            data: true,
        }]
        .into_boxed_slice(),
        170,
    )
    .unwrap()
    .with_frame_source(source)
    .unwrap();
    let fault_discs = DiscSet::new(vec![fault_media].into_boxed_slice()).unwrap();

    let mut board = HyperScan::default();
    board.move_lid(&fault_discs, LidAction::Open).unwrap();
    board.move_lid(&fault_discs, LidAction::Insert(0)).unwrap();
    board.move_lid(&fault_discs, LidAction::Close).unwrap();
    write_reg(&mut board, CD + 0x60, 0x8000_0000);
    write_reg(&mut board, CD + 0x64, 0x8000_1fff);
    write_reg(&mut board, CD + 0x68, 0x8000_0000);
    write_reg(&mut board, CD + 0x6c, 16);
    write_reg(&mut board, CD + 0x48, 0x00);
    write_reg(&mut board, CD + 0x4c, 0x02);
    write_reg(&mut board, CD + 0x50, 0x16); // frame 166
    write_reg(&mut board, CD + 0x44, (1 << 8) | CTRL_SEEK);

    let mut media_fault = None;
    let mut ticks = 0_u64;
    while ticks < SPIN_UP_TICKS + 3 * CD_SECTOR_1X_TICKS {
        let mut memory = Memory {
            ram: &mut ram,
            parallel: &rom,
            internal: &[],
        };
        match board.advance_with_disc(&mut memory, &fault_discs, u64::MAX) {
            Ok((spent, _)) => ticks += spent,
            Err(fault) => {
                media_fault = Some(fault);
                break;
            }
        }
    }
    let fault = media_fault.expect("expected host MediaFault on frame 166");
    assert_eq!(fault.frame, 166);
    assert_eq!(fault.code, 5);
}

#[test]
fn redundant_lid_close_while_tracking_is_noop() {
    let discs = make_synthetic_iso_disc();
    let mut rom = [0_u8; 4];
    emit(&mut rom, 0, SLEEP);
    let mut ram = vec![0_u8; 0x2000];
    let mut board = HyperScan::default();
    mount_disc(&mut board, &discs);

    // Seek to LBA 16 so the head is tracking inside the program area with valid Q.
    write_reg(&mut board, CD + 0x60, 0x8000_0000);
    write_reg(&mut board, CD + 0x64, 0x8000_1fff);
    write_reg(&mut board, CD + 0x68, 0x8000_0000);
    write_reg(&mut board, CD + 0x6c, 16);
    write_reg(&mut board, CD + 0x48, 0x00);
    write_reg(&mut board, CD + 0x4c, 0x02);
    write_reg(&mut board, CD + 0x50, 0x16);
    write_reg(&mut board, CD + 0x44, (1 << 8) | CTRL_SEEK);
    step_ticks(
        &mut board,
        &discs,
        &mut ram,
        &rom,
        SPIN_UP_TICKS + SEEK_BASE_TICKS + 100_000,
    );

    assert_eq!(board.cd_drive().phase(), DrivePhase::Tracking);
    let head_before = board.cd_drive().head_position();
    let q_ready_before = servo_read(&mut board, 0x34c);
    let q_frame_before = servo_read(&mut board, 0x349);
    assert_eq!(q_ready_before, 0x40);
    assert_eq!(q_frame_before, 0x16);

    // Closing an already-closed lid must be a strict no-op (B1 regression).
    board.move_lid(&discs, LidAction::Close).unwrap();
    board.move_lid(&discs, LidAction::Close).unwrap();
    assert_eq!(board.cd_drive().phase(), DrivePhase::Tracking);
    assert_eq!(board.cd_drive().head_position(), head_before);
    assert_eq!(servo_read(&mut board, 0x34c), q_ready_before);
    assert_eq!(servo_read(&mut board, 0x349), q_frame_before);
}

#[test]
fn lid_open_during_active_dma_cancels_grant_and_preserves_remaining_ram() {
    let discs = make_synthetic_iso_disc();
    let mut rom = [0_u8; 4];
    emit(&mut rom, 0, SLEEP);
    let mut ram = vec![0x99_u8; 0x2000];
    let mut board = HyperScan::default();
    board.set_waits(3);
    mount_disc(&mut board, &discs);

    write_reg(&mut board, CD + 0x60, 0x8000_0000);
    write_reg(&mut board, CD + 0x64, 0x8000_1fff);
    write_reg(&mut board, CD + 0x68, 0x8000_0000);
    write_reg(
        &mut board,
        CD + 0x6c,
        u32::try_from(RAW_SECTOR_BYTES).unwrap(),
    );
    write_reg(&mut board, CD + 0x70, 1);
    write_reg(&mut board, CD + 0x48, 0x00);
    write_reg(&mut board, CD + 0x4c, 0x02);
    write_reg(&mut board, CD + 0x50, 0x16);
    write_reg(&mut board, CD + 0x44, (1 << 8) | CTRL_SEEK);

    let mut held_cd = false;
    let mut ticks = 0_u64;
    while ticks < SPIN_UP_TICKS + 3 * CD_SECTOR_1X_TICKS {
        let mut memory = Memory {
            ram: &mut ram,
            parallel: &rom,
            internal: &[],
        };
        let (spent, _) = board
            .advance_with_disc(&mut memory, &discs, u64::MAX)
            .unwrap();
        ticks += spent;
        if board
            .arbiter
            .held
            .is_some_and(|grant| grant.master == Master::Cd)
        {
            held_cd = true;
            break;
        }
    }
    assert!(held_cd);

    board.move_lid(&discs, LidAction::Open).unwrap();
    assert_eq!(
        board.soc.read_bus(CD + 0x78).unwrap() & (IRQ_LID_OPEN | IRQ_ERROR),
        IRQ_LID_OPEN | IRQ_ERROR
    );
    for _ in 0..16 {
        let mut memory = Memory {
            ram: &mut ram,
            parallel: &rom,
            internal: &[],
        };
        let (_, event) = board
            .advance_with_disc(&mut memory, &discs, u64::MAX)
            .unwrap();
        assert!(event.beat.is_none_or(|b| b.master != Master::Cd));
    }
    assert!(
        board
            .arbiter
            .held
            .is_none_or(|grant| grant.master != Master::Cd)
    );
    assert!(ram[256..RAW_SECTOR_BYTES].iter().all(|&b| b == 0x99));
}

#[test]
fn cd_clock_resume_retires_grant_and_speed_skip_receive_resync_on_reset() {
    let discs = make_synthetic_iso_disc();
    let mut rom = [0_u8; 4];
    emit(&mut rom, 0, SLEEP);
    let mut ram = vec![0_u8; 0x2000];
    let mut board = HyperScan::default();
    board.set_waits(2);
    mount_disc(&mut board, &discs);
    step_ticks(&mut board, &discs, &mut ram, &rom, SPIN_UP_TICKS + 10_000);

    // Exercise SetSpeed(4), Skip(+7666 -> frame 166), and Receive on CdDrive.
    servo_write(&mut board, 0x020, 2); // 4x
    servo_write(&mut board, 0x19a, 0x1d);
    servo_write(&mut board, 0x29a, 0xf2); // 0x1df2 = 7666 (7500 lead-in + 166)
    servo_write(&mut board, 0x013, 0x01); // skip forward
    write_reg(&mut board, CD + 0x60, 0x8000_0000);
    write_reg(&mut board, CD + 0x64, 0x8000_1fff);
    write_reg(&mut board, CD + 0x68, 0x8000_0000);
    write_reg(&mut board, CD + 0x6c, 32);
    write_reg(&mut board, CD + 0x44, CTRL_RECEIVE);

    let mut held_cd = false;
    let mut ticks = 0_u64;
    while ticks < CD_SECTOR_1X_TICKS {
        let mut memory = Memory {
            ram: &mut ram,
            parallel: &rom,
            internal: &[],
        };
        let (spent, _) = board
            .advance_with_disc(&mut memory, &discs, u64::MAX)
            .unwrap();
        ticks += spent;
        if board
            .arbiter
            .held
            .is_some_and(|grant| grant.master == Master::Cd)
        {
            held_cd = true;
            break;
        }
    }
    assert!(held_cd);
    assert_eq!(board.cd_drive().speed(), 4);

    // Pause CD clock, then resume and verify the stalled Master::Cd beat retires.
    write_reg(&mut board, CLOCK + 0x44, 2);
    step_ticks(&mut board, &discs, &mut ram, &rom, 20_000);
    assert_eq!(board.arbiter.held.unwrap().master, Master::Cd);
    write_reg(&mut board, CLOCK + 0x44, 3);
    let mut retired = false;
    for _ in 0..32 {
        let mut memory = Memory {
            ram: &mut ram,
            parallel: &rom,
            internal: &[],
        };
        if let Some(Beat {
            master: Master::Cd,
            reply: Reply::Ready(_),
            ..
        }) = board
            .advance_with_disc(&mut memory, &discs, u64::MAX)
            .unwrap()
            .1
            .beat
        {
            retired = true;
            break;
        }
    }
    assert!(retired, "resumed CD clock did not retire stalled beat");

    // Resetting CLOCK + 0x44 resyncs CdDrive speed back to 1x.
    write_reg(&mut board, CLOCK + 0x44, 0);
    step_ticks(&mut board, &discs, &mut ram, &rom, 4_704);
    assert_eq!(board.cd_drive().speed(), 1);
}

#[test]
fn cdda_silences_on_stop_and_pause() {
    let discs = make_mixed_audio_disc();
    let mut rom = [0_u8; 4];
    emit(&mut rom, 0, SLEEP);
    let mut ram = vec![0_u8; 0x2000];
    let mut board = HyperScan::default();
    mount_disc(&mut board, &discs);

    write_reg(&mut board, CD + 0x40, CFG_NO_SYNC_CDDA | CFG_DESCRAMBLE_RAW);
    write_reg(&mut board, CD + 0x60, 0x8000_0000);
    write_reg(&mut board, CD + 0x64, 0x8000_1fff);
    write_reg(&mut board, CD + 0x68, 0x8000_0000);
    write_reg(&mut board, CD + 0x6c, 0);
    write_reg(&mut board, CD + 0x48, 0x00);
    write_reg(&mut board, CD + 0x4c, 0x02);
    write_reg(&mut board, CD + 0x50, 0x10);
    write_reg(&mut board, CD + 0x44, CTRL_SEEK);
    step_ticks(
        &mut board,
        &discs,
        &mut ram,
        &rom,
        SPIN_UP_TICKS + SEEK_BASE_TICKS + 4 * AUDIO_PERIOD,
    );
    assert_eq!(board.cd_drive().audio_output(), [12_000, -8_000]);

    // STOP silences CD-DA immediately.
    write_reg(&mut board, CD + 0x44, CTRL_STOP);
    step_ticks(&mut board, &discs, &mut ram, &rom, 4_704);
    assert_eq!(board.cd_drive().audio_output(), [0, 0]);

    // Restart CD-DA and verify PAUSE silences after sector boundary.
    write_reg(&mut board, CD + 0x44, CTRL_SEEK);
    step_ticks(
        &mut board,
        &discs,
        &mut ram,
        &rom,
        SEEK_BASE_TICKS + 4 * AUDIO_PERIOD,
    );
    assert_eq!(board.cd_drive().audio_output(), [12_000, -8_000]);
    write_reg(&mut board, CD + 0x44, CTRL_PAUSE);
    step_ticks(&mut board, &discs, &mut ram, &rom, 4_704);
    assert_eq!(board.cd_drive().audio_output(), [0, 0]);
}

#[test]
fn tick_with_disc_matches_advance_with_disc_and_system_reset_keeps_lid() {
    let discs = make_synthetic_iso_disc();
    let mut rom = [0_u8; 4];
    emit(&mut rom, 0, SLEEP);
    let mut ram_a = vec![0_u8; 0x2000];
    let mut board_a = HyperScan::default();
    mount_disc(&mut board_a, &discs);

    write_reg(&mut board_a, CD + 0x60, 0x8000_0000);
    write_reg(&mut board_a, CD + 0x64, 0x8000_1fff);
    write_reg(&mut board_a, CD + 0x68, 0x8000_0000);
    write_reg(&mut board_a, CD + 0x6c, 64);
    write_reg(&mut board_a, CD + 0x70, 1);
    write_reg(&mut board_a, CD + 0x48, 0x00);
    write_reg(&mut board_a, CD + 0x4c, 0x02);
    write_reg(&mut board_a, CD + 0x50, 0x16);
    write_reg(&mut board_a, CD + 0x44, (1 << 8) | CTRL_SEEK);

    // Advance to 50 ticks before the seek lands, then clone and compare single-tick
    // execution against irregular advance_with_disc cuts across seek landing + DMA drain.
    let pre = SPIN_UP_TICKS + SEEK_BASE_TICKS - 50;
    step_ticks(&mut board_a, &discs, &mut ram_a, &rom, pre);
    let mut board_b = board_a.clone();
    let mut ram_b = ram_a.clone();

    let window = 60_000_u64;
    for _ in 0..window {
        let mut memory = Memory {
            ram: &mut ram_a,
            parallel: &rom,
            internal: &[],
        };
        let _ = board_a.tick_with_disc(&mut memory, &discs).unwrap();
    }
    let mut remaining = window;
    for &cut in [17_u64, 1, 1_176, 4_703, 9_999].iter().cycle() {
        let mut budget = cut.min(remaining);
        while budget > 0 {
            let mut memory = Memory {
                ram: &mut ram_b,
                parallel: &rom,
                internal: &[],
            };
            let (spent, _) = board_b
                .advance_with_disc(&mut memory, &discs, budget)
                .unwrap();
            budget -= spent;
            remaining -= spent;
        }
        if remaining == 0 {
            break;
        }
    }
    assert_eq!(board_a, board_b);
    assert_eq!(ram_a, ram_b);
    assert_eq!(board_a.soc.read(CD + 0x68), Some(0x8000_0040));

    // System reset resets CD registers while preserving the closed lid and seated disc.
    write_reg(&mut board_a, CLOCK, 0x47);
    let mut memory = Memory {
        ram: &mut ram_a,
        parallel: &rom,
        internal: &[],
    };
    let ev = board_a.tick_with_disc(&mut memory, &discs).unwrap();
    assert_eq!(ev.reset, Reset::System);
    assert!(!board_a.lid().is_open());
    assert_eq!(board_a.lid().disc(), Some(0));
    assert_eq!(board_a.cd_drive().phase(), DrivePhase::Tracking);
    assert_eq!(servo_read(&mut board_a, 0x079), 0xe3);
}
