// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::{UiBridge, UiEvent, UiInput};
use top_gfx::{
    FrameParams, GfxBackend, PresentRequest, ReadTarget, SourceRef, SurfaceConfig, Vsync,
};
use top_host_api::{
    Aperture, FieldInfo, FrameRef, PalettePixels, Parity, PixelFormat, Ratio, Time, VideoStandard,
};

fn info() -> FieldInfo {
    FieldInfo {
        index: 4,
        start: Time::md(10),
        end: Time::md(20),
        parity: Parity::Odd,
        aligned: true,
        start_cut: None,
        complete: true,
        standard: VideoStandard::Ntsc,
        aperture: Aperture::FullRaster,
    }
}
fn scene() -> (Vec<u8>, PalettePixels, Vec<u8>) {
    let mut cram = vec![0; 128];
    for i in 0..64 {
        cram[i * 2..i * 2 + 2].copy_from_slice(
            &decode::encode([(i & 7) as u8, ((i >> 2) & 7) as u8, ((i >> 3) & 7) as u8])
                .to_be_bytes(),
        );
    }
    for i in [1, 17] {
        cram[i * 2..i * 2 + 2].copy_from_slice(&0x6a4_u16.to_be_bytes());
    }
    let mut pixels = Vec::new();
    let mut dots = Vec::new();
    for y in 0..224 {
        for x in 0..320 {
            let index = if x < 8 {
                0
            } else if x < 160 {
                1
            } else {
                17
            };
            let gain = y / 75;
            dots.push(512 | index as u16 | (gain as u16) << 6 | if x < 8 { 256 } else { 0 });
            let [r, g, b] = decode::rgb(decode::be_word(&cram, index * 2), gain);
            pixels.extend_from_slice(&u32::from_be_bytes([0, r, g, b]).to_ne_bytes());
        }
    }
    (
        pixels,
        PalettePixels {
            width: 320,
            height: 224,
            field: info(),
            dots,
        },
        cram,
    )
}
fn frame<'a>(pixels: &'a [u8], info: &'a FieldInfo) -> FrameRef<'a> {
    FrameRef {
        pixels,
        width: 320,
        height: 224,
        pitch: 1280,
        format: PixelFormat::Xrgb8888,
        aspect: Ratio {
            numerator: 4,
            denominator: core::num::NonZeroU64::new(3).unwrap(),
        },
        field: Some(info),
    }
}
struct Harness {
    viewers: Viewers,
    bridge: UiBridge,
    painter: crate::Painter,
    backend: top_gfx::reference::Reference,
    tick: u32,
}
impl Harness {
    fn new(cram: Vec<u8>) -> Self {
        let viewers = Viewers::default();
        {
            let mut s = viewers.capture.0.lock().unwrap();
            s.available = true;
            s.revision = 1;
            s.cram = cram;
            s.registers[1] = 4;
        }
        let mut h = Self {
            viewers,
            bridge: UiBridge::default(),
            painter: crate::Painter::default(),
            backend: top_gfx::reference::Reference::default(),
            tick: 0,
        };
        h.viewers.open(Viewer::Palette);
        h.viewers.set_capture_ready(true);
        h.viewers.set_status(false, true, true);
        h
    }
    fn pass(
        &mut self,
        scale: u32,
        pixels: &[u8],
        attribution: &PalettePixels,
        events: Vec<UiEvent>,
        name: Option<&str>,
    ) -> crate::accesskit::TreeUpdate {
        self.tick += 1;
        let size = [1280 * scale, 800 * scale];
        let picture = top_gfx::Rect {
            x: 300 * scale,
            y: 60 * scale,
            width: 960 * scale,
            height: 672 * scale,
        };
        let info = info();
        let source = frame(pixels, &info);
        let ui_frame = self.bridge.run(
            UiInput {
                size,
                scale: scale as f32,
                time: f64::from(self.tick) / 60.,
                focused: true,
            },
            events,
            |ui| {
                self.viewers.pick_picture(
                    ui,
                    Some((picture, top_gfx::Rotation::R0)),
                    Some(attribution),
                    true,
                );
                self.viewers.show(ui);
            },
        );
        self.backend
            .configure_surface(&SurfaceConfig { size })
            .unwrap();
        let mut target = self.backend.begin_frame().unwrap();
        let preview = self.viewers.preview_frame(source, Some(attribution));
        if name.is_some() {
            self.backend
                .draw_source(
                    &mut target,
                    SourceRef::Software(
                        preview
                            .as_ref()
                            .map_or(source, top_gfx::OwnedFrame::as_frame),
                    ),
                    picture,
                    None,
                    &FrameParams::default(),
                )
                .unwrap();
        }
        self.painter
            .paint(
                &mut self.backend,
                &mut target,
                ui_frame.pixels_per_point,
                ui_frame.textures,
                if name.is_some() {
                    &ui_frame.meshes
                } else {
                    &[]
                },
                |e| panic!("{e}"),
            )
            .unwrap();
        self.backend
            .end_frame(target, PresentRequest { vsync: Vsync::Off })
            .unwrap();
        if let Some(name) = name
            && let Some(dir) = std::env::var_os("TOP_UI_DUMP")
        {
            let mut rgba = vec![0; (size[0] * size[1] * 4) as usize];
            self.backend
                .read_back(ReadTarget::Composed, &mut rgba)
                .unwrap();
            let image =
                ColorImage::from_rgba_unmultiplied([size[0] as usize, size[1] as usize], &rgba);
            std::fs::write(
                std::path::Path::new(&dir).join(format!("{name}.png")),
                png(&image).unwrap(),
            )
            .unwrap();
        }
        ui_frame.accessibility.unwrap()
    }
}

