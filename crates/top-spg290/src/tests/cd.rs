// SPDX-License-Identifier: MPL-2.0
//! Isolated SPG290A CD servo 8051 bridge, CDDSP framing and ring-buffer CD DMA
//! unit tests using synthetic sector arrivals (zero media dependency).
//!
//! Confidence tags (per `docs/process/CLEAN-ROOM.md` and `top_spg290::cd` Q5):
//! - Register map `+0x00..=+0x70`, `P_CDS_CONF`, `P_CD_IRQEN`/`P_CD_IRQSTS`
//!   mask and read-to-clear semantics, 2368-byte frame size: `official`
//!   (SPG290 Register Guide v1.0 pp. 41, 169, 288–293).
//! - 8051 servo command IDs (`0x013..=0x509`), `P_IF51_CONTROL` ready=0
//!   polarity and unarmed per-frame IRQ: `single-source` (MAME/Flick).
//! - `+0x74`/`+0x78` IRQ register offsets and 16-byte extra tail contents:
//!   `unknown` (provisional Q5).

use alloc::vec;

use crate::cd::{
    CD, CFG_NO_SYNC_CDDA, CFG_SPECIAL_CRC, CTRL_PAUSE, CTRL_RECEIVE, CTRL_RESET, CTRL_SEEK,
    CTRL_STOP, DEFAULT_DMA_FRAME_BYTES, DriveStatus, IRQ_DMA_DONE, IRQ_ERROR, IRQ_LID_OPEN,
    IRQ_SEEK_FOUND, RAW_SECTOR_BYTES, STS_CRC_ERR, STS_LAST_ERR, STS_OVERFLOW, STS_SEEK_FOUND,
    STS_SEEK_LOST, SectorArrival, SectorError, ServoCommand, decode_bcd_msf,
};
use crate::video::MIU;
use crate::{CLOCK, IRQ, Reset, Spg290};

const REFERENCE_TICKS: u64 = 4_704;

fn write(soc: &mut Spg290, address: u32, value: u32) {
    assert!(soc.write(address, value, u32::MAX));
}

fn servo_write(soc: &mut Spg290, addr: u16, data: u8) {
    write(soc, CD + 0x04, u32::from(addr));
    write(soc, CD + 0x08, u32::from(data));
    write(soc, CD + 0x0c, 0);
}

fn servo_read(soc: &mut Spg290, addr: u16) -> u8 {
    write(soc, CD + 0x04, u32::from(addr));
    write(soc, CD + 0x0c, 1);
    u8::try_from(soc.read(CD + 0x08).unwrap()).unwrap()
}

fn mode1_edc(bytes: &[u8]) -> u32 {
    let mut crc = 0_u32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xd801_8001 & 0_u32.wrapping_sub(crc & 1));
        }
    }
    crc
}

fn to_bcd(value: u32) -> u8 {
    let hi = u8::try_from(value / 10).unwrap();
    let lo = u8::try_from(value % 10).unwrap();
    (hi << 4) | lo
}

fn make_mode1_sector(abs_frame: u32, fill: u8) -> [u8; RAW_SECTOR_BYTES] {
    let mut raw = [0_u8; RAW_SECTOR_BYTES];
    raw[0] = 0x00;
    raw[1..11].fill(0xff);
    raw[11] = 0x00;
    raw[12] = to_bcd(abs_frame / 4_500);
    raw[13] = to_bcd((abs_frame / 75) % 60);
    raw[14] = to_bcd(abs_frame % 75);
    raw[15] = 0x01;
    for (i, byte) in raw[16..2064].iter_mut().enumerate() {
        *byte = fill.wrapping_add(u8::try_from(i & 0xff).unwrap());
    }
    let edc = mode1_edc(&raw[..2064]);
    raw[2064..2068].copy_from_slice(&edc.to_le_bytes());
    raw
}

