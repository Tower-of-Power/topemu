// SPDX-License-Identifier: MPL-2.0
//! Extension traits with the Atari 7800 methods of `System<A7800>`.
//!
//! The kernel owns `System`, so the family adds its surface through traits
//! and reads or edits the machine through its owner key.

use alloc::vec::Vec;
use core::{num::NonZeroU64, ops::ControlFlow};

use top_bus::{
    a7800::A7800Device,
    av::{FrameSink, Retain},
};
use top_cart::{A2600Scheme, a7800::Controller};
use top_maria::Maria;
use top_pokey::{AudioOutput, DebugView};
use top_state::{
    Scratch, StateError,
    file::{Error, LoadReport},
};
use top_time::{A7800Timebase, Time};
use top_ym2151::Ym2151;

use super::{
    A7800FileTools, A7800Memory, A7800MemoryChange, A7800MemoryWrite, A7800MutationError,
    A7800RegisterChange, BoardEvent, BupChip, BusMaster, CartridgeInspect, Config, CpuWait,
    DebugObserver, DebugRegister, DebugRun, DebugWorkspace, FrameBoundary, HscMedia, Input,
    InputPins, Machine, MemoryLocation, MemoryRegion, PowerOnError, Registers, RunError, SaveMedia,
    TiaSoundView,
};
use crate::SubmitError;

/// Power-on, passive views, host input and board runs of an Atari 7800 console.
pub trait A7800Ext: Sized {
    /// Resolve a stock BIOS by role, length and catalogue SHA-1, and power on
    /// with a stripped payload and the resolved cartridge configuration.
    /// An empty flat payload denotes an empty slot.
    ///
    /// # Errors
    /// Refuses invalid BIOS media, cartridge configurations and state geometry.
    fn a7800_power_on(
        config: Config,
        payload: &[u8],
        bios_candidates: &[&[u8]],
        instance: NonZeroU64,
    ) -> Result<Self, PowerOnError>;

    /// Power on with an optional host image for guest-visible battery RAM.
    /// A missing image starts erased.
    ///
    /// # Errors
    /// Refuses invalid BIOS media, cartridge configurations, battery image
    /// geometry and state geometry.
    fn a7800_power_on_with_battery(
        config: Config,
        payload: &[u8],
        bios_candidates: &[&[u8]],
        instance: NonZeroU64,
        battery: Option<&[u8]>,
    ) -> Result<Self, PowerOnError>;

    /// Power on with firmware and working High Score SRAM for HSC or XM.
    ///
    /// # Errors
    /// Refuses invalid or missing firmware, invalid cartridge and save geometry,
    /// and invalid state geometry.
    fn a7800_power_on_with_hsc(
        config: Config,
        payload: &[u8],
        bios_candidates: &[&[u8]],
        instance: NonZeroU64,
        battery: Option<&[u8]>,
        hsc: HscMedia<'_>,
    ) -> Result<Self, PowerOnError>;

    /// Power on with independently supplied HSC and controller save images.
    ///
    /// # Errors
    /// Refuses unsupported hardware, invalid firmware or invalid save geometry.
    fn a7800_power_on_with_saves(
        config: Config,
        payload: &[u8],
        bios_candidates: &[&[u8]],
        instance: NonZeroU64,
        battery: Option<&[u8]>,
        media: SaveMedia<'_>,
    ) -> Result<Self, PowerOnError>;

    /// Connect an Atari 2600 cartridge to a stock Atari 7800 and run its BIOS.
    ///
    /// # Errors
    /// Refuses unqualified firmware, unsupported cartridge schemes and invalid
    /// controller or cartridge media.
    fn a7800_power_on_2600_cart(
        config: Config,
        scheme: A2600Scheme,
        payload: &[u8],
        bios_candidates: &[&[u8]],
        instance: NonZeroU64,
        eeprom: Option<&[u8]>,
    ) -> Result<Self, PowerOnError>;

