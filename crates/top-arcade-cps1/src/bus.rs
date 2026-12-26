// SPDX-License-Identifier: MPL-2.0
//! CPU-space acknowledge, byte strobes and memory effects. See the board
//! header and docs/research/cps1/README.md:97-142 (single-source).
//! The cores issue in local clocks. A grant holds the request until its
//! effect edge, even if a save or a raster transition interrupts the cycle.

use crate::{Board, Cps1Variant, Event, Profile, video::word};
use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, SampleAt, Size,
    Stop, Timing, Transaction,
};

pub(crate) fn schedule(req: &CycleReq) -> (Timing, u32) {
    let sound = req.master == 1;
    let base = match (sound, req.kind) {
        (false, _) | (true, CycleKind::Fetch | CycleKind::IoRead | CycleKind::IoWrite) => 4,
        (true, CycleKind::Iack) => 6,
        _ => 3,
    };
    let clocks = base + u32::from(req.extra_clocks);
    let grant = req.request.edge;
    let end = grant.saturating_add(u64::from(clocks));
    let early = sound && matches!(req.kind, CycleKind::Fetch | CycleKind::Iack);
    let effect = if early { end - 2 } else { end };
    let sample = if sound {
        SampleAt::At(end - 1)
    } else {
        SampleAt::None
    };
    (
        Timing {
            grant,
            sample,
            effect: Some(effect),
            end: Some(end),
        },
        clocks,
    )
}

struct Port<'a> {
    record: &'a mut Transaction,
    limit: u64,
}

impl Bus for Port<'_> {
    fn cycle(&mut self, req: &CycleReq) -> Access {
        if req.kind == CycleKind::Pin {
            let at = req.request.edge;
            return Access::Done(Cycle {
                grant: at,
                effect: at,
                end: at,
                sample: SampleAt::None,
                data: req.data,
                status: CycleStatus::Ok,
            });
        }
        let (timing, clocks) = schedule(req);
        *self.record = Transaction::posted(*req);
        assert!(self.record.grant(0, timing, clocks));
        Access::Granted(timing)
    }

    fn finish(&mut self, _: u8, _: u32) -> Finish {
        self.record.retire().map_or(Finish::Pending, Finish::Done)
    }

    fn abandon(&mut self, _: u8, at: u64) -> u64 {
        self.record.abandon().unwrap_or(at).max(at)
    }
    fn dismiss(&mut self, _: u8, _: u64) {}
    fn granted(&self, master: u8, seq: u32) -> bool {
        self.record.granted(master, seq)
    }
    fn until(&self) -> u64 {
        self.limit
    }
    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal.max(1))
    }
}

pub(super) fn run<C: Master>(cpu: &mut C, inputs: &C::Inputs, record: &mut Transaction, edge: u64) {
    if cpu.now() > edge {
        return;
    }
    let until = edge + 1;
    let mut bus = Port {
        record,
        limit: until,
    };
    if cpu.run(
        &mut bus,
        inputs,
        Limit {
            until,
            steps: u32::MAX,
        },
    ) == Stop::Dormant
    {
        cpu.skip_to(until);
    }
}

impl Board {
    pub(super) fn read_word(&self, addr: u32) -> u16 {
        let profile = self.config.profile;
        let inputs = self.regs.inputs;
        let offset = addr.wrapping_sub(profile.b_base());
        let index = addr as usize;
        match addr {
            0x20_0000..=0x2f_ffff if profile == Profile::Rainbow => match addr {
                0x20_1200 => 2,
                0x28_1200 => 0x40,
                _ => 0,
            },
            0..=0x3f_ffff => word(&self.regions.program, index),
            0x80_0000..=0x80_0007 => inputs.players(profile.variant()),
            0x80_0018..=0x80_001f => {
                let port = (index - 0x80_0018) / 2;
                let data = if port == 0 {
                    inputs.system(profile.variant())
                } else {
                    self.config.dips[port - 1]
                };
                u16::from_be_bytes([data, if profile.m_series() { data } else { 0xff }])
            }
            0x90_0000..=0x92_ffff => word(self.video.gfx.bytes(), index - 0x90_0000),
            0xff_0000..=0xff_ffff => word(self.work.bytes(), index & 0xffff),
            _ if offset < 64 => {
                if profile.kicks() == Some(offset as usize) {
                    let data = inputs.kicks();
                    if profile.m_series() {
                        data.swap_bytes()
                    } else {
                        data
                    }
                } else {
                    self.video.read_b(offset as usize)
                }
            }
            _ => 0xffff,
        }
    }