fn make_subq(abs_frame: u32, track: u8, index: u8, data: bool) -> [u8; 12] {
    let rel = abs_frame.saturating_sub(150);
    let mut q = [0_u8; 12];
    q[0] = if data { 0x41 } else { 0x01 };
    q[1] = track;
    q[2] = index;
    q[3] = to_bcd(rel / 4_500);
    q[4] = to_bcd((rel / 75) % 60);
    q[5] = to_bcd(rel % 75);
    q[6] = 0;
    q[7] = to_bcd(abs_frame / 4_500);
    q[8] = to_bcd((abs_frame / 75) % 60);
    q[9] = to_bcd(abs_frame % 75);
    q
}

fn drain_cd_dma(soc: &mut Spg290, ram: &mut [u8]) -> usize {
    let mut beats = 0;
    while let Some(req) = soc.cd_request() {
        assert!(soc.cd_owns(req));
        let off = usize::try_from(req.address).unwrap();
        let old = u32::from_le_bytes([ram[off], ram[off + 1], ram[off + 2], ram[off + 3]]);
        let merged = (old & !req.mask) | (req.data & req.mask);
        ram[off..off + 4].copy_from_slice(&merged.to_le_bytes());
        soc.cd_reply(req, true);
        beats += 1;
    }
    beats
}

#[test]
fn if51_bridge_async_busy_dsp_ram_and_deterministic_lfsr() {
    let mut soc = Spg290::default();
    soc.set_cd_drive_status(DriveStatus {
        lid_open: false,
        disc_present: true,
        seeking: false,
        ready: true,
    });

    // Immediate commands when P_IF51_CONFIG == 0.
    assert_eq!(servo_read(&mut soc, 0x079), 0xe3);
    assert_eq!(servo_read(&mut soc, 0x07b), 0x06);
    assert_eq!(servo_read(&mut soc, 0x082), 0x04);
    assert_eq!(servo_read(&mut soc, 0x41f), 0xff);
    assert_eq!(servo_read(&mut soc, 0x506), 0x04);

    // Disc ID (0x030) and DSP version (0x032).
    servo_write(&mut soc, 0x030, 0x00);
    assert_eq!(servo_read(&mut soc, 0x07c), 0x00);
    assert_eq!(servo_read(&mut soc, 0x07d), 100);
    servo_write(&mut soc, 0x030, 0x13);
    assert_eq!(servo_read(&mut soc, 0x07d), 8);
    servo_write(&mut soc, 0x032, 0x00);
    assert_eq!(servo_read(&mut soc, 0x07c), 0x01);
    assert_eq!(servo_read(&mut soc, 0x07d), 0x02);

    // 24-bit DSP program upload and readback via 0x500..=0x509.
    servo_write(&mut soc, 0x500, 0x12);
    servo_write(&mut soc, 0x501, 0x34);
    servo_write(&mut soc, 0x502, 0xab);
    servo_write(&mut soc, 0x503, 0xcd);
    servo_write(&mut soc, 0x504, 0xef);
    servo_write(&mut soc, 0x505, 0x02);
    servo_write(&mut soc, 0x505, 0x03);
    assert_eq!(servo_read(&mut soc, 0x507), 0xab);
    assert_eq!(servo_read(&mut soc, 0x508), 0xcd);
    assert_eq!(servo_read(&mut soc, 0x509), 0xef);

    // Relative skip and speed commands.
    servo_write(&mut soc, 0x19a, 0x01);
    servo_write(&mut soc, 0x29a, 0x02); // skip = 0x0102 = 258
    servo_write(&mut soc, 0x013, 0x11); // backward skip
    assert_eq!(soc.take_cd_command(), Some(ServoCommand::Skip(-258)));
    servo_write(&mut soc, 0x013, 0x01); // forward skip
    assert_eq!(soc.take_cd_command(), Some(ServoCommand::Skip(258)));
    servo_write(&mut soc, 0x020, 0x03); // 8x
    assert_eq!(soc.cd_speed(), 8);
    assert_eq!(soc.take_cd_command(), Some(ServoCommand::SetSpeed(8)));

    // Deterministic LFSR noise at 0x083 matches across clones.
    let mut clone = soc.clone();
    let seq_a = [
        servo_read(&mut soc, 0x083),
        servo_read(&mut soc, 0x083),
        servo_read(&mut soc, 0x083),
    ];
    let seq_b = [
        servo_read(&mut clone, 0x083),
        servo_read(&mut clone, 0x083),
        servo_read(&mut clone, 0x083),
    ];
    assert_eq!(seq_a, seq_b);

    // Async 8051 timing when P_IF51_CONFIG = 0xFF (M=4 + N=8 + P=8 + Q=16 = 36 clocks).
    write(&mut soc, CD + 0x00, 0xff);
    write(&mut soc, CD + 0x04, 0x079);
    write(&mut soc, CD + 0x08, 0x00);
    write(&mut soc, CD + 0x0c, 1);
    assert_eq!(soc.read(CD + 0x0c), Some(1));
    assert_eq!(soc.read(CD + 0x08), Some(0));
    for _ in 0..35 {
        let mut remaining = REFERENCE_TICKS;
        while remaining > 0 {
            let (spent, edges) = soc.advance(remaining);
            assert_eq!(edges.reset, Reset::None);
            remaining -= spent;
        }
        assert_eq!(soc.read(CD + 0x0c), Some(1));
    }
    let mut remaining = REFERENCE_TICKS;
    while remaining > 0 {
        let (spent, _) = soc.advance(remaining);
        remaining -= spent;
    }
    assert_eq!(soc.read(CD + 0x0c), Some(0));
    assert_eq!(soc.read(CD + 0x08), Some(0xe3));
}

