// SPDX-License-Identifier: MPL-2.0
//! Programs of our own on both processors. Expected values follow
//! `docs/research/psx-arcade/README.md` §5 and the choices in the module
//! header.

use super::*;
use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_bus::Transaction;
use top_state::{
    Form, MachineIdentity, Scratch, StateError, Stateful, Synced, decode, encode, size_bound,
};
use top_time::Time;

const ROOT: u8 = 9;

fn program_dsp(regions: &mut Regions, code: &[u16]) {
    for (out, word) in regions.device.chunks_exact_mut(2).zip(code) {
        out.copy_from_slice(&word.to_le_bytes());
    }
}

/// The Z80 loops at 0 and the DSP jumps to itself.
fn regions() -> Regions {
    let mut r = Regions {
        program: vec![0xff; PROGRAM_LEN].into_boxed_slice(),
        samples: vec![0; 0x2_0000].into_boxed_slice(),
        device: vec![0; DEVICE_LEN].into_boxed_slice(),
    };
    r.program[..2].copy_from_slice(&[0x18, 0xfe]);
    r
}

/// Interrupts on, then sleep. INT counts at F002. NMI takes the command to
/// F000, counts at F001 and passes the command on to the DSP.
fn player() -> Regions {
    let mut r = regions();
    // IM 1, LD SP,0, EI, then HALT for ever.
    r.program[..9].copy_from_slice(&[0xed, 0x56, 0x31, 0, 0, 0xfb, 0x76, 0x18, 0xfd]);
    // LD HL,F002, INC (HL), EI, RETI.
    r.program[0x38..0x3f].copy_from_slice(&[0x21, 2, 0xf0, 0x34, 0xfb, 0xed, 0x4d]);
    // IN A,(0), LD (F000),A, LD HL,F001, INC (HL), LD (D001),A, LD A,29,
    // LD (D002),A, RETN.
    r.program[0x66..0x7a].copy_from_slice(&[
        0xdb, 0, 0x32, 0, 0xf0, 0x21, 1, 0xf0, 0x34, 0x32, 1, 0xd0, 0x3e, 0x29, 0x32, 2, 0xd0,
        0xed, 0x45, 0,
    ]);
    // Vector 1 stores the delayed input, the address and the value in
    // successive words. PIOC turns on active input and the interrupt.
    program_dsp(
        &mut r,
        &[
            0x0006, 0x61d1, 0x61d1, 0x61d1, 0xc100, 0x30c0, 0x51c0, 0x0820, 0x30c0, 0x0008,
        ],
    );
    r
}

fn sound(r: Regions) -> Sound {
    Sound::new(ROOT, Profile::Synthetic, r).unwrap()
}

fn run(s: &mut Sound, ticks: u64) -> Vec<(u64, Event)> {
    let mut events = Vec::new();
    s.advance(ticks, |at, event| {
        assert!(!matches!(event, Event::DspFault(_)), "{event:?}");
        events.push((at, event));
    });
    events
}

