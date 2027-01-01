// SPDX-License-Identifier: MPL-2.0
//! The Supercharger board against the contract of cartridge notes 12 and 13,
//! on a synthetic BIOS whose bytes identify themselves.
use alloc::{boxed::Box, vec, vec::Vec};
use top_6502::{AccessKind, Direction};
use top_state::file::PowerOn;

use super::{
    fastload::{Decline, HANDOFF_ADDRESS, Trigger},
    tape::{A26_SAMPLE_RATE, Tape, TapeKey, test_load},
    *,
};

const NTSC: u64 = 161_079_525;
const PATH: [u8; 4] = [4, 0, 0, 0];

/// A BIOS whose byte at offset `n` is `n % 251`.
fn bios() -> Box<[u8]> {
    (0..2048u32)
        .map(|n| u8::try_from(n % 251).unwrap())
        .collect()
}

/// A board whose tape holds one load per `(id, pages)` entry.
fn board(loads: &[(u8, u8)]) -> Mapper {
    let image: Vec<u8> = loads
        .iter()
        .flat_map(|&(id, pages)| test_load(id, pages, 1))
        .collect();
    Mapper::supercharger(
        Tape::from_a26(&image).unwrap(),
        bios(),
        PATH,
        PowerOn::default(),
    )
    .unwrap()
}

/// One bus cycle as the board delivers it: clock, address, data, then the
/// data phase.
fn step(mapper: &mut Mapper, at: u64, address: u16, direction: Direction, kind: AccessKind) -> u8 {
    let proposal = Proposal {
        id: 0,
        logical_address: address,
        pin_address: address & 0x1fff,
        direction,
        kind,
        logical_sync: kind == AccessKind::Opcode,
        pin_sync: None,
        hold_eligible: direction == Direction::Read,
    };
    mapper.clock(at, NTSC);
    mapper.address(proposal);
    let byte = match direction {
        Direction::Write(byte) => byte,
        Direction::Read if proposal.pin_address & 0x1000 != 0 => {
            mapper.read(proposal.pin_address, 0xaa)
        }
        Direction::Read => 0xaa,
    };
    mapper.data(proposal, byte);
    byte
}

fn read(mapper: &mut Mapper, at: u64, address: u16) -> u8 {
    step(mapper, at, address, Direction::Read, AccessKind::DataRead)
}

/// Latch `byte` with a read of $10xx and commit it with a read of $1FF8.
fn control(mapper: &mut Mapper, byte: u8) {
    read(mapper, 0, 0x1000 | u16::from(byte));
    read(mapper, 0, 0x1ff8);
}

/// Four address changes away from the cartridge, so the fifth cycle is the
/// destination.
const FILLER: [u16; 4] = [0x0080, 0x0081, 0x0080, 0x0081];

/// Store `value` at `address` with a complete transaction, with writes on.
fn store(mapper: &mut Mapper, address: u16, value: u8) {
    read(mapper, 0, 0x1000 | u16::from(value));
    for filler in FILLER {
        read(mapper, 0, filler);
    }
    assert_eq!(read(mapper, 0, address), value);
}

/// The sample count's first tick at the NTSC rate, so a board at that tick
/// reads exactly that sample of a tape playing from tick zero.
fn tick_of(sample: u64) -> u64 {
    (sample * NTSC).div_ceil(u64::from(A26_SAMPLE_RATE))
}

