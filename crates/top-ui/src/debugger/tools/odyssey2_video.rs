// SPDX-License-Identifier: MPL-2.0
//! The Odyssey² / Videopac video chip: its objects, grid, collisions and
//! sound as the registers hold them. The snapshot comes from the probe; this
//! module only paints it.
use egui::{Color32, Grid, Pos2, Rect, Sense, Ui, Vec2, vec2};
use top_host_api::{Odyssey2CharacterView, Odyssey2SpriteView, Odyssey2VideoView};
use top_i18n::t;

/// Size of one dot of a sprite's picture.
const DOT: f32 = 3.;
/// Size on the screen of one cell of the grid, which has 16 dots by 24 lines.
const CELL: Vec2 = vec2(16., 12.);
const COLUMNS: u16 = 9;
const ROWS: u16 = 8;

pub(super) fn show(ui: &mut Ui, view: Option<&Odyssey2VideoView>) {
    let Some(view) = view else {
        ui.label(t!("debug-odyssey2-video-none"));
        return;
    };
    summary(ui, view);
    ui.separator();
    ui.strong(t!("debug-odyssey2-sprites"));
    Grid::new("odyssey2 sprites").striped(true).show(ui, |ui| {
        for (number, sprite) in view.sprites.iter().enumerate() {
            sprite_row(ui, number, sprite);
        }
    });
    ui.separator();
    ui.strong(t!("debug-odyssey2-characters"));
    Grid::new("odyssey2 characters")
        .striped(true)
        .show(ui, |ui| {
            for (number, character) in view.characters.into_iter().enumerate() {
                character_cell(ui, &number.to_string(), character);
                if number % 3 == 2 {
                    ui.end_row();
                }
            }
        });
    ui.strong(t!("debug-odyssey2-quads"));
    Grid::new("odyssey2 quads").striped(true).show(ui, |ui| {
        for (number, quad) in view.quads.into_iter().enumerate() {
            for (part, character) in quad.into_iter().enumerate() {
                character_cell(ui, &format!("{number}.{part}"), character);
            }
            ui.end_row();
        }
    });
    ui.separator();
    ui.strong(t!("debug-odyssey2-grid"));
    grid(ui, view);
}

pub(super) fn state(on: bool) -> String {
    if on {
        t!("debug-odyssey2-on")
    } else {
        t!("debug-odyssey2-off")
    }
}

/// Names of the objects in a collision register.
pub(super) fn objects(bits: u8) -> String {
    let names: Vec<_> = (0..8)
        .filter(|bit| bits & (1 << bit) != 0)
        .map(|bit| match bit {
            4 => t!("debug-odyssey2-vertical"),
            5 => t!("debug-odyssey2-horizontal"),
            6 => t!("debug-odyssey2-external"),
            7 => t!("debug-odyssey2-characters"),
            sprite => t!("debug-odyssey2-sprite", number = sprite),
        })
        .collect();
    if names.is_empty() {
        "-".to_owned()
    } else {
        names.join(" · ")
    }
}

fn summary(ui: &mut Ui, view: &Odyssey2VideoView) {
    let switches = &view.switches;
    ui.label(t!(
        "debug-odyssey2-switches",
        objects = state(switches.objects),
        grid = state(switches.grid),
        dots = state(switches.grid_dots),
        fill = state(switches.grid_fill)
    ));
    ui.horizontal(|ui| {
        swatch(ui, view.background);
        ui.label(t!("debug-odyssey2-background"));
        swatch(ui, view.grid);
        ui.label(t!("debug-odyssey2-grid"));
    });
    ui.monospace(format!(
        "$A0 {:02X}  $A1 {:02X}  $A2 {:02X}  IRQ {}",
        view.control,
        view.status,
        view.collisions,
        u8::from(view.interrupt)
    ));
    ui.label(t!(
        "debug-odyssey2-tested",
        objects = objects(view.collision_mask)
    ));
    ui.label(t!("debug-odyssey2-met", objects = objects(view.collisions)));
    let sound = &view.sound;
    ui.label(t!(
        "debug-odyssey2-sound",
        state = state(sound.enabled),
        volume = sound.volume,
        noise = state(sound.noise),
        lines = if sound.fast { 4 } else { 16 }
    ));
    ui.monospace(format!("{:024b}", sound.shift));
}

const fn color([red, green, blue]: [u8; 3]) -> Color32 {
    Color32::from_rgb(red, green, blue)
}

