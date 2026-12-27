// SPDX-License-Identifier: MPL-2.0
//! Synthetic fixtures. Bus, input, video and oscillator expectations are
//! single-source (MAME) unless identified as board-model invariants.

use super::*;
use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_bus::Transaction;
use top_state::{
    Form, MachineIdentity, Scratch, StateError, Stateful, Synced, decode, encode, size_bound,
};
use top_time::Time;

fn words(dest: &mut [u8], start: usize, program: &[u16]) {
    for (out, value) in dest[start..].chunks_exact_mut(2).zip(program) {
        out.copy_from_slice(&value.to_be_bytes());
    }
}

fn regions(profile: Profile) -> Regions {
    let [mut program, graphics, mut audio, mut samples] = profile
        .lengths()
        .map(|size| vec![0; size].into_boxed_slice());
    words(&mut program, 0, &[0xff, 0xfffc, 0, 0x100]);
    words(&mut program, 0x100, &[0x60fe, 0x4e71]);
    audio[..2].copy_from_slice(&[0x18, 0xfe]);
    samples[8..14].copy_from_slice(&[0, 1, 0, 0, 1, 1]);
    samples[256..258].copy_from_slice(&[0x72, 0x17]);
    Regions {
        program,
        graphics,
        audio,
        samples,
    }
}

fn board(profile: Profile) -> Board {
    Board::new(profile, regions(profile), [0x12, 0x34, 0x56]).unwrap()
}

#[test]
fn program_vectors_graphics_execution_lanes_and_ipl2() {
    let mut rom = regions(Profile::Sf2ce);
    words(&mut rom.program, 0x68, &[0, 0x180]);
    words(
        &mut rom.program,
        0x100,
        &[
            0x46fc, 0x2000, // unmask interrupts
            0x13fc, 0x12, 0xff, 0, // move.b #12,$ff0000
            0x13fc, 0x34, 0xff, 1, 0x33fc, 0x60fe, 0x90, 0, // spin in graphics RAM
            0x4ef9, 0x90, 0,
        ],
    );
    words(&mut rom.program, 0x180, &[0x33fc, 0x5678, 0xff, 2, 0x4e73]);
    let mut b = Board::new(Profile::Sf2ce, rom, [0; 3]).unwrap();
    let mut fetched = false;
    let mut acknowledged = false;
    b.advance(FRAME_TICKS, |_, event| match event {
        Event::Bus {
            sound: false,
            kind: CycleKind::Fetch,
            address: 0x90_0000,
            ..
        } => fetched = true,
        Event::Bus {
            sound: false,
            kind: CycleKind::Iack,
            data: 26,
            ..
        } => acknowledged = true,
        _ => {}
    });
    assert!(fetched && acknowledged);
    assert!(!b.regs.irq);
    assert_eq!(b.read_word(0xff_0000), 0x1234);
    assert_eq!(b.read_word(0xff_0002), 0x5678);
    assert_eq!(b.regs.clocks[0], 262 * 768);
}

#[test]
fn raster_wrap_and_fractional_clocks() {
    let mut b = board(Profile::Ffight);
    b.advance(240 * LINE_TICKS - 1, |_, _| {});
    assert!(!b.regs.irq);
    let mut blanks = Vec::new();
    b.advance(1, |at, event| {
        if event == Event::VBlank {
            blanks.push(at);
        }
    });
    assert!(b.regs.irq);
    assert_eq!(blanks, [245_760]);
    b.advance(22 * LINE_TICKS, |_, _| {});
    assert_eq!(b.tick(), FRAME_TICKS);
    assert_eq!(b.regs.clocks, [640 * 262, 60_021]);
    let mut phase = b.regs.phases[1];
    let mut clocks = b.regs.clocks[1];
    for _ in FRAME_TICKS..15_625 * LINE_TICKS {
        clocks += u64::from(pulse(&mut phase, SOUND_HZ));
    }
    assert_eq!((clocks, phase), (3_579_545, 0));
}

