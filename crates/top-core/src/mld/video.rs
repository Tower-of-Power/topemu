// SPDX-License-Identifier: MPL-2.0
//! Canonical PAC tracks (ADR-0017). Timestamps stay absolute until the
//! session closes the VDP field, including any resumed opening fragment.
use super::{LdSide, transport::Picture};
use alloc::vec::Vec;
use top_bus::av::Field;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum LdRegion {
    LeadIn = 0,
    Active = 1,
    LeadOut = 2,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PictureKey {
    pub side: [u8; 32],
    pub region: LdRegion,
    pub index: u32,
}

impl Picture {
    pub(super) fn key(self, sides: &[LdSide]) -> PictureKey {
        let side = &sides[self.side as usize];
        let first = side.regions.lead_in;
        let end = first + side.regions.active;
        let (region, offset) = if self.index < first {
            (LdRegion::LeadIn, 0)
        } else if self.index < end {
            (LdRegion::Active, first)
        } else {
            (LdRegion::LeadOut, end)
        };
        PictureKey {
            side: side.identity,
            region,
            index: self.index - offset,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LdMix {
    pub picture: Option<PictureKey>,
    pub second: bool,
    pub mode: u8,
    pub graphics: u8,
    pub backdrop: u8,
    pub blank: bool,
    pub hold: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LdRun {
    pub start: u32,
    pub len: u32,
    pub mix: LdMix,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LdLine {
    pub raster: u16,
    pub runs: core::ops::Range<usize>,
}

#[derive(Default)]
pub(crate) struct Tracks {
    pub backdrop: Vec<u8>,
    edges: Vec<(u64, LdMix)>,
    // A provisional run may replace its opening edge when a control
    // change maps to the very first MD tick. Save that edge as well.
    prefix: (usize, usize, Option<(u64, LdMix)>),
    lines: Vec<LdLine>,
    runs: Vec<LdRun>,
}

impl Tracks {
    pub(crate) fn checkpoint(&mut self) {
        self.prefix = (
            self.backdrop.len(),
            self.edges.len(),
            self.edges.last().copied(),
        );
    }

    pub(crate) fn rollback(&mut self) {
        let (codes, count, last) = self.prefix;
        self.backdrop.truncate(codes);
        self.edges.truncate(count.saturating_sub(1));
        self.edges.extend(last);
    }

    pub fn record(&mut self, at: u64, mix: LdMix) {
        if self.edges.last().is_some_and(|e| e.0 == at) {
            self.edges.pop();
        }
        if self.edges.last().is_none_or(|e| e.1 != mix) {
            self.edges.push((at, mix));
        }
    }

    fn resolve(&mut self, field: &Field<'_>) -> Option<LdVideo<'_>> {
        self.lines.clear();
        self.runs.clear();
        if !field.info.complete
            || field.codes.len() != self.backdrop.len()
            || field.lines.is_empty()
        {
            return None;
        }
        let mut edges = self.edges.iter().copied().peekable();
        let mut current = None;
        for line in field.lines {
            let last = field.spans.get(
                line.first_span
                    .checked_add(line.span_count)?
                    .checked_sub(1)? as usize,
            )?;
            let end = line
                .origin
                .checked_add(
                    u64::from(last.start) + u64::from(last.count) * u64::from(last.period),
                )?
                .min(field.info.end);
            let first = self.runs.len();
            let mut tick = line.origin;
            while tick < end {
                while edges.peek().is_some_and(|e| e.0 <= tick) {
                    current = Some(edges.next()?.1);
                }
                let next = edges.peek().map_or(end, |e| e.0.min(end));
                self.runs.push(LdRun {
                    start: u32::try_from(tick - line.origin).ok()?,
                    len: u32::try_from(next - tick).ok()?,
                    mix: current?,
                });
                tick = next;
            }
            if self.runs.len() == first {
                return None;
            }
            self.lines.push(LdLine {
                raster: line.raster,
                runs: first..self.runs.len(),
            });
        }
        Some(LdVideo {
            backdrop: &self.backdrop,
            lines: &self.lines,
            runs: &self.runs,
        })
    }
}

#[derive(Clone, Copy)]
pub struct LdVideo<'a> {
    pub backdrop: &'a [u8],
    pub lines: &'a [LdLine],
    pub runs: &'a [LdRun],
}

impl crate::MdOutput {
    /// Start a new PAC field. Omit this on a stop/resume to retain all tracks.
    pub fn start_ld_field(&mut self) {
        let tracks = self.ld.get_or_insert_with(Default::default);
        tracks.backdrop.clear();
        tracks.edges.clear();
        tracks.backdrop.reserve(self.codes.capacity());
    }
    /// Join the timed tracks to this output's completed canonical VDP field.
    pub fn ld_video(&mut self, field: &Field<'_>) -> Option<LdVideo<'_>> {
        self.ld.as_mut()?.resolve(field)
    }
}
