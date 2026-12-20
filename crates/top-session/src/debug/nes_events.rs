// SPDX-License-Identifier: MPL-2.0
//! Opt-in per-field NES event viewer on the profile-sized dot grid
//! (`341×262` for NTSC, `341×312` for PAL and Dendy; `ADR-0029` §§8–9).
//!
//! # Overview
//!
//! When enabled through `NesSession::nes_events_enabled(true)`, the shared
//! non-generic `NesSharedObserver` records:
//!
//! - CPU writes to PPU ports (`$2000–$2007`, mirrored across `$2000–$3FFF`).
//! - CPU writes to APU, DMA, and controller ports (`$4000–$4017`).
//! - CPU writes to cartridge / mapper register space (`$4020–$FFFF`).
//! - OAM DMA byte transfers (`$2004` PUT writes with resolved source address).
//! - DMC DMA sample fetches (`$8000–$FFFF`).
//! - Rising-edge `/NMI`, `/IRQ`, and `PPUSTATUS.6` sprite-zero hit marks.
//!
//! Each mark carries its exact `(line, dot)` coordinate on the active timing
//! profile's dot grid (`341×262` NTSC, `341×312` PAL/Dendy), its `Time` edge,
//! and the active CPU `pc`. Retained frames hold up to [`MAX_NES_EVENT_FRAMES`]
//! finalized fields plus the currently open partial field. Speculative passes
//! and tie probes rewind atomically via `Rewind`, and `Play` executes with
//! zero overhead when disabled. Under `ADR-0005` integrity claims, collection
//! and inspection are refused.
//!
//! # References
//!
//! 1. `docs/adr/0029-nes-family.md:346-375` (ADR-0029 §§8–9).
//! 2. `crates/top-core/src/nes/machine.rs:777-862,1190-1215`.
//! 3. `crates/top-session/src/debug/gb_events.rs:1-225` (sibling pattern).

use alloc::{collections::VecDeque, vec::Vec};
use top_core::{
    Time,
    nes::{NesDebugEvent, NesDebugView, NesTimingProfile, PpuRevision},
};

/// Maximum number of finalized fields retained by the NES event viewer.
pub const MAX_NES_EVENT_FRAMES: usize = 2;
/// Maximum number of events retained per field before incrementing `dropped`.
pub const MAX_NES_FRAME_EVENTS: usize = 16_384;

/// Raster dot-grid geometry for the active regional NES timing profile.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesEventGrid {
    /// Regional timing profile (`Ntsc`, `Pal`, or `Dendy`).
    pub timing: NesTimingProfile,
    /// Dots per scanline (`341`).
    pub dots_per_line: u16,
    /// Total scanlines per frame (`262` NTSC, `312` PAL / Dendy).
    pub lines_per_frame: u16,
    /// Visible picture width in dots (`256`).
    pub visible_width: u16,
    /// Visible picture height in scanlines (`240`).
    pub visible_height: u16,
    /// Scanline on which `VBlank` begins at dot 1 (`241` NTSC/PAL, `291` Dendy).
    pub vblank_start_line: u16,
    /// Pre-render scanline index (`261` NTSC, `311` PAL / Dendy).
    pub pre_render_line: u16,
}

impl NesEventGrid {
    /// Construct the dot-grid geometry for `timing`.
    #[must_use]
    pub const fn from_timing(timing: NesTimingProfile) -> Self {
        let revision = PpuRevision::from_timing(timing);
        Self {
            timing,
            dots_per_line: revision.dots_per_line(),
            lines_per_frame: revision.lines_per_frame(),
            visible_width: 256,
            visible_height: 240,
            vblank_start_line: revision.vblank_start_line(),
            pre_render_line: revision.pre_render_line(),
        }
    }

    /// `true` when `(line, dot)` lies strictly inside this profile's dot grid.
    #[must_use]
    pub const fn contains(self, line: u16, dot: u16) -> bool {
        line < self.lines_per_frame && dot < self.dots_per_line
    }
}

/// Classification of one recorded NES event-viewer mark.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NesEventKind {
    /// CPU write to a PPU register (`$2000–$2007`, mirrored across `$2000–$3FFF`).
    PpuWrite {
        /// Canonical PPU register address (`$2000..=$2007`).
        register: u16,
        /// Raw 16-bit CPU address written (`$2000..=$3FFF`).
        address: u16,
        /// Byte written.
        value: u8,
    },
    /// CPU write to APU, DMA, or controller register space (`$4000–$4017`).
    ApuWrite {
        /// CPU register address (`$4000..=$4017`).
        address: u16,
        /// Byte written.
        value: u8,
    },
    /// CPU write to cartridge / mapper register space (`$4020–$FFFF`).
    MapperWrite {
        /// CPU address written (`$4020..=$FFFF`).
        address: u16,
        /// Byte written.
        value: u8,
    },
    /// OAM DMA PUT transfer byte written to `$2004`.
    OamDma {
        /// Source address `$XX00..=$XXFF` copied to OAM.
        source_addr: u16,
        /// OAM byte index (`0..=255`).
        oam_index: u8,
        /// Byte transferred.
        value: u8,
    },
    /// DMC DMA sample byte fetched from `$8000–$FFFF`.
    DmcDma {
        /// Sample address fetched by the DMC reader.
        address: u16,
        /// Sample byte delivered to the DMC buffer.
        value: u8,
    },
    /// PPU `/NMI` line asserted (rising edge).
    Nmi,
    /// CPU `/IRQ` wire-OR asserted (APU Frame/DMC or mapper IRQ rising edge).
    Irq,
    /// PPU `PPUSTATUS.6` sprite-zero hit latch set (rising edge).
    SpriteZeroHit,
}

