// SPDX-License-Identifier: MPL-2.0
//! Original programs and post-geometry stimuli. Expectations are
//! single-source unless testing board invariants or replay.

use super::*;
use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_mb86233::{Bus as DspBus, Cycle as DspCycle, Port, Request};
use top_state::{
    Form, MachineIdentity, Scratch, StateError, Stateful, Synced, decode, encode, size_bound,
};
use top_time::Time;
use top_v60::{Bus, Cycle, Kind, Reply, Step};

const TIMING: EepromTiming = EepromTiming {
    write: 400,
    erase: 800,
    write_all: 1200,
    erase_all: 1600,
};
const FIFO: u32 = 0xd8_0000;
const WORK: u32 = 0x50_0000;

fn words(dest: &mut [u8], at: usize, code: &[u16]) {
    for (out, word) in dest[at..].chunks_exact_mut(2).zip(code) {
        out.copy_from_slice(&word.to_be_bytes());
    }
}

fn program(dest: &mut [u8], code: &[u32]) {
    for (out, word) in dest.chunks_exact_mut(4).zip(code) {
        out.copy_from_slice(&word.to_le_bytes());
    }
}

fn regions() -> Regions {
    let blank = |len| vec![0; len].into_boxed_slice();
    let mut rom = Regions {
        main: blank(0x200_0000),
        polygons: blank(0x100_0000),
        copro_program: blank(0x2000),
        copro_table: blank(0x4_0000),
        copro_data: Some(blank(0x20_0000)),
        geometry: [blank(0x2000), blank(0x2000)],
        geometry_tables: blank(0x8_0000),
        raster_table: blank(0x2_0000),
        sound: blank(0xc_0000),
        samples: [blank(0x40_0000), blank(0x40_0000)],
        io: blank(0x1_0000),
        comm: Some(blank(0x2_0000)),
        eeprom_seed: Some([0x53; 128]),
    };
    // BR +16 across the reset wrap, then HALT unless a test adds a program.
    rom.main[0xff_fff0..0xff_fff2].copy_from_slice(&[0x6a, 0x10]);
    // Load the two bases. Copy [base0] to [base1+0x200] and loop.
    program(
        &mut rom.copro_program,
        &[0x4000_0100, 0x4100_0200, 0x1c0d_0080, 0xbd60_0002],
    );
    for (rom, literal) in rom.geometry.iter_mut().zip([0x5571, 0x5572]) {
        program(rom, &[0x5000_0000 | literal, 0xbd60_0001]);
    }
    words(&mut rom.sound, 0, &[0xf0, 0x3ffc, 0, 0x100]);
    words(&mut rom.sound, 0x100, &[0x60fe, 0x4e71]);
    rom.io[0] = 0x76;
    rom
}

fn board(rom: Regions) -> Board {
    Board::new(rom, [0x12, 0x34, 0x56], TIMING).unwrap()
}

fn cycle(b: &mut Board, kind: Kind, address: u32, enables: u8, data: u32) -> Reply {
    b.bus.cycle(Cycle {
        kind,
        address,
        enables,
        data,
    })
}

fn write(b: &mut Board, address: u32, data: u16) {
    assert!(matches!(
        cycle(b, Kind::Write, address, 3, u32::from(data)),
        Reply::Ready(_)
    ));
}

fn read(b: &mut Board, address: u32) -> u32 {
    let Reply::Ready(result) = cycle(b, Kind::Read, address, 3, 0) else {
        panic!("wait at {address:x}")
    };
    result
}

fn mov(program: &mut Vec<u8>, opcode: u8, source: &[u8], destination: u32) {
    program.extend([opcode, 0x80]);
    program.extend(source);
    program.push(0xf3);
    program.extend(destination.to_le_bytes());
}

