// SPDX-License-Identifier: MPL-2.0
//! NGCD board decode and boot registers (S-NGCD-SYS §§1, 3–4, 6–7).
use super::{
    Board, CARD_LEN, Firmware, Grid, IPL, Profile, Region,
    decoder::{DECODER_LEN, Decoder, DecoderTransfer, V2Decoder},
    dma::Dma,
    drive::{Drive, Link, V2Drive},
    irq::Irq,
    later,
    options::{CdSpeed, ProtectionStatus},
};
use crate::profile::{Hooks, Stage};
use top_bus::{CycleKind, CycleReq, CycleStatus, Received, Receiving, Size, Transaction};
use top_lspc::{Graphics, Lspc, PALETTE_BANK_BYTES};
use top_state::{MemBlock, MemClass, MemId, pod_struct};
use top_time::Time;

const WATCHDOG_TICKS: u64 = 3_244_030 * Grid::MASTER;

pub(super) const PROGRAM: usize = 0;
pub(super) const SPRITE: usize = 1;
pub(super) const PCM: usize = 2;
pub(super) const FIX: usize = 3;
pub(super) const SOUND_RAM: usize = 4;
pub(super) const CARD: usize = 5;
const SRAM: usize = 6;
pub(super) const DECODER_RAM: usize = 7;

const BLOCKS: [(MemClass, usize); 8] = [
    (MemClass::Volatile, 0x20_0000),
    (MemClass::Volatile, 0x40_0000),
    (MemClass::Volatile, 0x10_0000),
    (MemClass::Volatile, 0x2_0000),
    (MemClass::Volatile, 0x1_0000),
    (MemClass::Durable, CARD_LEN),
    (MemClass::Volatile, 0x1_0000),
    (MemClass::Volatile, DECODER_LEN),
];

#[derive(Clone, Copy, Default)]
pub(super) struct Sound {
    command: u8,
    result: u8,
    nmi_enabled: bool,
    nmi_id: u64,
    nmi_at: u64,
    pub(super) released: bool,
}

pod_struct!(Sound {
    1 => command: u8, 2 => result: u8, 3 => nmi_enabled: bool, 4 => nmi_id: u64,
    5 => nmi_at: u64, 6 => released: bool,
});

impl Sound {
    pub(super) fn nmi(self, at: u64) -> Received {
        Received {
            edge_id: self.nmi_id - u64::from(self.nmi_id != 0 && self.nmi_at == at),
            ..Received::default()
        }
    }

    fn post(&mut self, data: u8, at: u64) {
        self.command = data;
        if self.released && self.nmi_enabled {
            self.nmi_at = at;
            self.nmi_id += 1;
        }
    }
}

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Separate physical control latches.
pub(super) struct Controls {
    pub(super) records: [Transaction; 2],
    pub(super) irq: Irq,
    pub(super) ipl: Receiving<0>,
    pub(super) sound: Sound,
    pub(super) next_comm: u64,
    pub(super) watchdog: Option<u64>,
    pub(super) open: bool,
    pub(super) pads: [u8; 2],
    pub(super) start_select: u8,
    pub(super) drive: Drive,
    rom_vectors: bool,
    write_sram: bool,
    upload: u8,
    requests: u8,
    sprite_bank: u8,
    pcm_bank: u8,
    pub(super) video_hacks_fired: u8,
    pub(super) dma: Dma,
    pub(super) decoder: Decoder,
    pub(super) next_data: u64,
    pub(super) protection: ProtectionStatus,
}

pod_struct!(Controls {
    1 => records: [Transaction; 2], 2 => irq: Irq, 3 => ipl: Receiving<0>,
    4 => sound: Sound, 6 => next_comm: u64, 7 => watchdog: Option<u64>,
    8 => open: bool, 9 => pads: [u8; 2], 10 => start_select: u8, 11 => drive: Drive,
    12 => rom_vectors: bool, 13 => write_sram: bool,
    19 => upload: u8 => 0..8, 20 => requests: u8 => 0..16, 21 => sprite_bank: u8 => 0..4,
    22 => pcm_bank: u8 => 0..2,
    // Field 23 is reserved for the legacy standalone decoder selector.
    24 => dma: Dma, 25 => decoder: Decoder, 26 => video_hacks_fired: u8 => 0..4,
    27 => next_data: u64, 28 => protection: ProtectionStatus,
});

