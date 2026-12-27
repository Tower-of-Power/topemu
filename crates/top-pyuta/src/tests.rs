// SPDX-License-Identifier: MPL-2.0
//! Authored vectors. The board assumptions shared with models are
//! single-source per model as catalogued in the module specification.

mod chips;

use alloc::{sync::Arc, vec};
use top_psg::Psg;
use top_tms9995::{Access, Cycle, Phase, Tms9995, Width};
use top_vdp::ti::PortAccess;

use super::*;

fn read(address: u16) -> Access {
    Access::Read {
        address,
        iaq: false,
    }
}

fn write(address: u16, data: u8) -> Access {
    Access::Write { address, data }
}

fn start(access: Access) -> Cycle {
    Cycle::Bus {
        access,
        phase: Phase::Start,
    }
}

fn held(access: Access) -> Cycle {
    Cycle::Bus {
        access,
        phase: Phase::Continue,
    }
}

fn empty() -> Board {
    Board::new(Firmware::synthetic(&[0; FIRMWARE_LEN]), None)
}

fn byte(board: &mut Board, access: Access) -> u8 {
    let reply = board.respond(start(access), &mut Psg::power_on(SOUND), |_| {
        panic!("unexpected VDP select for {access:?}")
    });
    assert!(reply.ready);
    reply.data
}

#[test]
fn ntsc_grid_stays_integral_across_fields() {
    assert_eq!(TICKS_PER_SECOND, 161_079_525);
    assert_eq!(
        (INPUT_TICKS, DOT_TICKS, PSG_TICKS, CPU_TICKS),
        (15, 30, 45, 60)
    );
    assert_eq!((LINE_TICKS, FIELD_TICKS), (10_260, 2_688_120));
    assert_eq!(VIDEO.part, ti::TiPart::Tms9918a);
    assert_eq!(VIDEO.port.select_to_sample, 8);
    assert_eq!(VIDEO.port.sample_to_release, 0);
    assert_eq!(SOUND.variant, Variant::Sn76489A);
    let mut tick = 0;
    for field in 1..=100_000 {
        tick += FIELD_TICKS;
        assert_eq!(tick, field * 44_802 * CPU_TICKS);
        assert_eq!(tick, field * 59_736 * PSG_TICKS);
        assert_eq!(tick, field * 89_604 * DOT_TICKS);
    }
}

#[test]
fn require_jr_firmware_even_for_cartridge_boot_single_source_m6() {
    assert_eq!(
        Firmware::resolve(None).err(),
        Some(MediaError::MissingFirmware)
    );
    for len in [0, 0x3fff, 0x4001, 0x8000] {
        assert_eq!(
            Firmware::resolve(Some((vec![0; len].into(), FIRMWARE_SHA1))).err(),
            Some(MediaError::FirmwareSize(len))
        );
    }
    let bytes: Arc<[u8]> = vec![0; FIRMWARE_LEN].into();
    assert_eq!(
        Firmware::resolve(Some((bytes.clone(), [0; 20]))).err(),
        Some(MediaError::UnknownFirmware([0; 20]))
    );
    // Metadata fixture only. No digest is computed over these bytes.
    assert!(Firmware::resolve(Some((bytes, FIRMWARE_SHA1))).is_ok());
}

#[test]
fn reject_ambiguous_truncated_and_unexpected_cartridges() {
    use Geometry::{Rom8K, Rom16K, Rom32K};
    for len in [0, 1, 0x1fff, 0x2001, 0x3fff, 0x6000, 0x7fff, 0x8001] {
        assert_eq!(
            Cartridge::new(vec![0; len].into(), &[]).err(),
            Some(MediaError::UnsupportedSize(len))
        );
    }
    let bytes: Arc<[u8]> = vec![0; 0x4000].into();
    assert_eq!(
        Cartridge::new(bytes.clone(), &[Rom8K, Rom16K]).err(),
        Some(MediaError::AmbiguousBoard)
    );
    for expected in [Rom8K, Rom32K] {
        assert_eq!(
            Cartridge::new(bytes.clone(), &[expected]).err(),
            Some(MediaError::BoardSize {
                expected,
                actual: 0x4000
            })
        );
    }
    assert!(Cartridge::new(bytes, &[Rom16K, Rom16K]).is_ok());
}

#[test]
fn every_byte_select_in_both_directions_on_an_empty_board() {
    let mut board = empty();
    let cpu = Tms9995::power_on(top_tms9995::Config::default());
    let mut reads = vec![Select::OpenBus; 65536];
    let mut writes = vec![Select::Ignored; 65536];
    for address in 0..0x4000u16 {
        reads[usize::from(address)] = Select::Firmware(address);
    }
    reads[0xe000] = Select::Video(PortAccess::ReadData);
    reads[0xe002] = Select::Video(PortAccess::ReadStatus);
    reads[0xe110] = Select::Zero;
    reads[0xe800] = Select::Input(Row::Pad(Player::One));
    reads[0xea00] = Select::Input(Row::Functions);
    reads[0xec00] = Select::Input(Row::Movement);
    reads[0xee00] = Select::Input(Row::Pad(Player::Two));
    writes[0xe000] = Select::Video(PortAccess::WriteData(42));
    writes[0xe002] = Select::Video(PortAccess::WriteControl(42));
    writes[0xe200] = Select::Sound(42);
    for address in 0..=u16::MAX {
        let i = usize::from(address);
        if cpu.peek(address, Width::Byte).is_some() {
            reads[i] = Select::Cpu;
            writes[i] = Select::Cpu;
        }
        assert_eq!(board.decode(read(address)), reads[i], "read {address:04x}");
        assert_eq!(
            board.decode(write(address, 42)),
            writes[i],
            "write {address:04x}"
        );
        if reads[i] == Select::OpenBus {
            assert_eq!(byte(&mut board, read(address)), 0xff, "hole {address:04x}");
        }
    }
    assert_eq!(byte(&mut board, read(0xe110)), 0);
}

