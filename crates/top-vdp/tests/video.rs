// SPDX-License-Identifier: MPL-2.0
//! Synthetic field and slot fixtures. Expected colours come from the tile
//! nibbles and palette, independently of the renderer's fetch records.
use top_bus::av::{Fetch, FrameSink, LayerSink, PixelCode, Span};
use top_state::Stateful;
use top_vdp::{
    Config, Level4Ack, PalInterlace, Ports, Region, RenderError, VideoCursor, VideoHacks, Width,
};

const PROVISIONAL: VideoHacks = VideoHacks::DEFAULT;

fn fixture(region: Region, rs: u16, mode: u16, v30: bool) -> Ports {
    let mut p = Ports::new(
        Config {
            region,
            pal_interlace: PalInterlace::Alternate312And313,
            level4_ack: Level4Ack::Horizontal,
        },
        42,
    );
    for w in [
        0x8144 | (u16::from(v30) * 8),
        0x8c00 | rs | mode,
        0x8230,
        0x8401,
        0x8d10,
        0x8f02,
    ] {
        p.write_control(w);
    }
    let mut bank = 0;
    p.blocks_mut(|b| {
        assert!(b.fill(0, b.bytes().len(), 0));
        match bank {
            0 => {
                // Logical tile 1, alternating columns 1/2; interlace 2 uses 64-byte cells.
                let len = if mode == 6 { 64 } else { 32 };
                assert!(b.fill(len, len, 0x12));
                for addr in (0xc000..0xc800).step_by(2) {
                    assert!(b.set(addr, 1));
                }
            }
            1 => {
                assert!(b.set16(2, 0xe00));
                assert!(b.set16(4, 0x00e));
            }
            _ => (),
        }
        bank += 1;
    });
    p
}

#[derive(Default)]
struct Capture(Vec<(u64, u16, u32)>);
impl FrameSink for Capture {
    fn span(&mut self, s: Span, codes: &[PixelCode]) {
        for (i, c) in codes.iter().enumerate() {
            self.0
                .push((s.start + i as u64 * u64::from(s.period), s.raster, c.0));
        }
    }
}
struct Discard;
impl FrameSink for Discard {
    fn span(&mut self, _: Span, _: &[PixelCode]) {}
}

#[test]
fn whole_field_goldens_cover_every_dot_and_cut() {
    for region in [Region::Ntsc, Region::Pal] {
        for rs in [0, 0x81] {
            for mode in [0, 2, 6] {
                for v30 in [false, true] {
                    let mut p = fixture(region, rs, mode, v30);
                    let mut cursor = VideoCursor { next_dot: 0 };
                    let warm = p.raster().predict_field(0, 0).unwrap();
                    p.render_until(
                        &mut cursor,
                        warm.end,
                        PROVISIONAL,
                        &mut (),
                        &mut Discard,
                        |_| None,
                    )
                    .unwrap();
                    assert!(p.raster().at_field_edge());
                    let field = p.raster().predict_field(warm.end, cursor.next_dot).unwrap();
                    let mut cap = Capture::default();
                    p.render_until(
                        &mut cursor,
                        field.end,
                        PROVISIONAL,
                        &mut (),
                        &mut cap,
                        |_| None,
                    )
                    .unwrap();
                    let pathological = region == Region::Ntsc && v30;
                    assert_eq!(field.info(0, p.raster(), cursor).aligned, !pathological);
                    let lines = if pathological {
                        264
                    } else if region == Region::Ntsc {
                        262 + u64::from(mode != 0)
                    } else {
                        313
                    };
                    assert_eq!(field.end - field.start, lines * 3420 * 3);
                    let (width, border_start, mut h, jump, to) = if rs == 0 {
                        (256, 0x00c, 0x10a, 0x127, 0x1d2)
                    } else {
                        (320, 0x00d, 0x14a, 0x16c, 0x1c9)
                    };
                    let left = 0x01a;
                    for (time, v, code) in cap.0 {
                        assert!((field.start..field.end).contains(&time));
                        let vblank = match (region, v30) {
                            (Region::Ntsc, false) => (232..501).contains(&v),
                            (Region::Pal, false) => (256..474).contains(&v),
                            (Region::Pal, true) => (264..482).contains(&v),
                            _ => false,
                        };
                        let expected = if h < border_start || h >= left + width + 14 || vblank {
                            1 << 18
                        } else if v < if v30 { 240 } else { 224 }
                            && (left..left + width).contains(&h)
                        {
                            if (h - left) % 2 == 0 { 0xe00 } else { 0x00e }
                        } else {
                            0
                        };
                        assert_eq!(
                            code, expected,
                            "{region:?} rs={rs} mode={mode} v30={v30} V={v} H={h}"
                        );
                        h = if h == jump { to } else { (h + 1) & 511 };
                    }
                }
            }
        }
    }
}

