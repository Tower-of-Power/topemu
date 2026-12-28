// SPDX-License-Identifier: MPL-2.0
//! Extension traits that carry the Neo Geo CD methods of
//! [`System`](crate::System). The kernel owns that type, so the family adds its
//! surface through traits and edits the machine through its owner key.
use super::{
    Beam, CARD_LEN, CdSpeed, Disc, Firmware, FirmwareIdentity, Input, LspcControls, NgcdBootError,
    NgcdCpu, NgcdDebugMemory, NgcdMachine, NgcdMemoryChange, NgcdMemoryWrite, NgcdOptions, Profile,
    ProtectionMode, ProtectionStatus, Signal, Surface,
};
use crate::{
    DebugRegisterChange, DebugRegisterPoke, DebugRegisterPokeError, DebugWriteMemoryError, Exec,
    Inspect, Rewind, RuleMatch, RunOutcome, SubmitError,
};
use alloc::{boxed::Box, vec::Vec};
use core::num::NonZeroU64;
use top_bus::Observer;
use top_opnb::{OpnbSnapshot, StemMask};
use top_state::{
    Scratch, Slot, StateError,
    file::{self, Directory, Error, LoadReport},
};
use top_time::Time;

/// Power-on, inspection, host input and runs of a Neo Geo CD console.
pub trait NgcdExt: Sized {
    /// Forwards to [`Ngcd::boot`](super::Ngcd::boot).
    ///
    /// # Errors
    /// As [`Ngcd::boot`](super::Ngcd::boot).
    fn ngcd_boot(
        profile: Profile,
        firmware: Firmware,
        card: Option<&[u8; CARD_LEN]>,
        instance: NonZeroU64,
    ) -> Result<Self, StateError>;

    /// Forwards to [`Ngcd::boot_strict`](super::Ngcd::boot_strict).
    ///
    /// # Errors
    /// As [`Ngcd::boot_strict`](super::Ngcd::boot_strict).
    fn ngcd_boot_strict(
        profile: Profile,
        firmware: Firmware,
        card: Option<&[u8; CARD_LEN]>,
        instance: NonZeroU64,
    ) -> Result<Self, StateError>;

    /// Forwards to [`Ngcd::boot_with_hypotheses`](super::Ngcd::boot_with_hypotheses).
    ///
    /// # Errors
    /// As [`Ngcd::boot_with_hypotheses`](super::Ngcd::boot_with_hypotheses).
    fn ngcd_boot_with_hypotheses(
        profile: Profile,
        firmware: Firmware,
        card: Option<&[u8; CARD_LEN]>,
        instance: NonZeroU64,
        hypotheses: crate::VideoHacks,
    ) -> Result<Self, StateError>;

    /// Forwards to [`Ngcd::boot_with_media`](super::Ngcd::boot_with_media).
    ///
    /// # Errors
    /// As [`Ngcd::boot_with_media`](super::Ngcd::boot_with_media).
    fn ngcd_boot_with_media(
        profile: Profile,
        firmware: Firmware,
        card: Option<&[u8; CARD_LEN]>,
        instance: NonZeroU64,
        discs: Box<[Disc]>,
        inserted: Option<u8>,
    ) -> Result<Self, StateError>;

    /// Forwards to [`Ngcd::boot_with_options`](super::Ngcd::boot_with_options).
    ///
    /// # Errors
    /// As [`Ngcd::boot_with_options`](super::Ngcd::boot_with_options).
    fn ngcd_boot_with_options(
        profile: Profile,
        firmware: Firmware,
        card: Option<&[u8; CARD_LEN]>,
        instance: NonZeroU64,
        discs: Box<[Disc]>,
        inserted: Option<u8>,
        options: NgcdOptions,
    ) -> Result<Self, NgcdBootError>;

    /// Forwards to [`Ngcd::boot_unqualified_speed_probe`](super::Ngcd::boot_unqualified_speed_probe).
    ///
    /// # Errors
    /// As [`Ngcd::boot_unqualified_speed_probe`](super::Ngcd::boot_unqualified_speed_probe).
    fn ngcd_boot_unqualified_speed_probe(
        profile: Profile,
        firmware: Firmware,
        card: Option<&[u8; CARD_LEN]>,
        instance: NonZeroU64,
        discs: Box<[Disc]>,
        inserted: Option<u8>,
        options: NgcdOptions,
    ) -> Result<Self, StateError>;

    #[must_use]
    fn ngcd_configured_hacks(&self) -> crate::VideoHacks;

