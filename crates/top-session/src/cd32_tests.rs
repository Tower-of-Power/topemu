// SPDX-License-Identifier: MPL-2.0
use super::*;
use top_core::{
    Play,
    av::{Aperture, FieldCut, FieldInfo as CaptureInfo, FrameSink, Parity, Span},
    cd32::{Launch, Standard, firmware::ROM_BYTES},
};

const LISA: SourceId = SourceId::AgaLisa;
const COLOUR: PixelCode = PixelCode::rgb888(LISA, Some([0x12, 0x34, 0x56]));
const RED: PixelCode = PixelCode::rgb888(LISA, Some([255, 0, 0]));
const BLACK: PixelCode = PixelCode::rgb888(LISA, Some([0; 3]));
const BLANK: PixelCode = PixelCode::rgb888(LISA, None);
const RGB: u32 = 0x0012_3456;

fn info(standard: VideoStandard) -> CaptureInfo {
    CaptureInfo {
        index: 19,
        complete: true,
        aperture: Aperture::FullRaster,
        standard,
        start: 5_000_000_000,
        end: 13_000_000_000,
        parity: Parity::Progressive,
        aligned: true,
        start_cut: None,
    }
}

fn software<'a>(output: &VideoOut<'a>) -> FrameRef<'a> {
    let VideoOut::Software(frame) = output else {
        panic!("a scanned field supplies a software picture");
    };
    *frame
}

fn pixel(frame: FrameRef<'_>, x: u32, y: u32) -> u32 {
    let at = (frame.pitch * y + x * 4) as usize;
    u32::from_ne_bytes(frame.pixels[at..at + 4].try_into().unwrap())
}

/// Raster number, start and period in crystals, and the codes on the wire.
/// The host window is [548, 1828) in these coordinates.
fn show<'a>(
    screen: &'a mut Screen,
    capture: CaptureInfo,
    runs: &[(u16, u64, u64, &[PixelCode])],
) -> FrameRef<'a> {
    let crystal = if capture.standard == VideoStandard::Pal {
        14_143
    } else {
        14_014
    };
    let mut lines = vec![SourceLine::default(); runs.len()];
    let mut spans = vec![SourceSpan::default(); runs.len()];
    let mut codes = vec![BLANK; runs.iter().map(|run| run.3.len()).sum()];
    let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    let mut origin = capture.start - capture.start_cut.map_or(0, |cut| cut.offset);
    let mut previous = None;
    for &(raster, start, period, samples) in runs {
        if let Some(last) = previous.filter(|&last| last != raster) {
            let long = capture.standard == VideoStandard::Ntsc && last % 2 == 0;
            origin += if long { 1824 } else { 1816 } * crystal;
        }
        writer.raster_span(
            origin,
            Span {
                raster,
                start: origin + start * crystal,
                period: period * crystal,
            },
            samples,
        );
        previous = Some(raster);
    }
    let mut field = writer.finish(capture);
    field.source = LISA;
    assert_eq!(field.info.complete, capture.complete);
    let digest = field.digest();
    let frame = software(&screen.show(&field));
    assert_eq!(field.digest(), digest);
    assert_eq!(digest.is_some(), capture.complete);
    frame
}

#[test]
fn native_dot_widths_keep_the_same_four_edges_and_aspect() {
    let mut screen = Screen::default();
    for (standard, height) in [(VideoStandard::Pal, 256), (VideoStandard::Ntsc, 200)] {
        let bottom = 44 + u16::try_from(height).unwrap();
        for (period, width) in [(4, 320), (2, 640), (1, 1280)] {
            let frame = show(
                &mut screen,
                info(standard),
                &[
                    (43, 548, 1, &[RED]),
                    (44, 548 - period, period, &[RED, COLOUR]),
                    (bottom - 1, 548, period, &[BLACK]),
                    (bottom, 12 - period, period, &[COLOUR, RED]),
                    (bottom, 548, 1, &[RED]),
                ],
            );
            assert_eq!((frame.width, frame.height), (width, height));
            assert_eq!(frame.pitch, width * 4);
            assert_eq!(frame.pixels.len(), (width * height * 4) as usize);
            assert_eq!(frame.format, PixelFormat::Xrgb8888);
            assert_eq!(frame.aspect, ASPECT);
            assert_eq!(frame.aspect.numerator, 4);
            assert_eq!(frame.aspect.denominator.get(), 3);
            assert_eq!(pixel(frame, 0, 0), RGB);
            assert_eq!(pixel(frame, 1, 0), 0);
            assert_eq!(pixel(frame, width - 1, height - 1), RGB);
            assert_eq!(pixel(frame, width - 2, height - 1), 0);
        }
    }
}

