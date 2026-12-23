// SPDX-License-Identifier: MPL-2.0
//! Extension traits of `System<Tdo>`, implemented in `machine/system.rs`.

use core::{convert::Infallible, num::NonZeroU64};

use top_arm::armv3::Arm60State;
use top_bus::{
    Observer,
    av::{AudioSink, Field, FieldInfo, FieldWriter, FrameSink},
};
use top_clio::Clio;
use top_dspp::Dspp;
use top_madam::{CelSnapshot, Madam, MatrixSnapshot, VdlDmaSnapshot};
use top_state::{
    Scratch, Slot, StateError,
    file::{Error, LoadReport},
};
use top_time::{TdoTimebase, Time};

use super::{
    MeiDrive, TdoAudioState, TdoBootError, TdoConfig, TdoController, TdoDisc, TdoFaultProbe,
    TdoField, TdoFileTools, TdoFirmware, TdoMachine, TdoPbusState, XbusFabric,
    debug::{ArmMemory, SwiResolver, SwiTrace},
};
use top_core::{Exec, Inspect, Rewind, RunOutcome};

/// Power-on, media, host input, hardware views and runs of a 3DO console.
pub trait TdoExt: Sized {
    /// Powers on a 3DO system with validated `firmware`, `config`, and an empty
    /// closed drive tray.
    ///
    /// # Errors
    /// Returns [`TdoBootError::State`] if the state container rejects the layout.
    fn tdo_power_on(
        config: TdoConfig,
        firmware: TdoFirmware,
        instance: NonZeroU64,
    ) -> Result<Self, TdoBootError>;

    /// Powers on a 3DO system with validated `firmware`, `config`, and a loaded
    /// optical disc in the closed MEI drive tray.
    ///
    /// # Errors
    /// Returns [`TdoBootError::State`] if the state container rejects the layout.
    fn tdo_power_on_with_disc(
        config: TdoConfig,
        firmware: TdoFirmware,
        disc: TdoDisc,
        instance: NonZeroU64,
    ) -> Result<Self, TdoBootError>;

    /// Opens the MEI CD drive tray immediately, incrementing `media_generation`
    /// and fencing any in-flight XBUS DMA.
    fn tdo_open_tray(&mut self);

    /// Closes the MEI CD drive tray immediately, mounting any staged disc or
    /// remaining empty if none is staged.
    fn tdo_close_tray(&mut self);

    /// Closes the MEI CD drive tray empty, keeping disc presence and spindle clear.
    fn tdo_close_tray_empty(&mut self);

    /// Schedules a host tray-open event to apply in ADR-0026 Step 1 at tick `at`.
    fn tdo_schedule_tray_open(&mut self, at: u64);

    /// Schedules a host tray-close event to apply in ADR-0026 Step 1 at tick `at`.
    fn tdo_schedule_tray_close(&mut self, at: u64);

    /// Schedules a host empty tray-close event to apply in ADR-0026 Step 1 at tick `at`.
    fn tdo_schedule_tray_close_empty(&mut self, at: u64);

    /// Returns the construction-bound 3DO configuration.
    #[must_use]
    fn tdo_config(&self) -> TdoConfig;

    /// Returns the resolved integer timebase grid.
    #[must_use]
    fn tdo_timebase(&self) -> TdoTimebase;

    /// Passive read-only view of MADAM.
    #[must_use]
    fn tdo_madam(&self) -> &Madam;

    /// Sets a controller slot's held `RetroPad` bits at the current cut.
    ///
    /// Slots are zero-indexed; slot zero starts with a neutral standard pad.
    /// Pass `None` to disconnect a pad. The new state is visible at the next
    /// PBUS `Load` edge. Returns false if the slot index is out of range.
    /// Host bits are B, Y, Select, Start, Up, Down, Left, Right, A, X, L, R
    /// from bit zero up. Y/B/A map to 3DO A/B/C, Select to Stop and Start
    /// to Play/Pause. Host X is unused.
    fn tdo_set_pad(&mut self, slot: u8, host: Option<u16>) -> bool;

    /// Submits held controls or swaps the device in a zero-indexed PBUS slot.
    ///
    /// The next `Load` applies the latest device type, buttons and absolute
    /// axes. Mouse deltas accumulate between `Load` edges. A gun's aim is armed
    /// at `Load` and the next capture is reported on the following `Load`.
    /// Pass `None` to disconnect the device. Returns false for an invalid
    /// slot. A swap leaves the current serial packet intact.
    fn tdo_set_controller(&mut self, slot: u8, host: Option<TdoController>) -> bool;

    /// Passive read-only view of the PBUS wire.
    #[must_use]
    fn tdo_pbus(&self) -> &TdoPbusState;

    /// Passive read-only view of CLIO.
    #[must_use]
    fn tdo_clio(&self) -> &Clio;

    /// Passive read-only view of the embedded DSPP core.
    #[must_use]
    fn tdo_dspp(&self) -> &Dspp;