fn swatch(ui: &mut Ui, rgb: [u8; 3]) {
    let (area, _) = ui.allocate_exact_size(vec2(12., 12.), Sense::hover());
    ui.painter().rect_filled(area, 0., color(rgb));
}

fn place(x: u8, y: u8) -> String {
    format!("X {x:02X}  Y {y:02X}")
}

fn sprite_row(ui: &mut Ui, number: usize, sprite: &Odyssey2SpriteView) {
    ui.label(number.to_string());
    shape(ui, sprite);
    ui.monospace(place(sprite.x, sprite.y));
    ui.label(if sprite.double_size { "2×" } else { "1×" });
    ui.label(match (sprite.shifted, sprite.even_shifted) {
        (false, false) => String::new(),
        (true, true) => t!("debug-odyssey2-shift-odd"),
        (false, true) => t!("debug-odyssey2-shift-even"),
        (true, false) => t!("debug-odyssey2-shift-all"),
    });
    ui.end_row();
}

fn shape(ui: &mut Ui, sprite: &Odyssey2SpriteView) {
    let (area, _) = ui.allocate_exact_size(Vec2::splat(DOT * 8.), Sense::hover());
    let painter = ui.painter_at(area);
    painter.rect_filled(area, 0., Color32::BLACK);
    for (row, bits) in (0u8..).zip(sprite.shape) {
        for column in (0u8..8).filter(|column| bits & (1 << column) != 0) {
            let corner = area.min + DOT * vec2(column.into(), row.into());
            let dot = Rect::from_min_size(corner, Vec2::splat(DOT));
            painter.rect_filled(dot, 0., color(sprite.rgb));
        }
    }
}

fn character_cell(ui: &mut Ui, name: &str, character: Odyssey2CharacterView) {
    ui.horizontal(|ui| {
        swatch(ui, character.rgb);
        ui.label(name);
        ui.monospace(format!(
            "{}  ROM {:03X}",
            place(character.x, character.y),
            character.pointer
        ));
    });
}

/// The segments and dots the registers select, whether the grid is on or not.
fn grid(ui: &mut Ui, view: &Odyssey2VideoView) {
    let size = CELL * vec2(COLUMNS.into(), ROWS.into()) + Vec2::splat(2.);
    let (area, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter_at(area);
    painter.rect_filled(area, 0., color(view.background));
    let corner =
        |column: u16, line: u16| -> Pos2 { area.min + CELL * vec2(column.into(), line.into()) };
    for (column, lines) in (0..).zip(view.horizontal) {
        for line in (0..=ROWS).filter(|line| lines & (1 << line) != 0) {
            let segment = Rect::from_min_size(corner(column, line), vec2(CELL.x + 2., 2.));
            painter.rect_filled(segment, 0., color(view.grid));
        }
    }
    if view.switches.grid_dots {
        for column in 0..=COLUMNS {
            for line in 0..=ROWS {
                let dot = Rect::from_min_size(corner(column, line), Vec2::splat(2.));
                painter.rect_filled(dot, 0., color(view.grid));
            }
        }
    }
    let width = if view.switches.grid_fill { CELL.x } else { 2. };
    for (line, rows) in (0..).zip(view.vertical) {
        for row in (0..ROWS).filter(|row| rows & (1 << row) != 0) {
            let segment = Rect::from_min_size(corner(line, row), vec2(width, CELL.y));
            painter.rect_filled(segment, 0., color(view.grid));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collisions_read_as_names() {
        assert_eq!(objects(0), "-");
        assert_eq!(objects(0x82), "Sprite 1 · Characters");
    }

    #[test]
    fn every_register_value_can_be_painted() {
        let ctx = egui::Context::default();
        let mut full = Odyssey2VideoView {
            horizontal: [0x1ff; 9],
            vertical: [0xff; 10],
            collision_mask: 0xff,
            collisions: 0xff,
            ..Odyssey2VideoView::default()
        };
        full.sprites = [Odyssey2SpriteView {
            shape: [0xff; 8],
            shifted: true,
            ..Odyssey2SpriteView::default()
        }; 4];
        full.switches.grid_fill = true;
        full.switches.grid_dots = true;
        for view in [None, Some(&Odyssey2VideoView::default()), Some(&full)] {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| show(ui, view));
            assert!(!output.shapes.is_empty());
            output.textures_delta.clear();
        }
    }
}
