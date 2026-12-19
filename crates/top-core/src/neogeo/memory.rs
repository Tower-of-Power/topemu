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

use super::{MAIN, NeoGeoConfig, NeoGeoMachine};
use crate::{
    Exec, Execution, Resource,
    profile::{Hooks, Stage},
};
use top_bus::{
    Apply, Class, CycleKind, CycleReq, CycleStatus, Filter, Master, ProbeEvent, Receiving, Size,
    SourceId, Transaction,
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
};
use top_state::{MemBlock, MemClass, MemId, pod_struct};
use top_time::Time;

/// Work RAM, 64 KiB, mirrored through `$1FFFFF`.
pub(super) const WORK: usize = 0;
/// Z80 RAM, 2 KiB at `$F800`.
pub(super) const SOUND_RAM: usize = 1;
const PATH: [u8; 4] = *b"NCBD";
/// The cabinet instance path (`NGMV`): the durable backup RAM block key 1.
pub(super) const CABINET_PATH: [u8; 4] = *b"NCMV";
/// The memory-card instance path (`NGMC`): the durable 2 KiB card block key 1.
pub(super) const CARD_PATH: [u8; 4] = *b"NCMC";
/// The cartridge slot 0 instance path (`NGCR`): volatile `NEO-PVC` RAM block
/// key 1 and durable `BrezzaSoft` cartridge RAM block key 2.
pub(super) const SLOT_PATH: [u8; 4] = *b"NCS0";
const BLOCKS: [usize; 2] = [0x1_0000, 0x800];

/// Everything of the board that changes at run time and is not a block.
#[derive(Clone, Copy)]
pub(super) struct Controls {
    pub(super) records: [Transaction; 2],
    pub(super) regs: Registers,
    pub(super) ipl: Receiving<0>,
    pub(super) pwin: PWindows,
    pub(super) banks: Z80Banks,
    /// Coin counters and lockouts (`NGMV`). Inert on the AES.
    pub(super) cabinet: Cabinet,
    /// The uPD4990A (`NGRT`). Inert on the AES.
    pub(super) rtc: Upd4990a,
    /// The 2 KiB JEIDA memory-card slot (`NGMC`). Serves both AES and MVS.
    pub(super) card: MemoryCard,
    /// Cartridge multi-play link window (`NGCR` v5). Inert unless `LinkProfile::Linkable`.
    pub(super) cart_link: CartLink,
    /// Cartridge runtime protection devices (`NGCR` v5, S-NG-PROT R1–R5).
    pub(super) protection: ProtectionState,
    /// V-Liner cartridge input ports (`NGCR` v5, S-NG-PROT R6). Inert unless
    /// `CartRamProfile::Ram8KVlinerIo`.
    pub(super) vliner_io: VlinerIo,
    /// Controller-select latch (`$380001`) and S-NG-MVS special peripherals
    /// (`NGCT` v5, I-NG-PAD2 #931).
    pub(super) peripherals: Peripherals,
}

pod_struct!(Controls {
    1 => records: [Transaction; 2], 2 => regs: Registers, 3 => ipl: Receiving<0>,
    4 => pwin: PWindows, 5 => banks: Z80Banks, 6 => cabinet: Cabinet, 7 => rtc: Upd4990a,
    8 => card: MemoryCard, 9 => cart_link: CartLink, 10 => protection: ProtectionState,
    11 => vliner_io: VlinerIo, 12 => peripherals: Peripherals,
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
            pwin: PWindows::new(),
            banks: Z80Banks::linear(),
            cabinet: Cabinet::power_on(cabinet.fit),
            rtc: cabinet.seed,
            card: MemoryCard::power_on(card.inserted, card.write_protected),
            cart_link: CartLink::power_on(),
            protection: ProtectionState::power_on(),
            vliner_io: VlinerIo::power_on(),
            peripherals: Peripherals::power_on(),
        }
    }

    /// A soft reset: in-flight cycles are cancelled, the register file, the
    /// bank latch, the Z80 banks, the cartridge link window and `NEO-SMA`
    /// (RNG `$2345`, bank offset `0`, S-NG-PROT quirk 27) return to their
    /// start state. The lockouts engage again (S-NG-MVS quirk 6). The backup
    /// RAM, the counters, the battery-backed chip, the physical memory card,
    /// the PRO-CT0 / KOF98 / Metal Slug X / NEO-PVC devices and the live
    /// V-Liner operator panel inputs keep their state (S-NG-MVS quirks 7, 17,
    /// card quirk 9, and S-NG-PROT U-2433, U-2434, U-2435, U-2436, R6 quirk
    /// 51); only the card bank output clears.
    pub(super) fn reset(&mut self, at: u64, fit: mvs::Fit) {
        self.records = [Transaction::default(); 2];
        self.regs.reset(at);
        self.pwin = PWindows::new();
        self.banks = Z80Banks::linear();
        self.cabinet.reset(fit);
        self.card.reset();
        self.cart_link.reset();
        self.protection.sma.reset();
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
    /// The 8 KiB volatile `NEO-PVC` cartridge RAM, key 1 of slot 0 (`NCS0`).
    pub(super) pvc_ram: Option<MemBlock>,
    /// Optional 8 KiB `BrezzaSoft` battery RAM, durable key 2 of slot 0 (`NCS0`).
    pub(super) cart_ram: Option<MemBlock>,
}

