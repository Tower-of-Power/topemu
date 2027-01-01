// SPDX-License-Identifier: MPL-2.0
//! Original diagnostic programs. Hardware expectations follow the
//! single-source comparison in docs/research/cps2/README.md §§2–8.

use super::*;
use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;
use top_bus::Transaction;
use top_state::{
    Form, MachineIdentity, Scratch, StateError, Stateful, Synced, decode, encode, size_bound, xxh64,
};
use top_time::Time;

const TIMING: EepromTiming = EepromTiming {
    write: 101,
    erase: 77,
    write_all: 255,
    erase_all: 99,
};

fn words(bytes: &mut [u8], at: usize, code: &[u16]) {
    for (out, word) in bytes[at..].chunks_exact_mut(2).zip(code) {
        out.copy_from_slice(&word.to_be_bytes());
    }
}

fn program_dsp(regions: &mut Regions, code: &[u16]) {
    for (out, word) in regions.device.chunks_exact_mut(2).zip(code) {
        out.copy_from_slice(&word.to_le_bytes());
    }
}

fn regions() -> Regions {
    let mut r = Regions {
        program: vec![0; 0x400].into_boxed_slice(),
        key: Box::default(),
        graphics: vec![0; 0x20_0000].into_boxed_slice(),
        audio: vec![0xff; 0x5_0000].into_boxed_slice(),
        samples: vec![0; 0x2_0000].into_boxed_slice(),
        device: vec![0; DEVICE_LEN].into_boxed_slice(),
    };
    words(&mut r.program, 0, &[0xff, 0xfffc, 0, 0x100]);
    words(&mut r.program, 0x100, &[0x60fe, 0x4e71]);
    r.audio[..2].copy_from_slice(&[0x18, 0xfe]);
    r
}

fn board_with(r: Regions) -> Board {
    Board::new(
        Profile::Synthetic,
        Panel::SixButton,
        r,
        TIMING,
        &[0xff; 128],
    )
    .unwrap()
}

fn board() -> Board {
    board_with(regions())
}

fn advance(b: &mut Board, ticks: u64) {
    b.advance(ticks, |_, event| {
        assert!(!matches!(event, Event::DspFault(_)));
    });
}

fn cabinet() -> Board {
    let mut r = regions();
    words(&mut r.program, 0x68, &[0, 0x180]);
    words(&mut r.program, 0x70, &[0, 0x190]);
    words(
        &mut r.program,
        0x100,
        &[
            0x46fc, 0x2000, // unmask both interrupts
            0x13fc, 0x41, 0x61, 0x8001, // publish sequence
            0x0c39, 0x42, 0x61, 0x8003, 0x66f6, // wait for the reply
            0x33fc, 0x600d, 0xff, 0, // completion signature
            0x33fc, 0x60fe, 0xff, 0x100, 0x4ef9, 0xff, 0x100, // branch in work RAM
        ],
    );
    words(&mut r.program, 0x180, &[0x5279, 0xff, 2, 0x4e73]);
    words(&mut r.program, 0x190, &[0x5279, 0xff, 4, 0x4e73]);
    let driver = [
        0x31, 0xff, 0xff, 0xed, 0x56, // stack, IM1
        0x3a, 0, 0xc0, 0xb7, 0x28, 0xfa, 0x3c, 0x32, 1, 0xc0, // reply
        0x3a, 0, 0x80, 0x32, 2, 0xc0, // bank 0
        0x3e, 0xf1, 0x32, 3, 0xd0, 0x3a, 0, 0x80, 0x32, 3, 0xc0, // bank 1
        0x3e, 0x5a, 0x32, 0, 0xd0, 0x3e, 0xc3, 0x32, 1, 0xd0, // stage
        0x3e, 0x29, 0x32, 2, 0xd0, 0xfb, 0x00, 0x18, 0xfe,
    ];
    r.audio[..driver.len()].copy_from_slice(&driver);
    r.audio[0x1_0000] = 0x11;
    r.audio[0x1_4000] = 0x77;
    let handler = [0x21, 4, 0xc0, 0x34, 0xfb, 0xed, 0x4d];
    r.audio[0x38..0x38 + handler.len()].copy_from_slice(&handler);
    // Vector 1 copies the delayed input, address and data to successive
    // RAM words. PIOC enables active input and the external interrupt.
    program_dsp(
        &mut r,
        &[
            0x0006, 0x61d1, 0x61d1, 0x61d1, 0xc100, 0x30c0, 0x51c0, 0x0820, 0x30c0, 0x0008,
        ],
    );
    // Alternate the first two pens on each row of both Scroll 1 halves.
    r.graphics = vec![0; 0xa0_0000].into_boxed_slice();
    for row in r.graphics[0x80_0000..].chunks_exact_mut(16).take(8) {
        row[0] = 0x55;
        row[4] = 0x55;
    }
    let mut b = board_with(r);
    b.write_main(0x91_0000, true, 0xf123);
    b.write_main(0x91_0002, true, 0xf456);
    b.write_main(0x80_4170, true, 2);
    b.write_main(0x80_010a, true, 0x9100);
    b.write_main(0x80_4166, true, 0x42);
    b.write_main(0x80_4150, true, 16);
    b.write_main(0x80_014e, true, 6);
    b
}

