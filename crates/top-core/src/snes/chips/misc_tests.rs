// SPDX-License-Identifier: MPL-2.0

use crate::snes::WithMachine;
use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_time::Time;

use crate::{
    System,
    snes::{
        Board, BootMode, BusBeat, DebugObserver, DebugRequest, IplRequest, RtcBootPolicy,
        RtcChipKind, RtcPersistRecord, Snes, SnesDebugExt, SnesExt, SnesRunExt, SnesStateExt,
        StopOutcome, assert_play_matches_reference, board::PowerOnPolicy, cart::Mapper,
    },
};

const RAM: usize = 0x2000;
const MIB: usize = 0x10_0000;

fn boot(board: Board, mapper: Mapper, rom: Vec<u8>, rtc: RtcBootPolicy) -> System<Snes> {
    let mut system = System::snes_boot_with_rtc(
        board,
        mapper,
        rom.into_boxed_slice(),
        RAM,
        PowerOnPolicy::Zeroed,
        NonZeroU64::MIN,
        IplRequest::OpenIpl,
        BootMode::Play,
        rtc,
    )
    .unwrap();
    system.with_machine(|m| m.state.startup = u64::MAX);
    system
}

fn out(sys: &mut System<Snes>, reg: u32, data: u8) {
    sys.with_machine(|m| m.write(reg, data, 0, false));
}

fn input(sys: &mut System<Snes>, reg: u32) -> u8 {
    sys.with_machine(|m| m.read(reg))
}

fn run(sys: &mut System<Snes>, edge: u64, observer: &mut impl DebugObserver) {
    let at = Time::snes_master(edge);
    assert_eq!(
        sys.run_snes(at, DebugRequest::default(), observer),
        StopOutcome::Reached(at)
    );
}

fn restore_bytes(sys: &mut System<Snes>) -> Vec<u8> {
    let mut bytes = vec![0; sys.snes_positional_len()];
    sys.save_snes_positional(&mut bytes, &mut sys.state_scratch())
        .unwrap();
    bytes
}

fn restore(sys: &mut System<Snes>, bytes: &[u8]) {
    sys.load_snes_positional(bytes, &mut sys.state_scratch())
        .unwrap();
}

fn pattern(index: usize) -> u8 {
    index.to_le_bytes()[0].wrapping_mul(37).wrapping_add(93)
}

fn bytes(hex: &str) -> Vec<u8> {
    hex.as_bytes()
        .chunks_exact(2)
        .map(|pair| {
            let digit = |c: u8| {
                if c.is_ascii_digit() {
                    c - b'0'
                } else {
                    c - b'a' + 10
                }
            };
            digit(pair[0]) << 4 | digit(pair[1])
        })
        .collect()
}

#[test]
fn sdd1_banking_and_mirror() {
    let mut rom = vec![0; 6 * MIB];
    for (tag, bank) in (0u8..).zip(rom.chunks_exact_mut(MIB)) {
        bank.fill(tag);
    }
    let mut sys = boot(
        Board::default(),
        Mapper::Sdd1,
        rom,
        RtcBootPolicy::FactoryCold,
    );
    for reg in 0..4 {
        assert_eq!(input(&mut sys, 0x4804 + u32::from(reg)), reg);
        let window = 0xc0_0000 + (u32::from(reg) << 20);
        for bank in 0..6 {
            out(&mut sys, 0x4804 + u32::from(reg), bank | 0x70);
            assert_eq!(input(&mut sys, 0x4804 + u32::from(reg)), bank | 0x70);
            assert_eq!(input(&mut sys, window), bank);
            assert_eq!(sys.snes_peek(window), Some(bank));
        }
    }
    for (reg, high, low) in [
        (0x4805, 0x20_8000, 0x00_8000),
        (0x4807, 0xa0_8000, 0x80_8000),
    ] {
        assert_eq!(input(&mut sys, high), 1);
        out(&mut sys, reg, 0x80);
        let lower = input(&mut sys, low);
        assert_eq!(input(&mut sys, high), lower);
    }
    out(&mut sys, 0x00_6000, 0x37);
    assert_eq!(input(&mut sys, 0x80_6000), 0x37);
    assert_eq!(input(&mut sys, 0x70_0000), 0x37);
    out(&mut sys, 0x00_4802, 0xeb);
    assert_eq!(input(&mut sys, 0x00_4802), 0xeb);
}

