// SPDX-License-Identifier: MPL-2.0
//! Neo Geo AES and MVS cartridge composition (ADR-0021).
//!
//! The board devices, their local tests and the chips' adapters live in
//! `top-neogeo`, re-exported here. This module owns the integration: the
//! single static `System<NeoGeo>` with one machine per board profile, the two
//! CPUs on the shared scheduler, the LSPC and YM2610 services, the host input
//! queue, the state chunks and the stoppable run.
//!
//! # Scope of the first cut (I-NG-CORE1, #874)
//!
//! One cartridge slot, no memory card or slot switching (I-NG-CARD1 and
//! SLOTS1), no running protection devices (I-NG-PROT). Play batches
//! private-memory cycles up to the next device or pin deadline, the same shape
//! as the NGCD window. An observed, counted or single-stepped run still visits
//! every tick, and its digest matches Play.
//!
//! # The MVS cabinet (I-NG-MVS1, #881)
//!
//! The MVS carries the devices of S-NG-MVS: 64 KiB battery RAM behind latch Q6,
//! the uPD4990A calendar on the board's own time grid, the hard DIP byte with
//! its live and boot classes, the coin counters and lockouts, and the test and
//! service levels. A cabinet starts from [`CabinetBoot`], the boot inputs of
//! plan D8: DIPs, the sealed RTC seed and the initial backup image. The chip
//! is a lazy model, so it schedules nothing and a save at any cut restores to
//! the same future. The AES has none of it.
//!
//! # Cartridge multi-play link window (I-NG-LINK1, #1063)
//!
//! Linkable cartridges ([`LinkProfile::Linkable`]: Riding Hero, League Bowling
//! and Thrash Rally, selected by program header NGH or catalogue row) expose
//! [`CartLink`] at `$200000`/`$200001` on both AES and MVS (S-NG-MVS quirks
//! 26 and 28). Its one-byte status register is part of slot chunk `NGCR` v2
//! (behaviour epoch 4; now `NGCR` v4 in epoch 6 with `PvcDevice` and `SmaDevice`).
//!
//! On a link cable, [`LinkedNeoGeo`] (I-NG-LINK2, #1065) puts the cartridge's
//! microcontroller ([`comm`]) in place of that stub. It keeps the state of the
//! microcontroller beside the single-machine state, whose chunks do not change.
//!
//! # The memory card (I-NG-CARD1, #883)
//!
//! Both AES and MVS carry the 2 KiB JEIDA memory-card window at
//! `$800000..=$BFFFFF` (mirrored every 4 KiB, two wait states per 68000 cycle),
//! gated by latch locks Q2 and Q3, attribute select Q4, the card's physical
//! write-protect switch and the card bank register at `$380011`. The initial
//! card presence, switch and 2 KiB image are boot inputs ([`CardBoot`], plan
//! D8); runtime insertion, ejection and write-protect changes arrive as
//! timestamped [`Input`] events. The card bytes live in the durable block
//! `NCMC` key 1; durable host storage belongs to F-NG-PERSIST (#893).
//!
//! # `BrezzaSoft` cartridge RAM and V-Liner I/O (I-NG-CARTRAM, #923)
//!
//! Cartridges with [`CartRamProfile::Ram8K`] (`jockeygp*`) or
//! [`CartRamProfile::Ram8KVlinerIo`] (`vliner*`) map 8 KiB of battery-backed
//! big-endian RAM at `$200000..=$201FFF` (durable block `NCS0` key 2). The
//! initial image is a boot input ([`CartRamBoot`], plan D8), zero-filled when
//! absent. V-Liner additionally serves the active-low operator panel at
//! `$280000` (updated via [`Input::VlinerPanel`]) and the auxiliary input at
//! `$2C0000` (idle `$0003`, MAME contract). All other addresses in
//! `$202000..=$2FFFFF` fall through to the plain banked P window (S-NG-PROT
//! R6, quirk 50, U-2437).

//!
//! ## Physical units and connectors
//!
//! | Unit or connector | Implementation | Kernel needed |
//! |---|---|---|
//! | AES/MVS main board (68000, Z80, RAM and bus wiring) | `mod.rs`, `bus`, `memory`; `top_neogeo::{board, profile, variant, map, regs, irq, latch, watchdog, link}` | Assembly and bus wiring only |
//! | Video and sound chips | `top_lspc`, `top_opnb`; `top_neogeo::{fetch, pcm}`; `mod.rs`, `audio` | Video and audio scheduling, interrupt delivery and observation |
//! | Cartridge, slot and multi-slot backplane | `top_cart::neogeo`; `top_neogeo::{slots, protection, cart_ram}` | No |
//! | Memory card and JEIDA slot | `top_neogeo::card` | No |
//! | MVS cabinet (coins, test/service, DIP switches, battery RAM, LEDs and marquee) | `top_neogeo::{mvs, slots}` | No |
//! | Cabinet calendar | `top_neogeo::rtc` | No |
//! | Controller ports, standard pads, mahjong panel, trackball, dial and four-player splitter | `top_neogeo::{regs, peripherals}` | No |
//! | Cartridge multi-play link port | `top_neogeo::cart_link` (no cable), `top_neogeo::comm` and `linked` (on a cable) | No |

mod audio;
mod bus;
pub(crate) mod condition;
mod debugger;
mod evidence;
mod ext;
mod linked;
mod memory;
mod state;
mod switches;
mod telemetry;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tie_tests;

pub use top_cart::neogeo::{
    CART_RAM_8K_BYTES, CartRamProfile, Cartridge, FixBank, LinkProfile, MslugxWorkRamHack,
    ProtectionKind, SmaVariant,
};
pub use top_neogeo::card::MemoryCard;
pub use top_neogeo::cart_link::CartLink;
pub use top_neogeo::cart_ram::VlinerIo;
pub use top_neogeo::mvs::{Cabinet, Fit};
pub use top_neogeo::peripherals::{ControllerKind, Peripherals};
pub use top_neogeo::profile::{Board, Firmware, FirmwareError};
pub use top_neogeo::protection::{
    Kof98Overlay, Kof98OverlayState, MSLUGX_WORKRAM_HACK, MslugxSerial, ProCt0, ProtectionState,
    PvcDevice, PvcTrigger, SmaDevice,
};
pub use top_neogeo::rtc::{Calendar, Upd4990a};
pub use top_neogeo::slots;
pub use top_neogeo::sound_player::{SoundPlayer, SoundPlayerBackend};
pub use top_neogeo::variant::{
    AudioOutput, Availability, BoardVariant, CardSlot, Chipset, TvStandard, VariantFlags,
    VariantSpec,
};
pub use top_neogeo::{
    board, card, cart_link, cart_ram, comm, fetch, inspect, irq, latch, link, link_cable, map, mvs,
    pcm, peripherals, profile as board_profile, protection, regs, rtc, variant, watchdog,
};

pub use debugger::{
    NeoGeoBanksProtectionView, NeoGeoCpu, NeoGeoDebugMemory, NeoGeoFixSource, NeoGeoMemoryChange,
    NeoGeoMemoryWrite, NeoGeoProtectionView, NeoGeoSystemSnapshot, NeoGeoWriteSpace,
};
pub use ext::{NeoGeoDebugExt, NeoGeoExt, NeoGeoStateExt};
pub use linked::LinkedNeoGeo;
pub use state::NeoGeoScalars;
pub use top_lspc::{
    Beam, Controls as LspcControls, Fetch, HEIGHT as VIDEO_HEIGHT, HitTest as LspcHitTest,
    PAL_HEIGHT as VIDEO_PAL_HEIGHT, Pixel, Signal, Surface, WIDTH as VIDEO_WIDTH,
};
pub use top_opnb::{OpnbSnapshot, StemMask};
pub use top_time::NeoGeoTimebase;

/// The extension traits, for callers that use the console's methods.
pub mod prelude {
    pub use super::{NeoGeoDebugExt, NeoGeoExt, NeoGeoStateExt};
}

use crate::ngcd::{NeoBusObserve, PcmTap};
use crate::{
    Composition, Exec, Execution, MachineOwner, Resource, ResourceTable, Rewind, RunFault,
    RunOutcome, Scratch, SubmitError, System, TableKind,
    profile::{Hooks, Stage},
};
use alloc::{boxed::Box, vec::Vec};
use audio::Audio;
use core::num::NonZeroU64;
use memory::{Controls, Memory};
use sha2::{Digest, Sha256};
use state::{FileConfig, validate_cut};
use top_bus::{
    EdgeRule, Event, Filter, InputKind, Limit, Master, NeoResetCause, ProbeEvent, Received,
    Receiver, RecordPhase, Stop,
};
use top_m68000::{Config, Inputs, M68000};
use top_state::{
    Form, MachineIdentity, Slot, StateError, Stateful, Synced,
    file::{self, Directory, Error, LoadReport, MediaPolicy},
    pod_enum, pod_struct,
};
use top_time::{ClockDef, DomainId, Ratio, Time, Timebase, civil::ClockAct};
use top_z80::{Silicon, Z80, Z80Config, Z80Inputs};

const MAIN: u8 = 0;
const SOUND: u8 = 1;
const HOST_CAPACITY: usize = 32;
/// Behaviour epoch 11 of the cartridge family (ADR-0021 "State identity"): epoch
/// 1 was the CORE1 board; epoch 2 added the MVS cabinet devices (I-NG-MVS1);
/// epoch 3 added the 2 KiB JEIDA memory card on both boards (I-NG-CARD1);
/// epoch 4 added the cartridge multi-play link window (I-NG-LINK1) and runtime
/// protection devices (I-NG-PROT1) in `NGCR` v2; epoch 5 added `NEO-PVC` runtime
/// state (`PvcDevice` and volatile 8 KiB RAM block `NCS0` key 1, I-NG-PVC1) in
/// `NGCR` v3; epoch 6 added `NEO-SMA` runtime state (`SmaDevice`, I-NG-SMA1) in
/// `NGCR` v4; epoch 7 added `BrezzaSoft` 8 KiB battery cartridge RAM (durable
/// block `NCS0` key 2) and V-Liner input ports (I-NG-CARTRAM) in `NGCT` v4 and
/// `NGCR` v5; epoch 8 added the `$380001` controller-select mux and special
/// peripherals (mahjong panel, Irritating Maze trackball, `kizuna4p` `NEO-FTC1B`
/// splitter, Pop 'n Bounce dial; I-NG-PAD2 #931) in `NGCT` v5; epoch 9 adds
/// multi-slot MVS cabinets, `SlotDisplays` (LEDs and EL marquee),
/// `z80_m1_override` and per-slot `NCS0..NCS5` state (I-NG-SLOTS1 #927) in
/// `NGCT` v6 and `NGMV` v2; epoch 10 bumps `LSPC` to v2 (`REG_TIMERSTOP` latch,
/// `top-lspc` §9.7, #975). Epoch 11 restores ADPCM-A playback from all V ROM
/// banks (`top-opnb` §8.5), changing the predictor and mix without a layout change.
const BEHAVIOUR_EPOCH: u32 = 11;
/// NG tie revision 1 (ADR-0021 "What happens at one tick").
const TIE_REVISION: u8 = 1;

static TABLE: ResourceTable =
    ResourceTable::exact::<2, { Resource::Global as usize + 1 }>(|seed| {
        top_state::xxh64(
            seed,
            b"NG tie 1: host, watchdog, LSPC and OPNB, 68000 effect, Z80 effect, IPL",
        )
    });

