// SPDX-License-Identifier: MPL-2.0
//! Isolated desktop settings model and preview state for the Game Boy Pocket Camera
//! host image source. Kept decoupled from shared desktop UI files for clean merging
//! with the main Game Boy desktop integration (#817).
#![allow(
    dead_code,
    reason = "wired into desktop settings UI during #817 integration"
)]

use std::path::PathBuf;

use top_host_api::{
    EnhancementClass, GB_CAMERA_HEIGHT, GB_CAMERA_PIXELS, GB_CAMERA_WIDTH, OptionDef, OptionValue,
};
use top_runtime::{
    config::Config,
    gb_camera::{
        GbCameraError, GbCameraHost, GbCameraSource, ResampleFilter, TestPattern, WebcamBackend,
    },
};

/// Desktop configuration keys for Pocket Camera host image acquisition.
pub const GB_CAMERA_SOURCE_KEY: &str = "gb.camera.source";
pub const GB_CAMERA_PATTERN_KEY: &str = "gb.camera.pattern";
pub const GB_CAMERA_IMAGE_PATH_KEY: &str = "gb.camera.image_path";
pub const GB_CAMERA_WEBCAM_KEY: &str = "gb.camera.webcam";
pub const GB_CAMERA_FILTER_KEY: &str = "gb.camera.filter";

/// Build the desktop option definitions for Pocket Camera image-source selection.
#[must_use]
pub fn options() -> Vec<OptionDef> {
    vec![source_option(), pattern_option(), filter_option()]
}

#[must_use]
pub fn source_option() -> OptionDef {
    option_def(
        GB_CAMERA_SOURCE_KEY,
        "Pocket Camera source",
        "Choose where Pocket Camera captures its 128x112 greyscale input frame.",
        &[
            ("test_pattern", "Test pattern"),
            ("still_image", "Still image file"),
            ("webcam", "Webcam"),
        ],
    )
}

#[must_use]
pub fn pattern_option() -> OptionDef {
    option_def(
        GB_CAMERA_PATTERN_KEY,
        "Pocket Camera test pattern",
        "Built-in deterministic test pattern used when no image file or webcam is selected.",
        &[
            ("gradient_bars", "Gradient bars"),
            ("checkerboard", "Checkerboard"),
            ("crosshair", "Crosshair"),
        ],
    )
}

#[must_use]
pub fn filter_option() -> OptionDef {
    option_def(
        GB_CAMERA_FILTER_KEY,
        "Pocket Camera scaling",
        "Integer resampling filter used to normalize still images and webcam frames to 128x112.",
        &[("bilinear", "Bilinear"), ("nearest", "Nearest")],
    )
}

fn option_def(key: &str, label: &str, description: &str, values: &[(&str, &str)]) -> OptionDef {
    OptionDef {
        key: key.into(),
        label: label.into(),
        description: description.into(),
        category: Some("gb_camera".into()),
        values: values
            .iter()
            .map(|&(k, v)| OptionValue {
                key: k.into(),
                label: v.into(),
            })
            .collect(),
        default: values[0].0.into(),
        takes_effect_on_load: false,
        enhancement: Some(EnhancementClass::Configuration),
    }
}

