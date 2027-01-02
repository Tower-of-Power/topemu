// SPDX-License-Identifier: MPL-2.0
//! Board logic tests. Every image here is made up, and so is the key.
use crate::{
    cart::{
        Cartridge, CartridgeBoard, CartridgeHeader, CartridgeImage, G1_TICKS_PER_BYTE, G1Direction,
        G1DmaRequest, HEADER_BYTES, REG_FILE_HI, REG_FILE_LO, REG_FILE_RECORD, REG_PIO_DATA,
        REG_PROG_HI, REG_PROG_LO, REG_RECORD, StreamSource,
    },
    protection::{BoardLogic, ProtectionError},
};
use alloc::{boxed::Box, vec, vec::Vec};

const KEY: u8 = 0x5B;
const DATA_BASE: usize = 0x1000;
const PROGRAM_BYTES: usize = 0x200;
const SIZE: usize = 0x3000;
/// File data of records 0 and 1, relative to the data base.
const ORIGINS: [usize; 2] = [0x400, 0x800];

/// The board logic run backwards, to make the ROM bytes of a test cartridge.
struct Sealer {
    logic: BoardLogic,
    /// Stored word that gives each output word at address 0.
    inverse: Vec<u16>,
}

impl Sealer {
    fn new(key: u8) -> Self {
        let logic = BoardLogic::keyed(key).unwrap();
        let mut inverse = vec![0; 0x1_0000];
        for stored in 0..=u16::MAX {
            inverse[usize::from(logic.dma_word(0, stored))] = stored;
        }
        Self { logic, inverse }
    }

    /// The address and the stored word meet in an XOR of moved bits. So the
    /// address part is itself a stored word, and it can be taken out.
    fn seal(&self, plain: &[u8]) -> Box<[u8]> {
        (0u64..)
            .step_by(2)
            .zip(plain.chunks_exact(2))
            .flat_map(|(addr, word)| {
                let address = self.inverse[usize::from(self.logic.dma_word(addr, 0))];
                let word = self.inverse[usize::from(u16::from_le_bytes([word[0], word[1]]))];
                (address ^ word).to_le_bytes()
            })
            .collect()
    }
}

/// The restored cartridge: header, program that adds up to [`KEY`], and a data
/// area with two directory records.
fn plain_cartridge() -> Vec<u8> {
    let mut plain: Vec<u8> = (0..SIZE)
        .map(|n| (n * 37 + (n >> 8) * 101 + 11).to_le_bytes()[0])
        .collect();
    let long = |plain: &mut Vec<u8>, at: usize, value: usize| {
        plain[at..at + 4].copy_from_slice(&u32::try_from(value).unwrap().to_le_bytes());
    };
    plain[..0x10].copy_from_slice(b"TEST_BOARD      ");
    long(&mut plain, 0x58, DATA_BASE);
    long(&mut plain, 0x60, HEADER_BYTES as usize);
    long(&mut plain, 0x68, PROGRAM_BYTES);
    for (record, origin) in ORIGINS.into_iter().enumerate() {
        long(&mut plain, DATA_BASE + record * 64 + 8, origin);
    }
    let last = HEADER_BYTES as usize + PROGRAM_BYTES - 1;
    let sum = plain[HEADER_BYTES as usize..last]
        .iter()
        .fold(0u8, |sum, byte| sum.wrapping_add(byte.rotate_left(4)));
    plain[last] = KEY.wrapping_sub(sum).rotate_left(4);
    plain
}

fn mount(plain: &[u8], key: u8) -> Result<Cartridge, ProtectionError> {
    mount_sealed(Sealer::new(KEY).seal(plain), key)
}

fn mount_sealed(roms: Box<[u8]>, key: u8) -> Result<Cartridge, ProtectionError> {
    let mut image = CartridgeImage::new(CartridgeBoard::Type1, SIZE, 0x0100_0000, 0xFF).unwrap();
    image.place_socket(0, roms).unwrap();
    Cartridge::keyed(image, key)
}

/// Runs one DMA of `length` bytes from the selected stream.
fn dma(cart: &mut Cartridge, length: u32) -> Vec<u8> {
    cart.start_dma(
        0,
        G1DmaRequest {
            dest: 0x0C00_0000,
            length,
            direction: G1Direction::FromCart,
            allowed_range: None,
        },
    )
    .unwrap();
    finish(cart)
}