/// The static Neo Geo cartridge composition. The AES and the MVS are two board
/// profiles of it, each on its own time grid.
pub struct NeoGeo;

/// The immutable configuration of one machine: the board, its firmware, the
/// ordered cartridge slots and the digests that identify them.
pub struct NeoGeoConfig {
    board: Board,
    tv: TvStandard,
    variant: Option<BoardVariant>,
    controller: ControllerKind,
    firmware: Firmware,
    cartridges: [Option<Cartridge>; memory::MAX_SLOTS],
    slot_count: u8,
    /// The cabinet wiring and boot inputs (inert on the AES).
    cabinet: CabinetConfig,
    /// The memory-card boot inputs (serves both AES and MVS).
    card: CardConfig,
    /// Per-slot initial cartridge battery RAM SHA-256 boot seals (ADR-0021 D8).
    cart_ram_digests: [[u8; 32]; memory::MAX_SLOTS],
    /// SHA-256 of BIOS, SM1, SFIX, L0 in role order; zero for an absent role.
    firmware_digest: [[u8; 32]; 4],
    /// SHA-256 of P, S, M1, V-A, V-B, C per slot; zero for an absent region or slot.
    region_digests: [[[u8; 32]; 6]; memory::MAX_SLOTS],
}

/// The board of a machine and what is plugged into it for good. With the media
/// and the boot inputs it is all that [`NeoGeo::boot_wired`] needs to build the
/// same machine again.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Wiring {
    pub board: Board,
    /// `None` for a board that was booted without a row of its own.
    pub variant: Option<BoardVariant>,
    pub tv: TvStandard,
    pub controller: ControllerKind,
}

/// The boot inputs of a cabinet (plan D8): everything that must be sealed to
/// reproduce a start. The current backup RAM is mutable state, not a boot input.
#[derive(Clone, Debug)]
pub struct CabinetBoot {
    /// What the board fits of the cabinet connectors.
    pub fit: Fit,
    /// The DIP byte at boot, active low. The boot-class bits keep this value
    /// for the whole session; only freeze and free play (bits 7 and 6) change live.
    pub dips: u8,
    /// The chip's start state: the sealed RTC seed.
    pub rtc: Upd4990a,
    /// The initial 64 KiB backup image, zeros when absent.
    pub backup: Option<Box<[u8]>>,
}

impl Default for CabinetBoot {
    fn default() -> Self {
        Self {
            fit: Fit::default(),
            dips: 0xff,
            rtc: Upd4990a::inert(),
            backup: None,
        }
    }
}

impl CabinetBoot {
    /// Default cabinet boot inputs matching `variant`'s connector wiring.
    ///
    /// For AES variants, returns [`Self::default`] because the AES has no
    /// cabinet and accepts only the default boot inputs.
    #[must_use]
    pub fn for_variant(variant: BoardVariant) -> Self {
        if variant.board() == Board::Aes {
            Self::default()
        } else {
            Self {
                fit: variant.fit(),
                ..Self::default()
            }
        }
    }
}

/// The sealed boot inputs of a cabinet, as a movie or replay header carries them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CabinetSeal {
    pub fit: Fit,
    pub dips: u8,
    pub rtc: Upd4990a,
    /// SHA-256 of the initial backup image.
    pub backup_sha256: [u8; 32],
}

/// The boot inputs of the 2 KiB JEIDA memory card (plan D8): whether a card
/// starts inserted, its physical write-protect switch and its initial 2 KiB
/// image. Present on both AES and MVS. The current card presence, switch and
/// bytes are mutable state, not identity.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CardBoot {
    /// Whether a card starts inserted at tick zero.
    pub inserted: bool,
    /// Whether the card's write-protect switch is engaged at tick zero.
    pub write_protected: bool,
    /// Initial 2 KiB card image; zero-filled when absent (S-NG-MVS card quirk 11).
    pub image: Option<Box<[u8]>>,
}

/// The sealed boot inputs of the memory card, as a movie or replay header
/// carries them (plan D8).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CardSeal {
    pub inserted: bool,
    pub write_protected: bool,
    /// SHA-256 of the initial 2 KiB card image (zeros when absent at boot).
    pub image_sha256: [u8; 32],
}

/// The immutable boot-input seal of the memory card in a machine.
#[derive(Clone, Copy, Debug)]
struct CardConfig {
    inserted: bool,
    write_protected: bool,
    image_digest: [u8; 32],
}

/// The boot inputs of battery-backed cartridge RAM (plan D8, S-NG-PROT R6):
/// the initial 8 KiB image. Present only on cartridges with
/// [`CartRamProfile::Ram8K`] or [`CartRamProfile::Ram8KVlinerIo`]. The current
/// contents are mutable state, not identity.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CartRamBoot {
    /// Initial 8 KiB cartridge RAM image; zero-filled when absent (quirk 49).
    pub image: Option<Box<[u8]>>,
}

/// The sealed boot inputs of cartridge battery RAM, as a movie or replay
/// header carries them (plan D8).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CartRamSeal {
    /// SHA-256 of the initial 8 KiB cartridge RAM image (zeros when absent at boot).
    pub image_sha256: [u8; 32],
}

/// The immutable boot-input seal of cartridge battery RAM in a machine.
#[derive(Clone, Copy, Debug)]
struct CartRamConfig {
    image_digest: [u8; 32],
}

impl CartRamConfig {
    fn resolve(profile: CartRamProfile, boot: &CartRamBoot) -> Result<Self, BootError> {
        if !profile.has_ram() {
            return if boot.image.is_none() {
                Ok(Self {
                    image_digest: [0; 32],
                })
            } else {
                Err(BootError::CartRam)
            };
        }
        let expected_len = profile.ram_bytes();
        if boot
            .image
            .as_ref()
            .is_some_and(|image| image.len() != expected_len)
        {
            return Err(BootError::CartRam);
        }
        let image_digest = boot
            .image
            .as_deref()
            .map_or_else(|| digest(&alloc::vec![0; expected_len]), digest);
        Ok(Self { image_digest })
    }
}

impl CardConfig {
    fn resolve(boot: &CardBoot) -> Result<Self, BootError> {
        if boot
            .image
            .as_ref()
            .is_some_and(|image| image.len() != board::MEMCARD_BYTES)
        {
            return Err(BootError::Card);
        }
        let image_digest = boot
            .image
            .as_deref()
            .map_or_else(|| digest(&[0; board::MEMCARD_BYTES]), digest);
        Ok(Self {
            inserted: boot.inserted,
            write_protected: boot.write_protected,
            image_digest,
        })
    }
}

/// The immutable part of a cabinet in a machine.
#[derive(Clone, Copy, Debug)]
struct CabinetConfig {
    fit: Fit,
    dips: u8,
    seed: Upd4990a,
    backup_digest: [u8; 32],
}

impl CabinetConfig {
    /// The AES has no cabinet: no lockouts, no calendar, all inert.
    fn none() -> Self {
        Self {
            fit: Fit::JAMMA_NO_LOCKOUT,
            dips: 0xff,
            seed: Upd4990a::inert(),
            backup_digest: [0; 32],
        }
    }

    /// Check the boot inputs against the board and seal them.
    fn resolve(board: Board, boot: &CabinetBoot) -> Result<Self, BootError> {
        if board != Board::Mvs {
            // The AES has no cabinet: only the default boot inputs fit it.
            let default = CabinetBoot::default();
            return if boot.backup.is_none()
                && boot.dips == default.dips
                && boot.rtc == default.rtc
                && boot.fit == default.fit
            {
                Ok(Self::none())
            } else {
                Err(BootError::Cabinet)
            };
        }
        if boot
            .backup
            .as_ref()
            .is_some_and(|image| image.len() != board::BACKUP_RAM_BYTES)
            || !boot.rtc.valid_at(0)
            || boot.rtc.synced() != 0
        {
            return Err(BootError::Cabinet);
        }
        let backup_digest = boot
            .backup
            .as_deref()
            .map_or_else(|| digest(&alloc::vec![0; board::BACKUP_RAM_BYTES]), digest);
        Ok(Self {
            fit: boot.fit,
            dips: boot.dips,
            seed: boot.rtc,
            backup_digest,
        })
    }

    /// The bytes that enter the identity of a machine: wiring, boot-class DIPs
    /// and a constant. The seed and the initial backup are boot inputs.
    ///
    /// The third byte used to say how the start time was chosen. It is now 2 on
    /// the MVS, which was a kept cabinet, and 0 on the AES, so the states of
    /// those sessions still load (ADR-0069 §7.2). Drop it with the next
    /// behaviour epoch.
    fn identity(&self, board: Board) -> [u8; 3] {
        [
            self.fit.identity_byte(),
            self.dips & !mvs::DIP_LIVE_MASK,
            match board {
                Board::Mvs => 2,
                Board::Aes => 0,
            },
        ]
    }
}

impl NeoGeoConfig {
    #[must_use]
    pub const fn board(&self) -> Board {
        self.board
    }

    /// Broadcast timing standard of the LSPC (`top-lspc` §9.7).
    #[must_use]
    pub const fn tv_standard(&self) -> TvStandard {
        self.tv
    }

    /// Explicit board variant when booted through [`NeoGeo::boot_variant`].
    #[must_use]
    pub const fn variant(&self) -> Option<BoardVariant> {
        self.variant
    }

    /// Configured controller wiring (S-NG-MVS quirks 16–19).
    #[must_use]
    pub const fn controller(&self) -> ControllerKind {
        self.controller
    }

    /// Whether this machine fits a memory-card slot (`card.rs:14-20`).
    /// Unvarianted boots keep the legacy slot enabled for compatibility.
    pub(super) const fn has_card_slot(&self) -> bool {
        match self.variant {
            Some(v) => v.has_card_slot(),
            None => true,
        }
    }

    /// Number of physical cartridge slots on this board (`1`, `2`, `4`, or `6`).
    #[must_use]
    pub const fn slot_count(&self) -> u8 {
        self.slot_count
    }

    /// Whether this board fits the two 2-digit LED credit displays (`slots.rs`).
    /// Unvarianted MVS boots default to MV-1 behaviour (LEDs fitted).
    pub(super) const fn has_led_displays(&self) -> bool {
        match self.variant {
            Some(v) => v.spec().led_displays(),
            None => matches!(self.board, Board::Mvs),
        }
    }

    /// Whether this board fits the per-slot EL marquee lamps (`slots.rs`).
    /// Unvarianted boots fit marquee lamps iff configured with more than one slot.
    pub(super) const fn has_el_marquee(&self) -> bool {
        match self.variant {
            Some(v) => v.spec().el_marquee(),
            None => self.slot_count > 1,
        }
    }

    pub(super) fn cartridge_at(&self, slot: usize) -> Option<&Cartridge> {
        self.cartridges.get(slot).and_then(Option::as_ref)
    }

    pub(super) fn active_cartridge(&self, active_slot: u8) -> Option<&Cartridge> {
        self.cartridge_at(usize::from(active_slot))
    }

    fn grid(&self) -> NeoGeoTimebase {
        self.board.grid()
    }

