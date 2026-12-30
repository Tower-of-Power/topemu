// SPDX-License-Identifier: MPL-2.0
//! Paired ports, packet sequencing and continuously sampled display (reference 3).
use crate::{
    high, low, merge,
    raster::{Geometry, Raster},
    signed,
    waveram::{Wave, compact, expanded},
};
use top_state::Pod;

const MODE: usize = 0x80 / 2;
const DATA: usize = 0xb0 / 2;
const ADDRESS: usize = 0xb4 / 2;
const ACCESS: usize = 0xb6 / 2;
const HORIZONTAL: usize = 0xc6 / 2;
const VERTICAL: usize = 0xc8 / 2;
const TOTAL: usize = 0xca / 2;
const CAPACITY: u8 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dot {
    pub x: u16,
    pub y: u16,
    pub colour: Option<u16>,
    pub field_end: bool,
}

/// Wave 2 treats a graphics fault as sticky until graphics reset or
/// checkpoint restore. Reading status does not resume command execution.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum Fault {
    #[default]
    None = 0,
    UnknownPacket = 1,
    ShortPrimitive = 2,
    UnknownPointer = 3,
    TruncatedModel = 4,
    UnsupportedTexture = 5,
    UnsupportedBlend = 6,
    UnsupportedDraw = 7,
    Overrun = 8,
}

#[derive(Clone, Copy, Pod)]
pub(crate) struct VideoState {
    #[id(1)]
    regs: [u32; 512],
    #[id(2)]
    queue: [u32; 16],
    #[id(3)]
    head: u8,
    #[id(4)]
    count: u8,
    #[id(5)]
    packet: [u32; 14],
    #[id(6)]
    used: u8,
    #[id(7)]
    object: u32,
    #[id(8)]
    palette: u32,
    #[id(9)]
    cursor: u32,
    #[id(10)]
    remaining: u16,
    #[id(11)]
    descriptor: u32,
    #[id(12)]
    geometry: Geometry,
    #[id(13)]
    job: Raster,
    #[id(14)]
    fault: Fault,
    #[id(15)]
    beam: [u16; 2],
    #[id(16)]
    divider: u8,
    #[id(17)]
    pub pulse: u8,
    #[id(18)]
    staged: [Option<u16>; 512],
}

impl VideoState {
    pub fn overrun(&mut self) {
        self.fault = Fault::Overrun;
    }
    fn new() -> Self {
        let mut regs = [0; 512];
        regs[HORIZONTAL] = (529 << 16) | 127;
        regs[VERTICAL] = (256 << 16) | 255;
        regs[TOTAL] = 278 << 16;
        Self {
            regs,
            queue: [0; 16],
            head: 0,
            count: 0,
            packet: [0; 14],
            used: 0,
            object: 0,
            palette: 0,
            cursor: 0,
            remaining: 0,
            descriptor: 0,
            geometry: Geometry::default(),
            job: Raster::default(),
            fault: Fault::None,
            beam: [0; 2],
            divider: 0,
            pulse: 0,
            staged: [None; 512],
        }
    }

    pub fn valid(&self) -> bool {
        self.head < CAPACITY
            && self.count <= CAPACITY
            && self.remaining <= 256
            && self.cursor < 0x10_0000
            && self.divider < 8
            && self.pulse <= 2
            && self.job.valid()
            && self.used <= 14
            && (self.fault != Fault::None
                || (self.used < packet_words(self.packet[0], self.remaining != 0)
                    && (self.remaining == 0 || self.used & 1 == 0)))
    }

    fn extent(&self) -> [u16; 2] {
        let horizontal = self.regs[HORIZONTAL];
        [
            high(horizontal)
                .saturating_sub(2)
                .saturating_sub(low(horizontal)),
            low(self.regs[VERTICAL]).saturating_add(1),
        ]
    }

    fn empty(&self) -> bool {
        self.count == 0 && (self.used == 0 || self.remaining != 0)
    }
}

