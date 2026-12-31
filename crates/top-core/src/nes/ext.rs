// SPDX-License-Identifier: MPL-2.0
//! Extension traits that carry the NES / Famicom methods of [`crate::System`]. The
//! kernel owns that type, so the family adds its surface through traits and
//! edits the machine through its owner key.

use alloc::vec::Vec;
use core::{convert::Infallible, num::NonZeroU64};

use top_6502::{DebugPokeError, DebugRegister, Registers};
use top_bus::{Observer, av};
use top_cart::nes::loader::ResolvedCartridge;
use top_io::ShutterEye;
use top_state::{
    Scratch, StateError,
    file::{Error, LoadReport},
};
use top_time::Time;

use super::{
    Core1Snapshot, Core1SnapshotError, DmaState, FdsBoard, NesBoard, NesBootMedia, NesConfig,
    NesDebugHook, NesDebugView, NesEditError, NesFaultProbe, NesFileTools, NesFrameRun,
    NesFrameSteps, NesFrameWorkspace, NesHostEvent, NesHostEventError, NesMachine, NesMemory,
    NesMemoryChange, NesPowerOnError, NesRasterPosition, NromCart, ScriptedDmcRequester,
    Sunsoft5bAudio,
};
use crate::{Inspect, Play, Rewind, RuleMatch, RunOutcome};

/// Power-on, host input, inspection and frame runs of an NES console.
pub trait NesExt: Sized {
    /// Power on a NES / Famicom / Dendy console from a raw iNES / NES 2.0 NROM image.
    ///
    /// # Errors
    /// Rejects invalid boot configuration, invalid or non-NROM images, and invalid
    /// state layouts.
    fn nes_power_on(
        config: NesConfig,
        ines_bytes: &[u8],
        instance: NonZeroU64,
    ) -> Result<Self, NesPowerOnError>;

    /// Power on a NES / Famicom / Dendy console with a pre-validated [`NromCart`].
    ///
    /// # Errors
    /// Rejects invalid boot configuration or state layout.
    fn nes_power_on_cart(
        config: NesConfig,
        cart: NromCart,
        instance: NonZeroU64,
    ) -> Result<Self, NesPowerOnError>;

    /// Power on with the resolved patch chain and optional initial battery RAM.
    ///
    /// # Errors
    /// Refuses invalid boot configuration and mismatched battery RAM geometry.
    fn nes_power_on_media(
        config: NesConfig,
        cart: NromCart,
        media: NesBootMedia<'_>,
        instance: NonZeroU64,
    ) -> Result<Self, NesPowerOnError>;

    /// Power on a mounted NES board with optional patch and battery data.
    ///
    /// # Errors
    /// Refuses invalid boot configurations and incompatible battery RAM.
    fn nes_power_on_board_media(
        config: NesConfig,
        cart: NesBoard,
        media: NesBootMedia<'_>,
        instance: NonZeroU64,
    ) -> Result<Self, NesPowerOnError>;

    /// Mount a resolved cartridge using the caller's console configuration.
    ///
    /// # Errors
    /// Refuses unimplemented boards, incompatible image or RAM geometry, and
    /// invalid console configurations.
    fn nes_power_on_resolved(
        config: NesConfig,
        resolved: &ResolvedCartridge<'_>,
        media: NesBootMedia<'_>,
        instance: NonZeroU64,
    ) -> Result<Self, NesPowerOnError>;

    /// Resolve and boot an iNES / NES 2.0 cartridge using `config` for the console.
    ///
    /// # Errors
    /// Refuses non-cartridge media, invalid images, unimplemented boards,
    /// incompatible RAM geometry and invalid console configurations.
    fn nes_power_on_ines(
        config: NesConfig,
        bytes: &[u8],
        instance: NonZeroU64,
    ) -> Result<Self, NesPowerOnError>;

    /// Advance to an exclusive target and emit canonical 48 kHz NES APU PCM.
    fn nes_run_until_audio(
        &mut self,
        exec: &mut Play,
        target: Time,
        output: &mut impl av::AudioSink,
    ) -> RunOutcome<Infallible>;

    /// Admit a host input on the NES grid. Equal timestamps execute in
    /// admission order at phase zero, before any guest edge at that tick.
    ///
    /// # Errors
    /// Refuses unsupported ports or controls, foreign or past cuts, and a full queue.
    fn nes_push_event(&mut self, at: Time, event: NesHostEvent) -> Result<(), NesHostEventError>;

