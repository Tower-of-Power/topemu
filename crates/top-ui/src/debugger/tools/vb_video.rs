// SPDX-License-Identifier: MPL-2.0
//! The Virtual Boy video chip: the frame buffers of one eye, the worlds, the
//! objects, the palettes and the registers. The snapshot comes from the probe;
//! this module only paints it.
//!
//! Names of registers and attribute bits are the hardware's own and are not
//! translated.
use std::{fmt::Write as _, sync::Arc};

use egui::{
    Color32, ColorImage, Grid, Id, Image, ScrollArea, Sense, TextStyle, TextureHandle,
    TextureOptions, Ui, vec2,
};
use top_host_api::{
    VB_FRAME_BUFFER_HEIGHT, VB_FRAME_BUFFER_WIDTH, VbObjectView, VbVideoView, VbWorldMode,
    VbWorldView,
};
use top_i18n::t;

/// Rows of the object list that show without scrolling.
const OBJECT_ROWS: f32 = 12.;

/// Which of the four frame buffers is on the panel.
#[derive(Clone, Copy, Default, Eq, PartialEq)]
struct Choice {
    right: bool,
    /// The buffer the chip draws into, not the one the eyes see.
    drawn: bool,
}

/// A picture that is already a texture.
#[derive(Clone)]
struct Loaded {
    choice: Choice,
    buffer: u8,
    pixels: Arc<[u8]>,
    texture: TextureHandle,
}

pub(super) fn show(ui: &mut Ui, view: Option<&VbVideoView>) {
    let Some(view) = view else {
        ui.label(t!("debug-vb-video-none"));
        return;
    };
    picture(ui, view);
    ui.separator();
    ui.strong(t!("debug-vb-palettes"));
    palettes(ui, view);
    ui.separator();
    ui.strong(t!("debug-vb-registers"));
    Grid::new("vb registers").show(ui, |ui| {
        for row in view.registers.chunks(6) {
            for (name, value) in row {
                ui.monospace(format!("{name:<6} {value:04X}"));
            }
            ui.end_row();
        }
    });
    ui.separator();
    ui.strong(t!("debug-vb-worlds"));
    worlds(ui, view);
    ui.separator();
    ui.strong(t!("debug-vb-objects", count = view.objects.len()));
    objects(ui, view);
}

/// The four levels as evenly spaced reds. The brightness registers do not
/// change them, so a dark picture can be read too.
const fn red(level: u8) -> Color32 {
    Color32::from_rgb((level & 3) * 85, 0, 0)
}

fn image(view: &VbVideoView, right: bool, buffer: u8) -> ColorImage {
    let size = [VB_FRAME_BUFFER_WIDTH, VB_FRAME_BUFFER_HEIGHT];
    let pixels = (0..VB_FRAME_BUFFER_HEIGHT)
        .flat_map(|y| (0..VB_FRAME_BUFFER_WIDTH).map(move |x| (x, y)))
        .map(|(x, y)| red(view.level(right, buffer, x, y)))
        .collect();
    ColorImage::new(size, pixels)
}

fn picture(ui: &mut Ui, view: &VbVideoView) {
    let choice_id = Id::unique("vb frame buffer choice");
    let mut choice: Choice = ui.data(|data| data.get_temp(choice_id)).unwrap_or_default();
    ui.horizontal(|ui| {
        ui.selectable_value(&mut choice.right, false, t!("debug-vb-eye-left"));
        ui.selectable_value(&mut choice.right, true, t!("debug-vb-eye-right"));
        ui.separator();
        ui.selectable_value(&mut choice.drawn, false, t!("debug-vb-buffer-shown"));
        ui.selectable_value(&mut choice.drawn, true, t!("debug-vb-buffer-drawn"));
    });
    ui.data_mut(|data| data.insert_temp(choice_id, choice));

    let buffer = (view.shown ^ u8::from(choice.drawn)) & 1;
    let pixels = &view.frame_buffers[usize::from(choice.right)][usize::from(buffer)];
    let picture_id = Id::unique("vb frame buffer picture");
    let loaded: Option<Loaded> = ui.data(|data| data.get_temp(picture_id));
    let current = loaded.filter(|loaded| {
        (loaded.choice, loaded.buffer) == (choice, buffer) && *loaded.pixels == **pixels
    });
    let loaded = current.unwrap_or_else(|| Loaded {
        choice,
        buffer,
        pixels: Arc::from(&**pixels),
        texture: ui.ctx().load_texture(
            "vb-frame-buffer",
            image(view, choice.right, buffer),
            TextureOptions::NEAREST,
        ),
    });
    // The panel does not scroll sideways, so a narrow one gets a smaller picture.
    ui.add(
        Image::new(&loaded.texture)
            .max_width(ui.available_width())
            .alt_text(t!("debug-vb-picture")),
    );
    ui.data_mut(|data| data.insert_temp(picture_id, loaded));
    ui.monospace(format!("{} {buffer}", if choice.right { "R" } else { "L" }));
}