fn packet_words(header: u32, model: bool) -> u8 {
    let op = header >> 24;
    let quad = matches!(op, 0x25 | 0x28 | 0x30);
    if model {
        return if quad { 14 } else { 2 };
    }
    match op {
        0 if header == 0 => 1,
        0 | 1 | 0x18 | 0x23 | 0x2e => 2,
        0x67 => 3,
        0x1c | 0x1e => {
            if low(header) == 0x7fff {
                13
            } else {
                8
            }
        }
        _ if quad => {
            if header & 0x80_8000 == 0 {
                4
            } else {
                10
            }
        }
        _ => 1,
    }
}

pub struct Zeus1 {
    pub(crate) s: VideoState,
    pub(crate) wave: Wave,
}

impl Default for Zeus1 {
    fn default() -> Self {
        Self {
            s: VideoState::new(),
            wave: Wave::new(),
        }
    }
}

impl Zeus1 {
    #[must_use]
    pub const fn fault(&self) -> Fault {
        self.s.fault
    }
    #[must_use]
    pub fn packet(&self) -> &[u32] {
        &self.s.packet[..usize::from(self.s.used)]
    }
    #[must_use]
    pub const fn occupancy(&self) -> u8 {
        self.s.count
    }
    #[must_use]
    pub const fn list_position(&self) -> (u32, u16) {
        (self.s.cursor, self.s.remaining)
    }
    /// Light vector and candidate packed vertex normals (U-6352).
    #[must_use]
    pub const fn lighting(&self) -> ([i16; 3], [u32; 4]) {
        (self.s.geometry.light, self.s.geometry.normals)
    }
    #[must_use]
    pub const fn beam(&self) -> [u16; 2] {
        self.s.beam
    }
    #[must_use]
    pub fn extent(&self) -> [u16; 2] {
        self.s.extent()
    }
    #[must_use]
    pub fn busy(&self) -> bool {
        !self.s.empty() || self.s.remaining != 0 || self.s.job.active || self.s.fault != Fault::None
    }
    #[must_use]
    pub fn interrupts(&self) -> u8 {
        let empty = self.s.empty() && self.s.regs[MODE] & 0x0200_0000 != 0;
        u8::from(self.s.pulse != 0) | (u8::from(empty) << 2)
    }
    #[must_use]
    pub fn pixel(&self, base: u32, x: u16, y: u16) -> [u16; 2] {
        self.wave.pixel(expanded(base), x, y)
    }
    #[must_use]
    pub fn read(&self, offset: u16) -> u32 {
        let index = usize::from(offset & 0x3ff) / 2;
        let [x, y] = self.s.beam;
        let value = match index * 2 {
            0xf0 => u32::from(x),
            0xf2 => u32::from(y),
            0xf4 => 6 | (u32::from(y >= self.s.extent()[1]) << 11),
            0xf6 => 0x9600 | u32::from(self.s.count == CAPACITY) | (u32::from(self.busy()) << 3),
            _ => self.s.regs[index],
        };
        if offset & 1 != 0 {
            self.s.staged[index].map_or(value >> 16, u32::from)
        } else if self.s.regs[MODE] & 0x2_0000 == 0 {
            value & 0xffff
        } else {
            value
        }
    }

    pub(crate) fn ready(&self, offset: u16) -> bool {
        match offset & 0x3ff {
            0xe0 => self.s.count < CAPACITY,
            0x60 => !self.s.job.active,
            _ => true,
        }
    }

    /// Returns false on backpressure, without changing either staging half.
    #[must_use]
    pub fn write(&mut self, offset: u16, value: u32, mask: u32) -> bool {
        if !self.ready(offset) {
            return false;
        }
        self.port(
            offset & 0x3ff,
            value,
            mask,
            self.s.regs[MODE] & 0x2_0000 != 0,
        );
        true
    }

