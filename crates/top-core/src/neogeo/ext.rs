// SPDX-License-Identifier: MPL-2.0
//! Extension traits that carry the Neo Geo cartridge methods of
//! [`System`](crate::System). The kernel owns that type, so the family adds its
//! surface through traits and edits the machine through its owner key.
use super::{
    Beam, Board, BoardVariant, BootError, Cabinet, CabinetBoot, CabinetSeal, CardBoot, CardSeal,
    CartLink, CartRamBoot, CartRamProfile, CartRamSeal, Cartridge, ControllerKind, Firmware,
    FixBank, Input, LspcControls, MemoryCard, NeoGeoBanksProtectionView, NeoGeoCpu,
    NeoGeoDebugMemory, NeoGeoFixSource, NeoGeoMachine, NeoGeoMemoryChange, NeoGeoMemoryWrite,
    NeoGeoSystemSnapshot, NeoGeoTimebase, Peripherals, Signal, Surface, TvStandard, Upd4990a,
    VlinerIo, Wiring, board, slots,
};
use crate::{
    DebugRegisterChange, DebugRegisterPoke, DebugRegisterPokeError, DebugWriteMemoryError, Exec,
    Inspect, Rewind, RuleMatch, RunOutcome, SubmitError,
};
use alloc::vec::Vec;
use core::num::NonZeroU64;
use top_bus::Observer;
use top_neogeo::regs::Inputs;
use top_opnb::{OpnbSnapshot, StemMask};
use top_state::{
    Scratch, Slot, StateError,
    file::{self, Directory, Error, LoadReport},
};
use top_time::{Time, civil::ClockAct};

/// Power-on, inspection, host input and runs of a Neo Geo cartridge console.
pub trait NeoGeoExt: Sized {
    /// Forwards to [`NeoGeo::boot`](super::NeoGeo::boot).
    ///
    /// # Errors
    /// As [`NeoGeo::boot`](super::NeoGeo::boot).
    fn neogeo_boot(
        board: Board,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        instance: NonZeroU64,
    ) -> Result<Self, BootError>;

    /// Forwards to [`NeoGeo::boot_cabinet`](super::NeoGeo::boot_cabinet).
    ///
    /// # Errors
    /// As [`NeoGeo::boot_cabinet`](super::NeoGeo::boot_cabinet).
    fn neogeo_boot_cabinet(
        board: Board,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        cabinet: &CabinetBoot,
        instance: NonZeroU64,
    ) -> Result<Self, BootError>;

    /// Forwards to [`NeoGeo::boot_with`](super::NeoGeo::boot_with).
    ///
    /// # Errors
    /// As [`NeoGeo::boot_with`](super::NeoGeo::boot_with).
    fn neogeo_boot_with(
        board: Board,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        cabinet: &CabinetBoot,
        card: &CardBoot,
        instance: NonZeroU64,
    ) -> Result<Self, BootError>;

    /// Forwards to [`NeoGeo::boot_variant`](super::NeoGeo::boot_variant).
    ///
    /// # Errors
    /// As [`NeoGeo::boot_variant`](super::NeoGeo::boot_variant).
    fn neogeo_boot_variant(
        variant: BoardVariant,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        cabinet: &CabinetBoot,
        card: &CardBoot,
        instance: NonZeroU64,
    ) -> Result<Self, BootError>;

    /// Forwards to [`NeoGeo::boot_variant_with_controller`](super::NeoGeo::boot_variant_with_controller).
    ///
    /// # Errors
    /// As [`NeoGeo::boot_variant_with_controller`](super::NeoGeo::boot_variant_with_controller).
    fn neogeo_boot_variant_with_controller(
        variant: BoardVariant,
        controller: ControllerKind,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        cabinet: &CabinetBoot,
        card: &CardBoot,
        instance: NonZeroU64,
    ) -> Result<Self, BootError>;

    /// Forwards to [`NeoGeo::boot_slots`](super::NeoGeo::boot_slots).
    ///
    /// # Errors
    /// As [`NeoGeo::boot_slots`](super::NeoGeo::boot_slots).
    fn neogeo_boot_slots(
        variant: BoardVariant,
        firmware: Firmware,
        cartridges: &[Option<Cartridge>],
        cabinet: &CabinetBoot,
        card: &CardBoot,
        cart_rams: &[CartRamBoot],
        instance: NonZeroU64,
    ) -> Result<Self, BootError>;