#[test]
fn cabinet_boot_bank_exchange_dsp_service_and_both_irq_handlers() {
    let mut b = cabinet();
    let mut vectors = Vec::new();
    let mut irq = Vec::new();
    let mut ram_fetch = false;
    let mut ready = false;
    let mut audio = Vec::new();
    b.advance(FRAME_TICKS, |at, event| {
        assert!(at < FRAME_TICKS);
        match event {
            Event::Bus {
                kind: CycleKind::Iack,
                sound: false,
                data,
                clocks,
                wait_clocks,
                ..
            } => {
                assert!((9..=18).contains(&clocks));
                assert_eq!(clocks - wait_clocks, 4);
                assert_eq!(at % (10 * MAIN_TICKS), 0);
                vectors.push(data);
            }
            Event::Bus {
                kind: CycleKind::Fetch,
                address: 0xff_0100,
                ..
            } => ram_fetch = true,
            Event::Raster | Event::VBlank => irq.push(at),
            Event::Ready => ready = true,
            Event::Audio(pair) => audio.push(pair),
            Event::DspFault(f) => panic!("{f:?}"),
            _ => {}
        }
    });
    assert!(ram_fetch && ready);
    assert_eq!(b.peek_word(0xff_0000), 0x600d);
    assert_eq!(&b.shared.bytes()[..5], &[0x41, 0x42, 0x11, 0x77, 4]);
    assert_eq!([b.dsp.data(1), b.dsp.data(2)], [0x29, 0x5ac3]);
    assert_eq!(b.sound_read(0xd007), 0x80);
    assert_eq!(irq, [16 * LINE_TICKS + 180, 240 * LINE_TICKS]);
    assert_eq!(vectors, [28, 26]);
    assert_eq!([b.peek_word(0xff_0002), b.peek_word(0xff_0004)], [1, 1]);
    assert_eq!(audio, vec![[0, 0]; 805]);
    let stripes = [17, 34, 51, 68, 85, 102].repeat(WIDTH * HEIGHT / 2);
    assert_eq!(xxh64(0, b.frame_rgb()), xxh64(0, &stripes));
    assert_eq!(13 * LINE_TICKS, 20 * 1248 * DSP_TICKS);
    assert_eq!(b.tick(), 4_024_320);
}

#[test]
fn raster_reload_wrap_delay_and_cpu_space_acknowledge() {
    let mut b = board();
    b.write_main(0x80_0150, true, 0);
    b.write_main(0x80_4152, true, 0);
    b.write_main(0x80_414e, true, 7);
    advance(&mut b, 1);
    assert_eq!(b.peek_word(0x80_014e), 7);
    b.write_main(0x80_014e, true, 0);
    advance(&mut b, 6 * DOT_TICKS - 1);
    assert_eq!(b.video.control.ipl, 0);
    let mut events = Vec::new();
    b.advance(1, |_, e| events.push(e));
    assert_eq!(events.iter().filter(|&&e| e == Event::Raster).count(), 1);
    assert_eq!(b.video.control.ipl, 4);
    b.write_main(0x80_4150, true, 0x8003);
    assert_eq!(b.peek_word(0x80_0150), 3);
    b.write_main(0x80_0151, false, 0);
    assert_eq!(b.peek_word(0x80_4150), 3);
    let remaining = 240 * LINE_TICKS - b.tick();
    advance(&mut b, remaining);
    assert_eq!(b.video.control.ipl, 4);
    advance(&mut b, 1);
    assert_eq!(b.video.control.ipl, 6);
    b.write_main(0xff_fffc, true, 0xcafe);
    assert_eq!(b.peek_word(0xff_fffc), 0xcafe);
    assert_eq!(b.video.control.ipl, 6);
    advance(&mut b, 22 * LINE_TICKS);
    assert_eq!(b.peek_word(0x80_0150), 0);
    assert_eq!(b.video.control.ipl, 6);
}

#[test]
fn coincident_matches_vector_once_and_clear_both_lines() {
    let mut r = regions();
    words(&mut r.program, 0x78, &[0, 0x180]);
    words(&mut r.program, 0x100, &[0x46fc, 0x2000, 0x60fe, 0x4e71]);
    words(&mut r.program, 0x180, &[0x5279, 0xff, 2, 0x4e73]);
    let mut b = board_with(r);
    b.write_main(0x80_4150, true, 240);
    b.write_main(0x80_0152, true, 240);
    let mut vectors = Vec::new();
    b.advance(FRAME_TICKS, |_, e| {
        if let Event::Bus {
            sound: false,
            kind: CycleKind::Iack,
            data,
            ..
        } = e
        {
            vectors.push(data);
        }
    });
    assert_eq!(vectors, [30]);
    assert_eq!(b.video.control.ipl, 0);
    assert_eq!(b.peek_word(0xff_0002), 1);
}