    /// How many more host inputs the queue takes before the machine runs.
    #[must_use]
    fn nes_event_room(&self) -> usize;

    /// The FDS board at the retained cut, including its drive and disk delta.
    #[must_use]
    fn nes_fds(&self) -> Option<&FdsBoard>;

    /// Effective FDS drive status `(side_count, selected_side, inserted)` after
    /// folding any host disk events already admitted for the current cut.
    #[must_use]
    fn nes_fds_effective_status(&self) -> Option<(u32, u8, bool)>;

    /// Copy the recorder's working image at this cut. Execution flushes the
    /// held output samples before every cut.
    /// Hosts should persist only an image from a confirmed timeline.
    #[must_use]
    fn nes_tape_image(&self) -> Option<super::NesTapeImage>;

    /// Working battery RAM at this cut. A session confirms it only after
    /// retained execution.
    #[must_use]
    fn nes_battery_ram(&self) -> Option<&[u8]>;

    /// Working battery-backed internal chip RAM (such as Namco 163 128-byte sound RAM).
    #[must_use]
    fn nes_internal_battery_ram(&self) -> Option<&[u8]>;

    /// Feed the Datach reader 1–128 D3 levels starting at this cut, each
    /// held for a nonzero number of M2 cycles. Returns false if the reader
    /// is absent, a scan is in progress or the input is invalid.
    #[must_use]
    fn nes_datach_scan(&mut self, levels: &[bool], m2_per_level: u16) -> bool;

    /// Apply a console warm reset (`S-NES-SYS` §6).
    ///
    /// `Nes001` and `PalNes` reset CPU, APU, and PPU; `Nes101`, `FamicomRf`,
    /// `AvFamicom`, and timing-only `Dendy` keep the PPU running. WRAM is preserved.
    fn nes_reset(&mut self);

    /// Update live controller button state for port `0` or `1`.
    fn set_pad(&mut self, port: usize, buttons: u8);

    /// Update live controller-2 microphone push-to-talk input (`FamicomRf`, pulsed `frame % 3 == 0`).
    fn set_pad2_mic(&mut self, active: bool);

    /// Update live controller-2 direct digital microphone threshold level (`FamicomRf`).
    fn set_pad2_mic_level(&mut self, active: bool);

    /// Current RF Famicom controller-2 microphone input mode.
    #[must_use]
    fn nes_mic_mode(&self) -> top_io::nes::MicInputMode;

    /// Currently attached device on controller jack `0` (J1) or `1` (J2).
    #[must_use]
    fn nes_port_device(&self, port: usize) -> top_io::nes::NesPortDevice;

    /// Currently attached peripheral on the Famicom DA-15 expansion port.
    #[must_use]
    fn nes_expansion_device(&self) -> top_io::nes::NesExpansionDevice;

    /// The devices of both controller jacks and of the expansion port, after
    /// folding every host change that is already admitted.
    #[must_use]
    fn nes_effective_devices(
        &self,
    ) -> (
        [top_io::nes::NesPortDevice; 2],
        top_io::nes::NesExpansionDevice,
    );

    /// Live Zapper state on buffer `port` (`0` = `$4016`, `1` = `$4017`), if attached.
    #[must_use]
    fn nes_zapper_state(&self, port: usize) -> Option<top_io::nes::ZapperState>;

    /// Live Four Score state, if attached across `J1+J2`.
    #[must_use]
    fn nes_four_score_state(&self) -> Option<top_io::nes::FourScoreState>;

    /// Live Hori 4 Players Adapter state, if attached on DA-15.
    #[must_use]
    fn nes_hori_state(&self) -> Option<top_io::nes::Hori4PlayersState>;

    /// Live Arkanoid Vaus state on slot `port` (`0` = J1, `1` = J2 or DA-15), if attached.
    #[must_use]
    fn nes_vaus_state(&self, port: usize) -> Option<top_io::nes::VausState>;

    /// Live Power Pad state on jack `port` (`0` = J1, `1` = J2), if attached.
    #[must_use]
    fn nes_power_pad_state(&self, port: usize) -> Option<top_io::nes::PowerPadState>;

