// SPDX-License-Identifier: MPL-2.0
//! Host-only profiling for the software tile path. Timing never selects a
//! renderer or changes the guest. The buckets are mutually exclusive.

use std::time::{Duration, Instant};

use top_pvr2::scene::Snapshot;

use super::{
    AtlasStats, GpuTextureAtlas, Pvr2RenderOptions, TranslateError, translate_snapshot_with_atlas,
};
use crate::draw3d::{ReadbackFrame, SoftwareFallbackBackend};

#[derive(Debug, Clone, Copy, Default)]
pub struct RendererBudgetReport {
    /// Translation excluding measured atlas binds.
    pub translation: Duration,
    /// Texture lookup, decode, mip upload and binding.
    pub atlas: Duration,
    /// Validation, buffers, tile passes and synchronous readback.
    pub tiles: Duration,
    pub passes: usize,
    /// Cumulative counters and current footprint after submission.
    pub cache: AtlasStats,
}

impl RendererBudgetReport {
    /// Measure one submission, including the cost of starting and joining workers.
    ///
    /// # Errors
    /// Propagates profile, translation and draw errors.
    pub fn measure(
        snapshot: &Snapshot<'_>,
        size: [u32; 2],
        options: Pvr2RenderOptions,
        atlas: &mut GpuTextureAtlas,
        workers: usize,
    ) -> Result<(ReadbackFrame, Self), TranslateError> {
        let config = options.to_translate_config(size[0], size[1])?;
        let mut backend = SoftwareFallbackBackend::default().with_tile_workers(workers);
        let start = Instant::now();
        atlas.binding_time = Some(Duration::ZERO);
        let result = translate_snapshot_with_atlas(snapshot, config, atlas);
        let binding = atlas.binding_time.take().unwrap_or_default();
        let list = result?.draw_list;
        let draw = Instant::now();
        let frame = backend.submit_and_readback_with_textures(&list, Some(atlas))?;
        Ok((
            frame,
            Self {
                translation: (draw - start).saturating_sub(binding),
                atlas: binding,
                tiles: draw.elapsed(),
                passes: list.tile_passes().len(),
                cache: atlas.stats(),
            },
        ))
    }
}

/// Aggregate tile wall time for one worker count on a fixed scene.
#[derive(Debug, Default)]
pub struct TileScalingReport {
    pub workers: usize,
    pub fields: u32,
    pub passes: usize,
    pub elapsed: Duration,
}

impl TileScalingReport {
    pub fn record(&mut self, frame: RendererBudgetReport) {
        self.fields += 1;
        self.passes += frame.passes;
        self.elapsed += frame.tiles;
    }

    /// Ratio of mean time per field at the baseline to this worker count.
    #[must_use]
    pub fn speedup(&self, baseline: &Self) -> Option<f64> {
        if self.fields == 0 || baseline.fields == 0 || self.elapsed.is_zero() {
            return None;
        }
        Some(
            baseline.elapsed.as_secs_f64() * f64::from(self.fields)
                / (self.elapsed.as_secs_f64() * f64::from(baseline.fields)),
        )
    }
}
