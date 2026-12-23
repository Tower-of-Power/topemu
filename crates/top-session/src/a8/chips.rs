// SPDX-License-Identifier: MPL-2.0
//! GTIA and POKEY inspectors of the Atari XEGS. The data and the debug render
//! are the Atari 5200's. A PAL field has 312 lines, and each standard has its
//! own POKEY clock and palette.

use top_host_api::{
    DebugError, GtiaRenderFrame, GtiaRenderOptions, GtiaView, PokeyMix, PokeyPotView, PokeyView,
};

use super::{A8Session, VideoStandard, palette::a8_pal_colour};
use crate::a5200::{
    gtia::{self, Render},
    pokey,
};

/// Ticks of one POKEY input clock.
const CLOCK_TICKS: u64 = 90;

impl A8Session {
    pub(super) fn gtia_snapshot(&self) -> Result<GtiaView, DebugError> {
        self.admit_debug()?;
        // Both standards show an unmixed code in the same colour (U-3367).
        Ok(gtia::view(
            &self.system.machine().gtia().inspect(),
            a8_pal_colour,
        ))
    }

    pub(super) fn pokey_snapshot(&self) -> Result<PokeyView, DebugError> {
        self.admit_debug()?;
        let chip = self.system.machine().pokey();
        let pots = chip.pot_state().map(|pot| PokeyPotView {
            latch: pot.latch,
            tracking: pot.tracking,
            above_threshold: pot.above_threshold,
        });
        let clock = self.staging.identity.video.ticks_per_second() / CLOCK_TICKS;
        Ok(pokey::view(
            &chip.inspect(),
            pots,
            u32::try_from(clock).map_err(|_| DebugError::Unavailable)?,
            PokeyMix::default(),
        ))
    }

    fn render(&self) -> Option<&Render> {
        self.staging.inspect.as_ref()?.obs.render.as_ref()
    }

    pub(super) fn render_options(&self) -> GtiaRenderOptions {
        self.render()
            .map_or(GtiaRenderOptions::OFF, |render| render.options)
    }

    pub(super) fn set_render_options(
        &mut self,
        options: GtiaRenderOptions,
    ) -> Result<(), DebugError> {
        self.admit_debug()?;
        let height = match self.staging.identity.video {
            VideoStandard::Ntsc => 262,
            VideoStandard::Pal => 312,
        };
        if options.enabled {
            match &mut self.debugger().obs.render {
                Some(render) => render.options = options,
                none => *none = Some(Render::new(options, height)),
            }
        } else if let Some(inspect) = &mut self.staging.inspect {
            inspect.obs.render = None;
            self.detach_idle_observer();
        }
        Ok(())
    }

    pub(super) fn render_frame(&self) -> Result<GtiaRenderFrame, DebugError> {
        self.admit_debug()?;
        self.render()
            .and_then(Render::frame)
            .ok_or(DebugError::Unavailable)
    }
}
