// SPDX-License-Identifier: MPL-2.0
//! Reusable backend conformance inputs. All pixels are synthetic.
use crate::{
    Blend, Filter, FrameParams, GfxBackend, OwnedFrame, PresentRequest, ReadTarget, Rect, Rotation,
    Sampler, Scaling, SourceRef, SurfaceConfig, SurfaceEvent, TexDesc, Vertex2D, Vsync, Wrap,
    viewport,
};
use top_host_api::{FrameRef, PixelFormat, Ratio};

pub struct SourceScene {
    pub frame: OwnedFrame,
    pub surface: [u32; 2],
    pub destination: Rect,
    pub rotation: Rotation,
}
/// Three odd-width source formats, each with a padding sentinel, in every
/// orientation. Every scene fits a 3:2 display image into a square target.
pub fn source_scenes() -> impl Iterator<Item = SourceScene> {
    [
        PixelFormat::Rgb1555,
        PixelFormat::Rgb565,
        PixelFormat::Xrgb8888,
    ]
    .into_iter()
    .flat_map(|format| {
        [Rotation::R0, Rotation::R90, Rotation::R180, Rotation::R270]
            .into_iter()
            .map(move |rotation| {
                let mut pixels = Vec::new();
                for row in [[0, 1, 2], [3, 4, 5]] {
                    for index in row {
                        match format {
                            PixelFormat::Rgb1555 => pixels.extend(
                                [0x7c00u16, 0x03e0, 0x001f, 0x7fff, 0, 0x7c1f][index].to_ne_bytes(),
                            ),
                            PixelFormat::Rgb565 => pixels.extend(
                                [0xf800u16, 0x07e0, 0x001f, 0xffff, 0, 0xf81f][index].to_ne_bytes(),
                            ),
                            PixelFormat::Xrgb8888 => pixels.extend(
                                [
                                    0xabff_0000u32,
                                    0xab00_ff00,
                                    0xab00_00ff,
                                    0xabff_ffff,
                                    0xab00_0000,
                                    0xabff_00ff,
                                ][index]
                                    .to_ne_bytes(),
                            ),
                        }
                    }
                    pixels.extend([0x55; 4]);
                }
                let aspect = Ratio {
                    numerator: 3,
                    denominator: const { core::num::NonZeroU64::new(2).unwrap() },
                };
                let frame = FrameRef {
                    pixels: &pixels,
                    width: 3,
                    height: 2,
                    pitch: if format == PixelFormat::Xrgb8888 {
                        16
                    } else {
                        10
                    },
                    format,
                    aspect,
                    field: None,
                };
                let surface = [10, 10];
                SourceScene {
                    frame: frame.into(),
                    surface,
                    destination: viewport(surface, aspect, rotation, Scaling::IntegerLines(2)),
                    rotation,
                }
            })
    })
}

/// The surface of [`film_scene`].
pub const FILM_SIZE: [u32; 2] = [8, 6];
/// Sheet colours whose two passes over [`film_scene`]'s picture have no
/// fraction: every backend must give the reference's bytes. Red film, no
/// film, black film, white film.
pub const FILM_EXACT: [[u8; 4]; 4] = [[255, 0, 0, 255], [0; 4], [0, 0, 0, 255], [255; 4]];
/// Half films and in-between colours. Backends round a blend differently,
/// by at most one level in each of the two passes.
pub const FILM_ROUNDED: [[u8; 4]; 4] = [
    [128, 0, 0, 128],
    [10, 20, 30, 77],
    [200, 100, 50, 255],
    [90, 90, 90, 90],
];

