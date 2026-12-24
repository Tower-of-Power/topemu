// SPDX-License-Identifier: MPL-2.0
use sdl3::render::WindowCanvas;

type CanvasFactory<'a> = Option<&'a dyn Fn() -> WindowCanvas>;

pub fn run(canvas: CanvasFactory<'_>) {
    padded_formats_and_quarter_turns_match_every_reference_pixel(canvas);
    every_channel_level_expands_as_the_reference_does(canvas);
    dither_matches_reference(canvas);
    a_fractional_scale_takes_the_reference_texel_or_its_neighbour(canvas);
    point_sampled_meshes_match_every_reference_pixel(canvas);
    a_film_over_the_picture_matches_the_reference(canvas);
    a_mesh_that_is_not_finite_is_refused(canvas);
    textures_outlive_a_surface_and_not_a_device(canvas);
    surface_lifecycle(canvas);
    painter_page_on_the_software_renderer(canvas);
    painter_recovers_its_atlas_after_device_loss(canvas);
}

fn backend(canvas: CanvasFactory<'_>) -> SdlBackend {
    let mut backend = SdlBackend::default();
    if let Some(canvas) = canvas {
        backend.attach_window(canvas());
        assert_eq!(backend.renderer_name(), Some("software"));
    }
    backend
}

fn reattach(backend: &mut SdlBackend, canvas: CanvasFactory<'_>) {
    if let Some(canvas) = canvas {
        assert_eq!(backend.renderer_name(), None);
        for size in [[8, 8], [0, 0]] {
            assert_eq!(
                backend.configure_surface(&SurfaceConfig { size }),
                Err(GfxError::InvalidFrame)
            );
        }
        backend.attach_window(canvas());
        assert_eq!(backend.renderer_name(), Some("software"));
    }
}

use top_gfx::{
    Blend, Filter, FrameParams, FrameRef, GfxBackend, GfxError, Loss, PixelFormat, PresentRequest,
    Ratio, ReadTarget, Rect, Rotation, Sampler, Scaling, SourceRef, SurfaceConfig, SurfaceEvent,
    TexDesc, Vertex2D, Vsync, Wrap,
    reference::Reference,
    scenes::{self, SurfaceStep},
    viewport,
};
use top_gfx_sdl::SdlBackend;
use top_ui::{Painter, install_fonts, scenes::painter_device_loss_with_reattach, test_page};

const PRESENT: PresentRequest = PresentRequest { vsync: Vsync::Off };

const QUAD: [u32; 6] = [0, 1, 2, 0, 2, 3];
fn rect(x: u32, y: u32, width: u32, height: u32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}
/// A white vertex: the texel is drawn as it is.
fn vertex(x: f32, y: f32, u: f32, v: f32) -> Vertex2D {
    Vertex2D {
        pos: [x, y],
        uv: [u, v],
        color: [255; 4],
    }
}
fn nearest(wrap: Wrap) -> Sampler {
    Sampler {
        min: Filter::Nearest,
        mag: Filter::Nearest,
        wrap,
    }
}
fn read(backend: &mut dyn GfxBackend, [width, height]: [u32; 2]) -> Vec<[u8; 4]> {
    let mut pixels = vec![[0; 4]; (width * height) as usize];
    backend
        .read_back(ReadTarget::Composed, pixels.as_flattened_mut())
        .unwrap();
    pixels
}

