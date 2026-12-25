// SPDX-License-Identifier: MPL-2.0
//! Extension traits that carry the PC Engine methods of [`System`](crate::System). The
//! kernel owns that type, so the family adds its surface through traits and
//! reads or edits the machine through its owner key. Each trait is implemented
//! next to the code it exposes.

use alloc::vec::Vec;
use core::num::NonZeroU64;

use top_bus::{
    Observer,
    av::{FieldInfo, FrameSink},
};
use top_huc6280::{Read, Registers};
use top_state::{
    MemId, Scratch, Slot, StateError,
    file::{Error, LoadReport},
};
use top_time::Time;

#[cfg(feature = "pac-test-fixtures")]
use super::ld::NecPacRegion;
use super::{
    Machine, PceAccessories, PceArcadeView, PceControllerView, PceCpuView, PceError, PceFileTools,
    PceHostInput, PcePeek, PceProfile, PcePsgView, PceResolvedAddress, PceSaveStore, PceSpace,
    PceSpaceInfo, PceVideoByte, PceVideoView, PceVpcView,
    cd::{
        AdpcmView, CdBoard, CdBoot, CdView, CommandRecord, PhaseRecord, SectorRecord, TransferView,
    },
    ld::LdBoot,
};
use crate::{CdToc, Exec, Frame, Inspect, Rewind, RuleMatch, RunOutcome};

/// Construction, host input, media and save access of a PC Engine console.
pub trait PceExt: Sized {
    /// Build a PC Engine family board from a normalized HuCard image using the selected mapper.
    /// CPU bootstrap and vector observations are due at the initial cut.
    ///
    /// # Errors
    /// Rejects an image the mapper cannot hold or an invalid state layout.
    fn new_pce(profile: PceProfile, rom: &[u8], instance: NonZeroU64) -> Result<Self, PceError>;

    /// Build a `HuCard` console with optional backup and controller-port storage.
    ///
    /// # Errors
    /// Rejects incompatible ROMs and invalid state layouts.
    fn new_pce_with_accessories(
        profile: PceProfile,
        rom: &[u8],
        accessories: PceAccessories,
        instance: NonZeroU64,
    ) -> Result<Self, PceError>;

    /// Build a CD-capable board with normalized firmware and a fixed disc manifest.
    ///
    /// # Errors
    /// Rejects incompatible firmware sizes or Games Express hardware, invalid
    /// disc descriptors or invalid state layout.
    fn new_pce_cd(
        profile: PceProfile,
        boot: CdBoot<'_>,
        instance: NonZeroU64,
    ) -> Result<Self, PceError>;

    /// Build a CD console with optional controller-port storage.
    ///
    /// # Errors
    /// Rejects incompatible media, a competing rear expansion or invalid state layout.
    fn new_pce_cd_with_accessories(
        profile: PceProfile,
        boot: CdBoot<'_>,
        accessories: PceAccessories,
        instance: NonZeroU64,
    ) -> Result<Self, PceError>;

    /// Boot a `LaserActive` NEC PAC with LD-ROM² or CD media.
    ///
    /// # Errors
    /// Refuses missing or unidentified firmware, absent or invalid media,
    /// or an incompatible controller/rear-port attachment.
    fn new_pce_ld(
        boot: LdBoot<'_>,
        accessories: PceAccessories,
        instance: NonZeroU64,
    ) -> Result<Self, PceError>;

    /// Construct a `LaserActive` NEC PAC with synthetic firmware for tests.
    /// Retail construction via [`Self::new_pce_ld`] always requires a
    /// recognized NEC PAC firmware digest.
    ///
    /// # Errors
    /// Refuses missing firmware, invalid media, or incompatible hardware.
    #[cfg(feature = "pac-test-fixtures")]
    #[doc(hidden)]
    fn new_pce_ld_authored(
        region: NecPacRegion,
        boot: LdBoot<'_>,
        accessories: PceAccessories,
        instance: NonZeroU64,
    ) -> Result<Self, PceError>;

    /// Build the CORE1 fixture with a blank raster and the board mixer.
    ///
    /// # Errors
    /// Rejects an image the mapper cannot hold or an invalid machine state layout.
    fn new_pce_core1(
        profile: PceProfile,
        rom: &[u8],
        instance: NonZeroU64,
    ) -> Result<Self, PceError>;

    /// Build the original CD1 fixture with a blank raster.
    ///
    /// # Errors
    /// Rejects incompatible firmware sizes or Games Express hardware, invalid
    /// disc descriptors or invalid state layout.
    fn new_pce_cd_core1(
        profile: PceProfile,
        boot: CdBoot<'_>,
        instance: NonZeroU64,
    ) -> Result<Self, PceError>;

    /// Enqueue a host input on the PCE grid. An omitted time means the cut.
    ///
    /// # Errors
    /// Rejects a foreign, past or out-of-range time, an input the installed
    /// controller does not take, a full queue or an exhausted acceptance
    /// ordinal before changing the board.
    fn pce_input(&mut self, at: Option<Time>, input: PceHostInput) -> Result<u64, PceError>;

