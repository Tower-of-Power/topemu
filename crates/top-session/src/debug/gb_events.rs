// SPDX-License-Identifier: MPL-2.0
//! Session-side Game Boy / Game Boy Color event viewer log (`#828`).
//!
//! Translates raw core observations ([`top_core::gb::GbDrainedFrameEvents`])
//! into bounded host snapshots ([`top_host_api::GbEventsView`]): up to two
//! finalized frames plus the currently open partial frame, with gap and
//! discontinuity tracking. Never serialized into savestates.

use alloc::{collections::VecDeque, vec::Vec};
use top_core::{
    Time,
    gb::{
        GbActiveOamDma, GbActiveVramDma, GbDrainedFrameEvents, GbRawBlockReason,
        GbRawBlockedTarget, GbRawEvent, GbRawEventKind, GbRawLine, GbRawMode3Penalties,
    },
};
use top_host_api::{
    GbBlockReason, GbBlockedTarget, GbEventFrame, GbEventKind, GbEventsView, GbFrameEvent,
    GbLineTimeline, GbMode3Penalties, MAX_GB_EVENT_FRAMES, MAX_GB_FRAME_EVENTS,
};

/// `DomainId::Gb` ticks per PPU dot (4.194304 MHz inside 2^24 Hz domain).
const GB_DOT_TICKS: u64 = 4;
/// Maximum scanline records retained per frame (154 nominal + room for forced/LCD-off cuts).
const MAX_FRAME_LINES: usize = 320;

struct StoredFrame {
    frame_index: Option<u64>,
    start: Time,
    end: Time,
    complete: bool,
    events: Vec<GbFrameEvent>,
    lines: Vec<GbLineTimeline>,
    lost: u64,
}

/// Bounded session-owned history for the Game Boy event viewer.
pub(crate) struct GbEventsLog {
    epoch: u64,
    next_seq: u64,
    frames: VecDeque<StoredFrame>,
    open: Option<StoredFrame>,
    open_started_at_boundary: bool,
    live_open_line: Option<GbLineTimeline>,
    live_oam_dma: Option<GbActiveOamDma>,
    live_vram_dma: Option<GbActiveVramDma>,
    last_observed_cut: Option<Time>,
    evicted_frames: u64,
    gaps: u64,
}

impl GbEventsLog {
    #[must_use]
    pub(crate) fn new(epoch: u64, at_cut: Time) -> Self {
        Self {
            epoch,
            next_seq: 0,
            frames: VecDeque::new(),
            open: None,
            open_started_at_boundary: at_cut.edge == 0,
            live_open_line: None,
            live_oam_dma: None,
            live_vram_dma: None,
            last_observed_cut: None,
            evicted_frames: 0,
            gaps: 0,
        }
    }

    /// Clear retained frames and counters under a new capture `epoch`.
    pub(crate) fn clear(&mut self, epoch: u64, at_cut: Time) {
        self.epoch = epoch;
        self.next_seq = 0;
        self.frames.clear();
        self.open = None;
        self.open_started_at_boundary = at_cut.edge == 0;
        self.live_open_line = None;
        self.live_oam_dma = None;
        self.live_vram_dma = None;
        self.last_observed_cut = None;
        self.evicted_frames = 0;
        self.gaps = 0;
    }

    /// Discard history after a savestate load or rewind without assuming a frame boundary.
    pub(crate) fn discontinuity(&mut self, epoch: u64) {
        self.clear(epoch, Time::gb(1));
    }

    /// Fold one retained pass `[from, end)` drained out of `GbSharedObserver`.
    pub(crate) fn retain_pass(&mut self, from: Time, end: Time, drained: GbDrainedFrameEvents) {
        if end.edge <= from.edge {
            self.live_open_line = drained.open_line.map(convert_line);
            self.live_oam_dma = drained.active_oam_dma;
            self.live_vram_dma = drained.active_vram_dma;
            return;
        }

        if let Some(last_cut) = self.last_observed_cut
            && last_cut != from
        {
            self.open = None;
            self.open_started_at_boundary = false;
            self.gaps = self.gaps.saturating_add(1);
        }
        self.last_observed_cut = Some(end);

        let started_clean = self.open_started_at_boundary;
        let frame = self.open.get_or_insert_with(|| StoredFrame {
            frame_index: None,
            start: from,
            end,
            complete: started_clean,
            events: Vec::new(),
            lines: Vec::new(),
            lost: 0,
        });
        frame.end = end;
        frame.lost = frame.lost.saturating_add(drained.dropped_events);

        for raw in drained.events {
            if raw.tick >= end.edge {
                continue;
            }
            if frame.events.len() < MAX_GB_FRAME_EVENTS {
                let seq = self.next_seq;
                self.next_seq = seq.wrapping_add(1);
                frame.events.push(convert_event(seq, raw));
            } else {
                frame.lost = frame.lost.saturating_add(1);
            }
        }

        for raw_line in drained.lines {
            if frame.lines.len() < MAX_FRAME_LINES {
                frame.lines.push(convert_line(raw_line));
            }
        }

        self.live_open_line = drained.open_line.map(convert_line);
        self.live_oam_dma = drained.active_oam_dma;
        self.live_vram_dma = drained.active_vram_dma;
    }

