// SPDX-License-Identifier: MPL-2.0
//! Standalone NES session on the exclusive NES grid (ADR-0029 §§7–9).

mod cheats;
mod debug;
mod desktop;
mod fm2;
mod host;
mod movie;
mod saves;
mod state;

#[cfg(test)]
mod board_apu_view_tests;
#[cfg(test)]
mod fm2_tests;
#[cfg(test)]
mod ppu_view_tests;
#[cfg(test)]
mod tests;

pub use crate::debug::{
    nes::{
        NesAccess, NesBreak, NesCdl, NesProfileEntry, NesProfileKey, NesStep, NesStop,
        NesTraceEntry,
    },
    nes_apu::{
        MAX_NES_DMC_FETCH_LOG, NesApuMix, NesApuView, NesAudioChannel, NesDmcFetchEntry,
        NesDmcFetchLogView,
    },
    nes_board::{
        MAX_NES_A12_LOG, NesA12EdgeDirection, NesA12EdgeEntry, NesA12LogView, NesBoardView,
    },
    nes_cpu::{NesCpuView, NesListingRow},
    nes_events::{
        MAX_NES_EVENT_FRAMES, MAX_NES_FRAME_EVENTS, NesEventFrame, NesEventGrid, NesEventKind,
        NesEventsView, NesFrameEvent,
    },
    nes_ppu::{
        NES_NAMETABLE_CANVAS_HEIGHT, NES_NAMETABLE_CANVAS_WIDTH, NES_VIEWPORT_HEIGHT,
        NES_VIEWPORT_WIDTH, NesChrPaletteSelect, NesChrView, NesNametablePlane, NesNametableView,
        NesOamSprite, NesOamView, NesPaletteEntry, NesPaletteMetadata, NesPaletteView, NesPpuView,
        NesScanlineSpriteSummary, NesScrollCoords, NesScrollOverlay, NesViewportRect,
        decode_tile_2bpp,
    },
};
pub use cheats::NesCheatError;
pub use debug::NesEditRecord;
pub use desktop::{
    NES_3D_KEY, NES_ASPECT_KEY, NES_CONSOLE_KEY, NES_EXPANSION_AUDIO_MOD_KEY, NES_FAMILY_TRAINER_A,
    NES_FAMILY_TRAINER_B, NES_FOUR_SCORE, NES_HORI_4P, NES_JOYPAD, NES_NTSC_FILTER_KEY,
    NES_OVERSCAN_CROP_KEY, NES_PALETTE_DATA_KEY, NES_PALETTE_FILE_KEY, NES_PALETTE_KEY,
    NES_PORT_KEYS, NES_PORT1_KEY, NES_PORT2_KEY, NES_POWER_ON_RAM_KEY, NES_POWER_PAD_A,
    NES_POWER_PAD_B, NES_REGION_KEY, NES_RUN_AHEAD_KEY, NES_SNES_MOUSE, NES_SPRITE_LIMIT_KEY,
    NES_VAUS, NES_ZAPPER, Nes3dView, NesBootError, NesBootOptions, NesConsoleChoice, NesCropPreset,
    NesPaletteMode, NesPowerOnRamChoice, NesRegionChoice, encode_pal_hex, nes_option_schema,
    nes_port_device_from_option, nes_port_device_key,
};
pub use fm2::{Fm2Error, Fm2Frame, Fm2Header, Fm2Movie, Fm2Unsupported, import_fm2, parse_fm2};
pub use host::NesOutput;
pub use movie::{NES_FRAME_CONVENTION, NesMovie, NesMovieEntry};
pub use saves::NesSaveWrite;
pub use state::NesPeerIdentity;
pub use top_core::nes::{
    ApuDebugSnapshot, ApuDmcView, ApuEnvelopeView, ApuFrameCounterView, ApuNoiseView, ApuPulseView,
    ApuStems, ApuTriangleView, NesApuRevision, NesApuSnapshot, NesBoardIrqState, NesBoardKind,
    NesBoardRegisters, NesBoardSnapshot, NesChrBankMap, NesChrBankSelect, NesDebugEvent,
    NesDmcDmaSnapshot, NesExpansionAudioSample, NesExpansionAudioSnapshot, NesFdsAudioSnapshot,
    NesFdsEnvelopeView, NesMemory, NesMemoryChange, NesMmc5AudioSnapshot, NesMmc5PcmView,
    NesMmc5PulseView, NesN163AudioSnapshot, NesN163ChannelView, NesNametableSlot, NesPpuSnapshot,
    NesPrgBacking, NesPrgWindow, NesSunsoft5bAudioSnapshot, NesSunsoft5bChannelView,
    NesVrc6AudioSnapshot, NesVrc6PulseView, NesVrc6SawView, NesVrc7AudioSnapshot,
    NesVrc7ChannelView,
};