#[derive(Default)]
struct DmaReads {
    bank: u8,
    bytes: Vec<u8>,
}

impl DebugObserver for DmaReads {
    fn bus(&mut self, beat: BusBeat) {
        if beat.dma && !beat.write && beat.address.to_le_bytes()[2] == self.bank {
            self.bytes.push(beat.data);
        }
    }
}

fn program_dma(sys: &mut System<Snes>, channel: u8, address: u32, length: u16, fixed: bool) {
    let [lo, hi, bank, _] = address.to_le_bytes();
    let [count_lo, count_hi] = length.to_le_bytes();
    let mode = if fixed { 8 } else { 0 };
    for (offset, value) in (0..).zip([mode, 0x80, lo, hi, bank, count_lo, count_hi]) {
        out(sys, 0x4300 + (u32::from(channel) << 4) + offset, value);
    }
}

fn start_dma(sys: &mut System<Snes>, channel: u8, edge: u64) {
    sys.with_machine(|m| {
        m.write(0x420b, 1 << channel, edge, false);
        m.state.dma.start(edge, 8);
    });
}

// Goldens from a separate bit-at-a-time evaluation of Stage 1 note 3, with
// every codeword kept as an explicit run and pixels assembled after decoding.
const SDD1_GOLDEN: [&str; 16] = [
    "95fc6bca59b2ea35dfe71e7d747cabdadded1b667456ab80b571ab647af5651abd90588bb57ad5877f7577a4b5964bf43cc2cbe65a18b7a6ab933a4761a3949a",
    "94fd54ce530f9208b47d06002d61798218cc94485260a4749043788a1a0b7a11c908830baa8c2c00e8ffc8105a3844445570537e4b84eb170bdda92028f5aa87",
    "95fc03d144032ba242c371ad82f9b46058ef51b59bc602a9baf6d8bc9ccc034108b0452ba150197c665100d60e787230103f83821c8b807342ae001b874740f2",
    "a8c968e9e20d6c9cea5208c659413313ea53ddb7c8afd8efdaff97ffb58e37220d668ce32887b98185468dde9dbe06e7aee735f2704ae24d511eb0de01bea5be",
    "95fc6bca59b2ea35dfe71e7d747cabda05eefea44bb09d936568bad6ccae98961163a7652a2cfecd54599878f7166c6b03fe3eeaecb408570f5b56716c3718d5",
    "94fd54ce530f9208b47d06002d617982c8a16ec5c9088d5d5b324ecf430170df8a0abf1169bfd8e0c50fa7fb6d04348ec560935f4aa05f23d5787fa05a9eef1e",
    "95fc03d144032ba242c371ad82f9b4603842814e08351a3c38b020946064845bc1be021a021e667f58d5af01059ec07b40aa8141c0baf93800a7b19378f3fca2",
    "a8c968e9e20d6c9cea5208c6594133132ef009f94900bb47b8f0dac386cf9d288de4acfc9f1cf5c352cf161156db0ff4af6401e997e85ff87f843f36ae0e20be",
    "95fc6bca59b2ea35dfe71e7d747cabda05eefea44bb09d936568bad6ccae9896c05a9bcbb6efe03bcf99b9d57306a3e431d2691a484689f23c3a189b901e4e8a",
    "94fd54ce530f9208b47d06002d617982c8a16ec5c9088d5d5b324ecf430170df2773858f48c0453be705b5ee294bafcedab07209c3b2f600e7ff823ff600ec8f",
    "95fc03d144032ba242c371ad82f9b4603842814e08351a3c38b020946064845bd6198b7715637653688d344ee9fd1cbf0097227841dec0fc43fb06d3842ae951",
    "a8c968e9e20d6c9cea5208c6594133132ef009f94900bb47b8f0dac386cf9d28170a326ecd2b8c32a3661af102f26de79368b62c1699b4398427603424fb6d8f",
    "b71c91597393d46864d55358775660e5d138965d5265f8e12185e21815f8455fce92f01b5847704fdc8f5c62c1ce7bec8f54e3fc74d067552461f64ac49f75e5",
    "b71c91597393d47fec2a340fa56b9c73d39747dbaac7e6e1410e67b8a744f6bbf93ebf41de7e501d151bc19af4a53ff55ed43704d00715dfa05f786e6987ffb7",
    "b71c91597393d46864c75df413c78f71b3d8b032fd9f2933bd64f68e751f355f736ecd4405194de243ddf5940d526605dff575dd414a3da53fd5cd690aadd59e",
    "b71c86547652a38ba4621e227e577633d444d61266bf27fbd6dd251a46165fdf5fc247cd2a8f6c85e5ddea4dd3c64849a1753539c98286819b2592212788a5cd",
];