#[test]
fn lanes_aliases_and_independent_obj_latches() {
    let mut b = board();
    b.write_main(0x61_8000, false, 0x11);
    b.write_main(0x61_9ffe, true, 0x1234);
    assert_eq!(b.sound_read(0xc000), 0);
    assert_eq!(b.sound_read(0xcfff), 0x34);
    b.sound_write(0xc000, 0x45);
    assert_eq!(b.peek_word(0x61_8000), 0xff45);
    b.sound_write(0xf000, 0x99);
    assert_eq!(b.peek_word(0x61_8000), 0xff45);
    b.sound_write(0xd003, 0xff);
    assert_eq!(b.sound_read(0xbfff), 0xff);
    assert_eq!(b.sound_read(0xf000), 0x99);
    b.write_main(0x80_0140, true, 0x1200);
    b.write_main(0x80_4141, false, 0x34);
    b.write_main(0x80_4142, true, 0x10);
    assert_eq!(b.peek_word(0x80_0144), 0x2340);
    assert_eq!(b.peek_word(0x80_4146), 1);
    b.write_main(0x70_0000, true, 0xaaaa);
    for mirror in 0_u16..4 {
        b.write_main(
            0x70_8000 + u32::from(mirror) * 0x2000,
            true,
            0xbb00 | mirror,
        );
        assert_eq!(b.peek_word(0x70_e000), 0xbb00 | mirror);
    }
    b.write_main(0x80_40e0, false, 1);
    assert_eq!(b.peek_word(0x70_8000), 0xbb03);
    b.write_main(0x80_40e1, false, 1);
    assert_eq!(b.peek_word(0x70_8000), 0xaaaa);
    assert_eq!(b.peek_word(0x70_0000), 0xffff);
    advance(&mut b, 240 * LINE_TICKS);
    assert_eq!(video::word(b.video.display.bytes(), 0), 0);
    advance(&mut b, 1);
    b.write_main(0x80_40e0, true, 0);
    b.write_main(0x70_8000, false, 0xcc);
    assert_eq!(b.peek_word(0x70_a000), 0xcc03);
    assert_eq!(video::word(b.video.display.bytes(), 0), 0xbb03);
    b.video.capture();
    assert_eq!(video::word(b.video.display.bytes(), 0), 0xaaaa);
}

#[test]
fn cps2_panel_contacts_and_state_identity_at_cold_boot() {
    let mut held = Inputs::IDLE;
    held.pads.fill(Pad {
        directions: 1,
        actions: 63,
        start: true,
        coin: true,
    });
    let mut previous = None;
    for (panel, id, primary, auxiliary, system) in [
        (Panel::Jamma, 1, 0xf1f1, 0, 0x3300),
        (Panel::SixButton, 2, 0x7171, 0x37, 0x7300),
        (Panel::ThreePlayer, 3, 0x7171, 0x71, 0x7700),
        (Panel::FourPlayer, 4, 0xf1f1, 0xf1f1, 0xff00),
        (Panel::TwoButton, 5, 0x3131, 0, 0x3300),
        (Panel::ThreeButton, 6, 0x7171, 0, 0x3300),
        (Panel::OneButton, 7, 0x1111, 0, 0x3300),
        (Panel::OneButtonReversedLock, 8, 0x1111, 0, 0x3300),
        (Panel::FourPlayerTwoButton, 10, 0x3131, 0x3131, 0xff00),
        (Panel::SoloTwoButton, 11, 0x31, 0, 0x1100),
        (Panel::SoloThreeButton, 12, 0x71, 0, 0x3100),
        (Panel::FourButtonHarness, 13, 0x7171, 0x11, 0x3300),
        (Panel::FourSwitch, 14, 0x0f0f, 0, 0x3300),
        (Panel::SixButtonTicket, 15, 0x7171, 0x2037, 0x7300),
    ] {
        let mut b = Board::new(Profile::Synthetic, panel, regions(), TIMING, &[0xff; 128]).unwrap();
        assert_eq!(b.config().wiring(), [1, id]);
        assert_eq!(b.tick(), 0);
        assert_eq!(b.peek_word(0x80_4000), 0xffff);
        if let Some(state) = &previous {
            assert_eq!(
                Board::validate(state, b.config()),
                Err(StateError::Identity)
            );
        }
        b.set_inputs(held);
        assert_eq!(!b.peek_word(0x80_4000), primary);
        assert_eq!(!b.peek_word(0x80_4010), auxiliary);
        assert_eq!(!b.peek_word(0x80_4020) & 0xfffe, system);
        let state = b.scalars();
        Board::validate(&state, b.config()).unwrap();
        previous = Some(state);
    }
}

