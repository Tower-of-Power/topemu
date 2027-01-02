// SPDX-License-Identifier: MPL-2.0
//! Synthetic instruction streams and electrical fixtures. Single-source
//! expectations refer to the hardware notes in the implementing modules.

use super::*;
use crate::clock::MAX_TICK;
use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_multipcm::SampleBus;
use top_state::{
    Form, MachineIdentity, Scratch, StateError, Stateful, Synced, decode, encode, size_bound,
};
use top_time::Time;
use top_v60::Kind;

// Distinct short synthetic operation lengths expose deadline ordering.
const TIMING: EepromTiming = EepromTiming {
    write: 4,
    erase: 8,
    write_all: 12,
    erase_all: 16,
};

fn regions() -> Regions {
    let mut rom = Regions {
        program: vec![0; 0x20_0000].into_boxed_slice(),
        audio: vec![0; 0x40_0000].into_boxed_slice(),
        tiles: vec![0; 0x400].into_boxed_slice(),
        sprites: vec![0; 0x40_0000].into_boxed_slice(),
    };
    rom.audio[0] = 0x76;
    rom
}

fn rom_copy(rom: &Regions) -> Regions {
    Regions {
        program: rom.program.clone(),
        audio: rom.audio.clone(),
        tiles: rom.tiles.clone(),
        sprites: rom.sprites.clone(),
    }
}

fn board(cabinet: Cabinet) -> Board {
    Board::new(cabinet, regions(), 5, TIMING).unwrap()
}

fn run(b: &mut Board, ticks: u64) {
    b.advance(ticks, |_, _| {});
}

fn write_byte(code: &mut Vec<u8>, addr: u32, byte: u8) {
    code.extend([0x09, 0x80, 0xf4, byte, 0xf3]);
    code.extend(addr.to_le_bytes());
}

fn reset_to_ram(rom: &mut Regions) {
    rom.program[0xf_fff0..0xf_fff6].copy_from_slice(&[0xd6, 0xf3, 0, 0, 0x20, 0]);
    rom.program[0x1f_fff0] = 0xcd;
}

#[test]
fn reset_alias_v60_strobes_z80_im2_and_shared_reply() {
    let mut rom = regions();
    reset_to_ram(&mut rom);
    let mut code = Vec::new();
    write_byte(&mut code, 0x2f_8001, 0x35);
    write_byte(&mut code, 0x20_8000, 0x46);
    write_byte(&mut code, 0x7f_e000, 0x39);
    write_byte(&mut code, 0xd0_0007, 0);
    write_byte(&mut code, 0xd0_0002, 0xa2);
    write_byte(&mut code, 0xd0_0006, 0xfb);
    write_byte(&mut code, 0xc0_001c, 4);
    code.extend([0xcd; 240]); // Let the sound CPU install its vector.
    write_byte(&mut code, 0xd0_000c, 0);
    code.push(0);
    let boot = [
        0x31, 0, 0xff, // SP in shared RAM
        0x3e, 1, 0xed, 0x47, 0xed, 0x5e, // I=1, IM 2
        0xd3, 0xd2, 0xaf, 0xd3, 0xd3, // route main to slot 2, enable
        0xfb, 0, 0x76,
    ];
    rom.audio[..boot.len()].copy_from_slice(&boot);
    rom.audio[0x104..0x106].copy_from_slice(&[0, 2]);
    let handler = [
        0x3a, 0, 0xe0, 0x3c, 0x32, 1, 0xe0, // return command + 1
        0xaf, 0xd3, 0xc5, 0x76, // clear slot and signal main
    ];
    rom.audio[0x200..0x200 + handler.len()].copy_from_slice(&handler);
    let mut b = Board::new(Cabinet::Driving, rom, 0, TIMING).unwrap();
    assert!(b.hw.work.write(0, &code));
    let mut fetches = Vec::new();
    let mut replies = Vec::new();
    b.advance(1800, |_, event| match event {
        Event::Main(cycle, _) if cycle.kind == Kind::Fetch => fetches.push(cycle.address),
        Event::Sound(CycleKind::Iack, _, vector) => replies.push(vector),
        Event::Unsupported { .. } => panic!("{event:?}"),
        _ => {}
    });
    assert_eq!(fetches[0], 0xff_fff0);
    assert!(fetches.contains(&0x20_0000));
    assert_eq!(&b.hw.work.bytes()[0x8000..0x8002], &[0x46, 0x35]);
    assert_eq!(replies, [4]);
    assert_eq!(b.hw.read(0x70_0001), 0x3a);
    assert_eq!(b.hw.vector(), Some(0xa2));
    assert_eq!(b.hw.sound.regs.vector(), None);
}

#[test]
fn v60_acceptance_fetches_programmed_vector_without_clearing_it() {
    let mut rom = regions();
    reset_to_ram(&mut rom);
    rom.program[0x148..0x14c].copy_from_slice(&0x600_u32.to_le_bytes());
    let mut b = Board::new(Cabinet::Standard, rom, 15, TIMING).unwrap();
    let code = [
        0x2d, 0x3f, 0xf4, 0, 0x80, 0x20, 0, // SP
        0x13, 0x80, 0xf4, 0, 0, 4, 0, 0xf4, 0, 0, 4, 0, // enable IRQ
        0,
    ];
    assert!(b.hw.work.write(0, &code));
    b.hw.write(0xd0_0000, 0x12);
    b.hw.write(0xd0_0001, 0x56);
    b.hw.write(0xd0_0007, 3);
    assert_eq!(b.hw.vector(), None);
    b.hw.write(0xd7_fff6, 0xfc);
    let mut reads = Vec::new();
    b.advance(120, |_, event| {
        if let Event::Main(c, _) = event {
            if c.kind == Kind::Read {
                reads.push(c.address);
            }
        }
    });
    assert_eq!(reads, [0x148, 0x14a]);
    assert_eq!(b.registers().pc, 0x601);
    assert_eq!(b.hw.vector(), Some(0x12));
    b.hw.write(0xd0_0007, 0xfe);
    assert_eq!(b.hw.vector(), Some(0x56));
}

