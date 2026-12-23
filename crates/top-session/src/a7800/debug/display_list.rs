// SPDX-License-Identifier: MPL-2.0
//! Retained zone-entry and ordered DLL, DL and graphics reads, plus selected raster dots.

use top_core::a7800::BoardEvent;
use top_host_api::{A7800Page, A7800Probe};

use super::collect::{Capture, Collect, page_capture};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Event(pub BoardEvent);

pub(super) type Collector = Capture<Event>;

/// The capture registered to this workspace page, when subscribed.
#[must_use]
pub fn capture(probe: &dyn A7800Probe) -> Option<&Capture<Event>> {
    page_capture(probe, A7800Page::DisplayList)
}

impl Collect for Event {
    const LIMIT: usize = 256 * 1024;

    fn capture(event: BoardEvent) -> Option<Self> {
        match event {
            BoardEvent::DmaRead { .. } | BoardEvent::DmaComplete { .. } => Some(Self(event)),
            BoardEvent::MariaDot {
                sample, selected, ..
            } if sample.beam.dot == MARIA_DMA_DOT
                || (selected && !sample.code.blank && sample.beam.dot >= MARIA_ACTIVE_DOT) =>
            {
                Some(Self(event))
            }
            _ => None,
        }
    }
}

use alloc::{vec, vec::Vec};
use top_core::a7800::{
    A7800Ext, MARIA_ACTIVE_DOT, MARIA_DMA_DOT, MARIA_LINE_CELLS, MariaFetchKind, MariaZone,
};
use top_host_api::{A7800DisplayListView, A7800DisplayObject, A7800DisplayRow, A7800DisplayZone};

use crate::a7800::{A7800Session, presentation::display_rgb};

const TOP_LINE: u16 = 16;
const WIDTH: usize = MARIA_LINE_CELLS * 2;

pub(in crate::a7800) fn view(session: &A7800Session) -> Option<A7800DisplayListView> {
    let events = capture(session)?.events();
    let region = session.region();
    let height = usize::from(session.system.a7800_maria().region().vblank_line() - TOP_LINE);
    let palette = session
        .presentation
        .palette
        .unwrap_or_else(|| core::array::from_fn(|code| display_rgb(region, code.to_le_bytes()[0])));
    Some(decode(events, height, &palette))
}

fn decode(events: &[Event], height: usize, palette: &[[u8; 3]; 256]) -> A7800DisplayListView {
    let mut view = A7800DisplayListView {
        width: WIDTH,
        top_line: TOP_LINE,
        pixels: vec![None; WIDTH * height],
        zones: Vec::new(),
        rows: (0..=height)
            .map(|_| A7800DisplayRow {
                zone: None,
                owners: vec![None; MARIA_LINE_CELLS],
                objects: Vec::new(),
            })
            .collect(),
    };
    // The final eligible DMA pass can be inspected although its output is blank.
    let mut builder = None;
    let mut active_zone = None;
    for &Event(event) in events {
        match event {
            BoardEvent::MariaDot {
                sample, selected, ..
            } => {
                let Some(y) = sample.beam.line.checked_sub(TOP_LINE).map(usize::from) else {
                    continue;
                };
                if sample.beam.dot == MARIA_DMA_DOT {
                    builder = (y < height).then(|| (y + 1, Pass::default()));
                }
                if selected
                    && !sample.code.blank
                    && let Some(x) = sample
                        .beam
                        .dot
                        .checked_sub(MARIA_ACTIVE_DOT)
                        .map(usize::from)
                    && x < WIDTH
                    && y < height
                {
                    view.pixels[y * WIDTH + x] = Some(palette[usize::from(sample.code.dac)]);
                }
            }
            BoardEvent::DmaRead {
                access,
                data,
                zone,
                ctrl,
                write_mode,
                ..
            } => {
                let Some((row, pass)) = &mut builder else {
                    continue;
                };
                let row = &mut view.rows[*row];
                match access.kind {
                    MariaFetchKind::Dll => {
                        if let Some(zone) = zone {
                            active_zone = pass.enter_zone(&mut view.zones, zone);
                        } else {
                            pass.dll.push((access.address, data));
                        }
                    }
                    MariaFetchKind::Header => {
                        row.zone = active_zone;
                        pass.header(row, access.address, data, ctrl, write_mode);
                    }
                    MariaFetchKind::Graphics => pass.graphics(row, data, ctrl),
                    MariaFetchKind::Map => {}
                }
            }
            _ => {}
        }
    }
    view
}

#[derive(Default)]
struct Pass {
    dll: Vec<(u16, u8)>,
    header: [u8; 5],
    header_len: usize,
    header_address: u16,
    hpos: u8,
}