#[test]
fn four_switches_take_the_contacts_of_the_stick_in_reverse() {
    let mut b = Board::new(
        Profile::Synthetic,
        Panel::FourSwitch,
        regions(),
        TIMING,
        &[0xff; 128],
    )
    .unwrap();
    let mut held = Inputs::IDLE;
    for (action, contact) in [(1, 8), (2, 4), (4, 2), (8, 1)] {
        held.pads[1].actions = action;
        b.set_inputs(held);
        assert_eq!(!b.peek_word(0x80_4000), contact << 8);
    }
}

#[test]
fn paddle_selector_replaces_the_second_meter() {
    let build = |panel| Board::new(Profile::Synthetic, panel, regions(), TIMING, &[0xff; 128]);
    let mut b = build(Panel::OneButtonPaddle).unwrap();
    let mut held = Inputs::IDLE;
    held.pads[0].directions = 2;
    held.pads[0].actions = 1;
    b.set_inputs(held);
    // Two counts at rest, then the switches.
    assert_eq!(b.peek_word(0x80_4000), 0);
    b.write_main(0x80_4041, false, 0xfb);
    assert_eq!(!b.peek_word(0x80_4000), 0x12);
    assert_eq!(b.outputs().counters, [1, 0]);

    let mut plain = build(Panel::OneButton).unwrap();
    plain.write_main(0x80_4041, false, 0xfb);
    assert_eq!(plain.outputs().counters, [1, 1]);
    assert_eq!(plain.outputs().locked(Panel::OneButton), [false; 4]);
    assert_eq!(
        plain.outputs().locked(Panel::OneButtonReversedLock),
        [true; 4]
    );
}

#[test]
fn kick_harness_service_meter_edges_and_sound_reset() {
    let mut b = board();
    let mut inputs = Inputs::IDLE;
    inputs.pads[0].directions = 5;
    inputs.pads[0].actions = 0x39;
    inputs.pads[0].start = true;
    inputs.pads[1].coin = true;
    inputs.pads[1].actions = 0x18;
    inputs.pads[2].coin = true;
    inputs.service = true;
    inputs.test = true;
    b.set_inputs(inputs);
    assert_eq!(!b.peek_word(0x80_4000), 0x15);
    assert_eq!(!b.peek_word(0x80_4010), 0x37);
    assert_eq!(!b.peek_word(0x80_4020), 0x2106);
    inputs.pads[1].actions |= 32;
    b.set_inputs(inputs);
    assert_eq!(!b.peek_word(0x80_4020), 0x6106);
    assert!(!b.regs.inputs.pads[2].coin);
    assert_eq!(b.peek_word(0x80_4030), 0xe021);
    inputs.volume = [false, true];
    for _ in 0..40 {
        b.regs.outputs.adjust(inputs);
    }
    assert_eq!(b.peek_word(0x80_4030), 0xf010);
    assert_eq!(b.outputs().gain([32000, -32000]), [0, 0]);
    advance(&mut b, 61);
    for value in [0x51, 0x51, 0x53, 0x52, 0x53] {
        b.write_main(0x80_4041, false, value);
    }
    assert_eq!(b.outputs().counters, [2, 1]);
    assert_eq!(
        b.outputs().locked(Panel::SixButton),
        [false, true, false, true]
    );
    b.write_main(0x80_4040, false, 0x40);
    assert!(b.outputs().sound_reset());
    advance(&mut b, 500);
    assert!(b.z80.held_in_reset());
    Board::validate(&b.scalars(), b.config()).unwrap();
    b.write_main(0x80_4041, false, 0xf8);
    advance(&mut b, 500);
    assert!(!b.z80.held_in_reset());
    assert_eq!(b.outputs().counters, [2, 1]);
}

fn pins(b: &mut Board, levels: u16) {
    b.write_main(0x80_4040, false, levels);
}

fn serial(b: &mut Board, value: u16, count: u32) {
    for shift in (0..count).rev() {
        let bit = 0x40 | ((value >> shift) & 1) << 4;
        pins(b, bit);
        pins(b, bit | 0x20);
    }
}

fn command(b: &mut Board, header: u16) {
    pins(b, 0);
    serial(b, 0x100 | header, 9);
}

fn program_cell(b: &mut Board) {
    command(b, 0x30); // EWEN
    command(b, 0x43);
    serial(b, 0xd42a, 16);
    pins(b, 0);
    pins(b, 0x40);
}

