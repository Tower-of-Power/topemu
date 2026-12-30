// SPDX-License-Identifier: MPL-2.0
//! The 68000 and Z80 maps of the cartridge boards, applied to the devices.
//!
//! Decode is `top_neogeo::map`. Storage reads never change state, so the
//! debugger peek and the bus read agree at mapped addresses (the calendar bits
//! of `320001` are a function of time, and peeking `$200000` on a linkable
//! cartridge returns its latched status without flipping bit 3), while unmapped
//! ranges and the LSPC window answer `None` on a peek and return the prefetch
//! word on a bus read (quirk 19). 68000 bus reads go through `bus_read_byte` so
//! a read of `$200000` on a linkable cartridge toggles bit 3 once. A write
//! returns to the register file, the cabinet, the calendar, the backup RAM, the
//! LSPC, the palette, work RAM, the cartridge link window and the cartridge latch.

use super::condition::Cpus;
use super::{
    MAIN, NeoGeoConfig, NeoGeoDebugMemory as Store, NeoGeoMachine, SOUND, evidence::Selection,
};
use crate::{
    Exec, Execution, Resource,
    profile::{Hooks, Stage},
};
use top_bus::{
    Apply, Class, CycleKind, CycleReq, CycleStatus, Filter, Master, Observer, ProbeEvent,
    Receiving, Size, SourceId, Transaction,
};
use top_cart::neogeo::{
    CART_RAM_8K_BYTES, CartRamProfile, FixBank, MslugxWorkRamHack, PWindows, ProtectionKind,
    z80_banking::Z80Banks,
};
use top_lspc::{Lanes, Lspc, PALETTE_BANK_BYTES};
use top_neogeo::{
    card::{CARD_BANK_PORT, CARD_OPEN_BYTE, CARD_STATUS_ABSENT, MemoryCard},
    cart_link::CartLink,
    cart_ram::{self, VlinerIo},
    fetch::CartridgeFetch,
    irq::Interrupts,
    map::{self, Region},
    mvs::{self, Cabinet},
    peripherals::Peripherals,
    profile::Board,
    protection::{MslugxSerial, ProtectionState, PvcDevice, PvcTrigger, SmaDevice},
    regs::{Applied, Registers},
    rtc::{RTC_WRITE_PORT, Upd4990a},
    slots::{self, SlotDisplays},
    variant::TvStandard,
};
use top_state::{MemBlock, MemClass, MemId, pod_struct};
use top_time::Time;

/// Maximum cartridge slots on any MVS board (`MV-6` / `MV-6F`).
pub(super) const MAX_SLOTS: usize = slots::MAX_SLOTS as usize;
/// Work RAM, 64 KiB, mirrored through `$1FFFFF`.
pub(super) const WORK: usize = 0;
/// Z80 RAM, 2 KiB at `$F800`.
pub(super) const SOUND_RAM: usize = 1;
const PATH: [u8; 4] = *b"NCBD";
/// The cabinet instance path (`NGMV`): the durable backup RAM block key 1.
pub(super) const CABINET_PATH: [u8; 4] = *b"NCMV";
/// The memory-card instance path (`NGMC`): the durable 2 KiB card block key 1.
pub(super) const CARD_PATH: [u8; 4] = *b"NCMC";
/// Cartridge slot instance paths (`NGCR`): volatile `NEO-PVC` RAM block key 1
/// and durable `BrezzaSoft` cartridge RAM block key 2 per slot (ADR-0021).
pub(super) const SLOT_PATHS: [[u8; 4]; MAX_SLOTS] =
    [*b"NCS0", *b"NCS1", *b"NCS2", *b"NCS3", *b"NCS4", *b"NCS5"];
const BLOCKS: [usize; 2] = [0x1_0000, 0x800];

/// Mutable scalar state owned by one cartridge slot (`NGCR` v5, `NCS0..NCS5`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct SlotState {
    pub(super) pwin: PWindows,
    pub(super) banks: Z80Banks,
    /// Cartridge multi-play link window. Inert unless `LinkProfile::Linkable`.
    pub(super) cart_link: CartLink,
    /// Cartridge runtime protection devices (S-NG-PROT R1–R5).
    pub(super) protection: ProtectionState,
    /// V-Liner cartridge input ports (S-NG-PROT R6). Inert unless `Ram8KVlinerIo`.
    pub(super) vliner_io: VlinerIo,
}

pod_struct!(SlotState {
    1 => pwin: PWindows,
    2 => banks: Z80Banks,
    3 => cart_link: CartLink,
    4 => protection: ProtectionState,
    5 => vliner_io: VlinerIo,
});

impl SlotState {
    pub(super) const fn power_on() -> Self {
        Self {
            pwin: PWindows::new(),
            banks: Z80Banks::linear(),
            cart_link: CartLink::power_on(),
            protection: ProtectionState::power_on(),
            vliner_io: VlinerIo::power_on(),
        }
    }

    /// Effective P base, independent of devices that claim individual bytes.
    pub(super) fn p_base(&self, kind: ProtectionKind, len: usize) -> usize {
        if kind == ProtectionKind::Pvc {
            self.protection.pvc.bank_base() as usize
        } else if let Some(variant) = kind.sma_variant()
            && !self.protection.sma.plain_latch_active()
        {
            self.protection.sma.banked_base(variant)
        } else {
            self.pwin.banked_base(len)
        }
    }

    /// Soft reset of this slot's board-facing latches and SMA (ADR-0021 / S-NG-PROT).
    pub(super) fn reset(&mut self) {
        self.pwin = PWindows::new();
        self.banks = Z80Banks::linear();
        self.cart_link.reset();
        self.protection.sma.reset();
    }

    /// Slot-switch reset of the newly selected slot (S-NG-MVS slots quirk 3):
    /// P bank latch and Z80 banks return to their start state; cartridge
    /// protection, link and V-Liner devices keep their state across switches.
    pub(super) fn reset_for_switch(&mut self) {
        self.pwin = PWindows::new();
        self.banks = Z80Banks::linear();
    }
}

/// Everything of the board that changes at run time and is not a block.
#[derive(Clone, Copy)]
pub(super) struct Controls {
    pub(super) records: [Transaction; 2],
    pub(super) regs: Registers,
    pub(super) ipl: Receiving<0>,
    /// Coin counters and lockouts (`NGMV`). Inert on the AES.
    pub(super) cabinet: Cabinet,
    /// The uPD4990A (`NGRT`). Inert on the AES.
    pub(super) rtc: Upd4990a,
    /// The 2 KiB JEIDA memory-card slot (`NGMC`). Serves both AES and MVS.
    pub(super) card: MemoryCard,
    /// Active slot, LED displays and EL marquee (`NGMV` v2).
    pub(super) displays: SlotDisplays,
    /// S-NG-MVS slots quirk 4 (MAME contract, U-2455/U-2414): after a `380021`
    /// slot switch, the Z80's low 32 KiB reads the active cartridge's M1
    /// regardless of latch Q5 until the BIOS next writes Q5.
    pub(super) z80_m1_override: bool,
    /// Per-slot mutable cartridge state (`NGCR` v5, `NCS0..NCS5`).
    pub(super) slots: [SlotState; MAX_SLOTS],
    /// Controller-select latch (`$380001`) and S-NG-MVS special peripherals
    /// (`NGCT` v6, I-NG-PAD2 #931).
    pub(super) peripherals: Peripherals,
}