#[test]
fn v60_reset_banks_seventeen_commands_and_five_programs() {
    let mut rom = regions();
    let mut code = Vec::new();
    mov(&mut code, 9, &[0xf4, 0x31], 0xe0_0004);
    rom.main[0x130_0000..0x130_0004].copy_from_slice(&0xbad0_cafe_u32.to_le_bytes());
    mov(&mut code, 0x2d, &[0xf3, 0, 0, 0x10, 0], WORK);
    for tag in 0..17_u8 {
        mov(&mut code, 0x25, &[0xf4, tag, 0x11, 0x22, 0x33], FIFO);
    }
    for tag in 0..17_u32 {
        mov(&mut code, 0x24, &[0xf3, 0, 0, 0xd8, 0], WORK + 4 + tag * 4);
    }
    rom.main[..code.len()].copy_from_slice(&code);
    let mut b = board(rom);
    let mut reset = false;
    let mut stalled = false;
    let mut seen = [false; 5];
    b.advance(12000, |tick, event| match event {
        Event::Main(Some(c), _) if tick == 5 => reset = c.address == 0xff_fff0,
        Event::Main(_, Step::Unsupported { .. }) => panic!("V60 decode"),
        Event::Dsp {
            socket,
            pc: 0,
            result: DspCycle::Retired,
        } => seen[socket] = true,
        Event::Dsp {
            socket: 0,
            result: DspCycle::Wait(Request::Write(Port::Data(0x400), 0x3322_1110)),
            ..
        } => stalled = true,
        _ => {}
    });
    assert!(reset && stalled);
    assert_eq!(seen, [true; 5]);
    assert_eq!(b.bus.system.bank, 3);
    assert_eq!(le32(b.bus.work.bytes(), 0), 0xbad0_cafe);
    for tag in 0..17_u32 {
        assert_eq!(
            le32(b.bus.work.bytes(), 1 + tag as usize),
            0x3322_1100 + tag
        );
    }
    assert_eq!(b.ports().queue_lengths(), [0, 0]);
    for i in 1..=4 {
        assert_eq!(
            b.dsp(i).unwrap().registers().a,
            if i <= 2 { 0x5571 } else { 0x5572 }
        );
    }
}

#[test]
fn backpressure_repeated_halves_byte_strobes_and_ram_walks() {
    let mut b = board(regions());
    assert_eq!(read(&mut b, FIFO + 2), 0);
    assert_eq!(cycle(&mut b, Kind::Read, FIFO, 3, 0), Reply::Wait);
    for tag in 0..16 {
        write(&mut b, FIFO, tag);
        write(&mut b, FIFO + 2, 0xa100 + tag);
    }
    assert_eq!(
        cycle(&mut b, Kind::IoWrite, FIFO + 2, 3, 0xabcd),
        Reply::Wait
    );
    b.advance(24, |_, _| {});
    assert_eq!(read(&mut b, FIFO), 0);
    assert_eq!(read(&mut b, FIFO + 2), 0xa100);
    assert_eq!(read(&mut b, FIFO + 2), 0xa100);
    assert_eq!(b.ports().queue_lengths(), [15, 0]);
    write(&mut b, 0xd0_0000, 0x9fff);
    cycle(&mut b, Kind::IoWrite, 0xd2_0000, 1, 0x12);
    cycle(&mut b, Kind::Write, 0xd2_0000, 2, 0x3400);
    write(&mut b, 0xd2_0002, 0x5678);
    assert_eq!(le32(b.bus.shared.bytes(), 0x1fff), 0x5678_3412);
    assert_eq!(read(&mut b, 0xd0_0000), 0xa000);
    let f = &mut b.bus;
    let mut bus = tgp::Copro {
        rom: &f.rom,
        ports: &mut f.ports,
        ram: &mut f.shared,
    };
    for n in 0..4_u16 {
        let reg = Port::Io(n * 8);
        let data = Port::Io(n * 8 + 1);
        assert!(bus.write(reg, 0x4_1ffc + u32::from(n)));
        assert!(bus.write(data, 0xc0 + u32::from(n)));
        assert!(bus.write(data, 0xd0 + u32::from(n)));
        assert!(bus.write(reg, u32::from(n)));
        assert_eq!(bus.peek(data), Some(0xd0 + u32::from(n)));
        assert_eq!(bus.read(data), Some(0xd0 + u32::from(n)));
    }
    assert_eq!(b.ports().cursors(), [1, 2, 3, 4]);
    assert_eq!(read(&mut b, 0xd2_0000), 0xd0);
    assert_eq!(read(&mut b, 0xd2_0002), 0);
    assert_eq!(read(&mut b, 0xd0_0000), 0xa001);
    assert_eq!(read(&mut b, 0xdc_0000), 0xffff);
}

#[test]
fn geometry_external_read_waits_without_stealing_a_command() {
    let mut rom = regions();
    program(
        &mut rom.geometry[0],
        &[0x4000_0100, 0x4100_0200, 0x1c0d_0080],
    );
    let mut b = board(rom);
    write(&mut b, FIFO, 1);
    write(&mut b, FIFO + 2, 2);
    let mut held = [false; 5];
    b.advance(60, |_, event| {
        if let Event::Dsp {
            socket,
            pc: 2,
            result: DspCycle::Wait(Request::Read(Port::Data(0x100))),
        } = event
        {
            held[socket] = true;
        }
    });
    assert_eq!(held, [true, true, true, false, false]);
    assert_eq!(b.ports().queue_lengths(), [0, 1]);
    assert_eq!(b.dsp(1).unwrap().held_word(), Some(0x1c0d_0080));
}

