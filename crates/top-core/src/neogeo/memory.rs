// SPDX-License-Identifier: MPL-2.0
//! The 68000 and Z80 maps of the cartridge boards, applied to the devices.
//!
//! Decode is `top_neogeo::map`. Reads here never change state, so the debugger
//! peek and the bus read agree at the same instant (the calendar bits of
//! `320001` are a function of time). A write returns to the register file, the
//! cabinet, the calendar, the backup RAM, the LSPC, the palette, work RAM and
//! the cartridge latch.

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
    FixBank, MslugxWorkRamHack, PWindows, ProtectionKind, z80_banking::Z80Banks,
};
use top_lspc::{Lanes, Lspc, PALETTE_BANK_BYTES};
use top_neogeo::{
    fetch::CartridgeFetch,
    irq::Interrupts,
    map::{self, Region},
    mvs::{self, Cabinet},
    profile::Board,
    protection::{MslugxSerial, ProtectionState},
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
    /// Cartridge runtime protection devices (`NGCR` v2, S-NG-PROT R3–R5).
    pub(super) protection: ProtectionState,
}

pod_struct!(Controls {
    1 => records: [Transaction; 2], 2 => regs: Registers, 3 => ipl: Receiving<0>,
    4 => pwin: PWindows, 5 => banks: Z80Banks, 6 => cabinet: Cabinet, 7 => rtc: Upd4990a,
    8 => protection: ProtectionState,
});

impl Controls {
    pub(super) fn new(board: Board, at: u64, cabinet: &super::CabinetConfig) -> Self {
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
            protection: ProtectionState::power_on(),
        }
    }

    /// A soft reset: in-flight cycles are cancelled, the register file, the
    /// bank latch and the Z80 banks return to their start state. The lockouts
    /// engage again (S-NG-MVS quirk 6). The backup RAM, the counters, the
    /// battery-backed chip and the runtime protection devices keep their state
    /// (S-NG-MVS quirks 7 and 17; S-NG-PROT U-2434, U-2435, U-2436).
    pub(super) fn reset(&mut self, at: u64, fit: mvs::Fit) {
        self.records = [Transaction::default(); 2];
        self.regs.reset(at);
        self.pwin = PWindows::new();
        self.banks = Z80Banks::linear();
        self.cabinet.reset(fit);
    }
}

pub(super) struct Memory {
    pub(super) ram: [MemBlock; BLOCKS.len()],
    pub(super) video: Lspc,
    /// The MVS battery RAM, 64 KiB, durable key 1 of the cabinet instance.
    pub(super) backup: Option<MemBlock>,
}

impl Memory {
    pub(super) fn new(board: Board, backup: Option<&[u8]>) -> Self {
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
        Self { ram, video, backup }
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
        let c = &self.controls;
        let cart = self.config.cartridge.as_ref();
        match map::decode(addr) {
            Region::Vectors if c.regs.latch.cartridge_vectors() && cart.is_some() => {
                cart.map(|cart| PWindows::read_fixed(&cart.p, addr))
            }
            Region::Vectors | Region::Bios => Some(self.config.firmware.bios_byte(addr)),
            Region::PFixed => Some(cart.map_or(0xff, |cart| {
                let overlaid = if cart.protection == ProtectionKind::Kof98Overlay {
                    c.protection.kof98.read_byte(addr)
                } else {
                    None
                };
                overlaid.unwrap_or_else(|| PWindows::read_fixed(&cart.p, addr))
            })),
            // I-NG-LINK1 (#1063) extension point: the no-partner link stub claims
            // `mvs::LINK_STATUS_PORT` and `mvs::LINK_DATA_PORT` here for the three
            // linkable cartridges. Until it lands the window reads the cartridge bank.
            Region::PBanked | Region::PBankSelect => match cart {
                None => Some(0xff),
                Some(cart) => match cart.protection {
                    ProtectionKind::ProCt0 => Some(c.protection.pro_ct0.peek_byte(addr)),
                    // Metal Slug X serial reads advance the counter, so a peek
                    // answers nothing (ADR-0021).
                    ProtectionKind::MslugxSerial if MslugxSerial::claims(addr) => None,
                    _ => Some(c.pwin.read_banked(&cart.p, addr)),
                },
            },
            Region::WorkRam => Some(self.memory.ram[WORK].bytes()[addr as usize & 0xffff]),
            Region::Link320 if addr & 1 != 0 && self.config.board == Board::Mvs => {
                // The coin byte with the cabinet's wiring and the calendar's TP and
                // DATA OUT on bits 6 and 7 (S-NG-MVS quirk 4, S-NG-RTC map).
                c.regs.read(addr).map(|byte| {
                    (mvs::coin_status(self.config.cabinet.fit, byte) & 0x3f) | c.rtc.read_bits(at)
                })
            }
            Region::Inputs300 | Region::Link320 | Region::Inputs340 | Region::Status380 => {
                c.regs.read(addr)
            }
            Region::Backup => self
                .memory
                .backup
                .as_ref()
                .map(|ram| ram.bytes()[mvs::backup_index(addr)]),
            Region::Palette => self
                .memory
                .video
                .palette_bytes()
                .get(palette_index(self.memory.video.bank(), addr))
                .copied(),
            // The LSPC window answers words only (quirk 8): a peek shows nothing.
            Region::Lspc | Region::Latch | Region::Card | Region::Open => None,
        }
    }