fn swatch(ui: &mut Ui, level: u8) {
    let (area, _) = ui.allocate_exact_size(vec2(12., 12.), Sense::hover());
    ui.painter().rect_filled(area, 0., red(level));
}

fn palettes(ui: &mut Ui, view: &VbVideoView) {
    Grid::new("vb palettes").show(ui, |ui| {
        for (name, palettes) in [
            ("GPLT", view.background_palettes),
            ("JPLT", view.object_palettes),
        ] {
            for (number, palette) in palettes.into_iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.monospace(format!("{name}{number}"));
                    for pixel in 1..4 {
                        swatch(ui, palette >> (2 * pixel));
                    }
                });
            }
            ui.end_row();
        }
        ui.horizontal(|ui| {
            ui.monospace("BKCOL");
            swatch(ui, view.backdrop);
        });
    });
}

/// The names of the bits that are set.
fn flags<const N: usize>(flags: [(bool, &str); N]) -> String {
    let set: Vec<_> = flags
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect();
    set.join(" ")
}

/// A pair for the two eyes, once if they agree.
fn eyes([left, right]: [i32; 2]) -> String {
    if left == right {
        left.to_string()
    } else {
        format!("{left} / {right}")
    }
}

fn mode(world: &VbWorldView) -> String {
    match world.mode {
        VbWorldMode::Normal => t!("debug-vb-mode-normal"),
        VbWorldMode::HBias => t!("debug-vb-mode-h-bias"),
        VbWorldMode::Affine => t!("debug-vb-mode-affine"),
        // Every world that is drawn has a group.
        VbWorldMode::Objects => world.group.map_or_else(String::new, |group| {
            t!("debug-vb-mode-group", number = group)
        }),
    }
}

/// Where a background world takes its picture from.
fn source(world: &VbWorldView) -> String {
    if world.mode == VbWorldMode::Objects {
        return String::new();
    }
    let [wide, tall] = world.maps;
    let mut text = format!("BG {} {wide}×{tall}", world.map);
    // An affine world takes the place from its row parameters.
    if world.mode != VbWorldMode::Affine {
        let _ = write!(text, "  X {}  Y {}", eyes(world.source_x), world.source_y);
    }
    if let Some(parameters) = world.parameters {
        let _ = write!(text, "  PARAM {parameters:04X}");
    }
    if let Some(cell) = world.overplane {
        let _ = write!(text, "  OVER {cell:04X}");
    }
    text
}

fn worlds(ui: &mut Ui, view: &VbVideoView) {
    let last = view.worlds.iter().rposition(|world| world.end);
    Grid::new("vb worlds").striped(true).show(ui, |ui| {
        for (number, world) in view.worlds.iter().enumerate().rev() {
            // The chip does not look below the world that ends the list.
            if last.is_some_and(|last| number < last) {
                break;
            }
            ui.add_enabled_ui(world.on(), |ui| ui.monospace(number.to_string()));
            ui.monospace(flags([
                (world.eyes[0], "LON"),
                (world.eyes[1], "RON"),
                (world.end, "END"),
            ]));
            if world.on() {
                ui.label(mode(world));
                ui.monospace(format!("X {}  Y {}", eyes(world.x), world.y));
                ui.monospace(format!("{}×{}", world.width, world.height));
                ui.monospace(source(world));
            }
            ui.end_row();
        }
    });
}

