// SPDX-License-Identifier: MPL-2.0
//! Extension traits that carry the Game Boy methods of [`System`].
//! The kernel owns that type, so the family adds its surface through traits
//! and reads or changes the machine through its owner key.

use alloc::{boxed::Box, vec::Vec};
use core::{convert::Infallible, num::NonZeroU64};

use top_bus::{
    Observer,
    av::{FrameSink, Level},
};
use top_sm83::{Dormant, Registers};
use top_state::{
    Scratch, StateError,
    file::{Error, LoadReport},
};
use top_time::{
    Time,
    civil::{CivilTime, ClockAct},
};

use super::{
    ApuInspection, ArbitrationStrobe, BarcodeBoy, BarcodeBoyState, BootClass, BootRole, CartError,
    DurableImport, GB_CAMERA_PIXELS, Gb, GbBankedAddress, GbBeam, GbBoardState, GbCart,
    GbCartConfig, GbConfig, GbCutReason, GbDebugRun, GbDmaState, GbFileTools, GbFrameBoundary,
    GbFrameRun, GbFrameWorkspace, GbInput, GbJoypadState, GbMemoryRegion, GbMutationError,
    GbPowerOnError, GbPpu, GbProfile, GbRetain, GbSerialState, GbSharedObserver, GbTimerState,
    GbVideoStart, Machine, RtcSnapshot, Sm83Registers, SramImport,
    dmg07::{Dmg07Hub, Dmg07Options, GbQuadIdentity, GbQuadMachine, GbQuadOutput, GbQuadSeat},
    pair::{
        GbPairIdentity, GbPairLcd, GbPairMachine, GbPairOptions, GbPairOutput, GbSeat,
        IrCapabilities, MEMORY_BYTES, MobileAdapter, SerialTopology, ServiceEvent,
    },
    sgb::SgbClock,
};
use crate::{Inspect, Play, Rewind, RuleMatch, RunOutcome, SubmitError, System};