#[test]
fn driving_reverse_scan_updates_the_backdrop_on_consecutive_blanks() {
    // At blank start, skip trailing zeroes in a four-byte work buffer
    // and publish the resulting index as red for the next visible frame.
    let mut rom = regions();
    reset_to_ram(&mut rom);
    rom.program[0x148..0x14c].copy_from_slice(&0x20_0080_u32.to_le_bytes());
    let mut b = Board::new(Cabinet::Driving, rom, 15, TIMING).unwrap();
    let entry = [
        0x2d, 0x3f, 0xf4, 0, 0x80, 0x20, 0, // interrupt stack
        0x2d, 0x21, 0xf4, 0, 1, 0x20, 0, // r1 points to the buffer
        0x13, 0x80, 0xf4, 0, 0, 4, 0, 0xf4, 0, 0, 4, 0, // enable IRQ
        0, 0x6a, 0xff, // halt again after interrupt return
    ];
    let mut handler = vec![
        0x58, 0x1b, 0x61, 3, 0xe0, // SKPCD.B [r1],3,0
        0x09, 0x1b, 0xf3, 0, 0, 0x60, 0, // MOV.B r27,palette
    ];
    write_byte(&mut handler, 0xd0_0007, 0xfe);
    handler.extend([0xea, 0xe0]); // RETIU 0
    assert!(b.hw.work.write(0, &entry));
    assert!(b.hw.work.write(0x80, &handler));
    b.hw.write(0x31_ff02, 63);
    b.hw.write(0xc0_001c, 6);
    b.hw.write(0xd0_0000, 0x12);
    b.hw.write(0xd0_0007, 0);
    b.hw.write(0xd0_0006, 0xfe);

    let mut previous = 0;
    for (frame, index) in (1_u64..).zip([3_u8, 1, 2, 0]) {
        let mut buffer = [0; 4];
        buffer[usize::from(index)] = 1;
        assert!(b.hw.work.write(0x100, &buffer));
        let mut acks = 0;
        let mut writes = 0;
        let end = (frame * u64::from(MASTER_HZ)).div_ceil(60);
        b.advance(end - b.tick(), |_, event| match event {
            Event::Unsupported { .. } => panic!("reverse scan stopped the main CPU"),
            Event::Main(c, _) if c.kind == Kind::Acknowledge => acks += 1,
            Event::Main(c, _) if c.kind == Kind::Write && c.address == 0x60_0000 => writes += 1,
            _ => {}
        });
        assert_eq!((acks, writes), (1, 1));
        assert_eq!(b.hw.vector(), None);
        assert_eq!(b.hw.read(0x60_0000), index);
        assert_eq!(&b.frame_rgb()[..3], &[previous << 3, 0, 0]);
        previous = index;
    }
}

#[test]
fn zero_reload_keeps_deadline_nonzero_replaces_only_its_timer() {
    let mut b = board(Cabinet::Standard);
    for port in [8, 10] {
        b.hw.write(0xd0_0000 + port + 1, 0);
        b.hw.write(0xd0_0000 + port, 1);
    }
    b.hw.write(0xd0_0007, 0);
    run(&mut b, 1000);
    b.hw.write(0xd0_0008, 1);
    b.hw.write(0xd0_000a, 0);
    let mut seen = Vec::new();
    b.advance(9000, |at, event| {
        if let Event::Timer(i) = event {
            seen.push((i, at));
        }
    });
    assert_eq!(
        seen,
        [
            (1, (4096 * u64::from(MASTER_HZ)).div_ceil(50_000_000)),
            (0, 5096)
        ]
    );
    assert_eq!(b.hw.irq[7], 24);
    assert_eq!(b.hw.read(0xd0_0008), 0xff);
}

#[test]
fn rational_crystal_second_and_blank_edges() {
    let mut b = board(Cabinet::Standard);
    let mut counts = [0_u32; 5];
    let mut exchanges = 0;
    let hz = u64::from(MASTER_HZ);
    b.advance(hz, |at, event| match event {
        Event::VBlank { width: 416 } => counts[0] += 1,
        Event::FrameStart => {
            counts[1] += 1;
            assert_eq!(at, (u64::from(counts[1]) * hz).div_ceil(60));
        }
        Event::Objects { .. } => {
            exchanges += 1;
            assert_eq!(counts[1], exchanges);
            // Add 50 microseconds before rounding to a crystal tick.
            let expected = ((u64::from(exchanges) * 1000 + 3) * hz).div_ceil(60_000);
            assert_eq!(at, expected);
        }
        Event::Stereo(_) => counts[2] += 1,
        Event::Pcm(_) => counts[3] += 1,
        Event::Fm(0, _) => counts[4] += 1,
        _ => {}
    });
    assert_eq!(counts, [60, 60, AUDIO_HZ, 12_500_000 / 384, MASTER_HZ / 24]);
    assert_eq!(exchanges, 59);
    assert_eq!(Board::validate(&b.scalars(), b.config()), Ok(()));
}

fn sound(b: &mut Board, kind: CycleKind, addr: u16, value: u8) -> u8 {
    let h = &mut b.hw;
    h.sound
        .access(&h.rom, &mut h.shared, &mut h.irq[7], kind, addr, value)
}

#[test]
fn nine_bank_bits_sound_arbitration_and_repeated_ports() {
    let mut rom = regions();
    for bit in 0..9 {
        rom.audio[(1 << bit) * 8192] = bit + 1;
    }
    let mut b = Board::new(Cabinet::Standard, rom, 0, TIMING).unwrap();
    for (i, upper) in (1_u8..).zip([0, 0, 0, 0, 0, 0, 4, 1, 2]) {
        sound(
            &mut b,
            CycleKind::IoWrite,
            0xb7af,
            if i <= 6 { 1 << (i - 1) } else { 0 },
        );
        sound(&mut b, CycleKind::IoWrite, 0xb0, upper);
        assert_eq!(sound(&mut b, CycleKind::Read, 0xa000, 0), i);
    }
    for slot in 0..3 {
        sound(&mut b, CycleKind::IoWrite, 0xd4 + slot, 1);
    }
    b.hw.write(0xd0_000f, 0);
    for (mask, vector) in [(0, 0), (1, 2), (3, 4), (7, 0xff)] {
        sound(&mut b, CycleKind::IoWrite, 0xd7, mask);
        assert_eq!(sound(&mut b, CycleKind::Iack, 0, 0), vector);
    }
    sound(&mut b, CycleKind::IoWrite, 0xf1, 0);
    assert_eq!(sound(&mut b, CycleKind::IoRead, 0xf1, 0), 0xff);
}

fn fm_write(b: &mut Board, port: u16, reg: u8, value: u8) {
    sound(b, CycleKind::IoWrite, port, reg);
    run(b, 24);
    sound(b, CycleKind::IoWrite, port + 1, value);
    run(b, 24 * 24);
}

#[test]
fn fm_a_drives_int_and_b_is_poll_only() {
    let mut b = board(Cabinet::Standard);
    sound(&mut b, CycleKind::IoWrite, 0xd1, 0);
    sound(&mut b, CycleKind::IoWrite, 0xd3, 0);
    for port in [0x90, 0x80] {
        fm_write(&mut b, port, 0x24, 0xff);
        fm_write(&mut b, port, 0x25, 3);
        fm_write(&mut b, port, 0x27, 5);
        run(&mut b, 24 * 64);
        assert_eq!(sound(&mut b, CycleKind::IoRead, port + 3, 0) & 1, 1);
        assert_eq!(b.hw.sound.regs.vector(), (port == 0x80).then_some(2));
        fm_write(&mut b, port, 0x27, 0x10);
        assert_eq!(b.hw.sound.regs.vector(), None);
    }
}

