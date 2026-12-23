// SPDX-License-Identifier: MPL-2.0
//! ANTIC, GTIA and POKEY inspectors of the Atari XEGS. The data, the collectors
//! and the debug render are the Atari 5200's. A PAL field has 312 lines, and each standard has its
//! own POKEY clock and palette.

use core::num::NonZeroU32;

use top_host_api::{
    A5200DisplayListView, A5200DisplayPicture, A5200DmaView, A5200VideoEvent, DebugError,
    GtiaRenderFrame, GtiaRenderOptions, GtiaView, PokeyMix, PokeyPotView, PokeyView,
};

use super::{A8Crop, A8Session, VideoStandard, palette::a8_pal_colour};
use crate::a5200::{
    display_list, dma,
    gtia::{self, Render},
    pokey::{self, Monitor},
};

/// Ticks of one POKEY input clock.
const CLOCK_TICKS: u64 = 90;

impl A8Session {
    const fn field_lines(&self) -> usize {
        match self.staging.identity.video {
            VideoStandard::Ntsc => 262,
            VideoStandard::Pal => 312,
        }
    }

    fn video_events(&self) -> &[A5200VideoEvent] {
        self.staging
            .inspect
            .as_ref()
            .and_then(|inspect| inspect.obs.video.as_ref())
            .map_or(&[], dma::Capture::last_frame)
    }

    pub(super) fn dma_view(&self) -> Result<A5200DmaView, DebugError> {
        self.admit_debug()?;
        Ok(dma::project(self.video_events(), self.field_lines()))
    }

    pub(super) fn display_list_view(&self) -> Result<A5200DisplayListView, DebugError> {
        self.admit_debug()?;
        let events = self.video_events();
        let frame = events.last().map(|event| event.position.frame);
        let layout = self.system.machine().antic_memory_layout();
        let picture = self.retained_picture().and_then(|picture| {
            (Some(picture.field?.index) == frame).then(|| A5200DisplayPicture {
                top_line: match self.settings.crop {
                    A8Crop::Active => 8,
                    A8Crop::FullRaster => 0,
                },
                width: picture.width,
                height: picture.height,
                xrgb: picture.pixels.to_vec(),
            })
        });
        Ok(display_list::view(
            events,
            (layout.charset, layout.player_missile, layout.single_line),
            |address| self.peek_cpu(address),
            picture,
        ))
    }

    pub(super) fn set_video_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        if enabled {
            self.debugger()
                .obs
                .video
                .get_or_insert_with(Default::default);
        } else if let Some(inspect) = &mut self.staging.inspect {
            inspect.obs.video = None;
            self.detach_idle_observer();
        }
        Ok(())
    }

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
            self.monitor()
                .map_or_else(PokeyMix::default, |monitor| monitor.mix),
        ))
    }

    /// The host playback mixer, present only while a channel is silenced.
    pub(super) fn monitor(&self) -> Option<&Monitor> {
        self.staging.inspect.as_ref()?.obs.monitor.as_ref()
    }

    pub(super) fn set_pokey_presentation(&mut self, mix: PokeyMix) -> Result<(), DebugError> {
        self.admit_debug()?;
        if mix.audible() != [true; 4] {
            let grid = u32::try_from(self.staging.identity.video.ticks_per_second())
                .ok()
                .and_then(NonZeroU32::new)
                .ok_or(DebugError::Unavailable)?;
            match &mut self.debugger().obs.monitor {
                Some(monitor) => monitor.mix = mix,
                none => *none = Some(Monitor::new(mix, grid)),
            }
        } else if let Some(inspect) = &mut self.staging.inspect {
            // A selection that silences nothing needs no second mixer.
            inspect.obs.monitor = None;
            self.detach_idle_observer();
        }
        Ok(())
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
        let height = self.field_lines();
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
