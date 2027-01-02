// SPDX-License-Identifier: MPL-2.0
//! Address decoder of the Capcom game board. Every word of the synthetic
//! ROMs holds its own position, so that a wrong page cannot pass.

use top_arcade_psx::capcom::{
    COUNTRY_LEN, GameBoard, Kicks, LARGEST_DATA, PAGE_LEN, PAGES, Select, SocketError, Sockets,
};
use top_state::{Pod, Put};

const BANK: u32 = 0x1fb0_0000;
const COMMAND: u32 = 0x1fb6_0000;
const COUNTRY: u32 = 0x1fb8_0000;
const IDLE: Kicks = Kicks([0; 2]);
/// Marks the words of the country program.
const MARK: u32 = 0xc000_0000;

fn numbered(len: usize, mark: u32) -> Vec<u8> {
    (0..u32::try_from(len).unwrap())
        .step_by(4)
        .flat_map(|at| (at | mark).to_le_bytes())
        .collect()
}

/// Country program and game data for pages 0 and 1 only.
fn roms() -> (Vec<u8>, Vec<u8>) {
    (numbered(COUNTRY_LEN, MARK), numbered(3 * PAGE_LEN, 0))
}

#[test]
fn the_fixed_part_stays_and_the_page_moves() {
    let (country, data) = roms();
    let sockets = Sockets::new(&country, &data).unwrap();
    let mut board = GameBoard::new();
    let read = |board: &GameBoard, at| board.read_word(&sockets, IDLE, at).unwrap();
    // After a reset the window shows the first 8 MiB in one piece.
    for at in [0, 4, 0x3f_fffc, 0x40_0000, 0x7f_fffc] {
        assert_eq!(read(&board, 0x1f00_0000 + at), at);
    }
    assert_eq!(board.write(BANK, 1), None);
    assert_eq!(board.page(), 1);
    assert_eq!(read(&board, 0x1f00_0000), 0);
    assert_eq!(read(&board, 0x1f3f_fffc), 0x3f_fffc);
    assert_eq!(read(&board, 0x1f40_0000), 0x80_0000);
    assert_eq!(read(&board, 0x1f7f_fffc), 0xbf_fffc);
    // The country program does not move.
    assert_eq!(read(&board, COUNTRY), MARK);
    assert_eq!(read(&board, 0x1fbf_fffc), MARK | 0x7_fffc);
}

#[test]
fn a_page_without_a_rom_reads_ones_and_keeps_its_number() {
    let (country, data) = roms();
    let sockets = Sockets::new(&country, &data).unwrap();
    let mut board = GameBoard::new();
    for page in 2..PAGES {
        // The upper four bits of the register are not connected.
        board.write(BANK, page | 0xa0);
        assert_eq!(board.page(), page);
        let last = (usize::from(page) + 2) * PAGE_LEN - 1;
        assert_eq!(board.select(0x1f7f_ffff), Some(Select::Data(last)));
        assert!(last < LARGEST_DATA);
        for at in [0x1f40_0000, 0x1f7f_fffc] {
            assert_eq!(board.read_word(&sockets, IDLE, at), Some(u32::MAX));
            assert_eq!(board.read(&sockets, IDLE, at), Some(0xff));
        }
        assert_eq!(board.read_word(&sockets, IDLE, 0x1f00_0004), Some(4));
    }
}

#[test]
fn only_the_lowest_lane_writes_a_register() {
    let mut board = GameBoard::new();
    board.write(BANK, 5);
    for other in [BANK + 1, BANK + 2, BANK + 3, BANK + 4, BANK - 1] {
        assert_eq!(board.write(other, 9), None);
        assert_eq!(board.page(), 5);
    }
    assert_eq!(board.write(COMMAND, 0xfe), Some(0xfe));
    for other in [COMMAND + 1, COMMAND + 3, COMMAND + 4, COMMAND - 1] {
        assert_eq!(board.write(other, 9), None);
    }
    // A ROM takes no write, and a command does not move the page.
    for rom in [0x1f00_0000, 0x1f40_0000, COUNTRY] {
        assert_eq!(board.write(rom, 9), None);
    }
    assert_eq!(board.page(), 5);
}