    /// Forwards to [`NeoGeo::boot_with_cart_ram`](super::NeoGeo::boot_with_cart_ram).
    ///
    /// # Errors
    /// As [`NeoGeo::boot_with_cart_ram`](super::NeoGeo::boot_with_cart_ram).
    fn neogeo_boot_with_cart_ram(
        board: Board,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        cabinet: &CabinetBoot,
        card: &CardBoot,
        cart_ram: &CartRamBoot,
        instance: NonZeroU64,
    ) -> Result<Self, BootError>;

    /// Forwards to [`NeoGeo::boot_with_controller`](super::NeoGeo::boot_with_controller).
    ///
    /// # Errors
    /// As [`NeoGeo::boot_with_controller`](super::NeoGeo::boot_with_controller).
    fn neogeo_boot_with_controller(
        board: Board,
        controller: ControllerKind,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        cabinet: &CabinetBoot,
        card: &CardBoot,
        instance: NonZeroU64,
    ) -> Result<Self, BootError>;

    /// Forwards to [`NeoGeo::boot_with_tv`](super::NeoGeo::boot_with_tv).
    ///
    /// # Errors
    /// As [`NeoGeo::boot_with_tv`](super::NeoGeo::boot_with_tv).
    #[allow(clippy::too_many_arguments)]
    fn neogeo_boot_with_tv(
        board: Board,
        tv: TvStandard,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        cabinet: &CabinetBoot,
        card: &CardBoot,
        instance: NonZeroU64,
    ) -> Result<Self, BootError>;

    /// Forwards to [`NeoGeo::boot_wired`](super::NeoGeo::boot_wired).
    ///
    /// # Errors
    /// As [`NeoGeo::boot_wired`](super::NeoGeo::boot_wired).
    fn neogeo_boot_wired(
        wiring: Wiring,
        firmware: Firmware,
        cartridges: Vec<Option<Cartridge>>,
        cabinet: &CabinetBoot,
        card: &CardBoot,
        cart_rams: &[CartRamBoot],
        instance: NonZeroU64,
    ) -> Result<Self, BootError>;

    /// What [`Self::neogeo_boot_wired`] needs to build this board again.
    #[must_use]
    fn neogeo_wiring(&self) -> Wiring;

    /// The firmware images, as they were given at the start.
    #[must_use]
    fn neogeo_firmware(&self) -> &Firmware;

    /// The cartridge in `slot`, as it was given at the start. `None` for an
    /// empty slot and for one that the board does not have.
    #[must_use]
    fn neogeo_cartridge_at(&self, slot: usize) -> Option<&Cartridge>;

    #[must_use]
    fn neogeo_board(&self) -> Board;

    /// Broadcast timing standard of the LSPC (`top-lspc` §9.7).
    #[must_use]
    fn neogeo_tv_standard(&self) -> TvStandard;

    /// Ticks per field for this board's timing standard.
    #[must_use]
    fn neogeo_field_ticks(&self) -> u64;

    /// Exact reduced rational field rate `(numerator, denominator)` in fields/s.
    #[must_use]
    fn neogeo_field_rate(&self) -> (u32, u32);

    /// Explicit board variant when booted through [`Self::neogeo_boot_variant`].
    #[must_use]
    fn neogeo_variant(&self) -> Option<BoardVariant>;

    /// Configured controller wiring (S-NG-MVS quirks 16–19).
    #[must_use]
    fn neogeo_controller(&self) -> ControllerKind;

    /// Current `$380001` select register and special-peripheral state.
    #[must_use]
    fn neogeo_peripherals(&self) -> Peripherals;

    /// The controls as they stand at tick `at`, with the changes that wait in
    /// the host queue until then. A host reset changes none of them.
    #[must_use]
    fn neogeo_held_controls(&self, at: u64) -> (Inputs, Peripherals);

    /// How many more host inputs the queue holds.
    #[must_use]
    fn neogeo_host_room(&self) -> usize;

