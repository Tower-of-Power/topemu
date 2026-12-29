// SPDX-License-Identifier: MPL-2.0
//! # `PowerVR2` `Play`-only internal resolution options (`GPU-07`)
//!
//! ## Overview
//!
//! Provides the validated, frontend-ready [`Pvr2RenderOptions`] configuration
//! (`DESK-04`, `PERF-09`) enforcing the `ADR-0096` §3 and `ADR-0076` §2 rule
//! that internal resolution scaling (`2x..=8x`) is strictly a `Play`-profile
//! visual enhancement and is **never** permitted under
//! [`ExecutionProfile::Exact`].
//!
//! Also wires [`Pvr2RenderOptions`] end-to-end through `PowerVR2` snapshot
//! translation, `Draw3d` execution, and native-resolution RTT VRAM writeback
//! (`GPU-06` + `GPU-07`) so upscaled `Play` frames downsample cleanly back to
//! native dimensions before entering guest VRAM.
//!
//! ## Behaviour and quirks
//!
//! 1. **Explicit refusal outside `Play`, never silent clamping.** Passing any
//!    [`ResolutionScale`] above `1x` with [`ExecutionProfile::Exact`] returns
//!    `Err(TranslateError::ScaleForbiddenInExact(_))`, and with any other
//!    non-`Play` profile (such as [`ExecutionProfile::Fast`]) returns
//!    `Err(TranslateError::ScaleRequiresPlayProfile { .. })` (`ADR-0096` §3.3).
//! 2. **Savestate isolation.** [`Pvr2RenderOptions`] lives strictly in the
//!    host graphics layer (`top-gfx`) and never enters `top-core` or
//!    `top-state` savestate identity (`ADR-0096` §3.4).
//! 3. **Native-sized RTT readback.** When `resolution_scale > 1x`,
//!    [`Pvr2RenderOptions::render_to_vram`] renders internally at
//!    `(width * scale, height * scale)` and delegates to [`RttReadback`] to
//!    downsample back to `(width, height)` before applying `SCALER_CTL`,
//!    `Y_COEFF`, 4×4 Bayer dithering, and VRAM format packing plus surgical
//!    [`GpuTextureAtlas`] invalidation.
//!
//! ## References
//!
//! 1. `docs/adr/0096-gpu-3d-draw-path-and-frame-comparison.md` (§3)
//! 2. `docs/adr/0076-execution-profiles-and-downgrade.md` (§§2–4)
//! 3. `docs/research/dc/plan.md` (tickets `GPU-07`, `DESK-04`, `PERF-09`)

#![forbid(unsafe_code)]

use std::fmt;

use top_pvr2::scene::Snapshot;
use top_pvr2_format::VramGeometry;

use crate::Rect;
use crate::draw3d::{
    Draw3dError, ExecutionProfile, ReadbackFrame, ResolutionScale, SoftwareFallbackBackend,
    TargetPixelFormat,
};
use crate::pvr2::atlas::GpuTextureAtlas;
use crate::pvr2::rtt::{RttReadback, RttReadbackError, RttWritebackReport};
use crate::pvr2::translate::{
    TranslateConfig, TranslateError, TranslatedFrame, translate_snapshot_with_atlas,
};

/// Validated `PowerVR2` rendering options for `GPU-07` (`DESK-04` / `PERF-09`).
///
/// Pairs an [`ExecutionProfile`] with an internal [`ResolutionScale`]
/// (`1x..=8x`), target pixel format, and optional native-space user clip
/// rectangle. Never silently clamps or downgrades a forbidden scale under
/// [`ExecutionProfile::Exact`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pvr2RenderOptions {
    profile: ExecutionProfile,
    resolution_scale: ResolutionScale,
    pixel_format: TargetPixelFormat,
    user_clip: Option<Rect>,
}

impl Default for Pvr2RenderOptions {
    fn default() -> Self {
        Self::exact()
    }
}

impl Pvr2RenderOptions {
    /// Supported integer internal resolution scale factors (`1x..=8x`).
    pub const SUPPORTED_FACTORS: [u8; 8] = [1, 2, 3, 4, 5, 6, 7, 8];

    /// Construct native `1x` options for [`ExecutionProfile::Exact`].
    #[must_use]
    pub const fn exact() -> Self {
        Self {
            profile: ExecutionProfile::Exact,
            resolution_scale: ResolutionScale::NATIVE,
            pixel_format: TargetPixelFormat::Rgba8888,
            user_clip: None,
        }
    }

    /// Construct [`ExecutionProfile::Play`] options at `resolution_scale`
    /// (`1x..=8x`).
    #[must_use]
    pub const fn play(resolution_scale: ResolutionScale) -> Self {
        Self {
            profile: ExecutionProfile::Play,
            resolution_scale,
            pixel_format: TargetPixelFormat::Rgba8888,
            user_clip: None,
        }
    }

