// SPDX-License-Identifier: MPL-2.0
//! Game database browser. The desktop supplies entries and screenshot pixels.
use egui::{Color32, ColorImage, RichText, ScrollArea, TextureHandle, TextureOptions, Ui};
use std::io::{self, Cursor};
use top_i18n::t;

pub struct Entry<'a> {
    pub name: &'a str,
    pub author: &'a str,
    pub version: &'a str,
    pub description: &'a str,
    pub compatible: bool,
    pub base_title: &'a str,
    pub screenshot_count: usize,
    pub crc32: &'a str,
    pub sha1: &'a str,
    pub size: u64,
}

pub enum Picture {
    Image {
        data: std::sync::Arc<ColorImage>,
        texture: Option<TextureHandle>,
    },
    Error(String),
}

impl Picture {
    /// Decode on the fetch worker, with a bound on the expanded pixel count.
    ///
    /// # Errors
    /// Returns an error for an invalid PNG or an oversized pixel buffer.
    pub fn decode(bytes: &[u8]) -> io::Result<Self> {
        let mut decoder = png::Decoder::new(Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info()?;
        let info = reader.info();
        if u64::from(info.width) * u64::from(info.height) > 4_194_304 {
            return Err(io::Error::other("Screenshot is too large."));
        }
        let mut buf = vec![
            0;
            reader
                .output_buffer_size()
                .ok_or_else(|| io::Error::other("Invalid screenshot size."))?
        ];
        let frame = reader.next_frame(&mut buf)?;
        let size = [frame.width as usize, frame.height as usize];
        let bytes = &buf[..frame.buffer_size()];
        let image = match frame.color_type {
            png::ColorType::Rgb => ColorImage::from_rgb(size, bytes),
            png::ColorType::Rgba => ColorImage::from_rgba_unmultiplied(size, bytes),
            png::ColorType::Grayscale => ColorImage::from_gray(size, bytes),
            png::ColorType::GrayscaleAlpha => {
                let pixels = bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|p| Color32::from_rgba_unmultiplied(p[0], p[0], p[0], p[1]))
                    .collect();
                ColorImage::new(size, pixels)
            }
            png::ColorType::Indexed => return Err(io::Error::other("Invalid screenshot palette.")),
        };
        Ok(Self::Image {
            data: image.into(),
            texture: None,
        })
    }
}

#[derive(Default)]
pub struct Browser {
    pub selected: usize,
    pub pictures: Vec<Picture>,
}

pub enum Action {
    Close,
    Select(usize),
    Play(usize),
}

fn section_header(ui: &mut Ui, compatible: bool) {
    let (label, background, foreground) = if compatible {
        (
            "Compatible with your ROM",
            Color32::from_rgb(28, 62, 44),
            Color32::from_rgb(161, 231, 183),
        )
    } else {
        (
            "Needs a different ROM",
            Color32::from_rgb(96, 42, 44),
            Color32::from_rgb(255, 195, 190),
        )
    };
    let width = ui.available_width();
    egui::Frame::new()
        .fill(background)
        .inner_margin(5)
        .show(ui, |ui| {
            ui.set_min_width((width - 10.).max(0.));
            ui.label(RichText::new(label).strong().color(foreground));
        });
}

fn required_rom(ui: &mut Ui, entry: &Entry<'_>) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.colored_label(
            ui.visuals().error_fg_color,
            RichText::new(format!("Needs {}", entry.base_title)).strong(),
        );
        ui.label(format!("CRC32  {}", entry.crc32));
        ui.horizontal(|ui| {
            ui.label("SHA-1");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("Copy")
                    .on_hover_text("Copy SHA-1")
                    .clicked()
                {
                    ui.ctx().copy_text(entry.sha1.to_owned());
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new(entry.sha1).monospace()).truncate())
                        .on_hover_text(entry.sha1);
                });
            });
        });
        ui.label(format!("Size  {} bytes", entry.size));
    });
}

impl Browser {
    pub fn reset_device(&mut self) {
        for picture in &mut self.pictures {
            if let Picture::Image { texture, .. } = picture {
                *texture = None;
            }
        }
    }

    pub fn show(
        &mut self,
        ui: &Ui,
        title: &str,
        entries: &[Entry<'_>],
        status: &str,
        busy: bool,
    ) -> Option<Action> {
        let mut open = true;
        let mut action = None;
        egui::Window::new(t!("library-rom-hacks-title"))
            .id(egui::Id::unique("game hacks window"))
            .open(&mut open)
            .fade_in(false)
            .collapsible(false)
            .default_pos([84., 80.])
            .default_size([760., 390.])
            .show(ui.ctx(), |ui| {
                ui.heading(title);
                ui.separator();
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() * 0.32).clamp(145., 240.));
                        ScrollArea::vertical().id_salt("hack list").show(ui, |ui| {
                            for (i, h) in entries.iter().enumerate() {
                                if i == 0 || entries[i - 1].compatible != h.compatible {
                                    if i > 0 {
                                        ui.add_space(8.);
                                    }
                                    section_header(ui, h.compatible);
                                }
                                if ui.selectable_label(i == self.selected, h.name).clicked()
                                    && i != self.selected
                                    && !busy
                                {
                                    self.selected = i;
                                    self.pictures.clear();
                                    action = Some(Action::Select(i));
                                }
                            }
                        });
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width());
                        ScrollArea::vertical()
                            .id_salt("hack details")
                            .show(ui, |ui| {
                                if let Some(h) = entries.get(self.selected) {
                                    if !h.compatible {
                                        required_rom(ui, h);
                                    }
                                    ui.horizontal_wrapped(|ui| {
                                        ui.heading(h.name);
                                        if h.compatible
                                            && ui
                                                .add_enabled(
                                                    !busy,
                                                    egui::Button::new("Play patched game")
                                                        .fill(ui.visuals().selection.bg_fill),
                                                )
                                                .clicked()
                                        {
                                            action = Some(Action::Play(self.selected));
                                        }
                                    });
                                    ui.label(format!("{} · Version {}", h.author, h.version));
                                    ui.add_space(6.);
                                    ui.label(h.description);
                                    for picture in &mut self.pictures {
                                        match picture {
                                            Picture::Image { data, texture } => {
                                                let tex = texture.get_or_insert_with(|| {
                                                    ui.ctx().load_texture(
                                                        "hack screenshot",
                                                        data.clone(),
                                                        TextureOptions::NEAREST,
                                                    )
                                                });
                                                ui.add(
                                                    egui::Image::new(&*tex)
                                                        .max_width(ui.available_width()),
                                                );
                                            }
                                            Picture::Error(e) => {
                                                ui.label(e.as_str());
                                            }
                                        }
                                    }
                                    if self.pictures.len() < h.screenshot_count && !busy {
                                        ui.weak("Loading screenshot…");
                                    }
                                }
                                if !status.is_empty() {
                                    ui.label(status);
                                }
                            });
                    });
                });
            });
        if open { action } else { Some(Action::Close) }
    }
}
