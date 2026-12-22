// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 DMA budget and register accesses on the board reference grid.

use alloc::vec::Vec;
use top_time::A7800Timebase as Clock;

use super::{A7800Page, A7800Probe};

pub const A7800_LINE_TICKS: u64 = Clock::MARIA_LINE;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum A7800RegisterDevice {
    Maria,
    Tia,
    Riot,
    Pokey,
    Bank,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum A7800DmaCutoff {
    None,
    Header,
    Graphics,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum A7800DmaEventKind {
    CpuSlot {
        end: u64,
        effect: Option<u64>,
        slow: bool,
        wait: Option<A7800CpuWait>,
    },
    Register {
        device: A7800RegisterDevice,
        address: u16,
        register: u16,
        value: u8,
        write: bool,
    },
    DmaRead {
        device: Option<A7800RegisterDevice>,
        address: u16,
        register: Option<u16>,
        value: u8,
        ordinal: u16,
    },
    Pass {
        request: u64,
        charged_dots: u16,
        release_due: u64,
        cutoff: A7800DmaCutoff,
    },
    Release,
    Dli,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum A7800CpuWait {
    Halt,
    Wsync,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct A7800DmaEvent {
    pub edge: u64,
    pub kind: A7800DmaEventKind,
    /// The observed SALLY opcode address. Autonomous DMA has no issuing PC.
    pub pc: Option<u16>,
    /// DLL entry associated with this pass, when observed.
    pub zone: Option<u16>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct A7800DmaCapture {
    pub frame_start: u64,
    pub line_count: u16,
    pub since: u64,
    pub cut: u64,
    pub dropped: usize,
    pub events: Vec<A7800DmaEvent>,
}

/// CPU and hold counts belong to the line that granted the slot. CPU time
/// in the chart is instead intersected with each line and the retained cut.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct A7800LineBudget {
    pub charged_dots: u16,
    pub cutoff: Option<A7800DmaCutoff>,
    pub zone: Option<u16>,
    pub cpu_slots: u16,
    pub slow_slots: u16,
    pub cpu_ticks: u16,
    pub halt_ticks: u16,
    pub wsync_ticks: u16,
    pub observed_ticks: u16,
}

impl A7800DmaCapture {
    #[must_use]
    pub fn from_probe(probe: &dyn A7800Probe) -> Option<&Self> {
        probe.page(A7800Page::DmaBudget)?.downcast_ref()
    }

    /// The raster line and reference tick within that line.
    #[must_use]
    pub fn position(&self, edge: u64) -> Option<(u16, u16)> {
        let offset = edge.checked_sub(self.frame_start)?;
        let line = u16::try_from(offset / A7800_LINE_TICKS).ok()?;
        (line < self.line_count).then_some((line, line_tick(offset)))
    }

    #[must_use]
    pub fn budgets(&self) -> Vec<A7800LineBudget> {
        let mut rows = alloc::vec![A7800LineBudget::default(); usize::from(self.line_count)];
        for (index, row) in (0..self.line_count).zip(&mut rows) {
            let start = self
                .frame_start
                .saturating_add(u64::from(index) * A7800_LINE_TICKS);
            let end = start.saturating_add(A7800_LINE_TICKS);
            row.observed_ticks = length(self.since.max(start), self.cut.min(end));
        }
        for event in &self.events {
            match event.kind {
                A7800DmaEventKind::Pass {
                    request,
                    charged_dots,
                    cutoff,
                    ..
                } => {
                    if let Some((line, _)) = self.position(request) {
                        let row = &mut rows[usize::from(line)];
                        row.charged_dots = charged_dots;
                        row.cutoff = Some(cutoff);
                        row.zone = event.zone;
                    }
                }
                A7800DmaEventKind::CpuSlot {
                    end, slow, wait, ..
                } => {
                    let mut start = event.edge.max(self.since);
                    let end = end.min(self.cut);
                    while start < end {
                        let Some((line, tick)) = self.position(start) else {
                            break;
                        };
                        let stop =
                            end.min(start.saturating_add(A7800_LINE_TICKS - u64::from(tick)));
                        let row = &mut rows[usize::from(line)];
                        let ticks = length(start, stop);
                        match wait {
                            None => {
                                row.cpu_ticks += ticks;
                                if start == event.edge {
                                    row.cpu_slots += 1;
                                    row.slow_slots += u16::from(slow);
                                }
                            }
                            Some(A7800CpuWait::Halt) => row.halt_ticks += ticks,
                            Some(A7800CpuWait::Wsync) => row.wsync_ticks += ticks,
                        }
                        start = stop;
                    }
                }
                _ => {}
            }
        }
        rows
    }
}

fn line_tick(offset: u64) -> u16 {
    u16::try_from(offset % A7800_LINE_TICKS).unwrap_or_default()
}

fn length(start: u64, end: u64) -> u16 {
    u16::try_from(end.saturating_sub(start)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budgets_assign_passes_to_requests_and_split_slots_across_lines() {
        let span = |edge, kind| A7800DmaEvent {
            edge,
            kind,
            pc: None,
            zone: Some(0xc000),
        };
        let edge = A7800_LINE_TICKS;
        let view = A7800DmaCapture {
            frame_start: 0,
            line_count: 2,
            since: edge - 5,
            cut: edge + 95,
            dropped: 0,
            events: alloc::vec![
                span(
                    edge - 10,
                    A7800DmaEventKind::CpuSlot {
                        end: edge + 30,
                        effect: Some(edge + 19),
                        slow: true,
                        wait: None,
                    }
                ),
                span(
                    edge + 30,
                    A7800DmaEventKind::Pass {
                        request: edge - 8,
                        charged_dots: 425,
                        release_due: edge + 100,
                        cutoff: A7800DmaCutoff::Graphics,
                    }
                ),
                span(
                    edge + 30,
                    A7800DmaEventKind::CpuSlot {
                        end: edge + 110,
                        effect: None,
                        slow: false,
                        wait: Some(A7800CpuWait::Halt),
                    }
                ),
            ],
        };
        let rows = view.budgets();
        assert_eq!(rows[0].observed_ticks, 5);
        assert_eq!(rows[0].cpu_ticks, 5);
        assert_eq!(rows[0].cpu_slots, 0);
        assert_eq!(rows[0].charged_dots, 425);
        assert_eq!(rows[0].cutoff, Some(A7800DmaCutoff::Graphics));
        assert_eq!(rows[1].cpu_ticks, 30);
        assert_eq!(rows[1].halt_ticks, 65);
        assert_eq!(rows[1].charged_dots, 0);
    }
}