    /// Whether the board takes this host change: DIPs exist on the MVS only and a
    /// boot-class DIP bit never changes inside a session (plan D8). V-Liner
    /// panel updates are accepted when any fitted slot has V-Liner I/O. Special
    /// controller events are accepted only when that peripheral is fitted on MVS.
    fn accepts(&self, event: HostChange) -> bool {
        match event.source {
            InputSource::Dips => {
                self.board == Board::Mvs && mvs::dips_follow_boot(self.cabinet.dips, event.data)
            }
            InputSource::VlinerPanel => (0..usize::from(self.slot_count))
                .any(|i| self.cart_ram_profile_at(i).has_vliner_io()),
            InputSource::Pad3 | InputSource::Pad4 | InputSource::ExtraStarts => {
                self.board == Board::Mvs && self.controller == ControllerKind::Kizuna4p
            }
            InputSource::MahjongRow0 | InputSource::MahjongRow1 | InputSource::MahjongRow2 => {
                self.board == Board::Mvs && self.controller == ControllerKind::Mahjong
            }
            InputSource::TrackballX | InputSource::TrackballY | InputSource::TrackballButtons => {
                self.board == Board::Mvs && self.controller == ControllerKind::IrrMaze
            }
            InputSource::Dial1 | InputSource::Dial2 => {
                self.board == Board::Mvs && self.controller == ControllerKind::PopBounceDial
            }
            _ => true,
        }
    }

    pub(super) fn cart_ram_profile_at(&self, slot: usize) -> CartRamProfile {
        self.cartridge_at(slot)
            .map_or(CartRamProfile::None, |c| c.cart_ram)
    }

    pub(super) fn p_len_at(&self, slot: usize) -> usize {
        self.cartridge_at(slot).map_or(0, |c| c.p.len())
    }

    pub(super) fn protection_at(&self, slot: usize) -> ProtectionKind {
        self.cartridge_at(slot)
            .map_or(ProtectionKind::None, |c| c.protection)
    }

    pub(super) fn mslugx_workram_hack_enabled_at(&self, slot: usize) -> bool {
        self.cartridge_at(slot)
            .is_none_or(|c| c.mslugx_workram_hack == MslugxWorkRamHack::Enabled)
    }

    pub(super) fn link_profile_at(&self, slot: usize) -> LinkProfile {
        self.cartridge_at(slot)
            .map_or(LinkProfile::None, |c| c.link)
    }

    pub(super) fn cart_link_active_at(&self, slot: usize) -> bool {
        self.link_profile_at(slot).is_linkable()
    }

    fn main_cpu(&self) -> Config {
        main_cpu(self.board)
    }

    fn sound_cpu(&self) -> Z80Config {
        sound_cpu(self.board)
    }
}

fn main_clock(board: Board) -> ClockDef {
    ClockDef {
        domain: board.domain(),
        period: board.grid().m68000().into(),
        phase: 0,
        cost: Ratio::IDENTITY,
    }
}

fn main_cpu(board: Board) -> Config {
    Config {
        master: MAIN,
        clock: main_clock(board),
    }
}

fn sound_cpu(board: Board) -> Z80Config {
    Z80Config {
        master: SOUND,
        domain: board.domain(),
        period: board.grid().z80(),
        silicon: Silicon::Nmos,
        private_ram_halt: false,
    }
}

fn sound_clock(board: Board) -> ClockDef {
    ClockDef {
        period: board.grid().z80().into(),
        ..main_clock(board)
    }
}

fn ipl_receiver(board: Board) -> Receiver {
    Receiver {
        clock: main_clock(board),
        filter: Filter::Direct,
        edge_rule: EdgeRule::Into(7),
    }
}

pub struct NeoGeoMachine {
    config: NeoGeoConfig,
    main: M68000,
    sound: Z80,
    memory: Memory,
    controls: Controls,
    audio: Audio,
    host: [Option<HostChange>; HOST_CAPACITY],
    /// Debugger sound-test hold: parks the 68000 so Z80 sound commands run alone.
    /// Non-serialized; cleared on external savestate load or integrity claims.
    hold_68000: bool,
    /// The cartridge's end of a link cable. Only [`LinkedNeoGeo`] fits it and
    /// keeps its state, so it is not part of the single-machine state.
    comm: Option<Box<linked::LinkPort>>,
}

/// A host input. Times are ticks of the board's own grid.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Input {
    /// A host reset: both CPUs, the sound chip and the LSPC restart.
    Reset,
    /// Bits 0 to 7 are Up, Down, Left, Right, A, B, C, D (one means pressed).
    Pad {
        port: u8,
        pressed: u8,
    },
    /// Bits 0 to 3 are P1 Start, P1 Select, P2 Start, P2 Select (one means pressed).
    StartSelect(u8),
    /// Coin 1 to 4 in bits 0 to 3 (one means a coin switch is closed).
    Coins(u8),
    Service(bool),
    Test(bool),
    /// The DIP byte, active low. Only freeze and free play (bits 7 and 6) may
    /// differ from the boot byte; a boot-class change needs a new boot.
    Dips(u8),
    /// Memory-card presence: `true` inserts the card, `false` ejects it
    /// (S-NG-MVS card quirk 9). Valid on both AES and MVS.
    CardInserted(bool),
    /// Memory-card physical write-protect switch: `true` blocks writes and sets
    /// status B bit 6, `false` allows unlocked writes (S-NG-MVS card quirks 7
    /// and 9). Valid on both AES and MVS.
    CardWriteProtect(bool),
    /// V-Liner operator panel low byte (`$280001`), active high (one means
    /// pressed; inverted on the bus to active low, S-NG-PROT quirk 51). Valid
    /// only on cartridges with [`CartRamProfile::Ram8KVlinerIo`].
    VlinerPanel(u8),
    /// Arcade mahjong panel row (`row` 0 = A..G, 1 = H..N, 2 = PON..REACH),
    /// active high (inverted on read, S-NG-MVS quirk 16). Valid only when
    /// [`ControllerKind::Mahjong`] is fitted on MVS.
    MahjongRow {
        row: u8,
        pressed: u8,
    },
    /// Irritating Maze trackball relative delta (`axis` 0 = X, 1 = Y).
    /// Reversed direction on the 8-bit wrapping counter (MAME contract, quirk 17, U-2462).
    TrackballDelta {
        axis: u8,
        delta: i8,
    },
    /// Irritating Maze trackball buttons (bits 0..3: P1 A, P1 B, P2 A, P2 B),
    /// active high (quirk 17).
    TrackballButtons(u8),
    /// `kizuna4p` player 3 (bit 0) and player 4 (bit 1) start buttons,
    /// active high (quirk 18).
    ExtraStarts(u8),
    /// Pop 'n Bounce dial relative delta (`port` 0 = P1, 1 = P2, quirk 19, U-2464).
    DialDelta {
        port: u8,
        delta: i8,
    },
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
#[repr(u8)]
enum InputSource {
    #[default]
    Reset,
    Pad1,
    Pad2,
    StartSelect,
    Coins,
    Service,
    Test,
    Dips,
    CardInserted,
    CardWriteProtect,
    VlinerPanel,
    Pad3,
    Pad4,
    ExtraStarts,
    MahjongRow0,
    MahjongRow1,
    MahjongRow2,
    TrackballX,
    TrackballY,
    TrackballButtons,
    Dial1,
    Dial2,
}

pod_enum!(InputSource: u8 {
    Reset = 0, Pad1 = 1, Pad2 = 2, StartSelect = 3, Coins = 4, Service = 5, Test = 6, Dips = 7,
    CardInserted = 8, CardWriteProtect = 9, VlinerPanel = 10,
    Pad3 = 11, Pad4 = 12, ExtraStarts = 13,
    MahjongRow0 = 14, MahjongRow1 = 15, MahjongRow2 = 16,
    TrackballX = 17, TrackballY = 18, TrackballButtons = 19,
    Dial1 = 20, Dial2 = 21,
});

#[derive(Clone, Copy, Default)]
struct HostChange {
    at: u64,
    source: InputSource,
    data: u8,
}

pod_struct!(HostChange { 1 => at: u64, 2 => source: InputSource, 3 => data: u8 });

impl HostChange {
    const fn valid(self) -> bool {
        self.at != u64::MAX
            && match self.source {
                InputSource::Reset => self.data == 0,
                InputSource::Pad1
                | InputSource::Pad2
                | InputSource::Pad3
                | InputSource::Pad4
                | InputSource::Dips
                | InputSource::VlinerPanel
                | InputSource::TrackballX
                | InputSource::TrackballY
                | InputSource::Dial1
                | InputSource::Dial2 => true,
                InputSource::StartSelect | InputSource::Coins | InputSource::TrackballButtons => {
                    self.data < 16
                }
                InputSource::ExtraStarts => self.data < 4,
                InputSource::MahjongRow0 | InputSource::MahjongRow1 => self.data < 128,
                InputSource::MahjongRow2 => self.data < 32,
                InputSource::Service
                | InputSource::Test
                | InputSource::CardInserted
                | InputSource::CardWriteProtect => self.data <= 1,
            }
    }

    /// The level now of the switches that share this input. `None` for an input
    /// of another kind.
    fn switches(self, inputs: &regs::Inputs, peripherals: &Peripherals) -> Option<u8> {
        match self.source {
            InputSource::StartSelect => Some(inputs.start_select),
            InputSource::Coins => Some(inputs.coins),
            InputSource::Service => Some(u8::from(inputs.service)),
            InputSource::Test => Some(u8::from(inputs.test)),
            InputSource::ExtraStarts => Some(peripherals.extra_starts()),
            _ => None,
        }
    }

    /// Set the switch, stick or counter that this change is about. `false` for
    /// a change of something else than the controls.
    fn set_control(self, inputs: &mut regs::Inputs, peripherals: &mut Peripherals) -> bool {
        let data = self.data;
        let step = i16::from(i8::from_le_bytes([data]));
        match self.source {
            InputSource::Pad1 => inputs.pads[0] = data,
            InputSource::Pad2 => inputs.pads[1] = data,
            InputSource::StartSelect => inputs.start_select = data,
            InputSource::Coins => inputs.coins = data,
            InputSource::Service => inputs.service = data != 0,
            InputSource::Test => inputs.test = data != 0,
            InputSource::Dips => inputs.dips = data,
            InputSource::Pad3 => peripherals.set_extra_pad(0, data),
            InputSource::Pad4 => peripherals.set_extra_pad(1, data),
            InputSource::ExtraStarts => peripherals.set_extra_starts(data),
            InputSource::MahjongRow0 => peripherals.set_mahjong_row(0, data),
            InputSource::MahjongRow1 => peripherals.set_mahjong_row(1, data),
            InputSource::MahjongRow2 => peripherals.set_mahjong_row(2, data),
            InputSource::TrackballX => peripherals.add_irrmaze_delta(step, 0),
            InputSource::TrackballY => peripherals.add_irrmaze_delta(0, step),
            InputSource::TrackballButtons => peripherals.set_irrmaze_buttons(data),
            InputSource::Dial1 => peripherals.add_dial_delta(0, step),
            InputSource::Dial2 => peripherals.add_dial_delta(1, step),
            InputSource::Reset
            | InputSource::CardInserted
            | InputSource::CardWriteProtect
            | InputSource::VlinerPanel => return false,
        }
        true
    }
}

// Interval-local only. A restore, replay or new input submission always
// starts from the deadlines of the retained machine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Deadlines {
    board: u64,
    video: u64,
    audio: u64,
}

impl Deadlines {
    fn next(self) -> u64 {
        self.board.min(self.video).min(self.audio)
    }
}

/// Play batches. Observation, counters and a one-tick step keep the schedule
/// a reader can follow edge by edge.
pub(super) const fn batched<X: Exec>() -> bool {
    !X::OBSERVED && !X::COUNTED && !X::STEPPED
}

/// Restricts machine edits to this family.
mod owner {
    pub struct Key(());
    pub(super) const KEY: Key = Key(());
}

