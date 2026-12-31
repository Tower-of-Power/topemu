// SPDX-License-Identifier: MPL-2.0
//! Extension traits that carry the Sega 8-bit methods of
//! [`System`](crate::System). The kernel owns that type, so the family adds its
//! surface through traits and reads or edits the machine through its owner key.

use alloc::{boxed::Box, vec::Vec};
use core::num::NonZeroU64;

use top_bus::{
    HackId, Observer,
    av::{AudioSink, FrameSink},
};
use top_cart::sms::{self as cart, BatterySave};
use top_sms::{
    bios::SmsBios,
    board::SmsBoard,
    io::{Device as SmsDevice, ShutterEye, SmsInput, SmsPort},
    link::GgLinkOptions,
    output::SmsOutput,
};
use top_state::{
    PageImportError, Scratch, Slot, StateError,
    file::{Error, LoadReport, SessionChunk},
};
use top_vdp::{
    VideoHacks,
    sms::{self as video, VideoAperture},
};
use top_z80::Z80State;

use super::{
    GgPairBoard, GgPairFileTools, GgPairMachine, GgPairSessionIdentity, GgSeat, SmsDebugMemory,
    SmsFileTools, SmsMachine, SmsSessionIdentity,
};
use crate::{Exec, Inspect, Rewind, RuleMatch, RunOutcome, SubmitError, Time};

