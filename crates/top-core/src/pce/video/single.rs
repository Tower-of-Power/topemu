// SPDX-License-Identifier: MPL-2.0
//! Shared VDC/VCE board wiring, native video and state blocks (ADR-0033).

use top_bus::{
    av::{FrameSink, PixelCode, SourceId, Span},
    pce_observe::StorageByte,
};
use top_huc6270::{
    Access, Layer, Pixel, RasterTick, Vdc, VramGeometry,
    vce::{PALETTE_ENTRIES, Vce},
    vpc::Vpc,
};
use top_state::{Get, MemBlock, MemClass, MemId, Pod, Put, StateError};
use top_time::PceTimebase as Grid;

use super::{
    Port,
    supergrafx::{SavedSecondary, Secondary},
};
use crate::pce::decode::{PortRead, PortWrite};

const LINE_CLOCKS: u64 = Grid::LINE / Grid::MASTER;
/// Dots clocked together at most.
const DOT_RUN: usize = 256;
const _: () = assert!(LINE_CLOCKS == top_huc6270::vce::MASTER_CLOCKS_PER_LINE as u64);

pub(in crate::pce) const VDC_PATH: [u8; 4] = *b"VDC0";
pub(in crate::pce) const VCE_PATH: [u8; 4] = *b"VCE0";
pub(in crate::pce) const VRAM: MemId = MemId {
    path: VDC_PATH,
    key: 1,
};
pub(in crate::pce) const SATB: MemId = MemId {
    path: VDC_PATH,
    key: 2,
};
pub(in crate::pce) const PALETTE: MemId = MemId {
    path: VCE_PATH,
    key: 1,
};

#[derive(Clone, Copy, Default)]
pub(in crate::pce) struct Clock {
    epoch: u64,
    field_base: u64,
}

impl Pod for Clock {
    const WIRE_LEN: usize = 16;

    fn put<W: Put>(&self, w: &mut W) {
        self.epoch.put(w);
        self.field_base.put(w);
    }

    fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        self.epoch.get(r)?;
        self.field_base.get(r)
    }

    fn describe<W: Put>(w: &mut W) {
        w.put(b"pce-clock-v2;u64;u64;");
    }
}

pub(in crate::pce) type VdcImage = [u8; Vdc::SCALAR_BYTES];

#[derive(Clone, Copy)]
pub(in crate::pce) struct VceImage([u8; Vce::SCALAR_BYTES]);

impl Default for VceImage {
    fn default() -> Self {
        Self([0; Vce::SCALAR_BYTES])
    }
}

impl Pod for VceImage {
    const WIRE_LEN: usize = Vce::SCALAR_BYTES;

    fn put<W: Put>(&self, w: &mut W) {
        w.put(&self.0);
    }

    fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        self.0 = r.get()?;
        Ok(())
    }

    fn describe<W: Put>(w: &mut W) {
        w.put(b"huc6260-v1-scalar-le;");
        (Self::WIRE_LEN as u64).put(w);
    }
}

#[derive(Clone, Copy, Pod)]
pub(in crate::pce) struct Saved {
    #[id(1)]
    pub clock: Clock,
    #[id(2)]
    pub vdc: VdcImage,
    #[id(3)]
    pub vce: VceImage,
}

impl Default for Saved {
    fn default() -> Self {
        Self {
            clock: Clock::default(),
            vdc: [0; Vdc::SCALAR_BYTES],
            vce: VceImage::default(),
        }
    }
}