impl Memory {
    pub(super) fn new(
        board: Board,
        cart_ram_profile: CartRamProfile,
        backup: Option<&[u8]>,
        card_image: Option<&[u8]>,
        cart_ram_image: Option<&[u8]>,
        has_pvc: bool,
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
        let mut video = Lspc::with_grid(board.lspc_grid());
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
        let pvc_ram = has_pvc.then(|| {
            MemBlock::new(
                MemId {
                    path: SLOT_PATH,
                    key: 1,
                },
                MemClass::Volatile,
                PvcDevice::RAM_BYTES,
            )
        });
        let cart_ram = cart_ram_profile.has_ram().then(|| {
            let mut block = MemBlock::new(
                MemId {
                    path: SLOT_PATH,
                    key: 2,
                },
                MemClass::Durable,
                CART_RAM_8K_BYTES,
            );
            if let Some(image) = cart_ram_image {
                assert!(block.write(0, image));
            }
            block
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

/// The LSPC's graphics fetches in the state of the latch.
pub(super) fn fetch<'a>(config: &'a NeoGeoConfig, c: &Controls) -> CartridgeFetch<'a> {
    let cart = config.cartridge.as_ref();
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
        read_main_byte(&self.memory, &self.controls, &self.config, addr, at)
    }

    fn bus_read_byte(&mut self, addr: u32, at: u64) -> Option<u8> {
        if matches!(map::decode(addr), Region::PBanked | Region::PBankSelect) {
            if self.config.cart_link_active()
                && let Some(byte) = self.controls.cart_link.read(addr)
            {
                return Some(byte);
            }
            let cart_ram_profile = self.config.cart_ram_profile();
            if !(cart_ram_profile.has_ram() && cart_ram::claims_ram(addr))
                && !(cart_ram_profile.has_vliner_io() && cart_ram::claims_vliner_io(addr))
            {
                match self.config.protection() {
                    ProtectionKind::ProCt0 => {
                        return Some(self.controls.protection.pro_ct0.read_byte(addr));
                    }
                    ProtectionKind::MslugxSerial if MslugxSerial::claims(addr) => {
                        let [hi, lo] = self.read_mslugx_serial().to_be_bytes();
                        return Some(if addr & 1 == 0 { hi } else { lo });
                    }
                    kind => {
                        if let Some(variant) = kind.sma_variant()
                            && SmaDevice::claims_rng(variant, addr)
                        {
                            return Some(self.controls.protection.sma.read_rng_byte(addr));
                        }
                    }
                }
            }
        }
        self.read_byte(addr, at)
    }

    fn bus_read_word(&mut self, addr: u32, at: u64) -> Option<u16> {
        match map::decode(addr) {
            Region::Lspc => {
                return (addr & 1 == 0)
                    .then(|| self.memory.video.port_read(addr as usize & 15, at));
            }
            Region::Card => {
                if !self.config.has_card_slot() {
                    return None;
                }
                return Some(self.controls.card.read_word(
                    self.memory.card.bytes(),
                    addr,
                    self.controls.regs.latch.card_normal_space(),
                ));
            }
            Region::PBanked | Region::PBankSelect => {
                let cart_ram_profile = self.config.cart_ram_profile();
                if !(cart_ram_profile.has_ram() && cart_ram::claims_ram(addr))
                    && !(cart_ram_profile.has_vliner_io() && cart_ram::claims_vliner_io(addr))
                {
                    match self.config.protection() {
                        ProtectionKind::ProCt0 => {
                            return Some(self.controls.protection.pro_ct0.read_word(addr));
                        }
                        ProtectionKind::MslugxSerial if MslugxSerial::claims(addr) => {
                            return Some(self.read_mslugx_serial());
                        }
                        kind => {
                            if let Some(variant) = kind.sma_variant() {
                                if (addr & 0xff_ffff) == SmaDevice::ID_ADDR {
                                    return Some(SmaDevice::ID_VALUE);
                                }
                                if SmaDevice::claims_rng(variant, addr) {
                                    return Some(self.controls.protection.sma.read_rng_word());
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        let hi = self.bus_read_byte(addr & !1, at);
        let lo = self.bus_read_byte(addr | 1, at);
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

    fn open_lane(&self, addr: u32) -> u8 {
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

    pub(super) fn main_bus(&mut self, req: &CycleReq, at: u64) -> (u32, CycleStatus) {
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
            self.main_write(addr, word, req.data, at);
            return (req.data, CycleStatus::Ok);
        }
        let value = if word {
            self.bus_read_word(addr, at)
        } else if map::decode(addr) == Region::Lspc {
            // The even byte of the status word.
            (addr & 1 == 0).then(|| self.memory.video.port_read(addr as usize & 15, at) >> 8)
        } else {
            self.bus_read_byte(addr, at).map(u16::from)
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

    fn read_mslugx_serial(&mut self) -> u16 {
        let work = self.memory.ram[WORK].bytes();
        let index = u16::from_be_bytes([
            work[MslugxSerial::WORK_RAM_INDEX_ADDR],
            work[MslugxSerial::WORK_RAM_INDEX_ADDR + 1],
        ]);
        let (p, hack_enabled) = self
            .config
            .cartridge
            .as_ref()
            .map_or((&[][..], false), |c| {
                (&c.p, c.mslugx_workram_hack == MslugxWorkRamHack::Enabled)
            });
        self.controls
            .protection
            .mslugx
            .read_word(p, index, hack_enabled)
    }

    fn write_cartridge_banked(
        &mut self,
        region: Region,
        addr: u32,
        word: bool,
        hi: u8,
        lo: u8,
        value: u16,
    ) {
        if region == Region::PBanked && self.config.cart_link_active() {
            if word {
                self.controls.cart_link.write(addr & !1, hi);
                self.controls.cart_link.write(addr | 1, lo);
            } else {
                self.controls.cart_link.write(addr, lo);
            }
            return;
        }
        if region == Region::PBanked
            && self.config.cart_ram_profile().has_ram()
            && cart_ram::claims_ram(addr)
        {
            let ram = self.memory.cart_ram.as_mut().expect("cartridge 8K RAM");
            if word {
                assert!(ram.set(cart_ram::ram_index(addr & !1), hi));
                assert!(ram.set(cart_ram::ram_index(addr | 1), lo));
            } else {
                assert!(ram.set(cart_ram::ram_index(addr), lo));
            }
            return;
        }
        match self.config.protection() {
            ProtectionKind::ProCt0 => {
                let bus_data = if word {
                    value
                } else {
                    u16::from_be_bytes([lo, lo])
                };
                self.controls.protection.pro_ct0.write(addr, bus_data);
            }
            ProtectionKind::Kof98Overlay => {
                if region == Region::PBankSelect {
                    let p_len = self.config.p_len();
                    self.controls.pwin.write(p_len, value);
                } else {
                    self.controls.protection.kof98.write(addr, word, value);
                }
            }
            ProtectionKind::MslugxSerial => {
                if region == Region::PBankSelect {
                    let p_len = self.config.p_len();
                    self.controls.pwin.write(p_len, value);
                } else if MslugxSerial::claims(addr) {
                    self.controls.protection.mslugx.write(addr, word, value);
                }
            }
            ProtectionKind::Pvc => {
                let ram = self.memory.pvc_ram.as_mut().expect("NEO-PVC RAM");
                write_pvc(&mut self.controls.protection.pvc, ram, addr, word, hi, lo);
            }
            ProtectionKind::None => {
                if region == Region::PBankSelect {
                    let p_len = self.config.p_len();
                    self.controls.pwin.write(p_len, value);
                }
            }
            kind => {
                if let Some(variant) = kind.sma_variant() {
                    if SmaDevice::claims_bank_reg(variant, addr) {
                        // Word writes select the SMA bank; byte writes are ignored (quirk 26).
                        self.controls
                            .protection
                            .sma
                            .write_bank(variant, word, value);
                    } else if region == Region::PBankSelect {
                        // MAME contract (quirk 28): other addresses in $2FFFF0..=$2FFFFF
                        // keep the plain P bank latch active.
                        let p_len = self.config.p_len();
                        self.controls.pwin.write(p_len, value);
                        self.controls.protection.sma.set_plain_latch(true);
                    }
                }
            }
        }
    }

    fn main_write(&mut self, addr: u32, word: bool, data: u32, at: u64) {
        let [lo, hi, ..] = data.to_le_bytes();
        let value = if word {
            u16::from_be_bytes([hi, lo])
        } else {
            u16::from(lo)
        };
        let region = map::decode(addr);
        match region {
            Region::WorkRam => write_work(&mut self.memory, addr, word, data),
            Region::PBanked | Region::PBankSelect => {
                self.write_cartridge_banked(region, addr, word, hi, lo, value);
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
                    }
                } else if self.config.board == Board::Mvs && addr == RTC_WRITE_PORT {
                    self.controls.rtc.write(lo, at);
                } else if self.config.board == Board::Mvs {
                    self.controls.cabinet.write(self.config.cabinet.fit, addr);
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
                }
            }
            Region::Backup if self.config.board == Board::Mvs => {
                // The battery RAM follows latch Q6 (SYS quirk 2); an ignored write is
                // an attempt, not a change.
                if self.controls.regs.latch.sram_writable() {
                    let index = mvs::backup_index(addr);
                    let ram = self.memory.backup.as_mut().expect("MVS backup RAM");
                    if word {
                        assert!(ram.set(index, hi));
                        assert!(ram.set(index | 1, lo));
                    } else {
                        assert!(ram.set(index, lo));
                    }
                }
            }
            Region::Inputs300 | Region::Link320 | Region::Inputs340 => {
                self.controls.regs.write(addr, word, value, at);
            }
            Region::Latch => {
                if let Applied::Latch(_) = self.controls.regs.write(addr, word, value, at) {
                    let latch = self.controls.regs.latch;
                    self.memory.video.set_shadow(latch.shadow());
                    self.memory.video.select_bank(latch.palette_bank());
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
                let offset = addr as usize & (PALETTE_BANK_BYTES - 1);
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
            _ => {}
        }
    }

    pub(super) fn z80_peek(&self, addr: u16) -> u8 {
        self.z80_read(addr, self.rom_source())
    }

    fn rom_source(&self) -> bool {
        self.controls
            .regs
            .latch
            .cartridge_source(self.config.board.has_system_pair())
    }

    fn z80_read(&self, addr: u16, rom_from_cartridge: bool) -> u8 {
        let c = &self.controls;
        if addr >= 0xf800 {
            return self.memory.ram[SOUND_RAM].bytes()[usize::from(addr - 0xf800)];
        }
        if addr < 0x8000 && !rom_from_cartridge {
            return self
                .config
                .firmware
                .sm1()
                .map_or(0, |sm1| sm1[usize::from(addr) & (sm1.len() - 1)]);
        }
        self.config
            .cartridge
            .as_ref()
            .map_or(0, |cart| c.banks.read_m1(&cart.m1, addr))
    }

    pub(super) fn sound_bus(
        &mut self,
        req: &CycleReq,
        at: u64,
        rom_from_cartridge: bool,
    ) -> (u32, CycleStatus) {
        let [lo, hi, ..] = req.addr.to_le_bytes();
        let addr = u16::from_le_bytes([lo, hi]);
        let data = req.data.to_le_bytes()[0];
        let sampled = match req.kind {
            CycleKind::Fetch | CycleKind::Read => self.z80_read(addr, rom_from_cartridge),
            CycleKind::Write => {
                if addr >= 0xf800 {
                    assert!(self.memory.ram[SOUND_RAM].set(usize::from(addr - 0xf800), data));
                }
                data
            }
            CycleKind::IoRead => match lo {
                0 => self.controls.regs.link.take(at),
                4..=7 => self.audio.chip.read(lo),
                // The bank comes from the high address byte. The value read is unused.
                8..=0xb => {
                    self.controls.banks.select(addr);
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
                    _ => {}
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
        let hooks = exec.exec.hooks();
        let (data, status) = if master == MAIN {
            let _scope = hooks.scope(match map::decode(req.addr) {
                Region::Lspc | Region::Palette => Stage::LspcTiming,
                _ => Stage::BusDecode,
            });
            self.main_bus(&req, at)
        } else {
            let _scope = hooks.scope(match (req.kind, req.addr.to_le_bytes()[0]) {
                (CycleKind::IoRead | CycleKind::IoWrite, 4..=7) => Stage::Ym2610,
                _ => Stage::BusDecode,
            });
            let result = self.sound_bus(&req, at, rom_from_cartridge);
            if exec.wants_neo_bus() && req.kind == CycleKind::IoWrite {
                let port = req.addr.to_le_bytes()[0];
                if (4..=7).contains(&port) {
                    exec.neo_bus(top_bus::NeoBusEvent::YmWrite {
                        port: port - 4,
                        value: req.data.to_le_bytes()[0],
                        at,
                    });
                }
            }
            result
        };
        let record = &mut self.controls.records[index];
        record.mark_sample_taken();
        assert!(record.apply_effect(data, status));
        exec.apply(
            resource(master),
            &Apply {
                source: SourceId::Master(master),
                class: if req.kind.is_write() {
                    Class::Change
                } else {
                    Class::Sample
                },
                at: exec.time(at),
                order: master,
                addr: req.addr,
                written: req.data,
                sampled: data,
                status,
            },
        );
        if X::OBSERVED && exec.stopping() {
            exec.probe(&ProbeEvent::After {
                master,
                addr: req.addr,
                size: req.size,
                pc: None,
                kind: req.kind,
                data,
                at,
            });
        }
        Some(req)
    }
}

fn write_pvc(pvc: &mut PvcDevice, ram: &mut MemBlock, addr: u32, word: bool, hi: u8, lo: u8) {
    let masked = addr & 0xff_ffff;
    if !(PvcDevice::RAM_START..=PvcDevice::RAM_END).contains(&masked) {
        return;
    }
    // RAM-first write (S-NG-PROT quirk 30): update big-endian bytes before side effects.
    if word {
        let base = ((masked & !1) - PvcDevice::RAM_START) as usize;
        assert!(ram.set(base, hi));
        assert!(ram.set(base | 1, lo));
    } else {
        let off = (masked - PvcDevice::RAM_START) as usize;
        assert!(ram.set(off, lo));
    }
    let trigger_addr = if word { masked & !1 } else { masked };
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

fn write_work(memory: &mut Memory, addr: u32, word: bool, data: u32) {
    // `b0` is the first little-endian byte of the bus word, `b1` the next.
    let [b0, b1, ..] = data.to_le_bytes();
    let index = addr as usize & 0xffff;
    let ram = &mut memory.ram[WORK];
    if word {
        assert!(ram.set(index, b1));
        assert!(ram.set(index | 1, b0));
    } else {
        assert!(ram.set(index, b0));
    }
}

fn read_main_byte(
    memory: &Memory,
    controls: &Controls,
    config: &NeoGeoConfig,
    addr: u32,
    at: u64,
) -> Option<u8> {
    let cart = config.cartridge.as_ref();
    match map::decode(addr) {
        Region::Vectors if controls.regs.latch.cartridge_vectors() && cart.is_some() => {
            cart.map(|cart| PWindows::read_fixed(&cart.p, addr))
        }
        Region::Vectors | Region::Bios => Some(config.firmware.bios_byte(addr)),
        Region::PFixed => Some(cart.map_or(map::OPEN_BUS, |cart| {
            let overlaid = if cart.protection == ProtectionKind::Kof98Overlay {
                controls.protection.kof98.read_byte(addr)
            } else {
                None
            };
            overlaid.unwrap_or_else(|| PWindows::read_fixed(&cart.p, addr))
        })),
        Region::PBanked | Region::PBankSelect => {
            if config.cart_link_active()
                && let Some(byte) = controls.cart_link.peek(addr)
            {
                return Some(byte);
            }
            match cart {
                None => Some(map::OPEN_BUS),
                Some(cart) => {
                    if cart.cart_ram.has_ram() && cart_ram::claims_ram(addr) {
                        return memory
                            .cart_ram
                            .as_ref()
                            .map(|ram| ram.bytes()[cart_ram::ram_index(addr)]);
                    }
                    if cart.cart_ram.has_vliner_io()
                        && let Some(byte) = controls.vliner_io.read_byte(addr)
                    {
                        return Some(byte);
                    }
                    match cart.protection {
                        ProtectionKind::ProCt0 => Some(controls.protection.pro_ct0.peek_byte(addr)),
                        // Metal Slug X serial reads advance the counter, so a peek
                        // answers nothing (ADR-0021).
                        ProtectionKind::MslugxSerial if MslugxSerial::claims(addr) => None,
                        ProtectionKind::Pvc => {
                            let ram = memory.pvc_ram.as_ref().map_or(&[][..], MemBlock::bytes);
                            Some(controls.protection.pvc.read_byte(&cart.p, ram, addr))
                        }
                        kind => match kind.sma_variant() {
                            Some(variant) => {
                                if let Some(byte) = SmaDevice::id_byte(addr) {
                                    Some(byte)
                                } else if SmaDevice::claims_rng(variant, addr) {
                                    // RNG reads advance the LFSR, so a peek answers nothing (ADR-0021).
                                    None
                                } else if controls.protection.sma.plain_latch_active() {
                                    Some(controls.pwin.read_banked(&cart.p, addr))
                                } else {
                                    Some(
                                        controls.protection.sma.read_banked(variant, &cart.p, addr),
                                    )
                                }
                            }
                            None => Some(controls.pwin.read_banked(&cart.p, addr)),
                        },
                    }
                }
            }
        }
        Region::WorkRam => Some(memory.ram[WORK].bytes()[addr as usize & 0xffff]),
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
            .map(|ram| ram.bytes()[mvs::backup_index(addr)]),
        Region::Palette => memory
            .video
            .palette_bytes()
            .get(palette_index(memory.video.bank(), addr))
            .copied(),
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
    // A linkable cartridge's `$200000`/`$200001` window mutates device state on
    // reads and routes writes through the device (and LINK2 #1065 will mutate
    // state on command writes too), so both reads and writes stay on the
    // scheduler by returning before the write/ROM fast paths below.
    if config.cart_link_active() && CartLink::claims(addr) {
        return None;
    }
    // `BrezzaSoft` cartridge RAM and V-Liner input ports stay on the scheduler
    // so mutable RAM and live inputs never mix with batched ROM reads.
    if matches!(region, Region::PBanked | Region::PBankSelect) {
        let cart_ram_profile = config.cart_ram_profile();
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
        write_work(memory, addr, word, req.data);
        return Some(req.data);
    }
    // Registers, the palette and the LSPC can change at a deadline that this
    // cycle has not reached yet. Only RAM and ROM are stable for the window.
    if region != Region::WorkRam && !rom {
        return None;
    }
    // Runtime protection reads that mutate chip pins or counters stay on the
    // scheduler (`main_bus`) so Play and Observed runs stay identical.
    if matches!(region, Region::PBanked | Region::PBankSelect) {
        match config.protection() {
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
        let hi = read_main_byte(memory, controls, config, addr & !1, 0)?;
        let lo = read_main_byte(memory, controls, config, addr | 1, 0)?;
        Some(u32::from(u16::from_be_bytes([hi, lo])))
    } else {
        read_main_byte(memory, controls, config, addr, 0).map(u32::from)
    }
}

fn read_sound(
    memory: &Memory,
    controls: &Controls,
    config: &NeoGeoConfig,
    addr: u16,
    rom_from_cartridge: bool,
) -> u8 {
    if addr >= 0xf800 {
        return memory.ram[SOUND_RAM].bytes()[usize::from(addr - 0xf800)];
    }
    if addr < 0x8000 && !rom_from_cartridge {
        return config
            .firmware
            .sm1()
            .map_or(0, |sm1| sm1[usize::from(addr) & (sm1.len() - 1)]);
    }
    config
        .cartridge
        .as_ref()
        .map_or(0, |cart| controls.banks.read_m1(&cart.m1, addr))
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
    let source = controls
        .regs
        .latch
        .cartridge_source(config.board.has_system_pair());
    if req.kind == CycleKind::Write {
        let data = req.data.to_le_bytes()[0];
        if addr >= 0xf800 {
            assert!(memory.ram[SOUND_RAM].set(usize::from(addr - 0xf800), data));
        }
        return Some(u32::from(data));
    }
    Some(u32::from(read_sound(
        memory, controls, config, addr, source,
    )))
}

/// The extra 68000 clocks of one cycle: the board's wait states (quirk 18).
pub(super) fn wait_clocks(req: &CycleReq) -> u32 {
    match req.kind {
        CycleKind::Pin | CycleKind::Iack => 0,
        _ => u32::from(map::wait_clocks(map::decode(req.addr))),
    }
}
