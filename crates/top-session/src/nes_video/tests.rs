// SPDX-License-Identifier: MPL-2.0
//! Unit tests for NES presentation palettes, `.pal` import, overscan crop,
//! PAR metadata, integer NTSC/PAL composite filtering, and `NESV` v1 invariance.

use alloc::{format, string::String, vec, vec::Vec};
use core::fmt::Write;

use sha2::{Digest, Sha256};
use top_core::{
    av::{
        Aperture, FieldInfo, FieldWriter, FrameSink, Parity, PixelCode, SourceId, SourceLine,
        SourceSpan, Span, VideoStandard,
    },
    nes::{
        DotClass, NesVideoEvidence, NesVideoMetadata, PpuRevision, carrier_phase_at_dot,
        nesv_digest,
    },
};
use top_host_api::PixelFormat;

use super::palette_data::{NTSC_V1, PAL_V1};
use super::*;

const NES_SOURCE_BITS: u32 = (SourceId::NesPpu as u32) << 24;

fn make_pixel_code(color6: u8, emphasis_rgb: u8, class: DotClass) -> PixelCode {
    let color = u32::from(color6 & 0x3f);
    let emph = u32::from(emphasis_rgb & 0x07) << 6;
    let raw = match class {
        DotClass::ActiveDriven => NES_SOURCE_BITS | emph | color,
        DotClass::BackdropDriven => NES_SOURCE_BITS | PixelCode::NES_BACKDROP | emph | color,
        DotClass::Blanking => NES_SOURCE_BITS | PixelCode::SOURCE_BLANK,
        DotClass::GrayscaleBorderPulse => {
            NES_SOURCE_BITS
                | PixelCode::NES_BACKDROP
                | PixelCode::NES_BORDER_GRAY
                | emph
                | (color & 0x30)
        }
    };
    PixelCode(raw)
}

fn sha256_hex(table: &[[u8; 3]]) -> String {
    let mut hash = Sha256::new();
    for rgb in table {
        hash.update(rgb);
    }
    let bytes: [u8; 32] = hash.finalize().into();
    let mut out = String::with_capacity(64);
    for byte in bytes {
        write!(out, "{byte:02x}").unwrap();
    }
    out
}

struct TestFieldArenas {
    lines: Vec<SourceLine>,
    spans: Vec<SourceSpan>,
    codes: Vec<PixelCode>,
}

impl TestFieldArenas {
    fn new(max_lines: usize) -> Self {
        Self {
            lines: vec![SourceLine::default(); max_lines],
            spans: vec![SourceSpan::default(); max_lines * 4],
            codes: vec![PixelCode(0); max_lines * DOTS_PER_LINE],
        }
    }
}

/// Emit a full `262`-line or `312`-line field starting at `(0, 0)` where
/// `pixel_fn(line, x)` supplies `(color6, emphasis_rgb)` for active picture
/// pixels (`line < 240`, `x = 0..256`).
fn build_full_field<'a>(
    arenas: &'a mut TestFieldArenas,
    rev: PpuRevision,
    backdrop: u8,
    mut pixel_fn: impl FnMut(u16, u16) -> (u8, u8),
) -> top_core::av::Field<'a> {
    let total_lines = rev.lines_per_frame();
    let dot_ticks = rev.dot_ticks();
    let period = u32::try_from(dot_ticks).unwrap();
    let mut writer = FieldWriter::new(&mut arenas.lines, &mut arenas.spans, &mut arenas.codes);
    let mut tick = 0u64;
    let mut row = [BLANK_CODE; DOTS_PER_LINE];

    for line in 0..total_lines {
        row.fill(BLANK_CODE);
        if line < 240 {
            let border = make_pixel_code(backdrop, 0, DotClass::BackdropDriven);
            row[0] = border;
            for x in 0..256u16 {
                let (c, e) = pixel_fn(line, x);
                row[usize::from(x) + 1] = make_pixel_code(c, e, DotClass::ActiveDriven);
            }
            for slot in &mut row[257..=267] {
                *slot = border;
            }
            row[326] = make_pixel_code(backdrop & 0x30, 0, DotClass::GrayscaleBorderPulse);
            for slot in &mut row[327..DOTS_PER_LINE] {
                *slot = border;
            }
        }
        writer.span(
            Span {
                raster: line,
                start: tick,
                period: u64::from(period),
            },
            &row,
        );
        tick += u64::from(rev.dots_per_line()) * dot_ticks;
    }

    let info = FieldInfo {
        index: 0,
        complete: true,
        aperture: Aperture::FullRaster,
        standard: rev.video_standard(),
        start: 0,
        end: tick,
        parity: Parity::Even,
        aligned: true,
        start_cut: None,
    };
    writer.finish_source(info, SourceId::NesPpu, 0)
}

