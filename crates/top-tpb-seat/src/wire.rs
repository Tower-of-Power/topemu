// SPDX-License-Identifier: MPL-2.0
//! TPB1 metadata and cut validation. Decode into fresh storage before
//! replacing any part of the last good observation.

use std::num::NonZeroU64;

use serde_json::Value;
use top_host_api::{AvInfo, CoreInfo, Ratio};

use crate::{Fault, process::Reply};

pub(super) fn number(header: &Value, key: &str) -> Result<u64, Fault> {
    header[key].as_u64().ok_or(Fault::Protocol)
}

fn names(header: &Value, key: &str) -> Result<Vec<String>, Fault> {
    let list = header[key]
        .as_array()
        .filter(|v| v.len() <= 64)
        .ok_or(Fault::Protocol)?;
    let mut result: Vec<String> = Vec::new();
    for item in list {
        let name = item.as_str().ok_or(Fault::Protocol)?;
        if name.trim().is_empty()
            || name.len() > 128
            || result.iter().any(|s| s.eq_ignore_ascii_case(name))
        {
            return Err(Fault::Protocol);
        }
        result.push(name.to_owned());
    }
    Ok(result)
}

fn reduced(num: u64, den: u64) -> Ratio {
    let (mut a, mut b) = (num, den);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    Ratio {
        numerator: num / a,
        denominator: NonZeroU64::new(den / a).unwrap_or(NonZeroU64::MIN),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Size {
    pub width: u32,
    pub height: u32,
}

impl Size {
    fn parse(header: &Value) -> Result<Self, Fault> {
        let dimension = |key| {
            u32::try_from(number(header, key)?)
                .ok()
                .filter(|n| (1..=4096).contains(n))
                .ok_or(Fault::Protocol)
        };
        let width = dimension("width")?;
        let height = dimension("height")?;
        if width * height > 8_847_360 {
            return Err(Fault::Protocol);
        }
        Ok(Self { width, height })
    }

    pub fn aspect(self) -> Ratio {
        reduced(self.width.into(), self.height.into())
    }
}

pub(super) struct Hello {
    pub info: CoreInfo,
    pub initial: Size,
    pub buttons: Vec<String>,
    pub state: bool,
    pub inspect: bool,
    pub stride: usize,
    fps: Ratio,
    sample_rate: Ratio,
}

impl Hello {
    pub fn parse(reply: Reply) -> Result<Self, Fault> {
        let header = reply.header_only()?;
        let num = number(&header, "fps_num")?;
        let den = number(&header, "fps_den")?;
        let hz = number(&header, "audio_rate_hz")?;
        if number(&header, "protocol")? != 1
            || number(&header, "audio_channels")? != 2
            || !(8000..=384_000).contains(&hz)
            || den == 0
            || num < den
            || num > den.saturating_mul(1000)
        {
            return Err(Fault::Protocol);
        }
        let stride = match header["pixel_format"].as_str() {
            Some("rgb24") => 3,
            Some("rgba32") => 4,
            _ => return Err(Fault::Protocol),
        };
        let name = header["name"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or(Fault::Protocol)?;
        let capabilities = names(&header, "capabilities")?;
        Ok(Self {
            info: CoreInfo {
                name: name.into(),
                version: "TPB1".into(),
                // TPB1 has no port build-id field.
                build_id: String::new(),
                systems: vec!["native".into()],
                content_types: Vec::new(),
            },
            initial: Size::parse(&header)?,
            buttons: names(&header, "buttons")?,
            state: capabilities.iter().any(|name| name == "state"),
            inspect: capabilities.iter().any(|name| name == "inspect"),
            stride,
            fps: reduced(num, den),
            sample_rate: reduced(hz, 1),
        })
    }

    pub fn av(&self, size: Size) -> AvInfo {
        AvInfo {
            width: size.width,
            height: size.height,
            max_width: 4096,
            max_height: 4096,
            aspect: size.aspect(),
            fps: self.fps,
            sample_rate: self.sample_rate,
        }
    }
}

pub(super) struct Observation {
    pub frame: u64,
    pub size: Size,
    pub pixels: Vec<u8>,
    pub samples: Vec<[i16; 2]>,
}

impl Observation {
    pub fn cold(size: Size) -> Self {
        Self {
            frame: 0,
            size,
            pixels: Vec::new(),
            samples: Vec::new(),
        }
    }

    pub fn decode(
        reply: Reply,
        stride: usize,
        frame: u64,
        restore: Option<(Size, &[u8])>,
    ) -> Result<Self, Fault> {
        let Reply { header, binary } = reply;
        let size = Size::parse(&header)?;
        if number(&header, "frame_count")? != frame
            || restore.is_some_and(|(saved, _)| saved != size)
        {
            return Err(Fault::BadCut);
        }
        let video =
            usize::try_from(number(&header, "video_bytes")?).map_err(|_| Fault::Protocol)?;
        let audio = if restore.is_some() {
            0
        } else {
            usize::try_from(number(&header, "audio_bytes")?).map_err(|_| Fault::Protocol)?
        };
        if video.checked_add(audio) != Some(binary.len()) || audio % 4 != 0 {
            return Err(Fault::Protocol);
        }
        let (raster, pcm) = binary.split_at(video);
        let pixels = if let (0, Some((_, cached))) = (video, restore) {
            cached.to_vec()
        } else {
            if video != (size.width * size.height) as usize * stride {
                return Err(Fault::Protocol);
            }
            raster
                .chunks_exact(stride)
                .flat_map(|p| u32::from_be_bytes([0, p[0], p[1], p[2]]).to_ne_bytes())
                .collect()
        };
        let samples = pcm
            .chunks_exact(4)
            .map(|p| {
                [
                    i16::from_le_bytes([p[0], p[1]]),
                    i16::from_le_bytes([p[2], p[3]]),
                ]
            })
            .collect();
        Ok(Self {
            frame,
            size,
            pixels,
            samples,
        })
    }
}
