// SPDX-License-Identifier: MPL-2.0
//! The chip itself is tested in its crate. These tests compare what the port
//! gives with a second chip that gets the source words that the map names.
//! The ROM contents and the key are made up.

use super::super::{
    ADDR_AUTO_ADVANCE_BIT, Cartridge, DMA_ENDPOINT_BIT, REG_DMA_ADDR_HI, REG_DMA_ADDR_LO,
    REG_PIO_ADDR_HI, REG_PIO_ADDR_LO, REG_PIO_DATA,
    population::{Layout, Socket},
};
use super::{Board, M2_MAP_MODE_BIT, RAM_SELECT_BIT, Sega315_5881};
use alloc::vec::Vec;

const KEY: u32 = 0x0123_4567;
const PORT: u32 = DMA_ENDPOINT_BIT | 0x1_fffe;
const MIB: u32 = 1 << 20;

fn rom_byte(seed: u32, at: u32) -> u8 {
    at.wrapping_mul(0x9e37_79b9).rotate_left(seed).to_le_bytes()[3]
}

fn cart() -> Cartridge {
    let mut board = Board::new(Layout::Mask7919A, None).unwrap();
    for (socket, size, seed) in [(Socket::Program, 4, 5), (Socket::Data(0), 8, 11)] {
        let rom = (0..size * MIB).map(|at| rom_byte(seed, at)).collect();
        board.fit(socket, rom).unwrap();
    }
    Cartridge::populated(board, Some(KEY)).unwrap()
}

fn latch(cart: &mut Cartridge, ports: [u16; 2], value: u32) {
    let [b0, b1, b2, b3] = value.to_le_bytes();
    assert!(cart.write_reg(ports[0], u16::from_le_bytes([b2, b3])));
    assert!(cart.write_reg(ports[1], u16::from_le_bytes([b0, b1])));
}

fn write(cart: &mut Cartridge, at: u32, value: u16) {
    let ports = [REG_PIO_ADDR_HI, REG_PIO_ADDR_LO];
    latch(cart, ports, DMA_ENDPOINT_BIT | at);
    assert!(cart.write_reg(REG_PIO_DATA, value));
}

fn begin(cart: &mut Cartridge, source: u32, sequence: u16) {
    let [b0, b1, b2, b3] = source.to_le_bytes();
    write(cart, 0x1_fff8, u16::from_le_bytes([b0, b1]));
    write(cart, 0x1_fffa, u16::from_le_bytes([b2, b3]));
    write(cart, 0x1_fffc, sequence);
}

fn read(cart: &mut Cartridge, address: u32, count: usize) -> Vec<u16> {
    latch(cart, [REG_PIO_ADDR_HI, REG_PIO_ADDR_LO], address);
    (0..count)
        .map(|_| cart.read_reg(REG_PIO_DATA).unwrap().unwrap())
        .collect()
}

fn expected(source: u32, sequence: u16, count: usize, word: impl Fn(u32) -> u16) -> Vec<u16> {
    let mut chip = Sega315_5881::new(KEY);
    chip.begin(source, sequence);
    core::iter::repeat_with(|| chip.clock(word(chip.state().source())))
        .flatten()
        .take(count)
        .collect()
}

#[test]
fn the_port_gives_the_stream_of_a_rom_address() {
    let mut cart = cart();
    // Byte address of the source, its ROM and the place in it.
    for (at, seed, local) in [(0x2000, 5, 0x2000), (12 * MIB + 0x40, 11, 4 * MIB + 0x40)] {
        let plain = expected(at / 2, 0x5a5a, 600, |source| {
            let at = local + (source * 2 - at);
            u16::from_be_bytes([rom_byte(seed, at), rom_byte(seed, at + 1)])
        });
        // The chip keeps its lines from stream to stream, so it starts clear.
        cart.reset();
        begin(&mut cart, at / 2, 0x5a5a);
        assert_eq!(read(&mut cart, PORT, 300), plain[..300]);
        // A look at the port does not take the word.
        for _ in 0..2 {
            assert_eq!(cart.peek_reg(REG_PIO_DATA), Some(plain[300]));
        }
        // The bank size of the host and its ROM reads do not reach the chip.
        read(&mut cart, M2_MAP_MODE_BIT | ADDR_AUTO_ADVANCE_BIT, 3);
        assert_eq!(read(&mut cart, PORT, 300), plain[300..]);
    }
}

