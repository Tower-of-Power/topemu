// SPDX-License-Identifier: MPL-2.0
use top_host_api::{AvInfo, FrameRef, PixelFormat, Ratio};
use top_libretro_abi as abi;

use super::Environment;

#[allow(clippy::cast_precision_loss)] // This is the libretro timing boundary.
fn ratio(ratio: Ratio) -> f64 {
    ratio.numerator as f64 / ratio.denominator.get() as f64
}

#[allow(clippy::cast_possible_truncation)] // The ABI gives geometry one float.
pub fn av(info: AvInfo) -> abi::SystemAvInfo {
    abi::SystemAvInfo {
        geometry: abi::GameGeometry {
            base_width: info.width,
            base_height: info.height,
            max_width: info.max_width,
            max_height: info.max_height,
            aspect_ratio: ratio(info.aspect) as f32,
        },
        timing: abi::SystemTiming {
            fps: ratio(info.fps),
            sample_rate: ratio(info.sample_rate),
        },
    }
}

pub fn negotiate(environment: Environment) -> PixelFormat {
    for (format, mut raw) in [
        (PixelFormat::Xrgb8888, abi::RETRO_PIXEL_FORMAT_XRGB8888),
        (PixelFormat::Rgb565, abi::RETRO_PIXEL_FORMAT_RGB565),
    ] {
        if environment.call(abi::RETRO_ENVIRONMENT_SET_PIXEL_FORMAT, &mut raw) {
            return format;
        }
    }
    PixelFormat::Rgb1555
}

/// The frontend may suppress video or audio for this run.
pub fn enabled(environment: Environment) -> i32 {
    let mut flags = 0i32;
    if !environment.call(abi::RETRO_ENVIRONMENT_GET_AUDIO_VIDEO_ENABLE, &mut flags) {
        flags = abi::RETRO_AV_ENABLE_VIDEO | abi::RETRO_AV_ENABLE_AUDIO;
    }
    flags
}

// Keep conversion after deinterlacing, and use the incoming pitch rather
// than treating a cropped or padded XRGB8888 frame as tightly packed.
pub fn deliver(
    packed: &mut Vec<u16>,
    callback: abi::VideoRefresh,
    frame: FrameRef<'_>,
    format: PixelFormat,
) {
    let (data, pitch) = match format {
        PixelFormat::Xrgb8888 => (frame.pixels.as_ptr().cast(), frame.pitch as usize),
        PixelFormat::Rgb565 | PixelFormat::Rgb1555 => {
            let rgb565 = format == PixelFormat::Rgb565;
            packed.clear();
            for row in frame
                .pixels
                .chunks(frame.pitch as usize)
                .take(frame.height as usize)
            {
                packed.extend(row[..frame.width as usize * 4].chunks_exact(4).map(|p| {
                    let word = u32::from_ne_bytes([p[0], p[1], p[2], p[3]]);
                    let red = (word >> 19) & 31;
                    let blue = (word >> 3) & 31;
                    let pixel = if rgb565 {
                        (red << 11) | (((word >> 10) & 63) << 5) | blue
                    } else {
                        (red << 10) | (((word >> 11) & 31) << 5) | blue
                    };
                    u16::try_from(pixel).unwrap_or_default()
                }));
            }
            (packed.as_ptr().cast(), frame.width as usize * 2)
        }
    };
    // SAFETY: data covers the advertised rows of native-endian pixels
    // and remains live through the synchronous callback.
    unsafe { callback(data, frame.width, frame.height, pitch) };
}
