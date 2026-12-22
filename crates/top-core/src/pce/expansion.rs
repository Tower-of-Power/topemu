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
        board::{BramState, STAGED, WORK, new_bram, peek_ram, write_ram},
    },
    decode::{PortRead, PortWrite},
};
use crate::pce::board::Machine;

const WORK_START: u32 = 0x10_0000;
const BRAM_START: u32 = 0x1e_e000;
const PORT_START: u32 = 0x1f_f800;
pub(super) const FADER_PORT: u32 = PORT_START + 15;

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

    pub(super) fn restore(&mut self, state: &CdState, gate: BramState) {
        self.drive.restore(&state.drive);
        self.tray_queue_len = state.tray_queue_len;
        self.tray_queue = state.tray_queue;
        self.gate = gate;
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
        self.tray_queue.copy_within(1..len, 0);
        self.tray_queue[len - 1] = TrayEvent::default();
        self.tray_queue_len -= 1;
        changed
    }

    pub(super) fn view(&self) -> CdView {
        self.drive.view(self.gate.locked)
    }

    fn peek(&self, address: u32) -> PortRead {
        match address {
            WORK_START..=0x10_ffff => peek_ram(&self.work, address - WORK_START),
            BRAM_START..=0x1e_e7ff if !self.gate.locked => {
                peek_ram(&self.bram, address - BRAM_START)
            }
            PORT_START..=FADER_PORT => PortRead::driven(self.drive.peek(port_index(address))),
            _ => PortRead::OPEN,
        }
    }

    fn read(&mut self, address: u32, at: u64) -> PortRead {
        if (PORT_START..=FADER_PORT).contains(&address) {
            let port = port_index(address);
            if port == 3 {
                self.gate.locked = true;
            }
            return PortRead::driven(self.drive.read(port, at));
        }
        self.peek(address)
    }

    fn write(&mut self, address: u32, data: u8, at: u64) -> PortWrite {
        match address {
            WORK_START..=0x10_ffff => write_ram(&mut self.work, address - WORK_START, data),
            BRAM_START..=0x1e_e7ff if !self.gate.locked => {
                write_ram(&mut self.bram, address - BRAM_START, data)
            }
            PORT_START..=FADER_PORT => {
                let port = port_index(address);
                if port == 7 {
                    self.gate.locked = data & 0x80 == 0;
                }
                self.drive.write(port, data, at);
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
            Self::Cd(cd) => cd.drive.state.irq_level(),
        }
    }

    pub fn next_edge(&self) -> Option<u64> {
        match self {
            Self::Absent | Self::Tennokoe2(_) => None,
            Self::Cd(cd) => cd.drive.next_edge(),
        }
    }

    pub fn service(&mut self, at: u64) -> Option<[i16; 2]> {
        match self {
            Self::Absent | Self::Tennokoe2(_) => None,
            Self::Cd(cd) => cd.drive.service(at).then(|| cd.drive.state.sample()),
        }
    }

    pub const fn dma_edge(&self, _channel: DmaChannel<cd::Channel>) -> Option<u64> {
        // The ADPCM transfer channel is connected by #560.
        match self {
            Self::Absent | Self::Cd(_) | Self::Tennokoe2(_) => None,
        }
    }

    pub fn claims_slot_page(&self, address: u32) -> bool {
        match self {
            Self::Absent | Self::Tennokoe2(_) => false,
            Self::Cd(cd) => cd.board.claims_slot_page(address),
        }
    }

    pub fn service_dma(&mut self, _channel: DmaChannel<cd::Channel>, _at: u64) {
        match self {
            Self::Absent | Self::Cd(_) | Self::Tennokoe2(_) => {}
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
            Self::Cd(cd) => cd.drive.reset(at),
            Self::Tennokoe2(backup) => backup.gate.locked = true,
            Self::Absent => {}
        }
    }
}