/// Emit a VBlank-cut NTSC field opening at `(241, 1)` through `(261, 340)` (or `339`
/// when `short_frame` is true), then `(0, 0)..=(240, 340)` and `(241, 0)`.
fn build_vblank_cut_ntsc_field<'a>(
    arenas: &'a mut TestFieldArenas,
    short_frame: bool,
    mut pixel_fn: impl FnMut(u16, u16) -> (u8, u8),
) -> top_core::av::Field<'a> {
    let rev = PpuRevision::Rp2c02g;
    let dot_ticks = rev.dot_ticks();
    let period = u32::try_from(dot_ticks).unwrap();
    let mut writer = FieldWriter::new(&mut arenas.lines, &mut arenas.spans, &mut arenas.codes);
    let mut tick = dot_ticks; // line 241 starts at dot 1 relative to line_origin = 0
    let mut row = [BLANK_CODE; DOTS_PER_LINE];

    // Opening line 241: dots 1..=340 (340 dots).
    writer.span(
        Span {
            raster: 241,
            start: tick,
            period: u64::from(period),
        },
        &row[1..DOTS_PER_LINE],
    );
    tick += 340 * dot_ticks;

    // Lines 242..=261 (line 261 drops dot 340 when short_frame is true).
    for line in 242..=261u16 {
        let len = if short_frame && line == 261 {
            DOTS_PER_LINE - 1
        } else {
            DOTS_PER_LINE
        };
        writer.span(
            Span {
                raster: line,
                start: tick,
                period: u64::from(period),
            },
            &row[..len],
        );
        tick += u64::try_from(len).unwrap() * dot_ticks;
    }

    // Visible lines 0..=239 and post-render line 240.
    for line in 0..=240u16 {
        row.fill(BLANK_CODE);
        if line < 240 {
            let border = make_pixel_code(0x0f, 0, DotClass::BackdropDriven);
            row[0] = border;
            for x in 0..256u16 {
                let (c, e) = pixel_fn(line, x);
                row[usize::from(x) + 1] = make_pixel_code(c, e, DotClass::ActiveDriven);
            }
            for slot in &mut row[257..=267] {
                *slot = border;
            }
        }
        writer.span(
            Span {
                raster: line,
                start: tick,
                period: u64::from(period),
            },
            &row,
        );
        tick += u64::try_from(DOTS_PER_LINE).unwrap() * dot_ticks;
    }

    // Closing dot (241, 0).
    writer.span(
        Span {
            raster: 241,
            start: tick,
            period: u64::from(period),
        },
        &[BLANK_CODE],
    );
    tick += dot_ticks;

    let info = FieldInfo {
        index: 1,
        complete: true,
        aperture: Aperture::FullRaster,
        standard: VideoStandard::Ntsc,
        start: dot_ticks,
        end: tick,
        parity: if short_frame {
            Parity::Odd
        } else {
            Parity::Even
        },
        aligned: true,
        start_cut: None,
    };
    writer.finish_source(info, SourceId::NesPpu, 0)
}