/// Boot, inspection, host input and ordinary runs of a Sega 8-bit machine.
pub trait SmsExt: Sized {
    /// Direct boot a raw cartridge using the demo's default board.
    ///
    /// # Errors
    /// Returns an error if the cartridge or machine layout cannot be built.
    fn sms_direct_boot(
        board: SmsBoard,
        payload: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, StateError>;

    /// Direct boot an extracted cartridge with optional explicit wiring and
    /// matching physical battery SRAM.
    ///
    /// # Errors
    /// Returns an error if the save or machine layout does not match.
    fn sms_boot_cartridge(
        board: SmsBoard,
        payload: Box<[u8]>,
        wiring: Option<cart::Board>,
        save: Option<BatterySave<'_>>,
        instance: NonZeroU64,
    ) -> Result<Self, StateError>;

    /// Boot with the selected board's optional firmware.
    ///
    /// # Errors
    /// Rejects incompatible firmware, battery SRAM or machine layout.
    fn sms_boot_with_firmware(
        board: SmsBoard,
        payload: Box<[u8]>,
        wiring: Option<cart::Board>,
        save: Option<BatterySave<'_>>,
        bios: Option<SmsBios>,
        instance: NonZeroU64,
    ) -> Result<Self, StateError>;

    /// Boot with the selected board, firmware and Enhanced PSG setting.
    ///
    /// # Errors
    /// Rejects incompatible firmware, battery SRAM or machine layout.
    fn sms_boot_configured(
        board: SmsBoard,
        payload: Box<[u8]>,
        wiring: Option<cart::Board>,
        save: Option<BatterySave<'_>>,
        bios: Option<SmsBios>,
        enhanced_psg: bool,
        instance: NonZeroU64,
    ) -> Result<Self, StateError>;

    /// Construct a discrete SG/SC profile with explicitly selected hypotheses.
    /// The ordinary direct-boot entry point selects the registered defaults.
    ///
    /// # Errors
    /// Rejects Sega VDP boards and incompatible cartridge wiring or battery saves.
    fn sg_boot_configured(
        board: SmsBoard,
        payload: Box<[u8]>,
        wiring: Option<cart::Board>,
        save: Option<BatterySave<'_>>,
        hacks: VideoHacks,
        instance: NonZeroU64,
    ) -> Result<Self, StateError>;

    /// Effective cold-boot enhancement identity and ordinary compatibility fields.
    #[must_use]
    fn sms_session_identity(&self) -> SmsSessionIdentity;

    /// SHA-256 of the firmware selected at load, if booting with firmware.
    #[must_use]
    fn sms_bios_hash(&self) -> Option<[u8; 32]>;

    /// Raster origin for the next run. A reset already accepted at the
    /// current cut starts a new field there.
    #[must_use]
    fn sms_field_origin(&self) -> u64;

    #[must_use]
    fn sms_board(&self) -> SmsBoard;

    /// Native Game Gear LCD region in source pixels for presentation.
    #[must_use]
    fn sms_lcd_aperture(&self) -> Option<VideoAperture>;

    #[must_use]
    fn sms_cpu(&self) -> &Z80State;

    #[must_use]
    fn sms_wram(&self) -> &[u8];

    /// Import one physical work RAM page at the current cut.
    ///
    /// # Errors
    /// Refuses a provisional cut or an invalid page or page length.
    fn sms_import_wram(&mut self, page: usize, bytes: &[u8]) -> Result<bool, PageImportError>;

    /// Install the session's enabled cheat patches on the cartridge
    /// ROM read path. Session state only.
    fn set_cheats(&mut self, patches: &top_cheats::Patches) -> top_cheats::Support;

    /// Apply one field of cheat RAM writes at the current cut. Z80
    /// addresses `0xC000..0x10000` reach work RAM (mirrored in its
    /// physical size); writes elsewhere change nothing. Returns true
    /// when a page changed.
    fn apply_cheat_ram(&mut self, patches: &top_cheats::Patches) -> bool;

    /// Import one physical battery RAM page at the current cut.
    ///
    /// # Errors
    /// Refuses a provisional cut, missing SRAM, or an invalid page or page length.
    fn sms_import_sram(&mut self, page: usize, bytes: &[u8]) -> Result<bool, PageImportError>;

    /// Import a physical cartridge RAM page at the current cut.
    ///
    /// # Errors
    /// Refuses a provisional cut, missing RAM, or an invalid page or page length.
    fn sms_import_cart_ram(&mut self, page: usize, bytes: &[u8]) -> Result<bool, PageImportError>;

    /// Attached peripheral after all changes already admitted at this cut.
    #[must_use]
    fn sms_port_device(&self, port: SmsPort) -> SmsDevice;

    /// Current knob position, centered if a paddle has yet to send input.
    #[must_use]
    fn sms_paddle_position(&self, port: SmsPort) -> u8;

    /// Most recent `SegaScope` shutter selection, if the program has written one.
    #[must_use]
    fn sms_shutter_eye(&self) -> Option<ShutterEye>;

    /// Shutter selection at the first pixel of the last started field.
    #[must_use]
    fn sms_picture_eye(&self) -> Option<ShutterEye>;

    #[must_use]
    fn sms_video_aperture(&self) -> Option<VideoAperture>;

    #[must_use]
    fn sms_save_bytes(&self) -> &[u8];

    /// Current physical battery bytes and the key used to reopen them.
    #[must_use]
    fn sms_battery_save(&self) -> Option<BatterySave<'_>>;

    /// Physical cartridge RAM, including volatile BASIC/expansion memory.
    #[must_use]
    fn sms_cart_ram(&self) -> &[u8];

    #[must_use]
    fn sms_fired_hacks(&self) -> VideoHacks;

    #[must_use]
    fn sms_memory_control(&self) -> u8;

    /// Index of the first PCM frame at or after the machine cut.
    #[must_use]
    fn sms_audio_position(&self) -> u64;

    /// Current unmasked mono PSG level, in thousandths of one channel's
    /// full-scale level. GG's built-in speaker uses this mix. This is an
    /// instantaneous reading. The 48 kHz host stream carries the headphone pair.
    #[must_use]
    fn sms_psg_mono_level(&self) -> i32;

    /// Run an exclusive interval and publish its canonical PCM on the
    /// power-on anchored 48 kHz grid. Native GG delivers the headphone pair.
    fn run_with_audio<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<SmsMachine>,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// Capture the native VDP and PCM streams from the retained part of an
    /// exclusive interval. The reusable output workspace never enters state.
    fn run_with_sms_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<SmsMachine>,
        output: &mut SmsOutput,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// Diff a frame-boundary keyboard sample against the admitted SC levels.
    /// The queue stores physical edges in contact ID order, followed by RESET.
    ///
    /// # Errors
    /// Rejects other boards, unwired contacts or insufficient queue space.
    fn sample_sc_keyboard(&mut self, rows: [u16; 7], reset: bool) -> Result<(), SubmitError>;

    /// Current SC-3000 keyboard matrix and RESET levels at the cut, including
    /// any edges already queued at the cut. `None` on non-SC boards.
    #[must_use]
    fn sc_keyboard_state(&self) -> Option<([u16; 7], bool)>;

    /// Update the cartridge pen at the current cut, before the next CPU effect.
    ///
    /// # Errors
    /// Refuses a cartridge without a tablet.
    fn sample_sg_pen(&mut self, pen: cart::tablet::Pen) -> Result<(), SubmitError>;

    /// Number of timestamped host changes that can be admitted immediately.
    #[must_use]
    fn sms_input_slots_remaining(&self) -> usize;

    /// Queue a change in MD reference ticks. Same-tick changes apply in
    /// acceptance order before the CPU samples its inputs.
    ///
    /// # Errors
    /// Rejects a past tick, an unsupported input/time, or a full queue.
    fn submit_input(&mut self, at: Time, input: SmsInput) -> Result<(), SubmitError>;
}

/// Debugger views and stoppable runs of a Sega 8-bit machine.
pub trait SmsDebugExt: Sized {
    #[must_use]
    fn sms_debug_memory(&self, storage: SmsDebugMemory) -> &[u8];

