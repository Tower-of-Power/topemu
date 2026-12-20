// SPDX-License-Identifier: MPL-2.0

use core::num::NonZeroU64;

use sha2::{Digest, Sha256};
use top_bus::av::{FrameSink, PixelCode, Span};
use top_core::{
    Play, RunOutcome, System,
    gb::{
        BootSource, Gb,
        sgb::{SgbClock, SgbCoreDevice, SgbSignal, SgbSink, SgbStamp},
    },
};
use top_gb_ppu::{GB_PIXEL_BLANK, dmg_shade_pixel};
use top_state::{Form, MemClass, Scratch, Slot, StateError, Stateful, Synced};
use top_time::Time;

const SEED: u64 = 7;

fn instance(id: u64) -> NonZeroU64 {
    NonZeroU64::new(id).unwrap()
}

fn stub() -> Box<[u8]> {
    let mut bytes = vec![0; 0x100];
    bytes[..3].copy_from_slice(&[0xc3, 0xfc, 0]); // JP $00FC
    bytes[0xfc..].copy_from_slice(&[0x3e, 1, 0xe0, 0x50]); // LD A,1; disable overlay
    bytes.into_boxed_slice()
}

fn cartridge(program: &[u8]) -> Box<[u8]> {
    let mut bytes = vec![0; 0x8000];
    bytes[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150
    bytes[0x150..][..program.len()].copy_from_slice(program);
    bytes.into_boxed_slice()
}

fn ldh(program: &mut Vec<u8>, port: u8, data: u8) {
    program.extend([0x3e, data, 0xe0, port]); // LD A,data; LDH (port),A
}

fn av_program() -> Vec<u8> {
    let mut program = vec![0x21, 0, 0x80]; // LD HL,$8000
    for _ in 0..8 {
        program.extend([0x3e, 0xaa, 0x22, 0x3e, 0xcc, 0x22]); // write alternating tile planes
    }
    for (port, data) in [
        (0x47, 0xe4), // identity shade palette
        (0x26, 0x80), // APU power
        (0x24, 0x77), // stereo master volume
        (0x25, 0x11), // route pulse 1 to both sides
        (0x11, 0x80),
        (0x12, 0xf0),
        (0x13, 0),
        (0x14, 0x80), // trigger pulse 1
        (0x40, 0x91), // enable LCD and BG
    ] {
        ldh(&mut program, port, data);
    }
    program
}

fn device(clock: SgbClock, program: &[u8]) -> SgbCoreDevice {
    SgbCoreDevice::new(
        clock,
        SEED,
        BootSource::TestStub(stub()),
        cartridge(program),
        None,
    )
    .unwrap()
}

#[derive(Default)]
struct Trace(Vec<(SgbStamp, SgbSignal)>);

impl SgbSink for Trace {
    fn signal(&mut self, at: SgbStamp, signal: SgbSignal) {
        self.0.push((at, signal));
    }
}

#[derive(Default)]
struct DigestSink {
    hash: Sha256,
    pixels: usize,
}

impl DigestSink {
    fn pixel(&mut self, line: u16, at: u64, code: PixelCode) {
        self.hash.update(line.to_le_bytes());
        self.hash.update(at.to_le_bytes());
        self.hash.update(code.0.to_le_bytes());
        self.pixels += 1;
    }
}

impl FrameSink for DigestSink {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        for (i, &code) in codes.iter().enumerate() {
            let at = span.start + u64::try_from(i).unwrap() * u64::from(span.period);
            // The one standalone LCD-off marker at cold boot has no ICD2 pixel edge.
            if at != 0 {
                self.pixel(span.raster, at, code);
            }
        }
    }
}

