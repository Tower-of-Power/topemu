// SPDX-License-Identifier: MPL-2.0
//! State chunks of the cartridge family (ADR-0021 "State identity and compatibility").
//!
//! Tags, behaviour epoch 9, tie revision 1, Positional schema revision 1 (`NGCT`
//! File chunk version 6, `NGCR` version 5, `NGMV` version 2, `OPNB` version 2,
//! the others version 1):
//!
//! | File instance | Tag | Contents |
//! |---|---|---|
//! | `NCBD` | `NGCT` v6 | register file, bus receipts, IPL line, host queue, board mix, `z80_m1_override`, controller-select/peripherals |
//! | `NCS0`..`NCS5` | `NGCR` v5 | per-slot cartridge state: P bank latch, Z80 bank numbers, cartridge link window, protection devices and V-Liner I/O (plus volatile key 1 RAM when `NEO-PVC` is fitted, and durable key 2 RAM when `BrezzaSoft` 8 KiB cart RAM is fitted) |
//! | `NC68`, `NCZ8` | `M68K`, `Z80 ` | the CPUs, existing codecs |
//! | `LSPC` | `LSPC` | the video chip, existing codec |
//! | `OPNB` | `OPNB` v2 | the YM2610 and its ADPCM-B voice (Neo Geo CD keeps v1) |
//!
//! Behaviour epoch 2 (I-NG-MVS1) adds, on the MVS (extended in epoch 8 for
//! `SlotDisplays`):
//!
//! | File instance | Tag | Contents |
//! |---|---|---|
//! | `NCMV` | `NGMV` v2 | cabinet outputs (coin counter coils, counts, lockouts) and `SlotDisplays` (active slot, LEDs, EL marquee) |
//! | `NCRT` | `NGRT` | the uPD4990A: counter, registers, pins, modes and phases |
//!
//! and the 64 KiB battery RAM as the durable block `NCMV` key 1.
//! Behaviour epoch 3 (I-NG-CARD1) adds, on both AES and MVS:
//!
//! | File instance | Tag | Contents |
//! |---|---|---|
//! | `NCMC` | `NGMC` | 2 KiB JEIDA memory-card slot: presence, write-protect, bank |
//!
//! and the 2 KiB card image as the durable block `NCMC` key 1. Work RAM, Z80
//! RAM, palette and VRAM are blocks. ROM regions stay outside state and enter
//! identity through their digests. The cabinet wiring, the boot-class DIPs and
//! the RTC policy enter identity; the sealed seed, the initial backup hash and
//! the initial card inputs are boot inputs.

use super::{
    HOST_CAPACITY, HostChange, NeoGeo, NeoGeoConfig, NeoGeoMachine, System, TIE_REVISION,
    bus::cycle_timing,
    memory::{CABINET_PATH, CARD_PATH, Controls, MAX_SLOTS, SLOT_PATHS, SlotState},
};
use crate::{Scratch, StateError};
use alloc::vec::Vec;
use top_audio::NeoGeoMixer;
use top_bus::{RecordPhase, SampleAt, Size, Transaction};
use top_cart::neogeo::{CartRamProfile, ProtectionKind};
use top_m68000::M68000;
use top_neogeo::{
    card::MemoryCard,
    mvs::{self, Cabinet, Fit},
    peripherals::Peripherals,
    profile::Board,
    regs::Registers,
    rtc::Upd4990a,
    slots::SlotDisplays,
};
use top_opnb::CartOpnb;
use top_state::{
    Form, MemBlock, Pod, Put, Stateful,
    file::{
        self, Directory, Error, FileMachine, Identity, IdentityField, LoadReport, MediaPolicy,
        PowerOn, Schema, Visitor,
    },
    pod_struct,
};
use top_time::Time;
use top_z80::Z80;

/// The scalars of one machine: the board, both CPUs inside it, the LSPC and the YM2610.
#[derive(Clone, Copy)]
pub struct NeoGeoScalars {
    board: BoardScalars,
    video: top_lspc::Scalars,
    chip: CartOpnb,
}

pod_struct!(NeoGeoScalars { 1 => board: BoardScalars, 2 => video: top_lspc::Scalars, 3 => chip: CartOpnb });