#[test]
fn serial_bits_and_internal_strobes_never_select_memory() {
    let mut board = empty();
    board.inputs.set_key(Key::CursorUp, true);
    for bit in 0..0x8000 {
        let internal = matches!(bit, 0x0f70..=0x0f7f | 0x0fed);
        for output in [None, Some(true), Some(false)] {
            let access = Access::Cru {
                bit,
                output,
                internal,
            };
            let select = if internal {
                Select::Cpu
            } else {
                Select::ExternalCru
            };
            assert_eq!(board.decode(access), select);
            assert_eq!(byte(&mut board, access), 0);
        }
    }
    assert_eq!(byte(&mut board, read(0xec00)), 0x20);
    assert_eq!(
        board.decode(Access::Internal {
            address: 0xfffa,
            width: Width::Word,
            write: true,
            iaq: false,
        }),
        Select::Cpu
    );
}

// Single-source ePyuTa for the 8 KiB alias and fixed select (U-5824).
#[test]
fn all_cart_bytes_and_seams_survive_rom_and_computer_select_writes() {
    for (geometry, base) in [
        (Geometry::Rom8K, 0x8000),
        (Geometry::Rom16K, 0x8000),
        (Geometry::Rom32K, 0x4000),
    ] {
        let bytes: Arc<[u8]> = (0..geometry.bytes())
            .map(|n| n.to_le_bytes()[0] ^ n.to_le_bytes()[1])
            .collect();
        let cart = Cartridge::new(bytes.clone(), &[]).unwrap();
        assert_eq!(cart.geometry(), geometry);
        assert_eq!(cart.image(), bytes.as_ref());
        let mut board = Board::new(Firmware::synthetic(&[0x5a; FIRMWARE_LEN]), Some(cart));
        for address in 0..0xc000 {
            assert_eq!(board.decode(write(address, 0)), Select::Ignored);
            byte(&mut board, write(address, 0));
        }
        for select in [0xe108, 0xe10c] {
            byte(&mut board, write(select, 0xff));
            for address in 0..=0xc000 {
                let expected = if address < 0x4000 {
                    0x5a
                } else if address < base || address == 0xc000 {
                    0xff
                } else {
                    let offset = usize::from(address - base) % bytes.len();
                    assert_eq!(
                        board.decode(read(address)),
                        Select::Cartridge(u16::try_from(offset).unwrap())
                    );
                    bytes[offset]
                };
                assert_eq!(
                    byte(&mut board, read(address)),
                    expected,
                    "{geometry:?} {address:04x}"
                );
            }
        }
    }
}

fn rows(board: &mut Board) -> [u8; 4] {
    [0xe800, 0xea00, 0xec00, 0xee00].map(|address| byte(board, read(address)))
}

#[test]
fn every_contact_closes_and_releases_only_its_own_bit_single_source_e1() {
    let mut board = empty();
    let buttons = [
        Button::Sl,
        Button::Sr,
        Button::Down,
        Button::Left,
        Button::Up,
        Button::Right,
    ];
    let functions = [
        Key::Enter,
        Key::Pallet,
        Key::Mode,
        Key::Monitor,
        Key::One,
        Key::Two,
    ];
    let movement = [
        Key::ColorLeft,
        Key::ColorRight,
        Key::CursorLeft,
        Key::CursorUp,
        Key::CursorDown,
        Key::CursorRight,
    ];
    for i in 0..6 {
        let mask = 4 << i;
        for (player, index) in [(Player::One, 0), (Player::Two, 3)] {
            let mut expected = [0; 4];
            expected[index] = mask;
            board.inputs.set_button(player, buttons[i], true);
            assert_eq!(rows(&mut board), expected);
            board.inputs.set_button(player, buttons[i], false);
            assert_eq!(rows(&mut board), [0; 4]);
        }
        for (key, index) in [(functions[i], 1), (movement[i], 2)] {
            let mut expected = [0; 4];
            expected[index] = mask;
            board.inputs.set_key(key, true);
            assert_eq!(rows(&mut board), expected);
            board.inputs.set_key(key, false);
            assert_eq!(rows(&mut board), [0; 4]);
        }
    }
}

#[test]
fn diagonals_both_fires_and_removing_the_paired_plug_single_source_e1() {
    let mut board = empty();
    for button in [Button::Up, Button::Right, Button::Sl] {
        board.inputs.set_button(Player::One, button, true);
    }
    for button in [Button::Down, Button::Sr] {
        board.inputs.set_button(Player::Two, button, true);
    }
    assert_eq!(rows(&mut board), [0xc4, 0, 0, 0x18]);
    board.inputs.set_key(Key::ColorLeft, true);
    board.inputs.set_key(Key::CursorRight, true);
    board.inputs.set_key(Key::Enter, true);
    board.inputs.set_button(Player::One, Button::Sr, true);
    board.inputs.set_button(Player::Two, Button::Sl, true);
    assert_eq!(rows(&mut board), [0xcc, 4, 0x84, 0x1c]);
    board.inputs.set_button(Player::One, Button::Right, false);
    assert_eq!(rows(&mut board), [0x4c, 4, 0x84, 0x1c]);
    board.inputs.unplug();
    assert_eq!(rows(&mut board), [0, 4, 0x84, 0]);
}
