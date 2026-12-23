// SPDX-License-Identifier: MPL-2.0
//! Retained full MARIA raster with mux, DMA provenance and CPU writes, and
//! the graphics viewers built from it (`#763`).
//!
//! The viewers replay the captured field in order. Colour registers, CTRL and
//! the write mode start from their values at the cut, which assumes the field
//! before began as this one ended. A line's cells come from the DMA pass of
//! the line above (MARIA quirks 5 and 10). Dots are taken from the captured
//! output as is, and recomposed only while something is hidden.

use alloc::{vec, vec::Vec};

use top_core::a7800::{
    A7800DebugExt, A7800Ext, BoardEvent, BoardTarget, BusMaster, MARIA_ACTIVE_DOT, MariaFetchKind,
    SallyDirection, byte_cells, palette_index,
};
use top_host_api::{
    A7800GraphicsRequest, A7800GraphicsView, A7800Image, A7800Object, A7800Outline, A7800Page,
    A7800Probe, A7800SheetRequest, DebugError,
};

use super::super::presentation::display_rgb;

use super::collect::{Capture, Collect, page_capture};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Event(pub BoardEvent);

pub(super) type Collector = Capture<Event>;

/// The capture registered to this workspace page, when subscribed.
#[must_use]
pub fn capture(probe: &dyn A7800Probe) -> Option<&Capture<Event>> {
    page_capture(probe, A7800Page::Graphics)
}

impl Collect for Event {
    const LIMIT: usize = 256 * 1024;

    fn capture(event: BoardEvent) -> Option<Self> {
        match event {
            BoardEvent::MariaDot { .. }
            | BoardEvent::DmaRead { .. }
            | BoardEvent::DmaComplete { .. }
            | BoardEvent::CpuStrobe {
                proposal:
                    top_core::a7800::SallyProposal {
                        direction: top_core::a7800::SallyDirection::Write(_),
                        ..
                    },
                ..
            } => Some(Self(event)),
            _ => None,
        }
    }
}

impl super::A7800Session {
    /// Raw MARIA line-buffer rows at the retained cut, in physical bank order.
    ///
    /// # Errors
    /// Refuses debug access under an integrity claim.
    pub fn a7800_debug_line_ram(&self) -> Result<&[u8], top_host_api::DebugError> {
        self.admit_debug()?;
        Ok(self.system.a7800_line_ram())
    }
}

const PICTURE: usize = 320;
const CELLS: usize = 160;
const FIRST_LINE: u16 = 16;
const CTRL: usize = 28;
const MAX_OBJECTS: usize = 512;
const MAX_OUTLINES: usize = 4096;

/// A header being read, then the object whose data follows.
#[derive(Default)]
struct Walk {
    zone: Option<u16>,
    header: Vec<u8>,
    header_at: u16,
    /// The object's header and position, and the cells written so far.
    object: Option<(A7800Object, u16)>,
    hidden: bool,
}

struct Replay<'a> {
    request: &'a A7800GraphicsRequest,
    regs: [u8; 32],
    wide: bool,
    walk: Walk,
    /// Cells built for each display line, with the hidden objects left out.
    built: Vec<[u8; CELLS]>,
    line: Option<u16>,
    view: A7800GraphicsView,
}