#[test]
fn the_control_byte_selects_the_windows() {
    let mut cart = board(&[(0, 1)]);
    // Power-on is mode 0 with the BIOS in the upper window.
    assert_eq!(cart.latches.rom[0], 0);
    assert_eq!(cart.peek(0x1800, 0), 0);
    assert_eq!(cart.peek(0x1801, 0), 1);
    assert_eq!(cart.peek(0x1000, 0x77), cart.ram()[2 * 2048]);
    for (mode, lower, upper) in [
        (0u8, 2u8, None),
        (1, 0, None),
        (2, 2, Some(0u8)),
        (3, 0, Some(2)),
        (4, 2, None),
        (5, 1, None),
        (6, 2, Some(1)),
        (7, 1, Some(2)),
    ] {
        control(&mut cart, mode << 2);
        let [low, high, ..] = cart.banks();
        assert_eq!(low.unwrap().bank, Bank::Ram(lower), "mode {mode} lower");
        assert_eq!(
            high.unwrap().bank,
            upper.map_or(Bank::Rom(0), Bank::Ram),
            "mode {mode} upper"
        );
    }
}

#[test]
fn a_control_read_answers_from_the_old_window() {
    let mut cart = board(&[(0, 1)]);
    // Hold $08: mode 2 puts RAM bank 0 in the upper window.
    read(&mut cart, 0, 0x1008);
    let seen = read(&mut cart, 0, 0x1ff8);
    assert_eq!(seen, bios()[0x7f8]);
    assert_eq!(cart.latches.rom[0], 0x08);
    assert_eq!(cart.peek(0x1ff8, 0), cart.ram()[0x7f8]);
    assert!(cart.hotspots().is_none());
    cart.set_hotspot_logging(true);
    control(&mut cart, 0x04);
    assert_eq!(cart.hotspots().unwrap().len(), 2);
}

#[test]
fn a_latched_byte_lands_on_the_fifth_changed_address() {
    let mut cart = board(&[(0, 1)]);
    // Mode 3 with writes on: RAM bank 0 below, bank 2 above.
    control(&mut cart, 0x0e);
    assert_eq!(cart.latches.rom[0], 0x0e);
    read(&mut cart, 0, 0x1055);
    assert_eq!(cart.latches.last_data, 0x55);
    for filler in FILLER {
        read(&mut cart, 0, filler);
    }
    assert_eq!(cart.latches.flags, 1 | (4 << 1));
    assert_eq!(read(&mut cart, 0, 0x1234), 0x55);
    assert_eq!(cart.ram()[0x234], 0x55);
    assert_eq!(cart.latches.flags, 0);
    // The upper window is bank 2 in this mode.
    store(&mut cart, 0x1900, 0x42);
    assert_eq!(cart.ram()[2 * 2048 + 0x100], 0x42);
    assert_eq!(cart.peek(0x1900, 0), 0x42);
}

#[test]
fn the_read_that_a_write_lands_on_latches_nothing() {
    let mut cart = board(&[(0, 1)]);
    control(&mut cart, 0x0e);
    // The destination is itself in $1000-10FF.
    store(&mut cart, 0x107f, 0x00);
    assert_eq!(cart.latches.last_data, 0x00);
    assert_eq!(cart.latches.flags, 0);
    // So the fifth change after it stores nothing.
    let before = cart.ram()[0x234];
    for filler in FILLER {
        read(&mut cart, 0, filler);
    }
    assert_eq!(read(&mut cart, 0, 0x1234), before);
    // The next read there latches as usual.
    store(&mut cart, 0x107e, 0x21);
    assert_eq!(cart.ram()[0x7e], 0x21);
}

#[test]
fn repeated_addresses_do_not_count_and_a_pending_write_keeps_its_byte() {
    let mut cart = board(&[(0, 1)]);
    control(&mut cart, 0x0e);
    store(&mut cart, 0x1234, 0x11);
    read(&mut cart, 0, 0x1077);
    for _ in 0..3 {
        read(&mut cart, 0, 0x0080);
    }
    // A second read of $10xx while a write is pending counts as an address
    // change and leaves the held byte alone.
    read(&mut cart, 0, 0x1099);
    assert_eq!(cart.latches.last_data, 0x77);
    assert_eq!(cart.latches.flags, 1 | (2 << 1));
    // The third change is a read of the destination, too early to land.
    assert_eq!(read(&mut cart, 0, 0x1234), 0x11);
    assert_eq!(cart.latches.flags, 1 | (3 << 1));
}