#[test]
fn a_fine_dot_in_the_next_raster_finishes_each_ntsc_row() {
    let mut screen = Screen::default();
    let frame = show(
        &mut screen,
        info(VideoStandard::Ntsc),
        &[
            (44, 548, 4, &[COLOUR]),
            (45, 0, 4, &[RED]),
            (45, 548, 4, &[COLOUR]),
            (46, 0, 4, &[COLOUR, BLACK]),
            (46, 8, 1, &[RED, BLANK, BLANK, COLOUR, RED]),
        ],
    );
    assert_eq!(frame.width, 1280);
    // The long line needs four crystals from the following raster.
    assert_eq!(pixel(frame, 1275, 0), 0);
    assert_eq!(pixel(frame, 1276, 0), 0x00FF_0000);
    assert_eq!(pixel(frame, 1279, 0), 0x00FF_0000);
    // The short line needs twelve, including a change in its last dot.
    assert_eq!(pixel(frame, 1268, 1), RGB);
    assert_eq!(pixel(frame, 1272, 1), 0);
    assert_eq!(pixel(frame, 1276, 1), 0x00FF_0000);
    assert_eq!(pixel(frame, 1277, 1), 0);
    assert_eq!(pixel(frame, 1279, 1), RGB);
    assert_eq!(pixel(frame, 0, 2), 0);
}

#[test]
fn a_short_programmed_line_can_only_borrow_until_the_lisa_reset() {
    let mut screen = Screen::default();
    let crystal = 14_143;
    let mut lines = [SourceLine::default(); 3];
    let mut spans = [SourceSpan::default(); 3];
    let mut codes = [BLANK; 12];
    let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    let capture = info(VideoStandard::Pal);
    // A counter write eight crystals into the prefix changes the raster
    // number without a new strobe. The last three dots follow the reset.
    for (raster, offset, start, dots) in [(44, 0, 548, 1), (45, 1600, 0, 2), (46, 1600, 8, 9)] {
        let origin = capture.start + offset * crystal;
        writer.raster_span(
            origin,
            Span {
                raster,
                start: origin + start * crystal,
                period: 4 * crystal,
            },
            &[COLOUR; 9][..dots],
        );
    }
    let mut field = writer.finish(capture);
    field.source = LISA;
    assert!(field.info.complete);
    assert_eq!(field.lines[1].origin, field.lines[2].origin);
    let frame = software(&screen.show(&field));
    assert_eq!(frame.width, 320);
    assert_eq!(pixel(frame, 263, 0), RGB);
    assert_eq!(pixel(frame, 265, 0), RGB);
    assert_eq!(pixel(frame, 270, 0), RGB);
    assert_eq!(pixel(frame, 271, 0), 0);
    assert_eq!(pixel(frame, 319, 0), 0);
}

#[test]
fn mixed_lines_and_a_sub_dot_change_share_whole_cells() {
    let mut screen = Screen::default();
    let capture = info(VideoStandard::Pal);
    let coarse = show(
        &mut screen,
        capture,
        &[(44, 548, 4, &[COLOUR]), (45, 552, 2, &[RED])],
    );
    assert_eq!(coarse.width, 640);
    assert_eq!(pixel(coarse, 1, 0), RGB);
    assert_eq!(pixel(coarse, 2, 0), 0);
    assert_eq!(pixel(coarse, 2, 1), 0x00FF_0000);

    let fine = show(
        &mut screen,
        capture,
        &[
            (44, 548, 4, &[COLOUR]),
            (44, 552, 2, &[RED]),
            (44, 554, 1, &[BLANK, COLOUR]),
            (45, 552, 2, &[COLOUR]),
        ],
    );
    assert_eq!(fine.width, 1280);
    for x in 0..4 {
        assert_eq!(pixel(fine, x, 0), RGB);
    }
    assert_eq!(pixel(fine, 4, 0), 0x00FF_0000);
    assert_eq!(pixel(fine, 5, 0), 0x00FF_0000);
    assert_eq!(pixel(fine, 6, 0), 0);
    assert_eq!(pixel(fine, 7, 0), RGB);
    assert_eq!(pixel(fine, 5, 1), RGB);
    assert_eq!(pixel(fine, 6, 1), 0);
}