#[test]
fn screen_picker_uses_exact_entry_at_one_and_two_pixels_per_point() {
    let (pixels, attribution, cram) = scene();
    for scale in [1, 2] {
        let mut h = Harness::new(cram.clone());
        h.pass(scale, &pixels, &attribution, vec![], None);
        h.pass(scale, &pixels, &attribution, vec![], None);
        let position = [1030. * scale as f32, 420. * scale as f32];
        h.pass(
            scale,
            &pixels,
            &attribution,
            vec![UiEvent::PointerMoved(position)],
            None,
        );
        for _ in 0..8 {
            h.pass(scale, &pixels, &attribution, vec![], None);
        }
        let hover = h.pass(
            scale,
            &pixels,
            &attribution,
            vec![UiEvent::PointerMoved(position)],
            (scale == 1).then_some("hover-tooltip"),
        );
        assert!(
            hover
                .nodes
                .iter()
                .any(|(_, n)| n.label().or(n.value()) == Some("Line 1 · entry 1 · $6A4 (shadow)"))
        );
        let click = |pressed| UiEvent::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        h.pass(
            scale,
            &pixels,
            &attribution,
            vec![click(true), click(false)],
            None,
        );
        let selected = h.pass(
            scale,
            &pixels,
            &attribution,
            vec![],
            (scale == 1).then_some("selected-editor"),
        );
        assert_eq!(h.viewers.picker.unwrap().index, 17);
        let slider = selected
            .nodes
            .iter()
            .find(|(_, n)| n.role() == crate::accesskit::Role::Slider && n.label() == Some("R"))
            .unwrap()
            .0;
        let edit = UiEvent::Accessibility(crate::accesskit::ActionRequest {
            action: crate::accesskit::Action::SetValue,
            target_node: slider,
            target_tree: crate::accesskit::TreeId::ROOT,
            data: Some(crate::accesskit::ActionData::NumericValue(7.)),
        });
        h.pass(scale, &pixels, &attribution, vec![edit], None);
        h.pass(
            scale,
            &pixels,
            &attribution,
            vec![],
            (scale == 1).then_some("paused-preview"),
        );
        assert_eq!(h.viewers.preview[17], Some(0x6ae));
        assert!(h.viewers.picking_screen());
        h.viewers.pick_screen = false;
        assert!(!h.viewers.picking_screen());
        h.viewers.close_all();
        assert!(!h.viewers.palette_open());
        assert!(!h.viewers.picking_screen());
    }
}

#[test]
fn paused_preview_recolours_only_the_exact_entry_and_all_gains_then_clears() {
    let (pixels, attribution, cram) = scene();
    let mut harness = Harness::new(cram);
    let info = info();
    let source = frame(&pixels, &info);
    harness.viewers.preview[17] = Some(0xeee);
    let preview = harness
        .viewers
        .preview_frame(source, Some(&attribution))
        .unwrap();
    let shown = preview.as_frame();
    for y in 0..224 {
        for x in 0..320 {
            let pixel = attribution.at(x, y).unwrap();
            let at = (y * 1280 + x * 4) as usize;
            if pixel.index == 17 {
                let [r, g, b] = decode::rgb(0xeee, usize::from(pixel.gain));
                assert_eq!(
                    &shown.pixels[at..at + 4],
                    &u32::from_be_bytes([0, r, g, b]).to_ne_bytes()
                );
            } else {
                assert_eq!(&shown.pixels[at..at + 4], &pixels[at..at + 4]);
            }
        }
    }
    assert_eq!(source.pixels, pixels);
    harness.viewers.clear_preview(); // Desktop calls this before every Continue/Step.
    assert!(
        harness
            .viewers
            .preview_frame(source, Some(&attribution))
            .is_none()
    );
    harness.viewers.preview[17] = Some(0xeee);
    harness.viewers.set_status(true, false, true);
    assert!(
        harness
            .viewers
            .preview_frame(source, Some(&attribution))
            .is_none()
    );
}