#[test]
fn a_write_cycle_or_a_bios_destination_lets_the_transaction_expire() {
    let mut cart = board(&[(0, 1)]);
    control(&mut cart, 0x0e);
    store(&mut cart, 0x1234, 0x11);
    read(&mut cart, 0, 0x1066);
    for filler in FILLER {
        read(&mut cart, 0, filler);
    }
    step(
        &mut cart,
        0,
        0x1234,
        Direction::Write(0x99),
        AccessKind::DataWrite,
    );
    assert_eq!(cart.latches.flags, 0);
    assert_eq!(read(&mut cart, 0, 0x1234), 0x11);
    // Mode 1 with writes on keeps the BIOS in the upper window.
    control(&mut cart, 0x06);
    let before = cart.ram().to_vec();
    read(&mut cart, 0, 0x1066);
    for filler in FILLER {
        read(&mut cart, 0, filler);
    }
    assert_eq!(read(&mut cart, 0, 0x1810), bios()[0x10]);
    assert_eq!(cart.ram(), before);
    assert_eq!(cart.latches.flags, 0);
}

#[test]
fn the_control_and_comparator_hotspots_cancel_a_pending_write() {
    // Mode 1 with writes on keeps the BIOS in the upper window.
    for hotspot in [0x1ff8, 0x1ff9] {
        let mut cart = board(&[(0, 1)]);
        control(&mut cart, 0x06);
        read(&mut cart, 0, 0x1055);
        assert_eq!(cart.latches.flags & 1, 1);
        read(&mut cart, 0, hotspot);
        assert_eq!(cart.latches.flags, 0, "${hotspot:04X}");
    }
    // A write to $1FF9 is not a comparator read and leaves it armed.
    let mut cart = board(&[(0, 1)]);
    control(&mut cart, 0x06);
    read(&mut cart, 0, 0x1055);
    step(
        &mut cart,
        0,
        0x1ff9,
        Direction::Write(0),
        AccessKind::DataWrite,
    );
    assert_eq!(cart.latches.flags & 1, 1);
}

#[test]
fn a_hotspot_on_the_fifth_change_cancels_the_write_before_it_lands() {
    // Mode 3 with writes on: $1FF8 is a byte of RAM bank 2.
    let mut cart = board(&[(0, 1)]);
    control(&mut cart, 0x0e);
    store(&mut cart, 0x1ff7, 0x31);
    let old = cart.ram()[2 * 2048 + 0x7f8];
    let held = !old & 0xfd;
    read(&mut cart, 0, 0x1000 | u16::from(held));
    for filler in FILLER {
        read(&mut cart, 0, filler);
    }
    assert_eq!(read(&mut cart, 0, 0x1ff8), old);
    assert_eq!(cart.ram()[2 * 2048 + 0x7f8], old);
    assert_eq!(cart.latches.rom[0], held);
    assert_eq!(cart.latches.flags, 0);
    // Mode 1 with writes on: $1FF9 is the comparator of the BIOS window.
    let mut cart = board(&[(0, 1)]);
    control(&mut cart, 0x06);
    let before = cart.ram().to_vec();
    read(&mut cart, 0, 0x1055);
    for filler in FILLER {
        read(&mut cart, 0, filler);
    }
    assert_eq!(read(&mut cart, 0, 0x1ff9), 0);
    assert_eq!(cart.latches.flags, 0);
    assert_eq!(cart.ram(), before);
}