impl Replay<'_> {
    fn hiding(&self) -> bool {
        !self.request.hidden_objects.is_empty()
            || !self.request.hidden_zones.is_empty()
            || self.request.hidden_palettes != 0
    }

    /// Record the finished object and its outline on the line it is shown.
    fn finish_object(&mut self) {
        let Some((mut object, written)) = self.walk.object.take() else {
            return;
        };
        let Some(line) = self.line else { return };
        object.cells = written;
        let can_append = self.view.objects.len() < MAX_OBJECTS;
        match self
            .view
            .objects
            .iter_mut()
            .find(|seen| seen.header == object.header)
        {
            Some(seen) => seen.cells = seen.cells.max(written),
            None if can_append => self.view.objects.push(object),
            None => {}
        }
        if self.walk.hidden {
            return;
        }
        // HPOS is an 8-bit cursor: a run can leave the right edge and re-enter
        // at the left one.
        let start = usize::from(object.position);
        let end = start + usize::from(written);
        for (from, to) in [(start, end.min(CELLS)), (256, end)] {
            if from < to {
                outline(
                    &mut self.view.object_outlines,
                    (from % 256) * 2,
                    line + 1,
                    (to - from).min(CELLS) * 2,
                    object.header,
                );
            }
        }
    }

    fn end_pass(&mut self) {
        self.finish_object();
        self.walk.header.clear();
    }

    fn header_byte(&mut self, address: u16, value: u8) {
        if self.walk.header.is_empty() {
            self.finish_object();
            self.walk.header_at = address;
        }
        self.walk.header.push(value);
        let bytes = &self.walk.header;
        let Some(&tag) = bytes.get(1) else { return };
        if tag & 0x5f == 0 {
            self.walk.header.clear();
            return;
        }
        let long = tag.trailing_zeros() >= 5;
        if bytes.len() < if long { 5 } else { 4 } {
            return;
        }
        let (attributes, position) = if long {
            self.wide = tag & 0x80 != 0;
            (bytes[3], bytes[4])
        } else {
            (tag, bytes[3])
        };
        let object = A7800Object {
            header: self.walk.header_at,
            zone: self.walk.zone,
            palette: attributes >> 5,
            position,
            indirect: long && tag & 0x20 != 0,
            cells: 0,
        };
        self.walk.hidden = self.request.hidden_objects.contains(&object.header)
            || object
                .zone
                .is_some_and(|zone| self.request.hidden_zones.contains(&zone))
            || self.request.hidden_palettes & (1 << object.palette) != 0;
        self.walk.object = Some((object, 0));
        self.walk.header.clear();
    }

    fn graphics_byte(&mut self, value: u8) {
        let Some(line) = self.line else { return };
        let keep_clear = self.regs[CTRL] & 4 != 0;
        let Some((object, written)) = &mut self.walk.object else {
            return;
        };
        let (cells, count) = byte_cells(object.palette, self.wide, value);
        let row = self.built.get_mut(usize::from(line) + 1);
        if !self.walk.hidden
            && let Some(row) = row
        {
            let mut position = object.position.wrapping_add((*written).to_le_bytes()[0]);
            for &cell in &cells[..count] {
                if (cell & 3 != 0 || keep_clear)
                    && let Some(slot) = row.get_mut(usize::from(position))
                {
                    *slot = cell;
                }
                position = position.wrapping_add(1);
            }
        }
        *written = written.saturating_add(u16::try_from(count).unwrap_or_default());
    }

    /// The picture colour of one active dot with the hidden objects left out.
    fn recompose(&self, line: u16, x: usize) -> u8 {
        let cell = self
            .built
            .get(usize::from(line))
            .map_or(0, |row| row[x / 2]);
        let index = palette_index(cell, self.regs[CTRL] & 3, x & 1 != 0);
        let dac = self.regs[if index.trailing_zeros() >= 2 {
            0
        } else {
            usize::from(index)
        }];
        if self.regs[CTRL] & 0x80 != 0 {
            dac & 15
        } else {
            dac
        }
    }

    fn event(&mut self, event: BoardEvent, rgb: &dyn Fn(u8) -> u32, hiding: bool) {
        match event {
            BoardEvent::CpuStrobe {
                proposal,
                data,
                target,
                ..
            } if target == BoardTarget::Maria as u16
                && matches!(proposal.direction, SallyDirection::Write(_)) =>
            {
                let register = usize::from(proposal.pin_address & 31);
                if !matches!(register, 4 | 8 | 24) {
                    self.regs[register] = data;
                }
            }
            BoardEvent::DmaRead {
                access, data, zone, ..
            } => match access.kind {
                MariaFetchKind::Header => self.header_byte(access.address, data),
                MariaFetchKind::Graphics => self.graphics_byte(data),
                MariaFetchKind::Map => {}
                MariaFetchKind::Dll => {
                    self.end_pass();
                    if let Some(zone) = zone {
                        self.walk.zone = Some(zone.dll);
                    }
                }
            },
            BoardEvent::DmaComplete { .. } => self.end_pass(),
            BoardEvent::MariaDot {
                sample, selected, ..
            } => {
                let beam = sample.beam;
                if self.line != Some(beam.line) {
                    self.line = Some(beam.line);
                    if beam.line >= FIRST_LINE
                        && let Some(zone) = self.walk.zone
                    {
                        // The zone of the pass above is the one on screen.
                        zone_line(&mut self.view, beam.line, zone);
                    }
                }
                let Some(x) = beam.dot.checked_sub(MARIA_ACTIVE_DOT).map(usize::from) else {
                    return;
                };
                let Some(y) = beam.line.checked_sub(FIRST_LINE).map(u32::from) else {
                    return;
                };
                if x >= PICTURE || y >= self.view.frame.height {
                    return;
                }
                let colour = if !selected {
                    self.view.tia_video = true;
                    0
                } else if sample.code.blank {
                    0
                } else if hiding {
                    rgb(self.recompose(beam.line, x))
                } else {
                    rgb(sample.code.dac)
                };
                if let Some(pixel) = self.view.frame.pixels.get_mut(y as usize * PICTURE + x) {
                    *pixel = colour;
                }
            }
            _ => {}
        }
    }
}