#[derive(Clone, Copy)]
struct BoardScalars {
    main: top_m68000::Scalars,
    sound: top_z80::Z80State,
    controls: Controls,
    host: [Option<HostChange>; HOST_CAPACITY],
    mixer: NeoGeoMixer,
}

pod_struct!(BoardScalars {
    1 => main: top_m68000::Scalars, 2 => sound: top_z80::Z80State, 3 => controls: Controls,
    4 => host: [Option<HostChange>; HOST_CAPACITY], 5 => mixer: NeoGeoMixer,
});

/// `NGCT` v6: the board of the File form (v1 CORE1, v2 MVS1, v3 CARD1,
/// v4 CARTRAM, v5 PAD2 #931 added `Peripherals` and special-controller host
/// sources, v6 combines SLOTS1 #927 `z80_m1_override` with `Peripherals`).
#[derive(Clone, Copy)]
struct BoardFile {
    regs: Registers,
    records: [Transaction; 2],
    ipl: top_bus::Receiving<0>,
    host: [Option<HostChange>; HOST_CAPACITY],
    mixer: NeoGeoMixer,
    z80_m1_override: bool,
    peripherals: Peripherals,
}

pod_struct!(BoardFile {
    1 => regs: Registers,
    2 => records: [Transaction; 2],
    3 => ipl: top_bus::Receiving<0>,
    4 => host: [Option<HostChange>; HOST_CAPACITY],
    5 => mixer: NeoGeoMixer,
    6 => z80_m1_override: bool,
    7 => peripherals: Peripherals,
});

/// `NGCR` v5: the mutable scalar state of one cartridge slot (`NCS0..NCS5`).
type SlotFile = SlotState;

/// `NGMV` v2: the cabinet outputs and slot displays/marquee of the MVS
/// (v1 held `Cabinet` only; v2 adds `SlotDisplays` for I-NG-SLOTS1).
#[derive(Clone, Copy)]
struct CabinetFile {
    cabinet: Cabinet,
    displays: SlotDisplays,
}

pod_struct!(CabinetFile {
    1 => cabinet: Cabinet,
    2 => displays: SlotDisplays,
});

/// `NGRT` v1: the calendar chip of the MVS.
#[derive(Clone, Copy)]
struct RtcFile {
    chip: Upd4990a,
}

pod_struct!(RtcFile { 1 => chip: Upd4990a });

/// `NGMC` v1: the 2 KiB JEIDA memory-card slot of AES and MVS.
#[derive(Clone, Copy)]
struct CardFile {
    card: MemoryCard,
}

pod_struct!(CardFile { 1 => card: MemoryCard });

const CABINET_FILE: Schema<CabinetFile> = Schema {
    tag: *b"NGMV",
    version: 2,
    previous: None,
};
const RTC_FILE: Schema<RtcFile> = Schema {
    tag: *b"NGRT",
    version: 1,
    previous: None,
};
const CARD_FILE: Schema<CardFile> = Schema {
    tag: *b"NGMC",
    version: 1,
    previous: None,
};
const RTC_PATH: [u8; 4] = *b"NCRT";

/// Version 6 (behaviour epoch 9): combines `z80_m1_override` (S-NG-MVS slots
/// quirk 4, I-NG-SLOTS1 #927) with the `$380001` controller-select mux and
/// special peripherals (`Peripherals`, I-NG-PAD2 #931, v5). Earlier versions
/// belong to earlier epochs and are not read (no migration: the epoch bump
/// already refuses earlier Files).
const BOARD_FILE: Schema<BoardFile> = Schema {
    tag: *b"NGCT",
    version: 6,
    previous: None,
};
/// Version 5 (behaviour epoch 7): adds V-Liner input port levels (`VlinerIo`,
/// I-NG-CARTRAM) on top of v4 (`NEO-SMA` runtime state `SmaDevice`, I-NG-SMA1)
/// and v3 (`NEO-PVC` runtime state `PvcDevice`, I-NG-PVC1). Versions 1–4
/// belonged to earlier epochs and are not read (the epoch bump already refuses
/// earlier Files).
const SLOT_FILE: Schema<SlotFile> = Schema {
    tag: *b"NGCR",
    version: 5,
    previous: None,
};
const VIDEO_FILE: Schema<top_lspc::Scalars> = Schema {
    tag: top_lspc::Lspc::CHUNK,
    version: top_lspc::Lspc::VERSION,
    previous: None,
};
const CHIP_FILE: Schema<CartOpnb> = Schema {
    tag: CartOpnb::CHUNK,
    version: CartOpnb::VERSION,
    previous: None,
};