#[test]
fn sdd1_decomp_all_modes() {
    let mut rom = vec![0; 6 * MIB];
    for (header, block) in (0u8..16).zip(rom.chunks_exact_mut(1024)) {
        for (i, byte) in block.iter_mut().enumerate() {
            *byte = pattern(i);
        }
        block[0] = header << 4 | (block[0] & 15);
    }
    let mut sys = boot(
        Board::default(),
        Mapper::Sdd1,
        rom,
        RtcBootPolicy::FactoryCold,
    );
    out(&mut sys, 0x4800, 0x81);
    for (index, golden) in (0u32..).zip(SDD1_GOLDEN) {
        let source = 0xc0_0000 + index * 1024;
        program_dma(&mut sys, 0, source, 64, true);
        out(&mut sys, 0x4801, 1);
        let block: Vec<u8> = (0..64).map(|_| input(&mut sys, source)).collect();
        assert_eq!(block, bytes(golden));
        assert_eq!(input(&mut sys, 0x4801), 0);
        assert_eq!(input(&mut sys, 0x4800), 0x81);
    }
    for channel in [0, 7] {
        let start = 16 + u64::from(channel != 0) * 600_000;
        let mut trace = DmaReads {
            bank: 0xc0,
            ..DmaReads::default()
        };
        run(&mut sys, start, &mut ());
        program_dma(&mut sys, channel, 0xc0_8000, 0, true);
        out(&mut sys, 0x4801, 1 << channel);
        start_dma(&mut sys, channel, start);
        run(&mut sys, start + 149_907, &mut trace);
        let prefix = trace.bytes.len();
        assert!((1..65_536).contains(&prefix));
        let state = restore_bytes(&mut sys);
        run(&mut sys, start + 590_000, &mut trace);
        assert_eq!(trace.bytes, vec![0; 65_536]);
        assert_eq!(input(&mut sys, 0x4801), 0);
        restore(&mut sys, &state);
        let mut tail = DmaReads {
            bank: 0xc0,
            ..DmaReads::default()
        };
        run(&mut sys, start + 151_013, &mut tail);
        run(&mut sys, start + 590_000, &mut tail);
        assert_eq!(tail.bytes, trace.bytes[prefix..]);
        assert_eq!(input(&mut sys, 0x4800), 0x81);
    }
}

fn spc_fixture() -> System<Snes> {
    let mut rom = vec![0; 2 * MIB];
    for (mode, entry) in (0u8..4).zip(rom[MIB..MIB + 16].chunks_exact_mut(4)) {
        entry.copy_from_slice(&[mode, 0, 1, 0]);
    }
    for (i, byte) in rom[MIB + 256..].iter_mut().enumerate() {
        *byte = pattern(i);
    }
    boot(
        Board::default(),
        Mapper::Spc7110 { rtc: false },
        rom,
        RtcBootPolicy::FactoryCold,
    )
}

// Byte-level vectors calculated from the Stage 1 arithmetic interval and
// pixel history using a separate row-first tile evaluation.
const SPC_GOLDEN: [(&str, &str); 3] = [
    ("4c2d51317f1c53307d1d53307d1e3332", "311c301d301e321c"),
    (
        "32c9c432054de8fb0b24b1481681423cf06d03d0388647255c58fb0b9096053d",
        "e8fbb148423c03d04725fb0b053dbbc7",
    ),
    (
        "7afdc10299fdc534b3de41b1a9dec5a81e36b66e7955c2475b4e44d30c40efa6581ebfde864f413832f6039ea8b3e31981759d07cc5d2e5167d1343aa0f7a0ca",
        "c53441b1c5a8bfde4138039ee3193054c24744d3efa69d072e51343aa0cadf23",
    ),
];

