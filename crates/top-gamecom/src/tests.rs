// SPDX-License-Identifier: MPL-2.0
//! Unit tests. Numbers in brackets are references of the crate header.

use alloc::{vec, vec::Vec};

use crate::{
    board::{Board, FirmwareError, SerialPins, Unsupported},
    cartridge::{
        Cartridge, CartridgeError, HEADER_ADDRESS, HEADER_LEN, HEADER_MARK, Header, ICON_SIDE,
        MAX_ROM_LEN, PARTIAL_ROM_LEN,
    },
    input::{Inputs, Key, Pointer, STYLUS_DOWN, TOUCH_COLUMNS, TOUCH_ROWS, Zone, sense, zone},
    map::{Region, VIDEO_RAM_LEN, WINDOW_LEN, WINDOWS, region, window_offset},
    profile::{
        FIRMWARE, FRAME_LEN, Firmware, FirmwareRole, Model, SCREEN_HEIGHT, SCREEN_WIDTH, SHADES,
    },
};

/// The address map \[1] \[5]: both sides of every boundary.
#[test]
fn region_boundaries() {
    let expected = [
        (0x0000, Region::Internal),
        (0x0fff, Region::Internal),
        (0x1000, Region::InternalRom),
        (0x1fff, Region::InternalRom),
        (0x2000, Region::Window(0)),
        (0x3fff, Region::Window(0)),
        (0x4000, Region::Window(1)),
        (0x6000, Region::Window(2)),
        (0x8000, Region::Window(3)),
        (0x9fff, Region::Window(3)),
        (0xa000, Region::VideoRam),
        (0xdfff, Region::VideoRam),
        (0xe000, Region::Extended),
        (0xffff, Region::Extended),
    ];
    for (address, expected) in expected {
        assert_eq!(region(address), expected, "{address:04x}");
    }
}

/// The region sizes agree with the constants the board allocates from.
#[test]
fn region_sizes() {
    let count = |wanted: fn(Region) -> bool| (0..=u16::MAX).filter(|&a| wanted(region(a))).count();
    assert_eq!(count(|r| r == Region::VideoRam), VIDEO_RAM_LEN);
    assert_eq!(
        count(|r| matches!(r, Region::Window(_))),
        WINDOW_LEN * usize::from(WINDOWS)
    );
    assert_eq!(window_offset(0x2000), 0);
    assert_eq!(window_offset(0x9fff), 0x1fff);
}

/// A small ROM repeats through the slot \[7].
#[test]
fn cartridge_mirrors() {
    let rom: Vec<u8> = (0..=u8::MAX).collect();
    let cartridge = Cartridge::new(rom.into_boxed_slice()).unwrap();
    assert_eq!(cartridge.len(), 256);
    assert!(!cartridge.is_empty());
    assert_eq!(cartridge.read(0x12), 0x12);
    assert_eq!(cartridge.read(0x100), 0);
    assert_eq!(cartridge.read(MAX_ROM_LEN - 1), 0xff);
}

/// The slot has 21 address lines \[7], and a length has to be a power of two.
#[test]
fn cartridge_lengths() {
    let refused = |len: usize| Cartridge::new(vec![0; len].into_boxed_slice()).err();
    assert_eq!(MAX_ROM_LEN, 0x20_0000);
    assert_eq!(refused(0), Some(CartridgeError::Empty));
    assert_eq!(refused(3), Some(CartridgeError::NotPowerOfTwo(3)));
    assert_eq!(refused(MAX_ROM_LEN), None);
    assert_eq!(
        refused(MAX_ROM_LEN * 2),
        Some(CartridgeError::TooLarge(MAX_ROM_LEN * 2))
    );
}

/// A 1.75 MiB ROM fills the top of the slot \[11].
#[test]
fn partial_cartridge() {
    let mut rom = vec![0; PARTIAL_ROM_LEN];
    rom[0] = 0x12;
    rom[PARTIAL_ROM_LEN - 1] = 0x34;
    let cartridge = Cartridge::new(rom.into_boxed_slice()).unwrap();
    assert_eq!(cartridge.read(0x4_0000), 0x12);
    assert_eq!(cartridge.read(MAX_ROM_LEN - 1), 0x34);
    assert_eq!(cartridge.read(0x3_ffff), 0xff);
}

fn stylus(x: u16, y: u16) -> Pointer {
    Pointer {
        x,
        y,
        offscreen: false,
        buttons: STYLUS_DOWN,
    }
}

/// Zones of 16 x 16 pixels \[11]; the last column is half as wide.
#[test]
fn touch_zones() {
    assert_eq!(zone(stylus(0, 0)), Some(Zone { column: 0, row: 0 }));
    assert_eq!(
        zone(stylus(SCREEN_WIDTH - 1, SCREEN_HEIGHT - 1)),
        Some(Zone { column: 12, row: 9 })
    );
    assert_eq!((TOUCH_COLUMNS, TOUCH_ROWS), (13, 10));
    assert_eq!(zone(stylus(15, 15)), Some(Zone { column: 0, row: 0 }));
    assert_eq!(zone(stylus(16, 16)), Some(Zone { column: 1, row: 1 }));
}