fn finish(cart: &mut Cartridge) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(due) = cart.next_dma_deadline() {
        let mut unit = [0; 32];
        let commit = cart.commit_dma_unit(due, &mut unit).unwrap();
        out.extend_from_slice(&unit[..commit.len]);
    }
    out
}

#[test]
fn vectors_worked_out_by_hand_from_the_description() {
    // (key, byte address, stored word, output)
    for (key, addr, stored, output) in [
        // Nothing set: entry 0 of the four tables, 11 | 13<<5 | 1<<9 | 3<<13.
        (0x00, 0, 0x0000, 0x63AB),
        // Stored bit 0 moves to bit 8: entry 8 of the second table, 12.
        (0x00, 0, 0x0001, 0x638B),
        // Stored bit 8 moves to bit 6: entry 2 of the second table, 9.
        (0x00, 0, 0x0100, 0x632B),
        // Word address bit 0 stays at bit 0: entry 1 of the first table, 8.
        (0x00, 0x0000_0002, 0x0000, 0x63A8),
        // Word address bit 8 moves to bit 3: entry 8 of the first table, 5.
        (0x00, 0x0000_0200, 0x0000, 0x63A5),
        // Order 1 moves bits 15 and 0 to bits 9 and 11, so the third field is
        // 5. Set 1 gives 9 | 5<<5 | 1<<9 | 1<<13, then XOR 547A.
        (0x5B, 0, 0x8001, 0x76D3),
        // All data bits and all address bits cancel. Set 2, entry 0: 17 |
        // 15<<5 | 6<<9 | 5<<13, then XOR A1E8.
        (0xE8, 0x0001_FFFE, 0xFFFF, 0x0C19),
        // Order 2 moves bit 14 to bit 10, and word address bit 3 moves to
        // bit 1. Set 3: 9 | 10<<5 | 15<<9 | 6<<13, then XOR 8DD6.
        (0xB5, 0x0000_0010, 0x4000, 0x529F),
    ] {
        let logic = BoardLogic::keyed(key).unwrap();
        assert_eq!(logic.key(), Some(key));
        assert_eq!(
            logic.dma_word(addr, stored),
            output,
            "key {key:02X} address {addr:X} word {stored:04X}"
        );
    }
}

fn digest(words: impl Iterator<Item = u16>) -> u32 {
    words.fold(0x811C_9DC5, |hash: u32, word| {
        (hash ^ u32::from(word)).wrapping_mul(0x0100_0193)
    })
}

#[test]
fn every_bit_order_and_substitution_set_covers_all_words() {
    // Digests of all 65,536 words, from a separate program that reads the
    // tables out of the reference. One per key 00, 10 .. F0.
    let expected: [u32; 16] = [
        0xF7A8_B5C5,
        0xB547_7DC5,
        0x702E_49C5,
        0x470D_E9C5,
        0x3E7A_1DC5,
        0x5453_65C5,
        0xCE45_95C5,
        0xB6E9_2DC5,
        0x1A77_BDC5,
        0xE171_25C5,
        0xF49C_A5C5,
        0x818A_4DC5,
        0x725F_F5C5,
        0x9363_F5C5,
        0x899F_EDC5,
        0x7954_D5C5,
    ];
    for (key, expected) in (0..=0xF0u8).step_by(16).zip(expected) {
        let logic = BoardLogic::keyed(key).unwrap();
        let words = (0..=u16::MAX).map(|word| logic.dma_word(0, word));
        assert_eq!(digest(words), expected, "key {key:02X}");
    }
}

#[test]
fn all_sixteen_constants_are_applied_last_or_refused() {
    let constants = [
        Some(0x0000),
        None,
        Some(0x97CF),
        Some(0x4BE3),
        Some(0x2255),
        Some(0x8DD6),
        None,
        Some(0xC6A2),
        Some(0xA1E8),
        Some(0xB3BF),
        Some(0x3B1A),
        Some(0x547A),
        None,
        Some(0x935F),
        None,
        None,
    ];
    for (row, constant) in (0u8..).zip(constants) {
        let key = 0x90 | row;
        let Some(constant) = constant else {
            assert_eq!(
                BoardLogic::keyed(key),
                Err(ProtectionError::UnknownConstant { key })
            );
            continue;
        };
        let base = BoardLogic::keyed(0x90).unwrap();
        let logic = BoardLogic::keyed(key).unwrap();
        for word in [0x0000, 0x1234, 0xFFFF] {
            let expected: u16 = base.dma_word(0x40, word) ^ constant;
            assert_eq!(logic.dma_word(0x40, word), expected, "row {row}");
        }
    }
}