#[test]
fn spc7110_decomp_modes_and_seek() {
    let mut sys = spc_fixture();
    out(&mut sys, 0x4804, 3);
    out(&mut sys, 0x4806, 0);
    assert_eq!(input(&mut sys, 0x480c), 0);
    assert_eq!(input(&mut sys, 0x4800), 0);
    assert_eq!(
        (input(&mut sys, 0x480a), input(&mut sys, 0x4809)),
        (255, 255)
    );
    assert_eq!(input(&mut sys, 0x58_9876), 0);
    for (mode, (golden, seek)) in (0u8..).zip(SPC_GOLDEN) {
        out(&mut sys, 0x4801, 0);
        out(&mut sys, 0x4804, mode);
        out(&mut sys, 0x4801, 0x77); // The directory entry has already been latched.
        out(&mut sys, 0x480b, 0);
        out(&mut sys, 0x4806, 0);
        assert_eq!(input(&mut sys, 0x480c), 0x80);
        let expected = bytes(golden);
        assert_eq!(sys.snes_peek(0x50_0000), expected.first().copied());
        assert_eq!(input(&mut sys, 0x4800), expected[0]);
        let cut = restore_bytes(&mut sys);
        let tail: Vec<u8> = (1..expected.len())
            .map(|_| input(&mut sys, 0x4800))
            .collect();
        assert_eq!(tail, expected[1..]);
        restore(&mut sys, &cut);
        let tail: Vec<u8> = (1..expected.len())
            .map(|i| input(&mut sys, 0x50_0000 + u32::try_from(i).unwrap()))
            .collect();
        assert_eq!(tail, expected[1..]);

        out(&mut sys, 0x480b, 3);
        out(&mut sys, 0x4805, 3);
        out(&mut sys, 0x4807, 2);
        out(&mut sys, 0x4806, 0);
        let seek = bytes(seek);
        let tile: Vec<u8> = (0..seek.len()).map(|_| input(&mut sys, 0x4800)).collect();
        assert_eq!(tile, seek);
    }
    out(&mut sys, 0x4801, 0);
    out(&mut sys, 0x4804, 2);
    out(&mut sys, 0x480b, 0);
    out(&mut sys, 0x4806, 0);
    program_dma(&mut sys, 7, 0x50_0000, 64, false);
    start_dma(&mut sys, 7, 0);
    let mut trace = DmaReads {
        bank: 0x50,
        ..DmaReads::default()
    };
    run(&mut sys, 2000, &mut trace);
    assert_eq!(trace.bytes, bytes(SPC_GOLDEN[2].0));
}

fn write_word(sys: &mut System<Snes>, reg: u32, value: u16) {
    let [lo, hi] = value.to_le_bytes();
    out(sys, reg, lo);
    out(sys, reg + 1, hi);
}