#[test]
fn pcm_playback_window_loop_and_double_marker() {
    let mut b = board(Cabinet::Standard);
    for page in 0..16 {
        sound(&mut b, CycleKind::Write, 0xcff7, page);
        sound(&mut b, CycleKind::Write, 0xd000, page | 0x80);
    }
    for page in 0..16 {
        sound(&mut b, CycleKind::Write, 0xc007, 128 | page);
        assert_eq!(sound(&mut b, CycleKind::Read, 0xd000, 0), page | 0x80);
    }
    for (addr, value) in [
        (0xc007, 0),
        (0xd000, 0xff),
        (0xd001, 0xfe),
        (0xc007, 0xc0),
        (0xc000, 255),
        (0xc001, 15),
        (0xc003, 8),
        (0xc004, 1),
        (0xc008, 0xfe),
    ] {
        sound(&mut b, CycleKind::Write, addr, value);
    }
    let mut frames = Vec::new();
    b.advance(2000, |_, e| {
        if let Event::Pcm(pins) = e {
            frames.push(pins);
        }
    });
    assert_eq!(frames, [[15040, 0]; 2]);
    sound(&mut b, CycleKind::Write, 0xd001, 0xff);
    b.advance(1000, |_, e| {
        if let Event::Pcm(pins) = e {
            frames.push(pins);
        }
    });
    assert_eq!(frames[2], [0; 2]);
}

#[test]
fn multi_wiring_keeps_page_strobes_independent() {
    let mut bytes = vec![0; 0x40_0000];
    for i in 0..8 {
        bytes[i * 0x8_0000] = u8::try_from(i).unwrap();
    }
    let mut pages = multi::Pages::default();
    pages.split(5 | (7 << 3));
    let mut bus = pages.bus(&bytes);
    assert_eq!(bus.read_sample(0), 0);
    assert_eq!(bus.read_sample(0x10_0000), 5);
    assert_eq!(bus.read_sample(0x18_0000), 7);
    pages.common(3);
    assert_eq!(pages.bus(&bytes).read_sample(0x10_0000), 3);
    assert_eq!(multi::CPU.memory_bus(), (32, 32));
}

#[test]
fn driving_shift_preload_lamps_and_meter_edges() {
    let mut b = board(Cabinet::Driving);
    b.set_inputs(Inputs {
        players: [6, 0, 0, 0],
        analog: [0x81, 0xc3, 0x54, 0],
        ..Inputs::default()
    });
    assert_eq!(b.hw.read(0xcf_ff80), 0xf9);
    assert_eq!(b.hw.read(0xc0_0001), 0xff);
    assert_eq!(
        (0..4)
            .map(|i| b.hw.read(0xc0_0010 + 2 * i))
            .collect::<Vec<_>>(),
        b"SEGA"
    );
    for channel in [2, 1, 0] {
        let captured = b.hw.io.pins.inputs.analog[channel];
        b.hw.write(0xc0_0050 + channel * 2, 0);
        let mut sample = 0;
        for i in 0..8 {
            if i == 4 {
                b.hw.io.pins.inputs.analog[channel] ^= 0xff;
            }
            let value = b.hw.read(0xc0_0050 + (i & 3) * 2);
            assert_eq!(value & 127, 127);
            sample = (sample << 1) | (value >> 7);
        }
        assert_eq!(sample, captured);
        assert_eq!(b.hw.read(0xc0_0050), 127);
    }
    b.hw.write(0xc0_0006, 7);
    assert!(!b.outputs().start_lamp);
    b.hw.write(0xc0_001e, 8);
    b.hw.write(0xc0_0006, 7);
    assert_eq!(b.hw.read(0xc0_001a), 8);
    assert_eq!(b.outputs().meters, [1, 1]);
    assert!(b.outputs().start_lamp);
    b.hw.write(0xc0_0006, 6);
    b.hw.write(0xc0_0006, 7);
    assert_eq!(b.outputs().meters, [2, 1]);
}

#[test]
fn parallel_panel_and_independent_coin_harness() {
    for cabinet in [Cabinet::FourPlayer, Cabinet::FourCoin] {
        let mut b = board(cabinet);
        for (seat, port) in [0, 2, 0x60, 0x62].into_iter().enumerate() {
            for bit in [0, 1, 2, 4, 5, 6, 7] {
                let mut inputs = Inputs::default();
                inputs.players[seat] = 1 << bit;
                b.set_inputs(inputs);
                assert_eq!(!b.hw.read(0xc0_0000 + port), 1 << bit);
            }
            b.set_inputs(Inputs {
                coins: 1 << seat,
                starts: 1 << seat,
                ..Inputs::default()
            });
            let e = !b.hw.read(0xc0_0008);
            let extra = !b.hw.read(0xc0_0064);
            assert_eq!((e >> 4) | ((extra & 3) << 2), 1 << seat);
            let coins = (e & 0x0c) | ((extra & 0x0c) << 2);
            assert_eq!(
                coins,
                if cabinet == Cabinet::FourCoin {
                    32 >> seat
                } else {
                    (4 << seat) & 0x0c
                }
            );
        }
        b.set_inputs(Inputs {
            switches: 15,
            ..Inputs::default()
        });
        assert_eq!(b.hw.read(0xc0_0008), 0xfc);
        assert_eq!(b.hw.read(0xc0_000a), 0xc5);
    }
}

fn serial(b: &mut Board, data: u16, count: u32) {
    for i in (0..count).rev() {
        let line = 32 | ((data >> i).to_le_bytes()[0] & 1) << 7;
        b.hw.write(0xc0_0006, line);
        b.hw.write(0xc0_0006, line | 64);
    }
}

#[test]
fn eeprom_write_enable_abort_read_and_reset_retention() {
    let mut b = board(Cabinet::Driving);
    b.hw.write(0xc0_001e, 8);
    for (command, bits) in [(0x145, 16), (0x130, 0), (0x145, 15)] {
        serial(&mut b, command, 9);
        serial(&mut b, 0xab05, bits);
        b.hw.write(0xc0_0006, 0);
        assert_eq!(&b.eeprom()[10..12], &[255; 2]);
    }
    serial(&mut b, 0x145, 9);
    serial(&mut b, 0x8357, 16);
    assert_eq!(b.hw.read(0xc0_000a) & 128, 0);
    b.hw.write(0xc0_0006, 0);
    run(&mut b, 3);
    assert_eq!(&b.eeprom()[10..12], &[255; 2]);
    run(&mut b, 1);
    assert_eq!(&b.eeprom()[10..12], &[0x83, 0x57]);
    b.reset();
    b.hw.write(0xc0_001e, 8);
    serial(&mut b, 0x185, 9);
    let mut result = 0_u16;
    for _ in 0..16 {
        serial(&mut b, 0, 1);
        result = result << 1 | u16::from(b.hw.read(0xc0_000a) >> 7);
    }
    assert_eq!(result, 0x8357);
}

fn synced(b: Board, id: u64) -> Synced<Board> {
    Synced::new(
        b,
        NonZeroU64::new(id).unwrap(),
        &MachineIdentity {
            fingerprint: [2; 16],
            behaviour_epoch: 1,
            tables: 0,
            continuations: &[],
            host_event_capacity: 0,
        },
    )
    .unwrap()
}

fn snapshot(machine: &mut Synced<Board>) -> Vec<u8> {
    machine.set_cut(Time::arcade(machine.sys.tick()));
    let mut bytes = vec![0; size_bound(machine)];
    let mut scratch = Scratch::new(machine.sys.scalars());
    encode(machine, Form::Positional, &mut bytes, &mut scratch).unwrap();
    bytes
}