fn object(object: &VbObjectView) -> String {
    format!(
        "{:4}  X {:<12} Y {:<4} CHR {:03X}  JPLT{}  {}",
        object.number,
        eyes(object.x),
        object.y,
        object.character,
        object.palette,
        flags([
            (object.eyes[0], "JLON"),
            (object.eyes[1], "JRON"),
            (object.flips[0], "HFLP"),
            (object.flips[1], "VFLP"),
        ])
    )
}

fn objects(ui: &mut Ui, view: &VbVideoView) {
    for (number, [first, last]) in view.groups.into_iter().enumerate() {
        ui.label(t!(
            "debug-vb-group",
            number = number,
            first = first,
            last = last
        ));
    }
    let height = ui.text_style_height(&TextStyle::Monospace);
    ScrollArea::vertical()
        .id_salt("vb objects")
        .max_height(OBJECT_ROWS * height)
        .show_rows(ui, height, view.objects.len(), |ui, rows| {
            for entry in &view.objects[rows] {
                ui.monospace(object(entry));
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full() -> VbVideoView {
        let mut view = VbVideoView {
            objects: vec![VbObjectView::default(); 1024].into(),
            registers: [("INTPND", 0xffff); 23].into(),
            backdrop: 3,
            shown: 1,
            ..VbVideoView::default()
        };
        view.worlds = [VbWorldView {
            eyes: [true; 2],
            overplane: Some(1),
            ..VbWorldView::default()
        }; 32];
        view.worlds[31].mode = VbWorldMode::HBias;
        view.worlds[30].mode = VbWorldMode::Affine;
        view.worlds[28].mode = VbWorldMode::Objects;
        view.worlds[28].group = Some(2);
        view.worlds[3].end = true;
        for buffer in view.frame_buffers.iter_mut().flatten() {
            *buffer = vec![0xe4; 0x6000].into();
        }
        view
    }

    #[test]
    fn a_picture_has_the_levels_of_its_buffer() {
        let mut view = full();
        // Right eye, buffer 1, column 1, rows 4 to 7.
        view.frame_buffers[1][1][65] = 0x02;
        let picture = image(&view, true, 1);
        assert_eq!(picture.size, [384, 224]);
        let at = |x: usize, y: usize| picture.pixels[y * 384 + x];
        assert_eq!([0, 1, 2, 3].map(|y| at(0, y)), [0, 1, 2, 3].map(red));
        assert_eq!([4, 5].map(|y| at(1, y)), [red(2), red(0)]);
        assert_ne!(picture, image(&view, false, 1));
    }

    #[test]
    fn rows_read_as_text() {
        assert_eq!(eyes([4, 4]), "4");
        assert_eq!(eyes([-3, 5]), "-3 / 5");
        let world = VbWorldView {
            mode: VbWorldMode::HBias,
            source_x: [1, 2],
            source_y: 3,
            map: 4,
            maps: [2, 1],
            parameters: Some(0x20),
            overplane: Some(0x1f),
            ..VbWorldView::default()
        };
        assert_eq!(
            source(&world),
            "BG 4 2×1  X 1 / 2  Y 3  PARAM 0020  OVER 001F"
        );
        let entry = VbObjectView {
            number: 7,
            eyes: [false, true],
            flips: [true, false],
            palette: 2,
            character: 0x1ab,
            ..VbObjectView::default()
        };
        assert_eq!(
            object(&entry),
            "   7  X 0            Y 0    CHR 1AB  JPLT2  JRON HFLP"
        );
    }

    #[test]
    fn every_view_can_be_painted() {
        let ctx = egui::Context::default();
        let full = full();
        for view in [
            None,
            Some(&VbVideoView::default()),
            Some(&full),
            Some(&full),
        ] {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| show(ui, view));
            assert!(!output.shapes.is_empty());
            output.textures_delta.clear();
        }
    }
}