#[test]
fn spc7110_dataport_and_banking() {
    let mut rom = vec![0; 3 * MIB];
    for (i, byte) in rom[MIB..2 * MIB].iter_mut().enumerate() {
        *byte = pattern(i.wrapping_add(i >> 16));
    }
    rom[2 * MIB..].fill(0xc9);
    let mut sys = boot(
        Board::default(),
        Mapper::Spc7110 { rtc: false },
        rom,
        RtcBootPolicy::FactoryCold,
    );
    for register in 0x4831..=0x4833 {
        let window = 0xd0_0000 + (register - 0x4831) * 0x10_0000;
        out(&mut sys, register, 1);
        assert_eq!(input(&mut sys, window), 0);
        out(&mut sys, 0x4834, 1);
        assert_eq!(input(&mut sys, window), 0xc9);
        let mirror = 0x10_8000 + (register - 0x4831) * 0x10_0000;
        assert_eq!(input(&mut sys, mirror), 0xc9);
        out(&mut sys, register, 0);
        assert_eq!(input(&mut sys, window), pattern(0));
        out(&mut sys, 0x4834, 0);
    }
    out(&mut sys, 0x6000, 0x9b);
    assert_eq!(input(&mut sys, 0x6000), 0);
    out(&mut sys, 0x4830, 0x80);
    out(&mut sys, 0x6000, 0x25);
    assert_eq!(input(&mut sys, 0x80_6000), 0x25);
    out(&mut sys, 0x4830, 0);
    out(&mut sys, 0x6000, 0x3e);
    out(&mut sys, 0x4830, 0x80);
    assert_eq!(input(&mut sys, 0x6000), 0x25);

    for flags in 0u8..128 {
        out(&mut sys, 0x4818, 0);
        write_word(&mut sys, 0x4811, 0x0120);
        out(&mut sys, 0x4813, 0x02);
        write_word(&mut sys, 0x4814, 0xfffc);
        write_word(&mut sys, 0x4816, 0xfffa);
        out(&mut sys, 0x4818, flags | 0x80);
        assert_eq!(input(&mut sys, 0x4818), flags);
        let offset = if flags & 2 == 0 {
            0
        } else if flags & 8 == 0 {
            65_532
        } else {
            -4
        };
        let step = if flags & 1 == 0 {
            1
        } else if flags & 4 == 0 {
            65_530
        } else {
            -6
        };
        let read_pattern = |offset: i32| {
            let addr = usize::try_from(0x2_0120 + offset).unwrap();
            pattern(addr + (addr >> 16))
        };
        assert_eq!(input(&mut sys, 0x4810), read_pattern(offset));
        let adjusted = if flags & 16 == 0 {
            offset + step
        } else if flags & 2 == 0 {
            0
        } else {
            let wrapped = (65_532 + step).rem_euclid(65_536);
            if flags & 8 != 0 && wrapped >= 32_768 {
                wrapped - 65_536
            } else {
                wrapped
            }
        };
        assert_eq!(input(&mut sys, 0x4810), read_pattern(adjusted));
    }

    for (mode, trigger) in [(0x02, 0), (0x22, 0x4814), (0x42, 0x4815), (0x62, 0x481a)] {
        out(&mut sys, 0x4818, 0);
        write_word(&mut sys, 0x4811, 0x0100);
        out(&mut sys, 0x4813, 0);
        write_word(&mut sys, 0x4814, 4);
        out(&mut sys, 0x4818, mode);
        match trigger {
            0x4814 => out(&mut sys, trigger, 4),
            0x4815 => out(&mut sys, trigger, 0),
            _ => assert_eq!(input(&mut sys, 0x481a), 0),
        }
        assert_eq!(input(&mut sys, 0x4811), if trigger == 0 { 0 } else { 4 });
        assert_eq!(
            input(&mut sys, 0x4810),
            pattern(if trigger == 0 { 0x104 } else { 0x108 })
        );
    }
}

fn alu_result(sys: &mut System<Snes>) -> (u32, u16) {
    (
        u32::from_le_bytes([0x4828, 0x4829, 0x482a, 0x482b].map(|reg| input(sys, reg))),
        u16::from_le_bytes([0x482c, 0x482d].map(|reg| input(sys, reg))),
    )
}

#[test]
fn spc7110_alu_signed_unsigned_edge() {
    let mut sys = spc_fixture();
    for (signed, lhs, rhs, product) in [
        (0, 0xffff, 0xffff, 0xfffe_0001),
        (1, 0xfffe, 10, 0xffff_ffec),
        (1, 0xfffe, 0xffff, 2),
    ] {
        out(&mut sys, 0x482e, signed);
        write_word(&mut sys, 0x4820, lhs);
        write_word(&mut sys, 0x4822, 0xa5a5);
        write_word(&mut sys, 0x4824, rhs);
        assert_eq!(alu_result(&mut sys).0, product);
        assert_eq!(input(&mut sys, 0x482f), 1);
    }
    for (signed, lhs, rhs, quotient, remainder) in [
        (0, 0x1_0001u32, 3, 21_845, 2),
        (1, 20, 0xfffd, 0xffff_fffa, 2),
        (1, 0xffff_ffec, 3, 0xffff_fffa, 0xfffe),
        (0, 0x9876_5432, 0, 0, 0x5432),
        (1, 0x8000_0000, 0, 0, 0),
        (1, 0x8000_0000, 0xffff, 0x8000_0000, 0),
    ] {
        out(&mut sys, 0x482e, signed);
        for (reg, data) in (0x4820..).zip(lhs.to_le_bytes()) {
            out(&mut sys, reg, data);
        }
        write_word(&mut sys, 0x4826, rhs);
        assert_eq!(alu_result(&mut sys), (quotient, remainder));
        out(&mut sys, 0x482e, signed ^ 1);
        assert_eq!(alu_result(&mut sys), (quotient, remainder));
        assert_eq!(input(&mut sys, 0x482f), 1);
    }
}