    /// Queue a tray transition using a slot from the immutable boot manifest.
    /// An omitted time means the current exclusive cut. `None` selects an empty tray.
    ///
    /// # Errors
    /// Rejects absent CD hardware, invalid slots, inadmissible times and a full queue.
    fn pce_set_cd_tray(
        &mut self,
        at: Option<Time>,
        open: bool,
        disc: Option<u8>,
    ) -> Result<u64, PceError>;

    #[must_use]
    fn pce_cd_view(&self) -> Option<CdView>;

    #[must_use]
    fn pce_cd_board(&self) -> Option<CdBoard>;

    /// Oldest first, up to 16 accepted commands. Restoring a cut clears the log.
    fn pce_cd_commands(&self) -> impl Iterator<Item = &CommandRecord>;

    /// Queued response bytes after the current bus latch.
    #[must_use]
    fn pce_cd_fifo(&self) -> Option<&[u8]>;

    /// Inspect a normalized disc frame by zero-based LBA without touching the bus.
    fn pce_cd_peek_sector(&self, lba: u32, frame: &mut Frame) -> bool;

    /// Working backup image, independent of the guest's BRAM gate.
    #[must_use]
    fn pce_bram(&self) -> Option<&[u8]>;

    /// Raw working image, independent of the guest's access gate.
    #[must_use]
    fn pce_save_image(&self, store: PceSaveStore) -> Option<&[u8]>;

    /// Replace the raw working image, leaving serial progress and gates intact.
    ///
    /// # Errors
    /// Rejects absent devices and incorrect lengths before changing any bytes.
    fn pce_import_save(&mut self, store: PceSaveStore, bytes: &[u8]) -> Result<(), PceError>;

    #[must_use]
    fn pce_accessories(&self) -> PceAccessories;

    /// Inspect the installed CD work RAM by linear offset.
    #[must_use]
    fn pce_cd_work_ram(&self) -> Option<&[u8]>;

    /// Snapshot of the ADPCM registers, decoder and pending transfers.
    #[must_use]
    fn pce_adpcm_view(&self) -> Option<AdpcmView>;

    /// Inspect sample RAM without using the guest's delayed read port.
    #[must_use]
    fn pce_adpcm_ram(&self) -> Option<&[u8]>;

    /// Port and arithmetic registers of an installed Arcade Card.
    #[must_use]
    fn pce_arcade(&self) -> Option<PceArcadeView>;

    /// Inspect the Arcade Card DRAM by linear offset, without a port access.
    #[must_use]
    fn pce_arcade_ram(&self) -> Option<&[u8]>;

    /// Inspect the installed Super RAM even when its CPU window is disabled.
    #[must_use]
    fn pce_super_ram(&self) -> Option<&[u8]>;

    #[must_use]
    fn pce_profile(&self) -> PceProfile;
}

/// Field boundaries and runs of a PC Engine console.
pub trait PceRunExt: Sized {
    /// Predict the next physical field rollover from the current D2 selection.
    #[must_use]
    fn pce_field_end(&self) -> Option<Time>;

    /// Describe the current native field from a retained or partial prefix.
    #[must_use]
    fn pce_field_info(&self, prefix: Time) -> Option<FieldInfo>;

    /// Run to the actual field rollover, reconsidering the boundary after
    /// each video edge and CPU effect. The next field's edge remains due.
    fn run_pce_field<X: Exec>(
        &mut self,
        exec: &mut X,
        sink: &mut dyn FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>;

    /// Advance the board using the PCE Exact schedule and publish the
    /// retained native video and canonical PCM directly to the sink.
    fn run_pce<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        sink: &mut dyn FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>;

    /// Run with ADR-0013 exclusive stops. The provisional pass has no
    /// A/V sink. Only effects before the selected cut reach the real sink.
    fn run_pce_stoppable<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        sink: &mut dyn FrameSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind;

    /// [`Self::run_pce_field`] with ADR-0013 exclusive stops: run to the
    /// actual field rollover unless a stop comes first.
    fn run_pce_field_stoppable<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        sink: &mut dyn FrameSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind;
}

/// Identity and Positional or File state of a PC Engine console.
pub trait PceStateExt: Sized {
    #[must_use]
    fn pce_positional_len(&self) -> usize;

    #[must_use]
    fn pce_fingerprint(&self) -> [u8; 16];

    #[must_use]
    fn pce_schema_digest(&self) -> u64;

    /// # Errors
    /// Refuses a provisional cut or short output buffer.
    fn pce_encode(&self, out: &mut [u8], scratch: &mut Scratch<Machine>) -> Result<(), StateError>;

    /// # Errors
    /// Rejects an incompatible or malformed state before applying it.
    fn pce_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError>;

    /// # Errors
    /// Refuses unregistered schemas or unrepresentable state buffer sizes.
    fn pce_file_tools(&self) -> Result<PceFileTools, Error>;

