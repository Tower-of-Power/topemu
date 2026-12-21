// SPDX-License-Identifier: MPL-2.0
//! Authored cartridge source. Generate each headerless `LoROM` locally.
//! Register and timing basis: SNES `board.rs` (DMA and raster), `apu.rs`
//! (ports and DSP timing), `apu_tests.rs` (IPL upload), and ADR-0028.

const ROM_BASE: u16 = 0x8000;
const HDMA_BASE: usize = 0x4000;
const HDMA_STRIDE: usize = 0x200;
const SPC_ENTRY: u16 = 0x0200;
const SAMPLE_DIR: u16 = 0x0400;
const SAMPLE: u16 = 0x0500;

fn write(code: &mut Vec<u8>, address: u16, value: u8) {
    let [lo, hi] = address.to_le_bytes();
    code.extend([0xa9, value, 0x8d, lo, hi]); // LDA #value / STA address
}

fn write_pair(code: &mut Vec<u8>, port: u16, word: u16) {
    for value in word.to_le_bytes() {
        write(code, port, value);
    }
}

fn wait_port(code: &mut Vec<u8>, port: u8, value: u8) {
    // LDA #value / CMP $21xx / BNE back to CMP
    code.extend([0xa9, value, 0xcd, port, 0x21, 0xd0, 0xfb]);
}

fn ipl_command(code: &mut Vec<u8>, address: u16, mode: u8, command: u8) {
    let [lo, hi] = address.to_le_bytes();
    for (port, value) in [
        (0x2142, lo),
        (0x2143, hi),
        (0x2141, mode),
        (0x2140, command),
    ] {
        write(code, port, value);
    }
    wait_port(code, 0x40, command);
}

fn upload(code: &mut Vec<u8>, address: u16, command: u8, block: &[u8]) -> u8 {
    ipl_command(code, address, 1, command);
    for (index, &value) in (0..=u8::MAX).cycle().zip(block) {
        write(code, 0x2141, value);
        write(code, 0x2140, index);
        wait_port(code, 0x40, index);
    }
    u8::try_from(block.len() % 256)
        .unwrap()
        .wrapping_add(1)
        .max(1)
}

fn dsp_write(driver: &mut Vec<u8>, register: u8, value: u8) {
    driver.extend([0x8f, register, 0xf2, 0x8f, value, 0xf3]); // MOV $F2,#reg / MOV $F3,#val
}

fn spc_driver(heavy: bool) -> Vec<u8> {
    let mut driver = Vec::new();
    dsp_write(&mut driver, 0x6c, 0x60); // Mute and inhibit echo writes during setup.
    for (register, value) in [
        (0x0c, 0x70), // Master left
        (0x1c, 0x70), // Master right
        (0x2d, 0),    // Pitch modulation
        (0x3d, 0),    // Noise
        (0x5d, SAMPLE_DIR.to_le_bytes()[1]),
        (0x5c, 0), // Key-off mask
    ] {
        dsp_write(&mut driver, register, value);
    }
    let voices = if heavy { 8 } else { 1 };
    for voice in 0..voices {
        for (reg, value) in [
            (0, 0x30 - voice * 3), // Left volume
            (1, 0x1b + voice * 3), // Right volume
            (2, voice * 19),       // Distinct pitch
            (3, 0x10),
            (4, 0), // Shared sample directory entry
            (5, 0), // Direct gain
            (7, 0x60),
        ] {
            dsp_write(&mut driver, (voice << 4) | reg, value);
        }
    }
    for (register, value) in [
        (0x2c, 0x30), // Echo left
        (0x3c, 0x30), // Echo right
        (0x0d, 0x30), // Feedback
        (0x6d, 0x20), // Echo RAM at $2000, beyond the program and sample
        (0x7d, 1),    // 16 ms delay
        (0x7f, 64),   // FIR tap
        (0x4d, if heavy { 0xff } else { 0 }),
        (0x6c, if heavy { 0 } else { 0x20 }),
        (0x4c, if heavy { 0xff } else { 1 }),
    ] {
        dsp_write(&mut driver, register, value);
    }
    // Send the driver-ready marker, then keep the SMP executing an ARAM loop.
    driver.extend([0x8f, 0xa5, 0xf4, 0xab, 0x10, 0x2f, 0xfc]);
    driver
}

