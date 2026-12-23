// SPDX-License-Identifier: MPL-2.0
//! Passive 3DO system snapshots and opt-in event capture.
//!
//! Use `Inspect::trace` to install the collector while a viewer is recording.
//! The default Play policy never requests these observations. Rewind restores
//! both bounded histories, including drop counts and clipped CEL intervals.

mod nvram;
mod opera;

use alloc::{collections::VecDeque, string::String, vec::Vec};
use core::{convert::Infallible, fmt::Write as _};

use top_core::{
    Apply, Event, Flow, Observer, ProbeEvent, Rewind, System,
    tdo::{PREGAP_FRAMES, Tdo, frame_to_msf, prelude::*},
};
use top_host_api::{
    TdoCdEntry, TdoCdRecord, TdoCdView, TdoCelBusySpan, TdoPbusDevice, TdoPbusPacket, TdoPbusSlot,
    TdoPbusView, TdoRasterStamp, TdoSystemEvent, TdoTimelineEvent, TdoTimelineView,
};

pub use nvram::{parse_tdo_nvram, tdo_nvram_view};
pub use opera::TdoOperaIndex;

const MAX_EVENTS: usize = 8192;
const MAX_CD_EVENTS: usize = 256;

/// Rewind checkpoint for a 3DO system capture.
#[derive(Clone)]
pub struct TdoSystemCaptureMark {
    events: VecDeque<TdoTimelineEvent>,
    cd: VecDeque<TdoTimelineEvent>,
    cel_busy_at_front: bool,
    events_dropped: u64,
    cd_dropped: u64,
}

struct DiscIndex {
    media: [u8; 32],
    volume: Option<(u32, TdoOperaIndex)>,
}

/// Opt-in recorder for a single forward history of a 3DO system.
/// Start a fresh capture after replacing or loading the system.
pub struct TdoSystemCapture {
    history: TdoSystemCaptureMark,
    disc: Option<DiscIndex>,
    first_field: u64,
}

impl TdoSystemCapture {
    /// Start a capture at the current cut, including an already busy CEL engine.
    #[must_use]
    pub fn new(system: &System<Tdo>) -> Self {
        Self {
            history: TdoSystemCaptureMark {
                events: VecDeque::new(),
                cd: VecDeque::new(),
                cel_busy_at_front: system.tdo_cel_busy(),
                events_dropped: 0,
                cd_dropped: 0,
            },
            disc: None,
            first_field: system.tdo_clio().field_index(),
        }
    }

    /// Events for the selected retained field, or for the current field.
    #[must_use]
    pub fn timeline(&self, system: &System<Tdo>, field: Option<u64>) -> TdoTimelineView {
        let latest_field = system.tdo_clio().field_index();
        let oldest_field = self
            .history
            .events
            .front()
            .map_or(self.first_field, |event| {
                if self.history.events_dropped == 0 {
                    self.first_field
                } else {
                    event.stamp.field
                }
            })
            .min(latest_field);
        let field = field
            .unwrap_or(latest_field)
            .clamp(oldest_field, latest_field);
        let mut busy = self.history.cel_busy_at_front;
        let mut events = Vec::new();
        for &row in &self.history.events {
            match (row.stamp.field.cmp(&field), row.event) {
                (core::cmp::Ordering::Equal, _) => events.push(row),
                (core::cmp::Ordering::Less, TdoSystemEvent::CelBusy(level)) => busy = level,
                _ => {}
            }
        }
        let cel_busy = cel_spans(busy, &events);
        TdoTimelineView {
            cut: system.cut(),
            field,
            oldest_field,
            latest_field,
            events,
            cel_busy,
            dropped: self.history.events_dropped,
        }
    }

    /// Recent MEI activity with read-only path lookup for the mounted disc.
    /// Volume indexing is cached by immutable disc identity.
    #[must_use]
    pub fn cd(&mut self, system: &System<Tdo>) -> TdoCdView {
        if let Some(disc) = system.tdo_drive().disc() {
            let media = disc.manifest_digest();
            if self.disc.as_ref().is_none_or(|index| index.media != media)
                && self.history.cd.iter().any(|row| {
                    matches!(row.event,
                    TdoSystemEvent::MeiSector { media: source, .. } if source == media)
                })
            {
                self.disc = Some(DiscIndex {
                    media,
                    volume: opera::disc_index(disc),
                });
            }
        }

        let mut opera_truncated = false;
        let entries = self
            .history
            .cd
            .iter()
            .filter_map(|row| {
                let record = match row.event {
                    TdoSystemEvent::MeiCommand(packet) => TdoCdRecord::Command(packet),
                    TdoSystemEvent::MeiResponse(packet) => TdoCdRecord::Response(packet),
                    TdoSystemEvent::MeiSector {
                        frame,
                        double_speed,
                        media,
                    } => {
                        let volume = self
                            .disc
                            .as_ref()
                            .filter(|index| index.media == media)
                            .and_then(|index| index.volume.as_ref());
                        let paths = volume.map_or_else(Vec::new, |(start, index)| {
                            opera_truncated |= index.is_truncated();
                            frame.checked_sub(*start).map_or_else(Vec::new, |sector| {
                                let (matches, truncated) = index.query(sector);
                                opera_truncated |= truncated;
                                matches
                            })
                        });
                        TdoCdRecord::Sector {
                            lba: frame.checked_sub(PREGAP_FRAMES),
                            msf: frame_to_msf(frame),
                            speed: 1 + u8::from(double_speed),
                            paths,
                        }
                    }
                    _ => return None,
                };
                Some(TdoCdEntry {
                    stamp: row.stamp,
                    record,
                })
            })
            .collect();

        TdoCdView {
            cut: system.cut(),
            entries,
            dropped: self.history.cd_dropped,
            opera_truncated,
        }
    }
}