/// No zone without contact or outside the picture.
#[test]
fn touch_needs_contact_inside_the_picture() {
    let mut pointer = stylus(10, 10);
    pointer.buttons = 0;
    assert_eq!(zone(pointer), None);
    let mut pointer = stylus(10, 10);
    pointer.offscreen = true;
    assert_eq!(zone(pointer), None);
    assert_eq!(zone(stylus(SCREEN_WIDTH, 0)), None);
    assert_eq!(zone(stylus(0, SCREEN_HEIGHT)), None);
}

/// Each key has its own bit.
#[test]
fn keys_do_not_share_bits() {
    let keys = [
        Key::Up,
        Key::Down,
        Key::Left,
        Key::Right,
        Key::A,
        Key::B,
        Key::C,
        Key::D,
        Key::Menu,
        Key::Sound,
        Key::Pause,
        Key::Power,
    ];
    let all = keys.iter().fold(0, |bits, key| bits | key.mask());
    assert_eq!(all.count_ones(), 12);
    let inputs = Inputs {
        keys: Key::Menu.mask(),
        ..Inputs::NONE
    };
    assert!(inputs.held(Key::Menu));
    assert!(!inputs.held(Key::Pause));
}

/// \[11]: the sense lines for each group, active low.
#[test]
fn sense_lines() {
    let keys = |held: &[Key]| Inputs {
        keys: held.iter().fold(0, |bits, key| bits | key.mask()),
        ..Inputs::NONE
    };
    assert_eq!(sense(0x7fff, Inputs::NONE), 0x3ff);
    assert_eq!(sense(0x7fff, keys(&[Key::Up, Key::C])), 0x1fe);
    assert_eq!(sense(0x7fff, keys(&[Key::A])), 0x37f);
    // D and power answer only while nothing is selected.
    assert_eq!(sense(0xffff, keys(&[Key::D, Key::Up])), 0x3fd);
    assert_eq!(sense(0x7fff, keys(&[Key::D, Key::Power])), 0x3ff);
    // Column 3, row 9 answers to select line 5 alone.
    let touch = Inputs {
        keys: 0,
        pointer: stylus(3 * 16, 9 * 16),
    };
    assert_eq!(sense(!(1 << 5), touch), 0x1ff);
    assert_eq!(sense(!(1 << 6), touch), 0x3ff);
    assert_eq!(sense(0x7fff, touch), 0x3ff);
}

/// Two slots on the first model, one on the Pocket Pro \[8]; 200 x 160 in
/// four levels is 8000 bytes at two bits per pixel.
#[test]
fn models_and_screen() {
    assert_eq!((Model::Original.slots(), Model::PocketPro.slots()), (2, 1));
    let bits = u32::from(SHADES).ilog2() * u32::from(SCREEN_WIDTH) * u32::from(SCREEN_HEIGHT);
    assert_eq!(usize::try_from(bits / 8), Ok(FRAME_LEN));
}

/// Two different images, each named by a well-formed SHA-1.
#[test]
fn firmware_entries() {
    let [internal, external] = FIRMWARE;
    assert_eq!(
        (internal.role, internal.len),
        (FirmwareRole::Internal, 0x1000)
    );
    assert_eq!(
        (external.role, external.len),
        (FirmwareRole::External, 0x4_0000)
    );
    assert_ne!(internal.sha1, external.sha1);
    for image in FIRMWARE {
        assert_eq!(image.sha1.len(), 40);
        assert!(
            image
                .sha1
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        );
    }
}

/// Only the listed length and digest together name an image.
#[test]
fn unknown_firmware_is_not_identified() {
    for image in FIRMWARE {
        assert_eq!(Firmware::identify(image.len, image.sha1), Some(image));
        assert_eq!(Firmware::identify(image.len + 1, image.sha1), None);
    }
    let [internal, external] = FIRMWARE;
    assert_eq!(Firmware::identify(internal.len, external.sha1), None);
    assert_eq!(Firmware::identify(internal.len, ""), None);
}

/// Quirk 12: the header is found at `40000h` for a ROM that repeats, for
/// a full one and for a 1.75 MiB one, and not without its mark.
#[test]
fn cartridge_header() {
    let mut header = [0u8; HEADER_LEN];
    header[..5].copy_from_slice(&[0x08, 0x20, 0x40, 0x20, 0x03]);
    header[5..14].copy_from_slice(&HEADER_MARK);
    header[14..17].copy_from_slice(&[0x24, 0x40, 0xa0]);
    header[17..26].copy_from_slice(b"SAMPLE 01");
    header[26..29].copy_from_slice(&[0x1a, 0x18, 0x97]);
    let expected = Header {
        entry: 0x4020,
        icon_bank: 0x24,
        icon_x: 0x40,
        icon_y: 0xa0,
        title: *b"SAMPLE 01",
        id: 0x1a18,
    };
    for (len, start) in [
        (0x8000, 0),
        (0x4_0000, 0),
        (0x8_0000, HEADER_ADDRESS),
        (PARTIAL_ROM_LEN, 0),
        (MAX_ROM_LEN, HEADER_ADDRESS),
    ] {
        let mut rom = vec![0xff; len];
        let blank = Cartridge::new(rom.clone().into_boxed_slice()).unwrap();
        assert_eq!(blank.header(), None);
        rom[start..start + HEADER_LEN].copy_from_slice(&header);
        let cartridge = Cartridge::new(rom.into_boxed_slice()).unwrap();
        assert_eq!(cartridge.header(), Some(expected), "{len:x}");
    }
}

