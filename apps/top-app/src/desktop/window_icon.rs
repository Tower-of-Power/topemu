// SPDX-License-Identifier: MPL-2.0
use std::io::{self, Cursor};

use top_platform_sdl::Window;

pub(super) fn set(mut window: Window) -> Window {
    if let Err(error) = apply(&mut window) {
        super::say(&format!("Could not set the window icon: {error}"));
    }
    window
}

fn apply(window: &mut Window) -> io::Result<()> {
    let icon = include_bytes!("../../../../assets/icon/topemu-256.png");
    let mut reader = png::Decoder::new(Cursor::new(icon)).read_info()?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| io::Error::other("Window icon is too large"))?;
    let mut pixels = vec![0; size];
    let frame = reader.next_frame(&mut pixels)?;
    if frame.color_type != png::ColorType::Rgba || frame.bit_depth != png::BitDepth::Eight {
        return Err(io::Error::other("Window icon must be an RGBA8 PNG"));
    }
    top_platform_sdl::set_window_icon(window, [frame.width, frame.height], &mut pixels)
}