#[test]
fn obc1_oam_staging_and_rmw() {
    let mut sys = boot(
        Board::default(),
        Mapper::Obc1 { mirrors: true },
        vec![0; MIB],
        RtcBootPolicy::FactoryCold,
    );
    for (selector, base) in [(0xa0, 0x7c00), (0xa1, 0x7800)] {
        out(&mut sys, 0x7ff5, selector);
        for index in 0u8..128 {
            out(&mut sys, 0x7ff6, index | 128);
            for (reg, value) in (0..4).zip([index, 0x81, 0x92, 0xa3]) {
                out(&mut sys, 0x7ff0 + reg, value);
                assert_eq!(input(&mut sys, base + 4 * u32::from(index) + reg), value);
            }
            let packed_addr = base + 0x200 + u32::from(index / 4);
            let shift = index % 4 * 2;
            out(&mut sys, packed_addr, 0x99);
            out(&mut sys, 0x7ff4, 0xff);
            let expected = 0x99 | (3 << shift);
            assert_eq!(input(&mut sys, 0x7ff4), expected);
            assert_eq!(input(&mut sys, packed_addr), expected);
            assert_eq!(input(&mut sys, 0x7ff6), index | 128);
        }
        assert_eq!(input(&mut sys, 0x7ff5), selector);
    }
    out(&mut sys, 0xf1_fff7, 0xab);
    assert_eq!(input(&mut sys, 0x7ff7), 0xab);
    assert_eq!(input(&mut sys, 0x70_7ff7), 0xab);
}

#[test]
fn srtc_board_decode_and_open_bus() {
    let mut sys = boot(
        Board::default(),
        Mapper::SharpRtc,
        vec![0; 5 * MIB],
        RtcBootPolicy::FactoryCold,
    );
    assert_eq!(input(&mut sys, 0x80_2800), 15);
    out(&mut sys, 0x7e_4000, 0xa5);
    assert_eq!(input(&mut sys, 0x80_2801), 0xa5);
    out(&mut sys, 0x80_2801, 13);
    assert_eq!(input(&mut sys, 0x00_2800), 15);
}

fn seed_policy(chip: RtcChipKind, nibbles: [u8; 16], phase: u16, elapsed: u64) -> RtcBootPolicy {
    RtcBootPolicy::ExplicitSeed {
        record: RtcPersistRecord {
            version: 1,
            chip,
            nibbles,
            subsecond_ticks: phase,
        },
        offline_elapsed_secs: elapsed,
    }
}