#[test]
fn latches_dont_consume_and_z80_banks_are_contiguous() {
    let mut rom = regions(Profile::Sf2);
    rom.audio[0x8000] = 0xaa;
    rom.audio[0xc000] = 0xbb;
    let driver = [
        0x3a, 0x00, 0x80, 0x32, 0x00, 0xd0, // fixed bank selection at reset
        0x3e, 0x01, 0x32, 0x04, 0xf0, 0x3a, 0x00, 0x80, 0x32, 0x01, 0xd0, 0x3a, 0x08, 0xf0, 0x32,
        0x02, 0xd0, 0x3a, 0x0a, 0xf0, 0x32, 0x03, 0xd0, 0x18, 0xfe,
    ];
    rom.audio[..driver.len()].copy_from_slice(&driver);
    let mut b = Board::new(Profile::Sf2, rom, [0; 3]).unwrap();
    b.write_main(0x80_0180, true, 0x1234);
    for _ in 0..2 {
        assert_eq!(b.sound.read(&b.regions, 0xf008), 0x34);
    }
    b.write_main(0x80_0183, false, 0x56);
    assert_eq!(b.sound.read(&b.regions, 0xf008), 0x56);
    b.write_main(0x80_0186, false, 0x78);
    b.write_main(0x80_0188, true, 0x9abc);
    b.write_main(0x80_0188, false, 0xde);
    b.advance(2000, |_, _| {});
    assert_eq!(&b.sound.ram.bytes()[..4], &[0xaa, 0xbb, 0x78, 0xbc]);
}

#[test]
fn timer_interrupt_is_acknowledged_and_cleared_by_z80() {
    let mut rom = regions(Profile::Ffight);
    let program = [
        0x31, 0xff, 0xd7, 0xed, 0x56, // stack, interrupt mode 1
        0x3e, 0x10, 0x32, 0x00, 0xf0, 0x3e, 0xff, 0x32, 0x01, 0xf0, 0x3e, 0x11, 0x32, 0x00, 0xf0,
        0x3e, 3, 0x32, 0x01, 0xf0, 0x3e, 0x14, 0x32, 0x00, 0xf0, 0x3e, 5, 0x32, 0x01, 0xf0, 0xfb,
        0x00, 0x18, 0xfe,
    ];
    rom.audio[..program.len()].copy_from_slice(&program);
    let handler = [
        0x3a, 1, 0xf0, 0x32, 0, 0xd0, 0x3e, 0x10, 0x32, 1, 0xf0, 0xed, 0x4d,
    ];
    rom.audio[0x38..0x38 + handler.len()].copy_from_slice(&handler);
    let mut b = Board::new(Profile::Ffight, rom, [0; 3]).unwrap();
    let mut count = 0;
    b.advance(5000, |_, e| {
        if matches!(
            e,
            Event::Bus {
                sound: true,
                kind: CycleKind::Iack,
                ..
            }
        ) {
            count += 1;
        }
    });
    assert_eq!(count, 1);
    assert_eq!(b.sound.ram.bytes()[0] & 1, 1);
    assert!(!b.sound.fm.irq_asserted());
}

#[test]
fn four_voices_stop_masks_inclusive_end_and_pin_seven() {
    let mut b = board(Profile::Ffight);
    for i in 0..4 {
        b.sound.write(&b.regions, 0xf002, 0x81);
        b.sound.write(&b.regions, 0xf002, 0x10 << i);
    }
    assert_eq!(b.sound.read(&b.regions, 0xf002), 0xff);
    b.sound.write(&b.regions, 0xf002, 0x28);
    assert_eq!(b.sound.oki.status(), 0xfa);
    let mut adpcm = Vec::new();
    b.advance(132 * 16, |at, e| {
        if let Event::Adpcm(sample) = e {
            adpcm.push((at, sample));
        }
    });
    assert_eq!(adpcm[0].0, 2112);
    assert_ne!(adpcm[0].1, 0);
    b.sound.write(&b.regions, 0xf006, 0);
    b.sound.write(&b.regions, 0xf004, 1);
    b.advance(3 * 165 * 16 - 1, |_, _| {});
    assert_eq!(b.sound.oki.status(), 0xfa);
    b.advance(1, |_, _| {});
    assert_eq!(b.sound.oki.status(), 0xf0);
}