pod_struct!(Controls {
    1 => records: [Transaction; 2],
    2 => regs: Registers,
    3 => ipl: Receiving<0>,
    4 => cabinet: Cabinet,
    5 => rtc: Upd4990a,
    6 => card: MemoryCard,
    7 => displays: SlotDisplays,
    8 => z80_m1_override: bool,
    9 => slots: [SlotState; MAX_SLOTS],
    10 => peripherals: Peripherals,
});

impl Controls {
    pub(super) fn new(
        board: Board,
        at: u64,
        cabinet: &super::CabinetConfig,
        card: &super::CardConfig,
    ) -> Self {
        let mut regs = Registers::power_on(board, at);
        if board == Board::Mvs {
            regs.inputs.dips = cabinet.dips;
        }
        Self {
            records: [Transaction::default(); 2],
            ipl: Receiving::new(
                regs.irq.level(),
                Time {
                    domain: board.domain(),
                    edge: at,
                },
                Filter::Direct,
            ),
            regs,
            cabinet: Cabinet::power_on(cabinet.fit),
            rtc: cabinet.seed,
            card: MemoryCard::power_on(card.inserted, card.write_protected),
            displays: SlotDisplays::power_on(),
            z80_m1_override: false,
            slots: [SlotState::power_on(); MAX_SLOTS],
            peripherals: Peripherals::power_on(),
        }
    }

    pub(super) const fn active_slot(&self) -> usize {
        self.displays.active_slot() as usize
    }

    /// Whether the Z80's low 32 KiB reads the active cartridge's M1 right now.
    /// Differs from latch Q5 between a `380021` slot switch and the BIOS's next
    /// Q5 write (S-NG-MVS slots quirk 4, U-2455).
    pub(super) const fn z80_rom_from_cartridge(&self, board: Board) -> bool {
        self.z80_m1_override || self.regs.latch.cartridge_source(board.has_system_pair())
    }

    /// A soft reset: in-flight cycles are cancelled, the register file, the
    /// Z80 M1 override, every slot's bank latch, Z80 banks, cartridge link
    /// window and `NEO-SMA` (RNG `$2345`, bank offset `0`, S-NG-PROT quirk 27)
    /// return to their start state. The lockouts engage again (S-NG-MVS quirk
    /// 6). The backup RAM, the counters, the battery-backed chip, the physical
    /// memory card, the PRO-CT0 / KOF98 / Metal Slug X / NEO-PVC devices and
    /// the live V-Liner operator panel inputs keep their state (S-NG-MVS quirks
    /// 7, 17, card quirk 9, and S-NG-PROT U-2433, U-2434, U-2435, U-2436, R6
    /// quirk 51); only the card bank output clears.
    pub(super) fn reset(&mut self, at: u64, fit: mvs::Fit) {
        self.records = [Transaction::default(); 2];
        self.regs.reset(at);
        self.z80_m1_override = false;
        for slot in &mut self.slots {
            slot.reset();
        }
        self.cabinet.reset(fit);
        self.card.reset();
        self.peripherals.reset();
    }
}

pub(super) struct Memory {
    pub(super) ram: [MemBlock; BLOCKS.len()],
    pub(super) video: Lspc,
    /// The MVS battery RAM, 64 KiB, durable key 1 of the cabinet instance.
    pub(super) backup: Option<MemBlock>,
    /// The 2 KiB JEIDA memory card, durable key 1 of the card instance.
    pub(super) card: MemBlock,
    /// Per-slot 8 KiB volatile `NEO-PVC` cartridge RAM, key 1 of `NCS0..NCS5`.
    pub(super) pvc_ram: [Option<MemBlock>; MAX_SLOTS],
    /// Per-slot optional 8 KiB `BrezzaSoft` battery RAM, durable key 2 of `NCS0..NCS5`.
    pub(super) cart_ram: [Option<MemBlock>; MAX_SLOTS],
}

impl Memory {
    pub(super) fn new(
        board: Board,
        tv: TvStandard,
        cart_ram_profiles: [CartRamProfile; MAX_SLOTS],
        backup: Option<&[u8]>,
        card_image: Option<&[u8]>,
        cart_ram_images: [Option<&[u8]>; MAX_SLOTS],
        has_pvc: [bool; MAX_SLOTS],
    ) -> Self {
        let ram = core::array::from_fn(|i| {
            MemBlock::new(
                MemId {
                    path: PATH,
                    key: u8::try_from(i + 1).unwrap(),
                },
                MemClass::Volatile,
                BLOCKS[i],
            )
        });
        let mut video = Lspc::with_grid(board.lspc_grid_for(tv));
        video.enable_video(true);
        let backup = (board == Board::Mvs).then(|| {
            let mut block = MemBlock::new(
                MemId {
                    path: CABINET_PATH,
                    key: 1,
                },
                MemClass::Durable,
                top_neogeo::board::BACKUP_RAM_BYTES,
            );
            if let Some(image) = backup {
                assert!(block.write(0, image));
            }
            block
        });
        let mut card = MemBlock::new(
            MemId {
                path: CARD_PATH,
                key: 1,
            },
            MemClass::Durable,
            top_neogeo::board::MEMCARD_BYTES,
        );
        if let Some(image) = card_image {
            assert!(card.write(0, image));
        }
        let pvc_ram = core::array::from_fn(|slot| {
            has_pvc[slot].then(|| {
                MemBlock::new(
                    MemId {
                        path: SLOT_PATHS[slot],
                        key: 1,
                    },
                    MemClass::Volatile,
                    PvcDevice::RAM_BYTES,
                )
            })
        });
        let cart_ram = core::array::from_fn(|slot| {
            cart_ram_profiles[slot].has_ram().then(|| {
                let mut block = MemBlock::new(
                    MemId {
                        path: SLOT_PATHS[slot],
                        key: 2,
                    },
                    MemClass::Durable,
                    CART_RAM_8K_BYTES,
                );
                if let Some(image) = cart_ram_images[slot] {
                    assert!(block.write(0, image));
                }
                block
            })
        });
        Self {
            ram,
            video,
            backup,
            card,
            pvc_ram,
            cart_ram,
        }
    }
}

/// The LSPC's graphics fetches in the state of the latch and active slot.
/// Uses latch Q5 (never `z80_m1_override`) per S-NG-MVS slots quirk 4.
pub(super) fn fetch<'a>(config: &'a NeoGeoConfig, c: &Controls) -> CartridgeFetch<'a> {
    let cart = config.active_cartridge(c.displays.active_slot());
    let from_cartridge = c
        .regs
        .latch
        .cartridge_source(config.board.has_system_pair());
    let fix: &[u8] = if from_cartridge {
        cart.map_or(&[], |cart| &cart.s)
    } else {
        config.firmware.sfix().unwrap_or(&[])
    };
    CartridgeFetch {
        sprites: cart.map_or(&[], |cart| &cart.c),
        fix,
        zoom: config.firmware.l0(),
        // The cartridge chip banks its own S ROM and never the board SFIX.
        banking: cart
            .filter(|_| from_cartridge)
            .map_or(FixBank::None, |cart| cart.fix_bank),
    }
}