    /// Construct validated options for `profile` and `resolution_scale`.
    ///
    /// # Errors
    ///
    /// Returns [`TranslateError::ScaleForbiddenInExact`] when `profile` is
    /// [`ExecutionProfile::Exact`] and `resolution_scale > 1x`, or
    /// [`TranslateError::ScaleRequiresPlayProfile`] for any other non-`Play`
    /// profile paired with `resolution_scale > 1x` (`ADR-0096` §3.3).
    pub const fn new(
        profile: ExecutionProfile,
        resolution_scale: ResolutionScale,
    ) -> Result<Self, TranslateError> {
        if !resolution_scale.is_allowed_in_profile(profile) {
            return Err(match profile {
                ExecutionProfile::Exact => TranslateError::ScaleForbiddenInExact(resolution_scale),
                other => TranslateError::ScaleRequiresPlayProfile {
                    scale: resolution_scale,
                    profile: other,
                },
            });
        }
        Ok(Self {
            profile,
            resolution_scale,
            pixel_format: TargetPixelFormat::Rgba8888,
            user_clip: None,
        })
    }

    /// Construct validated [`ExecutionProfile::Play`] options from an integer
    /// scale `factor` (`1..=8`).
    ///
    /// # Errors
    ///
    /// Returns [`TranslateError::DrawList`] wrapping
    /// [`Draw3dError::InvalidScale`] when `factor` is outside `1..=8`.
    pub const fn play_factor(factor: u8) -> Result<Self, TranslateError> {
        match ResolutionScale::new(factor) {
            Ok(scale) => Ok(Self::play(scale)),
            Err(err) => Err(TranslateError::DrawList(err)),
        }
    }

    /// Construct validated options from `profile` and an integer scale
    /// `factor` (`1..=8`).
    ///
    /// # Errors
    ///
    /// Returns [`TranslateError::DrawList`] (`InvalidScale`) when `factor` is
    /// outside `1..=8`, or [`TranslateError::ScaleForbiddenInExact`] when
    /// `profile` is [`ExecutionProfile::Exact`] and `factor > 1`.
    pub const fn for_profile_and_factor(
        profile: ExecutionProfile,
        factor: u8,
    ) -> Result<Self, TranslateError> {
        match ResolutionScale::new(factor) {
            Ok(scale) => Self::new(profile, scale),
            Err(err) => Err(TranslateError::DrawList(err)),
        }
    }

    /// Parse a frontend scale option key (`"1x"`..=`"8x"`) into a validated
    /// [`ResolutionScale`] (`DESK-04`).
    #[must_use]
    pub fn parse_scale_key(key: &str) -> Option<ResolutionScale> {
        let digits = key.strip_suffix('x')?;
        let factor = digits.parse::<u8>().ok()?;
        ResolutionScale::new(factor).ok()
    }

    /// Active execution profile.
    #[must_use]
    pub const fn profile(self) -> ExecutionProfile {
        self.profile
    }

    /// Validated internal resolution scale (`1x..=8x`).
    #[must_use]
    pub const fn resolution_scale(self) -> ResolutionScale {
        self.resolution_scale
    }

    /// Render target pixel format.
    #[must_use]
    pub const fn pixel_format(self) -> TargetPixelFormat {
        self.pixel_format
    }

    /// Optional native-space user clip rectangle.
    #[must_use]
    pub const fn user_clip(self) -> Option<Rect> {
        self.user_clip
    }

    /// Return `true` when running under [`ExecutionProfile::Exact`].
    #[must_use]
    pub const fn is_exact_profile(self) -> bool {
        matches!(self.profile, ExecutionProfile::Exact)
    }

    /// Return `true` when internal resolution scaling above `1x` is enabled
    /// (visual enhancement, ineligible for `Exact` / integrity claims).
    #[must_use]
    pub const fn is_enhancement(self) -> bool {
        !self.resolution_scale.is_exact_compatible()
    }

    /// Override the target pixel format.
    #[must_use]
    pub const fn with_pixel_format(mut self, pixel_format: TargetPixelFormat) -> Self {
        self.pixel_format = pixel_format;
        self
    }

    /// Restrict emitted draw calls to `clip` in native pixels.
    #[must_use]
    pub const fn with_user_clip(mut self, clip: Rect) -> Self {
        self.user_clip = Some(clip);
        self
    }

    /// Re-verify profile and resolution scale compatibility.
    ///
    /// # Errors
    ///
    /// Returns [`TranslateError::ScaleForbiddenInExact`] when `Exact` is paired
    /// with a scale above `1x`, or [`TranslateError::ScaleRequiresPlayProfile`]
    /// when any other non-`Play` profile is paired with a scale above `1x`.
    pub const fn validate(self) -> Result<(), TranslateError> {
        if !self.resolution_scale.is_allowed_in_profile(self.profile) {
            return Err(match self.profile {
                ExecutionProfile::Exact => {
                    TranslateError::ScaleForbiddenInExact(self.resolution_scale)
                }
                other => TranslateError::ScaleRequiresPlayProfile {
                    scale: self.resolution_scale,
                    profile: other,
                },
            });
        }
        Ok(())
    }

