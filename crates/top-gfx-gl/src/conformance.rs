// SPDX-License-Identifier: MPL-2.0
mod crt_beam;

use super::{EglDevice, GlBackend};
use top_gfx::{
    Filter, FrameParams, FrameRef, GfxBackend, GfxError, PresentRequest, ReadTarget, Rect,
    Rotation, Sampler, SourceRef, SurfaceConfig, SurfaceEvent, TexDesc, Vsync, Wrap,
    reference::Reference,
    scenes::{
        FILM_EXACT, FILM_ROUNDED, Loss, SURFACE_SCENE, SurfaceStep, film_scene, source_scenes,
    },
};
use top_ui::scenes::painter_device_loss;

const OFFSCREEN: PresentRequest = PresentRequest { vsync: Vsync::Off };

/// Run the same fixtures once per driver. The caller must explicitly select
/// llvmpipe or supply the Radeon render node. See the crate README.
#[test]
#[ignore = "requires a Mesa surfaceless EGL driver and an explicit driver selection"]
fn surfaceless_conformance() {
    let (mut backend, software) = conformance_device();

    let mut reference = Reference::default();
    for scene in source_scenes() {
        let src = scene.frame.as_frame();
        let stride = src.pitch as usize;
        let odd_pitch = [&src.pixels[..stride], &[0x55], &src.pixels[stride..]].concat();
        for src in [
            src,
            FrameRef {
                pitch: src.pitch + 1,
                pixels: &odd_pitch,
                ..src
            },
        ] {
            for destination in [
                scene.destination,
                Rect {
                    x: 2,
                    y: 1,
                    width: 5,
                    height: 3,
                },
            ] {
                let expected = draw_source(
                    &mut reference,
                    scene.surface,
                    destination,
                    scene.rotation,
                    src,
                );
                let actual = draw_source(
                    &mut backend,
                    scene.surface,
                    destination,
                    scene.rotation,
                    src,
                );
                compare(
                    &actual,
                    &expected,
                    1,
                    &format!("source {:?} {:?}", src.format, scene.rotation),
                );
            }
        }
    }
    // The two passes of a screen overlay (ADR-0074).
    for (film, tolerance) in [(FILM_EXACT, 0), (FILM_ROUNDED, 2)] {
        for room in [0, 89, 255] {
            let expected = film_scene(&mut reference, film, room);
            let actual = film_scene(&mut backend, film, room);
            compare(
                actual.as_flattened(),
                expected.as_flattened(),
                tolerance,
                &format!("film, room {room}"),
            );
        }
    }
    lifecycle(&mut backend);
    painter(&mut backend, &mut reference, software);
}

fn conformance_device() -> (GlBackend, bool) {
    let node = std::env::var_os("TOP_GL_RENDER_NODE");
    let software = std::env::var("LIBGL_ALWAYS_SOFTWARE").as_deref() == Ok("1");
    assert_ne!(
        node.is_some(),
        software,
        "select exactly one conformance driver"
    );
    let device = node.map_or(EglDevice::Surfaceless, |path| {
        EglDevice::RenderNode(path.into())
    });
    let backend = GlBackend::new(&device).unwrap();
    assert_renderer(&backend, software);

    (backend, software)
}

