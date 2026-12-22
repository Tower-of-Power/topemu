// SPDX-License-Identifier: MPL-2.0
//! Expansion routing for the installed CD interface and its RAM.

mod tennokoe2;

use alloc::boxed::Box;

use top_bus::arbitration::DmaChannel;
use top_state::{MemBlock, MemClass, Pod};

use super::{
    board::QUEUE,
    cd::{
        self, CdBoard, CdBoot, CdView, Drive, DriveState, TrayEvent,
        adpcm::{Adpcm, AdpcmView},
        board::{
            BramState, STAGED, SUPER_END, SUPER_SIG, SUPER_START, SuperRam, SuperState, WORK,
            new_bram, peek_ram, write_ram,
        },
    },
    decode::{PortRead, PortWrite},
    ld::{LD_INPUT_OFFSET, LD_OUTPUT_OFFSET, LD_REGISTER_COUNT},
    mapper::arcade::{ArcadeCard, PceArcadeView},
};
use crate::pce::board::Machine;

const WORK_START: u32 = 0x10_0000;
const BRAM_START: u32 = 0x1e_e000;
const SUPER_SIG_END: u32 = SUPER_SIG + 7;
const PORT_START: u32 = 0x1f_f800;
pub(super) const FADER_PORT: u32 = PORT_START + 15;

const IO_START: u32 = 0x1f_e000;
const LD_INPUT: u32 = IO_START + LD_INPUT_OFFSET as u32;
const LD_OUTPUT: u32 = IO_START + LD_OUTPUT_OFFSET as u32;
const LD_END: u32 = LD_OUTPUT + LD_REGISTER_COUNT as u32;

fn ld_register(address: u32) -> Option<(bool, usize)> {
    (LD_INPUT..LD_END).contains(&address).then(|| {
        let output = address >= LD_OUTPUT;
        (
            output,
            (address & (u32::from(LD_REGISTER_COUNT) - 1)) as usize,
        )
    })
}

pub(super) enum Expansion {
    Absent,
    Cd(Box<CdExpansion>),
    Tennokoe2(tennokoe2::Tennokoe2),
}

#[derive(Clone, Copy, Pod)]
pub(super) struct CdState {
    #[id(1)]
    pub drive: DriveState,
    #[id(2)]
    tray_queue_len: u8,
    #[id(3)]
    tray_queue: [TrayEvent; QUEUE as usize],
}

impl Default for CdState {
    fn default() -> Self {
        Self {
            drive: DriveState::default(),
            tray_queue_len: 0,
            tray_queue: [TrayEvent::default(); QUEUE as usize],
        }
    }
}

impl CdState {
    pub fn valid(&self, cut: u64, discs: usize, ordinal: u64) -> bool {
        let Some((live, padding)) = self
            .tray_queue
            .split_at_checked(self.tray_queue_len as usize)
        else {
            return false;
        };
        self.drive.valid(cut, discs)
            && padding.iter().all(|e| *e == TrayEvent::default())
            && live.iter().enumerate().all(|(i, e)| {
                e.at >= cut
                    && Machine::live_cut(e.at)
                    && Machine::live_cut(e.at + 1)
                    && e.ordinal < ordinal
                    && e.disc.is_none_or(|slot| usize::from(slot) < discs)
                    && live[..i].iter().all(|old| old.ordinal != e.ordinal)
            })
            && live
                .windows(2)
                .all(|pair| (pair[0].at, pair[0].ordinal) < (pair[1].at, pair[1].ordinal))
    }

    pub fn queued(&self) -> &[TrayEvent] {
        &self.tray_queue[..usize::from(self.tray_queue_len)]
    }
}

pub(super) struct CdExpansion {
    pub(super) board: CdBoard,
    pub(super) drive: Drive,
    pub(super) work: MemBlock,
    pub(super) bram: MemBlock,
    pub(super) gate: BramState,
    pub(super) adpcm: Adpcm,
    pub(super) super_ram: Option<SuperRam>,
    pub(super) arcade: Option<ArcadeCard>,
    tray_queue_len: u8,
    tray_queue: [TrayEvent; QUEUE as usize],
}