/// Resolve the active [`GbCameraSource`] from per-game overrides or global config.
#[must_use]
pub fn resolve_source(config: &Config, game_key: Option<&str>) -> GbCameraSource {
    let lookup = |key: &str| -> Option<&str> {
        game_key
            .and_then(|game| config.game_options.get(game))
            .and_then(|table| table.get(key))
            .or_else(|| config.options.get(key))
            .map(String::as_str)
    };

    let filter = lookup(GB_CAMERA_FILTER_KEY)
        .and_then(ResampleFilter::from_key)
        .unwrap_or_default();

    match lookup(GB_CAMERA_SOURCE_KEY).unwrap_or("test_pattern") {
        "still_image" => {
            let path = lookup(GB_CAMERA_IMAGE_PATH_KEY)
                .filter(|raw| !raw.is_empty())
                .map(PathBuf::from);
            if let Some(path) = path {
                GbCameraSource::StillImage { path, filter }
            } else {
                GbCameraSource::TestPattern {
                    pattern: lookup(GB_CAMERA_PATTERN_KEY)
                        .and_then(TestPattern::from_key)
                        .unwrap_or_default(),
                }
            }
        }
        "webcam" => GbCameraSource::Webcam {
            device: lookup(GB_CAMERA_WEBCAM_KEY)
                .filter(|raw| !raw.is_empty())
                .map(ToOwned::to_owned),
            filter,
        },
        _ => GbCameraSource::TestPattern {
            pattern: lookup(GB_CAMERA_PATTERN_KEY)
                .and_then(TestPattern::from_key)
                .unwrap_or_default(),
        },
    }
}

/// Persist a [`GbCameraSource`] into either a per-game option table or global options.
pub fn apply_source(config: &mut Config, game_key: Option<&str>, source: &GbCameraSource) {
    let table = match game_key {
        Some(game) => config.game_options.entry(game.to_owned()).or_default(),
        None => &mut config.options,
    };

    match source {
        GbCameraSource::TestPattern { pattern } => {
            table.insert(GB_CAMERA_SOURCE_KEY.into(), "test_pattern".into());
            table.insert(GB_CAMERA_PATTERN_KEY.into(), pattern.as_str().into());
        }
        GbCameraSource::StillImage { path, filter } => {
            table.insert(GB_CAMERA_SOURCE_KEY.into(), "still_image".into());
            table.insert(
                GB_CAMERA_IMAGE_PATH_KEY.into(),
                path.to_string_lossy().into_owned(),
            );
            table.insert(GB_CAMERA_FILTER_KEY.into(), filter.as_str().into());
        }
        GbCameraSource::Webcam { device, filter } => {
            table.insert(GB_CAMERA_SOURCE_KEY.into(), "webcam".into());
            match device.as_deref().filter(|name| !name.is_empty()) {
                Some(name) => {
                    table.insert(GB_CAMERA_WEBCAM_KEY.into(), name.into());
                }
                None => {
                    table.remove(GB_CAMERA_WEBCAM_KEY);
                }
            }
            table.insert(GB_CAMERA_FILTER_KEY.into(), filter.as_str().into());
        }
    }
}

/// Non-modal status reported by the Pocket Camera settings view.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GbCameraStatus {
    Ready,
    WebcamUnavailable(String),
    ImageError(String),
}

/// Desktop settings view-model and RGBA preview state for Pocket Camera.
#[derive(Clone, Debug)]
pub struct GbCameraSettingsView {
    source: GbCameraSource,
    available_webcams: Vec<String>,
    status: GbCameraStatus,
    preview_rgba: Vec<u8>,
}

impl GbCameraSettingsView {
    /// Construct the desktop camera settings view from persisted config and detected devices.
    #[must_use]
    pub fn from_config(
        config: &Config,
        game_key: Option<&str>,
        available_webcams: Vec<String>,
    ) -> Self {
        Self {
            source: resolve_source(config, game_key),
            available_webcams,
            status: GbCameraStatus::Ready,
            preview_rgba: Vec::new(),
        }
    }

    #[must_use]
    pub const fn source(&self) -> &GbCameraSource {
        &self.source
    }

    #[must_use]
    pub fn available_webcams(&self) -> &[String] {
        &self.available_webcams
    }

    #[must_use]
    pub const fn status(&self) -> &GbCameraStatus {
        &self.status
    }

    #[must_use]
    pub fn preview_rgba(&self) -> &[u8] {
        &self.preview_rgba
    }

    #[must_use]
    pub const fn preview_dimensions() -> (usize, usize) {
        (GB_CAMERA_WIDTH, GB_CAMERA_HEIGHT)
    }