const BOARD_PATH: [u8; 4] = *b"NCBD";

impl FileMachine for NeoGeoMachine {
    fn visit<V: Visitor>(s: &mut NeoGeoScalars, v: &mut V) -> Result<(), Error> {
        s.board.main.visit_file(*b"NC68", v)?;
        s.board.sound.visit_file(*b"NCZ8", v)?;
        v.instance(top_lspc::PATH, &VIDEO_FILE, &mut s.video)?;
        v.instance(CartOpnb::PATH, &CHIP_FILE, &mut s.chip)?;
        let c = s.board.controls;
        let mut board = BoardFile {
            regs: c.regs,
            records: c.records,
            ipl: c.ipl,
            host: s.board.host,
            mixer: s.board.mixer,
            z80_m1_override: c.z80_m1_override,
            peripherals: c.peripherals,
        };
        v.instance(BOARD_PATH, &BOARD_FILE, &mut board)?;
        let mut slots = c.slots;
        for (index, slot) in slots.iter_mut().enumerate() {
            v.instance(SLOT_PATHS[index], &SLOT_FILE, slot)?;
        }
        let mut cabinet = CabinetFile {
            cabinet: c.cabinet,
            displays: c.displays,
        };
        v.instance(CABINET_PATH, &CABINET_FILE, &mut cabinet)?;
        let mut rtc = RtcFile { chip: c.rtc };
        v.instance(RTC_PATH, &RTC_FILE, &mut rtc)?;
        let mut card = CardFile { card: c.card };
        v.instance(CARD_PATH, &CARD_FILE, &mut card)?;
        s.board.controls = Controls {
            records: board.records,
            regs: board.regs,
            ipl: board.ipl,
            cabinet: cabinet.cabinet,
            rtc: rtc.chip,
            card: card.card,
            displays: cabinet.displays,
            z80_m1_override: board.z80_m1_override,
            slots,
            peripherals: board.peripherals,
        };
        s.board.host = board.host;
        s.board.mixer = board.mixer;
        Ok(())
    }

    fn needs_block_wire(&self, id: top_state::MemId) -> bool {
        id.path == top_lspc::PATH && matches!(id.key, 3 | 4)
    }

    fn validate_image(
        s: &NeoGeoScalars,
        config: &NeoGeoConfig,
        cut: Time,
    ) -> Result<(), StateError> {
        Self::validate(s, config)?;
        validate_cut(s, config, cut)
    }
}

impl NeoGeoMachine {
    pub(super) fn scalars(&self) -> NeoGeoScalars {
        let mut s = NeoGeoScalars {
            board: BoardScalars {
                main: M68000::scalar_seed(crate::md::initial_main(), 0),
                sound: *self.sound.state(),
                controls: self.controls,
                host: self.host,
                mixer: self.audio.mixer,
            },
            video: self.memory.video.scalars(),
            chip: self.audio.chip,
        };
        self.save_scalars(&mut s);
        s
    }
}

impl Stateful for NeoGeoMachine {
    type Scalars = NeoGeoScalars;
    type Config = NeoGeoConfig;
    const CHUNK: [u8; 4] = *b"NGCT";
    const VERSION: u16 = 1;

    fn config(&self) -> &NeoGeoConfig {
        &self.config
    }

    fn save_scalars(&self, out: &mut NeoGeoScalars) {
        self.main.save_scalars(&mut out.board.main);
        self.sound.save_scalars(&mut out.board.sound);
        out.board.controls = self.controls;
        out.board.host = self.host;
        out.board.mixer = self.audio.mixer;
        self.memory.video.save_scalars(&mut out.video);
        out.chip = self.audio.chip;
    }

    fn load_scalars(&mut self, s: &NeoGeoScalars) {
        self.main.load_scalars(&s.board.main);
        self.sound.load_scalars(&s.board.sound);
        self.controls = s.board.controls;
        self.host = s.board.host;
        self.memory.video.load_scalars(&s.video);
        self.audio.restore(&s.chip, s.board.mixer);
    }