// The v2 File layout held CD1 Drive and Decoder without OPT fields.
#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Separate physical control latches.
pub(super) struct V2Controls {
    records: [Transaction; 2],
    irq: Irq,
    ipl: Receiving<0>,
    sound: Sound,
    next_comm: u64,
    watchdog: Option<u64>,
    open: bool,
    pads: [u8; 2],
    start_select: u8,
    drive: V2Drive,
    rom_vectors: bool,
    write_sram: bool,
    upload: u8,
    requests: u8,
    sprite_bank: u8,
    pcm_bank: u8,
    video_hacks_fired: u8,
    dma: Dma,
    decoder: V2Decoder,
}

pod_struct!(V2Controls {
    1 => records: [Transaction; 2], 2 => irq: Irq, 3 => ipl: Receiving<0>,
    4 => sound: Sound, 6 => next_comm: u64, 7 => watchdog: Option<u64>,
    8 => open: bool, 9 => pads: [u8; 2], 10 => start_select: u8, 11 => drive: V2Drive,
    12 => rom_vectors: bool, 13 => write_sram: bool,
    19 => upload: u8 => 0..8, 20 => requests: u8 => 0..16, 21 => sprite_bank: u8 => 0..4,
    22 => pcm_bank: u8 => 0..2,
    24 => dma: Dma, 25 => decoder: V2Decoder, 26 => video_hacks_fired: u8 => 0..4,
});

impl V2Controls {
    pub(super) fn seed(current: &Controls) -> Self {
        Self {
            records: current.records,
            irq: current.irq,
            ipl: current.ipl,
            sound: current.sound,
            next_comm: current.next_comm,
            watchdog: current.watchdog,
            open: current.open,
            pads: current.pads,
            start_select: current.start_select,
            drive: V2Drive::seed(&current.drive),
            rom_vectors: current.rom_vectors,
            write_sram: current.write_sram,
            upload: current.upload,
            requests: current.requests,
            sprite_bank: current.sprite_bank,
            pcm_bank: current.pcm_bank,
            video_hacks_fired: current.video_hacks_fired,
            dma: current.dma,
            decoder: V2Decoder::seed(&current.decoder),
        }
    }

    pub(super) fn upgrade(self) -> Controls {
        let drive = self.drive.upgrade();
        let decoder = self.decoder.upgrade();
        let board = if decoder.matches(Board::Cdz) {
            Board::Cdz
        } else {
            Board::Front
        };
        let next_data = if drive.is_data_playing() {
            later(drive.last_data, CdSpeed::Native.data_period(board))
        } else {
            u64::MAX
        };
        Controls {
            records: self.records,
            irq: self.irq,
            ipl: self.ipl,
            sound: self.sound,
            next_comm: self.next_comm,
            watchdog: self.watchdog,
            open: self.open,
            pads: self.pads,
            start_select: self.start_select,
            drive,
            rom_vectors: self.rom_vectors,
            write_sram: self.write_sram,
            upload: self.upload,
            requests: self.requests,
            sprite_bank: self.sprite_bank,
            pcm_bank: self.pcm_bank,
            video_hacks_fired: self.video_hacks_fired,
            dma: self.dma,
            decoder,
            next_data,
            protection: ProtectionStatus::new(),
        }
    }
}

