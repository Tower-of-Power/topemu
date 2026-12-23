// SPDX-License-Identifier: MPL-2.0
extern crate std;

use std::vec::Vec;

use super::*;
use top_bus::av::{FieldWriter, PixelCode, SourceId, SourceLine, SourceSpan};
use top_state::Pod;

struct Bytes(Vec<u8>);

impl top_state::Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn setup(mode: u16) -> Raster {
    let mut raster = Raster::new(false);
    for (offset, value) in [
        (HP, 7),
        (VP, 1),
        (0x38, 2),
        (0x3a, 2),
        (0x3c, 0x402),
        (0x30, 0x404),
        (0x32, 1),
        (0x48, 2),
        (0x2a, 0x1204),
        (0x2c, 0x56),
        (VMODE, 0x201 | mode),
    ] {
        raster.write(offset, value, u16::MAX);
    }
    for (index, word) in (0x1000..).step_by(2).zip([
        0xabcd, 0x0001, 0x3e00, 0x001f, 0x1234, 0x9956, 0xfedc, 0xba98,
    ]) {
        raster.write(index, word, u16::MAX);
    }
    raster
}

#[test]
fn quiet_clocks_match_each_raster_and_pit_edge_after_restore() {
    let mut plain = setup(0);
    plain.write(VMODE, 0x0e01, u16::MAX);
    plain.write(HP, 31, u16::MAX);
    plain.write(0x38, 4, u16::MAX);
    plain.write(0x3a, 0x408, u16::MAX);
    plain.write(0x3c, 28, u16::MAX);
    plain.write(0x30, 0x414, u16::MAX);
    plain.write(0x32, 17, u16::MAX);
    plain.write(PIT0, 3, u16::MAX);
    plain.write(PIT1, 4, u16::MAX);
    let mut batch = plain;
    let mut at = 0;
    let mut skipped = 0;
    for cut in [7, 18, 30, 38, 63, 64, 79, 132, 163] {
        while at < cut {
            let clocks = batch.advance_quiet_clocks(cut - at);
            if clocks == 0 {
                assert_eq!(batch.tick(at, 1, &mut ()), plain.tick(at, 1, &mut ()));
                assert_eq!(batch.tick_pit(), plain.tick_pit());
                at += 1;
            } else {
                for edge in at..at + clocks {
                    assert!(!plain.tick(edge, 1, &mut ()));
                    assert!(!plain.tick_pit());
                }
                skipped += clocks;
                at += clocks;
            }
            assert_eq!(batch, plain);
        }
        let mut bytes = Bytes(Vec::with_capacity(Raster::FILE_LEN));
        batch.put_file(&mut bytes);
        batch = Raster::new(true);
        batch.get_file(&mut bytes.0.as_slice()).unwrap();
        assert_eq!(batch, plain);
    }
    assert!(skipped > 0);
}

#[test]
fn native_modes_have_pixel_exact_full_raster_and_resume_mid_dot() {
    for (mode, active) in [
        (0, [0x1100_abcd, 0x1100_0001, 0x1100_3e00, 0x1100_001f]),
        (2, [0x10cd_ab01, 0x1000_3e1f, 0x1034_1256, 0x10dc_fe98]),
        (4, [0x9000_0000; 4]),
        (6, [0x1101_abcd, 0x1101_0001, 0x1101_3e00, 0x1101_001f]),
        (0x100, [0x1102_abcd, 0x1102_0001, 0x1102_3e00, 0x1102_001f]),
        // VARMOD has no effect on RGB16.
        (0x106, [0x1101_abcd, 0x1101_0001, 0x1101_3e00, 0x1101_001f]),
    ] {
        for period in [3, 1 << 32] {
            let capture = |split| {
                let mut raster = setup(mode);
                let mut lines = [SourceLine::default(); 2];
                let mut spans = [SourceSpan::default(); 16];
                let mut codes = [PixelCode(0); 16];
                let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
                for tick in 0..16 {
                    if split == Some(tick) {
                        let mut bytes = Bytes(Vec::with_capacity(Raster::FILE_LEN));
                        raster.put_file(&mut bytes);
                        raster = Raster::new(true);
                        raster.get_file(&mut bytes.0.as_slice()).unwrap();
                    }
                    raster.tick(tick * period, period, &mut writer);
                }
                let info = raster.field_info(16 * period, false, period).unwrap();
                assert_eq!(
                    (info.start, info.end, info.parity),
                    (0, 16 * period, Parity::Progressive)
                );
                let field = writer.finish_source(info, SourceId::JagTom, 0);
                assert_eq!(field.info.complete, mode != 4);
                if mode != 4 {
                    assert_eq!(
                        field.codes,
                        [
                            0x9000_0000,
                            0x1004_1256,
                            active[0],
                            active[1],
                            active[2],
                            active[3],
                            0x1004_1256,
                            0x9000_0000,
                            0x9000_0000,
                        ]
                        .map(PixelCode)
                    );
                    assert_eq!(
                        (field.spans[0].period, field.spans[1].period),
                        (period, 2 * period)
                    );
                }
                field.digest()
            };
            let whole = capture(None);
            assert_eq!(whole.is_some(), mode != 4);
            for split in [2, 3, 8, 15] {
                assert_eq!(capture(Some(split)), whole);
            }
        }
    }
}