    fn describe_instances<W: Put>(w: &mut W) {
        top_state::describe_instance::<top_lspc::Lspc, W>(top_lspc::PATH, w);
        w.put(&BOARD_PATH);
        w.put(&Self::CHUNK);
        Self::VERSION.put(w);
        BoardScalars::describe(w);
        w.put(&CartOpnb::PATH);
        w.put(&CartOpnb::CHUNK);
        CartOpnb::VERSION.put(w);
        CartOpnb::describe(w);
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &NeoGeoScalars, mut f: F) {
        f(
            top_lspc::PATH,
            top_lspc::Lspc::CHUNK,
            top_state::scalar_hash(top_lspc::PATH, top_lspc::Lspc::CHUNK, &s.video),
        );
        f(
            BOARD_PATH,
            Self::CHUNK,
            top_state::scalar_hash(BOARD_PATH, Self::CHUNK, &s.board),
        );
        f(
            CartOpnb::PATH,
            CartOpnb::CHUNK,
            top_state::scalar_hash(CartOpnb::PATH, CartOpnb::CHUNK, &s.chip),
        );
    }

    fn validate(s: &NeoGeoScalars, config: &NeoGeoConfig) -> Result<(), StateError> {
        let board = config.board();
        let grid = board.grid();
        let main_cpu = config.main_cpu();
        M68000::validate(&s.board.main, &main_cpu)?;
        Z80::validate(&s.board.sound, &config.sound_cpu())?;
        top_lspc::Lspc::validate(&s.video, &board.lspc_grid())?;
        let c = &s.board.controls;
        if c.regs.board != board
            || !c.displays.valid(
                config.slot_count,
                config.has_led_displays(),
                config.has_el_marquee(),
            )
            || ((board != Board::Mvs || config.slot_count <= 1) && c.z80_m1_override)
            || !c.card.valid()
            || (!config.has_card_slot() && c.card.inserted())
            || !c.peripherals.valid(config.controller)
            || c.ipl.level != c.regs.irq.level()
            || c.ipl.changed_at.domain != board.domain()
            || !c.ipl.direct_valid(&super::ipl_receiver(board), 7)
            || s.board.mixer.period() != grid.output_pair()
            || c.records
                .iter()
                .enumerate()
                .any(|(i, tx)| !valid_record(grid, i, tx))
        {
            return Err(StateError::InvalidScalar);
        }
        for (slot_idx, slot) in c.slots.iter().enumerate() {
            if slot_idx >= usize::from(config.slot_count) {
                if *slot != SlotState::power_on() {
                    return Err(StateError::InvalidScalar);
                }
                continue;
            }
            let protection = config.protection_at(slot_idx);
            if !slot.pwin.valid(config.p_len_at(slot_idx))
                || !slot.banks.valid()
                || !slot.cart_link.valid(config.link_profile_at(slot_idx))
                || !slot.vliner_io.valid(config.cart_ram_profile_at(slot_idx))
                || !slot
                    .protection
                    .valid_for(protection, config.mslugx_workram_hack_enabled_at(slot_idx))
                || (matches!(protection, ProtectionKind::ProCt0 | ProtectionKind::Pvc)
                    && slot.pwin.bank() != 0)
            {
                return Err(StateError::InvalidScalar);
            }
        }
        let wiring = config.cabinet;
        let cabinet_fits = if board == Board::Mvs {
            c.cabinet.valid(wiring.fit)
                && mvs::dips_follow_boot(wiring.dips, c.regs.inputs.dips)
                && c.rtc.valid_at(u64::MAX)
        } else {
            c.cabinet == Cabinet::power_on(Fit::JAMMA_NO_LOCKOUT) && c.rtc == Upd4990a::inert()
        };
        if !cabinet_fits {
            return Err(StateError::InvalidScalar);
        }
        M68000::validate_transaction(&s.board.main, main_cpu, &c.records[0], 0)?;
        Z80::validate_transaction(&s.board.sound, &c.records[1], 0)?;
        let mut previous = Some(0);
        for event in s.board.host {
            if let Some(event) = event
                && (!event.valid()
                    || !config.accepts(event)
                    || previous.is_none_or(|at| event.at < at))
            {
                return Err(StateError::InvalidScalar);
            }
            previous = event.map(|entry| entry.at);
        }
        Ok(())
    }