#[test]
fn mono_routes_match_peak_and_rms_at_equal_input_levels() {
    fn peak_and_rms(samples: [i16; 4]) -> (u16, i64) {
        let peak = samples.into_iter().map(i16::unsigned_abs).max().unwrap();
        let energy: i64 = samples.into_iter().map(|s| i64::from(s).pow(2)).sum();
        (peak, (energy / 4).isqrt())
    }

    let reset = Sound::new().levels;
    let mix = |fm, adpcm| audio::Latches { fm, adpcm, ..reset }.mono();
    // The same waveform at both DAC widths, peak 28000 and RMS 20000 in i16.
    let pcm = [-1750, -250, 250, 1750];
    let left = pcm.map(|s| mix([s * 16, 0], 0));
    let right = pcm.map(|s| mix([0, s * 16], 0));
    let oki = pcm.map(|s| mix([0, 0], s));
    let together = pcm.map(|s| mix([s * 16; 2], s));
    assert_eq!(peak_and_rms(left), (9800, 7000));
    assert_eq!(right, left);
    assert_eq!(peak_and_rms(oki), (8400, 6000));
    assert_eq!(together, pcm.map(|s| s * 16));
    assert_eq!(mix([i16::MIN; 2], -2048), i16::MIN);
    assert_eq!(mix([i16::MAX; 2], 2047), 32762);
    assert_eq!(mix([i16::MAX; 2], i16::MAX), i16::MAX);
    assert_eq!(mix([i16::MIN; 2], i16::MIN), i16::MIN);
}

#[test]
fn active_fm_and_adpcm_latches_round_trip_before_next_mono_sample() {
    let mut b = board(Profile::Ffight);
    for (reg, value) in [(0x20, 0xc7), (0x80, 31), (0x08, 8)] {
        b.sound.write(&b.regions, 0xf000, reg);
        b.sound.write(&b.regions, 0xf001, value);
    }
    b.sound.write(&b.regions, 0xf002, 0x81);
    b.sound.write(&b.regions, 0xf002, 0x10);
    b.advance(2300, |_, _| {});
    let levels = b.sound.levels;
    assert_ne!(levels.fm[0], 0);
    assert_eq!(levels.fm[0], levels.fm[1]);
    assert_eq!(levels.adpcm, 30);
    let mut live = synced(b);
    let bytes = snapshot(&mut live);
    let mut copy = synced(board(Profile::Ffight));
    let mut scratch = Scratch::new(copy.sys.scalars());
    decode(&mut copy, Form::Positional, &bytes, &mut scratch).unwrap();
    assert_eq!(copy.sys.sound.levels.fm, levels.fm);
    assert_eq!(copy.sys.sound.levels.adpcm, 30);
    let replay = |b: &mut Board| {
        let mut samples = Vec::new();
        b.advance(9000, |_, e| {
            if let Event::Mono(sample) = e {
                samples.push(sample);
            }
        });
        samples
    };
    let expected = replay(&mut live.sys);
    assert_eq!(expected[0], levels.mono());
    assert_eq!(replay(&mut copy.sys), expected);
    assert_eq!(snapshot(&mut live), snapshot(&mut copy));
}

#[test]
fn cabinet_and_home_wiring_for_each_switch() {
    for profile in [Profile::Sf2, Profile::Sfzch] {
        let home = profile == Profile::Sfzch;
        let mut b = board(profile);
        assert_eq!(b.read_word(0x80_0000), 0xffff);
        assert_eq!(b.read_word(0x80_0018), 0xffff);
        for p in 0..2 {
            for bit in 0..12 {
                let mut input = Inputs::IDLE;
                let mut players = 0;
                let mut system = 0;
                let mut kicks = 0;
                match bit {
                    0..=3 => {
                        input.pads[p].directions = 1 << bit;
                        players = 1 << (8 * p + bit);
                    }
                    4..=9 => {
                        input.pads[p].actions = 1 << (bit - 4);
                        if bit <= 6 || (home && bit == 7) {
                            players = 1 << (8 * p + bit);
                        } else if home {
                            system = 1 << (8 + p + if bit == 8 { 0 } else { 6 });
                        } else {
                            kicks = 1 << (4 * p + bit - 7);
                        }
                    }
                    10 => {
                        input.pads[p].start = true;
                        system = 1 << (12 + p);
                    }
                    _ => {
                        input.pads[p].select = true;
                        if home {
                            system = 1 << (10 + p);
                        }
                    }
                }
                b.set_inputs(input);
                assert_eq!(!b.read_word(0x80_0006), players);
                assert_eq!(!b.read_word(0x80_0018), system);
                assert_eq!(!b.read_word(0x80_0176), kicks);
                if home {
                    assert_eq!(b.outputs(), Outputs::IDLE);
                }
            }
        }
        let mut panel = Inputs::IDLE;
        panel.coins = [true; 2];
        panel.test = true;
        panel.service = true;
        b.set_inputs(panel);
        assert_eq!(!b.read_word(0x80_0018), if home { 0 } else { 0x4700 });
        for (addr, dip) in [
            (0x80_001a, 0x12ff),
            (0x80_001c, 0x34ff),
            (0x80_001e, 0x56ff),
        ] {
            assert_eq!(b.read_word(addr), if home { 0xffff } else { dip });
        }
        for data in [3, 3, 2, 3] {
            b.write_main(0x80_0030, false, data);
        }
        assert_eq!(b.outputs().counters, if home { [0, 0] } else { [2, 1] });
        assert_eq!(b.outputs().locked, [!home; 2]);
        b.write_main(0x80_0036, true, 0x0c00);
        assert_eq!(b.outputs().locked, [false; 2]);
    }
}