impl Saved {
    pub fn validate(
        &self,
        next_master: u64,
        irq: u8,
        secondary: Option<&SavedSecondary>,
    ) -> Result<(), StateError> {
        let invalid = |_| StateError::InvalidScalar;
        let (beam, level) = Vdc::inspect_scalar(VramGeometry::Pce, &self.vdc).map_err(invalid)?;
        let pos = Vce::inspect_scalar(&self.vce.0).map_err(invalid)?;
        let last = pos.next_master.saturating_sub(1);
        let external_line = last / LINE_CLOCKS;
        let preceding = external_line.checked_sub(u64::from(pos.line));
        let second_irq = secondary
            .map(|second| second.validate(beam))
            .transpose()?
            .unwrap_or(false);
        if last % LINE_CLOCKS != u64::from(pos.h)
            || preceding.is_none_or(|lines| {
                !(pos.field.saturating_mul(262)..=pos.field.saturating_mul(263)).contains(&lines)
            })
            || (next_master == 0) != (pos.next_master == 0)
            || self.clock.epoch % Grid::MASTER != 0
            || self
                .clock
                .epoch
                .checked_add(pos.next_master.saturating_mul(Grid::MASTER))
                != Some(next_master)
            || self
                .clock
                .field_base
                .checked_add(pos.field)
                .is_none_or(|field| field > next_master / Grid::MASTER)
            || pos.pending_dot
            || pos.next_master.checked_sub(1) != beam.master
            || pos.h != beam.h
            || pos.line != beam.line
            || (level || second_irq) != (irq & 2 != 0)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

pub(in crate::pce) struct Fitted {
    pub vdc: Vdc,
    pub vce: Vce,
    pub secondary: Option<Secondary>,
    clock: Clock,
    /// Derived: the next edge on which a chip does more than count.
    active: u64,
    /// Derived: no edge before this one moves the interrupt pin.
    horizon: u64,
    // The chip owns the word memories. Mirror write effects into the
    // little-endian page-stamped blocks used by the board state service.
    vram: MemBlock,
    satb: MemBlock,
    palette: MemBlock,
}

fn palette_byte(word: u16, port: u8) -> Option<StorageByte> {
    (4..=5).contains(&port).then(|| {
        let lane = port - 4;
        StorageByte {
            id: PALETTE,
            offset: u32::from(word) * 2 + u32::from(lane),
            lane,
        }
    })
}

impl Fitted {
    pub fn new(supergrafx: bool) -> Self {
        Self {
            vdc: Vdc::new(VramGeometry::Pce),
            vce: Vce::new(),
            secondary: supergrafx.then(Secondary::new),
            clock: Clock::default(),
            active: 0,
            horizon: 0,
            vram: MemBlock::new(VRAM, MemClass::Volatile, 2 * top_huc6270::PCE_VRAM_WORDS),
            satb: MemBlock::new(SATB, MemClass::Volatile, 2 * top_huc6270::SATB_WORDS),
            palette: MemBlock::new(PALETTE, MemClass::Volatile, 2 * PALETTE_ENTRIES),
        }
    }

    pub fn reset(&mut self, at: u64) {
        let pos = self.vce.position();
        self.clock.field_base += pos.field + u64::from(pos.next_master != 0);
        self.clock.epoch = at;
        self.vdc.reset();
        self.vce.reset();
        if let Some(second) = &mut self.secondary {
            second.vdc.reset();
            second.vpc = Vpc::default();
        }
        self.schedule();
    }

    fn schedule(&mut self) {
        let master = self
            .vdcs()
            .into_iter()
            .flatten()
            .map(Vdc::next_work)
            .fold(self.vce.next_active(), u64::min)
            .max(self.vce.next_master());
        self.active = self.clock.epoch + master * Grid::MASTER;
        let interrupt = self
            .vdcs()
            .into_iter()
            .flatten()
            .map(Vdc::next_interrupt)
            .fold(self.vce.next_line(), u64::min)
            .max(master);
        self.horizon = self.clock.epoch + interrupt * Grid::MASTER;
    }

    /// The next edge that starts a line or can move the interrupt pin. With
    /// no port access, an unobserved run can put off the edges before it.
    pub const fn horizon(&self) -> u64 {
        self.horizon
    }

    /// Clock the edges before `cut` that an unobserved run has put off.
    pub fn sync(&mut self, cut: u64, sink: &mut dyn FrameSink) {
        while self.active < cut {
            if !self.clock_dots(cut, sink) {
                self.edge(self.active, sink, false, None);
            }
        }
        self.catch_up(cut);
    }

    /// Clock a run of dots with no other video work, as many as fit.
    fn clock_dots(&mut self, cut: u64, sink: &mut dyn FrameSink) -> bool {
        let limit = (cut - self.clock.epoch).div_ceil(Grid::MASTER);
        let Some((first, count)) = self.vce.dot_run(limit) else {
            return false;
        };
        let until = self
            .vdcs()
            .into_iter()
            .flatten()
            .map(|vdc| vdc.dots_until(first))
            .fold(u64::MAX, u64::min);
        let quiet = until
            .saturating_sub(first.master)
            .div_ceil(u64::from(first.divider));
        let count = usize::from(count)
            .min(DOT_RUN)
            .min(usize::try_from(quiet).unwrap_or(DOT_RUN));
        if count == 0 {
            return false;
        }
        let mut pixels = [Pixel::BORDER; DOT_RUN];
        let pixels = &mut pixels[..count];
        self.vdc.clock_dots(first, pixels);
        if let Some(second) = &mut self.secondary {
            let mut others = [Pixel::BORDER; DOT_RUN];
            let others = &mut others[..count];
            second.vdc.clock_dots(first, others);
            for (pixel, other) in pixels.iter_mut().zip(others) {
                *pixel = second.vpc.clock_dot(*pixel, *other);
            }
        }
        let mut codes = [PixelCode(0); DOT_RUN];
        let mut slots = codes.iter_mut();
        self.vce.latch_dots(first, pixels, |code| {
            if let Some(slot) = slots.next() {
                *slot = PixelCode(SourceId::PceVce.pixel_tag() | code);
            }
        });
        if sink.wants_pixels() {
            let span = Span {
                raster: first.line,
                start: self.clock.epoch + first.master * Grid::MASTER,
                period: u64::from(first.divider) * Grid::MASTER,
            };
            sink.span(span, &codes[..count]);
        }
        self.schedule();
        true
    }

    /// The next edge that starts a line or a dot, or on which a VDC has work.
    /// The edges before it change nothing but the raster position.
    pub const fn next_active(&self) -> u64 {
        self.active
    }

    /// Take the idle edges before `cut`.
    fn catch_up(&mut self, cut: u64) {
        let cut = cut.min(self.active);
        let Some(gap) = cut.checked_sub(self.next_edge()).filter(|&gap| gap != 0) else {
            return;
        };
        let edges = u16::try_from(gap.div_ceil(Grid::MASTER)).expect("idle edges within a line");
        self.vce.skip(edges);
        let divider = self.vce.divider();
        self.vdc.skip(edges, divider);
        if let Some(second) = &mut self.secondary {
            second.vdc.skip(edges, divider);
        }
    }

    /// Whether the last reset started the raster at this cut.
    pub const fn restarted_at(&self, cut: u64) -> bool {
        self.clock.epoch == cut
    }

    pub const fn next_edge(&self) -> u64 {
        self.clock.epoch + self.vce.next_master() * Grid::MASTER
    }

    pub fn active_picture(&self, at: u64) -> bool {
        let Some(master) = at
            .checked_sub(self.clock.epoch)
            .map(|local| local / Grid::MASTER)
        else {
            return false;
        };
        self.vce.held_dot().is_some_and(|dot| {
            dot.active() && (dot.master..dot.master + u64::from(dot.period)).contains(&master)
        }) && self
            .vdcs()
            .into_iter()
            .flatten()
            .any(|vdc| vdc.beam().picture_x.is_some())
    }

    pub fn field(&self) -> (u64, u64, u64) {
        let pos = self.vce.position();
        let line = u64::from(pos.line);
        let last = pos.next_master.saturating_sub(1);
        let start =
            self.clock.epoch + (last - u64::from(pos.h) - line * LINE_CLOCKS) * Grid::MASTER;
        let end = start + u64::from(pos.frame_lines.max(pos.line + 1)) * Grid::LINE;
        (self.clock.field_base + pos.field, start, end)
    }

    pub fn peek(&self, port: Port) -> PortRead {
        if let Port::Vce(port) = port {
            return Self::palette_read(
                port,
                self.vce.palette_address(),
                self.vce.peek(u16::from(port)),
            );
        }
        if let Some((chip, lane)) = self.route(port) {
            return PortRead::driven(
                self.vdcs()[chip]
                    .map_or(0xff, |vdc| vdc.peek_port(vdc_port(lane)).to_le_bytes()[0]),
            );
        }
        if let (Some(second), Port::Vdc(offset @ 8..=15)) = (&self.secondary, port) {
            return PortRead::driven(second.vpc.read(offset));
        }
        PortRead::driven(0xff)
    }

    fn route(&self, port: Port) -> Option<(usize, u8)> {
        match (port, &self.secondary) {
            (Port::St(lane), second) => Some((
                usize::from(second.as_ref().is_some_and(|s| s.vpc.st_target())),
                lane,
            )),
            (Port::Vdc(offset), None) | (Port::Vdc(offset @ 0..=7), Some(_)) => {
                Some((0, offset & 3))
            }
            (Port::Vdc(offset @ 16..=23), Some(_)) => Some((1, offset & 3)),
            _ => None,
        }
    }

    pub fn vdcs(&self) -> [Option<&Vdc>; 2] {
        [
            Some(&self.vdc),
            self.secondary.as_ref().map(|second| &second.vdc),
        ]
    }

    fn routed_mut(&mut self, port: Port) -> Option<(&mut Vdc, u8)> {
        let (chip, lane) = self.route(port)?;
        let vdc = if chip == 0 {
            &mut self.vdc
        } else {
            &mut self.secondary.as_mut()?.vdc
        };
        Some((vdc, lane))
    }

    fn palette_read(port: u8, address: u16, value: u8) -> PortRead {
        if let Some(byte) = palette_byte(address, port) {
            PortRead::stored(value, byte)
        } else {
            PortRead::driven(value)
        }
    }

    /// Read after the video edge at `at`, if there is one.
    pub fn read(&mut self, port: Port, at: u64) -> PortRead {
        self.catch_up(at + 1);
        let read = self.read_port(port);
        self.schedule();
        read
    }

    fn read_port(&mut self, port: Port) -> PortRead {
        if let Port::Vce(port) = port {
            return Self::palette_read(
                port,
                self.vce.palette_address(),
                self.vce.read(u16::from(port)),
            );
        }
        if let Some((vdc, lane)) = self.routed_mut(port) {
            let word = vdc.read(vdc_port(lane)).expect("board admitted VDC read");
            return PortRead::driven(word.to_le_bytes()[0]);
        }
        self.peek(port)
    }

    /// Write after the video edge at `at`, if there is one.
    pub fn write(&mut self, port: Port, data: u8, at: u64) -> PortWrite {
        self.catch_up(at + 1);
        let write = self.write_port(port, data);
        self.schedule();
        write
    }

    fn write_port(&mut self, port: Port, data: u8) -> PortWrite {
        if let Port::Vce(port) = port {
            let storage = palette_byte(self.vce.palette_address(), port);
            self.vce.write(u16::from(port), data);
            if let Some(byte) = storage {
                let value = if byte.lane == 1 { data & 1 } else { data };
                assert!(self.palette.set(byte.offset as usize, value));
            }
            return PortWrite {
                storage,
                ..PortWrite::IGNORED
            };
        }
        if let Some((vdc, lane)) = self.routed_mut(port) {
            vdc.write(vdc_port(lane), u16::from(data))
                .expect("board admitted VDC write");
        } else if let (Some(second), Port::Vdc(offset @ 8..=15)) = (&mut self.secondary, port) {
            second.vpc.write(offset, data);
        }
        PortWrite::IGNORED
    }

    pub fn ready(&self, port: Port, access: Access) -> bool {
        self.route(port).is_none_or(|(chip, lane)| {
            self.vdcs()[chip].is_none_or(|vdc| vdc.ready(vdc_port(lane), access))
        })
    }

    pub fn edge(
        &mut self,
        at: u64,
        sink: &mut dyn FrameSink,
        observe: bool,
        pac: Option<&mut crate::pce::ld::Pac>,
    ) -> (Option<(u64, u16)>, [u8; 2]) {
        self.catch_up(at);
        let edge = self.vce.advance();
        let (mut pixel, primary_status) = clock_vdc(
            &mut self.vdc,
            &mut self.vram,
            &mut self.satb,
            edge.raster,
            observe,
        );
        let mut secondary_status = 0;
        if let Some(second) = &mut self.secondary {
            let (other, status) = clock_vdc(
                &mut second.vdc,
                &mut second.vram,
                &mut second.satb,
                edge.raster,
                observe,
            );
            if edge.raster.h == 0 {
                second.vpc.start_line();
            }
            pixel = pixel
                .zip(other)
                .map(|(first, second_pixel)| second.vpc.clock_dot(first, second_pixel));
            secondary_status = status;
        }
        let ld = pac.is_some();
        if let Some(pac) = pac.filter(|_| edge.raster.h == 0) {
            let mix = pac.line(edge.raster.line);
            if sink.wants_pixels() {
                sink.pce_ld_line(edge.raster.line, mix);
            }
        }
        if let Some(pixel) = pixel
            && let Some(dot) = self.vce.latch_dot(pixel)
            && sink.wants_pixels()
        {
            let span = Span {
                raster: dot.line,
                start: at,
                period: u64::from(dot.period) * Grid::MASTER,
            };
            let code = PixelCode(SourceId::PceVce.pixel_tag() | dot.code);
            if ld {
                let class = match pixel.layer() {
                    Layer::Sprite { .. } => 0,
                    Layer::Background => 1,
                    Layer::Backdrop | Layer::Disabled => 2,
                    Layer::Blank | Layer::Border => 3,
                };
                let overlay = if self.vdc.burst() {
                    PixelCode(SourceId::PceVce.pixel_tag() | self.vce.resolve(0, Layer::Backdrop))
                } else {
                    code
                };
                sink.pce_ld_dot(class, overlay, span, code);
            } else {
                sink.span(span, &[code]);
            }
        }
        self.schedule();
        let line =
            (edge.raster.h == 0).then_some((self.clock.field_base + edge.field, edge.raster.line));
        (line, [primary_status, secondary_status])
    }

    pub fn blocks(&self, mut f: impl FnMut(&MemBlock)) {
        for block in [&self.palette, &self.vram, &self.satb] {
            f(block);
        }
        if let Some(second) = &self.secondary {
            f(&second.vram);
            f(&second.satb);
        }
    }

    pub fn blocks_mut(&mut self, mut f: impl FnMut(&mut MemBlock)) {
        for block in [&mut self.palette, &mut self.vram, &mut self.satb] {
            f(block);
        }
        if let Some(second) = &mut self.secondary {
            f(&mut second.vram);
            f(&mut second.satb);
        }
    }

    pub fn save(&self) -> Saved {
        let mut saved = Saved {
            clock: self.clock,
            ..Saved::default()
        };
        self.vdc
            .encode_scalar(&mut saved.vdc)
            .expect("fixed VDC scalar layout");
        self.vce
            .encode_scalar(&mut saved.vce.0)
            .expect("fixed VCE scalar layout");
        saved
    }

    pub fn load(&mut self, saved: &Saved) {
        self.clock = saved.clock;
        restore_vdc(&mut self.vdc, &saved.vdc, &self.vram, &self.satb);
        self.vce
            .restore_scalar(&saved.vce.0)
            .expect("validated VCE scalar");
        let palette = core::array::from_fn::<_, PALETTE_ENTRIES, _>(|i| {
            let offset = i * 2;
            u16::from_le_bytes([
                self.palette.bytes()[offset],
                self.palette.bytes()[offset + 1],
            ])
        });
        self.vce
            .restore_block(Vce::PALETTE_BLOCK, &palette)
            .expect("validated palette block");
        self.schedule();
    }
}

const fn vdc_port(port: u8) -> top_huc6270::Port {
    top_huc6270::Port::byte(port as u16)
}

fn vdc_status(vdc: &Vdc) -> u8 {
    vdc.peek_port(top_huc6270::Port::ControlLow).to_le_bytes()[0] & 0x3f
}

pub(super) fn restore_vdc(vdc: &mut Vdc, image: &VdcImage, vram: &MemBlock, satb: &MemBlock) {
    vdc.restore_scalar(image).expect("validated VDC scalar");
    vdc.restore_le_block(Vdc::VRAM_BLOCK, vram.bytes())
        .expect("fixed VRAM block");
    vdc.restore_le_block(Vdc::SATB_BLOCK, satb.bytes())
        .expect("fixed SATB block");
}

fn clock_vdc(
    vdc: &mut Vdc,
    vram: &mut MemBlock,
    satb: &mut MemBlock,
    tick: RasterTick,
    observe: bool,
) -> (Option<Pixel>, u8) {
    let old_status = if observe { vdc_status(vdc) } else { 0 };
    let pixel = vdc.clock_bus(tick, observe);
    for &transfer in vdc.bus_transfers() {
        if transfer.write && transfer.populated {
            let block = if transfer.satb {
                &mut *satb
            } else {
                &mut *vram
            };
            assert!(block.write(
                2 * usize::from(transfer.address),
                &transfer.word.to_le_bytes()
            ));
        }
    }
    let status = if observe {
        vdc_status(vdc) & !old_status
    } else {
        0
    };
    (pixel, status)
}