fn compare_video(clock: SgbClock, host_cut: u64, period: u128) {
    let mut program = av_program();
    program.push(0x76); // HALT
    let mut embedded = device(clock, &program);
    let mut trace = Trace::default();
    embedded.write_control(0x81, &mut trace);
    embedded
        .advance_to(Time::snes_master(host_cut), &mut trace)
        .unwrap();

    let mut standalone =
        System::<Gb>::gb_sgb_test_reference(clock, SEED, stub(), cartridge(&program), instance(1))
            .unwrap();
    let mut reference = DigestSink::default();
    let cut = embedded.gb_cut();
    assert!(matches!(
        standalone.gb_run_until_video(&mut Play, cut, &mut reference),
        RunOutcome::Reached(reached) if reached == cut
    ));

    let mut actual = DigestSink::default();
    let mut rows = 0;
    let mut next_x = 0;
    let mut last_time = 0;
    let mut saw_drawn_shade = false;
    let mut saw_audio = false;
    for (at, signal) in trace.0 {
        assert!(at.subticks >= last_time);
        assert!(at.subticks < u128::from(host_cut) * u128::from(clock.subticks_per_master()));
        last_time = at.subticks;
        match signal {
            SgbSignal::Pixel {
                line,
                x,
                shade,
                blanked,
            } => {
                let code = if blanked {
                    GB_PIXEL_BLANK
                } else {
                    dmg_shade_pixel(shade)
                };
                assert_eq!(x, next_x);
                next_x += 1;
                saw_drawn_shade |= !blanked && shade != 0;
                assert_eq!(at.subticks % period, 0);
                actual.pixel(
                    u16::from(line),
                    u64::try_from(at.subticks / period).unwrap(),
                    code,
                );
            }
            SgbSignal::RowLatch { pixels, .. } => {
                assert_eq!(pixels, 160);
                assert_eq!(next_x, pixels);
                next_x = 0;
                rows += 1;
            }
            SgbSignal::Audio(Some(stems)) => {
                saw_audio |= stems.channels[0].iter().any(|&level| level != 0);
            }
            _ => {}
        }
    }
    assert!(rows > 144);
    assert!(saw_drawn_shade);
    assert!(saw_audio);
    assert_eq!(actual.pixels, reference.pixels);
    assert_eq!(actual.hash.finalize(), reference.hash.finalize());
}

#[test]
fn sgb_and_sgb2_use_the_standalone_video_pipeline() {
    compare_video(SgbClock::Sgb1, 750_000, 1260 * 5);
    compare_video(SgbClock::Sgb2Ntsc, 750_000, 236_250_000 * 1260 * 5);
    compare_video(SgbClock::Sgb2Pal, 750_000, 21_281_370 * 1260 * 5);
}

#[test]
fn exclusive_clock_edges_and_live_divider_preserve_phase() {
    let mut dev = device(SgbClock::Sgb1, &[0x76]);
    dev.advance_to(Time::snes_master(10), &mut ()).unwrap();
    assert_eq!(dev.gb_cut(), Time::gb(0));
    dev.write_control(0x81, &mut ());
    let tied = dev.next_edge().unwrap();
    let scale = u128::from(SgbClock::Sgb1.subticks_per_master());
    assert_eq!(tied.subticks, 10 * scale);
    assert_eq!(
        tied.strict_successor(SgbClock::Sgb1),
        Some(Time::snes_master(11))
    );
    dev.advance_to(Time::snes_master(11), &mut ()).unwrap();
    assert_eq!(dev.gb_cut(), Time::gb(1));
    dev.write_control(0x82, &mut ());
    // One fifth of a subedge remains. At divide-by-seven this is 7/20 master cycles.
    assert_eq!(
        dev.next_edge().unwrap().subticks,
        11 * scale + 7 * scale / 20
    );
    dev.advance_to(Time::snes_master(18), &mut ()).unwrap();
    assert_eq!(dev.gb_cut(), Time::gb(5));
    let before = dev.scalars();
    assert_eq!(
        dev.advance_to(Time::gb(20), &mut ()),
        Err(StateError::InvalidScalar)
    );
    assert_eq!(dev.scalars(), before);

    for (clock, master_num, master_den) in [
        (SgbClock::Sgb2Ntsc, 236_250_000_u64, 11_u64),
        (SgbClock::Sgb2Pal, 21_281_370, 1),
    ] {
        let mut dev = device(clock, &[0x76]);
        for (code, divider) in [(0, 4), (1, 5), (2, 7), (3, 9)] {
            let start = dev.gb_cut().edge;
            let target = dev.cut().edge + 100_000;
            dev.write_control(0x80 | code, &mut ());
            dev.advance_to(Time::snes_master(target), &mut ()).unwrap();
            let elapsed = (100_000 * 4 * 20_971_520 * master_den).div_ceil(master_num * divider);
            assert_eq!(dev.gb_cut().edge - start, elapsed);
            dev.write_control(0, &mut ());
        }
    }
}