    pub(super) fn write_main(&mut self, addr: u32, wide: bool, data: u16) {
        let profile = self.config.profile;
        let upper = addr & 1 == 0;
        let lower = !upper || wide;
        let value = if upper && !wide { data << 8 } else { data };
        let [hi, lo] = value.to_be_bytes();
        let mask = if wide {
            0xffff
        } else if upper {
            0xff00
        } else {
            0xff
        };
        let merge = |old: &mut u16| *old = (*old & !mask) | (value & mask);
        let b = addr.wrapping_sub(profile.b_base());
        let index = addr as usize;
        match addr {
            0x80_0030..=0x80_0037 if upper && profile.variant() == Cps1Variant::Arcade => {
                self.regs.outputs.write(hi);
            }
            0x80_0100..=0x80_0123 => {
                let reg = (index & 63) / 2;
                merge(&mut self.video.control.a[reg]);
                if reg == 5 {
                    self.video.transfer();
                }
            }
            0x80_0180..=0x80_0187 => self.sound.levels.command = if lower { lo } else { hi },
            0x80_0188..=0x80_018f if lower => self.sound.levels.fade = lo,
            0x90_0000..=0x92_ffff => assert!(self.video.gfx.set_lane(
                (index - 0x90_0000) / 2,
                value,
                upper,
                lower
            )),
            0xff_0000..=0xff_ffff => {
                assert!(
                    self.work
                        .set_lane((index & 0xffff) / 2, value, upper, lower)
                );
            }
            _ if b < 64 && self.video.writable_b(b as usize & !1) => {
                merge(&mut self.video.control.b[b as usize / 2]);
            }
            _ => {}
        }
    }

    fn main_access(&mut self, req: &CycleReq) -> u32 {
        let addr = req.addr & 0xff_ffff;
        if req.kind == CycleKind::Iack {
            self.regs.irq = false;
            return 26;
        }
        let wide = req.size == Size::Word;
        if req.kind.is_write() {
            let [_, _, a, b] = req.data.to_be_bytes();
            self.write_main(addr, wide, u16::from_be_bytes([a, b]));
            return req.data;
        }
        let value = self.read_word(addr & !1);
        if wide {
            u32::from(value)
        } else {
            u32::from(value.to_be_bytes()[addr as usize & 1])
        }
    }

    fn z80_access(&mut self, req: &CycleReq) -> u32 {
        let addr = req.addr as usize & 0xffff;
        match req.kind {
            CycleKind::IoRead | CycleKind::Iack => 0xff,
            CycleKind::IoWrite => req.data,
            CycleKind::Write => {
                self.sound
                    .write(&self.regions, addr, req.data.to_le_bytes()[0]);
                req.data
            }
            _ => u32::from(self.sound.read(&self.regions, addr)),
        }
    }

    pub(super) fn effect(&mut self, index: usize, edge: u64) -> Option<Event> {
        let record = &self.regs.cycles[index];
        if record.pending_effect() != Some(edge) {
            return None;
        }
        let req = *record.req();
        let data = if index == 0 {
            self.main_access(&req)
        } else {
            self.z80_access(&req)
        };
        let record = &mut self.regs.cycles[index];
        record.mark_sample_taken();
        assert!(record.apply_effect(data, CycleStatus::Ok));
        Some(Event::Bus {
            sound: index == 1,
            kind: req.kind,
            address: req.addr,
            size: req.size,
            data,
        })
    }
}