    /// Build a validated [`TranslateConfig`] for native render target
    /// `(width, height)`.
    ///
    /// # Errors
    ///
    /// Returns [`TranslateError::ScaleForbiddenInExact`] when `Exact` is paired
    /// with a scale above `1x`, or [`TranslateError::ScaleRequiresPlayProfile`]
    /// when any other non-`Play` profile is paired with a scale above `1x`.
    pub const fn to_translate_config(
        self,
        width: u32,
        height: u32,
    ) -> Result<TranslateConfig, TranslateError> {
        let mut config = match TranslateConfig::for_profile(
            width,
            height,
            self.profile,
            self.resolution_scale,
        ) {
            Ok(cfg) => cfg,
            Err(err) => return Err(err),
        };
        config.pixel_format = self.pixel_format;
        config.user_clip = self.user_clip;
        Ok(config)
    }

    /// Translate `snapshot` under `self` and execute it on `backend` using
    /// `atlas`, returning the rendered frame at
    /// `(width * scale, height * scale)`.
    ///
    /// # Errors
    ///
    /// Returns [`TranslateError`] if validation, translation, or backend
    /// execution fails.
    pub fn render_snapshot(
        self,
        snapshot: &Snapshot<'_>,
        native_size: [u32; 2],
        atlas: &mut GpuTextureAtlas,
        backend: &mut SoftwareFallbackBackend,
    ) -> Result<Pvr2RenderOutput, TranslateError> {
        let config = self.to_translate_config(native_size[0], native_size[1])?;
        let translated = translate_snapshot_with_atlas(snapshot, config, atlas)?;
        let frame =
            backend.submit_and_readback_with_textures(&translated.draw_list, Some(atlas))?;
        Ok(Pvr2RenderOutput { translated, frame })
    }

    /// Translate and render `snapshot` under `self`, downsample back to native
    /// dimensions when `resolution_scale > 1x`, pack into guest `memory` via
    /// [`RttReadback`], and surgically invalidate touched VRAM pages in
    /// `atlas`.
    ///
    /// # Errors
    ///
    /// Returns [`Pvr2VramRenderError`] if translation, execution,
    /// downsampling, or VRAM writeback fails.
    pub fn render_to_vram(
        self,
        snapshot: &Snapshot<'_>,
        native_size: [u32; 2],
        geometry: VramGeometry,
        memory: &mut [u8],
        atlas: &mut GpuTextureAtlas,
        backend: &mut SoftwareFallbackBackend,
    ) -> Result<Pvr2VramRenderOutput, Pvr2VramRenderError> {
        let output = self.render_snapshot(snapshot, native_size, atlas, backend)?;
        let writeback = RttReadback::from_registers(&snapshot.registers)
            .write_to_vram_and_invalidate(
                &output.frame,
                self.resolution_scale,
                geometry,
                memory,
                atlas,
            )?;
        Ok(Pvr2VramRenderOutput {
            translated: output.translated,
            frame: output.frame,
            writeback,
        })
    }
}

/// Output of translating and executing one `PowerVR2` frame under
/// [`Pvr2RenderOptions`].
#[derive(Clone, Debug)]
pub struct Pvr2RenderOutput {
    pub translated: TranslatedFrame,
    pub frame: ReadbackFrame,
}

/// Output of rendering a `PowerVR2` frame under [`Pvr2RenderOptions`] and
/// packing it back into native-resolution guest VRAM (`GPU-06` + `GPU-07`).
#[derive(Clone, Debug)]
pub struct Pvr2VramRenderOutput {
    pub translated: TranslatedFrame,
    pub frame: ReadbackFrame,
    pub writeback: RttWritebackReport,
}

/// Errors returned by [`Pvr2RenderOptions::render_to_vram`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pvr2VramRenderError {
    /// Snapshot translation or 3D backend execution failed.
    Translate(TranslateError),
    /// Native-resolution downsample or VRAM writeback failed.
    Writeback(RttReadbackError),
}

impl fmt::Display for Pvr2VramRenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Translate(err) => write!(f, "PVR2 render translation/execution failed: {err}"),
            Self::Writeback(err) => write!(f, "PVR2 RTT VRAM writeback failed: {err}"),
        }
    }
}

impl std::error::Error for Pvr2VramRenderError {}

impl From<TranslateError> for Pvr2VramRenderError {
    fn from(err: TranslateError) -> Self {
        Self::Translate(err)
    }
}

impl From<Draw3dError> for Pvr2VramRenderError {
    fn from(err: Draw3dError) -> Self {
        Self::Translate(TranslateError::from(err))
    }
}

impl From<RttReadbackError> for Pvr2VramRenderError {
    fn from(err: RttReadbackError) -> Self {
        Self::Writeback(err)
    }
}

/// Convenience alias matching `Pvr2RenderOptions` for `Play` configuration.
pub type Pvr2PlayConfig = Pvr2RenderOptions;