    #[must_use]
    fn ngcd_fired_hacks(&self) -> crate::VideoHacks;

    #[must_use]
    fn ngcd_speed(&self) -> CdSpeed;

    #[must_use]
    fn ngcd_protection_mode(&self) -> ProtectionMode;

    #[must_use]
    fn ngcd_protection_rules_digest(&self) -> [u8; 32];

    #[must_use]
    fn ngcd_protection_status(&self) -> ProtectionStatus;

    #[must_use]
    fn ngcd_firmware_identity(&self) -> FirmwareIdentity;

    #[must_use]
    fn ngcd_dma_cost_revision(&self) -> u8;

    /// SHA-256 digests of `[program, sprite, pcm, fix, sound]` RAMs for verification harnesses.
    #[must_use]
    fn ngcd_ram_digests(&self) -> [[u8; 32]; 5];

    /// Read-only view of one addressable NGCD RAM bank (`0=program, 1=sprite, 2=pcm, 3=fix, 4=sound`).
    #[must_use]
    fn ngcd_ram_slice(&self, bank: usize) -> Option<&[u8]>;

    #[must_use]
    fn ngcd_profile(&self) -> Profile;

    #[must_use]
    fn ngcd_card(&self) -> &[u8];

    /// Import the frontend's dense physical card at a host boundary.
    ///
    /// # Panics
    /// Panics if the machine was constructed with an invalid card block.
    fn import_ngcd_card(&mut self, bytes: &[u8; CARD_LEN]);

    /// Ordered immutable media identities for native replay.
    fn ngcd_media_manifest(&self) -> impl ExactSizeIterator<Item = [u8; 32]> + '_;

    /// Lid and inserted disc after all already-applied inputs.
    #[must_use]
    fn ngcd_tray(&self) -> (bool, Option<u8>);

    /// Tray state after accepted events at the current cut, for synchronous
    /// frontend controls. The events still take effect on the emulated timeline.
    #[must_use]
    fn ngcd_requested_tray(&self) -> (bool, Option<u8>);

    /// Admit both parts of one pad sample together. Start/Select update only
    /// this port even when both ports queue changes at the same tick.
    ///
    /// # Errors
    /// Rejects invalid values or times and a queue with fewer than two places.
    fn submit_ngcd_pad(
        &mut self,
        at: Time,
        port: u8,
        pressed: u8,
        start_select: u8,
    ) -> Result<(), SubmitError>;

    /// Digital pixels retained at the current cut, in the 320×224 aperture.
    #[must_use]
    fn ngcd_video(&self) -> Surface<'_>;

    /// Digital blank/reference/sync at the retained beam position.
    #[must_use]
    fn ngcd_video_signal(&self) -> (Beam, Signal);

    /// # Errors
    /// Rejects foreign or past times, invalid pad values and a full queue.
    fn submit_ngcd(&mut self, at: Time, input: Input) -> Result<(), SubmitError>;

    /// Run the board and publish indexed PCM for the retained interval.
    fn run_ngcd_with_audio<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<NgcdMachine>,
        audio: &mut impl top_bus::av::AudioSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;
}

/// File and Positional state of a Neo Geo CD console.
pub trait NgcdStateExt: Sized {
    /// The resolved fingerprint, behaviour epoch and positional schema.
    #[must_use]
    fn ngcd_state_identity(&self) -> ([u8; 16], u32, u64);

    /// # Errors
    /// Rejects an unrepresentable File size or directory bound.
    fn ngcd_file_requirements(
        &self,
        scratch: &mut Scratch<NgcdMachine>,
    ) -> Result<(usize, usize), Error>;

    #[must_use]
    fn ngcd_positional_size(&self) -> usize;

    /// # Errors
    /// Rejects a provisional cut or a short output buffer.
    fn save_ngcd_positional(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<NgcdMachine>,
    ) -> Result<(), StateError>;

    /// # Errors
    /// Invalid or incompatible images leave the machine unchanged.
    fn load_ngcd_positional(
        &mut self,
        bytes: &[u8],
        scratch: &mut Scratch<NgcdMachine>,
    ) -> Result<(), StateError>;

    /// Save a portable NGCD File, including both prepared lines and the picture.
    ///
    /// # Errors
    /// Reports an invalid cut, a schema mismatch or a short output buffer.
    fn save_ngcd_file(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<NgcdMachine>,
    ) -> Result<usize, Error>;