    fn port(&mut self, offset: u16, value: u32, mask: u32, wide: bool) {
        let index = usize::from(offset) / 2;
        let target = &mut self.s.regs[index];
        if offset & 1 != 0 {
            if !wide && low(mask) != 0 {
                let previous = self.s.staged[index].unwrap_or_else(|| high(*target));
                self.s.staged[index] = Some(low(merge(u32::from(previous), value, mask)));
            }
            return;
        }
        let strobes = if wide { mask } else { mask & 0xffff };
        if strobes == 0 {
            return;
        }
        if let Some(upper) = self.s.staged[index].take() {
            if !wide {
                *target = (u32::from(upper) << 16) | (*target & 0xffff);
            }
        }
        *target = merge(*target, value, strobes);
        let word = *target;
        match index * 2 {
            0x52 => self.s.regs[DATA + 1] = word,
            0x60 if word & 1 != 0 => self.screen(),
            0x70 | 0x72 | 0x74 => {
                self.s.geometry.translation[index - 0x38] = i32::from(signed(word)) << 16;
            }
            0xb0 | 0xb2 | 0xb4 => self.memory(index),
            0xe0 => {
                let tail = (self.s.head + self.s.count) % CAPACITY;
                self.s.queue[usize::from(tail)] = word;
                self.s.count += 1;
            }
            _ => {}
        }
    }

    fn memory(&mut self, index: usize) {
        let regs = &mut self.s.regs;
        let control = regs[ACCESS];
        let bank = usize::from(control & 0x8000_0000 != 0);
        let block = expanded(regs[ADDRESS]);
        if index == ADDRESS {
            if control & 0x1_0000 != 0 {
                [regs[DATA], regs[DATA + 1]] = self.wave.block(bank, block);
            }
        } else if index == DATA + usize::from(control & 0x0200_0000 != 0) {
            self.wave
                .write(bank, block, [regs[DATA], regs[DATA + 1]], control >> 20);
            if control & 0x2_0000 != 0 {
                regs[ADDRESS] = regs[ADDRESS].wrapping_add(1);
            }
        }
    }

    fn setup(&mut self) {
        let regs = &self.s.regs;
        let limit = self.s.extent();
        let job = &mut self.s.job;
        *job = Raster::default();
        job.limit = limit;
        job.base = low(regs[0x42]) & 0x1ff;
        job.colour = low(regs[0]) & 0x7fff;
        job.mode = low(regs[2]);
        job.bias = signed(regs[0x3f] >> 16);
        job.weights = low(regs[0x27]);
        job.blend = regs[0x2e];
        job.palette = self.s.palette;
    }

    fn screen(&mut self) {
        if self.s.regs[MODE] & 0xff_ffff != 0x22_fcff {
            self.s.fault = Fault::UnsupportedDraw;
            return;
        }
        self.setup();
        let points = core::array::from_fn(|i| self.s.regs[4 + i]);
        self.s.job.screen(points);
    }

    fn primitive(&mut self, model: bool) {
        if self.s.used < 10 {
            self.s.fault = Fault::ShortPrimitive;
            return;
        }
        self.setup();
        let job = &mut self.s.job;
        job.texture = if model {
            self.s.descriptor
        } else {
            (self.s.regs[3] << 16) | (self.s.regs[0] >> 16)
        };
        job.control = self.s.packet[if model { 1 } else { 9 }];
        if job.control & 0xc_0000 != 0xc_0000
            && (job.control & 0x0100_0000 == 0 || !matches!((job.texture >> 16) & 0x3, 1 | 2))
        {
            self.s.fault = Fault::UnsupportedTexture;
            return;
        }
        if !matches!(
            job.blend,
            0 | 0x4800
                | 0x4b23_cb00
                | 0x4b23_dd00
                | 0xdd23_dd00
                | 0x40b6_8800
                | 0xc9b7_8800
                | 0x4093_c800
        ) {
            self.s.fault = Fault::UnsupportedBlend;
            return;
        }
        if model {
            self.s
                .geometry
                .normals
                .copy_from_slice(&self.s.packet[10..14]);
        }
        self.s
            .geometry
            .project(&self.s.packet[..usize::from(self.s.used)], job);
    }

    fn begin_list(&mut self) {
        let pointer = core::mem::take(&mut self.s.object);
        if pointer != 0 {
            self.s.cursor = u32::try_from(compact(pointer)).unwrap_or_default();
            self.s.remaining = u16::from(pointer.to_be_bytes()[0]) + 1;
        }
    }

