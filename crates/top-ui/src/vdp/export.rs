// SPDX-License-Identifier: MPL-2.0
//! Viewer exports use guest byte order, without UI zoom, grids or outlines.
use super::{color, decode};
use egui::{ColorImage, Response};
use std::{io, sync::Arc};
use top_host_api::VdpDebug;

#[derive(Clone, Debug)]
pub enum Action {
    SetPalette { index: u8, word: u16, locked: bool },
    ResetPaletteLocks,
    Save(Export),
}

#[derive(Clone, Debug)]
pub struct Export {
    /// A suffix; the app prepends the current game's title.
    pub name: String,
    pub data: ExportData,
}
#[derive(Clone, Debug)]
pub enum ExportData {
    Image(Arc<ColorImage>),
    Original {
        bytes: Vec<u8>,
        palette: Option<Vec<u8>>,
    },
}
impl Export {
    #[must_use]
    pub fn extension(&self) -> &'static str {
        match self.data {
            ExportData::Image(_) => "png",
            ExportData::Original { .. } => "bin",
        }
    }
}

/// Encode unmultiplied RGBA, preserving colour-zero transparency.
/// # Errors
/// Returns a PNG encoding error, including invalid dimensions.
pub fn png(image: &ColorImage) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(
            &mut bytes,
            u32::try_from(image.size[0]).map_err(io::Error::other)?,
            u32::try_from(image.size[1]).map_err(io::Error::other)?,
        );
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        let rgba: Vec<_> = image
            .pixels
            .iter()
            .flat_map(egui::Color32::to_srgba_unmultiplied)
            .collect();
        writer.write_image_data(&rgba)?;
    }
    Ok(bytes)
}

pub(super) fn menu(
    response: &Response,
    image: impl Fn() -> Arc<ColorImage>,
    name: &str,
    original: Option<(&str, &dyn Fn() -> ExportData)>,
    actions: &mut Vec<Action>,
) {
    response.context_menu(|ui| {
        if ui.button("Copy image").clicked() {
            ui.ctx().copy_image((*image()).clone());
            ui.close();
        }
        if ui.button("Save image…").clicked() {
            actions.push(Action::Save(Export {
                name: name.into(),
                data: ExportData::Image(image()),
            }));
            ui.close();
        }
        if let Some((tooltip, data)) = original
            && ui
                .button("Save original format…")
                .on_hover_text(tooltip)
                .clicked()
        {
            actions.push(Action::Save(Export {
                name: name.into(),
                data: data(),
            }));
            ui.close();
        }
    });
}

pub(super) fn sprite_image(v: VdpDebug<'_>, index: usize) -> Arc<ColorImage> {
    let sprite = decode::sprite(v, index);
    let size = [sprite.width * 8, sprite.height * decode::height(v)];
    let mut image = ColorImage::filled(size, egui::Color32::TRANSPARENT);
    for y in 0..size[1] {
        for x in 0..size[0] {
            image.pixels[y * size[0] + x] = color(
                v,
                sprite.name.palette,
                usize::from(decode::sprite_pixel(v, sprite, x, y)),
            );
        }
    }
    Arc::new(image)
}

pub(super) fn palette_image(v: VdpDebug<'_>) -> Arc<ColorImage> {
    let mut image = ColorImage::filled([16, 4], egui::Color32::BLACK);
    for (index, pixel) in image.pixels.iter_mut().enumerate() {
        let rgb = decode::rgb(decode::be_word(v.cram, index * 2), 0);
        *pixel = egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
    }
    Arc::new(image)
}

pub(super) fn palette(v: VdpDebug<'_>, line: Option<usize>) -> Vec<u8> {
    let range = line.map_or(0..64, |line| line * 16..(line + 1) * 16);
    range
        .flat_map(|index| (decode::be_word(v.cram, index * 2) & 0xeee).to_be_bytes())
        .collect()
}

pub(super) fn sprite_raw(v: VdpDebug<'_>, index: usize) -> ExportData {
    let sprite = decode::sprite(v, index);
    let mut bytes = Vec::new();
    // Stored pattern sequence is column-major; flips affect display only.
    // Interlace patterns contain two consecutive 32-byte physical tiles.
    for col in 0..sprite.width {
        for row in 0..sprite.height {
            let tile = (sprite.name.tile + col * sprite.height + row) & 2047;
            let start = decode::pattern_address(v, tile, decode::pattern_bank(v, 3));
            for offset in (0..decode::height(v) * 4).step_by(2) {
                bytes.extend_from_slice(&decode::word(v, start + offset).to_be_bytes());
            }
        }
    }
    ExportData::Original {
        bytes,
        palette: Some(palette(v, Some(sprite.name.palette))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::Probe;
    #[test]
    fn sprite_png_has_native_dimensions_and_colour_zero_is_transparent() {
        let fixture = super::super::fixture::Synthetic::default();
        let v = fixture.vdp().unwrap();
        let image = sprite_image(v, 0);
        assert_eq!(image.size, [16, 16]);
        let encoded = png(&image).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(encoded))
            .read_info()
            .unwrap();
        let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut rgba).unwrap();
        assert_eq!(
            (info.width, info.height, info.color_type),
            (16, 16, png::ColorType::Rgba)
        );
        assert_eq!(rgba[3], 255);
        assert_eq!(&rgba[8..12], &[0, 0, 0, 0]);
    }
    #[test]
    fn sprite_original_is_guest_order_column_major_and_ignores_flips() {
        let mut ram = vec![0; 65536];
        for tile in 1_u8..=4 {
            for offset in 0_u8..32 {
                ram[(usize::from(tile) * 32 + usize::from(offset)) ^ 1] = tile * 32 + offset;
            }
        }
        // 2×2 sprite, tile 1, both flips, palette 2.
        ram[0xd004..0xd006].copy_from_slice(&0x5801_u16.to_le_bytes());
        let mut sat = [[0; 4]; 80];
        sat[0] = [128, 0, 0, 5];
        let cram: Vec<_> = (0_u16..64)
            .flat_map(|i| ((i * 2) & 0xeee).to_be_bytes())
            .collect();
        let mut registers = [0; 24];
        registers[1] = 4;
        registers[5] = 0x68;
        let v = VdpDebug {
            vram: &ram,
            cram: &cram,
            vsram: &[],
            registers,
            sat_cache: &sat,
            raster: [0; 2],
            sprite_line: 0,
            sprite_selected: &[],
            sprite_masked: false,
            sprite_flags: 0,
        };
        let ExportData::Original {
            bytes,
            palette: Some(palette),
        } = sprite_raw(v, 0)
        else {
            panic!("original");
        };
        assert_eq!(bytes, (32_u8..160).collect::<Vec<_>>());
        assert_eq!(palette, cram[64..96]);
        // First column's top/bottom then second column's top/bottom.
        assert_eq!(
            [bytes[0], bytes[32], bytes[64], bytes[96]],
            [32, 64, 96, 128]
        );
    }
}