#[test]
fn second_hdb_revokes_the_first_pass_before_tied_writes() {
    let mut raster = setup(0x80);
    raster.write(0x3a, 5, u16::MAX);
    raster.write(0x58, 0x7000, u16::MAX);
    for tick in 0..3 {
        raster.tick(tick, 1, &mut ());
    }
    let first = raster.pass().unwrap();
    assert_eq!(
        first,
        Pass {
            bank: Bank::A,
            start: 2
        }
    );
    assert!(raster.write_pass(first, 4, 0, &[0x5566, 0x1122]));
    assert!(!raster.write_pass(first, 4, 719, &[0, 0]));

    for tick in 3..6 {
        raster.tick(tick, 1, &mut ());
    }
    let second = raster.pass().unwrap();
    assert_eq!(
        second,
        Pass {
            bank: Bank::B,
            start: 5
        }
    );
    assert!(!raster.write_pass(first, 5, 0, &[0]));
    assert_eq!(raster.read(0x800), Some(0x5566));
    assert_eq!(raster.read(0x1000), Some(0x7000));
    raster.write(0x9802, 0x1234, 0xff00);
    assert_eq!(raster.read(0x1002), Some(0x1200));
    assert_eq!(raster.read(0x1802), Some(0x1200));
    assert_eq!(raster.read(0x9802), None);
    assert_eq!(raster.read(0x15a0), None);

    raster.write(0x4fe, 0x1234, 0xffff);
    raster.write(0x6fe, 0x5678, 0x00ff);
    assert_eq!(raster.read(0x4fe), Some(0x1278));
    assert_eq!(raster.read(0x6fe), Some(0x1278));
    assert_eq!(raster.clut(127), 0x1278);
}

#[test]
fn pit_expiry_precedes_reload_and_uses_full_range() {
    let mut raster = Raster::new(false);
    raster.write(PIT0, u16::MAX, u16::MAX);
    raster.write(PIT1, u16::MAX, u16::MAX);
    assert_eq!(raster.pit_left, 1 << 32);
    assert_eq!(raster.read(PIT0), Some(u16::MAX));
    assert_eq!(raster.read(PIT1), Some(u16::MAX));

    raster.write(PIT0, 1, u16::MAX);
    raster.write(PIT1, 1, u16::MAX);
    assert!(!raster.tick_pit());
    assert_eq!(raster.read(PIT0), Some(0));
    assert_eq!(raster.read(PIT1), Some(1));
    assert!(!raster.tick_pit());
    assert!(!raster.tick_pit());
    assert!(raster.tick_pit());
    raster.write(PIT0, 0, u16::MAX);
    assert!(!raster.tick_pit());
    assert_eq!(raster.read(PIT1), Some(0));
}