/// Only the mark and the three icon fields are set. No test relies on
/// the firmware accepting this header.
fn marked_image(len: usize, location: [u8; 3]) -> Vec<u8> {
    let mut image = vec![0; len];
    let start = if len > HEADER_ADDRESS && len != PARTIAL_ROM_LEN {
        HEADER_ADDRESS
    } else {
        0
    };
    image[start + 5..start + 14].copy_from_slice(&HEADER_MARK);
    image[start + 14..start + 17].copy_from_slice(&location);
    image
}

/// Quirk 14, single-source \[15]\[16]. Start one pixel into a byte.
#[test]
fn icon_unpacks_vertical_groups_from_an_unaligned_origin() {
    let mut image = marked_image(0x8000, [1, 2, 1]);
    image[0x4080] = 0b11_00_01_10;
    image[0x4081] = 0b11_00_00_00;
    image[0x40c0] = 0b00_10_00_00;
    let cart = Cartridge::new(image.into_boxed_slice()).unwrap();
    let icon = cart.icon().unwrap();
    assert_eq!(&icon[0][..2], &[0, 2]);
    assert_eq!([icon[1][0], icon[2][0], icon[3][0]], [1, 2, 3]);
}

/// Quirk 14. File-relative bank numbers follow the kit (single-source \[15]).
#[test]
fn icon_includes_the_last_pixel_of_the_last_image_bank() {
    for (len, bank) in [
        (0x4000, 0),
        (0x8000, 1),
        (0x8_0000, 31),
        (PARTIAL_ROM_LEN, 111),
        (MAX_ROM_LEN, 127),
    ] {
        let mut image = marked_image(len, [bank, 192, 192]);
        image[len - 1] = 0x03;
        let cart = Cartridge::new(image.into_boxed_slice()).unwrap();
        let mut expected = [[0; ICON_SIDE]; ICON_SIDE];
        expected[63][63] = 3;
        assert_eq!(cart.icon().unwrap(), expected, "{len:x}");
    }
}

/// Quirk 14. Reader bounds for the kit's square (single-source \[15]).
#[test]
fn icon_needs_a_mark_a_complete_bank_and_an_in_bounds_square() {
    let mut unmarked = marked_image(0x8000, [1, 0, 0]);
    unmarked[5] ^= 1;
    let cart = Cartridge::new(unmarked.into_boxed_slice()).unwrap();
    assert!(cart.icon().is_none());
    for (len, location) in [
        (0x2000, [0, 0, 0]),
        (0x4000, [1, 0, 0]),
        (0x8000, [2, 0, 0]),
        (0x8000, [0, 193, 0]),
        (0x8000, [0, 0, 193]),
        (0x8000, [0, 255, 255]),
        (PARTIAL_ROM_LEN, [112, 0, 0]),
        (MAX_ROM_LEN, [0x80, 0, 0]),
    ] {
        let cart = Cartridge::new(marked_image(len, location).into_boxed_slice()).unwrap();
        assert!(cart.header().is_some());
        assert!(cart.icon().is_none(), "{location:?}");
    }
}

/// Quirk 14. In a full image bank 24h has the same number on the bus.
/// Select slot two, copy to VRAM in HALT and scan the result on the LCD.
#[test]
fn cartridge_icon_matches_external_dma_and_lcd_scanout() {
    let mut image = marked_image(MAX_ROM_LEN, [0x24, 37, 91]);
    for (index, byte) in image[0x9_0000..0x9_4000].iter_mut().enumerate() {
        let [lo, hi] = u16::try_from(index).unwrap().to_le_bytes();
        *byte = lo ^ hi.wrapping_mul(17);
    }
    let cart = Cartridge::new(image.into_boxed_slice()).unwrap();
    let icon = cart.icon().unwrap();
    let header = cart.header().unwrap();
    let writes = [
        set(0x23, 0x80),
        set(0x17, 0x80),
        set(0x30, 0x80), // Display on, page zero.
        set(0x32, 0x20), // 200 columns.
        set(0x3c, header.icon_bank),
        set(0x35, header.icon_y),
        set(0x36, header.icon_x),
        set(0x37, 63),
        set(0x38, 63),
        set(0x3b, 0xe4), // Identity palette.
        set(0x34, 0x83), // External to video RAM, overwrite zero too.
    ];
    let mut program = writes.concat();
    program.push(0xf1); // HALT
    let mut board = console(&program, &[]);
    assert!(board.set_cartridge(1, Some(cart)));
    steps(&mut board, writes.len() + 2);
    assert_eq!(board.memory.registers.read(0x34), 0x03); // START cleared.
    let lcd = board.memory.registers.lcd;
    for x in 0..ICON_SIDE {
        let column = lcd.column(board.memory.video.bytes(), x);
        for (y, row) in icon.iter().enumerate() {
            assert_eq!(column[y], lcd.levels()[usize::from(row[x])], "({x},{y})");
        }
    }
}