fn packet(program: &mut Vec<u8>, bytes: &[u8; 16], stop: u8) {
    ldh(program, 0, 0);
    for &byte in bytes {
        for bit in 0..8 {
            ldh(program, 0, 0x30);
            ldh(program, 0, if byte & (1 << bit) == 0 { 0x20 } else { 0x10 });
        }
    }
    ldh(program, 0, 0x30);
    ldh(program, 0, stop);
}

fn require_joyp(program: &mut Vec<u8>, select: u8, expected: u8) {
    ldh(program, 0, select);
    // LDH A,($00); CP expected; JR Z,+1; HALT on a mismatched sense line.
    program.extend([0xf0, 0, 0xfe, expected, 0x28, 1, 0x76]);
}

fn encode(dev: &Synced<SgbCoreDevice>) -> Vec<u8> {
    let mut bytes = vec![0; top_state::size_bound(dev)];
    top_state::encode(
        dev,
        Form::Positional,
        &mut bytes,
        &mut Scratch::new(dev.sys.scalars()),
    )
    .unwrap();
    bytes
}

fn durable_byte(dev: &SgbCoreDevice) -> Option<u8> {
    let mut byte = None;
    dev.blocks(|block| {
        if block.class() == MemClass::Durable {
            byte = block.bytes().first().copied();
        }
    });
    byte
}

fn replay_state(
    dev: &mut Synced<SgbCoreDevice>,
    slot: &mut Slot<SgbCoreDevice>,
    saved: &[u8],
    end: Time,
    first: &Trace,
    expected: u8,
) {
    let finished = encode(dev);
    let mut scratch = Scratch::new(dev.sys.scalars());
    assert_eq!(
        top_state::decode(
            dev,
            Form::Positional,
            &saved[..saved.len() - 1],
            &mut scratch
        ),
        Err(StateError::Truncated)
    );
    assert_eq!(encode(dev), finished);

    top_state::load(dev, slot).unwrap();
    assert_eq!(encode(dev), saved);
    assert_eq!(durable_byte(&dev.sys), Some(0xff));

    let mut again = Trace::default();
    dev.sys.advance_to(end, &mut again).unwrap();
    assert_eq!(first.0, again.0);
    assert_eq!(dev.sys.read_packet_byte(0), expected);
    dev.set_cut(dev.sys.cut());
    assert_eq!(encode(dev), finished);

    top_state::decode(dev, Form::Positional, saved, &mut scratch).unwrap();
    assert_eq!(encode(dev), saved);
}

