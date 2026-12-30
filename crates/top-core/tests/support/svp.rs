// SPDX-License-Identifier: MPL-2.0
//! Synthetic NTSC workloads for `md-profile.py`. The control and halted
//! cases separate the cost of the board from SSP1601 execution.

use std::num::NonZeroU64;

use top_core::{Board, Md, MdOptions, System, cartridge::Format};

use crate::support::{emit, header, write};

pub fn machine(name: &str, id: u64) -> System<Md> {
    let mut rom = header();
    if name == "svp-halt" {
        write(&mut rom, 0xa1_5006, 10, true);
    }
    if name == "svp-dram" {
        // MULU between shared DRAM writes and reads.
        emit(
            &mut rom,
            &[0x7003, 0xc0c0, 0x33c0, 0x0030, 0, 0x3239, 0x0030, 0, 0x60ee],
        );
    } else {
        // Fetch from cartridge ROM and increment a word in work RAM.
        emit(&mut rom, &[0x5279, 0x00ff, 0, 0x60f8]);
    }
    rom.resize(0x800, 0);
    if name != "svp-plain" {
        rom[0x1c8..0x1ca].copy_from_slice(b"SV");
    }
    match name {
        "svp-plain" | "svp-halt" | "svp-rom" => {
            // Publish to XST and branch back, contending on every fetch.
            emit(&mut rom, &[0x08b0, 0xbeef, 0x4c00, 0x0400]);
        }
        "svp-mac" => iram(
            &mut rom,
            &[
                0x97cc, 0x97cc, 0x97cc, 0x37cc, 0x0037, 0x0e00, 0x98ff, 0x9002,
            ],
        ),
        "svp-load" => iram(
            &mut rom,
            &[
                0x0013, 0x0021, 0x0032, 0x0031, 0x1800, 0x0230, 0x0430, 0x0601,
            ],
        ),
        "svp-pm" => iram(&mut rom, &[0x003c, 0x8001, 0x00b3, 0x001c]),
        "svp-dram" => {
            iram(&mut rom, &[0x9801, 0x00c3, 0x97cc, 0x00c3]);
            // Repoint PM4 writes to the word the host is accessing.
            emit(&mut rom, &[0x08e0, 0, 0x08e0, 0x0018, 0x00c0]);
        }
        _ => panic!("unknown SVP workload {name}"),
    }
    if name == "svp-plain" {
        return crate::support::machine(Board::EARLY_NTSC, &rom, id);
    }
    if !matches!(name, "svp-rom" | "svp-halt") {
        emit(&mut rom, &[0x4c00, 0]); // Enter IRAM.
    }
    open(&rom, id)
}

pub fn open(rom: &[u8], id: u64) -> System<Md> {
    let mut irom = [0; 2048];
    irom[0x7f8..0x7fa].copy_from_slice(&0x0400u16.to_be_bytes());
    System::load_image(
        Board::EARLY_NTSC,
        rom,
        Format::Raw,
        Box::new([]),
        &irom,
        MdOptions::default(),
        NonZeroU64::new(id).unwrap(),
    )
    .unwrap()
}

// Program the PM4 write cursor for IRAM, then install a loop at word zero.
// The read cursor stays on cartridge ROM, so reads still need a grant.
fn iram(rom: &mut Vec<u8>, body: &[u16]) {
    emit(rom, &[0x08e0, 0x8000, 0x08e0, 0x081c, 0x00c0]);
    for &op in body.iter().chain(&[0x4c00, 0]) {
        emit(rom, &[0x08c0, op]);
    }
}
