// SPDX-License-Identifier: MPL-2.0
//! The refreshed design tokens of UX-C1 (#1045) on one sheet: the type
//! hierarchy, the four elevations, the focus treatment and the loading
//! placeholder, drawn once with full motion and once with reduced motion.
//!
//! The sheet has no golden hash of its own: it is a picture for a person
//! and a check of the rules the tokens promise. With reduced motion the
//! sheet settles and asks for no frame; with full motion the placeholder's
//! sweep asks for the next one. The placeholders that name what is loading
//! are busy progress indicators in the accessibility tree, and none of
//! them takes the keyboard.
//!
//! `TOP_UI_DUMP=<dir>` writes each pass as `tokens-<scene>.png`.
use std::time::Duration;

use egui::{Margin, vec2};
use top_gfx::{GfxBackend, PresentRequest, ReadTarget, SurfaceConfig, Vsync, reference::Reference};
use top_ui::{
    Painter as UiPainter, UiBridge, UiInput,
    accesskit::{Role, TreeUpdate},
    design::{Button, DARK, Dialog, Elevation, Skeleton, radius, space, text},
    motion::Motion,
};

/// 960 × 640 points at one pixel per point.
const SIZE: [u32; 2] = [960, 640];
/// Where the sweep is drawn: half a period in, so the band crosses the
/// middle of each placeholder and the picture shows it.
const SWEEP_AT: f64 = 0.8;

fn sheet(ui: &mut egui::Ui, motion: Motion) {
    ui.painter().rect_filled(ui.max_rect(), 0, DARK.panel);
    egui::Frame::new()
        .inner_margin(Margin::same(24))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(space::XL, space::MD);
            ui.label(text::heading("Heading: a dialog's title"));
            ui.label(text::title("Title: a page"));
            ui.label(text::section("Section: a group of controls"));
            ui.label(text::label("Label: the name of a row"));
            ui.label(text::body("Body: running text that explains a setting."));
            ui.label(text::help("Help: one quiet line under a control"));
            ui.label(text::mono("Mono: 0x00FF8000"));
            ui.add_space(space::XL);
            ui.horizontal(|ui| {
                for (level, name) in [
                    (Elevation::Flat, "Flat"),
                    (Elevation::Raised, "Raised"),
                    (Elevation::Floating, "Floating"),
                    (Elevation::Overlay, "Overlay"),
                ] {
                    level.frame().inner_margin(Margin::same(16)).show(ui, |ui| {
                        ui.set_min_size(vec2(150., 56.));
                        ui.label(text::label(name));
                    });
                }
            });
            ui.add_space(space::XL);
            ui.horizontal(|ui| {
                Dialog::focus_first(ui);
                ui.add(Button::primary("Focused"));
                ui.add(Button::secondary("Secondary"));
                ui.add(Button::ghost("Ghost"));
            });
            ui.add_space(space::XL);
            ui.horizontal_top(|ui| {
                // The time goes in whatever the preference: the placeholder
                // itself keeps still under reduced motion.
                ui.add(
                    Skeleton::new(vec2(96., 134.), motion)
                        .time(SWEEP_AT)
                        .label("Loading cover"),
                );
                ui.vertical(|ui| {
                    ui.add(
                        Skeleton::new(vec2(320., 18.), motion)
                            .radius(radius::SM)
                            .time(SWEEP_AT),
                    );
                    ui.add(
                        Skeleton::new(vec2(220., 14.), motion)
                            .radius(radius::SM)
                            .time(SWEEP_AT),
                    );
                    ui.add(
                        Skeleton::new(vec2(420., 80.), motion)
                            .time(SWEEP_AT)
                            .label("Loading backdrop"),
                    );
                });
            });
        });
}

#[derive(Default)]
struct Stage {
    bridge: UiBridge,
    painter: UiPainter,
    backend: Reference,
    tick: u32,
}

/// One pass: its accessibility tree, its pixels, and when it asked to be
/// drawn again.
struct Shot {
    tree: TreeUpdate,
    pixels: Vec<u8>,
    repaint_after: Duration,
}