use alloc::{boxed::Box, vec::Vec};
use core::num::{NonZeroU8, NonZeroU64};
use top_core::nes::prelude::*;
use top_core::{
    Inspect, Observer, Play, Rewind, RuleMatch, RunOutcome, System,
    nes::{
        Nes, NesConfig, NesFaultProbe, NesFrameRun, NesFrameSteps, NesMachine, NesPowerOnError,
    },
};
use top_host_api::{DebugError, EventError, FieldInfo, RuleId, StateError, Time};

use crate::{
    IntegrityClaim, IntegrityGate, history::History, hosted_rewind, state::positional_error,
};

/// The picture of a rewind cut.
type StoredPicture = hosted_rewind::StoredPicture<FieldInfo>;

/// NES machine, retained output, and host timeline.
pub struct NesSession {
    system: System<Nes>,
    states: Box<state::States>,
    prefix: NesOutput,
    opening: Time,
    confirmed_tape_cut: Option<Time>,
    retained: NesOutput,
    rewind: Option<History<NesMachine, StoredPicture>>,
    prediction: Option<Box<state::Prediction>>,
    run_ahead: Option<NonZeroU8>,
    movie: Option<NesMovie>,
    saves: saves::Saves,
    cheats: top_cheats::Patches,
    rom_sha1: Option<[u8; 20]>,
    gate: IntegrityGate,
    observed_field: bool,
    debugger: Option<Box<debug::Debugger>>,
    next_debug_id: RuleId,
    pub(crate) faults: Option<Box<NesFaultProbe>>,
    symbols: Option<Box<crate::debug::nes_symbols::Symbols>>,
    desktop: Box<desktop::NesDesktop>,
}

impl NesSession {
    /// Boot a stock NROM console.
    ///
    /// # Errors
    /// Refuses incompatible cartridge images or console configuration.
    pub fn boot(
        config: NesConfig,
        rom: &[u8],
        instance: NonZeroU64,
    ) -> Result<Self, NesPowerOnError> {
        let mut session = System::nes_power_on(config, rom, instance).map(Self::from_system)?;
        session.rom_sha1 = System::<Nes>::nes_payload_sha1(rom);
        Ok(session)
    }

    /// Take ownership of a powered NES, including its resolved media identity.
    #[must_use]
    pub fn from_system(system: System<Nes>) -> Self {
        Self::from_system_with_options(system, NesBootOptions::default())
    }