    /// Passive read-only view of the canonical 48 kHz audio resampler (`TAUD`).
    #[must_use]
    fn tdo_audio(&self) -> &TdoAudioState;

    /// Advances to `target` under `exec` and emits canonical 48 kHz stereo PCM
    /// (`SourceId::TdoClio`) into `sink` upon reaching `target`.
    fn tdo_run_until_audio<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        sink: &mut impl AudioSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// Returns whether the reset ROM overlay is currently active.
    #[must_use]
    fn tdo_overlay_active(&self) -> bool;

    /// Passive read-only view of 2 MiB DRAM.
    #[must_use]
    fn tdo_dram(&self) -> &[u8];

    /// Passive read-only view of 1 MiB VRAM.
    #[must_use]
    fn tdo_vram(&self) -> &[u8];

    /// Write to canonical physical DRAM or VRAM at the current cut.
    ///
    /// Returns false if the write does not fit in one RAM window. This uses
    /// the memory write barrier and leaves guest bus state and the ROM overlay alone.
    #[must_use]
    fn tdo_write_host_ram(&mut self, address: u32, bytes: &[u8]) -> bool;

    /// Passive read-only view of 32 KiB NVRAM.
    #[must_use]
    fn tdo_nvram(&self) -> &[u8];

    /// Passive read-only view of the XBUS expansion fabric.
    #[must_use]
    fn tdo_xbus(&self) -> &XbusFabric;

    /// Passive read-only view of the MEI CD-ROM drive (status/data FIFO lengths,
    /// generation, motion state, and poll flags without side effects).
    #[must_use]
    fn tdo_drive(&self) -> &MeiDrive;

    /// Passive read-only view of the MEI drive's 32 KiB staged sector buffer.
    #[must_use]
    fn tdo_drive_buffer(&self) -> &[u8];

    /// Passive read-only view of MADAM's separately stored SAM block (`MADA` key 1).
    #[must_use]
    fn tdo_sam(&self) -> &[u8];

    /// Pure query returning the exclusive tick of the next modeled CLIO field-start cut.
    #[must_use]
    fn next_tdo_field_cut(&self) -> Time;

    /// Describes the current (complete or partial-line) field up to the next
    /// modeled CLIO field-start cut without mutating machine state.
    #[must_use]
    fn tdo_field(&self) -> TdoField;

    /// Produces canonical [`FieldInfo`] once the machine has reached `field.target`.
    #[must_use]
    fn tdo_field_info(&self, field: TdoField) -> Option<FieldInfo>;

    /// Finalizes a captured [`FieldWriter`] at `field.target` into a canonical
    /// `SourceId::TdoClio` [`Field`] suitable for `VID2` hashing and host presentation.
    #[must_use]
    fn finish_tdo_field<'a>(&self, field: TdoField, writer: FieldWriter<'a>) -> Option<Field<'a>>;

    /// Advances in `Play` mode to `target`, emitting canonical tagged
    /// `SourceId::TdoClio` RGB888 spans (ADR-0030) into `video`.
    fn run_tdo_until_video(
        &mut self,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
    ) -> RunOutcome<Infallible>;

    /// Advances one Play interval and captures video and indexed PCM from the
    /// same execution. The exclusive target applies to both streams.
    fn run_tdo_until_av(
        &mut self,
        exec: &mut impl Exec,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<Infallible>;

    /// Advances the remaining interval of `field` in `Play` mode, emitting
    /// canonical `SourceId::TdoClio` spans into `video`.
    fn run_tdo_field(
        &mut self,
        field: TdoField,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
    ) -> RunOutcome<Infallible>;
}

/// Identity, File and Positional state of a 3DO console.
pub trait TdoStateExt: Sized {
    /// Returns `(configuration_fingerprint, behaviour_epoch, schema_digest)`.
    #[must_use]
    fn tdo_state_identity(&self) -> ([u8; 16], u32, u64);

    /// Upper bound in bytes required for `tdo_save_positional`.
    #[must_use]
    fn tdo_positional_len(&self) -> usize;

    /// Encodes a bounded `Positional` snapshot of the current cut into `out`.
    ///
    /// # Errors
    /// Refuses a provisional cut or short output buffer.
    fn tdo_save_positional(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<TdoMachine>,
    ) -> Result<(), StateError>;

    /// Decodes and validates a `Positional` snapshot before committing live state.
    ///
    /// # Errors
    /// Refuses incompatible identity or invalid input without mutating live state.
    fn tdo_load_positional(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<TdoMachine>,
    ) -> Result<(), StateError>;

    /// Allocates reusable scratch and chunk-directory buffers for File save/load.
    ///
    /// # Errors
    /// Refuses unrepresentable state buffer sizes.
    fn tdo_file_tools(&self) -> Result<TdoFileTools, Error>;