#[test]
fn programmed_frame_size_extra_bytes_and_canary_bounds() {
    let mut soc = Spg290::default();
    let mut ram = vec![0xa5_u8; 4096];

    // Official 2368-byte frame (2352 raw + 16 extra bytes) with explicit tail.
    write(&mut soc, CD + 0x60, 0xa000_0000);
    write(&mut soc, CD + 0x64, 0xa000_0fff);
    write(&mut soc, CD + 0x68, 0xa000_0000);
    write(
        &mut soc,
        CD + 0x6c,
        u32::try_from(DEFAULT_DMA_FRAME_BYTES).unwrap(),
    );
    write(&mut soc, CD + 0x70, 1);
    write(&mut soc, CD + 0x44, CTRL_RECEIVE);
    assert_eq!(soc.take_cd_command(), Some(ServoCommand::Receive));

    let raw = make_mode1_sector(166, 0x11);
    let extra = [
        0x10, 0x20, 0x30, 0x40, 0x50, 0x60, 0x70, 0x80, 0x90, 0xa0, 0xb0, 0xc0, 0xd0, 0xe0, 0xf0,
        0x01,
    ];
    soc.deliver_cd_sector(&SectorArrival {
        frame: Some(166),
        audio: false,
        subq: Some(make_subq(166, 1, 1, true)),
        data: Ok(raw),
        extra,
    });
    let beats = drain_cd_dma(&mut soc, &mut ram);
    assert_eq!(beats, DEFAULT_DMA_FRAME_BYTES / 4);
    assert_eq!(&ram[..RAW_SECTOR_BYTES], &raw[..]);
    assert_eq!(&ram[RAW_SECTOR_BYTES..DEFAULT_DMA_FRAME_BYTES], &extra[..]);
    assert_eq!(
        &ram[DEFAULT_DMA_FRAME_BYTES..DEFAULT_DMA_FRAME_BYTES + 4],
        &[0xa5; 4]
    );
    assert_eq!(soc.read(CD + 0x68), Some(0xa000_0940));

    // Default zero-filled extra tail overwrites 0xA5 canaries without inventing subcode.
    ram.fill(0xa5);
    write(&mut soc, CD + 0x68, 0xa000_0000);
    write(&mut soc, CD + 0x70, 1);
    soc.deliver_cd_sector(&SectorArrival {
        frame: Some(167),
        audio: false,
        subq: Some(make_subq(167, 1, 1, true)),
        data: Ok(make_mode1_sector(167, 0x22)),
        extra: [0; 16],
    });
    let _ = drain_cd_dma(&mut soc, &mut ram);
    assert_eq!(&ram[RAW_SECTOR_BYTES..DEFAULT_DMA_FRAME_BYTES], &[0_u8; 16]);
    assert_eq!(
        &ram[DEFAULT_DMA_FRAME_BYTES..DEFAULT_DMA_FRAME_BYTES + 4],
        &[0xa5; 4]
    );

    // Non-word-aligned programmed frame size (2051 bytes) preserves byte 2051 canary.
    ram.fill(0xa5);
    write(&mut soc, CD + 0x68, 0xa000_0000);
    write(&mut soc, CD + 0x6c, 2051);
    write(&mut soc, CD + 0x70, 1);
    let raw3 = make_mode1_sector(168, 0x33);
    soc.deliver_cd_sector(&SectorArrival {
        frame: Some(168),
        audio: false,
        subq: Some(make_subq(168, 1, 1, true)),
        data: Ok(raw3),
        extra: [0; 16],
    });
    let _ = drain_cd_dma(&mut soc, &mut ram);
    assert_eq!(&ram[..2051], &raw3[..2051]);
    assert_eq!(ram[2051], 0xa5);
    assert_eq!(soc.read(CD + 0x68), Some(0xa000_0803));
}

