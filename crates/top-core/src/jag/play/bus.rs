// SPDX-License-Identifier: MPL-2.0
//! Inline Play transfers through the exact board's decode and byte lanes.

use top_bus::{Access, Bus, Cycle, CycleKind, CycleReq, Finish, SampleAt};
use top_jrisc::{Cpu, Kind, PlayAccess, PlayMemory, PlayReply, Variant};

use crate::jag::{
    board::Board,
    bus::{
        Arbiter,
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
        self.reschedule |= access.kind == Kind::Write;
        let (data, _, clocks) = self
            .bus
            .play_transfer(req, self.board, self.at, Some(source));
        PlayReply { data, clocks }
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
}

impl Bus for Main<'_> {
    fn cycle(&mut self, req: &CycleReq) -> Access {
        let at = self.at;
        let (data, status, clocks) =
            self.bus
                .play_transfer(Request::cpu(*req), self.board, at, None);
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