#[test]
fn coefficient_indices_and_data_page_wrap() {
    let mut rom = regions();
    for (i, word) in [
        (0, 1),
        (0x3fff, 2),
        (0x7fff, 3),
        (0x8001, 0x3f80_0000),
        (0xc000, 0xbf80_0000),
    ] {
        program(&mut rom.copro_table[4 * i..], &[word]);
    }
    program(
        &mut rom.copro_data.as_mut().unwrap()[0x2_0004..],
        &[0x1234_9876],
    );
    let mut b = board(rom);
    let f = &mut b.bus;
    let mut bus = tgp::Copro {
        rom: &f.rom,
        ports: &mut f.ports,
        ram: &mut f.shared,
    };
    assert!(bus.write(Port::Io(0x20), 0));
    assert_eq!(bus.read(Port::Io(0x20)), Some(1));
    assert_eq!(bus.read(Port::Io(0x21)), Some(2));
    assert_eq!(bus.read(Port::Io(0x22)), Some(0x8000_0001));
    assert!(bus.write(Port::Io(0x27), 0xffff));
    assert_eq!(bus.read(Port::Io(0x24)), Some(3));
    assert!(bus.write(Port::Io(0x28), 0xbf80_0000));
    assert_eq!(bus.read(Port::Io(0x29)), Some(0xbf80_0000));
    assert!(bus.write(Port::Io(0x2a), 0x3f80_0000));
    assert_eq!(bus.read(Port::Io(0x2a)), Some(0x3f80_0000));
    assert!(bus.write(Port::Io(0x2e), 0x8_ffff));
    assert_eq!(bus.read(Port::Io(0x8001)), Some(0x1234_9876));
}

#[test]
fn v60_services_serial_timer_and_vertical_vectors() {
    let mut rom = regions();
    let mut code = vec![
        0x2d, 0x3f, 0xf4, 0, 0x20, 0x50, 0, // interrupt stack
        0x13, 0x80, 0xf4, 0, 0, 4, 0, 0xf4, 0, 0, 4, 0, // enable interrupts
    ];
    mov(&mut code, 9, &[0xf4, 0xf4], 0xe0_0002);
    mov(&mut code, 0x1b, &[0xe1], 0xe0_0008);
    mov(&mut code, 9, &[0xf4, 0x4e], 0xc4_0002);
    mov(&mut code, 9, &[0xe5], 0xc4_0002);
    code.extend([0x6a, 0]);
    rom.main[..code.len()].copy_from_slice(&code);
    for source in [0_u8, 1, 3] {
        let start = 0x200 + u32::from(source) * 0x40;
        program(&mut rom.main[0x100 + usize::from(source) * 4..], &[start]);
        let mut handler = Vec::new();
        if source == 0 {
            mov(&mut handler, 0x1b, &[0xe0], 0xe0_0008);
        }
        mov(
            &mut handler,
            9,
            &[0xf4, 0xc0 + source],
            WORK + u32::from(source),
        );
        mov(&mut handler, 9, &[0xf4, 0x20], 0xe0_0000);
        handler.extend([0xea, 0xe0]);
        rom.main[start as usize..start as usize + handler.len()].copy_from_slice(&handler);
    }
    let mut b = board(rom);
    let mut vectors = Vec::new();
    let mut blank = 0;
    b.advance(FRAME_TICKS, |at, event| match event {
        Event::Main(_, Step::Exception { vector }) => vectors.push(vector),
        Event::VBlank => blank = at,
        _ => {}
    });
    assert_eq!(vectors, [67, 64, 65]);
    assert_eq!(blank, 384 * 3280);
    assert_eq!(&b.bus.work.bytes()[..4], &[0xc0, 0xc1, 0, 0xc3]);
    assert_eq!(read(&mut b, 0xe0_0002), 0xfff4);
    assert_eq!(read(&mut b, 0xe0_000c), 0);
    assert_eq!(b.bus.system.pending, 0);
}