#[test]
fn rtc_lifecycle_determinism_and_persistence() {
    for (mapper, reg, chip, len) in [
        (Mapper::SharpRtc, 0x2800, RtcChipKind::SharpSrtc, 5 * MIB),
        (
            Mapper::Spc7110 { rtc: true },
            0x4841,
            RtcChipKind::EpsonRtc4513,
            2 * MIB,
        ),
    ] {
        let board = Board::default();
        let fixed = boot(board, mapper, vec![0; len], RtcBootPolicy::FixedEpoch);
        let (seed, _) = fixed.snes_rtc_persistence().unwrap();
        let policy = seed_policy(chip, seed.nibbles, 0x7fff, 86_400);
        let mut reference = boot(board, mapper, vec![0; len], policy);
        let mut replay = boot(
            board,
            mapper,
            vec![0; len],
            reference.snes_rtc_boot_policy().unwrap(),
        );
        assert_eq!(
            reference.snes_state_identity(),
            replay.snes_state_identity()
        );
        run(&mut reference, 347, &mut ());
        let state = restore_bytes(&mut reference);
        restore(&mut replay, &state);
        run(&mut reference, 2300, &mut ());
        for cut in [435, 891, 1617, 2300] {
            run(&mut replay, cut, &mut ());
        }
        assert_eq!(
            reference.snes_rtc_persistence(),
            replay.snes_rtc_persistence()
        );
        let trace: Vec<_> = (0..15).map(|_| input(&mut reference, reg)).collect();
        let replay_trace: Vec<_> = (0..15).map(|_| input(&mut replay, reg)).collect();
        assert_eq!(trace, replay_trace);

        let (_, generation) = replay.snes_rtc_persistence().unwrap();
        assert!(!generation.dirty, "a tick is not a write");
        if chip == RtcChipKind::SharpSrtc {
            out(&mut replay, 0x2801, 14);
            out(&mut replay, 0x2801, 4);
        } else {
            replay.with_machine(|m| {
                let rtc = m.state.misc.as_mut().unwrap().epson.as_mut().unwrap();
                rtc.index = 0;
                rtc.write_register(board, 9);
            });
        }
        let (before_reset, current) = replay.snes_rtc_persistence().unwrap();
        assert_eq!(current.generation, generation.generation + 1);
        replay.snes_confirm_rtc_flushed(generation.generation);
        assert!(replay.snes_rtc_persistence().unwrap().1.dirty);
        replay.snes_confirm_rtc_flushed(current.generation);
        assert!(!replay.snes_rtc_persistence().unwrap().1.dirty);

        assert!(replay.snes_reset_at(Time::snes_master(2300)));
        run(&mut replay, 2301, &mut ());
        assert_eq!(
            replay.snes_rtc_persistence().unwrap().0.nibbles,
            before_reset.nibbles
        );
        if chip == RtcChipKind::SharpSrtc {
            assert_eq!(input(&mut replay, reg), 15);
        } else {
            assert_eq!(input(&mut replay, 0x4840), 0);
        }
    }
}

/// A state holds the running clock, so it does not matter how the clock of the
/// session was started (ADR-0069 S6). The fingerprints are those of a factory
/// cold start from before that rule, so its states still load.
#[test]
fn a_state_loads_after_a_start_with_other_seconds_away() {
    const SHARP: [u8; 16] = [
        81, 217, 223, 66, 88, 164, 33, 27, 152, 69, 159, 23, 149, 9, 166, 39,
    ];
    const EPSON: [u8; 16] = [
        135, 5, 76, 216, 49, 138, 8, 147, 17, 210, 210, 160, 108, 245, 103, 208,
    ];
    for (mapper, chip, len, fingerprint) in [
        (Mapper::SharpRtc, RtcChipKind::SharpSrtc, 5 * MIB, SHARP),
        (
            Mapper::Spc7110 { rtc: true },
            RtcChipKind::EpsonRtc4513,
            2 * MIB,
            EPSON,
        ),
    ] {
        let start = |policy| boot(Board::default(), mapper, vec![0; len], policy);
        let kept = [1, 0, 2, 0, 3, 0, 4, 0, 5, 6, 0, 10, 0, 0, 0, 0];
        let mut first = start(RtcBootPolicy::FactoryCold);
        run(&mut first, 347, &mut ());
        let bytes = file(&mut first);
        let identity = first.snes_state_identity().0;
        for policy in [
            RtcBootPolicy::FactoryCold,
            seed_policy(chip, kept, 5, 0),
            seed_policy(chip, kept, 5, 86_400),
        ] {
            let mut later = start(policy);
            assert_eq!(later.snes_state_identity().0, identity);
            load(&mut later, &bytes);
            assert_eq!(later.snes_rtc_persistence(), first.snes_rtc_persistence());
        }
        assert_eq!(identity, fingerprint);
    }
}

fn file(sys: &mut System<Snes>) -> Vec<u8> {
    let mut scratch = sys.state_scratch();
    let (size, _) = sys.snes_file_requirements(&mut scratch).unwrap();
    let mut bytes = vec![0; size];
    let used = sys.save_snes_file(&mut bytes, &mut scratch).unwrap();
    bytes.truncate(used);
    bytes
}