#[test]
fn default_v1_palette_tables_are_pinned_and_physically_valid() {
    assert_eq!(NesPaletteVersion::V1.revision(), 1);
    assert_eq!(sha256_hex(&NTSC_V1), NTSC_V1_SHA256);
    assert_eq!(sha256_hex(&PAL_V1), PAL_V1_SHA256);
    assert_eq!(NesPaletteVersion::V1.ntsc_sha256(), NTSC_V1_SHA256);
    assert_eq!(NesPaletteVersion::V1.pal_sha256(), PAL_V1_SHA256);
    assert_ne!(NTSC_V1, PAL_V1);

    let ntsc = NesPalette::default_for_revision(PpuRevision::Rp2c02g);
    let pal = NesPalette::default_for_revision(PpuRevision::Rp2c07);
    let dendy = NesPalette::default_for_revision(PpuRevision::Ua6538);
    assert_eq!(pal, dendy);
    assert_ne!(ntsc, pal);

    for palette in [&ntsc, &pal] {
        // Pure white at $20 and $30; black at $0D, $1D, and all $xE/$xF across all emphasis banks.
        assert_eq!(palette.lookup(0x20, 0), [0xff, 0xff, 0xff]);
        assert_eq!(palette.lookup(0x30, 0), [0xff, 0xff, 0xff]);
        assert_eq!(palette.lookup(0x0d, 0), [0x00, 0x00, 0x00]);
        assert_eq!(palette.lookup(0x1d, 0), [0x00, 0x00, 0x00]);
        for emph in 0..8u8 {
            for row in 0..4u8 {
                for col in [0x0eu8, 0x0f] {
                    assert_eq!(palette.lookup((row << 4) | col, emph), [0, 0, 0]);
                }
            }
        }

        // Canonical R, G, B emphasis shifts grays toward the emphasized primary,
        // and R+G+B darkens grays neutrally.
        for base in [0x00u8, 0x10, 0x20] {
            let neutral = palette.lookup(base, 0);
            let red = palette.lookup(base, 0b001);
            let green = palette.lookup(base, 0b010);
            let blue = palette.lookup(base, 0b100);
            let all = palette.lookup(base, 0b111);
            assert!(red[0] > red[1] && red[0] > red[2]);
            assert!(green[1] > green[0] && green[1] > green[2]);
            assert!(blue[2] > blue[0] && blue[2] > blue[1]);
            assert_eq!(all[0], all[1]);
            assert_eq!(all[1], all[2]);
            assert!(all[0] < neutral[0]);
        }
    }
}

#[test]
fn pal_import_accepts_192_and_1536_bytes_and_rejects_invalid_lengths() {
    // 192-byte base .pal import: base 64 colours verbatim, emphasis 1..=7 derived deterministically.
    let mut base_pal = [200u8; PAL_BASE_BYTES];
    base_pal[0x0f * 3] = 10;
    base_pal[0x0f * 3 + 1] = 20;
    base_pal[0x0f * 3 + 2] = 30;

    let custom_192 = NesCustomPalette::from_pal_bytes(&base_pal).expect("192-byte .pal");
    assert!(!custom_192.has_explicit_emphasis());
    assert_eq!(custom_192.lookup(0x20, 0), [200, 200, 200]);
    // (200 * 191 + 128) >> 8 = 149
    assert_eq!(custom_192.lookup(0x20, 0b001), [200, 149, 149]);
    assert_eq!(custom_192.lookup(0x20, 0b010), [149, 200, 149]);
    assert_eq!(custom_192.lookup(0x20, 0b100), [149, 149, 200]);
    assert_eq!(custom_192.lookup(0x20, 0b111), [149, 149, 149]);
    // Columns $xE/$xF bypass emphasis attenuation.
    assert_eq!(custom_192.lookup(0x0f, 0b111), [10, 20, 30]);

    // 1,536-byte emphasis-expanded .pal import: all 512 entries stored verbatim.
    let mut expanded_pal = vec![0u8; PAL_EXPANDED_BYTES];
    for (slot, chunk) in expanded_pal.chunks_exact_mut(3).enumerate() {
        chunk[0] = u8::try_from(slot & 0x3f).unwrap();
        chunk[1] = u8::try_from((slot >> 6) & 0x07).unwrap();
        chunk[2] = u8::try_from((slot * 3) & 0xff).unwrap();
    }
    let custom_1536 = NesCustomPalette::from_pal_bytes(&expanded_pal).expect("1536-byte .pal");
    assert!(custom_1536.has_explicit_emphasis());
    for emph in 0..8u8 {
        for color6 in 0..64u8 {
            let slot = (usize::from(emph) << 6) | usize::from(color6);
            assert_eq!(
                custom_1536.lookup(color6, emph),
                [color6, emph, u8::try_from((slot * 3) & 0xff).unwrap()]
            );
        }
    }

    // Invalid lengths are rejected with typed NesPalError::InvalidLength.
    for bad_len in [0usize, 1, 191, 193, 384, 1_535, 1_537] {
        let bad = vec![0u8; bad_len];
        let err = NesPalette::from_pal_bytes(&bad).unwrap_err();
        assert_eq!(err, NesPalError::InvalidLength { actual: bad_len });
        assert!(format!("{err}").contains(&format!("{bad_len}")));
    }
}

