// SPDX-License-Identifier: MPL-2.0
//! Commands shared by desktop debugger panels and the runtime driver.
use super::{AddressSpace, CdlConfig, DebugError, Probe, RegisterPoke, TraceConfig};
use alloc::vec::Vec;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorkspaceCommand {
    /// A command owned by one family. New family commands go in `debug/family/<fam>.rs`.
    Family(super::FamilyCommand),
    Dma(bool),
    ClearDma,
    Bus(bool),
    ClearBus,
    Raster(bool),
    ClearRaster,
    PceRaster(bool),
    ClearPceRaster,
    PceEvents(bool),
    ClearPceEvents,
    NeoBus(bool),
    JagLoad(bool),
    JagBusTimeline(bool),
    StopJagCapture,
    ClearNeoBus,
    NeoFaults(bool),
    ClearNeoFaults,
    NeoEvents(bool),
    ClearNeoEvents,
    PcfxEvents(bool),
    ClearPcfxEvents,
    SnesEvents(bool),
    ClearSnesEvents,
    JagVideo(bool),
    ClearJagVideo,
    JagDeviceCapture(Option<super::JagDeviceCapture>),
    A2600Events(bool),
    ClearA2600Events,
    A5200Faults(bool),
    ClearA5200Faults,
    A2600Faults(bool),
    ClearA2600Faults,
    GbFaults(bool),
    ClearGbFaults,
    LynxFaults(bool),
    ClearLynxFaults,
    PcfxTiming(bool),
    ClearPcfxTiming,
    JagFaults(bool),
    ClearJagFaults,
    PcfxFaults(bool),
    ClearPcfxFaults,
    Profiler(bool),
    ClearProfile,
    Trace(Option<TraceConfig>),
    ClearTrace,
    Cdl(Option<CdlConfig>),
    ClearCdl,
    Write(AddressSpace, u64, Vec<u8>),
    Poke(RegisterPoke),
    Undo,
    Redo,
    Freeze(AddressSpace, u64, u64),
    RemoveFreeze(u64),
    Search(super::MemorySearchRequest),
    Refine(super::MemorySearchRefinement),
    ClearSearch,
    FreezeResult(super::MemorySearchRevision, u64),
    /// Atari 2600 debug render options.
    A2600Render(super::A2600RenderOptions),
    /// Enter the Atari 7800 workspace, ending its active integrity claim.
    A7800OpenDebugger,
    /// Change one Atari 7800 page's capture subscription.
    A7800Capture(super::A7800Page, bool),
    /// Host-only YM2610 presentation mute/solo selection (T-NEO-DBG5).
    Ym2610Mix(super::Ym2610MixControl),
    /// GTIA debug render options.
    GtiaRender(super::GtiaRenderOptions),
    /// Change the POKEY host playback mix.
    PokeyMix(super::PokeyMix),
    /// Change the Game Boy presentation mix.
    GbApuMix(super::GbApuMix),
    /// Enable or disable the Game Boy oscilloscope.
    GbApuScope(bool),
    /// Enable or disable Mikey audio capture and host monitoring.
    LynxAudioPanel(bool),
    /// Change the Lynx host playback mix.
    LynxAudioMix(super::LynxAudioMix),
    /// Set host-only PC Engine PSG mute.
    PcePsgMute([bool; 6]),
    /// Select which `SoundBox` PSG voices are muted in host playback.
    PcfxPsgMute([bool; 6]),
    /// Capture PC Engine CD bus phases and data sectors.
    PceCdTrace(bool),
    PcePrintAddress(Option<super::PceCodeAddress>),
    PceTiming(bool),
    ClearPceTiming,
    PceFaults(bool),
    ClearPceFaults,
    /// Send a sound command byte directly to the Z80 driver through the session gate.
    Ym2610SendCommand(u8),
    /// Park or release the 68000 for Z80-only sound-command auditioning.
    Ym2610Hold68000(bool),
    /// Reset the Z80 and YM2610 without resetting the 68000.
    Ym2610ResetSound,
    /// Start or stop YM2610 VGM capture.
    Ym2610VgmCapture(bool),
    /// Discard the captured YM2610 VGM write log.
    ClearYm2610VgmCapture,
    /// Update the live-class MVS hard DIP bits (free play and freeze; T-NEO-DBG6).
    /// Intentionally not in `requires_pause` because live DIPs are timestamped host inputs;
    /// verify session gating when wiring `NeoGeoSession` (#897).
    NeoSystemLiveDips(u8),
    /// Write the two debugger-only Debug DIP bytes via the session gate (T-NEO-DBG6).
    NeoSystemDebugDips([u8; 2]),
    /// Report each element of a TLCS-900/H block repeat. See [`super::Probe::set_ngp_iterations`].
    NgpIterations(bool),
    /// Pocket BIOS system-call log.
    GbaSwi(bool),
    ClearGbaSwi,
    GbaEvents(bool),
    ClearGbaEvents,
    GbaEditPalette {
        index: u16,
        value: u16,
    },
    GbaEditVideo {
        region: super::GbaVideoRegion,
        offset: u32,
        value: u16,
    },
    GbaAudioMix {
        muted: u8,
        solo: u8,
    },
    GbaExceptionStops {
        irq: bool,
        exception: bool,
    },
    NgpBios(bool),
    ClearNgpBios,
    /// Game Boy / Game Boy Color 456 × 154 event viewer and PPU mode timeline (`#828`).
    GbEvents(bool),
    ClearGbEvents,
    /// Atari Lynx event viewer and 16 MHz frame budget (`#424`).
    LynxEvents(bool),
    ClearLynxEvents,
    A5200Video(bool),
    /// Configure opt-in Game Boy homebrew debug console hooks (`ld b,b` / `ld d,d`).
    GbConsole(super::GbConsoleConfig),
    /// Presentation-only SNES PPU layer visibility mask (`#959`).
    SnesPpuLayerMask(super::SnesPpuLayerMask),
    /// S-DSP host presentation mix.
    SnesVoiceMix(super::SnesVoiceMix),
    /// Arm or clear single-shot SPC capture.
    SnesSpcCapture(Option<super::SnesSpcTags>),
    /// Admitted 15-bit BGR555 CGRAM palette edit through `docs/debug-mutation.md` (`#959`).
    SnesPpuEditCgram {
        index: u8,
        bgr555: u16,
    },
    ClearA7800GuestFaults,
    A7800AudioPanel(bool),
    A7800AudioMix(super::A7800AudioMix),
}