const fn resource(master: u8) -> u16 {
    if master == MAIN {
        Resource::Main as u16
    } else {
        Resource::Sound as u16
    }
}

fn palette_index(bank: bool, addr: u32) -> usize {
    usize::from(bank) * PALETTE_BANK_BYTES + (addr as usize & (PALETTE_BANK_BYTES - 1))
}

impl NeoGeoMachine {
    /// One byte of a 68000 read at tick `at`, `None` for open bus. No side
    /// effects: the calendar outputs are a function of the instant.
    pub(super) fn read_byte(&self, addr: u32, at: u64) -> Option<u8> {
        if CartLink::claims(addr) && self.comm_selected() {
            return self.comm_byte(addr);
        }
        read_main_byte(&self.memory, &self.controls, &self.config, addr, at, None)
    }

    fn bus_read_byte(&mut self, addr: u32, at: u64, lane: Lane<'_>) -> Option<u8> {
        let active = self.controls.active_slot();
        if matches!(map::decode(addr), Region::PBanked | Region::PBankSelect) {
            if CartLink::claims(addr) && self.comm_selected() {
                self.sync_comm(at);
                return self.comm_byte(addr);
            }
            if self.config.cart_link_active_at(active)
                && let Some(byte) = self.controls.slots[active].cart_link.read(addr)
            {
                return Some(byte);
            }
            let cart_ram_profile = self.config.cart_ram_profile_at(active);
            if !(cart_ram_profile.has_ram() && cart_ram::claims_ram(addr)
                || cart_ram_profile.has_vliner_io() && cart_ram::claims_vliner_io(addr))
            {
                match self.config.protection_at(active) {
                    ProtectionKind::ProCt0 => {
                        return Some(
                            self.controls.slots[active]
                                .protection
                                .pro_ct0
                                .read_byte(addr),
                        );
                    }
                    ProtectionKind::MslugxSerial if MslugxSerial::claims(addr) => {
                        let [hi, lo] = self.read_mslugx_serial(active).to_be_bytes();
                        return Some(if addr & 1 == 0 { hi } else { lo });
                    }
                    kind => {
                        if let Some(variant) = kind.sma_variant()
                            && SmaDevice::claims_rng(variant, addr)
                        {
                            return Some(
                                self.controls.slots[active]
                                    .protection
                                    .sma
                                    .read_rng_byte(addr),
                            );
                        }
                    }
                }
            }
        }
        read_main_byte(&self.memory, &self.controls, &self.config, addr, at, lane)
    }