#[test]
fn with_upper_ram_1ff9_is_an_ordinary_cycle_that_can_land_a_write() {
    let mut cart = board(&[(0, 1)]);
    // Mode 2 with writes on: RAM bank 0 in the upper window.
    control(&mut cart, 0x0a);
    read(&mut cart, 0, 0x1055);
    for filler in FILLER {
        read(&mut cart, 0, filler);
    }
    assert_eq!(read(&mut cart, 0, 0x1ff9), 0x55);
    assert_eq!(cart.ram()[0x7f9], 0x55);
    assert_eq!(cart.latches.flags, 0);
    // An earlier $1FF9 read only counts.
    read(&mut cart, 0, 0x1066);
    read(&mut cart, 0, 0x1ff9);
    assert_eq!(cart.latches.flags, 1 | (1 << 1));
}

#[test]
fn a_write_without_the_enable_bit_leaves_the_held_byte_alone() {
    let mut cart = board(&[(0, 1)]);
    read(&mut cart, 0, 0x1012);
    read(&mut cart, 0, 0x1034);
    assert_eq!(cart.latches.last_data, 0x34);
    assert_eq!(cart.latches.flags, 0);
    // A CPU write in $1000–10FF changes neither the held byte nor the arm.
    step(
        &mut cart,
        0,
        0x1056,
        Direction::Write(1),
        AccessKind::DataWrite,
    );
    assert_eq!(cart.latches.last_data, 0x34);
}

#[test]
fn the_comparator_follows_the_tape_only_while_it_plays() {
    let mut cart = board(&[(0, 1)]);
    // A stopped deck delivers no signal.
    assert_eq!(read(&mut cart, tick_of(44_100), 0x1ff9), 0);
    assert!(cart.tape_key(0, NTSC, TapeKey::Play));
    // The leader starts a second in: five high samples, five low, then a one.
    for (sample, level) in [
        (44_099, 0),
        (44_100, 1),
        (44_104, 1),
        (44_105, 0),
        (44_109, 0),
        (44_110, 1),
        (44_116, 1),
        (44_117, 0),
    ] {
        assert_eq!(
            read(&mut cart, tick_of(sample), 0x1ff9),
            level,
            "sample {sample}"
        );
    }
    // The level is also what a debugger peek reports at the last cycle.
    assert_eq!(cart.peek(0x1ff9, 0), 0);
    assert!(cart.tape_key(tick_of(44_110), NTSC, TapeKey::Stop));
    assert_eq!(read(&mut cart, tick_of(44_110), 0x1ff9), 0);
    // The tape ends in silence.
    assert!(cart.tape_key(0, NTSC, TapeKey::Rewind));
    assert!(cart.tape_key(0, NTSC, TapeKey::Play));
    let end = cart.tape().unwrap().len();
    assert_eq!(read(&mut cart, tick_of(end + 10), 0x1ff9), 0);
}

#[test]
fn a_powered_off_bios_and_a_ram_window_change_what_1ff9_returns() {
    let mut cart = board(&[(0, 1)]);
    control(&mut cart, 0x01);
    for address in [0x1800, 0x1ff9, 0x1fff] {
        assert_eq!(read(&mut cart, 0, address), 0xff, "${address:04X}");
    }
    // Mode 2 puts RAM bank 0 in the upper window: an ordinary RAM read.
    control(&mut cart, 0x08);
    let ram = cart.ram()[0x7f9];
    assert_eq!(read(&mut cart, 0, 0x1ff9), ram);
}