#[test]
fn only_driven_samples_inside_the_window_set_resolution() {
    let mut screen = Screen::default();
    let capture = info(VideoStandard::Ntsc);
    let frame = show(
        &mut screen,
        capture,
        &[
            (44, 547, 1, &[RED, BLANK, BLANK]),
            (44, 552, 4, &[COLOUR]),
            (45, 3, 1, &[BLANK, RED]),
            (45, 548, 2, &[BLANK; 16]),
        ],
    );
    assert_eq!(frame.width, 320);
    assert_eq!(pixel(frame, 1, 0), RGB);
    let frame = show(&mut screen, capture, &[(44, 548, 1, &[BLACK])]);
    assert_eq!(frame.width, 1280);
    assert!(frame.pixels.iter().all(|&byte| byte == 0));
    let frame = show(&mut screen, capture, &[(44, 548, 1, &[BLANK])]);
    assert_eq!(frame.width, 320);
    assert!(frame.pixels.iter().all(|&byte| byte == 0));
}

#[test]
fn the_last_raster_replaces_the_whole_row_including_its_resolution() {
    let mut screen = Screen::default();
    let mut capture = info(VideoStandard::Pal);
    capture.aligned = false;
    let frame = show(
        &mut screen,
        capture,
        &[
            (44, 548, 1, &[RED; 20]),
            (45, 548, 4, &[COLOUR]),
            (44, 552, 4, &[COLOUR]),
        ],
    );
    assert_eq!(frame.width, 320);
    assert_eq!(pixel(frame, 0, 0), 0);
    assert_eq!(pixel(frame, 1, 0), RGB);
    assert_eq!(pixel(frame, 2, 0), 0);
    assert_eq!(pixel(frame, 0, 1), RGB);
    assert!(!frame.field.unwrap().aligned);
    let empty = show(&mut screen, capture, &[]);
    assert_eq!((empty.width, empty.height), (320, 256));
    assert!(empty.pixels.iter().all(|&byte| byte == 0));
}

#[test]
fn interlace_and_partial_cuts_survive_without_weaving_or_shifting() {
    let mut screen = Screen::default();
    for (index, parity) in [Parity::Even, Parity::Odd, Parity::Progressive]
        .into_iter()
        .enumerate()
    {
        let mut capture = info(VideoStandard::Ntsc);
        capture.index = index as u64;
        capture.parity = parity;
        if parity == Parity::Odd {
            capture.complete = false;
            capture.aligned = false;
            capture.start_cut = Some(FieldCut {
                raster: 44,
                offset: 552 * 14_014 - 1,
                line_ticks: 1824 * 14_014,
            });
        }
        let start = if capture.complete { 548 } else { 552 };
        let frame = show(&mut screen, capture, &[(44, start, 4, &[COLOUR])]);
        assert_eq!((frame.width, frame.height), (320, 200));
        assert_eq!(pixel(frame, 0, 0), if capture.complete { RGB } else { 0 });
        assert_eq!(pixel(frame, 1, 0), if capture.complete { 0 } else { RGB });
        let host = frame.field.unwrap();
        assert_eq!(host.index, capture.index);
        assert_eq!(host.start, Time::cd32(capture.start));
        assert_eq!(host.end, Time::cd32(capture.end));
        assert_eq!(host.parity, parity);
        assert_eq!(host.standard, VideoStandard::Ntsc);
        assert_eq!(host.aperture, Aperture::FullRaster);
        assert_eq!(host.complete, capture.complete);
        assert_eq!(host.aligned, capture.aligned);
        assert_eq!(host.start_cut, capture.start_cut);
    }
}

