// SPDX-License-Identifier: MPL-2.0
//! Extension traits with the Atari 5200 methods of `System<A5200>`.
//!
//! The kernel owns `System`, so the family adds its surface through traits
//! and reads or edits the machine through its owner key. The implementations
//! are next to the code they use: `board`, `run`, `state` and `debug`.

use alloc::vec::Vec;
use core::num::NonZeroU64;

use top_6502::Registers;
use top_antic::Beam;
use top_bus::{
    CycleKind, Observer,
    a5200::Position,
    av::{Field, FieldInfo, FieldWriter, FrameSink},
};
use top_cart::a5200::Scheme;
use top_state::{
    Scratch, Slot, StateError,
    file::{Error as FileError, LoadReport},
};
use top_time::Time;

use super::{
    A5200ArmedOutput, A5200Field, A5200FileTools, Config, Controller, DebugRegister, Device, Error,
    FirmwareRole, Input, Machine, MutationError,
};
use crate::{Exec, Inspect, ResumeSet, Rewind, RuleMatch, RunOutcome};

/// Power-on, host input, cartridge patches and passive views of an Atari 5200.
pub trait A5200Ext: Sized {
    /// Cold start with a normalized linear cartridge and explicit firmware.
    ///
    /// # Errors
    /// Rejects missing or invalid stock firmware, bad fixed geometry and invalid state layouts.
    fn a5200_power_on(
        config: Config,
        scheme: Scheme,
        cart: &[u8],
        role: FirmwareRole,
        firmware: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, Error>;

    /// Queue a host input on the NTSC grid in acceptance order at equal ticks.
    ///
    /// A pot keeps the old drive up to the timestamp and the new one from
    /// there. A key or trigger change is visible to a scan at that tick.
    ///
    /// # Errors
    /// Rejects past or foreign ticks, a jack without a device for the input,
    /// an axis position its device cannot produce, reserved bits and a full
    /// queue.
    fn a5200_input(&mut self, at: Option<Time>, input: Input) -> Result<(), Error>;

    /// Admit a host CX53 report with fire levels atomically. The returned
    /// controller record carries the keypad levels already scheduled at that
    /// tick. A zero delta releases held motion.
    ///
    /// # Errors
    /// Rejects an invalid timestamp, a non-CX53 jack or a full queue.
    fn a5200_trackball_report(
        &mut self,
        at: Time,
        port: u8,
        delta: [i16; 2],
        fire: [bool; 2],
    ) -> Result<Controller, Error>;

    /// Replace the session's bank-aware cartridge overlays.
    fn a5200_replace_rom_patches(
        &mut self,
        writes: impl IntoIterator<Item = (u16, u8, u8)>,
    ) -> bool;

    /// Write a byte to physical DRAM using the snapshot page barrier.
    fn a5200_write_dram(&mut self, address: u16, value: u8) -> bool;

    #[must_use]
    fn a5200_dram(&self) -> &[u8];

    #[must_use]
    fn a5200_device(&self, port: u8) -> Device;

    /// The levels of a jack at the cut, with the reports that wait for it.
    #[must_use]
    fn a5200_controller(&self, port: u8) -> Controller;

    /// A side-effect-free inspect read using the CPU bus retain latch.
    /// The execution pass settles all pending chip clocks before returning.
    #[must_use]
    fn a5200_peek(&self, address: u16) -> u8;

    #[must_use]
    fn a5200_registers(&self) -> Registers;
}

/// Board runs, field prediction and native field output of an Atari 5200.
pub trait A5200RunExt: Sized {
    /// SALLY's pending bus effect, when the opening edge already granted it.
    #[must_use]
    fn a5200_cpu_access(&self) -> Option<(u16, CycleKind)>;

    /// Beam coordinate containing the current exclusive cut.
    #[must_use]
    fn a5200_beam(&self) -> Beam;

    /// Predict the next exclusive (248,0) cut from the current beam.
    #[must_use]
    fn a5200_predict_field(&self) -> Option<A5200Field>;

    /// Report alignment against the retained prediction after reaching its target.
    #[must_use]
    fn a5200_field_info(&self, field: A5200Field) -> Option<FieldInfo>;

    /// Advance to an exclusive target and deliver native video and canonical PCM.
    /// Append to the same sink across sub-intervals of a retained field.
    fn run_a5200_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// Restore the pending receipt waivers from a same-instance session
    /// checkpoint after restoring its machine and observer journal.
    fn a5200_restore_inspect_resume<O: Observer>(
        &self,
        inspect: &mut Inspect<O>,
        resume: &ResumeSet,
    );

    /// Run with exclusive debugger stops and reusable rollback slots.
    /// Pass the resulting cut back unchanged when resuming a retained field.
    fn run_a5200_stoppable<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind;

    /// Deliver only the retained prefix of a stop or replay pass.
    fn run_a5200_stoppable_with_output<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind;

