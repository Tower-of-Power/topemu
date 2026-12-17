// SPDX-License-Identifier: MPL-2.0
//! SYS §§3–4. The board owns the interrupt latches, RAM and bus occupancy.
//! Keep the M1 data edge separate from the last T-state sample.
use super::{Exec, Execution, Grid, Machine, Mcu, Resource, Source, board::Board};
use top_bus::{
    Access, Apply, Bus, Class, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, Received,
    Reservation, SampleAt, SourceId, Transaction,
};
use top_time::{DomainId, Time};
use top_z80::{Registers, Silicon, Z80, Z80Config, Z80Inputs};

pub(super) const CONFIG: Z80Config = Z80Config {
    master: 1,
    domain: DomainId::Ngp,
    period: Grid::Z80,
    silicon: Silicon::Nmos,
    private_ram_halt: false,
};
const T: u64 = Grid::Z80.get() as u64;
pub(super) fn fresh(at: u64) -> Z80 {
    Z80::new(CONFIG, Registers::power_on(), at)
}

// A shared M1 retains RAM for two T-states after delivering its byte.
pub(super) const M1_TAIL: u64 = 2 * T;

impl Board {
    pub(super) fn gate(&mut self, mcu: &mut Mcu, cpu: &mut Z80, value: u8, at: u64) {
        if !matches!(value, 0x55 | 0xaa) {
            return;
        }
        self.enabled = value == 0x55;
        self.retry = 0;
        // A reset revokes the result, never an already granted strobe.
        let free = self
            .sound
            .abandon()
            .unwrap_or(at)
            .max(at)
            .max(self.shared_until);
        *cpu = fresh(free);
        if self.enabled {
            mcu.clear_z80_irq();
            self.nmi = 0;
        }
    }
    pub(super) fn strobe(&mut self, cpu: &Z80) {
        if self.nmi == cpu.state().sampled_inputs().1 {
            self.nmi = self.nmi.wrapping_add(1);
        }
    }
}

pub(super) fn shared(req: &CycleReq) -> bool {
    matches!(
        req.kind,
        CycleKind::Read | CycleKind::Write | CycleKind::Fetch
    ) && req.addr < 0x1000
}

impl Machine {
    pub(super) fn sound_inputs(&self) -> Z80Inputs {
        Z80Inputs {
            nmi: Received {
                edge_id: self.board.nmi,
                ..Received::default()
            },
            int: Received {
                level: u8::from(self.mcu.z80_irq()),
                ..Received::default()
            },
            ..Z80Inputs::default()
        }
    }
    pub(super) fn sample_sound(&self, at: u64) -> u8 {
        let tx = &self.board.sound;
        let req = tx.req();
        if tx.pending_effect() != Some(at)
            || !matches!(req.kind, CycleKind::Read | CycleKind::Fetch)
        {
            return 0;
        }
        match req.addr {
            0..=0xfff => self.memory.shared.bytes()[req.addr as usize],
            0x8000 => self.board.mailbox,
            _ => 0,
        }
    }
    fn sound_write(&mut self, r: CycleReq, at: u64) {
        let v = r.data.to_le_bytes()[0];
        match (r.kind, r.addr) {
            (CycleKind::Write, 0..=0xfff) => {
                assert!(self.memory.shared.write(r.addr as usize, &[v]));
            }
            (CycleKind::Write, 0x4000..=0x4001) => self.audio.sound_write(r.addr, v, at),
            (CycleKind::Write, 0x8000) => self.board.mailbox = v,
            (CycleKind::Write, 0xc000) => self.mcu.pin(Source::Int5, true),
            (CycleKind::IoWrite, port) if port & 255 == 255 => {
                self.mcu.clear_z80_irq();
                self.mcu.pin(Source::Int5, false);
            }
            _ => {}
        }
    }
    pub(super) fn step_sound<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        at: u64,
        pins: Z80Inputs,
        data: u8,
    ) {
        if self.board.sound.pending_effect() == Some(at) {
            let req = *self.board.sound.req();
            if req.kind == CycleKind::Fetch && shared(&req) {
                self.board.shared_m1_tail = Some(at);
            }
            self.sound_write(req, at);
            self.board.sound.mark_sample_taken();
            assert!(self.board.sound.apply_effect(data.into(), CycleStatus::Ok));
            exec.apply(
                Resource::Sound as u16,
                &Apply {
                    source: SourceId::Master(1),
                    order: 1,
                    at: Time::ngp(at),
                    addr: req.addr,
                    written: req.data,
                    sampled: data.into(),
                    status: CycleStatus::Ok,
                    class: if req.kind.is_write() {
                        Class::Change
                    } else {
                        Class::Sample
                    },
                },
            );
        }
        let waiting = self
            .mcu
            .starting()
            .or_else(|| self.cpu.starting())
            .is_some_and(|req| req.start <= at && (0x7000..0x8000).contains(&req.address));
        let board = &mut self.board;
        if board.enabled && self.sound.now().max(board.retry) <= at {
            let mut bus = Port {
                board,
                exec,
                at,
                waiting,
            };
            let result = self.sound.run(
                &mut bus,
                &pins,
                Limit {
                    until: at + 1,
                    steps: u32::MAX,
                },
            );
            debug_assert_ne!(result, top_bus::Stop::Dormant);
        }
    }
}

