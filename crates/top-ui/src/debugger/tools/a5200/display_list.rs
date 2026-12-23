// SPDX-License-Identifier: MPL-2.0
use std::hash::{DefaultHasher, Hash, Hasher};

use egui::{
    Color32, ColorImage, Rect, RichText, ScrollArea, Sense, TextureHandle, TextureOptions, Ui,
    pos2, vec2,
};
use top_host_api::{A5200DisplayInstruction, A5200DisplayListView, A5200VideoMemory};
use top_i18n::t;

#[derive(Default)]
pub(in crate::debugger::tools) struct DisplayList {
    selected: Option<u16>,
    texture: Option<(u64, TextureHandle)>,
}

impl DisplayList {
    pub(in crate::debugger::tools) fn show(&mut self, ui: &mut Ui, view: &A5200DisplayListView) {
        if view.instructions.is_empty() {
            ui.label(t!("debug-a5200-wait"));
        }
        let selected = selected_row(view, self.selected);
        ui.horizontal_top(|ui| {
            let previous = self.selected;
            self.picture(ui, view, selected);
            let jump = self.selected != previous;
            let selected = selected_row(view, self.selected);
            ScrollArea::vertical()
                .id_salt("a5200-instructions")
                .max_height(280.)
                .show(ui, |ui| {
                    for (i, row) in view.instructions.iter().enumerate() {
                        let response = ui.selectable_label(
                            selected == Some(i),
                            RichText::new(instruction(row)).monospace(),
                        );
                        if jump && selected == Some(i) {
                            response.scroll_to_me(Some(egui::Align::Center));
                        }
                        if response.clicked() {
                            self.selected = Some(row.lines.start);
                        }
                    }
                });
        });
        if let Some(memory) = selected_row(view, self.selected)
            .and_then(|i| view.instructions[i].memory)
            .and_then(|i| view.screen_memory.get(i))
        {
            ui.collapsing(t!("debug-a5200-screen-memory"), |ui| {
                show_memory(ui, memory);
            });
        }
        ui.collapsing(t!("debug-a5200-charset"), |ui| {
            for (n, memory) in view.charset.iter().enumerate() {
                ui.monospace(format!(
                    "CHBASE · {} · ${:04X}",
                    ["2–5", "6–7"][n],
                    memory.start
                ));
                bitmap(ui, memory.bytes.len() / 8, 16, 8, |tile, x, y| {
                    memory.bytes[tile * 8 + y] & (0x80 >> x) != 0
                });
            }
        });
        ui.collapsing(t!("debug-a5200-player-missile"), |ui| {
            ui.label(if view.single_line {
                t!("debug-a5200-single-line")
            } else {
                t!("debug-a5200-double-line")
            });
            ui.horizontal_top(|ui| {
                for (i, memory) in view.player_missile.iter().enumerate() {
                    ui.vertical(|ui| {
                        if i == 0 {
                            ui.label(t!("debug-a5200-missiles"));
                        } else {
                            ui.label(t!("debug-a5200-player", number = (i - 1).to_string()));
                        }
                        ui.monospace(format!("${:04X}", memory.start));
                        bitmap(ui, memory.bytes.len(), 1, 1, |row, x, _| {
                            // A missile byte has two bits for each of four missiles.
                            let bit = if i == 0 { x ^ 6 } else { x };
                            memory.bytes[row] & (0x80 >> bit) != 0
                        });
                    });
                }
            });
        });
    }
    fn picture(&mut self, ui: &mut Ui, view: &A5200DisplayListView, selected: Option<usize>) {
        if let Some(picture) = &view.picture {
            let mut hash = DefaultHasher::new();
            (picture.width, picture.height, &picture.xrgb).hash(&mut hash);
            let key = hash.finish();
            if self.texture.as_ref().is_none_or(|(old, _)| *old != key) {
                let pixels = picture
                    .xrgb
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|p| {
                        let [b, g, r, _] =
                            u32::from_ne_bytes([p[0], p[1], p[2], p[3]]).to_le_bytes();
                        Color32::from_rgb(r, g, b)
                    })
                    .collect();
                let image =
                    ColorImage::new([picture.width as usize, picture.height as usize], pixels);
                self.texture = Some((
                    key,
                    ui.ctx()
                        .load_texture("a5200-debug-screen", image, TextureOptions::NEAREST),
                ));
            }
            if let Some((_, texture)) = &self.texture {
                let size = texture.size_vec2() * 0.75;
                let response = ui.add(
                    egui::Image::new(texture)
                        .fit_to_exact_size(size)
                        .sense(Sense::click()),
                );
                let y = |line: u16| {
                    response.rect.top() + f32::from(line.saturating_sub(picture.top_line)) * 0.75
                };
                if let Some(row) = selected.and_then(|i| view.instructions.get(i))
                    && !row.lines.is_empty()
                {
                    let band = Rect::from_min_max(
                        pos2(response.rect.left(), y(row.lines.start)),
                        pos2(response.rect.right(), y(row.lines.end)),
                    );
                    ui.painter().rect_filled(
                        band.intersect(response.rect),
                        0,
                        Color32::from_rgba_unmultiplied(255, 215, 72, 96),
                    );
                }
                if response.clicked()
                    && let Some(pos) = response.interact_pointer_pos()
                {
                    self.selected = (picture.top_line
                        ..picture.top_line + u16::try_from(picture.height).unwrap_or_default())
                        .find(|&line| (y(line)..y(line + 1)).contains(&pos.y));
                }
            }
        } else {
            self.texture = None;
        }
    }
}