#[test]
fn overscan_crop_dimensions_and_par_dar_metadata() {
    assert_eq!(NES_DEFAULT_CROP_NTSC.dimensions(), Some((256, 224)));
    assert_eq!(NES_FULL_APERTURE.dimensions(), Some((256, 240)));
    assert_eq!(
        NesOverscanCrop::for_revision(PpuRevision::Rp2c02g),
        NES_DEFAULT_CROP_NTSC
    );
    assert_eq!(
        NesOverscanCrop::for_revision(PpuRevision::Rp2c07),
        NES_FULL_APERTURE
    );
    assert_eq!(
        NesOverscanCrop::for_revision(PpuRevision::Ua6538),
        NES_FULL_APERTURE
    );
    assert_eq!(
        NesOverscanCrop {
            left: 8,
            top: 8,
            right: 8,
            bottom: 8,
        }
        .dimensions(),
        Some((240, 224))
    );

    for invalid in [
        NesOverscanCrop {
            left: 128,
            top: 0,
            right: 128,
            bottom: 0,
        },
        NesOverscanCrop {
            left: 0,
            top: 120,
            right: 0,
            bottom: 120,
        },
        NesOverscanCrop {
            left: 0,
            top: 240,
            right: 0,
            bottom: 0,
        },
    ] {
        assert!(!invalid.valid());
        assert_eq!(invalid.dimensions(), None);
    }

    // Exact ADR-0029 §5.1 PAR & DAR ratios.
    let ntsc_par = pixel_aspect_ratio(PpuRevision::Rp2c02g, NesAspectMode::NativePar);
    assert_eq!((ntsc_par.numerator, ntsc_par.denominator.get()), (8, 7));
    let dar_240 = display_aspect_ratio(256, 240, ntsc_par);
    assert_eq!((dar_240.numerator, dar_240.denominator.get()), (128, 105));
    let dar_224 = display_aspect_ratio(256, 224, ntsc_par);
    assert_eq!((dar_224.numerator, dar_224.denominator.get()), (64, 49));

    for pal_rev in [PpuRevision::Rp2c07, PpuRevision::Ua6538] {
        let pal_par = pixel_aspect_ratio(pal_rev, NesAspectMode::NativePar);
        assert_eq!(
            (pal_par.numerator, pal_par.denominator.get()),
            (2_950_000, 2_128_137)
        );
        let approx = pixel_aspect_ratio(pal_rev, NesAspectMode::Pal11By8);
        assert_eq!((approx.numerator, approx.denominator.get()), (11, 8));
        let square = pixel_aspect_ratio(pal_rev, NesAspectMode::Square);
        assert_eq!((square.numerator, square.denominator.get()), (1, 1));
    }
    let ntsc_fallback = pixel_aspect_ratio(PpuRevision::Rp2c02g, NesAspectMode::Pal11By8);
    assert_eq!(ntsc_fallback, NES_PAR_NTSC);
}