#[test]
fn microwire_busy_poll_serial_read_write_protection_erase_and_abort() {
    let mut b = board();
    program_cell(&mut b);
    b.write_main(0x80_4041, false, 0xf9);
    advance(&mut b, TIMING.write);
    assert_eq!(b.peek_word(0x80_4020) & 1, 0);
    assert_eq!(&b.nvram()[6..8], &[0xff; 2]);
    advance(&mut b, 1);
    assert_eq!(b.peek_word(0x80_4020) & 1, 1);
    assert_eq!(&b.nvram()[6..8], &[0xd4, 0x2a]);
    command(&mut b, 0x83);
    assert_eq!(b.peek_word(0x80_4020) & 1, 0);
    let mut word = 0;
    for _ in 0..16 {
        serial(&mut b, 0, 1);
        let sample = b.peek_word(0x80_4020);
        assert_eq!(sample, b.peek_word(0x80_4020));
        word = word << 1 | (sample & 1);
    }
    assert_eq!(word, 0xd42a);
    command(&mut b, 0x43);
    serial(&mut b, 0, 15);
    command(&mut b, 0); // deselect aborts the partial write, then EWDS
    command(&mut b, 0xc3);
    assert_eq!(b.eeprom.busy_until(), None);
    assert_eq!(&b.nvram()[6..8], &[0xd4, 0x2a]);
    command(&mut b, 0x30);
    command(&mut b, 0xc3);
    advance(&mut b, TIMING.erase + 1);
    assert_eq!(b.nvram(), &[0xff; 128]);
}

fn stereo_board() -> Board {
    let mut r = regions();
    // Program PIOC for active output and SIOC for 5 MHz MSB-first OLD/OCK.
    // Two writes separated by one load edge, with PSEL changed between them.
    let mut code = [0x30c0; 96];
    code[..8].copy_from_slice(&[0x51c0, 0x1000, 0x51d0, 4, 0x5180, 0x02e8, 0x51a0, 0x1234]);
    code[88..93].copy_from_slice(&[0x51e0, 7, 0x51a0, 0xfedc, 92]);
    program_dsp(&mut r, &code);
    board_with(r)
}

#[test]
fn serial_pair_comes_from_dsp_pins_then_passes_through_cabinet_gain() {
    let mut b = stereo_board();
    b.regs.outputs.volume = 13;
    let mut dac = Vec::new();
    let mut output = Vec::new();
    b.advance(10_001, |at, event| match event {
        Event::Dac(pair) => dac.push(pair),
        Event::Audio(pair) => output.push((at, pair)),
        Event::DspFault(f) => panic!("{f:?}"),
        _ => {}
    });
    assert_eq!(dac, [[0x1234, -292]]);
    assert_eq!(
        output,
        [(0, [0; 2]), (5000, [1553, -97]), (10_000, [1553, -97])]
    );
}

#[test]
fn dsp_external_reads_prime_the_next_bank_and_busy_waits_for_a_strobe() {
    let mut r = regions();
    r.samples[3] = 0x91;
    r.samples[0x1_0003] = 0x7f;
    // PDX0 writes offset 3. Read *PT++ twice, starting with PT=8001.
    program_dsp(
        &mut r,
        &[
            0x51c0, 0x1000, 0x51d0, 3, 0x5080, 0x8001, 0xf8c1, 0x6101, 0xf8c1, 0x6101, 10,
        ],
    );
    let mut b = board_with(r);
    assert_eq!(b.sound_read(0xd007), 0x80);
    b.sound_write(0xd000, 0xab);
    b.sound_write(0xd001, 0xcd);
    b.sound_write(0xd002, 0x54);
    b.sound_write(0xd000, 0x99);
    assert_eq!(b.sound_read(0xd007), 0);
    let mut samples = Vec::new();
    b.advance(12_000, |_, e| {
        if let Event::Sample { address, value } = e {
            samples.push((address, value));
        }
    });
    assert_eq!(samples, [(3, 0x91), (0x1_0003, 0x7f)]);
    assert_eq!([b.dsp.data(1), b.dsp.data(3)], [0x9100, 0x7f00]);
    assert_eq!(b.sound_read(0xd007), 0);
    assert!(b.qsound.interrupt());
    b.reset();
    assert_eq!(b.sound_read(0xd007), 0x80);
    assert!(!b.qsound.interrupt());
    assert_eq!(b.dsp.pc(), 0);
    assert_eq!(b.dsp.data(1), 0x9100);
}