fn console(standard: Standard) -> System<Cd32> {
    let mut kickstart = vec![0; ROM_BYTES];
    kickstart[..4].copy_from_slice(&0x0010_0000_u32.to_be_bytes());
    kickstart[4..8].copy_from_slice(&0x00F8_0100_u32.to_be_bytes());

    // The CPU copies a table of words from ROM via D0. Light only the
    // first and last bits of one 320-dot plane, reused on every active
    // raster. An offset error now shows the black border at either edge.
    let mut program = Vec::new();
    let mut data = 0x0400_u16;
    let mut write = |high, low, value: u16| {
        let at = usize::from(data);
        kickstart[at..at + 2].copy_from_slice(&value.to_be_bytes());
        program.extend([0x0E79, 0x0000, 0x00F8, data]); // MOVES.W (abs.l),D0
        program.extend([0x0E79, 0x0800, high, low]); // MOVES.W D0,(abs.l)
        data += 2;
    };
    for word in 0..20 {
        let bits = match word {
            0 => 0x8000,
            19 => 1,
            _ => 0,
        };
        write(0x0010, 0x3000 + word * 2, bits);
    }
    let stop = match standard {
        Standard::Pal => 0x2CC1,
        Standard::Ntsc => 0xF4C1,
    };
    for (register, value) in [
        (0xF08E, 0x2C81), // DIWSTRT
        (0xF090, stop),   // DIWSTOP
        (0xF092, 0x0038), // DDFSTRT
        (0xF094, 0x00D0), // DDFSTOP
        (0xF0E0, 0x0010), // BPL1PTH
        (0xF0E2, 0x3000), // BPL1PTL
        (0xF108, 0xFFD8), // BPL1MOD = -40
        (0xF100, 0x1200), // BPLCON0
        (0xF182, 0x0FFF), // COLOR01
        (0xF096, 0x8300), // DMACON, bit planes and master
    ] {
        write(0x00DF, register, value);
    }
    program.extend([0x4E72, 0x2700]); // STOP #$2700
    for (dst, word) in kickstart[0x100..0x400].chunks_exact_mut(2).zip(program) {
        dst.copy_from_slice(&word.to_be_bytes());
    }
    Cd32::power_on(
        Launch {
            standard,
            kickstart: kickstart.into(),
            extended: vec![0; ROM_BYTES].into(),
        },
        NonZeroU64::MIN,
    )
    .unwrap()
}

#[test]
fn machine_fields_publish_native_evidence_and_the_host_window_together() {
    let mut video = Video::default();
    for (standard, rows, height) in [(Standard::Pal, 312, 256), (Standard::Ntsc, 262, 200)] {
        let mut system = console(standard);
        let mut recovery = system.slot();
        let opening = system.cd32_next_field_cut().unwrap();
        let (boot, output) = video.run_field(&mut system, 0, &mut recovery).unwrap();
        assert_eq!(system.cut(), opening);
        assert!(system.machine().cpu().registers.stopped);
        assert!(!boot.info.aligned);
        assert_eq!(software(&output).field.unwrap().end, opening);

        let mut saved = system.slot();
        system.save(&mut saved).unwrap();
        let (field, output) = video.run_field(&mut system, 1, &mut recovery).unwrap();
        assert_eq!(field.source, LISA);
        assert_eq!(field.lines.len(), rows);
        assert_eq!(field.codes[0], BLANK);
        let digest = field.digest().unwrap();
        let frame = software(&output);
        let host = frame.field.unwrap();
        assert_eq!(host.index, 1);
        assert!(host.aligned && host.complete);
        assert_eq!(host.start, opening);
        assert_eq!(host.end, system.cut());
        assert_eq!((frame.width, frame.height), (320, height));
        for y in [0, 1, height - 1] {
            assert_eq!(pixel(frame, 0, y), 0x00FF_FFFF);
            assert_eq!(pixel(frame, 1, y), 0);
            assert_eq!(pixel(frame, 318, y), 0);
            assert_eq!(pixel(frame, 319, y), 0x00FF_FFFF);
        }

        system.load(&mut saved).unwrap();
        let (again, output) = video.run_field(&mut system, 1, &mut recovery).unwrap();
        assert_eq!(again.digest(), Some(digest));
        assert_eq!(pixel(software(&output), 319, height - 1), 0x00FF_FFFF);

        let cut = Time::cd32(system.cut().edge + 1);
        assert_eq!(
            system.run_until(&mut Play, cut, &mut recovery),
            RunOutcome::Reached(cut)
        );
        let (partial, output) = video.run_field(&mut system, 2, &mut recovery).unwrap();
        assert_eq!(partial.digest(), None);
        let host = software(&output).field.unwrap();
        assert_eq!(host.start, cut);
        assert!(!host.complete && !host.aligned);
    }
}