/// Main-oscillator periods of the warm-up after a reset.
const WARM_UP: u32 = 1 << 18;

/// A console that has warmed up, whose internal ROM holds `program` at the reset address and
/// each of `patches` at its address, and whose system ROM holds the 8 KiB
/// page number in every byte.
fn console(program: &[u8], patches: &[(usize, &[u8])]) -> Board {
    let mut internal = vec![0xff; 0x1000];
    for (address, bytes) in [(0x1020, program)].iter().chain(patches) {
        internal[address - 0x1000..][..bytes.len()].copy_from_slice(bytes);
    }
    let system: Vec<u8> = (0..32).flat_map(|page| [page; 0x2000]).collect();
    let mut board = Board::new(
        Model::Original,
        internal.into_boxed_slice(),
        system.into_boxed_slice(),
    )
    .unwrap();
    assert_eq!(board.step(1_000_000).unwrap().periods, WARM_UP);
    board
}

fn steps(board: &mut Board, count: usize) -> u32 {
    (0..count)
        .map(|_| board.step(1_000_000).unwrap().periods)
        .sum()
}

/// MOV file, #value: `58 value file`.
const fn set(file: u8, value: u8) -> [u8; 3] {
    [0x58, value, file]
}

/// MOV R1, @word: a read of an absolute address into R1.
const fn load_r1(address: u16) -> [u8; 4] {
    let [high, low] = address.to_be_bytes();
    [0x38, 0x88, high, low]
}

#[test]
fn firmware_lengths() {
    let rom = |len: usize| vec![0; len].into_boxed_slice();
    let refused = |internal, external| {
        Board::new(Model::Original, rom(internal), rom(external))
            .map(|_| ())
            .unwrap_err()
    };
    assert_eq!(refused(0x800, 0x4_0000), FirmwareError::Internal(0x800));
    assert_eq!(refused(0x1000, 0x1000), FirmwareError::External(0x1000));
}

/// The core reaches every region of the map through the bus.
#[test]
fn program_reads_the_banked_windows() {
    let program = [
        set(0x26, 5).as_slice(),
        &load_r1(0x4000),
        // Page 20h of the external bus is the cartridge.
        &set(0x27, 0x20),
        // P37 and P36 are outputs.
        &set(0x23, 0x80),
        &set(0x17, 0x40),
        &load_r1(0x6001),
        &set(0x17, 0x80),
        &load_r1(0x6001),
        &load_r1(0xa000),
    ]
    .concat();
    let mut board = console(&program, &[]);
    let mut rom = vec![0; 0x8000];
    rom[1] = 0x77;
    let cartridge = Cartridge::new(rom.into_boxed_slice()).unwrap();
    assert!(board.set_cartridge(0, Some(cartridge)));
    assert!(!board.set_cartridge(2, None));
    assert!(board.memory.video.set(0, 0x99));
    steps(&mut board, 2);
    assert_eq!(board.memory.ram.bytes()[1], 5);
    steps(&mut board, 4);
    assert_eq!(board.memory.ram.bytes()[1], 0x77);
    // The second slot is empty.
    steps(&mut board, 2);
    assert_eq!(board.memory.ram.bytes()[1], 0xff);
    steps(&mut board, 1);
    assert_eq!(board.memory.ram.bytes()[1], 0);
}

/// The register window moved over `0010h` reaches RAM, not the ports.
#[test]
fn registers_do_not_reach_the_register_file() {
    // PS0 = 10h; R4 = 12h.
    let program = [set(0x1e, 0x10).as_slice(), &[0xc4, 0x12]].concat();
    let mut board = console(&program, &[]);
    steps(&mut board, 2);
    assert_eq!(board.memory.ram.bytes()[0x14], 0x12);
    assert_eq!(board.memory.registers.read(0x14), 0xff);
}

/// P2 = 7Fh selects the keys once P2 is an output; P0 then reads them,
/// active low.
#[test]
fn keys_through_the_ports() {
    let program = [set(0x16, 0x7f), set(0x22, 0xaa)].concat();
    let mut board = console(&program, &[]);
    board.memory.inputs.keys = Key::Left.mask() | Key::B.mask();
    steps(&mut board, 1);
    let read =
        |board: &mut Board, at| top_sm85::Bus::read(&mut board.memory, at, top_sm85::Access::File);
    assert_eq!(read(&mut board, 0x14), 0xff);
    steps(&mut board, 1);
    assert_eq!(read(&mut board, 0x14), 0xfb);
    assert_eq!(read(&mut board, 0x15), 0xfe);
}