impl MachineOwner for NeoGeo {
    type Key = owner::Key;
}

impl Composition for NeoGeo {
    type Machine = NeoGeoMachine;
    const REFERENCE_DOMAIN: DomainId = DomainId::NgMvs;
    const PROFILE_RECOVERY: bool = true;

    fn table(_kind: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn reference_domain(m: &NeoGeoMachine) -> DomainId {
        m.config.board.domain()
    }

    fn scalar_seed(m: &NeoGeoMachine) -> NeoGeoScalars {
        m.scalars()
    }

    fn run<X: Exec>(m: &mut NeoGeoMachine, exec: &mut Execution<'_, X>, from: u64) {
        let target = Time {
            domain: m.config.board.domain(),
            edge: exec.target(),
        };
        Self::run_interval(m, exec, from, target).expect("NeoGeo runs cannot fault");
    }

    fn run_interval<X: Exec>(
        m: &mut NeoGeoMachine,
        exec: &mut Execution<'_, X>,
        mut from: u64,
        _target: Time,
    ) -> Result<(), (Time, RunFault)> {
        let mut deadlines = m.deadlines(from);
        while from < exec.target() {
            debug_assert_eq!(deadlines, m.deadlines(from));
            let at = m.next_with(deadlines);
            exec.check_frontier(at);
            if at >= exec.target() {
                break;
            }
            exec.verify_cut(at);
            m.step_devices(exec, at);
            deadlines = m.deadlines(at + 1);
            from = at + 1;
        }
        // A provisional debugger pass may have executed the stop tick; its
        // replay integrates only to the retained exclusive cut.
        let cut = exec.stop_at().min(exec.target());
        if m.audio.mixer.at() <= cut {
            let _scope = exec.policy().hooks().scope(Stage::NgcdMix);
            m.audio.advance_to(cut);
        }
        Ok(())
    }
}

impl NeoGeoMachine {
    fn grid(&self) -> NeoGeoTimebase {
        self.config.grid()
    }

    fn time(&self, edge: u64) -> Time {
        Time {
            domain: self.config.board.domain(),
            edge,
        }
    }

    fn next(&self, from: u64) -> u64 {
        self.next_with(self.deadlines(from))
    }

    fn next_with(&self, deadlines: Deadlines) -> u64 {
        self.next_main()
            .min(self.next_sound())
            .min(self.next_event(deadlines))
    }

    fn next_event(&self, deadlines: Deadlines) -> u64 {
        // A grant posted inside a batch is read live, not from the cache.
        let [main, sound] = &self.controls.records;
        deadlines
            .next()
            .min(main.pending_effect().unwrap_or(u64::MAX))
            .min(sound.pending_effect().unwrap_or(u64::MAX))
    }

    fn deadlines(&self, from: u64) -> Deadlines {
        let [main, sound] = &self.controls.records;
        let board = self
            .controls
            .regs
            .watchdog
            .due()
            .min(self.host[0].map_or(u64::MAX, |event| event.at))
            .min(main.pending_effect().unwrap_or(u64::MAX))
            .min(sound.pending_effect().unwrap_or(u64::MAX));
        Deadlines {
            board,
            video: self.memory.video.next(from),
            audio: self.audio.next(),
        }
    }

    fn next_main(&self) -> u64 {
        next_cpu(self.main.now(), &self.controls.records[0])
    }

    fn next_sound(&self) -> u64 {
        next_cpu(self.sound.now(), &self.controls.records[1])
    }

    fn sound_inputs(&self, at: u64) -> Z80Inputs {
        let nmi = self.controls.regs.link.nmi(at);
        Z80Inputs {
            nmi: Received {
                level: u8::from(nmi.level),
                edge_id: nmi.edge_id,
                ..Received::default()
            },
            int: Received {
                level: u8::from(self.audio.chip.irq()),
                ..Received::default()
            },
            ..Z80Inputs::default()
        }
    }

    /// One tick, in the ADR-0021 order: host changes, the watchdog, the LSPC
    /// and the YM2610 with the 48 kHz visit, the 68000 effect, the Z80 effect,
    /// the interrupt level, then both CPUs.
    fn step_devices<X: Exec>(&mut self, exec: &mut Execution<'_, X>, at: u64) {
        let board = self.config.board;
        let main_inputs = Inputs {
            ipl: self
                .controls
                .ipl
                .sample(&self.grid(), &ipl_receiver(board), at),
            ..Inputs::default()
        };
        let sound_inputs = self.sound_inputs(at);

        let mut reset_occurred = self.apply_host(exec, at);
        // An expiry wins over a coincident kick: the kick is a 68000 effect, later.
        if self.controls.regs.watchdog.expires(at) {
            if self.hold_68000 {
                self.controls.regs.watchdog.kick(board.grid(), at);
            } else {
                self.reset(exec, NeoResetCause::Watchdog, at);
                reset_occurred = true;
            }
        }
        let hooks = exec.policy().hooks();
        self.video_events(exec, at, hooks);
        self.audio_service(exec, at, hooks);

        // A Z80 fetch already granted sees the ROM source from before this
        // tick's 68000 effect (ADR-0021 Q5 and slot-switch rows). Grants that
        // start afterwards read the latch and override as the write left them.
        let rom_source = self.controls.z80_rom_from_cartridge(board);
        let slot_before = self.controls.displays.active_slot();
        self.effect(exec, MAIN, at);
        if self.controls.displays.active_slot() != slot_before {
            // Slot switch reset the Z80, YM2610, link and cancelled any strobe.
            exec.sound_reset(at, false);
            exec.forget_announcements(SOUND);
        }
        self.effect_with(exec, SOUND, at, rom_source);

        let level = self.controls.regs.irq.level();
        let changed = level != self.controls.ipl.level;
        if changed {
            self.controls
                .ipl
                .drive(&self.grid(), &ipl_receiver(board), level, self.time(at));
        }
        if changed || ((at == 0 || reset_occurred) && level != 0) {
            Self::telemetry_ipl(exec, level, self.controls.regs.irq.flops(), at);
        }
        // Deadlines after this tick. The one being serviced has moved on,
        // so the CPU window is the open interval up to the next one.
        let until = if batched::<X>() {
            self.deadlines(at + 1).next().min(exec.target())
        } else {
            at + 1
        };
        let main_until = if main_inputs.ipl.level == self.controls.ipl.level {
            until
        } else {
            at + 1
        };
        self.run_main(exec, at, main_inputs, main_until);
        let sound_now = self.sound_inputs(at + 1);
        let sound_until = if !batched::<X>()
            || sound_inputs.nmi != sound_now.nmi
            || sound_inputs.int.level != sound_now.int.level
        {
            at + 1
        } else {
            // The 68000 may have posted a shared strobe (including `380021`) inside this window.
            main_until.min(self.next_main()).min(
                self.controls.records[0]
                    .pending_effect()
                    .unwrap_or(u64::MAX),
            )
        };
        self.run_sound(exec, at, sound_inputs, sound_until);
    }

    fn park_main_if_idle(&mut self, grid: NeoGeoTimebase, target: u64) -> bool {
        if self.controls.records[0].phase() != RecordPhase::Idle
            || self.main.now() != self.main.skipped_now(self.main.now())
        {
            return false;
        }
        let period = u64::from(grid.m68000().get());
        if self.main.now() < target {
            let mut clocks = (target - self.main.now()).div_ceil(period);
            while clocks != 0 {
                let chunk = u32::try_from(clocks).unwrap_or(u32::MAX);
                self.main.delay_execution(chunk);
                clocks -= u64::from(chunk);
            }
        }
        true
    }

    fn run_main<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        at: u64,
        inputs: Inputs,
        until: u64,
    ) {
        let grid = self.config.board.grid();
        let target = until.min(exec.target());
        if self.hold_68000 {
            if self.controls.records[0].phase() == RecordPhase::Posted {
                return;
            }
            if self.park_main_if_idle(grid, target) {
                return;
            }
        }
        let steps = if until == at + 1 || self.hold_68000 {
            1
        } else {
            exec.steps()
        };
        while at < exec.target() && (at..until).contains(&self.next_main()) {
            // A later phase reuses the input image only while the pin is stable.
            debug_assert!(
                self.main.now() == at
                    || inputs.ipl
                        == self.controls.ipl.sample(
                            &grid,
                            &ipl_receiver(self.config.board),
                            self.main.now(),
                        )
            );
            let _scope = exec.policy().hooks().scope(Stage::M68000);
            let mut bus = bus::Port::new(
                exec,
                until,
                condition::Peer::Sound(&self.sound, self.audio.chip.chip()),
                grid,
                &mut self.controls,
                &mut self.memory,
                &self.config,
            );
            let stop = self.main.run(&mut bus, &inputs, Limit { until, steps });
            if stop == Stop::Dormant {
                self.main
                    .skip_to(later(self.main.now(), u64::from(grid.m68000().get())));
            }
            if self.hold_68000 && self.park_main_if_idle(grid, target) {
                break;
            }
            // One `run` owns the whole window. `steps` is 1 only for a
            // single tick; a batch asks the CPU to walk up to `until` itself.
            if stop != Stop::Bound || steps != 1 {
                break;
            }
        }
    }

