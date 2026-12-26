// SPDX-License-Identifier: MPL-2.0
//! Extension traits with the Atari Lynx methods of `System<Lynx>`.
//!
//! The kernel owns `System`, so the family adds its surface through traits
//! and reads or edits the machine through its owner key. The implementations
//! are next to the code they use: `board`, `system` and `state`.

use alloc::{boxed::Box, vec::Vec};
use core::{convert::Infallible, num::NonZeroU64};

use top_6502::Registers;
use top_bus::{
    HackId, Observer,
    av::{AudioSink, Field, FieldInfo, FieldWriter, FrameSink},
};
use top_cart::lynx::{Resolved, SaveWarning};
use top_mikey::{AudioDebugView, Lcd, MikeyDebugView, UartDebugView};
use top_state::{
    Scratch, Slot, StateError,
    file::{Error, LoadReport},
};
use top_suzy::SuzyDebugView;
use top_time::Time;

use super::{
    LynxBoot, LynxCartDebugView, LynxClaim, LynxConfig, LynxCpuDebugView, LynxDurableSnapshot,
    LynxError, LynxField, LynxFileTools, LynxInput, LynxMapDebugView, LynxMappedTarget,
    LynxMemoryChange, LynxMemorySpace, LynxMemoryWrite, LynxMixerDebugView, LynxMutationError,
    LynxRegisterChange, LynxRetain, LynxSaveError, Machine, mutation::DebugRegister,
};
use crate::{Inspect, Rewind, RuleMatch, RunOutcome, SubmitError};

/// Power-on, host input, cartridge saves and patches, and passive views of an Atari Lynx.
pub trait LynxExt: Sized {
    /// Resolve a byte buffer and power on a standalone model with a boot ROM.
    ///
    /// # Errors
    /// Refuses unresolved images, disabled BLL hack, unsupported hardware, and invalid state layouts.
    fn lynx_power_on(
        config: LynxConfig,
        boot: LynxBoot,
        image: &[u8],
        instance: NonZeroU64,
    ) -> Result<Self, LynxError>;

    /// Resolve a BLL `.o` (`BS93`) image and power on via `HACK-0029` without
    /// requiring a stock 512-byte boot ROM.
    ///
    /// # Errors
    /// Refuses non-BLL images (without boot ROM), invalid BLL bounds/headers,
    /// or strict mode (`config.bll_direct_load == false`).
    fn lynx_power_on_bll(
        config: LynxConfig,
        image: &[u8],
        instance: NonZeroU64,
    ) -> Result<Self, LynxError>;

    /// Resolve a byte buffer and power on with an optional boot ROM (required
    /// for stock `.lnx`/`LNX2`/`.lyx` cartridges; omitted for BLL `.o` direct load).
    ///
    /// # Errors
    /// Refuses missing boot ROM on stock carts, disabled BLL hack, malformed images,
    /// unsupported hardware, and invalid state layouts.
    fn lynx_power_on_optional_boot(
        config: LynxConfig,
        boot: Option<LynxBoot>,
        image: &[u8],
        instance: NonZeroU64,
    ) -> Result<Self, LynxError>;

    /// Resolve and power on while enforcing an ADR-0005 integrity claim gate
    /// (`Hardcore`, `Ranked`, `Verify`).
    ///
    /// # Errors
    /// Refuses BLL direct load (`HACK-0029`) unconditionally under all claims,
    /// plus all errors of [`Self::lynx_power_on_optional_boot`].
    fn lynx_power_on_for_claim(
        config: LynxConfig,
        boot: Option<LynxBoot>,
        image: &[u8],
        claim: LynxClaim,
        instance: NonZeroU64,
    ) -> Result<Self, LynxError>;

    /// Power on using cartridge metadata already resolved by the caller.
    /// The caller selects the console model in `config`.
    ///
    /// # Errors
    /// Refuses disabled BLL hack, unsupported hardware, and invalid state layouts.
    fn lynx_power_on_resolved(
        config: LynxConfig,
        boot: LynxBoot,
        image: &Resolved<'_>,
        instance: NonZeroU64,
    ) -> Result<Self, LynxError>;

    /// Power on using already-resolved cartridge metadata and an optional boot ROM.
    ///
    /// Stock `.lnx`/`LNX2`/`.lyx` cartridges require `Some(boot)`. BLL `.o`
    /// executables require `config.bll_direct_load == true` (`HACK-0029`) and do
    /// not require `lynx-boot` firmware bytes.
    ///
    /// # Errors
    /// Refuses missing boot ROM on stock carts, disabled BLL hack, and invalid state layouts.
    fn lynx_power_on_resolved_optional_boot(
        config: LynxConfig,
        boot: Option<LynxBoot>,
        image: &Resolved<'_>,
        instance: NonZeroU64,
    ) -> Result<Self, LynxError>;

