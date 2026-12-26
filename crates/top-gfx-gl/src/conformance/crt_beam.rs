// SPDX-License-Identifier: MPL-2.0
//! Synthetic readbacks through the same chain, offscreen target and blit as a game.

use super::{OFFSCREEN, conformance_device, read};
use crate::{BuiltIn, GlBackend, Preset, Shader};
use std::num::NonZeroU64;
use top_gfx::{
    FrameParams, FrameRef, GfxBackend, PixelFormat, Ratio, Rect, SourceRef, SurfaceConfig,
};

fn render(backend: &mut GlBackend, pixels: &[u32], width: u32, size: [u32; 2]) -> Vec<u8> {
    let bytes: Vec<_> = pixels.iter().flat_map(|p| p.to_ne_bytes()).collect();
    let src = FrameRef {
        pixels: &bytes,
        width,
        height: u32::try_from(pixels.len()).unwrap() / width,
        pitch: width * 4,
        format: PixelFormat::Xrgb8888,
        aspect: Ratio {
            numerator: 1,
            denominator: NonZeroU64::MIN,
        },
        field: None,
    };
    backend.configure_surface(&SurfaceConfig { size }).unwrap();
    let mut frame = backend.begin_frame().unwrap();
    let mut shader = Shader::new(Preset::BuiltIn(BuiltIn::CrtBeam));
    backend
        .draw_source(
            &mut frame,
            SourceRef::Software(src),
            Rect {
                x: 0,
                y: 0,
                width: size[0],
                height: size[1],
            },
            Some(&mut shader),
            &FrameParams::default(),
        )
        .unwrap();
    assert_eq!(shader.failure(), None);
    backend.end_frame(frame, OFFSCREEN).unwrap();
    let image = read(backend, size);
    assert!(image.chunks_exact(4).all(|p| p[3] == 255));
    image
}

fn linear(code: u8) -> f64 {
    let value = f64::from(code) / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

// Average one primary over all three grille phases, in linear light.
fn triplet(row: &[u8]) -> f64 {
    (linear(row[0]) + linear(row[4]) + linear(row[8])) / 3.0
}

#[test]
#[ignore = "requires a Mesa surfaceless EGL driver and an explicit driver selection"]
fn shader_corpus_crt_beam_ramp_and_grille() {
    let (mut backend, _) = conformance_device();
    let ramp: Vec<_> = (0..=255).flat_map(|i| [i * 0x0001_0101; 3]).collect();
    let image = render(&mut backend, &ramp, 768, [3072, 9]);
    let mut previous = 0.0;
    for code in 0..=255_u8 {
        let start = (usize::from(code) * 12 + 4) * 4;
        let mean = image
            .chunks_exact(3072 * 4)
            .map(|row| triplet(&row[start..]))
            .sum::<f64>()
            / 9.0;
        assert!(
            mean + 0.001 >= previous,
            "ramp reversal at {code}: {previous} to {mean}"
        );
        if code == 0 {
            assert!(mean.abs() < f64::EPSILON);
        } else {
            assert!(mean > 0.0, "black crush at {code}");
        }
        if code <= 160 {
            assert!((mean - linear(code)).abs() < 0.003, "{code}: {mean}");
        }
        previous = mean;
    }
    println!(
        "CRT Beam white retained {:.2}% of input light",
        100.0 * previous
    );
    assert!(previous > 0.84, "white retained {previous}");

    let yellow = render(&mut backend, &[0x00ff_ff00], 1, [6, 9]);
    for row in yellow.chunks_exact(24) {
        assert_eq!(&row[..12], &row[12..]);
        assert!(row[0] > row[1] && row[5] > row[4]);
        assert_eq!(row[0], row[5]);
        assert_eq!(row[1], row[4]);
        assert!(
            row.chunks_exact(4)
                .all(|p| p[2] == 0 && p[0] < 255 && p[1] < 255)
        );
    }
}

#[test]
#[ignore = "requires a Mesa surfaceless EGL driver and an explicit driver selection"]
fn shader_corpus_crt_beam_spread_and_linear_filtering() {
    let (mut backend, _) = conformance_device();
    // With unresolved stripes, halfway from black to white is 50% light.
    let edge = render(&mut backend, &[0, 0x00ff_ffff], 2, [3, 1]);
    super::compare(&edge[4..8], &[188, 188, 188, 255], 1, "linear midpoint");
    assert_eq!(&edge[..4], &[0, 0, 0, 255]);
    assert_eq!(&edge[8..], &[255; 4]);

    let mut width = |level| {
        let image = render(&mut backend, &[0, level, 0], 1, [6, 144]);
        let rows = image.chunks_exact(24).map(triplet);
        let half = rows.clone().fold(0.0, f64::max) * 0.5;
        rows.filter(|&y| y > half).count()
    };
    let dim = width(0x0030_3030);
    let bright = width(0x00ff_ffff);
    println!("CRT Beam FWHM at 48×: dim {dim}, bright {bright} pixels");
    assert!(dim > 20 && bright > dim + 10, "FWHM: {dim}, {bright}");

    // At the centre of a black texel the beam contributes nothing. Only
    // the halo reaches it from the adjacent white column.
    let edge = render(&mut backend, &[0, 0x00ff_ffff], 2, [18, 9]);
    let glow = linear(edge[(4 * 18 + 4) * 4]);
    assert!((0.005..0.025).contains(&glow), "halo: {glow}");
}

#[test]
#[ignore = "requires a Mesa surfaceless EGL driver and an explicit driver selection"]
fn shader_corpus_crt_beam_fractional_heights() {
    let (mut backend, _) = conformance_device();
    for height in [1080, 1440, 1793, 2160] {
        let image = render(&mut backend, &[0x0080_8080; 240], 1, [6, height]);
        let rows = image.chunks_exact(24).map(triplet);
        let mean = rows.clone().sum::<f64>() / f64::from(height);
        let ratio = mean / linear(128);
        println!("CRT Beam 240 to {height} rows: mid-gray energy ratio {ratio:.4}");
        assert!((ratio - 1.0).abs() < 0.01, "{height}: {mean}");

        // Check every pixel against independent subpixel quadrature.
        // Point sampling the beam at fractional scales fails here.
        let radius = 0.52 + 0.34 * linear(128).sqrt();
        for (y, actual) in (0..height).zip(rows) {
            let integral = (0..32)
                .map(|sample| {
                    let pos = (f64::from(y) + (f64::from(sample) + 0.5) / 32.0) * 240.0
                        / f64::from(height);
                    let d = (pos.fract() - 0.5).abs();
                    [d, 1.0 - d]
                        .map(|distance| {
                            let u = (distance / radius).min(1.0);
                            (1.0 - u).powi(2) * (1.0 + 2.0 * u) / radius
                        })
                        .iter()
                        .sum::<f64>()
                })
                .sum::<f64>()
                / 32.0;
            let expected = linear(128) * (0.96 * integral + 0.04);
            assert!(
                (actual - expected).abs() < 0.005,
                "{height} row {y}: {actual} vs {expected}"
            );
        }
    }
}