#[test]
fn the_deck_moves_and_cues_loads_by_position() {
    let mut cart = board(&[(0, 1), (4, 1), (0, 2)]);
    let status = |cart: &Mapper, at| cart.tape_status(at, NTSC).unwrap();
    let idle = status(&cart, 0);
    assert_eq!((idle.loads, idle.playing, idle.position), (3, false, 0));
    assert_eq!(idle.length, cart.tape().unwrap().len());
    assert_eq!(idle.rate, A26_SAMPLE_RATE);
    assert!(cart.tape_key(100, NTSC, TapeKey::Play));
    let playing = status(&cart, 100 + NTSC);
    assert!(playing.playing);
    assert_eq!(playing.position, 44_100);
    // A second press changes nothing.
    assert!(cart.tape_key(200, NTSC, TapeKey::Play));
    assert_eq!(status(&cart, 100 + NTSC).position, 44_100);
    // Stop holds the head where it was.
    assert!(cart.tape_key(100 + NTSC, NTSC, TapeKey::Stop));
    let stopped = status(&cart, 100 + 9 * NTSC);
    assert_eq!((stopped.playing, stopped.position), (false, 44_100));
    // Cue goes to a load by position, so duplicate IDs stay reachable.
    let loads = cart.tape().unwrap().loads().to_vec();
    assert_eq!(
        loads.iter().map(|load| load.id).collect::<Vec<_>>(),
        [0, 4, 0]
    );
    assert!(cart.tape_key(0, NTSC, TapeKey::Cue(2)));
    let cued = status(&cart, 0);
    assert_eq!((cued.selected, cued.position), (2, loads[2].start));
    assert!(!cart.tape_key(0, NTSC, TapeKey::Cue(3)));
    assert!(cart.tape_accepts(TapeKey::Cue(2).code(), 2));
    assert!(!cart.tape_accepts(TapeKey::Cue(3).code(), 3));
    assert!(cart.tape_key(0, NTSC, TapeKey::Rewind));
    let rewound = status(&cart, 0);
    assert_eq!((rewound.selected, rewound.position), (0, 0));
    let geometry = Geometry {
        banks: 3,
        ram_banks: 0,
    };
    assert!(cart.latches.valid(Scheme::Ar, geometry));
}

#[test]
fn a_loader_entry_is_counted_and_a_power_cycle_leaves_the_cassette() {
    let mut cart = board(&[(0, 1)]);
    // Only an opcode fetch at $F800 with the powered BIOS mapped counts.
    for (address, kind) in [(0x1801, AccessKind::Opcode), (0x1800, AccessKind::DataRead)] {
        step(&mut cart, 0, address, Direction::Read, kind);
    }
    assert_eq!(cart.tape_status(0, NTSC).unwrap().cues, 0);
    step(&mut cart, 0, 0x1800, Direction::Read, AccessKind::Opcode);
    assert_eq!(cart.tape_status(0, NTSC).unwrap().cues, 1);
    control(&mut cart, 0x01);
    step(&mut cart, 0, 0x1800, Direction::Read, AccessKind::Opcode);
    assert_eq!(cart.tape_status(0, NTSC).unwrap().cues, 1);

    assert!(cart.tape_key(0, NTSC, TapeKey::Play));
    assert!(cart.tape_key(NTSC, NTSC, TapeKey::Stop));
    assert!(cart.tape_key(NTSC, NTSC, TapeKey::Play));
    cart.power_cycle(PowerOn::default());
    assert_eq!(cart.latches.rom[0], 0);
    let status = cart.tape_status(2 * NTSC, NTSC).unwrap();
    assert_eq!((status.playing, status.cues), (true, 1));
    assert_eq!(status.position, 2 * 44_100);
}

#[test]
fn restored_latches_are_bounded() {
    let mut cart = board(&[(0, 1), (1, 1)]);
    let geometry = Geometry {
        banks: 2,
        ram_banks: 0,
    };
    assert!(cart.latches.valid(Scheme::Ar, geometry));
    assert!(cart.tape_key(7, NTSC, TapeKey::Play));
    assert!(cart.latches.valid(Scheme::Ar, geometry));
    let good = cart.latches;
    for (case, corrupt) in [
        (
            "unknown flag",
            (|l: &mut Latches| l.flags |= 0x20) as fn(&mut Latches),
        ),
        ("count without a write", |l| l.flags |= 2),
        ("count past the delay", |l| l.flags |= 1 | (5 << 1)),
        ("load past the tape", |l| l.seg[0] = 2),
        ("spare selector", |l| l.seg[2] = 1),
        ("spare ROM latch", |l| l.rom[1] = 1),
        ("address past the bus", |l| l.last_addr = 0x2000),
        ("absurd position", |l| l.mark = u64::MAX),
        ("anchor without a deck running", |l| {
            l.flags &= !0x10;
        }),
        ("DPC state", |l| l.dpc.rng = 1),
    ] {
        let mut latches = good;
        corrupt(&mut latches);
        assert!(!latches.valid(Scheme::Ar, geometry), "{case}");
    }
}

