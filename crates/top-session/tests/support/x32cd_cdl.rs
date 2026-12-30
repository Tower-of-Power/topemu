// SPDX-License-Identifier: MPL-2.0
//! Five synthetic programs. Main reaches Work RAM only after the Sub has
//! changed RET. Both SH chips use the same private address and distinct SDRAM.
extern crate alloc;
use self::alloc::{boxed::Box, vec};
use top_core::{
    CD_BIOS_LEN, CdBios, CdBiosStatus, CdModel, CdRegion, S32xCdFirmware, S32xFirmware,
};

pub fn firmware() -> S32xCdFirmware {
    let mut main = vec![
        0x33fc, 0xabcd, 0x20, 0x1000, // linear 2M store
        0x33fc, 0x100, 0xa1, 0x1100, 0x33fc, 0x100, 0xa1, 0x1200, 0x3039, 0xa1, 0x1100, 0x0800, 8,
        0x66f4, // poll BUSACK
    ];
    // LD A,$5A / LD ($1000),A / LD A,($1000) / JR back
    for (offset, byte) in (0u16..).zip([0x3e, 0x5a, 0x32, 0, 0x10, 0x3a, 0, 0x10, 0x18, 0xf8]) {
        main.extend([0x13fc, byte, 0xa0, offset]);
    }
    main.extend([0x33fc, 0, 0xa1, 0x1100, 0x13fc, 2, 0xa1, 0x2001]);
    let sub = [
        7, 0xfff0, 0, 8, // reset SP and PC
        0x13fc, 4, 0xff, 0x8003, // split, Sub owns bank 1
        0x33fc, 0xa000, 0xc, 0x100, // packed
        0x13fc, 0x0b, 8, 0x201, // low dot of the same byte
        0x11fc, 1, 0x800f, 0x4a39, 0xff, 0x800e, 0x67f8, // wait for Main
        0x13fc, 5, 0xff, 0x8003, // RET = 1
        0x3039, 0xc, 0x100, 0x60f8, // read Main's old bank
    ];
    for (offset, word) in (0u16..).step_by(2).zip(sub) {
        main.extend([0x33fc, word, 2, offset]);
    }
    main.extend([
        0x13fc, 1, 0xa1, 0x2001, // release Sub
        0x4a39, 0xa1, 0x200f, 0x67f8, 0x23fc, 0x7042, 0x4e75, 0x22,
        4, // cell +4 -> packed +$100
        0x4eb9, 0x22, 4, // execute MOVEQ / RTS through the cell view
        0x13fc, 1, 0xa1, 0x200e, 0x0839, 0, 0xa1, 0x2003, 0x67f6, 0x3039, 0x20,
        0x100, // read Sub's old bank
        0x33fc, 1, 0xa1, 0x5100, 0x33fc, 3, 0xa1, 0x5100, // release SHs
        0x23fc, 0x5280, 0x60fc, 0xff, 0, // ADDQ / BRA in Work RAM
    ]);
    // Keep the final breakpoint beyond both SH loop entries and steps.
    main.extend([0x4e71; 24]);
    main.extend([0x4ef9, 0xff, 0]);
    let mut bios = vec![0; CD_BIOS_LEN];
    bios[..8].copy_from_slice(&0xff_ff00_0000_0200_u64.to_be_bytes());
    for (pair, word) in bios[0x200..].chunks_exact_mut(2).zip(main) {
        pair.copy_from_slice(&word.to_be_bytes());
    }
    let mut adapter = S32xFirmware {
        overlay: Box::new([0; 256]),
        master: Box::new([0; 2048]),
        slave: Box::new([0; 1024]),
    };
    for (rom, offset) in [
        (&mut adapter.master[..], 0x100_u32),
        (&mut adapter.slave[..], 0x200),
    ] {
        let code = [
            0_u16, 8, 0x603, 0xff00, 0xd105, 0xd206,
            0xe05a, // R1 = array, R2 = SDRAM, R0 = $5A
            0x2102, 0x6312, 0x2232, 0x6422, // store/load in both
            0xaffa, 9, // repeat from $0E
        ];
        for (pair, word) in rom.chunks_exact_mut(2).zip(code) {
            pair.copy_from_slice(&word.to_be_bytes());
        }
        rom[0x20..0x24].copy_from_slice(&0xc000_0040_u32.to_be_bytes());
        rom[0x24..0x28].copy_from_slice(&(0x2600_0000 + offset).to_be_bytes());
    }
    S32xCdFirmware {
        cd: CdBios::new(
            bios.into(),
            CdRegion::Usa,
            CdModel::Model1,
            CdBiosStatus::Candidate,
        )
        .unwrap(),
        adapter,
    }
}