    /// Seal the open interval at logical frame boundary `sequence` and `end`.
    pub(crate) fn finish_frame(&mut self, sequence: u64, end: Time) {
        let Some(mut frame) = self.open.take() else {
            self.open_started_at_boundary = true;
            return;
        };
        if frame.end != end {
            self.open = Some(frame);
            return;
        }
        if let Some(mut open_line) = self.live_open_line.take()
            && frame.lines.len() < MAX_FRAME_LINES
        {
            open_line.complete = false;
            frame.lines.push(open_line);
        }
        if let Some(active) = self.live_oam_dma
            && frame.events.len() < MAX_GB_FRAME_EVENTS
        {
            let seq = self.next_seq;
            self.next_seq = seq.wrapping_add(1);
            frame.events.push(synthesize_oam_dma(seq, active, end.edge));
        }
        if let Some(active) = self.live_vram_dma
            && frame.events.len() < MAX_GB_FRAME_EVENTS
        {
            let seq = self.next_seq;
            self.next_seq = seq.wrapping_add(1);
            frame
                .events
                .push(synthesize_vram_dma(seq, active, end.edge));
        }
        frame.events.sort_by_key(|ev| (ev.tick, ev.seq));
        frame.frame_index = Some(sequence);
        if self.frames.len() >= MAX_GB_EVENT_FRAMES {
            self.frames.pop_front();
            self.evicted_frames = self.evicted_frames.saturating_add(1);
        }
        self.frames.push_back(frame);
        self.open_started_at_boundary = true;
    }

    /// Build an owned snapshot of finalized frames and any live open partial frame.
    #[must_use]
    pub(crate) fn view(&self, cut: Time) -> GbEventsView {
        let mut frames = Vec::with_capacity(self.frames.len() + usize::from(self.open.is_some()));
        for stored in &self.frames {
            frames.push(GbEventFrame {
                frame_index: stored.frame_index,
                start: stored.start,
                end: stored.end,
                complete: stored.complete,
                events: stored.events.clone(),
                lines: stored.lines.clone(),
                lost: stored.lost,
            });
        }
        if let Some(open) = &self.open {
            let mut events = open.events.clone();
            let mut synth_seq = self.next_seq;
            if let Some(active) = self.live_oam_dma {
                events.push(synthesize_oam_dma(synth_seq, active, cut.edge));
                synth_seq = synth_seq.wrapping_add(1);
            }
            if let Some(active) = self.live_vram_dma {
                events.push(synthesize_vram_dma(synth_seq, active, cut.edge));
            }
            events.sort_by_key(|ev| (ev.tick, ev.seq));

            let mut lines = open.lines.clone();
            if let Some(live_line) = self.live_open_line {
                lines.push(live_line);
            }
            frames.push(GbEventFrame {
                frame_index: None,
                start: open.start,
                end: open.end,
                complete: false,
                events,
                lines,
                lost: open.lost,
            });
        }
        GbEventsView {
            epoch: self.epoch,
            cut,
            frames,
            evicted_frames: self.evicted_frames,
            gaps: self.gaps,
        }
    }
}

const fn convert_event(seq: u64, raw: GbRawEvent) -> GbFrameEvent {
    GbFrameEvent {
        seq,
        tick: raw.tick,
        line: raw.line,
        dot: raw.dot,
        lcd_enabled: raw.lcd_enabled,
        pc: raw.pc,
        bank: raw.bank,
        kind: convert_kind(raw.kind),
    }
}

const fn convert_kind(kind: GbRawEventKind) -> GbEventKind {
    match kind {
        GbRawEventKind::IoWrite { address, value } => GbEventKind::IoWrite { address, value },
        GbRawEventKind::BlockedAccess {
            target,
            address,
            write,
            value,
            reason,
            ppu_mode,
        } => GbEventKind::BlockedAccess {
            target: match target {
                GbRawBlockedTarget::Vram => GbBlockedTarget::Vram,
                GbRawBlockedTarget::Oam => GbBlockedTarget::Oam,
            },
            address,
            write,
            value,
            reason: match reason {
                GbRawBlockReason::Ppu => GbBlockReason::Ppu,
                GbRawBlockReason::OamDma => GbBlockReason::OamDma,
                GbRawBlockReason::PpuAndOamDma => GbBlockReason::PpuAndOamDma,
            },
            ppu_mode,
        },
        GbRawEventKind::StatSource {
            sources,
            enabled_mask,
            irq_fired,
            blocked_by_wire,
            ly,
            lyc,
        } => GbEventKind::StatSource {
            sources,
            enabled_mask,
            irq_fired,
            blocked_by_wire,
            ly,
            lyc,
        },
        GbRawEventKind::OamDma {
            source_page,
            bytes,
            duration_dots,
            completed,
            restarted,
        } => GbEventKind::OamDma {
            source_page,
            bytes,
            duration_dots,
            completed,
            restarted,
        },
        GbRawEventKind::HdmaBlock {
            src,
            dst,
            vbk,
            bytes,
            duration_dots,
            completed,
        } => GbEventKind::HdmaBlock {
            src,
            dst,
            vbk,
            bytes,
            duration_dots,
            completed,
        },
        GbRawEventKind::Gdma {
            src,
            dst,
            vbk,
            blocks,
            bytes,
            duration_dots,
            completed,
        } => GbEventKind::Gdma {
            src,
            dst,
            vbk,
            blocks,
            bytes,
            duration_dots,
            completed,
        },
    }
}