fn cycles(events: &[(u64, Event)], wanted: CycleKind) -> Vec<(u64, u8)> {
    events
        .iter()
        .filter_map(|&(at, event)| match event {
            Event::Bus { kind, data, .. } if kind == wanted => Some((at, data)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_command_raises_one_edge_and_the_input_port_takes_it() {
    let mut s = sound(player());
    run(&mut s, 30_000);
    assert!(!s.waiting());
    let sent = s.tick();
    s.command(0x5a);
    assert!(s.waiting());
    let events = run(&mut s, 30_000);
    assert!(!s.waiting());
    assert_eq!(s.ram.bytes()[..2], [0x5a, 1]);
    let taken = cycles(&events, CycleKind::IoRead);
    assert_eq!(taken.len(), 1);
    assert_eq!(taken[0].1, 0x5a);
    // At most one idle fetch, the acknowledge, two pushes and the input.
    assert!(taken[0].0 > sent && taken[0].0 < sent + 60 * Z80_TICKS);
    // The line went low, so the byte arrives only once.
    assert!(cycles(&run(&mut s, 60_000), CycleKind::IoRead).is_empty());

    // The Z80 passed it to the DSP, which took the address and the value.
    assert!(events.iter().any(|&(_, event)| event == Event::Ready));
    assert_eq!([s.dsp.data(1), s.dsp.data(2)], [0x29, 0x5a]);
    assert_eq!(s.read(0xd007), 0x80);
}

#[test]
fn a_command_inside_an_instruction_waits_for_its_end() {
    // LD IX,0 has 14 clocks and four fetches or reads. The jump has 12.
    let mut r = player();
    r.program[6..12].copy_from_slice(&[0xdd, 0x21, 0, 0, 0x18, 0xfa]);
    let media = || Regions {
        program: r.program.clone(),
        samples: r.samples.clone(),
        device: r.device.clone(),
    };
    let bus = |events: Vec<(u64, Event)>| -> Vec<(u64, CycleKind, u16, u8)> {
        events
            .into_iter()
            .filter_map(|(at, event)| match event {
                Event::Bus {
                    kind,
                    address,
                    data,
                    ..
                } => Some((at, kind, address, data)),
                _ => None,
            })
            .collect()
    };
    let starts = |address| address == 6 || address == 10;
    let mut quiet = sound(media());
    run(&mut quiet, 30_000);
    let without = bus(run(&mut quiet, 100 * Z80_TICKS));

    let mut inside = 0;
    for offset in 0..26 * Z80_TICKS {
        let mut s = sound(media());
        run(&mut s, 30_000);
        let before = bus(run(&mut s, offset));
        s.command(0x5a);
        let after = bus(run(&mut s, 100 * Z80_TICKS - offset));
        let (sent, all) = (before.len(), [before, after].concat());
        // The instruction that had begun makes each of its cycles in time.
        let rest = without[sent..]
            .iter()
            .position(|cycle| starts(cycle.2))
            .unwrap();
        assert_eq!(all[..sent + rest], without[..sent + rest], "{offset}");
        inside += u32::from(rest > 0);
        // The program goes on later from the start of an instruction.
        let pushed: Vec<_> = all
            .iter()
            .filter(|cycle| cycle.1 == CycleKind::Write)
            .take(2)
            .map(|cycle| cycle.3)
            .collect();
        assert_eq!(pushed[0], 0, "{offset}");
        assert!(starts(u16::from(pushed[1])), "{offset}: {pushed:?}");
        let taken = all.iter().filter(|cycle| cycle.1 == CycleKind::IoRead);
        assert_eq!(taken.count(), 1, "{offset}");
    }
    assert!(inside > 0, "no offset was inside an instruction");
}

#[test]
fn a_second_command_before_the_read_replaces_the_first() {
    let mut s = sound(player());
    run(&mut s, 30_000);
    s.command(0x11);
    run(&mut s, Z80_TICKS);
    assert!(s.waiting());
    s.command(0x22);
    let events = run(&mut s, 60_000);
    assert_eq!(
        cycles(&events, CycleKind::IoRead)
            .iter()
            .map(|&(_, data)| data)
            .collect::<Vec<_>>(),
        [0x22]
    );
    assert_eq!(s.ram.bytes()[..2], [0x22, 1]);
    s.command(0x33);
    run(&mut s, 60_000);
    assert_eq!(s.ram.bytes()[..2], [0x33, 2]);
}

#[test]
fn only_port_zero_holds_the_command() {
    let mut s = sound(regions());
    s.command(0x77);
    for port in [1, 0x80, 0xff, 0x5501] {
        assert_eq!(s.input(port), 0xff);
        assert!(s.waiting());
    }
    assert_eq!(s.input(0x1200), 0x77);
    assert!(!s.waiting());
    assert_eq!(s.input(0), 0x77);
}

#[test]
fn the_interrupt_rises_250_times_a_second_and_stays_until_accepted() {
    let mut s = sound(player());
    let events = run(&mut s, 3 * INT_TICKS + 30_000);
    let rises: Vec<u64> = events
        .iter()
        .filter(|(_, event)| *event == Event::Interrupt)
        .map(|&(at, _)| at)
        .collect();
    assert_eq!(rises, [INT_TICKS, 2 * INT_TICKS, 3 * INT_TICKS]);
    assert_eq!(u64::from(SOUND_HZ) / INT_TICKS, 250);
    let accepted = cycles(&events, CycleKind::Iack);
    assert_eq!(accepted.len(), 3);
    for (rise, (at, _)) in rises.iter().zip(&accepted) {
        assert!((rise + 1..rise + 20 * Z80_TICKS).contains(at));
    }
    assert!(!s.regs.interrupt);
    assert_eq!(s.ram.bytes()[2], 3);

    // The loop at 0 runs with interrupts off.
    let mut s = sound(regions());
    let events = run(&mut s, 2 * INT_TICKS + 30_000);
    assert!(cycles(&events, CycleKind::Iack).is_empty());
    assert!(s.regs.interrupt);
}

#[test]
fn program_banks_ram_and_empty_addresses() {
    let mut r = regions();
    for (bank, bytes) in (0_u8..).zip(r.program[0x8000..].chunks_exact_mut(0x4000)) {
        bytes[0] = 0xa0 | bank;
        bytes[0x3fff] = 0x50 | bank;
    }
    r.program[0x7fff] = 0x3c;
    let mut s = sound(r);
    assert_eq!(
        [s.read(0), s.read(0x7fff), s.read(0x8000)],
        [0x18, 0x3c, 0xa0]
    );
    for bank in 0..14 {
        s.write(0xd003, 0x70 | bank);
        assert_eq!([s.read(0x8000), s.read(0xbfff)], [0xa0 | bank, 0x50 | bank]);
    }
    for bank in 14..16 {
        s.write(0xd003, bank);
        assert_eq!([s.read(0x8000), s.read(0xbfff)], [0xff; 2]);
    }
    for address in [0xc000, 0xcfff, 0xd000, 0xd003, 0xd006, 0xd008, 0xefff] {
        assert_eq!(s.read(address), 0xff, "{address:x}");
    }
    for address in [0, 0x8000, 0xc000, 0xe000, 0xf000, 0xffff] {
        s.write(address, 0x42);
    }
    assert_eq!(
        [s.read(0), s.read(0xc000), s.read(0xe000)],
        [0x18, 0xff, 0xff]
    );
    assert_eq!(
        [s.read(0xf000), s.read(0xf001), s.read(0xffff)],
        [0x42, 0, 0x42]
    );
}

#[test]
fn dsp_reads_samples_by_bank_and_the_command_waits_for_it() {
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
    let mut s = sound(r);
    assert_eq!(s.read(0xd007), 0x80);
    s.write(0xd002, 0x54);
    assert_eq!(s.read(0xd007), 0);
    let taken: Vec<_> = run(&mut s, 6000)
        .into_iter()
        .filter(|(_, event)| matches!(event, Event::Sample { .. }))
        .map(|(_, event)| event)
        .collect();
    let sample = |address, value| Event::Sample { address, value };
    assert_eq!(taken, [sample(3, 0x91), sample(0x1_0003, 0x7f)]);
    assert_eq!([s.dsp.data(1), s.dsp.data(3)], [0x9100, 0x7f00]);
    // This program never takes the command.
    assert_eq!(s.read(0xd007), 0);
}

/// The DSP shifts out one word for each channel.
fn stereo() -> Regions {
    let mut r = player();
    let mut code = [0x30c0; 96];
    code[..8].copy_from_slice(&[0x51c0, 0x1000, 0x51d0, 4, 0x5180, 0x02e8, 0x51a0, 0x1234]);
    code[88..93].copy_from_slice(&[0x51e0, 7, 0x51a0, 0xfedc, 92]);
    program_dsp(&mut r, &code);
    r
}

#[test]
fn a_pair_reaches_the_converter_from_the_serial_pins() {
    let mut s = sound(stereo());
    assert_eq!(s.samples(), [0; 2]);
    let pairs: Vec<_> = run(&mut s, 5001)
        .into_iter()
        .filter(|(_, event)| matches!(event, Event::Dac(_)))
        .map(|(_, event)| event)
        .collect();
    assert_eq!(pairs, [Event::Dac([0x1234, -292])]);
    assert_eq!(s.samples(), [0x1234, -292]);
}

fn synced(sound: Sound) -> Synced<Sound> {
    Synced::new(
        sound,
        NonZeroU64::MIN,
        &MachineIdentity {
            fingerprint: [5; 16],
            behaviour_epoch: 1,
            tables: 0,
            continuations: &[],
            host_event_capacity: 0,
        },
    )
    .unwrap()
}

fn snapshot(s: &mut Synced<Sound>) -> Vec<u8> {
    s.set_cut(Time::arcade(s.sys.tick()));
    let mut bytes = vec![0; size_bound(s)];
    encode(
        s,
        Form::Positional,
        &mut bytes,
        &mut Scratch::new(s.sys.scalars()),
    )
    .unwrap();
    bytes
}

#[test]
fn a_restored_section_repeats_every_event_from_any_cut() {
    for (media, start) in [
        (player as fn() -> Regions, 29_999),
        (player, INT_TICKS - 17),
        (player, INT_TICKS + 1),
        (stereo, 333),
    ] {
        let mut live = synced(sound(media()));
        run(&mut live.sys, start);
        live.sys.command(0x6b);
        for cut in 0..40 {
            run(&mut live.sys, cut % 7 + 1);
            let saved = snapshot(&mut live);
            let mut copy = synced(sound(media()));
            let mut scratch = Scratch::new(copy.sys.scalars());
            decode(&mut copy, Form::Positional, &saved, &mut scratch).unwrap();
            assert_eq!(snapshot(&mut copy), saved);
            if cut % 8 != 0 {
                continue;
            }
            let whole = run(&mut live.sys, 2500);
            let end = live.sys.tick();
            let mut parts = Vec::new();
            while copy.sys.tick() < end {
                let step = (1 + copy.sys.tick() % 173).min(end - copy.sys.tick());
                parts.extend(run(&mut copy.sys, step));
            }
            assert_eq!(whole, parts);
            assert_eq!(snapshot(&mut live), snapshot(&mut copy));
        }
    }
}

#[test]
fn reset_restarts_both_processors_and_keeps_memory_and_time() {
    let mut s = sound(player());
    run(&mut s, 30_000);
    s.command(0x5a);
    run(&mut s, 30_007);
    s.write(0xd003, 5);
    s.write(0xd002, 1);
    s.command(0x66);
    s.reset();
    assert_eq!(s.tick(), 60_007);
    assert!(!s.waiting());
    assert_eq!([s.regs.bank, s.read(0xd007)], [0, 0x80]);
    assert_eq!(s.ram.bytes()[..2], [0x5a, 1]);
    for _ in 0..400 {
        run(&mut s, 1);
        Sound::validate(&s.scalars(), s.config()).unwrap();
    }
    // The command from before the reset never arrives.
    assert!(cycles(&run(&mut s, 30_000), CycleKind::IoRead).is_empty());
    s.command(0x12);
    run(&mut s, 30_000);
    assert_eq!(s.ram.bytes()[..2], [0x12, 2]);
}

#[test]
fn a_section_without_roms_is_silent_and_only_keeps_the_time() {
    // The programs of a working section, which must not run.
    let empty = || Sound::new(ROOT, Profile::Empty, player()).unwrap();
    let mut live = synced(empty());
    for ticks in [30_000, 7, INT_TICKS] {
        live.sys.command(0x5a);
        assert!(run(&mut live.sys, ticks).is_empty());
        assert!(!live.sys.waiting());
        assert_eq!(live.sys.samples(), [0, 0]);
    }
    live.sys.reset();
    assert_eq!(live.sys.tick(), INT_TICKS + 30_007);
    assert!(live.sys.ram.bytes().iter().all(|&byte| byte == 0));

    let saved = snapshot(&mut live);
    let mut copy = synced(empty());
    let mut scratch = Scratch::new(copy.sys.scalars());
    decode(&mut copy, Form::Positional, &saved, &mut scratch).unwrap();
    assert_eq!(snapshot(&mut copy), saved);

    let good = live.sys.scalars();
    let changes: [fn(&mut Registers); 3] = [|r| r.latch = 1, |r| r.bank = 1, |r| r.nmi_edges = 1];
    for (i, change) in changes.iter().enumerate() {
        let mut bad = good;
        change(&mut bad.board);
        let result = Sound::validate(&bad, live.sys.config());
        assert_eq!(result, Err(StateError::InvalidScalar), "{i}");
    }
    // The latches of the sound chip cannot move either.
    let mut bad = good;
    bad.qsound.write(Port::High, 1);
    assert_eq!(
        Sound::validate(&bad, live.sys.config()),
        Err(StateError::InvalidScalar)
    );
}

#[test]
fn impossible_states_are_refused() {
    let mut s = sound(player());
    run(&mut s, 1);
    let good = s.scalars();
    Sound::validate(&good, s.config()).unwrap();
    assert!(good.board.cycle.pending_effect().is_some());
    let changes: [fn(&mut Registers); 5] = [
        |r| r.bank = 16,
        |r| r.pending = true,
        |r| r.interrupt = true,
        |r| r.cycle = Transaction::default(),
        |r| r.tick = 30_000,
    ];
    for (i, change) in changes.iter().enumerate() {
        let mut bad = good;
        change(&mut bad.board);
        assert_eq!(
            Sound::validate(&bad, s.config()),
            Err(StateError::InvalidScalar),
            "{i}"
        );
    }
}

/// Spoils one of the memories.
type Change = fn(&mut Regions);

#[test]
fn memories_are_checked_and_belong_to_the_identity() {
    let build = |profile, r| Sound::new(ROOT, profile, r);
    assert_eq!(
        build(Profile::Original, regions()).err(),
        Some(RegionError::DeviceSignature)
    );
    let cases: [(Change, RegionError); 3] = [
        (
            |r| r.program = vec![0; 0x2_0000].into_boxed_slice(),
            RegionError::Program,
        ),
        (|r| r.samples = Box::default(), RegionError::Samples),
        (
            |r| r.device = vec![0; 0x2000].into_boxed_slice(),
            RegionError::DeviceLength,
        ),
    ];
    for (change, error) in cases {
        let mut r = regions();
        change(&mut r);
        assert_eq!(build(Profile::Synthetic, r).err(), Some(error));
    }
    let s = sound(regions());
    let changes: [Change; 3] = [
        |r| r.program[0x3_ffff] = 0,
        |r| r.samples[0] = 1,
        |r| r.device[DEVICE_LEN - 1] = 1,
    ];
    for change in changes {
        let mut r = regions();
        change(&mut r);
        assert_eq!(
            Sound::validate(&s.scalars(), sound(r).config()),
            Err(StateError::Identity)
        );
    }
}

#[test]
fn a_dsp_fault_stops_it_and_the_z80_carries_on() {
    let mut r = player();
    program_dsp(&mut r, &[0xf000]);
    let mut s = sound(r);
    let mut faults = Vec::new();
    s.advance(30_000, |at, event| {
        if let Event::DspFault(fault) = event {
            faults.push((at, fault));
        }
    });
    assert_eq!(faults, [(DSP_TICKS, Fault::Encoding(0xf000))]);
    assert!(s.dsp_stopped());
    Sound::validate(&s.scalars(), s.config()).unwrap();
    s.command(0x44);
    run(&mut s, 30_000);
    assert_eq!(s.ram.bytes()[0], 0x44);
    assert_eq!(s.read(0xd007), 0);
    s.reset();
    assert!(!s.dsp_stopped());
}