/// One retained event mark anchored on the profile-sized PPU dot grid.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesFrameEvent {
    /// Monotonic sequence number within the current event-viewer epoch.
    pub seq: u64,
    /// Half-master NES timestamp at which the event occurred.
    pub at: Time,
    /// Scanline on the profile-sized dot grid (`0..262` NTSC, `0..312` PAL/Dendy).
    pub line: u16,
    /// Dot within the scanline (`0..341`).
    pub dot: u16,
    /// CPU program counter when the event occurred.
    pub pc: u16,
    /// Event category and payload.
    pub kind: NesEventKind,
}

/// Events collected across one completed or currently open NES field.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NesEventFrame {
    /// Monotonic PPU frame index when finalized, or `None` for the live open partial field.
    pub frame_index: Option<u64>,
    /// Inclusive start cut of the recorded interval.
    pub start: Time,
    /// Exclusive end cut of the recorded interval.
    pub end: Time,
    /// `true` when the field opened cleanly at a frame boundary and reached `frame_cut`.
    pub complete: bool,
    /// Ordered event marks captured during `[start, end)`.
    pub events: Vec<NesFrameEvent>,
    /// Number of events discarded because [`MAX_NES_FRAME_EVENTS`] was reached.
    pub dropped: u64,
}

impl NesEventFrame {
    /// Iterate over all marks recorded at dot coordinates `(line, dot)`.
    pub fn events_at(&self, line: u16, dot: u16) -> impl Iterator<Item = &NesFrameEvent> {
        self.events
            .iter()
            .filter(move |ev| ev.line == line && ev.dot == dot)
    }
}

/// Owned snapshot of the NES event viewer's finalized fields and live open field.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NesEventsView {
    /// Capture epoch incremented on enable, clear, disable, or timeline discontinuity.
    pub epoch: u64,
    /// Current machine cut at the moment the view was captured.
    pub cut: Time,
    /// Active profile-sized raster dot grid (`341×262` NTSC, `341×312` PAL/Dendy).
    pub grid: NesEventGrid,
    /// Finalized fields (oldest first), followed by the open partial field if present.
    pub frames: Vec<NesEventFrame>,
    /// Number of older finalized fields evicted past [`MAX_NES_EVENT_FRAMES`].
    pub evicted_frames: u64,
}

impl NesEventsView {
    /// Most recently finalized field, if any.
    #[must_use]
    pub fn latest_completed(&self) -> Option<&NesEventFrame> {
        self.frames
            .iter()
            .rev()
            .find(|frame| frame.frame_index.is_some())
    }

