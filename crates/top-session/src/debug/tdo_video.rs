// SPDX-License-Identifier: MPL-2.0
//! Passive 3DO CEL, framebuffer/VRAM, SPORT, and VDL debugger viewers (`T-3DO-DBG2a`).
//!
//! # Overview
//!
//! Inspects MADAM and CLIO video state without mutating `System<Tdo>` or adding
//! overhead to unobserved `Play` execution:
//! - **CEL viewer:** captures per-frame CCB headers, inherited geometry/PIXC/PLUT
//!   state, passive decoded source image previews (all 1/2/4/6/8/16 bpp coded and
//!   linear, packed and unpacked, `LRFORM` and `SKIPX`), projected destination quad
//!   corners, an exact pixel-to-CEL hit map from `MADAM_CEL_MASTER_ID` writes, and
//!   exact-mode beat/tick cost per CCB.
//! - **Framebuffer / VRAM viewer:** classifies all 512 retail 2 KiB VRAM pages,
//!   decodes RGB888 previews for the VDL display buffer and CEL write surface
//!   (`REGCTL3` / `FBD`), inspects the 2 KiB SPORT SAM serial register, and records
//!   a bounded passive SPORT operation log (`LoadSam`, `Copy`, `SetColor`,
//!   `FlashFill`, `CbrReset`, mask, and tick).
//! - **VDL viewer:** builds the per-line VDL display list (line number, entry
//!   address, DMA/display/encoder control words, 32-entry RGB888 CLUT, background
//!   color, H/V interpolation flags, and VRAM source address) with selected-line
//!   highlight metadata for host image overlays.
//!
//! # Register summary
//!
//! - MADAM `0x0008` (`MCTL`): CLUT DMA gate (bit 13), video transfer gate (bit 14).
//! - MADAM `0x0100..=0x01BC`: `SPRSTRT`/`SPRSTOP`/`SPRCNTU`/`SPRPAUS`, `CCOBCTL0`,
//!   `PPMPC` (`PIXC`), `REGCTL0..=3`, CEL geometry registers, and 32-entry `PLUT`.
//! - MADAM `0x0580..=0x05BC`: VDL header/control/framebuffer DMA stack and CEL cursors.
//! - SPORT `0x0320_0000 + (function << 13) + (set << 11) + (page << 2)`: 2 KiB VRAM
//!   serial-port transfer, flash-color latch, masked flash-fill, and CBR reset.
//! - CLIO `HDELAY` (`0x0080`), `VCNT`/`HCNT`, and VDLP command/display latches.
//!
//! # Quirks
//!
//! 1. **Passivity & zero-cost-when-closed:** `tdo_video_view` and
//!    `TdoVideoObserver::snapshot` read `&System<Tdo>` exclusively through passive
//!    getters and never mutate machine state. When no observer is attached, `Play`
//!    runs unmodified with zero observation overhead.
//! 2. **Rewindable observation:** `TdoVideoObserver` buffers compact bus facts in a
//!    `Vec` and records `(pending_len, vdl_words_rem, vdl_word_idx)` as its `Rewind`
//!    mark, keeping rollback O(1) across speculative runs or debugger stops.
//! 3. **Mid-frame mutation resilience:** Observed CCB words and VDL command words are
//!    latched from `ProbeEvent::After` reads at hardware fetch time, preserving the
//!    exact descriptors MADAM saw even if guest code overwrites RAM later in the frame.
//! 4. **Fallback passive walk:** When called without a prior observed run,
//!    `tdo_video_view` reconstructs the CCB chain from live MADAM pointers and the
//!    VDL display list from `MADAM 0x0580` (`vdl_head`).
//!
//! # Known unknowns
//!
//! - `U-1028` — CEL list edge cases and skipped-entry optional state.
//! - `U-1029` — Packed row boundaries and low-depth `LRFORM` decoding.
//! - `U-1030` — `PLUT` load spans and reserved decoder modes.
//! - `U-1031` — `PIXC` arithmetic and V/H substitution edge cases (deferred to `#640`).
//! - `U-1032` — CEL corner precision, clipping, and write-tie ordering.
//! - `U-1033` — Exact silicon CEL fetch, render, and pause latency.
//! - `U-1034` — Coincident RAM write and SAM visibility edges.
//! - `U-1039` — SPORT gate timing and SAM isolation across sets.
//! - `U-1040` — VDL zero persistence, fetch phase, and control latches.
//! - `U-1041` — Cornerweight interpolation coefficients and rounding.
//! - `U-1043` — NTSC/PAL raster apertures and parity boundaries.
//!
//! # References
//!
//! - `crates/top-madam/src/lib.rs:59` (MADAM register map, CCB/SPORT/VDL layout, notes 1, 4–10, 14–19).
//! - `crates/top-madam/src/cel.rs:111` (CCB flags, `REGCTL0` width decode, `PLUT`, packed/unpacked decoder).
//! - `crates/top-madam/src/sport.rs:34` (SPORT address decode and SAM layout).
//! - `crates/top-madam/src/vdl_dma.rs:18` (VDL DMA entry fetch and row-pair stepping).
//! - `crates/top-clio/src/vdl.rs:7` (VDL header and command word decoding).
//! - `crates/top-clio/src/vdlp.rs:64` (VDLP display control, retain selectors, CLUT and bypass rules).
//! - `crates/top-machine-tdo/src/machine.rs:1383` (`MADAM_VDL_MASTER_ID`, `MADAM_CEL_MASTER_ID`, and `MADAM_SPORT_MASTER_ID` observation events).
//! - `docs/adr/0026-3do-family.md:250` (ADR-0026 tie order and video contract).

