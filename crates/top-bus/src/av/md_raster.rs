// SPDX-License-Identifier: MPL-2.0
//! Stand-alone MD raster observations from the live Mode 5 pipeline.

use crate::observe::RasterPosition;

/// The counters at the observation and the line currently owned by the
/// renderer. The V counter advances before the renderer changes lines.
/// A port write between dots reports the last sampled counters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdRasterBeam {
    pub counters: RasterPosition,
    pub line: u16,
    pub h40: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdRasterEvent {
    /// Absolute MD reference ticks. Register effects can be between dots.
    pub tick: u64,
    pub beam: MdRasterBeam,
    pub kind: MdRasterEventKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpriteScanDecision {
    OutsideLine,
    Selected {
        order: u8,
    },
    /// A matching cached entry encountered after the selection limit.
    LineLimit,
    /// The selection latch held more entries than the current width allows
    /// after a timing change. This path does not set the overflow flag.
    SelectionFull,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpriteScanEnd {
    EndOfList,
    WalkLimit,
    SlotsEnded,
    Frozen,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpriteTileResult {
    Masked,
    DebugInhibited,
    /// Counts from the sprite buffer write. Opaque pixels outside that buffer
    /// account for the remainder. The active display can be narrower.
    Composited {
        opaque: u8,
        written: u8,
        collisions: u8,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MdRasterEventKind {
    /// Slot zero, after the renderer's line latch. Carries the existing scroll
    /// and window latches even on lines that will skip the horizontal scroll fetch.
    LineStart {
        scroll: [u16; 2],
        window: [u8; 2],
        display_active: bool,
        sprite_debug: u16,
    },
    /// Legacy boot or native Mode 4 is outside this pipeline's coverage.
    UnsupportedMode {
        native_mode4: bool,
    },
    HScrollLatch {
        address: u32,
        mode: u8,
        scroll: [u16; 2],
    },
    /// The registers sampled by the window latch, before the next line.
    WindowLatch {
        window: [u8; 2],
    },
    /// Inputs consumed by the two-cell nametable fetch. A missing VSRAM
    /// index means the fetch used zero, as for the window or H32's partial
    /// group in column-scroll mode.
    PlaneScroll {
        plane: u8,
        group: u16,
        hscroll: u16,
        vscroll: u16,
        vsram_word: Option<u8>,
        window: bool,
    },
    SpriteScanStart {
        target: u16,
        limit: u8,
    },
    /// One actual linked-list visit. The same SAT index can occur more than
    /// once. The cached Y/size can differ from the subsequent attribute read.
    SpriteScan {
        target: u16,
        index: u8,
        link: u8,
        y: u16,
        size: u8,
        row: u16,
        decision: SpriteScanDecision,
    },
    /// A skipped scan opportunity. A skipped reset
    /// opens a frozen window without reusing the previous selection.
    SpriteScanFrozen {
        reset_target: Option<u16>,
    },
    /// Attribute-phase boundary. Retained as-is only when capture missed
    /// the scan opening. Otherwise the session substitutes `SpriteScanEnd`.
    SpriteScanCheckpoint,
    /// Visits and selections in this window only. Omitted if capture missed
    /// the opening reset. Frozen means at least one opportunity was skipped.
    SpriteScanEnd {
        target: u16,
        scanned: u8,
        selected: u8,
        reason: SpriteScanEnd,
    },
    SpriteAttribute {
        target: u16,
        order: u8,
        index: u8,
        /// Logical address of the attribute word. X is read at address + 2.
        address: u32,
        y: u16,
        x: u16,
        row: u8,
        width: u8,
        height: u8,
        attribute: u16,
    },
    /// Phase 3 uses the attributes that made it through phase 2. A shortfall
    /// from selection is visible here, including when attribute fetches were
    /// inhibited. Debug freezes and display/width transitions can leave old
    /// latch contents in place.
    SpriteFetchStart {
        target: u16,
        selected: u8,
        attributes: u8,
    },
    SpriteTile {
        target: u16,
        order: u8,
        index: u8,
        column: u8,
        x: i16,
        tile: u16,
        row: u8,
        result: SpriteTileResult,
    },
    /// The pattern budget ended with these counters. The unserviced tile
    /// columns in the next sprite and later attributes missed the budget.
    /// On inactive lines these latches may still describe a previous line.
    SpriteFetchEnd {
        target: u16,
        attributes: u8,
        completed: u8,
        partial_tiles: u8,
    },
    /// An accepted register write that changed a value. The beam reports
    /// the position just before the write. Latch events report when their
    /// inputs are actually sampled.
    RegisterChange {
        /// MD master slot (0 for 68000, 1 for Z80).
        master: u8,
        register: u8,
        before: u8,
        after: u8,
    },
}

/// Debugger-only scan history. Fold retained observations in service order
/// across pass and field boundaries, discarding the window on any gap.
#[derive(Default)]
pub struct SpriteScanWindow(Option<Scan>);

#[derive(Default)]
struct Scan {
    target: u16,
    limit: u8,
    scanned: u8,
    selected: u8,
    terminated: bool,
    frozen: bool,
    skipped_reset: bool,
}

impl SpriteScanWindow {
    /// Replace a checkpoint with its summary if the opening edge is known.
    pub fn observe(&mut self, kind: &mut MdRasterEventKind) {
        use MdRasterEventKind as Event;
        match *kind {
            Event::SpriteScanStart { target, limit } => {
                self.0 = Some(Scan {
                    target,
                    limit,
                    ..Scan::default()
                });
            }
            Event::SpriteScanFrozen { reset_target } => {
                if let Some(target) = reset_target {
                    self.0 = Some(Scan {
                        target,
                        frozen: true,
                        skipped_reset: true,
                        ..Scan::default()
                    });
                } else if let Some(scan) = &mut self.0 {
                    scan.frozen = true;
                }
            }
            Event::SpriteScan { link, decision, .. } => {
                if let Some(scan) = &mut self.0
                    && !scan.skipped_reset
                {
                    scan.scanned = scan.scanned.saturating_add(1);
                    if matches!(decision, SpriteScanDecision::Selected { .. }) {
                        scan.selected = scan.selected.saturating_add(1);
                    }
                    scan.terminated = link == 0 || link >= 80;
                }
            }
            Event::SpriteScanCheckpoint => {
                let Some(scan) = self.0.take() else {
                    return;
                };
                let reason = if scan.frozen {
                    SpriteScanEnd::Frozen
                } else if scan.terminated {
                    SpriteScanEnd::EndOfList
                } else if scan.scanned >= scan.limit.saturating_mul(4) {
                    SpriteScanEnd::WalkLimit
                } else {
                    SpriteScanEnd::SlotsEnded
                };
                *kind = Event::SpriteScanEnd {
                    target: scan.target,
                    scanned: scan.scanned,
                    selected: scan.selected,
                    reason,
                };
            }
            Event::UnsupportedMode { .. } => self.0 = None,
            _ => {}
        }
    }
}
