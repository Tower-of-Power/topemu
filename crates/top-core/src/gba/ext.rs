// SPDX-License-Identifier: MPL-2.0
//! Extension traits that carry the Game Boy Advance methods of
//! [`System`](crate::System). The kernel owns that type, so the family adds
//! its surface through traits and reads or edits the machine through its
//! owner key.
//!
//! The implementations are next to the code they use: this family's root,
//! `cheats`, `frame`, `state`, `debug`, `link` and `link::state`.

use top_agb_ppu::AgbPpu;
use top_arm::gba::GbaSnapshot;
use top_bus::{
    Size,
    av::{Field, FieldWriter, FrameSink},
};
use top_cheats::gba::{Program, RawPatch};
use top_state::{
    Scratch, StateError,
    file::{Directory, Error, LoadReport},
};
use top_time::{Time, civil::ClockAct};

use super::{
    CardId, GbaCheatError, GbaConfig, GbaConfigError, GbaCut, GbaDebugView, GbaDebugWrite,
    GbaField, GbaGrant, GbaIdentity, GbaInputEvent, GbaProbeSink, GbaRamFreeze, GbaRegion,
    GbaRunState, GbaRunWorkspace, GbaSlot, GbaStateScratch, GbaStop, InputError, MutationError,
    PeekError, RunError, SeatId, Sound, cart,
    debug::GbaEngineLatches,
    link::{
        GbaLinkConfig, GbaLinkError, GbaLinkFileTools, GbaLinkMachine, GbaLinkOutput, GbaLinkSlice,
        GbaLinkSlot,
    },
};

/// Construction, identity, input and execution of one console.
pub trait GbaExt: Sized {
    /// # Errors
    /// The firmware and media must match the configured standalone identity.
    fn new_gba(config: GbaConfig) -> Result<Self, GbaConfigError>;

    #[must_use]
    fn gba_cut(&self) -> GbaCut;

    #[must_use]
    fn gba_identity(&self) -> GbaIdentity;

    #[must_use]
    fn gba_last_input_seq(&self) -> Option<u64>;

    #[must_use]
    fn gba_fingerprint(&self) -> [u8; 16];

    /// Edges the cartridge motor has run since power-on, `None` on boards
    /// without one. Hosts derive the duty of a confirmed field from it.
    #[must_use]
    fn gba_motor_on_edges(&self) -> Option<u64>;

    /// Canonical backup payload of the Game Pak, for persistence. Empty
    /// without writable backing.
    #[must_use]
    fn gba_backup_bytes(&self) -> &[u8];

    /// The board of the Game Pak, `None` without one.
    #[must_use]
    fn gba_wiring(&self) -> Option<cart::CartWiring>;

    /// The running calendar, on boards with an RTC.
    #[must_use]
    fn gba_rtc(&self) -> Option<cart::RtcSeed>;

    /// Change the clock of the Game Pak at the present cut (ADR-0069 A5).
    ///
    /// # Errors
    /// Refuses a machine inside an unfinished run and a pak without a clock.
    fn gba_change_clock(&mut self, act: ClockAct) -> Result<(), InputError>;

    #[must_use]
    fn next_frame_cut(&self) -> Time;