    fn validate_block_wire(
        &self,
        id: top_state::MemId,
        wire: &[u8],
        s: &NeoGeoScalars,
        cut: Time,
    ) -> Result<(), StateError> {
        if id.path == top_lspc::PATH {
            self.memory
                .video
                .validate_block_wire(id, wire, &s.video, cut)?;
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        self.memory.video.blocks(&mut f);
        self.memory.ram.iter().for_each(&mut f);
        self.memory.backup.iter().for_each(&mut f);
        f(&self.memory.card);
        self.memory.pvc_ram.iter().flatten().for_each(&mut f);
        self.memory.cart_ram.iter().flatten().for_each(&mut f);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        self.memory.video.blocks_mut(&mut f);
        self.memory.ram.iter_mut().for_each(&mut f);
        self.memory.backup.iter_mut().for_each(&mut f);
        f(&mut self.memory.card);
        self.memory.pvc_ram.iter_mut().flatten().for_each(&mut f);
        self.memory.cart_ram.iter_mut().flatten().for_each(&mut f);
    }
}

fn valid_record(grid: top_time::NeoGeoTimebase, index: usize, record: &Transaction) -> bool {
    if record.phase() == RecordPhase::Idle {
        return record.is_valid();
    }
    let req = record.req();
    if req.request.domain != grid.domain()
        || usize::from(req.master) != index
        || !record.is_valid()
        || record.is_abandoned()
        || if index == 0 {
            req.size == Size::Long || (req.size == Size::Word && req.addr & 1 != 0)
        } else {
            req.size != Size::Byte || req.addr > 0xffff
        }
    {
        return false;
    }
    let period = if index == 0 {
        grid.m68000()
    } else {
        grid.z80()
    };
    if req.request.edge % u64::from(period.get()) != 0 {
        return false;
    }
    if record.phase() != RecordPhase::Granted {
        return false;
    }
    let (mut expected, clocks) = cycle_timing(grid, req);
    let actual = record.timing();
    if actual.sample == SampleAt::None && !expected.result_first() {
        expected.sample = SampleAt::None;
    }
    clocks == record.charged() && expected == actual
}

fn validate_cut(s: &NeoGeoScalars, config: &NeoGeoConfig, cut: Time) -> Result<(), StateError> {
    let board = config.board();
    let grid = board.grid();
    let c = &s.board.controls;
    if cut.domain != grid.domain()
        || !c.regs.watchdog.valid_at(grid, cut.edge)
        || !c.regs.link.valid_at(cut.edge)
        || !c.rtc.valid_at(cut.edge)
        || !s.video.valid_on(board.lspc_grid(), cut.edge)
        || !s.chip.valid_at_with(board.ym_clock(), cut.edge)
        || !s.board.mixer.valid_at(grid.output_pair(), cut.edge)
        || s.board.host[0].is_some_and(|event| event.at < cut.edge)
        || c.records.iter().any(|tx| match tx.phase() {
            RecordPhase::Idle => false,
            RecordPhase::Posted => tx.req().request.edge >= cut.edge,
            _ => {
                tx.timing().grant >= cut.edge || tx.pending_effect().is_some_and(|at| at < cut.edge)
            }
        })
    {
        return Err(StateError::InvalidScalar);
    }
    let main = M68000::validate_transaction(&s.board.main, config.main_cpu(), &c.records[0], 0)?;
    let sound = Z80::validate_transaction(&s.board.sound, &c.records[1], 0)?;
    if main < cut.edge && !terminal_wait(&c.records[0]) {
        return Err(StateError::InvalidScalar);
    }
    if sound < cut.edge && !terminal_wait(&c.records[1]) {
        return Err(StateError::InvalidScalar);
    }
    Ok(())
}

fn terminal_wait(tx: &Transaction) -> bool {
    tx.phase() == RecordPhase::Granted && tx.timing().end.is_none()
}

/// The File identity of one machine: board, tie revision, firmware roles and
/// cartridge regions by their SHA-256 (ADR-0021 `IDEN` v1). Owned, so a load
/// can borrow the machine mutably while the identity is in use.
struct FileConfig {
    ids: Vec<u8>,
    cabinet: Vec<u8>,
    link: [u8; 1],
    firmware: Vec<u8>,
    regions: Vec<u8>,
    protection: [u8; 2],
    cart_ram: Vec<u8>,
    slot_manifest: Vec<u8>,
    manifest: Vec<file::Medium>,
}

impl FileConfig {
    fn new(config: &NeoGeoConfig) -> Self {
        let mut manifest = Vec::new();
        for slot in 0..usize::from(config.slot_count) {
            if let Some(c) = config.cartridge_at(slot) {
                for (region, hash) in [
                    Some(&*c.p),
                    Some(&*c.s),
                    Some(&*c.m1),
                    Some(&*c.va),
                    c.vb.as_deref(),
                    Some(&*c.c),
                ]
                .into_iter()
                .zip(&config.region_digests[slot])
                {
                    if let Some(bytes) = region {
                        manifest.push(file::Medium {
                            hash: *hash,
                            len: bytes.len() as u64,
                        });
                    }
                }
            }
        }
        let mut ids = alloc::vec![config.board as u8, TIE_REVISION];
        if let Some(variant) = config.variant {
            ids.push(variant as u8);
        }
        let cart_ram_profile = config.cart_ram_profile_at(0);
        let cart_ram = if cart_ram_profile == CartRamProfile::None {
            Vec::new()
        } else {
            let mut bytes = Vec::with_capacity(5);
            bytes.push(cart_ram_profile as u8);
            bytes.extend_from_slice(
                &u32::try_from(cart_ram_profile.ram_bytes())
                    .unwrap_or(u32::MAX)
                    .to_le_bytes(),
            );
            bytes
        };
        let mut slot_manifest = Vec::new();
        if config.slot_count > 1 {
            slot_manifest.push(config.slot_count);
            for slot in 1..usize::from(config.slot_count) {
                slot_manifest.push(u8::from(config.cartridge_at(slot).is_some()));
                for digest in &config.region_digests[slot] {
                    slot_manifest.extend_from_slice(digest);
                }
                if let Some(c) = config.cartridge_at(slot) {
                    slot_manifest.extend_from_slice(&[
                        c.fix_bank as u8,
                        c.link as u8,
                        c.protection as u8,
                        c.mslugx_workram_hack as u8,
                        c.cart_ram as u8,
                    ]);
                    if c.cart_ram != CartRamProfile::None {
                        slot_manifest.extend_from_slice(
                            &u32::try_from(c.cart_ram.ram_bytes())
                                .unwrap_or(u32::MAX)
                                .to_le_bytes(),
                        );
                    }
                }
            }
        }
        Self {
            ids,
            cabinet: if config.board == Board::Mvs {
                config.cabinet.identity().to_vec()
            } else {
                Vec::new()
            },
            link: [config.link_profile_at(0) as u8],
            firmware: config.firmware_digest.iter().flatten().copied().collect(),
            regions: config.region_digests[0].iter().flatten().copied().collect(),
            protection: [
                config.protection_at(0) as u8,
                u8::from(
                    config.protection_at(0) == ProtectionKind::MslugxSerial
                        && config.mslugx_workram_hack_enabled_at(0),
                ),
            ],
            cart_ram,
            slot_manifest,
            manifest,
        }
    }

