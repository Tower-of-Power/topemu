// SPDX-License-Identifier: MPL-2.0
//! Authored PAC program that switches to laserdisc video and starts playback.
use top_core::{Board, CD_BIOS_LEN, CdBios, CdBiosStatus, CdModel, CdRegion, Mode2Config};

fn move_imm(program: &mut Vec<u8>, opcode: u16, data: &[u8], addr: u32) {
    program.extend(opcode.to_be_bytes());
    program.extend(data);
    program.extend(addr.to_be_bytes());
}

pub(super) fn firmware(hold: bool) -> Mode2Config {
    with_main(hold, &[])
}

/// Run additional main-CPU instructions after releasing the sub-CPU.
pub(super) fn with_main(hold: bool, after_release: &[u16]) -> Mode2Config {
    // Program Sub RAM while Sub is reset, then release it. Sub requests
    // mode 2 video with no VDP contribution and begins playing from ABA 0.
    let mut sub = Vec::new();
    for (index, value) in [
        (1, 0x80),
        (0x1a, 0),
        (0x1b, 0),
        (0xc, if hold { 0xa2 } else { 0x82 }),
        (6, 6),
        (2, 0x25),
    ] {
        move_imm(&mut sub, 0x13fc, &[0, value], 0xfd_fe41 + 2 * index);
    }
    // Delay the first backup RAM write until the second field. Its
    // speculative execution must not make it available for persistence.
    sub.extend([0x30, 0x3c, 0x7f, 0xff, 0x51, 0xc8, 0xff, 0xfe]);
    move_imm(&mut sub, 0x13fc, &[0, 0x35], 0x0e_0001);
    sub.extend([0x60, 0xfe]);

    let mut main = Vec::new();
    move_imm(&mut main, 0x23fc, &0x0007_fff0u32.to_be_bytes(), 0x02_0000);
    move_imm(&mut main, 0x23fc, &0x80u32.to_be_bytes(), 0x02_0004);
    for (index, word) in sub.as_chunks::<2>().0.iter().enumerate() {
        move_imm(
            &mut main,
            0x33fc,
            word,
            0x02_0080 + u32::try_from(index).unwrap() * 2,
        );
    }
    move_imm(&mut main, 0x13fc, &[0, 1], 0xa1_2001);
    for word in after_release {
        main.extend(word.to_be_bytes());
    }
    main.extend([0x60, 0xfe]);

    let mut bytes = vec![0; CD_BIOS_LEN];
    bytes[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    bytes[0x70..0x72].copy_from_slice(&[0xff, 0xff]);
    bytes[0x200..0x200 + main.len()].copy_from_slice(&main);
    Mode2Config {
        board: Board::EARLY_NTSC,
        options: top_core::MdOptions::default(),
        bios: CdBios::new(
            bytes.into_boxed_slice(),
            CdRegion::Usa,
            CdModel::Model1,
            CdBiosStatus::Candidate,
        )
        .unwrap(),
        phase: 0,
        drive_phase: 0,
        strict: false,
        word: top_core::WordRamProfile::default(),
    }
}