    fn run_sound<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        at: u64,
        inputs: Z80Inputs,
        until: u64,
    ) {
        let grid = self.config.board.grid();
        let steps = if until == at + 1 { 1 } else { exec.steps() };
        while at < exec.target() && (at..until).contains(&self.next_sound()) {
            debug_assert!(self.sound.now() == at || inputs == self.sound_inputs(self.sound.now()));
            let _scope = exec.policy().hooks().scope(Stage::Z80);
            let mut bus = bus::Port::new(
                exec,
                until,
                condition::Peer::Main(&self.main, self.audio.chip.chip()),
                grid,
                &mut self.controls,
                &mut self.memory,
                &self.config,
            );
            let stop = self.sound.run(&mut bus, &inputs, Limit { until, steps });
            if stop == Stop::Dormant && self.sound.now() == at {
                let t_states = if self.sound.busack() { 1 } else { 4 };
                self.sound
                    .skip_to(later(at, t_states * u64::from(grid.z80().get())));
            }
            // One `run` owns the whole window, as on the 68000.
            if stop != Stop::Bound || steps != 1 {
                break;
            }
        }
    }

    fn video_events<X: Exec>(&mut self, exec: &mut Execution<'_, X>, at: u64, hooks: impl Hooks) {
        if at != self.memory.video.next(at) {
            return;
        }
        let events = {
            let fetch = memory::fetch(&self.config, &self.controls);
            let events = self.memory.video.service_with_scopes(
                at,
                &fetch,
                || hooks.scope(Stage::LspcTiming),
                || {
                    hooks.work(Stage::LspcRender, 1);
                    hooks.scope(Stage::LspcRender)
                },
            );
            if X::OBSERVED {
                let board_fix = !self
                    .controls
                    .regs
                    .latch
                    .cartridge_source(self.config.board.has_system_pair());
                crate::neo_video::observe(
                    exec,
                    at,
                    &self.memory.video,
                    &fetch,
                    Some(self.controls.active_slot()),
                    board_fix,
                );
            }
            events
        };
        if events.timer {
            self.controls.regs.irq.raster();
        }
        if events.vblank {
            self.controls.regs.irq.vblank();
        }
    }

    fn audio_service<X: Exec>(&mut self, exec: &mut Execution<'_, X>, at: u64, hooks: impl Hooks) {
        let board = self.config.board;
        let empty = [];
        let active = self.controls.displays.active_slot();
        let regions = self.config.active_cartridge(active).map_or(
            top_cart::neogeo::pcm_buses::PcmRegions { a: &empty, b: None },
            |c| c.pcm(),
        );
        let bus = pcm::CartridgePcm(regions);
        if exec.wants_neo_pcm() && at == self.audio.chip.next() {
            let mut tap = PcmTap::new(&bus);
            self.audio.service(at, board.ym_clock(), &mut tap, hooks);
            tap.report(exec, at, |b, address| {
                // A shared cartridge answers bus B from the A store.
                let (memory, bytes) = match regions.b {
                    Some(own) if b => (NeoGeoDebugMemory::AdpcmB, own),
                    _ => (NeoGeoDebugMemory::AdpcmA, regions.a),
                };
                if (address as usize) < bytes.len() {
                    memory.cycle_store(active)
                } else {
                    None
                }
            });
        } else {
            self.audio.service(at, board.ym_clock(), &bus, hooks);
        }
    }

    fn apply_host<X: Exec>(&mut self, exec: &mut Execution<'_, X>, at: u64) -> bool {
        let mut reset = false;
        let count = self
            .host
            .iter()
            .take_while(|entry| entry.is_some_and(|event| event.at == at))
            .count();
        for index in 0..count {
            let event = self.host[index].take().expect("due host event");
            let controls = &mut self.controls;
            match event.source {
                InputSource::Reset => {
                    self.reset(exec, NeoResetCause::Host, at);
                    reset = true;
                }
                InputSource::CardInserted => controls.card.set_inserted(event.data != 0),
                InputSource::CardWriteProtect => {
                    controls.card.set_write_protected(event.data != 0);
                }
                InputSource::VlinerPanel => {
                    for i in 0..usize::from(self.config.slot_count) {
                        if self.config.cart_ram_profile_at(i).has_vliner_io() {
                            controls.slots[i].vliner_io.set_panel(event.data);
                        }
                    }
                }
                _ => {
                    let set =
                        event.set_control(&mut controls.regs.inputs, &mut controls.peripherals);
                    debug_assert!(set, "a change of the controls");
                }
            }
            let mut payload = [0; 16];
            payload[0] = event.data;
            exec.event(
                MAIN,
                &Event::HostInput {
                    at,
                    port: event.source as u8,
                    payload,
                    order: u8::try_from(index).unwrap(),
                },
            );
        }
        self.host.rotate_left(count);
        reset
    }

    /// A host reset or a watchdog expiry (ADR-0021 tie step 1, SYS 13 and 14).
    fn reset<X: Exec>(&mut self, exec: &mut Execution<'_, X>, cause: NeoResetCause, at: u64) {
        Self::telemetry_reset(exec, cause, at);
        self.hold_68000 = false;
        self.reset_comm(at);
        let board = self.config.board;
        let grid = board.grid();
        self.audio.silence_chip(at);
        let ym = grid.ym();
        let origin = at.div_ceil(ym).saturating_mul(ym);
        self.audio.chip = top_opnb::CartOpnb::power_on_with(board.ym_clock(), origin);
        self.controls.reset(at, self.config.cabinet.fit);
        self.memory.video.reset(at);
        self.memory.video.enable_video(true);
        self.memory
            .video
            .set_shadow(self.controls.regs.latch.shadow());
        self.memory
            .video
            .select_bank(self.controls.regs.latch.palette_bank());
        self.main = M68000::power_on(
            self.config.main_cpu(),
            crate::cpu_identity::initial_main(),
            grid.align_up(&main_clock(board), self.time(at)),
        );
        self.sound = Z80::new(
            self.config.sound_cpu(),
            top_z80::Registers::power_on(),
            grid.align_up(&sound_clock(board), self.time(at)),
        );
        exec.forget_announcements(MAIN);
        exec.forget_announcements(SOUND);
        if X::OBSERVED {
            for master in [MAIN, SOUND] {
                exec.probe(&ProbeEvent::Accept {
                    master,
                    kind: InputKind::Reset,
                    at,
                });
            }
        }
    }
}

fn controller_fits(
    board: Board,
    variant: Option<BoardVariant>,
    controller: ControllerKind,
) -> bool {
    if controller == ControllerKind::Standard {
        return true;
    }
    if board != Board::Mvs {
        return false;
    }
    match variant {
        None => true,
        Some(v) => {
            if controller.requires_8pin_header() && !v.spec().header_8pin() {
                return false;
            }
            if controller.requires_mahjong_port() && v.spec().mahjong_ports == 0 {
                return false;
            }
            true
        }
    }
}

fn next_cpu(now: u64, record: &top_bus::Transaction) -> u64 {
    if record.phase() == RecordPhase::Granted && record.timing().end.is_none() {
        u64::MAX
    } else {
        now
    }
}

fn later(at: u64, ticks: u64) -> u64 {
    // MAX is an exclusive terminal bound. An unrepresentable event is never due.
    at.saturating_add(ticks)
}

fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// Why a Neo Geo machine cannot be built.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BootError {
    /// The firmware set does not fit the board.
    Firmware(FirmwareError),
    /// A region of the cartridge has a size no board can map.
    Cartridge,
    /// The cabinet boot inputs do not fit the board: a backup image that is
    /// not 64 KiB, a chip state that is not valid at tick zero, or any input on the AES.
    Cabinet,
    /// The memory-card boot image is not 2 KiB (`board::MEMCARD_BYTES`), or a
    /// card was supplied for a board variant without a card slot.
    Card,
    /// The cartridge battery RAM boot image does not fit the cartridge profile
    /// (present without `CartRamProfile`, or wrong byte length).
    CartRam,
    /// The requested board variant lacks required hardware information.
    VariantUnavailable(BoardVariant),
    /// The supplied cabinet wiring does not match the selected board variant.
    VariantMismatch,
    /// More cartridges or cartridge-RAM boot inputs were supplied than the board has slots.
    SlotCount,
    /// The requested controller peripheral does not fit this board or variant
    /// (S-NG-MVS quirks 16–19).
    Controller,
    State(StateError),
}

impl core::fmt::Display for BootError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Firmware(err) => write!(f, "firmware incompatible with board: {err:?}"),
            Self::Cartridge => f.write_str("cartridge region size exceeds board map"),
            Self::Cabinet => f.write_str("cabinet boot inputs do not fit board"),
            Self::Card => f.write_str("memory card invalid or board has no card slot"),
            Self::CartRam => f.write_str("cartridge battery RAM boot input does not fit profile"),
            Self::VariantUnavailable(variant) => {
                let reason = variant
                    .unavailable_reason()
                    .unwrap_or("variant unavailable");
                write!(f, "board variant {variant} is unavailable: {reason}")
            }
            Self::VariantMismatch => {
                f.write_str("cabinet connector fit does not match selected board variant")
            }
            Self::SlotCount => f.write_str("cartridge count exceeds board slot count"),
            Self::Controller => {
                f.write_str("controller wiring does not fit selected board or variant")
            }
            Self::State(err) => write!(f, "state layout error: {err:?}"),
        }
    }
}

impl From<StateError> for BootError {
    fn from(error: StateError) -> Self {
        Self::State(error)
    }
}

impl From<FirmwareError> for BootError {
    fn from(error: FirmwareError) -> Self {
        Self::Firmware(error)
    }
}