#[test]
fn both_address_bytes_take_part_and_the_pattern_repeats_every_128_kib() {
    let logic = BoardLogic::keyed(0x00).unwrap();
    let words = (0..0x2_0000).step_by(2).map(|addr| logic.dma_word(addr, 0));
    assert_eq!(digest(words), 0x7C2A_F9C5);

    for addr in [0x0000, 0x0002, 0x01FE, 0x0200, 0x1_FE00, 0x1_FFFE] {
        for far in [0x2_0000, 0x0800_0000, 0x1000_0000] {
            assert_eq!(
                logic.dma_word(addr + far, 0xA55A),
                logic.dma_word(addr, 0xA55A)
            );
        }
    }
    assert_eq!(BoardLogic::Plain.dma_word(0x1_FFFE, 0xA55A), 0xA55A);
    assert_eq!(BoardLogic::Plain.key(), None);
}

#[test]
fn guard_accepts_the_right_key_and_names_what_is_wrong_otherwise() {
    let plain = plain_cartridge();
    let cart = mount(&plain, KEY).unwrap();
    // The data base comes from the restored header, not from the board.
    assert_eq!(cart.image().data_base() as usize, DATA_BASE);
    assert_eq!(cart.logic().key(), Some(KEY));
    let header = CartridgeHeader::parse(cart.image(), cart.logic()).unwrap();
    assert_eq!(&header.board_id, b"TEST_BOARD      ");
    assert_eq!(cart.plain_bytes::<65>(0), plain[..65]);
    assert_eq!(cart.plain_bytes::<64>(0x10), plain[0x10..0x50]);
    assert_eq!(header.program_offset, HEADER_BYTES);
    assert_eq!(header.program_bytes as usize, PROGRAM_BYTES);
    // Without the logic the same header is noise.
    assert_ne!(
        CartridgeHeader::parse(cart.image(), &BoardLogic::Plain),
        Some(header)
    );

    // Any other documented key is refused, and an undocumented one before
    // anything is read.
    let sealed = Sealer::new(KEY).seal(&plain);
    for key in 0..=u8::MAX {
        let result = mount_sealed(sealed.clone(), key).map(drop);
        match key & 0x0F {
            _ if key == KEY => assert_eq!(result, Ok(())),
            1 | 6 | 12 | 14 | 15 => {
                assert_eq!(result, Err(ProtectionError::UnknownConstant { key }));
            }
            _ => assert!(result.is_err(), "key {key:02X}"),
        }
    }

    // One changed byte, at both ends of the range and in the middle.
    let start = HEADER_BYTES as usize;
    for at in [start, start + 0x81, start + PROGRAM_BYTES - 1] {
        let mut changed = plain.clone();
        changed[at] ^= 0x10;
        // Bit 4 is bit 0 once the nibbles are exchanged.
        let sum = if plain[at] & 0x10 == 0 {
            KEY + 1
        } else {
            KEY - 1
        };
        assert_eq!(
            mount(&changed, KEY).map(drop),
            Err(ProtectionError::Checksum { key: KEY, sum })
        );
    }
    // The header and what follows the program are outside the sum.
    for at in [0, start - 1, start + PROGRAM_BYTES] {
        let mut changed = plain.clone();
        changed[at] ^= 0x10;
        assert!(mount(&changed, KEY).is_ok(), "byte {at:X}");
    }
}

#[test]
fn guard_refuses_a_header_that_points_outside_the_program() {
    let with = |at: usize, value: u32| {
        let mut plain = plain_cartridge();
        plain[at..at + 4].copy_from_slice(&value.to_le_bytes());
        mount(&plain, KEY).map(drop)
    };
    for base in [0, 0x1001, SIZE.try_into().unwrap(), u32::MAX] {
        assert_eq!(
            with(0x58, base),
            Err(ProtectionError::DataBase { base }),
            "data base {base:X}"
        );
    }
    let bytes = u32::try_from(PROGRAM_BYTES).unwrap();
    for offset in [0, 0xFE, 0x0F00, u32::MAX] {
        assert_eq!(
            with(0x60, offset),
            Err(ProtectionError::ProgramRange { offset, bytes })
        );
    }
    for bytes in [0, 0x0F01, u32::MAX] {
        assert_eq!(
            with(0x68, bytes),
            Err(ProtectionError::ProgramRange {
                offset: HEADER_BYTES,
                bytes
            })
        );
    }
}

