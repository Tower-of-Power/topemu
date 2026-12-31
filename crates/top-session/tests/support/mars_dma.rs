// SPDX-License-Identifier: MPL-2.0
//! In-memory firmware for a DREQ0 receiver followed by an auto-request copy.

use super::fixture;
use top_session::S32xFirmware;

pub fn cartridge() -> Vec<u8> {
    fixture::cartridge_with_writer(&[
        0x33fc, 1, 0xa1, 0x5100, // ADEN from work RAM
        0x33fc, 0x8003, 0xa1, 0x5100, // FM and reset release
        0x33fc, 4, 0xa1, 0x5110, 0x33fc, 0x7777, 0xa1, 0x5112, // ignored before 68S
        0x33fc, 5, 0xa1, 0x5106, // RV + 68S
        0x743c, 0x51ca, 0xfffe, // let the SH arm rising-edge detection
        0x33fc, 0x1101, 0xa1, 0x5112, 0x33fc, 0x2202, 0xa1, 0x5112, 0x33fc, 0x3303, 0xa1, 0x5112,
        0x33fc, 0x4404, 0xa1, 0x5112, 0x33fc, 0x5555, 0xa1,
        0x5112, // ignored after count expires
        0x60fe,
    ])
}

/// The same transfer of eight header bytes. The main 68000 copies them from
/// cartridge ROM to Work RAM $0100, and from there to the FIFO.
pub fn copying_cartridge() -> Vec<u8> {
    let mut code = vec![
        0x23f9, 0, 0x0100, 0xff, 0x0100, // MOVE.L $100.L,$FF0100.L
        0x23f9, 0, 0x0104, 0xff, 0x0104, 0x33fc, 1, 0xa1, 0x5100, // ADEN
        0x33fc, 0x8003, 0xa1, 0x5100, // FM and reset release
        0x33fc, 4, 0xa1, 0x5110, 0x33fc, 5, 0xa1, 0x5106, // four words, RV + 68S
        0x743c, 0x51ca, 0xfffe, // let the SH arm rising-edge detection
    ];
    for from in [0x0100, 0x0102, 0x0104, 0x0106] {
        code.extend([0x33f9, 0xff, from, 0xa1, 0x5112]);
    }
    code.push(0x60fe);
    fixture::cartridge_with_writer(&code)
}

pub fn receiver(slave: bool, first: u32, second: u32, control: u32) -> S32xFirmware {
    let mut bios = fixture::firmware();
    let rom = if slave {
        &mut bios.slave[..]
    } else {
        &mut bios.master[..]
    };
    let mut code = Vec::new();
    let mut literals = Vec::new();
    for (address, value) in [
        (0xffff_ff80_u32, 0x2000_4012),
        (0xffff_ff84, first),
        (0xffff_ff88, 4),
        (0xffff_ff8c, 0x44e1),
        (0xffff_ffb0, 1), // DMAOR
        (0xffff_ff90, first),
        (0xffff_ff94, second),
        (0xffff_ff98, if control & 0x800 == 0 { 4 } else { 2 }),
        (0xffff_ff9c, control),
    ] {
        if address == 0xffff_ff90 {
            // MOV.L @R1,R0 / TST #2,R0 / BT until channel zero has TE.
            literals.push((code.len(), 0xffff_ff8c));
            code.extend([0xd100_u16, 0x6012, 0xc802, 0x89fc]);
        }
        for (opcode, literal) in [(0xd100, address), (0xd000, value)] {
            literals.push((code.len(), literal));
            code.push(opcode);
        }
        code.push(0x2102); // MOV.L R0,@R1
    }
    code.extend([0x001b, 0xaffe, 0x0009]);
    if code.len() & 1 != 0 {
        code.push(0x0009);
    }
    for (index, literal) in literals {
        let displacement = (code.len() - ((index + 2) & !1)) / 2;
        code[index] |= u16::try_from(displacement).unwrap();
        let [a, b, c, d] = literal.to_be_bytes();
        code.extend([u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d])]);
    }
    for (dst, word) in rom[8..].chunks_exact_mut(2).zip(code) {
        dst.copy_from_slice(&word.to_be_bytes());
    }
    bios
}
