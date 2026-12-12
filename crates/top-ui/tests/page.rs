// SPDX-License-Identifier: MPL-2.0
use egui::{
    RawInput,
    epaint::{ClippedPrimitive, PaintCallback, Primitive},
};
use sha2::{Digest, Sha256};
use top_gfx::{GfxBackend, PresentRequest, ReadTarget, SurfaceConfig, Vsync, reference::Reference};
use top_ui::{Painter, install_fonts, test_page};

#[test]
fn scaled_page_with_atlas_patch_and_skipped_callback() {
    let ctx = egui::Context::default();
    install_fonts(&ctx);
    let mut painter = Painter::default();
    let mut backend = Reference::default();
    let size = [150, 105];
    backend.configure_surface(&SurfaceConfig { size }).unwrap();
    for second in [false, true] {
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(100., 70.));
        let mut input = RawInput {
            screen_rect: Some(rect),
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&input.viewport_id)
            .unwrap()
            .native_pixels_per_point = Some(1.5);
        let output = ctx.run_ui(input, |ui| test_page(ui, second));
        let scale = output.pixels_per_point;
        assert_eq!(scale.to_bits(), 1.5f32.to_bits());
        let mut primitives = ctx.tessellate(output.shapes, scale);
        assert!(
            output.textures_delta.set[&egui::TextureId::Managed(0)]
                .iter()
                .any(|d| d.pos.is_some() == second)
        );
        primitives.insert(
            0,
            ClippedPrimitive {
                clip_rect: rect,
                primitive: Primitive::Callback(PaintCallback {
                    rect,
                    callback: std::sync::Arc::new(()),
                }),
            },
        );
        let mut frame = backend.begin_frame().unwrap();
        let mut logs = Vec::new();
        painter
            .paint(
                &mut backend,
                &mut frame,
                scale,
                output.textures_delta,
                &primitives,
                |msg| logs.push(msg.to_owned()),
            )
            .unwrap();
        assert_eq!(logs, ["skipping unsupported egui paint callback"]);
        backend
            .end_frame(frame, PresentRequest { vsync: Vsync::Off })
            .unwrap();
        let mut pixels = vec![0; 150 * 105 * 4];
        backend
            .read_back(ReadTarget::Composed, &mut pixels)
            .unwrap();
        let pixel = |x: usize, y: usize| &pixels[(150 * y + x) * 4..(150 * y + x) * 4 + 4];
        for (start, end) in [(6, 32), (37, 65)] {
            assert!((start..end).any(|y| (6..120).any(|x| pixel(x, y)[0] > 160)));
        }
        // The clip runs from 15.75 to 102.75 pixels and rounds to 16..103.
        let (plain, alpha, both, additive) = (
            [20, 40, 80, 255],
            [70, 20, 40, 255],
            [70, 50, 50, 255],
            [20, 70, 90, 255],
        );
        assert_eq!(pixel(15, 78), plain);
        assert_eq!(pixel(16, 78), alpha);
        assert_eq!(pixel(60, 78), both);
        assert_eq!(pixel(102, 78), additive);
        assert_eq!(pixel(103, 78), plain);
        if second
            && cfg!(all(
                target_os = "linux",
                target_arch = "x86_64",
                target_env = "gnu"
            ))
        {
            assert_eq!(
                format!("{:x}", Sha256::digest(&pixels)),
                "a9aaad85a4d2a5c8b7029379f8e86248fefd74490e98369938c7f4e69f996f7c"
            );
        }
    }
}

/// A shell may adopt a new presenter before its first pass, as the desktop
/// does with a saved shader preset at startup. That panicked with "No fonts
/// available until first call to `Context::run()`" (review of reference 337). The
/// first pass then sends the whole atlas, and the painter draws it.
#[test]
fn a_painter_reset_before_the_first_pass_is_harmless() {
    use top_gfx::{GfxBackend, PresentRequest, SurfaceConfig, Vsync, reference::Reference};
    use top_ui::{Painter, UiBridge, UiInput};
    let bridge_input = UiInput {
        size: [64, 32],
        scale: 1.,
        time: 0.,
        focused: true,
    };
    let mut bridge = UiBridge::default();
    let mut painter = Painter::default();
    bridge.reset_device(&mut painter);
    let out = bridge.run(bridge_input, [], |ui| {
        ui.label("Ready");
    });
    let mut backend = Reference::default();
    backend
        .configure_surface(&SurfaceConfig { size: [64, 32] })
        .unwrap();
    let mut frame = backend.begin_frame().unwrap();
    painter
        .paint(
            &mut backend,
            &mut frame,
            out.pixels_per_point,
            out.textures,
            &out.meshes,
            |message| panic!("{message}"),
        )
        .unwrap();
    backend
        .end_frame(frame, PresentRequest { vsync: Vsync::Off })
        .unwrap();
    // After a pass, a reset sends the atlas again for the next one.
    bridge.reset_device(&mut painter);
}