fn padded_formats_and_quarter_turns_match_every_reference_pixel(canvas: CanvasFactory<'_>) {
    let mut reference = Reference::default();
    let mut sdl = backend(canvas);
    for scene in scenes::source_scenes() {
        let render = |backend: &mut dyn GfxBackend| {
            backend
                .configure_surface(&SurfaceConfig {
                    size: scene.surface,
                })
                .unwrap();
            let mut frame = backend.begin_frame().unwrap();
            backend
                .draw_source(
                    &mut frame,
                    SourceRef::Software(scene.frame.as_frame()),
                    scene.destination,
                    None,
                    &FrameParams {
                        rotation: scene.rotation,
                        ..FrameParams::default()
                    },
                )
                .unwrap();
            backend.end_frame(frame, PRESENT).unwrap();
            let mut pixels = [0; 400];
            backend
                .read_back(ReadTarget::Composed, &mut pixels)
                .unwrap();
            pixels
        };
        assert_eq!(render(&mut reference), render(&mut sdl));
        assert_eq!(sdl.renderer_name(), Some("software"));
    }
}
/// The scenes above hold only the lowest and the highest level of each
/// channel. A 5- or 6-bit level becomes eight bits by repeating its top
/// bits, and SDL must agree with the reference on all of them.
fn every_channel_level_expands_as_the_reference_does(canvas: CanvasFactory<'_>) {
    for (format, shifts) in [
        (PixelFormat::Rgb1555, [10, 5, 0]),
        (PixelFormat::Rgb565, [11, 5, 0]),
    ] {
        let pixels: Vec<u8> = (0..64u16)
            .flat_map(|level| shifts.map(|shift| level << shift))
            .flat_map(u16::to_ne_bytes)
            .collect();
        let frame = FrameRef {
            pixels: &pixels,
            width: 192,
            height: 1,
            pitch: 384,
            format,
            aspect: Ratio {
                numerator: 192,
                denominator: core::num::NonZeroU64::MIN,
            },
            field: None,
        };
        let mut reference = Reference::default();
        let mut sdl = backend(canvas);
        let [expected, actual] = [&mut reference as &mut dyn GfxBackend, &mut sdl].map(|backend| {
            let size = [192, 1];
            backend.configure_surface(&SurfaceConfig { size }).unwrap();
            let mut ctx = backend.begin_frame().unwrap();
            backend
                .draw_source(
                    &mut ctx,
                    SourceRef::Software(frame),
                    rect(0, 0, 192, 1),
                    None,
                    &FrameParams::default(),
                )
                .unwrap();
            backend.end_frame(ctx, PRESENT).unwrap();
            read(backend, size)
        });
        assert_eq!(expected, actual, "{format:?}");
    }
}
/// The whole-line scale of Q25 on a 1080p target is 4 lines by 3.73
/// columns. SDL steps through the source in fixed point, so a pixel
/// whose centre is within a few thousandths of a texel edge may take
/// the texel beside the reference's. `Fit` on the same target is 4.5
/// columns: every ninth centre lies exactly on an edge, where the
/// reference takes the right-hand texel and SDL the left-hand one.
fn a_fractional_scale_takes_the_reference_texel_or_its_neighbour(canvas: CanvasFactory<'_>) {
    let aspect = Ratio {
        numerator: 4,
        denominator: const { core::num::NonZeroU64::new(3).unwrap() },
    };
    // Every texel says where it is: x in red and green, y in blue.
    let pixels: Vec<u8> = (0..224u32)
        .flat_map(|y| (0..320u32).flat_map(move |x| (x << 8 | y).to_ne_bytes()))
        .collect();
    let frame = FrameRef {
        pixels: &pixels,
        width: 320,
        height: 224,
        pitch: 1280,
        format: PixelFormat::Xrgb8888,
        aspect,
        field: None,
    };
    let target = [1920, 1080];
    for (scaling, columns, most) in [
        (Scaling::IntegerLines(224), 1194, 100),
        (Scaling::Fit, 1440, 8),
    ] {
        let destination = viewport(target, aspect, Rotation::R0, scaling);
        assert_eq!(destination.width, columns);
        let mut reference = Reference::default();
        let mut sdl = backend(canvas);
        let [expected, actual] = [&mut reference as &mut dyn GfxBackend, &mut sdl].map(|backend| {
            backend
                .configure_surface(&SurfaceConfig { size: target })
                .unwrap();
            let mut ctx = backend.begin_frame().unwrap();
            backend
                .draw_source(
                    &mut ctx,
                    SourceRef::Software(frame),
                    destination,
                    None,
                    &FrameParams::default(),
                )
                .unwrap();
            backend.end_frame(ctx, PRESENT).unwrap();
            read(backend, target)
        });
        let mut moved = 0;
        for (&[r, g, b, a], &[er, eg, eb, ea]) in actual.iter().zip(&expected) {
            let column = |r, g| i32::from(r) << 8 | i32::from(g);
            assert_eq!(a, ea);
            assert!((column(r, g) - column(er, eg)).abs() <= 1 && b.abs_diff(eb) <= 1);
            moved += u32::from([r, g, b] != [er, eg, eb]);
        }
        let area = destination.width * destination.height;
        assert!(
            moved * most <= area,
            "{scaling:?}: {moved} of {area} pixels moved"
        );
    }
}
/// Sixteen opaque texels, all different, and white vertices: nothing
/// is blended, so SDL must pick the reference's texel for every pixel.
fn point_sampled_meshes_match_every_reference_pixel(canvas: CanvasFactory<'_>) {
    const SIZE: [u32; 2] = [24, 24];
    // Three periods across the target, one of them below zero.
    let quad = [
        vertex(0., 0., -1., -1.),
        vertex(24., 0., 2., -1.),
        vertex(24., 24., 2., 2.),
        vertex(0., 24., -1., 2.),
    ];
    let triangle = [
        vertex(0., 0., -2., -1.),
        vertex(24., 0., 1., -1.),
        vertex(0., 24., -2., 2.),
    ];
    // Edges on a pixel centre, a quarter and three quarters: the
    // covered pixels are the reference's, whatever SDL truncates.
    let uneven = [
        vertex(1.5, 2.25, 0.5, 0.5),
        vertex(20.75, 2.25, 0.5, 0.5),
        vertex(20.75, 19.5, 0.5, 0.5),
        vertex(1.5, 19.5, 0.5, 0.5),
    ];
    let texels: Vec<[u8; 4]> = (0..16u8)
        .map(|i| [40 + (i % 4) * 60, 30 + (i / 4) * 70, 200 - i * 10, 255])
        .collect();
    for (first, second) in [
        (Wrap::Clamp, Wrap::Repeat),
        (Wrap::Repeat, Wrap::Mirror),
        (Wrap::Mirror, Wrap::Clamp),
    ] {
        let mut reference = Reference::default();
        let mut sdl = backend(canvas);
        let [expected, actual] = [&mut reference as &mut dyn GfxBackend, &mut sdl].map(|backend| {
            backend
                .configure_surface(&SurfaceConfig { size: SIZE })
                .unwrap();
            let sampler = nearest(first);
            let tex = backend
                .tex_create(&TexDesc {
                    size: [4, 4],
                    sampler,
                })
                .unwrap();
            backend
                .tex_update(tex, rect(0, 0, 4, 4), &texels, sampler)
                .unwrap();
            let mut images = Vec::new();
            let mut draw = |backend: &mut dyn GfxBackend, mesh: &[Vertex2D], indices| {
                let all = rect(0, 0, 24, 24);
                let mut ctx = backend.begin_frame().unwrap();
                backend
                    .draw_mesh(&mut ctx, tex, mesh, indices, all, Blend::Premultiplied)
                    .unwrap();
                backend.end_frame(ctx, PRESENT).unwrap();
                images.push(read(backend, SIZE));
            };
            draw(backend, &quad, &QUAD);
            // A patch after the first upload, then the sampler alone.
            let patch = [[255; 4], [9, 9, 9, 255]];
            backend
                .tex_update(tex, rect(1, 2, 2, 1), &patch, sampler)
                .unwrap();
            draw(backend, &quad, &QUAD);
            backend
                .tex_update(tex, Rect::default(), &[], nearest(second))
                .unwrap();
            draw(backend, &triangle, &QUAD[..3]);
            draw(backend, &uneven, &QUAD);
            images
        });
        assert!(expected[0] != expected[1] && expected[1] != expected[2]);
        assert_eq!(expected, actual, "{first:?} then {second:?}");
    }
}
/// The two passes of a screen overlay (ADR-0074).
fn a_film_over_the_picture_matches_the_reference(canvas: CanvasFactory<'_>) {
    for (film, tolerance) in [(scenes::FILM_EXACT, 0), (scenes::FILM_ROUNDED, 2)] {
        for room in [0, 89, 255] {
            let expected = scenes::film_scene(&mut Reference::default(), film, room);
            let actual = scenes::film_scene(&mut backend(canvas), film, room);
            for (a, e) in actual.iter().zip(&expected) {
                assert!(
                    a.iter().zip(e).all(|(a, e)| a.abs_diff(*e) <= tolerance),
                    "room {room}: {a:?} for {e:?}"
                );
            }
        }
    }
}
/// SDL's software renderer converts positions and texel coordinates to
/// integers in C, which is undefined for a value that is not finite.
fn a_mesh_that_is_not_finite_is_refused(canvas: CanvasFactory<'_>) {
    let mut sdl = backend(canvas);
    sdl.configure_surface(&SurfaceConfig { size: [8, 8] })
        .unwrap();
    let tex = sdl
        .tex_create(&TexDesc {
            size: [1, 1],
            sampler: nearest(Wrap::Clamp),
        })
        .unwrap();
    let mut ctx = sdl.begin_frame().unwrap();
    for broken in [
        vertex(f32::NAN, 0., 0., 0.),
        vertex(0., f32::INFINITY, 0., 0.),
        vertex(0., 0., f32::NEG_INFINITY, 0.),
        vertex(0., 0., 0., f32::NAN),
    ] {
        let mesh = [vertex(0., 0., 0., 0.), vertex(8., 0., 0., 0.), broken];
        let all = rect(0, 0, 8, 8);
        assert_eq!(
            sdl.draw_mesh(&mut ctx, tex, &mesh, &QUAD[..3], all, Blend::Premultiplied),
            Err(GfxError::InvalidFrame)
        );
    }
}
/// The trait's lifetime rules, which the painter relies on (Q29): a
/// texture survives a lost or resized surface, a lost device takes
/// every texture with it, and an id is never handed out twice.
fn textures_outlive_a_surface_and_not_a_device(canvas: CanvasFactory<'_>) {
    fn run<B: GfxBackend>(
        backend: &mut B,
        invalidate: fn(&mut B, Loss),
        reattach: impl FnOnce(&mut B),
    ) -> Vec<[u8; 4]> {
        let sampler = nearest(Wrap::Clamp);
        let quad = [
            vertex(0., 0., 0., 0.),
            vertex(8., 0., 1., 0.),
            vertex(8., 8., 1., 1.),
            vertex(0., 8., 0., 1.),
        ];
        let draw = |backend: &mut B, tex| {
            let all = rect(0, 0, 8, 8);
            let mut ctx = backend.begin_frame().unwrap();
            let drawn = backend.draw_mesh(&mut ctx, tex, &quad, &QUAD, all, Blend::Premultiplied);
            backend.end_frame(ctx, PRESENT).unwrap();
            drawn.map(|()| read(backend, [8, 8]))
        };
        let size = [8, 8];
        backend.configure_surface(&SurfaceConfig { size }).unwrap();
        let desc = TexDesc {
            size: [2, 2],
            sampler,
        };
        let tex = backend.tex_create(&desc).unwrap();
        let whole = rect(0, 0, 2, 2);
        let texels = [
            [255, 0, 0, 255],
            [0, 255, 0, 255],
            [0, 0, 255, 255],
            [255; 4],
        ];
        backend.tex_update(tex, whole, &texels, sampler).unwrap();
        let before = draw(backend, tex).unwrap();

        invalidate(backend, Loss::Surface);
        assert_eq!(backend.begin_frame().unwrap_err(), SurfaceEvent::Lost);
        backend.configure_surface(&SurfaceConfig { size }).unwrap();
        assert_eq!(draw(backend, tex).unwrap(), before);
        backend
            .configure_surface(&SurfaceConfig { size: [16, 8] })
            .unwrap();
        backend.configure_surface(&SurfaceConfig { size }).unwrap();
        backend.retire_surface();
        reattach(backend);
        backend.configure_surface(&SurfaceConfig { size }).unwrap();
        assert_eq!(draw(backend, tex).unwrap(), before);

        invalidate(backend, Loss::Device);
        assert_eq!(backend.begin_frame().unwrap_err(), SurfaceEvent::DeviceLost);
        backend.configure_surface(&SurfaceConfig { size }).unwrap();
        assert_eq!(draw(backend, tex), Err(GfxError::UnknownTexture));
        assert_eq!(
            backend.tex_update(tex, whole, &texels, sampler),
            Err(GfxError::UnknownTexture)
        );
        backend.tex_free(tex);
        // A handle the painter still holds can never name a new texture.
        let fresh = backend.tex_create(&desc).unwrap();
        assert_ne!(fresh, tex);
        backend.tex_update(fresh, whole, &texels, sampler).unwrap();
        assert_eq!(draw(backend, fresh).unwrap(), before);
        before
    }
    assert_eq!(
        run(&mut Reference::default(), Reference::invalidate, |_| {}),
        run(&mut backend(canvas), SdlBackend::invalidate, |backend| {
            reattach(backend, canvas);
        })
    );
}
fn surface_lifecycle(canvas: CanvasFactory<'_>) {
    let mut sdl = backend(canvas);
    for &step in scenes::SURFACE_SCENE {
        match step {
            SurfaceStep::Configure(size) => {
                if sdl.renderer_name().is_none() {
                    reattach(&mut sdl, canvas);
                }
                sdl.configure_surface(&SurfaceConfig { size }).unwrap();
            }
            SurfaceStep::Invalidate(loss) => sdl.invalidate(loss),
            SurfaceStep::Retire => {
                sdl.retire_surface();
            }
            SurfaceStep::Frame(expected) => assert_eq!(
                sdl.begin_frame().and_then(|frame| {
                    let size = frame.size;
                    sdl.end_frame(frame, PRESENT)?;
                    Ok(size)
                }),
                expected
            ),
        }
    }
}

