// SPDX-License-Identifier: MPL-2.0
//! Full-frame comparison with the Linux llvmpipe reference for the F18
//! synthetic corner pattern. No window, SDL subsystem or user settings.

use super::*;
use std::num::NonZeroU64;
use top_gfx::{FrameParams, GfxBackend, PresentRequest, ReadTarget, SourceRef, SurfaceConfig};
#[cfg(target_os = "macos")]
use top_ui::{UiBridge, UiInput};

const SIZE: [u32; 2] = [12, 12];
const DEST: Rect = Rect {
    x: 0,
    y: 0,
    width: 12,
    height: 12,
};

fn source(pixels: &[u8]) -> FrameRef<'_> {
    FrameRef {
        pixels,
        width: 3,
        height: 3,
        pitch: 12,
        format: PixelFormat::Xrgb8888,
        aspect: Ratio {
            numerator: 1,
            denominator: NonZeroU64::MIN,
        },
        field: None,
    }
}

fn pixels() -> Vec<u8> {
    let (r, g, b, k) = (0xffc8_0000u32, 0xff00_c800, 0xff00_00c8, 0xff00_0000);
    [r, r, r, r, b, k, g, k, k]
        .into_iter()
        .flat_map(u32::to_ne_bytes)
        .collect()
}

fn render(backend: &mut GlBackend, shader: &mut Shader) -> Vec<u8> {
    backend
        .configure_surface(&SurfaceConfig { size: SIZE })
        .unwrap();
    let mut frame = backend.begin_frame().unwrap();
    backend
        .draw_source(
            &mut frame,
            SourceRef::Software(source(&pixels())),
            DEST,
            Some(shader),
            &FrameParams::default(),
        )
        .unwrap();
    assert_eq!(shader.failure(), None);
    backend
        .end_frame(frame, PresentRequest { vsync: Vsync::Off })
        .unwrap();
    let mut rgba = vec![0; 12 * 12 * 4];
    backend.read_back(ReadTarget::Composed, &mut rgba).unwrap();
    rgba
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "writes the comparison frames to TOP_F18_REFERENCE_DIR on llvmpipe"]
fn write_llvmpipe_reference() {
    let dir = std::path::PathBuf::from(std::env::var_os("TOP_F18_REFERENCE_DIR").unwrap());
    let mut backend = GlBackend::new(&top_gfx_gl::EglDevice::Surfaceless).unwrap();
    assert!(backend.renderer().unwrap().starts_with("llvmpipe"));
    for preset in BuiltIn::ALL {
        let rgba = render(&mut backend, &mut Shader::new(Preset::BuiltIn(preset)));
        std::fs::write(dir.join(preset.name()), rgba).unwrap();
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "needs native CGL hardware and the llvmpipe TOP_F18_REFERENCE_DIR"]
fn cocoa_matches_llvmpipe_and_trips_watchdog() {
    let dir = std::path::PathBuf::from(std::env::var_os("TOP_F18_REFERENCE_DIR").unwrap());
    for preset in BuiltIn::ALL {
        let binding: Arc<dyn WindowContext> = Arc::new(SdlContext(GlWindow::offscreen().unwrap()));
        let mut builds = Builds::default();
        builds.start(start_build(
            preset.name(),
            binding,
            preset,
            SIZE,
            std::convert::identity,
        ));
        let until = Instant::now() + Duration::from_secs(30);
        let prepared = loop {
            if let Some(result) = builds.poll() {
                break result.unwrap();
            }
            assert!(Instant::now() < until);
            thread::sleep(Duration::from_millis(1));
        };
        assert!(builds.finish(Duration::from_secs(1)));
        let mut screen = GlScreen::from_prepared(preset.name(), prepared, None).unwrap();
        assert_eq!(screen.build_failure(), None);
        let shader = screen
            .presenter
            .shader
            .as_mut()
            .unwrap()
            .as_any_mut()
            .downcast_mut::<Shader>()
            .unwrap();
        let image = render(&mut screen.presenter.backend, shader);
        let expected = std::fs::read(dir.join(preset.name())).unwrap();
        assert_eq!(image.len(), expected.len());
        let delta = image
            .iter()
            .zip(expected)
            .map(|(&a, b)| a.abs_diff(b))
            .max()
            .unwrap();
        eprintln!(
            "{} on {}: {} RGBA channels, max delta {delta}",
            preset.name(),
            screen.driver,
            image.len()
        );
        assert!(delta <= 1, "{}", preset.name());
        // Shorten the field, leaving real GPU measurements and the
        // production watchdog, draw and Stop decision intact.
        let mut bridge = UiBridge::default();
        let pixels = pixels();
        let draw_size = [320, 224];
        let viewport = Rect {
            x: 0,
            y: 0,
            width: draw_size[0],
            height: draw_size[1],
        };
        let mut out = vec![0; (draw_size[0] * draw_size[1] * 4) as usize];
        for field in 0..200 {
            let frame = bridge.run(
                UiInput {
                    size: draw_size,
                    scale: 1.,
                    time: 0.,
                    focused: true,
                },
                [],
                |_| {},
            );
            match screen.draw(
                draw_size,
                Some(viewport),
                frame,
                None,
                Some(source(&pixels)),
                Duration::from_nanos(1),
            ) {
                Drawn::Stop(reason) => {
                    assert!(
                        reason.contains("cannot keep up") && reason.contains("in 30 of"),
                        "{reason}"
                    );
                    eprintln!(
                        "{} after {} submitted fields: {reason}",
                        preset.name(),
                        field + 1
                    );
                    break;
                }
                Drawn::Shown { notice, .. } => assert_eq!(notice, None),
            }
            // Readback finishes this offscreen submission before the next
            // poll, equivalent to a paced desktop without depending on sleep.
            screen
                .presenter
                .backend
                .read_back(ReadTarget::Composed, &mut out)
                .unwrap();
            assert!(field < 199, "GPU watchdog did not turn the preset off");
        }
    }
}