#[test]
#[ignore = "requires a Mesa surfaceless EGL driver and an explicit driver selection"]
fn shader_corpus() {
    use crate::{BuiltIn, Preset, Shader};
    use std::num::NonZeroU64;
    use top_gfx::{Blend, PixelFormat, Ratio};

    let (mut backend, _) = conformance_device();
    let red = 0xffc8_0000u32;
    let green = 0xff00_c800;
    let blue = 0xff00_00c8;
    let black = 0xff00_0000;
    let bytes: Vec<_> = [red, red, red, red, blue, black, green, black, black]
        .into_iter()
        .flat_map(u32::to_ne_bytes)
        .collect();
    let src = FrameRef {
        pixels: &bytes,
        width: 3,
        height: 3,
        pitch: 12,
        format: PixelFormat::Xrgb8888,
        aspect: Ratio {
            numerator: 1,
            denominator: NonZeroU64::MIN,
        },
        field: None,
    };
    let size = [16, 16];
    let destination = Rect {
        x: 2,
        y: 2,
        width: 12,
        height: 12,
    };
    let baseline = draw_source(&mut backend, size, destination, Rotation::R0, src);

    let (mesh, clip, verts) = shader_overlay(&mut backend);
    let pixel = |x: usize, y: usize| (y * 16 + x) * 4;
    for preset in BuiltIn::ALL {
        let mut shader = Shader::new(Preset::BuiltIn(preset));
        let mut frame = backend.begin_frame().unwrap();
        backend
            .draw_source(
                &mut frame,
                SourceRef::Software(src),
                destination,
                Some(&mut shader),
                &FrameParams::default(),
            )
            .unwrap();
        assert_eq!(shader.failure(), None, "{}", preset.name());
        backend
            .draw_mesh(
                &mut frame,
                mesh,
                &verts,
                &[0, 1, 2, 0, 2, 3],
                clip,
                Blend::Premultiplied,
            )
            .unwrap();
        backend.end_frame(frame, OFFSCREEN).unwrap();
        let image = read(&mut backend, size);
        assert_eq!(&image[..4], &[0, 0, 0, 255]);
        // The beam redistributes light even in the top-left red texel.
        // Allow one code of rounding for its float intermediate and sRGB encode.
        let (corner, x, y, expected, tolerance) = match preset {
            BuiltIn::CrtBeam => (96, 2, 4, [235, 0, 4, 255], 1),
            BuiltIn::Scanlines => (100, 2, 4, [100, 0, 0, 255], 0),
            BuiltIn::Scale2x => (100, 6, 6, [200, 0, 0, 255], 0),
            BuiltIn::Scale4x => (100, 8, 6, [200, 0, 0, 255], 0),
        };
        compare(
            &image[pixel(2, 2)..][..4],
            &[corner, 64, 0, 255],
            1,
            preset.name(),
        );
        let filtered = pixel(x, y);
        compare(&image[filtered..][..4], &expected, tolerance, preset.name());
        assert_ne!(
            &image[filtered..][..4],
            &baseline[filtered..][..4],
            "{}",
            preset.name()
        );
        println!("{}: preset rendered and blended with the UI", preset.name());
    }
}

/// ADR-0006 section 3.3: a chain that fails at draw time falls back to the
/// direct blit in that same frame and stays rejected without being rebuilt.
#[test]
#[ignore = "requires a Mesa surfaceless EGL driver and an explicit driver selection"]
fn shader_corpus_draw_failure() {
    use crate::{BuiltIn, Preset, Shader};
    use std::num::NonZeroU64;
    use top_gfx::{PixelFormat, Ratio};

    let (mut backend, _) = conformance_device();
    let bytes: Vec<_> = [0xffc8_0000u32, 0xff00_c800, 0xff00_00c8, 0xff00_0000]
        .into_iter()
        .flat_map(u32::to_ne_bytes)
        .collect();
    let src = FrameRef {
        pixels: &bytes,
        width: 2,
        height: 2,
        pitch: 8,
        format: PixelFormat::Xrgb8888,
        aspect: Ratio {
            numerator: 1,
            denominator: NonZeroU64::MIN,
        },
        field: None,
    };
    let size = [8, 8];
    let destination = Rect {
        x: 0,
        y: 0,
        width: 8,
        height: 8,
    };
    let direct = draw_source(&mut backend, size, destination, Rotation::R0, src);
    let mut shader = Shader::new(Preset::BuiltIn(BuiltIn::Scanlines));
    let draw = |backend: &mut GlBackend, shader: &mut Shader| {
        let mut frame = backend.begin_frame().unwrap();
        backend
            .draw_source(
                &mut frame,
                SourceRef::Software(src),
                destination,
                Some(shader),
                &FrameParams::default(),
            )
            .unwrap();
        backend.end_frame(frame, OFFSCREEN).unwrap();
        read(backend, size)
    };
    let filtered = draw(&mut backend, &mut shader);
    assert_eq!(shader.failure(), None);
    assert_ne!(filtered, direct, "scanlines must change the picture");

    backend.break_shader_output();
    for attempt in 0..2 {
        let image = draw(&mut backend, &mut shader);
        assert!(shader.failure().is_some(), "attempt {attempt}: no failure");
        assert_eq!(image, direct, "attempt {attempt}: direct blit");
    }
    println!("draw-time failure: {}", shader.failure().unwrap());
}