    /// Store debugger bytes in physical memory at the current cut and return
    /// whether the memory changed. A change is one debug epoch. CRAM drops the
    /// bits that it does not store.
    ///
    /// # Errors
    /// Refuses ROM, absent memory, a range outside the memory, the discrete
    /// TI boards and a provisional cut. A refusal changes nothing.
    fn sms_debug_write(
        &mut self,
        storage: SmsDebugMemory,
        at: usize,
        bytes: &[u8],
    ) -> Result<bool, SubmitError>;

    #[must_use]
    fn sms_debug_byte(&self, address: u16) -> u8;

    #[must_use]
    fn sms_debug_registers(&self) -> top_z80::Registers;

    #[must_use]
    fn sms_debug_pc(&self) -> Option<u16>;

    /// # Panics
    /// The Sega debugger is only available on the Sega VDP boards.
    #[must_use]
    fn sms_debug_vdp(&self) -> video::Debug<'_>;

    fn sms_discard_debug_edits(&mut self);

    /// Run to a debugger cut and publish only its retained AV interval.
    #[allow(clippy::too_many_arguments)] // AV and both recovery workspaces are lent for the call.
    fn run_sms_stoppable<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<SmsMachine>,
        ceiling: &mut Slot<SmsMachine>,
        output: &mut SmsOutput,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind;
}

/// File and Positional state of a Sega 8-bit machine.
pub trait SmsStateExt: Sized {
    /// # Errors
    /// Refuses unrepresentable state buffer sizes.
    fn sms_file_tools(&self) -> Result<SmsFileTools, Error>;

    /// # Errors
    /// Refuses provisional cuts, unregistered schemas and short output buffers.
    fn sms_save_file(&self, out: &mut [u8], tools: &mut SmsFileTools) -> Result<usize, Error>;

    /// # Errors
    /// Refuses invalid session metadata or an unencodable core state.
    fn sms_save_file_with_session(
        &self,
        out: &mut [u8],
        tools: &mut SmsFileTools,
        chunks: &[SessionChunk<'_>],
    ) -> Result<usize, Error>;

    #[must_use]
    fn sms_content_hash(&self) -> [u8; 32];

    /// SHA-256 and size of the cartridge payload as loaded.
    #[must_use]
    fn sms_payload_identity(&self) -> cart::PayloadIdentity;

    /// Effective cartridge wiring, chosen or inferred at load.
    #[must_use]
    fn sms_cartridge_board(&self) -> cart::Board;

    /// The firmware selected at load, if booting with firmware.
    #[must_use]
    fn sms_bios(&self) -> Option<&SmsBios>;

    /// # Errors
    /// Refuses an incompatible, invalid or unsupported File before committing.
    fn sms_load_file(
        &mut self,
        input: &[u8],
        tools: &mut SmsFileTools,
    ) -> Result<LoadReport, Error>;

    #[must_use]
    fn sms_positional_len(&self) -> usize;

    /// # Errors
    /// Refuses provisional cuts and short output buffers.
    fn sms_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<SmsMachine>,
    ) -> Result<(), StateError>;

    /// # Errors
    /// Refuses an incompatible or invalid Positional image before committing.
    fn sms_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<SmsMachine>,
    ) -> Result<(), StateError>;
}