/// Drive P12..P17 and P2, then read both data registers, including the
/// six output latches that share P1 with the last two returns.
fn scan(board: &mut Board, select: u16) -> u16 {
    use top_sm85::{Access, Bus};

    let memory = &mut board.memory;
    let [p1, p2] = select.to_le_bytes();
    memory.write(0x15, p1, Access::File);
    memory.write(0x16, p2, Access::File);
    read_inputs(board)
}

fn read_inputs(board: &mut Board) -> u16 {
    use top_sm85::{Access, Bus};

    let memory = &mut board.memory;
    u16::from_le_bytes([
        memory.read(0x14, Access::File),
        memory.read(0x15, Access::File),
    ])
}

/// Single-source (MAME), input notes 1–2. Check both groups and that
/// holding a key cannot pull down a row during a touch scan.
#[test]
fn each_key_reaches_only_its_own_return_and_group() {
    let mut board = console(&[set(0x21, 0xa8), set(0x22, 0xaa)].concat(), &[]);
    steps(&mut board, 2);
    for (key, main, idle) in [
        (Key::Up, 0xfffe, 0xffff),
        (Key::Down, 0xfffd, 0xffff),
        (Key::Left, 0xfffb, 0xffff),
        (Key::Right, 0xfff7, 0xffff),
        (Key::Menu, 0xffef, 0xffff),
        (Key::Pause, 0xffdf, 0xffff),
        (Key::Sound, 0xffbf, 0xffff),
        (Key::A, 0xff7f, 0xffff),
        (Key::B, 0xfeff, 0xffff),
        (Key::C, 0xfdff, 0xffff),
        (Key::Power, 0xffff, 0xfffe),
        (Key::D, 0xffff, 0xfffd),
    ] {
        board.memory.inputs.keys = key.mask();
        assert_eq!(scan(&mut board, 0x7fff), main, "{key:?}");
        assert_eq!(scan(&mut board, 0xffff), idle, "{key:?}");
        assert_eq!(scan(&mut board, 0xbfff), 0xffff, "{key:?}");
    }
}

/// Single-source (MAME), input note 3. Scan the opposite corners of
/// every cell against every column, including the P1 to P2 crossing.
#[test]
fn touch_grid_routes_each_cell_to_one_column_and_row() {
    let mut board = console(&[set(0x21, 0xa8), set(0x22, 0xaa)].concat(), &[]);
    steps(&mut board, 2);
    for column in 0..13 {
        let left = column * 16;
        let right = (left + 15).min(199);
        for row in 0..10 {
            for pointer in [stylus(left, row * 16), stylus(right, row * 16 + 15)] {
                board.memory.inputs.pointer = pointer;
                for probe in 0..13 {
                    let select = !(4_u16 << probe);
                    let latches = (select & 0xfc) << 8;
                    let contact = if probe == column { 1_u16 << row } else { 0 };
                    let expected = latches | (0x03ff & !contact);
                    assert_eq!(scan(&mut board, select), expected, "{pointer:?} {probe}");
                }
                assert_eq!(scan(&mut board, 0x7fff), 0xffff);
                assert_eq!(scan(&mut board, 0xffff), 0xffff);
            }
        }
    }
}

/// Input notes 1 and 4. Driving two selects at once joins their
/// contacts (inferred, U-4446). Direction changes use the existing latch.
#[test]
fn matrix_obeys_pair_directions_on_selects_and_returns() {
    let mut board = console(&[], &[]);
    board.memory.inputs = Inputs {
        keys: Key::A.mask() | Key::Power.mask(),
        pointer: stylus(0, 159),
    };
    // P12 and P27 low in the latches but both still inputs.
    assert_eq!(scan(&mut board, 0x7ff8), 0xfffe);
    board.memory.registers.write(0x21, 0x08); // P12/P13 outputs.
    assert_eq!(read_inputs(&mut board), 0xf9ff);
    board.memory.registers.write(0x22, 0xc0); // P26/P27 open drain.
    assert_eq!(read_inputs(&mut board), 0xf97f);
    board.memory.registers.write(0x21, 0x0a); // P10/P11 output low.
    assert_eq!(read_inputs(&mut board), 0xf87f);
    // P10/P11 alone cannot select anything.
    assert_eq!(scan(&mut board, 0xfffc), 0xfcfe);
    board.memory.registers.write(0x20, 0x02); // P00/P01 output low.
    assert_eq!(read_inputs(&mut board), 0xfcfc);
}

