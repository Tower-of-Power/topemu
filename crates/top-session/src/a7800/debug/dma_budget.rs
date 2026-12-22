// SPDX-License-Identifier: MPL-2.0
//! Reversible DMA budget and register trace derived from retained board events.
//!
//! DMA accounting uses the request line, charged dot count and explicit cutoff.
//! The grant, all logical reads, and the pass result share an edge. Reads keep
//! their ordinals. The release deadline and observed release are separate.

use core::any::Any;

use top_core::{
    Time,
    a7800::{
        BoardConfig, BoardEvent, BoardTarget, CpuWait, MariaCutoff, SallyAccessKind, SallyDirection,
    },
    cartridge::a7800::{Mapper, Pokey},
};
use top_host_api::{
    A7800_LINE_TICKS, A7800CpuWait, A7800DmaCapture, A7800DmaCutoff, A7800DmaEvent,
    A7800DmaEventKind as Kind, A7800RegisterDevice as Device,
};
use top_time::A7800Timebase as Clock;

use super::collect;

const LIMIT: usize = 256 * 1024;

#[derive(Clone, Copy, Default)]
struct Context {
    pc: Option<u16>,
    register: Option<(Device, u16)>,
    slot: Option<A7800DmaEvent>,
    zone: Option<u16>,
    pass_zone: Option<u16>,
}

#[derive(Default)]
pub(super) struct Collector {
    capture: Option<A7800DmaCapture>,
    context: Context,
    config: BoardConfig,
}

pub(super) struct Mark {
    len: usize,
    dropped: usize,
    context: Context,
}

impl Collector {
    pub(super) fn configure(
        &mut self,
        config: BoardConfig,
        field_ticks: u64,
        at: Time,
        slot: Option<BoardEvent>,
        zone: Option<u16>,
    ) {
        let Some(view) = &mut self.capture else {
            return;
        };
        self.config = config;
        self.context = Context {
            zone,
            ..Context::default()
        };
        view.events.clear();
        view.line_count = u16::try_from(field_ticks / A7800_LINE_TICKS).unwrap_or_default();
        view.frame_start = at.edge - at.edge % field_ticks;
        if let Some(slot) = slot {
            self.record_slot(slot);
        }
    }

    pub(super) fn finish(&mut self, cut: Time) {
        if let Some(view) = &mut self.capture {
            view.cut = cut.edge;
        }
    }

    fn record_slot(&mut self, event: BoardEvent) {
        let (end, effect, slow, wait) = match event {
            BoardEvent::CpuIssue {
                at,
                proposal,
                timing,
                target,
                device_address,
                cart_rom,
                ..
            } => {
                let Some(end) = timing.end else { return };
                if proposal.kind == SallyAccessKind::Opcode {
                    self.context.pc = Some(proposal.logical_address);
                } else if proposal.kind == SallyAccessKind::DiscardedOpcode {
                    self.context.pc = None;
                }
                self.context.register = decode_register(
                    self.config,
                    target,
                    device_address,
                    proposal.direction,
                    cart_rom,
                );
                (end, timing.effect, end - at == Clock::CPU_SLOW, None)
            }
            BoardEvent::CpuHold { at, end, wait, .. } => (
                end,
                None,
                end - at == Clock::CPU_SLOW,
                Some(match wait {
                    CpuWait::Halt => A7800CpuWait::Halt,
                    CpuWait::Rdy => A7800CpuWait::Wsync,
                }),
            ),
            _ => return,
        };
        let row = A7800DmaEvent {
            edge: event.edge(),
            kind: Kind::CpuSlot {
                end,
                effect,
                slow,
                wait,
            },
            pc: self.context.pc,
            zone: self.context.zone,
        };
        self.context.slot = Some(row);
        self.push(row);
    }

    fn push(&mut self, event: A7800DmaEvent) {
        if let Some(view) = &mut self.capture {
            if view.events.len() < LIMIT {
                view.events.push(event);
            } else {
                view.dropped = view.dropped.saturating_add(1);
            }
        }
    }
}

impl collect::Collector for Collector {
    type Mark = Mark;

    fn active(&self) -> bool {
        self.capture.is_some()
    }

    fn set_enabled(&mut self, enabled: bool, at: Time) {
        if !enabled {
            *self = Self::default();
        } else if self.capture.is_none() {
            self.capture = Some(A7800DmaCapture {
                frame_start: at.edge,
                line_count: 0,
                since: at.edge,
                cut: at.edge,
                dropped: 0,
                events: alloc::vec::Vec::new(),
            });
        }
    }

    fn page(&self) -> Option<&dyn Any> {
        self.capture.as_ref().map(|view| view as &dyn Any)
    }