#[test]
fn restore_mid_scanline_bus_adc_and_serial_then_replay_across_exchange() {
    let make = || {
        let mut rom = regions();
        rom.audio[..2].copy_from_slice(&[0x18, 0xfe]);
        rom.program[0xf_fff0..0xf_fff2].copy_from_slice(&[0x6a, 0]);
        Board::new(Cabinet::Driving, rom, 5, TIMING).unwrap()
    };
    let mut live = synced(make(), 1);
    let b = &mut live.sys;
    b.hw.write(0xc0_001c, 6);
    b.hw.write(0xc0_001e, 8);
    serial(b, 0x130, 9);
    b.hw.write(0xc0_0006, 0);
    serial(b, 0x140, 9);
    serial(b, 0x56, 8);
    b.hw.write(0xc0_0050, 0);
    assert_eq!(b.hw.read(0xc0_0050), 0xff);
    b.hw.write(0x60_0000, 31);
    b.hw.write(0x40_0001, 0xc0);
    run(b, u64::from(MASTER_HZ).div_ceil(60));
    b.hw.write(0xd0_0009, 0);
    b.hw.write(0xd0_0008, 1);
    run(b, 1551);
    for _ in 0..48 {
        if b.hw.sound.regs.bus.pending_effect().is_some() {
            break;
        }
        run(b, 1);
    }
    assert!(b.hw.sound.regs.bus.pending_effect().is_some());
    let saved = snapshot(&mut live);
    let mut copy = synced(make(), 2);
    let mut scratch = Scratch::new(copy.sys.scalars());
    decode(&mut copy, Form::Positional, &saved, &mut scratch).unwrap();
    let replay = |b: &mut Board, splits: &[u64]| {
        serial(b, 0x78, 8);
        b.hw.write(0xc0_0006, 0);
        assert_eq!(b.hw.read(0xc0_0054), 127);
        let mut events = Vec::new();
        for &ticks in splits {
            b.advance(ticks, |at, e| events.push((at, e)));
        }
        assert_eq!(&b.eeprom()[..2], &[0x56, 0x78]);
        events
    };
    let events = replay(&mut live.sys, &[8000]);
    assert!(
        events
            .iter()
            .any(|(_, e)| matches!(e, Event::Objects { .. }))
    );
    assert!(events.iter().any(|(_, e)| *e == Event::Timer(0)));
    assert_eq!(events, replay(&mut copy.sys, &[1, 2, 23, 1000, 6974]));
    assert_eq!(snapshot(&mut live), snapshot(&mut copy));
    let mut other = synced(board(Cabinet::Standard), 3);
    let before = snapshot(&mut other);
    assert_eq!(
        decode(&mut other, Form::Positional, &saved, &mut scratch),
        Err(StateError::Identity)
    );
    assert_eq!(snapshot(&mut other), before);
}

#[test]
fn profile_socket_and_clock_validation_precede_mutation() {
    let mut rom = regions();
    rom.program = vec![0; 31].into_boxed_slice();
    assert!(matches!(
        Board::new(Cabinet::Standard, rom, 0, TIMING),
        Err(RegionError::Program)
    ));
    let mut b = board(Cabinet::Standard);
    for _ in 0..120 {
        let state = b.scalars();
        assert_eq!(
            Board::validate(&state, b.config()),
            Ok(()),
            "tick {}",
            b.tick()
        );
        run(&mut b, 1);
    }
    let state = b.scalars();
    assert_eq!(
        Board::validate_cut(&state, b.config(), Time::arcade(0)),
        Err(StateError::InvalidScalar)
    );
    let mut changed = regions();
    changed.audio[0] = 0;
    let other = Board::new(Cabinet::Standard, changed, 5, TIMING).unwrap();
    assert_eq!(
        Board::validate(&state, other.config()),
        Err(StateError::Identity)
    );
}

#[test]
fn a_saved_tick_has_a_limit() {
    let stand = |tick| {
        let mut b = board(Cabinet::Standard);
        b.hw.clock = Clock::at(tick);
        b.reset();
        b.scalars()
    };
    let load = |state: &Scalars| {
        let mut b = board(Cabinet::Standard);
        b.load_scalars(state);
        synced(b, 1)
    };
    let last = stand(MAX_TICK - 1);
    let config = *board(Cabinet::Standard).config();
    assert_eq!(Board::validate(&last, &config), Ok(()));
    for tick in [MAX_TICK, u64::MAX] {
        assert_eq!(
            Board::validate(&stand(tick), &config),
            Err(StateError::InvalidScalar),
            "tick {tick}"
        );
    }
    // The last one still has room to run.
    let (mut fast, mut model) = (load(&last), load(&last));
    fast.sys.play(2000, |_, _| {});
    run(&mut model.sys, 2000);
    assert_eq!(fast.sys.tick(), MAX_TICK + 1999);
    assert_eq!(snapshot(&mut fast), snapshot(&mut model));
}

#[test]
fn reset_pin_during_z80_cycles_keeps_every_cut_restorable() {
    let mut rom = regions();
    // Load from the paged area, store to shared RAM and repeat.
    rom.audio[..8].copy_from_slice(&[0x3a, 0, 0xa0, 0x32, 0, 0xe0, 0x18, 0xf8]);
    let mut b = Board::new(Cabinet::Driving, rom, 0, TIMING).unwrap();
    for offset in 0..36 {
        b.hw.write(0xc0_001c, 4);
        run(&mut b, 64 + offset * 4 + 2);
        b.hw.write(0xc0_001c, 0);
        for _ in 0..36 {
            let at = b.tick();
            assert_eq!(
                Board::validate(&b.scalars(), b.config()),
                Ok(()),
                "tick {at}"
            );
            run(&mut b, 1);
        }
        assert!(b.z80.held_in_reset());
        b.reset();
        assert_eq!(Board::validate(&b.scalars(), b.config()), Ok(()));
    }
}

#[test]
fn mirrored_apertures_and_open_odd_lanes() {
    let mut b = board(Cabinet::Driving);
    let hw = &mut b.hw;
    for (base, mirror) in [
        (0x20_005a, 0x0f_0000),
        (0x31_005a, 0x0e_0000),
        (0x41_005a, 0x0e_0000),
        (0x60_005a, 0x0e_0000),
        (0x61_005a, 0x0e_ff80),
        (0x70_005a, 0x0f_e000),
    ] {
        hw.write(base | mirror, 0x47);
        assert_eq!(hw.read(base), 0x47);
        hw.write(base + 1, 0x91);
        assert_eq!(hw.read((base + 1) | mirror), 0x91);
    }
    assert_eq!(hw.read(0x0f_005a), 0);
    hw.write(0x5f_fff4, 3);
    hw.write(0x5f_fff5, 0);
    assert_eq!(hw.video.control.ports[2], 3);
    assert_eq!(hw.read(0x50_0005), 0xff);
    hw.write(0xcf_ff9c, 2);
    assert_eq!(hw.read(0xc0_0018), 2);
    hw.write(0xcf_ffd0, 0);
    hw.write(0xc0_0053, 0);
    assert_eq!(hw.read(0xcf_ffd1), 0xff);
    assert_eq!(hw.read(0xc0_0054), 0xff);
    assert_eq!(hw.read(0xcf_ffd6), 0x7f);
    hw.write(0xd7_fff0, 0x12);
    hw.write(0xd7_fff7, 1);
    hw.write(0xd7_fff6, 0xfe);
    hw.write(0xd8_0007, 0);
    assert_eq!(hw.vector(), Some(0x12));
    hw.write(0xd0_0007, 0);
    assert_eq!(hw.vector(), None);
}