fn synced(board: Board) -> Synced<Board> {
    Synced::new(
        board,
        NonZeroU64::MIN,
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

fn replay(live: &mut Synced<Board>, other: Board, ticks: u64) -> Vec<Event> {
    let saved = snapshot(live);
    let mut copy = synced(other);
    let mut scratch = Scratch::new(copy.sys.scalars());
    decode(&mut copy, Form::Positional, &saved, &mut scratch).unwrap();
    let mut events = Vec::new();
    live.sys.advance(ticks, |at, e| events.push((at, e)));
    let mut split = Vec::new();
    let start = copy.sys.tick();
    while copy.sys.tick() < start + ticks {
        let step = (1 + copy.sys.tick() % 173).min(start + ticks - copy.sys.tick());
        copy.sys.advance(step, |at, e| split.push((at, e)));
    }
    assert_eq!(events, split);
    assert_eq!(snapshot(live), snapshot(&mut copy));
    events.into_iter().map(|(_, e)| e).collect()
}

#[test]
fn restore_mid_serial_word_eeprom_busy_and_host_staging() {
    let mut live = synced(stereo_board());
    advance(&mut live.sys, 8 * 80 + 3);
    program_cell(&mut live.sys);
    live.sys.sound_write(0xd000, 0x79);
    let events = replay(&mut live, stereo_board(), 6000);
    assert!(events.contains(&Event::Dac([0x1234, -292])));
    assert_eq!(&live.sys.nvram()[6..8], &[0xd4, 0x2a]);
    live.sys.sound_write(0xd001, 0x36);
    live.sys.sound_write(0xd002, 0x44);
    assert_eq!(live.sys.qsound.parallel_read(), 0x44);
    assert_eq!(live.sys.qsound.parallel_read(), 0x7936);
}

#[test]
fn restore_at_visible_dot_and_across_capture_matches_every_event() {
    let mut live = synced(cabinet());
    let first = 16 * LINE_TICKS + 64 * DOT_TICKS;
    advance(&mut live.sys, first);
    assert_eq!(&live.sys.frame_rgb()[..3], &[0; 3]);
    advance(&mut live.sys, 1);
    assert_eq!(&live.sys.frame_rgb()[..6], &[17, 34, 51, 0, 0, 0]);
    live.sys.write_main(0x70_0000, true, 0x2040);
    live.sys.write_main(0x70_0002, true, 0x0010);
    live.sys.write_main(0x70_000a, true, 0x8000);
    advance(&mut live.sys, 223 * LINE_TICKS + 3 * DOT_TICKS + 1);
    let events = replay(&mut live, cabinet(), LINE_TICKS);
    assert!(events.contains(&Event::VBlank));
    assert_eq!(video::word(live.sys.video.display.bytes(), 0), 0x2040);
    replay(&mut live, cabinet(), 2048);
}

#[test]
fn reset_and_state_validation_at_arbitrary_cpu_edges() {
    let mut b = board();
    advance(&mut b, 311);
    b.write_main(0xff_2344, true, 0xbeef);
    b.write_main(0x80_4041, false, 1);
    b.reset();
    assert_eq!(b.tick(), 311);
    assert_eq!(b.peek_word(0xff_2344), 0xbeef);
    assert_eq!(b.outputs().counters, [1, 0]);
    for _ in 0..700 {
        advance(&mut b, 1);
        Board::validate_cut(&b.scalars(), b.config(), Time::arcade(b.tick())).unwrap();
    }
    let mut bad = b.scalars();
    bad.board.bank = 16;
    assert_eq!(
        Board::validate(&bad, b.config()),
        Err(StateError::InvalidScalar)
    );
    let mut b = board();
    advance(&mut b, 1);
    let mut bad = b.scalars();
    assert!(bad.board.cycles[1].pending_effect().is_some());
    bad.board.cycles[1] = Transaction::default();
    assert_eq!(
        Board::validate(&bad, b.config()),
        Err(StateError::InvalidScalar)
    );
}

#[test]
fn profiles_device_length_and_whole_member_identity_are_distinct() {
    let build = |profile, r| Board::new(profile, Panel::Jamma, r, TIMING, &[0; 128]);
    for profile in [Profile::Unprotected, Profile::Protected, Profile::Phoenix] {
        let mut missing = regions();
        missing.device = Box::default();
        assert_eq!(
            build(profile, missing).err(),
            Some(RegionError::DeviceLength)
        );
        assert_eq!(
            build(profile, regions()).err(),
            Some(RegionError::DeviceSignature)
        );
    }
    let mut r = regions();
    r.device = vec![0; 0x2000].into_boxed_slice();
    assert_eq!(
        build(Profile::Synthetic, r).err(),
        Some(RegionError::DeviceLength)
    );
    let b = build(Profile::Synthetic, regions()).unwrap();
    let mut r = regions();
    r.device[DEVICE_LEN - 1] = 1;
    let changed = build(Profile::Synthetic, r).unwrap();
    assert_eq!(b.media.dsp, changed.media.dsp);
    assert_eq!(
        Board::validate(&b.scalars(), changed.config()),
        Err(StateError::Identity)
    );
    let retained = Board::new(
        Profile::Synthetic,
        Panel::Jamma,
        regions(),
        TIMING,
        &[1; 128],
    )
    .unwrap();
    Board::validate(&b.scalars(), retained.config()).unwrap();
    assert_eq!(
        Board::validate(&b.scalars(), board().config()),
        Err(StateError::Identity)
    );
}

// A made-up configuration (key 0123456789abcdef, one encrypted block) and a
// project-authored program that an independent script enciphered with it.
const CONFIGURATION: [u8; KEY_LEN] = [
    0xff, 0x00, 0x02, 0x40, 0x00, 0x0b, 0x33, 0x31, 0x11, 0x12, 0x22, 0x23, 0x9a, 0x8b, 0x12, 0x03,
    0xde, 0xcf, 0x56, 0x47,
];

fn protected_fixture() -> Board {
    let mut r = regions();
    r.program = vec![0; 0x8000].into_boxed_slice();
    // Reset vectors 00fff000 and 00000100.
    words(&mut r.program, 0, &[0xaa1a, 0x1e28, 0xcffd, 0xe623]);
    // The TRAP #0 vector is a data read and stays plain.
    words(&mut r.program, 0x80, &[0, 0x180]);
    words(
        &mut r.program,
        0x100,
        &[
            0x9083, 0xe047, 0x32fc, // move.w ($200).l,d0
            0xead9, 0xd7b2, 0xcdf3, // move.w d0,($ff0000).l
            0xbd15, 0x8fb9, // move.w ($200,pc),d0
            0xd92d, 0x628d, 0xd267, // move.w d0,($ff0002).l
            0x1426, // trap #0
            0x986c, 0x7ff7, // bra.s to itself
        ],
    );
    // move.w #$600d,($ff0004).l and rte.
    words(
        &mut r.program,
        0x180,
        &[0xa04b, 0xeca6, 0xb331, 0x4c5c, 0xa0b6, 0xc59a],
    );
    words(&mut r.program, 0x200, &[0x2b7a]);
    words(&mut r.program, 0x4000, &[0x4e71]);
    let (mut media, mut hashes) = r.prepare(Profile::Synthetic).unwrap();
    media.plain = media::open(&media.program, &CONFIGURATION, &mut hashes[0]).unwrap();
    Board::power_on(
        Profile::Protected,
        Panel::SixButton,
        (media, hashes),
        TIMING,
        &[0xff; 128],
    )
}

#[test]
fn protected_program_space_is_deciphered_and_data_space_is_not() {
    let mut live = synced(protected_fixture());
    advance(&mut live.sys, 1);
    replay(&mut live, protected_fixture(), 2 * LINE_TICKS);
    let b = &live.sys;
    assert_eq!(b.peek_word(0xff_0000), 0x2b7a);
    assert_eq!(b.peek_word(0xff_0002), 0xcafe);
    assert_eq!(b.peek_word(0xff_0004), 0x600d);
    assert_eq!(
        [b.peek_word(0x100), b.peek_program(0x100)],
        [0x9083, 0x3039]
    );
    // The next block and everything outside the sockets is plain.
    assert_eq!(b.peek_program(0x4000), 0x4e71);
    assert_eq!(b.peek_program(0xff_0000), 0x2b7a);
}

#[test]
fn byte_reads_select_the_space_and_then_the_lane() {
    let mut r = regions();
    words(
        &mut r.program,
        0x100,
        &[
            0x103a, 0xfe, 0x13c0, 0xff, 0, // move.b ($200,pc),($ff0000).l by d0
            0x103a, 0xf5, 0x13c0, 0xff, 1, // move.b ($201,pc),($ff0001).l by d0
            0x1039, 0, 0x200, 0x13c0, 0xff, 2, // the same two bytes as data
            0x1039, 0, 0x201, 0x13c0, 0xff, 3, // (upper, then lower)
            0x60fe, 0x4e71,
        ],
    );
    words(&mut r.program, 0x200, &[0x1122]);
    let (mut media, hashes) = r.prepare(Profile::Synthetic).unwrap();
    media.plain = media.program.clone();
    words(&mut media.plain, 0x200, &[0xcafe]);
    let mut b = Board::power_on(
        Profile::Protected,
        Panel::SixButton,
        (media, hashes),
        TIMING,
        &[0xff; 128],
    );
    advance(&mut b, 2 * LINE_TICKS);
    assert_eq!(
        [b.peek_word(0xff_0000), b.peek_word(0xff_0002)],
        [0xcafe, 0x1122]
    );
}

#[test]
fn configuration_takes_part_in_identity_and_cannot_be_missing_or_erased() {
    let program = [0; 0x100];
    let mut first = 1;
    let mut second = 1;
    let mut other = CONFIGURATION;
    other[5] ^= 1;
    media::open(&program, &CONFIGURATION, &mut first).unwrap();
    media::open(&program, &other, &mut second).unwrap();
    assert_ne!(first, second);
    for bad in [&[][..], &CONFIGURATION[..19], &[0xff; KEY_LEN]] {
        assert_eq!(
            media::open(&program, bad, &mut first),
            Err(RegionError::Key)
        );
    }
}

// Exercise the address decoder with project-authored programs downstream
// of the device check. Board::new must reject this DSP on a real cabinet.
fn phoenix_fixture(profile: Profile) -> Board {
    let mut r = regions();
    words(&mut r.program, 0, &[0xff, 0xf000, 0, 0x100]);
    words(&mut r.program, 0x70, &[0, 0x180]);
    words(
        &mut r.program,
        0x100,
        &[
            0x3039, 0, 0x100, // read this opcode as data
            0x33c0, 0xff, 0xfff4, // write D0 to the upper OBJ decode
            0x33f9, 0x40, 4, 0xff, 0, // copy its lower decode to work RAM
            0x46fc, 0x2000, 0x60fe, 0x4e71,
        ],
    );
    words(&mut r.program, 0x180, &[0x5279, 0xff, 2, 0x4e73]);
    Board::power_on(
        profile,
        Panel::SixButton,
        r.prepare(Profile::Synthetic).unwrap(),
        TIMING,
        &[0xff; 128],
    )
}

#[test]
fn phoenix_plain_fetch_data_and_autovector_replay_from_reset() {
    let start = || phoenix_fixture(Profile::Phoenix);
    let mut live = synced(start());
    assert_eq!(live.sys.config().wiring(), [4, 2]);
    live.sys.write_main(0x80_4150, true, 1);
    live.sys.write_main(0x40_0008, true, 0x1234);
    advance(&mut live.sys, 1);
    let events = replay(&mut live, start(), 2 * LINE_TICKS);
    let mut reads = Vec::new();
    let mut vectors = Vec::new();
    for event in events {
        match event {
            Event::Bus {
                sound: false,
                address: 0x100,
                kind,
                data,
                ..
            } => reads.push((kind, data)),
            Event::Bus {
                sound: false,
                kind: CycleKind::Iack,
                data,
                ..
            } => vectors.push(data),
            Event::DspFault(f) => panic!("{f:?}"),
            _ => {}
        }
    }
    assert_eq!(
        reads,
        [(CycleKind::Fetch, 0x3039), (CycleKind::Read, 0x3039)]
    );
    assert_eq!(live.sys.peek_word(0x100), 0x3039);
    assert_eq!(live.sys.peek_word(0xff_0000), 0x3039);
    assert_eq!(vectors, [28]);
    assert_eq!(live.sys.peek_word(0xff_0002), 1);
    assert_eq!(live.sys.peek_word(0xff_fff8), 0x1234);
    replay(&mut live, start(), 500);
    let other = phoenix_fixture(Profile::Synthetic);
    assert_eq!(
        Board::validate(&live.sys.scalars(), other.config()),
        Err(StateError::Identity)
    );
}

#[test]
fn phoenix_output_alias_preserves_lanes_and_adjacent_work_ram() {
    let mut b = phoenix_fixture(Profile::Phoenix);
    for i in (0..12).step_by(2) {
        b.write_main(0x40_0000 + i, true, 0x1234);
        assert_eq!(b.peek_word(0xff_fff0 + i), 0x1234);
        b.write_main(0xff_fff1 + i, false, 0x56);
        assert_eq!(b.peek_word(0x40_0000 + i), 0x1256);
        b.write_main(0xff_fff0 + i, false, 0x78);
        assert_eq!(b.peek_word(0x40_0000 + i), 0x7856);
    }
    assert_eq!(&b.work.bytes()[0xfff0..0xfffc], &[0; 12]);
    for addr in [0xff_ffee, 0xff_fffc, 0xff_fffe] {
        b.write_main(addr, true, 0x5678);
        assert_eq!(b.peek_word(addr), 0x5678);
    }
    b.reset();
    assert_eq!(b.peek_word(0xff_fff4), 0);
    assert_eq!(b.peek_word(0xff_fffc), 0x5678);
    let mut ordinary = board();
    ordinary.write_main(0xff_fff4, true, 0x1234);
    assert_eq!(ordinary.peek_word(0x40_0004), 0);
    assert_eq!(ordinary.peek_word(0xff_fff4), 0x1234);
}

#[test]
fn unsupported_dsp_instruction_stops_execution_without_servicing_the_host() {
    let mut r = regions();
    program_dsp(&mut r, &[0xf000]);
    let mut b = board_with(r);
    b.sound_write(0xd002, 0x27);
    let mut faults = Vec::new();
    b.advance(12_000, |at, event| {
        if let Event::DspFault(f) = event {
            faults.push((at, f));
        }
    });
    assert_eq!(faults, [(DSP_TICKS, Fault::Encoding(0xf000))]);
    assert!(b.dsp_stopped());
    assert_eq!(b.sound_read(0xd007), 0);
    assert_eq!(b.qsound.samples(), [0; 2]);
    b.reset();
    assert!(!b.dsp_stopped());
}