#[test]
fn a_word_is_its_four_lanes() {
    let (country, data) = roms();
    let sockets = Sockets::new(&country, &data).unwrap();
    let kicks = Kicks([0b101, 0b010]);
    let mut board = GameBoard::new();
    for page in [0, 1, 2] {
        board.write(BANK, page);
        for at in [
            0x1f12_3454,
            0x1f5a_bcd8,
            0x1fb4_0010,
            0x1fb4_0020,
            0x1fb9_0044,
        ] {
            let lanes = [0, 1, 2, 3].map(|lane| board.read(&sockets, kicks, at + lane).unwrap());
            for lane in 0..4 {
                let word = board.read_word(&sockets, kicks, at + lane);
                assert_eq!(word, Some(u32::from_le_bytes(lanes)), "{at:x}");
            }
        }
    }
}

#[test]
fn kicks_pull_their_own_contacts_low() {
    let (country, data) = roms();
    let sockets = Sockets::new(&country, &data).unwrap();
    let board = GameBoard::new();
    let word = |kicks, at| board.read_word(&sockets, Kicks(kicks), at);
    assert_eq!(word([0, 0], 0x1fb4_0010), Some(0xffff_ffff));
    assert_eq!(word([1, 4], 0x1fb4_0010), Some(0xffff_fffe));
    assert_eq!(word([1, 4], 0x1fb4_0020), Some(0xffff_fffb));
    // A bit that has no contact changes nothing.
    assert_eq!(word([0xff, 0], 0x1fb4_0010), Some(0xffff_fff8));
}

#[test]
fn the_motherboard_keeps_every_other_address() {
    let (country, data) = roms();
    let sockets = Sockets::new(&country, &data).unwrap();
    let board = GameBoard::new();
    for at in [
        0,
        0x1eff_ffff,
        0x1f80_0000,
        0x1fa0_0000,
        0x1fa1_0300,
        0x1faf_0000,
        BANK,
        0x1fb2_0000,
        0x1fb4_000f,
        0x1fb4_0014,
        0x1fb4_0024,
        COMMAND,
        COUNTRY - 1,
        0x1fc0_0000,
        u32::MAX,
    ] {
        assert_eq!(board.select(at), None, "{at:x}");
        assert_eq!(board.read(&sockets, IDLE, at), None, "{at:x}");
        assert_eq!(board.read_word(&sockets, IDLE, at), None, "{at:x}");
    }
}

#[test]
fn sockets_reject_what_the_decoder_cannot_show() {
    let country = vec![0; COUNTRY_LEN];
    let data = vec![0; LARGEST_DATA + 4];
    let check = |country, data| Sockets::new(country, data).map(|_| ());
    assert_eq!(check(&country, &data[4..]), Ok(()));
    assert_eq!(check(&country, &data[..4]), Ok(()));
    assert_eq!(check(&country, &data), Err(SocketError::Data));
    assert_eq!(check(&country, &[]), Err(SocketError::Data));
    assert_eq!(check(&country, &data[..6]), Err(SocketError::Data));
    assert_eq!(check(&country[1..], &data[..4]), Err(SocketError::Country));
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn a_save_keeps_the_page_and_a_bad_page_is_refused() {
    let mut board = GameBoard::new();
    board.write(BANK, 11);
    let mut bytes = Bytes(Vec::new());
    Pod::put(&board, &mut bytes);
    let mut other = GameBoard::new();
    Pod::get(&mut other, &mut bytes.0.as_slice()).unwrap();
    assert_eq!(other, board);
    bytes.0[0] = PAGES;
    assert!(Pod::get(&mut other, &mut bytes.0.as_slice()).is_err());
    assert_eq!(other, board);
}