/// Quirk 13: the receive line belongs to the external device. Neither a
/// transmitter write nor a reset changes what it drives.
#[test]
fn serial_reset_releases_only_the_transmitter() {
    let program = [set(0x2e, 0x14), set(0x2b, 0x55)].concat();
    let mut board = console(&program, &[]);
    let idle = SerialPins { rx: true, tx: true };
    assert_eq!(board.serial_pins(), idle);
    steps(&mut board, 2);
    assert_eq!(board.serial_pins(), SerialPins { tx: false, ..idle });
    board.set_serial_rx(Some(false));
    board.reset();
    assert_eq!(board.serial_pins(), SerialPins { rx: false, ..idle });
    board.set_serial_rx(None);
    assert_eq!(board.serial_pins(), idle);
}

/// Quirks 11 and 13: a watchdog reset during HALT ends the start bit at
/// the beginning of warm-up. Timer 0 stays off throughout.
#[test]
fn serial_watchdog_reset_reports_idle_at_the_start_of_warm_up() {
    let program = [
        set(0x5f, 0x80).as_slice(),
        &set(0x2e, 0x14),
        &set(0x2b, 0),
        &[0xf1],
    ]
    .concat();
    let mut board = console(&program, &[]);
    board.set_serial_rx(Some(false));
    steps(&mut board, 4);
    board.step(4_000_000).unwrap(); // Wait in HALT until expiry.
    assert!(!board.serial_pins().tx);
    let mut edges = Vec::new();
    let elapsed = board
        .step_with_serial(WARM_UP, |at, high| edges.push((at, high)))
        .unwrap();
    assert_eq!(elapsed.periods, WARM_UP);
    assert_eq!(edges, [(0, true)]);
    assert!(!board.serial_pins().rx);
}

/// Quirk 13: a stopped timer holds the start bit low until the program
/// switches off the transmitter.
#[test]
fn serial_control_changes_drive_the_connector_without_timer_matches() {
    let program = [set(0x2e, 0x14), set(0x2b, 0), set(0x2e, 0)].concat();
    let mut board = console(&program, &[]);
    let mut edges = Vec::new();
    for instruction in 0..3 {
        board
            .step_with_serial(1_000, |at, high| edges.push((instruction, at, high)))
            .unwrap();
    }
    assert_eq!(edges, [(1, 0, false), (2, 0, true)]);
}

/// Quirk 9: HALT waits for timer 0 for its exact time, and the handler
/// returns to the instruction after it.
#[test]
fn halt_until_a_timer_interrupt() {
    let program = [
        set(0x1d, 0xf0).as_slice(),
        &set(0x51, 3),
        &set(0x50, 0x81),
        &set(0x10, 0x40),
        &set(0x1f, 0x01),
        &[0xf1],
        &set(0x90, 0x11),
    ]
    .concat();
    let handler = [0x58, 0x22, 0x91, 0xf9];
    let mut board = console(&program, &[(0x1002, &[0x10, 0x80]), (0x1080, &handler)]);
    steps(&mut board, 5);
    let left = board.memory.registers.until_request(true).unwrap();
    // HALT runs, then one wait covers the rest.
    assert_eq!(steps(&mut board, 2), left);
    assert_eq!(board.memory.registers.read(0x12), 0x40);
    steps(&mut board, 1);
    assert_eq!(board.memory.registers.read(0x12), 0);
    assert_eq!(board.memory.ram.bytes()[0x91], 0x22);
    assert_eq!(board.memory.ram.bytes()[0x90], 0);
    steps(&mut board, 2);
    assert_eq!(board.memory.ram.bytes()[0x90], 0x11);
}

/// Quirk 9: a copy waits for HALT, and its request wakes the core.
#[test]
fn copy_runs_in_halt() {
    let program = [
        set(0x3b, 0b11_10_01_00).as_slice(),
        &set(0x3c, 1),
        &set(0x37, 3),
        &set(0x34, 0x83),
        &set(0x10, 0x80),
        &[0xf1],
        &set(0x90, 0x11),
    ]
    .concat();
    let mut board = console(&program, &[]);
    steps(&mut board, 6);
    assert_eq!(board.memory.video.bytes()[0], 0);
    assert_eq!(steps(&mut board, 1), 0);
    // Page 1 of 16 KiB is page 2 of 8 KiB.
    assert_eq!(board.memory.video.bytes()[0], 2);
    assert_eq!(board.memory.registers.read(0x34), 0x03);
    // PS1 bit 0 is clear, so the core wakes and goes on.
    steps(&mut board, 1);
    assert_eq!(board.memory.ram.bytes()[0x90], 0x11);
}

/// U-4422: an instruction without a source stops the console.
#[test]
fn open_instruction_is_an_error() {
    let mut board = console(&[0x2d], &[]);
    let stop = Unsupported {
        address: 0x1020,
        opcode: 0x2d,
    };
    assert_eq!(board.step(100), Err(stop));
}