    fn clear(&mut self, at: Time) {
        if let Some(view) = &mut self.capture {
            view.frame_start = at.edge;
            view.since = at.edge;
            view.cut = at.edge;
            view.events.clear();
            view.dropped = 0;
            if let Some(slot) = self.context.slot
                && matches!(slot.kind, Kind::CpuSlot { end, .. } if end > at.edge)
            {
                view.events.push(slot);
            }
        }
    }

    fn record(&mut self, event: BoardEvent) {
        if !self.active() {
            return;
        }
        let (kind, pc) = match event {
            BoardEvent::CpuIssue { .. } | BoardEvent::CpuHold { .. } => {
                self.record_slot(event);
                return;
            }
            BoardEvent::CpuStrobe { proposal, data, .. } => {
                let Some((device, register)) = self.context.register else {
                    return;
                };
                (
                    Kind::Register {
                        device,
                        address: proposal.logical_address,
                        register,
                        value: data,
                        write: matches!(proposal.direction, SallyDirection::Write(_)),
                    },
                    self.context.pc,
                )
            }
            BoardEvent::DmaRead {
                access,
                data,
                target,
                zone,
                ..
            } => {
                if access.ordinal == 0 {
                    self.context.pass_zone = self.context.zone;
                }
                if let Some(zone) = zone {
                    self.context.zone = Some(zone.dll);
                    // The initial entry precedes the object's first header.
                    if access.ordinal == 2 {
                        self.context.pass_zone = self.context.zone;
                    }
                }
                let register = target.and_then(|target| {
                    decode_register(
                        self.config,
                        target.device,
                        target.device_address,
                        SallyDirection::Read,
                        target.cart_rom,
                    )
                });
                (
                    Kind::DmaRead {
                        device: register.map(|(device, _)| device),
                        address: access.address,
                        register: register.map(|(_, address)| address),
                        value: data,
                        ordinal: access.ordinal,
                    },
                    None,
                )
            }
            BoardEvent::DmaComplete { pass, .. } => (
                Kind::Pass {
                    request: pass.request_dot * Clock::MARIA_DOT,
                    charged_dots: pass.charged_dots,
                    release_due: pass.release_dot.saturating_mul(Clock::MARIA_DOT),
                    cutoff: match pass.cutoff {
                        MariaCutoff::None => A7800DmaCutoff::None,
                        MariaCutoff::Header => A7800DmaCutoff::Header,
                        MariaCutoff::Graphics => A7800DmaCutoff::Graphics,
                    },
                },
                None,
            ),
            BoardEvent::DmaRelease { .. } => (Kind::Release, None),
            BoardEvent::Dli { .. } => (Kind::Dli, None),
            _ => return,
        };
        let zone = if matches!(kind, Kind::Pass { .. } | Kind::Release) {
            self.context.pass_zone
        } else {
            self.context.zone
        };
        self.push(A7800DmaEvent {
            edge: event.edge(),
            kind,
            pc,
            zone,
        });
    }

    fn mark(&self) -> Mark {
        Mark {
            len: self.capture.as_ref().map_or(0, |view| view.events.len()),
            dropped: self.capture.as_ref().map_or(0, |view| view.dropped),
            context: self.context,
        }
    }

    fn rewind(&mut self, mark: &Mark) {
        if let Some(view) = &mut self.capture {
            view.events.truncate(mark.len);
            view.dropped = mark.dropped;
            self.context = mark.context;
        }
    }
}

fn decode_register(
    config: BoardConfig,
    target: BoardTarget,
    address: u16,
    direction: SallyDirection,
    rom: Option<usize>,
) -> Option<(Device, u16)> {
    let device = match target {
        BoardTarget::Maria => Device::Maria,
        BoardTarget::Tia => Device::Tia,
        BoardTarget::Riot => Device::Riot,
        BoardTarget::Cart => {
            if rom.is_none() && pokey_selects(config.pokey, address) {
                return Some((Device::Pokey, address & 15));
            }
            if matches!(direction, SallyDirection::Write(_)) && bank_selects(config.mapper, address)
            {
                Device::Bank
            } else {
                return None;
            }
        }
        _ => return None,
    };
    Some((device, address))
}

fn pokey_selects(pokey: Pokey, address: u16) -> bool {
    matches!(
        (pokey, address),
        (Pokey::At0440 | Pokey::Dual0440And0450, 0x0440..=0x044f)
            | (Pokey::At0450 | Pokey::Dual0440And0450, 0x0450..=0x045f)
            | (Pokey::At0800, 0x0800..=0x0fff)
            | (Pokey::At4000, 0x4000..=0x7fff)
    )
}

fn bank_selects(mapper: Mapper, address: u16) -> bool {
    matches!(
        (mapper, address),
        (Mapper::SuperGame, 0x8000..=0xbfff)
            | (Mapper::Absolute, 0x8000)
            | (Mapper::Activision, 0xff80..=0xff8f)
            | (Mapper::Souper, 0x8000..=0x8005)
    )
}