#[test]
fn both_widths_complete_a_field_in_strict_mode() {
    for width in [0, 0x81] {
        let mut p = fixture(Region::Ntsc, width, 0, false);
        assert_eq!(
            p.render_until(
                &mut VideoCursor { next_dot: 0 },
                3420 * 3 * 263,
                VideoHacks::STRICT,
                &mut (),
                &mut Discard,
                |_| None
            ),
            Ok(VideoHacks::STRICT)
        );
    }
}

struct Recorder(usize);
impl LayerSink for Recorder {
    const ENABLED: bool = true;
    fn fetch(&mut self, f: Fetch, bytes: &[u8]) {
        assert!(matches!(bytes.len(), 32 | 64));
        assert!(usize::from(f.row) < bytes.len() / 4);
        self.0 += 1;
    }
}

#[test]
fn split_field_after_restore_is_identical_with_tap_and_port_traffic() {
    use std::num::NonZeroU64;
    use top_state::{Form, MachineIdentity, Scratch, Synced, decode, encode, size_bound};
    let mut original = fixture(Region::Pal, 0x81, 6, false);
    let mut cursor = VideoCursor { next_dot: 0 };
    original
        .render_until(
            &mut cursor,
            123_457,
            PROVISIONAL,
            &mut (),
            &mut Discard,
            |_| None,
        )
        .unwrap();
    let id = MachineIdentity {
        fingerprint: [0x37; 16],
        behaviour_epoch: 1,
        tables: 0,
        continuations: &[],
        host_event_capacity: 0,
    };
    original.write_control(0xc004);
    original.write_control(0);
    assert!(original.write_data(0xeee));
    let source = Synced::new(original, NonZeroU64::MIN, &id).unwrap();
    let mut wire = vec![0; size_bound(&source)];
    let mut scratch = Scratch::new(source.sys.scalars());
    encode(&source, Form::Positional, &mut wire, &mut scratch).unwrap();
    let mut replay = Synced::new(fixture(Region::Pal, 0, 0, true), NonZeroU64::MIN, &id).unwrap();
    decode(&mut replay, Form::Positional, &wire, &mut scratch).unwrap();
    let mut original = source.sys;
    let mut restored = replay.sys;
    let mut replay_cursor = cursor;
    let mut tap = Recorder(0);
    let mut expected = Capture::default();
    let mut actual = Capture::default();
    let mut rng = 1947u32;
    for _ in 0..2000 {
        rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let [lo, hi, mid, kind] = rng.to_le_bytes();
        for vdp in [&mut original, &mut restored] {
            match kind % 5 {
                0 => {
                    vdp.write_control(0x8700 | u16::from(lo));
                }
                1 => {
                    vdp.write_control(0x8b00 | u16::from(hi & 7));
                }
                2 => {
                    vdp.write_control(0xc000 | u16::from(lo));
                    vdp.write_control(0);
                    vdp.write_data(u16::from_le_bytes([mid, hi]));
                }
                3 => {
                    vdp.write_control(0x4000 | u16::from(lo));
                    vdp.write_control(0);
                    vdp.write_data(u16::from_le_bytes([lo, hi]));
                }
                _ => {
                    vdp.write_control(0x9100 | u16::from(lo));
                }
            }
        }
        let end = cursor.next_dot + 1 + u64::from(hi) * 8;
        original
            .render_until(
                &mut cursor,
                end,
                PROVISIONAL,
                &mut (),
                &mut expected,
                |_| None,
            )
            .unwrap();
        for t in [end - 1, end] {
            restored
                .render_until(
                    &mut replay_cursor,
                    t,
                    PROVISIONAL,
                    &mut tap,
                    &mut actual,
                    |_| None,
                )
                .unwrap();
        }
    }
    assert!(tap.0 > 1000);
    assert_eq!(expected.0, actual.0);
    assert_eq!(original.scalars(), restored.scalars());
    assert_eq!(cursor, replay_cursor);
}

