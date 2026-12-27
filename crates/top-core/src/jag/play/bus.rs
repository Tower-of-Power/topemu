// SPDX-License-Identifier: MPL-2.0
//! Inline Play transfers through the exact board's decode and byte lanes.

use top_bus::{Access, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Observer, SampleAt};
use top_jrisc::{Cpu, Kind, PlayAccess, PlayMemory, PlayReply, Variant, Width};

use super::video;

use crate::{
    exec::{Exec, Execution},
    jag::{
        av::VideoCapture,
        board::Board,
        bus::{
            Arbiter, Target,
            arbiter::{Request, local_beats},
            deadline, risc_kind,
        },
        jerry::Jerry,
        machine::{DSP, GPU},
    },
    profile::{Hooks, Stage},
};

pub(super) struct Risc<'a, 'b, X: Exec> {
    pub run: &'a mut Execution<'b, X>,
    pub board: &'a mut Board,
    pub bus: &'a mut Arbiter,
    pub at: u64,
    pub variant: Variant,
    pub video: &'a mut VideoCapture,
    pub reschedule: bool,
}

impl<X: Exec> Risc<'_, '_, X> {
    /// DRAM in the current map. Its data needs no device callback.
    fn quiet_dram(&self, address: u32, width: Width, kind: Kind) -> bool {
        let high = self.bus.state.memcon1 & 1 != 0;
        let physical = if high {
            address
        } else {
            address.wrapping_sub(0xc0_0000)
        };
        let limit = if kind == Kind::Write {
            0x20_0000
        } else {
            0x80_0000
        };
        self.board.state.overlay_done && physical.saturating_add(width as u32) <= limit
    }

    /// A read that lies wholly in ROM no access can change: the cartridge
    /// outside the Memory Track pass-through width, and the CD boot ROM. A
    /// development board is not ROM.
    /// The 68000 port keeps the same reads inside its budget.
    fn immutable_rom(&self, address: u32, width: Width) -> bool {
        let memcon1 = self.bus.state.memcon1;
        let owner = match self.variant {
            Variant::Dsp => DSP,
            Variant::Gpu => GPU,
        };
        let last = address.saturating_add(width as u32 - 1);
        self.board.state.overlay_done
            && [address, last].into_iter().all(|addr| {
                match self.board.decode(addr, owner, CycleKind::Read, 0, memcon1) {
                    Target::Expansion => true,
                    Target::Cart => {
                        self.board.cart.is_rom() && (self.board.cd.is_none() || memcon1 & 7 != 3)
                    }
                    _ => false,
                }
            })
    }
}

impl<X: Exec> PlayMemory for Risc<'_, '_, X> {
    fn peek_code(&self, address: u32) -> Option<u16> {
        if !self.quiet_dram(address, Width::Word, Kind::Fetch) {
            return None;
        }
        let offset = (address & super::super::board::DRAM_MASK) as usize;
        let bytes = self.board.dram.bytes().get(offset..offset + 2)?;
        Some(u16::from_be_bytes([bytes[0], bytes[1]]))
    }

    fn quiet_operand(&self, address: u32, width: Width, kind: Kind) -> bool {
        self.quiet_dram(address, width, kind)
            || (kind == Kind::Read && self.immutable_rom(address, width))
    }

    fn stable_local_read(&self, address: u32, width: Width) -> bool {
        let end = address.saturating_add(width as u32);
        match self.variant {
            Variant::Gpu => {
                address >= 0xf0_2238 && end <= 0xf0_223c && self.board.blitter.stable_play_status()
            }
            // The wave table ROM on the DSP's local bus. Jerry answers it
            // from the fitted image alone, with no register or time input.
            Variant::Dsp => address >= 0xf1_d000 && end <= 0xf1_e000,
        }
    }