    fn bus_read_word(
        &mut self,
        addr: u32,
        at: u64,
        mut selected: Option<&mut Selection>,
    ) -> Option<u16> {
        let active = self.controls.active_slot();
        match map::decode(addr) {
            Region::Lspc => {
                return (addr & 1 == 0)
                    .then(|| self.memory.video.port_read(addr as usize & 15, at));
            }
            Region::Card => {
                if !self.config.has_card_slot() {
                    return None;
                }
                let index = self
                    .controls
                    .card
                    .read_index(addr, self.controls.regs.latch.card_normal_space());
                return Some(index.map_or(top_neogeo::card::CARD_OPEN_WORD, |i| {
                    if let Some(tap) = selected {
                        tap.select(1, Store::Card, i);
                    }
                    0xff00 | u16::from(self.memory.card.bytes()[i])
                }));
            }
            Region::PBanked | Region::PBankSelect => {
                let cart_ram_profile = self.config.cart_ram_profile_at(active);
                if !(cart_ram_profile.has_ram() && cart_ram::claims_ram(addr)
                    || cart_ram_profile.has_vliner_io() && cart_ram::claims_vliner_io(addr))
                {
                    match self.config.protection_at(active) {
                        ProtectionKind::ProCt0 => {
                            return Some(
                                self.controls.slots[active]
                                    .protection
                                    .pro_ct0
                                    .read_word(addr),
                            );
                        }
                        ProtectionKind::MslugxSerial if MslugxSerial::claims(addr) => {
                            return Some(self.read_mslugx_serial(active));
                        }
                        kind => {
                            if let Some(variant) = kind.sma_variant() {
                                if (addr & 0xff_ffff) == SmaDevice::ID_ADDR {
                                    return Some(SmaDevice::ID_VALUE);
                                }
                                if SmaDevice::claims_rng(variant, addr) {
                                    return Some(
                                        self.controls.slots[active].protection.sma.read_rng_word(),
                                    );
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        let hi = self.bus_read_byte(addr & !1, at, selected.as_deref_mut().map(|s| (s, 0)));
        let lo = self.bus_read_byte(addr | 1, at, selected.as_deref_mut().map(|s| (s, 1)));
        if let Some(tap) = selected {
            tap.open(hi.is_none(), lo.is_none());
        }
        if hi.is_none() && lo.is_none() {
            return None;
        }
        let [hi_lane, lo_lane] = self.prefetch_word().to_be_bytes();
        Some(u16::from_be_bytes([
            hi.unwrap_or(hi_lane),
            lo.unwrap_or(lo_lane),
        ]))
    }

    /// The last instruction word the 68000 has taken (S-NG-SYS quirk 19).
    fn prefetch_word(&self) -> u16 {
        self.main.registers().irc
    }

    pub(super) fn open_lane(&self, addr: u32) -> u8 {
        let [hi, lo] = self.prefetch_word().to_be_bytes();
        if addr & 1 == 0 { hi } else { lo }
    }

    /// A side-effect-free byte of the 68000 map for the debugger. Ports and
    /// unmapped ranges answer `None` so a peek never invents a prefetch word,
    /// and a linkable cartridge's `$200000` returns its latched status without
    /// flipping bit 3.
    pub(super) fn peek(&self, addr: u32) -> Option<u8> {
        self.read_byte(addr, self.main.now())
    }

    #[cfg(test)]
    pub(super) fn main_bus(&mut self, req: &CycleReq, at: u64) -> (u32, CycleStatus) {
        self.main_effect(req, at, None)
    }

    fn main_effect(
        &mut self,
        req: &CycleReq,
        at: u64,
        selected: Option<&mut Selection>,
    ) -> (u32, CycleStatus) {
        let addr = req.addr & 0xff_ffff;
        match req.kind {
            CycleKind::Iack => {
                let level = u8::try_from((addr >> 1) & 7).unwrap();
                return (u32::from(Interrupts::autovector(level)), CycleStatus::Ok);
            }
            CycleKind::Pin => return (req.data, CycleStatus::Ok),
            _ => {}
        }
        let word = req.size == Size::Word;
        if req.kind.is_write() {
            self.main_write(addr, word, req.data, at, selected);
            return (req.data, CycleStatus::Ok);
        }
        let value = if word {
            self.bus_read_word(addr, at, selected)
        } else if map::decode(addr) == Region::Lspc {
            // The even byte of the status word.
            (addr & 1 == 0).then(|| self.memory.video.port_read(addr as usize & 15, at) >> 8)
        } else {
            self.bus_read_byte(addr, at, selected.map(|s| (s, 0)))
                .map(u16::from)
        };
        value.map_or_else(
            || {
                let data = if word {
                    u32::from(self.prefetch_word())
                } else {
                    u32::from(self.open_lane(addr))
                };
                (data, CycleStatus::OpenBus)
            },
            |value| (u32::from(value), CycleStatus::Ok),
        )
    }

    fn read_mslugx_serial(&mut self, slot: usize) -> u16 {
        let work = self.memory.ram[WORK].bytes();
        let index = u16::from_be_bytes([
            work[MslugxSerial::WORK_RAM_INDEX_ADDR],
            work[MslugxSerial::WORK_RAM_INDEX_ADDR + 1],
        ]);
        let (p, hack_enabled) = self
            .config
            .cartridge_at(slot)
            .map_or((&[][..], false), |c| {
                (&c.p, c.mslugx_workram_hack == MslugxWorkRamHack::Enabled)
            });
        self.controls.slots[slot]
            .protection
            .mslugx
            .read_word(p, index, hack_enabled)
    }

    fn write_cartridge_banked(
        &mut self,
        region: Region,
        addr: u32,
        word: bool,
        value: u16,
        selected: Option<&mut Selection>,
    ) {
        let [hi, lo] = value.to_be_bytes();
        let active = self.controls.active_slot();
        let slot = &mut self.controls.slots[active];
        let start = if word { addr & !1 } else { addr };
        if region == Region::PBanked && self.config.cart_link_active_at(active) {
            let claimed = if word {
                let high = slot.cart_link.write(start, hi);
                slot.cart_link.write(start | 1, lo) || high
            } else {
                slot.cart_link.write(addr, lo)
            };
            if !claimed && let Some(tap) = selected {
                tap.ignored();
            }
            return;
        }
        if region == Region::PBanked
            && self.config.cart_ram_profile_at(active).has_ram()
            && cart_ram::claims_ram(addr)
        {
            let ram = self.memory.cart_ram[active]
                .as_mut()
                .expect("cartridge 8K RAM");
            write_ram(
                ram,
                cart_ram::ram_index(start),
                word,
                value,
                Store::CartRam,
                selected,
            );
            return;
        }
        let p_len = self.config.p_len_at(active);
        let accepted = match self.config.protection_at(active) {
            ProtectionKind::ProCt0 => {
                let bus_data = if word {
                    value
                } else {
                    u16::from_be_bytes([lo, lo])
                };
                slot.protection.pro_ct0.write(addr, bus_data);
                true
            }
            ProtectionKind::Pvc => {
                if let Some(index) = PvcDevice::ram_offset(start) {
                    let ram = self.memory.pvc_ram[active].as_mut().expect("NEO-PVC RAM");
                    write_ram(ram, index, word, value, Store::PvcRam, selected);
                    trigger_pvc(&mut slot.protection.pvc, ram, start);
                    return;
                }
                false
            }
            kind => {
                if let Some(variant) = kind.sma_variant()
                    && SmaDevice::claims_bank_reg(variant, addr)
                {
                    slot.protection.sma.write_bank(variant, word, value);
                    word
                } else if region == Region::PBankSelect {
                    // Other SMA addresses still select the plain latch (quirk 28).
                    let latched = slot.pwin.try_write(p_len, value);
                    if kind.is_sma() {
                        slot.protection.sma.set_plain_latch(true);
                    }
                    latched || kind.is_sma()
                } else {
                    match kind {
                        ProtectionKind::Kof98Overlay => {
                            slot.protection.kof98.try_write(addr, word, value)
                        }
                        ProtectionKind::MslugxSerial => {
                            slot.protection.mslugx.try_write(addr, word, value)
                        }
                        _ => false,
                    }
                }
            }
        };
        if !accepted && let Some(tap) = selected {
            tap.ignored();
        }
    }

    /// Reset Z80, YM2610, sound link and cancel any Z80 bus strobe due on a
    /// `380021` slot switch (S-NG-MVS slots quirk 5, ADR-0021 tie table).
    fn switch_slot_audio_and_z80(&mut self, at: u64) {
        use top_time::Timebase as _;
        let board = self.config.board;
        let grid = board.grid();
        self.audio.silence_chip(at);
        self.audio.chip.reset_sound();
        self.controls.regs.link.reset();
        self.controls.records[1] = Transaction::default();
        self.sound = top_z80::Z80::new(
            self.config.sound_cpu(),
            top_z80::Registers::power_on(),
            grid.align_up(&super::sound_clock(board), self.time(at)),
        );
    }

    #[allow(clippy::too_many_lines)] // Keep the address decode with its write effects.
    fn main_write(
        &mut self,
        addr: u32,
        word: bool,
        data: u32,
        at: u64,
        selected: Option<&mut Selection>,
    ) {
        let [lo, hi, ..] = data.to_le_bytes();
        let value = if word {
            u16::from_be_bytes([hi, lo])
        } else {
            u16::from(lo)
        };
        let region = map::decode(addr);
        match region {
            Region::WorkRam => write_ram(
                &mut self.memory.ram[WORK],
                work_offset(addr),
                word,
                value,
                Store::Work,
                selected,
            ),
            Region::PBanked if CartLink::claims(addr) && self.comm_selected() => {
                // Only the low lane reaches the command latch (`top_neogeo::comm`).
                if word || addr & 1 != 0 {
                    self.write_comm(at, lo);
                } else if let Some(tap) = selected {
                    tap.ignored();
                }
            }
            Region::PBanked | Region::PBankSelect => {
                self.write_cartridge_banked(region, addr, word, value, selected);
            }
            Region::Status380 if !word && addr & 1 != 0 => {
                // Only odd-byte writes act on the output range (SYS quirk 20).
                if addr == mvs::CONTROLLER_SELECT_PORT {
                    self.controls
                        .peripherals
                        .write_select(self.config.controller, lo);
                } else if addr == CARD_BANK_PORT {
                    if self.config.has_card_slot() {
                        self.controls.card.write_bank(lo);
                    } else if let Some(tap) = selected {
                        tap.ignored();
                    }
                } else if self.config.board == Board::Mvs && addr == RTC_WRITE_PORT {
                    self.controls.rtc.write(lo, at);
                } else if self.config.board == Board::Mvs && addr == slots::SLOT_SELECT_PORT {
                    self.sync_comm(at);
                    if self
                        .controls
                        .displays
                        .select_slot(self.config.slot_count, lo)
                    {
                        let new_slot = self.controls.active_slot();
                        self.controls.slots[new_slot].reset_for_switch();
                        self.controls.z80_m1_override = true;
                        self.switch_slot_audio_and_z80(at);
                    }
                } else if self.config.board == Board::Mvs && addr == slots::DISPLAY_DATA_PORT {
                    self.controls.displays.write_data(lo);
                } else if self.config.board == Board::Mvs && addr == slots::DISPLAY_STROBE_PORT {
                    self.controls.displays.write_strobe(
                        lo,
                        self.config.has_led_displays(),
                        self.config.has_el_marquee(),
                    );
                } else {
                    let decoded = self.config.board == Board::Mvs
                        && self
                            .controls
                            .cabinet
                            .write(self.config.cabinet.fit, addr)
                            .is_some();
                    if !decoded && let Some(tap) = selected {
                        tap.ignored();
                    }
                }
            }
            Region::Card => {
                if self.config.has_card_slot()
                    && let Some(index) = self.controls.card.write_index(
                        addr,
                        word,
                        self.controls.regs.latch.card_writable(),
                    )
                {
                    assert!(self.memory.card.set(index, lo));
                    if let Some(tap) = selected {
                        tap.ignored();
                        tap.select(usize::from(word), Store::Card, index);
                    }
                } else if let Some(tap) = selected {
                    tap.ignored();
                }
            }
            Region::Backup if self.config.board == Board::Mvs => {
                // The battery RAM follows latch Q6 (SYS quirk 2); an ignored write is
                // an attempt, not a change.
                if self.controls.regs.latch.sram_writable() {
                    let index = mvs::backup_index(addr);
                    let ram = self.memory.backup.as_mut().expect("MVS backup RAM");
                    write_ram(ram, index, word, value, Store::Backup, selected);
                } else if let Some(tap) = selected {
                    tap.ignored();
                }
            }
            Region::Inputs300 | Region::Link320 | Region::Inputs340 => {
                if self.controls.regs.write(addr, word, value, at) == Applied::Ignored
                    && let Some(tap) = selected
                {
                    tap.ignored();
                }
            }
            Region::Latch => {
                if let Applied::Latch(write) = self.controls.regs.write(addr, word, value, at) {
                    if write.bit == top_neogeo::latch::Q_CARTRIDGE_SOURCE {
                        self.controls.z80_m1_override = false;
                    }
                    let latch = self.controls.regs.latch;
                    self.memory.video.set_shadow(latch.shadow());
                    self.memory.video.select_bank(latch.palette_bank());
                } else if let Some(tap) = selected {
                    tap.ignored();
                }
            }
            Region::Lspc if addr & 1 == 0 => {
                let value = if word {
                    value
                } else {
                    u16::from_be_bytes([lo, lo])
                };
                let ack = self.memory.video.port_write(addr as usize & 15, value, at);
                if addr & 15 == 12 {
                    self.controls.regs.acknowledge(ack);
                }
            }
            Region::Palette => {
                let index = palette_index(self.memory.video.bank(), addr);
                let offset = index & (PALETTE_BANK_BYTES - 1);
                if let Some(tap) = selected {
                    tap.write(Store::Palette, index, word);
                }
                if word {
                    self.memory.video.palette_word_write(offset, value);
                } else if addr & 1 == 0 {
                    self.memory
                        .video
                        .palette_write(offset, value << 8, Lanes::HIGH);
                } else {
                    self.memory.video.palette_write(offset, value, Lanes::LOW);
                }
            }
            // The cartridge ROM windows and open bus ignore writes.
            _ => {
                if let Some(tap) = selected {
                    tap.ignored();
                }
            }
        }
    }

    pub(super) fn debug_fetch_window(
        &self,
        cpu: super::NeoGeoCpu,
        address: u32,
    ) -> (
        top_bus::observe::FetchWindow,
        Option<top_bus::observe::PhysicalSpan>,
    ) {
        let mut selection = Selection::new(self.controls.displays.active_slot());
        let (master, addr) = match cpu {
            super::NeoGeoCpu::Main => {
                let addr = address & 0xff_ffff;
                let _ = read_main_byte(
                    &self.memory,
                    &self.controls,
                    &self.config,
                    addr,
                    self.main.now(),
                    Some((&mut selection, 0)),
                );
                (MAIN, addr)
            }
            super::NeoGeoCpu::Sound => {
                let [lo, hi, ..] = address.to_le_bytes();
                let addr = u16::from_le_bytes([lo, hi]);
                read_sound(
                    &self.memory,
                    &self.controls,
                    &self.config,
                    addr,
                    self.rom_source(),
                    Some(&mut selection),
                );
                (SOUND, u32::from(addr))
            }
        };
        let window = fetch_window(&self.controls, &self.config, master, addr);
        (window, selection.first_span())
    }

    pub(super) fn z80_peek(&self, addr: u16) -> u8 {
        read_sound(
            &self.memory,
            &self.controls,
            &self.config,
            addr,
            self.rom_source(),
            None,
        )
    }

    fn rom_source(&self) -> bool {
        self.controls.z80_rom_from_cartridge(self.config.board)
    }

    fn sound_bus(
        &mut self,
        req: &CycleReq,
        at: u64,
        rom_from_cartridge: bool,
        selected: Option<&mut Selection>,
    ) -> (u32, CycleStatus) {
        let [lo, hi, ..] = req.addr.to_le_bytes();
        let addr = u16::from_le_bytes([lo, hi]);
        let data = req.data.to_le_bytes()[0];
        let sampled = match req.kind {
            CycleKind::Fetch | CycleKind::Read => read_sound(
                &self.memory,
                &self.controls,
                &self.config,
                addr,
                rom_from_cartridge,
                selected,
            ),
            CycleKind::Write => {
                write_sound(&mut self.memory, addr, data, selected);
                data
            }
            CycleKind::IoRead => match lo {
                0 => self.controls.regs.link.take(at),
                4..=7 => self.audio.chip.read(lo),
                // The bank comes from the high address byte. The value read is unused.
                8..=0xb => {
                    let active = self.controls.active_slot();
                    self.controls.slots[active].banks.select(addr);
                    0
                }
                _ => 0,
            },
            CycleKind::IoWrite => {
                let link = &mut self.controls.regs.link;
                match lo {
                    0 => link.clear(at),
                    4..=7 => self.audio.chip.write(lo, data),
                    8 => link.enable_nmi(at),
                    0xc => link.reply(data),
                    0x18 => link.disable_nmi(at),
                    _ => {
                        if let Some(tap) = selected {
                            tap.ignored();
                        }
                    }
                }
                data
            }
            CycleKind::Iack => 0xff,
            _ => unreachable!("Z80 cycle kind"),
        };
        (u32::from(sampled), CycleStatus::Ok)
    }

    /// Commit the effect of the cycle that one master has due at `at`.
    pub(super) fn effect<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        master: u8,
        at: u64,
    ) -> Option<CycleReq> {
        self.effect_with(exec, master, at, self.rom_source())
    }

    /// As [`Self::effect`], with the Z80 ROM source captured before a
    /// coincident 68000 latch write.
    pub(super) fn effect_with<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        master: u8,
        at: u64,
        rom_from_cartridge: bool,
    ) -> Option<CycleReq> {
        let index = usize::from(master);
        let record = &self.controls.records[index];
        if record.pending_effect() != Some(at) {
            return None;
        }
        let req = *record.req();
        let nmi_mark = self.telemetry_nmi_mark(exec);
        let mut selected = (X::OBSERVED
            && X::Obs::ENABLED
            && X::Obs::PHYSICAL_EVIDENCE
            && exec
                .policy_mut()
                .observer()
                .is_some_and(|o| o.wants_physical_evidence()))
        .then(|| Selection::new(self.controls.displays.active_slot()));
        let vram = if selected.is_some()
            && master == MAIN
            && req.kind.is_write()
            && req.addr & 15 == 2
            && map::decode(req.addr & 0xff_ffff) == Region::Lspc
            && exec
                .policy_mut()
                .observer()
                .is_some_and(|o| o.wants_neo_writers())
        {
            self.memory.video.vram_write_address()
        } else {
            None
        };
        let hooks = exec.policy().hooks();
        let (data, status) = if master == MAIN {
            let _scope = hooks.scope(match map::decode(req.addr) {
                Region::Lspc | Region::Palette => Stage::LspcTiming,
                _ => Stage::BusDecode,
            });
            self.main_effect(&req, at, selected.as_mut())
        } else {
            let _scope = hooks.scope(match (req.kind, req.addr.to_le_bytes()[0]) {
                (CycleKind::IoRead | CycleKind::IoWrite, 4..=7) => Stage::Ym2610,
                _ => Stage::BusDecode,
            });
            self.sound_bus(&req, at, rom_from_cartridge, selected.as_mut())
        };
        let record = &mut self.controls.records[index];
        record.mark_sample_taken();
        assert!(record.apply_effect(data, status));
        self.telemetry_effect(exec, master, &req, (data, status), nmi_mark, at);
        let time = exec.time(at);
        if let Some(tap) = selected
            && let Some(observer) = exec.policy_mut().observer()
        {
            if req.kind == CycleKind::Fetch && observer.wants_physical_decode() {
                let window = fetch_window(&self.controls, &self.config, req.master, req.addr);
                observer.physical_fetch_window(window);
            }
            if let Some(address) = vram {
                let [lo, hi, ..] = data.to_le_bytes();
                let value = u16::from_be_bytes([if req.size == Size::Word { hi } else { lo }, lo]);
                observer.neo_vram_write(time, address, value);
            }
            tap.emit(observer, &req, time, data, status);
            observer.physical_cycle_end(req.seq);
        }
        exec.apply(
            resource(master),
            &Apply {
                source: SourceId::Master(master),
                class: if req.kind.is_write() {
                    Class::Change
                } else {
                    Class::Sample
                },
                at: time,
                order: master,
                addr: req.addr,
                written: req.data,
                sampled: data,
                status,
            },
        );
        self.probe_after_effect(exec, master, &req, data, at);
        Some(req)
    }

    #[inline]
    fn probe_after_effect<X: Exec>(
        &self,
        exec: &mut Execution<'_, X>,
        master: u8,
        req: &CycleReq,
        data: u32,
        at: u64,
    ) {
        if X::OBSERVED && exec.stopping() {
            let event = ProbeEvent::After {
                master,
                addr: req.addr,
                size: req.size,
                pc: None,
                kind: req.kind,
                data,
                at,
            };
            if X::Obs::RULE_EVENTS {
                exec.observe(|obs| {
                    obs.neo_access_registers(&event, || {
                        let cpus = Cpus::at_effect(&self.main, &self.sound, self.audio.chip.chip());
                        super::bus::rule_context(
                            &cpus,
                            &self.controls,
                            &self.memory,
                            &self.config,
                            at,
                        )
                    });
                });
            }
            exec.probe(&event);
        }
    }
}

// RAM was written first. Only the CPU lanes, never these derived changes,
// belong to the triggering cycle (S-NG-PROT quirk 30).
fn trigger_pvc(pvc: &mut PvcDevice, ram: &mut MemBlock, trigger_addr: u32) {
    match PvcDevice::trigger(trigger_addr) {
        PvcTrigger::None => {}
        PvcTrigger::Unpack => {
            let bytes = ram.bytes();
            let in_word = u16::from_be_bytes([
                bytes[PvcDevice::UNPACK_IN_OFFSET],
                bytes[PvcDevice::UNPACK_IN_OFFSET + 1],
            ]);
            let unpacked = PvcDevice::unpack_word(in_word);
            assert!(ram.write(PvcDevice::UNPACK_GB_OFFSET, &unpacked));
        }
        PvcTrigger::Pack => {
            let bytes = ram.bytes();
            let packed = PvcDevice::pack_word(
                bytes[PvcDevice::PACK_IN_OFFSET],
                bytes[PvcDevice::PACK_IN_OFFSET + 1],
                bytes[PvcDevice::PACK_IN_OFFSET + 2],
                bytes[PvcDevice::PACK_IN_OFFSET + 3],
            );
            assert!(ram.set16(PvcDevice::PACK_OUT_OFFSET, packed));
        }
        PvcTrigger::BankSwitch => {
            let bytes = ram.bytes();
            let lo_byte = bytes[PvcDevice::BANK_LO_OFFSET];
            let hi_byte = bytes[PvcDevice::BANK_HI_OFFSET];
            let mid_byte = bytes[PvcDevice::BANK_MID_OFFSET];
            let post = pvc.apply_bank_switch(lo_byte, hi_byte, mid_byte);
            assert!(ram.write(PvcDevice::BANK_LO_OFFSET, &post));
        }
    }
}

fn write_ram(
    ram: &mut MemBlock,
    index: usize,
    word: bool,
    value: u16,
    store: Store,
    selected: Option<&mut Selection>,
) {
    let [hi, lo] = value.to_be_bytes();
    if word {
        assert!(ram.set(index, hi));
        assert!(ram.set(index | 1, lo));
    } else {
        assert!(ram.set(index, lo));
    }
    if let Some(tap) = selected {
        tap.write(store, index, word);
    }
}

pub(super) const fn work_offset(addr: u32) -> usize {
    addr as usize & 0xffff
}

type Lane<'a> = Option<(&'a mut Selection, usize)>;

fn stored(lane: Lane<'_>, store: Store, bytes: &[u8], index: usize) -> Option<u8> {
    let value = *bytes.get(index)?;
    if let Some((tap, byte)) = lane {
        tap.select(byte, store, index);
    }
    Some(value)
}

#[allow(clippy::too_many_lines)] // Keep read precedence and address decode together.
fn read_main_byte(
    memory: &Memory,
    controls: &Controls,
    config: &NeoGeoConfig,
    addr: u32,
    at: u64,
    lane: Lane<'_>,
) -> Option<u8> {
    let active = controls.active_slot();
    let cart = config.cartridge_at(active);
    let slot = &controls.slots[active];
    match map::decode(addr) {
        Region::Vectors if controls.regs.latch.cartridge_vectors() && cart.is_some() => {
            cart.map(|cart| {
                stored(lane, Store::Program, &cart.p, PWindows::window_offset(addr)).unwrap_or(0)
            })
        }
        Region::Vectors | Region::Bios => stored(
            lane,
            Store::Bios,
            config.firmware.bios(),
            super::Firmware::bios_offset(addr),
        ),
        Region::PFixed => Some(cart.map_or(map::OPEN_BUS, |cart| {
            let overlaid = if cart.protection == ProtectionKind::Kof98Overlay {
                slot.protection.kof98.read_byte(addr)
            } else {
                None
            };
            overlaid.unwrap_or_else(|| {
                stored(lane, Store::Program, &cart.p, PWindows::window_offset(addr)).unwrap_or(0)
            })
        })),
        Region::PBanked | Region::PBankSelect => {
            if config.cart_link_active_at(active)
                && let Some(byte) = slot.cart_link.peek(addr)
            {
                return Some(byte);
            }
            match cart {
                None => Some(map::OPEN_BUS),
                Some(cart) => {
                    if cart.cart_ram.has_ram() && cart_ram::claims_ram(addr) {
                        return memory.cart_ram[active].as_ref().and_then(|ram| {
                            stored(lane, Store::CartRam, ram.bytes(), cart_ram::ram_index(addr))
                        });
                    }
                    if cart.cart_ram.has_vliner_io()
                        && let Some(byte) = slot.vliner_io.read_byte(addr)
                    {
                        return Some(byte);
                    }
                    match cart.protection {
                        ProtectionKind::ProCt0 => {
                            return Some(slot.protection.pro_ct0.peek_byte(addr));
                        }
                        ProtectionKind::MslugxSerial if MslugxSerial::claims(addr) => return None,
                        ProtectionKind::Pvc => {
                            if let Some(index) = PvcDevice::ram_offset(addr) {
                                let ram = memory.pvc_ram[active]
                                    .as_ref()
                                    .map_or(&[][..], MemBlock::bytes);
                                return Some(stored(lane, Store::PvcRam, ram, index).unwrap_or(0));
                            }
                        }
                        kind => {
                            if let Some(variant) = kind.sma_variant() {
                                if let Some(byte) = SmaDevice::id_byte(addr) {
                                    return Some(byte);
                                }
                                if SmaDevice::claims_rng(variant, addr) {
                                    return None;
                                }
                            }
                        }
                    }
                    let offset =
                        slot.p_base(cart.protection, cart.p.len()) + PWindows::window_offset(addr);
                    Some(stored(lane, Store::Program, &cart.p, offset).unwrap_or(0))
                }
            }
        }
        Region::WorkRam => stored(
            lane,
            Store::Work,
            memory.ram[WORK].bytes(),
            work_offset(addr),
        ),
        Region::Link320 if addr & 1 != 0 && config.board == Board::Mvs => {
            // The coin byte with the cabinet's wiring and the calendar's TP and
            // DATA OUT on bits 6 and 7 (S-NG-MVS quirk 4, S-NG-RTC map).
            // Explicit variants also drive the six-slot sense on bit 5 (S-NG-SYS quirk 9).
            controls.regs.read(addr).map(|byte| {
                let mut out = mvs::coin_status(config.cabinet.fit, byte) & 0x3f;
                if let Some(variant) = config.variant {
                    out = (out & !0x20) | (u8::from(variant.slot_sense_320001()) << 5);
                }
                out | controls.rtc.read_bits(at)
            })
        }
        Region::Inputs300 if addr & 0x81 == 0 && config.board == Board::Mvs => Some(
            controls
                .peripherals
                .read_p1(config.controller, controls.regs.inputs),
        ),
        Region::Inputs340 if addr & 1 == 0 && config.board == Board::Mvs => Some(
            controls
                .peripherals
                .read_p2(config.controller, controls.regs.inputs),
        ),
        Region::Inputs300 if addr & 0x81 == 0x81 && config.board == Board::Mvs => {
            // Explicit variants drive the slot-count sense on bit 6 (S-NG-SYS quirk 9).
            controls.regs.read(addr).map(|byte| {
                if let Some(variant) = config.variant {
                    (byte & !0x40) | (u8::from(variant.slot_sense_300081()) << 6)
                } else {
                    byte
                }
            })
        }
        Region::Status380 if addr & 1 == 0 => controls.regs.read(addr).map(|byte| {
            let mut out = (byte & !CARD_STATUS_ABSENT) | controls.card.status_bits();
            if config.board == Board::Mvs {
                out = (out & !0x0f)
                    | controls
                        .peripherals
                        .read_status_b_buttons(config.controller, controls.regs.inputs);
            }
            out
        }),
        Region::Inputs300 | Region::Link320 | Region::Inputs340 | Region::Status380 => {
            controls.regs.read(addr)
        }
        Region::Card => config.has_card_slot().then_some(CARD_OPEN_BYTE),
        Region::Backup => memory
            .backup
            .as_ref()
            .and_then(|ram| stored(lane, Store::Backup, ram.bytes(), mvs::backup_index(addr))),
        Region::Palette => stored(
            lane,
            Store::Palette,
            memory.video.palette_bytes(),
            palette_index(memory.video.bank(), addr),
        ),
        Region::Lspc | Region::Latch | Region::Open => None,
    }
}

/// A 68000 cycle that only touches RAM or ROM. Shared registers, the LSPC,
/// the palette, the latch and an open-bus read stay on the scheduler: the
/// open-bus value is the prefetch word, which is known when the effect
/// commits and not while the CPU is inside `run`.
pub(super) fn private_main(
    memory: &mut Memory,
    controls: &Controls,
    config: &NeoGeoConfig,
    req: &CycleReq,
) -> Option<u32> {
    if matches!(req.kind, CycleKind::Pin | CycleKind::Iack) {
        return None;
    }
    let addr = req.addr & 0xff_ffff;
    let word = req.size == Size::Word;
    let region = map::decode(addr);
    let active = controls.active_slot();
    // A linkable cartridge's `$200000`/`$200001` window mutates device state on
    // reads, and with a cable on writes too, so both stay on the scheduler by
    // returning before the write/ROM fast paths below.
    if config.cart_link_active_at(active) && CartLink::claims(addr) {
        return None;
    }
    // `BrezzaSoft` cartridge RAM and V-Liner input ports stay on the scheduler
    // so mutable RAM and live inputs never mix with batched ROM reads.
    if matches!(region, Region::PBanked | Region::PBankSelect) {
        let cart_ram_profile = config.cart_ram_profile_at(active);
        if (cart_ram_profile.has_ram() && cart_ram::claims_ram(addr))
            || (cart_ram_profile.has_vliner_io() && cart_ram::claims_vliner_io(addr))
        {
            return None;
        }
    }
    let rom = matches!(
        region,
        Region::Vectors | Region::Bios | Region::PFixed | Region::PBanked | Region::PBankSelect
    );
    if req.kind.is_write() {
        if region != Region::WorkRam {
            return None;
        }
        let [lo, hi, ..] = req.data.to_le_bytes();
        write_ram(
            &mut memory.ram[WORK],
            work_offset(addr),
            word,
            u16::from_le_bytes([lo, hi]),
            Store::Work,
            None,
        );
        return Some(req.data);
    }
    // Registers, the palette and the LSPC can change at a deadline that this
    // cycle has not reached yet. Only RAM and ROM are stable for the window.
    if region != Region::WorkRam && !rom {
        return None;
    }
    // Runtime protection reads that mutate chip pins or counters stay on the
    // scheduler (`main_effect`) so Play and Observed runs stay identical.
    if matches!(region, Region::PBanked | Region::PBankSelect) {
        match config.protection_at(active) {
            ProtectionKind::ProCt0 => return None,
            ProtectionKind::MslugxSerial if MslugxSerial::claims(addr) => return None,
            kind => {
                if let Some(variant) = kind.sma_variant()
                    && SmaDevice::claims_rng(variant, addr)
                {
                    return None;
                }
            }
        }
    }
    if word {
        let hi = read_main_byte(memory, controls, config, addr & !1, 0, None)?;
        let lo = read_main_byte(memory, controls, config, addr | 1, 0, None)?;
        Some(u32::from(u16::from_be_bytes([hi, lo])))
    } else {
        read_main_byte(memory, controls, config, addr, 0, None).map(u32::from)
    }
}

fn sound_ram_offset(addr: u16) -> Option<usize> {
    addr.checked_sub(0xf800).map(usize::from)
}

fn write_sound(memory: &mut Memory, addr: u16, data: u8, selected: Option<&mut Selection>) {
    if let Some(offset) = sound_ram_offset(addr) {
        assert!(memory.ram[SOUND_RAM].set(offset, data));
        if let Some(tap) = selected {
            tap.select(0, Store::SoundRam, offset);
        }
    } else if let Some(tap) = selected {
        tap.ignored();
    }
}

fn read_sound(
    memory: &Memory,
    controls: &Controls,
    config: &NeoGeoConfig,
    addr: u16,
    rom_from_cartridge: bool,
    selected: Option<&mut Selection>,
) -> u8 {
    let lane = selected.map(|s| (s, 0));
    if let Some(offset) = sound_ram_offset(addr) {
        return stored(lane, Store::SoundRam, memory.ram[SOUND_RAM].bytes(), offset).unwrap();
    }
    if addr < 0x8000 && !rom_from_cartridge {
        return config
            .firmware
            .sm1()
            .and_then(|sm1| {
                stored(
                    lane,
                    Store::BoardSm1,
                    sm1,
                    usize::from(addr) & (sm1.len() - 1),
                )
            })
            .unwrap_or(0);
    }
    let active = controls.active_slot();
    config.cartridge_at(active).map_or(map::OPEN_BUS, |cart| {
        controls.slots[active]
            .banks
            .m1_offset(cart.m1.len(), addr)
            .and_then(|offset| stored(lane, Store::M1, &cart.m1, offset))
            .unwrap_or(0)
    })
}

/// A Z80 memory cycle. Port I/O stays on the scheduler.
pub(super) fn private_sound(
    memory: &mut Memory,
    controls: &Controls,
    config: &NeoGeoConfig,
    req: &CycleReq,
) -> Option<u32> {
    if !matches!(
        req.kind,
        CycleKind::Fetch | CycleKind::Read | CycleKind::Write
    ) {
        return None;
    }
    let [lo, hi, ..] = req.addr.to_le_bytes();
    let addr = u16::from_le_bytes([lo, hi]);
    let source = controls.z80_rom_from_cartridge(config.board);
    if req.kind == CycleKind::Write {
        let data = req.data.to_le_bytes()[0];
        write_sound(memory, addr, data, None);
        return Some(u32::from(data));
    }
    Some(u32::from(read_sound(
        memory, controls, config, addr, source, None,
    )))
}

/// The extra 68000 clocks of one cycle: the board's wait states (quirk 18).
pub(super) fn wait_clocks(req: &CycleReq) -> u32 {
    match req.kind {
        CycleKind::Pin | CycleKind::Iack => 0,
        _ => u32::from(map::wait_clocks(map::decode(req.addr))),
    }
}

// The lane selections remain authoritative for storage, including the Q1
// and Q5 overlays. Also report selector aliases and the boundaries at which
// a linear projection of the sampled offset would cease to be valid.
fn fetch_window(
    c: &Controls,
    config: &NeoGeoConfig,
    master: u8,
    addr: u32,
) -> top_bus::observe::FetchWindow {
    use top_cart::neogeo::z80_banking::{WINDOW_BASE, WINDOW_SIZE};
    use top_neogeo::protection::Kof98Overlay;
    let active = c.active_slot();
    let state = &c.slots[active];
    let mut bank = None;
    let aligned = |width: u32| {
        let start = addr & !(width - 1);
        start..start + width
    };
    let range = if master == SOUND {
        if addr >= 0xf800 {
            0xf800..0x1_0000
        } else if let Some(i) = WINDOW_BASE.iter().position(|&base| addr >= u32::from(base)) {
            bank = Some(u32::from(state.banks.banks()[i]));
            aligned(u32::try_from(WINDOW_SIZE[i]).expect("ZMC window"))
        } else {
            0..0x8000
        }
    } else {
        match map::decode(addr) {
            Region::Vectors => 0..0x80,
            Region::PFixed => {
                let mut range = 0x80..0x10_0000;
                if !state.protection.kof98.is_power_on() {
                    split(
                        &mut range,
                        addr,
                        Kof98Overlay::OVERLAY_START,
                        Kof98Overlay::OVERLAY_END + 1,
                    );
                }
                range
            }
            Region::PBanked | Region::PBankSelect => {
                let (range, selector) = banked_window(config, state, active, addr);
                bank = selector;
                range
            }
            Region::WorkRam | Region::Backup => aligned(0x1_0000),
            Region::Bios => aligned(0x2_0000),
            Region::Palette => aligned(0x2000),
            _ => addr..addr + 1,
        }
    };
    top_bus::observe::FetchWindow {
        first: range.start,
        end: range.end,
        bank,
        slot: c.displays.active_slot(),
    }
}

fn banked_window(
    config: &NeoGeoConfig,
    state: &SlotState,
    active: usize,
    addr: u32,
) -> (core::ops::Range<u32>, Option<u32>) {
    let mut bank = None;
    let mut range = 0x20_0000..0x30_0000;
    if let Some(cart) = config.cartridge_at(active) {
        if config.cart_link_active_at(active) {
            split(
                &mut range,
                addr,
                mvs::LINK_STATUS_PORT,
                mvs::LINK_DATA_PORT + 1,
            );
        }
        if cart.cart_ram.has_ram() {
            split(
                &mut range,
                addr,
                cart_ram::CART_RAM_START,
                cart_ram::CART_RAM_END + 1,
            );
        }
        if cart.cart_ram.has_vliner_io() {
            for port in [cart_ram::VLINER_PANEL_ADDR, cart_ram::VLINER_AUX_ADDR] {
                split(&mut range, addr, port, port + 2);
            }
        }
        if cart.protection == ProtectionKind::MslugxSerial {
            split(
                &mut range,
                addr,
                MslugxSerial::WINDOW_START,
                MslugxSerial::WINDOW_END + 1,
            );
        }
        bank = Some(u32::from(state.pwin.bank()));
        if cart.protection == ProtectionKind::Pvc {
            split(
                &mut range,
                addr,
                PvcDevice::RAM_START,
                PvcDevice::RAM_END + 1,
            );
            bank = Some(state.protection.pvc.bank_base());
        } else if let Some(variant) = cart.protection.sma_variant() {
            split(&mut range, addr, SmaDevice::ID_ADDR, SmaDevice::ID_ADDR + 2);
            if let Some((a, b)) = SmaDevice::rng_addresses(variant) {
                for port in [a, b] {
                    split(&mut range, addr, port, port + 2);
                }
            }
            if !state.protection.sma.plain_latch_active() {
                bank = Some(u32::from(state.protection.sma.bank_index()));
            }
        }
        if cart.cart_ram.has_ram() && cart_ram::claims_ram(addr)
            || cart.protection == ProtectionKind::Pvc && addr >= PvcDevice::RAM_START
        {
            bank = None;
        }
    }
    (range, bank)
}

fn split(range: &mut core::ops::Range<u32>, addr: u32, start: u32, end: u32) {
    if addr < start {
        range.end = range.end.min(start);
    } else if addr >= end {
        range.start = range.start.max(end);
    } else {
        range.start = range.start.max(start);
        range.end = range.end.min(end);
    }
}