    /// Encodes a versioned `File` savestate into `out` and returns bytes written.
    ///
    /// # Errors
    /// Refuses a provisional cut, unregistered schema, or short buffer.
    fn tdo_save_file(&self, out: &mut [u8], tools: &mut TdoFileTools) -> Result<usize, Error>;

    /// Validates and restores a versioned `File` savestate atomically.
    ///
    /// # Errors
    /// Refuses mismatched identity, unknown schema, or invalid state without
    /// mutating live state.
    fn tdo_load_file(
        &mut self,
        input: &[u8],
        tools: &mut TdoFileTools,
    ) -> Result<LoadReport, Error>;
}

/// Internal hardware views and observed runs of a 3DO console.
pub trait TdoDebugExt: Sized {
    /// Returns the live ARM60 scalar state (registers, CPSR, SPSRs, pipeline).
    #[must_use]
    fn tdo_registers(&self) -> &Arm60State;

    /// Side-effect-free big-endian aligned word peek across the 3DO address map.
    #[must_use]
    fn tdo_peek_word(&self, addr: u32) -> u32;

    /// Side-effect-free byte peek across the 3DO address map.
    #[must_use]
    fn tdo_peek_byte(&self, addr: u32) -> u8;

    /// Returns whether the guest has reached first video setup (non-zero VDL
    /// head pointer at `MADAM 0x0580`, `MCTL` video DMA enabled, or non-zero
    /// `VINT0`/`VINT1` with video/CLUT DMA enabled).
    #[must_use]
    fn tdo_video_setup_reached(&self) -> bool;

    /// Passive read-only view of the 2 KiB SPORT VRAM serial register.
    #[must_use]
    fn tdo_peek_sport_sam(&self) -> &[u8];

    /// Passive read-only view of the latched current VDL scanline SAM row.
    #[must_use]
    fn tdo_peek_vdl_current_row(&self) -> &[u8];

    /// Passive read-only view of the latched previous VDL scanline SAM row.
    #[must_use]
    fn tdo_peek_vdl_previous_row(&self) -> &[u8];

    /// Passive read-only view of MADAM's live VDL DMA sequencer state.
    #[must_use]
    fn tdo_peek_vdl_state(&self) -> VdlDmaSnapshot;

    /// Passive read-only view of MADAM's latched 32-bit SPORT flash-fill color.
    #[must_use]
    fn tdo_peek_sport_flash_color(&self) -> u32;

    /// Passive read-only view of MADAM's live CEL engine state.
    #[must_use]
    fn tdo_peek_cel_state(&self) -> CelSnapshot;

    /// Reports whether MADAM's CEL engine is currently running (`Status.SPRON`).
    #[must_use]
    fn tdo_cel_busy(&self) -> bool;

    /// Reports whether MADAM's CEL engine is paused at a CCB boundary (`Status.SPRPAU`).
    #[must_use]
    fn tdo_cel_paused(&self) -> bool;

    /// Passive read-only view of MADAM's 32-entry 16-bit PLUT / PIP palette.
    #[must_use]
    fn tdo_peek_plut(&self) -> &[u16; 32];

    /// Passive read-only view of MADAM's matrix engine state.
    #[must_use]
    fn tdo_peek_matrix_state(&self) -> MatrixSnapshot;

    /// Reports whether MADAM's matrix engine currently has an operation in flight.
    #[must_use]
    fn tdo_matrix_busy(&self) -> bool;

    /// Advances one interval and captures A/V and passive guest diagnostics
    /// from the same execution. The probe never stops the scheduler.
    fn run_tdo_until_av_with_faults(
        &mut self,
        exec: &mut impl Exec,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
        faults: &mut TdoFaultProbe,
    ) -> RunOutcome<Infallible>;

    /// Advances under a non-stopping [`Inspect`] observer to `target` while
    /// emitting canonical `SourceId::TdoClio` spans into `video`.
    fn run_tdo_observed_with_video<O: Observer>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
    ) -> RunOutcome<O::Reason>;

    /// Read-only ARM view of the address map at the current cut.
    #[must_use]
    fn tdo_arm_memory(&self) -> ArmMemory<'_>;

    /// Advance a retained interval and publish its video, indexed audio and
    /// SWI entries. Call the ordinary Play entry point for speculative runs.
    #[allow(clippy::too_many_arguments)]
    fn run_tdo_until_av_with_swi(
        &mut self,
        exec: &mut impl Exec,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
        trace: &mut SwiTrace,
        resolve: SwiResolver,
    ) -> RunOutcome<Infallible>;

    /// Advance one retained interval with both passive captures enabled.
    #[allow(clippy::too_many_arguments)]
    fn run_tdo_until_av_with_faults_and_swi(
        &mut self,
        exec: &mut impl Exec,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
        faults: &mut TdoFaultProbe,
        swi: (&mut SwiTrace, SwiResolver),
    ) -> RunOutcome<Infallible>;
}