#[test]
fn backdrop_changes_on_next_dot_and_left_column_is_eight_pixels() {
    let mut p = fixture(Region::Ntsc, 0x81, 0, false);
    for _ in 0..420 {
        p.step_video(PROVISIONAL, &mut (), |_| None).unwrap();
    }
    p.write_control(0x8020);
    for _ in 0..26 {
        p.step_video(PROVISIONAL, &mut (), |_| None).unwrap();
    }
    for x in 0..10 {
        if x == 3 {
            p.write_control(0x8702);
        }
        let dot = p.step_video(PROVISIONAL, &mut (), |_| None).unwrap();
        assert_eq!(
            dot.code.0,
            match x {
                0..3 => 0,
                8 => 0xe00,
                _ => 0xe,
            }
        );
    }
    p.write_control(0x8104);
    for _ in 0..5 {
        assert_eq!(
            p.step_video(PROVISIONAL, &mut (), |_| None).unwrap().code.0,
            0xe
        );
    }
}

#[test]
#[ignore = "release host benchmark; rendering and frame sink enabled"]
fn rendering_cost() {
    use std::{hint::black_box, time::Instant};
    struct Hash(u32);
    impl FrameSink for Hash {
        fn span(&mut self, _: Span, c: &[PixelCode]) {
            self.0 ^= black_box(c)[0].0;
        }
    }
    // The timed interval is 192 active lines in every mode. Restore a
    // warmed mid-picture state outside the timer before each repetition.
    for region in [Region::Ntsc, Region::Pal] {
        for v30 in [false, true] {
            for (width, rs) in [(Width::H32, 0), (Width::H40, 0x81)] {
                for mode in [0, 2, 6] {
                    let mut p = fixture(region, rs, mode, v30);
                    let mut cursor = VideoCursor { next_dot: 0 };
                    let mut sink = Hash(0);
                    p.render_until(
                        &mut cursor,
                        3420 * 3 * 8,
                        PROVISIONAL,
                        &mut (),
                        &mut sink,
                        |_| None,
                    )
                    .unwrap();
                    let phase = cursor;
                    let initial = p.scalars();
                    let mut samples = [0u128; 5];
                    for elapsed in &mut samples {
                        let mut total = 0;
                        for _ in 0..30 {
                            p.load_scalars(&initial);
                            cursor = phase;
                            let start = Instant::now();
                            p.render_until(
                                &mut cursor,
                                phase.next_dot + 192 * 3420 * 3,
                                PROVISIONAL,
                                &mut (),
                                &mut sink,
                                |_| None,
                            )
                            .unwrap();
                            total += start.elapsed().as_nanos();
                        }
                        *elapsed = total / (192 * 30);
                    }
                    samples.sort_unstable();
                    black_box(sink);
                    println!(
                        "{region:?} V{} {width:?} LSM={} {} ns/active scanline",
                        if v30 { 30 } else { 28 },
                        mode / 2,
                        samples[2]
                    );
                }
            }
        }
    }
}

