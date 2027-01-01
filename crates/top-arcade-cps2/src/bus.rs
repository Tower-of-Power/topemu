// SPDX-License-Identifier: MPL-2.0
//! Bus receipts use local CPU edges. Apply a granted effect once, before
//! the master resumes. See docs/research/cps2/README.md:61-159 and the
//! crate header. Use a ten-clock E period for CPU-space autovectors
//! (top-m68000/src/engine.rs:30-33). The initial E phase is provisional.
//! No additional target or sound grant delays are established (U-5640).
//! The function code selects the deciphered program (see the cipher module).

use crate::{Board, DOT_TICKS, Event, MAIN_TICKS, Profile, video::word};
use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, SampleAt, Size,
    Stop, Timing, Transaction,
};

pub(super) fn schedule(req: &CycleReq) -> (Timing, u32) {
    let grant = req.request.edge;
    let sound = req.master == 1;
    let base = match (sound, req.kind) {
        // First E falling edge at or after grant + 9. On this grid
        // E falls at phase 0, so add (1 - grant) modulo 10.
        (false, CycleKind::Iack) => 9 + ((11 - grant % 10) % 10).to_le_bytes()[0],
        (true, CycleKind::Iack) => 6,
        (true, CycleKind::Read | CycleKind::Write) => 3,
        _ => 4,
    };
    let clocks = u32::from(base) + u32::from(req.extra_clocks);
    let end = grant.saturating_add(u64::from(clocks));
    let early = sound && matches!(req.kind, CycleKind::Fetch | CycleKind::Iack);
    let timing = Timing {
        grant,
        sample: if sound {
            SampleAt::At(end - 1)
        } else {
            SampleAt::None
        },
        effect: Some(if early { end - 2 } else { end }),
        end: Some(end),
    };
    (timing, clocks)
}

struct Port<'a> {
    cycle: &'a mut Transaction,
    until: u64,
    reset_seen: bool,
}

impl Bus for Port<'_> {
    fn cycle(&mut self, req: &CycleReq) -> Access {
        if req.kind == CycleKind::Pin {
            let at = req.request.edge;
            return Access::Done(Cycle {
                grant: at,
                sample: SampleAt::None,
                effect: at,
                end: at,
                data: req.data,
                status: CycleStatus::Ok,
            });
        }
        if self.cycle.granted(req.master, req.seq) {
            return Access::Granted(self.cycle.timing());
        }
        let (timing, charge) = schedule(req);
        *self.cycle = Transaction::posted(*req);
        assert!(self.cycle.grant(0, timing, charge));
        Access::Granted(timing)
    }

    fn finish(&mut self, master: u8, seq: u32) -> Finish {
        if !self.cycle.granted(master, seq) {
            return Finish::Pending;
        }
        self.cycle.retire().map_or(Finish::Pending, Finish::Done)
    }

    fn granted(&self, master: u8, seq: u32) -> bool {
        self.cycle.granted(master, seq)
    }

    fn abandon(&mut self, _: u8, at: u64) -> u64 {
        self.reset_seen = true;
        self.cycle.abandon().unwrap_or(at).max(at)
    }

    fn dismiss(&mut self, _: u8, _: u64) {
        self.reset_seen = true;
    }

    fn until(&self) -> u64 {
        self.until
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal.max(1))
    }
}

fn run<C: Master>(cpu: &mut C, pins: &C::Inputs, cycle: &mut Transaction, edge: u64) -> bool {
    if cpu.now() > edge {
        return false;
    }
    let until = edge + 1;
    let mut port = Port {
        cycle,
        until,
        reset_seen: false,
    };
    if cpu.run(
        &mut port,
        pins,
        Limit {
            until,
            steps: u32::MAX,
        },
    ) == Stop::Dormant
    {
        cpu.skip_to(until);
        // A halted Z80 samples only at the next dummy M1's T4.
        if cpu.now() < until {
            cpu.skip_to(until + 3);
        }
    }
    port.reset_seen
}

impl Board {
    // Both lanes share the word decode. CPU-space acknowledges never enter this map.
    fn main_word_address(&self, address: u32) -> u32 {
        let word = address & 0xff_fffe;
        if self.config.profile == Profile::Phoenix && (0xff_fff0..=0xff_fffa).contains(&word) {
            0x40_0000 | (word & 15)
        } else {
            word
        }
    }

    /// Non-destructive 68000 data-space word inspection. CPU-space
    /// interrupt acknowledges are distinct even at the same address.
    #[must_use]
    pub fn peek_word(&self, address: u32) -> u16 {
        let addr = self.main_word_address(address);
        let index = addr as usize;
        let video = &self.video;
        let inputs = self.regs.inputs;
        let panel = self.config.panel;
        match addr {
            0..=0x3f_ffff => word(&self.media.program, index),
            0x40_0000..=0x40_000b => video.control.output[(index & 15) / 2],
            0x61_8000..=0x61_9fff => 0xff00 | u16::from(self.shared.bytes()[(index & 0x1fff) / 2]),
            0x70_8000..=0x70_ffff => {
                let other = usize::from(!video.control.selected);
                word(video.banks[other].bytes(), index & 0x1fff)
            }
            0x80_0140..=0x80_017f | 0x80_4140..=0x80_417f => video
                .control
                .read_b((index & 63) / 2, crate::dot_at(self.tick())),
            0x80_4000 if self.regs.outputs.counts_selected(panel) => 0,
            0x80_4000 => inputs.players(panel, false),
            0x80_4010 => inputs.players(panel, true),
            0x80_4020 => inputs.system(panel, self.eeprom.data_out()),
            0x80_4030 => self.regs.outputs.volume_pins(),
            0x90_0000..=0x92_ffff => word(video.gfx.bytes(), index - 0x90_0000),
            0xff_0000..=0xff_ffff => word(self.work.bytes(), index & 0xffff),
            _ => 0xffff,
        }
    }