fn cel_spans(mut busy: bool, rows: &[TdoTimelineEvent]) -> Vec<TdoCelBusySpan> {
    let mut start = None;
    let mut spans = Vec::new();
    for row in rows {
        if let TdoSystemEvent::CelBusy(next) = row.event {
            if next && !busy {
                start = Some(row.stamp);
            }
            if !next && busy {
                spans.push(TdoCelBusySpan {
                    start: start.take(),
                    end: Some(row.stamp),
                });
            }
            busy = next;
        }
    }
    if busy {
        spans.push(TdoCelBusySpan { start, end: None });
    }
    spans
}

impl Rewind for TdoSystemCapture {
    type Mark = TdoSystemCaptureMark;

    fn mark(&mut self) -> Self::Mark {
        self.history.clone()
    }

    fn rewind(&mut self, to: &Self::Mark) {
        self.history.clone_from(to);
    }
}

impl Observer for TdoSystemCapture {
    type Reason = Infallible;
    const ENABLED: bool = true;
    const TDO_SYSTEM: bool = true;

    fn event(&mut self, _: u8, _: &Event) {}

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        Flow::Continue
    }

    fn tdo_system(&mut self, stamp: TdoRasterStamp, event: TdoSystemEvent) {
        let row = TdoTimelineEvent { stamp, event };
        if self.history.events.len() == MAX_EVENTS {
            if let Some(TdoTimelineEvent {
                event: TdoSystemEvent::CelBusy(busy),
                ..
            }) = self.history.events.pop_front()
            {
                self.history.cel_busy_at_front = busy;
            }
            self.history.events_dropped = self.history.events_dropped.saturating_add(1);
        }
        self.history.events.push_back(row);

        if matches!(
            event,
            TdoSystemEvent::MeiCommand(_)
                | TdoSystemEvent::MeiResponse(_)
                | TdoSystemEvent::MeiSector { .. }
        ) {
            if self.history.cd.len() == MAX_CD_EVENTS {
                self.history.cd.pop_front();
                self.history.cd_dropped = self.history.cd_dropped.saturating_add(1);
            }
            self.history.cd.push_back(row);
        }
    }
}

/// Read the eight host and latched Control Port slots and current wire state.
#[must_use]
pub fn tdo_pbus_view(system: &System<Tdo>) -> TdoPbusView {
    let pbus = system.tdo_pbus();
    let (shift_word, outgoing) = pbus.peek_wire();
    let slots = core::array::from_fn(|slot| {
        let [gun_target, gun_armed, gun_hit] = pbus.peek_gun_counters(slot).unwrap_or_default();
        TdoPbusSlot {
            live: pbus
                .peek_live_packet(slot)
                .map_or_else(TdoPbusPacket::default, packet),
            latched: pbus
                .peek_latched_packet(slot)
                .map_or_else(TdoPbusPacket::default, packet),
            command: u8::try_from(slot)
                .ok()
                .and_then(|slot| pbus.output_command(slot)),
            gun_target,
            gun_armed,
            gun_hit,
        }
    });
    TdoPbusView {
        cut: system.cut(),
        slots,
        next_edge: pbus.next_edge(),
        load_pending: pbus.load_pending(),
        bits_shifted: pbus.bits_shifted(),
        incoming_bit: pbus.incoming_bit_index(),
        shift_word,
        outgoing: *outgoing,
    }
}

fn packet((device, len, bytes): (u8, usize, [u8; 9])) -> TdoPbusPacket {
    let device = match device {
        1 => TdoPbusDevice::Pad,
        2 => TdoPbusDevice::Mouse,
        3 => TdoPbusDevice::LightGun,
        4 => TdoPbusDevice::Flightstick,
        5 => TdoPbusDevice::ArcadeStick,
        6 => TdoPbusDevice::ArcadePod,
        _ => TdoPbusDevice::Empty,
    };
    TdoPbusPacket { device, len, bytes }
}

fn be32(bytes: &[u8], offset: usize) -> Option<u32> {
    let raw = bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_be_bytes(raw))
}

fn name(bytes: &[u8]) -> String {
    let mut text = String::new();
    for &byte in bytes.iter().take_while(|&&byte| byte != 0) {
        match byte {
            b' '..=b'~' if !matches!(byte, b'/' | b'\\') => text.push(char::from(byte)),
            _ => {
                let _ = write!(text, "\\x{byte:02x}");
            }
        }
    }
    text
}

#[cfg(test)]
mod tests;