fn load(sys: &mut System<Snes>, bytes: &[u8]) {
    let mut scratch = sys.state_scratch();
    let (_, entries) = sys.snes_file_requirements(&mut scratch).unwrap();
    let mut directory = top_state::file::Directory::new(entries);
    sys.load_snes_file(bytes, &mut scratch, &mut directory)
        .unwrap();
}

/// The CPU polls each clock through its ports while a second passes. The reset
/// falls on an edge that the S-CPU clock shares with the APU, and on one that
/// it does not.
#[test]
#[allow(clippy::too_many_lines)] // Two port programs and one comparison.
fn play_fast_counts_cartridge_clocks_like_the_reference() {
    const WAIT: [u8; 5] = [0xad, 0x42, 0x48, 0x10, 0xfb]; // LDA $4842 / BPL -5
    fn store(code: &mut Vec<u8>, reg: u16, value: u8) {
        let [lo, hi] = reg.to_le_bytes();
        code.extend([0xa9, value, 0x8d, lo, hi]);
    }
    fn branch_back(code: &mut Vec<u8>, opcode: u8, start: usize) {
        let back = u8::try_from(256 - (code.len() + 2 - start)).unwrap();
        code.extend([opcode, back]);
    }
    /// `LDX #count`, then `LDA port / STA $10,X`, `wait`, `DEX / BNE`.
    fn read_all(code: &mut Vec<u8>, port: u16, count: u8, wait: &[u8]) {
        let [lo, hi] = port.to_le_bytes();
        code.extend([0xa2, count]);
        let start = code.len();
        code.extend([0xad, lo, hi, 0x95, 0x10]);
        code.extend(wait);
        code.push(0xca);
        branch_back(code, 0xd0, start);
    }

    let mut epson = vec![0x78, 0xd8]; // SEI / CLD
    store(&mut epson, 0x4840, 1);
    for nibble in [3, 13, 10] {
        // Write control D: start a 30-second adjustment, calendar on.
        store(&mut epson, 0x4841, nibble);
        epson.extend(WAIT);
    }
    let start = epson.len();
    store(&mut epson, 0x4840, 0);
    store(&mut epson, 0x4840, 1);
    for nibble in [12, 0] {
        store(&mut epson, 0x4841, nibble);
        epson.extend(WAIT);
    }
    read_all(&mut epson, 0x4841, 16, &WAIT);
    branch_back(&mut epson, 0x80, start);

    let mut sharp = vec![0x78, 0xd8];
    let start = sharp.len();
    store(&mut sharp, 0x2801, 13);
    read_all(&mut sharp, 0x2800, 15, &[]);
    branch_back(&mut sharp, 0x80, start);

    for (mapper, chip, len, code) in [
        (
            Mapper::Spc7110 { rtc: true },
            RtcChipKind::EpsonRtc4513,
            2 * MIB,
            epson,
        ),
        (Mapper::SharpRtc, RtcChipKind::SharpSrtc, 5 * MIB, sharp),
    ] {
        // The same 32 KiB in every half bank, whichever way the board wires it.
        let mut half = vec![0; 0x8000];
        half[..code.len()].copy_from_slice(&code);
        half[0x7ffc..0x7ffe].copy_from_slice(&0x8000u16.to_le_bytes());
        let rom: Vec<u8> = half.iter().copied().cycle().take(len).collect();
        let play = |policy| {
            System::snes_boot_with_rtc(
                Board::default(),
                mapper,
                rom.clone().into_boxed_slice(),
                RAM,
                PowerOnPolicy::Zeroed,
                NonZeroU64::MIN,
                IplRequest::OpenIpl,
                BootMode::Play,
                policy,
            )
            .unwrap()
        };
        let (seed, _) = play(RtcBootPolicy::FixedEpoch)
            .snes_rtc_persistence()
            .unwrap();
        let policy = seed_policy(chip, seed.nibbles, 0x7fff - 50, 0);
        for reset_at in [None, Some(25_001), Some(39_375)] {
            assert_play_matches_reference(|| play(policy), reset_at);
        }
    }
}