    /// Live Family Trainer state on DA-15, if attached.
    #[must_use]
    fn nes_family_trainer_state(&self) -> Option<top_io::nes::FamilyTrainerState>;

    /// Live SNES Mouse state on slot `port` (`0` = J1, `1` = J2, `2` = DA-15), if attached.
    #[must_use]
    fn nes_mouse_state(&self, port: usize) -> Option<top_io::nes::SnesMouseState>;

    /// Whether the current exclusive cut stands at the unexecuted `VBlank` frame cut
    /// (`(241, 1)` NTSC/PAL, `(291, 1)` Dendy; `S-NES-IO` note 10).
    #[must_use]
    fn nes_at_frame_cut(&self) -> bool;

    /// Predict the exclusive tick of the next `VBlank` frame cut (`frame_cut = 1`).
    #[must_use]
    fn next_frame_cut(&self) -> Time;

    /// Active boot configuration.
    #[must_use]
    fn nes_config(&self) -> NesConfig;

    /// Current held pre-routing expansion-audio stem (signed Q15).
    #[must_use]
    fn nes_expansion_sample(&self) -> i16;

    /// Side-effect-free view of the mounted Sunsoft `5B` PSG unit, if present.
    #[must_use]
    fn nes_sunsoft5b(&self) -> Option<&Sunsoft5bAudio>;

    /// Update the held expansion-audio stem routed through the console's
    /// expansion-audio profile and versioned mixer (ADR-0029 §5.2).
    fn nes_set_expansion_sample(&mut self, sample: i16);

    /// Live Famicom 3D shutter eye selected by the committed `OUT1` level.
    #[must_use]
    fn nes_shutter_eye(&self) -> Option<ShutterEye>;

    /// Eye sampled at the last active-picture start and the shutter reset generation.
    #[must_use]
    fn nes_picture_shutter(&self) -> (Option<ShutterEye>, u64);

    /// Advance to an exact target while emitting canonical `SourceId::NesPpu` dots to `output`.
    fn nes_run_until_video(
        &mut self,
        exec: &mut Play,
        target: Time,
        output: &mut impl av::FrameSink,
    ) -> RunOutcome<Infallible>;

    /// Advance up to the next exclusive `VBlank` frame cut or `horizon`, emitting
    /// canonical `SourceId::NesPpu` dots to `output`.
    fn nes_run_frame_video(
        &mut self,
        exec: &mut Play,
        horizon: Time,
        workspace: &mut NesFrameWorkspace<'_>,
        output: &mut impl av::FrameSink,
    ) -> NesFrameRun<Infallible>;

    /// Advance a retained field with optional passive guest-fault observation.
    fn nes_run_frame_video_with_faults(
        &mut self,
        exec: &mut Play,
        horizon: Time,
        workspace: &mut NesFrameWorkspace<'_>,
        output: &mut impl av::FrameSink,
        faults: Option<&mut NesFaultProbe>,
    ) -> NesFrameRun<Infallible>;

    /// Install session-side NES cheat patches (Game Genie ROM overrides).
    /// Session state only: never serialized into savestates.
    fn set_cheats(&mut self, patches: &top_cheats::Patches) -> top_cheats::Support;

    /// Currently installed session-side NES cheat patches.
    #[must_use]
    fn cheats(&self) -> &top_cheats::Patches;

    /// Show the sprites that the hardware drops after the eighth on a line.
    /// Host presentation only: guest-visible state, timing and savestates stay
    /// the same.
    fn nes_show_extra_sprites(&mut self, show: bool);

    /// Whether [`Self::nes_show_extra_sprites`] is on.
    #[must_use]
    fn nes_shows_extra_sprites(&self) -> bool;

    /// Apply one field of NES PAR / raw RAM cheat writes at the current cut
    /// through the `Synced::import_page` barrier. Returns `true` when at least
    /// one memory page changed.
    fn apply_cheat_ram(&mut self, patches: &top_cheats::Patches) -> bool;

    /// Mounted board PRG-RAM CPU aperture `(start, end, physical_len)`, if the
    /// board exposes a single unbanked PRG-RAM window.
    #[must_use]
    fn nes_prg_ram_range(&self) -> Option<(u16, u16, usize)>;