#[test]
fn z80_effect_on_next_edge_is_saved_and_retired_once() {
    let mut b = board(Cabinet::Standard);
    b.hw.write(0xc0_001c, 4);
    for _ in 0..64 {
        run(&mut b, 4);
        let clock = b.tick() / 4;
        let receipt = &b.hw.sound.regs.bus;
        if receipt.pending_effect() == Some(clock) {
            assert!(receipt.req().request.edge < clock);
            assert_eq!(Board::validate(&b.scalars(), b.config()), Ok(()));
            let mut fetches = 0;
            b.advance(8, |_, event| {
                if let Event::Sound(CycleKind::Fetch, 0, 0x76) = event {
                    fetches += 1;
                }
            });
            assert_eq!(fetches, 1);
            return;
        }
    }
    panic!("missing first Z80 fetch");
}

/// Two boards about to run `code` from work RAM just before the end of the
/// first field.
fn against_model(rom: &Regions, code: &[u8], list: &[u8]) -> [Synced<Board>; 2] {
    [1, 2].map(|id| {
        let mut b = Board::new(Cabinet::Standard, rom_copy(rom), 5, TIMING).unwrap();
        // The CPU halts and the display is off for the first field.
        run(&mut b, u64::from(MASTER_HZ / 60) - 200);
        assert!(b.hw.work.write(0, code));
        assert!(b.hw.video.list.write(0, list));
        b.main.reset();
        synced(b, id)
    })
}

/// Play on the first board gives the samples and the savestate of the model
/// on the second one after each run. One run in three leaves the waiting
/// loops to the strobes. Returns the events of the model.
fn compare(boards: &mut [Synced<Board>; 2], runs: &[u64]) -> Vec<(u64, Event)> {
    let mut seen = Vec::new();
    let [play, model] = boards;
    for (i, &ticks) in runs.iter().enumerate() {
        play.sys.set_balanced(i % 3 != 1);
        let at = model.sys.tick();
        let mut samples = Vec::new();
        play.sys
            .play(ticks, |at, pins| samples.push((at, Event::Stereo(pins))));
        let first = seen.len();
        model.sys.advance(ticks, |at, event| seen.push((at, event)));
        let wanted = seen[first..]
            .iter()
            .filter(|(_, event)| matches!(event, Event::Stereo(_)));
        assert!(wanted.eq(&samples), "samples after {ticks} ticks at {at}");
        let same = snapshot(play) == snapshot(model);
        assert!(same, "state after {ticks} ticks at {at}");
    }
    seen
}

#[test]
fn pending_dots_keep_writes_in_beam_order() {
    let mut seed = 0x5279_u32;
    let mut noise = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let mut rom = regions();
    reset_to_ram(&mut rom);
    for byte in rom.tiles.iter_mut().chain(&mut rom.sprites[..0x1000]) {
        *byte = noise().to_le_bytes()[0];
    }
    // Pokes into everything that the beam reads, about one in three dots.
    let mut code = Vec::new();
    for (addr, byte) in [
        (0x31_ff03, 0),
        (0x31_ff02, 0),
        (0xc0_001e, 0x88),
        (0xc0_001c, 6),
    ] {
        write_byte(&mut code, addr, byte);
    }
    for _ in 0..3000 {
        let [kind, lo, hi, byte] = noise().to_le_bytes();
        let offset = u32::from(lo) | u32::from(hi) << 8;
        let (addr, byte) = match kind & 15 {
            0..=4 => (0x31_ff10 + offset % 0x70, byte),
            5..=9 => (0x30_0000 + offset * 2 % 0x1_ff00, byte),
            10 | 11 => (0x60_0000 + offset, byte),
            12..=14 => (0x61_0000 + offset % 128, byte),
            _ if lo & 1 == 0 => (0xc0_000e, byte),
            _ => (0xc0_001c, if lo & 0x0e == 0 { 4 } else { 6 }),
        };
        write_byte(&mut code, addr, byte);
    }
    code.push(0);
    // Every colour differs, so that a wrong dot shows.
    let colours: Vec<u8> = (0..0x8000).map(|_| noise().to_le_bytes()[0]).collect();
    let object = [0x000a_u16, 0x2008, 64, 200, 0, 5, 0, 0x1230, 0xc000];
    let mut boards = against_model(&rom, &code, &object.map(u16::to_le_bytes).concat());
    for board in &mut boards {
        assert!(board.sys.hw.video.palette.write(0, &colours));
    }
    compare(&mut boards, &[2100, 1, 7, 20_000, 999, 30_000]);
    let picture = boards[0].sys.frame_rgb();
    // The comparison means something only if the compared lines show colour.
    let beam = boards[0].sys.hw.clock.beam();
    let lit: Vec<usize> = picture[..beam * 3]
        .chunks_exact(WIDTH * 3)
        .map(|line| line.iter().filter(|&&c| c != 0).count())
        .collect();
    let share = 100 * lit.iter().sum::<usize>() / (beam * 3);
    assert!(
        lit.len() > 20 && lit.iter().all(|&n| n > 100) && share > 40,
        "{share} % of the components up to dot {beam}, by line {lit:?}"
    );
}

/// Clock bits into the EEPROM: data, clock and select on bits 7, 6 and 5.
fn shift(code: &mut Vec<u8>, data: u16, count: u32) {
    for bit in (0..count).rev() {
        let line = 32 | u8::from(data & (1 << bit) != 0) << 7;
        write_byte(code, 0xc0_0006, line);
        write_byte(code, 0xc0_0006, line | 64);
    }
}

