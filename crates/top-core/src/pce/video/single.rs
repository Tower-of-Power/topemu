// SPDX-License-Identifier: MPL-2.0
//! Single VDC/VCE board wiring, native video and state blocks (ADR-0033).

use top_bus::{
    av::{FrameSink, PixelCode, SourceId, Span},
    pce_observe::StorageByte,
};
use top_huc6270::{
    Access, Beam, BusTransfer, Vdc, VramGeometry,
    vce::{PALETTE_ENTRIES, Vce},
};
use top_state::{Get, MemBlock, MemClass, MemId, Pod, Put, StateError};
use top_time::PceTimebase as Grid;

use super::Port;
use crate::pce::decode::{PortRead, PortWrite};

const LINE_CLOCKS: u64 = Grid::LINE / Grid::MASTER;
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

macro_rules! image {
    ($name:ident, $chip:ty, $descriptor:literal) => {
        #[derive(Clone, Copy)]
        pub(in crate::pce) struct $name([u8; <$chip>::SCALAR_BYTES]);

        impl Default for $name {
            fn default() -> Self {
                Self([0; <$chip>::SCALAR_BYTES])
            }
        }

        impl Pod for $name {
            const WIRE_LEN: usize = <$chip>::SCALAR_BYTES;

            fn put<W: Put>(&self, w: &mut W) {
                w.put(&self.0);
            }

            fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
                self.0 = r.get()?;
                Ok(())
            }

            fn describe<W: Put>(w: &mut W) {
                w.put($descriptor);
                (Self::WIRE_LEN as u64).put(w);
            }
        }
    };
}

image!(VdcImage, Vdc, b"huc6270-v1-scalar-le;");
image!(VceImage, Vce, b"huc6260-v1-scalar-le;");

#[derive(Clone, Copy, Default, Pod)]
pub(in crate::pce) struct Saved {
    #[id(1)]
    pub clock: Clock,
    #[id(2)]
    pub vdc: VdcImage,
    #[id(3)]
    pub vce: VceImage,
}