#[test]
fn the_generic_constructors_need_the_firmware() {
    assert_eq!(
        Mapper::new(
            Scheme::Ar,
            vec![0; 8448].into(),
            PATH,
            PowerOn::default(),
            false
        )
        .err(),
        Some(MapperError::MissingFirmware(Scheme::Ar))
    );
    let image = test_load(0, 1, 1);
    assert_eq!(
        Mapper::supercharger(
            Tape::from_a26(&image).unwrap(),
            vec![0; 100].into(),
            PATH,
            PowerOn::default()
        )
        .err(),
        Some(MapperError::InvalidImage {
            scheme: Scheme::Ar,
            len: 100
        })
    );
    assert_eq!(
        Scheme::Ar.validate(&[0; 6144]),
        Err(MapperError::InvalidImage {
            scheme: Scheme::Ar,
            len: 6144
        })
    );
    assert_eq!(Scheme::Ar.validate(&vec![0; 16_896]), Ok(()));
}

/// A board with a BIOS whose reset vector points at $FDC1, as the NTSC image's
/// does, and one load per `(id, pages)` entry.
fn fast_board(loads: &[(u8, u8)]) -> Mapper {
    let image: Vec<u8> = loads
        .iter()
        .flat_map(|&(id, pages)| test_load(id, pages, 1))
        .collect();
    let mut bios = vec![0xea; 2048];
    bios[0x7fc..0x7fe].copy_from_slice(&0xfdc1_u16.to_le_bytes());
    Mapper::supercharger(
        Tape::from_a26(&image).unwrap(),
        bios.into(),
        PATH,
        PowerOn::default(),
    )
    .unwrap()
}

#[test]
fn the_fast_load_triggers_are_the_reset_target_and_the_loader_entries() {
    let mut cart = fast_board(&[(0, 1)]);
    // At power-on the BIOS is mapped and powered.
    assert_eq!(cart.fast_load_trigger(0x1dc1), Some(Trigger::First));
    assert_eq!(cart.fast_load_trigger(0x1800), Some(Trigger::Loader));
    assert_eq!(cart.fast_load_trigger(0x180a), Some(Trigger::Loader));
    // The 6507 has 13 address pins: every mirror of an address is the same one.
    assert_eq!(cart.fast_load_trigger(0xf800), Some(Trigger::Loader));
    for other in [0x1801, 0x1809, 0x1dc0, 0x1dc2, 0x1000, 0x0000, 0x1ff8] {
        assert_eq!(cart.fast_load_trigger(other), None, "{other:#06x}");
    }
    // Upper RAM mapped, or the BIOS powered off: the guest is not in the BIOS.
    for byte in [2 << 2, 1] {
        control(&mut cart, byte);
        for address in [0x1dc1, 0x1800, 0x180a] {
            assert_eq!(cart.fast_load_trigger(address), None, "{byte:#04x}");
        }
    }
    // Other boards never trigger.
    let f8 = Mapper::new(
        Scheme::F8,
        vec![0; 8192].into(),
        PATH,
        PowerOn::default(),
        false,
    )
    .unwrap();
    assert_eq!(f8.fast_load_trigger(0x1800), None);
}