/// Boot, inspection, host input and runs of two linked Game Gears.
pub trait GgPairExt: Sized {
    /// Boot both native GG seats with a cable attached at the common origin.
    ///
    /// # Errors
    /// Refuses incompatible firmware, battery SRAM, or machine layout.
    fn gg_pair_boot(
        boards: [GgPairBoard<'_>; 2],
        options: GgLinkOptions,
        instance: NonZeroU64,
    ) -> Result<Self, StateError>;

    #[must_use]
    fn gg_pair_session_identity(&self) -> GgPairSessionIdentity;

    #[must_use]
    fn gg_pair_content_hash(&self) -> [u8; 32];

    /// Inspect connected $01–$05 or pad aliases without consuming RX data.
    #[must_use]
    fn gg_peek_link_port(&self, seat: GgSeat, port: u8) -> Option<u8>;

    /// Native LCD aperture of one board at the current cut.
    #[must_use]
    fn gg_lcd_aperture(&self, seat: GgSeat) -> Option<VideoAperture>;

    /// The first PCM index at or after the cut, in seat order.
    #[must_use]
    fn gg_audio_positions(&self) -> [u64; 2];

    /// Read-only view of one seat's internal work RAM.
    #[must_use]
    fn gg_wram(&self, seat: GgSeat) -> &[u8];

    /// Read-only view of one seat's cartridge RAM (battery-backed or volatile).
    #[must_use]
    fn gg_cart_ram(&self, seat: GgSeat) -> &[u8];

    /// The cartridge's normal battery identity and the live bytes for this seat.
    #[must_use]
    fn gg_battery_save(&self, seat: GgSeat) -> Option<BatterySave<'_>>;

    /// Install a resolved battery image before the first run.
    ///
    /// # Errors
    /// Refuses a non-boot cut, missing save RAM, or a size mismatch.
    fn gg_import_initial_save(&mut self, seat: GgSeat, bytes: &[u8]) -> Result<(), StateError>;

    /// Run one common interval and lend the retained video and PCM of
    /// each board to its own capture sinks in A, B order.
    fn run_gg_pair_with_output<V: FrameSink, A: AudioSink>(
        &mut self,
        target: Time,
        recovery: &mut Slot<GgPairMachine>,
        workspace: &mut [SmsOutput; 2],
        video: [&mut V; 2],
        audio: [&mut A; 2],
    ) -> RunOutcome<core::convert::Infallible>;

    /// Settings for the linked pair's behaviour identity and diagnostics.
    #[must_use]
    fn gg_link_options(&self) -> GgLinkOptions;

    /// Whether this seat used the given link hypothesis since its last reset.
    #[must_use]
    fn gg_link_hack_used(&self, seat: GgSeat, hack: HackId) -> bool;

    /// Common origin for field cuts, including a reset accepted at this cut.
    #[must_use]
    fn gg_field_origin(&self) -> u64;

    /// Free slots in this seat's independent host input queue.
    #[must_use]
    fn sms_input_slots_remaining(&self, seat: GgSeat) -> usize;

    /// Admit a local pad or Start change at an MD reference tick.
    ///
    /// # Errors
    /// Rejects non-pad controls, invalid or past ticks and a full seat queue.
    fn gg_submit_input(
        &mut self,
        seat: GgSeat,
        at: Time,
        input: SmsInput,
    ) -> Result<(), SubmitError>;

    /// Admit a shared reset at the current cut, ahead of the seat changes due there.
    ///
    /// # Errors
    /// Rejects a time other than the common cut or a second pending reset.
    fn gg_submit_reset(&mut self, at: Time) -> Result<(), SubmitError>;
}

/// File and Positional state of two linked Game Gears.
pub trait GgPairStateExt: Sized {
    /// Core contract for File, Positional and Slot recovery.
    const PRESERVES_STATE_ON_LOAD_FAILURE: bool = true;

    /// # Errors
    /// Refuses unrepresentable state buffer sizes or invalid CPU continuations.
    fn gg_pair_file_tools(&self) -> Result<GgPairFileTools, Error>;

    /// # Errors
    /// Refuses provisional cuts and short output buffers.
    fn gg_pair_save_file(
        &self,
        out: &mut [u8],
        tools: &mut GgPairFileTools,
    ) -> Result<usize, Error>;

    /// Encode the pair and host metadata in one File image.
    ///
    /// # Errors
    /// Refuses provisional cuts and short output buffers.
    fn gg_pair_save_file_with_session(
        &self,
        out: &mut [u8],
        tools: &mut GgPairFileTools,
        chunks: &[SessionChunk<'_>],
    ) -> Result<usize, Error>;

    /// # Errors
    /// Refuses incompatible or invalid Files before committing either seat.
    fn gg_pair_load_file(
        &mut self,
        input: &[u8],
        tools: &mut GgPairFileTools,
    ) -> Result<LoadReport, Error>;

    #[must_use]
    fn gg_pair_positional_len(&self) -> usize;

    /// Save a Positional recovery image, including for Netplay.
    ///
    /// # Errors
    /// Refuses provisional cuts and short output buffers.
    fn gg_pair_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<GgPairMachine>,
    ) -> Result<(), StateError>;

    /// Restore a Positional recovery image, including for Netplay.
    ///
    /// # Errors
    /// Refuses incompatible or invalid images before committing either seat.
    fn gg_pair_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<GgPairMachine>,
    ) -> Result<(), StateError>;
}