#[test]
fn sms_bitplanes_alias_and_discarded_word() {
    let mut p = fixture(Region::Ntsc, 0, 0, false);
    let mut bank = 0;
    p.blocks_mut(|b| {
        if bank == 0 {
            assert!(b.set16(0x3ffc, 0x4080));
            assert!(b.set16(0x3ffe, 0x1020));
            assert!(b.set16(0x41fc, 0x3412));
        }
        bank += 1;
    });
    p.write_control(0x8004);
    p.write_control(0x8140);
    assert_eq!(p.mode4_fetch(0xfffc), (0x8040, 0x1234));
    assert_eq!(
        p.mode4_pattern_row([0xfffc, 0xbffe]),
        [1, 2, 4, 8, 0, 0, 0, 0]
    );
    p.write_control(0xc000);
    p.write_control(0);
    p.write_data(0xffff);
    for _ in 0..4 {
        p.service_slot(top_vdp::Access::External);
    }
    let mut bank = 0;
    p.blocks(|b| {
        if bank == 1 {
            assert_eq!(&b.bytes()[..2], &[0, 0xee]);
        }
        bank += 1;
    });
    assert!(
        p.step_video(PROVISIONAL, &mut (), |_| None)
            .unwrap()
            .hack
            .used(top_vdp::HackId::NativeMode4Timing)
    );
}

#[test]
fn native_mode4_word_port_fetches_and_restores_mode5() {
    // Kabuto's native CRAM packing (single-source). HACK-0013 supplies the
    // slot phase. A solid one-bit plane is distinguishable from the backdrop.
    let mut p = fixture(Region::Ntsc, 0x81, 0, false);
    for command in [0x8004, 0x820e, 0x8700, 0x8140] {
        p.write_control(command);
    }
    assert_eq!(p.raster().width(), Width::H32);
    assert_eq!(p.active_area().1, 192);
    assert_eq!(p.inspect_ports().registers[12], 0x81);
    // Plane zero of every row of tile zero. The Mode 4 name table contains zeroes.
    p.write_control(0x4000);
    p.write_control(0);
    for row in 0..8 {
        for word in [0xff00, 0] {
            assert!(p.write_data(word));
            for _ in 0..342 {
                p.step_video(PROVISIONAL, &mut (), |_| None).unwrap();
            }
        }
        assert_eq!(p.inspect_ports().address, (row + 1) * 4);
    }
    // A native CRAM write with independent blue, green and red components.
    p.write_control(0xc002);
    p.write_control(0);
    assert!(p.write_data(0x00ca));
    let mut capture = Capture::default();
    let mut cursor = VideoCursor { next_dot: 0 };
    p.render_until(
        &mut cursor,
        30 * 342 * 2,
        PROVISIONAL,
        &mut (),
        &mut capture,
        |_| None,
    )
    .unwrap();
    assert!(
        capture
            .0
            .iter()
            .any(|&(_, _, code)| code == PixelCode::MD_MODE4 | 0x622)
    );
    assert!(capture.0.windows(2).all(|pair| pair[1].0 - pair[0].0 == 30));

    let mode4 = p.scalars();
    // The disabled hypothesis must stop before consuming the dot or FIFO.
    assert_eq!(
        p.step_video(VideoHacks::STRICT, &mut (), |_| None),
        Err(RenderError::DisabledHacks(
            VideoHacks::STRICT.with(top_vdp::HackId::NativeMode4Timing, true)
        ))
    );
    assert_eq!(p.scalars(), mode4);
    p.write_control(0x8c00); // Ignored in Mode 4.
    p.write_control(0x8144);
    assert_eq!(p.raster().width(), Width::H40);
    assert_eq!(p.active_area().1, 224);
    let dot = p.step_video(PROVISIONAL, &mut (), |_| None).unwrap();
    assert_eq!(dot.code.0 & PixelCode::MD_MODE4, 0);
    assert!(!dot.hack.used(top_vdp::HackId::NativeMode4Timing));

    p.load_scalars(&mode4);
    let a: Vec<_> = (0..400)
        .map(|_| p.step_video(PROVISIONAL, &mut (), |_| None).unwrap())
        .collect();
    p.load_scalars(&mode4);
    for expected in a {
        assert_eq!(
            p.step_video(PROVISIONAL, &mut (), |_| None).unwrap(),
            expected
        );
    }

    // R0 also gates the picture. An enabled TMS selection has its own stop.
    p.write_control(0x8000);
    assert_eq!(
        p.step_video(PROVISIONAL, &mut (), |_| None),
        Err(RenderError::LegacySchedule)
    );
}