impl Stage {
    fn pass(&mut self, draw: impl FnMut(&mut egui::Ui)) -> Shot {
        self.tick += 1;
        let frame = self.bridge.run(
            UiInput {
                size: SIZE,
                scale: 1.,
                time: f64::from(self.tick) / 60.,
                focused: true,
            },
            [],
            draw,
        );
        if self.tick == 1 {
            self.backend
                .configure_surface(&SurfaceConfig { size: SIZE })
                .unwrap();
        }
        let repaint_after = frame.repaint_after;
        let mut target = self.backend.begin_frame().unwrap();
        self.painter
            .paint(
                &mut self.backend,
                &mut target,
                frame.pixels_per_point,
                frame.textures,
                &frame.meshes,
                |msg| panic!("{msg}"),
            )
            .unwrap();
        self.backend
            .end_frame(target, PresentRequest { vsync: Vsync::Off })
            .unwrap();
        let mut pixels = vec![0; (SIZE[0] * SIZE[1] * 4) as usize];
        self.backend
            .read_back(ReadTarget::Composed, &mut pixels)
            .unwrap();
        Shot {
            tree: frame.accessibility.unwrap(),
            pixels,
            repaint_after,
        }
    }
}

/// The sheet after egui has settled focus and fonts: the last of a few
/// passes.
fn shoot(motion: Motion) -> Shot {
    let mut stage = Stage::default();
    let mut shot = None;
    for _ in 0..4 {
        shot = Some(stage.pass(|ui| sheet(ui, motion)));
    }
    shot.unwrap()
}

impl Shot {
    fn save(&self, scene: &str) {
        assert!(
            self.pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[..3] != [0, 0, 0]),
            "{scene} was not rasterised"
        );
        let Some(dir) = std::env::var_os("TOP_UI_DUMP") else {
            return;
        };
        let path = std::path::Path::new(&dir).join(format!("tokens-{scene}.png"));
        let mut encoder = png::Encoder::new(
            std::io::BufWriter::new(std::fs::File::create(path).unwrap()),
            SIZE[0],
            SIZE[1],
        );
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&self.pixels)
            .unwrap();
    }

    /// The placeholders that say what is loading: busy progress
    /// indicators that never take the focus.
    fn check_placeholders(&self, scene: &str) {
        let loading: Vec<_> = self
            .tree
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == Role::ProgressIndicator)
            .collect();
        let mut names: Vec<_> = loading
            .iter()
            .filter_map(|(_, node)| node.label())
            .collect();
        names.sort_unstable();
        assert_eq!(
            names,
            ["Loading backdrop", "Loading cover"],
            "{scene}: one node per labelled placeholder, none for the others"
        );
        for (id, node) in loading {
            assert!(node.is_busy(), "{scene}: {:?} is busy", node.label());
            assert_ne!(self.tree.focus, *id, "{scene}: a placeholder has the focus");
        }
        let focused = self
            .tree
            .nodes
            .iter()
            .find(|(id, _)| *id == self.tree.focus)
            .map(|(_, node)| (node.role(), node.label()));
        assert_eq!(
            focused,
            Some((Role::Button, Some("Focused"))),
            "{scene}: the focus ring and the tree agree"
        );
    }
}

#[test]
fn reduced_motion_sheet_is_still_and_idle() {
    let shot = shoot(Motion::REDUCED);
    shot.check_placeholders("reduced");
    assert_eq!(
        shot.repaint_after,
        Duration::MAX,
        "reduced motion: a settled sheet asks for no frame"
    );
    shot.save("reduced");
}

#[test]
fn full_motion_sheet_sweeps_while_loading() {
    let shot = shoot(Motion::FULL);
    shot.check_placeholders("full");
    assert_eq!(
        shot.repaint_after,
        Duration::ZERO,
        "full motion: the sweep asks for the next frame"
    );
    shot.save("full");
}

#[test]
fn the_sweep_is_the_only_difference_between_the_two() {
    let full = shoot(Motion::FULL);
    let reduced = shoot(Motion::REDUCED);
    assert_eq!(full.pixels.len(), reduced.pixels.len());
    assert_ne!(
        full.pixels, reduced.pixels,
        "the sweep shows with full motion"
    );
    // The type ramp, at the top of the sheet, is the same in both.
    let rows = 200 * SIZE[0] as usize * 4;
    assert_eq!(full.pixels[..rows], reduced.pixels[..rows]);
}
