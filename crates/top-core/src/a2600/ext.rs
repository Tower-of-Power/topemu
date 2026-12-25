// SPDX-License-Identifier: MPL-2.0
//! Extension traits that carry the Atari 2600 methods of [`System`](crate::System). The
//! kernel owns that type, so the family adds its surface through traits and
//! reads or edits the machine through its owner key.

use alloc::{boxed::Box, vec::Vec};
use core::{convert::Infallible, num::NonZeroU64};

use top_bus::{
    CycleBacking, Observer,
    av::{AudioSink, FrameSink, Retain},
};
use top_state::{
    Scratch, StateError,
    file::{Error, LoadReport},
};
use top_tia::TimingShell;

use super::{
    A2600FileTools, A2600Memory, A2600MemoryChange, A2600MemoryWrite, A2600MutationError,
    A2600RegisterChange, AudioView, Config, ConsoleSwitch, Controller, DebugRegister, FrameRun,
    FrameWorkspace, Input, Machine, Mapper, PowerOnError, Registers, RiotView, SoundView,
    TapeMedia, TapeStatus, TiaView, VideoStart,
};
use crate::{Inspect, Play, Rewind, RuleMatch, SubmitError, Time};

/// Power-on, inspection, host input and frame runs of an Atari 2600 console.
pub trait A2600Ext: Sized {
    /// Power on a console with an explicitly selected cartridge scheme.
    ///
    /// # Errors
    /// Refuses unsupported schemes, malformed images and invalid state layouts.
    fn a2600_power_on(
        config: Config,
        rom: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, PowerOnError>;

    /// Power on with an optional confirmed 32 KiB `SaveKey`/`AtariVox` image.
    ///
    /// # Errors
    /// Refuses mismatched cartridge or EEPROM geometry and left-jack EEPROMs.
    fn a2600_power_on_with_eeprom(
        config: Config,
        rom: Box<[u8]>,
        image: Option<Box<[u8]>>,
        instance: NonZeroU64,
    ) -> Result<Self, PowerOnError>;

    /// Power on a Supercharger console: the cassette in the deck, stopped,
    /// and the BIOS in the cartridge. The BIOS must already have been
    /// identified against the firmware catalogue by its digest. The
    /// cassette and the BIOS enter the identity as one manifest hash.
    ///
    /// # Errors
    /// Refuses a configuration for another scheme, a BIOS of the wrong size
    /// and a cassette that cannot be built.
    fn a2600_power_on_supercharger(
        config: Config,
        tape: &TapeMedia,
        bios: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, PowerOnError>;

    #[must_use]
    fn a2600_audio(&self) -> AudioView;

    #[must_use]
    fn a2600_config(&self) -> Config;

    /// The devices plugged into the left and right jacks at the current cut.
    /// `Config::controllers` keeps the power-on devices.
    #[must_use]
    fn a2600_controllers(&self) -> [Controller; 2];

    /// The resistance and the button of each paddle in a jack at the current
    /// cut. `None` for a jack with another device.
    #[must_use]
    fn a2600_paddles(&self, jack: usize) -> Option<[(u16, bool); 2]>;

    /// The console switch levels as RIOT port B reads them at the current
    /// cut, before the data-direction register: bit 0 Game Reset and bit 1
    /// Select are low while pressed, bit 3 is high for colour, and bits 6
    /// and 7 are high for difficulty A on the left and right.
    #[must_use]
    fn a2600_switch_pins(&self) -> u8;

    #[must_use]
    fn a2600_timing(&self) -> TimingShell;

    /// The TIA's objects, collisions, colours and motion at the current cut.
    #[must_use]
    fn a2600_tia_view(&self) -> TiaView;

    /// The two audio channels at the current cut.
    #[must_use]
    fn a2600_sound_view(&self) -> SoundView;

    /// The RIOT's timer, flags and ports at the current cut. Nothing is
    /// read through the bus, so no flag clears.
    #[must_use]
    fn a2600_riot_view(&self) -> RiotView;

    #[must_use]
    fn a2600_registers(&self) -> Registers;

    /// The cassette deck of a Supercharger at the current cut, or `None` for
    /// any other board. A change in [`TapeStatus::cues`] says the guest has
    /// entered the BIOS loader and is waiting for [`TapeStatus::requested_id`].
    #[must_use]
    fn a2600_tape_status(&self) -> Option<TapeStatus>;

    /// Inspect live cartridge mappings, RAM and optional hotspot history.
    #[must_use]
    fn a2600_cartridge(&self) -> &Mapper;

    /// Initial EEPROM hash for movie and netplay admission.
    #[must_use]
    fn a2600_initial_eeprom_hash(&self) -> Option<[u8; 32]>;

    /// Enable or discard the bounded debugger history.
    fn a2600_log_hotspots(&mut self, enabled: bool);

    /// Read the current board decode without clearing RIOT flags or changing
    /// open bus.
    #[must_use]
    fn a2600_peek(&self, address: u16) -> u8;

    /// The storage that a CPU read (or write) at bus address `address` reaches in
    /// the current mapping, with no side effect: the numbering of
    /// [`CycleBacking::space`]. Nothing for the TIA, the RIOT registers and a
    /// board whose data is no plain image offset. The debugger names a
    /// program counter with it, host side only.
    #[must_use]
    fn a2600_backing(&self, address: u16, write: bool) -> Option<CycleBacking>;

    /// The size in bytes of one cartridge ROM bank, in the numbering of
    /// [`CycleBacking::bank`]: the image offset of a byte is its bank times this
    /// plus its offset in the bank. At least one.
    #[must_use]
    fn a2600_rom_bank_len(&self) -> u32;

    /// The exclusive edge at which the current line ends: the first colour
    /// clock of the next line. A pending RSYNC strobe moves it to three colour
    /// clocks after the next bus boundary, as the render loop does.
    #[must_use]
    fn a2600_line_end(&self) -> u64;

    /// The address of the opcode the 6507 is about to run: a fetch it has been
    /// granted and that has yet to finish, or the fetch it proposes next.
    /// Between those two there is no opcode, and mid-instruction there is none.
    #[must_use]
    fn a2600_next_opcode(&self) -> Option<u16>;

    /// The physical cartridge RAM in bank order, including unmapped banks.
    #[must_use]
    fn a2600_cart_ram(&self) -> &[u8];

    /// Enqueue a console switch transition at an exclusive Md tick.
    ///
    /// # Errors
    /// Rejects foreign or past ticks and a full input queue.
    fn a2600_submit_switch(
        &mut self,
        at: Time,
        switch: ConsoleSwitch,
        active: bool,
    ) -> Result<(), SubmitError>;

    /// Enqueue a sample or a controller attach at an exclusive Md tick, in
    /// admission order on ties. An attach that would leave a later queued
    /// sample without its device is refused; queue it after that sample's tick.
    /// Power takes effect at the next CPU boundary after draining the bus.
    ///
    /// # Errors
    /// Rejects invalid port/device pairs, foreign or past ticks and a full queue.
    fn a2600_submit_input(&mut self, at: Time, input: Input) -> Result<(), SubmitError>;

    /// Return the current dirty EEPROM image at a canonical cut. A session
    /// may persist it only after committing its emulated timeline.
    #[must_use]
    fn a2600_eeprom_dirty(&self) -> Option<&[u8]>;

    /// Acknowledge the exact image the session successfully persisted.
    /// A newer working image remains dirty if it differs from these bytes.
    ///
    /// # Errors
    /// Refuses a provisional cut, missing EEPROM or wrong image length.
    fn a2600_confirm_eeprom(&mut self, bytes: &[u8]) -> Result<(), StateError>;

    /// Write one byte of the console's 128-byte RIOT RAM at a canonical cut,
    /// for a session's cheat patches. `address` is the CPU address in
    /// `$0080..=$00FF`. Returns false and changes nothing for another
    /// address or a provisional cut. The write is a host mutation, not a bus
    /// cycle: it is not recorded and replays only if the session repeats it.
    fn a2600_poke_ram(&mut self, address: u16, value: u8) -> bool;

    /// Advance up to the first detected field edge or the exclusive horizon.
    fn run_frame_bounded(
        &mut self,
        exec: &mut Play,
        horizon: Time,
        workspace: &mut FrameWorkspace<'_>,
    ) -> FrameRun<Infallible>;

    /// [`Self::run_frame_video`] with the canonical 48 kHz PCM of the same
    /// interval. Frames arrive in index order with no gap across cuts, and
    /// every frame whose grid edge lies strictly before the cut has been emitted.
    fn run_frame_av(
        &mut self,
        exec: &mut Play,
        horizon: Time,
        workspace: &mut FrameWorkspace<'_>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> FrameRun<Infallible>;

    #[must_use]
    fn a2600_video_start(&self) -> VideoStart;

    /// Emit progressive TIA codes, including blanking, for the retained
    /// prefix. Append to the same writer across cuts and call
    /// [`VideoStart::finish`] to retain the opening raster offset in VID2.
    fn run_frame_video(
        &mut self,
        exec: &mut Play,
        horizon: Time,
        workspace: &mut FrameWorkspace<'_>,
        output: &mut impl FrameSink,
    ) -> FrameRun<Infallible>;
}

/// File and Positional state of an Atari 2600 console.
pub trait A2600StateExt: Sized {
    /// # Errors
    /// Refuses unrepresentable state buffer sizes.
    fn a2600_file_tools(&self) -> Result<A2600FileTools, Error>;

    /// # Errors
    /// Refuses provisional cuts, unregistered schemas or short buffers.
    fn a2600_save_file(&self, out: &mut [u8], tools: &mut A2600FileTools) -> Result<usize, Error>;

    /// # Errors
    /// Refuses incompatible or malformed images before committing state.
    fn a2600_load_file(
        &mut self,
        bytes: &[u8],
        tools: &mut A2600FileTools,
    ) -> Result<LoadReport, Error>;

    #[must_use]
    fn a2600_positional_len(&self) -> usize;

    /// # Errors
    /// Refuses a provisional cut or short buffer.
    fn a2600_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError>;

    /// # Errors
    /// Refuses incompatible or malformed images before committing state.
    fn a2600_decode(
        &mut self,
        bytes: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError>;
}

/// Debugger access to an Atari 2600 console: stoppable runs and admitted
/// mutations of memory and registers.
pub trait A2600DebugExt: Sized {
    /// The count of admitted debugger mutations and loads, for stale-history checks.
    #[must_use]
    fn a2600_debug_epoch(&self) -> u64;

    /// One writable view, read directly from storage.
    #[must_use]
    fn a2600_memory(&self, space: A2600Memory) -> &[u8];

    /// Write byte ranges into RIOT RAM and cartridge RAM.
    ///
    /// # Errors
    /// `Provisional` at a provisional cut, `InvalidTarget` for a range outside its view
    /// or two writes of one batch that touch the same byte. Nothing is applied on error.
    ///
    /// # Panics
    /// Panics only if a range validated above is inconsistent with its storage block.
    fn a2600_debug_write(
        &mut self,
        writes: &[A2600MemoryWrite],
    ) -> Result<Vec<A2600MemoryChange>, A2600MutationError>;

    /// The projected value of one 6507 register.
    #[must_use]
    fn a2600_debug_register(&self, register: DebugRegister) -> u16;

    /// Whether registers may change at this cut.
    #[must_use]
    fn a2600_debug_quiescent(&self) -> bool;

    /// Poke 6507 registers. A register named twice takes its last value.
    ///
    /// # Errors
    /// `Provisional` at a provisional cut, `Unavailable` unless the 6507 stands between
    /// two instructions, `InvalidTarget` for a value wider than its register. Nothing is
    /// applied on error.
    fn a2600_debug_poke(
        &mut self,
        pokes: &[(DebugRegister, u32)],
    ) -> Result<Vec<A2600RegisterChange>, A2600MutationError>;

    /// Observe a bounded frame run and collect all armed matches at its
    /// retained cut. A frame-step rule is supplied by the caller when armed.
    fn run_frame_stoppable<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        horizon: Time,
        workspace: &mut FrameWorkspace<'_>,
        frame_step: Option<RuleMatch<R>>,
    ) -> FrameRun<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind;

    /// Retain the same video prefix as a Play run to the selected stop.
    /// Tentative pixels are discarded along with speculative observations.
    fn run_frame_stoppable_video<O, R, S>(
        &mut self,
        exec: &mut Inspect<O>,
        horizon: Time,
        workspace: &mut FrameWorkspace<'_>,
        frame_step: Option<RuleMatch<R>>,
        output: Option<&mut S>,
    ) -> FrameRun<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        S: Retain;
}