    /// Validate a BLL `.o` image strictly before any DRAM or register mutation,
    /// then load it into this machine if valid and `HACK-0029` is enabled.
    ///
    /// On any validation or hack-policy error, live DRAM, CPU registers, Mikey
    /// registers, and `MAPCTL` remain byte-for-byte untouched.
    ///
    /// # Errors
    /// Refuses disabled `HACK-0029`, malformed/out-of-range BLL headers or a
    /// provisional machine before mutation.
    fn lynx_try_load_bll(&mut self, image: &[u8]) -> Result<(), LynxError>;

    /// Returns `Some(HackId::LynxBllDirectLoad)` when `HACK-0029` fired to boot
    /// this machine via BLL `.o` direct load.
    #[must_use]
    fn lynx_active_hack(&self) -> Option<HackId>;

    /// True when this machine booted via BLL `.o` direct load (`HACK-0029`).
    #[must_use]
    fn lynx_bll_active(&self) -> bool;

    /// True when this machine booted via the optional clean-room HLE boot
    /// alternative (`lynx.hle_boot`, ADR-0005 §8.2, ADR-0027 §9.1).
    #[must_use]
    fn lynx_hle_active(&self) -> bool;

    /// Check whether this machine's boot mode is admitted under `claim`.
    ///
    /// # Errors
    /// Refuses BLL `.o` direct load and optional HLE boot unconditionally under
    /// `Hardcore`, `Ranked`, and `Verify`.
    fn lynx_check_claim(&self, claim: LynxClaim) -> Result<(), LynxError>;

    /// True when EEPROM or persistent RAM has unconfirmed durable changes.
    #[must_use]
    fn lynx_battery_dirty(&self) -> bool;

    /// Monotonic generation token of the current dirty durable save state.
    #[must_use]
    fn lynx_dirty_generation(&self) -> Option<u64>;

    /// Export a detached snapshot of dirty EEPROM and/or persistent RAM bytes
    /// for confirmed host persistence.
    #[must_use]
    fn lynx_durable_snapshot(&self) -> Option<LynxDurableSnapshot>;

    /// Confirm that the host writer durably flushed `generation`.
    fn lynx_confirm_saved(&mut self, generation: u64) -> bool;

    /// Import a raw `.e2p` EEPROM save image (`None` initializes blank `$FF`).
    ///
    /// # Errors
    /// Rejects absent EEPROM or oversized `.e2p` files without mutating live data.
    fn lynx_import_eeprom(
        &mut self,
        data: Option<&[u8]>,
    ) -> Result<Option<SaveWarning>, LynxSaveError>;

    /// Import a raw Bank-1 NVRAM / `LNX2` persistent RAM image (`None` initializes
    /// to `$00` for Bank-1 NVRAM or `$FF` for `LNX2` persistent RAM).
    ///
    /// # Errors
    /// Rejects absent persistent RAM or oversized save files without mutating live data.
    fn lynx_import_nvram(
        &mut self,
        data: Option<&[u8]>,
    ) -> Result<Option<SaveWarning>, LynxSaveError>;

    /// Read-only view of the mounted serial EEPROM array, if fitted.
    #[must_use]
    fn lynx_eeprom_bytes(&self) -> Option<&[u8]>;

    #[must_use]
    fn lynx_config(&self) -> LynxConfig;

    #[must_use]
    fn lynx_registers(&self) -> Registers;

    #[must_use]
    fn lynx_peek(&self, address: u16) -> u8;

    #[must_use]
    fn lynx_ram(&self) -> &[u8];

    /// Change physical DRAM without touching devices overlaid by MAPCTL.
    /// A provisional machine keeps its bytes.
    ///
    /// # Panics
    /// Panics if the machine was constructed without its 64 KiB DRAM.
    fn lynx_write_dram(&mut self, address: u16, value: u8);

    /// Install physical ROM byte replacements atomically. An empty set
    /// restores the original cartridge bytes. A provisional machine refuses it.
    fn lynx_patch_rom(&mut self, writes: &[(u8, u8, u16, u8)]) -> bool;

    /// Current physical cartridge NVRAM, in save-file bank order.
    #[must_use]
    fn lynx_nvram_bytes(&self) -> Box<[u8]>;

    /// True if the boot image passed the stock firmware preflight.
    #[must_use]
    fn lynx_stock_boot(&self) -> bool;

    /// Guest left-handed input inversion at this cut.
    #[must_use]
    fn lynx_left_hand(&self) -> bool;