// The v1 File layout held an empty link and the DMA transfer endpoint.
#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Separate physical control latches.
pub(super) struct LegacyControls {
    records: [Transaction; 2],
    irq: Irq,
    ipl: Receiving<0>,
    sound: Sound,
    next_comm: u64,
    watchdog: Option<u64>,
    open: bool,
    pads: [u8; 2],
    start_select: u8,
    link: Link,
    rom_vectors: bool,
    write_sram: bool,
    upload: u8,
    requests: u8,
    sprite_bank: u8,
    pcm_bank: u8,
    decoder_index: u8,
    video_hacks_fired: u8,
    dma: Dma,
    decoder: DecoderTransfer,
}

pod_struct!(LegacyControls {
    1 => records: [Transaction; 2], 2 => irq: Irq, 3 => ipl: Receiving<0>,
    4 => sound: Sound, 6 => next_comm: u64, 7 => watchdog: Option<u64>,
    8 => open: bool, 9 => pads: [u8; 2], 10 => start_select: u8, 11 => link: Link,
    12 => rom_vectors: bool, 13 => write_sram: bool,
    19 => upload: u8 => 0..8, 20 => requests: u8 => 0..16, 21 => sprite_bank: u8 => 0..4,
    22 => pcm_bank: u8 => 0..2, 23 => decoder_index: u8 => 0..16,
    24 => dma: Dma, 25 => decoder: DecoderTransfer, 26 => video_hacks_fired: u8 => 0..4,
});

impl LegacyControls {
    pub(super) fn seed(current: &Controls) -> Self {
        Self {
            records: current.records,
            irq: current.irq,
            ipl: current.ipl,
            sound: current.sound,
            next_comm: current.next_comm,
            watchdog: current.watchdog,
            open: current.open,
            pads: current.pads,
            start_select: current.start_select,
            rom_vectors: current.rom_vectors,
            write_sram: current.write_sram,
            upload: current.upload,
            requests: current.requests,
            sprite_bank: current.sprite_bank,
            pcm_bank: current.pcm_bank,
            video_hacks_fired: current.video_hacks_fired,
            dma: current.dma,
            link: current.drive.link,
            decoder: current.decoder.transfer,
            decoder_index: 0,
        }
    }

    pub(super) fn upgrade(self, mut decoder: Decoder) -> Controls {
        let mut drive = Drive::new(self.next_comm.saturating_sub(Grid::IDLE_COMM));
        drive.link = self.link;
        decoder.restore_legacy(self.decoder, self.decoder_index);
        Controls {
            records: self.records,
            irq: self.irq,
            ipl: self.ipl,
            sound: self.sound,
            next_comm: self.next_comm,
            watchdog: self.watchdog,
            open: self.open,
            pads: self.pads,
            start_select: self.start_select,
            rom_vectors: self.rom_vectors,
            write_sram: self.write_sram,
            upload: self.upload,
            requests: self.requests,
            sprite_bank: self.sprite_bank,
            pcm_bank: self.pcm_bank,
            video_hacks_fired: self.video_hacks_fired,
            dma: self.dma,
            drive,
            decoder,
            next_data: u64::MAX,
            protection: ProtectionStatus::new(),
        }
    }
}

impl Controls {
    pub(super) fn new(at: u64, board: Board) -> Self {
        Self {
            records: [Transaction::default(); 2],
            irq: Irq::default(),
            ipl: Receiving::new(0, Time::ngcd(at), IPL.filter),
            sound: Sound::default(),
            next_comm: later(at, Grid::IDLE_COMM),
            watchdog: None,
            open: false,
            pads: [0; 2],
            start_select: 0,
            drive: Drive::new(at),
            rom_vectors: true,
            write_sram: false,
            upload: 0,
            requests: 0,
            sprite_bank: 0,
            pcm_bank: 0,
            video_hacks_fired: 0,
            dma: Dma::new(),
            decoder: Decoder::new(board),
            next_data: u64::MAX,
            protection: ProtectionStatus::new(),
        }
    }