    #[must_use]
    pub const fn system(&self) -> &System<Nes> {
        &self.system
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    /// Admit an integrity claim at a clean cold boot.
    ///
    /// # Errors
    /// Refuses a tainted timeline or enabled disallowed features.
    pub fn enter_integrity_claim(&mut self, claim: IntegrityClaim) -> Result<(), DebugError> {
        if !self.cheats.is_empty() {
            return Err(DebugError::IntegrityOption("NES cheats are enabled."));
        }
        self.gate.check_entry(self.cut().edge)?;
        self.check_integrity_eligibility()?;
        self.gate.enter(claim);
        self.rewind = None;
        Ok(())
    }

    #[must_use]
    pub const fn active_integrity_claim(&self) -> Option<IntegrityClaim> {
        self.gate.active_claim()
    }

    /// Leave the active claim epoch.
    pub fn leave_integrity_claim(&mut self) {
        self.gate.leave();
    }

    /// Set how many future fields to simulate privately after each retained field.
    ///
    /// # Errors
    /// Refuses enabling prediction under an integrity claim.
    pub fn set_run_ahead(&mut self, depth: u8) -> Result<(), EventError> {
        if depth != 0 {
            self.gate.check()?;
            if self.debugger.is_some() {
                return Err(EventError::Refused);
            }
        }
        self.run_ahead = NonZeroU8::new(depth);
        if let Some(debug) = self.debugger.as_mut() {
            debug.run_ahead = None;
        }
        self.invalidate_prediction();
        Ok(())
    }

    /// Advance up to one field and retain its canonical A/V prefix across calls.
    ///
    /// # Errors
    /// Refuses invalid cuts or inconsistent machine state.
    pub fn advance_to(&mut self, horizon: Time) -> Result<bool, StateError> {
        self.advance_to_with_faults(horizon, true)
    }

    fn advance_to_with_faults(
        &mut self,
        horizon: Time,
        observe_faults: bool,
    ) -> Result<bool, StateError> {
        if self.debugger.is_some() {
            self.gate.check().map_err(|_| StateError::Refused)?;
            let result = self.run_native_debug(horizon, observe_faults)?;
            let completed = result.frame_cut;
            if let Some(debug) = self.debugger.as_mut() {
                debug.last_run = Some(result);
            }
            return Ok(completed);
        }
        let from = self.cut();
        if from == self.opening {
            self.capture_rewind()?;
            if horizon.domain == from.domain && horizon.edge > from.edge {
                self.apply_cheats_at_cut();
            }
        }
        let result = self.system.nes_run_frame_video_with_faults(
            &mut Play,
            horizon,
            &mut self.states.workspace(),
            &mut self.prefix,
            self.faults.as_deref_mut().filter(|_| observe_faults),
        );
        match result.outcome {
            RunOutcome::Reached(cut) => {
                if cut != from {
                    self.invalidate_prediction();
                }
                if result.frame_cut {
                    self.complete_field(!self.observed_field);
                    self.capture_rewind()?;
                }
                Ok(result.frame_cut)
            }
            RunOutcome::StateError(error) => Err(positional_error(error)),
            _ => Err(StateError::Invalid),
        }
    }

    /// Advance one field and refresh the optional presentation prediction.
    ///
    /// # Errors
    /// Refuses invalid retained or speculative machine state.
    pub fn run_frame(&mut self) -> Result<&NesOutput, StateError> {
        if !self.advance_to(horizon(&self.system)?)? {
            return Err(StateError::Invalid);
        }
        if let Some(depth) = self.run_ahead {
            self.predict(depth)?;
        }
        Ok(self.presented_output())
    }

    /// Stoppable execution using reusable recovery and ceiling slots. The
    /// observer owns its effect journal and rewinds it through `Rewind`.
    ///
    /// # Errors
    /// Refuses debugger dispatch under an integrity claim.
    pub fn run_stoppable<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        horizon: Time,
        steps: NesFrameSteps<R>,
    ) -> Result<NesFrameRun<R>, StateError>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        self.gate.check().map_err(|_| StateError::Refused)?;
        let from = self.cut();
        if from == self.opening && horizon.domain == from.domain && horizon.edge > from.edge {
            self.apply_cheats_at_cut();
        }
        let result = self.system.run_debug_frame_with_faults(
            exec,
            horizon,
            &mut self.states.workspace(),
            steps,
            &mut self.prefix,
            (None, self.faults.as_deref_mut()),
        );
        if matches!(
            result.outcome,
            RunOutcome::Reached(_) | RunOutcome::Stopped { .. }
        ) {
            self.gate.invalidate_cold_boot();
            if self.cut() != from {
                self.observed_field = true;
                self.invalidate_prediction();
            }
            if result.frame_cut {
                self.complete_field(false);
            }
        }
        Ok(result)
    }

    /// Latest completed retained field and its canonical PCM.
    #[must_use]
    pub const fn retained_output(&self) -> &NesOutput {
        &self.retained
    }

    /// Output selected for presentation. Speculation drops its PCM.
    #[must_use]
    pub fn presented_output(&self) -> &NesOutput {
        self.prediction
            .as_ref()
            .filter(|p| !p.output.is_empty())
            .map_or(&self.retained, |p| &p.output)
    }

    /// Export the working cassette at a confirmed field cut.
    ///
    /// Partial, rewound and debugger-only cuts have no export until the next
    /// confirmed field. The host chooses how and where to store the image.
    #[must_use]
    pub fn confirmed_tape_image(&self) -> Option<top_core::nes::NesTapeImage> {
        (self.confirmed_tape_cut == Some(self.cut()))
            .then(|| self.system.nes_tape_image())
            .flatten()
    }

    fn complete_field(&mut self, confirmed: bool) {
        core::mem::swap(&mut self.retained, &mut self.prefix);
        self.prefix.clear();
        self.observed_field = false;
        self.opening = self.cut();
        self.confirmed_tape_cut = confirmed.then_some(self.opening);
        self.saves
            .finish_field(self.system.nes_battery_ram(), confirmed);
        self.saves.finish_disk(self.system.nes_fds(), confirmed);
    }

    fn invalidate_prediction(&mut self) {
        if let Some(prediction) = &mut self.prediction {
            prediction.output.clear();
        }
    }

    fn predict(&mut self, depth: NonZeroU8) -> Result<(), StateError> {
        let mut prediction = self.prediction.take().unwrap_or_else(|| {
            Box::new(state::Prediction {
                slot: self.system.slot(),
                output: NesOutput::default(),
            })
        });
        self.system
            .save(&mut prediction.slot)
            .map_err(positional_error)?;
        let result = (0..depth.get()).try_for_each(|_| {
            prediction.output.clear();
            self.apply_cheats_speculative();
            let horizon = horizon(&self.system)?;
            let result = self.system.nes_run_frame_video(
                &mut Play,
                horizon,
                &mut self.states.workspace(),
                &mut prediction.output,
            );
            match result.outcome {
                RunOutcome::Reached(_) if result.frame_cut => Ok(()),
                RunOutcome::StateError(error) => Err(positional_error(error)),
                _ => Err(StateError::Invalid),
            }
        });
        self.system
            .load(&mut prediction.slot)
            .map_err(positional_error)?;
        result?;
        prediction.output.discard_pcm();
        self.prediction = Some(prediction);
        Ok(())
    }
}

fn horizon(system: &System<Nes>) -> Result<Time, StateError> {
    let tb = system.nes_config().profile.timebase();
    tb.checked_deadline(system.cut(), tb.full_frame_ticks() + tb.ppu_dot_ticks())
        .ok_or(StateError::Invalid)
}