impl NeoGeo {
    /// Boot one board with its firmware and an optional cartridge, at tick zero.
    ///
    /// The cartridge regions are normalized (S-NG-CART layout). An absent
    /// cartridge reads all ones from P, which the BIOS reports as an empty
    /// slot.
    ///
    /// # Errors
    /// [`BootError`] when a region is too large for its bus or the state layout fails.
    pub fn boot(
        board: Board,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, BootError> {
        Self::boot_cabinet(
            board,
            firmware,
            cartridge,
            &CabinetBoot::default(),
            instance,
        )
    }

    /// Boot one board with the boot inputs of its cabinet (plan D8). The AES
    /// has no cabinet: it accepts only [`CabinetBoot::default`].
    ///
    /// # Errors
    /// [`BootError`] when a region is too large for its bus, the cabinet inputs
    /// do not fit the board or the state layout fails.
    pub fn boot_cabinet(
        board: Board,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        cabinet: &CabinetBoot,
        instance: NonZeroU64,
    ) -> Result<System<Self>, BootError> {
        Self::boot_with(
            board,
            firmware,
            cartridge,
            cabinet,
            &CardBoot::default(),
            instance,
        )
    }

    /// Boot one board with cabinet and memory-card boot inputs (plan D8). The
    /// memory card serves both AES and MVS; the AES accepts only
    /// [`CabinetBoot::default`] for the cabinet.
    ///
    /// # Errors
    /// [`BootError`] when a region is too large for its bus, the cabinet or
    /// card boot inputs do not fit the board, or the state layout fails.
    pub fn boot_with(
        board: Board,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        cabinet: &CabinetBoot,
        card: &CardBoot,
        instance: NonZeroU64,
    ) -> Result<System<Self>, BootError> {
        Self::boot_with_cart_ram(
            board,
            firmware,
            cartridge,
            cabinet,
            card,
            &CartRamBoot::default(),
            instance,
        )
    }

    /// Boot an explicit [`BoardVariant`] row (I-NG-VARIANTS, #929).
    ///
    /// # Errors
    /// Returns [`BootError::VariantUnavailable`] for unavailable rows,
    /// [`BootError::VariantMismatch`] if the cabinet
    /// wiring disagrees with the variant, or [`BootError::Card`] if a card is
    /// supplied for a board without a card slot.
    pub fn boot_variant(
        variant: BoardVariant,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        cabinet: &CabinetBoot,
        card: &CardBoot,
        instance: NonZeroU64,
    ) -> Result<System<Self>, BootError> {
        Self::boot_variant_with_controller(
            variant,
            ControllerKind::Standard,
            firmware,
            cartridge,
            cabinet,
            card,
            instance,
        )
    }

    /// Boot an explicit [`BoardVariant`] row with a specific MVS controller
    /// wiring (I-NG-PAD2, #931).
    ///
    /// # Errors
    /// Same as [`Self::boot_variant`], plus [`BootError::Controller`]
    /// when the peripheral requires an MVS connector that this board or variant
    /// does not fit.
    #[allow(clippy::too_many_arguments)]
    pub fn boot_variant_with_controller(
        variant: BoardVariant,
        controller: ControllerKind,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        cabinet: &CabinetBoot,
        card: &CardBoot,
        instance: NonZeroU64,
    ) -> Result<System<Self>, BootError> {
        if !variant.is_available() {
            return Err(BootError::VariantUnavailable(variant));
        }
        let board = variant.board();
        if board == Board::Mvs && cabinet.fit != variant.fit() {
            return Err(BootError::VariantMismatch);
        }
        if !variant.has_card_slot() && (card.inserted || card.image.is_some()) {
            return Err(BootError::Card);
        }
        if !controller_fits(board, Some(variant), controller) {
            return Err(BootError::Controller);
        }
        let mut cartridges: [Option<Cartridge>; memory::MAX_SLOTS] = core::array::from_fn(|_| None);
        cartridges[0] = cartridge;
        let cart_rams: [CartRamBoot; memory::MAX_SLOTS] =
            core::array::from_fn(|_| CartRamBoot::default());
        Self::assemble(
            Some(variant),
            board,
            variant.spec().tv,
            variant.spec().slots,
            controller,
            firmware,
            cartridges,
            cabinet,
            card,
            &cart_rams,
            instance,
        )
    }

    /// Boot an explicit [`BoardVariant`] with up to 6 cartridge slots
    /// (I-NG-SLOTS1, #927). Empty slots are `None`. `cart_rams[i]` holds the
    /// optional battery-RAM boot image for slot `i`.
    ///
    /// # Errors
    /// Returns [`BootError::VariantUnavailable`] for unavailable rows,
    /// [`BootError::VariantMismatch`] if the cabinet wiring disagrees with the
    /// variant, [`BootError::SlotCount`] if more cartridges or RAM images are
    /// supplied than the board has slots, or [`BootError::Card`] if a card is
    /// supplied for a board without a card slot.
    pub fn boot_slots(
        variant: BoardVariant,
        firmware: Firmware,
        cartridges: &[Option<Cartridge>],
        cabinet: &CabinetBoot,
        card: &CardBoot,
        cart_rams: &[CartRamBoot],
        instance: NonZeroU64,
    ) -> Result<System<Self>, BootError> {
        if !variant.is_available() {
            return Err(BootError::VariantUnavailable(variant));
        }
        let slot_count = variant.spec().slots;
        if cartridges.len() > usize::from(slot_count) || cart_rams.len() > usize::from(slot_count) {
            return Err(BootError::SlotCount);
        }
        let board = variant.board();
        if board == Board::Mvs && cabinet.fit != variant.fit() {
            return Err(BootError::VariantMismatch);
        }
        if !variant.has_card_slot() && (card.inserted || card.image.is_some()) {
            return Err(BootError::Card);
        }
        let mut slots: [Option<Cartridge>; memory::MAX_SLOTS] = core::array::from_fn(|_| None);
        for (dst, src) in slots.iter_mut().zip(cartridges.iter()) {
            dst.clone_from(src);
        }
        let mut rams: [CartRamBoot; memory::MAX_SLOTS] =
            core::array::from_fn(|_| CartRamBoot::default());
        for (dst, src) in rams.iter_mut().zip(cart_rams.iter()) {
            dst.clone_from(src);
        }
        Self::assemble(
            Some(variant),
            board,
            variant.spec().tv,
            slot_count,
            ControllerKind::Standard,
            firmware,
            slots,
            cabinet,
            card,
            &rams,
            instance,
        )
    }

    /// Boot one board with cabinet, memory-card and cartridge battery RAM boot
    /// inputs (plan D8, S-NG-PROT R6). Plain cartridges accept only
    /// [`CartRamBoot::default`].
    ///
    /// # Errors
    /// [`BootError`] when a region is too large for its bus, any boot input
    /// does not fit the board or cartridge profile, or the state layout fails.
    pub fn boot_with_cart_ram(
        board: Board,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        cabinet: &CabinetBoot,
        card: &CardBoot,
        cart_ram: &CartRamBoot,
        instance: NonZeroU64,
    ) -> Result<System<Self>, BootError> {
        let mut cartridges: [Option<Cartridge>; memory::MAX_SLOTS] = core::array::from_fn(|_| None);
        cartridges[0] = cartridge;
        let mut cart_rams: [CartRamBoot; memory::MAX_SLOTS] =
            core::array::from_fn(|_| CartRamBoot::default());
        cart_rams[0] = cart_ram.clone();
        Self::assemble(
            None,
            board,
            TvStandard::Ntsc,
            1,
            ControllerKind::Standard,
            firmware,
            cartridges,
            cabinet,
            card,
            &cart_rams,
            instance,
        )
    }

    /// Boot one board with an explicit MVS controller wiring (I-NG-PAD2, #931).
    /// Unvarianted MVS accepts any special peripheral for hardware mux tests;
    /// AES accepts only [`ControllerKind::Standard`].
    ///
    /// # Errors
    /// Same as [`Self::boot_with_cart_ram`], plus [`BootError::Controller`]
    /// if a special peripheral is requested on the AES.
    #[allow(clippy::too_many_arguments)]
    pub fn boot_with_controller(
        board: Board,
        controller: ControllerKind,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        cabinet: &CabinetBoot,
        card: &CardBoot,
        instance: NonZeroU64,
    ) -> Result<System<Self>, BootError> {
        if !controller_fits(board, None, controller) {
            return Err(BootError::Controller);
        }
        let mut cartridges: [Option<Cartridge>; memory::MAX_SLOTS] = core::array::from_fn(|_| None);
        cartridges[0] = cartridge;
        let cart_rams: [CartRamBoot; memory::MAX_SLOTS] =
            core::array::from_fn(|_| CartRamBoot::default());
        Self::assemble(
            None,
            board,
            TvStandard::Ntsc,
            1,
            controller,
            firmware,
            cartridges,
            cabinet,
            card,
            &cart_rams,
            instance,
        )
    }

    /// Boot one board with an explicit broadcast timing standard (`top-lspc` §9.7).
    ///
    /// This path leaves the variant unspecified. Use [`Self::boot_variant`]
    /// for the identity and wiring of an explicit board such as [`BoardVariant::AesPal`].
    ///
    /// # Errors
    /// [`BootError::VariantMismatch`] for PAL MVS, or the same errors as
    /// [`Self::boot_with`].
    #[allow(clippy::too_many_arguments)]
    pub fn boot_with_tv(
        board: Board,
        tv: TvStandard,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        cabinet: &CabinetBoot,
        card: &CardBoot,
        instance: NonZeroU64,
    ) -> Result<System<Self>, BootError> {
        if board == Board::Mvs && tv == TvStandard::Pal {
            return Err(BootError::VariantMismatch);
        }
        let mut cartridges: [Option<Cartridge>; memory::MAX_SLOTS] = core::array::from_fn(|_| None);
        cartridges[0] = cartridge;
        let cart_rams: [CartRamBoot; memory::MAX_SLOTS] =
            core::array::from_fn(|_| CartRamBoot::default());
        Self::assemble(
            None,
            board,
            tv,
            1,
            ControllerKind::Standard,
            firmware,
            cartridges,
            cabinet,
            card,
            &cart_rams,
            instance,
        )
    }

    /// Boot the machine that `wiring` names, with the cartridge and the battery
    /// RAM image of each slot. The other constructors each fix some of this.
    ///
    /// # Errors
    /// Same as [`Self::boot_slots`] and [`Self::boot_variant_with_controller`],
    /// and [`BootError::VariantMismatch`] for a wiring that contradicts itself.
    pub fn boot_wired(
        wiring: Wiring,
        firmware: Firmware,
        cartridges: Vec<Option<Cartridge>>,
        cabinet: &CabinetBoot,
        card: &CardBoot,
        cart_rams: &[CartRamBoot],
        instance: NonZeroU64,
    ) -> Result<System<Self>, BootError> {
        let Wiring {
            board,
            variant,
            tv,
            controller,
        } = wiring;
        let mut slot_count = 1;
        if let Some(variant) = variant {
            if !variant.is_available() {
                return Err(BootError::VariantUnavailable(variant));
            }
            if variant.board() != board
                || variant.spec().tv != tv
                || (board == Board::Mvs && cabinet.fit != variant.fit())
            {
                return Err(BootError::VariantMismatch);
            }
            if !variant.has_card_slot() && (card.inserted || card.image.is_some()) {
                return Err(BootError::Card);
            }
            slot_count = variant.spec().slots;
        } else if board == Board::Mvs && tv == TvStandard::Pal {
            return Err(BootError::VariantMismatch);
        }
        if !controller_fits(board, variant, controller) {
            return Err(BootError::Controller);
        }
        if cartridges.len() > usize::from(slot_count) || cart_rams.len() > usize::from(slot_count) {
            return Err(BootError::SlotCount);
        }
        let mut cartridges = cartridges.into_iter();
        let slots = core::array::from_fn(|_| cartridges.next().flatten());
        let rams = core::array::from_fn(|slot| cart_rams.get(slot).cloned().unwrap_or_default());
        Self::assemble(
            variant, board, tv, slot_count, controller, firmware, slots, cabinet, card, &rams,
            instance,
        )
    }

    #[allow(clippy::too_many_arguments)] // Combines variant, multi-slot, controller and cart-RAM boot inputs.
    #[allow(clippy::too_many_lines)] // Validate one boot configuration before constructing the machine.
    fn assemble(
        variant: Option<BoardVariant>,
        board: Board,
        tv: TvStandard,
        slot_count: u8,
        controller: ControllerKind,
        firmware: Firmware,
        cartridges: [Option<Cartridge>; memory::MAX_SLOTS],
        cabinet: &CabinetBoot,
        card: &CardBoot,
        cart_rams: &[CartRamBoot; memory::MAX_SLOTS],
        instance: NonZeroU64,
    ) -> Result<System<Self>, BootError> {
        let cabinet_config = CabinetConfig::resolve(board, cabinet)?;
        let card_config = CardConfig::resolve(card)?;
        let cart_ram_profiles: [CartRamProfile; memory::MAX_SLOTS] = core::array::from_fn(|i| {
            cartridges[i]
                .as_ref()
                .map_or(CartRamProfile::None, |c| c.cart_ram)
        });
        let mut cart_ram_digests = [[0u8; 32]; memory::MAX_SLOTS];
        for i in 0..memory::MAX_SLOTS {
            cart_ram_digests[i] =
                CartRamConfig::resolve(cart_ram_profiles[i], &cart_rams[i])?.image_digest;
        }
        let grid = board.grid();
        let firmware_digest = [
            Some(firmware.bios()),
            firmware.sm1(),
            firmware.sfix(),
            Some(firmware.l0()),
        ]
        .map(|role| role.map_or([0; 32], digest));
        let region_digests: [[[u8; 32]; 6]; memory::MAX_SLOTS] = core::array::from_fn(|i| {
            cartridges[i].as_ref().map_or([[0; 32]; 6], |c| {
                [
                    Some(&*c.p),
                    Some(&*c.s),
                    Some(&*c.m1),
                    Some(&*c.va),
                    c.vb.as_deref(),
                    Some(&*c.c),
                ]
                .map(|region| region.map_or([0; 32], digest))
            })
        });
        let slot0 = cartridges[0].as_ref();
        let mut fingerprint = Sha256::new();
        fingerprint.update(b"NeoGeo cartridge board v1, tie policy 1");
        fingerprint.update([board as u8, TIE_REVISION]);
        fingerprint.update(top_opnb::CartOpnb::VERSION.to_le_bytes());
        fingerprint.update(top_audio::NeoGeoMixer::VERSION.to_le_bytes());
        fingerprint.update(u8::from(slot0.is_some()).to_le_bytes());
        fingerprint.update(cabinet_config.identity(board));
        for digest in firmware_digest.iter().chain(&region_digests[0]) {
            fingerprint.update(digest);
        }
        // The recipe's fix bank type changes what the LSPC draws. A plain map
        // adds nothing, so every identity written before the type existed holds.
        if let Some(c) = slot0.filter(|c| c.fix_bank != FixBank::None) {
            fingerprint.update([b'F', c.fix_bank as u8]);
        }
        // The cartridge link profile changes whether `$200000`/`$200001` answers
        // as the multi-play link window. Plain cartridges add nothing.
        if let Some(c) = slot0.filter(|c| c.link != LinkProfile::None) {
            fingerprint.update([b'L', c.link as u8]);
        }
        // The recipe's runtime protection device (and HACK-0028 policy for
        // Metal Slug X) changes bus behaviour and state validation.
        if let Some(c) = slot0.filter(|c| c.protection != ProtectionKind::None) {
            fingerprint.update([b'P', c.protection as u8]);
            if c.protection == ProtectionKind::MslugxSerial {
                fingerprint.update([b'H', c.mslugx_workram_hack as u8]);
            }
        }
        // Cartridge battery RAM size and V-Liner I/O profile enter identity;
        // initial RAM bytes are a boot input, never identity (ADR-0021 D8).
        if let Some(c) = slot0.filter(|c| c.cart_ram != CartRamProfile::None) {
            fingerprint.update([b'R', c.cart_ram as u8]);
            fingerprint.update(
                u32::try_from(c.cart_ram.ram_bytes())
                    .unwrap_or(u32::MAX)
                    .to_le_bytes(),
            );
        }
        // Explicit board variants enter identity so distinct rows cannot cross-load.
        // Unvarianted boots add nothing, preserving earlier identities.
        if let Some(variant) = variant {
            fingerprint.update([b'V', variant as u8]);
        }
        // Multi-slot manifests seal slot count and slots 1..slot_count so distinct
        // cabinets cannot cross-load (ADR-0021 D8). Single-slot boots add nothing.
        if slot_count > 1 {
            fingerprint.update([b'M', slot_count]);
            for i in 1..usize::from(slot_count) {
                fingerprint.update([u8::from(cartridges[i].is_some())]);
                for digest in &region_digests[i] {
                    fingerprint.update(digest);
                }
                if let Some(c) = cartridges[i].as_ref() {
                    fingerprint.update([
                        c.fix_bank as u8,
                        c.link as u8,
                        c.protection as u8,
                        c.mslugx_workram_hack as u8,
                        c.cart_ram as u8,
                    ]);
                    if c.cart_ram != CartRamProfile::None {
                        fingerprint.update(
                            u32::try_from(c.cart_ram.ram_bytes())
                                .unwrap_or(u32::MAX)
                                .to_le_bytes(),
                        );
                    }
                }
            }
        }
        // Special controller wiring enters identity (ADR-0021 D8). Plain
        // standard joysticks add nothing, preserving earlier identities.
        if controller != ControllerKind::Standard {
            fingerprint.update([b'K', controller as u8]);
        }
        // Broadcast timing enters identity for PAL so NTSC and PAL states cannot
        // cross-load. NTSC adds nothing, preserving every 60 Hz golden digest.
        if tv != TvStandard::Ntsc {
            fingerprint.update([b'T', tv as u8]);
        }
        let fingerprint = {
            let mut out = [0; 16];
            out.copy_from_slice(&fingerprint.finalize()[..16]);
            out
        };
        let has_pvc: [bool; memory::MAX_SLOTS] = core::array::from_fn(|i| {
            cartridges[i]
                .as_ref()
                .is_some_and(|c| c.protection == ProtectionKind::Pvc)
        });
        let cart_ram_images: [Option<&[u8]>; memory::MAX_SLOTS] =
            core::array::from_fn(|i| cart_rams[i].image.as_deref());
        let config = NeoGeoConfig {
            board,
            tv,
            variant,
            controller,
            firmware,
            cartridges,
            slot_count,
            cabinet: cabinet_config,
            card: card_config,
            cart_ram_digests,
            firmware_digest,
            region_digests,
        };
        let mut memory = Memory::new(
            board,
            tv,
            cart_ram_profiles,
            cabinet.backup.as_deref(),
            card.image.as_deref(),
            cart_ram_images,
            has_pvc,
        );
        memory.video.enable_video(true);
        let controls = Controls::new(board, 0, &cabinet_config, &card_config);
        let mut machine = Synced::new(
            NeoGeoMachine {
                main: M68000::power_on(main_cpu(board), crate::cpu_identity::initial_main(), 0),
                sound: Z80::new(sound_cpu(board), top_z80::Registers::power_on(), 0),
                memory,
                controls,
                audio: Audio::new(board),
                host: [None; HOST_CAPACITY],
                hold_68000: false,
                comm: None,
                config,
            },
            instance,
            &MachineIdentity {
                fingerprint,
                behaviour_epoch: BEHAVIOUR_EPOCH,
                tables: TABLE.fingerprint(),
                continuations: &crate::cpu_identity::continuation_identity(),
                host_event_capacity: u16::try_from(HOST_CAPACITY)
                    .map_err(|_| StateError::Layout)?,
            },
        )?;
        machine.set_cut(Time {
            domain: grid.domain(),
            edge: 0,
        });
        Ok(System::from_synced(machine))
    }
}

/// `input` as an entry of the host queue, if `system` takes it at `at`.
fn host_change(system: &System<NeoGeo>, at: Time, input: Input) -> Result<HostChange, SubmitError> {
    let (source, data) = match input {
        Input::Reset => (InputSource::Reset, 0),
        Input::Pad { port: 0, pressed } => (InputSource::Pad1, pressed),
        Input::Pad { port: 1, pressed } => (InputSource::Pad2, pressed),
        Input::StartSelect(pressed) => (InputSource::StartSelect, pressed),
        Input::Coins(coins) => (InputSource::Coins, coins),
        Input::Service(on) => (InputSource::Service, u8::from(on)),
        Input::Test(on) => (InputSource::Test, u8::from(on)),
        Input::Dips(dips) => (InputSource::Dips, dips),
        Input::CardInserted(on) => (InputSource::CardInserted, u8::from(on)),
        Input::CardWriteProtect(on) => (InputSource::CardWriteProtect, u8::from(on)),
        Input::VlinerPanel(pressed) => (InputSource::VlinerPanel, pressed),
        Input::Pad { port: 2, pressed } => (InputSource::Pad3, pressed),
        Input::Pad { port: 3, pressed } => (InputSource::Pad4, pressed),
        Input::ExtraStarts(starts) => (InputSource::ExtraStarts, starts),
        Input::MahjongRow { row: 0, pressed } => (InputSource::MahjongRow0, pressed),
        Input::MahjongRow { row: 1, pressed } => (InputSource::MahjongRow1, pressed),
        Input::MahjongRow { row: 2, pressed } => (InputSource::MahjongRow2, pressed),
        Input::TrackballDelta { axis: 0, delta } => {
            (InputSource::TrackballX, delta.to_le_bytes()[0])
        }
        Input::TrackballDelta { axis: 1, delta } => {
            (InputSource::TrackballY, delta.to_le_bytes()[0])
        }
        Input::TrackballButtons(buttons) => (InputSource::TrackballButtons, buttons),
        Input::DialDelta { port: 0, delta } => (InputSource::Dial1, delta.to_le_bytes()[0]),
        Input::DialDelta { port: 1, delta } => (InputSource::Dial2, delta.to_le_bytes()[0]),
        Input::Pad { .. }
        | Input::MahjongRow { .. }
        | Input::TrackballDelta { .. }
        | Input::DialDelta { .. } => {
            return Err(SubmitError::Invalid);
        }
    };
    let event = HostChange {
        at: at.edge,
        source,
        data,
    };
    if at.domain != system.machine().config.board.domain()
        || !event.valid()
        || !system.machine().config.accepts(event)
        || (!system.machine().config.has_card_slot() && matches!(input, Input::CardInserted(true)))
    {
        return Err(SubmitError::Invalid);
    }
    if at.edge < system.cut().edge {
        return Err(SubmitError::Past);
    }
    Ok(event)
}

impl NeoGeoExt for System<NeoGeo> {
    fn neogeo_boot(
        board: Board,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        instance: NonZeroU64,
    ) -> Result<Self, BootError> {
        NeoGeo::boot(board, firmware, cartridge, instance)
    }