    /// Retain the first pass when its last completed phase precedes the cut.
    /// The caller lends reusable storage for the unpublished output suffix.
    fn run_a5200_staged<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        output: &mut impl FrameSink,
        staging: &mut A5200ArmedOutput,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind;

    /// Finish a retained GTIA field. Keep the same writer (or its saved
    /// prefix) across stops. Missing clocks and overflow suppress its digest.
    #[must_use]
    fn a5200_finish_field<'a>(
        &self,
        field: A5200Field,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>>;
}

/// Identity and Positional and File state of an Atari 5200.
pub trait A5200StateExt: Sized {
    /// SHA-256 of the monitor mapped at cold entry.
    #[must_use]
    fn a5200_bios_sha256(&self) -> [u8; 32];

    #[must_use]
    fn a5200_fingerprint(&self) -> [u8; 16];

    #[must_use]
    fn a5200_positional_len(&self) -> usize;

    /// # Errors
    /// Refuses a provisional cut or a short buffer.
    fn a5200_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError>;

    /// # Errors
    /// Refuses malformed or incompatible snapshots before changing the board.
    fn a5200_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError>;

    /// # Errors
    /// Refuses an unregistered layout or an unrepresentable state size.
    fn a5200_file_tools(&self) -> Result<A5200FileTools, FileError>;

    /// # Errors
    /// Refuses a provisional cut or insufficient output space.
    fn a5200_save_file(
        &self,
        out: &mut [u8],
        tools: &mut A5200FileTools,
    ) -> Result<usize, FileError>;

    /// # Errors
    /// Refuses malformed data or the wrong identity before changing the board.
    fn a5200_load_file(
        &mut self,
        input: &[u8],
        tools: &mut A5200FileTools,
    ) -> Result<LoadReport, FileError>;
}

/// Debugger inspection of an Atari 5200, and edits of its DRAM and registers.
pub trait A5200DebugExt: Sized {
    /// Raw character and player/missile storage selected by ANTIC.
    #[must_use]
    fn a5200_antic_memory_layout(&self) -> top_antic::MemoryLayout;

    /// Physical ANTIC position at the exclusive cut.
    #[must_use]
    fn a5200_position(&self) -> Position;

    /// The mapper bank and physical payload offset visible at this address.
    #[must_use]
    fn a5200_window(&self, address: u16) -> Option<top_cart::a5200::Window>;

    /// The mounted cartridge and its immutable debug mapping.
    #[must_use]
    fn a5200_cartridge(&self) -> &top_cart::a5200::Cartridge;

    /// Length of the cartridge payload.
    #[must_use]
    fn a5200_rom_len(&self) -> usize;

    /// The GTIA, for read-only inspection.
    #[must_use]
    fn a5200_gtia(&self) -> &top_gtia::Gtia;

    /// The POKEY, for read-only inspection.
    #[must_use]
    fn a5200_pokey(&self) -> &top_pokey::Pokey;

    /// The board audio coupling, which a presentation mixer starts from.
    #[must_use]
    fn a5200_mixer(&self) -> top_audio::a5200::Mixer;

    /// Address ranges that the installed cartridge decodes as bank-select writes.
    fn a5200_bank_write_ranges(&self) -> impl Iterator<Item = (u16, u16)>;

    /// Whether the next SALLY operation is an opcode fetch.
    #[must_use]
    fn a5200_between_instructions(&self) -> bool;

    /// Whether ANTIC is holding the CPU with WSYNC.
    #[must_use]
    fn a5200_wsync(&self) -> bool;

    /// Immutable physical cartridge image in payload order.
    #[must_use]
    fn a5200_rom(&self) -> &[u8];

    /// Immutable physical BIOS image without its logical mirror.
    #[must_use]
    fn a5200_bios(&self) -> &[u8];

    #[must_use]
    fn a5200_debug_epoch(&self) -> u64;

    #[must_use]
    fn a5200_debug_canonical(&self) -> bool;

    /// Apply sorted, disjoint, physical DRAM edits through the page barrier.
    ///
    /// # Errors
    /// Refuses a provisional cut, overlapping or unsorted ranges, and
    /// ranges that would extend outside DRAM. Nothing is written on refusal.
    fn a5200_debug_write(&mut self, writes: &[(usize, Vec<u8>)]) -> Result<bool, MutationError>;

    #[must_use]
    fn a5200_debug_register(&self, register: DebugRegister) -> u16;

    /// Poke architectural registers, with the last value winning for duplicate names.
    ///
    /// # Errors
    /// Refuses a provisional cut, an active instruction, or an out-of-range value.
    /// No register is applied until every value has been validated.
    fn a5200_debug_poke(
        &mut self,
        pokes: &[(DebugRegister, u32)],
    ) -> Result<Vec<(DebugRegister, u16, u16)>, MutationError>;
}