#[test]
fn ring_wrap_aligned_unaligned_and_invalid_bounds() {
    let mut soc = Spg290::default();
    let mut ram = vec![0xee_u8; 4096];

    // 1. Word-aligned 1024-byte ring at 0xA000_0400..=0xA000_07FF, starting near top.
    write(&mut soc, CD + 0x60, 0xa000_0400);
    write(&mut soc, CD + 0x64, 0xa000_07ff);
    write(&mut soc, CD + 0x68, 0xa000_07f0);
    write(&mut soc, CD + 0x6c, 32);
    write(&mut soc, CD + 0x70, 1);
    write(&mut soc, CD + 0x44, CTRL_RECEIVE);
    let _ = soc.take_cd_command();

    let raw = make_mode1_sector(150, 0x55);
    soc.deliver_cd_sector(&SectorArrival {
        frame: Some(150),
        audio: false,
        subq: Some(make_subq(150, 1, 1, true)),
        data: Ok(raw),
        extra: [0; 16],
    });
    let _ = drain_cd_dma(&mut soc, &mut ram);
    assert_eq!(&ram[0x07f0..0x0800], &raw[0..16]);
    assert_eq!(&ram[0x0400..0x0410], &raw[16..32]);
    assert_eq!(ram[0x03ff], 0xee);
    assert_eq!(ram[0x0800], 0xee);
    assert_eq!(soc.read(CD + 0x68), Some(0xa000_0410));

    // 2. Unaligned tight ring 0xA000_0101..=0xA000_0106 (6 bytes) receiving 10 bytes.
    ram.fill(0xee);
    write(&mut soc, CD + 0x60, 0xa000_0101);
    write(&mut soc, CD + 0x64, 0xa000_0106);
    write(&mut soc, CD + 0x68, 0xa000_0101);
    write(&mut soc, CD + 0x6c, 10);
    write(&mut soc, CD + 0x70, 1);
    soc.deliver_cd_sector(&SectorArrival {
        frame: Some(151),
        audio: false,
        subq: Some(make_subq(151, 1, 1, true)),
        data: Ok(raw),
        extra: [0; 16],
    });
    let _ = drain_cd_dma(&mut soc, &mut ram);
    // Bytes 0..6 wrote 0x101..=0x106; bytes 6..10 wrapped over 0x101..=0x104.
    assert_eq!(ram[0x0100], 0xee);
    assert_eq!(&ram[0x0101..0x0105], &raw[6..10]);
    assert_eq!(&ram[0x0105..0x0107], &raw[4..6]);
    assert_eq!(ram[0x0107], 0xee);
    assert_eq!(soc.read(CD + 0x68), Some(0xa000_0105));

    // 3. Invalid ring (TOP < BTM) reports LAST_ERR + IRQ_ERROR without emitting beats.
    let _ = soc.read_bus(CD + 0x78);
    write(&mut soc, CD + 0x60, 0xa000_0200);
    write(&mut soc, CD + 0x64, 0xa000_01ff);
    write(&mut soc, CD + 0x68, 0xa000_0200);
    write(&mut soc, CD + 0x6c, 16);
    soc.deliver_cd_sector(&SectorArrival {
        frame: Some(152),
        audio: false,
        subq: Some(make_subq(152, 1, 1, true)),
        data: Ok(raw),
        extra: [0; 16],
    });
    assert_eq!(soc.cd_request(), None);
    assert_eq!(soc.read(CD + 0x54).unwrap() & STS_LAST_ERR, STS_LAST_ERR);
    assert_eq!(soc.read_bus(CD + 0x78).unwrap() & IRQ_ERROR, IRQ_ERROR);
}