    #[must_use]
    fn gba_workspace<'a>(&self, output: &'a mut dyn FrameSink) -> GbaRunWorkspace<'a>;

    #[must_use]
    fn gba_run_state(&self) -> GbaRunState;

    #[must_use]
    fn gba_has_ereader(&self) -> bool;

    /// Whether the state names a card: in the reader, waiting for it, or in the
    /// input queue.
    #[must_use]
    fn gba_card_waiting(&self) -> bool;

    #[must_use]
    fn gba_has_card(&self, id: CardId) -> bool;

    /// Install verified immutable optical data for future input or restore.
    ///
    /// # Errors
    /// Requires a mounted e-Reader.
    fn attach_gba_card(&mut self, swipe: cart::ereader::Swipe) -> Result<(), InputError>;

    /// # Errors
    /// Rejects past, unordered, unsupported and non-standalone input before
    /// changing the bounded queue.
    fn queue_input(&mut self, input: GbaInputEvent) -> Result<(), InputError>;

    /// # Errors
    /// A target must be on the GBA grid and at or after the current cut.
    fn run_to_time(&mut self, target: Time, out: &mut dyn FrameSink) -> Result<GbaCut, RunError>;

    /// Advance the common scheduler and publish the half-open output prefix.
    ///
    /// # Errors
    /// A target preceding the current cut is rejected without side effects.
    fn run_to(&mut self, target: GbaCut, out: &mut dyn FrameSink) -> Result<GbaCut, RunError>;

    /// Discover a stop using silent outputs, restore the entry slot, and
    /// publish the accepted prefix on one replay through the same scheduler.
    ///
    /// # Errors
    /// Invalid cuts and incompatible recovery slots leave the machine intact.
    fn run_stoppable(
        &mut self,
        target: GbaCut,
        workspace: &mut GbaRunWorkspace<'_>,
        probes: &mut dyn GbaProbeSink,
    ) -> Result<GbaStop, RunError>;

    /// Run to the retained field boundary, a caller limit, or an observed stop.
    ///
    /// # Errors
    /// Invalid cuts and incompatible recovery slots leave the machine intact.
    fn run_gba_field_stoppable(
        &mut self,
        field: GbaField,
        limit: GbaCut,
        state: &mut GbaRunState,
        output: &mut dyn FrameSink,
        probes: &mut dyn GbaProbeSink,
    ) -> Result<GbaStop, RunError>;

    /// Run an Exact field with host-only WRAM freezes applied at field edges.
    ///
    /// # Errors
    /// Invalid cuts and incompatible recovery slots leave the machine intact.
    fn run_gba_field_with_freezes(
        &mut self,
        field: GbaField,
        limit: GbaCut,
        state: &mut GbaRunState,
        output: &mut dyn FrameSink,
        probes: &mut dyn GbaProbeSink,
        freezes: &[GbaRamFreeze<'_>],
    ) -> Result<GbaStop, RunError>;
}

/// Timestamped cheat sets of one console.
pub trait GbaCheatExt: Sized {
    /// Queue a replacement for the complete enabled set at the current cut.
    ///
    /// # Errors
    /// Refuses a foreign cut, overlapping mutation, or invalid patch set.
    fn queue_gba_cheats(&mut self, at: GbaCut, patches: &[RawPatch]) -> Result<(), GbaCheatError>;

    /// Queue a validated device program for the same timestamped cheat point.
    ///
    /// # Errors
    /// Refuses a foreign cut, overlapping mutation, or incompatible program.
    fn queue_gba_cheat_program(
        &mut self,
        at: GbaCut,
        program: &Program,
    ) -> Result<(), GbaCheatError>;

    /// Whether the current or pending set changes the ordinary machine.
    #[must_use]
    fn gba_live_cheats(&self) -> bool;
}

/// LCD fields and the runs bounded by them.
pub trait GbaFieldExt: Sized {
    /// Open a field at the current cut. Starting in the middle of an
    /// interval captures the suffix and produces an incomplete field.
    #[must_use]
    fn gba_field(&self) -> GbaField;

    /// Re-evaluate the pending physical boundary within the retained ceiling.
    #[must_use]
    fn gba_field_target(&self, field: GbaField) -> GbaCut;

    /// Run to the retained field's exclusive physical edge or ceiling.
    /// The caller can pair the LCD writer with a PCM sink via `FrameSink`.
    ///
    /// # Errors
    /// Rejects a field outside the current continuation or invalid state.
    fn run_gba_field(
        &mut self,
        field: GbaField,
        out: &mut dyn FrameSink,
    ) -> Result<GbaCut, RunError>;

    /// Retain the field ceiling while accepting an earlier caller cut.
    ///
    /// # Errors
    /// Rejects cuts before the current continuation.
    fn run_gba_field_prefix(
        &mut self,
        field: GbaField,
        limit: GbaCut,
        out: &mut dyn FrameSink,
    ) -> Result<GbaCut, RunError>;

    /// Publish the captured prefix. A ceiling or a missing or truncated
    /// picture prefix yields a field with no canonical digest.
    #[must_use]
    fn finish_gba_field<'a>(&self, field: GbaField, writer: FieldWriter<'a>) -> Option<Field<'a>>;
}

/// Snapshots and savestate files of one console.
pub trait GbaStateExt: Sized {
    #[must_use]
    fn gba_slot(&self) -> GbaSlot;