#[test]
fn double_height_row_uses_field_bit_and_preserves_mode_one_height() {
    for mode in [0, 2, 6] {
        let mut p = fixture(Region::Pal, 0x81, mode, false);
        let mut bank = 0;
        p.blocks_mut(|b| {
            if bank == 0 {
                let height = if mode == 6 { 16 } else { 8 };
                for row in 0..height {
                    assert!(b.fill(
                        height * 4 + row * 4,
                        4,
                        if row % 2 == 0 { 0x11 } else { 0x22 }
                    ));
                }
            }
            bank += 1;
        });
        let mut cursor = VideoCursor { next_dot: 0 };
        let mut cap = Capture::default();
        p.render_until(
            &mut cursor,
            3420 * 3 * 630,
            PROVISIONAL,
            &mut (),
            &mut cap,
            |_| None,
        )
        .unwrap();
        let mut changes = Vec::new();
        for (_, line, code) in cap.0 {
            if line == 2 && [0xe, 0xe00].contains(&code) && changes.last() != Some(&code) {
                changes.push(code);
            }
        }
        assert_eq!(
            changes,
            if mode == 6 {
                vec![0xe00, 0xe, 0xe00]
            } else {
                vec![0xe00]
            }
        );
    }
}

#[test]
fn caller_lent_field_coalesces_across_stops_and_marks_capacity_loss() {
    use top_bus::av::{FieldWriter, SourceLine, SourceSpan};
    fn collect(
        split: u64,
        capacity: usize,
    ) -> (Vec<SourceLine>, Vec<SourceSpan>, Vec<PixelCode>, bool) {
        let mut lines = [SourceLine::default(); 3];
        let mut spans = [SourceSpan::default(); 64];
        let mut codes = vec![PixelCode(0); capacity];
        let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        let mut p = fixture(Region::Pal, 0x81, 0, false);
        let mut field = p.raster().predict_field(0, 0).unwrap();
        field.end = 20_000; // A short, deliberately unaligned capture interval.
        let mut c = VideoCursor { next_dot: 0 };
        for end in [split, field.end] {
            p.render_until(&mut c, end, PROVISIONAL, &mut (), &mut writer, |_| None)
                .unwrap();
        }
        let view = writer.finish(field.info(3, p.raster(), c));
        assert!(view.select.is_empty());
        assert_eq!(view.info.index, 3);
        assert_eq!(view.info.aperture, top_bus::av::Aperture::FullRaster);
        (
            view.lines.to_vec(),
            view.spans.to_vec(),
            view.codes.to_vec(),
            view.info.complete,
        )
    }
    let baseline = collect(0, 1000);
    assert!(baseline.3);
    for t in [1, 30, 242, 3415, 4097, 12589] {
        assert_eq!(collect(t, 1000), baseline);
    }
    assert!(!collect(220, 20).3);
}

#[test]
fn recompose_a_line_from_the_live_fetch_bytes_after_a_pattern_rewrite() {
    use top_bus::av::{Layer, Position};
    struct Tap {
        plane: [u8; 320],
        palette: [u32; 64],
        observed: usize,
    }
    impl LayerSink for Tap {
        const ENABLED: bool = true;
        fn state(&mut self, _: Position, _: &[u8; 24], cram: &[u8]) {
            for (out, c) in self.palette.iter_mut().zip(cram.chunks_exact(2)) {
                *out = u32::from(u16::from_be_bytes([c[0], c[1]]) & 0xeee);
            }
        }
        fn fetch(&mut self, f: Fetch, bytes: &[u8]) {
            if f.layer != Layer::PlaneA {
                return;
            }
            let row = if f.attributes & 0x1000 == 0 {
                usize::from(f.row)
            } else {
                bytes.len() / 4 - 1 - usize::from(f.row)
            };
            for i in 0..8 {
                if let Ok(x) = usize::try_from(f.x + i) {
                    if let Some(c) = self.plane.get_mut(x) {
                        let bit =
                            usize::try_from(if f.attributes & 0x800 == 0 { i } else { 7 - i })
                                .unwrap();
                        let byte = bytes[4 * row + ((bit / 2) ^ 1)];
                        *c = ((f.attributes >> 9) as u8 & 0x30)
                            | (byte >> if bit % 2 == 0 { 4 } else { 0 }) & 15;
                    }
                }
            }
            self.observed += 1;
        }
    }
    let mut p = fixture(Region::Ntsc, 0x81, 0, false);
    let mut tap = Tap {
        plane: [0; 320],
        palette: [0; 64],
        observed: 0,
    };
    for i in 0..840 {
        let phase = i % 420;
        if i == 450 {
            p.write_control(0x4024);
            p.write_control(0);
            assert!(p.write_data(0x2222));
        }
        let dot = p.step_video(PROVISIONAL, &mut tap, |_| None).unwrap();
        if i >= 420 && (26..346).contains(&phase) {
            let x = phase - 26;
            assert_eq!(dot.code.0, tap.palette[usize::from(tap.plane[x])], "X={x}");
        }
    }
    assert!(tap.observed >= 80);
}