#[test]
fn timers_mask_clear_priority_and_io_isolation() {
    let mut b = board(regions());
    assert_eq!(read(&mut b, 0xe0_0002), 0xffff);
    write(&mut b, 0xe0_000a, 2);
    b.advance(2048 * 5, |_, _| {});
    assert_eq!(read(&mut b, 0xe0_000e), 1);
    write(&mut b, 0xe0_0002, 0xfc);
    write(&mut b, 0xe0_0008, 1);
    b.advance(2048 * 5, |_, _| {});
    assert_eq!(b.bus.system.pending, 1);
    b.bus.system.raise(1);
    assert_eq!(cycle(&mut b, Kind::Acknowledge, 0, 1, 0), Reply::Ready(0));
    assert_eq!(b.bus.system.pending, 3);
    write(&mut b, 0xe0_0000, 0x20);
    assert_eq!(b.bus.system.pending, 2);
    write(&mut b, 0xe0_0000, 0x10);
    assert_eq!(b.bus.system.pending, 0);
    cycle(&mut b, Kind::IoWrite, WORK, 3, 0x5678);
    assert_eq!(read(&mut b, WORK), 0);
}

fn sound_program(rom: &mut Regions) {
    // Configure the 82C51 before lowering the 68000 interrupt mask.
    words(&mut rom.sound, 0x68, &[0, 0x180]);
    words(
        &mut rom.sound,
        0x100,
        &[
            0x13fc, 0x4e, 0xc2, 3, 0x13fc, 5, 0xc2, 3, 0x46fc, 0x2000, 0x60fe, 0x4e71,
        ],
    );
    // Receive, send the same byte back and key both chips from the ISR.
    let mut irq = vec![0x13f9, 0xc2, 1, 0xf0, 1, 0x13f9, 0xf0, 1, 0xc2, 1];
    for (base, bank) in [(0xc4, 1), (0xc6, 2)] {
        irq.extend([0x33fc, bank, base + 1, 0]);
        for (reg, value) in [(1, 0), (3, 0x10), (4, 0x80)] {
            irq.extend([0x13fc, reg, base, 5, 0x13fc, value, base, 1]);
        }
    }
    irq.push(0x4e73);
    words(&mut rom.sound, 0x180, &irq);
    rom.samples[0][..12].copy_from_slice(&[0x10, 0x20, 0, 0, 0, 0xff, 0xfc, 0, 0xf0, 0, 0xff, 0]);
    rom.samples[0][0x10_2000..0x10_2004].fill(0x30);
    rom.samples[1][..12].copy_from_slice(&[0x50, 0x20, 0, 0, 0, 0xff, 0xfc, 0, 0xf0, 0, 0xff, 0]);
    rom.samples[1][0x20_2000..0x20_2006].copy_from_slice(&[0xe0, 0, 0xe0, 0xe0, 0, 0xe0]);
}

fn serial_start(b: &mut Board, data: u8) {
    write(b, 0xc4_0002, 0x4e);
    write(b, 0xc4_0002, 5);
    write(b, 0xc4_0000, u16::from(data));
}

fn arm_sound_receiver(b: &mut Board) {
    b.bus.sound.uart[1].write_control(0x4e);
    b.bus.sound.uart[1].write_control(5);
    // The 8251 needs to sample idle high before the first falling edge
    // after reset (top-i8251, quirk 9). One RxC period is 160 board ticks.
    b.advance(160, |_, _| {});
}

#[test]
fn sound_68000_acknowledges_serial_and_keys_two_sample_buses() {
    let mut rom = regions();
    sound_program(&mut rom);
    let mut b = board(rom);
    b.advance(4000, |_, _| {});
    serial_start(&mut b, 0xa6);
    let mut ack = false;
    let mut heard = [false; 2];
    let mut output = false;
    b.advance(70000, |_, event| match event {
        Event::Local {
            master: 0,
            kind: CycleKind::Iack,
            data: 26,
            ..
        } => ack = true,
        Event::Pcm(i, [l, r]) if l != 0 && l == r => heard[i] = (l > 0) == (i == 0),
        Event::Stereo([l, _]) if l != 0 => output = true,
        _ => {}
    });
    assert!(ack && output);
    assert_eq!(heard, [true; 2]);
    assert_eq!(b.bus.sound.mixer.banks, [1, 2]);
    assert_eq!(b.bus.sound.ram.bytes()[1], 0xa6);
    assert!(b.bus.sound.uart[0].rx_ready());
    assert_eq!(read(&mut b, 0xc4_0000), 0xffa6);
    assert!(!b.bus.sound.uart[0].rx_ready());
}