fn shader_overlay(backend: &mut GlBackend) -> (top_gfx::TexId, Rect, [top_gfx::Vertex2D; 4]) {
    let sampler = Sampler {
        min: Filter::Nearest,
        mag: Filter::Nearest,
        wrap: Wrap::Clamp,
    };
    let mesh = backend
        .tex_create(&TexDesc {
            size: [1, 1],
            sampler,
        })
        .unwrap();
    let clip = Rect {
        x: 2,
        y: 2,
        width: 1,
        height: 1,
    };
    backend
        .tex_update(mesh, Rect { x: 0, y: 0, ..clip }, &[[255; 4]], sampler)
        .unwrap();
    let verts = [[2., 2.], [3., 2.], [3., 3.], [2., 3.]].map(|pos| top_gfx::Vertex2D {
        pos,
        uv: [0.5; 2],
        color: [0, 64, 0, 128],
    });
    (mesh, clip, verts)
}

fn assert_renderer(backend: &GlBackend, software: bool) {
    let renderer = backend.renderer().unwrap();
    println!("GL_RENDERER={renderer}");
    let version = backend.gl_version();
    println!("GL_VERSION={version}");
    if std::env::var("MESA_GL_VERSION_OVERRIDE").as_deref() == Ok("3.3") {
        assert!(version.starts_with("3.3 (Core Profile)"), "{version}");
    }
    if software {
        assert!(renderer.starts_with("llvmpipe ("), "{renderer}");
    } else {
        assert!(
            renderer.contains("Radeon") && renderer.contains("radeonsi"),
            "{renderer}"
        );
    }
}

fn read(backend: &mut dyn GfxBackend, [w, h]: [u32; 2]) -> Vec<u8> {
    let mut image = vec![0; w as usize * h as usize * 4];
    assert_eq!(
        backend
            .read_back(ReadTarget::Composed, &mut image)
            .unwrap()
            .size,
        [w, h],
    );
    image
}

fn compare(actual: &[u8], expected: &[u8], tolerance: u8, scene: &str) {
    assert_eq!(actual.len(), expected.len());
    let different: Vec<_> = actual
        .iter()
        .zip(expected)
        .enumerate()
        .filter(|&(_, (&a, &b))| a.abs_diff(b) > tolerance)
        .collect();
    assert!(
        different.is_empty(),
        "{scene}: {} channels outside ±{tolerance}; first: {:?}",
        different.len(),
        different.get(..different.len().min(12))
    );
}

fn draw_source(
    backend: &mut dyn GfxBackend,
    size: [u32; 2],
    destination: Rect,
    rotation: Rotation,
    src: FrameRef<'_>,
) -> Vec<u8> {
    backend.configure_surface(&SurfaceConfig { size }).unwrap();
    let mut frame = backend.begin_frame().unwrap();
    backend
        .draw_source(
            &mut frame,
            SourceRef::Software(src),
            destination,
            None,
            &FrameParams {
                rotation,
                ..FrameParams::default()
            },
        )
        .unwrap();
    backend.end_frame(frame, OFFSCREEN).unwrap();
    read(backend, size)
}

fn lifecycle(backend: &mut GlBackend) {
    let sampler = Sampler {
        min: Filter::Nearest,
        mag: Filter::Nearest,
        wrap: Wrap::Clamp,
    };
    let texture = backend
        .tex_create(&TexDesc {
            size: [1, 1],
            sampler,
        })
        .unwrap();
    let mut lost_device = false;
    for step in SURFACE_SCENE {
        match *step {
            SurfaceStep::Configure(size) => {
                backend.configure_surface(&SurfaceConfig { size }).unwrap();
            }
            SurfaceStep::Invalidate(Loss::Surface) | SurfaceStep::Retire => {
                backend.retire_surface();
            }
            SurfaceStep::Invalidate(Loss::Device) => {
                backend.inject_reset();
                lost_device = true;
            }
            SurfaceStep::Frame(expected) => {
                let actual = backend.begin_frame().and_then(|frame| {
                    let size = frame.size;
                    backend.end_frame(frame, OFFSCREEN)?;
                    Ok(size)
                });
                assert_eq!(actual, expected);
                if let Ok(size) = actual {
                    let image = read(backend, size);
                    assert!(image.chunks_exact(4).all(|p| p == [0, 0, 0, 255]));
                    assert_eq!(
                        backend.tex_update(texture, Rect::default(), &[], sampler),
                        if lost_device {
                            Err(GfxError::UnknownTexture)
                        } else {
                            Ok(())
                        },
                    );
                }
            }
        }
    }
    assert_eq!(
        backend.read_back(ReadTarget::Composed, &mut []),
        Err(GfxError::InvalidFrame),
    );
}