/// Grow the outline that ends just above this line, or start one.
fn outline(outlines: &mut Vec<A7800Outline>, x: usize, line: u16, width: usize, key: u16) {
    let Some(y) = line.checked_sub(FIRST_LINE) else {
        return;
    };
    let (Ok(x), Ok(width)) = (u16::try_from(x), u16::try_from(width)) else {
        return;
    };
    if let Some(open) = outlines.iter_mut().rev().find(|open| {
        open.key == key && open.x == x && open.width == width && open.y + open.height == y
    }) {
        open.height += 1;
    } else if outlines.len() < MAX_OUTLINES {
        outlines.push(A7800Outline {
            x,
            y,
            width,
            height: 1,
            key,
        });
    }
}

fn zone_line(view: &mut A7800GraphicsView, line: u16, zone: u16) {
    if !view.zones.contains(&zone) {
        view.zones.push(zone);
    }
    outline(&mut view.zone_outlines, 0, line, PICTURE, zone);
}

/// Decode graphics or a character set the way a direct or indirect object
/// would, with the current CTRL KM bit taken as clear.
fn sheet(
    request: A7800SheetRequest,
    read: &dyn Fn(u16) -> u8,
    colour: &dyn Fn(u8) -> u32,
) -> A7800Image {
    let rows = u16::from(request.rows.clamp(1, 16));
    let wide = request.format.wide();
    let dots_per_byte: usize = if wide { 4 } else { 8 };
    let (bytes, columns, count) = if request.characters {
        (u16::from(request.width.clamp(1, 2)), 16, 256)
    } else {
        let bytes = u16::from(request.width.clamp(1, 32));
        (
            bytes,
            usize::from((32 / bytes).max(1)),
            usize::from(256 / bytes),
        )
    };
    let tile = usize::from(bytes) * dots_per_byte;
    let width = columns * tile;
    let height = count.div_ceil(columns) * usize::from(rows);
    let mut pixels = vec![colour(0); width * height];
    for index in 0..count {
        let index16 = u16::try_from(index).unwrap_or_default();
        for row in 0..rows {
            // The top row uses the highest OFFSET page.
            let page = (rows - 1 - row) << 8;
            for byte in 0..bytes {
                let address = if request.characters {
                    ((request.address & 0xff00) | index16)
                        .wrapping_add(page)
                        .wrapping_add(byte)
                } else {
                    request
                        .address
                        .wrapping_add(index16 * bytes + byte)
                        .wrapping_add(page)
                };
                let (cells, used) = byte_cells(request.palette & 7, wide, read(address));
                let x = index % columns * tile + usize::from(byte) * dots_per_byte;
                let y = index / columns * usize::from(rows) + usize::from(row);
                for (cell_at, &cell) in cells[..used].iter().enumerate() {
                    if cell.trailing_zeros() >= 2 {
                        continue;
                    }
                    for dot in 0..2 {
                        let selected = palette_index(cell, request.format.read_mode(), dot == 1);
                        let selected = if selected.trailing_zeros() >= 2 {
                            0
                        } else {
                            selected
                        };
                        pixels[y * width + x + cell_at * 2 + dot] = colour(selected);
                    }
                }
            }
        }
    }
    A7800Image {
        width: u32::try_from(width).unwrap_or_default(),
        height: u32::try_from(height).unwrap_or_default(),
        pixels,
    }
}