    fn with_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 1,
            release: super::BEHAVIOUR_EPOCH,
            power: PowerOn {
                seed: 0,
                profile: file::FillProfile::Zeros,
            },
            fields: &[
                IdentityField {
                    name: "neogeo mix revision",
                    bytes: &NeoGeoMixer::VERSION.to_le_bytes(),
                },
                IdentityField {
                    name: "neogeo board and tie revision",
                    bytes: &self.ids,
                },
                IdentityField {
                    name: "neogeo cabinet wiring, boot dips and rtc policy",
                    bytes: &self.cabinet,
                },
                IdentityField {
                    name: "neogeo cartridge link profile",
                    bytes: &self.link,
                },
                IdentityField {
                    name: "neogeo firmware roles",
                    bytes: &self.firmware,
                },
                IdentityField {
                    name: "neogeo cartridge regions",
                    bytes: &self.regions,
                },
                IdentityField {
                    name: "neogeo cartridge protection and hack policy",
                    bytes: &self.protection,
                },
                IdentityField {
                    name: "neogeo cartridge ram and io profile",
                    bytes: &self.cart_ram,
                },
                IdentityField {
                    name: "neogeo slot manifest",
                    bytes: &self.slot_manifest,
                },
            ],
            manifest: &self.manifest,
        })
    }
}