fn painter(backend: &mut GlBackend, reference: &mut Reference, software: bool) {
    let expected = painter_device_loss(reference, |r| r.invalidate(Loss::Device)).unwrap();
    // Poll a simulated graphics reset at the end of a started frame. The
    // backend tears down the actual EGL context, and the scene's next
    // configure creates a new one.
    let actual = painter_device_loss(backend, |backend| {
        let frame = backend.begin_frame().unwrap();
        backend.inject_reset();
        assert_eq!(
            backend.end_frame(frame, OFFSCREEN),
            Err(SurfaceEvent::DeviceLost)
        );
        assert!(backend.renderer().is_none());
    })
    .unwrap();
    for (pass, (actual, expected)) in actual.iter().zip(&expected).enumerate() {
        compare(
            actual,
            expected,
            2,
            &format!("painter page, pass {}", pass + 1),
        );
    }
    // The context created after the loss is on the same driver.
    assert_renderer(backend, software);
}

fn dither_pattern(panes: u32, pixel_step: u32) -> top_gfx::OwnedFrame {
    let width = 32 * panes * pixel_step;
    let height = 24;
    let pixels: Vec<_> = (0..height)
        .flat_map(|y| {
            (0..width).flat_map(move |x| {
                let x = x / pixel_step;
                let pane = x / 32;
                let color: u32 = if y < 8 {
                    if (x + y) % 2 == 0 {
                        0x0020_3080 + pane * 0x0020_0000
                    } else {
                        0x00e0_d030
                    }
                } else if y < 16 {
                    if x % 2 == 0 { 0x0010_7010 } else { 0x0090_80e0 }
                } else if x % 32 == y || x % 32 >= 16 {
                    0x00ff_ffff
                } else {
                    0
                };
                color.to_ne_bytes()
            })
        })
        .collect();
    let src = FrameRef {
        pixels: &pixels,
        width,
        height,
        pitch: width * 4,
        format: top_gfx::PixelFormat::Xrgb8888,
        aspect: top_gfx::Ratio {
            numerator: 4,
            denominator: std::num::NonZeroU64::new(3).unwrap(),
        },
        field: None,
    };
    src.into()
}