#[test]
fn ntsc_composite_filter_flat_color_and_pal_v_symmetry() {
    let mut arenas = TestFieldArenas::new(264);
    let mut presenter = NesPresenter::new();

    // 1. NTSC flat colour fidelity and phase invariance across phases 0, 4, 8.
    let settings = NesPresentationSettings {
        palette: NesPalette::default_ntsc(),
        filter: NtscFilter::Composite,
        crop: NES_FULL_APERTURE,
        aspect: NesAspectMode::NativePar,
    };
    for color6 in [0x00u8, 0x0f, 0x16, 0x20, 0x22, 0x28, 0x2a] {
        let field = build_full_field(&mut arenas, PpuRevision::Rp2c02g, color6, |_, _| {
            (color6, 0)
        });
        let expected = settings.palette.lookup(color6, 0);
        let mut samples = Vec::new();
        for phase in [0u8, 4, 8] {
            let meta = NesVideoMetadata {
                timing: PpuRevision::Rp2c02g.timing(),
                short_frame: false,
                phase_origin_mod12: phase,
                pal_v_polarity: false,
            };
            let presented = presenter.present(&field, meta, &settings).unwrap();
            let px = presented.rgb_pixels()[120 * 256 + 128];
            samples.push(px);
            for (ch, (&got, &exp)) in px.iter().zip(&expected).enumerate() {
                assert!(
                    got.abs_diff(exp) <= 1,
                    "flat colour ${color6:02x} channel {ch}: got {got}, expected {exp}"
                );
            }
        }
        assert_eq!(samples[0], samples[1]);
        assert_eq!(samples[1], samples[2]);
    }

    // 2. PAL V-polarity symmetry on flat colour regions.
    let mut pal_arenas = TestFieldArenas::new(314);
    let pal_field = build_full_field(&mut pal_arenas, PpuRevision::Rp2c07, 0x22, |_, _| {
        (0x22, 0b001)
    });
    let pal_settings = NesPresentationSettings {
        palette: NesPalette::default_pal(),
        filter: NtscFilter::Composite,
        crop: NES_FULL_APERTURE,
        aspect: NesAspectMode::NativePar,
    };
    let pal_meta = NesVideoMetadata {
        timing: PpuRevision::Rp2c07.timing(),
        short_frame: false,
        phase_origin_mod12: 0,
        pal_v_polarity: false,
    };
    let pal_presented = presenter
        .present(&pal_field, pal_meta, &pal_settings)
        .unwrap();
    let expected_pal = pal_settings.palette.lookup(0x22, 0b001);
    let line_even = pal_presented.rgb_pixels()[100 * 256 + 128];
    let line_odd = pal_presented.rgb_pixels()[101 * 256 + 128];
    assert_eq!(line_even, line_odd);
    for (&got, &exp) in line_even.iter().zip(&expected_pal) {
        assert!(got.abs_diff(exp) <= 1);
    }
}

#[test]
fn ntsc_composite_filter_phase_sensitivity_and_chroma_crosstalk() {
    let mut arenas = TestFieldArenas::new(264);
    let mut presenter = NesPresenter::new();
    let settings = NesPresentationSettings {
        palette: NesPalette::default_ntsc(),
        filter: NtscFilter::Composite,
        crop: NES_FULL_APERTURE,
        aspect: NesAspectMode::NativePar,
    };

    // Monochrome 1-pixel stripes: Off produces pure B/W; Composite produces
    // phase-dependent chroma crosstalk across phase_origin_mod12 and scanlines.
    let stripe_field = build_full_field(&mut arenas, PpuRevision::Rp2c02g, 0x0f, |_, x| {
        if (x & 1) == 0 { (0x20, 0) } else { (0x0f, 0) }
    });
    let off_settings = NesPresentationSettings {
        filter: NtscFilter::Off,
        ..settings.clone()
    };
    let meta_p0 = NesVideoMetadata {
        timing: PpuRevision::Rp2c02g.timing(),
        short_frame: false,
        phase_origin_mod12: 0,
        pal_v_polarity: false,
    };
    let off_frame = presenter
        .present(&stripe_field, meta_p0, &off_settings)
        .unwrap();
    assert!(
        off_frame.rgb_pixels()[100 * 256 + 64..100 * 256 + 80]
            .iter()
            .all(|&px| px == [0xff, 0xff, 0xff] || px == [0, 0, 0])
    );

    let comp_p0 = presenter
        .present(&stripe_field, meta_p0, &settings)
        .unwrap()
        .rgb_pixels()
        .to_vec();
    let row_y100 = &comp_p0[100 * 256 + 64..100 * 256 + 80];
    let row_y101 = &comp_p0[101 * 256 + 64..101 * 256 + 80];
    assert!(
        row_y100.iter().any(|&[r, g, b]| r != g || g != b),
        "1px monochrome stripes should exhibit NTSC chroma crosstalk"
    );
    assert_ne!(
        row_y100, row_y101,
        "adjacent scanlines must shift composite phase via carrier_phase_at_dot (+4 mod 12)"
    );

    let meta_p4 = NesVideoMetadata {
        phase_origin_mod12: 4,
        ..meta_p0
    };
    let comp_p4 = presenter
        .present(&stripe_field, meta_p4, &settings)
        .unwrap()
        .rgb_pixels()
        .to_vec();
    assert_ne!(
        &comp_p0[100 * 256 + 64..100 * 256 + 80],
        &comp_p4[100 * 256 + 64..100 * 256 + 80],
        "changing phase_origin_mod12 must shift composite demodulation"
    );
}