    fn execute(&mut self, model: bool) {
        let header = self.s.packet[0];
        let next = self.s.packet[1];
        let op = header >> 24;
        match (model, op) {
            (false, 0) if header == 0 => {}
            (false, 0 | 1) | (true, 0x0c) => match header & 0xff_ffff {
                0x8000 | 0x1_8000 => self.s.object = next,
                0xc040 => self.s.palette = next,
                _ => self.s.fault = Fault::UnknownPointer,
            },
            (false, 0x13 | 0x67) => {
                self.s.descriptor = if op == 0x67 {
                    self.s.object = next;
                    self.s.packet[2]
                } else {
                    self.s.regs[3] << 16
                };
                self.begin_list();
            }
            (true, 0x08) => {
                self.s.remaining = 0;
                self.s.object = 0;
            }
            (_, 0x17) | (false, 0x18) | (true, 0x19) => {
                let offset = high(header) & 0x7f;
                self.port(
                    offset,
                    if op == 0x17 { header } else { next },
                    u32::MAX,
                    op != 0x17,
                );
                if model && offset == 6 {
                    self.s.descriptor = (self.s.descriptor & 0xffff) | (self.s.regs[3] << 16);
                }
            }
            (false, 0x1a | 0x1b) => {} // Earlier work is already drained.
            (false, 0x1c | 0x1e) => self
                .s
                .geometry
                .transform(&self.s.packet[..usize::from(self.s.used)]),
            (false, 0x23 | 0x2e) => {
                self.s.geometry.light = [signed(next), signed(next >> 16), signed(header)];
            }
            (_, 0x25 | 0x28 | 0x30) => self.primitive(model),
            _ => self.s.fault = Fault::UnknownPacket,
        }
    }

    fn engine(&mut self) {
        if self.s.fault != Fault::None {
            return;
        }
        if self.s.job.active {
            self.s.job.step(&mut self.wave);
            return;
        }
        let model = self.s.remaining != 0;
        let at = usize::from(self.s.used);
        if model {
            let pair = self.wave.block(0, self.s.cursor as usize);
            self.s.packet[at..at + 2].copy_from_slice(&pair);
            self.s.cursor = (self.s.cursor + 1) & 0xf_ffff;
            self.s.remaining -= 1;
            self.s.used += 2;
        } else if self.s.count != 0 {
            self.s.packet[at] = self.s.queue[usize::from(self.s.head)];
            self.s.head = (self.s.head + 1) % CAPACITY;
            self.s.count -= 1;
            self.s.used += 1;
        } else {
            return;
        }
        if self.s.used == packet_words(self.s.packet[0], model) {
            self.execute(model);
            if self.s.fault == Fault::None {
                self.s.used = 0;
            }
        }
        if model && self.s.remaining == 0 && self.s.fault == Fault::None {
            self.begin_list();
            if self.s.remaining == 0 && self.s.used != 0 {
                self.s.fault = Fault::TruncatedModel;
            }
        }
    }

    /// One reference edge. Dot samples observe the current display base.
    pub fn clock(&mut self) -> Option<Dot> {
        self.engine();
        self.s.divider = (self.s.divider + 1) % 8;
        if self.s.divider != 0 {
            return None;
        }
        let regs = &self.s.regs;
        let [x, y] = self.s.beam;
        let [width, height] = self.s.extent();
        let first = low(regs[HORIZONTAL]);
        let colour = (x >= first && x - first < width && y < height)
            .then(|| self.pixel(regs[0x66], x - first, y)[0] & 0x7fff);
        let end = x.saturating_add(1) >= high(regs[HORIZONTAL]);
        let field_end = end && y.saturating_add(1) >= high(regs[TOTAL]);
        if end {
            let line = if field_end { 0 } else { y + 1 };
            self.s.beam = [0, line];
            if line == high(regs[VERTICAL]) {
                self.s.pulse = 2;
            }
        } else {
            self.s.beam[0] += 1;
        }
        Some(Dot {
            x,
            y,
            colour,
            field_end,
        })
    }
}