    /// Latched 16-bit cabinet output word for Irritating Maze (air jets,
    /// S-NG-MVS quirk 17, U-2462).
    #[must_use]
    fn neogeo_irrmaze_outputs(&self) -> Option<u16>;

    /// The resolved fingerprint, behaviour epoch and positional schema.
    #[must_use]
    fn neogeo_state_identity(&self) -> ([u8; 16], u32, u64);

    /// The board's oscillator grid. Use [`Self::neogeo_field_ticks`] for the
    /// field duration, which also depends on the video strap.
    #[must_use]
    fn neogeo_grid(&self) -> NeoGeoTimebase;

    /// The sealed boot inputs of the cabinet (MVS only): what a movie or replay
    /// header carries to reproduce this start.
    #[must_use]
    fn neogeo_cabinet_seal(&self) -> Option<CabinetSeal>;

    /// The coin counters and lockouts (MVS only), for the frontend's outputs.
    #[must_use]
    fn neogeo_cabinet(&self) -> Option<Cabinet>;

    /// The calendar chip as of its last access (MVS only). Its counter is only
    /// accurate to [`Upd4990a::synced`]; advance a copy to read a later time.
    #[must_use]
    fn neogeo_rtc(&self) -> Option<Upd4990a>;

    /// Change the calendar chip at the present cut (ADR-0069 A5).
    ///
    /// # Errors
    /// Refuses a machine inside an unfinished run and a board without the chip.
    fn neogeo_change_clock(&mut self, act: ClockAct) -> Result<(), SubmitError>;

    /// Currently active cartridge slot index (`0..slot_count`).
    #[must_use]
    fn neogeo_active_slot(&self) -> u8;

    /// Number of cartridge slots fitted on this board (`1`, `2`, `4`, or `6`).
    #[must_use]
    fn neogeo_slot_count(&self) -> u8;

    /// Current active slot, LED credit displays and EL marquee state (S-NG-MVS slots).
    #[must_use]
    fn neogeo_slot_displays(&self) -> slots::SlotDisplays;

    /// Whether the Z80's low 32 KiB is currently forced to the active slot's M1
    /// between a `380021` slot switch and the next Q5 write (S-NG-MVS quirk 4).
    #[must_use]
    fn neogeo_z80_m1_override(&self) -> bool;

    /// The cartridge multi-play link window of the active slot, when linkable.
    #[must_use]
    fn neogeo_cart_link(&self) -> Option<CartLink>;

    /// The current 64 KiB backup RAM (MVS only). The frontend persists it
    /// through the confirmed writer; the core only exposes it.
    #[must_use]
    fn neogeo_backup(&self) -> Option<&[u8]>;

    /// The sealed boot inputs of the memory card (AES and MVS): what a movie or
    /// replay header carries to reproduce this start.
    #[must_use]
    fn neogeo_card_seal(&self) -> CardSeal;

    /// The current memory-card slot state (presence, write-protect switch and
    /// bank register), on both AES and MVS.
    #[must_use]
    fn neogeo_card(&self) -> MemoryCard;

    /// The SHA-256 of the guest-order BIOS image running on this board
    /// (`firmware_digest[0]`), used by host persistence for MVS cabinet
    /// BIOS-change detection (ADR-0021 "Durable storage" rule 1).
    #[must_use]
    fn neogeo_bios_sha256(&self) -> [u8; 32];

    /// The SHA-256 digests of BIOS, SM1, SFIX and L0 in role order (zero for an
    /// absent role).
    #[must_use]
    fn neogeo_firmware_digests(&self) -> [[u8; 32]; 4];

    /// The SHA-256 digests of P, S, M1, V-A, V-B and C in region order for slot
    /// 0 (zero for an absent region), used to derive cartridge battery RAM keys
    /// (ADR-0021 "Durable storage").
    #[must_use]
    fn neogeo_region_digests(&self) -> [[u8; 32]; 6];

    /// The SHA-256 digests of P, S, M1, V-A, V-B and C for `slot`.
    #[must_use]
    fn neogeo_region_digests_at(&self, slot: usize) -> Option<[[u8; 32]; 6]>;

    /// The active slot's battery RAM and V-Liner I/O profile.
    #[must_use]
    fn neogeo_cart_ram_profile(&self) -> CartRamProfile;