#[test]
fn quiet_ticks_keep_every_device_edge() {
    let mut rom = regions();
    reset_to_ram(&mut rom);
    // FM A: both timers short and running, all keys on. The Z80 then reads
    // the FM status, and so follows every slot.
    let mut z80 = vec![0x31, 0, 0xff];
    for (port, value) in [
        (0xd0, 0),
        (0xd3, 0),
        (0x80, 0x24),
        (0x81, 0xff),
        (0x80, 0x25),
        (0x81, 3),
        (0x80, 0x26),
        (0x81, 0xff),
        (0x80, 0x27),
        (0x81, 0x3f),
    ] {
        z80.extend([0x3e, value, 0xd3, port]);
    }
    z80.extend([0xdb, 0x80, 0x32, 0, 0xe1, 0x18, 0xf9]);
    rom.audio[..z80.len()].copy_from_slice(&z80);
    let mut code = Vec::new();
    write_byte(&mut code, 0xc0_001e, 0x88);
    write_byte(&mut code, 0xc0_001c, 6);
    // Write enable, then two words of the EEPROM.
    shift(&mut code, 0x130, 9);
    for (command, data) in [(0x145, 0x5683), (0x146, 0x1279)] {
        write_byte(&mut code, 0xc0_0006, 0);
        shift(&mut code, command, 9);
        shift(&mut code, data, 16);
        // Select it again and sample the busy line into work RAM.
        write_byte(&mut code, 0xc0_0006, 0);
        write_byte(&mut code, 0xc0_0006, 32);
        for _ in 0..4 {
            code.extend([0x09, 0x80, 0xf3]);
            code.extend(0xc0_000a_u32.to_le_bytes());
            code.push(0xf3);
            code.extend(0x20_8000_u32.to_le_bytes());
        }
    }
    write_byte(&mut code, 0xc0_0006, 0);
    for round in 0..60_u8 {
        write_byte(&mut code, 0xd0_0009, 0);
        write_byte(&mut code, 0xd0_0008, 1 + (round & 3));
        write_byte(&mut code, 0xd0_000b, 0);
        write_byte(&mut code, 0xd0_000a, 1 + (round & 7));
        write_byte(&mut code, 0x31_ff5e, round);
    }
    code.push(0);
    let mut boards = against_model(&rom, &code, &0xc000_u16.to_le_bytes());
    let field = u64::from(MASTER_HZ / 60);
    let mut runs: Vec<u64> = (1..60).collect();
    runs.extend([5000, 1, 1, 1, 70_001, 2 * field]);
    let events = compare(&mut boards, &runs);
    assert_eq!(&boards[0].sys.eeprom()[10..14], &[0x56, 0x83, 0x12, 0x79]);
    for timer in 0..2 {
        assert!(events.iter().any(|&(_, e)| e == Event::Timer(timer)));
    }
    let count = |wanted: fn(Event) -> bool| events.iter().filter(|&&(_, e)| wanted(e)).count();
    assert!(count(|e| matches!(e, Event::Objects { .. })) >= 2);
    assert!(count(|e| matches!(e, Event::Sound(CycleKind::IoRead, _, _))) > 1000);
}

#[test]
fn random_programs_meet_at_the_same_ticks() {
    for seed in 1..=10_u32 {
        let mut state = seed.wrapping_mul(0x9e37_79b9);
        let mut noise = move || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state
        };
        let mut rom = regions();
        reset_to_ram(&mut rom);
        // Every interrupt vector leads to the handler in work RAM.
        for entry in rom.program[0x100..0x500].chunks_exact_mut(4) {
            entry.copy_from_slice(&0x20_f000_u32.to_le_bytes());
        }
        for byte in &mut rom.audio[..] {
            *byte = noise().to_le_bytes()[1];
        }
        // The Z80 opens its own interrupts, starts both FM timers and then
        // runs noise: half of the seeds from ROM, half from shared RAM.
        let mut z80 = vec![0x31, 0, 0xf0, 0xed, 0x56];
        for (port, value) in [
            (0xd0, 0),
            (0xd1, 1),
            (0xd3, 0),
            (0x80, 0x24),
            (0x81, 0xfe),
            (0x80, 0x26),
            (0x81, 0xff),
            (0x80, 0x27),
            (0x81, 0x3f),
        ] {
            z80.extend([0x3e, value, 0xd3, port]);
        }
        z80.extend([0xfb, 0xc3, 0, if seed % 2 == 0 { 0x10 } else { 0xe1 }]);
        rom.audio[..z80.len()].copy_from_slice(&z80);
        // Acknowledge, answer with a reply source and come back.
        rom.audio[0x38..0x48].copy_from_slice(&[
            0xf5, 0x3e, 0, 0xd3, 0xc5, 0x3a, 0, 0xe0, 0x3c, 0x32, 0, 0xe0, 0xf1, 0xfb, 0xed, 0x4d,
        ]);

        let mut code = vec![
            0x2d, 0x3f, 0xf4, 0, 0xf0, 0x20, 0, // stack below the handler
            0x13, 0x80, 0xf4, 0, 0, 4, 0, 0xf4, 0, 0, 4, 0, // enable IRQ
        ];
        write_byte(&mut code, 0xc0_001c, 6);
        // Timer 0 with the shortest period. The first 400 writes leave the
        // timers alone, so that it runs out at least once.
        write_byte(&mut code, 0xd0_0009, 0);
        write_byte(&mut code, 0xd0_0008, 1);
        for step in 0..4500 {
            let [kind, lo, hi, byte] = noise().to_le_bytes();
            let offset = u32::from(lo) | u32::from(hi) << 8;
            match kind {
                0..=99 => write_byte(&mut code, 0x70_0000 | offset & 0x1fff, byte),
                100..=179 => {
                    code.extend([0x09, 0x80, 0xf3]);
                    code.extend((0x70_0000 | offset & 0x1fff).to_le_bytes());
                    code.push(0xf3);
                    code.extend((0x20_f800 | offset & 0xff).to_le_bytes());
                }
                180..=239 => {
                    let ports = if step < 400 { 7 } else { 15 };
                    write_byte(&mut code, 0xd0_0000 | offset & ports, byte);
                }
                240..=252 => write_byte(&mut code, 0x31_ff00 | offset & 0xff, byte),
                // Hold the sound CPU in reset for a moment.
                _ => {
                    write_byte(&mut code, 0xc0_001c, 2);
                    if lo & 1 == 0 {
                        write_byte(&mut code, 0x70_0100, byte);
                    }
                    write_byte(&mut code, 0xc0_001c, 6);
                }
            }
        }
        code.extend([0, 0x6a, 0xff]); // halt again after an interrupt
        assert!(code.len() < 0xe000);
        let mut handler = Vec::new();
        write_byte(&mut handler, 0xd0_0007, 0);
        write_byte(&mut handler, 0xd0_000c, 0);
        handler.extend([0xea, 0xe0]); // RETIU 0

        let mut boards = against_model(&rom, &code, &0xc000_u16.to_le_bytes());
        for board in &mut boards {
            assert!(board.sys.hw.work.write(0xf000, &handler));
        }
        let runs: Vec<u64> = (0..40).map(|_| 1 + u64::from(noise() % 9000)).collect();
        let events = compare(&mut boards, &runs);
        let count = |wanted: fn(Event) -> bool| events.iter().filter(|&&(_, e)| wanted(e)).count();
        assert!(count(|e| matches!(e, Event::Sound(..))) > 1000);
        assert!(count(|e| matches!(e, Event::Main(..))) > 10_000);
        assert!(count(|e| matches!(e, Event::Timer(_))) > 0);
        assert_eq!(count(|e| matches!(e, Event::Unsupported { .. })), 0);
    }
}