    #[must_use]
    fn gba_state_scratch(&self) -> GbaStateScratch;

    /// # Errors
    /// The slot must have a compatible allocation.
    fn save_gba_slot(&mut self, slot: &mut GbaSlot) -> Result<(), StateError>;

    /// # Errors
    /// Empty and incompatible slots leave the current cut untouched.
    fn load_gba_slot(&mut self, slot: &mut GbaSlot) -> Result<(), StateError>;

    #[must_use]
    fn gba_positional_size(&self) -> usize;

    /// # Errors
    /// Reports short buffers and provisional states.
    fn save_gba_positional(
        &self,
        out: &mut [u8],
        scratch: &mut GbaStateScratch,
    ) -> Result<(), StateError>;

    /// # Errors
    /// Invalid or incompatible images leave the current cut untouched.
    fn load_gba_positional(
        &mut self,
        bytes: &[u8],
        scratch: &mut GbaStateScratch,
    ) -> Result<(), StateError>;

    /// # Errors
    /// Reports size overflow or layout errors.
    fn gba_file_requirements(&self, scratch: &mut GbaStateScratch)
    -> Result<(usize, usize), Error>;

    /// # Errors
    /// Reports short buffers or incompatible layouts.
    fn save_gba_file(&self, out: &mut [u8], scratch: &mut GbaStateScratch) -> Result<usize, Error>;

    /// # Errors
    /// Invalid images leave the current cut and dirty lineage untouched.
    fn load_gba_file(
        &mut self,
        bytes: &[u8],
        scratch: &mut GbaStateScratch,
        directory: &mut Directory,
    ) -> Result<LoadReport, Error>;
}

/// Debugger views and stopped-cut edits of one console.
pub trait GbaDebugExt: Sized {
    #[must_use]
    fn gba_cpu(&self) -> GbaSnapshot;

    /// Frozen PPU latches and physical-memory decoders.
    #[must_use]
    fn gba_ppu(&self) -> &AgbPpu;

    /// Board sound for observers: per-channel stems, FIFO levels and the PSG.
    #[must_use]
    fn gba_sound(&self) -> &Sound;

    /// Saved context for attaching an observer during a held transaction.
    #[must_use]
    fn gba_pending_grant(&self) -> Option<GbaGrant>;

    #[must_use]
    fn debug_view(&self, region: GbaRegion) -> GbaDebugView<'_>;

    /// Backing WRAM bank for the current CPU mapping.
    #[must_use]
    fn gba_debug_ram_region(&self, address: u32) -> Option<GbaRegion>;

    /// # Errors
    /// The requested view must name the current canonical cut.
    fn debug_peek(&self, at: GbaCut, addr: u32, width: Size) -> Result<u32, PeekError>;

    /// Admit writes at a host-paused canonical Exact cut.
    ///
    /// # Errors
    /// The machine must be at the named non-terminal cut.
    fn debug_pause(&mut self, at: GbaCut) -> Result<(), MutationError>;

    /// # Errors
    /// Refuses unadmitted cuts, in-flight instructions and invalid register edits.
    fn debug_poke_arm(
        &mut self,
        at: GbaCut,
        values: &[Option<u32>; 17],
    ) -> Result<(), MutationError>;

    /// Admit debugger mutations after a stopped run resumes to a canonical cut.
    ///
    /// # Errors
    /// A mutation needs a live current cut and Exact admission.
    fn debug_write(&mut self, at: GbaCut, write: GbaDebugWrite) -> Result<(), MutationError>;

    /// Frozen board engine latches at this cut.
    #[must_use]
    fn gba_engines(&self) -> GbaEngineLatches;
}

/// Construction, input and execution of consoles on a link cable.
pub trait GbaLinkExt: Sized {
    /// Mount every seat and the common cable before the first instruction.
    ///
    /// # Errors
    /// Rejects invalid topology, invalid seat media or incompatible state layout.
    fn new_gba_link(config: GbaLinkConfig) -> Result<Self, GbaLinkError>;

    #[must_use]
    fn gba_link_cut(&self) -> GbaCut;

    #[must_use]
    fn gba_link_identities(&self) -> &[GbaIdentity];