    /// Slot `slot`'s battery RAM and V-Liner I/O profile.
    #[must_use]
    fn neogeo_cart_ram_profile_at(&self, slot: usize) -> CartRamProfile;

    /// The sealed boot inputs of the active slot's cartridge battery RAM, when present.
    #[must_use]
    fn neogeo_cart_ram_seal(&self) -> Option<CartRamSeal>;

    /// The current 8 KiB battery-backed cartridge RAM of the active slot
    /// (`BrezzaSoft`, R6). The frontend persists it through
    /// `top-session::neogeo_persist`.
    #[must_use]
    fn neogeo_cart_ram(&self) -> Option<&[u8]>;

    /// The current 8 KiB battery-backed cartridge RAM of `slot`.
    #[must_use]
    fn neogeo_cart_ram_at(&self, slot: usize) -> Option<&[u8]>;

    /// The current V-Liner input port state of the active slot, when fitted.
    #[must_use]
    fn neogeo_vliner_io(&self) -> Option<VlinerIo>;

    /// Replace the live 2 KiB memory-card image and its physical write-protect
    /// switch (for runtime card swaps; presence changes use
    /// [`Input::CardInserted`]). Does not alter the boot seal.
    ///
    /// # Panics
    /// Panics if the internal card block length disagrees with `MEMCARD_BYTES`
    /// (unreachable for a validly constructed machine).
    fn neogeo_replace_card(&mut self, image: &[u8; board::MEMCARD_BYTES], write_protected: bool);

    /// The current 2 KiB memory-card image (AES and MVS). The frontend persists
    /// it through the confirmed writer (F-NG-PERSIST); the core only exposes it.
    #[must_use]
    fn neogeo_card_bytes(&self) -> &[u8];

    /// Admit a host input at a tick of this board's grid.
    ///
    /// # Errors
    /// Rejects a time of another grid or the terminal edge, a time before the
    /// cut, an invalid value and a full queue.
    fn submit_neogeo(&mut self, at: Time, input: Input) -> Result<(), SubmitError>;

    /// Admit `inputs` at `at`, all of them or none. Each has a mask of the
    /// switches that the host speaks for: any other switch of a
    /// [`Input::StartSelect`], [`Input::Coins`], [`Input::Service`],
    /// [`Input::Test`] or [`Input::ExtraStarts`] keeps its level, also in the
    /// changes that wait in the queue. One that [`Self::neogeo_press_switch`]
    /// closed stays closed for its time. An input of another kind has one level
    /// and no use for the mask.
    ///
    /// A host gives its samples of one input in time order: `at` is not before
    /// its last sample of that input.
    ///
    /// # Errors
    /// As [`Self::submit_neogeo`].
    fn neogeo_hold_switches(&mut self, at: Time, inputs: &[(Input, u8)])
    -> Result<(), SubmitError>;

    /// Close the one switch that is set in `switch`, an input of a kind that
    /// [`Self::neogeo_hold_switches`] has a mask for, and open it `ticks` later.
    /// Other switches of the same input keep their level. `false` if the switch
    /// is closed already or opens at this very tick: then nothing changes.
    ///
    /// # Errors
    /// As [`Self::submit_neogeo`].
    fn neogeo_press_switch(
        &mut self,
        at: Time,
        switch: Input,
        ticks: u64,
    ) -> Result<bool, SubmitError>;

    /// Digital pixels at the current cut, 320 by 224 (NTSC) or 320 by 256 (PAL).
    #[must_use]
    fn neogeo_video(&self) -> Surface<'_>;

    /// Digital blank, reference and sync at the retained beam position.
    #[must_use]
    fn neogeo_video_signal(&self) -> (Beam, Signal);

    /// Run the board and publish the indexed 48 kHz pairs of the retained interval.
    fn run_neogeo_with_audio<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<NeoGeoMachine>,
        audio: &mut impl top_bus::av::AudioSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;
}

/// File and Positional state of a Neo Geo cartridge console.
pub trait NeoGeoStateExt: Sized {
    #[must_use]
    fn neogeo_positional_size(&self) -> usize;