#[test]
fn programmed_field_cut_vi_and_parity() {
    for (pal, hp, vp) in [(false, 844, 523), (true, 850, 623)] {
        let raster = Raster::new(pal);
        assert_eq!((raster.reg(HP), raster.reg(VP)), (hp, vp));
    }
    let mut raster = setup(0);
    raster.write(VP, 2, u16::MAX);
    raster.write(0x4e, 1, u16::MAX);
    let period = NonZeroU64::new(3).unwrap();
    assert_eq!(raster.field_timing(0, period), Some((72, 0)));
    for tick in 0..48 {
        assert_eq!(raster.tick(tick * 3, 3, &mut ()), matches!(tick, 8 | 32));
        if tick == 23 {
            assert_eq!(raster.field_timing(70, period), Some((72, 0)));
            assert_eq!(raster.field_timing(72, period), Some((144, 1)));
            assert_eq!(
                raster.field_info(72, false, 3).unwrap().parity,
                Parity::Even
            );
        }
    }
    let odd = raster.field_info(144, false, 3).unwrap();
    assert_eq!(odd.parity, Parity::Odd);
    assert_eq!(odd.start_cut.unwrap().offset, 24);
}

#[test]
fn hdb_samples_before_tied_bank_and_mode_writes() {
    let mut raster = setup(0);
    let mut lines = [SourceLine::default(); 2];
    let mut spans = [SourceSpan::default(); 16];
    let mut codes = [PixelCode(0); 16];
    let mut video = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    for tick in 0..16 {
        raster.tick(tick, 1, &mut video);
        if tick == 2 {
            raster.write(0x1000, 0xffff, u16::MAX);
            raster.write(VMODE, 0x207, u16::MAX);
        }
    }
    let field = video.finish_source(
        raster.field_info(16, false, 1).unwrap(),
        SourceId::JagTom,
        0,
    );
    assert_eq!(
        &field.codes[2..6],
        &[0x1100_abcd, 0x1101_0001, 0x1101_3e00, 0x1101_001f].map(PixelCode),
    );
}

#[test]
fn advance_scanout_matches_tick_with_live_writes_and_split_fields() {
    fn capture(mode: u16, batched: bool, period: u64) -> (Raster, Option<u64>) {
        let mut raster = setup(mode);
        for (reg, value) in [(HP, 31), (0x38, 3), (0x3a, 0x40b), (0x3c, 0x41a)] {
            raster.write(reg, value, u16::MAX);
        }
        let mut lines = [SourceLine::default(); 2];
        let mut spans = [SourceSpan::default(); 96];
        let mut codes = [PixelCode(0); 96];
        let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        let mut void = raster;
        let (mut tick, mut advanced) = (0, 0);
        for cut in [5, 11, 33, 45, 59, 64] {
            while tick < cut {
                let at = tick * period;
                let clocks = if batched {
                    let clocks = raster.advance_scanout(at, period, cut - tick, &mut writer);
                    assert_eq!(
                        clocks,
                        void.advance_scanout(at, period, cut - tick, &mut ())
                    );
                    clocks
                } else {
                    0
                };
                if clocks == 0 {
                    assert_eq!(
                        raster.tick(at, period, &mut writer),
                        void.tick(at, period, &mut ())
                    );
                    tick += 1;
                } else {
                    advanced += clocks;
                    tick += clocks;
                }
                assert_eq!(raster, void);
            }
            // Model a tied write after the previous span closes. Both the
            // line-buffer contents and pixel-width setting can change.
            for target in [&mut raster, &mut void] {
                match cut {
                    11 => target.write(0x1004, 0x12ab, u16::MAX),
                    33 => target.write(VMODE, 0x601 | mode, u16::MAX),
                    45 => target.write(0x800, 0xab74, u16::MAX),
                    _ => {}
                }
            }
        }
        assert!(!batched || advanced > 1);
        let info = raster.field_info(64 * period, false, period).unwrap();
        let digest = writer.finish_source(info, SourceId::JagTom, 0).digest();
        (raster, digest)
    }

    for mode in [0, 2, 6, 0x100] {
        for period in [3, 1 << 32] {
            let exact = capture(mode, false, period);
            assert!(exact.1.is_some());
            assert_eq!(capture(mode, true, period), exact);
        }
    }
}
