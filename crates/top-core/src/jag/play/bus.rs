// SPDX-License-Identifier: MPL-2.0
//! Inline Play transfers through the exact board's decode and byte lanes.

use top_bus::{Access, Bus, Cycle, CycleKind, CycleReq, Finish, SampleAt};
use top_jrisc::{Cpu, Kind, PlayAccess, PlayMemory, PlayReply, Variant};

use super::video;

use crate::jag::{
    av::VideoCapture,
    board::Board,
    bus::{
        Arbiter, Target,
        arbiter::{Request, local_beats},
        deadline, risc_kind,
    },
    jerry::Jerry,
    machine::{DSP, GPU},
};

pub(super) struct Risc<'a> {
    pub board: &'a mut Board,
    pub bus: &'a mut Arbiter,
    pub at: u64,
    pub variant: Variant,
    pub video: &'a mut VideoCapture,
    pub reschedule: bool,
}

impl PlayMemory for Risc<'_> {
    fn transfer(&mut self, source: &mut Cpu, access: PlayAccess) -> PlayReply {
        if access.local_device {
            let at = self.at;
            let period = self.bus.period;
            self.reschedule |= self.variant == Variant::Dsp && access.kind == Kind::Write;
            let data = local_beats(
                access.address,
                access.width as u8,
                access.kind == Kind::Write,
                access.data,
                |beat, write| match self.variant {
                    Variant::Gpu => self.board.blitter.access(beat, write),
                    Variant::Dsp => Jerry::local(
                        &mut self.board.jerry.chip,
                        &self.board.wave,
                        beat,
                        write,
                        at,
                        period,
                    ),
                },
            );
            return PlayReply { data, clocks: 0 };
        }
        let req = Request {
            owner: match self.variant {
                Variant::Dsp => DSP,
                Variant::Gpu => GPU,
            },
            addr: access.address,
            width: access.width as u8,
            kind: risc_kind(access.kind),
            data: access.data,
            byte_enable: u8::MAX,
            ..Request::default()
        };
        let target = self
            .board
            .decode(req.addr, req.owner, req.kind, 0, self.bus.state.memcon1);
        if video_access(target, req.addr) {
            sync_video(self.board, self.bus, self.at, self.video);
        }
        self.reschedule |= matches!(target, Target::Butch | Target::Asic | Target::Cart);
        let rank = if access.kind != Kind::Fetch && source.flags() & 0x8000 != 0 {
            4
        } else {
            9
        };
        let wait = self.bus.play_wait(self.at, rank);
        let (data, _, clocks) = self
            .bus
            .play_transfer(req, self.board, self.at, Some(source));
        PlayReply {
            data,
            clocks: clocks + wait,
        }
    }

    fn sram_write(&mut self, address: u32, value: u32) {
        match self.variant {
            Variant::Gpu => Board::mirror_gpu(&mut self.board.gpu_ram, address, value),
            Variant::Dsp => Jerry::mirror_word(&mut self.board.jerry.ram, address, value),
        }
    }
}

pub(super) struct Main<'a> {
    pub board: &'a mut Board,
    pub bus: &'a mut Arbiter,
    pub at: u64,
    pub video: &'a mut VideoCapture,
}

fn video_access(target: Target, address: u32) -> bool {
    target == Target::Asic
        && matches!(
            address & 0x1f_ffff,
            0x10_0004..=0x10_0059 | 0x10_0400..=0x10_1d9f | 0x10_8800..=0x10_9d9f
        )
}

fn sync_video(board: &mut Board, bus: &Arbiter, at: u64, video: &mut VideoCapture) {
    video::advance(board, bus.period, deadline(at, 1, bus.period), video);
}

impl Bus for Main<'_> {
    fn cycle(&mut self, req: &CycleReq) -> Access {
        let at = self.at;
        let request = Request::cpu(*req);
        let target = self.board.decode(
            request.addr,
            request.owner,
            request.kind,
            req.fc,
            self.bus.state.memcon1,
        );
        if video_access(target, request.addr) {
            sync_video(self.board, self.bus, at, self.video);
        }
        let wait = self.bus.play_wait(at, 11);
        let (data, status, clocks) = self.bus.play_transfer(request, self.board, at, None);
        let clocks = clocks + wait;
        // The 68000 has a four-clock minimum, two clocks of controller
        // synchronisation, and ends each cycle on its own clock grid.
        let system = self.bus.period;
        let cpu = 2 * system;
        let end = deadline(at, (clocks + 2).max(8), system)
            .div_ceil(cpu)
            .saturating_mul(cpu);
        let sample = if req.kind == CycleKind::Iack {
            SampleAt::At(at)
        } else {
            SampleAt::None
        };
        let bytes = data.to_le_bytes();
        Access::Done(Cycle {
            grant: at,
            sample,
            effect: at,
            end,
            data: u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            status,
        })
    }

    fn finish(&mut self, _: u8, _: u32) -> Finish {
        Finish::Pending
    }
    fn abandon(&mut self, _: u8, at: u64) -> u64 {
        at
    }
    fn dismiss(&mut self, _: u8, _: u64) {}
    fn granted(&self, _: u8, _: u32) -> bool {
        false
    }
    fn until(&self) -> u64 {
        self.at.saturating_add(1)
    }
    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal.max(1))
    }
    fn fold_start(&self) -> bool {
        true
    }
}