    fn repeat_stamp(&self, clock: u64) -> Option<[Option<u32>; 2]> {
        self.bus.repeat_rows(clock.saturating_mul(self.bus.period))
    }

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
        let owner = match self.variant {
            Variant::Dsp => DSP,
            Variant::Gpu => GPU,
        };
        let kind = risc_kind(access.kind);
        let width = access.width as u8;
        let rank = if access.kind != Kind::Fetch && source.flags() & 0x8000 != 0 {
            4
        } else {
            9
        };
        let at = source.now().saturating_mul(self.bus.period).max(self.at);
        let wait = self.bus.play_wait(at, rank);
        if let Some((data, clocks)) =
            self.bus
                .play_dram(self.board, owner, kind, access.address, width, access.data)
        {
            return PlayReply {
                data,
                clocks: clocks + wait,
            };
        }
        let req = Request {
            owner,
            kind,
            width,
            addr: access.address,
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
        // A wide write can start outside a video window. Inspect all its
        // words without introducing a new synchronization point in Play.
        if X::Obs::DRAW_LIST && target == Target::Asic && kind.is_write() {
            self.run.present(|obs| {
                super::super::draw::external(obs, &self.board.tom.raster, req.addr, width);
            });
        }
        self.reschedule |= matches!(target, Target::Butch | Target::Asic | Target::Cart);
        let (data, _, clocks) = self.bus.play_transfer(req, self.board, at, Some(source));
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

pub(super) struct Main<'a, 'b, H, X: Exec, const QUIET: bool> {
    pub run: &'a mut Execution<'b, X>,
    pub board: &'a mut Board,
    pub bus: &'a mut Arbiter,
    pub at: u64,
    pub video: &'a mut VideoCapture,
    pub until: u64,
    pub reschedule: bool,
    pub writes: u64,
    pub hooks: H,
}

impl<H, X: Exec> Main<'_, '_, H, X, true> {
    pub fn repeat_stamp(&self, at: u64) -> Option<([Option<u32>; 2], u64)> {
        if at < self.at {
            return None;
        }
        self.bus.repeat_rows(at).map(|rows| (rows, self.writes))
    }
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

impl<H: Hooks, X: Exec, const QUIET: bool> Bus for Main<'_, '_, H, X, QUIET> {
    fn instruction_retired(&mut self, _: u64) {
        self.hooks.work(Stage::M68000, 1);
    }

    fn cycle(&mut self, req: &CycleReq) -> Access {
        let at = if QUIET {
            self.at.max(req.request.edge)
        } else {
            self.at
        };
        if QUIET && !matches!(req.kind, CycleKind::Fetch | CycleKind::Read) {
            self.writes += 1;
        }
        let wait = self.bus.play_wait(at, 11);
        let (data, status, clocks) = if req.fc != 7
            && !matches!(req.kind, CycleKind::Iack | CycleKind::Pin)
            && let Some((data, clocks)) = self.bus.play_dram(
                self.board,
                req.master,
                req.kind,
                req.addr & 0xff_ffff,
                req.size as u8,
                u64::from(req.data),
            ) {
            (data, CycleStatus::Ok, clocks)
        } else {
            let request = Request::cpu(*req);
            let target = self.board.decode(
                request.addr,
                request.owner,
                request.kind,
                req.fc,
                self.bus.state.memcon1,
            );
            let immutable_rom = !req.kind.is_write()
                && (target == Target::Expansion
                    || (target == Target::Cart
                        && self.board.cart.is_rom()
                        && (self.board.cd.is_none() || self.bus.state.memcon1 & 7 != 3)));
            if QUIET
                && !immutable_rom
                && !matches!(
                    target,
                    Target::Dram0 | Target::Dram1 | Target::Console | Target::Hole
                )
            {
                return Access::Posted;
            }
            self.reschedule |= matches!(target, Target::Butch | Target::Asic | Target::Cart);
            if video_access(target, request.addr) {
                sync_video(self.board, self.bus, at, self.video);
            }
            if X::Obs::DRAW_LIST && target == Target::Asic && request.kind.is_write() {
                self.run.present(|obs| {
                    super::super::draw::external(
                        obs,
                        &self.board.tom.raster,
                        request.addr,
                        request.width,
                    );
                });
            }
            self.bus.play_transfer(request, self.board, at, None)
        };
        let clocks = clocks + wait;
        // The 68000 has a four-clock minimum, two clocks of controller
        // synchronisation, and ends each cycle on its own clock grid.
        // `at` is already on the 2-system-clock 68000 grid.
        let system = self.bus.period;
        debug_assert_eq!(at % (2 * system), 0);
        let end = deadline(at, ((clocks + 2).max(8) + 1) & !1, system);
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
        self.until
    }
    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal.max(1))
    }
    fn fold_start(&self) -> bool {
        true
    }
}