/// STOP with the speed change enabled changes the clock and goes on; the
/// write before it does not.
#[test]
fn stop_changes_the_clock() {
    let program = [
        set(0x90, 0).as_slice(),
        &set(0x1a, 0xa0),
        &set(0x90, 1),
        &[0xf0],
        &set(0x90, 2),
    ]
    .concat();
    let mut board = console(&program, &[]);
    let slow = steps(&mut board, 1);
    assert_eq!(steps(&mut board, 2), 2 * slow);
    steps(&mut board, 1);
    assert_eq!(steps(&mut board, 1), slow / 16);
    assert_eq!(board.memory.ram.bytes()[0x90], 2);
}

/// STOP proper: the main oscillator and its timers stand still, the clock
/// timer wakes the chip, and the warm-up follows.
#[test]
fn stop_until_the_clock_timer() {
    let program = [
        set(0x1a, 0x03).as_slice(),
        &set(0x50, 0x87),
        &set(0x51, 0xff),
        &set(0x11, 0x10),
        &set(0x54, 0x80),
        &[0xf0],
        &set(0x90, 0x11),
    ]
    .concat();
    let mut board = console(&program, &[]);
    steps(&mut board, 6);
    let timer = board.memory.registers.timers[0];
    let second = board.memory.registers.until_request(false).unwrap();
    assert!(second < 11_059_200);
    assert_eq!(
        (0..12)
            .map(|_| {
                let elapsed = board.step(second / 12 + 1).unwrap();
                assert!(!elapsed.main);
                elapsed.periods
            })
            .sum::<u32>(),
        second
    );
    assert_eq!(board.memory.registers.timers[0], timer);
    assert_eq!(steps(&mut board, 1), 1 << 15);
    steps(&mut board, 1);
    assert_eq!(board.memory.ram.bytes()[0x90], 0x11);
}

/// The watchdog overflows after 256 counts and resets the chip, or takes
/// its own vector.
#[test]
fn watchdog_expiry() {
    let program = |control| [set(0x5f, control).as_slice(), &[0xf1], &set(0x90, 0x11)].concat();
    let mut board = console(&program(0x80), &[]);
    let halted = steps(&mut board, 2) + board.step(4_000_000).unwrap().periods;
    // The prescaler starts on the grid of the clock that feeds it.
    assert!(halted.abs_diff(256 * 8192) < 4096, "{halted}");
    assert_eq!(steps(&mut board, 1), WARM_UP);
    assert_eq!(board.cpu.registers().pc, 0x1020);
    assert_eq!(board.memory.registers.read(0x5f), 0x38);

    let handler = set(0x91, 0x22);
    let vector: (usize, &[u8]) = (0x101c, &[0x10, 0x80]);
    let mut board = console(&program(0xc0), &[vector, (0x1080, &handler)]);
    steps(&mut board, 2);
    board.step(4_000_000).unwrap();
    steps(&mut board, 1);
    assert_eq!(board.memory.ram.bytes()[0x91], 0x22);
}

/// A write to MMU0 puts external memory over the internal ROM.
#[test]
fn internal_rom_can_be_replaced() {
    let mut board = console(&[], &[(0x1800, &[0x5a])]);
    let read =
        |board: &mut Board| top_sm85::Bus::read(&mut board.memory, 0x1800, top_sm85::Access::Data);
    assert_eq!(read(&mut board), 0x5a);
    board.memory.registers.write(0x24, 7);
    assert_eq!(read(&mut board), 7);
}

/// A console whose external system ROM holds `patches` on top of the page
/// numbers.
fn console_with_external(
    program: &[u8],
    internal_patches: &[(usize, &[u8])],
    external_patches: &[(usize, &[u8])],
) -> Board {
    let mut internal = vec![0xff; 0x1000];
    for (address, bytes) in [(0x1020, program)].iter().chain(internal_patches) {
        internal[address - 0x1000..][..bytes.len()].copy_from_slice(bytes);
    }
    let mut system: Vec<u8> = (0..32).flat_map(|page| [page; 0x2000]).collect();
    for (address, bytes) in external_patches {
        system[*address..][..bytes.len()].copy_from_slice(bytes);
    }
    let mut board = Board::new(
        Model::Original,
        internal.into_boxed_slice(),
        system.into_boxed_slice(),
    )
    .unwrap();
    assert_eq!(board.step(1_000_000).unwrap().periods, WARM_UP);
    board
}

/// After the first write to MMU0, a following one-byte instruction still
/// fetches its opcode from internal ROM, and the instruction after it
/// fetches from external memory (SM8521 data sheet p. 46, issue #4345).
#[test]
fn mmu0_prefetch_runs_one_byte_instruction_from_internal_rom() {
    // MOV 24h, #7; SETC; HALT
    let program = [set(0x24, 7).as_slice(), &[0xfc, 0xf1]].concat();
    // External page 7 at 1023h: CLRC; at 1024h: MOV R1, #55h.
    let mut board =
        console_with_external(&program, &[], &[(7 * 0x2000 + 0x1023, &[0xfa, 0xc1, 0x55])]);
    steps(&mut board, 1);
    assert!(board.memory.registers.mmu.external_boot);
    assert!(board.memory.registers.mmu.boot_prefetch);
    assert_eq!(board.cpu.registers().pc, 0x1023);

    // One-byte SETC comes from internal ROM; external CLRC is not executed.
    steps(&mut board, 1);
    assert!(!board.memory.registers.mmu.boot_prefetch);
    assert_ne!(board.cpu.registers().ps1 & top_sm85::flag::C, 0);
    assert_eq!(board.cpu.registers().pc, 0x1024);

    // The next instruction comes from external ROM page 7.
    steps(&mut board, 1);
    assert_eq!(board.memory.ram.bytes()[1], 0x55);
    assert_eq!(board.cpu.registers().pc, 0x1026);
}