#[test]
fn arbitrary_port_traffic_and_seeded_ram_replay_identically() {
    let cfg = Config {
        region: Region::Pal,
        pal_interlace: PalInterlace::Alternate312And313,
        level4_ack: Level4Ack::Horizontal,
    };
    for seed in [0, 3, 0x789a_bcde, u32::MAX] {
        let mut first = Ports::new(cfg, seed);
        let mut second = Ports::new(cfg, seed);
        let mut rng = seed;
        for i in 0..10_000 {
            rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let [a, b, c, d] = rng.to_ne_bytes();
            let word = u16::from_le_bytes([a, b]);
            let step = |p: &mut Ports| {
                match c % 9 {
                    0 => {
                        p.write_control(word);
                    }
                    1 => {
                        p.write_control(0x8000 | u16::from(d % 24) << 8 | u16::from(a));
                    }
                    2 => {
                        p.write_data(word);
                    }
                    3 => {
                        p.read_status(word, d & 1 != 0);
                    }
                    4 => {
                        p.read_data();
                    }
                    5 => {
                        p.write_control(0x8144);
                        p.write_control(0x8c00 | u16::from(d & 0x8e | 1));
                        p.write_control(0x9000);
                    }
                    _ => (),
                }
                let result = p.step_video(PROVISIONAL, &mut (), |addr| {
                    Some(addr.to_le_bytes()[0].into())
                });
                if result.is_err() {
                    p.tick_pixel();
                }
                result
            };
            assert_eq!(step(&mut first), step(&mut second), "seed={seed} step={i}");
        }
        assert_eq!(first.scalars(), second.scalars());
        let memory = |p: &Ports| {
            let mut out = Vec::new();
            p.blocks(|b| out.extend_from_slice(b.bytes()));
            out
        };
        assert_eq!(memory(&first), memory(&second));
    }
}

#[test]
fn sat_written_through_fifo_draws_at_biased_coordinates_including_line_zero() {
    let mut p = fixture(Region::Ntsc, 0x81, 0, false);
    p.write_control(0x8540); // SAT byte base 0x8000
    p.write_control(0x4000);
    p.write_control(2);
    for w in [128, 0, 0x8002, 136] {
        assert!(p.write_data(w));
    }
    for _ in 0..12 {
        p.service_slot(top_vdp::Access::External);
    }
    let mut bank = 0;
    p.blocks_mut(|b| {
        if bank == 0 {
            assert!(b.fill(64, 32, 0x33));
        }
        if bank == 1 {
            assert!(b.set16(6, 0xe0));
        }
        bank += 1;
    });
    // Run through a complete blank interval to exercise line zero prefetch.
    for i in 0..(262 * 420 + 10 * 420) {
        let dot = p.step_video(PROVISIONAL, &mut (), |_| None).unwrap();
        let h = i % 420;
        if i >= 262 * 420 && (26..346).contains(&h) {
            let x = h - 26;
            let sprite = dot.line < 8 && (8..16).contains(&x);
            assert_eq!(
                dot.code.0,
                if sprite {
                    0xe0
                } else if x % 2 == 0 {
                    0xe00
                } else {
                    0xe
                },
                "{} {x}",
                dot.line
            );
        }
    }
}