    /// Whether the mounted board has banked or switchable `$6000..=$7FFF`
    /// memory (MMC1 SOROM/SXROM, Sunsoft FME-7, or multi-bank PRG-RAM) that
    /// must fail closed for PRG-RAM cheats.
    #[must_use]
    fn nes_has_banked_prg_ram(&self) -> bool;

    /// Canonical PRG+CHR payload SHA-256 of the mounted cartridge.
    #[must_use]
    fn nes_payload_sha256(&self) -> [u8; 32];

    /// Compute the canonical PRG+CHR payload SHA-1 for an iNES, NES 2.0, UNIF,
    /// or raw headerless NES image, matching the games-index cheat key.
    #[must_use]
    fn nes_payload_sha1(bytes: &[u8]) -> Option<[u8; 20]>;
}

/// Identity, file and Positional state of an NES console.
pub trait NesStateExt: Sized {
    /// Capture a private deterministic Core1 fixture snapshot at the current cut.
    ///
    /// # Errors
    /// Refuses capture if the machine is in a provisional state or has a
    /// cartridge other than NROM.
    fn nes_capture_core1_snapshot(&self) -> Result<Core1Snapshot, Core1SnapshotError>;

    /// Validate and atomically restore a private Core1 fixture snapshot.
    ///
    /// # Errors
    /// Rejects incompatible or corrupt snapshots without mutating live machine state.
    fn nes_restore_core1_snapshot(
        &mut self,
        snapshot: &Core1Snapshot,
    ) -> Result<(), Core1SnapshotError>;

    /// 128-bit compatibility identity fingerprint bound into `MachineIdentity`.
    #[must_use]
    fn nes_identity_fingerprint(&self) -> [u8; 16];

    /// Peer compatibility tuple (boot fingerprint, behaviour epoch, Positional schema).
    #[must_use]
    fn nes_state_identity(&self) -> ([u8; 16], u32, u64);

    /// Initial battery RAM used in the boot identity.
    #[must_use]
    fn nes_initial_battery_ram(&self) -> Option<&[u8]>;

    /// Digests of the patches of the medium, in the order of the boot identity.
    #[must_use]
    fn nes_patch_digests(&self) -> &[[u8; 32]];

    /// Recorded power-on RAM seed.
    #[must_use]
    fn nes_seed(&self) -> u64;

    /// Allocate the tools required to stage portable files.
    ///
    /// # Errors
    /// Refuses unrepresentable buffers or an unsupported cartridge.
    fn nes_file_tools(&self) -> Result<NesFileTools, Error>;

    /// Encode a portable File snapshot at the current cut.
    ///
    /// # Errors
    /// Refuses short buffers, provisional state and unregistered layouts.
    fn nes_save_file(&self, out: &mut [u8], tools: &mut NesFileTools) -> Result<usize, Error>;

    /// Validate and atomically install a portable File snapshot.
    ///
    /// # Errors
    /// Refuses malformed images and incompatible identity or continuations.
    fn nes_load_file(
        &mut self,
        bytes: &[u8],
        tools: &mut NesFileTools,
    ) -> Result<LoadReport, Error>;

    #[must_use]
    fn nes_positional_len(&self) -> usize;

    /// Encode a fixed-size Positional snapshot.
    ///
    /// # Errors
    /// Refuses provisional cuts or short buffers.
    fn nes_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<NesMachine>,
    ) -> Result<(), StateError>;

    /// Validate and install a Positional snapshot.
    ///
    /// # Errors
    /// Refuses mismatched lengths or invalid or incompatible state.
    fn nes_decode(
        &mut self,
        bytes: &[u8],
        scratch: &mut Scratch<NesMachine>,
    ) -> Result<(), StateError>;
}

/// Debugger access to an NES console: stoppable runs, peeks, edits and
/// DMA fixtures.
pub trait NesDebugExt: Sized {
    /// Active Ricoh 6502 registers.
    #[must_use]
    fn registers(&self) -> Registers;

    /// Total CPU `M2` cycles completed since cold boot.
    #[must_use]
    fn m2_cycle(&self) -> u64;

    /// Whether the Ricoh CPU stands between instructions (safe for [`Self::nes_debug_poke`]).
    #[must_use]
    fn cpu_between_instructions(&self) -> bool;