    pub(super) fn reset(&mut self, at: u64, board: Board) {
        let mut next = Self::new(at, board);
        next.drive.inserted = self.drive.inserted;
        next.dma.fired = self.dma.fired;
        next.protection = self.protection;
        *self = Self {
            watchdog: self.watchdog.map(|_| later(at, WATCHDOG_TICKS)),
            open: self.open,
            pads: self.pads,
            start_select: self.start_select,
            video_hacks_fired: self.video_hacks_fired,
            ..next
        };
    }

    pub(super) const fn sound_requested(self) -> bool {
        self.requests & 4 != 0
    }

    // With both CD interrupts enabled, retain native timing for seek
    // pre-roll and unconfirmed headers. The guest can explicitly reopen
    // the decoder between slots. Polling and dedicated decoder IRQs use
    // the handshake directly.
    pub(super) fn publication_interval(&self, board: Board, speed: CdSpeed) -> u64 {
        if !speed.flow_controlled() {
            return speed.data_period(board);
        }
        let native = self.drive.period(board);
        if !self.decoder.enabled()
            || (self.decoder.irq_enabled() && self.irq.communication_unmasked())
        {
            native
        } else if speed == CdSpeed::Max && !self.decoder.irq_enabled() {
            // Polling software can acknowledge STAT3 before reading HEAD/PT.
            native / 16
        } else {
            speed.data_period(board)
        }
    }

    pub(super) fn valid(self, board: Board, speed: CdSpeed) -> bool {
        let data_ok = if self.drive.is_data_playing() {
            let due = later(self.drive.last_data, speed.data_period(board));
            // An IRQ mask write can rearm at any 68000 strobe between
            // the minimum interval and the native slot. The prior mask
            // and its write time are not stored. Even a DMA hold cannot
            // postpone the native deadline.
            if speed.flow_controlled() {
                let deadline = later(self.drive.last_data, self.drive.period(board));
                (due..=deadline).contains(&self.next_data)
                    && (self.next_data == u64::MAX
                        || self.next_data % u64::from(Grid::M68000.get()) == 0)
            } else {
                self.next_data == due
            }
        } else {
            self.next_data == u64::MAX
        };
        self.next_comm == later(self.drive.last_service, self.drive.period(board))
            && data_ok
            && self.drive.valid(self.open)
            && self.dma.valid()
            && self.irq.valid()
            && Grid.is_live(self.ipl.changed_at)
            && self.ipl.direct_valid(&IPL, 3)
            && self.ipl.level == self.irq.level()
            && self.start_select < 16
            && (self.sound.nmi_id != 0 || self.sound.nmi_at == 0)
    }

    pub(super) fn valid_at(self, cut: u64) -> bool {
        self.ipl.changed_at.edge <= cut
            && self.sound.nmi_at <= cut
            && self.next_comm >= cut
            && self.next_data >= cut
            && self.drive.last_service <= cut
            && self.drive.last_data <= cut
            && self.watchdog.is_none_or(|at| at >= cut)
            && self.dma.release.is_none_or(|at| at >= cut)
    }

    fn kick(&mut self, at: u64) {
        if self.watchdog.is_some() {
            self.watchdog = Some(later(at, WATCHDOG_TICKS));
        }
    }
}

pub(super) struct Memory {
    pub(super) firmware: Firmware,
    pub(super) ram: [MemBlock; BLOCKS.len()],
    pub(super) video: Lspc,
}

impl Memory {
    pub(super) fn new(firmware: Firmware, card: Option<&[u8; CARD_LEN]>) -> Self {
        let mut ram = core::array::from_fn(|i| {
            let (class, len) = BLOCKS[i];
            MemBlock::new(
                MemId {
                    path: *b"NGCD",
                    key: if i == DECODER_RAM {
                        9
                    } else {
                        u8::try_from(i + 1).unwrap()
                    },
                },
                class,
                len,
            )
        });
        if let Some(card) = card {
            assert!(ram[CARD].write(0, card));
        }
        Self {
            firmware,
            ram,
            video: Lspc::new(),
        }
    }