fn audio(code: &mut Vec<u8>, heavy: bool) {
    wait_port(code, 0x40, 0xaa);
    wait_port(code, 0x41, 0xbb);
    // One authored looping BRR block. Both directory pointers target it.
    let sample = [0x93, 0x13, 0x57, 0x75, 0x31, 0xec, 0xa8, 0x8a, 0xce];
    let [lo, hi] = SAMPLE.to_le_bytes();
    let next = upload(code, SAMPLE_DIR, 0xcc, &[lo, hi, lo, hi]);
    let next = upload(code, SAMPLE, next, &sample);
    let next = upload(code, SPC_ENTRY, next, &spc_driver(heavy));
    ipl_command(code, SPC_ENTRY, 0, next);
    wait_port(code, 0x40, 0xa5);
}

fn video(code: &mut Vec<u8>, heavy: bool) {
    // General DMA clears the tile/map region while in forced blank.
    // Mode 1 alternates VRAM low/high. A fixed source supplies zero bytes.
    for (register, value) in [
        (0x2115, 0x80),
        (0x2116, 0),
        (0x2117, 0),
        (0x4300, 0x09),
        (0x4301, 0x18),
        (0x4302, 0xff),
        (0x4303, 0xff),
        (0x4304, 0),
        (0x4305, 0),
        (0x4306, if heavy { 0x80 } else { 0x10 }),
        (0x420b, 1),
        (0x2116, 0),
        (0x2117, 0),
        (0x2105, if heavy { 7 } else { 1 }),
        (0x2107, 4),
        (0x210b, 0),
        (0x2121, 0),
        (0x212c, 1),
        (0x212d, 0),
        (0x2133, 0),
    ] {
        write(code, register, value);
    }
    for color in [0x0000, 0x03e0, 0x7c00] {
        write_pair(code, 0x2122, color);
    }
    write_pair(code, 0x210d, 0);
    write_pair(code, 0x210e, 0);
    if heavy {
        // Mode 7 map bytes are all zero. Fill tile zero in the high bytes.
        for pixel in 0..64 {
            write(code, 0x2119, 1 + (pixel / 8 + pixel % 8) % 2);
        }
        write(code, 0x211a, 0);
        for (register, word) in [
            (0x211b, 0x0100),
            (0x211c, 0),
            (0x211d, 0),
            (0x211e, 0x0100),
            (0x211f, 0),
            (0x2120, 0),
        ] {
            write_pair(code, register, word);
        }
        write(code, 0x2130, 0);
        write(code, 0x2131, 1); // Add the fixed color to BG1.
        write(code, 0x2132, 0xe5);
    } else {
        for row in 0..16 {
            write(code, 0x2118, if row < 8 { 0xaa } else { 0x55 });
            write(code, 0x2119, if row < 8 { 0x55 } else { 0xaa });
        }
        write(code, 0x2130, 0);
        write(code, 0x2131, 0);
    }
}

fn hdma(code: &mut Vec<u8>, rom: &mut [u8]) {
    // Direct tables. Two repeat blocks of 112 lines update every visible line.
    for (channel, (mode, b_bus)) in [(0, 0x21), (2, 0x22), (2, 0x0d), (0, 0x00)]
        .into_iter()
        .enumerate()
    {
        let offset = HDMA_BASE + channel * HDMA_STRIDE;
        let [lo, hi] = (ROM_BASE + u16::try_from(offset).unwrap()).to_le_bytes();
        let base = 0x4300 + u16::try_from(channel).unwrap() * 0x10;
        for (register, byte) in [mode, b_bus, lo, hi, 0].into_iter().enumerate() {
            write(code, base + u16::try_from(register).unwrap(), byte);
        }
        let mut table = Vec::new();
        for start in [0, 112] {
            table.push(0x80 | 0x70);
            for line in start..start + 112 {
                match channel {
                    0 => table.push(1),                // CGADD selects the color.
                    1 => table.extend([line & 31, 3]), // CGDATA low and high.
                    2 => table.extend([line, 0]),      // BG1HOFS / M7HOFS low and high.
                    _ => table.push(8 + (line & 7)),   // INIDISP brightness, never blank.
                }
            }
        }
        table.push(0);
        assert!(table.len() <= HDMA_STRIDE);
        rom[offset..offset + table.len()].copy_from_slice(&table);
    }
    write(code, 0x420c, 0x0f);
}