    fn read_word(&self, addr: u32, at: u64) -> Option<u16> {
        if map::decode(addr) == Region::Lspc {
            return (addr & 1 == 0).then(|| self.memory.video.port_read(addr as usize & 15, at));
        }
        let (hi, lo) = (self.read_byte(addr & !1, at), self.read_byte(addr | 1, at));
        (hi.is_some() || lo.is_some())
            .then(|| u16::from_be_bytes([hi.unwrap_or(map::OPEN_BUS), lo.unwrap_or(map::OPEN_BUS)]))
    }

    /// A side-effect-free byte of the 68000 map for the debugger. The LSPC
    /// window answers nothing, so a peek never differs from the bus read.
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
        value.map_or(
            (if word { 0xffff } else { 0xff }, CycleStatus::OpenBus),
            |value| (u32::from(value), CycleStatus::Ok),
        )
    }

    fn bus_read_word(&mut self, addr: u32, at: u64) -> Option<u16> {
        if matches!(map::decode(addr), Region::PBanked | Region::PBankSelect) {
            match self.config.protection() {
                ProtectionKind::ProCt0 => {
                    return Some(self.controls.protection.pro_ct0.read_word(addr));
                }
                ProtectionKind::MslugxSerial if MslugxSerial::claims(addr) => {
                    return Some(self.read_mslugx_serial());
                }
                _ => {}
            }
        }
        self.read_word(addr, at)
    }

    fn bus_read_byte(&mut self, addr: u32, at: u64) -> Option<u8> {
        if matches!(map::decode(addr), Region::PBanked | Region::PBankSelect) {
            match self.config.protection() {
                ProtectionKind::ProCt0 => {
                    return Some(self.controls.protection.pro_ct0.read_byte(addr));
                }
                ProtectionKind::MslugxSerial if MslugxSerial::claims(addr) => {
                    let [hi, lo] = self.read_mslugx_serial().to_be_bytes();
                    return Some(if addr & 1 == 0 { hi } else { lo });
                }
                _ => {}
            }
        }
        self.read_byte(addr, at)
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
        lo: u8,
        value: u16,
    ) {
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
            ProtectionKind::None => {
                if region == Region::PBankSelect {
                    let p_len = self.config.p_len();
                    self.controls.pwin.write(p_len, value);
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
            Region::WorkRam => {
                let index = addr as usize & 0xffff;
                let ram = &mut self.memory.ram[WORK];
                if word {
                    assert!(ram.set(index, hi));
                    assert!(ram.set(index | 1, lo));
                } else {
                    assert!(ram.set(index, lo));
                }
            }
            Region::PBanked | Region::PBankSelect => {
                self.write_cartridge_banked(region, addr, word, lo, value);
            }
            Region::Status380 if self.config.board == Board::Mvs => {
                // Only odd-byte writes act on the output range (SYS quirk 20).
                if !word && addr & 1 != 0 {
                    if addr == RTC_WRITE_PORT {
                        self.controls.rtc.write(lo, at);
                    } else {
                        self.controls.cabinet.write(self.config.cabinet.fit, addr);
                    }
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
            Region::Inputs300 | Region::Link320 | Region::Inputs340 | Region::Status380 => {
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
            // The card, the cartridge ROM windows and open bus ignore writes (the
            // card arrives with I-NG-CARD1).
            _ => {}
        }
    }

    pub(super) fn z80_peek(&self, addr: u16) -> u8 {
        self.z80_read(addr)
    }

    fn z80_read(&self, addr: u16) -> u8 {
        let c = &self.controls;
        if addr >= 0xf800 {
            return self.memory.ram[SOUND_RAM].bytes()[usize::from(addr - 0xf800)];
        }
        let board = self.config.board;
        if addr < 0x8000 && !c.regs.latch.cartridge_source(board.has_system_pair()) {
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

    pub(super) fn sound_bus(&mut self, req: &CycleReq, at: u64) -> (u32, CycleStatus) {
        let [lo, hi, ..] = req.addr.to_le_bytes();
        let addr = u16::from_le_bytes([lo, hi]);
        let data = req.data.to_le_bytes()[0];
        let sampled = match req.kind {
            CycleKind::Fetch | CycleKind::Read => self.z80_read(addr),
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
            self.sound_bus(&req, at)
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

/// The extra 68000 clocks of one cycle: the board's wait states (quirk 18).
pub(super) fn wait_clocks(req: &CycleReq) -> u32 {
    match req.kind {
        CycleKind::Pin | CycleKind::Iack => 0,
        _ => u32::from(map::wait_clocks(map::decode(req.addr))),
    }
}