    pub(super) fn video_events(&mut self, at: u64, irq: &mut Irq, hooks: impl Hooks) {
        let graphics = Graphics {
            sprites: self.ram[SPRITE]
                .bytes()
                .try_into()
                .expect("sprite RAM geometry"),
            fix: self.ram[FIX].bytes().try_into().expect("fix RAM geometry"),
            zoom: self.firmware.zoom.first_chunk().expect("zoom ROM geometry"),
        };
        let events = self.video.service_with_scopes(
            at,
            &graphics,
            || hooks.scope(Stage::LspcTiming),
            || {
                hooks.work(Stage::LspcRender, 1);
                hooks.scope(Stage::LspcRender)
            },
        );
        if events.timer {
            irq.timer();
        }
        if events.vblank {
            irq.vblank();
        }
    }

    pub(super) fn sound_ram(&mut self, req: &CycleReq) -> u8 {
        let [lo, hi, ..] = req.addr.to_le_bytes();
        let index = usize::from(u16::from_le_bytes([lo, hi]));
        if req.kind == CycleKind::Write {
            let data = req.data.to_le_bytes()[0];
            assert!(self.ram[SOUND_RAM].set(index, data));
            data
        } else {
            self.ram[SOUND_RAM].bytes()[index]
        }
    }

    pub(super) fn sound_bus(
        &mut self,
        controls: &mut Controls,
        chip: &mut top_opnb::Opnb,
        req: &CycleReq,
    ) -> (u32, CycleStatus) {
        let lo = req.addr.to_le_bytes()[0];
        let data = req.data.to_le_bytes()[0];
        let sampled = match req.kind {
            CycleKind::Fetch | CycleKind::Read | CycleKind::Write => self.sound_ram(req),
            CycleKind::IoRead if lo == 0 => controls.sound.command,
            CycleKind::IoRead if (4..=7).contains(&lo) => chip.read(lo),
            CycleKind::IoRead => 0,
            CycleKind::IoWrite => {
                match lo {
                    0 | 0xc0 => controls.sound.command = 0,
                    4..=7 => chip.write(lo, data),
                    8..=0xb => controls.sound.nmi_enabled = true,
                    0xc => controls.sound.result = data,
                    0x18 => controls.sound.nmi_enabled = false,
                    _ => {}
                }
                data
            }
            CycleKind::Iack => 0xff,
            _ => unreachable!("Z80 cycle kind"),
        };
        (u32::from(sampled), CycleStatus::Ok)
    }

    // The same decoder serves an inline cycle and a retained grant. A
    // write under the vector overlay always reaches program RAM.
    pub(super) fn main_memory(&mut self, c: &Controls, req: &CycleReq) -> Option<u32> {
        let addr = req.addr as usize & 0xff_ffff;
        let word = req.size == Size::Word;
        if req.kind.is_write() {
            let [lo, hi, ..] = req.data.to_le_bytes();
            match addr {
                0..=0x1f_ffff => write(&mut self.ram[PROGRAM], addr, word, lo, hi),
                0xd0_0000..=0xdf_ffff if c.write_sram => {
                    write(&mut self.ram[SRAM], addr & 0xffff, word, lo, hi);
                }
                _ => return None,
            }
            return Some(req.data);
        }
        Some(u32::from(match addr {
            0..=0x7f if c.rom_vectors => read(&self.firmware.system, addr, word),
            0..=0x1f_ffff => read(self.ram[PROGRAM].bytes(), addr, word),
            0xc0_0000..=0xcf_ffff => read(&self.firmware.system, addr & 0x7ffff, word),
            0xd0_0000..=0xdf_ffff => read(self.ram[SRAM].bytes(), addr & 0xffff, word),
            _ => return None,
        }))
    }