struct Port<'a, 'e, X: Exec> {
    board: &'a mut Board,
    exec: &'a mut Execution<'e, X>,
    at: u64,
    waiting: bool,
}

pub(super) fn timing(req: &CycleReq, grant: u64) -> (top_bus::Timing, u32) {
    let clocks = u32::from(req.extra_clocks)
        + match req.kind {
            CycleKind::Fetch | CycleKind::IoRead | CycleKind::IoWrite => 4,
            CycleKind::Iack => 6,
            _ => 3,
        };
    let end = grant.saturating_add(T * u64::from(clocks));
    let early = matches!(req.kind, CycleKind::Fetch | CycleKind::Iack);
    let sample = grant.saturating_add(T * u64::from(clocks - 1));
    let effect = if early {
        grant.saturating_add(T * u64::from(clocks - 2))
    } else {
        end
    };
    (
        top_bus::Timing {
            grant,
            sample: SampleAt::At(sample),
            effect: Some(effect),
            end: Some(end),
        },
        clocks,
    )
}

impl<X: Exec> Bus for Port<'_, '_, X> {
    const OBSERVED: bool = X::OBSERVED;
    fn cycle(&mut self, req: &CycleReq) -> Access {
        let b = &mut *self.board;
        b.sound = Transaction::posted(*req);
        if shared(req)
            && (self.waiting
                || b.beat
                    .is_some_and(|beat| (0x7000..0x8000).contains(&beat.req.address)))
        {
            b.retry = self.at.saturating_add(T);
            return Access::Posted;
        }
        let (timing, clocks) = timing(req, self.at);
        if shared(req) {
            b.shared_m1_tail = None;
            b.shared_until = timing.end.unwrap_or(u64::MAX);
        }
        b.retry = 0;
        assert!(b.sound.grant(Resource::Sound as u16, timing, clocks));
        self.exec.reserve(
            Resource::Sound as u16,
            &Reservation {
                master: 1,
                seq: req.seq,
                grant: Time::ngp(self.at),
                end: timing.end.map(Time::ngp),
            },
        );
        Access::Granted(timing)
    }
    fn finish(&mut self, master: u8, seq: u32) -> Finish {
        debug_assert!(self.granted(master, seq));
        self.board
            .sound
            .retire()
            .map_or(Finish::Pending, Finish::Done)
    }
    fn abandon(&mut self, _: u8, at: u64) -> u64 {
        self.board.sound.abandon().unwrap_or(at).max(at)
    }
    fn dismiss(&mut self, _: u8, _: u64) {}
    fn granted(&self, master: u8, seq: u32) -> bool {
        self.board.sound.granted(master, seq)
    }
    fn until(&self) -> u64 {
        self.at + 1
    }
    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal.max(1))
    }
    fn probe(&mut self, event: &top_bus::ProbeEvent) {
        self.exec.probe(event);
    }
}