impl CdExpansion {
    pub(super) fn save(&self) -> CdState {
        CdState {
            drive: self.drive.state,
            tray_queue_len: self.tray_queue_len,
            tray_queue: self.tray_queue,
        }
    }

    pub(super) fn restore(
        &mut self,
        state: &CdState,
        gate: BramState,
        adpcm: AdpcmView,
        super_state: SuperState,
        arcade_state: PceArcadeView,
    ) {
        self.drive.restore(&state.drive);
        self.tray_queue_len = state.tray_queue_len;
        self.tray_queue = state.tray_queue;
        self.gate = gate;
        self.adpcm.state = adpcm;
        if let Some(ram) = &mut self.super_ram {
            ram.state = super_state;
        }
        if let Some(card) = &mut self.arcade {
            card.state = arcade_state;
        }
    }

    pub(super) fn enqueue(&mut self, e: TrayEvent) {
        let len = self.queued();
        let index = self.tray_queue[..len].partition_point(|pending| pending.at <= e.at);
        self.tray_queue.copy_within(index..len, index + 1);
        self.tray_queue[index] = e;
        self.tray_queue_len += 1;
    }

    pub(super) const fn queued(&self) -> usize {
        self.tray_queue_len as usize
    }

    pub(super) fn next_tray(&self) -> Option<TrayEvent> {
        (self.tray_queue_len != 0).then_some(self.tray_queue[0])
    }

    pub(super) fn apply_tray(&mut self) -> bool {
        let len = self.queued();
        let event = self.tray_queue[0];
        let changed = self.drive.change_tray(event.open, event.disc);
        if changed {
            self.drive.trace_phase(event.at);
        }
        self.adpcm.sync_dma(&self.drive, event.at);
        self.tray_queue.copy_within(1..len, 0);
        self.tray_queue[len - 1] = TrayEvent::default();
        self.tray_queue_len -= 1;
        changed
    }

    pub(super) fn view(&self) -> CdView {
        let mut view = self.drive.view(self.gate.locked);
        view.registers[3] |= self.adpcm.state.flags;
        for port in 9..=14 {
            view.registers[usize::from(port)] = self.adpcm.peek(port);
        }
        view
    }

    pub(super) fn cd_alias(&self, address: u32, read: bool) -> u32 {
        if self.drive.pac.is_some()
            && (PORT_START..LD_INPUT).contains(&address)
            && !((SUPER_SIG..=SUPER_SIG + 3).contains(&address) && (read || address == SUPER_SIG))
        {
            PORT_START | (address & 15)
        } else {
            address
        }
    }

    fn peek(&self, address: u32) -> PortRead {
        if let Some((output, index)) = ld_register(address)
            && let Some(byte) = self.drive.peek_pac(output, index)
        {
            return PortRead::driven(byte);
        }
        let address = self.cd_alias(address, true);
        if let Some(read) = self.arcade.as_ref().and_then(|card| card.peek(address)) {
            return read;
        }
        match address {
            SUPER_START..=SUPER_END => self
                .super_ram
                .as_ref()
                .filter(|super_ram| super_ram.state.enabled())
                .map_or(PortRead::OPEN, |super_ram| {
                    peek_ram(&super_ram.ram, address - SUPER_START)
                }),
            SUPER_SIG..=SUPER_SIG_END => SuperRam::signature(self.board, address - SUPER_SIG),
            WORK_START..=0x10_ffff => peek_ram(&self.work, address - WORK_START),
            BRAM_START..=0x1e_e7ff if !self.gate.locked => {
                peek_ram(&self.bram, address - BRAM_START)
            }
            PORT_START..=FADER_PORT => {
                let port = port_index(address);
                PortRead::driven(match port {
                    3 => self.drive.peek(port) | self.adpcm.state.flags,
                    9..=14 => self.adpcm.peek(port),
                    _ => self.drive.peek(port),
                })
            }
            _ => PortRead::OPEN,
        }
    }