impl WorkspaceCommand {
    /// Desktop edits and search samples are admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        if let Self::Family(command) = self {
            return command.requires_pause();
        }
        matches!(
            self,
            Self::Write(..)
                | Self::Poke(_)
                | Self::Undo
                | Self::Redo
                | Self::Freeze(..)
                | Self::FreezeResult(..)
                | Self::Search(_)
                | Self::Refine(_)
                | Self::NeoSystemDebugDips(_)
                | Self::SnesPpuEditCgram { .. }
                | Self::GbaEditPalette { .. }
                | Self::GbaEditVideo { .. }
        )
    }

    /// Apply at the driver's command boundary. The next view contains the result.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    #[expect(
        clippy::too_many_lines,
        reason = "Dispatch stays in one match with one arm per workspace command"
    )]
    pub fn apply(self, probe: &mut dyn Probe) -> Result<(), DebugError> {
        match self {
            Self::Family(command) => command.apply(probe),
            Self::ClearA7800GuestFaults => probe.clear_a7800_guest_faults(),
            Self::Dma(on) => probe.set_dma_fifo_tracking(on),
            Self::ClearDma => probe.clear_dma_fifo_history(),
            Self::Bus(on) => probe.set_bus_irq_telemetry(on),
            Self::ClearBus => probe.clear_bus_irq_history(),
            Self::Raster(on) => probe.set_vdp_raster_tracking(on),
            Self::Profiler(on) if probe.profiler_enabled().is_some() => probe.set_profiler(on),
            Self::ClearProfile if probe.profiler_enabled().is_some() => probe.clear_profiler(),
            Self::Profiler(on) if probe.ngp_profiler_enabled().is_some() => {
                probe.set_ngp_profiler(on)
            }
            Self::ClearProfile if probe.ngp_profiler_enabled().is_some() => {
                probe.clear_ngp_profiler()
            }
            Self::Profiler(on) if probe.a2600_profiler_enabled().is_some() => {
                probe.set_a2600_profiler(on)
            }
            Self::ClearProfile if probe.a2600_profiler_enabled().is_some() => {
                probe.clear_a2600_profiler()
            }
            Self::Profiler(on) => probe.set_md_profiler(on),
            Self::ClearProfile => probe.clear_md_profiler(),
            Self::NgpIterations(on) => probe.set_ngp_iterations(on),
            Self::GbaSwi(on) => probe.set_gba_swi_tracking(on),
            Self::ClearGbaSwi => probe.clear_gba_swi_log(),
            Self::GbaEvents(on) => probe.set_gba_events(on),
            Self::ClearGbaEvents => probe.clear_gba_events(),
            Self::GbaEditPalette { index, value } => probe.gba_edit_palette(index, value),
            Self::GbaEditVideo {
                region,
                offset,
                value,
            } => probe.gba_edit_video(region, offset, value),
            Self::GbaAudioMix { muted, solo } => probe.set_gba_audio_mix(muted, solo),
            Self::GbaExceptionStops { irq, exception } => {
                probe.set_gba_exception_stops(irq, exception)
            }
            Self::NgpBios(on) => probe.set_ngp_bios_log(on),
            Self::ClearNgpBios => probe.clear_ngp_bios_log(),
            Self::GbConsole(config) => probe.set_gb_console(config),
            Self::ClearRaster => probe.clear_vdp_raster_history(),
            Self::PceRaster(on) => probe.set_pce_raster_tracking(on),
            Self::ClearPceRaster => probe.clear_pce_raster_history(),
            Self::PceEvents(on) => probe.set_pce_events(on),
            Self::ClearPceEvents => probe.clear_pce_events(),
            Self::NeoBus(on) => probe.set_neo_bus(on),
            Self::JagLoad(on) => probe.set_jag_load(on),
            Self::JagBusTimeline(on) => probe.set_jag_bus_timeline(on),
            Self::StopJagCapture => {
                probe.set_profiler(false)?;
                probe.set_jag_load(false)
            }
            Self::ClearNeoBus => probe.clear_neo_bus(),
            Self::NeoFaults(on) => probe.set_neo_faults(on),
            Self::ClearNeoFaults => probe.clear_neo_faults(),
            Self::NeoEvents(on) => probe.set_neo_events(on),
            Self::ClearNeoEvents => probe.clear_neo_events(),
            Self::PcfxEvents(on) => probe.set_pcfx_events(on),
            Self::ClearPcfxEvents => probe.clear_pcfx_events(),
            Self::SnesEvents(on) => probe.set_snes_events(on),
            Self::ClearSnesEvents => probe.clear_snes_events(),
            Self::JagVideo(on) => probe.set_jag_video(on),
            Self::ClearJagVideo => probe.clear_jag_video(),
            Self::JagDeviceCapture(page) => probe.set_jag_device_capture(page),
            Self::A2600Events(on) => probe.set_a2600_events(on),
            Self::ClearA2600Events => probe.clear_a2600_events(),
            Self::GbEvents(on) => probe.set_gb_events(on),
            Self::ClearGbEvents => probe.clear_gb_events(),
            Self::LynxEvents(on) => probe.set_lynx_events(on),
            Self::A5200Video(on) => probe.set_a5200_video_tracking(on),
            Self::ClearLynxEvents => probe.clear_lynx_events(),
            Self::A5200Faults(on) => probe.set_a5200_faults(on),
            Self::ClearA5200Faults => probe.clear_a5200_faults(),
            Self::A2600Faults(on) => probe.set_a2600_faults(on),
            Self::ClearA2600Faults => probe.clear_a2600_faults(),
            Self::GbFaults(on) => probe.set_gb_faults(on),
            Self::ClearGbFaults => probe.clear_gb_faults(),
            Self::LynxFaults(on) => probe.set_lynx_faults(on),
            Self::ClearLynxFaults => probe.clear_lynx_faults(),
            Self::PcfxTiming(on) => probe.set_pcfx_timing(on),
            Self::ClearPcfxTiming => probe.clear_pcfx_timing(),
            Self::JagFaults(on) => probe.set_jag_faults(on),
            Self::ClearJagFaults => probe.clear_jag_faults(),
            Self::PcfxFaults(on) => probe.set_pcfx_faults(on),
            Self::ClearPcfxFaults => probe.clear_pcfx_faults(),
            Self::Trace(config) => probe.set_trace_logging(config),
            Self::ClearTrace => probe.clear_trace_log(),
            Self::Cdl(config) => probe.set_cdl_logging(config),
            Self::ClearCdl => probe.clear_cdl(),
            Self::Write(space, address, bytes) => probe.edit_memory(space, address, &bytes),
            Self::Poke(poke) => probe.poke_register(poke),
            Self::Undo => probe.undo_mutation(),
            Self::Redo => probe.redo_mutation(),
            Self::Freeze(space, address, len) => probe.add_freeze(space, address, len).map(drop),
            Self::Search(request) => probe.memory_search_start(request).map(drop),
            Self::Refine(filter) => probe.memory_search_refine(filter).map(drop),
            Self::ClearSearch => probe.memory_search_clear(),
            Self::FreezeResult(revision, address) => probe
                .freeze_memory_search_result(&revision, address)
                .map(drop),
            Self::RemoveFreeze(id) => probe.remove_freeze(id),
            Self::A2600Render(options) => probe.set_a2600_render(options),
            Self::A7800OpenDebugger => probe.open_a7800_debugger(),
            Self::A7800Capture(page, enabled) => probe.set_a7800_capture(page, enabled),
            Self::Ym2610Mix(mix) => probe.set_ym2610_mix(mix),
            Self::GtiaRender(options) => probe.set_gtia_render(options),
            Self::PokeyMix(mix) => probe.set_pokey_mix(mix),
            Self::GbApuMix(mix) => probe.set_gb_apu_mix(mix),
            Self::GbApuScope(enabled) => probe.set_gb_apu_scope(enabled),
            Self::LynxAudioPanel(enabled) => probe.set_lynx_audio_panel(enabled),
            Self::LynxAudioMix(mix) => probe.set_lynx_audio_mix(mix),
            Self::PcePsgMute(muted) => probe.set_pce_psg_mute(muted),
            Self::PcfxPsgMute(muted) => probe.set_pcfx_psg_mute(muted),
            Self::PceCdTrace(enabled) => probe.set_pce_cd_trace(enabled),
            Self::PcePrintAddress(address) => probe.set_pce_print_address(address),
            Self::PceTiming(enabled) => probe.set_pce_timing(enabled),
            Self::ClearPceTiming => probe.clear_pce_timing(),
            Self::PceFaults(enabled) => probe.set_pce_faults(enabled),
            Self::ClearPceFaults => probe.clear_pce_faults(),
            Self::Ym2610SendCommand(cmd) => probe.ym2610_send_sound_command(cmd),
            Self::Ym2610Hold68000(held) => probe.ym2610_set_hold_68000(held),
            Self::Ym2610ResetSound => probe.ym2610_reset_sound(),
            Self::Ym2610VgmCapture(recording) => probe.set_ym2610_vgm_capture(recording),
            Self::ClearYm2610VgmCapture => probe.clear_ym2610_vgm_capture(),
            Self::NeoSystemLiveDips(dips) => probe.neogeo_set_live_dips(dips),
            Self::NeoSystemDebugDips(values) => probe.neogeo_write_debug_dips(values),
            Self::SnesSpcCapture(tags) => probe.set_snes_spc_capture(tags),
            Self::SnesVoiceMix(mix) => probe.set_snes_voice_mix(mix),
            Self::SnesPpuLayerMask(mask) => probe.set_snes_ppu_layer_mask(mask),
            Self::SnesPpuEditCgram { index, bgr555 } => probe.snes_ppu_edit_cgram(index, bgr555),
            Self::A7800AudioPanel(enabled) => probe.set_a7800_audio_panel(enabled),
            Self::A7800AudioMix(mix) => probe.set_a7800_audio_mix(mix),
        }
    }
}