    /// # Errors
    /// Rejects a provisional cut or a short output buffer.
    fn save_neogeo_positional(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<NeoGeoMachine>,
    ) -> Result<(), StateError>;

    /// # Errors
    /// Invalid or incompatible images leave the machine unchanged.
    fn load_neogeo_positional(
        &mut self,
        bytes: &[u8],
        scratch: &mut Scratch<NeoGeoMachine>,
    ) -> Result<(), StateError>;

    /// # Errors
    /// Rejects an unrepresentable File size or directory bound.
    fn neogeo_file_requirements(
        &self,
        scratch: &mut Scratch<NeoGeoMachine>,
    ) -> Result<(usize, usize), Error>;

    /// Save a portable File.
    ///
    /// # Errors
    /// Reports an invalid cut, a schema mismatch or a short output buffer.
    fn save_neogeo_file(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<NeoGeoMachine>,
    ) -> Result<usize, Error>;

    /// Save a portable Neo Geo cartridge File with frontend slot metadata.
    ///
    /// # Errors
    /// Reports an invalid cut, a schema mismatch or a short output buffer.
    fn save_neogeo_file_with_session(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<NeoGeoMachine>,
        chunks: &[file::SessionChunk<'_>],
    ) -> Result<usize, Error>;

    /// Restore a compatible portable File.
    ///
    /// # Errors
    /// A malformed or incompatible image leaves the machine unchanged.
    fn load_neogeo_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<NeoGeoMachine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, Error>;
}

/// Debugger access to a Neo Geo cartridge console: read views, admitted edits and
/// stoppable runs.
pub trait NeoGeoDebugExt: Sized {
    /// The debugger epoch. An edit that changes the machine advances it, which
    /// invalidates retained receipts and the history of the stop.
    #[must_use]
    fn neogeo_debug_epoch(&self) -> u64;

    /// Eligible sprite count per displayed line, on the sprite list at the cut.
    #[must_use]
    fn neogeo_debug_sprite_lines(&self) -> Vec<u16>;

    /// Passive fetch window and the selected physical byte, if any.
    #[must_use]
    fn neogeo_debug_fetch_window(
        &self,
        cpu: NeoGeoCpu,
        address: u32,
    ) -> (
        top_bus::observe::FetchWindow,
        Option<top_bus::observe::PhysicalSpan>,
    );

    /// Passive fetch window and the selected cartridge ROM byte, if any.
    /// The caller walks only the program and sound ROM apertures.
    #[must_use]
    fn neogeo_debug_rom_window(
        &self,
        cpu: NeoGeoCpu,
        address: u32,
    ) -> (
        top_bus::observe::FetchWindow,
        Option<top_bus::observe::PhysicalSpan>,
    );

    /// The work RAM offset behind a 68000 address, when it decodes to work RAM.
    #[must_use]
    fn neogeo_debug_work_offset(&self, address: u32) -> Option<usize>;

    /// Write bytes into writable cartridge RAM (68000 work RAM and Z80 RAM) at
    /// this canonical cut, atomically.
    ///
    /// # Errors
    /// The refusal reason. Nothing is applied on error.
    ///
    /// # Panics
    /// Only if a range validated here is inconsistent with its storage.
    fn neogeo_debug_write_memory(
        &mut self,
        writes: &[NeoGeoMemoryWrite],
    ) -> Result<Vec<NeoGeoMemoryChange>, DebugWriteMemoryError>;

    /// Poke a batch of architectural registers at this canonical cut,
    /// atomically. Both CPUs are validated first, so a refusal applies nothing.
    ///
    /// # Errors
    /// The refusal reason. Nothing is applied on error.
    ///
    /// # Panics
    /// Only if a value validated here no longer fits its register.
    fn neogeo_debug_poke_registers(
        &mut self,
        pokes: &[DebugRegisterPoke],
    ) -> Result<Vec<DebugRegisterChange>, DebugRegisterPokeError>;

    /// One byte of the 68000 map with no side effect, or `None` for a port or
    /// unmapped address.
    #[must_use]
    fn neogeo_debug_main_byte(&self, address: u32) -> Option<u8>;

