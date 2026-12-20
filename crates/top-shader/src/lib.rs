// SPDX-License-Identifier: MPL-2.0
//! Slang preset loading and the built-in preset corpus.

#![cfg(any(target_os = "linux", target_os = "macos"))]

use std::{fmt, path::PathBuf};

use librashader::{
    FastHashMap, FilterMode, ImageFormat, WrapMode,
    preprocess::ShaderSource,
    presets::{
        PassMeta, PassResource, Scale2D, ScaleFactor, ScaleType, Scaling, ShaderFeatures,
        ShaderPreset, ShaderPresetPack, ShaderSourceLanguage, context::VideoDriver,
    },
};

pub use librashader::runtime::{Size, Viewport, gl};

/// Preset selection. The GL backend keeps its compiled form on the drawing device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Preset {
    BuiltIn(BuiltIn),
    /// LCD pixel grid aligned to the input Game Boy panel texels.
    GbPixelGrid,
    File(PathBuf),
}

impl Preset {
    /// Resolve a preset and its resources before handing it to the GL runtime.
    ///
    /// # Errors
    /// The file could not be parsed, a referenced resource could not be read,
    /// or the list of passes is invalid.
    pub fn load(&self) -> Result<ShaderPresetPack, String> {
        match self {
            Self::BuiltIn(builtin) => Ok(builtin.pack()),
            Self::GbPixelGrid => Ok(pack(
                include_str!("../presets/gb-pixel-grid.slang"),
                1,
                None,
            )),
            Self::File(path) => {
                let preset = ShaderPreset::try_parse_with_driver_context(
                    path,
                    ShaderFeatures::empty(),
                    VideoDriver::GlCore,
                )
                .map_err(|error| format!("preset parse error: {error}"))?;
                if preset.passes.is_empty()
                    || usize::try_from(preset.pass_count) != Ok(preset.passes.len())
                {
                    return Err("preset parse error: invalid shader pass list".into());
                }
                ShaderPresetPack::load_from_preset::<gl::error::FilterChainError>(preset)
                    .map_err(|error| error.to_string())
            }
        }
    }

    /// The output multiplier for a pixel-art scaler. Other presets run at viewport size.
    #[must_use]
    pub const fn scale(&self) -> Option<u32> {
        match self {
            Self::BuiltIn(BuiltIn::Scale2x) => Some(2),
            Self::BuiltIn(BuiltIn::Scale4x) => Some(4),
            _ => None,
        }
    }
}

impl fmt::Display for Preset {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BuiltIn(builtin) => out.write_str(builtin.name()),
            Self::GbPixelGrid => out.write_str("gb-pixel-grid"),
            Self::File(path) => write!(out, "{}", path.display()),
        }
    }
}

/// Presets shipped with the project, in corpus order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuiltIn {
    Scanlines,
    Scale2x,
    Scale4x,
}

impl BuiltIn {
    pub const ALL: [Self; 3] = [Self::Scanlines, Self::Scale2x, Self::Scale4x];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Scanlines => "scanlines",
            Self::Scale2x => "scale2x",
            Self::Scale4x => "scale4x",
        }
    }

    fn pack(self) -> ShaderPresetPack {
        let scale2x = include_str!("../presets/scale2x.slang");
        match self {
            Self::Scanlines => pack(include_str!("../presets/scanlines.slang"), 1, None),
            Self::Scale2x => pack(scale2x, 1, Some(2.0)),
            Self::Scale4x => pack(scale2x, 2, Some(2.0)),
        }
    }
}

fn pack(source: &str, pass_count: i32, input_scale: Option<f32>) -> ShaderPresetPack {
    let (common, stages) = source.split_once("#pragma stage vertex\n").unwrap();
    let (vertex, fragment) = stages.split_once("#pragma stage fragment\n").unwrap();
    let stage_source = ShaderSource {
        vertex: format!("{common}{vertex}"),
        fragment: format!("{common}{fragment}"),
        name: None,
        parameters: FastHashMap::default(),
        format: ImageFormat::R8G8B8A8Unorm,
    };
    let double_input = Scaling {
        scale_type: ScaleType::Input,
        factor: ScaleFactor::Float(input_scale.unwrap_or(1.0)),
    };
    ShaderPresetPack {
        language: ShaderSourceLanguage::Glsl,
        pass_count,
        passes: (0..pass_count)
            .map(|index| PassResource {
                meta: PassMeta {
                    id: index,
                    alias: None,
                    filter: FilterMode::Nearest,
                    wrap_mode: WrapMode::ClampToEdge,
                    frame_count_mod: 0,
                    srgb_framebuffer: false,
                    float_framebuffer: false,
                    mipmap_input: false,
                    scaling: Scale2D {
                        valid: index + 1 < pass_count,
                        x: double_input.clone(),
                        y: double_input.clone(),
                    },
                },
                data: stage_source.clone(),
            })
            .collect(),
        textures: Vec::new(),
        parameters: Vec::new(),
    }
}