/// The prepass must agree with the CPU on encoded-byte rounding, packed
/// inputs, pane boundaries, rotation, scaling and composition with a preset.
#[test]
fn dither_prepass_matches_cpu_and_feeds_the_existing_shader() {
    use crate::{BuiltIn, Preset, Shader};
    use top_gfx::dither::{Dither, Filter as DitherFilter, Mode};
    let mut backend =
        GlBackend::new(&EglDevice::Surfaceless).expect("surfaceless EGL for dither conformance");
    let mut reference = Reference::default();
    for pixel_step in [1, 4, 5] {
        for panes in [1, 2, 3] {
            let pattern = dither_pattern(panes, pixel_step);
            let src = pattern.as_frame();
            let (width, height) = (src.width, src.height);
            for mode in [Mode::Off, Mode::Blend, Mode::Smart, Mode::Off] {
                let settings = Dither {
                    mode,
                    panes,
                    pixel_steps: [pixel_step; 3],
                    ..Dither::default()
                };
                let mut cpu = DitherFilter::default();
                let filtered = cpu.apply(src, settings).unwrap();
                for rotation in [Rotation::R0, Rotation::R90] {
                    let [out_width, out_height] = if rotation == Rotation::R90 {
                        [height * 2, width * 2]
                    } else {
                        [width * 2, height * 2]
                    };
                    let size = [out_width + 5, out_height + 3];
                    let dst = Rect {
                        x: 2,
                        y: 1,
                        width: out_width,
                        height: out_height,
                    };
                    let expected = draw_source(&mut reference, size, dst, rotation, filtered);
                    backend.configure_surface(&SurfaceConfig { size }).unwrap();
                    let mut frame = backend.begin_frame().unwrap();
                    backend
                        .draw_source(
                            &mut frame,
                            SourceRef::Software(src),
                            dst,
                            None,
                            &FrameParams {
                                rotation,
                                dither: settings,
                                content: None,
                            },
                        )
                        .unwrap();
                    backend.end_frame(frame, OFFSCREEN).unwrap();
                    let mut actual = vec![0; expected.len()];
                    backend
                        .read_back(ReadTarget::Composed, &mut actual)
                        .unwrap();
                    compare(
                        &actual,
                        &expected,
                        0,
                        &format!("dither {mode:?} panes={panes} {rotation:?}"),
                    );
                }
                let size = [width * 2, height * 2];
                let dst = Rect {
                    x: 0,
                    y: 0,
                    width: size[0],
                    height: size[1],
                };
                let mut outputs = Vec::new();
                for (input, dither) in [(src, settings), (filtered, Dither::default())] {
                    let mut chain = Shader::new(Preset::BuiltIn(BuiltIn::Scanlines));
                    backend.configure_surface(&SurfaceConfig { size }).unwrap();
                    let mut frame = backend.begin_frame().unwrap();
                    backend
                        .draw_source(
                            &mut frame,
                            SourceRef::Software(input),
                            dst,
                            Some(&mut chain),
                            &FrameParams {
                                dither,
                                ..FrameParams::default()
                            },
                        )
                        .unwrap();
                    assert_eq!(chain.failure(), None);
                    backend.end_frame(frame, OFFSCREEN).unwrap();
                    let mut output = vec![0; size[0] as usize * size[1] as usize * 4];
                    backend
                        .read_back(ReadTarget::Composed, &mut output)
                        .unwrap();
                    outputs.push(output);
                }
                assert_eq!(
                    outputs[0], outputs[1],
                    "preset input {mode:?} panes={panes}"
                );
            }
        }
    }
}

#[test]
#[ignore = "host GPU timing; select TOP_GL_RENDER_NODE or LIBGL_ALWAYS_SOFTWARE"]
fn dither_gpu_frame_cost() {
    use top_gfx::dither::{Dither, Mode};
    let device = std::env::var_os("TOP_GL_RENDER_NODE").map_or(EglDevice::Surfaceless, |path| {
        EglDevice::RenderNode(path.into())
    });
    let mut backend = GlBackend::new(&device).unwrap();
    eprintln!("dither GPU renderer: {}", backend.renderer().unwrap());
    for (width, step) in [(320, 1), (1280, 4)] {
        let pixels: Vec<_> = (0..224)
            .flat_map(|y| {
                (0..width).flat_map(move |x| {
                    (if (x / step + y) % 2 == 0 {
                        0x0020_3080_u32
                    } else {
                        0x00a0_e020
                    })
                    .to_ne_bytes()
                })
            })
            .collect();
        let source = FrameRef {
            pixels: &pixels,
            width,
            height: 224,
            pitch: width * 4,
            format: top_gfx::PixelFormat::Xrgb8888,
            aspect: top_gfx::Ratio {
                numerator: 4,
                denominator: std::num::NonZeroU64::new(3).unwrap(),
            },
            field: None,
        };
        let size = [640, 448];
        backend.configure_surface(&SurfaceConfig { size }).unwrap();
        let mut readback = vec![0; 640 * 448 * 4];
        for mode in [Mode::Off, Mode::Blend, Mode::Smart] {
            let mut times = Vec::new();
            for index in 0..80 {
                let mut frame = backend.begin_frame().unwrap();
                backend
                    .draw_source(
                        &mut frame,
                        SourceRef::Software(source),
                        Rect {
                            x: 0,
                            y: 0,
                            width: 640,
                            height: 448,
                        },
                        None,
                        &FrameParams {
                            dither: Dither {
                                mode,
                                panes: 1,
                                pixel_steps: [step; 3],
                                ..Dither::default()
                            },
                            ..FrameParams::default()
                        },
                    )
                    .unwrap();
                backend.end_frame(frame, OFFSCREEN).unwrap();
                // Complete the test's offscreen work before reading its timer.
                // The readback itself is outside the measured query.
                backend
                    .read_back(ReadTarget::Composed, &mut readback)
                    .unwrap();
                if let Some(time) = backend.frame_gpu_time().filter(|_| index >= 10) {
                    times.push(time);
                }
            }
            times.sort();
            assert!(!times.is_empty());
            eprintln!(
                "dither GPU {mode:?} {width}x224 -> 640x448: median {:?}, p95 {:?} ({} samples)",
                times[times.len() / 2],
                times[times.len() * 95 / 100],
                times.len()
            );
        }
    }
}