impl Pass {
    fn enter_zone(&mut self, zones: &mut Vec<A7800DisplayZone>, zone: MariaZone) -> Option<usize> {
        let flags = self
            .dll
            .iter()
            .find_map(|&(address, data)| (address == zone.dll).then_some(data));
        self.dll.clear();
        let flags = flags?;
        let index = zones.len();
        zones.push(A7800DisplayZone {
            dll: zone.dll,
            list: zone.list,
            height: zone.offset + 1,
            dli: flags & 0x80 != 0,
            hole_16: zone.hole_16,
            hole_8: zone.hole_8,
        });
        Some(index)
    }

    fn header(&mut self, row: &mut A7800DisplayRow, address: u16, data: u8, ctrl: u8, wm: bool) {
        if self.header_len == 0 {
            self.header_address = address;
        }
        self.header[self.header_len] = data;
        self.header_len += 1;
        if self.header_len < 2 {
            return;
        }
        let [lo, tag, hi, fourth, fifth] = self.header;
        if tag & 0x5f == 0 {
            self.header_len = 0;
            return;
        }
        let long = tag.trailing_zeros() >= 5;
        if self.header_len != if long { 5 } else { 4 } {
            return;
        }
        let (attributes, x) = if long { (fourth, fifth) } else { (tag, fourth) };
        self.hpos = x;
        row.objects.push(A7800DisplayObject {
            header: self.header_address,
            source: u16::from_le_bytes([lo, hi]),
            palette: attributes >> 5,
            width: 32 - (attributes & 31),
            x,
            long,
            write_mode: wm,
            indirect: long && tag & 0x20 != 0,
            read_mode: ctrl & 3,
            preview: Vec::new(),
        });
        self.header_len = 0;
    }

    fn graphics(&mut self, row: &mut A7800DisplayRow, data: u8, ctrl: u8) {
        let Some(index) = row.objects.len().checked_sub(1) else {
            return;
        };
        let object = &mut row.objects[index];
        let palette = object.palette << 2;
        let cells = if object.write_mode {
            [
                (palette & 16) | (data & 0x0c) | (data >> 6),
                (palette & 16) | ((data & 3) << 2) | ((data >> 4) & 3),
                0,
                0,
            ]
        } else {
            [6, 4, 2, 0].map(|shift| palette | ((data >> shift) & 3))
        };
        for &cell in &cells[..if object.write_mode { 2 } else { 4 }] {
            let writes = cell & 3 != 0 || ctrl & 4 != 0;
            if writes && let Some(owner) = row.owners.get_mut(usize::from(self.hpos)) {
                *owner = Some(index);
            }
            object.preview.extend(
                [false, true]
                    .map(|right| writes.then(|| palette_index(cell, object.read_mode, right))),
            );
            self.hpos = self.hpos.wrapping_add(1);
        }
    }
}

fn palette_index(cell: u8, mode: u8, right: bool) -> u8 {
    let pair = if right { cell } else { cell >> 1 };
    let index = match mode {
        2 => (cell & 16) | ((pair & 1) << 1) | ((pair >> 2) & 1),
        3 => (cell & 0x1c) | ((pair & 1) << 1),
        _ => cell,
    };
    if index.trailing_zeros() >= 2 {
        0
    } else {
        index
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_and_graphics_keep_inherited_write_mode_and_cell_priority() {
        let mut pass = Pass::default();
        let mut row = A7800DisplayRow {
            zone: None,
            owners: vec![None; MARIA_LINE_CELLS],
            objects: Vec::new(),
        };
        for (i, byte) in [0x34, 0xe0, 0x12, 0xe0, 255, 0, 0x1f, 0x80, 0, 0, 0xa0]
            .into_iter()
            .enumerate()
        {
            pass.header(
                &mut row,
                0xfffc_u16.wrapping_add(u16::try_from(i).unwrap()),
                byte,
                0,
                true,
            );
            match i {
                4 => pass.graphics(&mut row, 0x50, 0),
                8 => pass.graphics(&mut row, 0x10, 0),
                _ => {}
            }
        }
        assert_eq!(row.objects.len(), 2);
        let long = &row.objects[0];
        assert!(long.long && long.indirect && long.write_mode);
        assert_eq!((long.width, long.source, long.x), (32, 0x1234, 255));
        assert_eq!(long.preview, [Some(17), Some(17), Some(17), Some(17)]);
        let short = &row.objects[1];
        assert!(!short.long && !short.indirect && short.write_mode);
        assert_eq!((short.header, short.width), (1, 1));
        assert_eq!(row.owners[..2], [Some(0), Some(1)]);
        assert_eq!(short.preview, [None, None, Some(1), Some(1)]);
    }
}