impl super::A7800Session {
    /// The graphics viewers at the retained cut. Observation only.
    ///
    /// # Errors
    /// Refuses debug access under an integrity claim.
    pub(super) fn a7800_graphics_view(
        &self,
        request: &A7800GraphicsRequest,
    ) -> Result<A7800GraphicsView, DebugError> {
        self.admit_debug()?;
        let region = self.region();
        let palette = self.presentation.palette;
        let rgb = |dac: u8| {
            let [red, green, blue] = palette.map_or_else(
                || display_rgb(region, dac),
                |palette| palette[usize::from(dac)],
            );
            u32::from_be_bytes([0, red, green, blue])
        };
        let maria = self.system.a7800_maria();
        let mut regs = [0; 32];
        for (register, value) in (0..).zip(regs.iter_mut()) {
            *value = maria.inspect_register(register).unwrap_or(0);
        }
        // MSTAT and WSYNC are not colours.
        regs[4] = 0;
        regs[8] = 0;
        let mut colours = [0; 32];
        for index in (0..32).filter(|&index| index == 0 || index & 3 != 0) {
            colours[index] = regs[index];
        }
        let colour = |index: u8| rgb(colours[usize::from(index)]);
        let line_ram = self.system.a7800_line_ram().to_vec();
        let line_rgb = line_ram
            .iter()
            .map(|&cell| {
                // A 160 mode cell has one index, 320 modes show the left dot.
                let index = palette_index(cell & 31, regs[CTRL] & 3, false);
                colour(if index.trailing_zeros() >= 2 {
                    0
                } else {
                    index
                })
            })
            .collect();
        let field_lines = usize::from(maria.region().field_lines());
        // Lines 16 to the last comparator row, as the stock crop shows them.
        let lines = field_lines - usize::from(FIRST_LINE) - 4;
        let capture = capture(self);
        let view = A7800GraphicsView {
            capturing: capture.is_some(),
            dropped: capture.map_or(0, Capture::dropped),
            colours,
            rgb: (0..32).map(colour).collect(),
            line_rgb,
            line_ram,
            display_bank: maria.display_bank(),
            sheet: sheet(
                request.sheet,
                &|address| {
                    if address < 0x20 {
                        0
                    } else {
                        self.system.a7800_peek(BusMaster::Maria, address)
                    }
                },
                &colour,
            ),
            ..A7800GraphicsView::default()
        };
        let mut replay = Replay {
            request,
            regs,
            wide: maria.wide_cells(),
            walk: Walk::default(),
            built: Vec::new(),
            line: None,
            view,
        };
        if let Some(capture) = capture.filter(|capture| !capture.events().is_empty()) {
            replay.view.frame = A7800Image {
                width: 320,
                height: u32::try_from(lines).unwrap_or_default(),
                pixels: vec![0; PICTURE * lines],
            };
            replay.built = vec![[0; CELLS]; field_lines + 1];
            let hiding = replay.hiding();
            for &Event(event) in capture.events() {
                replay.event(event, &rgb, hiding);
            }
            replay.end_pass();
        }
        Ok(replay.view)
    }
}

#[cfg(test)]
mod tests {
    use super::{A7800SheetRequest, outline, sheet};
    use alloc::vec::Vec;

    #[test]
    fn a_direct_sheet_reads_the_highest_offset_page_first() {
        let request = A7800SheetRequest {
            address: 0x4000,
            rows: 2,
            ..A7800SheetRequest::default()
        };
        let image = sheet(
            request,
            &|address| match address {
                // Colour 1 on the top row, colour 3 below, first pixel only.
                0x4100 => 0x40,
                0x4000 => 0xc0,
                _ => 0,
            },
            &|code: u8| u32::from(code),
        );
        let width = usize::try_from(image.width).unwrap();
        assert_eq!(image.pixels[..3], [1, 1, 0]);
        assert_eq!(image.pixels[width..width + 3], [3, 3, 0]);
    }

    #[test]
    fn outlines_merge_only_matching_adjacent_lines() {
        let mut outlines = Vec::new();
        outline(&mut outlines, 8, 16, 16, 1);
        outline(&mut outlines, 8, 17, 16, 1);
        outline(&mut outlines, 8, 19, 16, 1);
        assert_eq!(outlines.len(), 2);
        assert_eq!((outlines[0].y, outlines[0].height), (0, 2));
    }
}