    #[must_use]
    fn gba_link_backup(&self, seat: SeatId) -> Option<&[u8]>;

    #[must_use]
    fn gba_link_fingerprint(&self) -> [u8; 16];

    #[must_use]
    fn gba_link_last_input_seq(&self, seat: SeatId) -> Option<u64>;

    #[must_use]
    fn gba_link_rtc(&self, seat: SeatId) -> Option<cart::RtcSeed>;

    /// Change the clock of one console's Game Pak at the present cut (ADR-0069 A5).
    ///
    /// # Errors
    /// Refuses a machine inside an unfinished run and a pak without a clock.
    fn gba_link_change_clock(&mut self, seat: SeatId, act: ClockAct) -> Result<(), InputError>;

    #[must_use]
    fn gba_link_peek(&self, seat: SeatId, addr: u32, width: Size) -> Option<u32>;

    /// # Errors
    /// Rejects absent seats and input outside the ordered seat timeline.
    fn queue_gba_link_input(&mut self, input: GbaInputEvent) -> Result<(), InputError>;

    /// # Errors
    /// Rejects a past cut or provisional state.
    fn run_gba_link(
        &mut self,
        target: GbaCut,
        out: &mut dyn GbaLinkOutput,
    ) -> Result<GbaCut, RunError>;

    /// Run one slice anchored to seat zero's next field or STOP ceiling.
    ///
    /// # Errors
    /// Rejects a provisional state.
    fn run_gba_link_slice(&mut self, out: &mut dyn GbaLinkOutput) -> Result<GbaCut, RunError>;

    /// Index of the anchor picture and whether its closure is pending at
    /// the current exclusive cut. The host may seal its captured prefix
    /// there without advancing the PPU or any other seat.
    #[must_use]
    fn gba_link_anchor_picture(&self) -> (u64, bool);

    #[must_use]
    fn gba_link_slice(&self) -> GbaLinkSlice;

    /// Run the retained slice up to an exclusive admission cut. The boolean
    /// reports whether the anchor boundary or original ceiling was reached.
    ///
    /// # Errors
    /// Rejects cuts outside the retained interval and provisional state.
    fn run_gba_link_slice_prefix(
        &mut self,
        slice: GbaLinkSlice,
        limit: GbaCut,
        out: &mut dyn GbaLinkOutput,
    ) -> Result<(GbaCut, bool), RunError>;
}

/// Snapshots and savestate files of linked consoles.
pub trait GbaLinkStateExt: Sized {
    #[must_use]
    fn gba_link_slot(&self) -> GbaLinkSlot;

    /// # Errors
    /// The slot must have a compatible allocation.
    fn save_gba_link_slot(&mut self, slot: &mut GbaLinkSlot) -> Result<(), StateError>;

    /// # Errors
    /// Rejects empty and incompatible slots before restoring any seat.
    fn load_gba_link_slot(&mut self, slot: &mut GbaLinkSlot) -> Result<(), StateError>;

    #[must_use]
    fn gba_link_positional_size(&self) -> usize;

    #[must_use]
    fn gba_link_scratch(&self) -> Scratch<GbaLinkMachine>;

    /// # Errors
    /// Rejects short buffers and provisional states.
    fn save_gba_link_positional(
        &self,
        bytes: &mut [u8],
        scratch: &mut Scratch<GbaLinkMachine>,
    ) -> Result<(), StateError>;

    /// # Errors
    /// Rejects incompatible or malformed images before restoring any seat.
    fn load_gba_link_positional(
        &mut self,
        bytes: &[u8],
        scratch: &mut Scratch<GbaLinkMachine>,
    ) -> Result<(), StateError>;

    /// # Errors
    /// Reports size overflow or layout errors.
    fn gba_link_file_tools(&self) -> Result<GbaLinkFileTools, Error>;

    /// # Errors
    /// Reports short buffers and invalid or incompatible layouts.
    fn save_gba_link_file(
        &self,
        bytes: &mut [u8],
        tools: &mut GbaLinkFileTools,
    ) -> Result<usize, Error>;

    /// # Errors
    /// Rejects incompatible or malformed images before restoring any seat.
    fn load_gba_link_file(
        &mut self,
        bytes: &[u8],
        tools: &mut GbaLinkFileTools,
    ) -> Result<LoadReport, Error>;
}