    /// Like [`Self::peek_word`] for program space, where a protected board
    /// deciphers its sockets.
    #[must_use]
    pub fn peek_program(&self, address: u32) -> u16 {
        let index = (address & 0xff_fffe) as usize;
        if index < self.media.plain.len() {
            word(&self.media.plain, index)
        } else {
            self.peek_word(address)
        }
    }

    pub(super) fn write_main(&mut self, address: u32, wide: bool, data: u16) {
        let upper = address & 1 == 0;
        let lower = !upper || wide;
        let (value, mask) = match (upper, lower) {
            (true, true) => (data, 0xffff),
            (true, false) => (data << 8, 0xff00),
            _ => (data & 0xff, 0xff),
        };
        let addr = self.main_word_address(address);
        let i = addr as usize;
        let video = &mut self.video;
        match addr {
            0x40_0000..=0x40_000b => {
                let output = &mut video.control.output[(i & 15) / 2];
                *output = (*output & !mask) | value;
                video.invalidate();
            }
            0x61_8000..=0x61_9fff if lower => {
                assert!(self.shared.set((i & 0x1fff) / 2, value.to_le_bytes()[0]));
            }
            0x70_0000..=0x70_1fff | 0x70_8000..=0x70_ffff => {
                let bank = usize::from(video.control.selected ^ (addr >= 0x70_8000));
                assert!(video.banks[bank].set_lane((i & 0x1fff) / 2, value, upper, lower));
            }
            0x80_0100..=0x80_013f | 0x80_4100..=0x80_413f => {
                video.write_a((i & 63) / 2, value, mask);
            }
            0x80_0140..=0x80_017f | 0x80_4140..=0x80_417f => {
                video.control.write_b((i & 63) / 2, value, mask);
            }
            0x80_4040 => self.write_io(value, mask),
            0x80_40e0 if lower => video.control.selected = value & 1 != 0,
            0x90_0000..=0x92_ffff => {
                assert!(video.gfx.set_lane((i - 0x90_0000) / 2, value, upper, lower));
            }
            0xff_0000..=0xff_ffff => {
                assert!(self.work.set_lane((i & 0xffff) / 2, value, upper, lower));
            }
            _ => {}
        }
    }

    fn main_access(&mut self, req: &CycleReq) -> u32 {
        if req.kind == CycleKind::Iack {
            self.video.control.ipl = 0;
            return 24 + ((req.addr >> 1) & 7);
        }
        let wide = req.size == Size::Word;
        if req.kind.is_write() {
            let [lo, hi, ..] = req.data.to_le_bytes();
            self.write_main(req.addr, wide, u16::from_le_bytes([lo, hi]));
            return req.data;
        }
        // FC bits 1..0 = 2 is program space in both modes.
        let value = if req.fc & 3 == 2 {
            self.peek_program(req.addr)
        } else {
            self.peek_word(req.addr)
        };
        if wide {
            u32::from(value)
        } else {
            u32::from(value.to_be_bytes()[req.addr as usize & 1])
        }
    }

    fn sound_access(&mut self, req: &CycleReq) -> u32 {
        let addr = req.addr as usize & 0xffff;
        match req.kind {
            CycleKind::Iack => {
                self.regs.sound_irq = false;
                0xff
            }
            CycleKind::IoRead => 0xff,
            CycleKind::IoWrite => req.data,
            CycleKind::Write => {
                self.sound_write(addr, req.data.to_le_bytes()[0]);
                req.data
            }
            _ => u32::from(self.sound_read(addr)),
        }
    }

    fn effect(&mut self, master: usize, edge: u64, emit: &mut impl FnMut(u64, Event)) {
        let cycle = &self.regs.cycles[master];
        if cycle.pending_effect() != Some(edge) {
            return;
        }
        let req = *cycle.req();
        let clocks = cycle.charged();
        let wait_clocks = if master == 0 && req.kind == CycleKind::Iack {
            clocks - 4 - u32::from(req.extra_clocks)
        } else {
            0
        };
        let data = if master == 0 {
            self.main_access(&req)
        } else {
            self.sound_access(&req)
        };
        let cycle = &mut self.regs.cycles[master];
        cycle.mark_sample_taken();
        assert!(cycle.apply_effect(data, CycleStatus::Ok));
        emit(
            self.tick(),
            Event::Bus {
                sound: master == 1,
                kind: req.kind,
                address: req.addr,
                size: req.size,
                clocks,
                wait_clocks,
                data,
            },
        );
    }

    pub(super) fn cpu_edges(&mut self, emit: &mut impl FnMut(u64, Event)) {
        let edge = self.tick() / MAIN_TICKS;
        let mut main = top_m68000::Inputs::default();
        main.ipl.level = self.video.control.ipl;
        let mut sound = top_z80::Z80Inputs::default();
        sound.int.level = u8::from(self.regs.sound_irq);
        self.effect(0, edge, emit);
        run(&mut self.main, &main, &mut self.regs.cycles[0], edge);
        if self.tick() % DOT_TICKS == 0 {
            let edge = self.tick() / DOT_TICKS;
            sound.reset = self.regs.reset;
            self.effect(1, edge, emit);
            if run(&mut self.z80, &sound, &mut self.regs.cycles[1], edge) {
                self.regs.decided = sound.reset.edge_id;
            }
        }
    }
}