    /// One byte of the Z80 map with no side effect. A bank-select port is not
    /// part of the memory map, so a peek never moves a bank.
    #[must_use]
    fn neogeo_debug_sound_byte(&self, address: u16) -> u8;

    /// Read-only view of a block of storage at the active slot.
    #[must_use]
    fn neogeo_debug_memory(&self, memory: NeoGeoDebugMemory) -> &[u8];

    /// Borrow the bytes and length for a capture without selecting the slot.
    /// Board storage is shared across fitted slots, even empty ones. Absent
    /// blocks and out-of-range slots yield an empty slice.
    #[must_use]
    fn neogeo_debug_memory_at(&self, slot: usize, memory: NeoGeoDebugMemory) -> &[u8];

    /// The fix source in effect now, and the recipe's bank type that applies to
    /// it ([`FixBank::None`] for the board SFIX).
    #[must_use]
    fn neogeo_debug_fix_source(&self) -> (NeoGeoFixSource, FixBank);

    /// The pens of one sprite tile through the same adapter the renderer uses:
    /// `[row][column]` of the final 16 by 16 pixels, before any flip.
    #[must_use]
    fn neogeo_debug_sprite_tile(&self, tile: u32) -> [[u8; 16]; 16];

    /// The pens of one fix tile of one bank through the same adapter the
    /// renderer uses: `[row][column]` of the 8 by 8 pixels.
    #[must_use]
    fn neogeo_debug_fix_tile(&self, tile: u16, bank: u8) -> [[u8; 8]; 8];

    /// The bank of every fix map cell, row then column, from the same adapter
    /// the renderer asks. `out` is filled up to 40 by 32 cells. A peek.
    fn neogeo_debug_fix_banks(&self, out: &mut [u8]);

    /// Latches and the beam at this cut, without strobing a port.
    #[must_use]
    fn neogeo_lspc_controls(&self) -> LspcControls;

    /// Reconstruct one native pixel with the board's active video storage at this cut.
    fn neogeo_lspc_hit_test(&self, x: usize, y: usize) -> Option<super::LspcHitTest>;

    /// Side-effect-free snapshot of the cartridge bank latches and runtime
    /// protection device state at this cut (banks/protection panel model).
    #[must_use]
    fn neogeo_debug_banks_protection(&self) -> NeoGeoBanksProtectionView;

    /// Side-effect-free snapshot of the Neo Geo cartridge system panel state at
    /// this cut (T-NEO-DBG6, #944).
    ///
    /// Copies the uPD4990A before advancing it to the cut so the live chip
    /// state is never mutated, and reads backup RAM, memory card, link status,
    /// protection state and Debug DIPs without side effects.
    #[must_use]
    fn neogeo_debug_system(&self) -> NeoGeoSystemSnapshot;

    /// Write the two "Debug DIP" bytes in 68000 work RAM at the pointer stored
    /// at cartridge header offset `$00010E` (S-NG-SYS, U-2412, T-NEO-DBG6).
    ///
    /// This is a guest-RAM mutation and **must** go through the `top-session`
    /// debugger gate (ADR-0021). Returns the validated 32-bit work-RAM pointer
    /// (`$100000..=$1FFFFF`) on success.
    ///
    /// # Errors
    /// Returns [`DebugWriteMemoryError::Provisional`] if the machine is not at
    /// a canonical cut, or [`DebugWriteMemoryError::Unavailable`] if no valid
    /// work-RAM pointer exists at `$00010E`.
    fn neogeo_debug_write_debug_dips(
        &mut self,
        values: [u8; 2],
    ) -> Result<u32, DebugWriteMemoryError>;

    /// The bank the renderer gives the fix map cell at `column` and `row` in the
    /// VRAM as it stands now.
    #[must_use]
    fn neogeo_debug_fix_bank(&self, column: usize, row: usize) -> u8;

    #[must_use]
    fn neogeo_main_registers(&self) -> top_m68000::Registers;

    #[must_use]
    fn neogeo_sound_registers(&self) -> top_z80::Registers;

    /// The current or pending 68000 instruction at a debugger cut.
    #[must_use]
    fn neogeo_main_debug_pc(&self) -> u32;

    /// Instruction at the cut, including an end announced beyond it.
    #[must_use]
    fn neogeo_debug_location(&self, cpu: NeoGeoCpu) -> Option<u32>;