    /// Save a portable NGCD File with frontend slot metadata.
    ///
    /// # Errors
    /// Reports an invalid cut, a schema mismatch or a short output buffer.
    fn save_ngcd_file_with_session(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<NgcdMachine>,
        chunks: &[file::SessionChunk<'_>],
    ) -> Result<usize, Error>;

    /// Restore a compatible portable NGCD File.
    ///
    /// # Errors
    /// A malformed or incompatible image leaves the machine unchanged.
    fn load_ngcd_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<NgcdMachine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, Error>;
}

/// Debugger access to a Neo Geo CD console: read views, admitted edits and
/// stoppable runs.
pub trait NgcdDebugExt: Sized {
    /// Board and decoder latches at this cut, without reading the indexed port.
    #[must_use]
    fn ngcd_debug_controller(&self) -> super::NgcdController;

    /// The debugger epoch. An edit that changes the machine advances it, which
    /// invalidates retained receipts and the history of the stop.
    #[must_use]
    fn ngcd_debug_epoch(&self) -> u64;

    /// The program RAM offset behind a 68000 address, when it decodes to RAM.
    #[must_use]
    fn ngcd_debug_program_offset(&self, address: u32) -> Option<usize>;

    /// Write bytes into RAM at this canonical cut, atomically.
    ///
    /// Writable: program, sprite, PCM, fix and Z80 RAM, and the 68000 and Z80
    /// maps where they decode to those. System ROM, palette RAM, the memory card
    /// and backup RAM answer `Refused`: ROM is never a byte poke, the card and
    /// backup RAM belong to the save path, and palette RAM is a video device
    /// view. A 68000 map byte that is not program RAM (a port, the vector
    /// overlay, an upload window) answers `Refused` too. A write into the four
    /// bytes at the 68000's instruction boundary refills its prefetch.
    ///
    /// Only bytes that differ are reported, merged into contiguous changes. An
    /// edit that changes nothing is `Ok` and moves no epoch.
    ///
    /// # Errors
    /// The refusal reason. Nothing is applied on error.
    ///
    /// # Panics
    /// Only if a range validated here is inconsistent with its storage.
    fn ngcd_debug_write_memory(
        &mut self,
        writes: &[NgcdMemoryWrite],
    ) -> Result<Vec<NgcdMemoryChange>, DebugWriteMemoryError>;

    /// Poke a batch of architectural registers at this canonical cut,
    /// atomically. Both CPUs are validated first, so a refusal applies nothing.
    /// The epoch advances once when any projected value changed.
    ///
    /// # Errors
    /// The refusal reason. Nothing is applied on error.
    ///
    /// # Panics
    /// Only if a value validated here no longer fits its register.
    fn ngcd_debug_poke_registers(
        &mut self,
        pokes: &[DebugRegisterPoke],
    ) -> Result<Vec<DebugRegisterChange>, DebugRegisterPokeError>;

    /// The LSPC's VRAM as big-endian words. A peek: the address register stays put.
    #[must_use]
    fn ngcd_debug_vram(&self) -> &[u8];

    /// Latches and the beam at this cut, without strobing a port.
    #[must_use]
    fn ngcd_lspc_controls(&self) -> LspcControls;

    /// Reconstruct one native pixel with the board's active video storage at this cut.
    fn ngcd_lspc_hit_test(&self, x: usize, y: usize) -> Option<super::LspcHitTest>;

    /// One sprite tile through the CD fetch adapter: `[row][column]` of 4-bit pens.
    /// `None` when the tile is outside the 4 MiB sprite RAM.
    #[must_use]
    fn ngcd_debug_sprite_tile(&self, tile: u32) -> Option<[[u8; 16]; 16]>;

    /// One fix tile through the CD fetch adapter. The CD store has no banks;
    /// `bank` is ignored. `None` above the 4,096 tiles of the 128 KiB RAM.
    #[must_use]
    fn ngcd_debug_fix_tile(&self, tile: u16, bank: u8) -> Option<[[u8; 8]; 8]>;

    /// Borrow one physical storage block at this cut.
    #[must_use]
    fn ngcd_debug_memory(&self, storage: NgcdDebugMemory) -> &[u8];

    /// How many sprites are vertically eligible on each displayed line, counted
    /// on the sprite list at this cut and with no limit (T-NEO-DBG7). Read only.
    #[must_use]
    fn ngcd_debug_sprite_lines(&self) -> [u16; top_lspc::HEIGHT];

