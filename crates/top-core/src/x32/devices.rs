// SPDX-License-Identifier: MPL-2.0
//! Timestamped X device kernels shared by serial settlement and owner service.
//! These functions do not enter either scheduler or publish host output.
use super::{dreq, input, map, pwm, video};
use top_bus::{AdapterObservation, CycleReq, RecordPhase, Size, Transaction};

pub(super) struct State<'a> {
    pub video: &'a mut video::Video,
    pub pwm: &'a mut pwm::Pwm,
    pub fifo: &'a mut dreq::Fifo,
    pub receiver: &'a mut input::Receiver,
}

pub(super) struct AudioChange {
    pub at: u64,
    pub period: u16,
    pub source: [i16; 2],
    pub next: Option<u64>,
}

pub(super) struct Effect {
    pub data: u32,
    pub observation: Option<AdapterObservation>,
    pub audio: Option<AudioChange>,
}

pub(super) fn access<const GRID: bool>(
    state: &mut State<'_>,
    map: &mut map::Map,
    req: &CycleReq,
    at: u64,
    sampled: Option<[u8; 2]>,
) -> Effect {
    access_with_fills::<GRID>(state, map, req, at, sampled, |_| {})
}

pub(super) fn access_with_fills<const GRID: bool>(
    state: &mut State<'_>,
    map: &mut map::Map,
    req: &CycleReq,
    at: u64,
    sampled: Option<[u8; 2]>,
    observe: impl FnOnce(top_bus::observe::MarsFill),
) -> Effect {
    let sh = usize::from(req.master) >= super::M_MASTERS;
    let mut audio = None;
    let (data, observation) = if video::selects(req.addr, sh) {
        let old = state.video.irq_raster();
        let fm = if GRID {
            state.receiver.fm(req)
        } else {
            map.irq.fm
        };
        let result = state.video.access_with_fills(req, fm, at, observe);
        if GRID && state.video.irq_raster() != old {
            state
                .receiver
                .raster_write(at, state.video.irq_raster(), req.master);
        }
        result
    } else if pwm::Pwm::md(req) || pwm::Pwm::sh(req) {
        let old = state.pwm.programming();
        let logging = state.video.diagnostics.enabled();
        let was_running = logging && state.pwm.running();
        let result = state.pwm.access(req, at, sampled);
        if req.kind.is_write() && req.addr & 15 < 4 {
            if logging && was_running != state.pwm.running() {
                state.video.diagnostics.push(crate::DiagnosticEvent::Pwm {
                    running: !was_running,
                });
            }
            if GRID && old != state.pwm.programming() {
                state
                    .receiver
                    .pwm_write(at, state.pwm.programming(), req.master);
            }
            audio = Some(AudioChange {
                at,
                period: state.pwm.audio_period(),
                source: state.pwm.audio_source(),
                next: state.pwm.audio_next(),
            });
        }
        result
    } else {
        let before = state.fifo.request_state();
        let rv = map.rv;
        let result = state.fifo.access(req, &mut map.rv, at);
        if rv != map.rv {
            state.video.diagnostics.rv_toggle();
        }
        if GRID && state.fifo.request_state() != before {
            state.receiver.fifo_cause = state.fifo.deadline().is_some().then_some(input::Cause {
                at,
                master: req.master,
            });
        }
        result
    };
    Effect {
        data,
        observation,
        audio,
    }
}