/// A sheet over a picture, in the two passes of ADR-0074: the light through
/// the film with [`Blend::Multiply`], then the film lit from the front, which
/// is [`Blend::Premultiplied`] with the alpha of the vertices at zero. The
/// picture has three rows, black, the grey `0x40` and white, and the sheet has
/// one column for each of `film`, premultiplied. Returns the target's pixels.
///
/// # Panics
/// When the backend refuses a step.
pub fn film_scene(backend: &mut dyn GfxBackend, film: [[u8; 4]; 4], room: u8) -> Vec<[u8; 4]> {
    let [width, height] = FILM_SIZE;
    let all = Rect {
        x: 0,
        y: 0,
        width,
        height,
    };
    let picture: Vec<u8> = [0u32, 0x0040_4040, 0x00ff_ffff]
        .into_iter()
        .flat_map(u32::to_ne_bytes)
        .collect();
    let picture = FrameRef {
        pixels: &picture,
        width: 1,
        height: 3,
        pitch: 4,
        format: PixelFormat::Xrgb8888,
        aspect: Ratio {
            numerator: 4,
            denominator: const { core::num::NonZeroU64::new(3).unwrap() },
        },
        field: None,
    };
    let sampler = Sampler {
        min: Filter::Nearest,
        mag: Filter::Nearest,
        wrap: Wrap::Clamp,
    };
    backend
        .configure_surface(&SurfaceConfig { size: FILM_SIZE })
        .unwrap();
    let sheet = backend
        .tex_create(&TexDesc {
            size: [4, 1],
            sampler,
        })
        .unwrap();
    let texels = Rect {
        width: 4,
        height: 1,
        ..all
    };
    backend.tex_update(sheet, texels, &film, sampler).unwrap();
    let mut frame = backend.begin_frame().unwrap();
    backend
        .draw_source(
            &mut frame,
            SourceRef::Software(picture),
            all,
            None,
            &FrameParams::default(),
        )
        .unwrap();
    for (blend, color) in [
        (Blend::Multiply, [255; 4]),
        (Blend::Premultiplied, [room, room, room, 0]),
    ] {
        let corners = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]].map(|uv: [f32; 2]| Vertex2D {
            pos: [uv[0] * 8., uv[1] * 6.],
            uv,
            color,
        });
        backend
            .draw_mesh(&mut frame, sheet, &corners, &[0, 1, 2, 0, 2, 3], all, blend)
            .unwrap();
    }
    backend
        .end_frame(frame, PresentRequest { vsync: Vsync::Off })
        .unwrap();
    let mut pixels = vec![[0; 4]; (width * height) as usize];
    backend
        .read_back(ReadTarget::Composed, pixels.as_flattened_mut())
        .unwrap();
    backend.tex_free(sheet);
    pixels
}

pub use crate::Loss;

#[derive(Clone, Copy, Debug)]
pub enum SurfaceStep {
    Configure([u32; 2]),
    Invalidate(Loss),
    Retire,
    Frame(Result<[u32; 2], SurfaceEvent>),
}