    /// Read-only snapshot of the cartridge YM2610 (FM, SSG, ADPCM-A, ADPCM-B, timers, LFO).
    #[must_use]
    fn neogeo_ym2610_snapshot(&self) -> OpnbSnapshot;

    /// Read-only snapshot of the 68000–Z80 sound link:
    /// `(command, reply, nmi_enabled, command_pending)`.
    #[must_use]
    fn neogeo_sound_mailbox(&self) -> (u8, u8, bool, bool);

    /// Read-only view of the cartridge ADPCM ROM regions `(V-A, optional V-B)`
    /// for VGM capture data blocks. Empty slices when no cartridge is fitted.
    #[must_use]
    fn neogeo_debug_pcm_regions(&self) -> (&[u8], Option<&[u8]>);

    /// Physical sample regions for a specific slot. A shared B bus has no
    /// separate region, even though its debugger view reads the A bytes.
    #[must_use]
    fn neogeo_debug_pcm_regions_at(&self, slot: usize) -> (&[u8], Option<&[u8]>);

    /// Set the host-only YM2610 presentation mute/solo mask (T-NEO-DBG5).
    /// Canonical chip state, mixer state, savestate and PCM stay bit-identical.
    fn neogeo_set_ym2610_preview_mix(&mut self, mask: StemMask);

    /// Whether a host-only YM2610 preview mix is active.
    #[must_use]
    fn neogeo_has_preview_mix(&self) -> bool;

    /// Take the host-only preview frames produced by the most recent run, if
    /// preview mixing is active. Returns `(first_index, frames)`.
    fn neogeo_take_preview_audio(&mut self) -> Option<(u64, Vec<[i16; 2]>)>;

    /// Whether the 68000 is parked for Z80-only sound-command testing.
    #[must_use]
    fn neogeo_debug_hold_68000(&self) -> bool;

    /// Park or release the 68000 at a canonical cut so the Z80 sound driver can
    /// run without the 68000 (T-NEO-DBG5). Must be gated by `top-session`.
    ///
    /// # Errors
    /// Returns [`DebugWriteMemoryError::Provisional`] if the machine is not at
    /// a canonical cut.
    fn neogeo_debug_set_hold_68000(&mut self, held: bool) -> Result<(), DebugWriteMemoryError>;

    /// Clear 68000 sound-test hold on an external savestate load or integrity claim.
    fn neogeo_clear_hold_68000(&mut self);

    /// Post a sound command byte directly to the Z80 command latch at the
    /// canonical cut, asserting Z80 NMI when enabled (T-NEO-DBG5). Must be
    /// gated by `top-session`.
    ///
    /// # Errors
    /// Returns [`DebugWriteMemoryError::Provisional`] if the machine is not at
    /// a canonical cut.
    fn neogeo_debug_send_sound_command(&mut self, command: u8)
    -> Result<(), DebugWriteMemoryError>;

    /// Reset the Z80, YM2610, sound link and NEO-ZMC banks at the canonical cut
    /// without resetting the 68000 (T-NEO-DBG5). Must be gated by `top-session`.
    ///
    /// # Errors
    /// Returns [`DebugWriteMemoryError::Provisional`] if the machine is not at
    /// a canonical cut.
    fn neogeo_debug_reset_sound(&mut self) -> Result<(), DebugWriteMemoryError>;

    /// [`Self::run_neogeo_stoppable`] that publishes the retained PCM once.
    ///
    /// A replay or a rejected tie pass rewinds the capture with the mixer, so
    /// the batch holds exactly the frames up to the returned cut.
    fn run_neogeo_stoppable_with_audio<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<NeoGeoMachine>,
        endpoint: &mut Slot<NeoGeoMachine>,
        audio: &mut impl top_bus::av::AudioSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind;

    /// Run to the first stop or exclusive target, retaining only its prefix.
    ///
    /// The caller lends a recovery slot for the start and one for the
    /// provisional endpoint check (ADR-0013 §§2–3).
    fn run_neogeo_stoppable<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<NeoGeoMachine>,
        endpoint: &mut Slot<NeoGeoMachine>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind;
}
