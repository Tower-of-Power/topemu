// SPDX-License-Identifier: MPL-2.0
//! Debug-only attribution uses exactly the colour surface's raster projection.
use crate::{DacProfile, DacTable, Surface};
use alloc::{sync::Arc, vec::Vec};
use top_core::av::{FieldWriter, FrameSink, PixelCode, Span};
use top_host_api::{Field, PalettePixels};

// Both MD picture modes emit the same debug attribution layout. The
// canonical Mode 4 DAC-select bit is carried only by the colour surface.
const fn identity() -> [u32; 1024] {
    let mut table = [0; 1024];
    let mut i = 0;
    let mut value = 0_u32;
    while i < table.len() {
        table[i] = value;
        value += 1;
        i += 1;
    }
    table
}
const PROFILE: DacProfile = DacProfile {
    id: "debug-palette/1",
    tables: &[DacTable {
        source: crate::MD_VIDEO,
        colour_bits: 10,
        rgb: &identity(),
    }],
};

pub(crate) struct Capture {
    pub codes: Vec<PixelCode>,
    surface: Surface,
    pub latest: Option<Arc<PalettePixels>>,
}
impl Capture {
    pub fn new() -> Self {
        Self {
            codes: Vec::new(),
            surface: Surface::md(),
            latest: None,
        }
    }
    pub fn reset(&mut self) {
        self.codes.clear();
        self.surface.clear();
        self.latest = None;
    }
    pub fn complete(
        &mut self,
        field: &Field<'_>,
        rows: (u16, u16),
        active: Option<(core::ops::Range<u16>, u16)>,
    ) {
        if !field.info.complete || self.codes.len() != field.codes.len() {
            self.latest = None;
            return;
        }
        self.surface.set_md_raster_order(rows.0, rows.1);
        self.surface.resolve(
            &Field {
                codes: &self.codes,
                ..*field
            },
            PROFILE,
        );
        self.surface.set_active_area(active);
        let frame = self.surface.frame(&field.info);
        let mut dots = Vec::with_capacity((frame.width * frame.height) as usize);
        for row in frame
            .pixels
            .chunks(frame.pitch as usize)
            .take(frame.height as usize)
        {
            dots.extend(
                row.chunks_exact(4)
                    .take(frame.width as usize)
                    .map(|p| u16::try_from(u32::from_ne_bytes(p.try_into().unwrap())).unwrap()),
            );
        }
        self.latest = Some(Arc::new(PalettePixels {
            width: frame.width,
            height: frame.height,
            field: field.info,
            dots,
        }));
    }
}

pub(crate) struct Writer<'a, 'p> {
    writer: FieldWriter<'a>,
    palette: Option<&'p mut Vec<PixelCode>>,
}
impl<'a, 'p> Writer<'a, 'p> {
    pub fn new(
        writer: FieldWriter<'a>,
        mut palette: Option<&'p mut Vec<PixelCode>>,
        clear: bool,
    ) -> Self {
        if clear && let Some(palette) = &mut palette {
            palette.clear();
        }
        Self { writer, palette }
    }
    pub fn prefix(&self) -> top_core::av::FieldPrefix {
        self.writer.prefix()
    }
    pub fn finish(self, info: top_core::av::FieldInfo) -> top_core::av::Field<'a> {
        self.writer.finish(info)
    }
}
impl FrameSink for Writer<'_, '_> {
    fn wants_palette(&self) -> bool {
        self.palette.is_some()
    }
    fn palette_span(&mut self, codes: &[PixelCode]) {
        if let Some(palette) = &mut self.palette {
            palette.extend_from_slice(codes);
        }
    }
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.writer.span(span, codes);
    }
}