/// A multi-byte instruction immediately after writing MMU0 gets its opcode
/// from internal ROM and its operand byte from external memory (issue #4345).
#[test]
fn mmu0_prefetch_splits_following_multibyte_instruction() {
    // MOV 24h, #7; MOV R1, #11h
    let program = [set(0x24, 7).as_slice(), &[0xc1, 0x11]].concat();
    // External page 7 at 1023h: MOV R2, #99h.
    let mut board = console_with_external(&program, &[], &[(7 * 0x2000 + 0x1023, &[0xc2, 0x99])]);
    steps(&mut board, 1);
    assert!(board.memory.registers.mmu.boot_prefetch);

    steps(&mut board, 1);
    assert!(!board.memory.registers.mmu.boot_prefetch);
    assert_eq!(board.memory.ram.bytes()[1], 0x99);
    assert_eq!(board.memory.ram.bytes()[2], 0x00);
    assert_eq!(board.cpu.registers().pc, 0x1025);
}

/// An interrupt taken right after writing MMU0 discards the prefetched
/// internal-ROM byte and reads both vector and handler from external memory.
#[test]
fn mmu0_prefetch_is_discarded_on_interrupt() {
    let program = [
        set(0x1d, 0xf0).as_slice(),
        &set(0x10, 0x40),
        &set(0x1f, 0x01),
        &set(0x24, 7),
        // Internal 102Ch: SETC (must be discarded when the interrupt fires).
        &[0xfc],
    ]
    .concat();
    let internal_patches: [(usize, &[u8]); 2] = [
        (0x1002, &[0x10, 0x90]),
        // Internal 1080h: CLRC; HALT (must not be fetched).
        (0x1080, &[0xfa, 0xf1]),
    ];
    let external_patches: [(usize, &[u8]); 3] = [
        (7 * 0x2000 + 0x1002, &[0x10, 0x80]),
        // External 1080h: SETC; HALT.
        (7 * 0x2000 + 0x1080, &[0xfc, 0xf1]),
        (7 * 0x2000 + 0x102c, &[0xff]),
    ];
    let mut board = console_with_external(&program, &internal_patches, &external_patches);
    steps(&mut board, 4);
    assert!(board.memory.registers.mmu.external_boot);
    assert!(board.memory.registers.mmu.boot_prefetch);
    assert_eq!(board.cpu.registers().pc, 0x102c);
    assert_eq!(board.cpu.registers().ps1 & top_sm85::flag::C, 0);

    board
        .memory
        .registers
        .interrupts
        .raise(top_sm8521::interrupt::Source::Timer0);
    steps(&mut board, 1);
    assert!(!board.memory.registers.mmu.boot_prefetch);
    assert_eq!(board.cpu.registers().pc, 0x1081);
    assert_ne!(board.cpu.registers().ps1 & top_sm85::flag::C, 0);
}

/// Writing MMU0 while executing in a banked window clears the prefetch on
/// the very next opcode fetch so it never outlives one instruction.
#[test]
fn mmu0_write_from_window_clears_prefetch_on_next_opcode() {
    // Internal 1020h: JMP T, 2000h.
    let program = [0x98, 0x20, 0x00];
    // External page 1 (2000h): MOV 24h, #7; NOP.
    let mut board = console_with_external(&program, &[], &[(0x2000, &[0x58, 7, 0x24, 0xff])]);
    board.memory.registers.write(0x25, 1);
    steps(&mut board, 2);
    assert!(board.memory.registers.mmu.external_boot);
    assert!(board.memory.registers.mmu.boot_prefetch);
    steps(&mut board, 1);
    assert!(!board.memory.registers.mmu.boot_prefetch);
}

/// HALT ends once for each picture on the LCD interrupt.
#[test]
fn one_lcd_interrupt_per_picture() {
    let program = [
        set(0x31, 0x07).as_slice(),
        &set(0x32, 0x27),
        &set(0x10, 0x01),
        &[0xf1],
        &set(0x12, 0),
        &[0xf1],
        &set(0x90, 0x11),
    ]
    .concat();
    let mut board = console(&program, &[]);
    steps(&mut board, 5);
    assert_eq!(board.memory.registers.lcd.line(), 200);
    let picture = steps(&mut board, 3);
    assert!(picture.abs_diff(207 * 640) < 64, "{picture}");
    steps(&mut board, 1);
    assert_eq!(board.memory.ram.bytes()[0x90], 0x11);
}