/// A sound program that counts in shared RAM, waits for that long and raises
/// source 2. Both timers of FM A interrupt it.
fn replying_sound() -> Regions {
    let mut rom = regions();
    reset_to_ram(&mut rom);
    for entry in rom.program[0x100..0x500].chunks_exact_mut(4) {
        entry.copy_from_slice(&0x20_e000_u32.to_le_bytes());
    }
    let mut z80 = vec![0x31, 0, 0xf0, 0xed, 0x56];
    for (port, value) in [
        (0xd0, 0),
        (0xd1, 1),
        (0xd3, 0),
        (0x80, 0x24),
        (0x81, 0xfe),
        (0x80, 0x26),
        (0x81, 0xff),
        (0x80, 0x27),
        (0x81, 0x3f),
    ] {
        z80.extend([0x3e, value, 0xd3, port]);
    }
    z80.extend([0xfb, 0xc3, 0, 1]);
    rom.audio[..z80.len()].copy_from_slice(&z80);
    // Count in shared RAM, wait for that long and raise source 2.
    rom.audio[0x100..0x110].copy_from_slice(&[
        0x3a, 0, 0xe0, 0x3c, 0x32, 0, 0xe0, 0x47, 0x10, 0xfe, 0xd3, 0xc5, 0xd3, 0xc1, 0x18, 0xf0,
    ]);
    rom.audio[0x38..0x48].copy_from_slice(&[
        0xf5, 0x3e, 0, 0xd3, 0xc5, 0x3a, 0, 0xe0, 0x3c, 0x32, 0, 0xe0, 0xf1, 0xfb, 0xed, 0x4d,
    ]);
    rom
}

#[test]
fn a_waiting_program_meets_every_interrupt_at_its_tick() {
    // A loop that tests a flag in work RAM, one that takes it, one that gives
    // up after 300 turns, or a halt. Then clear the flag and look at the
    // sound side through the shared RAM.
    let flag = [0xf0, 0xf3, 0, 0x80, 0x20, 0, 0x64, 0xfa];
    let take = [0xa7, 0x80, 0xe0, 0xf3, 0, 0x80, 0x20, 0, 0x64, 0xf8];
    let timeout = [
        0x2d, 0x21, 0xf4, 44, 1, 0, 0, 0xf0, 0xf3, 0, 0x80, 0x20, 0, 0xc6, 0x41, 0xfa, 0xff,
    ];
    let waits = [&flag[..], &take, &timeout, &[0]];
    for (round, wait) in waits.into_iter().enumerate() {
        // Source 2 open, and masked.
        for mask in [0, 4] {
            let rom = replying_sound();
            let mut code = vec![0x2d, 0x3f, 0xf4, 0, 0xf0, 0x20, 0];
            for source in 0..5 {
                write_byte(&mut code, 0xd0_0000 + u32::from(source), source);
            }
            write_byte(&mut code, 0xd0_0006, mask);
            write_byte(&mut code, 0xd0_0007, 0);
            write_byte(&mut code, 0xc0_001c, 6);
            code.extend([0x13, 0x80, 0xf4, 0, 0, 4, 0, 0xf4, 0, 0, 4, 0]);
            let mut turn = wait.to_vec();
            write_byte(&mut turn, 0x20_8000, 0);
            turn.extend([0x09, 0x80, 0xf3, 0, 0, 0x70, 0, 0xf3, 0, 0xf8, 0x20, 0]);
            write_byte(&mut turn, 0x70_0002, 0x11);
            let back = u8::try_from(turn.len()).unwrap().wrapping_neg();
            turn.extend([0x6a, back]);
            code.extend(&turn);
            let mut handler = Vec::new();
            write_byte(&mut handler, 0xd0_0007, 0);
            write_byte(&mut handler, 0x20_8000, 1);
            write_byte(&mut handler, 0xd0_0009, 0);
            write_byte(&mut handler, 0xd0_0008, 2);
            handler.extend([0xea, 0xe0]); // RETIU 0

            let mut boards = against_model(&rom, &code, &0xc000_u16.to_le_bytes());
            for board in &mut boards {
                assert!(board.sys.hw.work.write(0xe000, &handler));
            }
            let mut runs: Vec<u64> = (0..120_u64).map(|i| 1 + i * i * 7 % 6007).collect();
            runs.push(u64::from(MASTER_HZ / 60));
            let events = compare(&mut boards, &runs);
            let acks = events
                .iter()
                .filter(|(_, e)| matches!(e, Event::Main(c, _) if c.kind == Kind::Acknowledge))
                .count();
            assert!(acks > 50, "{round} {mask}: {acks}");
            // The program did wait in a way that the fast path can prove.
            let b = &mut boards[0].sys;
            assert!((0..20_000).any(|_| {
                run(b, 2);
                b.main.period(&mut b.hw, 256).is_some()
            }));
        }
    }
}

#[test]
fn work_ahead_of_the_sound_side_is_taken_back() {
    let mut seed = 0x0007_5279_u32;
    let mut noise = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let rom = replying_sound();
    let mut code = vec![0x2d, 0x3f, 0xf4, 0, 0xf0, 0x20, 0];
    for source in 0..5 {
        write_byte(&mut code, 0xd0_0000 + u32::from(source), source);
    }
    write_byte(&mut code, 0xd0_0006, 0);
    write_byte(&mut code, 0xd0_0007, 0);
    write_byte(&mut code, 0xc0_001c, 6);
    code.extend([0x13, 0x80, 0xf4, 0, 0, 4, 0, 0xf4, 0, 0, 4, 0]);
    let head = u32::try_from(code.len()).unwrap();
    // Counters of every width in work RAM, in the sprite list and in pages of
    // video RAM that are seldom shown, and copies between them. To do any of
    // it twice shows. Few steps reach memory that the beam or the sound CPU
    // looks at.
    for _ in 0..1500 {
        let [kind, lo, hi, byte] = noise().to_le_bytes();
        let offset = u32::from(lo) | u32::from(hi & 1) << 8;
        let own = [0x20_8000, 0x30_8000, 0x41_0000][usize::from(hi >> 1) % 3] + offset;
        match kind {
            0..=159 => {
                code.extend([[0xd8, 0xda, 0xdc][usize::from(byte % 3)], 0xf3]);
                code.extend(own.to_le_bytes());
            }
            160..=247 => {
                code.extend([0x09, 0x80, 0xf3]);
                code.extend(own.to_le_bytes());
                code.push(0xf3);
                code.extend((own ^ 0x35).to_le_bytes());
            }
            248..=251 => write_byte(&mut code, 0x31_ff00 | offset & 0xff, byte),
            _ => write_byte(&mut code, 0x70_0002, byte),
        }
    }
    code.extend([0xd6, 0xf3]);
    code.extend((0x20_0000 + head).to_le_bytes());
    assert!(code.len() < 0x8000);
    let mut handler = Vec::new();
    write_byte(&mut handler, 0xd0_0007, 0);
    handler.extend([0xd8, 0xf3, 0, 0x80, 0x20, 0, 0xea, 0xe0]); // INC.B, RETIU 0

    let mut boards = against_model(&rom, &code, &0xc000_u16.to_le_bytes());
    for board in &mut boards {
        assert!(board.sys.hw.work.write(0xe000, &handler));
    }
    let (mut replies, mut back) = (0, 0);
    for i in 0..150_u64 {
        // Both kinds of profile end a run in turn.
        let runs = [1 + i * i * 7 % 6007, 1 + i * 131 % 4001];
        let events = compare(&mut boards, &runs[..=usize::from(i % 2 == 0)]);
        replies += events
            .iter()
            .filter(|(_, e)| matches!(e, Event::Main(c, _) if c.kind == Kind::Acknowledge))
            .count();
        back += usize::from(boards[0].sys.hw.lag.held != 0);
        assert!(boards[0].sys.hw.lag.old.is_empty());
    }
    assert!(replies > 60, "{replies}");
    assert!(back > 20, "{back}");
    // Writes of every width in every memory were among those taken back.
    let mut kinds = [[0; 3]; 3];
    for (address, bytes) in &boards[0].sys.hw.lag.undone {
        kinds[(address >> 20) as usize - 2][bytes.trailing_zeros() as usize] += 1;
    }
    assert!(kinds.as_flattened().iter().all(|&n| n > 5), "{kinds:?}");
}