    /// Authored BIOS and cartridge for the compatibility hand-off, WSYNC,
    /// qualified VSYNC falls and RIOT input reads.
    ///
    /// # Errors
    /// Refuses invalid fixture state setup.
    #[cfg(feature = "native-bench")]
    fn a7800_compatibility_fixture(instance: NonZeroU64) -> Result<Self, PowerOnError>;

    /// A closed, project-authored fixture for the benchmark and session tests.
    /// Both the cartridge and boot program use project-authored data.
    ///
    /// # Errors
    /// Refuses invalid fixture state setup.
    #[cfg(feature = "native-bench")]
    fn a7800_dma_fixture(config: Config, instance: NonZeroU64) -> Result<Self, PowerOnError>;

    #[must_use]
    fn a7800_timebase(&self) -> A7800Timebase;

    #[must_use]
    fn a7800_inptctrl(&self) -> u8;

    #[must_use]
    fn a7800_registers(&self) -> Registers;

    #[must_use]
    fn a7800_maria(&self) -> &Maria;

    /// Grant timestamp of the active MARIA pass, including its charged hold.
    #[must_use]
    fn a7800_dma_grant(&self) -> Option<Time>;

    /// Current denied CPU slot, which can extend past a logical pin release.
    #[must_use]
    fn a7800_cpu_wait(&self) -> Option<(CpuWait, Time)>;

    /// Inspect cartridge wiring and mapping without issuing a bus strobe.
    #[must_use]
    fn a7800_cartridge(&self) -> &dyn CartridgeInspect;

    /// Battery RAM working bytes at the current cut. The session writer
    /// consumes these only at confirmed, retained frame ends.
    #[must_use]
    fn a7800_hsc_sram(&self) -> Option<&[u8]>;

    #[must_use]
    fn a7800_cartridge_battery(&self) -> Option<&[u8]>;

    /// Guest-visible right-jack EEPROM working bytes at the current cut.
    #[must_use]
    fn a7800_eeprom(&self) -> Option<&[u8]>;

    /// Inspect the current selected target without strobing it or changing residue.
    #[must_use]
    fn a7800_peek(&self, master: BusMaster, address: u16) -> u8;

    #[must_use]
    fn a7800_boundary(&self) -> Option<FrameBoundary>;

    /// Next fixed boundary or the latest possible detected TIA boundary.
    #[must_use]
    fn a7800_next_frame_cut(&self) -> Option<Time>;

    /// Advance without capture, returning a typed Atari 7800 stop.
    ///
    /// # Errors
    /// Refuses invalid target times or provisional state, and returns a
    /// typed stop on time exhaustion.
    fn a7800_run_until(&mut self, target: Time) -> Result<Time, RunError>;

    /// Advance the board and stream native MARIA and TIA spans and indexed PCM.
    ///
    /// # Errors
    /// Refuses invalid target times or provisional state, and returns a
    /// typed stop at the current cut on time exhaustion.
    fn a7800_run_until_av(
        &mut self,
        target: Time,
        output: &mut dyn FrameSink,
    ) -> Result<Time, RunError>;

    /// Stream ordered board events with optional native video and PCM.
    ///
    /// A break returned on a DMA read leaves an in-grant debugger cut with
    /// that read consumed. Later ordinals resume before time advances.
    /// Breaks on other events have no effect. Exact target cuts are exclusive.
    ///
    /// # Errors
    /// Returns typed board stops, including `MariaDmaRead`, or refuses
    /// invalid target times or provisional state.
    fn a7800_run_observed(
        &mut self,
        target: Time,
        output: Option<&mut dyn FrameSink>,
        observe: &mut dyn FnMut(BoardEvent) -> ControlFlow<()>,
    ) -> Result<Time, RunError>;

    /// Stream board events with optional guest diagnostic evidence.
    ///
    /// # Errors
    /// Returns the same typed stops and validation errors as
    /// [`Self::a7800_run_observed`].
    fn a7800_run_observed_with_guest(
        &mut self,
        target: Time,
        output: Option<&mut dyn FrameSink>,
        guest: bool,
        observe: &mut dyn FnMut(BoardEvent) -> ControlFlow<()>,
    ) -> Result<Time, RunError>;