fn page_is_the_reference_but_for_feathered_edges(pixels: &[[u8; 4]], expected: &[[u8; 4]]) {
    // Pixels further than `limit` levels from the reference, in `rows`.
    let beyond = |rows: std::ops::Range<usize>, limit: u8| {
        let rows = rows.start * 150..rows.end * 150;
        pixels[rows.clone()]
            .iter()
            .zip(&expected[rows])
            .filter(|(a, b)| (0..4).any(|c| a[c].abs_diff(b[c]) > limit))
            .count()
    };
    // Both lines of text sit on whole pixels, so they are the
    // reference's, to the rounding of one blend.
    assert_eq!(beyond(0..66, 2), 0, "text differs from the reference");
    // SDL's software renderer has no sub-pixel coverage: the feathered
    // edge of a rectangle is a whole pixel of the fringe colour. Nothing
    // else may differ, and no pixel by more than a fringe can: 345
    // pixels here, of at most 2.5% of the page.
    assert_eq!(beyond(0..105, 64), 0);
    let fringe = beyond(0..105, 2);
    assert!(fringe * 40 <= 150 * 105, "{fringe} pixels differ");
}
/// The scene every backend shares (frontend plan 8.1, Q29 and Q39):
/// the painter keeps its atlas across a retired surface and sends it
/// again after a lost device. Each pass is the reference's page.
fn painter_recovers_its_atlas_after_device_loss(canvas: CanvasFactory<'_>) {
    let expected = painter_device_loss_with_reattach(
        &mut Reference::default(),
        |_| {},
        |reference| {
            reference.invalidate(Loss::Device);
        },
    )
    .unwrap();
    let actual = painter_device_loss_with_reattach(
        &mut backend(canvas),
        |sdl| reattach(sdl, canvas),
        |sdl| {
            sdl.invalidate(Loss::Device);
        },
    )
    .unwrap();
    #[allow(clippy::chunks_exact_to_as_chunks)] // Shared with the Rust 1.85 gfx test.
    let pixels = |bytes: &[u8]| -> Vec<[u8; 4]> {
        let quads = bytes.chunks_exact(4);
        quads.map(|quad| quad.try_into().unwrap()).collect()
    };
    for (actual, expected) in actual.iter().zip(&expected) {
        page_is_the_reference_but_for_feathered_edges(&pixels(actual), &pixels(expected));
    }
}
fn painter_page_on_the_software_renderer(canvas: CanvasFactory<'_>) {
    let ctx = egui::Context::default();
    install_fonts(&ctx);
    let mut painter = Painter::default();
    let mut backend = backend(canvas);
    backend
        .configure_surface(&SurfaceConfig { size: [150, 105] })
        .unwrap();
    let mut reference = Reference::default();
    reference
        .configure_surface(&SurfaceConfig { size: [150, 105] })
        .unwrap();
    let mut oracle_painter = Painter::default();
    let mut previous = Vec::new();
    for second in [false, true] {
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(100., 70.),
            )),
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&input.viewport_id)
            .unwrap()
            .native_pixels_per_point = Some(1.5);
        let output = ctx.run_ui(input, |ui| test_page(ui, second));
        let scale = output.pixels_per_point;
        assert!(
            output.textures_delta.set[&egui::TextureId::Managed(0)]
                .iter()
                .any(|d| d.pos.is_some() == second)
        );
        let primitives = ctx.tessellate(output.shapes, scale);
        let mut expected_frame = reference.begin_frame().unwrap();
        oracle_painter
            .paint(
                &mut reference,
                &mut expected_frame,
                scale,
                output.textures_delta.clone(),
                &primitives,
                |msg| panic!("{msg}"),
            )
            .unwrap();
        reference.end_frame(expected_frame, PRESENT).unwrap();
        let mut expected = vec![[0u8; 4]; 150 * 105];
        reference
            .read_back(ReadTarget::Composed, expected.as_flattened_mut())
            .unwrap();
        let mut frame = backend.begin_frame().unwrap();
        painter
            .paint(
                &mut backend,
                &mut frame,
                scale,
                output.textures_delta,
                &primitives,
                |msg| panic!("{msg}"),
            )
            .unwrap();
        backend.end_frame(frame, PRESENT).unwrap();
        let mut pixels = vec![[0u8; 4]; 150 * 105];
        backend
            .read_back(ReadTarget::Composed, pixels.as_flattened_mut())
            .unwrap();
        page_is_the_reference_but_for_feathered_edges(&pixels, &expected);
        for (start, end) in [(6, 32), (37, 65)] {
            assert!((start..end).any(|y| (6..120).any(|x| pixels[y * 150 + x][0] > 160)));
            if second {
                assert_ne!(
                    &pixels[start * 150..end * 150],
                    &previous[start * 150..end * 150]
                );
            }
        }
        for (x, color) in [
            (15, [20, 40, 80, 255]),
            (16, [70, 20, 40, 255]),
            (60, [70, 50, 50, 255]),
            (102, [20, 70, 90, 255]),
            (103, [20, 40, 80, 255]),
        ] {
            let actual = pixels[78 * 150 + x];
            assert!(
                actual
                    .into_iter()
                    .zip(color)
                    .all(|(a, b)| a.abs_diff(b) <= 1),
                "pixel {x}: {actual:?} expected {color:?}"
            );
        }
        previous = pixels;
    }
}