    pub(super) fn main_bus(
        &mut self,
        c: &mut Controls,
        profile: Profile,
        req: &CycleReq,
        at: u64,
        cdda: [i16; 2],
    ) -> (u32, CycleStatus) {
        let addr = req.addr as usize & 0xff_ffff;
        match req.kind {
            CycleKind::Iack => {
                return c
                    .irq
                    .acknowledge(u8::try_from((addr >> 1) & 7).unwrap())
                    .map_or((0, CycleStatus::BusError), |vector| {
                        (u32::from(vector), CycleStatus::Ok)
                    });
            }
            CycleKind::Pin => return (req.data, CycleStatus::Ok),
            _ => {}
        }
        let word = req.size == Size::Word;
        if let Some(data) = self.main_memory(c, req) {
            (data, CycleStatus::Ok)
        } else if req.kind.is_write() {
            self.write(c, addr, word, req.data.to_le_bytes(), at);
            (req.data, CycleStatus::Ok)
        } else if let Some(data) = self.read(c, profile, addr, word, at, cdda) {
            (u32::from(data), CycleStatus::Ok)
        } else {
            (if word { 0xffff } else { 0xff }, CycleStatus::OpenBus)
        }
    }

    fn read(
        &self,
        c: &mut Controls,
        profile: Profile,
        addr: usize,
        word: bool,
        at: u64,
        cdda: [i16; 2],
    ) -> Option<u16> {
        let data = match addr {
            0x30_0000 => duplicate(!c.pads[0], word),
            0x30_0001 if !word => 0xff,
            0x34_0000 => duplicate(!c.pads[1], word),
            0x30_0081 if !word => 0xbf,
            0x32_0000 if !word => u16::from(c.sound.result),
            0x32_0001 if !word => 7,
            0x38_0000 => duplicate(!c.start_select, word),
            0x3c_0000..=0x3c_000e if word => self.video.port_read(addr & 15, at),
            0x40_0000..=0x7f_ffff => read(
                self.video.palette_bytes(),
                palette(self.video.bank(), addr),
                word,
            ),
            0x80_0000..=0xbf_ffff => {
                read_narrow(&self.ram[CARD], (addr >> 1) & (CARD_LEN - 1), addr, word)
            }
            0xe0_0000..=0xef_ffff => {
                let Upload { block, index, .. } = upload(c, addr).filter(|u| u.requested(c))?;
                if block == SPRITE {
                    read(self.ram[block].bytes(), index, word)
                } else {
                    read_narrow(&self.ram[block], index, addr, word)
                }
            }
            0xf0_0000..=0xff_ffff => Self::read_cd(c, profile, addr & 0x1ff, word, cdda),
            _ => return None,
        };
        Some(data)
    }

    fn read_cd(c: &mut Controls, profile: Profile, slot: usize, word: bool, cdda: [i16; 2]) -> u16 {
        if word {
            return match slot {
                4 => c.irq.vblank_mask(),
                0x11c => {
                    let region = match profile.region {
                        Region::Japan => 0xf,
                        Region::Usa => 0xe,
                        Region::Europe => 0xd,
                    };
                    let bit = (profile.board == Board::Cdz) == c.open;
                    (0xc0 | (u16::from(bit) << 4) | region) << 8
                }
                0x188 | 0x18a => {
                    u16::from_ne_bytes(cdda[(slot - 0x188) / 2].to_ne_bytes()).reverse_bits()
                }
                _ => {
                    Self::read_cd(c, profile, slot, false, cdda) << 8
                        | Self::read_cd(c, profile, slot + 1, false, cdda)
                }
            };
        }
        match slot {
            0xf => u16::from(c.irq.status),
            0x61 => c.dma.status(),
            0x103 => u16::from(c.decoder.read()),
            0x161 => u16::from(c.drive.link.read()),
            _ => 0,
        }
    }