#[test]
fn sms_schedule_contains_only_the_identified_runs() {
    use top_vdp::{Mode4Access as A, Mode4Run as R};
    for (run, base) in [(R::Sprites0To3, 0), (R::Sprites4To7, 4)] {
        for pair in [0, 2] {
            let index = base + pair;
            let expected = [
                A::SpriteAttributes(index),
                A::SpriteAttributes(index + 1),
                A::SpritePattern(index),
                A::SpritePattern(index),
                A::SpritePattern(index + 1),
                A::SpritePattern(index + 1),
            ];
            for (i, access) in expected.into_iter().enumerate() {
                assert_eq!(
                    run.access(u16::from(pair) * 3 + u16::try_from(i).unwrap()),
                    Some(access)
                );
            }
        }
        assert_eq!(run.access(12), None);
    }
    for slot in 0..128 {
        let cells = [
            A::Name,
            A::Refresh,
            A::Pattern,
            A::Pattern,
            A::Name,
            A::SpriteY,
            A::Pattern,
            A::Pattern,
            A::Name,
            A::SpriteY,
            A::Pattern,
            A::Pattern,
            A::Name,
            A::SpriteY,
            A::Pattern,
            A::Pattern,
        ];
        assert_eq!(R::Plane.access(slot), Some(cells[usize::from(slot % 16)]));
        assert_eq!(R::SpriteY.access(slot), (slot < 8).then_some(A::SpriteY));
        assert_eq!(R::Refresh.access(slot), (slot < 4).then_some(A::Refresh));
        assert_eq!(R::UnknownAfterSprites.access(slot), None);
        assert_eq!(R::UnknownBeforeY.access(slot), None);
    }
}

#[test]
fn disabled_layer_hooks_are_never_called() {
    use top_bus::av::Position;
    struct Off;
    impl LayerSink for Off {
        const ENABLED: bool = false;
        fn fetch(&mut self, _: Fetch, _: &[u8]) {
            panic!("disabled fetch hook");
        }
        fn state(&mut self, _: Position, _: &[u8; 24], _: &[u8]) {
            panic!("disabled state hook");
        }
        fn native(&mut self, _: Position, _: PixelCode) {
            panic!("disabled native hook");
        }
    }
    let mut p = fixture(Region::Pal, 0x81, 0, false);
    for i in 0..900 {
        if i == 450 {
            p.write_control_observed(0x8104, &mut Off);
        }
        p.step_video(PROVISIONAL, &mut Off, |_| None).unwrap();
    }
}

mod mixed_layers {
    use super::*;
    use top_bus::av::{Layer, Position};