#[test]
fn a_fast_load_writes_its_pages_and_hands_over_the_control_byte() {
    let mut cart = fast_board(&[(0, 2)]);
    let before = cart.ram().to_vec();
    let handoff = cart
        .fast_load(Trigger::First, 0, 0, 0, NTSC)
        .expect("the load is selected");
    assert_eq!(handoff.index, 0);
    // test_load's control byte is $0B; a first load adds the calibrated delay bits.
    assert_eq!(handoff.control, 0x6b);
    // Pages 0 and 1 of bank 0 hold the payloads, the rest what it held.
    assert!(cart.ram()[..256].iter().all(|&b| b == 1));
    assert!(cart.ram()[256..512].iter().all(|&b| b == 2));
    assert_eq!(cart.ram()[512..], before[512..]);
    // Control: delay bits only, the BIOS in the upper window. The whole byte is
    // held, with no write pending, for the stub's read of $1FF8.
    assert_eq!(cart.latches.rom[0], 0x60);
    assert_eq!(cart.latches.last_data, 0x6b);
    assert_eq!(cart.latches.last_addr, HANDOFF_ADDRESS);
    assert_eq!(cart.latches.flags & 0x0f, 0);
    assert_eq!(cart.peek(0x1801, 0), 0xea);
    read(&mut cart, 0, 0x1ff8);
    assert_eq!(cart.latches.rom[0], 0x6b);
    // The deck stands at the end of the consumed load, stopped, with no cue.
    let status = cart.tape_status(0, NTSC).unwrap();
    assert_eq!(
        (status.selected, status.cues, status.playing),
        (0, 0, false)
    );
    assert_eq!(status.position, status.length);
}

#[test]
fn a_declined_fast_load_changes_nothing() {
    let mut cart = fast_board(&[(1, 1), (0, 1)]);
    let (ram, rom0, last, flags, seg, mark) = (
        cart.ram().to_vec(),
        cart.latches.rom[0],
        cart.latches.last_data,
        cart.latches.flags,
        cart.latches.seg,
        cart.latches.mark,
    );
    // A first load wants ID 0 and the first load ahead of the head asks for 1.
    assert_eq!(
        cart.fast_load(Trigger::First, 0, 0, 0, NTSC).err(),
        Some(Decline::HigherId)
    );
    assert_eq!(cart.ram(), ram);
    assert_eq!(
        (
            cart.latches.rom[0],
            cart.latches.last_data,
            cart.latches.flags,
            cart.latches.seg,
            cart.latches.mark
        ),
        (rom0, last, flags, seg, mark)
    );
    // Cueing load 1 puts the head ahead of ID 0 and the request is answered.
    assert!(cart.tape_key(0, NTSC, TapeKey::Cue(1)));
    assert_eq!(
        cart.fast_load(Trigger::First, 0, 0, 0, NTSC).unwrap().index,
        1
    );
}

#[test]
fn a_loader_request_scans_forward_from_a_playing_deck() {
    let mut cart = fast_board(&[(0, 1), (4, 1), (5, 1)]);
    assert!(cart.tape_key(0, NTSC, TapeKey::Play));
    // A request for 5 half a second in skips load 4, whose lead-in is ahead.
    let half = NTSC / 2;
    let handoff = cart
        .fast_load(Trigger::Loader, 5, 0xa0, half, NTSC)
        .unwrap();
    assert_eq!(handoff.index, 2);
    // The delay bits of $80 on entry are kept.
    assert_eq!(handoff.control, 0x0b | 0xa0);
    // The deck keeps playing from the end of the consumed load, and a later
    // request for it finds nothing ahead.
    let status = cart.tape_status(half, NTSC).unwrap();
    assert!(status.playing);
    assert_eq!((status.selected, status.position), (2, status.length));
    assert_eq!(
        cart.fast_load(Trigger::Loader, 5, 0, half, NTSC).err(),
        Some(Decline::NoLoad)
    );
    // Two seconds in, the head has passed every lead-in.
    let mut late = fast_board(&[(0, 1)]);
    assert!(late.tape_key(0, NTSC, TapeKey::Play));
    assert_eq!(
        late.fast_load(Trigger::First, 0, 0, 2 * NTSC, NTSC).err(),
        Some(Decline::NoLoad)
    );
}