impl Saved {
    pub fn validate(&self, next_master: u64, irq: u8) -> Result<(), StateError> {
        let invalid = |_| StateError::InvalidScalar;
        let (beam, level) = Vdc::inspect_scalar(VramGeometry::Pce, &self.vdc.0).map_err(invalid)?;
        let pos = Vce::inspect_scalar(&self.vce.0).map_err(invalid)?;
        let last = pos.next_master.saturating_sub(1);
        let external_line = last / LINE_CLOCKS;
        let preceding = external_line.checked_sub(u64::from(pos.line));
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
            || level != (irq & 2 != 0)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

pub(in crate::pce) struct Single {
    pub vdc: Vdc,
    pub vce: Vce,
    clock: Clock,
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

impl Single {
    pub fn new() -> Self {
        Self {
            vdc: Vdc::new(VramGeometry::Pce),
            vce: Vce::new(),
            clock: Clock::default(),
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
    }

    pub const fn next_edge(&self) -> u64 {
        self.clock.epoch + self.vce.next_master() * Grid::MASTER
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
        match port {
            Port::Vdc(port) | Port::St(port) => {
                PortRead::driven(self.vdc.peek_port(vdc_port(port)).to_le_bytes()[0])
            }
            Port::Vce(port) => Self::palette_read(
                port,
                self.vce.palette_address(),
                self.vce.peek(u16::from(port)),
            ),
        }
    }

    fn palette_read(port: u8, address: u16, value: u8) -> PortRead {
        if let Some(byte) = palette_byte(address, port) {
            PortRead::stored(value, byte)
        } else {
            PortRead::driven(value)
        }
    }

    pub fn read(&mut self, port: Port) -> PortRead {
        match port {
            Port::Vdc(port) | Port::St(port) => {
                let word = self
                    .vdc
                    .read(vdc_port(port))
                    .expect("board admitted VDC read");
                PortRead::driven(word.to_le_bytes()[0])
            }
            Port::Vce(port) => Self::palette_read(
                port,
                self.vce.palette_address(),
                self.vce.read(u16::from(port)),
            ),
        }
    }

    pub fn write(&mut self, port: Port, data: u8) -> PortWrite {
        match port {
            Port::Vdc(port) | Port::St(port) => {
                self.vdc
                    .write(vdc_port(port), u16::from(data))
                    .expect("board admitted VDC write");
                PortWrite::IGNORED
            }
            Port::Vce(port) => {
                let storage = palette_byte(self.vce.palette_address(), port);
                self.vce.write(u16::from(port), data);
                if let Some(byte) = storage {
                    let value = if byte.lane == 1 { data & 1 } else { data };
                    assert!(self.palette.set(byte.offset as usize, value));
                }
                PortWrite {
                    storage,
                    ..PortWrite::IGNORED
                }
            }
        }
    }

    pub fn ready(&self, port: u8, access: Access) -> bool {
        self.vdc.ready(vdc_port(port), access)
    }

    pub fn edge(
        &mut self,
        at: u64,
        sink: &mut dyn FrameSink,
        observe: bool,
    ) -> (Option<(u64, u16)>, u8) {
        let edge = self.vce.advance();
        let old_status = if observe { vdc_status(&self.vdc) } else { 0 };
        let pixel = self.vdc.clock_bus(edge.raster, observe);
        for &transfer in self.vdc.bus_transfers() {
            if transfer.write && transfer.populated {
                let block = if transfer.satb {
                    &mut self.satb
                } else {
                    &mut self.vram
                };
                assert!(block.write(
                    2 * usize::from(transfer.address),
                    &transfer.word.to_le_bytes()
                ));
            }
        }
        if let Some(dot) = pixel.and_then(|pixel| self.vce.latch_dot(pixel)) {
            if sink.wants_pixels() {
                sink.span(
                    Span {
                        raster: dot.line,
                        start: at,
                        period: u64::from(dot.period) * Grid::MASTER,
                    },
                    &[PixelCode(SourceId::PceVce.pixel_tag() | dot.code)],
                );
            }
        }
        let line =
            (edge.raster.h == 0).then_some((self.clock.field_base + edge.field, edge.raster.line));
        let status = if observe {
            vdc_status(&self.vdc) & !old_status
        } else {
            0
        };
        (line, status)
    }

    pub fn transfers(&self) -> &[BusTransfer] {
        self.vdc.bus_transfers()
    }

    pub fn beam(&self) -> Beam {
        self.vdc.beam()
    }

    pub fn blocks(&self, mut f: impl FnMut(&MemBlock)) {
        for block in [&self.palette, &self.vram, &self.satb] {
            f(block);
        }
    }

    pub fn blocks_mut(&mut self, mut f: impl FnMut(&mut MemBlock)) {
        for block in [&mut self.palette, &mut self.vram, &mut self.satb] {
            f(block);
        }
    }

    pub fn save(&self) -> Saved {
        let mut saved = Saved {
            clock: self.clock,
            ..Saved::default()
        };
        self.vdc
            .encode_scalar(&mut saved.vdc.0)
            .expect("fixed VDC scalar layout");
        self.vce
            .encode_scalar(&mut saved.vce.0)
            .expect("fixed VCE scalar layout");
        saved
    }

    pub fn load(&mut self, saved: &Saved) {
        self.clock = saved.clock;
        self.vdc
            .restore_scalar(&saved.vdc.0)
            .expect("validated VDC scalar");
        self.vce
            .restore_scalar(&saved.vce.0)
            .expect("validated VCE scalar");
        self.vdc
            .restore_le_block(Vdc::VRAM_BLOCK, self.vram.bytes())
            .expect("fixed VRAM block");
        self.vdc
            .restore_le_block(Vdc::SATB_BLOCK, self.satb.bytes())
            .expect("fixed SATB block");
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
    }
}

const fn vdc_port(port: u8) -> top_huc6270::Port {
    top_huc6270::Port::byte(port as u16)
}

fn vdc_status(vdc: &Vdc) -> u8 {
    vdc.peek_port(top_huc6270::Port::ControlLow).to_le_bytes()[0] & 0x3f
}