/// A sound program that polls in the loop `wait`, works for a moment and
/// comes back. Both FM chips run their two timers, and FM A interrupts the
/// loop if `open` is true.
fn polling_sound(wait: &[u8], open: bool) -> Regions {
    let mut rom = regions();
    reset_to_ram(&mut rom);
    for entry in rom.program[0x100..0x500].chunks_exact_mut(4) {
        entry.copy_from_slice(&0x20_e000_u32.to_le_bytes());
    }
    rom.audio[..3].copy_from_slice(&[0xc3, 0, 2]);
    // Clear both timer flags and the pending sources, then count.
    rom.audio[0x38..0x4f].copy_from_slice(&[
        0xf5, 0x3e, 0x27, 0xd3, 0x80, 0x3e, 0x3f, 0xd3, 0x81, 0xaf, 0xd3, 0xc1, 0x3a, 1, 0xe0,
        0x3c, 0x32, 1, 0xe0, 0xf1, 0xfb, 0xed, 0x4d,
    ]);
    let mut start = vec![0x31, 0, 0xf0, 0xed, 0x56];
    for (port, value) in [(0xd0, 0), (0xd1, 1), (0xd3, 0)] {
        start.extend([0x3e, value, 0xd3, port]);
    }
    // Timer A overflows after 19 and 26 frames, timer B after 48 and 32.
    for (chip, a, low, b) in [(0x80, 0xfb, 1, 0xfd), (0x90, 0xf9, 2, 0xfe)] {
        for (register, value) in [(0x24, a), (0x25, low), (0x26, b), (0x27, 0x3f)] {
            start.extend([0x3e, register, 0xd3, chip, 0x3e, value, 0xd3, chip + 1]);
        }
    }
    start.extend([if open { 0xfb } else { 0xf3 }, 0xc3, 0, 1]);
    rom.audio[0x200..0x200 + start.len()].copy_from_slice(&start);
    // Count, take the flag, clear the timer flags and raise source 2.
    let mut turn = wait.to_vec();
    turn.extend([0x21, 0, 0xe0, 0x34, 0xaf, 0x32, 0x10, 0xe0]);
    for chip in [0x80, 0x90] {
        turn.extend([0x3e, 0x27, 0xd3, chip, 0x3e, 0x3f, 0xd3, chip + 1]);
    }
    turn.extend([0x3e, 0, 0xd3, 0xc5, 0xc3, 0, 1]);
    rom.audio[0x100..0x100 + turn.len()].copy_from_slice(&turn);
    rom
}

/// A main program that disturbs the sound CPU after waits of many lengths.
fn disturbing_main(seed: u32) -> Vec<u8> {
    let mut state = seed;
    let mut noise = move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    let mut code = vec![0x2d, 0x3f, 0xf4, 0, 0xf0, 0x20, 0];
    write_byte(&mut code, 0xd0_0006, 0);
    write_byte(&mut code, 0xd0_0007, 0);
    write_byte(&mut code, 0xc0_001c, 6);
    code.extend([0x13, 0x80, 0xf4, 0, 0, 4, 0, 0xf4, 0, 0, 4, 0]);
    for _ in 0..400 {
        let [kind, lo, hi, byte] = noise().to_le_bytes();
        let turns = [lo, if kind % 4 == 0 { hi % 4 } else { 0 }];
        code.extend([0x2d, 0x21, 0xf4, turns[0] | 1, turns[1], 0, 0]);
        code.extend([
            0xf0, 0xf3, 0, 0x80, 0x20, 0, 0xc6, 0x41, 0xfa, 0xff, // count down
        ]);
        match kind >> 2 {
            0..=35 => write_byte(&mut code, 0x70_0010, byte | 1),
            36..=47 => write_byte(&mut code, 0x70_0100 | u32::from(byte), hi),
            48..=60 => write_byte(&mut code, 0xd0_000c, 0),
            _ => {
                write_byte(&mut code, 0xc0_001c, 2);
                write_byte(&mut code, 0xc0_001c, 6);
            }
        }
    }
    code.extend([0, 0x6a, 0xff]);
    assert!(code.len() < 0xe000);
    code
}

#[test]
fn a_polling_sound_program_sees_every_change_at_its_clock() {
    // A flag of the main CPU and the status of FM A, that status alone, the
    // status of both chips, and the flag alone.
    let waits: [&[u8]; 4] = [
        &[
            0x3a, 0x10, 0xe0, 0xb7, 0x20, 6, 0xdb, 0x80, 0xe6, 3, 0x28, 0xf4,
        ],
        &[0xdb, 0x80, 0xe6, 3, 0x28, 0xfa],
        &[0xdb, 0x80, 0x47, 0xdb, 0x90, 0xb0, 0xe6, 3, 0x28, 0xf6],
        &[0x3a, 0x10, 0xe0, 0xb7, 0x28, 0xfa],
    ];
    for (round, wait) in waits.into_iter().enumerate() {
        for open in [false, true] {
            let rom = polling_sound(wait, open);
            let code = disturbing_main(0x5279_0001 + u32::from(open));
            let mut boards = against_model(&rom, &code, &0xc000_u16.to_le_bytes());
            let mut handler = Vec::new();
            write_byte(&mut handler, 0xd0_0007, 0);
            handler.extend([0xea, 0xe0]); // RETIU 0
            for board in &mut boards {
                assert!(board.sys.hw.work.write(0xe000, &handler));
            }
            let runs: Vec<u64> = (0..150_u64).map(|i| 1 + i * i * 7 % 12_007).collect();
            let mut polls = 0;
            for part in runs.chunks(10) {
                let events = compare(&mut boards, part);
                polls += events
                    .iter()
                    .filter(|(_, e)| matches!(e, Event::Sound(CycleKind::IoRead, _, _)))
                    .count();
                // Go on from a savestate, often inside a passed stretch.
                let saved = snapshot(&mut boards[0]);
                let fresh = Board::new(Cabinet::Standard, rom_copy(&rom), 5, TIMING).unwrap();
                let mut copy = synced(fresh, 3);
                let mut scratch = Scratch::new(copy.sys.scalars());
                decode(&mut copy, Form::Positional, &saved, &mut scratch).unwrap();
                boards[0] = copy;
            }
            assert!(polls > 1000 || round == 3, "{round} {open}: {polls}");
            // The program did wait in a way that the fast path can prove.
            let b = &mut boards[0].sys;
            b.set_balanced(true);
            let proofs = (0..200)
                .filter(|_| {
                    b.play(5000, |_, _| {});
                    b.hw.lag.watch.proof().is_some()
                })
                .count();
            assert!(proofs > 50, "{round} {open}: {proofs}");
        }
    }
}