    fn read(&mut self, address: u32, at: u64) -> PortRead {
        if let Some((output, index)) = ld_register(address)
            && let Some(byte) = self.drive.read_pac(output, index)
        {
            return PortRead::driven(byte);
        }
        let address = self.cd_alias(address, true);
        if let Some(read) = self.arcade.as_mut().and_then(|card| card.read(address)) {
            return read;
        }
        if (PORT_START..=FADER_PORT).contains(&address) {
            let port = port_index(address);
            if port == 3 {
                self.gate.locked = true;
            }
            let value = match port {
                3 => self.drive.peek(port) | self.adpcm.state.flags,
                10 => self.adpcm.read(at),
                9 | 11..=14 => self.adpcm.peek(port),
                _ => self.drive.read(port, at),
            };
            self.adpcm.sync_dma(&self.drive, at);
            return PortRead::driven(value);
        }
        self.peek(address)
    }

    fn write(&mut self, address: u32, data: u8, at: u64) -> PortWrite {
        if let Some((output, index)) = ld_register(address)
            && self.drive.pac.is_some()
        {
            self.drive.write_pac(output, index, data, at);
            return PortWrite::IGNORED;
        }
        let address = self.cd_alias(address, false);
        if let Some(write) = self
            .arcade
            .as_mut()
            .and_then(|card| card.write(address, data))
        {
            return write;
        }
        match address {
            SUPER_START..=SUPER_END => self
                .super_ram
                .as_mut()
                .filter(|super_ram| super_ram.state.enabled())
                .map_or(PortWrite::IGNORED, |super_ram| {
                    write_ram(&mut super_ram.ram, address - SUPER_START, data)
                }),
            SUPER_SIG => {
                if let Some(ram) = &mut self.super_ram {
                    ram.state.write_key(data);
                }
                PortWrite::IGNORED
            }
            WORK_START..=0x10_ffff => write_ram(&mut self.work, address - WORK_START, data),
            BRAM_START..=0x1e_e7ff if !self.gate.locked => {
                write_ram(&mut self.bram, address - BRAM_START, data)
            }
            PORT_START..=FADER_PORT => {
                let port = port_index(address);
                if port == 7 {
                    self.gate.locked = data & 0x80 == 0;
                }
                if (8..=14).contains(&port) {
                    self.adpcm.write(port, data, at, &self.drive);
                } else {
                    self.drive.write(port, data, at);
                }
                self.adpcm.sync_dma(&self.drive, at);
                PortWrite::IGNORED
            }
            _ => PortWrite::IGNORED,
        }
    }
}

fn port_index(address: u32) -> u8 {
    u8::try_from(address - PORT_START).expect("decoded CD register")
}

impl Expansion {
    pub fn installed_cd(&self) -> Option<&CdExpansion> {
        match self {
            Self::Absent | Self::Tennokoe2(_) => None,
            Self::Cd(cd) => Some(cd),
        }
    }

    pub fn queued_tray(&self) -> usize {
        self.installed_cd().map_or(0, CdExpansion::queued)
    }

    pub fn next_tray(&self) -> Option<TrayEvent> {
        self.installed_cd().and_then(CdExpansion::next_tray)
    }

    pub fn cd(boot: CdBoot<'_>) -> Self {
        Self::Cd(Box::new(CdExpansion {
            board: boot.board,
            drive: Drive::new(boot.discs, MemBlock::new(STAGED, MemClass::Volatile, 2048)),
            work: MemBlock::new(WORK, MemClass::Volatile, 0x1_0000),
            bram: new_bram(boot.bram),
            gate: BramState::default(),
            adpcm: Adpcm::new(),
            super_ram: SuperRam::new(boot.board),
            arcade: boot.board.has_arcade_card().then(ArcadeCard::new),
            tray_queue_len: 0,
            tray_queue: [TrayEvent::default(); QUEUE as usize],
        }))
    }