#[test]
fn serial_ready_empty_overrun_and_mid_byte_reset() {
    let mut b = board(regions());
    arm_sound_receiver(&mut b);
    serial_start(&mut b, 0x15);
    b.advance(160, |_, _| {});
    assert!(b.bus.sound.uart[0].tx_ready());
    assert!(!b.bus.sound.uart[0].tx_empty());
    // Receive at the stop-bit midpoint, then finish the full 8N1 frame.
    b.advance(152 * 160 - 1, |_, _| {});
    assert!(!b.bus.sound.uart[1].rx_ready());
    b.advance(1, |_, _| {});
    assert!(b.bus.sound.uart[1].rx_ready());
    assert_eq!(b.bus.sound.uart[1].peek_data(), 0x15);
    b.advance(8 * 160 - 1, |_, _| {});
    assert!(!b.bus.sound.uart[0].tx_empty());
    b.advance(1, |_, _| {});
    assert!(b.bus.sound.uart[0].tx_empty());
    assert!(b.bus.sound.uart[1].rx_ready());
    write(&mut b, 0xc4_0000, 0x44);
    b.advance(26000, |_, _| {});
    assert_ne!(
        b.bus.sound.uart[1].read_status() & top_i8251::STATUS_OVERRUN,
        0
    );
    write(&mut b, 0xc4_0000, 0x77);
    b.advance(4000, |_, _| {});
    b.reset();
    b.advance(26000, |_, _| {});
    assert!(b.bus.sound.uart[0].tx_empty());
    assert!(!b.bus.sound.uart[1].rx_ready());
}

#[test]
fn z80_firmware_samples_panel_adc_and_mailbox() {
    let mut rom = regions();
    let mut code = Vec::new();
    let store = |code: &mut Vec<u8>, port, value| code.extend([0x3e, value, 0x32, port, 0x80]);
    store(&mut code, 8, 0x4e);
    for (index, (mux, source)) in [(0, 0x8001_u16), (1, 0x8002), (0, 0xc000), (1, 0xc000)]
        .into_iter()
        .enumerate()
    {
        store(&mut code, 0, mux);
        let [lo, hi] = source.to_le_bytes();
        code.extend([0x3a, lo, hi, 0x32, 0, 0x80]);
        store(&mut code, 9, 0x70 + index.to_le_bytes()[0]);
    }
    store(&mut code, 0, 4);
    store(&mut code, 9, 0);
    store(&mut code, 9, 0x87);
    code.extend([0x3a, 2, 0x80, 0x32, 5, 0x80, 0x76]);
    rom.io[..code.len()].copy_from_slice(&code);
    let mut b = board(rom);
    b.set_inputs(Inputs {
        pressed: [0x11, 2, 4],
        analog: [0x87, 0, 0, 0, 0x76, 0, 0, 0],
    });
    write(&mut b, 0xc0_0008, 0x39);
    b.advance(20000, |_, _| {});
    assert_eq!(b.outputs(), 0x39);
    for (i, want) in [0xee, 0x34, 0x87, 0x76].into_iter().enumerate() {
        let addr = 0xc0_0000 + u32::try_from(i).unwrap() * 2;
        assert_eq!(cycle(&mut b, Kind::Read, addr, 1, 0), Reply::Wait);
        assert_eq!(read(&mut b, addr), 0xff00 | want);
    }
    write(&mut b, 0xb0_1000, 1);
    write(&mut b, 0xb0_1002, 1);
    write(&mut b, 0xb0_0ffe, 0xabcd);
    assert_eq!(read(&mut b, 0xb0_1002), 0xff81);
    assert_eq!(read(&mut b, 0xb0_0ffe), 0xabcd);
}

fn face(descriptor: u16, depth: i32) -> Face {
    Face {
        vertices: [[-5, -2], [6, -2], [6, 7], [-5, 7]],
        depth,
        descriptor,
        light: 12,
        stipple: false,
        above_hud: false,
    }
}