    /// # Errors
    /// Refuses a provisional cut, unregistered schemas or a short output buffer.
    fn pce_save_file(&self, out: &mut [u8], tools: &mut PceFileTools) -> Result<usize, Error>;

    /// # Errors
    /// Rejects an incompatible or malformed state before applying it.
    fn pce_load_file(
        &mut self,
        input: &[u8],
        tools: &mut PceFileTools,
    ) -> Result<LoadReport, Error>;
}

/// Side-effect-free views, debugger edits and debugger output of a PC Engine console.
pub trait PceDebugExt: Sized {
    #[must_use]
    fn pce_cpu(&self) -> PceCpuView;

    /// Inspect the PSG without advancing it or touching its latches.
    ///
    /// # Panics
    /// Never: the chip has six channels.
    #[must_use]
    fn pce_psg(&self) -> PcePsgView;

    #[must_use]
    fn pce_controllers(&self) -> PceControllerView;

    /// Resolve a CPU address for a listing, symbol, or debugger query.
    ///
    /// # Panics
    /// Never: translating a 16-bit address always yields a 21-bit address.
    #[must_use]
    fn pce_resolve_address(&self, logical: u16) -> PceResolvedAddress;

    /// Generation of the current debugger mutation and load history.
    #[must_use]
    fn pce_debug_epoch(&self) -> u64;

    /// Atomically replace the architectural image at a fetch boundary.
    ///
    /// # Errors
    /// Refuses a CPU with an in-flight instruction or interrupt.
    fn pce_set_registers(&mut self, registers: Registers) -> Result<(), StateError>;

    #[must_use]
    fn pce_peek_logical(&self, logical: u16) -> PcePeek;

    #[must_use]
    fn pce_peek_physical(&self, physical: u32) -> PcePeek;

    /// Write one byte of the 8 KiB work RAM for a session's cheat patches, at
    /// a cut between runs. Returns false and changes nothing outside the block
    /// or when the byte already holds `value`. The write is a host mutation, not
    /// a bus cycle: it is not recorded and replays only if the session repeats
    /// it.
    fn pce_poke_wram(&mut self, offset: u16, value: u8) -> bool;

    /// The stable core spaces for this installed topology. The internal
    /// video memory and register space lengths are in native words.
    #[must_use]
    fn pce_spaces(&self) -> Vec<PceSpaceInfo>;

    /// Borrow the first VDC and shared VCE viewer data.
    #[must_use]
    fn pce_video(&self) -> Option<PceVideoView<'_>>;

    /// Borrow the selected VDC (0 or 1) and shared VCE without reading guest ports.
    #[must_use]
    fn pce_vdc(&self, index: usize) -> Option<PceVideoView<'_>>;

    /// Snapshot SuperGrafx window widths, priorities, and the ST destination.
    #[must_use]
    fn pce_vpc(&self) -> Option<PceVpcView>;

    /// Inspect a byte lane at a native video word index. Lane zero is low.
    /// The VPC space uses byte offsets 0–7 for registers $08–$0F.
    #[must_use]
    fn pce_peek_video(&self, space: PceSpace, word: u16, lane: u8) -> Option<PceVideoByte>;

    /// Configure an optional listening mix. Bit n keeps PSG channel n audible.
    fn pce_listen(&mut self, audible: u8);

    /// Keep debugger output on the retained timeline across a provisional run.
    fn pce_without_debug_output<R>(&mut self, run: impl FnOnce(&mut Self) -> R) -> R;

    /// Start or stop bounded CD phase and sector history at this cut.
    fn pce_trace_cd(&mut self, enabled: bool) -> bool;

    #[must_use]
    fn pce_cd_tracing(&self) -> bool;

    #[must_use]
    fn pce_cd_transfer(&self) -> Option<TransferView>;

    #[must_use]
    fn pce_cd_toc(&self) -> Option<&CdToc>;

    #[must_use]
    fn pce_fader(&self) -> (u8, u64);

    fn pce_cd_phases(&self) -> impl Iterator<Item = &PhaseRecord>;

    fn pce_cd_sectors(&self) -> impl Iterator<Item = &SectorRecord>;

    /// Read the Arcade Card port aperture without committing address increments.
    #[must_use]
    fn pce_arcade_port(&self, offset: u32) -> Option<Read>;
}

/// Debugger access to the backing memory of a PC Engine console.
pub trait PceStorageExt: Sized {
    /// Linear bytes for writable RAM and card ROM.
    #[must_use]
    fn pce_debug_bytes(&self, space: PceSpace) -> Option<&[u8]>;

    /// Backing identity for a linear byte view.
    #[must_use]
    fn pce_debug_storage_id(&self, space: PceSpace) -> Option<MemId>;

    /// Stable debugger space for an observed backing store.
    #[must_use]
    fn pce_storage_space(&self, id: MemId) -> Option<PceSpace>;

    /// Change one validated RAM slice without issuing guest bus cycles.
    /// Returns false for an unsupported view or out-of-range slice.
    fn pce_debug_write(&mut self, space: PceSpace, offset: usize, bytes: &[u8]) -> bool;
}