#[test]
fn a_stream_can_come_from_the_work_ram_and_wraps_in_it() {
    let mut cart = cart();
    let words: Vec<u16> = (0..0x8000_u32)
        .map(|n| u16::from_le_bytes([rom_byte(3, n), rom_byte(9, n)]))
        .collect();
    // The latch runs from the last words of the RAM on to its start.
    let start = DMA_ENDPOINT_BIT | ADDR_AUTO_ADVANCE_BIT | RAM_SELECT_BIT;
    let ports = [REG_PIO_ADDR_HI, REG_PIO_ADDR_LO];
    latch(&mut cart, ports, start + 0xfff0);
    for at in 0x7ff8..0x7ff8 + 0x8000 {
        assert!(cart.write_reg(REG_PIO_DATA, words[at % 0x8000]));
    }
    // The host writes the low byte first, and the chip takes it as the high one.
    let source = |at: u32| words[at as usize % 0x8000].swap_bytes();
    let plain = expected(0x0100_7ff8, 0x1234, 400, source);
    begin(&mut cart, 0x0100_7ff8, 0x1234);
    assert_eq!(read(&mut cart, PORT, 400), plain);
}

#[test]
fn each_register_starts_a_stream_and_no_other_offset_moves_it() {
    let mut cart = cart();
    let mut chip = Sega315_5881::new(KEY);
    for (at, value, source, sequence) in [
        (0x1_fff8, 0x3456, 0x3456, 0),
        (0x1_fffa, 0x0012, 0x0012_3456, 0),
        (0x1_fffc, 0x0007, 0x0012_3456, 7),
        // Address bits 18 to 29 do not select anything.
        (0x3ffd_fff8, 0x2222, 0x0012_2222, 7),
    ] {
        write(&mut cart, at, value);
        chip.begin(source, sequence);
        assert_eq!(cart.cipher().unwrap().chip().state(), chip.state());
    }

    read(&mut cart, PORT, 10);
    let place = *cart.cipher().unwrap().chip().state();
    write(&mut cart, 0x1_fff6, 0xffff);
    write(&mut cart, 0x1_fffe, 0xffff);
    for at in [0, 0x1_fff8, RAM_SELECT_BIT, RAM_SELECT_BIT | 0x1_fffe] {
        assert_eq!(read(&mut cart, DMA_ENDPOINT_BIT | at, 1), [0xffff]);
    }
    for mode in [0, ADDR_AUTO_ADVANCE_BIT] {
        latch(&mut cart, [REG_DMA_ADDR_HI, REG_DMA_ADDR_LO], PORT | mode);
        let mut bytes = [0; 4];
        cart.peek_dma_bytes(0, &mut bytes);
        assert_eq!(bytes, [0xff; 4]);
    }
    assert_eq!(*cart.cipher().unwrap().chip().state(), place);
}

#[test]
fn address_bits_18_to_29_select_nothing_for_reads_either() {
    let mut cart = cart();
    begin(&mut cart, 0x1000, 0x5a5a);
    let plain = read(&mut cart, PORT, 13);
    cart.reset();
    begin(&mut cart, 0x1000, 0x5a5a);
    let mut words = Vec::new();
    for bit in 18..30 {
        words.extend(read(&mut cart, PORT | (1 << bit), 1));
        assert_eq!(cart.peek_reg(REG_PIO_DATA), Some(plain[words.len()]));
    }
    assert_eq!(words, plain[..12]);
    assert_eq!(
        read(&mut cart, PORT | (1 << 29) | RAM_SELECT_BIT, 1),
        [0xffff]
    );
}

#[test]
fn a_reset_clears_the_work_ram_and_the_stream() {
    let mut cart = cart();
    write(&mut cart, RAM_SELECT_BIT | 0x1234, 0xabcd);
    begin(&mut cart, 0x1000, 3);
    read(&mut cart, PORT, 5);
    let port = cart.cipher().unwrap();
    assert_eq!(port.ram().bytes()[0x1234..0x1236], [0xcd, 0xab]);
    cart.reset();
    let port = cart.cipher().unwrap();
    assert!(port.ram().bytes().iter().all(|&byte| byte == 0));
    assert_eq!(port.chip().state(), Sega315_5881::new(KEY).state());
}