    fn neogeo_boot_cabinet(
        board: Board,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        cabinet: &CabinetBoot,
        instance: NonZeroU64,
    ) -> Result<Self, BootError> {
        NeoGeo::boot_cabinet(board, firmware, cartridge, cabinet, instance)
    }

    fn neogeo_boot_with(
        board: Board,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        cabinet: &CabinetBoot,
        card: &CardBoot,
        instance: NonZeroU64,
    ) -> Result<Self, BootError> {
        NeoGeo::boot_with(board, firmware, cartridge, cabinet, card, instance)
    }

    fn neogeo_boot_variant(
        variant: BoardVariant,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        cabinet: &CabinetBoot,
        card: &CardBoot,
        instance: NonZeroU64,
    ) -> Result<Self, BootError> {
        NeoGeo::boot_variant(variant, firmware, cartridge, cabinet, card, instance)
    }

    fn neogeo_boot_variant_with_controller(
        variant: BoardVariant,
        controller: ControllerKind,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        cabinet: &CabinetBoot,
        card: &CardBoot,
        instance: NonZeroU64,
    ) -> Result<Self, BootError> {
        NeoGeo::boot_variant_with_controller(
            variant, controller, firmware, cartridge, cabinet, card, instance,
        )
    }

    fn neogeo_boot_slots(
        variant: BoardVariant,
        firmware: Firmware,
        cartridges: &[Option<Cartridge>],
        cabinet: &CabinetBoot,
        card: &CardBoot,
        cart_rams: &[CartRamBoot],
        instance: NonZeroU64,
    ) -> Result<Self, BootError> {
        NeoGeo::boot_slots(
            variant, firmware, cartridges, cabinet, card, cart_rams, instance,
        )
    }

    fn neogeo_boot_with_cart_ram(
        board: Board,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        cabinet: &CabinetBoot,
        card: &CardBoot,
        cart_ram: &CartRamBoot,
        instance: NonZeroU64,
    ) -> Result<Self, BootError> {
        NeoGeo::boot_with_cart_ram(
            board, firmware, cartridge, cabinet, card, cart_ram, instance,
        )
    }

    fn neogeo_boot_with_controller(
        board: Board,
        controller: ControllerKind,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        cabinet: &CabinetBoot,
        card: &CardBoot,
        instance: NonZeroU64,
    ) -> Result<Self, BootError> {
        NeoGeo::boot_with_controller(
            board, controller, firmware, cartridge, cabinet, card, instance,
        )
    }

    fn neogeo_boot_with_tv(
        board: Board,
        tv: TvStandard,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        cabinet: &CabinetBoot,
        card: &CardBoot,
        instance: NonZeroU64,
    ) -> Result<Self, BootError> {
        NeoGeo::boot_with_tv(board, tv, firmware, cartridge, cabinet, card, instance)
    }

    fn neogeo_boot_wired(
        wiring: Wiring,
        firmware: Firmware,
        cartridges: Vec<Option<Cartridge>>,
        cabinet: &CabinetBoot,
        card: &CardBoot,
        cart_rams: &[CartRamBoot],
        instance: NonZeroU64,
    ) -> Result<Self, BootError> {
        NeoGeo::boot_wired(
            wiring, firmware, cartridges, cabinet, card, cart_rams, instance,
        )
    }

    fn neogeo_wiring(&self) -> Wiring {
        let config = &self.machine().config;
        Wiring {
            board: config.board,
            variant: config.variant,
            tv: config.tv,
            controller: config.controller,
        }
    }

    fn neogeo_firmware(&self) -> &Firmware {
        &self.machine().config.firmware
    }

    fn neogeo_cartridge_at(&self, slot: usize) -> Option<&Cartridge> {
        self.machine().config.cartridges.get(slot)?.as_ref()
    }

    fn neogeo_board(&self) -> Board {
        self.machine().config.board
    }

    fn neogeo_tv_standard(&self) -> TvStandard {
        self.machine().config.tv
    }

    fn neogeo_field_ticks(&self) -> u64 {
        self.machine()
            .config
            .board
            .field_ticks_for(self.machine().config.tv)
    }