#[test]
fn raster_depth_ties_viewport_clipping_wires_and_transparent_holes() {
    let mut raster = Raster::default();
    let mut faces = [
        face(1, 2),
        face(2, 7),
        face(3, 2),
        Face {
            stipple: true,
            ..face(0, 0)
        },
    ];
    raster.submit(
        &mut faces,
        Viewport {
            left: 1,
            ..Viewport::SCREEN
        },
    );
    assert_eq!(faces.map(|f| f.descriptor), [2, 1, 3, 0]);
    assert_eq!(raster.pixel(0, 0, false), None);
    assert_eq!(raster.pixel(1, 0, false), Some((3, 12)));
    assert_eq!(raster.pixel(1, 1, false), Some((0, 12)));
    assert_eq!(raster.pixel(6, 7, false), Some((3, 12)));
    assert_eq!(raster.pixel(7, 7, false), None);
    let a = [i16::MIN, 3];
    let b = [i16::MAX, 3];
    let wire = Face {
        vertices: [a, a, b, b],
        ..face(4, 99)
    };
    raster.submit(&mut [wire], Viewport::SCREEN);
    assert_eq!(raster.pixel(WIDTH - 1, 3, false), Some((4, 12)));
    assert_eq!(raster.pixel(3, 3, false), Some((4, 12)));
    assert_eq!(raster.pixel(WIDTH, 3, false), None);
    let tri = Face {
        vertices: [[1, 1], [5, 1], [1, 5], [1, 5]],
        ..face(6, 0)
    };
    raster.submit(&mut [tri], Viewport::SCREEN);
    assert_eq!(raster.pixel(2, 4, false), Some((6, 12)));
    assert_ne!(raster.pixel(3, 4, false), Some((6, 12)));
    let endpoints = [[-512, 10], [-512, 10], [512, 14], [512, 14]];
    raster.submit(
        &mut [Face {
            vertices: endpoints,
            ..face(9, 0)
        }],
        Viewport::SCREEN,
    );
    for column in 0..WIDTH {
        assert_eq!(
            raster.pixel(column, 12 + column / 256, false),
            Some((9, 12))
        );
    }
    raster.clear();
    assert_eq!(raster.pixel(2, 4, false), None);
}

#[test]
fn list_enable_pages_tile_masks_line_scroll_and_hud_overlays() {
    let mut b = board(regions());
    write(&mut b, 0x60_0000, 1);
    write(&mut b, 0x61_0000, 0x41);
    write(&mut b, 0x61_0002, 0x5678);
    assert_eq!(b.display_slot(0), None);
    write(&mut b, 0x68_0002, 31);
    assert_eq!(b.display_slot(0), Some(1));
    write(&mut b, 0x68_0000, 8);
    assert_eq!(b.display_slot(0), Some(0x5678_0041));
    assert_eq!(read(&mut b, 0x68_0000), 0x78);
    assert_eq!(b.display_slot(0x4000), None);
    write(&mut b, 0x68_0000, 4);
    // Different high-category pens with identical RGB. Pen zero is transparent.
    write(&mut b, 0x70_0000, 0x8001);
    write(&mut b, 0x78_0020, 0x1201);
    write(&mut b, 0x90_0002, 0x801f);
    write(&mut b, 0x90_0004, 0x801f);
    assert_eq!(b.tile(0, 0, 0).unwrap().pen, 1);
    assert_eq!(b.tile(0, 1, 0).unwrap().pen, 2);
    write(&mut b, 0x70_c000, 0x4000);
    assert_eq!(b.tile(0, 8, 0).unwrap().map, 1);
    write(&mut b, 0x70_a000, 0x8000);
    write(&mut b, 0x70_8000, 1);
    assert_eq!(b.tile(0, 1, 0).unwrap().pen, 1);
    write(&mut b, 0x70_8000, 0);
    // Green transfer for the ordinary polygon and blue for the upper plane.
    write(&mut b, 0x90_2002, 1 << 5);
    write(&mut b, 0x90_2004, 1 << 10);
    write(&mut b, 0x91_4218, 0xf8);
    write(&mut b, 0x91_8218, 0xf8);
    b.bus
        .video
        .raster
        .submit(&mut [face(1, 0)], Viewport::SCREEN);
    b.bus.video.raster.submit(
        &mut [Face {
            above_hud: true,
            ..face(2, 0)
        }],
        Viewport {
            left: 3,
            ..Viewport::SCREEN
        },
    );
    b.advance(20, |_, _| {});
    assert_eq!(
        &b.frame_rgb()[..12],
        &[255, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255]
    );
    b.advance(FRAME_TICKS - 20, |_, _| {});
    assert_eq!(b.display_slot(0), Some(0x5678_0041));
}

fn synced(rom: Regions) -> Synced<Board> {
    Synced::new(
        board(rom),
        NonZeroU64::MIN,
        &MachineIdentity {
            fingerprint: [7; 16],
            behaviour_epoch: 1,
            tables: 0,
            continuations: &[],
            host_event_capacity: 0,
        },
    )
    .unwrap()
}

fn snapshot(b: &mut Synced<Board>) -> Vec<u8> {
    b.set_cut(Time::arcade(b.sys.tick()));
    let mut bytes = vec![0; size_bound(b)];
    encode(
        b,
        Form::Positional,
        &mut bytes,
        &mut Scratch::new(b.sys.scalars()),
    )
    .unwrap();
    bytes
}