#[test]
fn count_irq_one_two_mask_and_read_to_clear_vs_passive_read() {
    let mut soc = Spg290::default();
    let mut ram = vec![0_u8; 1024];
    write(&mut soc, CD + 0x60, 0xa000_0000);
    write(&mut soc, CD + 0x64, 0xa000_03ff);
    write(&mut soc, CD + 0x68, 0xa000_0000);
    write(&mut soc, CD + 0x6c, 16);
    write(&mut soc, CD + 0x44, CTRL_RECEIVE);
    let _ = soc.take_cd_command();

    // Count = 2: frame 1 decrements 2 -> 1 with NO IRQ; frame 2 hits 0 and raises vector 60.
    write(&mut soc, CD + 0x70, 2);
    soc.deliver_cd_sector(&SectorArrival {
        frame: Some(150),
        audio: false,
        subq: Some(make_subq(150, 1, 1, true)),
        data: Ok(make_mode1_sector(150, 1)),
        extra: [0; 16],
    });
    let _ = drain_cd_dma(&mut soc, &mut ram);
    assert_eq!(soc.read(CD + 0x70), Some(1));
    assert_eq!(soc.read(CD + 0x78), Some(0));
    assert_eq!(soc.vector(), 0);

    // Mask IRQ_DMA_DONE via P_CD_IRQEN (+0x74 = 1) before frame 2 finishes.
    write(&mut soc, CD + 0x74, IRQ_DMA_DONE);
    soc.deliver_cd_sector(&SectorArrival {
        frame: Some(151),
        audio: false,
        subq: Some(make_subq(151, 1, 1, true)),
        data: Ok(make_mode1_sector(151, 2)),
        extra: [0; 16],
    });
    let _ = drain_cd_dma(&mut soc, &mut ram);
    assert_eq!(soc.read(CD + 0x70), Some(0));
    // Latched in P_CD_IRQSTS, masked from CPU vector 60.
    assert_eq!(soc.read(CD + 0x78), Some(IRQ_DMA_DONE));
    assert_eq!(soc.vector(), 0);
    assert_eq!(soc.read(IRQ).unwrap() & (1 << 3), 0);

    // Unmasking exposes source 3 (vector 60) immediately.
    write(&mut soc, CD + 0x74, 0);
    assert_eq!(soc.vector(), 60);
    assert_eq!(soc.read(IRQ).unwrap() & (1 << 3), 1 << 3);

    // Passive read() does NOT clear P_CD_IRQSTS; write to +0x78 is rejected.
    assert_eq!(soc.read(CD + 0x78), Some(IRQ_DMA_DONE));
    assert_eq!(soc.vector(), 60);
    assert!(!soc.write(CD + 0x78, IRQ_DMA_DONE, u32::MAX));
    assert_eq!(soc.vector(), 60);

    // Bus read (read_bus) returns the latched bits and clears them atomically.
    assert_eq!(soc.read_bus(CD + 0x78), Some(IRQ_DMA_DONE));
    assert_eq!(soc.read(CD + 0x78), Some(0));
    assert_eq!(soc.read_bus(CD + 0x78), Some(0));
    assert_eq!(soc.vector(), 0);

    // Count = 1 fires on the very first frame.
    write(&mut soc, CD + 0x70, 1);
    soc.deliver_cd_sector(&SectorArrival {
        frame: Some(152),
        audio: false,
        subq: Some(make_subq(152, 1, 1, true)),
        data: Ok(make_mode1_sector(152, 3)),
        extra: [0; 16],
    });
    let _ = drain_cd_dma(&mut soc, &mut ram);
    assert_eq!(soc.vector(), 60);
    assert_eq!(soc.read_bus(CD + 0x78), Some(IRQ_DMA_DONE));
    assert_eq!(soc.vector(), 0);
}