#[test]
fn dma_words_are_restored_and_pio_words_are_not() {
    let plain = plain_cartridge();
    let sealed = Sealer::new(KEY).seal(&plain);
    let mut cart = mount(&plain, KEY).unwrap();
    for word in [0u16, 0x80, 0x123] {
        cart.write_reg(REG_PROG_HI, 0);
        cart.write_reg(REG_PROG_LO, word);
        let at = usize::from(word) * 2;
        let stored = u16::from_le_bytes([sealed[at], sealed[at + 1]]);
        assert_eq!(cart.read_reg(REG_PIO_DATA), Some(stored));
        assert_eq!(cart.peek_unit(32)[..], plain[at..at + 32]);
        assert_eq!(dma(&mut cart, 0x60), plain[at..at + 0x60]);
    }
    cart.write_reg(REG_RECORD, 1);
    assert_eq!(dma(&mut cart, 64), plain[DATA_BASE + 64..DATA_BASE + 128]);
}

#[test]
fn file_origin_is_restored_and_every_file_register_places_the_stream() {
    let plain = plain_cartridge();
    let mut cart = mount(&plain, KEY).unwrap();
    let file = |record: usize, word: usize| {
        let at = DATA_BASE + ORIGINS[record] + word * 2;
        &plain[at..at + 32]
    };
    cart.write_reg(REG_FILE_RECORD, 0);
    assert_eq!(cart.state().file_origin as usize, ORIGINS[0]);
    cart.write_reg(REG_FILE_HI, 0);
    cart.write_reg(REG_FILE_LO, 3);
    assert_eq!(cart.peek_unit(32)[..], *file(0, 3));

    // The record register after the offset: the stream moves at once, with the
    // offset that the latch holds.
    cart.write_reg(REG_FILE_RECORD, 1);
    assert_eq!(cart.state().file_origin as usize, ORIGINS[1]);
    assert_eq!(cart.peek_unit(32)[..], *file(1, 3));
    assert_eq!(dma(&mut cart, 32), file(1, 3));
    // The DMA moved the stream, not the latches. The same record starts again.
    cart.write_reg(REG_FILE_RECORD, 1);
    assert_eq!(dma(&mut cart, 32), file(1, 3));
    // The offset after the record register.
    cart.write_reg(REG_FILE_LO, 5);
    assert_eq!(dma(&mut cart, 32), file(1, 5));

    // The record register alone takes the source from another selector.
    cart.write_reg(REG_PROG_LO, 0);
    cart.write_reg(REG_FILE_RECORD, 0);
    assert_eq!(cart.state().source, StreamSource::File);
    assert_eq!(dma(&mut cart, 32), file(0, 5));
}

#[test]
fn odd_lengths_restore_the_same_bytes_as_whole_words() {
    let plain = plain_cartridge();
    for length in [1u32, 2, 31, 33, 63, 65] {
        let mut cart = mount(&plain, KEY).unwrap();
        cart.write_reg(REG_PROG_LO, 0x90);
        let split = 0x120 + length as usize;
        assert_eq!(dma(&mut cart, length), plain[0x120..split]);
        // The next transfer starts in the middle of a word.
        assert_eq!(dma(&mut cart, 35), plain[split..split + 35]);
    }
}

#[test]
fn state_saved_inside_a_dma_continues_on_another_mount() {
    let plain = plain_cartridge();
    let mut cart = mount(&plain, KEY).unwrap();
    cart.write_reg(REG_PROG_LO, 0x80);
    cart.start_dma(
        0,
        G1DmaRequest {
            dest: 0x0C00_0000,
            length: 101,
            direction: G1Direction::FromCart,
            allowed_range: None,
        },
    )
    .unwrap();
    let mut unit = [0; 32];
    cart.commit_dma_unit(32 * G1_TICKS_PER_BYTE, &mut unit)
        .unwrap();
    assert_eq!(unit[..], plain[0x100..0x120]);
    let saved = cart.save_state();

    let mut other = mount(&plain, KEY).unwrap();
    other.load_state(saved).unwrap();
    let rest = finish(&mut other);
    assert_eq!(rest, plain[0x120..0x165]);
    assert_eq!(rest, finish(&mut cart));
    assert_eq!(cart.state(), other.state());
}