#[test]
fn relocated_block_product_and_identification() {
    for profile in [Profile::Sf2ee, Profile::Sf2ue] {
        let mut b = board(profile);
        let mut input = Inputs::IDLE;
        input.pads[1].actions = 32;
        b.set_inputs(input);
        assert_eq!(b.read_word(0x80_0176), 0xffff);
        assert_eq!(b.read_word(0x80_01fc), 0xffbf);
        assert_eq!(b.read_word(0x80_01d0), 0x408);
        b.write_main(0x80_01fc, true, 0x1234);
        b.write_main(0x80_01fd, false, 0x56);
        assert_eq!(b.video.control.b[30], 0);
        assert_eq!(b.read_word(0x80_01fc), 0xffbf);
        b.write_main(0x80_015c, true, 0x1234);
        assert_eq!(b.video.control.b[14], 0);
    }
    let mut b = board(Profile::Sf2ce);
    b.write_main(0x80_0140, true, 0xffff);
    b.write_main(0x80_0142, true, 2);
    assert_eq!(b.read_word(0x80_0144), 0xfffe);
    assert_eq!(b.read_word(0x80_0146), 1);
}

fn synced(b: Board) -> Synced<Board> {
    Synced::new(
        b,
        NonZeroU64::MIN,
        &MachineIdentity {
            fingerprint: [1; 16],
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
fn mid_line_pending_phrase_and_vblank_replay() {
    let mut live = synced(board(Profile::Ffight));
    live.sys.advance(239 * LINE_TICKS + 367, |_, _| {});
    live.sys.sound.write(&live.sys.regions, 0xf002, 0x81);
    live.sys.write_main(0x90_0000, true, 0x44);
    let bytes = snapshot(&mut live);
    let mut copy = synced(board(Profile::Ffight));
    let mut scratch = Scratch::new(copy.sys.scalars());
    decode(&mut copy, Form::Positional, &bytes, &mut scratch).unwrap();
    let replay = |b: &mut Board| {
        let mut events = Vec::new();
        b.sound.write(&b.regions, 0xf002, 0x10);
        b.advance(FRAME_TICKS, |at, e| events.push((at, e)));
        events
    };
    let expected = replay(&mut live.sys);
    assert!(
        expected
            .iter()
            .any(|(_, e)| matches!(e,Event::Adpcm(v) if *v != 0))
    );
    assert_eq!(expected, replay(&mut copy.sys));
    assert_eq!(live.sys.frame_rgb(), copy.sys.frame_rgb());
    assert_eq!(snapshot(&mut live), snapshot(&mut copy));
    let mut other = synced(board(Profile::Sfzch));
    assert!(decode(&mut other, Form::Positional, &bytes, &mut scratch).is_err());
    let mut changed = regions(Profile::Ffight);
    changed.samples[0] = 1;
    let changed = Board::new(Profile::Ffight, changed, [0x12, 0x34, 0x56]).unwrap();
    assert_eq!(
        Board::validate(&live.sys.scalars(), changed.config()),
        Err(StateError::Identity)
    );
}

#[test]
fn reset_at_nonzero_phase_keeps_wiring_ram_and_clock_grid() {
    let mut b = board(Profile::Sf2);
    b.advance(317, |_, _| {});
    let mut input = Inputs::IDLE;
    input.pads[1].start = true;
    b.set_inputs(input);
    b.write_main(0x80_0030, false, 13);
    b.write_main(0xff_2344, true, 0xface);
    b.write_main(0x80_0181, false, 0x61);
    let clocks = b.regs.clocks;
    let phases = b.regs.phases;
    b.reset();
    assert_eq!(
        (b.tick(), b.regs.clocks, b.regs.phases),
        (317, clocks, phases)
    );
    assert_eq!(b.read_word(0xff_2344), 0xface);
    assert_eq!(b.read_word(0x80_0018), 0xdfff);
    assert_eq!(b.outputs().counters, [1, 0]);
    assert_eq!(b.sound.read(&b.regions, 0xf008), 0);
    for _ in 0..512 {
        b.advance(1, |_, _| {});
        Board::validate(&b.scalars(), b.config()).unwrap();
    }
}

#[test]
fn changer_action_five_never_inserts_a_coin() {
    let mut b = board(Profile::Sfzch);
    for player in 0..2 {
        let mut input = Inputs::IDLE;
        input.pads[player].actions = 1 << 4;
        b.set_inputs(input);
        assert_eq!(!b.read_word(0x80_0018), 1 << (8 + player));
        assert_eq!(b.regs.inputs.coins, [false; 2]);
        b.write_main(0x80_0030, false, 3);
        assert_eq!(b.outputs(), Outputs::IDLE);
        assert_eq!(b.read_word(0x80_0176), 0xffff);
    }
}

#[test]
fn first_active_dot_and_mid_line_palette_transfer() {
    let mut b = board(Profile::Ffight);
    b.write_main(0x80_016a, true, 1 << 5);
    b.write_main(0x90_03fe, true, 0xff00);
    b.write_main(0x80_010a, true, 0x9000);
    assert_eq!(b.palette_word(0xbff), 0xff00);
    b.advance(16 * LINE_TICKS + 127, |_, _| {});
    assert_eq!(&b.frame_rgb()[..3], &[0; 3]);
    b.advance(1, |_, _| {});
    assert_eq!(&b.frame_rgb()[..3], &[255, 0, 0]);
    b.write_main(0x90_03fe, true, 0xf0f0);
    b.advance(2, |_, _| {});
    b.write_main(0x80_010a, true, 0x9000);
    b.advance(2, |_, _| {});
    assert_eq!(&b.frame_rgb()[..9], &[255, 0, 0, 255, 0, 0, 0, 255, 0]);
}

#[test]
fn bad_region_pending_event_or_phase_is_refused() {
    let mut rom = regions(Profile::Ffight);
    rom.samples = vec![0; 128].into_boxed_slice();
    assert!(matches!(
        Board::new(Profile::Ffight, rom, [0; 3]),
        Err(RegionError::Samples)
    ));
    let mut b = board(Profile::Ffight);
    b.advance(6, |_, _| {});
    let mut state = b.scalars();
    state.board.phases[1] += 1;
    assert_eq!(
        Board::validate(&state, b.config()),
        Err(StateError::InvalidScalar)
    );
    state = b.scalars();
    assert!(state.board.cycles[1].pending_effect().is_some());
    state.board.cycles[1] = Transaction::default();
    assert_eq!(
        Board::validate(&state, b.config()),
        Err(StateError::InvalidScalar)
    );
}

#[test]
fn cps1_m_series_panel_lanes_and_rainbow_read_decode() {
    for profile in [Profile::Sf2M, Profile::Sf2M4, Profile::Rainbow] {
        assert_eq!(profile.main_hz(), 12_000_000);
        let mut b = board(profile);
        let mut input = Inputs::IDLE;
        input.coins[0] = true;
        input.pads[1].actions = 32;
        b.set_inputs(input);
        if profile == Profile::Rainbow {
            assert_eq!(b.read_word(0x80_001a), 0x12ff);
            assert_eq!(b.read_word(0x80_0176), 0xffbf);
            for (addr, value) in [(0x20_1200, 2), (0x28_1200, 64), (0x20_1202, 0)] {
                b.write_main(addr, true, 0xffff);
                assert_eq!(b.read_word(addr), value);
            }
        } else {
            assert_eq!(b.read_word(0x80_0018), 0xfefe);
            assert_eq!(b.read_word(0x80_001a), 0x1212);
            assert_eq!(b.read_word(0x80_001c), 0x3434);
            assert_eq!(b.read_word(0x80_001e), 0x5656);
            assert_eq!(b.read_word(0x80_0176), 0xbfff);
        }
    }
}