fn selected_row(view: &A5200DisplayListView, line: Option<u16>) -> Option<usize> {
    let line = line?;
    view.instructions
        .iter()
        .position(|row| row.lines.contains(&line))
}

fn instruction(row: &A5200DisplayInstruction) -> String {
    let opcode = row.opcode;
    let mode = opcode & 15;
    let mut name = match mode {
        0 => t!(
            "debug-a5200-blank",
            count = ((opcode >> 4 & 7) + 1).to_string()
        ),
        1 if opcode & 0x40 != 0 => "JVB".into(),
        1 => "JMP".into(),
        _ => t!("debug-a5200-mode", mode = format!("{mode:X}")),
    };
    for (flag, mask) in [
        ("DLI", 0x80),
        ("LMS", 0x40),
        ("VSCROL", 0x20),
        ("HSCROL", 0x10),
    ] {
        if opcode & mask != 0 && (mask == 0x80 || mode >= 2) {
            name.push(' ');
            name.push_str(flag);
        }
    }
    let operand = row
        .operand
        .map_or_else(String::new, |value| format!(" ${value:04X}"));
    format!(
        "{:03}  ${:04X}  {:02X}  {name}{operand}",
        row.lines.start, row.address, opcode
    )
}

fn show_memory(ui: &mut Ui, memory: &A5200VideoMemory) {
    let rows = memory.bytes.len().div_ceil(16);
    ScrollArea::vertical()
        .id_salt("a5200-lms")
        .max_height(165.)
        .show_rows(
            ui,
            ui.text_style_height(&egui::TextStyle::Monospace),
            rows,
            |ui, range| {
                for row in range {
                    let offset = row * 16;
                    let address = (memory.start & 0xf000)
                        | (memory
                            .start
                            .wrapping_add(u16::try_from(offset).unwrap_or_default())
                            & 0x0fff);
                    let bytes = memory.bytes[offset..(offset + 16).min(memory.bytes.len())]
                        .iter()
                        .map(|b| format!("{b:02X}"))
                        .collect::<Vec<_>>()
                        .join(" ");
                    ui.monospace(format!("${address:04X}  {bytes}"));
                }
            },
        );
}

fn bitmap(
    ui: &mut Ui,
    tiles: usize,
    columns: usize,
    height: usize,
    set: impl Fn(usize, usize, usize) -> bool,
) {
    let point = |n: usize| f32::from(u16::try_from(n).unwrap_or_default()) * 2.;
    let tile_width = if height == 1 { 8 } else { 9 };
    let tile_height = if height == 1 { 1 } else { height + 1 };
    let (response, painter) = ui.allocate_painter(
        vec2(
            point(columns * tile_width),
            point(tiles.div_ceil(columns) * tile_height),
        ),
        Sense::hover(),
    );
    painter.rect_filled(response.rect, 0, Color32::BLACK);
    for tile in 0..tiles {
        for y in 0..height {
            for x in 0..8 {
                if set(tile, x, y) {
                    let origin = response.rect.min
                        + vec2(
                            point(tile % columns * tile_width + x),
                            point(tile / columns * tile_height + y),
                        );
                    painter.rect_filled(
                        Rect::from_min_size(origin, vec2(2., 2.)),
                        0,
                        Color32::WHITE,
                    );
                }
            }
        }
    }
}