pub(super) fn cartridge(heavy: bool) -> Vec<u8> {
    cartridge_with_setup(heavy, |_| {}, false)
}

pub(super) fn super_fx_cartridge() -> Vec<u8> {
    cartridge_with_setup(
        false,
        |code| {
            // COLOR 1. Plot a full sliver, flush/read pixel zero, then repeat.
            let mut gsu = [0x01; 32];
            let routine = [
                0xa0, 1, 0x4e, 0xa1, 0, 0x4c, 0x4c, 0x4c, 0x4c, 0x4c, 0x4c, 0x4c, 0x4c, 0xa1, 0,
                0x3d, 0x4c, 0x05, 0xf0, 0x01,
            ];
            gsu[..routine.len()].copy_from_slice(&routine);
            for (reg, value) in (0x3100..).zip(gsu) {
                write(code, reg, value);
            }
            write(code, 0x303a, 8); // GSU owns RAM. S-CPU keeps ROM.
            write(code, 0x301e, 0);
            write(code, 0x301f, 0);
        },
        true,
    )
}

fn cartridge_with_setup(heavy: bool, setup: impl FnOnce(&mut Vec<u8>), super_fx: bool) -> Vec<u8> {
    let mut rom = vec![0; 0x8000];
    let mut code = vec![0x78, 0xd8, 0xe2, 0x30]; // SEI / CLD / SEP #$30
    for (register, value) in [
        (0x2100, 0x80),
        (0x4200, 0),
        (0x420c, 0),
        (0x420d, 0),
        (0x0100, 0),
    ] {
        write(&mut code, register, value);
    }
    video(&mut code, heavy);
    audio(&mut code, heavy);
    if heavy {
        hdma(&mut code, &mut rom);
    }
    setup(&mut code);
    write(&mut code, 0x2100, 0x0f);
    write(&mut code, 0x0100, 0xa5); // Both setups finished.
    code.extend([0xee, 0x01, 0x01, 0x80, 0xfb]); // INC $0101 / BRA -5
    assert!(code.len() < HDMA_BASE);
    rom[..code.len()].copy_from_slice(&code);

    rom[0x7fc0..0x7fd5].copy_from_slice(if super_fx {
        b"TOP BENCH SUPER FX   "
    } else if heavy {
        b"TOP BENCH HDMA       "
    } else {
        b"TOP BENCH LOROM      "
    });
    rom[0x7fd5..0x7fda].copy_from_slice(&[0x20, 0, 5, 0, 1]); // Slow LoROM, ROM only, 32 KiB, NTSC.
    if super_fx {
        rom[0x7fd6] = 0x14; // Super FX with volatile RAM.
        rom[0x7fd8] = 5; // 32 KiB Game Pak RAM.
    }
    rom[0x7ffc..0x7ffe].copy_from_slice(&ROM_BASE.to_le_bytes());
    // Complement + checksum contribute 510 to the otherwise zero-filled header.
    let checksum = rom
        .iter()
        .fold(510_u16, |sum, &byte| sum.wrapping_add(u16::from(byte)));
    rom[0x7fdc..0x7fde].copy_from_slice(&(!checksum).to_le_bytes());
    rom[0x7fde..0x7fe0].copy_from_slice(&checksum.to_le_bytes());
    rom
}