mod cel;
mod ram;
mod vdl;
mod vram;

use alloc::vec::Vec;
use core::convert::Infallible;

use top_core::{
    Apply, ApplyClass, CycleKind, CycleStatus, Event, Flow, Observer, ProbeEvent, Rewind,
    SourceId as BusSourceId, System, Time,
    tdo::{
        ARM_MASTER_ID, MADAM_CEL_MASTER_ID, MADAM_SPORT_MASTER_ID, MADAM_VDL_MASTER_ID, Tdo,
        prelude::*,
    },
};
use top_host_api::{TdoCelHitMap, TdoVideoDebug};

use cel::{CelCapture, cel_engine_summary, walk_passive_ccbs};
use ram::low_u8;
use vdl::{VdlCapture, passive_vdl_view};
use vram::{SportCapture, build_vram_view};

const SPORT_BASE: u32 = 0x0320_0000;
const SPORT_END: u32 = 0x0330_0000;
const MADAM_CEL_REG_START: u32 = 0x0330_0100;
const MADAM_CEL_REG_END: u32 = 0x0330_01BC;

#[derive(Clone, Copy, Debug)]
enum ObservedFact {
    CelStart {
        at: Time,
        ccb_addr: u32,
        flags: u32,
        next_ccb: u32,
    },
    CelFetchCycle {
        grant: u64,
    },
    CelFetchWord {
        addr: u32,
        data: u32,
    },
    CelPixelWrite {
        addr: u32,
    },
    CelEnd {
        at: Time,
        status: u32,
        next_ccb: u32,
    },
    ArmMadamCelReg {
        addr: u32,
        data: u32,
    },
    ArmSport {
        effect: u64,
        is_write: bool,
        addr: u32,
        data: u32,
        aborted: bool,
    },
    SportBus {
        effect: u64,
        is_write: bool,
        vram_addr: u32,
    },
    VdlEntryStart {
        effect: u64,
        addr: u32,
        dma_ctrl: u32,
    },
    VdlEntryWord {
        word_idx: u8,
        data: u32,
    },
    VdlRowCapture {
        effect: u64,
        curr_addr: u32,
    },
}

/// Passive, rewindable `Observer` capturing 3DO CEL, SPORT, and VDL traffic
/// for [`TdoVideoDebug`] without perturbing emulation timing or state.
pub struct TdoVideoObserver {
    cel: CelCapture,
    vdl: VdlCapture,
    sport: SportCapture,
    pending: Vec<ObservedFact>,
    vdl_words_rem: u8,
    vdl_word_idx: u8,
}

impl TdoVideoObserver {
    /// Seeds a new passive video observer from the live `System<Tdo>` cut.
    #[must_use]
    pub fn new(system: &System<Tdo>) -> Self {
        Self {
            cel: CelCapture::new(system),
            vdl: VdlCapture::new(system),
            sport: SportCapture::from_system(system),
            pending: Vec::new(),
            vdl_words_rem: 0,
            vdl_word_idx: 0,
        }
    }