fn dither_matches_reference(canvas: CanvasFactory<'_>) {
    use top_gfx::dither::{Dither, Mode};
    let mut device = backend(canvas);
    let mut reference = Reference::default();
    let width = 96;
    let height = 12;
    let pixels: Vec<_> = (0..height)
        .flat_map(|y| {
            (0..width).flat_map(move |x| {
                (if ((x / 4) + y) % 2 == 0 {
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
        height,
        pitch: width * 4,
        format: PixelFormat::Xrgb8888,
        aspect: Ratio {
            numerator: 4,
            denominator: std::num::NonZeroU64::new(3).unwrap(),
        },
        field: None,
    };
    for mode in [Mode::Off, Mode::Blend, Mode::Smart, Mode::Off] {
        let mut outputs = Vec::new();
        for gfx in [&mut device as &mut dyn GfxBackend, &mut reference] {
            gfx.configure_surface(&SurfaceConfig {
                size: [width * 2, height * 2],
            })
            .unwrap();
            let mut frame = gfx.begin_frame().unwrap();
            gfx.draw_source(
                &mut frame,
                SourceRef::Software(source),
                rect(0, 0, width * 2, height * 2),
                None,
                &FrameParams {
                    dither: Dither {
                        mode,
                        panes: 2,
                        pixel_steps: [4; 3],
                        ..Dither::default()
                    },
                    ..FrameParams::default()
                },
            )
            .unwrap();
            gfx.end_frame(frame, PRESENT).unwrap();
            outputs.push(read(gfx, [width * 2, height * 2]));
        }
        assert_eq!(outputs[0], outputs[1]);
    }
}