#[test]
fn ntsc_composite_filter_short_frame_omission_shifts_phase() {
    let mut arenas_full = TestFieldArenas::new(264);
    let mut arenas_short = TestFieldArenas::new(264);
    let mut presenter = NesPresenter::new();
    let settings = NesPresentationSettings {
        palette: NesPalette::default_ntsc(),
        filter: NtscFilter::Composite,
        crop: NES_FULL_APERTURE,
        aspect: NesAspectMode::NativePar,
    };

    let full_vbl = build_vblank_cut_ntsc_field(&mut arenas_full, false, |_, x| {
        if (x & 1) == 0 { (0x20, 0) } else { (0x0f, 0) }
    });
    let short_vbl = build_vblank_cut_ntsc_field(&mut arenas_short, true, |_, x| {
        if (x & 1) == 0 { (0x20, 0) } else { (0x0f, 0) }
    });
    let meta_full = NesVideoMetadata {
        timing: PpuRevision::Rp2c02g.timing(),
        short_frame: false,
        phase_origin_mod12: 0,
        pal_v_polarity: false,
    };
    let meta_short = NesVideoMetadata {
        short_frame: true,
        ..meta_full
    };
    // Verify carrier_phase_at_dot reflects the omitted dot on line_offset = 21 (line 0).
    assert_ne!(
        carrier_phase_at_dot(meta_full, 21, 1, 1),
        carrier_phase_at_dot(meta_short, 21, 1, 2)
    );
    let rgb_full = presenter
        .present(&full_vbl, meta_full, &settings)
        .unwrap()
        .rgb_pixels()[100 * 256 + 64..100 * 256 + 80]
        .to_vec();
    let rgb_short = presenter
        .present(&short_vbl, meta_short, &settings)
        .unwrap()
        .rgb_pixels()[100 * 256 + 64..100 * 256 + 80]
        .to_vec();
    assert_ne!(
        rgb_full, rgb_short,
        "omitted odd-frame dot must shift composite dot-crawl phase on visible lines"
    );
}

#[test]
fn presentation_formats_rgb888_rgba8888_xrgb8888_and_rejection() {
    let mut arenas = TestFieldArenas::new(264);
    let field = build_full_field(&mut arenas, PpuRevision::Rp2c02g, 0x0f, |y, x| {
        if y == 8 && x == 0 {
            (0x22, 0)
        } else {
            (0x0f, 0)
        }
    });
    let meta = NesVideoMetadata {
        timing: PpuRevision::Rp2c02g.timing(),
        short_frame: false,
        phase_origin_mod12: 0,
        pal_v_polarity: false,
    };
    let settings = NesPresentationSettings::ntsc_default();
    let mut presenter = NesPresenter::new();
    let frame = presenter.present(&field, meta, &settings).unwrap();

    assert_eq!((frame.width(), frame.height()), (256, 224));
    assert_eq!(frame.rgb888_bytes().len(), 256 * 224 * 3);
    assert_eq!(frame.xrgb8888_bytes().len(), 256 * 224 * 4);

    // Pixel (0, 0) after 8-line top crop corresponds to active line 8, x = 0 ($22).
    let expected = settings.palette.lookup(0x22, 0);
    assert_eq!(frame.rgb_pixels()[0], expected);
    assert_eq!(&frame.rgb888_bytes()[..3], &expected);
    assert_eq!(
        &frame.xrgb8888_bytes()[..4],
        &u32::from_be_bytes([0, expected[0], expected[1], expected[2]]).to_ne_bytes()
    );

    let rgba = frame.to_rgba8888();
    assert_eq!(rgba.len(), 256 * 224 * 4);
    assert_eq!(&rgba[..4], &[expected[0], expected[1], expected[2], 0xff]);

    let mut short_buf = [0u8; 8];
    assert!(!frame.write_rgba8888(&mut short_buf));

    let host_frame = frame.frame_ref(None);
    assert_eq!(host_frame.width, 256);
    assert_eq!(host_frame.height, 224);
    assert_eq!(host_frame.pitch, 256 * 4);
    assert_eq!(host_frame.format, PixelFormat::Xrgb8888);
    assert_eq!(
        (
            host_frame.aspect.numerator,
            host_frame.aspect.denominator.get()
        ),
        (64, 49)
    );

    // Invalid crop returns None.
    let bad_crop = NesPresentationSettings {
        crop: NesOverscanCrop {
            left: 200,
            top: 0,
            right: 60,
            bottom: 0,
        },
        ..settings.clone()
    };
    assert!(presenter.present(&field, meta, &bad_crop).is_none());

    // Non-NES source field returns None.
    let wrong_source = top_core::av::Field {
        source: SourceId::MegaDrive,
        ..field
    };
    assert!(presenter.present(&wrong_source, meta, &settings).is_none());
}