    struct Layers {
        rows: Vec<[u8; 3]>,
        palette: [u16; 64],
        back: u8,
        native: Option<PixelCode>,
    }
    impl LayerSink for Layers {
        const ENABLED: bool = true;
        fn fetch(&mut self, f: Fetch, bytes: &[u8]) {
            let layer = match f.layer {
                Layer::PlaneA | Layer::Window => 0,
                Layer::PlaneB => 1,
                Layer::Sprite(_) => 2,
            };
            let row = if f.attributes & 0x1000 == 0 {
                usize::from(f.row)
            } else {
                bytes.len() / 4 - 1 - usize::from(f.row)
            };
            for dx in 0..8i16 {
                let x = f.x + dx;
                if !(0..320).contains(&x) || f.masked {
                    continue;
                }
                let nibble = usize::try_from(if f.attributes & 0x800 == 0 {
                    dx
                } else {
                    7 - dx
                })
                .unwrap();
                let byte = bytes[4 * row + ((nibble / 2) ^ 1)];
                let color = (byte >> if nibble & 1 == 0 { 4 } else { 0 }) & 15;
                let slot =
                    &mut self.rows[usize::from(f.line) * 320 + usize::try_from(x).unwrap()][layer];
                if layer != 2 || (color != 0 && *slot == 0) {
                    *slot = color | ((f.attributes >> 9) as u8 & 0x70);
                }
            }
        }
        fn state(&mut self, _: Position, regs: &[u8; 24], cram: &[u8]) {
            self.back = regs[7] & 63;
            for (index, pair) in cram.chunks_exact(2).enumerate() {
                self.palette[index] = u16::from_be_bytes([pair[0], pair[1]]) & 0xeee;
            }
        }
        fn native(&mut self, _: Position, c: PixelCode) {
            self.native = Some(c);
        }
    }
    impl Layers {
        fn active(&self, line: u16, x: usize) -> u32 {
            let [plane_a, plane_b, sprite] = self.rows[usize::from(line) * 320 + x];
            let behind = [plane_a, plane_b].into_iter().filter(|p| p & 15 != 0).fold(
                None,
                |first: Option<u8>, p| {
                    if first.is_some_and(|f| f & 64 >= p & 64) {
                        first
                    } else {
                        Some(p)
                    }
                },
            );
            let mut index = behind.map_or(self.back, |c| c & 63);
            let mut gain = u32::from(plane_a & 64 == 0 && plane_b & 64 == 0);
            if sprite & 15 != 0 && behind.is_none_or(|p| p & 64 <= sprite & 64) {
                match sprite & 63 {
                    62 => gain = if gain == 0 { 2 } else { 0 },
                    63 => gain = 1,
                    c => {
                        index = c;
                        if sprite & 64 != 0 || c & 15 == 14 {
                            gain = 0;
                        }
                    }
                }
            }
            u32::from(self.palette[usize::from(index)]) | gain << 16
        }
    }
    #[test]
    fn recompose_mixed_layers_and_native_dots_over_a_field() {
        let mut p = fixture(Region::Ntsc, 0x81, 0, false);
        let mut tap = Layers {
            rows: vec![[0; 3]; 512 * 320],
            palette: [0; 64],
            back: 0,
            native: None,
        };
        let mut bank = 0;
        p.blocks_mut(|b| {
            match bank {
                0 => {
                    // Plane A alternates holes and colour 1. B fills its holes.
                    assert!(b.fill(32, 32, 0x01));
                    assert!(b.fill(64, 32, 0x22));
                    assert!(b.fill(96, 32, 0xee));
                    assert!(b.set(0x4000, 3)); // fine scroll after the left window
                    assert!(b.fill(128, 32, 0x44));
                    for a in (0x2000..0x2800).step_by(2) {
                        assert!(b.set16(a, 0x0200));
                    }
                    for a in (0x6000..0x7000).step_by(2) {
                        assert!(b.set16(a, 0x0480));
                    }
                }
                1 => {
                    for i in 0..64u16 {
                        assert!(b.set16(2 * usize::from(i), (i * 18) & 0xeee));
                    }
                }
                _ => (),
            }
            bank += 1;
        });
        for w in [0x8c89, 0x8318, 0x9108, 0x8540, 0x8705] {
            p.write_control_observed(w, &mut tap);
        }
        p.write_control(0x4000);
        p.write_control(2);
        for w in [132, 0, 0xe003, 144] {
            assert!(p.write_data(w));
        }
        for _ in 0..12 {
            p.service_slot(top_vdp::Access::External);
        }
        let mut h = 0u16;
        for i in 0..(262 * 420) {
            if i == 6 * 420 + 30 {
                p.write_control(0xc004);
                p.write_control(0);
                p.write_data(0x8ee);
                p.write_control_observed(0x8703, &mut tap);
            }
            tap.native = None;
            let dot = p.step_video(PROVISIONAL, &mut tap, |_| None).unwrap();
            if dot.line == 40 && (26 + 128..26 + 131).contains(&h) {
                assert_eq!(tap.native, Some(dot.code));
            }
            let expected = if !(13..360).contains(&h) || (232..501).contains(&dot.line) {
                1 << 18
            } else if let Some(native) = tap.native {
                native.0
            } else if dot.line < 224 && (26..346).contains(&h) {
                tap.active(dot.line, usize::from(h - 26))
            } else {
                u32::from(tap.palette[usize::from(tap.back)])
            };
            assert_eq!(dot.code.0, expected, "V={} H={h}", dot.line);
            h = if h == 0x16c { 0x1c9 } else { (h + 1) & 511 };
        }
    }
}