    fn write(&mut self, c: &mut Controls, addr: usize, word: bool, bytes: [u8; 4], at: u64) {
        let [lo, hi, ..] = bytes;
        match addr {
            0x30_0000 if word => c.kick(at),
            0x30_0001 if !word => c.kick(at),
            0x32_0000 => c.sound.post(if word { hi } else { lo }, at),
            0x3a_0001 if !word => self.video.set_shadow(false),
            0x3a_0011 if !word => self.video.set_shadow(true),
            0x3a_0003 if !word => c.rom_vectors = true,
            0x3a_0013 if !word => c.rom_vectors = false,
            0x3a_000d if !word => c.write_sram = false,
            0x3a_001d if !word => c.write_sram = true,
            0x3a_000f if !word => self.video.select_bank(true),
            0x3a_001f if !word => self.video.select_bank(false),
            0x3c_0000..=0x3c_000e if addr & 1 == 0 => {
                let ack = self.video.port_write(
                    addr & 0xf,
                    u16::from_be_bytes([if word { hi } else { lo }, lo]),
                    at,
                );
                if ack != 0 {
                    c.irq.acknowledge_video(ack);
                }
            }
            0x40_0000..=0x7f_ffff if word => {
                self.video
                    .palette_word_write(addr, u16::from_be_bytes([hi, lo]));
            }
            0x40_0000..=0x7f_ffff => self.video.palette_byte_write(addr, lo),
            0x80_0000..=0xbf_ffff => {
                assert!(self.ram[CARD].set((addr >> 1) & (CARD_LEN - 1), lo));
            }
            0xe0_0000..=0xef_ffff => {
                if let Some(Upload { block, index, .. }) =
                    upload(c, addr).filter(|u| u.requested(c))
                {
                    if block == SPRITE {
                        write(&mut self.ram[block], index, word, lo, hi);
                    } else if word || addr & 1 != 0 {
                        assert!(self.ram[block].set(index, lo));
                    }
                }
            }
            0xf0_0000..=0xff_ffff => self.write_cd(c, addr & 0x1ff, word, lo, hi, at),
            _ => {}
        }
    }

    fn write_cd(&mut self, c: &mut Controls, slot: usize, word: bool, lo: u8, hi: u8, at: u64) {
        if word {
            match slot {
                0 => {} // The drive strobe commits after board decode.
                2 => c.irq.cd_mask = u16::from_be_bytes([hi, lo]),
                4 => c.irq.set_vblank_mask(u16::from_be_bytes([hi, lo])),
                0x64..=0x72 | 0x7e..=0x8e => {
                    c.dma.write_operand(slot, u16::from_be_bytes([hi, lo]));
                }
                _ => {
                    self.write_cd(c, slot, false, hi, 0, at);
                    self.write_cd(c, slot + 1, false, lo, 0, at);
                }
            }
            return;
        }
        match slot {
            0xf => c.irq.acknowledge_cd(lo),
            0x61 if lo == 0 => c.dma.clear(),
            0x101 => c.decoder.select(lo),
            0x103 => c.decoder.write(lo, &mut self.ram[DECODER_RAM]),
            0x105 => c.upload = lo & 7,
            0x111 => self.video.disable_sprites(lo != 0),
            0x115 => self.video.disable_fix(lo != 0),
            0x119 => self.video.enable_video(lo != 0),
            0x121 => c.requests |= 1,
            0x123 => c.requests |= 2,
            0x127 => c.requests |= 4,
            0x129 => c.requests |= 8,
            0x131 | 0x141 => c.requests &= !1,
            0x133 | 0x143 => c.requests &= !2,
            0x147 => c.requests &= !4,
            0x149 => c.requests &= !8,
            0x163 => c.drive.link.write(lo),
            0x165 => c.drive.link.control(lo),
            0x16f => c.watchdog = (lo == 0).then(|| later(at, WATCHDOG_TICKS)),
            0x181 => {
                c.irq.comm_enabled = lo != 0;
                c.drive.link.reset_pointers();
            }
            0x183 => {
                c.sound.released = lo != 0;
                c.sound.nmi_at = 0;
                c.sound.nmi_id = 0;
            }
            0x1a1 => c.sprite_bank = lo & 3,
            0x1a3 => c.pcm_bank = lo & 1,
            _ => {}
        }
    }
}

fn read(bytes: &[u8], index: usize, word: bool) -> u16 {
    if word {
        u16::from_be_bytes([bytes[index], bytes[index + 1]])
    } else {
        u16::from(bytes[index])
    }
}