    fn neogeo_field_rate(&self) -> (u32, u32) {
        self.machine()
            .config
            .board
            .field_rate_for(self.machine().config.tv)
    }

    fn neogeo_variant(&self) -> Option<BoardVariant> {
        self.machine().config.variant
    }

    fn neogeo_controller(&self) -> ControllerKind {
        self.machine().config.controller
    }

    fn neogeo_peripherals(&self) -> Peripherals {
        self.machine().controls.peripherals
    }

    fn neogeo_held_controls(&self, at: u64) -> (regs::Inputs, Peripherals) {
        let machine = self.machine();
        let mut inputs = machine.controls.regs.inputs;
        let mut peripherals = machine.controls.peripherals;
        for change in machine.host.iter().flatten().take_while(|it| it.at <= at) {
            change.set_control(&mut inputs, &mut peripherals);
        }
        (inputs, peripherals)
    }

    fn neogeo_host_room(&self) -> usize {
        let host = &self.machine().host;
        host.iter().filter(|entry| entry.is_none()).count()
    }

    fn neogeo_irrmaze_outputs(&self) -> Option<u16> {
        if matches!(self.machine().config.controller, ControllerKind::IrrMaze) {
            Some(self.machine().controls.peripherals.irrmaze_outputs())
        } else {
            None
        }
    }

    fn neogeo_state_identity(&self) -> ([u8; 16], u32, u64) {
        (
            self.state().configuration_fingerprint(),
            self.state().behaviour_epoch(),
            self.state().schema_digest(),
        )
    }

    fn neogeo_grid(&self) -> NeoGeoTimebase {
        self.machine().grid()
    }

    fn neogeo_cabinet_seal(&self) -> Option<CabinetSeal> {
        let config = &self.machine().config;
        (config.board == Board::Mvs).then_some(CabinetSeal {
            fit: config.cabinet.fit,
            dips: config.cabinet.dips,
            rtc: config.cabinet.seed,
            backup_sha256: config.cabinet.backup_digest,
        })
    }

    fn neogeo_cabinet(&self) -> Option<Cabinet> {
        (self.neogeo_board() == Board::Mvs).then_some(self.machine().controls.cabinet)
    }

    fn neogeo_rtc(&self) -> Option<Upd4990a> {
        (self.neogeo_board() == Board::Mvs).then_some(self.machine().controls.rtc)
    }

    fn neogeo_change_clock(&mut self, act: ClockAct) -> Result<(), SubmitError> {
        if self.neogeo_board() != Board::Mvs {
            return Err(SubmitError::Invalid);
        }
        let cut = self.cut().edge;
        self.access(&owner::KEY).admit_with(
            |_| SubmitError::Invalid,
            |machine| {
                machine.controls.rtc.change(act, cut);
                Ok(())
            },
        )
    }

    fn neogeo_active_slot(&self) -> u8 {
        self.machine().controls.displays.active_slot()
    }

    fn neogeo_slot_count(&self) -> u8 {
        self.machine().config.slot_count
    }

    fn neogeo_slot_displays(&self) -> slots::SlotDisplays {
        self.machine().controls.displays
    }

    fn neogeo_z80_m1_override(&self) -> bool {
        self.machine().controls.z80_m1_override
    }

    fn neogeo_cart_link(&self) -> Option<CartLink> {
        let active = self.machine().controls.active_slot();
        self.machine()
            .config
            .cart_link_active_at(active)
            .then_some(self.machine().controls.slots[active].cart_link)
    }

    fn neogeo_backup(&self) -> Option<&[u8]> {
        self.machine()
            .memory
            .backup
            .as_ref()
            .map(top_state::MemBlock::bytes)
    }

    fn neogeo_card_seal(&self) -> CardSeal {
        let card = self.machine().config.card;
        CardSeal {
            inserted: card.inserted,
            write_protected: card.write_protected,
            image_sha256: card.image_digest,
        }
    }

    fn neogeo_card(&self) -> MemoryCard {
        self.machine().controls.card
    }

    fn neogeo_bios_sha256(&self) -> [u8; 32] {
        self.machine().config.firmware_digest[0]
    }

    fn neogeo_firmware_digests(&self) -> [[u8; 32]; 4] {
        self.machine().config.firmware_digest
    }

    fn neogeo_region_digests(&self) -> [[u8; 32]; 6] {
        self.machine().config.region_digests[0]
    }

    fn neogeo_region_digests_at(&self, slot: usize) -> Option<[[u8; 32]; 6]> {
        self.machine().config.region_digests.get(slot).copied()
    }

    fn neogeo_cart_ram_profile(&self) -> CartRamProfile {
        let active = self.machine().controls.active_slot();
        self.machine().config.cart_ram_profile_at(active)
    }

    fn neogeo_cart_ram_profile_at(&self, slot: usize) -> CartRamProfile {
        self.machine().config.cart_ram_profile_at(slot)
    }

    fn neogeo_cart_ram_seal(&self) -> Option<CartRamSeal> {
        let active = self.machine().controls.active_slot();
        self.machine()
            .config
            .cart_ram_profile_at(active)
            .has_ram()
            .then_some(CartRamSeal {
                image_sha256: self.machine().config.cart_ram_digests[active],
            })
    }

    fn neogeo_cart_ram(&self) -> Option<&[u8]> {
        let active = self.machine().controls.active_slot();
        self.neogeo_cart_ram_at(active)
    }

    fn neogeo_cart_ram_at(&self, slot: usize) -> Option<&[u8]> {
        self.machine()
            .memory
            .cart_ram
            .get(slot)
            .and_then(Option::as_ref)
            .map(top_state::MemBlock::bytes)
    }

    fn neogeo_vliner_io(&self) -> Option<VlinerIo> {
        let active = self.machine().controls.active_slot();
        self.machine()
            .config
            .cart_ram_profile_at(active)
            .has_vliner_io()
            .then_some(self.machine().controls.slots[active].vliner_io)
    }

    fn neogeo_replace_card(&mut self, image: &[u8; board::MEMCARD_BYTES], write_protected: bool) {
        // The host may swap the card in any state, so debugger history is kept.
        self.access(&owner::KEY).drive(|machine| {
            assert!(machine.memory.card.write(0, image));
            machine.controls.card.set_write_protected(write_protected);
        });
    }

    fn neogeo_card_bytes(&self) -> &[u8] {
        self.machine().memory.card.bytes()
    }

    fn submit_neogeo(&mut self, at: Time, input: Input) -> Result<(), SubmitError> {
        let change = host_change(self, at, input)?;
        self.access(&owner::KEY).admit_with(
            |_| SubmitError::Invalid,
            |machine| switches::insert(&mut machine.host, change).map(drop),
        )
    }

    fn neogeo_hold_switches(
        &mut self,
        at: Time,
        inputs: &[(Input, u8)],
    ) -> Result<(), SubmitError> {
        let mut host = self.machine().host;
        for &(input, mask) in inputs {
            let change = host_change(self, at, input)?;
            let controls = &self.machine().controls;
            match change.switches(&controls.regs.inputs, &controls.peripherals) {
                Some(applied) => switches::hold(&mut host, applied, change, mask)?,
                None => {
                    switches::insert(&mut host, change)?;
                }
            }
        }
        self.access(&owner::KEY).admit_with(
            |_| SubmitError::Invalid,
            |machine| {
                machine.host = host;
                Ok(())
            },
        )
    }

    fn neogeo_press_switch(
        &mut self,
        at: Time,
        switch: Input,
        ticks: u64,
    ) -> Result<bool, SubmitError> {
        let change = host_change(self, at, switch)?;
        let controls = &self.machine().controls;
        let applied = change
            .switches(&controls.regs.inputs, &controls.peripherals)
            .ok_or(SubmitError::Invalid)?;
        let release = at.edge.checked_add(ticks).filter(|&end| end != u64::MAX);
        let release = release.ok_or(SubmitError::Invalid)?;
        let mut host = self.machine().host;
        if switches::is_closed(&host, applied, change) {
            return Ok(false);
        }
        switches::press(&mut host, applied, change, release)?;
        self.access(&owner::KEY).admit_with(
            |_| SubmitError::Invalid,
            |machine| {
                machine.host = host;
                Ok(true)
            },
        )
    }

    fn neogeo_video(&self) -> Surface<'_> {
        self.machine().memory.video.surface()
    }

    fn neogeo_video_signal(&self) -> (Beam, Signal) {
        self.machine().memory.video.signal(self.cut().edge)
    }

    fn run_neogeo_with_audio<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<NeoGeoMachine>,
        audio: &mut impl top_bus::av::AudioSink,
    ) -> RunOutcome<<X::Obs as top_bus::Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        let first = self.machine().audio.mixer.index();
        self.access(&owner::KEY)
            .with_auxiliary(|machine| machine.audio.begin_capture(first));
        let outcome = self.run_until(exec, target, recovery);
        let retained = self.machine().audio.mixer.index().saturating_sub(first);
        if let Some(capture) = self
            .access(&owner::KEY)
            .with_auxiliary(|machine| machine.audio.finish_capture(retained))
            && matches!(
                outcome,
                RunOutcome::Reached(_)
                    | RunOutcome::DeviceStopped { .. }
                    | RunOutcome::MediaFault { .. }
            )
            && !capture.frames.is_empty()
        {
            audio.push(top_bus::av::PcmBatch {
                first,
                rate: top_audio::RATE,
                frames: &capture.frames,
            });
        }
        outcome
    }
}

impl NeoGeoStateExt for System<NeoGeo> {
    fn neogeo_positional_size(&self) -> usize {
        top_state::size_bound(self.state())
    }

    fn save_neogeo_positional(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<NeoGeoMachine>,
    ) -> Result<(), StateError> {
        top_state::encode(self.state(), Form::Positional, out, scratch)
    }

    fn load_neogeo_positional(
        &mut self,
        bytes: &[u8],
        scratch: &mut Scratch<NeoGeoMachine>,
    ) -> Result<(), StateError> {
        self.access(&owner::KEY).replace_state(|machine| {
            top_state::decode_checked(
                machine,
                Form::Positional,
                bytes,
                scratch,
                |scalars, config, cut| {
                    NeoGeoMachine::validate(scalars, config)?;
                    validate_cut(scalars, config, cut)
                },
            )
        })
    }

    fn neogeo_file_requirements(
        &self,
        scratch: &mut Scratch<NeoGeoMachine>,
    ) -> Result<(usize, usize), Error> {
        FileConfig::new(&self.machine().config)
            .with_identity(|identity| file::buffer_requirements(self.state(), identity, scratch))
    }

    fn save_neogeo_file(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<NeoGeoMachine>,
    ) -> Result<usize, Error> {
        FileConfig::new(&self.machine().config)
            .with_identity(|identity| file::encode(self.state(), identity, out, scratch))
    }

    fn save_neogeo_file_with_session(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<NeoGeoMachine>,
        chunks: &[file::SessionChunk<'_>],
    ) -> Result<usize, Error> {
        FileConfig::new(&self.machine().config).with_identity(|identity| {
            file::encode_with_session(self.state(), identity, out, scratch, chunks)
        })
    }

    fn load_neogeo_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<NeoGeoMachine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, Error> {
        let config = FileConfig::new(&self.machine().config);
        self.access(&owner::KEY).replace_state(|machine| {
            config.with_identity(|identity| {
                file::decode(
                    machine,
                    identity,
                    input,
                    scratch,
                    directory,
                    MediaPolicy::Require,
                )
            })
        })
    }
}