/// The SH-ready milestone, including the first word of a long VDP access.
/// The caller still owns same-time contender collection and open-cycle resolution.
pub(super) fn sh_ready<const GRID: bool>(
    video: &video::Video,
    record: &Transaction,
    fm: bool,
    receiver: &input::Receiver,
    at: u64,
) -> u64 {
    if record.phase() != RecordPhase::Granted
        || record.timing().end.is_some()
        || !video::selects(record.req().addr, true)
    {
        return u64::MAX;
    }
    let req = *record.req();
    if GRID && let Some(due) = receiver.gain(&req) {
        return due.max(at);
    }
    let fm = if GRID { receiver.fm(&req) } else { fm };
    let long = video::long_vdp(&req);
    let half = video.regs.half;
    let first = long && half.is_none();
    let base = if long {
        half.map_or(record.timing().grant, |h| h.at)
    } else {
        record.timing().grant
    };
    let nominal = base.saturating_add(video::sh_clocks(&req) * u64::from(top_time::SH2_TICKS));
    let beat = if long {
        CycleReq {
            addr: req.addr + if first { 0 } else { 2 },
            size: Size::Word,
            ..req
        }
    } else {
        req
    };
    let lead = u64::from(!first);
    super::cart_ready_edge(
        video.earliest(&beat, true, fm, nominal.max(at.saturating_add(lead))),
        u64::from(top_time::SH2_TICKS),
    )
    .saturating_sub(lead)
}

pub(super) struct FirstBeat {
    pub req: CycleReq,
    pub effect: Effect,
    pub strict_access: bool,
}
pub(super) struct Milestone<R> {
    pub md: R,
    pub ready: u64,
    pub fill: u64,
    pub resolved: Option<(CycleReq, u64)>,
    pub first: Option<FirstBeat>,
    pub latch: u64,
    pub switch: u64,
    pub blank_exchange: bool,
}

/// Shared equality group: buffered drain, readiness/first word, fill completion.
/// The M callback settles its readiness after the drain and before the SH beat.
pub(super) fn advance<const GRID: bool, const RASTER: bool, R>(
    state: &mut State<'_>,
    map: &mut map::Map,
    record: &mut Transaction,
    at: u64,
    exact: bool,
    md_ready: impl FnOnce(&mut video::Video, &input::Receiver) -> R,
) -> Milestone<R> {
    advance_with_fills::<GRID, RASTER, R>(state, map, record, at, exact, md_ready, |_| {})
}

pub(super) fn advance_with_fills<const GRID: bool, const RASTER: bool, R>(
    state: &mut State<'_>,
    map: &mut map::Map,
    record: &mut Transaction,
    at: u64,
    exact: bool,
    md_ready: impl FnOnce(&mut video::Video, &input::Receiver) -> R,
    mut observe: impl FnMut(top_bus::observe::MarsFill),
) -> Milestone<R> {
    if state.video.drain_edge() == at {
        state.video.drain();
    }
    let md = md_ready(state.video, state.receiver);
    let ready = sh_ready::<GRID>(state.video, record, map.irq.fm, state.receiver, at);
    let req = *record.req();
    let mut first = None;
    let resolved = if ready != at {
        None
    } else if video::long_vdp(&req) && state.video.regs.half.is_none() {
        let beat = CycleReq {
            size: Size::Word,
            data: req.data >> 16,
            ..req
        };
        let fm = if GRID {
            state.receiver.fm(&beat)
        } else {
            map.irq.fm
        };
        let strict_access = state.video.strict_access(&beat, fm);
        let effect = access_with_fills::<GRID>(state, map, &beat, at, None, &mut observe);
        let value = effect.data;
        first = Some(FirstBeat {
            req: beat,
            effect,
            strict_access,
        });
        state.video.regs.half = Some(video::Half {
            at,
            data: u16::try_from(value).unwrap(),
        });
        None
    } else {
        assert!(record.resolve_open(at + 1, at + 1, top_bus::SampleAt::None));
        Some((req, at + 1))
    };
    let fill = state.video.fill_edge();
    if fill == at {
        state.video.finish_fill_with(observe);
    }
    let latch = if !RASTER {
        u64::MAX
    } else if exact {
        state.video.latch_edge(at)
    } else {
        state.video.calendar_latch_edge(at)
    };
    let switch = if !RASTER {
        u64::MAX
    } else if exact {
        state.video.switch_edge(at)
    } else {
        state.video.calendar_switch_edge(at)
    };
    if latch == at || switch == at {
        state.video.capture_until(at);
    }
    let blank_exchange = latch == at && state.video.latch();
    if switch == at {
        state.video.vblank();
    }
    Milestone {
        md,
        ready,
        fill,
        resolved,
        first,
        latch,
        switch,
        blank_exchange,
    }
}