fn write(block: &mut MemBlock, index: usize, word: bool, lo: u8, hi: u8) {
    if word {
        assert!(block.write(index, &[hi, lo]));
    } else {
        assert!(block.set(index, lo));
    }
}

fn duplicate(byte: u8, word: bool) -> u16 {
    if word {
        u16::from_be_bytes([byte; 2])
    } else {
        u16::from(byte)
    }
}

fn read_narrow(block: &MemBlock, index: usize, addr: usize, word: bool) -> u16 {
    if word {
        u16::from_be_bytes([0xff, block.bytes()[index]])
    } else if addr & 1 == 0 {
        0xff
    } else {
        u16::from(block.bytes()[index])
    }
}

fn palette(bank: bool, addr: usize) -> usize {
    usize::from(bank) * PALETTE_BANK_BYTES + (addr & (PALETTE_BANK_BYTES - 1))
}

struct Upload {
    request: u8,
    block: usize,
    index: usize,
    len: usize,
}

impl Upload {
    fn requested(&self, c: &Controls) -> bool {
        c.requests & self.request != 0
    }
}

fn upload(c: &Controls, addr: usize) -> Option<Upload> {
    let offset = addr & 0xf_ffff;
    let narrow = offset >> 1;
    let (request, block, index, len) = match c.upload {
        0 => (
            1,
            SPRITE,
            usize::from(c.sprite_bank) * 0x10_0000 + offset,
            0x10_0000,
        ),
        1 => (
            2,
            PCM,
            usize::from(c.pcm_bank) * 0x8_0000 + narrow,
            0x8_0000,
        ),
        4 => (4, SOUND_RAM, narrow & 0xffff, BLOCKS[SOUND_RAM].1),
        5 => (8, FIX, narrow & 0x1_ffff, BLOCKS[FIX].1),
        _ => return None,
    };
    Some(Upload {
        request,
        block,
        index,
        len,
    })
}

#[derive(Clone, Copy)]
pub(super) struct DmaTarget {
    pub(super) block: Option<usize>,
    base: usize,
    pub(super) offset: usize,
    mask: usize,
    narrow: bool,
}

impl DmaTarget {
    pub(super) fn resolve(c: &Controls, palette_bank: bool, address: u32) -> Option<Self> {
        // The DMA path uses the 68000 address decode and word lanes, but
        // resolves the aperture without the CPU's bus-request condition.
        let addr = address as usize & 0xff_fffe;
        let (block, index, len, narrow) = match addr {
            0..=0x1f_ffff => (Some(PROGRAM), addr, BLOCKS[PROGRAM].1, false),
            0x40_0000..=0x7f_ffff => (None, palette(palette_bank, addr), PALETTE_BANK_BYTES, false),
            0xe0_0000..=0xef_ffff => {
                let Upload {
                    block, index, len, ..
                } = upload(c, addr)?;
                (Some(block), index, len, block != SPRITE)
            }
            _ => return None,
        };
        let mask = len - 1;
        Some(Self {
            block,
            base: index & !mask,
            offset: index & mask,
            mask,
            narrow,
        })
    }

    const fn stride(&self) -> usize {
        if self.narrow { 1 } else { 2 }
    }

    pub(super) fn skip(&mut self, stores: usize) {
        self.offset = self.offset.wrapping_add(stores.wrapping_mul(self.stride())) & self.mask;
    }

    pub(super) const fn capacity(self) -> usize {
        (self.mask + 1) / self.stride()
    }

    pub(super) fn store(&mut self, memory: &mut Memory, word: u16) {
        let index = self.base + self.offset;
        if let Some(block) = self.block {
            let [hi, lo] = word.to_be_bytes();
            write(&mut memory.ram[block], index, !self.narrow, lo, hi);
        } else {
            memory.video.palette_dma_write(index, word);
        }
        self.skip(1);
    }
}