/// A backend harness injects invalidations using its own device/surface
/// mechanism and checks the next frame boundary against this sequence.
pub const SURFACE_SCENE: &[SurfaceStep] = &{
    use SurfaceStep::{Configure, Frame, Invalidate, Retire};
    [
        Configure([12, 15]),
        Frame(Ok([12, 15])),
        Configure([0, 0]),
        Frame(Err(SurfaceEvent::Occluded)),
        Configure([20, 10]),
        Frame(Ok([20, 10])),
        Invalidate(Loss::Surface),
        Frame(Err(SurfaceEvent::Lost)),
        Configure([20, 10]),
        Frame(Ok([20, 10])),
        Invalidate(Loss::Device),
        Frame(Err(SurfaceEvent::DeviceLost)),
        Configure([8, 8]),
        Frame(Ok([8, 8])),
        Retire,
        Frame(Err(SurfaceEvent::Lost)),
    ]
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reference::Reference;

    /// ADR-0074: black shows the sheet at the room light, white shows it at
    /// full colour, and no film changes nothing.
    #[test]
    fn a_film_tints_the_light_and_is_lit_by_the_room() {
        let pixels = film_scene(&mut Reference::default(), FILM_EXACT, 89);
        let at = |column: usize, row: usize| pixels[row * 2 * 8 + column * 2];
        let expected = [
            [[89, 0, 0], [0; 3], [0; 3], [89; 3]],
            [[64 + 89, 0, 0], [64; 3], [0; 3], [64 + 89; 3]],
            [[255, 0, 0], [255; 3], [0; 3], [255; 3]],
        ];
        for (row, colors) in expected.into_iter().enumerate() {
            for (column, [r, g, b]) in colors.into_iter().enumerate() {
                assert_eq!(at(column, row), [r, g, b, 255], "column {column} row {row}");
            }
        }
        // Without room light the sheet is a plain filter.
        let dark = film_scene(&mut Reference::default(), FILM_EXACT, 0);
        assert_eq!(dark[0], [0, 0, 0, 255]);
        assert_eq!(dark[2 * 8], [64, 0, 0, 255]);
        // Half a red film over white: all of the red, half of the rest.
        let half = film_scene(&mut Reference::default(), FILM_ROUNDED, 0);
        assert_eq!(half[4 * 8], [255, 127, 127, 255]);
    }
    #[test]
    fn padded_formats_orient_the_same_six_pixels() {
        let mut backend = Reference::default();
        for scene in source_scenes() {
            backend
                .configure_surface(&SurfaceConfig {
                    size: scene.surface,
                })
                .unwrap();
            let mut ctx = backend.begin_frame().unwrap();
            backend
                .draw_source(
                    &mut ctx,
                    SourceRef::Software(scene.frame.as_frame()),
                    scene.destination,
                    None,
                    &FrameParams {
                        rotation: scene.rotation,
                        ..FrameParams::default()
                    },
                )
                .unwrap();
            backend
                .end_frame(ctx, PresentRequest { vsync: Vsync::Off })
                .unwrap();
            let mut pixels = [[0; 4]; 100];
            backend
                .read_back(ReadTarget::Composed, pixels.as_flattened_mut())
                .unwrap();
            let red = [255, 0, 0, 255];
            let green = [0, 255, 0, 255];
            let blue = [0, 0, 255, 255];
            let white = [255; 4];
            let black = [0, 0, 0, 255];
            let magenta = [255, 0, 255, 255];
            let expected = match scene.rotation {
                Rotation::R0 => [red, green, blue, white, black, magenta],
                // A quarter turn counter-clockwise puts the source's top-right
                // pixel, blue, at the top-left.
                Rotation::R90 => [blue, magenta, green, black, red, white],
                Rotation::R180 => [magenta, black, white, blue, green, red],
                Rotation::R270 => [white, red, black, green, magenta, blue],
            };
            let rect = scene.destination;
            for y in 0..10 {
                for x in 0..10 {
                    let color = if (rect.x..rect.x + rect.width).contains(&x)
                        && (rect.y..rect.y + rect.height).contains(&y)
                    {
                        expected
                            [(((y - rect.y) / 3) * (rect.width / 3) + (x - rect.x) / 3) as usize]
                    } else {
                        black
                    };
                    assert_eq!(pixels[(y * 10 + x) as usize], color);
                }
            }
        }
    }
    #[test]
    fn surface_lifecycle() {
        let mut backend = Reference::default();
        for step in SURFACE_SCENE {
            match *step {
                SurfaceStep::Configure(size) => {
                    backend.configure_surface(&SurfaceConfig { size }).unwrap();
                }
                SurfaceStep::Invalidate(loss) => backend.invalidate(loss),
                SurfaceStep::Retire => {
                    backend.retire_surface();
                }
                SurfaceStep::Frame(expected) => {
                    let actual = backend.begin_frame().and_then(|frame| {
                        let size = frame.size;
                        backend.end_frame(frame, PresentRequest { vsync: Vsync::Off })?;
                        Ok(size)
                    });
                    assert_eq!(actual, expected);
                }
            }
        }
    }
}