    pub fn tennokoe2() -> Self {
        Self::Tennokoe2(tennokoe2::Tennokoe2::new())
    }

    pub const fn present(&self) -> bool {
        !matches!(self, Self::Absent)
    }

    pub fn bram(&self) -> Option<(&MemBlock, BramState)> {
        match self {
            Self::Absent => None,
            Self::Cd(cd) => Some((&cd.bram, cd.gate)),
            Self::Tennokoe2(backup) => Some((&backup.ram, backup.gate)),
        }
    }

    pub fn bram_mut(&mut self) -> Option<(&mut MemBlock, &mut BramState)> {
        match self {
            Self::Absent => None,
            Self::Cd(cd) => Some((&mut cd.bram, &mut cd.gate)),
            Self::Tennokoe2(backup) => Some((&mut backup.ram, &mut backup.gate)),
        }
    }

    pub fn irq_level(&self) -> bool {
        match self {
            Self::Absent | Self::Tennokoe2(_) => false,
            Self::Cd(cd) => cd.drive.state.irq_level_with(cd.adpcm.state.flags),
        }
    }

    pub fn next_edge(&self) -> Option<u64> {
        match self {
            Self::Absent | Self::Tennokoe2(_) => None,
            Self::Cd(cd) => cd
                .drive
                .next_edge()
                .into_iter()
                .chain(cd.adpcm.next_edge())
                .min(),
        }
    }

    pub fn service(&mut self, at: u64) -> (Option<u16>, Option<[i16; 2]>) {
        let Self::Cd(cd) = self else {
            return (None, None);
        };
        cd.drive.service_bus(at);
        let adpcm = cd.adpcm.service(at);
        cd.adpcm.service_dma(&mut cd.drive, at);
        let cdda = cd.drive.service_audio(at).then(|| cd.drive.state.sample());
        (adpcm, cdda)
    }

    pub fn dma_edge(&self, _channel: DmaChannel<cd::Channel>) -> Option<u64> {
        match self {
            Self::Absent | Self::Tennokoe2(_) => None,
            Self::Cd(cd) => cd.adpcm.state.dma_at,
        }
    }

    pub fn claims_slot_page(&self, address: u32) -> bool {
        match self {
            Self::Absent | Self::Tennokoe2(_) => false,
            Self::Cd(cd) => {
                cd.super_ram.is_some() && (SUPER_START..=SUPER_END).contains(&address)
                    || cd.arcade.is_some() && ArcadeCard::claims_slot_page(address)
                    || cd.board.claims_slot_page(address)
            }
        }
    }

    pub fn peek(&self, address: u32) -> PortRead {
        match self {
            Self::Tennokoe2(backup) => backup.peek(address),
            Self::Absent => PortRead::OPEN,
            Self::Cd(cd) => cd.peek(address),
        }
    }

    pub fn read(&mut self, address: u32, at: u64) -> PortRead {
        match self {
            Self::Tennokoe2(backup) => backup.read(address),
            Self::Absent => PortRead::OPEN,
            Self::Cd(cd) => cd.read(address, at),
        }
    }

    pub fn write(&mut self, address: u32, data: u8, at: u64) -> PortWrite {
        match self {
            Self::Tennokoe2(backup) => backup.write(address, data),
            Self::Absent => PortWrite::IGNORED,
            Self::Cd(cd) => cd.write(address, data, at),
        }
    }

    pub fn reset(&mut self, at: u64) {
        match self {
            Self::Cd(cd) => {
                cd.drive.reset(at);
                cd.adpcm.state = AdpcmView::default();
                if let Some(card) = &mut cd.arcade {
                    card.reset();
                }
                if let Some(super_ram) = &mut cd.super_ram {
                    let len = super_ram.ram.bytes().len();
                    assert!(super_ram.ram.fill(0, len, 0));
                }
            }
            Self::Tennokoe2(backup) => backup.gate.locked = true,
            Self::Absent => {}
        }
    }
}