    /// Apply a power cycle at the exclusive cut without advancing the clock.
    /// A provisional machine is left as it is.
    fn lynx_reset(&mut self);

    /// # Errors
    /// Rejects foreign or past ticks, a full input queue and a provisional machine.
    fn submit_lynx(&mut self, at: Time, input: LynxInput) -> Result<(), SubmitError>;
}

/// Field prediction, `Play` runs and stoppable debugger runs of an Atari Lynx.
pub trait LynxRunExt: Sized {
    /// Run with ADR-0013 exclusive cuts. The caller can waive the pending
    /// rules reported by this run once through `inspect.resume.replace`.
    fn run_lynx_stoppable<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind;

    /// Run with ADR-0013 exclusive cuts while capturing rewindable canonical
    /// `SourceId::LynxLcd` video spans.
    fn run_lynx_stoppable_with_video<O, R, V>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        video: &mut V,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        V: LynxRetain;

    /// Publish the PCM interval retained by the stoppable run.
    fn run_lynx_stoppable_with_audio<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        sink: &mut impl AudioSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind;

    /// Publish both canonical video spans and the retained PCM interval for
    /// a stoppable debugger run.
    fn run_lynx_stoppable_with_av<O, R, V>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        video: &mut V,
        sink: &mut impl AudioSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        V: LynxRetain;

    /// Publish canonical video and audio, with optional Mikey timer and palette
    /// observations sent through the same observer as the debugger rules.
    #[allow(clippy::too_many_arguments)] // The AV sinks and Mikey subscription are independent.
    fn run_lynx_stoppable_with_mikey<O, R, V>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        video: &mut V,
        sink: &mut impl AudioSink,
        observe_mikey: bool,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        V: LynxRetain;

    /// Publish canonical video and audio, with optional Mikey panel and event-viewer
    /// observations routed through the single shared observer (`#421`, `#424`).
    #[allow(clippy::too_many_arguments)] // The AV sinks and observation toggles are independent.
    fn run_lynx_stoppable_observed<O, R, V>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        video: &mut V,
        sink: &mut impl AudioSink,
        observe_mikey: bool,
        observe_events: bool,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        V: LynxRetain;

    #[must_use]
    fn next_frame_cut(&self) -> Time;

    /// Index of the next 48 kHz sample on the machine's grid.
    #[must_use]
    fn lynx_pcm_index(&self) -> u64;

    /// Period of the steady, reloading Timer 0 -> Timer 2 field chain.
    #[must_use]
    fn lynx_steady_field_ticks(&self) -> Option<u64>;

    /// Predict once, assuming no additional guest register writes.
    #[must_use]
    fn lynx_field(&self) -> LynxField;

    /// Complete a field after running to its retained target.
    #[must_use]
    fn lynx_field_info(&self, field: LynxField) -> Option<FieldInfo>;

    /// Advance the remaining portion of a selected field and publish its
    /// retained 48 kHz PCM suffix.
    fn run_lynx_field(
        &mut self,
        field: LynxField,
        recovery: &mut Slot<Machine>,
        sink: &mut impl AudioSink,
    ) -> RunOutcome<Infallible>;

    fn run_lynx_with_audio(
        &mut self,
        target: Time,
        recovery: &mut Slot<Machine>,
        sink: &mut impl AudioSink,
    ) -> RunOutcome<Infallible>;

    /// Side-effect-free inspection of Mikey's LCD DMA, palette, and scanout state.
    #[must_use]
    fn lynx_lcd(&self) -> &Lcd;