/// Power-on, inspection, host input, cartridge peripherals and frame runs of
/// a standalone Game Boy console.
pub trait GbExt: Sized {
    /// Power on a standalone DMG or MGB Game Boy console.
    ///
    /// # Errors
    /// Rejects unsupported profiles, invalid boot ROMs, unsupported cartridge
    /// mappers, save-RAM length mismatches, and invalid state layouts.
    fn gb_power_on(
        config: GbConfig,
        rom: Box<[u8]>,
        save_ram: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, GbPowerOnError>;

    /// Power on with a resolved board and its normalized immutable ROM body.
    ///
    /// # Errors
    /// Rejects unsupported profiles, invalid media and mismatched save RAM.
    fn gb_power_on_resolved(
        config: GbConfig,
        profile: top_cart::gb::BoardProfile,
        rom: Box<[u8]>,
        save_ram: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, GbPowerOnError>;

    /// Power on with an explicit [`GbCartConfig`] and immutable ROM bytes.
    ///
    /// # Errors
    /// Rejects unsupported profiles, invalid boot ROMs, invalid cartridge geometry,
    /// save-RAM mismatches, and invalid state layouts.
    fn gb_power_on_with_cart_config(
        config: GbConfig,
        cart_config: GbCartConfig,
        rom: Box<[u8]>,
        save_ram: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, GbPowerOnError>;

    #[must_use]
    fn gb_profile(&self) -> GbProfile;

    #[must_use]
    fn gb_registers(&self) -> Registers;

    #[must_use]
    fn gb_ime(&self) -> bool;

    #[must_use]
    fn gb_ir(&self) -> u8;

    #[must_use]
    fn gb_dormant(&self) -> Option<Dormant>;

    #[must_use]
    fn gb_timer(&self) -> GbTimerState;

    #[must_use]
    fn gb_joypad(&self) -> GbJoypadState;

    #[must_use]
    fn gb_serial(&self) -> GbSerialState;

    #[must_use]
    fn gb_dma(&self) -> GbDmaState;

    /// Read live APU state without accessing the CPU bus.
    #[must_use]
    fn gb_apu_inspect(&self) -> ApuInspection;

    /// The pixel processing unit at the current cut.
    #[must_use]
    fn gb_ppu(&self) -> GbPpu;

    #[must_use]
    fn gb_board(&self) -> GbBoardState;

    #[must_use]
    fn gb_cart(&self) -> &GbCart;

    /// Deliver a recorded tilt sample at the current guest cut.
    ///
    /// # Errors
    /// Refuses a past, foreign, future or provisional cut, or a cartridge
    /// without an accelerometer.
    fn gb_set_tilt(&mut self, at: Time, x: i16, y: i16) -> Result<(), SubmitError>;

    /// Retained rumble level for the outward effect sink.
    #[must_use]
    fn gb_rumble_level(&self, port: u32) -> Option<Level>;

    /// Retained motor duty level at the last logical field boundary.
    #[must_use]
    fn gb_rumble_field_level(&self, port: u32) -> Option<Level>;

    /// Drive the cartridge IR input from a connected optical peer.
    fn gb_set_cart_ir_input(&mut self, light: bool);

    /// Read the cartridge's IR LED drive level.
    #[must_use]
    fn gb_cart_ir_output(&self) -> Option<bool>;

    /// Consume the pending cartridge speaker tone selection.
    fn gb_take_cart_tone(&mut self) -> Option<u8>;

    /// Supply the latest canonical `128 × 112` `L8` sensor frame for a Pocket
    /// Camera cartridge. Buffered as the host preview image and latched
    /// atomically at the next `CAPTURE` `0 -> 1` edge.
    fn gb_set_camera_frame(&mut self, frame: &[u8; GB_CAMERA_PIXELS]);

    /// Attach and power on the standalone Barcode Boy serial endpoint on seat 0.
    ///
    /// # Errors
    /// Rejects a provisional machine cut.
    fn gb_attach_barcode_boy(&mut self) -> Result<(), SubmitError>;

    /// Unplug the standalone Barcode Boy serial endpoint, cancelling any active
    /// send and releasing the serial input line back to idle high.
    ///
    /// # Errors
    /// Rejects a provisional machine cut.
    fn gb_detach_barcode_boy(&mut self) -> Result<(), SubmitError>;

    /// Inspect the standalone Barcode Boy serial peripheral endpoint.
    #[must_use]
    fn gb_barcode_boy(&self) -> &BarcodeBoy;

    /// Whether the standalone Barcode Boy serial peripheral is currently attached.
    #[must_use]
    fn gb_barcode_boy_attached(&self) -> bool;

    /// Copy the deterministic `GBBC` v1 Barcode Boy peripheral state at the current cut.
    #[must_use]
    fn gb_barcode_boy_state(&self) -> BarcodeBoyState;

    /// Validate and atomically restore `GBBC` v1 Barcode Boy peripheral state at
    /// the current canonical cut.
    ///
    /// # Errors
    /// Rejects provisional cuts or invalid/past peripheral state without mutating state.
    fn gb_restore_barcode_boy(&mut self, state: &BarcodeBoyState) -> Result<(), StateError>;

    /// Encode the standalone `GBBC` v1 Barcode Boy state record (`BARCODE_STATE_LEN` bytes).
    ///
    /// # Errors
    /// Rejects provisional cuts or short output buffers.
    fn gb_encode_barcode_boy(&self, out: &mut [u8]) -> Result<usize, StateError>;

    /// Decode, validate against the current cut, and atomically restore a `GBBC` v1
    /// Barcode Boy state record.
    ///
    /// # Errors
    /// Rejects provisional cuts and malformed or inconsistent state records.
    fn gb_decode_barcode_boy(&mut self, bytes: &[u8]) -> Result<(), StateError>;

    /// Enqueue a timestamped 13-digit ASCII Barcode Boy swipe event on `DomainId::Gb`.
    ///
    /// # Errors
    /// Atomically rejects foreign domains, terminal horizon timestamps, past timestamps,
    /// provisional cuts, detached/wrong-seat topologies, invalid payloads, and full queues.
    fn gb_submit_barcode_swipe(
        &mut self,
        at: Time,
        seat: u8,
        digits: &[u8],
    ) -> Result<(), SubmitError>;

    /// Enqueue a timestamped `0..=256`-byte Pocket Sonar water-column profile on `DomainId::Gb`.
    ///
    /// # Errors
    /// Atomically rejects non-sonar cartridges, wrong seat, foreign/terminal/past timestamps,
    /// provisional cuts, lengths above 256 bytes, and full queues.
    fn gb_submit_sonar_profile(
        &mut self,
        at: Time,
        seat: u8,
        samples: &[u8],
    ) -> Result<(), SubmitError>;

    /// Seed mapper-specific persistent storage at the initial machine cut.
    ///
    /// # Errors
    /// Rejects a noninitial or provisional cut or an invalid durable format.
    fn gb_import_durable(&mut self, data: &[u8]) -> Result<DurableImport, CartError>;

    /// Import initial SRAM with mapper-specific normalization.
    ///
    /// # Errors
    /// Rejects a noninitial or provisional machine cut.
    fn gb_import_sram(&mut self, data: &[u8]) -> Result<SramImport, CartError>;

    /// Apply a normalized RTC start at the initial machine cut.
    ///
    /// # Errors
    /// Rejects a noninitial cut, a missing RTC or an invalid phase.
    fn gb_set_rtc_start(&mut self, start: RtcSnapshot) -> Result<(), CartError>;

    /// Set the clock to a date at the initial cut, if it has dates.
    ///
    /// # Errors
    /// Rejects a noninitial cut.
    fn gb_set_rtc_date(&mut self, date: CivilTime) -> Result<(), CartError>;

    /// Apply the seconds that the clock was away, at the initial cut.
    ///
    /// # Errors
    /// Rejects a noninitial cut or a cartridge without an RTC.
    fn gb_advance_rtc_offline(&mut self, elapsed_seconds: u64) -> Result<(), CartError>;

    /// Change the clock of the cartridge at the present cut (ADR-0069 A5).
    ///
    /// # Errors
    /// Refuses a machine inside an unfinished run, one without a clock, and a
    /// date for a clock that has none.
    fn gb_change_clock(&mut self, act: ClockAct) -> Result<(), SubmitError>;

    /// Forward confirmation from the owner of the durable writer.
    fn gb_confirm_saved(&mut self, generation: u64) -> bool;

    #[must_use]
    fn gb_wram(&self) -> &[u8];

    #[must_use]
    fn gb_hram(&self) -> &[u8];

    #[must_use]
    fn gb_vram(&self) -> &[u8];

    #[must_use]
    fn gb_oam(&self) -> &[u8];

    /// Side-effect-free memory peek at `addr` (drives no guest bus or contention).
    #[must_use]
    fn gb_peek(&self, addr: u16) -> u8;

    /// Pure bus-ownership arbitration snapshot at the current cut.
    #[must_use]
    fn gb_arbitration_strobe(&self) -> ArbitrationStrobe;

    /// Most recently recognized logical frame boundary, if any.
    #[must_use]
    fn gb_last_frame_boundary(&self) -> Option<GbFrameBoundary>;

    /// Pure ADR-0025 §4 frame-cut candidate query assuming no future `LCDC` writes.
    #[must_use]
    fn gb_next_frame_cut(&self) -> (Time, GbCutReason);

    /// Capture video opening metadata at the current cut for [`GbVideoStart::finish`].
    #[must_use]
    fn gb_video_start(&self) -> GbVideoStart;

    /// Enqueue a timestamped host input on `DomainId::Gb` in acceptance order.
    ///
    /// # Errors
    /// Rejects foreign domains, terminal-horizon timestamps, past timestamps,
    /// provisional cuts, and full input queues without altering machine state.
    fn gb_submit_input(&mut self, at: Time, input: GbInput) -> Result<(), SubmitError>;

    /// Advance up to the earliest live ADR-0025 §4 logical frame cut or `horizon`.
    fn gb_run_frame_bounded(
        &mut self,
        exec: &mut Play,
        horizon: Time,
        workspace: &mut GbFrameWorkspace<'_>,
    ) -> GbFrameRun<Infallible>;

    /// Advance up to the earliest live logical frame cut or `horizon`, emitting
    /// canonical `SourceId::GbPpu` pixels and `GB_AUDIO_SOURCE` PCM to `output`.
    fn gb_run_frame_video(
        &mut self,
        exec: &mut Play,
        horizon: Time,
        workspace: &mut GbFrameWorkspace<'_>,
        output: &mut impl FrameSink,
    ) -> GbFrameRun<Infallible>;

    /// Advance to an exact target while emitting canonical GB pixels and PCM to `output`.
    fn gb_run_until_video(
        &mut self,
        exec: &mut Play,
        target: Time,
        output: &mut impl FrameSink,
    ) -> RunOutcome<Infallible>;

    /// Observe a bounded frame run with debugger stops and optional rewindable video output.
    fn gb_run_frame_stoppable<O, R, S>(
        &mut self,
        exec: &mut Inspect<O>,
        horizon: Time,
        workspace: &mut GbFrameWorkspace<'_>,
        frame_step: Option<RuleMatch<R>>,
        output: Option<&mut S>,
    ) -> GbFrameRun<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        S: GbRetain;

    /// Resolved firmware identity used by the session integrity gate.
    #[must_use]
    fn gb_firmware(&self) -> (BootRole, BootClass, [u8; 20]);

    /// The deterministic RAM seed bound into the machine configuration.
    #[must_use]
    fn gb_seed(&self) -> u64;

    /// Install host-side Game Genie patches. The immutable cartridge and
    /// its identity are kept intact.
    fn gb_set_rom_cheats(&mut self, patches: top_cheats::Patches);

    /// Apply a `GameShark` RAM write at a logical frame opening. The selector
    /// chooses a physical bank without changing the guest's bank registers.
    fn gb_cheat_write(&mut self, address: u32, value: u8);

    /// Synthetic SGB-profile reference on the standalone clock and A/V path.
    /// The provided boot stub must be project-authored test code.
    ///
    /// # Errors
    /// Rejects an invalid test stub or cartridge.
    fn gb_sgb_test_reference(
        clock: SgbClock,
        seed: u64,
        stub: Box<[u8]>,
        rom: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, GbPowerOnError>;
}

/// Debugger access to a standalone Game Boy console: address resolution,
/// admitted mutations and observed frame runs.
pub trait GbDebugExt: Sized {
    /// Side-effect-free resolution of `addr` to its active region and bank.
    #[must_use]
    fn gb_banked_address(&self, addr: u16) -> GbBankedAddress;

    /// Side-effect-free PPU beam snapshot at the current cut.
    #[must_use]
    fn gb_beam(&self) -> GbBeam;

    /// Monotonic debug epoch bumped on admitted mutations and state loads.
    #[must_use]
    fn gb_debug_epoch(&self) -> u64;

    /// Whether the SM83 `EI` delay latch is armed.
    #[must_use]
    fn gb_ei_armed(&self) -> bool;

    /// Side-effect-free peek of a specific region/bank/address, even if that
    /// bank is not currently mapped onto the bus.
    #[must_use]
    fn gb_peek_banked(&self, region: GbMemoryRegion, bank: u16, addr: u16) -> Option<u8>;

    /// Physical length of the writable WRAM backing block (`8 KiB` DMG, `32 KiB` CGB).
    #[must_use]
    fn gb_wram_len(&self) -> usize;

    /// Physical length of the VRAM backing block (`8 KiB` DMG, `16 KiB` CGB).
    #[must_use]
    fn gb_vram_len(&self) -> usize;

    /// True when the SM83 stands at an instruction boundary or before an
    /// un-strobed base opcode fetch (`Stage::Fetch`, never `CbFetch`).
    #[must_use]
    fn gb_at_instruction_start(&self) -> bool;

    /// Write one byte to writable physical storage for gated debugger edits and freezes.
    /// Returns the previous byte value.
    ///
    /// # Errors
    /// Rejects provisional cuts, read-only regions, absent SRAM, and out-of-range offsets.
    fn gb_debug_write_physical(
        &mut self,
        region: GbMemoryRegion,
        offset: usize,
        value: u8,
        bump_epoch: bool,
    ) -> Result<u8, GbMutationError>;

    /// Atomically replace SM83 architectural registers (and optionally `IME`)
    /// at an instruction start cut.
    ///
    /// # Errors
    /// Rejects provisional cuts or mid-instruction cuts where an opcode fetch
    /// has already taken effect or is mid-execution.
    fn gb_debug_poke_registers(
        &mut self,
        regs: Sm83Registers,
        ime: Option<bool>,
    ) -> Result<(), GbMutationError>;

    /// Run one bounded logical frame with the non-generic [`GbSharedObserver`].
    ///
    /// When [`GbSharedObserver::is_active`] is `false`, delegates directly to
    /// the zero-cost `Play` path. When active, executes ADR-0013 exclusive-cut
    /// discovery, recovery rollback, retain replay, and equal-cut tie probing
    /// without altering emulation state or canonical digests.
    fn gb_run_frame_debug<S: GbRetain>(
        &mut self,
        observer: &mut GbSharedObserver,
        horizon: Time,
        workspace: &mut GbFrameWorkspace<'_>,
        output: Option<&mut S>,
    ) -> GbDebugRun;
}

/// File and Positional state of a standalone Game Boy console.
pub trait GbStateExt: Sized {
    /// Allocate reusable File staging tools for this Game Boy console.
    ///
    /// # Errors
    /// Refuses unrepresentable state buffer sizes.
    fn gb_file_tools(&self) -> Result<GbFileTools, Error>;

    /// Encode a portable File snapshot at the current canonical cut.
    ///
    /// # Errors
    /// Refuses provisional cuts, unregistered schemas or short buffers.
    fn gb_save_file(&self, out: &mut [u8], tools: &mut GbFileTools) -> Result<usize, Error>;

    /// Validate and atomically install a portable File snapshot.
    ///
    /// # Errors
    /// Refuses incompatible or malformed images without altering live state.
    fn gb_load_file(&mut self, bytes: &[u8], tools: &mut GbFileTools) -> Result<LoadReport, Error>;

    /// Exact byte length of a Positional snapshot for this console.
    #[must_use]
    fn gb_positional_len(&self) -> usize;

    /// Encode a Positional snapshot at the current canonical cut.
    ///
    /// # Errors
    /// Refuses a provisional cut or short buffer.
    fn gb_encode(&self, out: &mut [u8], scratch: &mut Scratch<Machine>) -> Result<(), StateError>;

    /// Validate and atomically install a Positional snapshot.
    ///
    /// # Errors
    /// Refuses incompatible or malformed images without altering live state.
    fn gb_decode(&mut self, bytes: &[u8], scratch: &mut Scratch<Machine>)
    -> Result<(), StateError>;
}

/// Two coupled Game Boy consoles, or one with an accessory.
pub trait GbPairExt: Sized {
    /// Whether a rejected state leaves the machine unchanged.
    const PRESERVES_STATE_ON_LOAD_FAILURE: bool;

    /// Couple two already resolved cold-boot GB machines on a common cut.
    ///
    /// # Errors
    /// Rejects advanced or provisional seats and incompatible state layouts.
    fn gb_pair_from_seats(
        seats: [System<Gb>; 2],
        options: GbPairOptions,
        instance: NonZeroU64,
    ) -> Result<Self, StateError>;

    #[must_use]
    fn gb_pair_identity(&self) -> GbPairIdentity;

    /// The boot ROM of one console. `None` when it started without one.
    #[must_use]
    fn gb_pair_boot_image(&self, seat: GbSeat) -> Option<&[u8]>;

    #[must_use]
    fn gb_pair_topology(&self) -> SerialTopology;

    /// Set cable presence at the current cut. Accessory and optical wiring are fixed.
    ///
    /// # Errors
    /// Rejects a provisional cut or a pair with a different configured accessory.
    fn gb_pair_set_cable(&mut self, connected: bool) -> Result<(), StateError>;

    /// The Mobile Adapter GB, while the pair has one.
    #[must_use]
    fn gb_pair_mobile(&self) -> Option<&MobileAdapter>;

    /// Put the kept configuration memory into the adapter before the first run.
    ///
    /// # Errors
    /// Rejects a pair without an adapter and a pair that has already run.
    fn gb_pair_load_mobile_memory(&mut self, memory: [u8; MEMORY_BYTES]) -> Result<(), StateError>;

    /// Give the adapter an event of its outside service at the current cut.
    ///
    /// # Errors
    /// Rejects a provisional cut, a pair without an adapter, and an event that
    /// the adapter does not wait for. A rejected event changes nothing.
    fn gb_pair_deliver_mobile(&mut self, event: &ServiceEvent) -> Result<(), StateError>;

    #[must_use]
    fn gb_pair_ir(&self, seat: GbSeat) -> IrCapabilities;

    #[must_use]
    fn gb_pair_lcd(&self, seat: GbSeat) -> GbPairLcd<'_>;

    #[must_use]
    fn gb_pair_pcm_positions(&self) -> [u64; 2];

    #[must_use]
    fn gb_pair_peek(&self, seat: GbSeat, addr: u16) -> u8;

    #[must_use]
    fn gb_pair_cart(&self, seat: GbSeat) -> &GbCart;

    /// Change the clock of one console's cartridge at the present cut (ADR-0069 A5).
    ///
    /// # Errors
    /// Refuses a machine inside an unfinished run, one without a clock, and a
    /// date for a clock that has none.
    fn gb_pair_change_clock(&mut self, seat: GbSeat, act: ClockAct) -> Result<(), SubmitError>;

    fn gb_pair_confirm_saved(&mut self, seat: GbSeat, generation: u64) -> bool;

    #[must_use]
    fn gb_pair_rumble(&self, seat: GbSeat) -> Option<Level>;

    /// Queue a seat's input in timestamp and acceptance order.
    ///
    /// # Errors
    /// Rejects a foreign domain, provisional cut, past tick or full queue.
    fn gb_pair_submit(&mut self, seat: GbSeat, at: Time, input: GbInput)
    -> Result<(), SubmitError>;

    /// Queue one reset for both seats with all-or-nothing admission.
    ///
    /// # Errors
    /// Rejects invalid timestamps and full queues.
    fn gb_pair_reset(&mut self, at: Time) -> Result<(), SubmitError>;

    #[must_use]
    fn gb_pair_next_cut(&self) -> Time;

    /// Run to an exclusive target, capped by the current pair delivery slice.
    fn gb_pair_run(
        &mut self,
        exec: &mut Play,
        horizon: Time,
        out: &mut impl GbPairOutput,
    ) -> RunOutcome<Infallible>;

    #[must_use]
    fn gb_pair_state_len(&self) -> usize;

    /// Encode the ordered pair in the positional state envelope.
    ///
    /// # Errors
    /// Rejects a provisional cut or an undersized output buffer.
    fn gb_pair_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<GbPairMachine>,
    ) -> Result<(), StateError>;

    /// Validate both seat state trees and peripheral state before changing either.
    ///
    /// # Errors
    /// Rejects incompatible identity, schema, malformed data or inconsistent cuts.
    fn gb_pair_decode(
        &mut self,
        bytes: &[u8],
        scratch: &mut Scratch<GbPairMachine>,
    ) -> Result<(), StateError>;
}

/// Up to four Game Boy consoles on a DMG-07 adapter.
pub trait GbQuadExt: Sized {
    /// Whether a rejected state leaves the machine unchanged.
    const PRESERVES_STATE_ON_LOAD_FAILURE: bool;

    /// Couple the occupied cold-boot seats. A console is required in Seat A.
    ///
    /// # Errors
    /// Rejects advanced seats, invalid options and incompatible layouts.
    fn gb_quad_from_seats(
        seats: [Option<System<Gb>>; 4],
        options: Dmg07Options,
        instance: NonZeroU64,
    ) -> Result<Self, StateError>;

    #[must_use]
    fn gb_quad_identity(&self) -> GbQuadIdentity;

    /// The boot ROM of one console. `None` for an empty seat or a console that
    /// started without one.
    #[must_use]
    fn gb_quad_boot_image(&self, seat: GbQuadSeat) -> Option<&[u8]>;

    #[must_use]
    fn gb_quad_hub(&self) -> &Dmg07Hub;

    #[must_use]
    fn gb_quad_lcd(&self, seat: GbQuadSeat) -> Option<GbPairLcd<'_>>;

    #[must_use]
    fn gb_quad_pcm_positions(&self) -> [Option<u64>; 4];

    #[must_use]
    fn gb_quad_cart(&self, seat: GbQuadSeat) -> Option<&GbCart>;

    /// Change the clock of one console's cartridge at the present cut (ADR-0069 A5).
    ///
    /// # Errors
    /// Refuses a machine inside an unfinished run, one without a clock, and a
    /// date for a clock that has none.
    fn gb_quad_change_clock(&mut self, seat: GbQuadSeat, act: ClockAct) -> Result<(), SubmitError>;

    fn gb_quad_confirm_saved(&mut self, seat: GbQuadSeat, generation: u64) -> bool;

    #[must_use]
    fn gb_quad_rumble(&self, seat: GbQuadSeat) -> Option<Level>;

    #[must_use]
    fn gb_quad_peek(&self, seat: GbQuadSeat, addr: u16) -> Option<u8>;

    /// Queue a cable change at the current cut, ahead of any wire delivery.
    ///
    /// # Errors
    /// Rejects an empty seat or a provisional cut.
    fn gb_quad_set_cable(&mut self, seat: GbQuadSeat, attached: bool) -> Result<(), StateError>;

    /// Queue a controller event in timestamp and acceptance order.
    ///
    /// # Errors
    /// Rejects a past/foreign cut or a full queue.
    fn gb_quad_submit(
        &mut self,
        seat: GbQuadSeat,
        at: Time,
        input: GbInput,
    ) -> Result<(), SubmitError>;

    /// Soft-reset all occupied consoles and the adapter at the current cut.
    ///
    /// # Errors
    /// Rejects a provisional cut or a full seat event queue.
    fn gb_quad_reset(&mut self) -> Result<(), SubmitError>;

    #[must_use]
    fn gb_quad_next_cut(&self) -> Time;

    /// Run to an exclusive target within the current delivery slice.
    fn gb_quad_run(
        &mut self,
        exec: &mut Play,
        horizon: Time,
        out: &mut impl GbQuadOutput,
    ) -> RunOutcome<Infallible>;

    #[must_use]
    fn gb_quad_state_len(&self) -> usize;

    /// Encode a complete GB4P v1 image.
    ///
    /// # Errors
    /// Rejects a provisional cut or an incorrectly sized output.
    fn gb_quad_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<GbQuadMachine>,
    ) -> Result<(), StateError>;

    /// Validate the complete GB4P image before changing any seat or the hub.
    ///
    /// # Errors
    /// Rejects corrupted state, mismatched identities and inconsistent cuts.
    fn gb_quad_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<GbQuadMachine>,
    ) -> Result<(), StateError>;

    /// Length of the bare Positional image, which has no header or checksum.
    #[must_use]
    fn gb_quad_positional_len(&self) -> usize;

    /// Restore a bare Positional image, as a rewind history keeps it.
    ///
    /// # Errors
    /// Rejects malformed or incompatible data and leaves the machine as it is.
    fn gb_quad_restore(
        &mut self,
        image: &[u8],
        scratch: &mut Scratch<GbQuadMachine>,
    ) -> Result<(), StateError>;
}