    #[must_use]
    fn a7800_sram(&self) -> &[u8];

    /// Edit physical console SRAM by offset without dispatching a bus cycle.
    fn a7800_edit_sram(&mut self, offset: usize, value: u8) -> bool;

    /// Inspect the held TIA contribution before board mixing.
    #[must_use]
    fn a7800_tia_audio_level(&self) -> u16;

    /// Passive per-chip inspection in POKEY 1, POKEY 2 order.
    #[must_use]
    fn a7800_pokey_debug(&self) -> [Option<DebugView>; 2];

    /// Inspect the per-channel DAC codes and pin level in POKEY 1, POKEY 2 order.
    #[must_use]
    fn a7800_cartridge_pokey_audio(&self) -> [Option<AudioOutput>; 2];

    /// Inspect one physical 8 KiB XM RAM page, independent of window decode.
    #[must_use]
    fn a7800_xm_ram_page(&self, page: u8) -> Option<&[u8]>;

    /// Inspect both XM RAM page selectors in low-window, high-window order.
    #[must_use]
    fn a7800_xm_ram_pages(&self, master: BusMaster) -> Option<[u8; 2]>;

    /// Inspect the installed XM's YM2151 without performing a bus access.
    #[must_use]
    fn a7800_xm_ym2151(&self) -> Option<&Ym2151>;

    /// Inspect the held YM2151 stereo frame, before the board sums its lanes.
    #[must_use]
    fn a7800_xm_ym2151_audio(&self) -> Option<[i16; 2]>;

    /// Inspect the fitted XM POKEY and its fixed input clock in millihertz.
    #[must_use]
    fn a7800_xm_pokey_debug(&self) -> Option<(DebugView, u64)>;

    /// Inspect the XM POKEY's channel and pin levels.
    #[must_use]
    fn a7800_xm_pokey_audio(&self) -> Option<AudioOutput>;

    /// Inspect the fitted `BupChip`: its music data and held stereo frame.
    #[must_use]
    fn a7800_bupchip(&self) -> Option<&BupChip>;

    /// Port B of the console switches, active low: Reset bit 0, Select bit 1
    /// and Pause bit 3; the left and right difficulty A positions are bits 6
    /// and 7.
    #[must_use]
    fn a7800_console_switches(&self) -> u8;

    /// The controllers in the two jacks once every queued attach has landed.
    /// The configuration holds the ones fitted at power-on.
    #[must_use]
    fn a7800_controllers(&self) -> [Controller; 2];

    /// Queue a board input. Equal-edge events retain submission order.
    ///
    /// # Errors
    /// Refuses a foreign or past timestamp, a port that does not exist or
    /// does not hold the matching device, or a full queue.
    fn a7800_submit_input(&mut self, at: Time, input: Input) -> Result<(), SubmitError>;
}

/// File and Positional state of an Atari 7800 console.
pub trait A7800StateExt: Sized {
    #[must_use]
    fn a7800_positional_len(&self) -> usize;

    #[must_use]
    fn a7800_schema_digest(&self) -> u64;

    #[must_use]
    fn a7800_fingerprint(&self) -> [u8; 16];

    /// # Errors
    /// Refuses a provisional cut or short output buffer.
    fn a7800_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError>;

    /// # Errors
    /// Rejects incompatible identity or malformed state atomically.
    fn a7800_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError>;

    /// # Errors
    /// Refuses unrepresentable state buffer sizes.
    fn a7800_file_tools(&self) -> Result<A7800FileTools, Error>;

    /// # Errors
    /// Refuses a provisional cut, unregistered layout or short buffer.
    fn a7800_save_file(&self, out: &mut [u8], tools: &mut A7800FileTools) -> Result<usize, Error>;

    /// # Errors
    /// Rejects incompatible identity or malformed state atomically.
    fn a7800_load_file(
        &mut self,
        input: &[u8],
        tools: &mut A7800FileTools,
    ) -> Result<LoadReport, Error>;
}