const fn convert_line(raw: GbRawLine) -> GbLineTimeline {
    GbLineTimeline {
        line: raw.line,
        total_dots: raw.total_dots,
        mode2_start: raw.mode2_start,
        mode2_dots: raw.mode2_dots,
        mode3_start: raw.mode3_start,
        mode3_dots: raw.mode3_dots,
        mode0_dots: raw.mode0_dots,
        mode1_dots: raw.mode1_dots,
        lcd_enabled: raw.lcd_enabled,
        complete: raw.complete,
        first_line_after_lcd_on: raw.first_line_after_lcd_on,
        penalties: convert_penalties(raw.penalties),
    }
}

const fn convert_penalties(raw: GbRawMode3Penalties) -> GbMode3Penalties {
    GbMode3Penalties {
        scx_dots: raw.scx_dots,
        window_dots: raw.window_dots,
        sprite_dots: raw.sprite_dots,
        other_dots: raw.other_dots,
        window_triggers: raw.window_triggers,
        sprites_selected: raw.sprites_selected,
        sprites_fetched: raw.sprites_fetched,
        scx_at_start: raw.scx_at_start,
    }
}

fn synthesize_oam_dma(seq: u64, active: GbActiveOamDma, cut_edge: u64) -> GbFrameEvent {
    let dots = cut_edge.saturating_sub(active.start_tick) / GB_DOT_TICKS;
    GbFrameEvent {
        seq,
        tick: active.start_tick,
        line: active.start_line,
        dot: active.start_dot,
        lcd_enabled: active.lcd_enabled,
        pc: active.pc,
        bank: active.bank,
        kind: GbEventKind::OamDma {
            source_page: active.source_page,
            bytes: active.bytes,
            duration_dots: u16::try_from(dots.max(1)).unwrap_or(u16::MAX),
            completed: false,
            restarted: active.restarted,
        },
    }
}

fn synthesize_vram_dma(seq: u64, active: GbActiveVramDma, cut_edge: u64) -> GbFrameEvent {
    let dots = cut_edge.saturating_sub(active.start_tick) / GB_DOT_TICKS;
    let duration_dots = u16::try_from(dots.max(1)).unwrap_or(u16::MAX);
    let kind = if active.is_hdma {
        GbEventKind::HdmaBlock {
            src: active.src,
            dst: active.dst,
            vbk: active.vbk,
            bytes: active.bytes,
            duration_dots,
            completed: false,
        }
    } else {
        GbEventKind::Gdma {
            src: active.src,
            dst: active.dst,
            vbk: active.vbk,
            blocks: active.blocks,
            bytes: active.bytes,
            duration_dots,
            completed: false,
        }
    };
    GbFrameEvent {
        seq,
        tick: active.start_tick,
        line: active.start_line,
        dot: active.start_dot,
        lcd_enabled: active.lcd_enabled,
        pc: active.pc,
        bank: active.bank,
        kind,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn retains_two_finalized_frames_and_counts_evictions_and_gaps() {
        let mut log = GbEventsLog::new(1, Time::gb(0));
        for idx in 0..3u64 {
            let from = Time::gb(idx * 280_896);
            let end = Time::gb((idx + 1) * 280_896);
            log.retain_pass(
                from,
                end,
                GbDrainedFrameEvents {
                    events: vec![GbRawEvent {
                        tick: from.edge + 16,
                        line: 0,
                        dot: 4,
                        lcd_enabled: true,
                        pc: 0x0150,
                        bank: 0,
                        kind: GbRawEventKind::IoWrite {
                            address: 0xff43,
                            value: u8::try_from(idx).unwrap_or(0),
                        },
                    }],
                    ..GbDrainedFrameEvents::default()
                },
            );
            log.finish_frame(idx + 1, end);
        }
        let view = log.view(Time::gb(3 * 280_896));
        assert_eq!(view.frames.len(), MAX_GB_EVENT_FRAMES);
        assert_eq!(view.evicted_frames, 1);
        assert_eq!(view.frames[0].frame_index, Some(2));
        assert_eq!(view.frames[1].frame_index, Some(3));
        assert!(view.frames[0].complete);

        // Jumping past an unobserved interval records a gap.
        log.retain_pass(
            Time::gb(4 * 280_896),
            Time::gb(4 * 280_896 + 100),
            GbDrainedFrameEvents::default(),
        );
        let after_gap = log.view(Time::gb(4 * 280_896 + 100));
        assert_eq!(after_gap.gaps, 1);
        assert_eq!(after_gap.frames.len(), 3);
        assert_eq!(after_gap.frames[2].frame_index, None);
    }
}
