// SPDX-License-Identifier: MPL-2.0
//! Project-authored cartridge. On reset the SH-2 samples Test for wide
//! scanout, records both harnesses, writes a flash cell and loops a signed
//! square wave on the odd data lane. The low sixteen active-low contacts
//! drive the background DAC. The program and waveform are generated here.
//! The timings below define this fixture only. See plan.md §3.2 and
//! crates/top-arcade-cps3/src/tests.rs:17–142 for the SH-2 instruction forms.

use alloc::vec;
use top_arcade::{LoadOp, LoadedRegions, RomEntry, RomFlags, RomRegion, RomSetDef};
use top_arcade_cps3::{BOOT_BYTES, Board, CHIP_BYTES, Cartridge, Chip, Port, Timing};
use top_state::StateError;

const LANE: top_arcade::RegionId = super::sets::simm(3, 1);
const fn pulse(offset: usize, level: u8) -> RomEntry {
    RomEntry {
        name: "diagnostic pulse",
        region: LANE,
        offset,
        length: 32,
        sha1: [0; 20],
        crc32: 0,
        op: LoadOp::Fill(level),
        flags: RomFlags::NONE,
    }
}

pub(super) const SET: RomSetDef = RomSetDef {
    regions: &[RomRegion {
        id: LANE,
        length: CHIP_BYTES,
        erased: 0xff,
    }],
    entries: &[pulse(0, 64), pulse(32, 192)],
    ..RomSetDef::empty("cps3_test")
};

const TIMING: Timing = Timing {
    ports: [Port {
        width: 4,
        waits: [0, 1, 2, 3],
        idle: [0; 4],
        undriven: [255; 4],
    }; 4],
    flash_cycles: [256, 512, 1024],
    dma_cycles: 2,
    list_cycles: 100,
};

struct Firmware {
    image: alloc::boxed::Box<[u8]>,
    pc: usize,
    pool: usize,
}

impl Firmware {
    fn op(&mut self, instruction: u16) {
        self.image[self.pc..self.pc + 2].copy_from_slice(&instruction.to_be_bytes());
        self.pc += 2;
    }

    fn literal(&mut self, register: u16, value: u32) {
        let disp = (self.pool - ((self.pc + 4) & !3)) / 4;
        self.op(0xd000 | (register << 8) | u16::try_from(disp).unwrap());
        self.image[self.pool..self.pool + 4].copy_from_slice(&value.to_be_bytes());
        self.pool += 4;
    }

    fn write(&mut self, address: u32, value: u32, size: u16) {
        self.literal(1, address);
        self.literal(2, value);
        self.op(0x2120 | size); // MOV.B/W/L R2,@R1
    }
}

pub(super) fn mount(regions: &LoadedRegions) -> Result<Board, StateError> {
    let lane = regions.get(LANE).ok_or(StateError::Identity)?;
    if regions.byte_len() != CHIP_BYTES as u64 || lane.len() != CHIP_BYTES {
        return Err(StateError::Identity);
    }
    let mut p = Firmware {
        image: vec![0; BOOT_BYTES].into(),
        pc: 0x200,
        pool: 0x300,
    };
    p.image[..4].copy_from_slice(&0x200_u32.to_be_bytes());
    p.image[4..8].copy_from_slice(&0x0208_0000_u32.to_be_bytes());
    p.write(0x0500_0008, 3, 1); // enable both coin slots
    p.write(0x0400_0000, 0x8000_0000, 2); // empty object list
    p.write(0x040c_0082, 9, 1);
    p.write(0x040c_0082, 8, 1);
    p.write(0x0504_8001, 1, 0); // one SS dot per 8 × 8 cell
    p.write(0x0408_0002, 31, 1);
    p.write(0x040c_0062, 118, 1);
    p.write(0x040c_0064, 613, 1);
    p.write(0x040c_0080, 5, 1);
    p.literal(1, 0x0500_0001);
    p.op(0x6010); // MOV.B @R1,R0
    p.op(0xc802); // TST #2,R0
    p.op(0x8908); // BT past three stores when Test is held
    p.write(0x040c_0062, 111, 1);
    p.write(0x040c_0064, 495, 1);
    p.write(0x040c_0080, 3, 1);
    p.literal(1, 0x0500_0000);
    p.op(0x6212); // MOV.L @R1,R2
    for target in [0x0500_1080, 0x0300_0000] {
        p.literal(1, target);
        p.op(0x2122); // MOV.L R2,@R1
    }
    p.write(0x040c_0088, 2, 1);
    for (offset, value) in [(0x555, 0xaa), (0x2aa, 0x55), (0x555, 0xa0), (0x800, 0x5a)] {
        p.write(0x0420_0001 + offset * 2, value, 0);
    }
    p.write(0x040e_0004, 0x40, 2); // start 00400000
    p.write(0x040e_000a, 1, 1); // loop
    p.write(0x040e_000c, 8192, 1); // two bus bytes per sample
    p.write(0x040e_0012, 0x40, 1); // loop high word
    p.write(0x040e_0014, 0x0080_0040, 2); // exclusive end 00400080
    p.write(0x040e_001c, 0x4000_2000, 2);
    p.write(0x040e_0200, 1, 1);
    p.literal(1, 0x0500_0002);
    p.literal(3, 0x0408_0000);
    p.op(0x6211); // MOV.W @R1,R2
    p.op(0x2321); // MOV.W R2,@R3
    p.op(0xaffc); // BRA back two instructions
    p.op(9); // NOP in branch delay slot
    assert!(p.pc <= 0x300);
    Board::new(
        p.image,
        vec![Chip {
            slot: 3,
            chip: 1,
            bytes: lane.into(),
        }],
        Some(Cartridge {
            profile: *b"CPS3 diagnostic1",
            key: [0; 2],
            decode: |_, _, _, byte| byte,
            fetch: None,
        }),
        TIMING,
        true,
    )
    .map_err(|_| StateError::Identity)
}