/// Debugger access to an Atari 7800 console: stoppable runs, device and storage
/// inspection, and admitted mutations of memory and registers.
pub trait A7800DebugExt: Sized {
    /// Advance to an exclusive cut, keeping output and journal entries once.
    /// The caller lends storage for discovery and the conditional equality
    /// check. Trace-only sessions can use `a7800_run_observed` directly.
    #[must_use]
    fn a7800_run_debug<O: DebugObserver>(
        &mut self,
        target: Time,
        output: &mut impl Retain,
        observer: &mut O,
        workspace: &mut DebugWorkspace,
    ) -> DebugRun<O::Reason>;

    /// The current slot's original grant edge and decode, for capture attached
    /// between the grant and the device strobe.
    #[must_use]
    fn a7800_debug_cpu_slot(&self) -> Option<BoardEvent>;

    #[must_use]
    fn a7800_input_pins(&self) -> InputPins;

    /// The SALLY opcode boundary, including an opcode granted but not yet strobed.
    #[must_use]
    fn a7800_opcode_boundary(&self) -> Option<(u16, bool)>;

    /// The stripped cartridge byte currently visible to SALLY at this address.
    #[must_use]
    fn a7800_rom_offset(&self, address: u16) -> Option<usize>;

    /// Device addresses are register offsets for MARIA and TIA, RIOT-local
    /// offsets for RIOT, and logical bus addresses for Sally, cart and POKEY.
    #[must_use]
    fn a7800_device_byte(&self, device: A7800Device, address: u16) -> Option<u8>;

    /// Storage length for an inspection region. Register holes are
    /// accounted for separately by `a7800_debug_region_byte`.
    #[must_use]
    fn a7800_debug_region_len(&self, region: MemoryRegion) -> Option<usize>;

    #[must_use]
    fn a7800_debug_region_byte(&self, region: MemoryRegion, offset: usize) -> Option<u8>;

    #[must_use]
    fn a7800_debug_write_location(&self, address: u16) -> Option<MemoryLocation>;

    #[must_use]
    fn a7800_tia_sound(&self) -> TiaSoundView;

    #[must_use]
    fn a7800_jammed(&self) -> bool;

    #[must_use]
    fn a7800_line_ram(&self) -> &[u8];

    #[must_use]
    fn a7800_bios_rom(&self) -> &[u8];

    /// The count of admitted debugger mutations and loads, for stale-history checks.
    #[must_use]
    fn a7800_debug_epoch(&self) -> u64;

    /// One writable view, read directly from storage.
    #[must_use]
    fn a7800_memory(&self, space: A7800Memory) -> Option<&[u8]>;

    /// Write byte ranges directly to physical storage.
    ///
    /// # Errors
    /// `Provisional` at a provisional cut, `InvalidTarget` for a range outside its view
    /// or two writes of one batch that touch the same byte. Nothing is applied on error.
    ///
    /// # Panics
    /// Panics only if a range validated above is inconsistent with its storage block.
    fn a7800_debug_write(
        &mut self,
        writes: &[A7800MemoryWrite],
    ) -> Result<Vec<A7800MemoryChange>, A7800MutationError>;

    /// The projected value of one Sally register.
    #[must_use]
    fn a7800_debug_register(&self, register: DebugRegister) -> u16;

    /// Whether registers may change at this cut.
    #[must_use]
    fn a7800_debug_quiescent(&self) -> bool;

    /// Poke Sally registers. A register named twice takes its last value.
    ///
    /// # Errors
    /// `Provisional` at a provisional cut, `Unavailable` unless the Sally stands between
    /// two instructions or a granted replacement fetch would require a different
    /// slot period, `InvalidTarget` for a value wider than its register. Nothing is
    /// applied on error.
    ///
    /// # Panics
    /// Panics if a validated register write fails at an idle CPU boundary.
    fn a7800_debug_poke(
        &mut self,
        pokes: &[(DebugRegister, u32)],
    ) -> Result<Vec<A7800RegisterChange>, A7800MutationError>;
}