#[test]
fn replay_mid_serial_stop_bit_half_fifo_and_timer_across_slices() {
    let mut live = synced(regions());
    arm_sound_receiver(&mut live.sys);
    serial_start(&mut live.sys, 0x97);
    write(&mut live.sys, 0xe0_0008, 3);
    write(&mut live.sys, 0xe0_0002, 0xfe);
    write(&mut live.sys, FIFO, 0x4567);
    write(&mut live.sys, 0x40_0000, 0xcafe);
    // Stop starts at tick 23,360. The receiver samples it at 24,640.
    live.sys.advance(24_537 - live.sys.tick(), |_, _| {});
    assert!(!live.sys.bus.sound.uart[0].tx_empty());
    assert!(!live.sys.bus.sound.uart[1].rx_ready());
    assert!(live.sys.dsp(0).unwrap().held_word().is_some());
    let saved = snapshot(&mut live);
    let mut copy = synced(regions());
    let mut scratch = Scratch::new(copy.sys.scalars());
    decode(&mut copy, Form::Positional, &saved, &mut scratch).unwrap();
    let run = |b: &mut Board, slices: &[u64]| {
        let mut events = Vec::new();
        write(b, FIFO + 2, 0x1234);
        for &ticks in slices {
            b.advance(ticks, |at, event| events.push((at, event)));
        }
        assert_eq!(read(b, FIFO), 0x4567);
        assert_eq!(read(b, FIFO + 2), 0x1234);
        assert_eq!(b.bus.system.pending, 1);
        assert_eq!(b.bus.sound.uart[1].read_data(), 0x97);
        events
    };
    assert_eq!(
        run(&mut live.sys, &[10000]),
        run(&mut copy.sys, &[1, 2, 7, 1111, 8879])
    );
    assert_eq!(live.sys.frame_rgb(), copy.sys.frame_rgb());
    assert_eq!(snapshot(&mut live), snapshot(&mut copy));
    copy.sys.reset();
    assert_eq!(&copy.sys.battery()[..2], &[0xfe, 0xca]);
    assert_eq!(copy.sys.eeprom(), &[0x53; 128]);
    assert_eq!(copy.sys.tick(), 34537);
    assert_eq!(
        Board::validate(&copy.sys.scalars(), copy.sys.config()),
        Ok(())
    );
}

#[test]
fn missing_wrong_size_or_mismatched_program_is_rejected() {
    let mut rom = regions();
    rom.geometry[0] = vec![0; 0x1fff].into_boxed_slice();
    assert_eq!(
        Board::new(rom, [0; 3], TIMING).err().unwrap().name,
        "315_5571"
    );
    let b = board(regions());
    let cut = b.scalars();
    let mut changed = regions();
    changed.geometry[1][10] ^= 1;
    let other = board(changed);
    assert_eq!(
        Board::validate(&cut, other.config()),
        Err(StateError::Identity)
    );
    assert_eq!(
        Board::validate_cut(&cut, b.config(), Time::arcade(1)),
        Err(StateError::InvalidScalar)
    );
    let mut empty = regions();
    empty.copro_data = None;
    empty.comm = None;
    empty.eeprom_seed = None;
    let other = board(empty);
    assert_eq!(
        Board::validate(&cut, other.config()),
        Err(StateError::Identity)
    );
    assert_eq!(other.eeprom(), &[0xff; 128]);
}

fn accessory(b: &mut Board, master: u8, addr: u32, size: top_bus::Size, data: Option<u16>) -> u32 {
    let req = top_bus::CycleReq {
        master,
        seq: 0,
        kind: if data.is_some() {
            CycleKind::Write
        } else {
            CycleKind::Read
        },
        addr,
        size,
        data: u32::from(data.unwrap_or_default()),
        request: Time::arcade(b.tick()),
        fc: 0,
        refresh: None,
        extra_clocks: 0,
    };
    if master == 0 {
        b.bus.sound.access(&b.bus.rom, &req)
    } else {
        b.bus.io.access(&b.bus.rom, [0; 3], b.tick, &req)
    }
}