    /// One byte of the 68000 map with no side effect, or `None` for a port.
    #[must_use]
    fn ngcd_debug_main_byte(&self, address: u32) -> Option<u8>;

    /// One byte of the Z80 memory map. All 64 KiB are RAM on this board.
    #[must_use]
    fn ngcd_debug_sound_byte(&self, address: u16) -> u8;

    #[must_use]
    fn ngcd_main_registers(&self) -> top_m68000::Registers;

    #[must_use]
    fn ngcd_sound_registers(&self) -> top_z80::Registers;

    /// The current or pending 68000 instruction at a debugger cut.
    #[must_use]
    fn ngcd_main_debug_pc(&self) -> u32;

    /// Instruction at the cut, including an end announced beyond it.
    #[must_use]
    fn ngcd_debug_location(&self, cpu: NgcdCpu) -> Option<u32>;

    /// Read-only snapshot of the YM2610 (FM, SSG, ADPCM-A, timers, LFO).
    #[must_use]
    fn ngcd_ym2610_snapshot(&self) -> OpnbSnapshot;

    /// Read-only snapshot of the 68000–Z80 sound mailbox:
    /// `(command, reply, nmi_enabled, z80_released, sound_bus_held)`.
    #[must_use]
    fn ngcd_sound_mailbox(&self) -> (u8, u8, bool, bool, bool);

    /// Set the host-only YM2610 presentation mute/solo mask (T-NEO-DBG5).
    /// Canonical chip state, mixer state, savestate and PCM stay bit-identical.
    fn ngcd_set_ym2610_preview_mix(&mut self, mask: StemMask, solo_active: bool);

    /// Whether a host-only YM2610 preview mix is active.
    #[must_use]
    fn ngcd_has_preview_mix(&self) -> bool;

    /// Take the host-only preview frames produced by the most recent run, if
    /// preview mixing is active. Returns `(first_index, frames)`.
    fn ngcd_take_preview_audio(&mut self) -> Option<(u64, Vec<[i16; 2]>)>;

    /// Whether the 68000 is parked for Z80-only sound-command testing.
    #[must_use]
    fn ngcd_debug_hold_68000(&self) -> bool;

    /// Park or release the 68000 at a canonical cut so the Z80 sound driver can
    /// run without the 68000 (T-NEO-DBG5). Must be gated by `top-session`.
    ///
    /// # Errors
    /// Returns [`DebugWriteMemoryError::Provisional`] if the machine is not at
    /// a canonical cut.
    fn ngcd_debug_set_hold_68000(&mut self, held: bool) -> Result<(), DebugWriteMemoryError>;

    /// Clear 68000 sound-test hold on an external savestate load or integrity claim.
    fn ngcd_clear_hold_68000(&mut self);

    /// Post a sound command byte directly to the Z80 command latch at the
    /// canonical cut, asserting Z80 NMI when enabled (T-NEO-DBG5). Must be
    /// gated by `top-session`.
    ///
    /// # Errors
    /// Returns [`DebugWriteMemoryError::Provisional`] if the machine is not at
    /// a canonical cut.
    fn ngcd_debug_send_sound_command(&mut self, command: u8) -> Result<(), DebugWriteMemoryError>;

    /// Reset the Z80 and YM2610 at the canonical cut while preserving Z80 RAM
    /// and PCM RAM (T-NEO-DBG5). Releases the Z80 so the loaded sound driver
    /// restarts from `$0000`. Must be gated by `top-session`.
    ///
    /// # Errors
    /// Returns [`DebugWriteMemoryError::Provisional`] if the machine is not at
    /// a canonical cut.
    fn ngcd_debug_reset_sound(&mut self) -> Result<(), DebugWriteMemoryError>;

    /// [`Self::run_ngcd_stoppable`] that publishes the retained PCM once.
    ///
    /// A replay or a rejected tie pass rewinds the capture with the mixer, so
    /// the batch holds exactly the frames up to the returned cut.
    fn run_ngcd_stoppable_with_audio<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<NgcdMachine>,
        endpoint: &mut Slot<NgcdMachine>,
        audio: &mut impl top_bus::av::AudioSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind;

    /// Run to the first stop or exclusive target, retaining only its prefix.
    ///
    /// The caller lends a recovery slot for the start and one for the
    /// provisional endpoint check (ADR-0013 §§2–3).
    fn run_ngcd_stoppable<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<NgcdMachine>,
        endpoint: &mut Slot<NgcdMachine>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind;
}