    pub fn select_test_pattern(&mut self, pattern: TestPattern) {
        self.source = GbCameraSource::TestPattern { pattern };
        self.status = GbCameraStatus::Ready;
    }

    pub fn select_still_image(&mut self, path: PathBuf, filter: ResampleFilter) {
        self.source = GbCameraSource::StillImage { path, filter };
        self.status = GbCameraStatus::Ready;
    }

    pub fn select_webcam(&mut self, device: Option<String>, filter: ResampleFilter) {
        self.source = GbCameraSource::Webcam { device, filter };
        self.status = GbCameraStatus::Ready;
    }

    /// Acquire one frame through `host` and expand its canonical `L8` pixels to `RGBA8`
    /// for settings-panel preview without blocking the emulation loop.
    pub fn refresh_preview<B: WebcamBackend>(&mut self, host: &mut GbCameraHost<B>) {
        host.set_source(self.source.clone());
        match host.acquire_frame() {
            Ok(l8) => {
                self.preview_rgba.clear();
                self.preview_rgba.reserve(GB_CAMERA_PIXELS * 4);
                for &v in l8.as_slice() {
                    self.preview_rgba.extend_from_slice(&[v, v, v, 0xff]);
                }
                self.status = GbCameraStatus::Ready;
            }
            Err(GbCameraError::WebcamUnavailable(message)) => {
                self.preview_rgba.clear();
                self.status = GbCameraStatus::WebcamUnavailable(message);
            }
            Err(error) => {
                self.preview_rgba.clear();
                self.status = GbCameraStatus::ImageError(error.to_string());
            }
        }
    }

    /// Persist the current selection back to `config`.
    pub fn save_to_config(&self, config: &mut Config, game_key: Option<&str>) {
        apply_source(config, game_key, &self.source);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_and_config_round_trip_global_and_per_game_sources() {
        let defs = options();
        assert_eq!(defs.len(), 3);
        assert!(defs.iter().all(OptionDef::allowed_in_integrity_mode));

        let mut config = Config::default();
        assert_eq!(
            resolve_source(&config, None),
            GbCameraSource::TestPattern {
                pattern: TestPattern::GradientBars,
            }
        );

        let global_img = GbCameraSource::StillImage {
            path: PathBuf::from("photo.ppm"),
            filter: ResampleFilter::Nearest,
        };
        apply_source(&mut config, None, &global_img);
        assert_eq!(resolve_source(&config, None), global_img);
        assert_eq!(resolve_source(&config, Some("gboycam")), global_img);

        let game_cam = GbCameraSource::Webcam {
            device: Some(String::from("cam0")),
            filter: ResampleFilter::Bilinear,
        };
        apply_source(&mut config, Some("gboycam"), &game_cam);
        assert_eq!(resolve_source(&config, Some("gboycam")), game_cam);
        assert_eq!(resolve_source(&config, None), global_img);
    }

    #[test]
    fn settings_view_generates_rgba_preview_and_handles_unavailable_webcam() {
        let config = Config::default();
        let mut view = GbCameraSettingsView::from_config(&config, None, Vec::new());
        let mut host = GbCameraHost::new(GbCameraSource::default());

        view.select_test_pattern(TestPattern::Crosshair);
        view.refresh_preview(&mut host);
        assert_eq!(*view.status(), GbCameraStatus::Ready);
        assert_eq!(view.preview_rgba().len(), GB_CAMERA_PIXELS * 4);
        assert_eq!(GbCameraSettingsView::preview_dimensions(), (128, 112));

        view.select_webcam(Some(String::from("video0")), ResampleFilter::Bilinear);
        view.refresh_preview(&mut host);
        assert!(matches!(
            view.status(),
            GbCameraStatus::WebcamUnavailable(_)
        ));
        assert!(view.preview_rgba().is_empty());
    }
}
