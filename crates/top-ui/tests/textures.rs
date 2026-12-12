// SPDX-License-Identifier: MPL-2.0
use egui::{
    Color32, ColorImage, Pos2, Rect, TextureId, TextureOptions, TexturesDelta,
    epaint::{ClippedPrimitive, ImageDelta, Mesh, Primitive},
};
use top_gfx::{GfxBackend, GfxError, ReadTarget, SurfaceConfig, reference::Reference};
use top_ui::Painter;

fn quad(id: TextureId) -> ClippedPrimitive {
    let rect = Rect::from_min_max(Pos2::ZERO, egui::pos2(4., 1.));
    let mut mesh = Mesh::with_texture(id);
    // Negative u samples outside the left edge, midway between two texels.
    let uv = egui::pos2(-0.5, 0.5);
    mesh.add_rect_with_uv(rect, Rect::from_min_max(uv, uv), Color32::WHITE);
    ClippedPrimitive {
        clip_rect: rect,
        primitive: Primitive::Mesh(mesh),
    }
}

#[test]
fn patch_changes_sampler_before_draw_and_free_happens_afterwards() {
    let mut backend = Reference::default();
    backend
        .configure_surface(&SurfaceConfig { size: [4, 1] })
        .unwrap();
    let mut painter = Painter::default();
    let id = TextureId::Managed(17);
    let shapes = [quad(id)];
    let mut frame = backend.begin_frame().unwrap();
    let mut initial = TexturesDelta::default();
    initial.push(
        id,
        ImageDelta::full(
            ColorImage::new([2, 1], vec![Color32::RED, Color32::GREEN]),
            TextureOptions::NEAREST,
        ),
    );
    painter
        .paint(&mut backend, &mut frame, 1., initial, &shapes, |_| {})
        .unwrap();
    let mut rgba = [0; 16];
    backend.read_back(ReadTarget::Composed, &mut rgba).unwrap();
    assert_eq!(rgba[..4], [255, 0, 0, 255]);

    let mut change = TexturesDelta::default();
    change.push(
        id,
        ImageDelta::partial(
            [1, 0],
            ColorImage::filled([1, 1], Color32::BLUE),
            TextureOptions::LINEAR_REPEAT,
        ),
    );
    change.free(id);
    painter
        .paint(&mut backend, &mut frame, 1., change, &shapes, |_| {})
        .unwrap();
    backend.read_back(ReadTarget::Composed, &mut rgba).unwrap();
    assert_eq!(rgba[..4], [128, 0, 128, 255]);
    assert_eq!(
        painter.paint(
            &mut backend,
            &mut frame,
            1.,
            TexturesDelta::default(),
            &shapes,
            |_| {}
        ),
        Err(GfxError::UnknownTexture)
    );
}

#[test]
fn a_frame_that_cannot_be_drawn_still_takes_its_uploads() {
    let mut backend = Reference::default();
    backend
        .configure_surface(&SurfaceConfig { size: [4, 1] })
        .unwrap();
    let mut painter = Painter::default();
    let id = TextureId::Managed(3);
    let shapes = [quad(id)];
    let mut frame = backend.begin_frame().unwrap();
    let mut initial = TexturesDelta::default();
    initial.push(
        id,
        ImageDelta::full(
            ColorImage::filled([2, 1], Color32::RED),
            TextureOptions::NEAREST,
        ),
    );
    assert_eq!(
        painter.paint(&mut backend, &mut frame, 0., initial, &shapes, |_| {}),
        Err(GfxError::InvalidFrame)
    );
    // egui sends a delta once, so the next frame draws with it.
    let none = TexturesDelta::default();
    assert_eq!(
        painter.paint(&mut backend, &mut frame, f32::NAN, none, &shapes, |_| {}),
        Err(GfxError::InvalidFrame)
    );
    let none = TexturesDelta::default();
    painter
        .paint(&mut backend, &mut frame, 1., none, &shapes, |_| {})
        .unwrap();
    let mut rgba = [0; 16];
    backend.read_back(ReadTarget::Composed, &mut rgba).unwrap();
    assert_eq!(rgba[..4], [255, 0, 0, 255]);
}