#[test]
fn q_sync_crc_specialcrc_overflow_pause_stop_and_clock_reset() {
    let mut soc = Spg290::default();
    let mut ram = vec![0_u8; 4096];
    write(&mut soc, MIU + 0x58, 0x0020_0000);
    assert_eq!(soc.read(MIU + 0x58), Some(0x0020_0000));
    write(&mut soc, CD + 0x60, 0xa000_0000);
    write(&mut soc, CD + 0x64, 0xa000_0fff);
    write(&mut soc, CD + 0x68, 0xa000_0000);
    write(&mut soc, CD + 0x6c, 32);
    write(&mut soc, CD + 0x44, CTRL_RECEIVE);
    let _ = soc.take_cd_command();

    // 1. Corrupt Mode 1 EDC sets CRC_ERR | LAST_ERR and IRQ_ERROR; Q stays synchronized.
    let mut bad = make_mode1_sector(166, 0x44);
    bad[100] ^= 0x80;
    let q166 = make_subq(166, 1, 1, true);
    soc.deliver_cd_sector(&SectorArrival {
        frame: Some(166),
        audio: false,
        subq: Some(q166),
        data: Ok(bad),
        extra: [0; 16],
    });
    assert_eq!(servo_read(&mut soc, 0x34c), 0x40);
    for (i, &expected) in q166.iter().take(10).enumerate() {
        assert_eq!(
            servo_read(&mut soc, 0x340 + u16::try_from(i).unwrap()),
            expected
        );
    }
    assert_eq!(
        soc.read(CD + 0x54).unwrap() & (STS_CRC_ERR | STS_LAST_ERR),
        STS_CRC_ERR | STS_LAST_ERR
    );
    assert_eq!(soc.read_bus(CD + 0x78).unwrap() & IRQ_ERROR, IRQ_ERROR);

    // 2. Overflow when a second sector arrives before the first drains.
    soc.deliver_cd_sector(&SectorArrival {
        frame: Some(167),
        audio: false,
        subq: None, // invalid Q clears 0x34C ready bit
        data: Ok(make_mode1_sector(167, 0x55)),
        extra: [0; 16],
    });
    assert_eq!(servo_read(&mut soc, 0x34c), 0x00);
    assert_eq!(soc.read(CD + 0x54).unwrap() & STS_OVERFLOW, STS_OVERFLOW);

    // 3. PAUSE mid-sector finishes the in-flight sector, then pauses at sector boundary.
    write(&mut soc, CD + 0x44, CTRL_PAUSE);
    let beats = drain_cd_dma(&mut soc, &mut ram);
    assert_eq!(beats, 8);
    assert_eq!(soc.take_cd_command(), Some(ServoCommand::Pause));

    // W1C clears only requested bits on P_CDDSP_STATUS (+0x54).
    write(&mut soc, CD + 0x54, STS_OVERFLOW);
    assert_eq!(soc.read(CD + 0x54).unwrap() & STS_OVERFLOW, 0);
    assert_eq!(soc.read(CD + 0x54).unwrap() & STS_CRC_ERR, STS_CRC_ERR);

    // 4. SPECIALCRC accepts all-zero EDC without setting LAST_ERR; clean frame clears LAST_ERR
    //    while keeping sticky aggregate CRC_ERR until W1C.
    write(&mut soc, CD + 0x40, CFG_SPECIAL_CRC);
    write(&mut soc, CD + 0x44, CTRL_RECEIVE);
    let _ = soc.take_cd_command();
    let mut zero_edc = make_mode1_sector(168, 0x66);
    zero_edc[2064..2068].fill(0);
    soc.deliver_cd_sector(&SectorArrival {
        frame: Some(168),
        audio: false,
        subq: Some(make_subq(168, 1, 1, true)),
        data: Ok(zero_edc),
        extra: [0; 16],
    });
    assert_eq!(soc.read(CD + 0x54).unwrap() & STS_LAST_ERR, 0);
    assert_eq!(soc.read(CD + 0x54).unwrap() & STS_CRC_ERR, STS_CRC_ERR);

    // 5. STOP invalidates a held CdRequest token immediately.
    let held = soc.cd_request().unwrap();
    assert!(soc.cd_owns(held));
    write(&mut soc, CD + 0x44, CTRL_STOP);
    assert!(!soc.cd_owns(held));
    assert_eq!(soc.cd_request(), None);
    assert_eq!(soc.take_cd_command(), Some(ServoCommand::Stop));

    // 6. Active-low P_CDS_CONF reset clears CD registers, rejects writes while low,
    //    and preserves MIU + 0x58.
    write(&mut soc, CLOCK + 0x44, 0);
    assert!(!soc.write(CD + 0x60, 0x1234, u32::MAX));
    assert_eq!(soc.read(CD + 0x60), Some(0));
    assert_eq!(soc.read(MIU + 0x58), Some(0x0020_0000));
    write(&mut soc, CLOCK + 0x44, 3);
    assert!(soc.write(CD + 0x60, 0x1234, u32::MAX));
}