#[test]
fn reopening_and_switching_editors_preserves_previews_but_reverts_to_frozen_cram() {
    let (pixels, attribution, cram) = scene();
    let mut h = Harness::new(cram);
    h.pass(1, &pixels, &attribution, vec![], None);
    h.viewers.preview[1] = Some(0xeee);
    h.viewers.preview[17] = Some(0x6ae);
    // Both entry paths use this opening method: screen picking and swatches.
    h.viewers.open_palette_entry(1, 0x6a4, false, Rect::NOTHING);
    assert_eq!(h.viewers.picker.unwrap().original, 0x6a4);
    assert_eq!(decode::encode(h.viewers.picker.unwrap().channels), 0xeee);
    h.viewers.picker = None; // Done, with a paused preview still visible.
    h.viewers
        .open_palette_entry(17, 0x6a4, false, Rect::NOTHING);
    assert_eq!(h.viewers.preview[1], Some(0xeee));
    assert_eq!(h.viewers.picker.unwrap().original, 0x6a4);
    assert_eq!(decode::encode(h.viewers.picker.unwrap().channels), 0x6ae);
    let mut tree = h.pass(1, &pixels, &attribution, vec![], None);
    // The modal may need its first sizing pass before exposing all controls.
    if !tree
        .nodes
        .iter()
        .any(|(_, node)| node.label() == Some("Revert"))
    {
        tree = h.pass(1, &pixels, &attribution, vec![], None);
    }
    let revert = tree
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some("Revert"))
        .unwrap()
        .0;
    h.pass(
        1,
        &pixels,
        &attribution,
        vec![UiEvent::Accessibility(crate::accesskit::ActionRequest {
            action: crate::accesskit::Action::Click,
            target_node: revert,
            target_tree: crate::accesskit::TreeId::ROOT,
            data: None,
        })],
        None,
    );
    assert_eq!(decode::encode(h.viewers.picker.unwrap().channels), 0x6a4);
    assert_eq!(h.viewers.preview[17], None);
    assert_eq!(h.viewers.preview[1], Some(0xeee));
    assert!(h.viewers.take_actions().iter().any(|action| matches!(
        action,
        Action::SetPalette {
            index: 17,
            word: 0x6a4,
            locked: false
        }
    )));
}

#[test]
fn run_ahead_notice_requires_a_positive_configured_depth() {
    let (pixels, attribution, cram) = scene();
    let mut h = Harness::new(cram);
    for depth in [0, 2, 0] {
        h.viewers.set_run_ahead_depth(depth);
        let tree = h.pass(1, &pixels, &attribution, vec![], None);
        assert_eq!(
            tree.nodes
                .iter()
                .any(|(_, node)| node.label().or(node.value())
                    == Some("Run-ahead paused while palette is open")),
            depth > 0
        );
    }
}

#[test]
fn screen_picker_rejects_background_widgets_over_the_picture() {
    let (_, attribution, _) = scene();
    for scale in [1., 2.] {
        let mut viewers = Viewers::default();
        viewers.open(Viewer::Palette);
        let mut bridge = UiBridge::default();
        let mut point = [0.; 2];
        for pressed in [false, true] {
            let events = if pressed {
                vec![UiEvent::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                }]
            } else {
                vec![]
            };
            let mut frame = bridge.run(
                UiInput {
                    size: [900, 600],
                    scale,
                    time: 0.,
                    focused: true,
                },
                events,
                |ui| {
                    let button = ui.button("Foreground control");
                    point = [
                        button.rect.center().x * scale,
                        button.rect.center().y * scale,
                    ];
                    viewers.pick_picture(
                        ui,
                        Some((
                            top_gfx::Rect {
                                x: 0,
                                y: 0,
                                width: 900,
                                height: 600,
                            },
                            top_gfx::Rotation::R0,
                        )),
                        Some(&attribution),
                        true,
                    );
                },
            );
            frame.textures.clear();
            assert!(viewers.picker.is_none());
        }
    }
}