    /// Starts a fresh per-frame CEL and VDL capture window while preserving
    /// the bounded SPORT operation history. Call once per field;
    /// [`Self::snapshot`] alone folds a clone of `pending` without draining it.
    pub fn begin_frame(&mut self, system: &System<Tdo>) {
        self.commit();
        self.cel.begin_frame(system);
        self.vdl.clear();
        self.vdl_words_rem = 0;
        self.vdl_word_idx = 0;
    }

    /// Clears the retained passive SPORT operation log.
    pub fn clear_sport_log(&mut self) {
        self.commit();
        self.sport.clear_log();
    }

    /// Folds any buffered observations from completed runs into committed state.
    pub fn commit(&mut self) {
        let mut facts = core::mem::take(&mut self.pending);
        for fact in facts.drain(..) {
            apply_fact(fact, &mut self.cel, &mut self.vdl, &mut self.sport);
        }
        self.pending = facts;
    }

    /// Builds a complete passive [`TdoVideoDebug`] snapshot at the current cut.
    /// Does not mutate `system` or `self`.
    #[must_use]
    pub fn snapshot(&self, system: &System<Tdo>) -> TdoVideoDebug {
        let mut cel = self.cel.clone();
        let mut vdl = self.vdl.clone();
        let mut sport = self.sport.clone();
        for &fact in &self.pending {
            apply_fact(fact, &mut cel, &mut vdl, &mut sport);
        }
        cel.materialize_previews(system.tdo_dram(), system.tdo_vram());
        let vdl_view = vdl.build_view(system);
        let vram_view = build_vram_view(system, &vdl_view, &cel.entries, &sport);
        let cel_engine = cel_engine_summary(system, cel.omitted);

        TdoVideoDebug {
            cut: system.cut(),
            field_index: system.tdo_clio().field_index(),
            observed: true,
            cel_engine,
            cels: cel.entries,
            cel_hit_map: cel.hit_map,
            vram: vram_view,
            vdl: vdl_view,
        }
    }
}

impl Observer for TdoVideoObserver {
    type Reason = Infallible;
    const ENABLED: bool = true;

    fn event(&mut self, master: u8, event: &Event) {
        let Event::Cycle {
            seq,
            kind,
            addr,
            data,
            status,
            grant,
            effect,
            ..
        } = *event
        else {
            return;
        };

        if master == MADAM_CEL_MASTER_ID {
            match kind {
                CycleKind::Read => self.pending.push(ObservedFact::CelFetchCycle { grant }),
                CycleKind::Write => self.pending.push(ObservedFact::CelPixelWrite { addr }),
                _ => {}
            }
        } else if master == MADAM_SPORT_MASTER_ID {
            self.pending.push(ObservedFact::SportBus {
                effect,
                is_write: kind.is_write(),
                vram_addr: addr,
            });
        } else if master == MADAM_VDL_MASTER_ID {
            if seq == 0 {
                let cmd_words = low_u8((data >> 9) & 0x3F);
                self.vdl_words_rem = 4u8.saturating_add(cmd_words);
                self.vdl_word_idx = 0;
                self.pending.push(ObservedFact::VdlEntryStart {
                    effect,
                    addr,
                    dma_ctrl: data,
                });
            } else if seq == 1 {
                self.vdl_words_rem = 0;
                self.vdl_word_idx = 0;
                self.pending.push(ObservedFact::VdlRowCapture {
                    effect,
                    curr_addr: addr,
                });
            }
        } else if master == ARM_MASTER_ID {
            if (SPORT_BASE..SPORT_END).contains(&addr) {
                self.pending.push(ObservedFact::ArmSport {
                    effect,
                    is_write: kind.is_write(),
                    addr,
                    data,
                    aborted: status != CycleStatus::Ok,
                });
            } else if kind.is_write()
                && status == CycleStatus::Ok
                && (MADAM_CEL_REG_START..=MADAM_CEL_REG_END).contains(&addr)
            {
                self.pending
                    .push(ObservedFact::ArmMadamCelReg { addr, data });
            }
        }
    }