    /// Finalize a captured `FieldWriter` at `field.target` into a canonical
    /// `SourceId::LynxLcd` `Field` for `VID2` digests and presentation.
    #[must_use]
    fn finish_lynx_field<'a>(&self, field: LynxField, writer: FieldWriter<'a>)
    -> Option<Field<'a>>;

    /// Advance in `Play` mode to `target`, emitting canonical timed colour
    /// spans on `SourceId::LynxLcd`.
    fn run_lynx_until_video(
        &mut self,
        target: Time,
        recovery: &mut Slot<Machine>,
        video: &mut impl FrameSink,
    ) -> RunOutcome<Infallible>;

    /// Advance in `Play` mode to `target`, publishing canonical video spans
    /// and retained PCM samples.
    fn run_lynx_with_av(
        &mut self,
        target: Time,
        recovery: &mut Slot<Machine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<Infallible>;

    /// Advance the remaining portion of a selected `LynxField`, publishing
    /// canonical `SourceId::LynxLcd` video spans and retained PCM samples.
    fn run_lynx_field_av(
        &mut self,
        field: LynxField,
        recovery: &mut Slot<Machine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<Infallible>;
}

/// Replay identity and Positional and File state of an Atari Lynx.
pub trait LynxStateExt: Sized {
    #[must_use]
    fn lynx_positional_len(&self) -> usize;

    /// Compatibility fingerprint including model, boot and physical media.
    #[must_use]
    fn lynx_replay_fingerprint(&self) -> [u8; 16];

    /// # Errors
    /// Refuses a provisional cut or short output buffer.
    fn lynx_encode(&self, out: &mut [u8], scratch: &mut Scratch<Machine>)
    -> Result<(), StateError>;

    /// # Errors
    /// Refuses invalid input before applying any bytes to live state.
    fn lynx_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError>;

    /// # Errors
    /// Refuses unrepresentable state buffer sizes.
    fn lynx_file_tools(&self) -> Result<LynxFileTools, Error>;

    /// # Errors
    /// Refuses a provisional cut, unregistered schema, or short buffer.
    fn lynx_save_file(&self, out: &mut [u8], tools: &mut LynxFileTools) -> Result<usize, Error>;

    /// # Errors
    /// Refuses mismatched identity or invalid continuations before committing
    /// state, including a partially executed Suzy sprite.
    fn lynx_load_file(
        &mut self,
        input: &[u8],
        tools: &mut LynxFileTools,
    ) -> Result<LoadReport, Error>;
}

/// Side-effect-free debugger inspection of an Atari Lynx, and edits of its memory and registers.
pub trait LynxDebugExt: Sized {
    /// Physical DRAM range populated by the direct loader at power-on.
    #[must_use]
    fn lynx_bll_dram_range(&self) -> core::ops::Range<usize>;

    /// Side-effect-free 65SC02 CPU registers, hold/sleep status, and IRQ line snapshot.
    #[must_use]
    fn lynx_cpu_debug(&self) -> LynxCpuDebugView;

    /// Grant tick of the currently in-flight 65SC02 bus cycle, if any, without side effects.
    #[must_use]
    fn lynx_in_flight_grant(&self) -> Option<u64>;

    /// Side-effect-free view of the full 64 KiB physical DRAM (`$0000..=$FFFF`),
    /// bypassing `MAPCTL` overlays.
    #[must_use]
    fn lynx_dram(&self) -> &[u8];

    /// Read one physical DRAM byte (`$0000..=$FFFF`) without side effects.
    #[must_use]
    fn lynx_peek_dram(&self, address: u16) -> u8;

    /// Copy physical DRAM bytes starting at `start` (wrapping at 16 bits) without side effects.
    fn lynx_peek_dram_slice(&self, start: u16, out: &mut [u8]);

    /// Resolve which hardware target `MAPCTL` currently maps at `address`.
    #[must_use]
    fn lynx_decode_address(&self, address: u16) -> LynxMappedTarget;

    /// Side-effect-free `MAPCTL` and bus-arbitration snapshot.
    #[must_use]
    fn lynx_map_debug(&self) -> LynxMapDebugView;

    /// Side-effect-free Mikey register peek (`$FD00 + reg`) regardless of `MAPCTL`.
    /// Never pops `SERDAT`, never decrements the EEPROM busy counter, and never
    /// advances timer or prescaler phase.
    #[must_use]
    fn lynx_peek_mikey(&self, reg: u8) -> u8;

    /// Side-effect-free Suzy register peek (`$FC00 + reg`) regardless of `MAPCTL`.
    /// Never latches `UNSAFE` and never advances the `74HC4040` cartridge ripple counter.
    #[must_use]
    fn lynx_peek_suzy(&self, reg: u8) -> u8;

    /// Side-effect-free read of the 512-byte boot ROM image, when mounted.
    #[must_use]
    fn lynx_peek_boot_rom(&self) -> Option<&[u8; 512]>;

    /// Side-effect-free Mikey timers, prescaler, IRQs, GPIO, LCD, and UART snapshot.
    #[must_use]
    fn lynx_mikey_debug(&self) -> MikeyDebugView;

    /// Side-effect-free Mikey LFSR audio channels and Lynx II stereo mixer snapshot.
    #[must_use]
    fn lynx_audio_debug(&self) -> AudioDebugView;

    /// Side-effect-free `ComLynx` UART snapshot (never pops `SERDAT`).
    #[must_use]
    fn lynx_uart_debug(&self) -> UartDebugView;

    /// Side-effect-free exact rational 48 kHz mixer state snapshot.
    #[must_use]
    fn lynx_mixer_debug(&self) -> LynxMixerDebugView;

    /// Side-effect-free Suzy registers, math unit, sprite engine, and pen table snapshot.
    /// Never latches `UNSAFE`.
    #[must_use]
    fn lynx_suzy_debug(&self) -> SuzyDebugView;

    /// Side-effect-free cartridge bus (`74HC164`/`74HC4040`) and EEPROM snapshot.
    #[must_use]
    fn lynx_cart_debug(&self) -> LynxCartDebugView;

    /// Side-effect-free read-only slice of the cartridge ROM payload bytes.
    #[must_use]
    fn lynx_cart_rom_bytes(&self) -> &[u8];

    /// BLL load address and immutable program bytes, before guest DRAM writes.
    #[must_use]
    fn lynx_bll_program(&self) -> Option<(u16, &[u8])>;

    /// Byte offsets into [`Self::lynx_cart_rom_bytes`] for each cartridge bank
    /// (`Bank0`, `Bank0A`, `Bank1`, `Bank1A`).
    #[must_use]
    fn lynx_cart_rom_offsets(&self) -> [usize; 4];

    /// Side-effect-free read of cartridge ROM or bank RAM by bank (`0..4`),
    /// page (`0..bank.blocks`), and byte offset within that page.
    ///
    /// Never advances the `74HC4040` ripple counter or clocks EEPROM pins.
    /// Returns the number of bytes copied into `out`, or `None` when the bank
    /// is unused or coordinates are out of range.
    #[must_use]
    fn lynx_peek_cart_page(
        &self,
        bank: u8,
        page: u16,
        offset: u16,
        out: &mut [u8],
    ) -> Option<usize>;

    /// Side-effect-free read-only slice of cartridge bank RAM / persistent NVRAM (`bank` in `0..4`).
    #[must_use]
    fn lynx_cart_bank_ram_bytes(&self, bank: usize) -> Option<&[u8]>;

    /// Side-effect-free peek of cartridge port `0` (`RCART0`) or `1` (`RCART1`).
    /// Never advances the `74HC4040` ripple counter or clocks EEPROM pins.
    #[must_use]
    fn lynx_peek_cart_port(&self, port: u8) -> u8;

    /// Monotonic count of admitted mutations and loads, for stale-history checks.
    #[must_use]
    fn lynx_debug_epoch(&self) -> u64;

    /// Length in bytes of a writable physical space, or `None` when unfitted.
    #[must_use]
    fn lynx_writable_memory_len(&self, space: LynxMemorySpace) -> Option<usize>;

    /// Read a range from a writable physical space without side effects.
    ///
    /// # Errors
    /// Returns [`LynxMutationError::Unavailable`] when NVRAM/EEPROM is unfitted, or
    /// [`LynxMutationError::InvalidTarget`] when the range exceeds the space length.
    fn lynx_debug_read_memory(
        &self,
        space: LynxMemorySpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<u8>, LynxMutationError>;

    /// Atomically validate and apply physical memory writes through the `MemBlock`
    /// write barrier. No-op writes are omitted; a batch that changes at least one
    /// byte increments `debug_epoch` once.
    ///
    /// # Errors
    /// Returns [`LynxMutationError::Provisional`] at a provisional cut,
    /// [`LynxMutationError::Unavailable`] for absent NVRAM/EEPROM, or
    /// [`LynxMutationError::InvalidTarget`] for out-of-range or overlapping ranges.
    /// Nothing changes on error.
    fn lynx_debug_write_memory(
        &mut self,
        writes: &[LynxMemoryWrite],
    ) -> Result<Vec<LynxMemoryChange>, LynxMutationError>;

    /// Projected value of one 65SC02 architectural register.
    #[must_use]
    fn lynx_debug_register(&self, register: DebugRegister) -> u16;

    /// True when 65SC02 registers may be poked cleanly at this cut: canonical cut,
    /// CPU awake (not halted by `CPUSLEEP`), standing between instructions, and
    /// no opcode fetch strobe already latched.
    #[must_use]
    fn lynx_debug_quiescent(&self) -> bool;

    /// Atomically validate and apply 65SC02 register pokes. A register named twice
    /// in one batch takes its last value. No-op batches do not bump `debug_epoch`.
    ///
    /// # Errors
    /// Returns [`LynxMutationError::Provisional`] at a provisional cut,
    /// [`LynxMutationError::Unavailable`] unless [`Self::lynx_debug_quiescent`], or
    /// [`LynxMutationError::InvalidTarget`] for an out-of-range value. Nothing
    /// changes on error.
    fn lynx_debug_poke_registers(
        &mut self,
        pokes: &[(DebugRegister, u32)],
    ) -> Result<Vec<LynxRegisterChange>, LynxMutationError>;
}