    /// Currently open partial field in progress, if any.
    #[must_use]
    pub fn open_frame(&self) -> Option<&NesEventFrame> {
        self.frames
            .iter()
            .rev()
            .find(|frame| frame.frame_index.is_none())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct PendingNesEvent {
    pub(crate) line: u16,
    pub(crate) dot: u16,
    pub(crate) pc: u16,
    pub(crate) kind: NesEventKind,
}

struct StoredFrame {
    frame_index: Option<u64>,
    start: Time,
    end: Time,
    complete: bool,
    events: Vec<NesFrameEvent>,
    dropped: u64,
}

/// Bounded session-owned per-field event collector. Never serialized into savestates.
pub(crate) struct NesEventsLog {
    epoch: u64,
    grid: NesEventGrid,
    next_seq: u64,
    frames: VecDeque<StoredFrame>,
    open: Option<StoredFrame>,
    open_started_at_boundary: bool,
    last_observed_cut: Option<Time>,
    evicted_frames: u64,
}

impl NesEventsLog {
    #[must_use]
    pub(crate) fn new(epoch: u64, timing: NesTimingProfile, at_cut: Time) -> Self {
        Self {
            epoch,
            grid: NesEventGrid::from_timing(timing),
            next_seq: 0,
            frames: VecDeque::new(),
            open: None,
            open_started_at_boundary: at_cut.edge == 0,
            last_observed_cut: None,
            evicted_frames: 0,
        }
    }

    pub(crate) fn clear(&mut self, epoch: u64, at_cut: Time) {
        self.epoch = epoch;
        self.next_seq = 0;
        self.frames.clear();
        self.open = None;
        self.open_started_at_boundary = at_cut.edge == 0;
        self.last_observed_cut = None;
        self.evicted_frames = 0;
    }

    pub(crate) fn discontinuity(&mut self, epoch: u64) {
        self.clear(epoch, Time::nes(1));
    }

    pub(crate) fn truncate_from(&mut self, target: Time) {
        if let Some(open) = self.open.as_mut() {
            open.events.retain(|ev| ev.at.edge < target.edge);
            if target.edge <= open.start.edge {
                self.open = None;
            } else {
                open.end = target;
            }
        }
        self.last_observed_cut = Some(target);
    }

    pub(crate) fn retain_pass(
        &mut self,
        from: Time,
        end: Time,
        pending: &[(u64, PendingNesEvent)],
    ) {
        if end.edge <= from.edge {
            return;
        }
        if let Some(last_cut) = self.last_observed_cut
            && last_cut != from
        {
            self.open = None;
            self.open_started_at_boundary = false;
        }
        self.last_observed_cut = Some(end);

        let started_clean = self.open_started_at_boundary;
        let frame = self.open.get_or_insert_with(|| StoredFrame {
            frame_index: None,
            start: from,
            end,
            complete: started_clean,
            events: Vec::new(),
            dropped: 0,
        });
        frame.end = end;

        for &(edge, raw) in pending {
            if edge < from.edge || edge >= end.edge {
                continue;
            }
            if frame.events.len() < MAX_NES_FRAME_EVENTS {
                let seq = self.next_seq;
                self.next_seq = seq.wrapping_add(1);
                frame.events.push(NesFrameEvent {
                    seq,
                    at: Time::nes(edge),
                    line: raw.line,
                    dot: raw.dot,
                    pc: raw.pc,
                    kind: raw.kind,
                });
            } else {
                frame.dropped = frame.dropped.saturating_add(1);
            }
        }
    }

    pub(crate) fn finish_frame(&mut self, sequence: u64, end: Time) {
        let Some(mut frame) = self.open.take() else {
            self.open_started_at_boundary = true;
            return;
        };
        if frame.end != end {
            self.open = Some(frame);
            return;
        }
        frame.frame_index = Some(sequence);
        if self.frames.len() >= MAX_NES_EVENT_FRAMES {
            self.frames.pop_front();
            self.evicted_frames = self.evicted_frames.saturating_add(1);
        }
        self.frames.push_back(frame);
        self.open_started_at_boundary = true;
    }

    #[must_use]
    pub(crate) fn view(&self, cut: Time) -> NesEventsView {
        let mut frames = Vec::with_capacity(self.frames.len() + usize::from(self.open.is_some()));
        for stored in &self.frames {
            frames.push(NesEventFrame {
                frame_index: stored.frame_index,
                start: stored.start,
                end: stored.end,
                complete: stored.complete,
                events: stored.events.clone(),
                dropped: stored.dropped,
            });
        }
        if let Some(open) = &self.open {
            frames.push(NesEventFrame {
                frame_index: None,
                start: open.start,
                end: open.end,
                complete: false,
                events: open.events.clone(),
                dropped: open.dropped,
            });
        }
        NesEventsView {
            epoch: self.epoch,
            cut,
            grid: self.grid,
            frames,
            evicted_frames: self.evicted_frames,
        }
    }
}

/// Classify a core `NesDebugEvent` into zero or more profile-grid event marks.
pub(crate) fn classify_event(
    view: NesDebugView<'_>,
    event: NesDebugEvent,
    out: &mut Vec<(u64, PendingNesEvent)>,
    at: u64,
) {
    let (line, dot) = view.current_dot_position();
    let pc = view.registers().pc;
    let push = |out: &mut Vec<(u64, PendingNesEvent)>, kind| {
        out.push((
            at,
            PendingNesEvent {
                line,
                dot,
                pc,
                kind,
            },
        ));
    };

    match event {
        NesDebugEvent::Cpu {
            address,
            value,
            write: true,
            access: Some(_),
        } => {
            let kind = match address {
                0x2000..=0x3fff => Some(NesEventKind::PpuWrite {
                    register: 0x2000 | (address & 7),
                    address,
                    value,
                }),
                0x4000..=0x4017 => Some(NesEventKind::ApuWrite { address, value }),
                0x4020..=0xffff => Some(NesEventKind::MapperWrite { address, value }),
                _ => None,
            };
            if let Some(kind) = kind {
                push(out, kind);
            }
        }
        NesDebugEvent::Cpu {
            address: 0x2004,
            value,
            write: true,
            access: None,
        } => {
            let dma = view.dma_state();
            let oam_index = if dma.oam_active() {
                dma.oam_index.wrapping_sub(1)
            } else {
                dma.oam_index
            };
            let source_addr = (u16::from(dma.oam_page) << 8) | u16::from(oam_index);
            push(
                out,
                NesEventKind::OamDma {
                    source_addr,
                    oam_index,
                    value,
                },
            );
        }
        NesDebugEvent::Dmc { address, value } => {
            push(out, NesEventKind::DmcDma { address, value });
        }
        NesDebugEvent::Signals(bits) => {
            if (bits & 1) != 0 {
                push(out, NesEventKind::Irq);
            }
            if (bits & 2) != 0 {
                push(out, NesEventKind::Nmi);
            }
            if (bits & 4) != 0 {
                push(out, NesEventKind::SpriteZeroHit);
            }
        }
        _ => {}
    }
}