    /// Poke a CPU register between instructions (debugger / `nestest` `$C000` entry).
    ///
    /// # Errors
    /// Returns [`DebugPokeError`] if the CPU is mid-instruction or `value` is out of range.
    fn nes_debug_poke(&mut self, register: DebugRegister, value: u32)
    -> Result<(), DebugPokeError>;

    /// Side-effect-free PPU raster position.
    #[must_use]
    fn raster_position(&self) -> NesRasterPosition;

    /// Canonical `NESV` v1 video metadata for the active/just-completed field.
    #[must_use]
    fn nes_video_metadata(&self) -> top_ppu::NesVideoMetadata;

    /// Side-effect-free peek of the 16-bit CPU address space (`$0000–$FFFF`).
    #[must_use]
    fn peek_cpu(&self, addr: u16) -> u8;

    /// Side-effect-free peek of the 14-bit PPU address space (`$0000–$3FFF`).
    #[must_use]
    fn peek_ppu(&self, addr14: u16) -> u8;

    /// Side-effect-free peek of primary OAM (`0..=255`).
    #[must_use]
    fn peek_oam(&self, index: u8) -> u8;

    /// Side-effect-free peek of palette RAM (`0..=31`).
    #[must_use]
    fn peek_palette(&self, index: u8) -> u8;

    /// Side-effect-free view of the shared OAM/DMC DMA arbiter scalar state.
    #[must_use]
    fn dma_state(&self) -> &DmaState;

    /// Attach a deterministic scripted DMC requester for `#591` DMA fixtures.
    fn attach_scripted_dmc(&mut self, requester: ScriptedDmcRequester);

    /// Replace or detach the scripted DMC requester.
    fn set_scripted_dmc(&mut self, requester: Option<ScriptedDmcRequester>);

    /// Detach any scripted DMC requester.
    fn clear_scripted_dmc(&mut self);

    /// Advance with ADR-0013 debugger stop discovery, replay, and tie collection
    /// up to `target` (exclusive).
    fn run_stoppable<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        target: Time,
        workspace: &mut NesFrameWorkspace<'_>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind;

    /// Advance up to the next exclusive `VBlank` frame cut or `horizon`,
    /// collecting all ADR-0013 stop matches (including optional `LineStart`
    /// and `FieldEnd` rules).
    fn nes_run_frame_stoppable<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        horizon: Time,
        workspace: &mut NesFrameWorkspace<'_>,
        line_step: Option<(u16, RuleMatch<R>)>,
        frame_step: Option<RuleMatch<R>>,
    ) -> NesFrameRun<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind;

    /// Stoppable field execution with a rewindable A/V output journal.
    fn nes_run_frame_stoppable_av<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        horizon: Time,
        workspace: &mut NesFrameWorkspace<'_>,
        steps: NesFrameSteps<R>,
        output: &mut (impl av::FrameSink + Rewind),
    ) -> NesFrameRun<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind;

    #[allow(
        clippy::too_many_arguments,
        reason = "The hook shares the same transactional replay path."
    )]
    /// Stoppable field execution with immutable NES-specific probe operands.
    fn run_debug_frame<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        horizon: Time,
        workspace: &mut NesFrameWorkspace<'_>,
        steps: NesFrameSteps<R>,
        output: &mut (impl av::FrameSink + Rewind),
        hook: Option<NesDebugHook<Inspect<O>>>,
    ) -> NesFrameRun<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind;

    /// Stoppable field execution with optional immutable debug and fault observers.
    fn run_debug_frame_with_faults<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        horizon: Time,
        workspace: &mut NesFrameWorkspace<'_>,
        steps: NesFrameSteps<R>,
        output: &mut (impl av::FrameSink + Rewind),
        observers: (Option<NesDebugHook<Inspect<O>>>, Option<&mut NesFaultProbe>),
    ) -> NesFrameRun<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind;

    /// Borrow the immutable debugger view of the current cut.
    #[must_use]
    fn nes_debug_view(&self) -> NesDebugView<'_>;

    /// Edit bytes atomically at a canonical instruction boundary. Entries
    /// apply in list order when multiple addresses alias.
    ///
    /// # Errors
    /// Refuses a provisional or mid-instruction cut, an invalid address,
    /// cartridge ROM, unmapped space or device ports.
    fn nes_debug_edit(
        &mut self,
        edits: &[(NesMemory, usize, u8)],
    ) -> Result<Vec<NesMemoryChange>, NesEditError>;
}