#[test]
fn eeprom_programming_survives_reset_and_does_not_replace_battery() {
    let mut b = board(regions());
    let drive = |b: &mut Board, value| {
        accessory(b, 1, 0x8000, top_bus::Size::Byte, Some(value));
    };
    let shift = |b: &mut Board, bits: u32, count: u32| {
        for i in (0..count).rev() {
            let pin = if bits & (1_u32 << i) == 0 { 0x40 } else { 0x60 };
            drive(b, pin);
            drive(b, pin | 0x80);
        }
    };
    write(&mut b, 0x40_0000, 0x0123);
    shift(&mut b, 0x130, 9);
    drive(&mut b, 0);
    shift(&mut b, 0x141, 9);
    shift(&mut b, 0xabcd, 16);
    drive(&mut b, 0);
    b.advance(399, |_, _| {});
    assert_eq!(&b.eeprom()[2..4], &[0x53, 0x53]);
    b.advance(1, |_, _| {});
    b.reset();
    assert_eq!(&b.eeprom()[2..4], &[0xab, 0xcd]);
    assert_eq!(&b.battery()[..2], &[0x23, 1]);
}

#[test]
fn ym3438_slots_banks_busy_and_timer_flag_on_low_lane() {
    let mut b = board(regions());
    let fm = |b: &mut Board, port: u32, value| {
        accessory(b, 0, 0xd0_0001 + port * 2, top_bus::Size::Byte, value)
    };
    let set = |b: &mut Board, port: u32, reg, data| {
        fm(b, port, Some(reg));
        b.advance(60, |_, _| {});
        fm(b, port + 1, Some(data));
        b.advance(24 * 60, |_, _| {});
    };
    set(&mut b, 2, 0xa6, 0x27);
    assert_eq!(fm(&mut b, 3, None) & 0x80, 0x80);
    // Data arrived in slot c. A second strobe at c+25 does not restart
    // the busy counter (top-opn2, note 2). D7 drops at c+33.
    fm(&mut b, 0, Some(0xa0));
    b.advance(60, |_, _| {});
    fm(&mut b, 1, Some(0x5a));
    b.advance(8 * 60, |_, _| {});
    assert_eq!(fm(&mut b, 3, None) & 0x80, 0x80);
    b.advance(60, |_, _| {});
    assert_eq!(fm(&mut b, 3, None) & 0x80, 0);
    assert_eq!(b.bus.sound.fm.state().channels[0].pitch, 0x275a);
    set(&mut b, 0, 0x24, 0xff);
    set(&mut b, 0, 0x25, 3);
    set(&mut b, 0, 0x27, 5);
    b.advance(96 * 60, |_, _| {});
    assert_eq!(fm(&mut b, 0, None) & 3, 1);
    assert_eq!(
        accessory(&mut b, 0, 0xd0_0000, top_bus::Size::Byte, None),
        0xff
    );
    set(&mut b, 0, 0x27, 0x10);
    assert_eq!(fm(&mut b, 1, None) & 3, 0);
}

#[test]
fn active_sample_bank_change_and_release_are_independent() {
    let mut rom = regions();
    sound_program(&mut rom);
    rom.samples[0][0x30_2000..0x30_2004].fill(0xc0);
    let mut b = board(rom);
    b.advance(4000, |_, _| {});
    serial_start(&mut b, 0x50);
    b.advance(60000, |_, _| {});
    accessory(&mut b, 0, 0xc5_0000, top_bus::Size::Word, Some(3));
    let mut last = [[0; 2]; 2];
    b.advance(8 * 224 * 4, |_, event| {
        if let Event::Pcm(i, level) = event {
            last[i] = level;
        }
    });
    assert!(last[0][0] < 0 && last[1][0] < 0);
    accessory(&mut b, 0, 0xc4_0005, top_bus::Size::Byte, Some(4));
    accessory(&mut b, 0, 0xc4_0001, top_bus::Size::Byte, Some(0));
    b.advance(8 * 224 * 2, |_, event| {
        if let Event::Pcm(i, level) = event {
            last[i] = level;
        }
    });
    assert_eq!(last[0], [0; 2]);
    assert!(last[1][0] < 0);
}

#[test]
fn retained_storage_validates_both_images_before_replacing_either() {
    let mut b = board(regions());
    let battery = vec![0x4d; 0x1_0000];
    assert_eq!(
        b.mount_saves(Some(&battery), Some(&[0; 127])),
        Err(StateError::InvalidScalar)
    );
    assert_eq!(
        b.mount_saves(Some(&battery[1..]), Some(&[0; 128])),
        Err(StateError::InvalidScalar)
    );
    assert!(b.battery().iter().all(|&v| v == 0xff));
    assert_eq!(b.eeprom(), &[0x53; 128]);
    b.mount_saves(Some(&battery), None).unwrap();
    b.advance(1, |_, _| {});
    assert!(b.mount_saves(None, Some(&[0; 128])).is_err());
    b.reset();
    assert_eq!(b.battery(), battery.as_slice());
    assert_eq!(b.eeprom(), &[0x53; 128]);
}
