// SPDX-License-Identifier: MPL-2.0
//! Reusable backend conformance inputs. All pixels are synthetic.
use crate::{OwnedFrame, Rect, Rotation, Scaling, SurfaceEvent, viewport};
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
    use crate::{
        FrameParams, GfxBackend, PresentRequest, ReadTarget, SourceRef, SurfaceConfig, Vsync,
        reference::Reference,
    };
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