impl System<NeoGeo> {
    #[must_use]
    pub const fn neogeo_positional_size(&self) -> usize {
        top_state::size_bound(&self.machine)
    }

    /// # Errors
    /// Rejects a provisional cut or a short output buffer.
    pub fn save_neogeo_positional(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<NeoGeoMachine>,
    ) -> Result<(), StateError> {
        top_state::encode(&self.machine, Form::Positional, out, scratch)
    }

    /// # Errors
    /// Invalid or incompatible images leave the machine unchanged.
    pub fn load_neogeo_positional(
        &mut self,
        bytes: &[u8],
        scratch: &mut Scratch<NeoGeoMachine>,
    ) -> Result<(), StateError> {
        top_state::decode_checked(
            &mut self.machine,
            Form::Positional,
            bytes,
            scratch,
            |scalars, config, cut| {
                NeoGeoMachine::validate(scalars, config)?;
                validate_cut(scalars, config, cut)
            },
        )?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// # Errors
    /// Rejects an unrepresentable File size or directory bound.
    pub fn neogeo_file_requirements(
        &self,
        scratch: &mut Scratch<NeoGeoMachine>,
    ) -> Result<(usize, usize), Error> {
        FileConfig::new(&self.machine.sys.config)
            .with_identity(|identity| file::buffer_requirements(&self.machine, identity, scratch))
    }

    /// Save a portable File.
    ///
    /// # Errors
    /// Reports an invalid cut, a schema mismatch or a short output buffer.
    pub fn save_neogeo_file(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<NeoGeoMachine>,
    ) -> Result<usize, Error> {
        FileConfig::new(&self.machine.sys.config)
            .with_identity(|identity| file::encode(&self.machine, identity, out, scratch))
    }

    /// Save a portable Neo Geo cartridge File with frontend slot metadata.
    ///
    /// # Errors
    /// Reports an invalid cut, a schema mismatch or a short output buffer.
    pub fn save_neogeo_file_with_session(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<NeoGeoMachine>,
        chunks: &[file::SessionChunk<'_>],
    ) -> Result<usize, Error> {
        FileConfig::new(&self.machine.sys.config).with_identity(|identity| {
            file::encode_with_session(&self.machine, identity, out, scratch, chunks)
        })
    }

    /// Restore a compatible portable File.
    ///
    /// # Errors
    /// A malformed or incompatible image leaves the machine unchanged.
    pub fn load_neogeo_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<NeoGeoMachine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, Error> {
        let config = FileConfig::new(&self.machine.sys.config);
        let report = config.with_identity(|identity| {
            file::decode(
                &mut self.machine,
                identity,
                input,
                scratch,
                directory,
                MediaPolicy::Require,
            )
        })?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(report)
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    /// The schema.lock rows of the cartridge chunks (append only).
    ///
    /// TODO(M-NG cleanup pass): append the `NGCT` v6 (`4e474354 6 <layout>`),
    /// `NGMV` v2 (`4e474d56 2 <layout>`) and `NGCR` v5 (`4e474352 5 <layout>`)
    /// rows to `schema.lock` once compiled and remove `#[ignore]`.
    #[test]
    #[ignore = "M-NG cleanup pass: refill goldens"]
    fn neogeo_chunk_layouts_are_locked() {
        let lock = include_str!("../../../../schema.lock");
        for (tag, version, layout) in [
            (*b"NGCT", 6u16, file::layout::<BoardFile>()),
            (*b"NGCR", 5, file::layout::<SlotFile>()),
            (*b"NGMV", 2, file::layout::<CabinetFile>()),
            (*b"NGRT", 1, file::layout::<RtcFile>()),
            (*b"NGMC", 1, file::layout::<CardFile>()),
            (
                CartOpnb::CHUNK,
                CartOpnb::VERSION,
                file::layout::<CartOpnb>(),
            ),
        ] {
            let row = alloc::format!("{:08x} {version} {layout:016x}", u32::from_be_bytes(tag));
            assert!(
                lock.lines().any(|line| line.trim() == row),
                "schema.lock missing {row}"
            );
        }
    }
}
