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
/// The host window is [524, 1804) in these coordinates.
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
        if previous.is_some_and(|last| last != raster) {
            origin += 1816 * crystal;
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
                    (43, 524, 1, &[RED]),
                    (44, 524 - period, period, &[RED, COLOUR]),
                    (bottom - 1, 1804 - period, period, &[COLOUR, RED]),
                    (bottom, 524, 1, &[RED]),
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
fn mixed_lines_and_a_sub_dot_change_share_whole_cells() {
    let mut screen = Screen::default();
    let capture = info(VideoStandard::Pal);
    let coarse = show(
        &mut screen,
        capture,
        &[(44, 524, 4, &[COLOUR]), (45, 528, 2, &[RED])],
    );
    assert_eq!(coarse.width, 640);
    assert_eq!(pixel(coarse, 1, 0), RGB);
    assert_eq!(pixel(coarse, 2, 0), 0);
    assert_eq!(pixel(coarse, 2, 1), 0x00FF_0000);

    let fine = show(
        &mut screen,
        capture,
        &[
            (44, 524, 4, &[COLOUR]),
            (44, 528, 2, &[RED]),
            (44, 530, 1, &[BLANK, COLOUR]),
            (45, 528, 2, &[COLOUR]),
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
            (44, 523, 1, &[RED, BLANK, BLANK]),
            (44, 528, 4, &[COLOUR]),
            (44, 1803, 1, &[BLANK, RED]),
            (45, 524, 2, &[BLANK; 16]),
        ],
    );
    assert_eq!(frame.width, 320);
    assert_eq!(pixel(frame, 1, 0), RGB);
    let frame = show(&mut screen, capture, &[(44, 524, 1, &[BLACK])]);
    assert_eq!(frame.width, 1280);
    assert!(frame.pixels.iter().all(|&byte| byte == 0));
    let frame = show(&mut screen, capture, &[(44, 524, 1, &[BLANK])]);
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
            (44, 524, 1, &[RED; 20]),
            (45, 524, 4, &[COLOUR]),
            (44, 528, 4, &[COLOUR]),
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
                offset: 528 * 14_014 - 1,
                line_ticks: 1824 * 14_014,
            });
        }
        let start = if capture.complete { 524 } else { 528 };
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
    // ST COLOR00 (both byte lanes), then STOP #$2700.
    kickstart[0x100..0x10A]
        .copy_from_slice(&[0x50, 0xF9, 0x00, 0xDF, 0xF1, 0x80, 0x4E, 0x72, 0x27, 0x00]);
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
        assert_eq!(pixel(frame, 0, 0), 0x00FF_FFFF);
        assert_eq!(pixel(frame, 319, height - 1), 0x00FF_FFFF);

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