fn bounded_pattern(count: u32, step: u32, row_step: u32) -> top_gfx::OwnedFrame {
    let width = 24 * step;
    let height = 8;
    let pixels: Vec<_> = (0..height)
        .flat_map(|y| {
            (0..width).flat_map(move |x| {
                let color: u32 =
                    if (7 * step..(7 + count) * step).contains(&x) && (1..=6).contains(&y) {
                        if (x / step + y / row_step) % 2 == 0 {
                            0x0020_3080
                        } else {
                            0x00a0_e020
                        }
                    } else {
                        0x0044_5566
                    };
                color.to_ne_bytes()
            })
        })
        .collect();
    let src = FrameRef {
        pixels: &pixels,
        width,
        height,
        pitch: width * 4,
        format: top_gfx::PixelFormat::Xrgb8888,
        aspect: top_gfx::Ratio {
            numerator: 4,
            denominator: std::num::NonZeroU64::new(3).unwrap(),
        },
        field: None,
    };
    src.into()
}

#[test]
fn bounded_dither_patches_and_invalid_layouts_keep_shader_presentation() {
    use crate::{BuiltIn, Preset, Shader};
    use top_gfx::dither::{Dither, Filter as DitherFilter, Mode};
    let mut backend = GlBackend::new(&EglDevice::Surfaceless).unwrap();
    let mut reference = Reference::default();
    for (count, step, row_step) in [(6, 1, 1), (8, 1, 1), (6, 4, 1), (8, 5, 2)] {
        let pattern = bounded_pattern(count, step, row_step);
        let src = pattern.as_frame();
        let (width, height) = (src.width, src.height);
        for settings in [
            Dither {
                mode: Mode::Smart,
                pixel_steps: [step; 3],
                row_step,
                ..Dither::default()
            },
            Dither {
                mode: Mode::Blend,
                panes: 5,
                ..Dither::default()
            },
            Dither {
                mode: Mode::Smart,
                panes: 0,
                ..Dither::default()
            },
        ] {
            let mut filter = DitherFilter::default();
            let expected = draw_source(
                &mut reference,
                [width, height],
                Rect {
                    x: 0,
                    y: 0,
                    width,
                    height,
                },
                Rotation::R0,
                filter.apply(src, settings).unwrap(),
            );
            backend
                .configure_surface(&SurfaceConfig {
                    size: [width, height],
                })
                .unwrap();
            let mut frame = backend.begin_frame().unwrap();
            backend
                .draw_source(
                    &mut frame,
                    SourceRef::Software(src),
                    Rect {
                        x: 0,
                        y: 0,
                        width,
                        height,
                    },
                    None,
                    &FrameParams {
                        dither: settings,
                        ..FrameParams::default()
                    },
                )
                .unwrap();
            backend.end_frame(frame, OFFSCREEN).unwrap();
            let actual = read(&mut backend, [width, height]);
            compare(&actual, &expected, 0, "bounded dither / layout mismatch");
        }
        // A cached compiler failure bypasses this optional pass for every frame,
        // while the requested preset still renders normally.
        backend.refuse_dither();
        for _ in 0..2 {
            let mut shader = Shader::new(Preset::BuiltIn(BuiltIn::Scanlines));
            let mut frame = backend.begin_frame().unwrap();
            backend
                .draw_source(
                    &mut frame,
                    SourceRef::Software(src),
                    Rect {
                        x: 0,
                        y: 0,
                        width,
                        height,
                    },
                    Some(&mut shader),
                    &FrameParams {
                        dither: Dither {
                            mode: Mode::Smart,
                            ..Dither::default()
                        },
                        ..FrameParams::default()
                    },
                )
                .unwrap();
            backend.end_frame(frame, OFFSCREEN).unwrap();
            assert_eq!(shader.failure(), None);
        }
        // Recreate before the next pattern, whose pass must actually execute.
        backend = GlBackend::new(&EglDevice::Surfaceless).unwrap();
    }
}