#[test]
fn lid_open_during_seek_invalid_bcd_and_cdda_defaults() {
    let mut soc = Spg290::default();
    let mut ram = vec![0_u8; 4096];
    soc.set_cd_drive_status(DriveStatus {
        lid_open: false,
        disc_present: true,
        seeking: false,
        ready: true,
    });

    // Invalid BCD MSF checks.
    assert_eq!(decode_bcd_msf(0x00, 0x02, 0x16), Some(166));
    assert_eq!(decode_bcd_msf(0x00, 0x60, 0x00), None);
    assert_eq!(decode_bcd_msf(0x00, 0x02, 0x75), None);
    assert_eq!(decode_bcd_msf(0x0a, 0x00, 0x00), None);

    write(&mut soc, CD + 0x48, 0x00);
    write(&mut soc, CD + 0x4c, 0x60); // invalid second 60
    write(&mut soc, CD + 0x50, 0x00);
    write(&mut soc, CD + 0x44, CTRL_SEEK);
    assert_eq!(soc.read(CD + 0x54).unwrap() & STS_SEEK_LOST, STS_SEEK_LOST);
    assert_eq!(soc.read_bus(CD + 0x78).unwrap() & IRQ_ERROR, IRQ_ERROR);
    assert_eq!(soc.take_cd_command(), None);

    // Valid seek to 00:02:16 (frame 166), then lid opens before target arrives.
    write(&mut soc, CD + 0x54, STS_SEEK_LOST);
    write(&mut soc, CD + 0x48, 0x00);
    write(&mut soc, CD + 0x4c, 0x02);
    write(&mut soc, CD + 0x50, 0x16);
    write(&mut soc, CD + 0x44, CTRL_SEEK);
    assert_eq!(soc.take_cd_command(), Some(ServoCommand::Seek(166)));

    soc.set_cd_drive_status(DriveStatus {
        lid_open: true,
        disc_present: true,
        seeking: false,
        ready: false,
    });
    assert_eq!(soc.read(CD + 0x54).unwrap() & STS_SEEK_LOST, STS_SEEK_LOST);
    assert_eq!(soc.read_bus(CD + 0x78), Some(IRQ_LID_OPEN | IRQ_ERROR));
    assert_eq!(servo_read(&mut soc, 0x079), 0x00);
    assert_eq!(servo_read(&mut soc, 0x34c), 0x00);

    // Close lid, reset CDDSP, seek and stream CD-DA with frame_size = 0 (defaults to 2352).
    soc.set_cd_drive_status(DriveStatus {
        lid_open: false,
        disc_present: true,
        seeking: false,
        ready: true,
    });
    write(&mut soc, CD + 0x44, CTRL_RESET);
    let _ = soc.take_cd_command();
    write(&mut soc, CD + 0x60, 0xa000_0000);
    write(&mut soc, CD + 0x64, 0xa000_0fff);
    write(&mut soc, CD + 0x68, 0xa000_0000);
    write(&mut soc, CD + 0x6c, 0);
    write(&mut soc, CD + 0x70, 1);
    write(&mut soc, CD + 0x40, CFG_NO_SYNC_CDDA);
    write(&mut soc, CD + 0x48, 0x00);
    write(&mut soc, CD + 0x4c, 0x03);
    write(&mut soc, CD + 0x50, 0x00);
    write(&mut soc, CD + 0x44, CTRL_SEEK);
    assert_eq!(soc.take_cd_command(), Some(ServoCommand::Seek(225)));

    let mut audio_raw = [0_u8; RAW_SECTOR_BYTES];
    for (i, byte) in audio_raw.iter_mut().enumerate() {
        *byte = u8::try_from((i * 3 + 7) & 0xff).unwrap();
    }
    soc.deliver_cd_sector(&SectorArrival {
        frame: Some(225),
        audio: true,
        subq: Some(make_subq(225, 2, 1, false)),
        data: Ok(audio_raw),
        extra: [0; 16],
    });
    assert_eq!(
        soc.read(CD + 0x54).unwrap() & (STS_SEEK_FOUND | STS_CRC_ERR),
        STS_SEEK_FOUND
    );
    let beats = drain_cd_dma(&mut soc, &mut ram);
    assert_eq!(beats, RAW_SECTOR_BYTES / 4);
    assert_eq!(&ram[..RAW_SECTOR_BYTES], &audio_raw[..]);
    assert_eq!(soc.read_bus(CD + 0x78), Some(IRQ_SEEK_FOUND | IRQ_DMA_DONE));
    assert_eq!(servo_read(&mut soc, 0x307), 1);
    servo_write(&mut soc, 0x307, 0);
    assert_eq!(servo_read(&mut soc, 0x307), 0);

    // Unreadable error arrival during streaming flags CRC_ERR | LAST_ERR.
    soc.deliver_cd_sector(&SectorArrival {
        frame: Some(226),
        audio: true,
        subq: None,
        data: Err(SectorError::Unreadable),
        extra: [0; 16],
    });
    assert_eq!(
        soc.read(CD + 0x54).unwrap() & (STS_CRC_ERR | STS_LAST_ERR),
        STS_CRC_ERR | STS_LAST_ERR
    );
    assert_eq!(soc.read_bus(CD + 0x78), Some(IRQ_ERROR));
}