#[test]
fn nesv_digest_is_invariant_under_all_presentation_changes() {
    let mut arenas = TestFieldArenas::new(264);
    let field = build_full_field(&mut arenas, PpuRevision::Rp2c02g, 0x0f, |y, x| {
        let color = u8::try_from(((x / 4) + y) & 0x3f).unwrap();
        let emph = u8::try_from((y / 32) & 0x07).unwrap();
        (color, emph)
    });
    let meta = NesVideoMetadata {
        timing: PpuRevision::Rp2c02g.timing(),
        short_frame: false,
        phase_origin_mod12: 4,
        pal_v_polarity: false,
    };

    let baseline_digest = nesv_digest(&field, meta).expect("canonical NESV v1 digest");
    let baseline_evidence = NesVideoEvidence::from_field(&field, meta).expect("NESV evidence");
    assert_eq!(baseline_evidence.digest, baseline_digest);

    let mut presenter = NesPresenter::new();
    let mut present_rgb = |settings: &NesPresentationSettings| {
        let rgb = presenter
            .present(&field, meta, settings)
            .unwrap()
            .rgb888_bytes()
            .to_vec();
        assert_eq!(nesv_digest(&field, meta), Some(baseline_digest));
        rgb
    };

    let s_ntsc = NesPresentationSettings::ntsc_default();
    let rgb_ntsc = present_rgb(&s_ntsc);

    // Palette switch (NTSC -> PAL).
    let rgb_pal = present_rgb(&NesPresentationSettings {
        palette: NesPalette::default_pal(),
        ..s_ntsc.clone()
    });
    assert_ne!(rgb_ntsc, rgb_pal);

    // 192-byte .pal import.
    let mut pal192 = [0u8; PAL_BASE_BYTES];
    for (i, byte) in pal192.iter_mut().enumerate() {
        *byte = u8::try_from((i * 17 + 9) & 0xff).unwrap();
    }
    let rgb_192 = present_rgb(&NesPresentationSettings {
        palette: NesPalette::from_pal_bytes(&pal192).unwrap(),
        ..s_ntsc.clone()
    });
    assert_ne!(rgb_ntsc, rgb_192);

    // 1,536-byte .pal import.
    let mut pal1536 = vec![0u8; PAL_EXPANDED_BYTES];
    for (i, byte) in pal1536.iter_mut().enumerate() {
        *byte = u8::try_from((i * 31 + 5) & 0xff).unwrap();
    }
    let rgb_1536 = present_rgb(&NesPresentationSettings {
        palette: NesPalette::from_pal_bytes(&pal1536).unwrap(),
        ..s_ntsc.clone()
    });
    assert_ne!(rgb_192, rgb_1536);

    // Overscan crop change (256x224 -> 256x240).
    let rgb_uncropped = present_rgb(&NesPresentationSettings {
        crop: NES_FULL_APERTURE,
        ..s_ntsc.clone()
    });
    assert_eq!(rgb_uncropped.len(), 256 * 240 * 3);

    // NTSC composite filter toggle.
    let rgb_composite = present_rgb(&NesPresentationSettings {
        filter: NtscFilter::Composite,
        ..s_ntsc
    });
    assert_ne!(rgb_ntsc, rgb_composite);
    assert_eq!(
        NesVideoEvidence::from_field(&field, meta).unwrap(),
        baseline_evidence
    );
}