    fn apply(&mut self, _resource: u16, event: &Apply) {
        if event.source != BusSourceId::Master(MADAM_CEL_MASTER_ID) {
            return;
        }
        match event.class {
            ApplyClass::Start => self.pending.push(ObservedFact::CelStart {
                at: event.at,
                ccb_addr: event.addr,
                flags: event.written,
                next_ccb: event.sampled,
            }),
            ApplyClass::Sample => self.pending.push(ObservedFact::CelEnd {
                at: event.at,
                status: event.written,
                next_ccb: event.sampled,
            }),
            ApplyClass::Change => {}
        }
    }

    fn probe(&mut self, event: &ProbeEvent, _resumed: bool) -> Flow<Self::Reason> {
        if let ProbeEvent::After {
            master,
            addr,
            data,
            kind: CycleKind::Read,
            ..
        } = *event
        {
            if master == MADAM_CEL_MASTER_ID {
                self.pending.push(ObservedFact::CelFetchWord { addr, data });
            } else if master == MADAM_VDL_MASTER_ID && self.vdl_words_rem > 0 {
                let word_idx = self.vdl_word_idx;
                self.vdl_words_rem -= 1;
                self.vdl_word_idx = self.vdl_word_idx.saturating_add(1);
                self.pending
                    .push(ObservedFact::VdlEntryWord { word_idx, data });
            }
        }
        Flow::Continue
    }
}

impl Rewind for TdoVideoObserver {
    type Mark = (usize, u8, u8);

    fn mark(&mut self) -> Self::Mark {
        (self.pending.len(), self.vdl_words_rem, self.vdl_word_idx)
    }

    fn rewind(&mut self, &(len, rem, idx): &Self::Mark) {
        self.pending.truncate(len);
        self.vdl_words_rem = rem;
        self.vdl_word_idx = idx;
    }
}

fn apply_fact(
    fact: ObservedFact,
    cel: &mut CelCapture,
    vdl: &mut VdlCapture,
    sport: &mut SportCapture,
) {
    match fact {
        ObservedFact::CelStart {
            at,
            ccb_addr,
            flags,
            next_ccb,
        } => cel.on_cel_start(at, ccb_addr, flags, next_ccb),
        ObservedFact::CelFetchCycle { grant } => cel.on_cel_fetch_cycle(grant),
        ObservedFact::CelFetchWord { addr, data } => cel.on_cel_fetch_word(addr, data),
        ObservedFact::CelPixelWrite { addr } => cel.on_cel_pixel_write(addr),
        ObservedFact::CelEnd {
            at,
            status,
            next_ccb,
        } => cel.on_cel_end(at, status, next_ccb),
        ObservedFact::ArmMadamCelReg { addr, data } => cel.on_arm_reg(addr, data),
        ObservedFact::ArmSport {
            effect,
            is_write,
            addr,
            data,
            aborted,
        } => sport.on_arm_sport(effect, is_write, addr, data, aborted),
        ObservedFact::SportBus {
            effect,
            is_write,
            vram_addr,
        } => sport.on_sport_bus(effect, is_write, vram_addr),
        ObservedFact::VdlEntryStart {
            effect,
            addr,
            dma_ctrl,
        } => vdl.on_entry_start(effect, addr, dma_ctrl),
        ObservedFact::VdlEntryWord { word_idx, data } => {
            vdl.on_entry_word(data, usize::from(word_idx));
        }
        ObservedFact::VdlRowCapture { effect, curr_addr } => {
            vdl.on_row_capture(effect, curr_addr);
        }
    }
}

/// Captures a pure passive 3DO video snapshot at the current cut without an
/// active observer (walks the live CCB chain and VDL head from RAM/VRAM).
#[must_use]
pub fn tdo_video_view(system: &System<Tdo>) -> TdoVideoDebug {
    let vdl = passive_vdl_view(system);
    let (cels, omitted) = walk_passive_ccbs(system);
    let sport = SportCapture::from_system(system);
    let vram = build_vram_view(system, &vdl, &cels, &sport);
    let cel_engine = cel_engine_summary(system, omitted);

    TdoVideoDebug {
        cut: system.cut(),
        field_index: system.tdo_clio().field_index(),
        observed: false,
        cel_engine,
        cels,
        cel_hit_map: TdoCelHitMap::default(),
        vram,
        vdl,
    }
}

#[cfg(test)]
mod tests;
