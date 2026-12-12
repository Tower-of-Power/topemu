// SPDX-License-Identifier: MPL-2.0
use super::{emit, header, sound_boot};
use std::ops::Range;

const TEST_LIST: usize = 0x013a;
const DESCRIPTORS: usize = 0x01c2;
const DESCRIPTOR_SIZE: usize = 96;
const DESCRIPTORS_PER_SHARD: usize = 34;
const CRC_TABLE: usize = 0x1e89;
const CRC_TABLE_OPERAND: usize = 0x1e5a;
const TRANSCRIPT_POINTER: usize = 0x0008;

type ExpectedCrc<'a> = (&'a str, [u8; 4]);

fn exerciser_ram(com: &[u8], tests: Range<usize>) -> (Vec<u8>, usize, Vec<ExpectedCrc<'_>>) {
    assert_eq!(com.len(), 8704);
    let org = 0x100;
    let shard = usize::from(tests.start >= DESCRIPTORS_PER_SHARD);
    assert_eq!(shard, usize::from(tests.end > DESCRIPTORS_PER_SHARD));
    let omitted = DESCRIPTORS + (1 - shard) * DESCRIPTORS_PER_SHARD * DESCRIPTOR_SIZE;
    let crc_table = if shard == 0 { omitted } else { 0x0a80 };
    let output = if shard == 0 { omitted + 1024 } else { 0x0400 };
    let output_addr = u16::try_from(output).unwrap().to_le_bytes();
    let mut ram = vec![0; 0x2000];
    ram[org..CRC_TABLE].copy_from_slice(&com[..CRC_TABLE - org]);
    // Keep the code and test state at their original addresses. The 1024-byte
    // CRC table occupies part of the other shard's unused descriptors.
    assert_eq!(
        &ram[CRC_TABLE_OPERAND..CRC_TABLE_OPERAND + 2],
        &[0x89, 0x1e]
    );
    ram[CRC_TABLE_OPERAND..CRC_TABLE_OPERAND + 2]
        .copy_from_slice(&u16::try_from(crc_table).unwrap().to_le_bytes());
    ram[crc_table..crc_table + 1024].copy_from_slice(&com[CRC_TABLE - org..CRC_TABLE - org + 1024]);
    ram[TRANSCRIPT_POINTER..TRANSCRIPT_POINTER + 2].copy_from_slice(&output_addr);

    // CP/M JP at 5 supplies the exerciser's stack top via the word at 6.
    // The code begins at $1FF0 but its stack grows down through $1Fxx.
    ram[..8].copy_from_slice(&[
        0xc3, 0x00, 0x01, // JP $0100 (initial entry; changed by BDOS)
        0xf3, 0x76, // DI / HALT (warm boot, no VINT wake)
        0xc3, 0xf0, 0x1f, // JP $1FF0 (BDOS)
    ]);
    ram[0x1ff0..0x1ff3].copy_from_slice(&[0xc3, 0x10, 0x00]);
    // Function 9 prints DE's $-terminated string. Function 2 prints E.
    // The caller saves all registers. First call installs the warm-boot
    // vector at 0, which the exerciser jumps to after "Tests complete".
    let bdos = [
        0x3e, 0x03, // LD A,3
        0x32, 0x01, 0x00, // LD ($0001),A
        0xaf, 0x32, 0x02, 0x00, // XOR A / LD ($0002),A
        0x2a, 0x08, 0x00, // LD HL,($0008)
        0x79, 0xfe, 0x02, // LD A,C / CP 2
        0x20, 0x05, // JR NZ,string
        0x73, 0x23, // LD (HL),E / INC HL
        0x22, 0x08, 0x00, // LD ($0008),HL
        0xc8, // RET Z (flags still from CP)
        0x1a, 0xfe, 0x24, 0xc8, // string: LD A,(DE) / CP '$' / RET Z
        0x77, 0x23, 0x13, // LD (HL),A / INC HL / INC DE
        0x22, 0x08, 0x00, // LD ($0008),HL
        0x18, 0xf3, // JR string
    ];
    ram[0x10..0x10 + bdos.len()].copy_from_slice(&bdos);

    // Stub the CP/M maskable interrupt vector. ZEX reenables interrupts
    // between test cases. VINT must return to the interrupted instruction
    // rather than fall through low memory and restart the COM image.
    assert!(0x10 + bdos.len() <= 0x38);
    ram[0x38..0x3a].copy_from_slice(&[0xed, 0x4d]); // RETI

    let mut expected = Vec::new();
    for (position, test) in tests.clone().enumerate() {
        let descriptor = DESCRIPTORS + test * DESCRIPTOR_SIZE;
        let from = TEST_LIST - org + 2 * test;
        let to = TEST_LIST + 2 * position;
        assert_eq!(
            &com[from..from + 2],
            &u16::try_from(descriptor).unwrap().to_le_bytes()
        );
        ram[to..to + 2].copy_from_slice(&com[from..from + 2]);
        let entry = &com[descriptor - org..descriptor - org + DESCRIPTOR_SIZE];
        let crc = entry[61..65].try_into().unwrap();
        let name = std::str::from_utf8(&entry[65..95]).unwrap();
        expected.push((name, crc));
    }
    ram[TEST_LIST + 2 * tests.len()..TEST_LIST + 2 * tests.len() + 2].fill(0);
    (ram, output, expected)
}

type ExerciserRom = (Vec<u8>, usize, Vec<(String, [u8; 4])>);

pub fn zex_rom(name: &str, tests: Range<usize>) -> ExerciserRom {
    let path =
        std::path::PathBuf::from(std::env::var_os("TOP_CORPUS_DIR").expect("set TOP_CORPUS_DIR"));
    let com = std::fs::read(path.join("zex").join(format!("{name}.com"))).unwrap();
    let fingerprint = match name {
        "zexdoc" => 0xf040_6097_824d_8b29,
        "zexall" => 0xbac6_df67_3eb1_c5ff,
        _ => panic!("unrecognized corpus"),
    };
    assert_eq!(top_state::xxh64(0, &com), fingerprint);
    let (ram, output, expected) = exerciser_ram(&com, tests.clone());
    let mut rom = header();
    sound_boot(&mut rom, &ram);
    emit(&mut rom, &[0x4e72, 0x2700, 0x4e71]); // STOP the 68000 after releasing sound.
    (
        rom,
        output,
        expected
            .into_iter()
            .map(|(name, crc)| (name.into(), crc))
            .collect(),
    )
}