#[test]
fn packet_matrix_audio_and_partial_row_round_trip() {
    let mut program = av_program();
    require_joyp(&mut program, 0x30, 0xfe);
    require_joyp(&mut program, 0x10, 0xdd);
    require_joyp(&mut program, 0x20, 0xee);
    require_joyp(&mut program, 0x30, 0xff);
    let expected = [
        0x89, 0x01, 0x7f, 0x80, 0xa5, 0x12, 3, 4, 5, 6, 7, 8, 9, 10, 11, 0xff,
    ];
    packet(&mut program, &expected, 0x10); // invalid stop
    packet(&mut program, &expected, 0x20);
    // Disturb both work RAM and battery-backed RAM after the snapshot.
    program.extend([0x3e, 0xa5, 0xea, 0x00, 0xc0, 0xea, 0x00, 0xa0]);
    ldh(&mut program, 0x40, 0);
    program.push(0x76);

    let mut rom = cartridge(&program);
    rom[0x147] = 9; // ROM + battery-backed RAM
    rom[0x149] = 2; // 8 KiB of RAM
    let mut dev = SgbCoreDevice::new(
        SgbClock::Sgb1,
        SEED,
        BootSource::TestStub(stub()),
        rom,
        None,
    )
    .unwrap()
    .into_synced(instance(2))
    .unwrap();
    dev.sys.write_pad(0, 0xfe);
    dev.sys.write_pad(1, 0xdf);
    dev.sys.write_control(0x91, &mut ());
    let mut prefix = Trace::default();
    let mut inside_packet = false;
    for at in (4000..20_000).step_by(13) {
        dev.sys
            .advance_to(Time::snes_master(at), &mut prefix)
            .unwrap();
        let pixels = dev.sys.partial_row().1.len();
        if (1..160).contains(&pixels)
            && prefix
                .0
                .iter()
                .filter(|(_, s)| matches!(s, SgbSignal::Joyp { .. }))
                .count()
                > 20
        {
            inside_packet = true;
            break;
        }
    }
    assert!(inside_packet);
    assert!(!dev.sys.packet_ready());
    dev.set_cut(dev.sys.cut());
    let saved = encode(&dev);
    let mut slot = Slot::new(&dev, dev.sys.scalars());
    top_state::save(&mut dev, &mut slot).unwrap();

    let end = Time::snes_master(120_000);
    let mut first = Trace::default();
    dev.sys.advance_to(end, &mut first).unwrap();
    assert!(dev.sys.packet_ready());
    let packets: Vec<_> = first
        .0
        .iter()
        .filter_map(|&(_, s)| match s {
            SgbSignal::Packet(bytes) => Some(bytes),
            _ => None,
        })
        .collect();
    assert_eq!(packets, [expected]);
    assert!(
        first
            .0
            .iter()
            .any(|(_, s)| matches!(s, SgbSignal::LcdEnable(false)))
    );
    assert!(dev.sys.raster().is_none());
    assert!(dev.sys.partial_row().1.is_empty());
    assert_eq!(dev.sys.read_packet_byte(1), expected[1]);
    assert!(dev.sys.packet_ready());
    assert_eq!(dev.sys.read_packet_byte(0), expected[0]);
    assert!(!dev.sys.packet_ready());
    dev.set_cut(dev.sys.cut());
    assert_eq!(durable_byte(&dev.sys), Some(0xa5));
    replay_state(&mut dev, &mut slot, &saved, end, &first, expected[0]);
}

#[test]
fn reset_holds_outputs_and_reboots_through_the_overlay() {
    let mut program = av_program();
    program.push(0x76);
    let mut dev = device(SgbClock::Sgb1, &program);
    let mut first = Trace::default();
    dev.write_control(0x81, &mut first);
    dev.advance_to(Time::snes_master(4000), &mut first).unwrap();
    assert!(dev.raster().is_some());

    let mut reset = Trace::default();
    dev.write_control(1, &mut reset);
    let held = dev.gb_cut();
    let restart = Time::snes_master(7000);
    dev.advance_to(restart, &mut reset).unwrap();
    assert_eq!(dev.gb_cut(), held);
    assert_eq!(dev.audio(), None);
    assert_eq!(dev.raster(), None);
    assert_eq!(reset.0.len(), 2);

    let mut replay = Trace::default();
    dev.write_control(0x81, &mut replay);
    dev.advance_to(Time::snes_master(restart.edge + 4000), &mut replay)
        .unwrap();
    let offset = u128::from(restart.edge) * u128::from(SgbClock::Sgb1.subticks_per_master());
    for (at, _) in &mut replay.0 {
        at.subticks -= offset;
    }
    assert_eq!(replay.0, first.0);
}
